//! Each stopped session keeps its own engine, requests and stop receipt.
//! Only the head of the queue can commit a delivery.
use super::*;
impl Processor {
    pub(super) fn new(core: Arc<Core>, engine: Engine) -> Self {
        Self {
            core,
            engine,
            settings: None,
            session: None,
            inference: None,
            live: None,
            stopping: None,
            recover_by: None,
        }
    }
    pub(super) fn ready_to_finish(&self) -> bool {
        self.stopping.is_some()
            && self.inference.is_none()
            && self.session.as_ref().is_some_and(|s| !s.entry.writing())
    }
    fn waiting_engine(&mut self) -> Option<&mut Engine> {
        let session = self.session.as_ref()?;
        if !session.overlapping
            || session.blocked_by.is_some()
            || session.binding.as_ref()?.expired()
            || self
                .stopping
                .as_ref()
                .is_some_and(|s| s.job.check().is_err())
        {
            return None;
        }
        Some(&mut self.engine)
    }
    pub(super) async fn drive(
        &mut self,
        id: SessionId,
        processing: bool,
        oldest: bool,
    ) -> ResultOf<bool> {
        if self.session.as_ref().is_some_and(|s| s.entry.writing()) {
            return Ok(false);
        }
        self.pump_live(processing)?;
        if self.inference.is_none() {
            self.pull().await?;
            if self.inference.is_none() {
                self.pump_live(processing)?;
            }
        }
        if processing
            && oldest
            && !self
                .session
                .as_ref()
                .is_some_and(|s| s.overlapping || s.has_materials())
            && self.recover_by.is_none()
            && !*self.core.shutdown.borrow()
            && self.inference.is_some()
            && !self.engine.remaining().is_empty()
            && self
                .settings
                .as_ref()
                .is_some_and(|p| p.capture.streaming_insert && !p.capture.insertion.at_cursor)
            && self
                .session
                .as_ref()
                .is_some_and(|s| matches!(s.purpose, Purpose::Deliver))
            && self.core.ports.dictation.delivery.supports_continuation()
        {
            self.stream_part(id).await?;
        }
        if oldest && processing && self.inference.is_none() {
            let stop = self.stopping.as_ref().unwrap().job.clone();
            stop.check()?;
            self.finish(&stop, id).await?;
            return Ok(true);
        }
        Ok(false)
    }
    // Once an edit may have landed, cancellation retires all further writes.
    // Give in-flight inference a bounded chance to complete the recovery text.
    pub(super) fn retire_edits(&mut self) {
        self.recover_by.get_or_insert_with(|| {
            MonotonicTick(
                self.core
                    .ports
                    .lifecycle
                    .clock
                    .monotonic()
                    .0
                    .saturating_add(10_000_000_000),
            )
        });
    }
    pub(super) fn resolve(&mut self, outcome: ResultOf) {
        self.recover_by = None;
        if let Some(Stop {
            result: Some(reply),
            ..
        }) = self.stopping.take()
        {
            let _ = reply.send(outcome);
        } else if let Err(error) = outcome
            && error != OperationError::Cancelled
        {
            self.core.events.emit(EventPayload::OperationFailed {
                operation: self.core.id(),
                error,
            });
        }
    }
}

pub(super) enum Resume {
    Progress(Result<Reply, ProviderError>),
    Ready,
    Cancel,
    Timeout,
}
type Pending = std::collections::VecDeque<Processor>;

pub(super) async fn next_pending(queue: &mut Pending) -> (usize, Resume) {
    if queue.is_empty() {
        return pending().await;
    }
    let tasks = queue.iter_mut().enumerate().map(|(index, p)| {
        Box::pin(async move {
            let timeout = async {
                if let Some(at) = p.recover_by {
                    p.core.ports.lifecycle.clock.sleep_until(at).await;
                } else {
                    pending().await
                }
            };
            let ready = index == 0 && p.ready_to_finish();
            let next = tokio::select! {
                biased;
                _ = cancelled(&p.stopping) => Resume::Cancel,
                _ = timeout => Resume::Timeout,
                _ = room(&mut p.session) => Resume::Ready,
                result = complete(&mut p.inference) => Resume::Progress(result),
                _ = std::future::ready(()),if ready => Resume::Ready,
            };
            (index, next)
        })
    });
    futures_util::future::select_all(tasks).await.0
}

