use super::{phonetic::Edge, *};
use crate::ime_compact_lm::CompactLm;
use std::{sync::Arc, time::Duration};

/// Independently parsed OLZHNG1 tables. Only add conditional evidence:
/// the lexical prior already accounts for unigram frequency.
#[derive(Default)]
pub struct Models {
    pub chars: Option<Arc<CompactLm>>,
    pub words: Option<Arc<CompactLm>>,
}
fn gain(model: &CompactLm, history: &[&str], token: &str) -> i64 {
    let (conditional, skipped) = model.score_token(history, token);
    evidence(model, token, history.len(), conditional, skipped)
}
fn evidence(model: &CompactLm, token: &str, len: usize, conditional: f32, skipped: u8) -> i64 {
    if usize::from(skipped) >= len {
        return 0;
    }
    let (prior, missing) = model.score_token(&[], token);
    if missing != 0 {
        return 0;
    }
    ((conditional - prior).clamp(-4., 8.) * WEIGHT as f32) as i64
}
fn prefix<'a>(req: &Request<'a>) -> &'a str {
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
const WEIGHT: i64 = 14;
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
impl Models {
    pub(super) fn end(&self, word: &str) -> i64 {
        self.words.as_ref().map_or(0, |m| gain(m, &[word], "</s>"))
    }
    pub(super) fn upper(&self, text: &str) -> i64 {
        8 * WEIGHT * PARTICLE_WEIGHT
            * (i64::from(self.words.is_some())
                + if self.chars.is_some() {
                    text.chars().count() as i64
                } else {
                    0
                })
    }
    pub(super) fn advance<'a>(
        &self,
        req: &Request<'_>,
        last: Option<(&str, Kind)>,
        context: [&'a str; 2],
        text: &'a str,
    ) -> (i64, [&'a str; 2]) {
        self.advance_from(last.map_or_else(|| prefix(req), |p| p.0), context, text)
    }
    fn advance_from<'a>(
        &self,
        previous: &str,
        mut context: [&'a str; 2],
        text: &'a str,
    ) -> (i64, [&'a str; 2]) {
        let mut score = particle_cost(previous, text);
        if let Some(m) = &self.words {
            // A shared OLZHNG1 table backs off one bit per missing order.
            // On single-character boundaries its fallback is the word bigram.
            if self.chars.as_ref().is_some_and(|c| Arc::ptr_eq(c, m))
                && previous == context[1]
                && text.chars().count() == 1
            {
                let hist = &context[usize::from(context[0].is_empty())..];
                let (value, skipped) = m.score_token(hist, text);
                let chars = evidence(m, text, hist.len(), value, skipped);
                let words = if hist.len() == 1 || (hist[0] != "<s>" && skipped == 0) {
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
            let trigram = !context[0].is_empty() && context[0] != "<s>" && context[1] == previous;
            let (value, skipped) = if trigram {
                m.score_token(&[context[0], context[1]], text)
            } else {
                m.score_token(&[], text)
            };
            let gain = if trigram && skipped == 0 {
                evidence(m, text, 2, value, skipped)
            } else {
                gain(m, &[previous], text)
            };
            score += weighted(previous, text, gain);
            // The chars pass below advances the same walk one character at a
            // time, so only a words-only table may store a word here.
            if self.chars.is_none() {
                context = [context[1], text];
            }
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

    fn model() -> Arc<CompactLm> {
        let header = serde_json::json!({"format":"OLZHNG1","version":1,"order":3,
            "vocabulary":["<unk>","我","的"],"counts":[2,2,1],
            "quantization_bits":8,"backoff_penalty_log2":1.0}).to_string();
        let mut bytes = b"OLZHNG1\0".to_vec();
        bytes.extend((header.len() as u32).to_le_bytes());
        bytes.extend(header.as_bytes());
        for (key, q) in [(1u64, 96), (2, 96), (1 << 21 | 2, 0), (2 << 21 | 1, 0),
            (1 << 42 | 2 << 21 | 1, 80)] {
            bytes.extend(key.to_le_bytes());
            bytes.push(q);
        }
        let key = ResourceKey { kind: "lm".into(), locale: "zh".into(),
            content_hash: "fixture".into(), format_version: 1 };
        Arc::new(CompactLm::parse(Arc::new(ResourceOwner::owned(key, bytes))).unwrap())
    }

    #[test]
    fn shared_matches_independent_particle_scores() {
        let m = model();
        let shared = Models { chars: Some(m.clone()), words: Some(m.clone()) };
        let split = Models { chars: Some(m), words: Some(model()) };
        for history in [["", "<s>"], ["", "我"], ["我", "的"], ["的", "我"], ["<s>", "的"]] {
            for text in ["的", "地", "得", "我"] {
                assert_eq!(shared.advance_from(history[1], history, text),
                    split.advance_from(history[1], history, text), "{history:?} {text}");
            }
        }
    }

    #[test]
    fn upper_bounds_particle_delta() {
        let m = model();
        for chars in [None, Some(m.clone())] {
            for words in [None, Some(m.clone()), Some(model())] {
                let models = Models { chars: chars.clone(), words };
                for history in [["", "我"], ["", "的"], ["我", "的"], ["的", "我"]] {
                    for text in ["的", "我", "我的", "的我", "地", "得"] {
                        let delta = models.advance_from(history[1], history, text).0;
                        assert!(delta <= models.upper(text), "{history:?} {text} {delta}");
                    }
                }
            }
        }
    }
}

// OLX counts are not probabilities. Charge a log partition per token so
// splitting one full-pinyin word into several single-character tokens cannot
// buy extra lexical evidence from high-frequency characters. The maximum
// single-token frequency prior is 100*ln(1e9) ~= 2072; a larger partition
// keeps a multi-syllable word edge ahead of a two-character split even when
// both characters are saturated at the frequency cap, and also prevents long
// all-single-character sentences from outscoring a real multi-character word.
const TOKEN_PARTITION: i64 = 3600;
pub(super) fn prior(edge: &Edge) -> i64 {
    (100.0 * f64::from(edge.frequency.min(1_000_000_000)).ln()) as i64 - TOKEN_PARTITION
        + i64::from(edge.initials) * super::phonetic::INITIAL_COST
        + edge.touch.unwrap_or(0)
        - 500 * i64::from(edge.completion)
}
pub(super) fn l1(req: &Request<'_>, last: Option<(&str, Kind)>, edge: &Edge) -> i64 {
    let policy = req.stamp.policy;
    let previous = last.map_or(req.previous, |(word, _)| word);
    let personal = if policy.permits(DataUse::Learning) && policy.permits(DataUse::Context) {
        (req.personal)(previous, &edge.word).clamp(-2000, 2000)
    } else {
        0
    };
    let switch = last.is_some_and(|(_, k)| (k == Kind::English) != (edge.source == Kind::English));
    let fragment = edge.source == Kind::English && last.is_some_and(|(_, k)| k == Kind::English);
    i64::from(personal) - 600 * i64::from(fragment) - 80 * i64::from(switch)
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
