use super::*;

pub(super) fn retire_models(model_store: Option<&openless_core::ModelStore>) {
    if let Some(store) = model_store {
        let mut roots = vec![store.models_root_dir()];
        if let Ok(root) = crate::persistence::default_models_root() {
            roots.push(root);
        }
        roots.sort();
        roots.dedup();
        for root in roots {
            if let Err(error) = store.retire_generic_local_models(&root) {
                log::error!("[local-asr-retirement] cleanup will retry next startup: {error}");
            }
        }
    }
    if let Err(error) = crate::persistence::CredentialsVault::retire_macos_local_asr() {
        log::error!("[local-asr-retirement] credential migration will retry: {error}");
    }
}
pub(super) fn install(
    dependencies: &mut openless_core::BackendDependencies,
    app: &AppHandleSlot,
    backend: &BackendSlot,
    transcription: &openless_core::TranscriptionRouter,
    model_store: Option<Arc<openless_core::ModelStore>>,
    preferences: Arc<openless_core::PreferencesStore>,
) {
    let runtime = crate::asr::local::experimental::ExperimentalNativeRuntime::new(preferences);
    dependencies.services.experimental_asr = model_store.as_ref().and_then(|store| {
        let path = crate::persistence::data_dir()
            .ok()?
            .join("experimental-asr.json");
        let service = match openless_core::experimental_asr::ExperimentalAsrService::new(
            Arc::clone(store),
            Arc::clone(&dependencies.credential_store),
            runtime.clone(),
            Arc::clone(&dependencies.task_spawner),
            path,
        ) {
            Ok(service) => service,
            Err(error) => {
                log::error!("[experimental-asr] cannot load settings: {error}");
                return None;
            }
        };
        let engine: Arc<dyn TranscriptionEngine> = Arc::new(
            crate::asr::local::experimental::ExperimentalTranscriptionEngine {
                models: Arc::clone(&service),
                runtime: Arc::clone(&runtime),
            },
        );
        for model in openless_core::experimental_asr::ExperimentalAsrModel::ALL {
            transcription
                .register(model.provider_type(), Arc::clone(&engine))
                .expect("experimental provider ID");
        }
        let channel_backend = Arc::clone(backend);
        service.set_channel_change_handler(Arc::new(move || {
            let backend = channel_backend
                .lock()
                .as_ref()
                .and_then(std::sync::Weak::upgrade);
            Box::pin(async move {
                if let Some(backend) = backend {
                    if let Err(error) = backend.refresh_and_publish_credentials().await {
                        log::warn!("[experimental-asr] credential status refresh failed: {error}");
                    }
                }
            })
        }));
        service.resume();
        Some(service)
    });
    let model_backend = Arc::clone(backend);
    transcription
        .register(
            crate::asr::apple_speech::PROVIDER_ID,
            Arc::new(crate::asr::apple_speech::AppleSpeechTranscriptionEngine {
                model_progress: Arc::new(move |progress| {
                    let backend = model_backend
                        .lock()
                        .as_ref()
                        .and_then(std::sync::Weak::upgrade);
                    if let Some(backend) = backend {
                        backend.publish_local_asr_prepare_progress(progress);
                    }
                }),
            }),
        )
        .expect("Apple system speech provider ID");
    dependencies.local_asr_runtime = Some(Arc::new(NativeLocalAsrRuntimeAdapter { runtime }));
    dependencies.services.host_context = Arc::new(NativeHostContextAdapter::default());
    dependencies.services.edit_observation = Arc::new(NativeEditObservationAdapter::default());
    dependencies.text_inserter = Arc::new(NativeTextInserter::new(app.clone(), backend.clone()));
}

struct NativeLocalAsrRuntimeAdapter {
    runtime: Arc<crate::asr::local::experimental::ExperimentalNativeRuntime>,
}

impl openless_core::ModelRuntimeAdapter for NativeLocalAsrRuntimeAdapter {
    fn sherpa_library(&self) -> Option<Arc<dyn openless_core::SherpaLibrary>> {
        Some(Arc::new(openless_sherpa_engine::Library(
            crate::persistence::data_dir().ok()?,
        )))
    }

    fn download_native_model(
        &self,
        _: openless_core::LocalAsrTarget,
        _: openless_core::FoundryRuntimeSource,
        _: openless_core::ModelPrepareProgressSink,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        Box::pin(async {
            Err(BackendError::new(
                BackendErrorCode::Unsupported,
                "Foundry is only available on Windows",
            ))
        })
    }

    fn inspect_native_models(
        &self,
        targets: Vec<openless_core::LocalAsrTarget>,
    ) -> BoxFuture<'static, Result<Vec<openless_core::NativeModelState>, BackendError>> {
        Box::pin(async move {
            Ok(targets
                .into_iter()
                .filter(|t| t.runtime == openless_core::LocalAsrRuntime::Foundry)
                .map(|target| openless_core::NativeModelState {
                    target,
                    installed: false,
                    size_bytes: None,
                    display_name: None,
                })
                .collect())
        })
    }

    fn native_model_dir(
        &self,
        target: openless_core::LocalAsrTarget,
        fallback: PathBuf,
    ) -> BoxFuture<'static, Result<PathBuf, BackendError>> {
        Box::pin(async move {
            if target.runtime == openless_core::LocalAsrRuntime::Foundry {
                return Err(foundry_unavailable(&target));
            }
            Ok(fallback)
        })
    }

    fn delete_native_model(
        &self,
        target: openless_core::LocalAsrTarget,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        Box::pin(async move { Err(foundry_unavailable(&target)) })
    }

    fn runtime_status(
        &self,
        settings: openless_core::LocalAsrSettings,
        _: PathBuf,
    ) -> BoxFuture<'static, Result<openless_core::LocalAsrRuntimeStatus, BackendError>> {
        let loaded = settings.runtime == openless_core::LocalAsrRuntime::SherpaOnnx
            && self.runtime.sherpa_library_in_use();
        Box::pin(async move {
            let foundry = settings.runtime == openless_core::LocalAsrRuntime::Foundry;
            Ok(openless_core::LocalAsrRuntimeStatus {
                runtime: settings.runtime,
                provider_id: settings.provider_id,
                active_model: settings.active_model,
                keep_loaded_secs: settings.keep_loaded_secs,
                runtime_source: foundry.then(|| settings.runtime_source.unwrap_or_default()),
                error: foundry.then(|| "Foundry Local Whisper is only available on Windows".into()),
                available: false,
                loaded,
                restart_required: false,
                model_id: None,
                endpoint: None,
                operation: None,
                last_error: None,
                last_prepare_ms: None,
                last_transcribe_ms: None,
                last_audio_ms: None,
            })
        })
    }

    fn cancel_prepare(
        &self,
        runtime: openless_core::LocalAsrRuntime,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        Box::pin(async move {
            if runtime == openless_core::LocalAsrRuntime::Generic {
                return Err(BackendError::new(
                    BackendErrorCode::Unsupported,
                    "generic local ASR preload has no separate prepare cancellation",
                ));
            }
            Ok(())
        })
    }

    fn prepare(
        &self,
        target: openless_core::LocalAsrTarget,
        _: openless_core::FoundryRuntimeSource,
        _: PathBuf,
        _: openless_core::ModelPrepareProgressSink,
    ) -> BoxFuture<'static, Result<String, BackendError>> {
        Box::pin(async move {
            match target.runtime {
                openless_core::LocalAsrRuntime::Foundry => Err(foundry_unavailable(&target)),
                openless_core::LocalAsrRuntime::SherpaOnnx => Err(BackendError::new(
                    BackendErrorCode::Unsupported,
                    "Sherpa-ONNX dictation is unavailable on macOS",
                )),
                openless_core::LocalAsrRuntime::Generic => Err(BackendError::new(
                    BackendErrorCode::Unsupported,
                    "Legacy local ASR has been retired",
                )),
            }
        })
    }

    fn release(
        &self,
        _: openless_core::LocalAsrRuntime,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        Box::pin(async { Ok(()) })
    }
}

