type MacLiveCapture = Arc<
    Mutex<Option<tokio::task::JoinHandle<Result<crate::host_document::LiveComposition, String>>>>,
>;

#[derive(Clone)]
pub(crate) struct DesktopTextInserter {
    placement: Arc<EditTargets>,
    backend: BackendSlot,
    insertion_target: Option<crate::selection::SelectionInsertionTarget>,
    frozen_params: Option<FrozenNativeInsertionParams>,

    live_capture: Option<MacLiveCapture>,
}

impl DesktopTextInserter {
    fn new(placement: Arc<EditTargets>, backend: BackendSlot) -> Self {
        Self {
            placement,
            backend,
            insertion_target: None,
            frozen_params: None,

            live_capture: None,
        }
    }

    fn native_params(&self, context: &DictationContext) -> FrozenNativeInsertionParams {
        self.frozen_params
            .clone()
            .unwrap_or_else(|| FrozenNativeInsertionParams::from_context(context))
    }
}

/// Switch ABC only for actual streaming input. A TIS failure is a platform capability
/// downgrade and must not block a one-shot paste that doesn't need TIS; Core reads the
/// supports_streaming receipt and keeps exclusive control of the reconciliation policy.

async fn prepare_streaming_input_source<T: Default, E: std::fmt::Display, F>(
    streaming: bool,
    switch: impl FnOnce() -> F,
) -> (T, bool)
where
    F: std::future::Future<Output = Result<T, E>>,
{
    if !streaming {
        return (T::default(), false);
    }
    match switch().await {
        Ok(previous) => (previous, true),
        Err(error) => {
            log::warn!(
                "[core-adapter] ASCII input source unavailable; use one-shot insertion: {error}"
            );
            (T::default(), false)
        }
    }
}

/// Worker creation follows an already completed TIS switch. Roll back that
/// switch on startup failure, retaining the original error if rollback fails.

