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
    if usize::from(skipped) >= history.len() {
        return 0;
    }
    let (prior, missing) = model.score_token(&[], token);
    if missing != 0 {
        return 0;
    }
    // Conservative interpolation (~1/7 of 100 ln 2 per bit): the two
    // tables can encode correlated evidence and may be out of domain.
    ((conditional - prior).clamp(-4., 8.) * 10.) as i64
}
impl Models {
    pub(super) fn rescore(&self, req: &Request<'_>, text: &str, words: &[&str]) -> i64 {
        let prefix = if req.stamp.policy.permits(DataUse::Context) {
            req.previous
        } else {
            ""
        };
        let mut score = 0;
        if let Some(m) = &self.words {
            let mut previous = if prefix.is_empty() { "<s>" } else { prefix };
            for &token in words {
                score += gain(m, &[previous], token);
                previous = token;
            }
        }
        if let Some(m) = &self.chars {
            let mut context = [""; 2];
            let mut n = 0;
            for (i, c) in prefix.char_indices().rev().take(2) {
                n += 1;
                context[2 - n] = &prefix[i..i + c.len_utf8()];
            }
            if n == 0 {
                context[1] = "<s>";
                n = 1;
            }
            for (i, c) in text.char_indices() {
                let token = &text[i..i + c.len_utf8()];
                score += gain(m, &context[2 - n..], token);
                context = [context[1], token];
                n = (n + 1).min(2);
            }
        }
        score
    }
}

// OLX counts are not probabilities. Charge a log partition per token
// (exp(21) observations); even a very frequent character costs a segment.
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
    (100.0 * f64::from(edge.frequency.min(1_000_000_000)).ln()) as i64
        - 2100
        - 600 * i64::from(fragment)
        + i64::from(personal)
        + edge.touch.unwrap_or(0)
        - 80 * i64::from(switch)
        - 500 * i64::from(edge.completion)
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