impl Speech {
    pub(super) fn can_overlap(&self) -> bool {
        self.active
            .session
            .as_ref()
            .is_some_and(|s| matches!(s.purpose, Purpose::Deliver))
            && matches!(
                self.active.engine.state(),
                DictationState::Processing { .. }
            )
    }
    pub(super) fn park(&mut self) -> ResultOf {
        if !self.can_overlap() {
            return Err(InvalidInput);
        }
        let engine = self.active.engine.successor().map_err(error)?;
        let mut fresh = Processor::new(self.core.clone(), engine);
        fresh.settings = self.active.settings.clone();
        let mut previous = std::mem::replace(&mut self.active, fresh);
        previous.session.as_mut().unwrap().overlapping = true;
        self.earlier.push_back(previous);
        Ok(())
    }

    pub(super) async fn cancel_earlier(&mut self, id: SessionId) -> ResultOf {
        let index = self
            .earlier
            .iter()
            .position(|p| p.session.as_ref().is_some_and(|s| s.id == id))
            .ok_or(InvalidInput)?;
        if self.earlier[index].engine.committed() {
            self.earlier[index].retire_edits();
        } else {
            self.resume(index, Resume::Cancel).await;
        }
        Ok(())
    }

    pub(super) async fn recover_parked(&mut self) {
        self.earlier.retain_mut(|processor| {
            if processor.engine.committed() {
                processor.retire_edits();
                true
            } else {
                processor.resolve(Err(OperationError::Cancelled));
                false
            }
        });
        while !self.earlier.is_empty() {
            let (index, signal) = next_pending(&mut self.earlier).await;
            self.resume(index, signal).await;
        }
    }
    pub(super) async fn discard_pending(&mut self, reason: OperationError) {
        while let Some(mut p) = self.earlier.pop_front() {
            let result = if p.engine.committed() {
                p.recover_prefix(reason).await
            } else {
                Err(reason)
            };
            p.resolve(result)
        }
    }
    pub(super) async fn resume(&mut self, index: usize, resume: Resume) {
        let mut p = self.earlier.remove(index).unwrap();
        let prior = p.session.as_ref().unwrap();
        let id = prior.id;
        let grant = prior.binding.clone();
        let cancelled = matches!(resume, Resume::Cancel);
        let signal = match resume {
            Resume::Progress(reply) => p.complete(reply),
            Resume::Ready => Ok(()),
            Resume::Cancel => Err(OperationError::Cancelled),
            Resume::Timeout => Err(OperationError::Provider(ProviderError::Timeout)),
        };
        let result = match signal {
            Ok(()) => p.drive(id, true, index == 0).await,
            Err(e) => Err(e),
        };
        let result = match result {
            Ok(false) => {
                self.earlier.insert(index, p);
                return;
            }
            Ok(true) => Ok(()),
            Err(e) if p.session.is_some() && p.engine.committed() => p.recover_prefix(e).await,
            Err(e) => Err(e),
        };
        let blocked = if matches!(
            p.engine.state(),
            DictationState::DeliveryFinished {
                result: DeliveryOutcome::OutcomeUnknown,
                ..
            }
        ) {
            Some(OperationError::DeliveryUnknown)
        } else if p.engine.committed() {
            result.err()
        } else {
            None
        };
        if let Some(reason) = blocked {
            self.core.references_lost.send_replace(());
            self.discard_references();
            for subsequent in self
                .earlier
                .iter_mut()
                .chain(std::iter::once(&mut self.active))
            {
                if let Some(session) = &mut subsequent.session {
                    session.blocked_by = Some(reason);
                }
            }
        } else if result.is_ok()
            && let Some(grant) = grant
        {
            let queued = self
                .earlier
                .iter_mut()
                .chain(std::iter::once(&mut self.active))
                .filter_map(Processor::waiting_engine);
            if let Some(handoff) = p.engine.handoff(queued) {
                let destination = self.core.destination();
                let clock = &self.core.ports.lifecycle.clock;
                let until = MonotonicTick(clock.monotonic().0.saturating_add(10_000_000_000));
                let mut shutdown = self.core.shutdown.subscribe();
                // Receipt lookup is optional and read-only. Any interruption
                // must leave the consumed targets disarmed.
                tokio::select! {
                    biased;
                    _ = shutdown.wait_for(|halt| *halt) => {},
                    _ = clock.sleep_until(until) => {},
                    _ = grant.prepare(&self.core, handoff.attest(&destination)) => {},
                }
            }
        }
        if self.active.session.is_none() && self.earlier.is_empty() {
            self.clear_indicators().await;
            let state = if cancelled {
                DictationState::Idle
            } else {
                p.engine.state().clone()
            };
            self.core.events.change(Feature::Dictation, |s| {
                s.dictation = state;
                s.activity = Default::default();
            });
        } else {
            self.publish()
        }
        p.resolve(result);
    }
}
