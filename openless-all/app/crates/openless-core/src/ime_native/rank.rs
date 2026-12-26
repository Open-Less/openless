use super::{phonetic::Edge, *};
use crate::ime_compact_lm::CompactLm;
use std::{sync::Arc, time::Duration};

/// Independently parsed OLZHNG1 tables. Only add conditional evidence:
/// the lexical prior already accounts for unigram frequency.
#[derive(Clone, Default)]
pub struct Models {
    pub chars: Option<Arc<CompactLm>>,
    pub words: Option<Arc<CompactLm>>,
}
fn gain(model: &CompactLm, history: &[&str], token: &str) -> i64 {
    let (conditional, skipped) = model.score_token(history, token);
    evidence(model, token, history.len(), conditional, skipped)
}
fn evidence(model: &CompactLm, token: &str, len: usize, conditional: f32, skipped: u8) -> i64 {
    let (prior, missing) = model.score_token(&[], token);
    evidence_with_prior(len, conditional, skipped, prior, missing)
}
/// Same as `evidence`, but the caller reuses an unigram it already needed
/// for this token (lattice's lexical prior). Identical arithmetic; only the
/// redundant unigram lookup is skipped.
fn evidence_with_prior(
    len: usize,
    conditional: f32,
    skipped: u8,
    prior: f32,
    missing: u8,
) -> i64 {
    if usize::from(skipped) >= len {
        return 0;
    }
    if missing != 0 {
        return 0;
    }
    ((conditional - prior).clamp(-4., 8.) * WEIGHT as f32) as i64
}
pub(super) fn prefix<'a>(req: &Request<'a>) -> &'a str {
    if req.stamp.policy.permits(DataUse::Context) && !req.previous.is_empty() {
        req.previous
    } else {
        "<s>"
    }
}
pub(super) fn history<'a>(req: &Request<'a>) -> [&'a str; 2] {
    let p = prefix(req);
    let mut ctx = ["", "<s>"];
    if p != "<s>" {
        for (slot, (i, c)) in ctx.iter_mut().rev().zip(p.char_indices().rev()) {
            *slot = &p[i..i + c.len_utf8()];
        }
    }
    ctx
}
// OLZHNG1 is in bits; count priors are 100 * ln(count). Give each
// (potentially correlated) model about half a log unit per bit.
const WEIGHT: i64 = 34;
// 的/地/得 carry structure, not content: the conditional window is exactly
// what disambiguates them, so their evidence (and the evidence of the token
// next to them) is weighted above ordinary content tokens.
const PARTICLE_WEIGHT: i64 = 2;
fn particle(token: &str) -> bool {
    matches!(token, "的" | "地" | "得")
}
fn weighted(previous: &str, token: &str, gain: i64) -> i64 {
    if particle(token) || particle(previous) {
        gain * PARTICLE_WEIGHT
    } else {
        gain
    }
}
// Hard, model-free cases: a particle never opens a sentence and never repeats
// another particle. Everything else stays with the 2/3-gram evidence.
fn particle_cost(previous: &str, text: &str) -> i64 {
    if !particle(text) {
        return 0;
    }
    if previous.is_empty() || previous == "<s>" {
        return -400;
    }
    if previous
        .chars()
        .next_back()
        .is_some_and(|c| matches!(c, '的' | '地' | '得'))
    {
        return -700;
    }
    0
}
fn unweighted_han(edge: &Edge) -> bool {
    let mut text = edge.word.chars();
    edge.frequency == 1
        && edge.source == Kind::Pinyin
        && matches!(text.next(), Some('\u{3400}'..='\u{9fff}'))
        && text.next().is_none()
}