fn foundry_unavailable(target: &openless_core::LocalAsrTarget) -> BackendError {
    BackendError::new(
        BackendErrorCode::Platform,
        format!(
            "Foundry Local Whisper is only available on Windows: {}",
            target.model_id()
        ),
    )
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct FrozenNativeInsertionParams {
    macos_newline_mode: openless_core::shared_types::MacosNewlineMode,
    insert_at_current_cursor: bool,
    auto_enter_after_insert: bool,
    restore_clipboard_after_paste: bool,
    paste_shortcut: openless_core::shared_types::PasteShortcut,
}

impl FrozenNativeInsertionParams {
    fn from_preferences(
        preferences: &crate::types::UserPreferences,
        front_app: Option<&str>,
    ) -> Self {
        Self {
            macos_newline_mode: openless_core::streaming_insert::resolve_macos_newline_mode(
                preferences.macos_newline_mode,
                front_app,
            ),
            insert_at_current_cursor: preferences.insert_at_current_cursor,
            auto_enter_after_insert: preferences.auto_enter_after_insert,
            restore_clipboard_after_paste: preferences.restore_clipboard_after_paste,
            paste_shortcut: preferences.paste_shortcut,
        }
    }

    fn from_context(context: &DictationContext) -> Self {
        Self {
            macos_newline_mode: context.insertion.macos_newline_mode,
            insert_at_current_cursor: context.insertion.insert_at_current_cursor,
            auto_enter_after_insert: context.insertion.auto_enter_after_insert,
            restore_clipboard_after_paste: context.insertion.restore_clipboard_after_paste,
            paste_shortcut: context.insertion.paste_shortcut,
        }
    }
}

#[derive(Clone)]
pub(crate) struct NativeTextInserter {
    references: Option<Arc<crate::dictation_references::TargetLease>>,
    app: AppHandleSlot,
    backend: BackendSlot,
    insertion_target: Option<crate::selection::SelectionInsertionTarget>,
    frozen_params: Option<FrozenNativeInsertionParams>,
}

#[derive(Default)]
struct NativeEditObservationAdapter {
    watcher: Mutex<Option<crate::host_document::EditWatcher>>,
}

impl EditObservationAdapter for NativeEditObservationAdapter {
    fn arm(
        &self,
        typed_text: String,
        sink: Arc<dyn EditObservationSink>,
    ) -> Result<(), BackendError> {
        *self.watcher.lock() = crate::host_document::watch_for_edits(
            typed_text,
            sink.observation_duration(),
            move |edit| sink.publish(edit),
        );
        Ok(())
    }

    fn disarm(&self) {
        *self.watcher.lock() = None;
    }
}

impl NativeTextInserter {
    fn new(app: AppHandleSlot, backend: BackendSlot) -> Self {
        Self {
            app,
            backend,
            insertion_target: None,
            references: None,
            frozen_params: None,
        }
    }

    fn native_params(&self, context: &DictationContext) -> FrozenNativeInsertionParams {
        let mut params = self
            .frozen_params
            .clone()
            .unwrap_or_else(|| FrozenNativeInsertionParams::from_context(context));
        params.auto_enter_after_insert &= context.insertion.auto_enter_after_insert;
        params
    }
}

#[cfg(test)]
mod frozen_native_insertion_tests {
    use super::*;
    use openless_core::shared_types::{
        MacosNewlineMode, PasteShortcut, WindowsInsertionMode, WindowsSendInputNewlineMode,
    };

    #[test]
    fn windows_preferences_do_not_enable_macos_live_composition() {
        openless_host_profiles::platform_policy::install().unwrap();
        for mode in [
            WindowsInsertionMode::Tsf,
            WindowsInsertionMode::SendInput,
            WindowsInsertionMode::Paste,
        ] {
            for (composition, follow_cursor) in
                [(false, false), (true, false), (false, true), (true, true)]
            {
                let captured = crate::types::UserPreferences {
                    windows_insertion_mode: mode,
                    windows_composition_input: composition,
                    insert_at_current_cursor: follow_cursor,
                    ..openless_core::UserPreferences::default_for_profile(
                        &crate::build_identity::platform_profile(),
                    )
                };
                let mut inserter = NativeTextInserter::new(app_handle_slot(), backend_slot());
                inserter.frozen_params = Some(FrozenNativeInsertionParams::from_preferences(
                    &captured, None,
                ));
                let changed = crate::types::UserPreferences {
                    windows_insertion_mode: if mode == WindowsInsertionMode::SendInput {
                        WindowsInsertionMode::Tsf
                    } else {
                        WindowsInsertionMode::SendInput
                    },
                    windows_composition_input: !composition,
                    insert_at_current_cursor: !follow_cursor,
                    ..captured
                };
                let policy = inserter.resolve_session_policy(&changed, Some("later focused app"));
                assert_eq!(policy.allow_streaming, !follow_cursor);
                assert!(!policy.composition_input);
                inserter.frozen_params = None;
                let uncaptured = inserter.resolve_session_policy(&changed, None);
                assert_eq!(uncaptured.allow_streaming, follow_cursor);
                assert!(!uncaptured.composition_input);
            }
        }
    }

    #[test]
    fn deferred_native_options_keep_the_capture_snapshot_and_original_terminal() {
        openless_host_profiles::platform_policy::install().unwrap();
        let captured = crate::types::UserPreferences {
            macos_newline_mode: MacosNewlineMode::Auto,
            windows_insertion_mode: WindowsInsertionMode::Tsf,
            windows_sendinput_newline_mode: WindowsSendInputNewlineMode::ShiftEnter,
            windows_composition_input: true,
            allow_non_tsf_insertion_fallback: false,
            restore_clipboard_after_paste: false,
            paste_shortcut: PasteShortcut::ShiftInsert,
            ..openless_core::UserPreferences::default_for_profile(
                &crate::build_identity::platform_profile(),
            )
        };
        let frozen = FrozenNativeInsertionParams::from_preferences(
            &captured,
            Some("Terminal (com.apple.Terminal)"),
        );
        let mut inserter = NativeTextInserter::new(app_handle_slot(), backend_slot());
        inserter.frozen_params = Some(frozen.clone());
        let mut later = DictationContext::default();
        later.insertion.macos_newline_mode = MacosNewlineMode::ShiftReturn;
        later.insertion.windows_insertion_mode = WindowsInsertionMode::Paste;
        later.insertion.windows_sendinput_newline_mode = WindowsSendInputNewlineMode::CrLf;
        later.insertion.composition_input = false;
        later.insertion.allow_non_tsf_fallback = true;
        later.insertion.restore_clipboard_after_paste = true;
        later.insertion.paste_shortcut = PasteShortcut::CtrlV;
        let deferred = inserter.native_params(&later);
        assert_eq!(deferred, frozen);
        assert_eq!(deferred.macos_newline_mode, MacosNewlineMode::LineFeed);
        inserter.frozen_params = None;
        let uncaptured = inserter.native_params(&later);
        assert_eq!(
            uncaptured,
            FrozenNativeInsertionParams::from_context(&later)
        );
        assert_ne!(uncaptured, frozen);
    }
}

async fn prepare_streaming_input_source<T, E: std::fmt::Display, F>(
    streaming: bool,
    acquire: impl FnOnce() -> F,
) -> (Option<T>, bool)
where
    F: std::future::Future<Output = Result<T, E>>,
{
    if !streaming {
        return (None, false);
    }
    match acquire().await {
        Ok(lease) => (Some(lease), true),
        Err(error) => {
            log::warn!(
                "[core-adapter] ASCII input source unavailable; use one-shot insertion: {error}"
            );
            (None, false)
        }
    }
}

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

struct MacosStreamingPolicyInputs<'a> {
    newline_mode: openless_core::shared_types::MacosNewlineMode,
    insert_at_current_cursor: bool,
    bundle_id: Option<&'a str>,
    front_app: Option<&'a str>,
    read_only_target: bool,
    has_non_empty_selection: bool,
}

