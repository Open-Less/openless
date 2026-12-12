use super::*;

/// Strict FIFO delivery queue keyed by submission order.
///
/// Segments run Stage A (ASR finalization) concurrently, then wait for their
/// ticket here before refreshing `prior_turns`, preparing deferred text
/// insertion, polishing, inserting, and persisting history. Early failures or
/// cancellations retire their ticket without allowing later segments to
/// overtake an earlier in-flight segment.
#[derive(Default)]
pub(super) struct OrderedDeliveryQueue {
    pub(super) state: Mutex<OrderedDeliveryState>,
    pub(super) notify: tokio::sync::Notify,
}

#[derive(Default)]
pub(super) struct OrderedDeliveryState {
    pub(super) next_ticket: u64,
    pub(super) head: u64,
    pub(super) retired: std::collections::BTreeSet<u64>,
}

pub(super) struct DeliveryWaiter {
    pub(super) queue: Arc<OrderedDeliveryQueue>,
    pub(super) ticket: u64,
}

pub(super) struct DeliveryReleaseGuard {
    pub(super) queue: Arc<OrderedDeliveryQueue>,
    pub(super) ticket: u64,
    pub(super) released: bool,
}

impl OrderedDeliveryQueue {
    pub(super) fn claim(self: &Arc<Self>) -> (DeliveryWaiter, DeliveryReleaseGuard) {
        let ticket = {
            let mut state = self.state.lock().expect("delivery queue lock poisoned");
            let ticket = state.next_ticket;
            state.next_ticket = state
                .next_ticket
                .checked_add(1)
                .expect("delivery queue ticket overflow");
            ticket
        };
        (
            DeliveryWaiter {
                queue: Arc::clone(self),
                ticket,
            },
            DeliveryReleaseGuard {
                queue: Arc::clone(self),
                ticket,
                released: false,
            },
        )
    }

    pub(super) fn retire(&self, ticket: u64) {
        let advanced = {
            let mut state = self.state.lock().expect("delivery queue lock poisoned");
            if ticket < state.head {
                false
            } else if ticket == state.head {
                state.head += 1;
                loop {
                    let head = state.head;
                    if !state.retired.remove(&head) {
                        break;
                    }
                    state.head += 1;
                }
                true
            } else {
                state.retired.insert(ticket);
                false
            }
        };
        if advanced {
            self.notify.notify_waiters();
        }
    }
}

impl DeliveryWaiter {
    pub(super) async fn wait_for_turn(&self) {
        loop {
            let notified = self.queue.notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            {
                let state = self
                    .queue
                    .state
                    .lock()
                    .expect("delivery queue lock poisoned");
                if state.head >= self.ticket {
                    return;
                }
            }
            notified.await;
        }
    }
}

impl Drop for DeliveryReleaseGuard {
    fn drop(&mut self) {
        if !self.released {
            self.released = true;
            self.queue.retire(self.ticket);
        }
    }
}

pub(super) struct CaptureStoppingGuard {
    pub(super) count: Arc<std::sync::atomic::AtomicUsize>,
    pub(super) phase_changed: Arc<tokio::sync::Notify>,
    pub(super) active: bool,
}

impl CaptureStoppingGuard {
    pub(super) fn enter(
        count: Arc<std::sync::atomic::AtomicUsize>,
        phase_changed: Arc<tokio::sync::Notify>,
    ) -> Self {
        count.fetch_add(1, Ordering::AcqRel);
        Self {
            count,
            phase_changed,
            active: true,
        }
    }

    pub(super) fn finish(mut self) {
        if self.active {
            self.active = false;
            self.count.fetch_sub(1, Ordering::AcqRel);
            self.phase_changed.notify_waiters();
        }
    }
}

impl Drop for CaptureStoppingGuard {
    fn drop(&mut self) {
        if self.active {
            self.active = false;
            self.count.fetch_sub(1, Ordering::AcqRel);
            self.phase_changed.notify_waiters();
        }
    }
}

pub(super) struct SilenceMonitor {
    pub(super) session_id: SessionId,
    pub(super) started_at: std::time::Instant,
    pub(super) detector: crate::silence_auto_stop::SilenceAutoStop,
}

