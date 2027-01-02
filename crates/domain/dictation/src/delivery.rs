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
    uncertain: bool,
    pub(super) materials: Option<Vec<DeliveryPart>>,
    binding: Option<Binding>,
    fallback: Option<Reason>,
    previous: Option<EditReceipt>,
    consumed: Option<TargetReceipt>,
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
        self.matches(&now)
            .then_some(())
            .ok_or(Reason::TargetChanged)
    }
    fn matches(&self, other: &Self) -> bool {
        self.target == other.target && self.selected == other.selected && self.same_scene(other)
    }
    fn same_scene(&self, other: &Self) -> bool {
        self.scene.application == other.scene.application
            && self.scene.browser_domain == other.scene.browser_domain
            && self.scene.terminal == other.scene.terminal
    }
}

/// All later recordings that shared this exact insertion point. Their old
/// receipt is consumed even when obtaining a successor fails or is cancelled.
pub struct CaretHandoff<'a> {
    prior: &'a Binding,
    edit: EditReceipt,
    waiting: Vec<&'a mut Delivery>,
}
impl CaretHandoff<'_> {
    pub async fn attest(self, host: &Destination<'_>) {
        if !host.delivery.supports_continuation() {
            return;
        }
        let Ok(next) = host.delivery.continuation(self.edit).await else {
            return;
        };
        if next == self.prior.target {
            return;
        }
        let Ok(caret) = Binding::read(host).await else {
            return;
        };
        if caret.target != next || !caret.selected.is_empty() || !self.prior.same_scene(&caret) {
            return;
        }
        for delivery in self.waiting {
            let binding = delivery.binding.as_mut().expect("matched insertion point");
            binding.target = next;
            binding.selected.clear();
            delivery.fallback = None;
        }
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
    pub fn bound_target(&self) -> Option<TargetReceipt> {
        self.delivery.binding.as_ref().map(|binding| binding.target)
    }
    /// Route style and attribute history to the same captured target used for delivery.
    pub fn scene(&self) -> Option<&ForegroundScene> {
        self.delivery.binding.as_ref().map(|binding| &binding.scene)
    }

    /// Only the last confirmed write of a successfully completed recording
    /// can advance another recording. A partial or recovery edit cannot.
    pub fn handoff<'a>(
        &'a self,
        queued: impl Iterator<Item = &'a mut Self>,
    ) -> Option<CaretHandoff<'a>> {
        if self.end != Some(End::Delivered) || self.delivery.uncertain {
            return None;
        }
        let prior = self.delivery.binding.as_ref()?;
        let edit = self.delivery.previous?;
        if self.delivery.consumed != Some(prior.target) {
            return None;
        }
        let mut waiting = Vec::new();
        for later in queued {
            if later.session.0 <= self.session.0
                || later.activation.is_none()
                || later.attempted()
                || later.delivery.fallback.is_some()
            {
                continue;
            }
            let Some(bound) = &later.delivery.binding else {
                continue;
            };
            if bound.target == prior.target {
                later.delivery.fallback = Some(Reason::MissingContinuation);
                if bound.matches(prior) {
                    waiting.push(&mut later.delivery);
                }
            }
        }
        if waiting.is_empty() {
            return None;
        }
        Some(CaretHandoff {
            prior,
            edit,
            waiting,
        })
    }

    /// Confirm before including captured text in a polish request.
    pub async fn verified_context(&self, host: &Destination<'_>) -> Option<String> {
        if self.delivery.fallback.is_some() {
            return None;
        }
        let bound = self.delivery.binding.as_ref()?;
        bound.verify(host).await.ok()?;
        Some(bound.selected.clone())
    }
    pub fn restrict_to_clipboard(&mut self) {
        self.delivery.fallback = Some(Reason::Host(HostError::PermissionDenied));
    }
    /// A prefix may already be published. Never erase this session through
    /// Escape, Cancel, permission changes, or orderly shutdown.
    pub fn committed(&self) -> bool {
        self.delivery.uncertain || self.delivery.previous.is_some()
    }

    /// Stop issuing edits, preserving all completed text and any recoverable
    /// hypothesis. An uncertain receipt can never authorize another write.
    pub fn recover_delivery(&mut self) -> Option<DeliveryOutcome> {
        if !self.committed() {
            return None;
        }
        let outcome = if self.delivery.uncertain {
            DeliveryOutcome::OutcomeUnknown
        } else {
            DeliveryOutcome::Applied(self.delivery.previous?)
        };
        self.state = DictationState::DeliveryFinished {
            session: self.session,
            result: outcome,
        };
        if self.activation.is_some() {
            self.terminate(End::Undelivered)
        }
        Some(outcome)
    }
    pub fn attempted(&self) -> bool {
        !self.delivery.operations.is_empty()
    }
    /// Cursor following is opt-in and limited to a single completed dictation.
    /// It never overrides the continuation authority of a streamed edit.
    pub async fn follow_cursor(
        &mut self,
        id: SessionId,
        host: &Destination<'_>,
    ) -> Result<(), Error> {
        self.check(id)?;
        if !matches!(self.state, DictationState::Processing { .. })
            || !self.capture.empty()
            || !self.pipeline.ready()
            || self.attempted()
            || self.delivery.uncertain
        {
            return Err(Error::InvalidTransition);
        }
        match Binding::read(host).await {
            Ok(current) => {
                self.delivery.binding = Some(current);
                self.delivery.fallback = None
            }
            Err(error) => self.delivery.fallback = Some(Reason::Host(error)),
        }
        Ok(())
    }
    /// Bind only once at capture start. Failure arms clipboard-only delivery.
    pub async fn bind(&mut self, session: SessionId, host: &Destination<'_>) -> Result<(), Error> {
        self.check(session)?;
        // One hardware callback may contain both the voice onset and the
        // entire silence timeout. Capture its target before issuing any work.
        let voice_finished = self.activation == Some(Activation::Voice)
            && matches!(self.state, DictationState::Processing { .. })
            && !self.pipeline.started();
        if !(voice_finished || matches!(self.state, DictationState::Listening { .. }))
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
        self.flush_when(session, operation, host, || true).await
    }

    /// Ask for commit authority only at the first irreversible effect.
    /// An inconclusive write permanently disarms this session, but its
    /// remaining audio must still be transcribed for manual recovery.
    pub async fn flush_when(
        &mut self,
        session: SessionId,
        operation: OperationId,
        host: &Destination<'_>,
        authorize: impl FnOnce() -> bool,
    ) -> Result<Flush, Error> {
        self.check(session)?;
        if !matches!(self.state, DictationState::Processing { .. })
            || self.delivery.operations.contains(&operation)
        {
            return Err(Error::InvalidTransition);
        }
        let final_chunk = self.capture.empty() && self.pipeline.ready();
        if self.delivery.uncertain {
            if !final_chunk {
                return Ok(Flush::Deferred);
            }
            self.state = DictationState::DeliveryFinished {
                session,
                result: DeliveryOutcome::OutcomeUnknown,
            };
            self.terminate(End::Undelivered);
            return Ok(Flush::Uncertain);
        }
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
        if !authorize() {
            return Err(Error::Provider(
                openless_providers_contract::ProviderError::Cancelled,
            ));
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
            let outcome = if let Some(parts) = engine.delivery.materials.take() {
                host.delivery
                    .apply_materials(operation, target, session, parts)
                    .await
            } else {
                host.delivery.apply(operation, target, text.clone()).await
            };
            match outcome {
                Ok(DeliveryOutcome::Applied(edit)) => {
                    engine.delivery.written += text.len();
                    engine.delivery.previous = Some(edit);
                    engine.delivery.consumed = Some(target);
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
                Ok(DeliveryOutcome::OutcomeUnknown) => {
                    if !final_chunk {
                        engine.delivery.uncertain = true;
                        engine.state = processing;
                        guard.finished = true;
                    }
                    return Ok(Flush::Uncertain);
                }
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