fn macos_streaming_policy_allows(inputs: MacosStreamingPolicyInputs<'_>) -> bool {
    use openless_core::shared_types::MacosNewlineMode;
    if inputs.insert_at_current_cursor || inputs.read_only_target || inputs.has_non_empty_selection
    {
        return false;
    }
    // T3's composer can rebuild the accessibility tree between streamed
    // chunks. Use a single guarded paste, preserving multiline text and IME.
    if inputs
        .bundle_id
        .is_some_and(|id| id.eq_ignore_ascii_case("com.t3tools.t3code"))
    {
        return false;
    }
    if crate::selection::is_terminal_target_metadata(inputs.bundle_id, inputs.front_app) {
        return false;
    }
    let resolved_newline = openless_core::streaming_insert::resolve_macos_newline_mode(
        inputs.newline_mode,
        inputs.front_app,
    );
    matches!(resolved_newline, MacosNewlineMode::ShiftReturn)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MacInsertionCompletion {
    Finished(InsertOutcome),
    Cancelled,
}

struct PendingReturn {
    epoch: u64,
    target: crate::selection::SelectionInsertionTarget,
    baseline: Option<Arc<crate::host_document::macos::PasteReceipt>>,
    text: zeroize::Zeroizing<String>,
}

/// Reading the editor and submitting Return are separate decisions. A sent
/// shortcut alone proves neither. Never issue another edit from this path.
fn settle_mac_paste(
    outcome: InsertOutcome,
    epoch: Option<u64>,
    allow_return: bool,
    current: impl Fn() -> bool,
    readback: impl FnOnce() -> bool,
) -> (InsertOutcome, Option<u64>) {
    if outcome != InsertOutcome::PasteSent || !current() || !readback() || !current() {
        return (outcome, None);
    }
    (InsertOutcome::Inserted, epoch.filter(|_| allow_return))
}

fn observe_mac_paste(
    outcome: InsertOutcome,
    target: &crate::selection::SelectionInsertionTarget,
    text: &str,
    baseline: Option<&crate::host_document::macos::PasteReceipt>,
    epoch: Option<u64>,
    allow_return: bool,
) -> (InsertOutcome, Option<u64>) {
    let Some(baseline) = baseline else {
        return (outcome, None);
    };
    let current = || {
        !crate::selection::selection_insertion_target_is_cancelled(target)
            && openless_core::dictation_references::observed_input_epoch() == epoch
    };
    settle_mac_paste(
        outcome,
        epoch,
        allow_return && baseline.permits_return(),
        current,
        || crate::host_document::macos::observe_paste_receipt(target, text, baseline, epoch),
    )
}

#[derive(Default)]
struct MacInsertionTerminal {
    pending_return: Mutex<Option<PendingReturn>>,
    started: AtomicBool,
    result: std::sync::OnceLock<Result<MacInsertionCompletion, BackendError>>,
    ready: tokio::sync::Notify,
}

impl MacInsertionTerminal {
    // Consume the receipt even when the monitor disappeared or the user typed.
    // A later request must never submit text on behalf of a stale session.
    fn take_return(&self, observed: Option<u64>) -> Option<PendingReturn> {
        self.pending_return
            .lock()
            .take()
            .filter(|r| Some(r.epoch) == observed)
    }

    fn settle(&self, result: Result<MacInsertionCompletion, BackendError>) {
        if self.result.set(result).is_ok() {
            self.ready.notify_waiters();
        }
    }

    #[cfg(test)]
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
        self.join_or_spawn_on_claim(|| {}, effect, spawn).await
    }

    async fn join_or_spawn_on_claim<F>(
        self: &Arc<Self>,
        on_claim: impl FnOnce(),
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
            on_claim();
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

#[cfg(test)]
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
    finish_mac_insertion_with_barrier(barrier, |()| effect(), restore).await
}

async fn finish_mac_insertion_with_barrier<T, B, E, R>(
    barrier: B,
    effect: impl FnOnce(T) -> E,
    restore: impl FnOnce() -> R,
) -> Result<MacInsertionCompletion, BackendError>
where
    B: std::future::Future<Output = Result<T, BackendError>>,
    E: std::future::Future<Output = Result<MacInsertionCompletion, BackendError>>,
    R: std::future::Future<Output = Result<(), BackendError>>,
{
    let result = match barrier.await {
        Ok(summary) => effect(summary).await,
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

impl NativeTextInserter {
    fn capture_bound_target(
        &self,
        session_id: Option<SessionId>,
        preferences: Option<&crate::types::UserPreferences>,
    ) -> Option<CapturedTextTarget> {
        // An optional document context belongs to the recording. It must not
        // become an input-field requirement when following the current caret.
        let follow = preferences.is_some_and(|prefs| prefs.insert_at_current_cursor);
        let follow_epoch = follow
            .then(openless_core::dictation_references::observed_input_epoch)
            .flatten();
        let insertion_target = crate::selection::capture_dictation_origin(follow);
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
        let references = session_id
            .filter(|_| crate::selection::selection_insertion_target_is_captured(&insertion_target))
            .map(crate::dictation_references::bind_target);
        Some(CapturedTextTarget {
            inserter: Arc::new(Self {
                insertion_target: Some(insertion_target.clone()),
                references,
                frozen_params: frozen,

                ..self.clone()
            }),
            host_context: Arc::new(NativeHostContextAdapter {
                follow_epoch,
                ..NativeHostContextAdapter::for_target(insertion_target, self.backend.clone())
            }),
        })
    }
}
impl CoreTextInserter for NativeTextInserter {
    fn resolve_session_policy(
        &self,
        preferences: &crate::types::UserPreferences,
        front_app: Option<&str>,
    ) -> openless_core::InsertionSessionPolicy {
        let (
            newline_mode,
            insert_at_current_cursor,
            bundle_id,
            effective_front_app,
            read_only_target,
            has_non_empty_selection,
        ) = match (&self.frozen_params, &self.insertion_target) {
            (Some(frozen), Some(target)) => (
                frozen.macos_newline_mode,
                frozen.insert_at_current_cursor,
                crate::selection::bundle_id_for_target(target),
                crate::selection::front_app_for_target(target),
                crate::selection::is_read_only_target(target),
                crate::selection::has_non_empty_captured_selection(target),
            ),
            (Some(frozen), None) => (
                frozen.macos_newline_mode,
                frozen.insert_at_current_cursor,
                None,
                None,
                false,
                false,
            ),
            (None, Some(target)) => {
                let target_front = crate::selection::front_app_for_target(target);
                (
                    openless_core::streaming_insert::resolve_macos_newline_mode(
                        preferences.macos_newline_mode,
                        target_front.as_deref().or(front_app),
                    ),
                    preferences.insert_at_current_cursor,
                    crate::selection::bundle_id_for_target(target),
                    target_front.or_else(|| front_app.map(str::to_owned)),
                    crate::selection::is_read_only_target(target),
                    crate::selection::has_non_empty_captured_selection(target),
                )
            }
            (None, None) => (
                openless_core::streaming_insert::resolve_macos_newline_mode(
                    preferences.macos_newline_mode,
                    front_app,
                ),
                preferences.insert_at_current_cursor,
                None,
                front_app.map(str::to_owned),
                false,
                false,
            ),
        };
        openless_core::InsertionSessionPolicy {
            allow_streaming: macos_streaming_policy_allows(MacosStreamingPolicyInputs {
                newline_mode,
                insert_at_current_cursor,
                bundle_id: bundle_id.as_deref(),
                front_app: effective_front_app.as_deref(),
                read_only_target,
                has_non_empty_selection,
            }),
            composition_input: false,
        }
    }

    fn dictation_references(
        &self,
        session_id: SessionId,
    ) -> Vec<openless_core::dictation_references::Reference> {
        crate::dictation_references::references(session_id)
    }
    fn discard_unpublished_references(&self, session_id: SessionId) -> BoxFuture<'static, ()> {
        crate::dictation_references::discard_unpublished(session_id)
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
        let app = Arc::clone(&self.app);
        let insertion_target = self.insertion_target.clone();
        let references = self.references.clone();
        let frozen_params = self.native_params(&context);

        Box::pin(async move {
            let insertion_target = insertion_target
                .unwrap_or_else(crate::selection::capture_selection_insertion_target);
            let app_handle = app.lock().clone().ok_or_else(|| {
                BackendError::new(
                    BackendErrorCode::InvalidState,
                    "Desktop host is not bound yet",
                )
            })?;
            let streaming_policy_ok = context.insertion.streaming
                && !crate::dictation_references::active(session_id)
                && context.uses_llm_polisher()
                && !context.insertion.composition_input
                && openless_core::streaming_insert::streaming_insert_eligible(
                    context.insertion.streaming,
                    context.polish.translation_active,
                    context.polish.chinese_script_preference
                        == openless_core::shared_types::ChineseScriptPreference::Traditional,
                    !context.insertion.allow_streaming,
                )
                && macos_streaming_policy_allows(MacosStreamingPolicyInputs {
                    newline_mode: frozen_params.macos_newline_mode,
                    insert_at_current_cursor: frozen_params.insert_at_current_cursor,
                    bundle_id: crate::selection::bundle_id_for_target(&insertion_target).as_deref(),
                    front_app: crate::selection::front_app_for_target(&insertion_target).as_deref(),
                    read_only_target: crate::selection::is_read_only_target(&insertion_target),
                    has_non_empty_selection: crate::selection::has_non_empty_captured_selection(
                        &insertion_target,
                    ),
                })
                && crate::selection::has_frozen_ax_binding(&insertion_target);

            let transactional_delivery = if streaming_policy_ok {
                let probe_target = insertion_target.clone();
                match runtime::spawn_blocking(move || {
                    crate::host_document::KeyboardDelivery::capture_transactional(probe_target)
                })
                .await
                {
                    Ok(Some(delivery)) => Some(delivery),
                    Ok(None) => {
                        log::info!(
                            "[core-adapter] target cannot guarantee transactional macOS streaming rollback; degrading to whole-text write"
                        );
                        None
                    }
                    Err(error) => {
                        log::warn!(
                            "[core-adapter] macOS transactional streaming preflight failed; degrading to whole-text write: {error}"
                        );
                        None
                    }
                }
            } else {
                None
            };

            let (mut input_source_lease, streaming_ready) =
                prepare_streaming_input_source(transactional_delivery.is_some(), || {
                    crate::insertion::unicode_keystroke::InputSourceLease::acquire_ascii(
                        &app_handle,
                    )
                })
                .await;

            let cancel_requested = Arc::new(AtomicBool::new(false));

            let streaming_worker =
                if let Some(delivery) = transactional_delivery.filter(|_| streaming_ready) {
                    let (lease, worker) = start_worker_restoring_on_error(
                        input_source_lease,
                        || {
                            crate::insertion::macos_streaming_input::MacStreamingInput::spawn(
                                delivery,
                                frozen_params.macos_newline_mode,
                                Arc::clone(&cancel_requested),
                            )
                        },
                        |lease| async move {
                            if let Some(lease) = lease {
                                lease.restore().await.map_err(|error| {
                                    BackendError::new(BackendErrorCode::Platform, error.to_string())
                                })?;
                            }
                            Ok(())
                        },
                    )
                    .await?;
                    input_source_lease = lease;
                    Some(worker)
                } else {
                    None
                };

            let session = Arc::new(NativeTextInsertionSession {
                session_id,
                _references: references,
                insertion_target,
                frozen_params,
                finished: Arc::new(AtomicBool::new(false)),
                explicitly_cancelled: Arc::new(AtomicBool::new(false)),
                input_source_lease: Arc::new(Mutex::new(input_source_lease)),
                streaming_ready,

                streaming_worker,
                cancel_requested,

                terminal: Arc::new(MacInsertionTerminal::default()),
            });

            Ok(session as Arc<dyn TextInsertionSession>)
        })
    }
}

#[derive(Clone)]
struct NativeTextInsertionSession {
    _references: Option<Arc<crate::dictation_references::TargetLease>>,
    session_id: SessionId,
    insertion_target: crate::selection::SelectionInsertionTarget,
    frozen_params: FrozenNativeInsertionParams,
    finished: Arc<AtomicBool>,
    explicitly_cancelled: Arc<AtomicBool>,
    input_source_lease: Arc<Mutex<Option<crate::insertion::unicode_keystroke::InputSourceLease>>>,
    streaming_ready: bool,
    streaming_worker: Option<crate::insertion::macos_streaming_input::MacStreamingInput>,
    cancel_requested: Arc<AtomicBool>,

    terminal: Arc<MacInsertionTerminal>,
}

/// Exercise the real terminal barrier in the isolated foreground fixture.
/// Only installed by the explicit, ignored integration test.
#[cfg(test)]
pub(crate) async fn finish_live_fixture_twice(
    insertion_target: crate::selection::SelectionInsertionTarget,
    text: &str,
) {
    assert_eq!(
        crate::selection::bundle_id_for_target(&insertion_target).as_deref(),
        Some("com.openless.test.focus")
    );
    runtime::install(tokio::runtime::Handle::current());
    let session = NativeTextInsertionSession {
        session_id: SessionId::new(),
        _references: None,
        insertion_target,
        frozen_params: FrozenNativeInsertionParams {
            restore_clipboard_after_paste: true,
            auto_enter_after_insert: false,
            insert_at_current_cursor: false,
            ..FrozenNativeInsertionParams::from_context(&DictationContext::default())
        },
        finished: Arc::default(),
        explicitly_cancelled: Arc::default(),
        input_source_lease: Arc::default(),
        streaming_ready: false,
        streaming_worker: None,
        cancel_requested: Arc::default(),
        terminal: Arc::default(),
    };
    let (first, second) = tokio::join!(session.finish(text.into()), session.finish(text.into()));
    assert_eq!(first.unwrap(), InsertOutcome::Inserted);
    assert_eq!(second.unwrap(), InsertOutcome::Inserted);
    assert!(session.write("late".into()).await.is_err());
}

fn delivery_target(
    original: &crate::selection::SelectionInsertionTarget,
    follow_cursor: bool,
) -> crate::selection::SelectionInsertionTarget {
    if follow_cursor {
        crate::selection::capture_current_caret(original)
    } else {
        original.clone()
    }
}

fn insert_without_clipboard(
    target: &crate::selection::SelectionInsertionTarget,
    text: &str,
    epoch: Option<u64>,
    baseline: Option<&crate::host_document::macos::PasteReceipt>,
) -> Result<InsertOutcome, BackendError> {
    if let Some(proof) = baseline {
        if try_direct(target, text, epoch, proof)? {
            return Ok(InsertOutcome::Inserted);
        }
    }
    Err(BackendError::new(
        BackendErrorCode::Platform,
        "insert_clipboard_protected",
    ))
}

fn try_direct(
    target: &crate::selection::SelectionInsertionTarget,
    text: &str,
    epoch: Option<u64>,
    proof: &crate::host_document::macos::PasteReceipt,
) -> Result<bool, BackendError> {
    use crate::selection::bound_native::Failure;
    crate::host_document::macos::try_direct_dictation(target, text, epoch, proof).map_err(
        |failure| match failure {
            Failure::WriteUnconfirmed => BackendError::new(
                BackendErrorCode::OutcomeUnknown,
                "editor did not acknowledge the write",
            ),
            _ if crate::selection::selection_insertion_target_is_cancelled(target) => {
                BackendError::new(BackendErrorCode::Cancelled, "dictation cancelled")
            }
            _ => BackendError::new(BackendErrorCode::InvalidState, "input target changed")
                .target_unavailable(),
        },
    )
}

fn copy_fallback_outcome(text: &str) -> Result<InsertOutcome, BackendError> {
    map_insert_status(crate::insertion::TextInserter::new().copy_fallback(text))
}

fn validate_mac_destination(
    target: &crate::selection::SelectionInsertionTarget,
) -> Result<(), BackendError> {
    let bundle = crate::selection::bundle_id_for_target(target);
    if !crate::permissions::accessibility_allows(bundle.as_deref()) {
        return Err(BackendError::new(
            BackendErrorCode::PermissionDenied,
            "insert_access_required",
        ));
    }
    if crate::selection::is_read_only_target(target) || crate::selection::secure_input_focused() {
        return Err(
            BackendError::new(BackendErrorCode::InvalidState, "input target unavailable")
                .target_unavailable(),
        );
    }
    Ok(())
}

impl NativeTextInsertionSession {
    fn verify_insertion_target(&self) -> Result<(), BackendError> {
        if self.frozen_params.insert_at_current_cursor {
            if crate::selection::selection_insertion_target_is_cancelled(&self.insertion_target) {
                return Err(BackendError::new(
                    BackendErrorCode::Cancelled,
                    "dictation was cancelled before text insertion",
                ));
            }
            return Ok(());
        }
        crate::selection::dictation_destination_is_current(&self.insertion_target)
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
                self.verify_insertion_target()
            })? {
                let target = self.insertion_target.clone();
                let cancelled = Arc::clone(&self.explicitly_cancelled);
                let restore = self.frozen_params.restore_clipboard_after_paste;
                let shortcut = self.frozen_params.paste_shortcut;
                let insert_at_current_cursor = self.frozen_params.insert_at_current_cursor;
                return runtime::spawn_blocking(move || {
                    if crate::selection::selection_insertion_target_is_cancelled(&target) {
                        return Err(BackendError::new(
                            BackendErrorCode::Cancelled,
                            "dictation was cancelled before material delivery",
                        ));
                    }
                    let epoch = openless_core::dictation_references::observed_input_epoch();
                    let bound = delivery_target(&target, insert_at_current_cursor);
                    validate_mac_destination(&bound)?;
                    if !crate::selection::dictation_destination_is_current(&bound)
                        || openless_core::dictation_references::observed_input_epoch() != epoch
                    {
                        return Err(BackendError::new(
                            BackendErrorCode::InvalidState,
                            "original material target changed",
                        )
                        .target_unavailable());
                    }
                    let direct = || {
                        let baseline =
                            crate::host_document::macos::dictation_paste_baseline(&bound, &text);
                        insert_without_clipboard(&bound, &text, epoch, baseline.as_ref())
                    };
                    if !crate::permissions::can_post_events() {
                        return direct();
                    }
                    match crate::insertion::native::paste_materials(
                        &parts, restore, shortcut, &bound, epoch, &cancelled,
                    ) {
                        Some(status) => map_insert_status(status?),
                        None => direct(),
                    }
                })
                .await
                .map_err(|error| {
                    BackendError::new(BackendErrorCode::Internal, error.to_string())
                })?;
            }
        }

        // Field inspection is blocking IPC. Bind once on the delivery
        // worker, without a second foreground lookup on the async executor.
        {
            let restore = self.frozen_params.restore_clipboard_after_paste;
            let shortcut = self.frozen_params.paste_shortcut;
            let target = self.insertion_target.clone();
            let follow_cursor = self.frozen_params.insert_at_current_cursor;
            let auto_enter = self.frozen_params.auto_enter_after_insert;
            let (outcome, post_insert_snapshot) = runtime::spawn_blocking(move || {
                if crate::selection::selection_insertion_target_is_cancelled(&target) {
                    return Err(BackendError::new(
                        BackendErrorCode::Cancelled,
                        "dictation cancelled",
                    ));
                }
                let epoch = openless_core::dictation_references::observed_input_epoch();
                let bound = delivery_target(&target, follow_cursor);
                validate_mac_destination(&bound)?;
                let cancelled_now =
                    || crate::selection::selection_insertion_target_is_cancelled(&bound);
                let current = || {
                    if follow_cursor {
                        // Follow-cursor delivery targets whatever field currently
                        // has focus. Never gate it on the recording-time field,
                        // its caret/position binding, or the input epoch.
                        !cancelled_now() && !crate::selection::secure_input_focused()
                    } else {
                        let epoch_same =
                            || openless_core::dictation_references::observed_input_epoch() == epoch;
                        epoch_same()
                            && crate::selection::dictation_destination_is_current(&bound)
                            && epoch_same()
                    }
                };
                if cancelled_now() {
                    return Err(BackendError::new(
                        BackendErrorCode::Cancelled,
                        "dictation cancelled",
                    ));
                }
                if !current() {
                    if !follow_cursor {
                        // Original field lost focus before any write: nothing
                        // was pasted, so leave text on clipboard (Beta.2).
                        return Ok((copy_fallback_outcome(&text)?, None));
                    }
                    return Err(BackendError::new(
                        BackendErrorCode::InvalidState,
                        "input target changed",
                    )
                    .target_unavailable());
                }
                let can_post = crate::permissions::can_post_events();
                let baseline = crate::host_document::macos::dictation_paste_baseline(&bound, &text)
                    .map(Arc::new);
                // A terminal deliberately disallows document reads. It can
                // report a sent event, never verified text or automatic Return.
                let terminal = crate::selection::is_terminal_target_metadata(
                    crate::selection::bundle_id_for_target(&bound).as_deref(),
                    crate::selection::front_app_for_target(&bound).as_deref(),
                );
                if baseline.is_none() && !terminal {
                    // The destination cannot be verified before writing, so it
                    // was never pasted. Leave the text on the clipboard instead
                    // of surfacing an opaque insertion error.
                    let outcome = copy_fallback_outcome(&text)?;
                    return Ok((outcome, None));
                }
                // Prefer a control-bound write when the user wants the
                // clipboard preserved. Explicit clipboard copies and automatic
                // Return retain their established paste and receipt policies.
                let prefer_direct = !can_post || (restore && !auto_enter);
                if prefer_direct {
                    if let Some(proof) = baseline.as_deref() {
                        match try_direct(&bound, &text, epoch, proof) {
                            Ok(true) => return Ok((InsertOutcome::Inserted, None)),
                            Ok(false) => {}
                            Err(error)
                                if error.code == BackendErrorCode::Cancelled || cancelled_now() =>
                            {
                                return Err(BackendError::new(
                                    BackendErrorCode::Cancelled,
                                    "dictation cancelled",
                                ));
                            }
                            // The direct write was rejected before any text
                            // could be written; copy instead of pasting twice.
                            Err(error) if error.code == BackendErrorCode::InvalidState => {
                                return Ok((copy_fallback_outcome(&text)?, None));
                            }
                            Err(error) => return Err(error),
                        }
                    }
                    if !can_post {
                        return Ok((copy_fallback_outcome(&text)?, None));
                    }
                }
                if baseline.as_deref().is_some_and(|proof| {
                    !crate::host_document::macos::unchanged_before_write(&bound, proof)
                }) {
                    if cancelled_now() {
                        return Err(BackendError::new(
                            BackendErrorCode::Cancelled,
                            "dictation cancelled",
                        ));
                    }
                    return Ok((copy_fallback_outcome(&text)?, None));
                }
                // A foreign clipboard change or cancellation must survive
                // a simultaneous focus change after the initial target check.
                let delivery = crate::insertion::native::paste_dictation(
                    &text,
                    restore,
                    shortcut,
                    &bound,
                    epoch,
                    baseline.clone(),
                    follow_cursor,
                );
                let dispatched = delivery.as_ref().is_some_and(|delivery| {
                    crate::insertion::native::paste_was_dispatched(
                        delivery.status,
                        delivery.dispatch_confirmed,
                    )
                });
                if cancelled_now() && !dispatched {
                    return Err(BackendError::new(
                        BackendErrorCode::Cancelled,
                        "dictation cancelled",
                    ));
                }
                if crate::insertion::native::should_copy_fallback_after_paste(
                    delivery.as_ref(),
                    cancelled_now(),
                ) {
                    // Paste was not dispatched (clipboard protected/backup
                    // unavailable, target check unavailable, or explicit
                    // NotSent). Never retry a paste; copy the text instead.
                    return Ok((copy_fallback_outcome(&text)?, None));
                }
                let delivery = delivery.ok_or_else(|| {
                    BackendError::new(BackendErrorCode::Platform, "desktop text insertion failed")
                })?;
                let outcome = map_insert_status(delivery.status)?;
                let allow_return = auto_enter
                    && delivery.dispatch_confirmed
                    && epoch.is_some()
                    && crate::selection::has_frozen_ax_binding(&bound);
                let (outcome, return_epoch) = observe_mac_paste(
                    outcome,
                    &bound,
                    &text,
                    baseline.as_deref(),
                    epoch,
                    allow_return,
                );
                let receipt = return_epoch.map(|epoch| PendingReturn {
                    epoch,
                    target: bound,
                    baseline,
                    text: zeroize::Zeroizing::new(text),
                });
                Ok::<_, BackendError>((outcome, receipt))
            })
            .await
            .map_err(|error| {
                BackendError::new(
                    BackendErrorCode::Internal,
                    format!("join desktop insertion task: {error}"),
                )
            })??;
            *self.terminal.pending_return.lock() = post_insert_snapshot;
            Ok(outcome)
        }
    }

    async fn copy_fallback(&self, text: String) -> Result<InsertOutcome, BackendError> {
        runtime::spawn_blocking(move || {
            map_insert_status(crate::insertion::TextInserter::new().copy_fallback(&text))
        })
        .await
        .map_err(|error| {
            BackendError::new(
                BackendErrorCode::Internal,
                format!("join desktop clipboard fallback task: {error}"),
            )
        })?
    }

    async fn restore_platform_state(&self) -> Result<(), BackendError> {
        let input_source_lease = self.input_source_lease.lock().take();
        if let Some(lease) = input_source_lease {
            lease.restore().await.map_err(|error| {
                BackendError::new(BackendErrorCode::Platform, error.to_string())
            })?;
        }
        Ok(())
    }

    async fn finalize_mac(
        self,
        final_text: Option<String>,
    ) -> Result<MacInsertionCompletion, BackendError> {
        let is_cancel = final_text.is_none();
        if is_cancel {
            self.explicitly_cancelled.store(true, Ordering::Release);
        }
        self.finished.store(true, Ordering::Release);
        let terminal = Arc::clone(&self.terminal);
        let cancel_requested = Arc::clone(&self.cancel_requested);
        terminal
            .join_or_spawn_on_claim(
                || {
                    if is_cancel {
                        cancel_requested.store(true, Ordering::Release);
                    }
                },
                move || async move {
                    let worker = self.streaming_worker.clone();
                    let session = &self;
                    let should_abort =
                        is_cancel || final_text.as_deref().is_some_and(|text| !text.is_empty());
                    if should_abort {
                        session.cancel_requested.store(true, Ordering::Release);
                    }
                    finish_mac_insertion_with_barrier(
                        async move {
                            match worker {
                                Some(worker) if should_abort => worker.abort().await,
                                Some(worker) => worker.commit().await,
                                None => Ok(
                                    crate::insertion::macos_streaming_input::StreamingFinishSummary::default(),
                                ),
                            }
                        },
                        move |summary| async move {
                            finish_mac_final_text_with_summary(final_text, summary, |text| {
                                session.insert_final(text)
                            })
                            .await
                        },
                        || session.restore_platform_state(),
                    )
                    .await
                },
                |task| {
                    runtime::spawn(task);
                },
            )
            .await
    }
}