// Preparation itself can switch a native input source. Register one shared
// future before polling it so cancellation can join and restore even when the
// original start caller is dropped. Synchronous progress only sees ready values.
pub(super) type TextInsertionPreparation = futures_util::future::Shared<
    futures_util::future::BoxFuture<'static, Result<Arc<ActiveTextInsertion>, BackendError>>,
>;

pub(super) struct ActiveTextInsertion {
    pub(super) session_id: SessionId,
    pub(super) insert_attempts: AtomicU64,
    pub(super) platform: Arc<dyn TextInsertionSession>,
    pub(super) streaming: bool,
    pub(super) script: crate::shared_types::ChineseScriptPreference,
    pub(super) save_streamed_text_to_clipboard: bool,
    /// Live ASR partials are shown as an in-place composition in the target.
    pub(super) composition_input: bool,
    pub(super) state: Mutex<ActiveTextInsertionState>,
    pub(super) drained: tokio::sync::Notify,
    pub(super) task_spawner: Arc<dyn TaskSpawner>,
    pub(super) _resources: Mutex<Option<Arc<crate::voice_session::VoiceResourceHold>>>,
    pub(super) cancel_result: Mutex<Option<Result<(), BackendError>>>,
    /// Only one native-cleanup retry worker may operate on an insertion at a time. The resource
    /// hold remains retained until native cleanup succeeds, while the worker keeps retrying with
    /// a bounded backoff rather than leaving the session with no cleanup path.
    pub(super) cleanup_retry_running: AtomicBool,
    // 0: open, 1: native finalization in flight, 2: cancellation owns cleanup,
    // 3: native finalization settled, 4: cancellation cleanup settled.
    // Cancellation must join state 1 or 2 rather
    // than release the next voice session while its committed input continues.
    pub(super) terminal: AtomicU8,
}

#[derive(Default)]
pub(super) struct ActiveTextInsertionState {
    pub(super) stream: crate::streaming_insert::StreamingInsertState,
    /// A native write may have landed. No reconciliation or clipboard fallback is safe.
    pub(super) uncertain_write: Option<BackendError>,
    pub(super) scheduled: bool,
    /// Newest transcript partial not yet sent as a composition update.
    pub(super) partial_pending: Option<String>,
    pub(super) partial_running: bool,
    /// A composition update failed; the host can no longer show partials.
    pub(super) partial_failed: bool,
    /// The dictation is finishing or cancelling; no further partials are sent.
    pub(super) partial_closed: bool,
}

impl ActiveTextInsertion {
    pub(super) fn new(
        session_id: SessionId,
        platform: Arc<dyn TextInsertionSession>,
        context: &DictationContext,
        task_spawner: Arc<dyn TaskSpawner>,
        resources: Arc<crate::voice_session::VoiceResourceHold>,
    ) -> Arc<Self> {
        let platform_streaming = platform.supports_streaming();
        // Composition already owns the target text until finish replaces it. Streaming
        // polish chunks would type alongside (or into) that composition and leave the
        // raw transcript behind, so the two paths are mutually exclusive.
        let composition_input = context.insertion.composition_input;
        Arc::new(Self {
            session_id,
            insert_attempts: AtomicU64::new(0),
            platform,
            streaming: !composition_input
                && context.uses_llm_polisher()
                && platform_streaming
                && crate::streaming_insert::streaming_insert_eligible(
                    context.insertion.streaming,
                    context.polish.translation_active,
                    context.polish.chinese_script_preference
                        == crate::shared_types::ChineseScriptPreference::Traditional,
                    !context.insertion.allow_streaming,
                ),
            script: context.polish.chinese_script_preference,
            save_streamed_text_to_clipboard: context.insertion.save_streamed_text_to_clipboard,
            composition_input,
            state: Mutex::new(ActiveTextInsertionState::default()),
            drained: tokio::sync::Notify::new(),
            task_spawner,
            _resources: Mutex::new(Some(resources)),
            cancel_result: Mutex::new(None),
            cleanup_retry_running: AtomicBool::new(false),
            terminal: AtomicU8::new(0),
        })
    }

