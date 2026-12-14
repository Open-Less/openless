use super::*;

impl Stamp {
    pub(super) fn new(
        ticket: &CandidateRequest,
        policy: PrivacyPolicy,
        lex: &impl Lexicon,
        mode: Mode,
        layers: ImeModelLayers,
    ) -> Self {
        Self {
            scope: ticket.scope(),
            revision: ticket.candidate_revision(),
            policy,
            generation: lex.generation(),
            mode,
            layers,
        }
    }
}

impl Reply {
    // Transaction offsets are Unicode scalars, not UTF-8 bytes or UTF-16 units.
    pub(super) fn publish(
        self,
        tx: &mut ImeTransaction,
        ticket: CandidateRequest,
        current: Stamp,
    ) -> Result<(), Reject> {
        if self.stamp != current
            || ticket.scope() != current.scope
            || ticket.candidate_revision() != current.revision
            || tx.policy() != current.policy
            || tx.snapshot().is_none_or(|s| s.raw().text() != self.raw)
            || matches!(
                tx.phase(),
                Phase::PendingCommit | Phase::HostWrite | Phase::OutcomeUnknown | Phase::Retryable
            )
        {
            return Err(Reject::Stale);
        }
        let candidates = self
            .choices
            .into_iter()
            .map(|c| {
                if c.bytes.start != 0 || c.bytes.is_empty() {
                    return Err(Reject::Input);
                }
                let prefix = self.raw.get(c.bytes).ok_or(Reject::Input)?;
                Ok(Candidate::new(c.id, c.text, 0..prefix.chars().count()))
            })
            .collect::<Result<_, _>>()?;
        tx.publish(ticket, candidates).map_err(|_| Reject::Stale)
    }
}