#[cfg(test)]
async fn finish_mac_final_text<F>(
    text: Option<String>,
    insert: impl FnOnce(String) -> F,
) -> Result<MacInsertionCompletion, BackendError>
where
    F: std::future::Future<Output = Result<InsertOutcome, BackendError>>,
{
    finish_mac_final_text_with_summary(
        text,
        crate::insertion::macos_streaming_input::StreamingFinishSummary::default(),
        insert,
    )
    .await
}

async fn finish_mac_final_text_with_summary<F>(
    text: Option<String>,
    summary: crate::insertion::macos_streaming_input::StreamingFinishSummary,
    insert: impl FnOnce(String) -> F,
) -> Result<MacInsertionCompletion, BackendError>
where
    F: std::future::Future<Output = Result<InsertOutcome, BackendError>>,
{
    // An empty final payload confirms the streamed write. All other terminal
    // paths request rollback first. Never replay or copy an uncertain prefix.
    if text.as_deref() == Some("") {
        return Ok(MacInsertionCompletion::Finished(InsertOutcome::Inserted));
    }
    if summary.has_unreverted_output() {
        return Err(BackendError::new(
            BackendErrorCode::OutcomeUnknown,
            "The editor no longer matches the streamed text. Check for a partial insertion before retrying.",
        ));
    }
    match text {
        Some(text) => insert(text).await.map(MacInsertionCompletion::Finished),
        None => Ok(MacInsertionCompletion::Cancelled),
    }
}