    pub(super) fn try_start_cleanup_retry(&self) -> bool {
        self.cleanup_retry_running
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
    }

    pub(super) fn finish_cleanup_retry(&self) {
        self.cleanup_retry_running.store(false, Ordering::Release);
    }

    pub(super) fn abandon_cleanup_retry(&self) {
        // The target can disappear permanently (for example, after its process exits). Release
        // this insertion's resource hold once the bounded cleanup window is exhausted; retaining
        // it forever would make every later dictation appear busy until restart.
        self._resources
            .lock()
            .expect("text insertion resources lock poisoned")
            .take();
        self.finish_cleanup_retry();
    }

    pub(super) fn begin_insert_attempt(&self, operation: &str, text: &str) -> u64 {
        let attempt = self.insert_attempts.fetch_add(1, Ordering::Relaxed) + 1;
        log::info!(
            "[insert-diagnostics] session_id={} attempt={} operation={} chars={} hash={}",
            self.session_id,
            attempt,
            operation,
            text.chars().count(),
            crate::output_cleaning::privacy_text_hash(text),
        );
        attempt
    }

    pub(super) async fn write_text(
        &self,
        text: String,
        operation: &str,
    ) -> Result<crate::ports::InsertWriteResult, BackendError> {
        let attempt = self.begin_insert_attempt(operation, &text);
        let result = self.platform.write(text).await;
        log::info!(
            "[insert-diagnostics] session_id={} attempt={} operation={} result={:?}",
            self.session_id,
            attempt,
            operation,
            result
                .as_ref()
                .map(|written| written.written_chars)
                .map_err(|error| error.code),
        );
        result
    }

    pub(super) async fn finish_platform(&self, text: String) -> Result<InsertOutcome, BackendError> {
        let operation = if text.is_empty() {
            "finalize"
        } else {
            "insert_final"
        };
        let attempt = self.begin_insert_attempt(operation, &text);
        let result = self.platform.finish(text).await;
        log::info!(
            "[insert-diagnostics] session_id={} attempt={} operation={} result={:?}",
            self.session_id,
            attempt,
            operation,
            result.as_ref().map_err(|error| error.code),
        );
        result
    }

    pub(super) fn push(self: &Arc<Self>, delta: &crate::types::PolishDelta) {
        if !self.streaming || delta.is_final {
            return;
        }
        let text =
            crate::streaming_insert::apply_chinese_script_preference(&delta.text, self.script);
        let should_spawn = {
            let mut state = self.state.lock().expect("text insertion lock poisoned");
            state.stream.push_delta(delta.offset, &text);
            if state.scheduled || state.stream.pending.is_empty() || state.stream.failed.is_some() {
                false
            } else {
                state.scheduled = true;
                true
            }
        };
        if should_spawn {
            let insertion = Arc::clone(self);
            self.task_spawner
                .spawn(Box::pin(async move { insertion.flush_loop().await }));
        }
    }

    pub(super) fn has_written_text(&self) -> bool {
        !self
            .state
            .lock()
            .expect("text insertion lock poisoned")
            .stream
            .typed_text
            .is_empty()
    }

    pub(super) async fn flush_loop(self: Arc<Self>) {
        loop {
            tokio::time::sleep(std::time::Duration::from_millis(
                crate::streaming_insert::STREAMING_FLUSH_INTERVAL_MS,
            ))
            .await;
            let delta = {
                let mut state = self.state.lock().expect("text insertion lock poisoned");
                if state.stream.failed.is_some() {
                    state.scheduled = false;
                    self.drained.notify_waiters();
                    return;
                }
                let delta = state.stream.take_ready_prefix();
                if delta.is_empty() {
                    // Whitespace alone waits for another delta, not another timer
                    // tick. Final reconciliation will flush a trailing suffix.
                    state.scheduled = false;
                    self.drained.notify_waiters();
                    return;
                }
                delta
            };
            let expected = delta.chars().count();
            let result = if delta.is_empty() {
                Ok(crate::ports::InsertWriteResult { written_chars: 0 })
            } else {
                self.write_text(delta.clone(), "stream").await
            };
            let mut state = self.state.lock().expect("text insertion lock poisoned");
            match result {
                Ok(result) if result.written_chars >= expected => {
                    state.stream.typed_text.push_str(&delta);
                }
                Ok(result) => {
                    let written = crate::streaming_insert::append_typed_prefix(
                        &mut state.stream.typed_text,
                        &delta,
                        result.written_chars,
                    );
                    state.stream.failed = Some(format!(
                        "host inserted only {written}/{expected} characters"
                    ));
                }
                Err(error) => {
                    state.stream.failed = Some(error.to_string());
                    if error.code == BackendErrorCode::OutcomeUnknown {
                        state.uncertain_write = Some(error);
                    }
                }
            }
            if state.stream.failed.is_some() || state.stream.pending.is_empty() {
                state.scheduled = false;
                self.drained.notify_waiters();
                return;
            }
        }
    }

