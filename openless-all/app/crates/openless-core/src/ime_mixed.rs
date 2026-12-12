//! Bounded, lossless mixed-input segmentation for Android/HarmonyOS local composition.
//! No whitespace insertion, normalization, transliteration or case folding is implicit.
//! Ranges use Unicode scalars, while boundaries respect extended grapheme clusters (UAX #29).

use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

use crate::ime_transaction::{Candidate, CandidateId};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Cjk,
    Word,
    NumberOrVersion,
    Url,
    Whitespace,
    Punctuation,
    /// Emoji, combining-only clusters and other non-word graphemes are indivisible.
    Symbol,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Segment {
    pub kind: Kind,
    pub range: Range<usize>,
    bytes: Range<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    TooLong,
    InvalidBoundary,
    ProtectedText,
    EmptyReplacement,
}

/// Owns at most MAX_SCALARS scalars. Text-bearing objects intentionally have no Debug/Serde.
pub struct MixedInput {
    text: String,
    segments: Vec<Segment>,
    len: usize,
}

impl MixedInput {
    pub const MAX_SCALARS: usize = 4096;

    pub fn new(text: &str) -> Result<Self, Error> {
        let len = text.chars().take(Self::MAX_SCALARS + 1).count();
        if len > Self::MAX_SCALARS {
            return Err(Error::TooLong);
        }
        let graphemes: Vec<(usize, &str)> = text.grapheme_indices(true).collect();
        let mut segments = Vec::new();
        let mut i = 0;
        let mut scalar = 0;
        while i < graphemes.len() {
            let begin = i;
            let byte_start = graphemes[i].0;
            let first = graphemes[i].1;
            let mut kind = classify(first);
            // Deliberately bounded URL grammar: ASCII http(s), no whitespace, CJK or emoji.
            // Closing punctuation and terminal sentence punctuation belong to the document,
            // not the URL. Balanced/Unicode URLs require a future explicit grammar.
            let tail = &text[byte_start..];
            let scheme_len = if tail
                .get(..8)
                .is_some_and(|s| s.eq_ignore_ascii_case("https://"))
            {
                Some(8)
            } else if tail
                .get(..7)
                .is_some_and(|s| s.eq_ignore_ascii_case("http://"))
            {
                Some(7)
            } else {
                None
            };
            if let Some(scheme_len) = scheme_len {
                while i < graphemes.len() && url_cluster(graphemes[i].1) {
                    i += 1;
                }
                while i > begin && matches!(graphemes[i - 1].1, "." | ":" | "?" | "#") {
                    i -= 1;
                }
                if i > begin + scheme_len {
                    kind = Kind::Url;
                } else {
                    i = begin;
                }
            }
            if i == begin {
                i += 1;
                if matches!(kind, Kind::Word | Kind::NumberOrVersion) {
                    while i < graphemes.len() {
                        let g = graphemes[i].1;
                        let k = classify(g);
                        if matches!(k, Kind::Word | Kind::NumberOrVersion)
                            || (matches!(g, "." | "_" | "-" | "'")
                                && i + 1 < graphemes.len()
                                && matches!(
                                    classify(graphemes[i + 1].1),
                                    Kind::Word | Kind::NumberOrVersion
                                ))
                        {
                            i += 1;
                        } else {
                            break;
                        }
                    }
                    let end = graphemes.get(i).map_or(text.len(), |g| g.0);
                    let token = &text[byte_start..end];
                    if token.chars().any(|c| c.is_ascii_digit())
                        && token
                            .chars()
                            .all(|c| c.is_ascii_digit() || matches!(c, 'v' | 'V' | '.' | '-' | '_'))
                    {
                        kind = Kind::NumberOrVersion;
                    } else if kind == Kind::NumberOrVersion
                        && token.chars().any(char::is_alphabetic)
                    {
                        kind = Kind::Word;
                    }
                } else if kind == Kind::Whitespace {
                    while i < graphemes.len() && classify(graphemes[i].1) == Kind::Whitespace {
                        i += 1;
                    }
                }
            }
            let byte_end = graphemes.get(i).map_or(text.len(), |g| g.0);
            let count = text[byte_start..byte_end].chars().count();
            segments.push(Segment {
                kind,
                range: scalar..scalar + count,
                bytes: byte_start..byte_end,
            });
            scalar += count;
        }
        Ok(Self {
            text: text.to_owned(),
            segments,
            len,
        })
    }