impl TextInsertionSession for NativeTextInsertionSession {
    fn supports_streaming(&self) -> bool {
        self.streaming_ready
    }

    fn rolls_back_stream_on_cancel(&self) -> bool {
        // finalize_mac(None) verifies the original field and prefix, or
        // returns OutcomeUnknown if rollback could not be established.
        true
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

    fn send_return_after_insert(&self) -> BoxFuture<'static, Result<bool, BackendError>> {
        let session = self.clone();
        Box::pin(async move {
            let Some(receipt) = session
                .terminal
                .take_return(openless_core::dictation_references::observed_input_epoch())
            else {
                return Ok(false);
            };
            runtime::spawn_blocking(move || {
                let cancelled = || {
                    session.explicitly_cancelled.load(Ordering::Acquire)
                        || crate::selection::selection_insertion_target_is_cancelled(
                            &session.insertion_target,
                        )
                        || openless_core::dictation_references::observed_input_epoch()
                            != Some(receipt.epoch)
                };
                // AX can block. Check activity and cancellation on both sides of the call.
                let Some(baseline) = receipt.baseline.filter(|b| b.permits_return()) else {
                    return Ok(false);
                };
                if cancelled()
                    || !crate::host_document::macos::dictation_paste_confirmed(
                        &receipt.target,
                        &receipt.text,
                        &baseline,
                        || false,
                    )
                    || cancelled()
                {
                    return Ok(false);
                }
                crate::insertion::native::send_return(&receipt.target, || {
                    !cancelled()
                        && crate::selection::post_insert_target_is_current(&receipt.target)
                        && !cancelled()
                })
                .map(|()| true)
                .map_err(|error| BackendError::new(BackendErrorCode::Platform, error))
            })
            .await
            .map_err(|error| {
                BackendError::new(
                    BackendErrorCode::Internal,
                    format!("join macOS post-insert Return task: {error}"),
                )
            })?
        })
    }

