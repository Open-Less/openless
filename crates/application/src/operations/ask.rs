//! A microphone capture and its conversation are different identities.
//! Resolve either one (or an admitted request) under the job registry lock,
//! before dismissal can be queued behind the work it is meant to stop.
use super::*;
use assist::VoiceTask;

#[derive(Clone, Copy)]
pub(crate) struct Dismiss {
    pub session: SessionId,
    pub capture: Option<SessionId>,
}
impl Dismiss {
    pub fn matches(self, id: SessionId) -> bool {
        self.session == id || self.capture == Some(id)
    }
}
pub(super) struct Turn {
    target: Dismiss,
    owner: Option<RequestId>,
    work: Job,
    closed: bool,
}

impl Active {
    pub(super) fn bind_ask(&mut self, job: &mut Job, command: &Command) {
        let turn = self.turn.as_mut();
        let mut target = match command {
            Command::Assist(
                AssistCommand::Ask { conversation, .. }
                | AssistCommand::StartVoice(VoiceTask::Ask { conversation, .. }),
            ) => {
                job.asks = true;
                job.followup = *conversation;
                if let Some(t) = turn
                    && t.closed
                    && job.followup == Some(t.target.session)
                {
                    job.cancel();
                }
                return;
            }
            Command::Assist(AssistCommand::StopVoice(id)) => {
                if let Some(t) = turn
                    && t.target.capture == Some(*id)
                {
                    job.asks = true;
                    job.followup = Some(t.target.session);
                    if t.closed {
                        job.cancel();
                    }
                }
                return;
            }
            Command::Assist(AssistCommand::Cancel(id)) => Some(*id),
            Command::CancelAsk(id) => {
                if let Some(t) = turn.as_ref()
                    && (t.owner == Some(*id) || t.work.request == Some(*id))
                {
                    Some(t.target.session)
                } else if let Some(pending) = self
                    .jobs
                    .values()
                    .find(|j| j.asks && j.request == Some(*id))
                {
                    pending.cancel();
                    pending.followup
                } else {
                    None
                }
            }
            _ => return,
        };
        if let Some(t) = turn
            && target.is_some_and(|id| t.target.matches(id))
        {
            t.closed = true;
            t.work.cancel();
            target = Some(t.target.session);
            job.dismiss = Some(t.target);
        }
        job.closing = target;
    }
}
impl Registry {
    pub(crate) fn begin_ask(
        &self,
        job: &Job,
        session: SessionId,
        capture: Option<SessionId>,
    ) -> ResultOf {
        let mut state = self.0.lock().unwrap();
        job.check()?;
        if state.jobs.values().any(|j| j.closing == Some(session))
            || state
                .turn
                .as_ref()
                .is_some_and(|t| t.closed && t.target.session == session)
        {
            return Err(OperationError::Cancelled);
        }
        state.turn = Some(Turn {
            target: Dismiss { session, capture },
            owner: job.request,
            work: job.clone(),
            closed: false,
        });
        Ok(())
    }
    pub(crate) fn processing_voice(&self, id: SessionId, job: &Job) {
        let mut state = self.0.lock().unwrap();
        if let Some(t) = &mut state.turn
            && t.target.capture == Some(id)
        {
            t.work = job.clone();
            if t.closed {
                job.cancel();
            }
        }
    }
    pub(crate) fn closed_ask(&self, id: SessionId) -> bool {
        self.0
            .lock()
            .unwrap()
            .turn
            .as_ref()
            .is_some_and(|t| t.closed && t.target.matches(id))
    }
}