async fn start_worker_restoring_on_error<P, W, F>(
    previous: P,
    start: impl FnOnce() -> Result<W, BackendError>,
    restore: impl FnOnce(P) -> F,
) -> Result<(P, W), BackendError>
where
    F: std::future::Future<Output = Result<(), BackendError>>,
{
    match start() {
        Ok(worker) => Ok((previous, worker)),
        Err(error) => {
            if let Err(restore_error) = restore(previous).await {
                log::warn!("[core-adapter] restore input source after worker startup failed: {restore_error}");
            }
            Err(error)
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MacInsertionCompletion {
    Finished(InsertOutcome),
    Cancelled,
}

/// TIS restoration belongs to the terminal effect, never to an individual
/// caller's future. Repeated finish/cancel callers join the same result.

#[derive(Default)]
struct MacInsertionTerminal {
    started: AtomicBool,
    result: std::sync::OnceLock<Result<MacInsertionCompletion, BackendError>>,
    ready: tokio::sync::Notify,
}

impl MacInsertionTerminal {
    fn settle(&self, result: Result<MacInsertionCompletion, BackendError>) {
        if self.result.set(result).is_ok() {
            self.ready.notify_waiters();
        }
    }

    async fn join_or_spawn<F>(
        self: &Arc<Self>,
        effect: impl FnOnce() -> F + Send + 'static,
        spawn: impl FnOnce(BoxFuture<'static, ()>),
    ) -> Result<MacInsertionCompletion, BackendError>
    where
        F: std::future::Future<Output = Result<MacInsertionCompletion, BackendError>>
            + Send
            + 'static,
    {
        if self
            .started
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
        {
            let guard = MacInsertionTerminalGuard(Arc::clone(self));
            spawn(Box::pin(async move {
                guard.settle(effect().await);
            }));
        }
        loop {
            let notified = self.ready.notified();
            if let Some(result) = self.result.get() {
                return result.clone();
            }
            notified.await;
        }
    }
}

struct MacInsertionTerminalGuard(Arc<MacInsertionTerminal>);

impl MacInsertionTerminalGuard {
    fn settle(&self, result: Result<MacInsertionCompletion, BackendError>) {
        self.0.settle(result);
    }
}

impl Drop for MacInsertionTerminalGuard {
    fn drop(&mut self) {
        self.0.settle(Err(BackendError::new(
            BackendErrorCode::Internal,
            "macOS insertion finalization did not complete",
        )));
    }
}

/// Preserve the existing written-text outcome on TIS restoration failure, but
/// always restore after a failed delivery barrier as well. A barrier error must
/// not cause a second insertion of text that may already have been posted.

async fn finish_mac_insertion_after_barrier<B, E, R>(
    barrier: B,
    effect: impl FnOnce() -> E,
    restore: impl FnOnce() -> R,
) -> Result<MacInsertionCompletion, BackendError>
where
    B: std::future::Future<Output = Result<(), BackendError>>,
    E: std::future::Future<Output = Result<MacInsertionCompletion, BackendError>>,
    R: std::future::Future<Output = Result<(), BackendError>>,
{
    let result = match barrier.await {
        Ok(()) => effect().await,
        Err(error) => Err(error),
    };
    if let Err(error) = restore().await {
        log::warn!("[core-adapter] restore input state after insertion failed: {error}");
        if matches!(result, Ok(MacInsertionCompletion::Cancelled)) {
            return Err(error);
        }
    }
    result
}

impl DesktopTextInserter {
    fn capture_bound_target(
        &self,
        session_id: Option<SessionId>,
        preferences: Option<&crate::types::UserPreferences>,
    ) -> Option<CapturedTextTarget> {
        let insertion_target = crate::selection::capture_selection_insertion_target();
        let front_app = crate::selection::front_app_for_target(&insertion_target);
        let freeze = |prefs: &crate::types::UserPreferences| {
            FrozenNativeInsertionParams::from_preferences(prefs, front_app.as_deref())
        };
        let frozen = preferences.map(freeze).or_else(|| {
            self.backend
                .lock()
                .as_ref()
                .and_then(std::sync::Weak::upgrade)
                .map(|backend| freeze(&backend.get_preferences()))
        });
        if crate::selection::selection_insertion_target_is_captured(&insertion_target) {
            if let Some(id) = session_id {
                crate::dictation_references::bind_target(id);
            }
        }

        Some(CapturedTextTarget {
            inserter: Arc::new(Self {
                insertion_target: Some(insertion_target.clone()),
                frozen_params: frozen,

                live_capture: None,

                ..self.clone()
            }),
            host_context: Arc::new(DesktopHostContextAdapter::for_target(
                insertion_target,
                self.backend.clone(),
            )),
        })
    }
}
impl CoreTextInserter for DesktopTextInserter {
    fn resolve_session_policy(
        &self,
        preferences: &crate::types::UserPreferences,
        _front_app: Option<&str>,
    ) -> openless_core::InsertionSessionPolicy {
        {
            let _ = preferences;
            openless_core::InsertionSessionPolicy {
                allow_streaming: true,
                composition_input: false,
            }
        }
    }

    fn dictation_references(
        &self,
        session_id: SessionId,
    ) -> Vec<openless_core::dictation_references::Reference> {
        crate::dictation_references::references(session_id)
    }
    fn enrich_dictation_text(
        &self,
        session_id: SessionId,
        text: String,
        duration_ms: u64,
    ) -> String {
        crate::dictation_references::enrich(session_id, text, duration_ms)
    }
    fn defer_preparation_until_stop(&self) -> bool {
        true
    }
    fn capture_target(&self) -> Option<CapturedTextTarget> {
        self.capture_bound_target(None, None)
    }
    fn capture_target_for_session(&self, session_id: SessionId) -> Option<CapturedTextTarget> {
        self.capture_bound_target(Some(session_id), None)
    }
    fn capture_target_with_preferences(
        &self,
        session_id: SessionId,
        preferences: &crate::types::UserPreferences,
    ) -> Option<CapturedTextTarget> {
        self.capture_bound_target(Some(session_id), Some(preferences))
    }

    fn begin(
        &self,
        session_id: SessionId,
        context: Arc<DictationContext>,
    ) -> BoxFuture<'static, Result<Arc<dyn TextInsertionSession>, BackendError>> {
        let backend = Arc::clone(&self.backend);
        let insertion_target = self.insertion_target.clone();
        let frozen_params = self.native_params(&context);

        let live_capture = self.live_capture.clone();
        let placement = Arc::clone(&self.placement);

        Box::pin(async move {
            // Keep the stable capture-time target while preparing native resources
            // only when this session owns Core's ordered finalization.
            let insertion_target = insertion_target
                .unwrap_or_else(crate::selection::capture_selection_insertion_target);
            placement
                .lock()
                .remember(session_id, insertion_target.clone());
            let (mut previous_input_source, streaming_ready) = {
                let (previous, streaming_ready) = prepare_streaming_input_source(
                    context.insertion.streaming
                        && !crate::dictation_references::active(session_id)
                        && context.uses_llm_polisher()
                        && !context.insertion.composition_input
                        && openless_core::streaming_insert::streaming_insert_eligible(
                        context.insertion.streaming,
                        context.polish.translation_active,
                        context.polish.chinese_script_preference
                            == openless_core::shared_types::ChineseScriptPreference::Traditional,
                        !context.insertion.allow_streaming,
                    ),
                    crate::unicode_keystroke::switch_to_ascii,
                )
                .await;
                (previous, streaming_ready)
            };

            let cancel_requested = Arc::new(AtomicBool::new(false));

            let streaming_worker = if streaming_ready {
                let (previous, worker) = start_worker_restoring_on_error(
                    previous_input_source,
                    || {
                        crate::macos_streaming_input::MacStreamingInput::spawn(
                            insertion_target.clone(),
                            frozen_params.macos_newline_mode,
                            frozen_params.insert_at_current_cursor,
                            Arc::clone(&cancel_requested),
                        )
                    },
                    |previous| async move {
                        crate::unicode_keystroke::restore_input_source(previous)
                            .await
                            .map_err(|error| {
                                BackendError::new(BackendErrorCode::Platform, error.to_string())
                            })
                    },
                )
                .await?;
                previous_input_source = previous;
                // Keep ABC asserted for every batch: reactivating the target
                // can make macOS re-apply the document's CJK input source.
                crate::unicode_keystroke::set_streaming_ascii_guard(true);
                Some(worker)
            } else {
                None
            };

            let live_composition = if context.insertion.composition_input
                && context.insertion.enabled
                && !crate::dictation_references::active(session_id)
            {
                let capture = live_capture.and_then(|capture| capture.lock().take());
                match capture {
                    Some(capture) => capture.await.ok().and_then(Result::ok),
                    None => None,
                }
            } else {
                None
            };
            let session = Arc::new(DesktopTextInsertionSession {
                session_id,
                backend,
                context,
                insertion_target,
                frozen_params,
                finished: Arc::new(AtomicBool::new(false)),

                previous_input_source: Arc::new(Mutex::new(previous_input_source)),

                streaming_ready,

                streaming_worker,

                cancel_requested,

                terminal: Arc::new(MacInsertionTerminal::default()),

                live_composition: Arc::new(Mutex::new(live_composition)),
            });

            Ok(session as Arc<dyn TextInsertionSession>)
        })
    }
}

#[derive(Clone)]
struct DesktopTextInsertionSession {
    session_id: SessionId,
    backend: BackendSlot,
    context: Arc<DictationContext>,
    insertion_target: crate::selection::SelectionInsertionTarget,
    frozen_params: FrozenNativeInsertionParams,
    finished: Arc<AtomicBool>,

    previous_input_source: Arc<Mutex<Option<crate::unicode_keystroke::PreviousInputSource>>>,

    streaming_ready: bool,

    streaming_worker: Option<crate::macos_streaming_input::MacStreamingInput>,

    cancel_requested: Arc<AtomicBool>,

    terminal: Arc<MacInsertionTerminal>,

    live_composition: Arc<Mutex<Option<crate::host_document::LiveComposition>>>,
}

impl DesktopTextInsertionSession {
    fn composition_in_use(&self) -> bool {
        false
    }

    fn composition_conflicted(&self) -> bool {
        false
    }

    fn composition_cleanup_required(&self) -> bool {
        false
    }

    fn restore_insertion_target(&self) -> Result<(), BackendError> {
        if self.cancel_requested.load(Ordering::Acquire)
            || crate::selection::selection_insertion_target_is_cancelled(&self.insertion_target)
        {
            return Err(BackendError::new(
                BackendErrorCode::Cancelled,
                "dictation was cancelled before text insertion",
            ));
        }
        if self.frozen_params.insert_at_current_cursor {
            return Ok(());
        }
        crate::selection::reactivate_dictation_insertion_target(&self.insertion_target)
            .then_some(())
            .ok_or_else(|| {
                BackendError::new(
                    BackendErrorCode::Platform,
                    "original text insertion target is unavailable",
                )
            })
    }

    async fn write_chunk(&self, text: String) -> Result<InsertWriteResult, BackendError> {
        if crate::dictation_references::active(self.session_id) {
            return Err(BackendError::new(
                BackendErrorCode::Unsupported,
                "materials require ordered final delivery",
            ));
        }

        {
            // A write future may have been created before a terminal caller
            // sealed the session but only polled afterwards.
            if self.finished.load(Ordering::Acquire) {
                return Err(BackendError::new(
                    BackendErrorCode::Cancelled,
                    "text insertion session is closed",
                ));
            }
            let worker = self.streaming_worker.as_ref().ok_or_else(|| {
                BackendError::new(
                    BackendErrorCode::Unsupported,
                    "macOS streaming insertion is unavailable",
                )
            })?;
            worker.write(text).await
        }
    }

    async fn insert_final(&self, text: String) -> Result<InsertOutcome, BackendError> {
        {
            let parts = crate::dictation_references::delivery_plan(self.session_id, &text);
            if let Some(parts) = crate::insertion::material_delivery::prepare(parts, || {
                self.restore_insertion_target()
            })? {
                let target = self.insertion_target.clone();
                let restore = self.frozen_params.restore_clipboard_after_paste;
                let shortcut = self.frozen_params.paste_shortcut;
                let insert_at_current_cursor = self.frozen_params.insert_at_current_cursor;
                return executor()
                    .spawn_blocking(move || {
                        if crate::selection::selection_insertion_target_is_cancelled(&target) {
                            return Err(BackendError::new(
                                BackendErrorCode::Cancelled,
                                "dictation was cancelled before material delivery",
                            ));
                        }
                        if !insert_at_current_cursor
                            && !crate::selection::material_insertion_target_is_current(&target)
                        {
                            return Err(BackendError::new(
                                BackendErrorCode::InvalidState,
                                "original material target changed",
                            )
                            .target_unavailable());
                        }
                        let expected_position = if insert_at_current_cursor {
                            None
                        } else {
                            crate::host_document::focused_input_position()
                        };
                        let continuity = crate::insertion::material_delivery::TargetContinuity::new(
                            expected_position,
                            || {
                                if insert_at_current_cursor {
                                    !crate::selection::selection_insertion_target_is_cancelled(
                                        &target,
                                    )
                                } else {
                                    crate::selection::material_insertion_target_is_current(&target)
                                }
                            },
                            crate::host_document::focused_input_position,
                            openless_core::dictation_references::observed_input_epoch,
                        );
                        map_insert_status(
                            crate::insertion::TextInserter::new()
                                .insert_materials(&parts, restore, shortcut, continuity),
                        )
                    })
                    .await
                    .map_err(|error| {
                        BackendError::new(BackendErrorCode::Internal, error.to_string())
                    })?;
            }
        }

        if let Err(error) = self.restore_insertion_target() {
            if error.code == BackendErrorCode::Cancelled {
                return Err(error);
            }
            // When the original target is unavailable, copy only — never paste or send keystrokes to the current focus.

            {
                log::warn!("[core-adapter] copying transcript to clipboard: {error}");
                return self.copy_fallback(text).await;
            }
        }

        {
            let restore = self.frozen_params.restore_clipboard_after_paste;
            let shortcut = self.frozen_params.paste_shortcut;
            let target = self.insertion_target.clone();
            let cancelled = self.cancel_requested.clone();
            executor()
                .spawn_blocking(move || {
                    // Stable ordinary paste treats successful dispatch as delivery on macOS.
                    // Keep the shared clipboard lease and restore protection for every app path.
                    let status = crate::insertion::TextInserter::new().insert_guarded(
                        &text,
                        restore,
                        shortcut,
                        None,
                        || {
                            !cancelled.load(Ordering::Acquire)
                                && !crate::selection::selection_insertion_target_is_cancelled(
                                    &target,
                                )
                        },
                    );

                    let status = if status == crate::types::InsertStatus::PasteSent {
                        crate::types::InsertStatus::Inserted
                    } else {
                        status
                    };
                    map_insert_status(status)
                })
                .await
                .map_err(|error| {
                    BackendError::new(
                        BackendErrorCode::Internal,
                        format!("join Desktop insertion task: {error}"),
                    )
                })?
        }
    }

    async fn copy_fallback(&self, text: String) -> Result<InsertOutcome, BackendError> {
        let target = self.insertion_target.clone();
        executor()
            .spawn_blocking(move || guarded_copy(&target, &text))
            .await
            .map_err(|error| {
                BackendError::new(
                    BackendErrorCode::Internal,
                    format!("join Desktop clipboard fallback task: {error}"),
                )
            })?
    }

    async fn restore_platform_state(&self) -> Result<(), BackendError> {
        {
            // Drop the guard first or it would fight the restore below.
            crate::unicode_keystroke::set_streaming_ascii_guard(false);
            let previous_input_source = self.previous_input_source.lock().take();
            crate::unicode_keystroke::restore_input_source(previous_input_source)
                .await
                .map_err(|error| {
                    BackendError::new(BackendErrorCode::Platform, error.to_string())
                })?;
        }
        Ok(())
    }

    async fn finalize_mac(
        self,
        final_text: Option<String>,
    ) -> Result<MacInsertionCompletion, BackendError> {
        self.finished.store(true, Ordering::Release);
        if final_text.is_none() {
            // Separate from the normal finished latch: normal finish must not
            // cancel Write commands already accepted by the worker's queue.
            self.cancel_requested.store(true, Ordering::Release);
        }
        let terminal = Arc::clone(&self.terminal);
        terminal
            .join_or_spawn(
                move || async move {
                    let worker = self.streaming_worker.clone();
                    let session = &self;
                    finish_mac_insertion_after_barrier(
                        async move {
                            match worker {
                                Some(worker) => worker.finish().await,
                                None => Ok(()),
                            }
                        },
                        move || async move {
                            if session.cancel_requested.load(Ordering::Acquire) {
                                return Ok(MacInsertionCompletion::Cancelled);
                            }
                            finish_mac_final_text(final_text, |text| session.insert_final(text))
                                .await
                        },
                        || session.restore_platform_state(),
                    )
                    .await
                },
                |task| {
                    executor().spawn(task);
                },
            )
            .await
    }
}

/// Core passes only the undelivered suffix here; an empty suffix is already delivered.
/// Final delivery must not probe AX composition support or replace earlier streamed text.

async fn finish_mac_final_text<F>(
    text: Option<String>,
    insert: impl FnOnce(String) -> F,
) -> Result<MacInsertionCompletion, BackendError>
where
    F: std::future::Future<Output = Result<InsertOutcome, BackendError>>,
{
    match text {
        Some(text) if !text.is_empty() => insert(text).await.map(MacInsertionCompletion::Finished),
        Some(_) => Ok(MacInsertionCompletion::Finished(InsertOutcome::Inserted)),
        None => Ok(MacInsertionCompletion::Cancelled),
    }
}

fn replace_live_composition(
    slot: &mut Option<crate::host_document::LiveComposition>,
    text: &str,
) -> Result<(), String> {
    replace_unwritten_target(
        slot,
        text,
        crate::host_document::LiveComposition::capture,
        |live, value| live.replace(value),
        |live| live.has_written(),
    )
}

fn replace_unwritten_target<T>(
    slot: &mut Option<T>,
    text: &str,
    capture: impl FnOnce() -> Result<T, String>,
    mut replace: impl FnMut(&mut T, &str) -> Result<(), String>,
    written: impl Fn(&T) -> bool,
) -> Result<(), String> {
    if let Some(live) = slot.as_mut() {
        match replace(live, text) {
            Ok(()) => return Ok(()),
            Err(error) if written(live) => return Err(error),
            Err(_) => *slot = None,
        }
    }
    let mut live = capture()?;
    let result = replace(&mut live, text);
    *slot = Some(live);
    result
}

impl TextInsertionSession for DesktopTextInsertionSession {
    fn retains_cleanup_on_terminal_error(&self) -> bool {
        self.frozen_params.retains_cleanup_on_terminal_error()
    }

    fn supports_streaming(&self) -> bool {
        {
            self.streaming_ready
        }
    }

    fn supports_zero_typed_final_fallback(&self) -> bool {
        true
    }

    fn write(&self, text: String) -> BoxFuture<'static, Result<InsertWriteResult, BackendError>> {
        if self.finished.load(Ordering::Acquire) {
            return Box::pin(async {
                Err(BackendError::new(
                    BackendErrorCode::Cancelled,
                    "text insertion session is closed",
                ))
            });
        }
        let session = self.clone();
        Box::pin(async move { session.write_chunk(text).await })
    }

    fn update_composition(&self, text: String) -> BoxFuture<'static, Result<(), BackendError>> {
        let session = self.clone();
        Box::pin(async move {
            if session.finished.load(Ordering::Acquire) {
                return Err(BackendError::new(
                    BackendErrorCode::Cancelled,
                    "live input is closed",
                ));
            }
            executor()
                .spawn_blocking(move || {
                    let mut live = session.live_composition.lock();
                    if session.finished.load(Ordering::Acquire)
                        || session.cancel_requested.load(Ordering::Acquire)
                    {
                        return Err("live input is closed".to_string());
                    }
                    match replace_live_composition(&mut live, &text) {
                        Err(_) if live.as_ref().is_none_or(|target| !target.has_written()) => {
                            Ok(())
                        }
                        result => result,
                    }
                })
                .await
                .map_err(|e| BackendError::new(BackendErrorCode::Platform, e.to_string()))?
                .map_err(|e| BackendError::new(BackendErrorCode::Platform, e))
        })
    }

    fn copy(&self, text: String) -> BoxFuture<'static, Result<(), BackendError>> {
        let session = self.clone();
        Box::pin(async move { session.copy_fallback(text).await.map(|_| ()) })
    }

    fn finish(
        &self,
        final_text: String,
    ) -> BoxFuture<'static, Result<InsertOutcome, BackendError>> {
        let session = self.clone();
        Box::pin(async move {
            {
                match session.finalize_mac(Some(final_text)).await? {
                    MacInsertionCompletion::Finished(outcome) => Ok(outcome),
                    MacInsertionCompletion::Cancelled => Err(BackendError::new(
                        BackendErrorCode::Cancelled,
                        "text insertion session was cancelled before completion",
                    )),
                }
            }
        })
    }

    fn cancel(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        self.cancel_requested.store(true, Ordering::Release);
        self.insertion_target
            .cancelled
            .store(true, Ordering::Release);
        let session = self.clone();
        Box::pin(async move {
            {
                session.finalize_mac(None).await.map(|_| ())
            }
        })
    }
}