    fn request_cancel(&self) {
        self.explicitly_cancelled.store(true, Ordering::Release);
        self.cancel_requested.store(true, Ordering::Release);
    }

    fn cancel(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        let session = self.clone();
        Box::pin(async move {
            {
                session.finalize_mac(None).await.map(|_| ())
            }
        })
    }
}

#[cfg(test)]
mod mac_insertion_lifecycle_tests {
    use super::*;

    #[tokio::test]
    async fn optional_context_requires_continuous_input_monitoring_even_in_the_same_app() {
        use openless_core::HostContextAdapter;
        for (at_press, at_read) in [
            (None, None),
            (Some(4), None),
            (None, Some(4)),
            (Some(4), Some(5)),
        ] {
            assert!(!NativeHostContextAdapter::same_input_epoch(
                at_press, at_read
            ));
        }
        assert!(NativeHostContextAdapter::same_input_epoch(Some(4), Some(4)));
        let host = NativeHostContextAdapter {
            target: Some(Default::default()),
            ..Default::default()
        };
        // No native runtime is installed by this test. A missing epoch must
        // finish without even scheduling the worker that can read a field.
        let read = host
            .background_input_context(Instant::now() + std::time::Duration::from_secs(1))
            .unwrap();
        assert_eq!(read.await, (None, None));
    }

    #[test]
    fn ordinary_paste_acknowledgement_is_independent_of_automatic_return() {
        use InsertOutcome::*;
        for (epoch, allow_return, expected_return) in [
            (None, false, None),
            (None, true, None),
            (Some(3), false, None),
            (Some(3), true, Some(3)),
        ] {
            assert_eq!(
                settle_mac_paste(PasteSent, epoch, allow_return, || true, || true),
                (Inserted, expected_return)
            );
            assert_eq!(
                settle_mac_paste(PasteSent, epoch, allow_return, || true, || false),
                (PasteSent, None)
            );
        }
        for status in [CopiedFallback, Inserted] {
            assert_eq!(
                settle_mac_paste(
                    status,
                    Some(3),
                    true,
                    || true,
                    || panic!("nothing to verify")
                ),
                (status, None)
            );
        }
    }

    #[test]
    fn input_during_readback_or_cancellation_never_authorizes_return() {
        use InsertOutcome::PasteSent;
        let current = std::cell::Cell::new(true);
        assert_eq!(
            settle_mac_paste(
                PasteSent,
                Some(3),
                true,
                || current.get(),
                || {
                    current.set(false);
                    true
                }
            ),
            (PasteSent, None)
        );
        assert_eq!(
            settle_mac_paste(
                PasteSent,
                Some(3),
                true,
                || false,
                || panic!("target changed")
            ),
            (PasteSent, None)
        );
    }

    #[test]
    fn return_requires_continuous_input_monitoring_and_consumes_the_receipt_once() {
        for observed in [None, Some(8), Some(7)] {
            let terminal = MacInsertionTerminal::default();
            *terminal.pending_return.lock() = Some(PendingReturn {
                epoch: 7,
                target: Default::default(),
                baseline: None,
                text: zeroize::Zeroizing::new("synthetic".to_owned()),
            });
            assert_eq!(
                terminal.take_return(observed).is_some(),
                observed == Some(7)
            );
            assert!(terminal.take_return(Some(7)).is_none());
        }
    }

    #[tokio::test]
    #[ignore = "requires the consented P6 original-editor fixture and Accessibility; no model"]
    async fn real_host_document_capture_uses_the_frozen_original_range_and_live_opt_in() {
        use openless_core::HostContextAdapter;
        assert!(
            std::env::var("OPENLESS_P6_CONTROLLED_EDITOR").as_deref() == Ok("1"),
            "open the dedicated editor fixture described in p6-context-acceptance.md"
        );
        let data = tempfile::tempdir().unwrap();
        let backend = Arc::new(
            openless_core::OpenLessBackend::new(
                openless_core::BackendConfig {
                    data_dir: data.path().into(),
                    ..Default::default()
                },
                openless_core::BackendDependencies::unsupported(),
            )
            .unwrap(),
        );
        let mut prefs = backend.get_preferences();
        prefs.cursor_context_enabled = true;
        backend
            .update_settings(
                prefs.clone(),
                openless_core::SettingsUpdateOptions::STRICT,
                &openless_core::NoopSettingsRuntime,
            )
            .unwrap();
        let slot = backend_slot();
        *slot.lock() = Some(Arc::downgrade(&backend));
        let target = crate::selection::capture_selection_insertion_target();
        let host = NativeHostContextAdapter::for_target(target, slot);
        let document = host
            .capture_document_context()
            .await
            .expect("controlled AX context unavailable");
        assert!(document.before.ends_with("P6_BEFORE "));
        assert!(document.selection == "P6_SELECTED");
        assert!(document.after.strip_prefix(" P6_AFTER").is_some());
        prefs.cursor_context_enabled = false;
        backend
            .update_settings(
                prefs,
                openless_core::SettingsUpdateOptions::STRICT,
                &openless_core::NoopSettingsRuntime,
            )
            .unwrap();
        assert!(host.capture_document_context().await.is_none());
    }

    fn spawn(task: BoxFuture<'static, ()>) {
        tokio::spawn(task);
    }

    #[tokio::test]
    async fn final_text_uses_normal_delivery() {
        let calls = Mutex::new(Vec::new());
        let result = finish_mac_final_text(Some("final text".to_string()), |text| async {
            calls.lock().push(text);
            Ok(InsertOutcome::Inserted)
        })
        .await
        .unwrap();
        assert_eq!(
            result,
            MacInsertionCompletion::Finished(InsertOutcome::Inserted)
        );
        assert_eq!(*calls.lock(), ["final text"]);
    }

