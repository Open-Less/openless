//! Experimental streaming speech primitives. No platform writes or model work in this module.
//! Off by default; callers must supply native editor evidence, never UI assertions.
use serde::{Deserialize, Serialize};
use unicode_segmentation::UnicodeSegmentation;

pub mod nbest;
#[cfg(test)]
mod round2_tests;
pub mod runtime;

const MAX_TEXT: usize = 4096;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub enabled: bool,
    pub replacements: Vec<(String, String)>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    Disabled,
    Invalid,
    Stale,
    Finished,
}
fn valid(text: &str) -> bool {
    text.len() <= MAX_TEXT
        && !text
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\n' | '\t'))
}
fn han(c: char) -> bool {
    matches!(c as u32, 0x3400..=0x9fff | 0x20000..=0x323af)
}
/// Ordered, non-recursive literal dictionary/correction rules. No regex or network/token use.
/// Rules are snapshotted at recording start, never learned from a private editor.
pub fn smooth(raw: &str, rules: &[(String, String)]) -> String {
    let mut text = String::new();
    let mut remaining = raw;
    while !remaining.is_empty() {
        if let Some((from, to)) = rules
            .iter()
            .find(|(from, _)| !from.is_empty() && remaining.starts_with(from))
        {
            text.push_str(to);
            remaining = &remaining[from.len()..];
        } else {
            let c = remaining.chars().next().expect("nonempty");
            text.push(c);
            remaining = &remaining[c.len_utf8()..];
        }
    }
    let mut out = String::new();
    let mut previous = None;
    for c in text.chars() {
        let c = if previous.is_some_and(han) {
            match c {
                '.' => '。',
                ',' => '，',
                '?' => '？',
                '!' => '！',
                ':' => '：',
                ';' => '；',
                _ => c,
            }
        } else {
            c
        };
        if previous.is_some_and(|p| {
            (han(p) && c.is_ascii_alphanumeric()) || (p.is_ascii_alphanumeric() && han(c))
        }) {
            out.push(' ');
        }
        out.push(c);
        previous = Some(c);
    }
    out
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Draft {
    pub revision: u64,
    pub text: String,
    pub settled: bool,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PolishResult {
    Replace(Draft),
    Suggestion(String),
    Ignored,
}
/// Generation layer: monotonic ASR revisions, exactly one final provider admission. The
/// caller starts model work only for Some from release(), and ticks the same monotonic clock.
pub struct SpeechSession {
    pub id: u64,
    pub raw_text: String,
    config: Config,
    asr_revision: u64,
    draft: Draft,
    deadline: Option<u64>,
    released: bool,
    completed: bool,
    result_seen: bool,
    revoked: bool,
}
impl SpeechSession {
    pub fn new(id: u64, config: Config) -> Result<Self, Error> {
        if !config.enabled {
            return Err(Error::Disabled);
        }
        if id == 0
            || config.replacements.len() > 128
            || config.replacements.iter().any(|(a, b)| {
                a.is_empty() || !valid(a) || !valid(b) || a.len() > 128 || b.len() > 128
            })
        {
            return Err(Error::Invalid);
        }
        Ok(Self {
            id,
            raw_text: String::new(),
            config,
            asr_revision: 0,
            draft: Draft {
                revision: 0,
                text: String::new(),
                settled: false,
            },
            deadline: None,
            released: false,
            completed: false,
            result_seen: false,
            revoked: false,
        })
    }
    pub fn draft(&self) -> &Draft {
        &self.draft
    }
    pub fn partial(&mut self, revision: u64, raw: &str) -> Result<Option<Draft>, Error> {
        if self.released {
            return Err(Error::Finished);
        }
        if revision <= self.asr_revision {
            return Err(Error::Stale);
        }
        if !valid(raw) {
            return Err(Error::Invalid);
        }
        let text = smooth(raw, &self.config.replacements);
        if !valid(&text) {
            return Err(Error::Invalid);
        }
        self.asr_revision = revision;
        self.raw_text = raw.into();
        if self.draft.text == text {
            return Ok(None);
        }
        self.draft.revision += 1;
        self.draft.text = text;
        Ok(Some(self.draft.clone()))
    }
    /// A returned string is the sole final polish request, not a per-partial request.
    pub fn release(&mut self, now_ms: u64, timeout_ms: u64) -> Option<String> {
        if self.released {
            return None;
        }
        self.released = true;
        if self.draft.text.is_empty() {
            self.completed = true;
            self.draft.settled = true;
            return None;
        }
        self.deadline = Some(now_ms.saturating_add(timeout_ms.clamp(1, 10_000)));
        Some(self.draft.text.clone())
    }
    pub fn timeout(&mut self, now_ms: u64) -> Option<Draft> {
        if !self.completed && self.deadline.is_some_and(|d| now_ms >= d) {
            self.completed = true;
            self.draft.revision += 1;
            self.draft.settled = true;
            return Some(self.draft.clone());
        }
        None
    }
    /// Native cursor/text/focus invalidation is terminal, even if text/caret later ABA restores.
    pub fn revoke(&mut self) {
        self.revoked = true;
    }
    pub fn polish(&mut self, now_ms: u64, text: Option<&str>) -> PolishResult {
        if !self.released || self.deadline.is_none() || self.result_seen {
            return PolishResult::Ignored;
        }
        self.result_seen = true;
        self.timeout(now_ms);
        let Some(text) = text.filter(|t| !t.is_empty() && valid(t)) else {
            if !self.completed {
                self.completed = true;
                self.draft.settled = true;
                self.draft.revision += 1;
            }
            return PolishResult::Ignored;
        };
        if self.completed || self.revoked {
            return PolishResult::Suggestion(text.into());
        }
        self.completed = true;
        self.draft.text = text.into();
        self.draft.revision += 1;
        self.draft.settled = true;
        PolishResult::Replace(self.draft.clone())
    }
}
/// Presentation layer. Replacement partials preserve only their shared *grapheme* prefix;
/// no byte, surrogate, combining mark, ZWJ family or flag can be bisected. Finish flushes
/// immediately; a stale animation tick cannot overwrite the settled revision.
#[derive(Default)]
pub struct Presenter {
    revision: u64,
    target: String,
    shown: String,
    settled: bool,
}
impl Presenter {
    pub fn accept(&mut self, draft: &Draft) -> bool {
        if self.settled || draft.revision <= self.revision {
            return false;
        }
        self.revision = draft.revision;
        let common: String = self
            .shown
            .graphemes(true)
            .zip(draft.text.graphemes(true))
            .take_while(|(a, b)| a == b)
            .map(|(a, _)| a)
            .collect();
        self.shown = common;
        self.target = draft.text.clone();
        self.settled = draft.settled;
        if self.settled {
            self.shown = self.target.clone();
        }
        true
    }
    pub fn advance(&mut self, revision: u64, graphemes: usize) -> Option<String> {
        if revision != self.revision || self.shown == self.target {
            return None;
        }
        let count = self
            .shown
            .graphemes(true)
            .count()
            .saturating_add(graphemes.min(32));
        self.shown = self.target.graphemes(true).take(count).collect();
        Some(self.shown.clone())
    }
    pub fn shown(&self) -> &str {
        &self.shown
    }
}
/// Offsets are UTF-16 native editor offsets, not UTF-8 bytes or Unicode scalar offsets.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Evidence {
    pub editor_generation: u64,
    pub speech_session: u64,
    pub document: String,
    pub selection: (u32, u32),
    pub owned_range: (u32, u32),
    /// True only when the native host proves the exact composing/preview range is ours.
    pub native_owned: bool,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PreeditWrite {
    pub expected: Evidence,
    pub text: String,
    pub finish: bool,
}
/// Writing layer. No fuzzy search, boundary adjustment, deletion/reinsert or inferred ownership.
/// Unknown/rejected writes and external edits are terminal; fallback is keyboard preview.
pub struct PreeditLease {
    expected: Evidence,
    active: bool,
    pending: Option<PreeditWrite>,
}
impl PreeditLease {
    pub fn acquire(e: Evidence) -> Result<Self, Error> {
        let length = e.document.encode_utf16().count();
        if e.editor_generation == 0
            || e.speech_session == 0
            || e.selection.0 != e.selection.1
            || e.owned_range != e.selection
            || e.selection.1 as usize > length
            || e.native_owned
            || !valid(&e.document)
            || !utf16_boundary(&e.document, e.selection.0)
        {
            return Err(Error::Invalid);
        }
        Ok(Self {
            expected: e,
            active: true,
            pending: None,
        })
    }
    pub fn revoke(&mut self) {
        self.active = false;
    }
    pub fn owns(&self, current: &Evidence) -> bool {
        self.active && self.pending.is_none() && current.native_owned && *current == self.expected
    }
    pub fn observe(&mut self, current: &Evidence) -> bool {
        if *current != self.expected {
            self.revoke();
        }
        self.active
    }
    pub fn plan(
        &mut self,
        current: &Evidence,
        text: &str,
        finish: bool,
    ) -> Result<PreeditWrite, Error> {
        if !self.observe(current) || self.pending.is_some() {
            return Err(Error::Stale);
        }
        if !valid(text) || text.is_empty() {
            return Err(Error::Invalid);
        }
        let (a, b) = self.expected.owned_range;
        let start = utf16_byte(&self.expected.document, a).ok_or(Error::Invalid)?;
        let end = utf16_byte(&self.expected.document, b).ok_or(Error::Invalid)?;
        if self.expected.document.len() - (end - start) + text.len() > MAX_TEXT {
            return Err(Error::Invalid);
        }
        let write = PreeditWrite {
            expected: self.expected.clone(),
            text: text.into(),
            finish,
        };
        self.pending = Some(write.clone());
        Ok(write)
    }
    /// Ack must contain exact post-write document, selection and native owned range. No
    /// automatic retry after any unproven write, including a host silently ending composing.
    pub fn acknowledge(&mut self, write: &PreeditWrite, after: Evidence) -> bool {
        if !self.active || self.pending.as_ref() != Some(write) || write.expected != self.expected {
            self.revoke();
            return false;
        }
        self.pending = None;
        let (a, b) = self.expected.owned_range;
        let mut expected_doc = String::new();
        let Some(start) = utf16_byte(&self.expected.document, a) else {
            self.revoke();
            return false;
        };
        let Some(end) = utf16_byte(&self.expected.document, b) else {
            self.revoke();
            return false;
        };
        expected_doc.push_str(&self.expected.document[..start]);
        expected_doc.push_str(&write.text);
        expected_doc.push_str(&self.expected.document[end..]);
        let end = a + write.text.encode_utf16().count() as u32;
        let expected = Evidence {
            document: expected_doc,
            selection: (end, end),
            owned_range: if write.finish { (end, end) } else { (a, end) },
            native_owned: !write.finish,
            ..self.expected.clone()
        };
        if after != expected {
            self.revoke();
            return false;
        }
        self.expected = after;
        if write.finish {
            self.revoke();
        }
        true
    }
}
fn utf16_byte(text: &str, offset: u32) -> Option<usize> {
    let mut units = 0;
    for (byte, c) in text.char_indices() {
        if units == offset {
            return Some(byte);
        }
        units += c.len_utf16() as u32;
    }
    (units == offset).then_some(text.len())
}
fn utf16_boundary(text: &str, offset: u32) -> bool {
    utf16_byte(text, offset).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn session() -> SpeechSession {
        SpeechSession::new(
            1,
            Config {
                enabled: true,
                replacements: vec![("欧喷".into(), "OpenLess".into())],
            },
        )
        .unwrap()
    }
    fn evidence() -> Evidence {
        Evidence {
            editor_generation: 1,
            speech_session: 1,
            document: "abc".into(),
            selection: (1, 1),
            owned_range: (1, 1),
            native_owned: false,
        }
    }
    #[test]
    fn default_off() {
        assert!(matches!(
            SpeechSession::new(1, Config::default()),
            Err(Error::Disabled)
        ));
    }
    #[test]
    fn partial_rewrite_and_dedup() {
        let mut s = session();
        assert_eq!(
            s.partial(1, "我用欧喷").unwrap().unwrap().text,
            "我用 OpenLess"
        );
        assert!(s.partial(2, "我用欧喷").unwrap().is_none());
        assert_eq!(s.partial(1, "旧").unwrap_err(), Error::Stale);
        assert_eq!(
            s.partial(3, "你用欧喷!").unwrap().unwrap().text,
            "你用 OpenLess!"
        );
    }
    #[test]
    fn local_no_tokens() {
        assert_eq!(smooth("你好,世界!Rust真好", &[]), "你好，世界！Rust 真好");
    }
    #[test]
    fn one_release_one_replace() {
        let mut s = session();
        s.partial(1, "你好").unwrap();
        assert!(s.release(10, 100).is_some());
        assert!(s.release(11, 100).is_none());
        assert!(matches!(
            s.polish(20, Some("你好。")),
            PolishResult::Replace(_)
        ));
        assert!(matches!(s.polish(21, Some("重复")), PolishResult::Ignored));
        assert_eq!(s.draft().text, "你好。");
    }
    #[test]
    fn timeout_and_late_result() {
        let mut s = session();
        s.partial(1, "草稿").unwrap();
        s.release(10, 100);
        assert!(s.timeout(110).unwrap().settled);
        assert!(matches!(
            s.polish(111, Some("迟到")),
            PolishResult::Suggestion(_)
        ));
        assert_eq!(s.draft().text, "草稿");
    }
    #[test]
    fn cursor_move_blocks_polish_even_after_aba() {
        let mut s = session();
        s.partial(1, "草稿").unwrap();
        s.release(10, 100);
        s.revoke();
        assert!(matches!(
            s.polish(11, Some("润色")),
            PolishResult::Suggestion(_)
        ));
    }
    #[test]
    fn flush_unfinished_animation_and_stale_tick() {
        let mut p = Presenter::default();
        p.accept(&Draft {
            revision: 1,
            text: "你好世界".into(),
            settled: false,
        });
        p.advance(1, 1);
        p.accept(&Draft {
            revision: 2,
            text: "你好世界。".into(),
            settled: true,
        });
        assert!(p.advance(1, 20).is_none());
        assert_eq!(p.shown(), "你好世界。");
        assert!(!p.accept(&Draft {
            revision: 3,
            text: "迟到动画".into(),
            settled: false
        }));
    }
    #[test]
    fn grapheme_safe_emoji_flags_and_combining() {
        let mut p = Presenter::default();
        let text = "👨‍👩‍👧‍👦🇨🇳e\u{301}中";
        p.accept(&Draft {
            revision: 1,
            text: text.into(),
            settled: false,
        });
        assert_eq!(p.advance(1, 1).unwrap(), "👨‍👩‍👧‍👦");
        assert_eq!(p.advance(1, 1).unwrap(), "👨‍👩‍👧‍👦🇨🇳");
        assert_eq!(p.advance(1, 1).unwrap(), "👨‍👩‍👧‍👦🇨🇳e\u{301}");
        assert_eq!(p.advance(1, 1).unwrap(), text);
    }
    #[test]
    fn rewrite_only_retains_grapheme_prefix() {
        let mut p = Presenter::default();
        p.accept(&Draft {
            revision: 1,
            text: "a👨‍👩‍👦x".into(),
            settled: false,
        });
        p.advance(1, 32);
        p.accept(&Draft {
            revision: 2,
            text: "a👨‍👩‍👧y".into(),
            settled: false,
        });
        assert_eq!(p.shown(), "a");
        assert!(p.advance(1, 1).is_none());
    }
    #[test]
    fn lease_exact_ack_and_finish() {
        let e = evidence();
        let mut l = PreeditLease::acquire(e.clone()).unwrap();
        let w = l.plan(&e, "😀", false).unwrap();
        let after = Evidence {
            document: "a😀bc".into(),
            selection: (3, 3),
            owned_range: (1, 3),
            native_owned: true,
            ..e
        };
        assert!(l.acknowledge(&w, after.clone()));
        let w = l.plan(&after, "好", true).unwrap();
        let end = Evidence {
            document: "a好bc".into(),
            selection: (2, 2),
            owned_range: (2, 2),
            native_owned: false,
            ..after
        };
        assert!(l.acknowledge(&w, end.clone()));
        assert!(l.plan(&end, "不准", false).is_err());
    }
    #[test]
    fn host_ends_composing_revoke() {
        let e = evidence();
        let mut l = PreeditLease::acquire(e.clone()).unwrap();
        let w = l.plan(&e, "草稿", false).unwrap();
        let after = Evidence {
            document: "a草稿bc".into(),
            selection: (3, 3),
            owned_range: (3, 3),
            native_owned: false,
            ..e
        };
        assert!(!l.acknowledge(&w, after.clone()));
        assert!(l.plan(&after, "覆盖", false).is_err());
    }
    #[test]
    fn no_boundary_widening_or_aba() {
        let e = evidence();
        let mut l = PreeditLease::acquire(e.clone()).unwrap();
        let moved = Evidence {
            selection: (2, 2),
            ..e.clone()
        };
        assert!(!l.observe(&moved));
        assert!(!l.observe(&e));
        assert!(l.plan(&e, "x", false).is_err());
    }
    #[test]
    fn no_surrogate_split_or_selected_text_admission() {
        let mut e = evidence();
        e.document = "😀".into();
        assert!(PreeditLease::acquire(e.clone()).is_err());
        e.selection = (0, 2);
        e.owned_range = (0, 2);
        assert!(PreeditLease::acquire(e).is_err());
    }
    #[test]
    fn failed_polish_retains_local() {
        let mut s = session();
        s.partial(1, "本地").unwrap();
        s.release(0, 100);
        assert_eq!(s.polish(1, None), PolishResult::Ignored);
        assert!(s.draft().settled);
        assert_eq!(s.draft().text, "本地");
    }
    #[test]
    fn dictionary_rules_are_not_recursive() {
        assert_eq!(
            smooth(
                "甲",
                &[("甲".into(), "乙".into()), ("乙".into(), "丙".into())]
            ),
            "乙"
        );
    }
    #[test]
    fn forged_ack_or_generation_change_revokes() {
        let e = evidence();
        let mut lease = PreeditLease::acquire(e.clone()).unwrap();
        let mut write = lease.plan(&e, "合法", false).unwrap();
        write.text = "篡改".into();
        assert!(!lease.acknowledge(&write, e.clone()));
        assert!(lease.plan(&e, "不能重试", false).is_err());
        let mut lease = PreeditLease::acquire(e.clone()).unwrap();
        assert!(!lease.observe(&Evidence {
            editor_generation: 2,
            ..e
        }));
    }
    #[test]
    fn invalid_rules_and_bounded_output() {
        assert!(SpeechSession::new(
            1,
            Config {
                enabled: true,
                replacements: vec![("".into(), "x".into())]
            }
        )
        .is_err());
        let mut s = session();
        assert_eq!(s.partial(1, &"x".repeat(4097)).unwrap_err(), Error::Invalid);
    }
}