    /// Coalesces transcript partials: only the newest one matters, so a slow host
    /// never builds a backlog of stale compositions.
    pub(super) fn push_partial(self: &Arc<Self>, text: String) {
        let chars = text.chars().count();
        if !self.composition_input {
            log::debug!("[insertion] partial ignored composition_disabled chars={chars}");
            return;
        }
        let should_spawn = {
            let mut state = self.state.lock().expect("text insertion lock poisoned");
            if state.partial_closed || state.partial_failed {
                log::warn!(
                    "[insertion] partial ignored closed={} failed={} chars={chars}",
                    state.partial_closed,
                    state.partial_failed,
                );
                return;
            }
            state.partial_pending = Some(text);
            if state.partial_running {
                false
            } else {
                state.partial_running = true;
                true
            }
        };
        log::info!("[insertion] partial accepted chars={chars} scheduled={should_spawn}");
        if should_spawn {
            let insertion = Arc::clone(self);
            self.task_spawner
                .spawn(Box::pin(async move { insertion.partial_loop().await }));
        }
    }

    pub(super) async fn partial_loop(self: Arc<Self>) {
        loop {
            let next = {
                let mut state = self.state.lock().expect("text insertion lock poisoned");
                let next = if state.partial_closed {
                    None
                } else {
                    state.partial_pending.take()
                };
                match next {
                    Some(text) => text,
                    None => {
                        state.partial_pending = None;
                        state.partial_running = false;
                        self.drained.notify_waiters();
                        return;
                    }
                }
            };
            let chars = next.chars().count();
            log::info!("[insertion] composition update begin chars={chars}");
            if let Err(error) = self.platform.update_composition(next).await {
                log::warn!("[insertion] composition update stopped chars={chars}: {error}");
                let mut state = self.state.lock().expect("text insertion lock poisoned");
                state.partial_failed = true;
                if error.code == BackendErrorCode::OutcomeUnknown {
                    state.uncertain_write = Some(error);
                }
                state.partial_pending = None;
                state.partial_running = false;
                self.drained.notify_waiters();
                return;
            }
            log::info!("[insertion] composition update complete chars={chars}");
        }
    }

    pub(super) fn close_partials(&self) {
        let mut state = self.state.lock().expect("text insertion lock poisoned");
        state.partial_closed = true;
        state.partial_pending = None;
    }

    pub(super) async fn wait_for_partial_drain(&self) {
        loop {
            let notified = self.drained.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if !self
                .state
                .lock()
                .expect("text insertion lock poisoned")
                .partial_running
            {
                break;
            }
            notified.await;
        }
    }

    pub(super) async fn wait_for_stream_drain(&self) {
        loop {
            let notified = self.drained.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if !self
                .state
                .lock()
                .expect("text insertion lock poisoned")
                .scheduled
            {
                break;
            }
            notified.await;
        }
    }

