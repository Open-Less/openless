use super::{phonetic::Edge, *};
use std::time::Duration;

// Fixed point natural logs. This is a local unigram/personal baseline, not
// an assumption about the vocabulary or calibration of the production LM.
pub(super) fn l1(req: &Request<'_>, last: Option<(&str, Kind)>, edge: &Edge) -> i64 {
    let policy = req.stamp.policy;
    let previous = last.map_or(req.previous, |(word, _)| word);
    let personal = if policy.permits(DataUse::Learning) && policy.permits(DataUse::Context) {
        (req.personal)(previous, &edge.word).clamp(-2000, 2000)
    } else {
        0
    };
    let switch = last.is_some_and(|(_, k)| (k == Kind::English) != (edge.source == Kind::English));
    (100.0 * f64::from(edge.frequency).ln()) as i64 - 1500
        + i64::from(personal)
        + edge.touch.unwrap_or(0)
        - 80 * i64::from(switch)
        - 500 * i64::from(edge.completion)
}

// Host worker interface only. A proposal never mutates a published snapshot.
impl Reply {
    // An opt-in local worker may claim the current composition only. It
    // receives no history and cannot turn this claim into a host write.
    pub(super) fn l3_claim(&self, current: Stamp) -> Option<&str> {
        (current == self.stamp && current.layers.l3_slm && current.policy.permits(DataUse::Context))
            .then_some(self.raw.as_str())
    }

    pub(super) fn l2_window(&self) -> &[Choice] {
        let n = if self.stamp.layers.l2_nnlm {
            self.choices.len().min(16)
        } else {
            0
        };
        &self.choices[..n]
    }
    pub(super) fn propose(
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
