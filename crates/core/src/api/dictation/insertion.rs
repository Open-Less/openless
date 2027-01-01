//! Prepare, stream, finish and retire insertion on the captured target.

use super::*;

// Preparation itself can switch a native input source. Register one shared
// future before polling it so cancellation can join and restore even when the
// original start caller is dropped. Synchronous progress only sees ready values.
pub(in crate::api) type TextInsertionPreparation = futures_util::future::Shared<
    futures_util::future::BoxFuture<'static, Result<Arc<ActiveTextInsertion>, BackendError>>,
>;

pub(in crate::api) struct ActiveTextInsertion {
    session_id: SessionId,
    insert_attempts: AtomicU64,
    platform: Arc<dyn TextInsertionSession>,
    streaming: bool,
    script: crate::shared_types::ChineseScriptPreference,
    save_streamed_text_to_clipboard: bool,
    auto_enter_after_insert: bool,
    auto_enter_delay_ms: u32,
    /// Live ASR partials are shown as an in-place composition in the target.
    composition_input: bool,
    state: Mutex<ActiveTextInsertionState>,
    drained: tokio::sync::Notify,
    flush_now: tokio::sync::Notify,
    task_spawner: Arc<dyn TaskSpawner>,
    cancel_token: crate::CancellationToken,
    _resources: Mutex<Option<Arc<crate::voice_session::VoiceResourceHold>>>,
    cancel_result: Mutex<Option<Result<(), BackendError>>>,
    /// A failed native cancellation can create at most one bounded retry
    /// sequence, even when a late starter joins an explicit cancellation.
    cleanup_retry_started: AtomicBool,
    cancel_requested: AtomicBool,
    // 0: open, 1: native finalization in flight, 2: cancellation owns cleanup,
    // 3: native finalization settled, 4: cancellation cleanup settled.
    // Cancellation must join state 1 or 2 rather
    // than release the next voice session while its committed input continues.
    terminal: AtomicU8,
}

#[derive(Default)]
struct ActiveTextInsertionState {
    corrections: openless_domain::correction::CorrectionStream,
    stream: crate::streaming_insert::StreamingInsertState,
    /// Cancellation and a lost native receipt both prohibit further delivery.
    blocked_write: Option<BackendError>,
    scheduled: bool,
    stream_closed: bool,
    /// Newest transcript partial not yet sent as a composition update.
    partial_pending: Option<String>,
    partial_running: bool,
    /// A composition update failed; the host can no longer show partials.
    partial_failed: bool,
    /// The dictation is finishing or cancelling; no further partials are sent.
    partial_closed: bool,
}

fn stops_delivery(error: &BackendError) -> bool {
    matches!(
        error.code,
        BackendErrorCode::Cancelled
            | BackendErrorCode::PermissionDenied
            | BackendErrorCode::OutcomeUnknown
    )
}