    #[tokio::test]
    async fn fully_streamed_text_finishes_without_an_ax_probe_or_second_insertion() {
        let result = finish_mac_final_text(Some(String::new()), |_| async {
            panic!("already delivered text must not invoke insertion or clipboard fallback")
        })
        .await
        .unwrap();
        assert_eq!(
            result,
            MacInsertionCompletion::Finished(InsertOutcome::Inserted)
        );
        assert_eq!(
            finish_mac_final_text(None, |_| async {
                panic!("cancelled text must not invoke insertion")
            })
            .await
            .unwrap(),
            MacInsertionCompletion::Cancelled
        );
    }

    #[tokio::test]
    async fn worker_start_failure_restores_the_previous_source_once() {
        let restored = Arc::new(Mutex::new(Vec::new()));
        let error = BackendError::new(BackendErrorCode::Platform, "worker unavailable");
        let result = start_worker_restoring_on_error(
            7,
            || Err::<(), _>(error.clone()),
            |token| {
                let restored = &restored;
                async move {
                    restored.lock().push(token);
                    Ok(())
                }
            },
        )
        .await;
        assert_eq!(result.unwrap_err(), error);
        assert_eq!(*restored.lock(), [7]);
        assert_eq!(
            start_worker_restoring_on_error(
                8,
                || Ok(9),
                |_| async {
                    panic!("successful startup must retain the source for terminal cleanup")
                }
            )
            .await
            .unwrap(),
            (8, 9)
        );
    }

    #[tokio::test]
    async fn failed_barrier_skips_insertion_but_still_restores() {
        let actions = Mutex::new(Vec::new());
        let error = BackendError::new(BackendErrorCode::Internal, "worker stopped");
        let result = finish_mac_insertion_after_barrier(
            async {
                actions.lock().push("barrier");
                Err(error.clone())
            },
            || async { panic!("uncertain posted input must not be inserted again") },
            || async {
                actions.lock().push("restore");
                Ok(())
            },
        )
        .await;
        assert_eq!(result.unwrap_err(), error);
        assert_eq!(*actions.lock(), ["barrier", "restore"]);
    }

    #[tokio::test]
    async fn failed_final_insertion_still_restores_and_preserves_its_error() {
        let actions = Mutex::new(Vec::new());
        let error = BackendError::new(BackendErrorCode::Platform, "target unavailable");
        let result = finish_mac_insertion_after_barrier(
            async {
                actions.lock().push("barrier");
                Ok(())
            },
            || async {
                actions.lock().push("insert");
                Err(error.clone())
            },
            || async {
                actions.lock().push("restore");
                Err(BackendError::new(
                    BackendErrorCode::Platform,
                    "TIS unavailable",
                ))
            },
        )
        .await;
        assert_eq!(result.unwrap_err(), error);
        assert_eq!(*actions.lock(), ["barrier", "insert", "restore"]);
    }

    #[tokio::test]
    async fn restoration_error_keeps_written_outcome_but_is_reported_on_cancel() {
        let error = BackendError::new(BackendErrorCode::Platform, "TIS unavailable");
        let completed = MacInsertionCompletion::Finished(InsertOutcome::Inserted);
        assert_eq!(
            finish_mac_insertion_after_barrier(
                async { Ok(()) },
                || async { Ok(completed) },
                || async { Err(error.clone()) },
            )
            .await
            .unwrap(),
            completed
        );
        assert_eq!(
            finish_mac_insertion_after_barrier(
                async { Ok(()) },
                || async { Ok(MacInsertionCompletion::Cancelled) },
                || async { Err(error.clone()) },
            )
            .await
            .unwrap_err(),
            error
        );
    }

    async fn assert_terminal_join(completion: MacInsertionCompletion, drop_first: bool) {
        let terminal = Arc::new(MacInsertionTerminal::default());
        let actions = Arc::new(Mutex::new(Vec::new()));
        let entered = Arc::new(tokio::sync::Semaphore::new(0));
        let release = Arc::new(tokio::sync::Semaphore::new(0));
        let observed = Arc::clone(&actions);
        let start = Arc::clone(&entered);
        let gate = Arc::clone(&release);
        let mut first = Box::pin(terminal.join_or_spawn(
            move || async move {
                let observed = &observed;
                finish_mac_insertion_after_barrier(
                    async {
                        observed.lock().push("barrier started");
                        start.add_permits(1);
                        gate.acquire().await.unwrap().forget();
                        observed.lock().push("barrier drained");
                        Ok(())
                    },
                    || async {
                        observed.lock().push("effect");
                        Ok(completion)
                    },
                    || async {
                        observed.lock().push("source restored");
                        Ok(())
                    },
                )
                .await
            },
            spawn,
        ));
        assert!(futures_util::poll!(first.as_mut()).is_pending());
        entered.acquire().await.unwrap().forget();
        assert_eq!(*actions.lock(), ["barrier started"]);
        let mut second = std::pin::pin!(terminal.join_or_spawn(
            || async { panic!("duplicate terminal call must not repeat effects") },
            spawn,
        ));
        assert!(futures_util::poll!(second.as_mut()).is_pending());
        let first = if drop_first {
            drop(first);
            None
        } else {
            Some(first)
        };
        release.add_permits(1);
        assert_eq!(second.await.unwrap(), completion);
        if let Some(first) = first {
            assert_eq!(first.await.unwrap(), completion);
        }
        assert_eq!(
            *actions.lock(),
            [
                "barrier started",
                "barrier drained",
                "effect",
                "source restored"
            ]
        );
    }

    #[tokio::test]
    async fn repeated_finish_and_cancel_wait_for_the_same_terminal_barrier() {
        for completion in [
            MacInsertionCompletion::Finished(InsertOutcome::Inserted),
            MacInsertionCompletion::Cancelled,
        ] {
            assert_terminal_join(completion, false).await;
        }
    }

    #[tokio::test]
    async fn dropping_the_initial_terminal_future_does_not_skip_restore() {
        for completion in [
            MacInsertionCompletion::Finished(InsertOutcome::Inserted),
            MacInsertionCompletion::Cancelled,
        ] {
            assert_terminal_join(completion, true).await;
        }
    }

    #[tokio::test]
    async fn late_cancel_cannot_flip_cancel_flag_after_commit_claims_terminal() {
        let terminal = Arc::new(MacInsertionTerminal::default());
        let cancel_flag = Arc::new(AtomicBool::new(false));
        let entered = Arc::new(tokio::sync::Semaphore::new(0));
        let release = Arc::new(tokio::sync::Semaphore::new(0));
        let start = Arc::clone(&entered);
        let gate = Arc::clone(&release);
        let seen_cancel = Arc::clone(&cancel_flag);
        let mut commit = Box::pin(terminal.join_or_spawn_on_claim(
            || {},
            move || async move {
                start.add_permits(1);
                gate.acquire().await.unwrap().forget();
                assert!(!seen_cancel.load(Ordering::Acquire));
                Ok(MacInsertionCompletion::Finished(InsertOutcome::Inserted))
            },
            spawn,
        ));
        assert!(futures_util::poll!(commit.as_mut()).is_pending());
        entered.acquire().await.unwrap().forget();

        let flag_for_cancel = Arc::clone(&cancel_flag);
        let mut cancel = std::pin::pin!(terminal.join_or_spawn_on_claim(
            move || {
                flag_for_cancel.store(true, Ordering::Release);
            },
            || async { panic!("cancel after commit must not run") },
            spawn,
        ));
        assert!(futures_util::poll!(cancel.as_mut()).is_pending());
        assert!(
            !cancel_flag.load(Ordering::Acquire),
            "losing cancel must not mutate cancel_requested of a committed finish"
        );
        release.add_permits(1);
        assert_eq!(
            commit.await.unwrap(),
            MacInsertionCompletion::Finished(InsertOutcome::Inserted)
        );
        assert_eq!(
            cancel.await.unwrap(),
            MacInsertionCompletion::Finished(InsertOutcome::Inserted)
        );
    }

    #[tokio::test]
    async fn interrupted_stream_reports_unconfirmed_rollback_without_replaying_text() {
        use crate::host_document::macos::{RollbackOutcome, RollbackSkipReason};
        use crate::insertion::macos_streaming_input::StreamingFinishSummary;
        for rollback in [
            RollbackOutcome::Unconfirmed,
            RollbackOutcome::Skipped(RollbackSkipReason::TargetUnavailable),
        ] {
            let result = finish_mac_final_text_with_summary(
                None,
                StreamingFinishSummary {
                    emitted_chars: 3,
                    rollback: Some(rollback),
                },
                |_| async { panic!("cancellation cannot reinsert") },
            )
            .await;
            assert_eq!(result.unwrap_err().code, BackendErrorCode::OutcomeUnknown);
        }
    }