fn map_insert_status(status: crate::types::InsertStatus) -> Result<InsertOutcome, BackendError> {
    match status {
        crate::types::InsertStatus::Inserted => Ok(InsertOutcome::Inserted),
        crate::types::InsertStatus::PasteSent => Ok(InsertOutcome::PasteSent),
        crate::types::InsertStatus::CopiedFallback => Ok(InsertOutcome::CopiedFallback),
        crate::types::InsertStatus::Failed | crate::types::InsertStatus::NotRequested => Err(
            BackendError::new(BackendErrorCode::Platform, "Desktop text insertion failed"),
        ),
    }
}

#[derive(Default)]
struct DesktopHostContextAdapter {
    target: Option<crate::selection::SelectionInsertionTarget>,

    document_range: Option<(u64, u64)>,

    backend: BackendSlot,
}

impl DesktopHostContextAdapter {
    fn for_target(
        target: crate::selection::SelectionInsertionTarget,
        backend: BackendSlot,
    ) -> Self {
        let document_range = crate::selection::target_identity(&target)
            .and_then(|identity| identity.selection)
            .filter(|range| range.unit == openless_core::host_document::target::HostTextUnit::Utf16)
            .map(|range| (range.start, range.length));
        Self {
            target: Some(target),

            document_range,

            backend,
        }
    }
}