impl ActiveTextInsertion {
    pub(in crate::api) fn new(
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
        let cancel_token = resources.cancel.clone();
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
            auto_enter_after_insert: context.insertion.auto_enter_after_insert,
            auto_enter_delay_ms: context
                .insertion
                .auto_enter_after_insert_delay_ms
                .min(crate::shared_types::AUTO_ENTER_AFTER_INSERT_MAX_DELAY_MS),
            composition_input,
            state: Mutex::new(ActiveTextInsertionState {
                corrections: openless_domain::correction::CorrectionStream::new(
                    &context.correction_rules,
                ),
                ..Default::default()
            }),
            drained: tokio::sync::Notify::new(),
            flush_now: tokio::sync::Notify::new(),
            task_spawner,
            cancel_token,
            _resources: Mutex::new(Some(resources)),
            cancel_result: Mutex::new(None),
            cleanup_retry_started: AtomicBool::new(false),
            cancel_requested: AtomicBool::new(false),
            terminal: AtomicU8::new(0),
        })
    }

    pub(in crate::api) fn needs_cleanup<T>(&self, result: &Result<T, BackendError>) -> bool {
        result.as_ref().is_err_and(|error| {
            error.code != BackendErrorCode::OutcomeUnknown
                && self.platform.retains_cleanup_on_terminal_error()
        })
    }

    pub(in crate::api) fn retire(
        &self,
        registry: &Mutex<HashMap<SessionId, TextInsertionPreparation>>,
    ) {
        let mut insertions = registry
            .lock()
            .expect("text insertion registry lock poisoned");
        if insertions
            .get(&self.session_id)
            .and_then(|preparation| preparation.peek())
            .is_some_and(
                |entry| matches!(entry, Ok(current) if std::ptr::eq(current.as_ref(), self)),
            )
        {
            insertions.remove(&self.session_id);
        }
        drop(insertions);
        self._resources
            .lock()
            .expect("text insertion resources lock poisoned")
            .take();
    }

    pub(in crate::api) async fn cancel_registered(
        self: Arc<Self>,
        registry: Arc<Mutex<HashMap<SessionId, TextInsertionPreparation>>>,
    ) -> Result<(), BackendError> {
        let result = self.cancel().await;
        if !self.needs_cleanup(&result) {
            self.retire(&registry);
        } else if !self.cleanup_retry_started.swap(true, Ordering::AcqRel) {
            let spawner = Arc::clone(&self.task_spawner);
            spawner.spawn(Box::pin(async move {
                self.retry_cleanup().await;
                self.retire(&registry);
            }));
        }
        result
    }

    async fn retry_cleanup(&self) {
        // Only a confirmed failure can be retried. In particular, never
        // allocate a new native token after a lost acknowledgement. Keep
        // ownership until the last physical operation settles.
        for delay_ms in [50, 100, 200, 400, 800] {
            tokio::time::sleep(std::time::Duration::from_millis(delay_ms)).await;
            let result = self.platform.cancel().await;
            let retry = self.needs_cleanup(&result);
            *self
                .cancel_result
                .lock()
                .expect("cancel result lock poisoned") = Some(result);
            if !retry {
                return;
            }
        }
        log::warn!(
            "[insertion] native cleanup budget exhausted for session {}",
            self.session_id
        );
    }

    fn begin_insert_attempt(&self, operation: &str, text: &str) -> u64 {
        let attempt = self.insert_attempts.fetch_add(1, Ordering::Relaxed) + 1;
        log::info!(
            "[insert-diagnostics] session_id={} attempt={} operation={} bytes={}",
            self.session_id,
            attempt,
            operation,
            text.len(),
        );
        attempt
    }

    async fn write_text(
        &self,
        text: String,
        operation: &str,
    ) -> Result<crate::ports::InsertWriteResult, BackendError> {
        let attempt = self.begin_insert_attempt(operation, &text);
        let started = std::time::Instant::now();
        let result = self.platform.write(text).await;
        log::info!(
            "[insert-diagnostics] session_id={} attempt={} operation={} result={:?} elapsed_us={}",
            self.session_id,
            attempt,
            operation,
            result
                .as_ref()
                .map(|written| written.written_chars)
                .map_err(|error| error.code),
            started.elapsed().as_micros(),
        );
        result
    }

    async fn finish_platform(&self, text: String) -> Result<InsertOutcome, BackendError> {
        let operation = if text.is_empty() {
            "finalize"
        } else {
            "insert_final"
        };
        let attempt = self.begin_insert_attempt(operation, &text);
        let started = std::time::Instant::now();
        let result = self.platform.finish(text).await;
        log::info!(
            "[insert-diagnostics] session_id={} attempt={} operation={} result={:?} elapsed_us={}",
            self.session_id,
            attempt,
            operation,
            result.as_ref().map_err(|error| error.code),
            started.elapsed().as_micros(),
        );
        result
    }

    pub(in crate::api) fn push(self: &Arc<Self>, delta: &crate::types::PolishDelta) {
        if !self.streaming || delta.is_final {
            return;
        }
        let text =
            crate::streaming_insert::apply_chinese_script_preference(&delta.text, self.script);
        let should_spawn = {
            let mut state = self.state.lock().expect("text insertion lock poisoned");
            if state.stream_closed || state.corrections.waits_for_final() {
                return;
            }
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

    async fn flush_loop(self: Arc<Self>) {
        loop {
            tokio::select! {
                biased;
                _ = self.flush_now.notified() => {}
                _ = tokio::time::sleep(std::time::Duration::from_millis(
                    crate::streaming_insert::STREAMING_FLUSH_INTERVAL_MS,
                )) => {}
            }
            let delta = {
                let mut state = self.state.lock().expect("text insertion lock poisoned");
                if state.stream.failed.is_some() {
                    state.scheduled = false;
                    self.drained.notify_waiters();
                    return;
                }
                let ActiveTextInsertionState {
                    stream,
                    corrections,
                    ..
                } = &mut *state;
                let stable = corrections.stable_prefix_len(&stream.pending);
                let delta = stream.take_prefix_through(stable);
                if corrections.waits_for_final() {
                    stream.pending.clear();
                }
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
            let result = self.write_text(delta.clone(), "stream").await;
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
                    if stops_delivery(&error) {
                        state.blocked_write = Some(error);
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
    pub(in crate::api) fn push_partial(self: &Arc<Self>, text: String) {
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

    async fn partial_loop(self: Arc<Self>) {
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
                if stops_delivery(&error) {
                    state.blocked_write = Some(error);
                }
                state.partial_pending = None;
                state.partial_running = false;
                self.drained.notify_waiters();
                return;
            }
            log::info!("[insertion] composition update complete chars={chars}");
        }
    }

    pub(in crate::api) fn close_partials(&self) {
        let mut state = self.state.lock().expect("text insertion lock poisoned");
        state.partial_closed = true;
        state.partial_pending = None;
    }

    async fn wait_for_partial_drain(&self) {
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

    async fn wait_for_stream_drain(&self) {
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

    #[cfg(test)]
    pub(in crate::api) async fn finish(
        self: &Arc<Self>,
        final_text: String,
    ) -> Result<InsertOutcome, BackendError> {
        self.finish_with_auto_enter(final_text, true, || true).await
    }

    pub(in crate::api) async fn finish_with_auto_enter(
        self: &Arc<Self>,
        final_text: String,
        allow_auto_enter: bool,
        session_still_current: impl Fn() -> bool,
    ) -> Result<InsertOutcome, BackendError> {
        // Seal admission under the same lock as push. notify_one retains a
        // permit even when the worker has not yet entered its batching delay.
        self.state
            .lock()
            .expect("text insertion lock poisoned")
            .stream_closed = true;
        self.flush_now.notify_one();
        self.wait_for_stream_drain().await;
        // The final text must replace the composition only after the last
        // partial update has landed, or that update would overwrite it.
        self.close_partials();
        self.wait_for_partial_drain().await;
        if self.cancel_requested.load(Ordering::Acquire)
            || self.cancel_token.is_cancelled()
            || self
                .terminal
                .compare_exchange(0, 1, Ordering::AcqRel, Ordering::Acquire)
                .is_err()
        {
            // Do not release the resource lease while a concurrent terminal
            // path still owns an in-flight physical effect.
            self.cancel().await?;
            return Err(BackendError::new(
                BackendErrorCode::Cancelled,
                "text insertion session was cancelled before completion",
            ));
        }
        // The registry owner runs this entire effect. A concurrent cancellation
        // joins the same result, including a lost native acknowledgement.
        let result = self
            .finish_committed(final_text, allow_auto_enter, session_still_current)
            .await;
        let terminal = match &result {
            Err(error) if error.code == BackendErrorCode::OutcomeUnknown => {
                *self
                    .cancel_result
                    .lock()
                    .expect("cancel result lock poisoned") = Some(Err(error.clone()));
                4
            }
            _ if self.needs_cleanup(&result) => 0,
            _ => 3,
        };
        self.terminal.store(terminal, Ordering::Release);
        self.drained.notify_waiters();
        result
    }

    async fn finish_committed(
        &self,
        final_text: String,
        allow_auto_enter: bool,
        session_still_current: impl Fn() -> bool,
    ) -> Result<InsertOutcome, BackendError> {
        let (blocked_write, reconciliation, typed_empty) = {
            let state = self.state.lock().expect("text insertion lock poisoned");
            (
                state.blocked_write.clone(),
                state.stream.reconcile_final(&final_text),
                state.stream.typed_text.is_empty(),
            )
        };
        if let Some(error) = blocked_write {
            // Cancel only releases the native session; never send text or copy here.
            let _ = self.platform.cancel().await;
            return Err(error);
        }
        let eligible_for_auto_enter = allow_auto_enter
            && self.auto_enter_after_insert
            && !self.streaming
            && !self.composition_input
            && typed_empty
            && !final_text.trim().is_empty();
        use crate::streaming_insert::FinalReconciliation;
        match reconciliation {
            FinalReconciliation::InsertFinal(text) => {
                let outcome = self.finish_platform(text).await?;
                // A posted shortcut is not a receipt from the editor. Sending Return
                // in that state could submit a draft that predates this session.
                if eligible_for_auto_enter && outcome == InsertOutcome::Inserted {
                    self.maybe_send_post_insert_return(&session_still_current)
                        .await;
                }
                Ok(outcome)
            }
            FinalReconciliation::WriteTail(tail) => {
                let expected = tail.chars().count();
                let written = self.write_text(tail, "tail").await;
                if let Err(error) = &written {
                    if stops_delivery(error) {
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
                // A gap in model deltas may precede the first physical write.
                // Zero accepted characters after a dispatch is still an attempt.
                if typed_empty && self.insert_attempts.load(Ordering::Relaxed) == 0 {
                    return self.finish_platform(text).await;
                }
                self.finish_with_fallback(text).await
            }
        }
    }

    async fn maybe_send_post_insert_return(&self, session_still_current: &impl Fn() -> bool) {
        let not_cancelled = || {
            !self.cancel_token.is_cancelled()
                && self
                    .state
                    .lock()
                    .expect("text insertion lock poisoned")
                    .stream
                    .failed
                    .is_none()
        };
        if !not_cancelled() || !session_still_current() {
            return;
        }
        if self.auto_enter_delay_ms > 0 {
            let delay = std::time::Duration::from_millis(u64::from(self.auto_enter_delay_ms));
            tokio::select! {
                biased;
                _ = self.cancel_token.cancelled() => return,
                _ = tokio::time::sleep(delay) => {}
            }
        }
        if !not_cancelled() || !session_still_current() {
            return;
        }
        match self.platform.send_return_after_insert().await {
            Ok(sent) => {
                log::info!(
                    "[insert-diagnostics] session_id={} operation=auto_enter_after_insert sent={}",
                    self.session_id,
                    sent,
                );
            }
            Err(error) => {
                log::warn!(
                    "[insert-diagnostics] session_id={} operation=auto_enter_after_insert result={:?}",
                    self.session_id,
                    error.code,
                );
            }
        }
    }

    async fn finish_streamed(&self, text: String) -> Result<InsertOutcome, BackendError> {
        let outcome = self.finish_platform(String::new()).await?;
        if self.save_streamed_text_to_clipboard
            && !self.cancel_requested.load(Ordering::Acquire)
            && !self.cancel_token.is_cancelled()
        {
            if let Err(error) = self.platform.copy(text).await {
                // The optional clipboard backup is a separate write. Its missing
                // acknowledgement cannot invalidate an editor receipt.
                if outcome != InsertOutcome::Inserted
                    && error.code == BackendErrorCode::OutcomeUnknown
                {
                    return Err(error);
                }
                log::warn!(
                    "failed to preserve streamed text on clipboard: {:?}",
                    error.code
                );
            }
        }
        Ok(outcome)
    }

    async fn finish_with_fallback(&self, text: String) -> Result<InsertOutcome, BackendError> {
        // A failed stream can have a real prefix, even when its bytes equal
        // the final text. Do not touch the clipboard if rollback is uncertain.
        self.platform.cancel().await?;
        if !self.platform.rolls_back_stream_on_cancel()
            && !self
                .state
                .lock()
                .expect("text insertion lock poisoned")
                .stream
                .typed_text
                .is_empty()
        {
            return Err(BackendError::new(
                BackendErrorCode::OutcomeUnknown,
                "Part of the transcript may already be in the original field. Check it before inserting again.",
            ));
        }
        if self.cancel_requested.load(Ordering::Acquire) || self.cancel_token.is_cancelled() {
            return Err(VoiceCaptureLifecycle::cancelled_error());
        }
        let copied = self.platform.copy(text).await;
        log::info!(
            "[insert-diagnostics] session_id={} operation=copy_fallback result={:?}",
            self.session_id,
            copied.as_ref().map_err(|error| error.code),
        );
        copied?;
        Ok(InsertOutcome::CopiedFallback)
    }

    fn request_cancel(&self) {
        if !self.cancel_requested.swap(true, Ordering::AcqRel) {
            self.platform.request_cancel();
            self.close_partials();
            let mut state = self.state.lock().expect("text insertion lock poisoned");
            state.stream_closed = true;
            state.stream.pending.clear();
            state.stream.failed = Some("text insertion session was cancelled".to_string());
            self.flush_now.notify_one();
        }
    }

    pub(in crate::api) async fn cancel(self: &Arc<Self>) -> Result<(), BackendError> {
        self.request_cancel();
        // A late starter and an explicit cancel can reach this same session.
        // Both must await the single cleanup; treating the second call as an
        // immediate success would admit B while A still restores its source.
        // A failed finalization with pending native cleanup returns terminal to 0.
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
                    return self
                        .cancel_result
                        .lock()
                        .expect("cancel result lock poisoned")
                        .clone()
                        .expect("settled cancellation has a result");
                }
                _ => return Ok(()),
            }
        }
    }
}

impl OpenLessBackend {
    #[cfg(test)]
    pub(in crate::api) async fn finish_text_insertion(
        &self,
        session_id: SessionId,
        final_text: String,
    ) -> Result<InsertOutcome, BackendError> {
        self.finish_text_insertion_with_auto_enter(session_id, final_text, false)
            .await
    }

    pub(in crate::api) async fn finish_text_insertion_with_auto_enter(
        &self,
        session_id: SessionId,
        final_text: String,
        allow_auto_enter: bool,
    ) -> Result<InsertOutcome, BackendError> {
        let insertion = self
            .text_insertions
            .lock()
            .expect("text insertion registry lock poisoned")
            .get(&session_id)
            .cloned()
            .ok_or_else(|| {
                BackendError::new(
                    BackendErrorCode::InvalidState,
                    "text insertion session is not active",
                )
            })?;
        // The finalization owner holds the delivery ticket through retirement.
        let insertion = insertion.await?;
        let result = insertion
            .finish_with_auto_enter(final_text, allow_auto_enter, || {
                let guard = self.state.read().expect("backend state lock poisoned");
                guard.running
                    && !self.backend_shutdown_requested.load(Ordering::Acquire)
                    && guard
                        .session(session_id)
                        .is_some_and(|snapshot| snapshot.phase == DictationPhase::Inserting)
                    && guard
                        .dictation
                        .session_id
                        .is_none_or(|current| current == session_id)
                    && guard
                        .processing_dictations
                        .keys()
                        .all(|other| *other == session_id)
            })
            .await;
        if insertion.needs_cleanup(&result) {
            let _ = insertion
                .cancel_registered(Arc::clone(&self.text_insertions))
                .await;
        } else {
            insertion.retire(&self.text_insertions);
        }
        result
    }

    pub(in crate::api) fn request_insertion_cancel(
        &self,
        session_id: SessionId,
    ) -> Option<TextInsertionPreparation> {
        let preparation = self
            .text_insertions
            .lock()
            .expect("text insertion registry lock poisoned")
            .get(&session_id)
            .cloned();
        // Stop unsent parts even when engine cancellation is still waiting on IO.
        if let Some(Ok(insertion)) = preparation.as_ref().and_then(|entry| entry.peek()) {
            insertion.request_cancel();
        }
        preparation
    }

    pub(in crate::api) fn cancel_text_insertion(
        &self,
        session_id: SessionId,
    ) -> futures_util::future::BoxFuture<'static, Result<(), BackendError>> {
        let preparation = self.request_insertion_cancel(session_id);
        let registry = Arc::clone(&self.text_insertions);
        let spawner = Arc::clone(&self.deps.task_spawner);
        Box::pin(async move {
            let Some(preparation) = preparation else {
                return Ok(());
            };
            own_voice_effect(
                &spawner,
                Box::pin(async move {
                    match preparation.await {
                        Ok(insertion) => insertion.cancel_registered(registry).await,
                        Err(error) => {
                            // Preparation failed before a native session existed.
                            let mut insertions = registry
                                .lock()
                                .expect("text insertion registry lock poisoned");
                            if insertions
                                .get(&session_id)
                                .and_then(|entry| entry.peek())
                                .is_some_and(
                                    |entry| matches!(entry, Err(current) if current == &error),
                                )
                            {
                                insertions.remove(&session_id);
                            }
                            if error.code == BackendErrorCode::Cancelled {
                                Ok(())
                            } else {
                                Err(error)
                            }
                        }
                    }
                }),
            )
            .await
        })
    }
}

#[cfg(test)]
mod tests;