    /// Explicit presentation-only alternatives; the lossless candidate/commit
    /// path below remains unchanged. Hosts must mint transaction identities
    /// for these suggestions rather than borrowing an existing candidate ID.
    pub fn joint_suggestions(
        &self,
        names: &[&str],
        options: crate::ime_joint::Options,
        exact_field: bool,
    ) -> Vec<crate::ime_joint::Suggestion> {
        crate::ime_joint::joint_candidates(&self.text, names, options, exact_field)
    }

    pub fn text(&self) -> &str {
        &self.text
    }
    pub fn segments(&self) -> &[Segment] {
        &self.segments
    }
    pub fn segment_text(&self, segment: usize) -> Option<&str> {
        self.segments
            .get(segment)
            .map(|s| &self.text[s.bytes.clone()])
    }
    pub fn scalar_len(&self) -> usize {
        self.len
    }

    /// English identifiers, numbers/versions, URLs, whitespace runs and each emoji/grapheme
    /// are atomic. CJK is segmented by grapheme, so ordinary Chinese prefix commits still work.
    pub fn is_consume_boundary(&self, end: usize) -> bool {
        end > 0 && self.segments.iter().any(|s| s.range.end == end)
    }

    /// Assemble a transaction candidate from a local prefix. Only explicitly listed CJK
    /// segments may change. All other bytes, case, spacing and punctuation are retained.
    /// An empty edits list is the identity path for pure English or raw mixed input.
    pub fn candidate(
        &self,
        id: CandidateId,
        end: usize,
        edits: &[(usize, &str)],
    ) -> Result<Candidate, Error> {
        if !self.is_consume_boundary(end) {
            return Err(Error::InvalidBoundary);
        }
        let mut seen = std::collections::HashSet::new();
        let mut output_len = 0usize;
        for &(index, replacement) in edits {
            let s = self.segments.get(index).ok_or(Error::InvalidBoundary)?;
            if s.range.end > end || !seen.insert(index) {
                return Err(Error::InvalidBoundary);
            }
            if s.kind != Kind::Cjk {
                return Err(Error::ProtectedText);
            }
            if replacement.is_empty() {
                return Err(Error::EmptyReplacement);
            }
            output_len =
                output_len.saturating_add(replacement.chars().take(Self::MAX_SCALARS + 1).count());
            if output_len > Self::MAX_SCALARS {
                return Err(Error::TooLong);
            }
        }
        let mut text = String::new();
        let mut scalars = 0;
        for (index, s) in self
            .segments
            .iter()
            .enumerate()
            .take_while(|(_, s)| s.range.end <= end)
        {
            let replacement = edits
                .iter()
                .find(|(i, _)| *i == index)
                .map(|(_, t)| *t)
                .unwrap_or(&self.text[s.bytes.clone()]);
            scalars += replacement.chars().count();
            if scalars > Self::MAX_SCALARS {
                return Err(Error::TooLong);
            }
            text.push_str(replacement);
        }
        Ok(Candidate::new(id, text, 0..end))
    }
}