impl openless_core::HostContextAdapter for DesktopHostContextAdapter {
    fn capture_document_context(
        &self,
    ) -> BoxFuture<'static, Option<openless_core::host_document::CursorContext>> {
        let target = self.target.clone();
        let range = self.document_range;
        let backend = self.backend.clone();
        Box::pin(async move {
            let (target, range) = (target?, range?);
            tokio::time::timeout(
                std::time::Duration::from_millis(250),
                executor().spawn_blocking(move || {
                    let allowed = || {
                        let backend = backend.lock().as_ref().and_then(std::sync::Weak::upgrade);
                        backend
                            .is_some_and(|backend| backend.get_preferences().cursor_context_enabled)
                    };
                    if !allowed() {
                        return None;
                    }
                    let context = crate::host_document::macos::capture_document_context(
                        &target,
                        range,
                        crate::host_document::DEFAULT_BUDGET_CHARS,
                    );
                    if allowed() {
                        context
                    } else {
                        None
                    }
                }),
            )
            .await
            .ok()?
            .ok()
            .flatten()
        })
    }

    fn capture_input_location(&self) -> BoxFuture<'static, Option<String>> {
        let target = self.target.clone();
        Box::pin(async move {
            let target = target?;
            executor()
                .spawn_blocking(move || {
                    crate::browser_scene::input_kind(&target)?
                        .location()
                        .map(str::to_owned)
                })
                .await
                .ok()
                .flatten()
        })
    }

    fn target_identity(&self) -> Option<openless_core::host_document::target::HostTargetIdentity> {
        crate::selection::target_identity(self.target.as_ref()?)
    }

    fn validate_target(
        &self,
    ) -> BoxFuture<'static, openless_core::host_document::target::HostTargetValidation> {
        let target = self.target.clone();
        Box::pin(async move {
            use openless_core::host_document::target::HostTargetValidation;
            let Some(target) = target else {
                return HostTargetValidation::Unavailable;
            };
            executor()
                .spawn_blocking(move || crate::selection::validate_target(&target))
                .await
                .unwrap_or(HostTargetValidation::Unavailable)
        })
    }

    fn input_app(&self) -> Option<openless_core::app_style_routing::InputApp> {
        crate::selection::input_app_for_target(self.target.as_ref()?)
    }

    fn capture(
        &self,
        include_cursor: bool,
    ) -> BoxFuture<'static, Result<openless_core::HostContextCapture, BackendError>> {
        let target = self.target.clone();

        Box::pin(async move {
            let front_app = match target.as_ref() {
                Some(target) => crate::selection::front_app_for_target(target),
                None => crate::selection::current_front_app(),
            };

            // macOS text is read only through the structured frozen-owner
            // method. Failure must not retry via a freshly focused element.

            let cursor_context = {
                let _ = include_cursor;
                None
            };

            Ok(openless_core::HostContextCapture {
                front_app,
                cursor_context,
            })
        })
    }
}
