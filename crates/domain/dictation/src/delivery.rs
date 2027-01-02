use crate::{Destination, End, Engine, Error, Flush, Reason};
use openless_dictation_contract::*;
use openless_values::{OperationId, SessionId};

struct Binding {
    target: TargetReceipt,
    scene: ForegroundScene,
    selected: String,
}

#[derive(Default)]
pub(crate) struct Delivery {
    binding: Option<Binding>,
    fallback: Option<Reason>,
    previous: Option<EditReceipt>,
    pub written: usize,
    operations: Vec<OperationId>,
}

impl Binding {
    async fn read(host: &Destination<'_>) -> Result<Self, HostError> {
        let selection = host.document.selection().await?;
        let scene = host.context.scene(selection.target).await?;
        Ok(Self {
            target: selection.target,
            scene,
            selected: selection.text,
        })
    }
    async fn verify(&self, host: &Destination<'_>) -> Result<(), Reason> {
        let now = Binding::read(host).await.map_err(Reason::Host)?;
        if now.target != self.target
            || now.selected != self.selected
            || now.scene.application != self.scene.application
            || now.scene.browser_domain != self.scene.browser_domain
            || now.scene.terminal != self.scene.terminal
        {
            return Err(Reason::TargetChanged);
        }
        Ok(())
    }
}

// If the caller drops an in-flight mutation, prevent automatic replay even when
// the native endpoint finishes after the future was dropped.
struct InFlight<'a> {
    engine: &'a mut Engine,
    finished: bool,
}

impl Drop for InFlight<'_> {
    fn drop(&mut self) {
        if !self.finished {
            self.engine.state = DictationState::DeliveryFinished {
                session: self.engine.session,
                result: DeliveryOutcome::OutcomeUnknown,
            };
            self.engine.terminate(End::Undelivered);
        }
    }
}

impl Engine {
    /// Bind only once at capture start. Failure arms clipboard-only delivery.
    pub async fn bind(&mut self, session: SessionId, host: &Destination<'_>) -> Result<(), Error> {
        self.check(session)?;
        if !matches!(self.state, DictationState::Listening { .. })
            || self.delivery.binding.is_some()
            || self.delivery.fallback.is_some()
            || !self.capture.empty() && self.activation != Some(Activation::Voice)
        {
            return Err(Error::InvalidTransition);
        }
        match Binding::read(host).await {
            Ok(binding) => self.delivery.binding = Some(binding),
            Err(error) => self.delivery.fallback = Some(Reason::Host(error)),
        }
        Ok(())
    }

    /// Supply only a successor attested by the host for this exact edit. A
    /// current selection alone cannot establish that it follows the prior edit.
    /// Hosts without this evidence should call flush only when all work is done.
    pub fn continue_at(
        &mut self,
        session: SessionId,
        edit: EditReceipt,
        next: TargetReceipt,
    ) -> Result<(), Error> {
        self.check(session)?;
        let Some(binding) = self.delivery.binding.as_mut() else {
            return Err(Error::InvalidContinuation);
        };
        if self.delivery.previous != Some(edit)
            || binding.target == next
            || self.delivery.fallback != Some(Reason::MissingContinuation)
        {
            return Err(Error::InvalidContinuation);
        }
        binding.target = next;
        binding.selected.clear();
        self.delivery.fallback = None;
        Ok(())
    }

    /// Flush only committed output. Terminal targets never stream edits. No
    /// second mutation or clipboard write follows an ambiguous completion.
    pub async fn flush(
        &mut self,
        session: SessionId,
        operation: OperationId,
        host: &Destination<'_>,
    ) -> Result<Flush, Error> {
        self.check(session)?;
        if !matches!(self.state, DictationState::Processing { .. })
            || self.delivery.operations.contains(&operation)
        {
            return Err(Error::InvalidTransition);
        }
        let final_chunk = self.capture.empty() && self.pipeline.ready();
        let text = self.remaining().to_owned();
        if text.is_empty() {
            if !final_chunk {
                return Ok(Flush::Deferred);
            }
            if let Some(edit) = self.delivery.previous {
                self.state = DictationState::DeliveryFinished {
                    session,
                    result: DeliveryOutcome::Applied(edit),
                };
                self.terminate(End::Delivered);
                return Ok(Flush::Finished(edit));
            }
            self.terminate(End::Failed(Error::NoSpeech));
            return Err(Error::NoSpeech);
        }

        if self.delivery.fallback.is_none() {
            self.delivery.fallback = match &self.delivery.binding {
                None => Some(Reason::MissingTarget),
                Some(b) if b.scene.terminal && !final_chunk => return Ok(Flush::Deferred),
                Some(b) if b.scene.terminal && text.chars().any(char::is_control) => {
                    Some(Reason::UnsafeTerminal)
                }
                Some(b) => b.verify(host).await.err(),
            };
        }
        if self.delivery.fallback.is_some() && !final_chunk {
            return Ok(Flush::Deferred);
        }
        self.delivery.operations.push(operation);
        let processing = std::mem::replace(
            &mut self.state,
            DictationState::Delivering { session, operation },
        );
        let mut guard = InFlight {
            engine: self,
            finished: false,
        };
        let engine = &mut *guard.engine;
        if engine.delivery.fallback.is_none() {
            let target = engine.delivery.binding.as_ref().unwrap().target;
            match host.delivery.apply(operation, target, text.clone()).await {
                Ok(DeliveryOutcome::Applied(edit)) => {
                    engine.delivery.written += text.len();
                    engine.delivery.previous = Some(edit);
                    if final_chunk {
                        engine.state = DictationState::DeliveryFinished {
                            session,
                            result: DeliveryOutcome::Applied(edit),
                        };
                        engine.terminate(End::Delivered);
                        guard.finished = true;
                        return Ok(Flush::Finished(edit));
                    }
                    engine.delivery.fallback = Some(Reason::MissingContinuation);
                    engine.state = processing;
                    guard.finished = true;
                    return Ok(Flush::Inserted(edit));
                }
                Ok(DeliveryOutcome::OutcomeUnknown) => return Ok(Flush::Uncertain),
                Ok(DeliveryOutcome::TargetChanged) => {
                    engine.delivery.fallback = Some(Reason::TargetChanged)
                }
                Ok(DeliveryOutcome::DefinitelyUnapplied) => {
                    engine.delivery.fallback = Some(Reason::Refused)
                }
                Err(e) => engine.delivery.fallback = Some(Reason::Host(e)),
            }
        }
        if !final_chunk {
            engine.state = processing;
            guard.finished = true;
            return Ok(Flush::Deferred);
        }
        let reason = engine.delivery.fallback.unwrap();
        let outcome = match host.clipboard.copy(text).await {
            Ok(()) => {
                engine.delivery.written = engine.text().len();
                engine.state = DictationState::CopiedToClipboard(session);
                engine.terminate(End::Copied);
                Flush::Copied(reason)
            }
            Err(error) => {
                let result = if reason == Reason::TargetChanged {
                    DeliveryOutcome::TargetChanged
                } else {
                    DeliveryOutcome::DefinitelyUnapplied
                };
                engine.state = DictationState::DeliveryFinished { session, result };
                engine.terminate(End::Undelivered);
                Flush::CopyFailed(reason, error)
            }
        };
        guard.finished = true;
        Ok(outcome)
    }
}