/// Explicit case/version/URL/identifier evidence only. Lowercase English that is also
/// legal pinyin is intentionally ambiguous and is NOT declared a proper noun.
pub fn protected_tokens(input: &str) -> Vec<&str> {
    let tokens: Vec<_> = input
        .split(|c: char| !c.is_ascii_graphic() || matches!(c, ',' | ';' | '!' | '(' | ')' | '"'))
        .filter(|token| {
            !token.is_empty()
                && (token
                    .bytes()
                    .any(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
                    || token.contains(['@', '/', '\\', '_']))
        })
        .take(65)
        .collect();
    // Budget overflow falls back to preserving the entire raw form, never silently drops
    // the remaining proper-name evidence.
    if tokens.len() > 64 || tokens.iter().any(|t| t.len() > 256) {
        vec![input]
    } else {
        tokens
    }
}
/// Exact bytes and ordered, whole-token boundaries; no lowercasing or normalization.
pub fn preserves_tokens(tokens: &[&str], candidate: &str) -> bool {
    let mut at = 0;
    for token in tokens {
        let Some(found) = candidate[at..].match_indices(token).find_map(|(i, _)| {
            let begin = at + i;
            let end = begin + token.len();
            let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
            (!candidate[..begin].chars().next_back().is_some_and(word)
                && !candidate[end..].chars().next().is_some_and(word))
            .then_some(end)
        }) else {
            return false;
        };
        at = found;
    }
    true
}

fn cjk(c: char) -> bool {
    matches!(c as u32, 0x3400..=0x4dbf | 0x4e00..=0x9fff | 0xf900..=0xfaff | 0x20000..=0x323af)
}

fn classify(g: &str) -> Kind {
    let c = g.chars().next().expect("nonempty grapheme");
    if cjk(c) {
        Kind::Cjk
    } else if g.chars().all(char::is_whitespace) {
        Kind::Whitespace
    } else if c.is_ascii_digit() && g.len() == 1 {
        Kind::NumberOrVersion
    }
    // Keycaps and variation/ZWJ sequences are symbols, not fragments of English words.
    else if c.is_alphabetic() && !g.contains(['\u{200d}', '\u{fe0f}', '\u{20e3}']) {
        Kind::Word
    } else if g.len() == 1 && c.is_ascii_punctuation()
        || matches!(
            g,
            "，" | "。" | "！" | "？" | "；" | "：" | "、" | "（" | "）" | "“" | "”"
        )
    {
        Kind::Punctuation
    } else {
        Kind::Symbol
    }
}

fn url_cluster(g: &str) -> bool {
    g.len() == 1
        && g.as_bytes()[0].is_ascii_graphic()
        && !matches!(
            g,
            "," | ";" | "!" | "(" | ")" | "[" | "]" | "{" | "}" | "\"" | "'" | "<" | ">"
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ime_transaction::{
        CandidateSource, Dispatch, FieldKind, ImeTransaction, PrivacyPolicy, SessionId, Target,
        WriteResult,
    };

    #[test]
    fn mixed_examples_are_lossless_and_protected() {
        for (text, expected) in [
            ("用 Docker 部署", vec!["用", " ", "Docker", " ", "部", "署"]),
            (
                "更新 v2.0.4 版本",
                vec!["更", "新", " ", "v2.0.4", " ", "版", "本"],
            ),
            (
                "看 https://example.com/a?q=1. 好",
                vec!["看", " ", "https://example.com/a?q=1", ".", " ", "好"],
            ),
            ("Docker，v2.0.4🙂", vec!["Docker", "，", "v2.0.4", "🙂"]),
        ] {
            let input = MixedInput::new(text).unwrap();
            let parts: Vec<_> = (0..input.segments().len())
                .map(|i| input.segment_text(i).unwrap())
                .collect();
            assert_eq!(parts, expected);
            assert_eq!(parts.concat(), text);
            let candidate = input
                .candidate(CandidateId(1), input.scalar_len(), &[])
                .unwrap();
            assert_eq!(candidate.text(), text);
            assert_eq!(candidate.consume_range(), 0..text.chars().count());
        }
        let input = MixedInput::new("用 Docker 部署").unwrap();
        assert!(matches!(
            input.candidate(CandidateId(1), 12, &[(2, "docker")]),
            Err(Error::InvalidBoundary)
        ));
        assert!(matches!(
            input.candidate(CandidateId(1), input.scalar_len(), &[(2, "docker")]),
            Err(Error::ProtectedText)
        ));
        assert_eq!(
            input
                .candidate(CandidateId(1), input.scalar_len(), &[(0, "使用")])
                .unwrap()
                .text(),
            "使用 Docker 部署"
        );
    }

    #[test]
    fn graphemes_words_urls_and_versions_cannot_be_partially_consumed() {
        for text in [
            "Docker",
            "v2.0.4",
            "123.45",
            "https://a.io/x",
            "HTTPS://A.io/X",
            "e\u{301}",
            "👩🏽‍💻",
            "🇨🇳",
            "1️⃣",
            "中\u{fe00}",
            "\r\n",
        ] {
            let input = MixedInput::new(text).unwrap();
            for end in 1..input.scalar_len() {
                assert!(!input.is_consume_boundary(end), "{text}: {end}");
            }
            assert!(input.is_consume_boundary(input.scalar_len()));
        }
        let chinese = MixedInput::new("纯中文").unwrap();
        assert!(chinese.is_consume_boundary(1));
        assert_eq!(
            chinese.candidate(CandidateId(1), 1, &[]).unwrap().text(),
            "纯"
        );
        assert!(!chinese.is_consume_boundary(0));
        assert!(!chinese.is_consume_boundary(4));
    }

    #[test]
    fn bounds_empty_edits_and_plain_paths() {
        assert!(matches!(
            MixedInput::new(&"中".repeat(4097)),
            Err(Error::TooLong)
        ));
        assert!(MixedInput::new(&"中".repeat(4096)).is_ok());
        assert!(MixedInput::new("").unwrap().segments().is_empty());
        for text in [
            "纯中文",
            "Plain English",
            "MiXeD_case-ID",
            "用\tDocker  部署！",
            "\u{301}🙂",
        ] {
            let input = MixedInput::new(text).unwrap();
            assert_eq!(
                input
                    .candidate(CandidateId(1), input.scalar_len(), &[])
                    .unwrap()
                    .text(),
                text
            );
        }
        let input = MixedInput::new("中文").unwrap();
        assert!(matches!(
            input.candidate(CandidateId(1), 2, &[(0, "")]),
            Err(Error::EmptyReplacement)
        ));
        assert!(matches!(
            input.candidate(CandidateId(1), 2, &[(0, "a"), (0, "b")]),
            Err(Error::InvalidBoundary)
        ));
        assert!(matches!(
            input.candidate(CandidateId(1), 1, &[(1, "b")]),
            Err(Error::InvalidBoundary)
        ));
        assert!(matches!(
            input.candidate(CandidateId(1), 2, &[(0, &"a".repeat(4097))]),
            Err(Error::TooLong)
        ));
    }

    #[test]
    fn candidates_publish_and_consume_local_prefix_without_touching_selection_coordinates() {
        let mut ime = ImeTransaction::new(SessionId(10));
        ime.enter_editor(
            PrivacyPolicy {
                field: FieldKind::Normal,
                allow_personalization: false,
            },
            Target::Verified,
        )
        .unwrap();
        ime.refresh(10..18, "用 Docker 部署", "", "").unwrap();
        let mixed = MixedInput::new(ime.snapshot().unwrap().raw().text()).unwrap();
        let candidate = mixed.candidate(CandidateId(1), 8, &[]).unwrap();
        assert_eq!(candidate.text(), "用 Docker");
        let ticket = ime.reserve_candidates(CandidateSource::Local).unwrap();
        ime.publish(ticket, vec![candidate]).unwrap();
        let lock = ime
            .preferred_press(ime.snapshot().unwrap().candidate_revision())
            .unwrap();
        ime.pending_commit(lock).unwrap();
        let Dispatch::Write(write) = ime
            .host_write(ime.scope(), ime.replace_anchor(), Target::Verified)
            .unwrap()
        else {
            panic!()
        };
        assert_eq!(write.replace_anchor.start..write.replace_anchor.end, 10..18);
        assert_eq!(
            ime.ack(write.token, WriteResult::Applied).unwrap(),
            Some(0..8)
        );
        // Whitespace is its own segment: consuming Docker does not consume the next space.
        ime.refresh(18..18, " 部署", "用 Docker", "").unwrap();
        assert_eq!(ime.snapshot().unwrap().raw().text(), " 部署");
    }

    #[test]
    fn deterministic_lossless_boundary_baseline_1000_inputs() {
        for n in 0..1000 {
            let text = format!("用 Docker{n} 更新 v2.0.4，https://a.io/{n} 👩🏽‍💻e\u{301}。");
            let input = MixedInput::new(&text).unwrap();
            let reconstructed: String = (0..input.segments.len())
                .map(|i| input.segment_text(i).unwrap())
                .collect();
            assert_eq!(reconstructed, text);
            for segment in input.segments() {
                let candidate = input
                    .candidate(CandidateId(1), segment.range.end, &[])
                    .unwrap();
                assert_eq!(candidate.text().chars().count(), segment.range.end);
                assert!(text.starts_with(candidate.text()));
            }
        }
    }
}