    pub(super) async fn finish(self: &Arc<Self>, final_text: String) -> Result<InsertOutcome, BackendError> {
        self.wait_for_stream_drain().await;
        // The final text must replace the composition only after the last
        // partial update has landed, or that update would overwrite it.
        self.close_partials();
        self.wait_for_partial_drain().await;
        self.terminal
            .compare_exchange(0, 1, Ordering::AcqRel, Ordering::Acquire)
            .map_err(|_| {
                BackendError::new(
                    BackendErrorCode::Cancelled,
                    "text insertion session was cancelled before completion",
                )
            })?;
        // Once native finalization is committed, a dropped IPC/stop future
        // must not abandon its input-source restoration or leave terminal=1
        // forever. The host executor owns this effect until it settles; the
        // caller only owns its response, and cancel() joins the same operation.
        let insertion = Arc::clone(self);
        let (result_tx, result_rx) = tokio::sync::oneshot::channel();
        self.task_spawner.spawn(Box::pin(async move {
            let result = insertion.finish_committed(final_text).await;
            // Reopen cancellation when the native session still owns cleanup after delivery.
            insertion.terminal.store(
                if insertion.platform.retains_cleanup_on_terminal_error() && result.is_err() {
                    0
                } else {
                    3
                },
                Ordering::Release,
            );
            insertion.drained.notify_waiters();
            let _ = result_tx.send(result);
        }));
        result_rx.await.map_err(|_| {
            BackendError::new(
                BackendErrorCode::Internal,
                "native insertion finalization task did not return a result",
            )
        })?
    }

    pub(super) async fn finish_committed(&self, final_text: String) -> Result<InsertOutcome, BackendError> {
        let (uncertain_write, reconciliation, typed_empty, cancelled) = {
            let state = self.state.lock().expect("text insertion lock poisoned");
            (
                state.uncertain_write.clone(),
                state.stream.reconcile_final(&final_text),
                state.stream.typed_text.is_empty(),
                state.stream.failed.as_deref() == Some("text insertion session was cancelled"),
            )
        };
        if let Some(error) = uncertain_write {
            // Cancel only releases the native session; never send text or copy here.
            let _ = self.platform.cancel().await;
            return Err(error);
        }
        use crate::streaming_insert::FinalReconciliation;
        match reconciliation {
            FinalReconciliation::InsertFinal(text) => self.finish_platform(text).await,
            FinalReconciliation::WriteTail(tail) => {
                let expected = tail.chars().count();
                let written = self.write_text(tail, "tail").await;
                if let Err(error) = &written {
                    if error.code == BackendErrorCode::OutcomeUnknown {
                        let _ = self.platform.cancel().await;
                        return Err(error.clone());
                    }
                }
                let complete = matches!(written, Ok(result) if result.written_chars >= expected);
                if complete {
                    self.finish_streamed(final_text).await
                } else {
                    self.finish_with_fallback(final_text).await
                }
            }
            FinalReconciliation::Complete => self.finish_streamed(final_text).await,
            FinalReconciliation::CopyFallback(text) => {
                if self.platform.supports_zero_typed_final_fallback() && typed_empty && !cancelled {
                    log::info!(
                        "[insert-diagnostics] session_id={} operation=zero_typed_stream_fallback_to_insert_final chars={}",
                        self.session_id,
                        text.chars().count(),
                    );
                    return self.finish_platform(text).await;
                }
                self.finish_with_fallback(text).await
            }
        }
    }

    pub(super) async fn finish_streamed(&self, text: String) -> Result<InsertOutcome, BackendError> {
        if self.save_streamed_text_to_clipboard {
            if let Err(error) = self.platform.copy(text).await {
                if error.code == BackendErrorCode::OutcomeUnknown {
                    let _ = self.platform.cancel().await;
                    return Err(error);
                }
                log::warn!("failed to preserve streamed text on clipboard: {error}");
            }
        }
        self.finish_platform(String::new()).await
    }

    pub(super) async fn finish_with_fallback(&self, text: String) -> Result<InsertOutcome, BackendError> {
        let copied = self.platform.copy(text).await;
        log::info!(
            "[insert-diagnostics] session_id={} operation=copy_fallback result={:?}",
            self.session_id,
            copied.as_ref().map_err(|error| error.code),
        );
        if let Err(error) = &copied {
            if error.code == BackendErrorCode::OutcomeUnknown {
                let _ = self.platform.cancel().await;
                return Err(error.clone());
            }
        }
        let closed = self.finish_platform(String::new()).await;
        copied?;
        closed?;
        Ok(InsertOutcome::CopiedFallback)
    }

