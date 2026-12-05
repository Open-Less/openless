//! Bounded QWERTY substitution-only side channel for explicitly designated pinyin tokens.
//! Android/HarmonyOS only. No automatic correction, case folding, insertion or deletion.
/// Advanced normalized touch/calibration/glide APIs share this bounded touch namespace.
pub use crate::ime_spatial::{decode_glide, decode_touch, next_letter_priors, TouchCalibration};
use std::collections::{HashSet, VecDeque};

use crate::ime_mixed::{Kind, MixedInput};
use crate::ime_transaction::{Candidate, CandidateId, CandidateRequest, ImeTransaction};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    pub max_edits: usize,
    pub max_branches: usize,
    pub max_candidates: usize,
}
impl Default for Limits {
    fn default() -> Self {
        Self {
            max_edits: 2,
            max_branches: 512,
            max_candidates: 8,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    InvalidLimits,
    ProtectedToken,
    LexiconLimit,
    InvalidLexicon,
    StaleInput,
    InvalidId,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub branches: usize,
    pub truncated: bool,
}

/// Text-bearing output is neither Debug nor serialized. Original is ALWAYS retained.
pub struct Suggestions {
    original: String,
    prefix: String,
    end: usize,
    alternatives: Vec<String>,
    stats: Stats,
}
impl Suggestions {
    pub fn original(&self) -> &str {
        &self.original
    }
    pub fn alternatives(&self) -> &[String] {
        &self.alternatives
    }
    pub fn stats(&self) -> Stats {
        self.stats
    }

    /// Only explicit pinyin-token alternatives are published. Raw remains preferred even if
    /// suggestions exist; a correction requires an explicit press on its stable candidate ID.
    /// Captured input must still equal the current raw buffer; the original ticket is required.
    pub fn publish(
        self,
        ime: &mut ImeTransaction,
        ticket: CandidateRequest,
        first_id: CandidateId,
    ) -> Result<(), PublishError> {
        if ime.snapshot().map(|s| s.raw().text()) != Some(self.original.as_str()) {
            return Err(PublishError::Input(Error::StaleInput));
        }
        if first_id.0 == 0
            || first_id
                .0
                .checked_add(self.alternatives.len() as u64)
                .is_none()
        {
            return Err(PublishError::Input(Error::InvalidId));
        }
        let candidates = self
            .alternatives
            .into_iter()
            .enumerate()
            .map(|(i, word)| {
                Candidate::new(
                    CandidateId(first_id.0 + i as u64),
                    format!("{}{word}", self.prefix),
                    0..self.end,
                )
            })
            .collect();
        ime.publish_raw_preferred(ticket, candidates)
            .map_err(PublishError::Transaction)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PublishError {
    Input(Error),
    Transaction(crate::ime_transaction::Error),
}

/// Caller MUST designate a pinyin token, not infer pinyin from any lowercase English word.
/// The entire mixed segment must consist of 1..=32 ASCII lowercase letters. This excludes
/// capitals/proper names, URLs, versions, digits, punctuation, emoji and combining graphemes.
/// Lexicon membership is mandatory; known clean input suppresses all correction suggestions.
pub fn suggest(
    input: &MixedInput,
    segment: usize,
    lexicon: &[&str],
    limits: Limits,
) -> Result<Suggestions, Error> {
    if !(1..=2).contains(&limits.max_edits)
        || !(1..=1024).contains(&limits.max_branches)
        || !(1..=32).contains(&limits.max_candidates)
    {
        return Err(Error::InvalidLimits);
    }
    if lexicon.len() > 2048 {
        return Err(Error::LexiconLimit);
    }
    if lexicon.iter().any(|s| !pinyin(s)) {
        return Err(Error::InvalidLexicon);
    }
    let token = input.segment_text(segment).ok_or(Error::ProtectedToken)?;
    let span = &input.segments()[segment];
    if span.kind != Kind::Word || !pinyin(token) {
        return Err(Error::ProtectedToken);
    }
    let mut output = Suggestions {
        original: input.text().to_owned(),
        prefix: input.text().chars().take(span.range.start).collect(),
        end: span.range.end,
        alternatives: Vec::new(),
        stats: Stats::default(),
    };
    let dictionary: HashSet<&str> = lexicon.iter().copied().collect();
    if dictionary.contains(token) {
        return Ok(output);
    }
    let mut queue = VecDeque::from([(token.as_bytes().to_vec(), 0usize, 0usize)]);
    'search: while let Some((word, start, edits)) = queue.pop_front() {
        for position in start..word.len() {
            for &key in neighbors(word[position]) {
                if output.stats.branches == limits.max_branches {
                    output.stats.truncated = true;
                    break 'search;
                }
                output.stats.branches += 1;
                let mut next = word.clone();
                next[position] = key;
                let text = String::from_utf8(next.clone()).expect("ASCII QWERTY");
                if dictionary.contains(text.as_str()) {
                    output.alternatives.push(text);
                    if output.alternatives.len() == limits.max_candidates {
                        output.stats.truncated = true;
                        break 'search;
                    }
                }
                if edits + 1 < limits.max_edits && position + 1 < word.len() {
                    // Strictly increasing positions: no duplicate paths or repeated edits.
                    queue.push_back((next, position + 1, edits + 1));
                }
            }
        }
    }
    Ok(output)
}
fn pinyin(s: &str) -> bool {
    !s.is_empty() && s.len() <= 32 && s.bytes().all(|b| b.is_ascii_lowercase())
}

/// Fixed symmetric 26-key geometry: top row x=0,2,..18; middle x=1,3,..17;
/// bottom x=2,4,..14. Adjacent keys have |dx|<=2 and |dy|<=2 (rows spaced by 2).
/// Stable order is part of the bounded-search baseline, not a probability model.
pub fn neighbors(key: u8) -> &'static [u8] {
    match key {
        b'q' => b"wa",
        b'w' => b"qeas",
        b'e' => b"wrsd",
        b'r' => b"etdf",
        b't' => b"ryfg",
        b'y' => b"tugh",
        b'u' => b"yihj",
        b'i' => b"uojk",
        b'o' => b"ipkl",
        b'p' => b"ol",
        b'a' => b"qwsz",
        b's' => b"weadzx",
        b'd' => b"ersfxc",
        b'f' => b"rtdgcv",
        b'g' => b"tyfhvb",
        b'h' => b"yugjbn",
        b'j' => b"uihknm",
        b'k' => b"iojlm",
        b'l' => b"opk",
        b'z' => b"asx",
        b'x' => b"sdzc",
        b'c' => b"dfxv",
        b'v' => b"fgcb",
        b'b' => b"ghvn",
        b'n' => b"hjbm",
        b'm' => b"jkn",
        _ => b"",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ime_transaction::{CandidateSource, FieldKind, PrivacyPolicy, SessionId, Target};
    #[test]
    fn table_is_symmetric_and_matches_declared_geometry() {
        let rows: &[(&[u8], i32, i32)] = &[
            (b"qwertyuiop", 0, 0),
            (b"asdfghjkl", 1, 2),
            (b"zxcvbnm", 2, 4),
        ];
        let coords: Vec<_> = rows
            .iter()
            .flat_map(|(keys, x, y)| {
                keys.iter()
                    .enumerate()
                    .map(move |(i, k)| (*k, x + 2 * i as i32, *y))
            })
            .collect();
        for &(a, x, y) in &coords {
            for &(b, xx, yy) in &coords {
                assert_eq!(
                    neighbors(a).contains(&b),
                    a != b && (x - xx).abs() <= 2 && (y - yy).abs() <= 2
                );
                assert_eq!(neighbors(a).contains(&b), neighbors(b).contains(&a));
            }
        }
        assert!(neighbors(b'A').is_empty());
    }
    #[test]
    fn one_two_substitutions_are_bounded_and_clean_input_is_untouched() {
        for (typo, target) in [
            ("nihso", "nihao"),
            ("nohso", "nihao"),
            ("zhomg", "zhong"),
            ("pinyon", "pinyin"),
        ] {
            let input = MixedInput::new(typo).unwrap();
            let result = suggest(&input, 0, &[target], Limits::default()).unwrap();
            assert_eq!(result.original(), typo);
            assert!(result.alternatives().iter().any(|s| s == target), "{typo}");
            assert!(result.stats().branches <= 512);
        }
        let input = MixedInput::new("nihao").unwrap();
        let clean = suggest(&input, 0, &["nihao", "nihso"], Limits::default()).unwrap();
        assert!(clean.alternatives().is_empty());
        assert_eq!(clean.stats().branches, 0);
        let input = MixedInput::new("nohso").unwrap();
        assert!(suggest(
            &input,
            0,
            &["nihao"],
            Limits {
                max_edits: 1,
                ..Limits::default()
            }
        )
        .unwrap()
        .alternatives()
        .is_empty());
    }
    #[test]
    fn mixed_protected_segments_and_limits_are_not_bypassed() {
        for text in [
            "Docker",
            "HTTP://a.io/x",
            "v2.0.4",
            "123",
            "👩🏽‍💻",
            "e\u{301}",
            "中文",
            "ni-hao",
            "NIHAO",
            " ",
        ] {
            let input = MixedInput::new(text).unwrap();
            assert!(
                matches!(
                    suggest(&input, 0, &["nihao"], Limits::default()),
                    Err(Error::ProtectedToken)
                ),
                "{text}"
            );
        }
        let input = MixedInput::new("nihso").unwrap();
        let tiny = suggest(
            &input,
            0,
            &["nihao"],
            Limits {
                max_branches: 1,
                ..Limits::default()
            },
        )
        .unwrap();
        assert_eq!(
            tiny.stats(),
            Stats {
                branches: 1,
                truncated: true
            }
        );
        assert!(matches!(
            suggest(&input, 0, &["Nihao"], Limits::default()),
            Err(Error::InvalidLexicon)
        ));
        assert!(matches!(
            suggest(
                &input,
                0,
                &["nihao"],
                Limits {
                    max_edits: 3,
                    ..Limits::default()
                }
            ),
            Err(Error::InvalidLimits)
        ));
        assert!(matches!(
            suggest(&input, 0, &vec!["a"; 2049], Limits::default()),
            Err(Error::LexiconLimit)
        ));
    }
    #[test]
    fn publish_never_promotes_correction_and_retains_mixed_suffix() {
        let mut ime = ImeTransaction::new(SessionId(10));
        ime.enter_editor(
            PrivacyPolicy {
                field: FieldKind::Normal,
                allow_personalization: false,
            },
            Target::Verified,
        )
        .unwrap();
        ime.refresh(1..1, "用 nihso Docker🙂", "", "").unwrap();
        let ticket = ime.reserve_candidates(CandidateSource::Local).unwrap();
        let input = MixedInput::new(ime.snapshot().unwrap().raw().text()).unwrap();
        let result = suggest(&input, 2, &["nihao"], Limits::default()).unwrap();
        result.publish(&mut ime, ticket, CandidateId(100)).unwrap();
        let snapshot = ime.snapshot().unwrap();
        assert_eq!(snapshot.preferred().id(), CandidateId(0));
        assert_eq!(snapshot.preferred().text(), "用 nihso Docker🙂");
        assert_eq!(snapshot.candidates()[0].text(), "用 nihao");
        assert_eq!(snapshot.candidates()[0].consume_range(), 0..7);
        let ticket = ime.reserve_candidates(CandidateSource::Local).unwrap();
        let result = suggest(&input, 2, &["nihao"], Limits::default()).unwrap();
        ime.refresh(1..1, "manual", "", "").unwrap();
        assert_eq!(
            result.publish(&mut ime, ticket, CandidateId(100)),
            Err(PublishError::Input(Error::StaleInput))
        );
    }
    #[test]
    fn candidate_budget_and_same_text_stale_ticket_do_not_bypass_authorization() {
        let input = MixedInput::new("nihso").unwrap();
        let result = suggest(
            &input,
            0,
            &["nihao", "nihwo", "mihso", "nohso"],
            Limits {
                max_candidates: 1,
                ..Limits::default()
            },
        )
        .unwrap();
        assert_eq!(result.alternatives().len(), 1);
        assert!(result.stats().truncated);
        let mut ime = ImeTransaction::new(SessionId(10));
        ime.enter_editor(
            PrivacyPolicy {
                field: FieldKind::Normal,
                allow_personalization: false,
            },
            Target::Verified,
        )
        .unwrap();
        ime.refresh(1..1, "nihso", "", "").unwrap();
        let old = ime.reserve_candidates(CandidateSource::Local).unwrap();
        ime.refresh(1..1, "nihso", "", "").unwrap();
        let result = suggest(&input, 0, &["nihao"], Limits::default()).unwrap();
        assert_eq!(
            result.publish(&mut ime, old, CandidateId(1)),
            Err(PublishError::Transaction(
                crate::ime_transaction::Error::StaleScope
            ))
        );
        let ticket = ime.reserve_candidates(CandidateSource::Local).unwrap();
        let result = suggest(&input, 0, &["nihao"], Limits::default()).unwrap();
        assert_eq!(
            result.publish(&mut ime, ticket, CandidateId(0)),
            Err(PublishError::Input(Error::InvalidId))
        );
        for limits in [
            Limits {
                max_branches: 0,
                ..Limits::default()
            },
            Limits {
                max_candidates: 33,
                ..Limits::default()
            },
        ] {
            assert!(matches!(
                suggest(&input, 0, &["nihao"], limits),
                Err(Error::InvalidLimits)
            ));
        }
    }

    #[test]
    fn deterministic_side_channel_recall_and_clean_change_baseline() {
        let fixtures = [
            ("nihso", "nihao"),
            ("nohso", "nihao"),
            ("zhomg", "zhong"),
            ("pinyon", "pinyin"),
        ];
        let mut raw_hits = 0;
        let mut side_hits = 0;
        let mut clean_changes = 0;
        for n in 0..1000 {
            let (typo, target) = fixtures[n % fixtures.len()];
            raw_hits += usize::from(typo == target);
            let input = MixedInput::new(typo).unwrap();
            let result = suggest(&input, 0, &[target], Limits::default()).unwrap();
            side_hits += usize::from(result.alternatives().iter().any(|s| s == target));
            let input = MixedInput::new(target).unwrap();
            let result = suggest(&input, 0, &[target, typo], Limits::default()).unwrap();
            clean_changes +=
                usize::from(result.original() != target || !result.alternatives().is_empty());
        }
        assert_eq!((raw_hits, side_hits, clean_changes), (0, 1000, 0));
    }
}
