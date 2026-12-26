//! Bounded sentence context predictions, explicit mixed-boundary spacing suggestions and
//! pinyin Viterbi segmentation. No decoder/model/network work or document mutation is hidden.
pub mod partial;
use crate::{
    ime_learning::{Class, EntryKey, LearningStore},
    ime_mixed::{Kind, MixedInput},
    ime_touch_tolerance::neighbors,
    ime_transaction::{DataUse, PrivacyPolicy},
};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NextWord {
    pub left: String,
    pub next: String,
    pub weight: u16,
}
#[derive(Serialize, Deserialize)]
pub struct Prediction {
    pub text: String,
    pub score: u32,
    pub context_scalars: usize,
    pub personal_count: usize,
}
#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpacingMode {
    Preserve,
    SuggestBoundary,
}
#[derive(Serialize, Deserialize)]
pub struct Spacing {
    pub text: String,
    pub prefix_space: bool,
    pub suffix_space: bool,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PinyinTerm {
    pub pinyin: String,
    pub text: String,
    pub weight: u16,
}
#[derive(Serialize, Deserialize)]
pub struct PinyinSegment {
    pub start: usize,
    pub end: usize,
    pub text: String,
}
#[derive(Serialize, Deserialize)]
pub struct SentenceSegmentation {
    pub raw: String,
    pub text: Option<String>,
    pub segments: Vec<PinyinSegment>,
    pub edits: u8,
    pub edges: u32,
    pub truncated: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    PrivacyDenied,
    Limit,
    InvalidDictionary,
    InvalidInput,
}
fn permitted(p: PrivacyPolicy) -> Result<(), Error> {
    if p.permits(DataUse::LocalCandidates) {
        Ok(())
    } else {
        Err(Error::PrivacyDenied)
    }
}
fn bounded(s: &str, n: usize) -> bool {
    s.chars().take(n + 1).count() <= n
}

pub fn predict(
    policy: PrivacyPolicy,
    before: &str,
    dictionary: &[NextWord],
    learning: &LearningStore,
    limit: usize,
) -> Result<Vec<Prediction>, Error> {
    permitted(policy)?;
    if !bounded(before, 128) || dictionary.len() > 1024 || !(1..=16).contains(&limit) {
        return Err(Error::Limit);
    }
    let lm = crate::ime_compact_lm::snapshot();
    let mut found = std::collections::BTreeMap::<String, (Prediction, u32)>::new();
    let context = MixedInput::new(before).map_err(|_| Error::InvalidInput)?;
    for entry in dictionary {
        if entry.left.is_empty()
            || entry.next.is_empty()
            || !bounded(&entry.left, 128)
            || !bounded(&entry.next, 128)
            || entry.weight == 0
        {
            return Err(Error::InvalidDictionary);
        }
        if !before.ends_with(&entry.left) {
            continue;
        }
        // Never match an arbitrary suffix inside a protected English/URL/version token.
        let start = before.chars().count() - entry.left.chars().count();
        if start != 0 && !context.is_consume_boundary(start) {
            continue;
        }
        let personal = if policy.permits(DataUse::Learning) {
            EntryKey::new(
                Class::Association,
                Some(entry.left.clone()),
                entry.next.clone(),
            )
            .map(|key| {
                learning
                    .decayed_frequency(&key, crate::ime_learning::unix_seconds())
                    .round() as usize
            })
            .unwrap_or(0)
            .min(64)
        } else {
            0
        };
        let lm_weight = lm.as_ref().map_or(0, |lm| {
            let (score, _, _) = lm.features(before, &entry.next);
            let mean = score / entry.next.chars().count().max(1) as f32;
            ((mean / std::f32::consts::LN_2 + 35.).clamp(0., 35.) * 2.) as u32
        });
        let evidence = u32::from(entry.weight) + personal as u32 * 16 + lm_weight;
        let score = evidence + entry.left.chars().count() as u32 * 8;
        let prediction = Prediction {
            text: entry.next.clone(),
            score,
            context_scalars: entry.left.chars().count(),
            personal_count: personal,
        };
        match found.get(&entry.next) {
            Some((old, old_evidence)) if old.score >= score && *old_evidence >= evidence => {}
            _ => {
                found.insert(entry.next.clone(), (prediction, evidence));
            }
        }
    }
    // Discard obvious low-score filler before ordering: a candidate needs both
    // a minimal absolute prediction score and minimal lexical/context evidence.
    const MIN_SCORE: u32 = 12;
    const MIN_EVIDENCE: u32 = 3;
    const RELATIVE_EVIDENCE_KEEP: u32 = 16;
    let mut out: Vec<_> = found.into_values().collect();
    let best_evidence = out.iter().map(|(_, evidence)| *evidence).max().unwrap_or(0);
    out.retain(|(prediction, evidence)| {
        prediction.score >= MIN_SCORE
            && *evidence >= MIN_EVIDENCE
            && evidence.saturating_mul(RELATIVE_EVIDENCE_KEEP) >= best_evidence
    });
    // Longer predictions lead, same length ordered by semantic/frequency score.
    out.sort_by(|(a, _), (b, _)| {
        b.text
            .chars()
            .count()
            .cmp(&a.text.chars().count())
            .then_with(|| b.score.cmp(&a.score))
            .then_with(|| a.text.cmp(&b.text))
    });
    out.truncate(limit);
    Ok(out.into_iter().map(|(prediction, _)| prediction).collect())
}
fn edge(s: &str, first: bool) -> Option<Kind> {
    let input = MixedInput::new(s).ok()?;
    if first {
        input.segments().first().map(|s| s.kind)
    } else {
        input.segments().last().map(|s| s.kind)
    }
}
fn separator(a: Option<Kind>, b: Option<Kind>) -> bool {
    matches!(
        (a, b),
        (Some(Kind::Cjk), Some(Kind::Word | Kind::NumberOrVersion))
            | (Some(Kind::Word | Kind::NumberOrVersion), Some(Kind::Cjk))
            | (Some(Kind::Word), Some(Kind::Word))
    )
}
/// SuggestBoundary is explicitly opt-in and changes only the INSERTION TEXT's edge spaces.
/// It never edits surrounding text or the interior of protected URL/version/emoji graphemes.
pub fn spacing(
    policy: PrivacyPolicy,
    before: &str,
    text: &str,
    after: &str,
    mode: SpacingMode,
) -> Result<Spacing, Error> {
    permitted(policy)?;
    if !bounded(before, 128) || !bounded(after, 128) || text.is_empty() || !bounded(text, 4094) {
        return Err(Error::Limit);
    }
    let enabled = matches!(mode, SpacingMode::SuggestBoundary);
    let prefix = enabled && separator(edge(before, false), edge(text, true));
    let suffix = enabled && separator(edge(text, false), edge(after, true));
    Ok(Spacing {
        text: format!(
            "{}{}{}",
            if prefix { " " } else { "" },
            text,
            if suffix { " " } else { "" }
        ),
        prefix_space: prefix,
        suffix_space: suffix,
    })
}
struct Path {
    score: i64,
    text: String,
    segments: Vec<PinyinSegment>,
}
/// Fixed word lengths, at most 0..2 distinct adjacent-key substitutions across the whole
/// sentence. No modification of uppercase, URL, digits, combining characters or mixed tokens.
/// Budget counts every term edge, successful or not. Exhaustion returns RAW ONLY, not a
/// misleading partial sentence. Missing-key search remains the separate touch/decoder path.
pub fn segment(
    policy: PrivacyPolicy,
    raw: &str,
    terms: &[PinyinTerm],
    max_edits: u8,
    budget: u32,
) -> Result<SentenceSegmentation, Error> {
    permitted(policy)?;
    if raw.is_empty() || raw.len() > 128 || !raw.bytes().all(|b| b.is_ascii_lowercase()) {
        return Err(Error::InvalidInput);
    }
    if terms.is_empty() || terms.len() > 512 || max_edits > 2 || !(1..=131072).contains(&budget) {
        return Err(Error::Limit);
    }
    let mut seen = std::collections::HashSet::new();
    for t in terms {
        if t.pinyin.is_empty()
            || t.pinyin.len() > 16
            || !t.pinyin.bytes().all(|b| b.is_ascii_lowercase())
            || t.text.is_empty()
            || !bounded(&t.text, 128)
            || t.weight == 0
            || !seen.insert(&t.pinyin)
        {
            return Err(Error::InvalidDictionary);
        }
    }
    let states = usize::from(max_edits) + 1;
    let mut dp: Vec<Vec<Option<Path>>> = (0..=raw.len())
        .map(|_| (0..states).map(|_| None).collect())
        .collect();
    dp[0][0] = Some(Path {
        score: 0,
        text: String::new(),
        segments: Vec::new(),
    });
    let mut edges = 0;
    for pos in 0..raw.len() {
        for edits in 0..states {
            if dp[pos][edits].is_none() {
                continue;
            }
            for term in terms {
                if edges == budget {
                    return Ok(SentenceSegmentation {
                        raw: raw.into(),
                        text: None,
                        segments: Vec::new(),
                        edits: 0,
                        edges,
                        truncated: true,
                    });
                }
                edges += 1;
                let end = pos + term.pinyin.len();
                if end > raw.len() {
                    continue;
                }
                let mut mismatch = 0;
                let mut legal = true;
                for (a, b) in raw.as_bytes()[pos..end].iter().zip(term.pinyin.bytes()) {
                    if *a != b {
                        if !neighbors(*a).contains(&b) {
                            legal = false;
                            break;
                        }
                        mismatch += 1
                    }
                }
                if !legal || edits + mismatch >= states {
                    continue;
                }
                let old = dp[pos][edits].as_ref().unwrap();
                if old.segments.len() >= 32
                    || old.text.chars().count() + term.text.chars().count() > 4096
                {
                    continue;
                }
                let score = old.score + i64::from(term.weight) * term.pinyin.len() as i64
                    - 1000 * mismatch as i64;
                if dp[end][edits + mismatch]
                    .as_ref()
                    .is_some_and(|p| p.score >= score)
                {
                    continue;
                }
                let text = format!("{}{}", old.text, term.text);
                let mut segments: Vec<_> = old
                    .segments
                    .iter()
                    .map(|s| PinyinSegment {
                        start: s.start,
                        end: s.end,
                        text: s.text.clone(),
                    })
                    .collect();
                segments.push(PinyinSegment {
                    start: pos,
                    end,
                    text: term.text.clone(),
                });
                dp[end][edits + mismatch] = Some(Path {
                    score,
                    text,
                    segments,
                });
            }
        }
    }
    let best = dp[raw.len()]
        .iter_mut()
        .enumerate()
        .filter_map(|(edits, p)| p.take().map(|p| (edits, p)))
        .max_by(|(ea, a), (eb, b)| a.score.cmp(&b.score).then(eb.cmp(ea)));
    match best {
        Some((edits, p)) => Ok(SentenceSegmentation {
            raw: raw.into(),
            text: Some(p.text),
            segments: p.segments,
            edits: edits as u8,
            edges,
            truncated: false,
        }),
        None => Ok(SentenceSegmentation {
            raw: raw.into(),
            text: None,
            segments: Vec::new(),
            edits: 0,
            edges,
            truncated: false,
        }),
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::ime_transaction::FieldKind;
    fn active_test_lock() -> std::sync::MutexGuard<'static, ()> {
        crate::ime_compact_lm::tests::ACTIVE_TEST_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    struct ActiveRestore(Option<crate::ime_compact_lm::ActiveModels>);

    impl ActiveRestore {
        fn take() -> Self {
            let mut active = crate::ime_compact_lm::active_guard();
            Self(active.take())
        }

        fn install_fixture() -> Self {
            let mut active = crate::ime_compact_lm::active_guard();
            Self(active.replace(crate::ime_compact_lm::ActiveModels::Legacy(
                std::sync::Arc::new(crate::ime_compact_lm::tests::composition_model()),
            )))
        }
    }

    impl Drop for ActiveRestore {
        fn drop(&mut self) {
            *crate::ime_compact_lm::active_guard() = self.0.take();
        }
    }

    fn predict_without_active(
        policy: PrivacyPolicy,
        before: &str,
        dictionary: &[NextWord],
        learning: &LearningStore,
        limit: usize,
    ) -> Result<Vec<Prediction>, Error> {
        let _lock = active_test_lock();
        let _restore = ActiveRestore::take();
        predict(policy, before, dictionary, learning, limit)
    }

    fn predict_with_active_fixture(
        policy: PrivacyPolicy,
        before: &str,
        dictionary: &[NextWord],
        learning: &LearningStore,
        limit: usize,
    ) -> Result<Vec<Prediction>, Error> {
        let _lock = active_test_lock();
        let _restore = ActiveRestore::install_fixture();
        predict(policy, before, dictionary, learning, limit)
    }
    fn p() -> PrivacyPolicy {
        PrivacyPolicy {
            field: FieldKind::Normal,
            allow_personalization: true,
        }
    }
    #[test]
    fn context_suffix_boundaries_and_privacy() {
        let store = LearningStore::new(1, 1).unwrap();
        let d = vec![
            NextWord {
                left: "用 Docker".into(),
                next: "部署".into(),
                weight: 10,
            },
            NextWord {
                left: "cker".into(),
                next: "错".into(),
                weight: 100,
            },
        ];
        let r = predict_without_active(p(), "用 Docker", &d, &store, 6).unwrap();
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].text, "部署");
        let private = PrivacyPolicy {
            field: FieldKind::Password,
            allow_personalization: true,
        };
        assert!(matches!(
            predict_without_active(private, "", &[], &store, 0),
            Err(Error::PrivacyDenied)
        ));
    }
    #[test]
    fn predictions_order_longest_first_then_score() {
        let store = LearningStore::new(1, 1).unwrap();
        let d = vec![
            NextWord {
                left: "用".into(),
                next: "科技".into(),
                weight: 10,
            },
            NextWord {
                left: "用".into(),
                next: "发展".into(),
                weight: 50,
            },
            NextWord {
                left: "用".into(),
                next: "技术产业".into(),
                weight: 10,
            },
            NextWord {
                left: "用".into(),
                next: "好".into(),
                weight: 10,
            },
            NextWord {
                left: "用".into(),
                next: "的".into(),
                weight: 1,
            },
        ];
        let r = predict_without_active(p(), "用", &d, &store, 8).unwrap();
        let texts: Vec<_> = r.iter().map(|x| x.text.as_str()).collect();
        assert!(texts.contains(&"技术产业"));
        assert!(texts.contains(&"发展"));
        assert!(texts.contains(&"好"));
        assert!(!texts.contains(&"的"));
        assert!(r
            .windows(2)
            .all(|pair| { pair[0].text.chars().count() >= pair[1].text.chars().count() }));
        // Same-length predictions remain ordered by semantic/frequency score.
        let development = r.iter().position(|item| item.text == "发展").unwrap();
        let technology = r.iter().position(|item| item.text == "科技").unwrap();
        assert!(r[development].score > r[technology].score);
    }
    #[test]
    fn predictions_keep_active_model_effect_isolated() {
        let store = LearningStore::new(1, 1).unwrap();
        let d = vec![NextWord {
            left: "甲乙".into(),
            next: "丙".into(),
            weight: 1,
        }];
        let without = predict_without_active(p(), "甲乙", &d, &store, 1).unwrap();
        assert!(without.is_empty());
        let with = predict_with_active_fixture(p(), "甲乙", &d, &store, 1).unwrap();
        assert_eq!(with.len(), 1);
        assert!(with[0].score > 12);
    }
    #[test]
    fn prediction_personal_weight_requires_confirmed_sample_and_current_permission() {
        use crate::ime_transaction::{
            Candidate, CandidateId, CandidateSource, Dispatch, ImeTransaction, SessionId, Target,
            WriteResult,
        };
        let mut t = ImeTransaction::new(SessionId(8));
        t.enter_editor(p(), Target::Verified).unwrap();
        t.refresh(0..0, "bushu", "", "").unwrap();
        let request = t.reserve_candidates(CandidateSource::Local).unwrap();
        t.publish(
            request,
            vec![Candidate::new(CandidateId(1), "部署".into(), 0..5)],
        )
        .unwrap();
        let lock = t
            .preferred_press(t.snapshot().unwrap().candidate_revision())
            .unwrap();
        t.pending_commit(lock).unwrap();
        let Dispatch::Write(w) = t
            .host_write(t.scope(), t.replace_anchor(), Target::Verified)
            .unwrap()
        else {
            panic!()
        };
        t.ack(w.token, WriteResult::Applied).unwrap();
        let mut learning = LearningStore::new(1, 1).unwrap();
        learning
            .record(
                t.take_learning().unwrap(),
                &t,
                crate::ime_learning::Semantics::Association {
                    previous: "用 Docker".into(),
                },
            )
            .unwrap();
        let d = vec![NextWord {
            left: "用 Docker".into(),
            next: "部署".into(),
            weight: 10,
        }];
        assert_eq!(
            predict_without_active(p(), "用 Docker", &d, &learning, 1).unwrap()[0].personal_count,
            1
        );
        let no_personal = PrivacyPolicy {
            field: FieldKind::Normal,
            allow_personalization: false,
        };
        assert_eq!(
            predict_without_active(no_personal, "用 Docker", &d, &learning, 1).unwrap()[0]
                .personal_count,
            0
        );
    }
    #[test]
    fn mixed_spacing_is_explicit_lossless_and_grapheme_safe() {
        assert_eq!(
            spacing(p(), "用", "Docker", "部署", SpacingMode::Preserve)
                .unwrap()
                .text,
            "Docker"
        );
        assert_eq!(
            spacing(p(), "用", "Docker", "部署", SpacingMode::SuggestBoundary)
                .unwrap()
                .text,
            " Docker "
        );
        assert_eq!(
            spacing(p(), "更新", "v2.0.4", "版本", SpacingMode::SuggestBoundary)
                .unwrap()
                .text,
            " v2.0.4 "
        );
        for text in ["https://a.io/x", "👩🏽‍💻", "，", "e\u{301}"] {
            let r = spacing(p(), "", text, "", SpacingMode::SuggestBoundary).unwrap();
            assert_eq!(r.text, text);
        }
    }
    #[test]
    fn long_pinyin_bounded_viterbi_and_raw_escape() {
        let d = vec![
            PinyinTerm {
                pinyin: "ni".into(),
                text: "你".into(),
                weight: 100,
            },
            PinyinTerm {
                pinyin: "hao".into(),
                text: "好".into(),
                weight: 100,
            },
        ];
        assert_eq!(
            segment(p(), "nihao", &d, 0, 100).unwrap().text.as_deref(),
            Some("你好")
        );
        let corrected = segment(p(), "nihso", &d, 1, 100).unwrap();
        assert_eq!(corrected.text.as_deref(), Some("你好"));
        assert_eq!(corrected.edits, 1);
        assert_eq!(corrected.raw, "nihso");
        assert!(segment(p(), "nihso", &d, 0, 100).unwrap().text.is_none());
        let bounded = segment(p(), "nihao", &d, 2, 1).unwrap();
        assert!(bounded.truncated);
        assert!(bounded.text.is_none());
        for s in ["Docker", "v2.0.4", "👩🏽‍💻", "e\u{301}"] {
            assert!(segment(p(), s, &d, 2, 100).is_err())
        }
        for _ in 0..1000 {
            assert_eq!(
                segment(p(), "nihaonihao", &d, 1, 1000)
                    .unwrap()
                    .text
                    .as_deref(),
                Some("你好你好")
            );
        }
    }
}