    pub(super) async fn cancel(self: &Arc<Self>) -> Result<(), BackendError> {
        self.close_partials();
        {
            let mut state = self.state.lock().expect("text insertion lock poisoned");
            state.stream.pending.clear();
            state.stream.failed = Some("text insertion session was cancelled".to_string());
        }
        // A late starter and an explicit cancel can reach this same session.
        // Both must await the single cleanup; treating the second call as an
        // immediate success would admit B while A still restores its source.
        // A failed finalization with pending native cleanup returns terminal to 0.
        let mut cleanup_retries = 0;
        loop {
            let notified = self.drained.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            match self.terminal.load(Ordering::Acquire) {
                0 => {
                    if self
                        .terminal
                        .compare_exchange(0, 2, Ordering::AcqRel, Ordering::Acquire)
                        .is_ok()
                    {
                        let insertion = Arc::clone(self);
                        self.task_spawner.spawn(Box::pin(async move {
                            insertion.wait_for_stream_drain().await;
                            // An in-flight composition update must land before the cancel clears
                            // the composition, or it would leave the transcript behind.
                            insertion.wait_for_partial_drain().await;
                            let result = insertion.platform.cancel().await;
                            log::info!(
                                "[insert-diagnostics] session_id={} operation=cancel attempts={} result={:?}",
                                insertion.session_id,
                                insertion.insert_attempts.load(Ordering::Relaxed),
                                result.as_ref().map_err(|error| error.code),
                            );
                            *insertion
                                .cancel_result
                                .lock()
                                .expect("cancel result lock poisoned") = Some(result);
                            insertion.terminal.store(4, Ordering::Release);
                            insertion.drained.notify_waiters();
                        }));
                    }
                }
                1 | 2 => notified.await,
                3 => return Ok(()),
                4 => {
                    let mut cancel_result = self
                        .cancel_result
                        .lock()
                        .expect("cancel result lock poisoned");
                    let Some(result) = cancel_result.clone() else {
                        continue;
                    };
                    match result {
                        Ok(()) => return Ok(()),
                        Err(_error)
                            if self.platform.retains_cleanup_on_terminal_error()
                                && cleanup_retries < 2 =>
                        {
                            if self
                                .terminal
                                .compare_exchange(4, 0, Ordering::AcqRel, Ordering::Acquire)
                                .is_ok()
                            {
                                cleanup_retries += 1;
                                *cancel_result = None;
                            }
                        }
                        Err(error) => return Err(error),
                    }
                }
                _ => return Ok(()),
            }
        }
    }
}

pub(super) fn recording_history_entry(
    context: &DictationContext,
    session_id: SessionId,
    created_at: String,
) -> DictationSession {
    let front_app = context.captured_front_app();
    let pipeline_mode = match context.pipeline_mode {
        crate::shared_types::PipelineMode::Traditional => "traditional",
        crate::shared_types::PipelineMode::Deepseek => "deepseek",
        crate::shared_types::PipelineMode::Multimodal => "multimodal",
    };
    DictationSession {
        id: session_id.to_string(),
        created_at,
        source: OpenLessBackend::history_source_for_context(context),
        raw_transcript: String::new(),
        asr_transcript: None,
        final_text: String::new(),
        mode: context.polish.mode,
        style_pack_id: Some(context.polish.style_pack_id.clone()),
        translation_active: context.polish.translation_active,
        polish_source: None,
        app_bundle_id: front_app.bundle_id,
        app_name: front_app.name,
        insert_status: HistoryInsertStatus::NotRequested,
        error_code: Some("recording".into()),
        duration_ms: None,
        dictionary_entry_count: None,
        has_audio_recording: Some(context.recording.archive_enabled),
        asr_provider: Some(context.asr.provider_id.clone()),
        asr_model: context.asr.model.clone(),
        llm_provider: None,
        llm_model: None,
        pipeline_mode: Some(pipeline_mode.into()),
        asr_ms: None,
        polish_ms: None,
        references: Vec::new(),
    }
}