    #[tokio::test]
    async fn unreverted_streamed_prefix_refuses_duplicate_whole_text_insertion() {
        use crate::host_document::macos::{RollbackOutcome, RollbackSkipReason};
        use crate::insertion::macos_streaming_input::StreamingFinishSummary;

        let unreverted = StreamingFinishSummary {
            emitted_chars: 4,
            rollback: Some(RollbackOutcome::Skipped(
                RollbackSkipReason::DocumentModified,
            )),
        };
        let error = finish_mac_final_text_with_summary(
            Some("full text".to_string()),
            unreverted,
            |_| async { panic!("uncertain native output cannot be replayed") },
        )
        .await
        .unwrap_err();
        assert_eq!(error.code, BackendErrorCode::OutcomeUnknown);

        let rolled_back = StreamingFinishSummary {
            emitted_chars: 4,
            rollback: Some(RollbackOutcome::RolledBack),
        };
        let inserted = Mutex::new(Vec::new());
        let result = finish_mac_final_text_with_summary(
            Some("full text".to_string()),
            rolled_back,
            |text| async {
                inserted.lock().push(text);
                Ok(InsertOutcome::Inserted)
            },
        )
        .await
        .unwrap();
        assert_eq!(
            result,
            MacInsertionCompletion::Finished(InsertOutcome::Inserted)
        );
        assert_eq!(*inserted.lock(), ["full text"]);
    }

    #[test]
    fn streaming_policy_degrades_terminals_irreversible_newlines_and_unsafe_targets() {
        use openless_core::shared_types::MacosNewlineMode;

        openless_host_profiles::platform_policy::install().unwrap();

        // Safe editor with Auto -> ShiftReturn
        assert!(macos_streaming_policy_allows(MacosStreamingPolicyInputs {
            newline_mode: MacosNewlineMode::Auto,
            insert_at_current_cursor: false,
            bundle_id: Some("com.apple.Notes"),
            front_app: Some("Notes (com.apple.Notes)"),
            read_only_target: false,
            has_non_empty_selection: false,
        }));

        // Terminals must degrade even if newline_mode is explicitly ShiftReturn
        for (bundle, label) in [
            (
                Some("com.apple.Terminal"),
                Some("Terminal (com.apple.Terminal)"),
            ),
            (
                Some("com.googlecode.iterm2"),
                Some("iTerm2 (com.googlecode.iterm2)"),
            ),
            (None, Some("Ghostty (com.mitchellh.ghostty)")),
            (Some("com.t3tools.t3code"), Some("T3 Code (Beta)")),
        ] {
            assert!(!macos_streaming_policy_allows(MacosStreamingPolicyInputs {
                newline_mode: MacosNewlineMode::ShiftReturn,
                insert_at_current_cursor: false,
                bundle_id: bundle,
                front_app: label,
                read_only_target: false,
                has_non_empty_selection: false,
            }));
        }

        // Multiline irreversible Return and terminal LineFeed degrade before start
        for mode in [MacosNewlineMode::Return, MacosNewlineMode::LineFeed] {
            assert!(!macos_streaming_policy_allows(MacosStreamingPolicyInputs {
                newline_mode: mode,
                insert_at_current_cursor: false,
                bundle_id: Some("com.apple.Notes"),
                front_app: Some("Notes (com.apple.Notes)"),
                read_only_target: false,
                has_non_empty_selection: false,
            }));
        }

        // Unbound current-cursor mode, read-only, and non-empty selection degrade before start
        assert!(!macos_streaming_policy_allows(MacosStreamingPolicyInputs {
            newline_mode: MacosNewlineMode::ShiftReturn,
            insert_at_current_cursor: true,
            bundle_id: Some("com.apple.Notes"),
            front_app: Some("Notes (com.apple.Notes)"),
            read_only_target: false,
            has_non_empty_selection: false,
        }));
        assert!(!macos_streaming_policy_allows(MacosStreamingPolicyInputs {
            newline_mode: MacosNewlineMode::ShiftReturn,
            insert_at_current_cursor: false,
            bundle_id: Some("com.apple.Notes"),
            front_app: Some("Notes (com.apple.Notes)"),
            read_only_target: true,
            has_non_empty_selection: false,
        }));
        assert!(!macos_streaming_policy_allows(MacosStreamingPolicyInputs {
            newline_mode: MacosNewlineMode::ShiftReturn,
            insert_at_current_cursor: false,
            bundle_id: Some("com.apple.Notes"),
            front_app: Some("Notes (com.apple.Notes)"),
            read_only_target: false,
            has_non_empty_selection: true,
        }));
    }

    #[test]
    fn resolve_session_policy_degrades_terminal_return_and_current_cursor_targets() {
        use openless_core::shared_types::MacosNewlineMode;

        openless_host_profiles::platform_policy::install().unwrap();

        let mut base = openless_core::UserPreferences::default_for_profile(
            &crate::build_identity::platform_profile(),
        );
        assert!(base.insert_at_current_cursor);
        base.insert_at_current_cursor = false;
        let inserter = NativeTextInserter::new(app_handle_slot(), backend_slot());
        assert!(
            inserter
                .resolve_session_policy(&base, Some("Notes (com.apple.Notes)"))
                .allow_streaming
        );
        assert!(
            !inserter
                .resolve_session_policy(&base, Some("Terminal (com.apple.Terminal)"))
                .allow_streaming
        );

        let return_prefs = crate::types::UserPreferences {
            macos_newline_mode: MacosNewlineMode::Return,
            ..base.clone()
        };
        assert!(
            !inserter
                .resolve_session_policy(&return_prefs, Some("Notes (com.apple.Notes)"))
                .allow_streaming
        );

        let follow_cursor_prefs = crate::types::UserPreferences {
            insert_at_current_cursor: true,
            ..base
        };
        assert!(
            !inserter
                .resolve_session_policy(&follow_cursor_prefs, Some("Notes (com.apple.Notes)"))
                .allow_streaming
        );
    }
}

#[derive(Default)]
struct NativeHostContextAdapter {
    follow_epoch: Option<u64>,
    target: Option<crate::selection::SelectionInsertionTarget>,

    document_range: Option<(u64, u64)>,

    backend: BackendSlot,
}

impl NativeHostContextAdapter {
    fn same_input_epoch(expected: Option<u64>, current: Option<u64>) -> bool {
        expected.is_some() && expected == current
    }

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
            follow_epoch: None,
            document_range,

            backend,
        }
    }
}

impl openless_core::HostContextAdapter for NativeHostContextAdapter {
    fn background_input_context(
        &self,
        deadline: Instant,
    ) -> Option<BoxFuture<'static, openless_core::BackgroundInputContext>> {
        let origin = self.target.clone()?;
        let epoch = self.follow_epoch;
        let backend = self.backend.clone();
        Some(Box::pin(async move {
            // Never fall through to a fresh AX query on a missing monitor.
            if !Self::same_input_epoch(
                epoch,
                openless_core::dictation_references::observed_input_epoch(),
            ) {
                return (None, None);
            }
            runtime::spawn_blocking(move || {
                crate::selection::with_ax_deadline(deadline, || {
                    let allowed = || {
                        crate::selection::ax_read_allowed()
                            && !crate::selection::selection_insertion_target_is_cancelled(&origin)
                            && Self::same_input_epoch(
                                epoch,
                                openless_core::dictation_references::observed_input_epoch(),
                            )
                            && backend
                                .lock()
                                .as_ref()
                                .and_then(std::sync::Weak::upgrade)
                                .is_some_and(|backend| {
                                    backend.get_preferences().cursor_context_enabled
                                })
                    };
                    if !allowed() {
                        return None;
                    }
                    let target = crate::selection::capture_optional_context(&origin)?;
                    if !allowed() {
                        return None;
                    }
                    let document = target.initial_position().and_then(|range| {
                        crate::host_document::macos::capture_document_context(
                            &target,
                            range,
                            crate::host_document::DEFAULT_BUDGET_CHARS,
                        )
                    });
                    if !allowed() {
                        return None;
                    }
                    let location = crate::browser_scene::input_kind(&target)
                        .and_then(|kind| kind.location().map(str::to_owned));
                    allowed().then_some((document, location))
                })
            })
            .await
            .ok()
            .flatten()
            .unwrap_or_default()
        }))
    }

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
                runtime::spawn_blocking(move || {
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
            runtime::spawn_blocking(move || {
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
            runtime::spawn_blocking(move || crate::selection::validate_target(&target))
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