impl Models {
    /// Conditional character evidence for an existing candidate, capped at eight bits.
    /// This never participates in recall, beam pruning, or candidate identity.
    pub(super) fn bounded_char_score(&self, text: &str) -> i64 {
        let Some(model) = &self.chars else { return 0 };
        let mut context = ["", "<s>"];
        let mut n = 1usize;
        let mut score = 0i64;
        for (i, ch) in text.char_indices() {
            let token = &text[i..i + ch.len_utf8()];
            let before = context[2 - n];
            score = score.saturating_add(weighted(
                before,
                token,
                gain(model, &context[2 - n..], token),
            ));
            context = [context[1], token];
            n = (n + 1).min(2);
        }
        score.clamp(-8 * WEIGHT, 8 * WEIGHT)
    }

    /// The mobile character table supplies readings, but its count of one
    /// carries no frequency information. Recover only that missing prior:
    /// conditional evidence below already subtracts the unigram score.
    /// Lexical prior plus, for unweighted-Han edges, the `(unigram, missing)`
    /// pair this call already computed, so `advance_edge` need not look the
    /// unigram up again. Floor is computed once, like `lexical_prior`.
    pub(super) fn lexical_prior_scored(&self) -> impl Fn(&Edge) -> (i64, Option<(f32, u8)>) + '_ {
        let chars = self.chars.as_ref().map(|model| {
            let (unknown, _) = model.score_token(&[], "<unk>");
            (model, unknown.max(-22.0))
        });
        move |edge| {
            let base = prior(edge);
            let Some((model, floor)) = chars else {
                return (base, None);
            };
            if !unweighted_han(edge) {
                return (base, None);
            }
            let (unigram, missing) = model.score_token(&[], &edge.word);
            (
                base + ((unigram - floor).clamp(0.0, 14.0) * std::f32::consts::LN_2 * 100.0) as i64,
                Some((unigram, missing)),
            )
        }
    }

    pub(super) fn lexical_prior(&self) -> impl Fn(&Edge) -> i64 + '_ {
        let chars = self.chars.as_ref().map(|model| {
            // Unknown tokens share ID zero. Never boost them, even when the
            // model has a high unknown probability or no unknown record.
            let (unknown, _) = model.score_token(&[], "<unk>");
            (model, unknown.max(-22.0))
        });
        move |edge| {
            let base = prior(edge);
            let Some((model, floor)) = chars else {
                return base;
            };
            if !unweighted_han(edge) {
                return base;
            }
            let (unigram, _) = model.score_token(&[], &edge.word);
            // Convert log2 odds to OLX's 100 * ln(count), capping imputed
            // counts at 2^14 so they cannot swamp frequent dictionary words.
            base + ((unigram - floor).clamp(0.0, 14.0) * std::f32::consts::LN_2 * 100.0) as i64
        }
    }

    pub(super) fn end(&self, word: &str) -> i64 {
        self.words.as_ref().map_or(0, |m| gain(m, &[word], "</s>"))
    }
    pub(super) fn upper(&self, text: &str) -> i64 {
        8 * WEIGHT
            * PARTICLE_WEIGHT
            * (i64::from(self.words.is_some())
                + if self.chars.is_some() {
                    text.chars().count() as i64
                } else {
                    0
                })
    }
    #[cfg(test)]
    fn advance_edge<'a>(
        &self,
        words: [&str; 2],
        context: [&'a str; 2],
        edge: &'a Edge,
    ) -> (i64, [&'a str; 2]) {
        self.advance_edge_scored(words, context, edge, None)
    }

    pub(super) fn advance_edge_scored<'a>(
        &self,
        words: [&str; 2],
        context: [&'a str; 2],
        edge: &'a Edge,
        unigram: Option<(f32, u8)>,
    ) -> (i64, [&'a str; 2]) {
        // A matched trigram can offset the model's own imputed unigram at
        // the same scale (~69 units per bit). Keep the conservative weight
        // for shorter histories and backoffs, especially in sparse contexts.
        if let (Some(m), None) = (&self.chars, &self.words) {
            if !matches!(context[0], "" | "<s>") && unweighted_han(edge) {
                let (value, skipped) = m.score_token(&context, &edge.word);
                let gain = match unigram {
                    Some((prior, missing)) => evidence_with_prior(
                        context.len(),
                        value,
                        skipped,
                        prior,
                        missing,
                    ),
                    None => evidence(m, &edge.word, context.len(), value, skipped),
                };
                let delta = if skipped == 0 {
                    2 * gain
                } else {
                    weighted(context[0], &edge.word, gain)
                };
                return (
                    particle_cost(words[1], &edge.word) + delta,
                    [context[1], &edge.word],
                );
            }
        }
        self.advance_from(words, context, &edge.word)
    }

    fn advance_from<'a>(
        &self,
        words: [&str; 2],
        mut context: [&'a str; 2],
        text: &'a str,
    ) -> (i64, [&'a str; 2]) {
        let previous = words[1];
        let mut score = particle_cost(previous, text);
        if let Some(m) = &self.words {
            // Share the lookup only when both tokenizations actually agree.
            if self.chars.as_ref().is_some_and(|c| Arc::ptr_eq(c, m))
                && words == context
                && text.chars().count() == 1
            {
                let hist = &context[usize::from(context[0].is_empty())..];
                let (value, skipped) = m.score_token(hist, text);
                let chars = evidence(m, text, hist.len(), value, skipped);
                let words = if hist.len() == 1 || skipped == 0 {
                    chars
                } else {
                    gain(m, &[previous], text)
                };
                score += weighted(hist[0], text, chars) + weighted(previous, text, words);
                return (score, [context[1], text]);
            }
            // Use the widest available order: a word trigram when both history
            // slots are filled, otherwise the bigram. Summing both would count
            // the same observation twice.
            let word_gain = if words[0].is_empty() {
                gain(m, &[previous], text)
            } else {
                let (value, skipped) = m.score_token(&words, text);
                if skipped == 0 {
                    evidence(m, text, 2, value, skipped)
                } else {
                    gain(m, &[previous], text)
                }
            };
            score += weighted(previous, text, word_gain);
        }
        if let Some(m) = &self.chars {
            let mut n = if context[0].is_empty() { 1 } else { 2 };
            for (i, c) in text.char_indices() {
                let token = &text[i..i + c.len_utf8()];
                let before = context[2 - n];
                score += weighted(before, token, gain(m, &context[2 - n..], token));
                context = [context[1], token];
                n = (n + 1).min(2);
            }
        }
        (score, context)
    }
}

#[cfg(test)]
mod particle_tests {
    use super::*;
    use crate::ime_resources::{ResourceKey, ResourceOwner};

    pub(super) fn model() -> Arc<CompactLm> {
        let header = serde_json::json!({"format":"OLZHNG1","version":1,"order":3,
            "vocabulary":["<unk>","我","的"],"counts":[2,2,1],
            "quantization_bits":8,"backoff_penalty_log2":1.0})
        .to_string();
        let mut bytes = b"OLZHNG1\0".to_vec();
        bytes.extend((header.len() as u32).to_le_bytes());
        bytes.extend(header.as_bytes());
        for (key, q) in [
            (1u64, 96),
            (2, 96),
            (1 << 21 | 2, 0),
            (2 << 21 | 1, 0),
            (1 << 42 | 2 << 21 | 1, 80),
        ] {
            bytes.extend(key.to_le_bytes());
            bytes.push(q);
        }
        let key = ResourceKey {
            kind: "lm".into(),
            locale: "zh".into(),
            content_hash: "fixture".into(),
            format_version: 1,
        };
        Arc::new(CompactLm::parse(Arc::new(ResourceOwner::owned(key, bytes))).unwrap())
    }

    #[test]
    fn shared_matches_independent_particle_scores() {
        let m = model();
        let shared = Models {
            chars: Some(m.clone()),
            words: Some(m.clone()),
        };
        let split = Models {
            chars: Some(m),
            words: Some(model()),
        };
        for history in [
            ["", "<s>"],
            ["", "我"],
            ["我", "的"],
            ["的", "我"],
            ["<s>", "的"],
        ] {
            for text in ["的", "地", "得", "我"] {
                assert_eq!(
                    shared.advance_from(history, history, text),
                    split.advance_from(history, history, text),
                    "{history:?} {text}"
                );
            }
        }
    }

    #[test]
    fn word_trigram_is_independent_of_character_history() {
        let m = model();
        let models = Models {
            chars: Some(m.clone()),
            words: Some(m),
        };
        let chars = ["别", "的"];
        let trigram = models.advance_from(["我", "的"], chars, "我").0;
        let bigram = models.advance_from(["", "的"], chars, "我").0;
        assert_eq!(bigram - trigram, 6 * WEIGHT * PARTICLE_WEIGHT);
    }

    #[test]
    fn upper_bounds_particle_delta() {
        let m = model();
        for chars in [None, Some(m.clone())] {
            for words in [None, Some(m.clone()), Some(model())] {
                let models = Models {
                    chars: chars.clone(),
                    words,
                };
                for history in [["", "我"], ["", "的"], ["我", "的"], ["的", "我"]] {
                    for text in ["的", "我", "我的", "的我", "地", "得"] {
                        let delta = models.advance_from(history, history, text).0;
                        assert!(delta <= models.upper(text), "{history:?} {text} {delta}");
                    }
                }
            }
        }
    }
}

// Keep the per-token partition cost below the useful LM range while making
// two highly frequent single-character edges lose to a common multi-character
// token. The logarithmic lexical scale is 100 * ln(count), with saturation
// compression above 1e6. A 1800-unit split cost leaves ordinary frequency
// differences visible and keeps low-frequency phrase evidence competitive.
const TOKEN_PARTITION: i64 = 2000;
pub(super) fn prior(edge: &Edge) -> i64 {
    let count = edge.frequency.clamp(1, 1_000_000_000);
    let log = (100.0 * f64::from(count).ln()) as i64;
    let lexical = log - (log - 1381).max(0) * 3 / 4;
    lexical - TOKEN_PARTITION
        + i64::from(edge.initials) * super::phonetic::INITIAL_COST
        + edge.touch.unwrap_or(0)
        - 500 * i64::from(edge.completion)
}
pub(super) fn l1(req: &Request<'_>, last: Option<(&str, Kind)>, edge: &Edge) -> i64 {
    let policy = req.stamp.policy;
    let previous = last.map_or(req.previous, |(word, _)| word);
    let personal = if policy.permits(DataUse::Learning) && policy.permits(DataUse::Context) {
        // A learned token must not pay for an extra split by itself.
        (req.personal)(previous, &edge.word).clamp(-2000, 600)
    } else {
        0
    };
    let switch = last.is_some_and(|(_, k)| (k == Kind::English) != (edge.source == Kind::English));
    let fragment = edge.source == Kind::English && last.is_some_and(|(_, k)| k == Kind::English);
    i64::from(personal) - 600 * i64::from(fragment) - 80 * i64::from(switch)
}

#[cfg(test)]
mod scale_tests {
    use super::*;

    fn edge(word: &str, frequency: u32) -> Edge {
        Edge {
            end: 0,
            word: word.into(),
            source: Kind::Pinyin,
            frequency,
            touch: None,
            completion: false,
            first_end: 0,
            initials: 0,
            tier: super::super::phonetic::EXACT,
            spatial: false,
        }
    }

    #[test]
    fn conditional_evidence_offsets_only_imputed_character_priors() {
        let models = Models {
            chars: Some(super::particle_tests::model()),
            words: None,
        };
        let history = ["我", "的"];
        let hit = edge("我", 1);
        let miss = edge("我", 1);
        let (score, next) = models.advance_edge(history, history, &hit);
        assert_eq!(next, ["的", "我"]);
        assert_eq!(score, 4 * WEIGHT);
        assert_eq!(models.advance_edge(["我", "我"], ["我", "我"], &miss).0, 0);
        assert_eq!(
            models.advance_edge(history, history, &edge("我", 2)).0,
            2 * WEIGHT
        );
        assert_eq!(Models::default().advance_edge(history, history, &miss).0, 0);
    }

    #[test]
    fn only_unweighted_pinyin_characters_get_a_unigram_prior() {
        let models = Models {
            chars: Some(super::particle_tests::model()),
            words: None,
        };
        let score = models.lexical_prior();
        let single = edge("我", 1);
        assert!(score(&single) > prior(&single));
        assert_eq!(Models::default().lexical_prior()(&single), prior(&single));
        let mut domain = edge("我", 1);
        domain.source = Kind::Domain;
        for unchanged in [edge("我", 2), edge("我的", 1), edge("龘", 1), domain] {
            assert_eq!(score(&unchanged), prior(&unchanged));
        }
    }

    #[test]
    fn frequent_multi_character_word_beats_two_saturated_singletons() {
        let split = prior(&edge("是", 200_000_000)) + prior(&edge("件", 200_000_000));
        let phrase = prior(&edge("时间", 100_000));
        assert!(phrase > split, "phrase={phrase}, split={split}");
    }

    #[test]
    fn natural_short_combination_beats_rare_long_word() {
        let combination = prior(&edge("西", 100_000)) + prior(&edge("安", 80_000));
        let rare_long = prior(&edge("西安地名", 1));
        assert!(
            combination > rare_long,
            "combination={combination}, rare={rare_long}"
        );
    }

    #[test]
    fn personal_and_lm_gains_remain_bounded_and_comparable() {
        // A single LM observation is clamped to +8 log2 bits, weighted at
        // 34 score units per bit. Personal +600 is therefore about two
        // strongest LM observations, while its -2000 floor cannot silently
        // erase a high-frequency lexical advantage across many tokens.
        let maximum_lm_gain = (8.0 * WEIGHT as f32) as i64;
        assert_eq!(maximum_lm_gain, 272);
        assert!(600i64 <= maximum_lm_gain * 3);
        assert!(-2000i64 >= -TOKEN_PARTITION - maximum_lm_gain * 2);
    }
}

// Host worker interface only. A proposal never mutates a published snapshot.
impl Reply {
    // An opt-in local worker may claim the current composition only. It
    // receives no history and cannot turn this claim into a host write.
    pub fn l3_claim(&self, current: Stamp) -> Option<&str> {
        (current == self.stamp && current.layers.l3_slm && current.policy.permits(DataUse::Context))
            .then_some(self.raw.as_str())
    }

    pub fn l2_window(&self) -> &[Choice] {
        let n = if self.stamp.layers.l2_nnlm {
            self.choices
                .iter()
                .take(16)
                .take_while(|c| c.source != Kind::Cjk)
                .count()
        } else {
            0
        };
        &self.choices[..n]
    }
    pub fn propose(
        &self,
        stamp: Stamp,
        elapsed: Duration,
        scores: &[(CandidateId, i32)],
    ) -> Option<Vec<Choice>> {
        let window = self.l2_window();
        if stamp != self.stamp
            || elapsed > Duration::from_millis(20)
            || window.is_empty()
            || scores.len() != window.len()
            || !window.iter().zip(scores).all(|(c, s)| c.id == s.0)
        {
            return None;
        }
        let mut proposal = self.choices.clone();
        for (choice, (_, score)) in proposal.iter_mut().zip(scores) {
            choice.score += i64::from(*score);
        }
        proposal[..window.len()].sort_by_key(|c| {
            (
                std::cmp::Reverse(c.bytes.end),
                c.completion,
                std::cmp::Reverse(c.score),
            )
        });
        Some(proposal)
    }
}
