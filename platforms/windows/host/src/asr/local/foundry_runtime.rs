use std::sync::Arc;

mod protocol;
mod worker;

#[derive(Debug, Clone)]
pub struct FoundryNativeModelState {
    pub alias: String,
    pub cached: bool,
    pub size_bytes: Option<u64>,
    pub display_name: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FoundryFallbackNotice {
    SwitchingToCpu,
    DownloadingCpu,
}

impl FoundryFallbackNotice {
    pub(crate) const fn message(self) -> &'static str {
        match self {
            Self::SwitchingToCpu => "检测到 GPU 识别异常，正在切换 CPU…",
            Self::DownloadingCpu => "正在下载 CPU 模型，首次使用可能较慢…",
        }
    }
}

pub(crate) type FoundryFallbackNoticeCallback =
    Arc<dyn Fn(FoundryFallbackNotice) + Send + Sync + 'static>;

pub(crate) struct FoundryTranscribeRequest<'a> {
    pub route_epoch: FoundryRouteEpoch,
    pub alias: &'a str,
    pub runtime_source: &'a str,
    pub language_hint: Option<&'a str>,
    pub audio_paths: &'a [std::path::PathBuf],
    pub audio_timeout: std::time::Duration,
    pub notices: FoundryFallbackNoticeCallback,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FoundryRouteEpoch(u64);

#[derive(Debug, Clone, Default)]
pub(crate) struct FoundryTranscriptionOutcome {
    pub texts: Vec<String>,
    pub used_cpu_fallback: bool,
    pub gpu_model_id: Option<String>,
    pub cpu_model_id: Option<String>,
    pub primary_recovery: Option<FoundryPrimaryRecoveryToken>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FoundryPrimaryRecoveryToken {
    alias: String,
    primary_model_id: String,
    route_epoch: FoundryRouteEpoch,
}

impl FoundryPrimaryRecoveryToken {
    pub(crate) fn new(
        alias: impl Into<String>,
        primary_model_id: impl Into<String>,
        route_epoch: FoundryRouteEpoch,
    ) -> Self {
        Self {
            alias: alias.into(),
            primary_model_id: primary_model_id.into(),
            route_epoch,
        }
    }

    pub(crate) const fn route_epoch(&self) -> FoundryRouteEpoch {
        self.route_epoch
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct FoundryTemporaryCpuFallbackLease(u64);

#[derive(Debug, thiserror::Error)]
#[error("Foundry GPU CPU fallback failed; gpu_error={gpu_error}; cpu_error={cpu_error}")]
pub(crate) struct FoundryCpuFallbackTerminalError {
    pub(super) gpu_error: String,
    pub(super) cpu_error: String,
}

pub(crate) fn is_terminal_foundry_fallback_error(error: &anyhow::Error) -> bool {
    error.chain().any(|cause| {
        cause
            .downcast_ref::<FoundryCpuFallbackTerminalError>()
            .is_some()
    })
}

pub(crate) const FOUNDRY_FALLBACK_TERMINAL_USER_MESSAGE: &str =
    "本地识别失败: GPU 识别异常，且 CPU 回退未能完成（详情见日志）";

/// Worker entry point dispatched before GUI startup for backend `"foundry"`.
pub(crate) fn run_worker() -> i32 {
    worker::run_worker()
}

#[allow(dead_code)]
mod imp {
    use std::collections::{HashMap, VecDeque};
    use std::path::{Path, PathBuf};
    use std::sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc,
    };
    use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

    use anyhow::{Context, Result};
    use openless_asr_supervisor::LocalAsrSupervisor;
    use parking_lot::Mutex;
    use tokio::sync::{Mutex as AsyncMutex, Notify};

    use super::protocol::{
        is_cuda_fallback_candidate, model_display_label, normalized_language_hint,
        redact_sensitive_paths, sanitize_error, FoundryExecutionDevice, PreparedModelInfo,
        WorkerConfigPaths, WorkerFailureKind, WorkerProgress, WorkerReply, WorkerRequest,
    };
    use super::{
        FoundryCpuFallbackTerminalError, FoundryFallbackNotice, FoundryFallbackNoticeCallback,
        FoundryPrimaryRecoveryToken, FoundryRouteEpoch, FoundryTemporaryCpuFallbackLease,
        FoundryTranscribeRequest, FoundryTranscriptionOutcome,
    };
    use crate::asr::local::foundry::{
        FoundryPrepareProgressPayload, FoundryRuntimeStatus, PROVIDER_ID,
    };
    use crate::asr::local::foundry_native::{self, RuntimeSource};

    const PROGRESS_EMIT_MIN_INTERVAL_MS: u64 = 100;
    const FOUNDRY_WORKER_BACKEND: &str = "foundry";
    const FOUNDRY_DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(30 * 60);
    const FOUNDRY_LOAD_TIMEOUT: Duration = Duration::from_secs(120);
    const FOUNDRY_METADATA_TIMEOUT: Duration = Duration::from_secs(30);
    const MAX_CANCELLED_ROUTE_HISTORY: usize = 64;

    async fn wait_cancelled(cancelled: &AtomicBool, notify: &Notify) {
        loop {
            let notified = notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if cancelled.load(Ordering::Acquire) {
                return;
            }
            notified.await;
        }
    }

    type FoundryPrepareProgressCallback =
        Arc<dyn Fn(FoundryPrepareProgressPayload) + Send + Sync + 'static>;

    fn now_millis() -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_millis() as u64)
            .unwrap_or_default()
    }

    fn may_reuse_loaded_model(
        loaded_alias: &str,
        requested_alias: &str,
        temporary_cpu_fallback: bool,
    ) -> bool {
        loaded_alias == requested_alias && !temporary_cpu_fallback
    }

    fn should_release_temporary_cpu_fallback(
        loaded_lease: Option<FoundryTemporaryCpuFallbackLease>,
        cancelled_lease: FoundryTemporaryCpuFallbackLease,
    ) -> bool {
        loaded_lease == Some(cancelled_lease)
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum FoundryCpuLoadCompletion {
        UseCpu,
        RestorePrimary,
        Cancelled,
    }

    fn cpu_load_completion(
        load_succeeded: bool,
        cancel_requested: bool,
    ) -> FoundryCpuLoadCompletion {
        if cancel_requested {
            FoundryCpuLoadCompletion::Cancelled
        } else if load_succeeded {
            FoundryCpuLoadCompletion::UseCpu
        } else {
            FoundryCpuLoadCompletion::RestorePrimary
        }
    }

    #[derive(Debug)]
    enum FoundryTranscribeError {
        Cancelled(anyhow::Error),
        ProcessFailure(anyhow::Error),
        Sdk(anyhow::Error),
    }

    impl FoundryTranscribeError {
        fn into_anyhow(self) -> anyhow::Error {
            match self {
                Self::Cancelled(error) | Self::ProcessFailure(error) | Self::Sdk(error) => error,
            }
        }

        fn category(&self) -> &'static str {
            match self {
                Self::Cancelled(_) => "cancelled",
                Self::ProcessFailure(_) => "process_failure",
                Self::Sdk(_) => "cudnn_cuda",
            }
        }

        fn display_text(&self) -> String {
            match self {
                Self::Cancelled(error) | Self::ProcessFailure(error) | Self::Sdk(error) => {
                    redact_sensitive_paths(&format!("{error:#}"))
                }
            }
        }
    }

    fn should_trigger_cpu_fallback(
        already_used_cpu_fallback: bool,
        device: FoundryExecutionDevice,
        execution_provider: Option<&str>,
        error: &FoundryTranscribeError,
    ) -> bool {
        if already_used_cpu_fallback || device != FoundryExecutionDevice::Gpu {
            return false;
        }
        match error {
            FoundryTranscribeError::Cancelled(_) => false,
            FoundryTranscribeError::ProcessFailure(_) => true,
            FoundryTranscribeError::Sdk(err) => {
                is_cuda_fallback_candidate(device, execution_provider, &format!("{err:#}"))
            }
        }
    }

    #[derive(Debug, Clone)]
    struct LoadedModelInfo {
        alias: String,
        model_id: String,
        device: FoundryExecutionDevice,
        execution_provider: Option<String>,
        temporary_cpu_fallback_lease: Option<FoundryTemporaryCpuFallbackLease>,
    }

    impl LoadedModelInfo {
        fn from_prepared(
            info: PreparedModelInfo,
            temporary_cpu_fallback_lease: Option<FoundryTemporaryCpuFallbackLease>,
        ) -> Self {
            Self {
                alias: info.alias,
                model_id: info.model_id,
                device: info.device,
                execution_provider: info.execution_provider,
                temporary_cpu_fallback_lease,
            }
        }

        fn is_temporary_cpu_fallback(&self) -> bool {
            self.temporary_cpu_fallback_lease.is_some()
        }
    }

    #[derive(Debug, Clone)]
    struct PrimaryModelInfo {
        alias: String,
        model_id: String,
        device: FoundryExecutionDevice,
        execution_provider: Option<String>,
    }

    impl PrimaryModelInfo {
        fn from_loaded(loaded: &LoadedModelInfo) -> Self {
            Self {
                alias: loaded.alias.clone(),
                model_id: loaded.model_id.clone(),
                device: loaded.device,
                execution_provider: loaded.execution_provider.clone(),
            }
        }
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum ActiveOpKind {
        Prepare,
        Transcribe,
        PrimaryRecovery,
    }

    #[derive(Clone)]
    struct ActiveOperation {
        id: u64,
        kind: ActiveOpKind,
        route_epoch: Option<FoundryRouteEpoch>,
        cancelled: Arc<AtomicBool>,
        cancel_notify: Arc<Notify>,
        temp_cpu_supervisor: Option<(FoundryTemporaryCpuFallbackLease, LocalAsrSupervisor)>,
    }

    #[derive(Default)]
    struct RuntimeState {
        worker_epoch: u64,
        loaded: Option<LoadedModelInfo>,
        primary_by_alias: HashMap<String, PrimaryModelInfo>,
        active_op: Option<ActiveOperation>,
        cancelled_routes: VecDeque<u64>,
    }

    impl RuntimeState {
        fn record_cancelled_route(&mut self, epoch: FoundryRouteEpoch) {
            if !self.cancelled_routes.contains(&epoch.0) {
                if self.cancelled_routes.len() >= MAX_CANCELLED_ROUTE_HISTORY {
                    self.cancelled_routes.pop_front();
                }
                self.cancelled_routes.push_back(epoch.0);
            }
        }

        fn is_route_cancelled(&self, epoch: FoundryRouteEpoch) -> bool {
            self.cancelled_routes.contains(&epoch.0)
        }
    }

    struct ActiveOpGuard<'a> {
        runtime: &'a FoundryLocalRuntime,
        id: u64,
        cancelled: Arc<AtomicBool>,
        cancel_notify: Arc<Notify>,
    }

    impl ActiveOpGuard<'_> {
        fn is_cancelled(&self) -> bool {
            self.cancelled.load(Ordering::SeqCst)
        }

        fn check_cancelled(&self, message: &'static str) -> Result<()> {
            if self.is_cancelled() {
                anyhow::bail!("{message}");
            }
            Ok(())
        }

        fn set_temp_cpu_supervisor(
            &self,
            lease: FoundryTemporaryCpuFallbackLease,
            supervisor: LocalAsrSupervisor,
        ) -> bool {
            let mut state = self.runtime.state.lock();
            if self.is_cancelled() {
                return false;
            }
            if let Some(op) = state.active_op.as_mut().filter(|op| op.id == self.id) {
                op.temp_cpu_supervisor = Some((lease, supervisor));
                return true;
            }
            false
        }

        fn clear_temp_cpu_supervisor(&self) {
            let mut state = self.runtime.state.lock();
            if let Some(op) = state.active_op.as_mut().filter(|op| op.id == self.id) {
                op.temp_cpu_supervisor = None;
            }
        }
    }

    impl Drop for ActiveOpGuard<'_> {
        fn drop(&mut self) {
            let mut temp_cpu_to_stop = None;
            {
                let mut state = self.runtime.state.lock();
                if let Some(op) = state.active_op.take_if(|op| op.id == self.id) {
                    if let Some((lease, cpu_sup)) = op.temp_cpu_supervisor {
                        state.loaded.take_if(|loaded| {
                            loaded.temporary_cpu_fallback_lease == Some(lease)
                        });
                        temp_cpu_to_stop = Some(cpu_sup);
                    }
                }
                if !self.runtime.supervisor.is_running() {
                    state
                        .loaded
                        .take_if(|loaded| !loaded.is_temporary_cpu_fallback());
                }
            }
            if let Some(cpu_sup) = temp_cpu_to_stop {
                cpu_sup.stop();
            }
        }
    }

    enum WorkerCallOutcome {
        Reply(WorkerReply),
        Cancelled,
        ProcessFailure(String),
        TransportError(String),
    }

    async fn call_worker_with_progress<F>(
        supervisor: &LocalAsrSupervisor,
        request: &WorkerRequest,
        timeout: Duration,
        cancelled: &AtomicBool,
        cancel_notify: &Notify,
        mut on_progress: F,
    ) -> WorkerCallOutcome
    where
        F: FnMut(WorkerProgress) + Send,
    {
        if cancelled.load(Ordering::SeqCst) {
            return WorkerCallOutcome::Cancelled;
        }
        let result = tokio::select! {
            biased;
            _ = wait_cancelled(cancelled, cancel_notify) => {
                supervisor.stop();
                return WorkerCallOutcome::Cancelled;
            }
            res = supervisor.call_with_progress(
                request,
                &[],
                timeout,
                move |value: serde_json::Value| {
                    if let Ok(event) = serde_json::from_value::<WorkerProgress>(value) {
                        on_progress(event);
                    }
                },
            ) => res
        };
        if cancelled.load(Ordering::SeqCst) {
            return WorkerCallOutcome::Cancelled;
        }
        match result {
            Ok(reply) => WorkerCallOutcome::Reply(reply),
            Err(error) => {
                let message = redact_sensitive_paths(&error.to_string());
                if error.is_process_failure() {
                    WorkerCallOutcome::ProcessFailure(message)
                } else {
                    WorkerCallOutcome::TransportError(message)
                }
            }
        }
    }

    async fn call_worker(
        supervisor: &LocalAsrSupervisor,
        request: &WorkerRequest,
        timeout: Duration,
        cancelled: &AtomicBool,
        cancel_notify: &Notify,
    ) -> WorkerCallOutcome {
        if cancelled.load(Ordering::SeqCst) {
            return WorkerCallOutcome::Cancelled;
        }
        let result = tokio::select! {
            biased;
            _ = wait_cancelled(cancelled, cancel_notify) => {
                supervisor.stop();
                return WorkerCallOutcome::Cancelled;
            }
            res = supervisor.call(request, &[], timeout) => res
        };
        if cancelled.load(Ordering::SeqCst) {
            return WorkerCallOutcome::Cancelled;
        }
        match result {
            Ok(reply) => WorkerCallOutcome::Reply(reply),
            Err(error) => {
                let message = redact_sensitive_paths(&error.to_string());
                if error.is_process_failure() {
                    WorkerCallOutcome::ProcessFailure(message)
                } else {
                    WorkerCallOutcome::TransportError(message)
                }
            }
        }
    }

    #[derive(Debug, Clone)]
    struct FoundryCpuSwitch {
        model_id: String,
        cache_hit: bool,
    }

    #[derive(Debug, Clone)]
    struct GpuFailureContext {
        gpu_model_id: String,
        gpu_error: String,
        error_category: &'static str,
    }

    #[allow(async_fn_in_trait)]
    trait FoundryExecutionAdapter {
        fn alias(&self) -> &str;
        fn execution_device(&self) -> FoundryExecutionDevice;
        fn execution_provider(&self) -> Option<&str>;
        fn model_id(&self) -> &str;
        async fn transcribe(
            &mut self,
            audio_path: &Path,
            timeout: Duration,
        ) -> std::result::Result<String, FoundryTranscribeError>;
        async fn switch_to_cpu(
            &mut self,
            notices: &FoundryFallbackNoticeCallback,
        ) -> Result<FoundryCpuSwitch>;
        async fn finish(&mut self) -> Result<()>;
    }

    async fn transcribe_recording_with_adapter<A: FoundryExecutionAdapter>(
        adapter: &mut A,
        audio_paths: &[PathBuf],
        audio_timeout: Duration,
        notices: &FoundryFallbackNoticeCallback,
    ) -> Result<FoundryTranscriptionOutcome> {
        transcribe_recording_with_initial_failure(adapter, audio_paths, audio_timeout, notices, None)
            .await
    }

    async fn transcribe_recording_with_initial_failure<A: FoundryExecutionAdapter>(
        adapter: &mut A,
        audio_paths: &[PathBuf],
        audio_timeout: Duration,
        notices: &FoundryFallbackNoticeCallback,
        initial_gpu_failure: Option<GpuFailureContext>,
    ) -> Result<FoundryTranscriptionOutcome> {
        let result = async {
            if audio_paths.is_empty() {
                return Ok(FoundryTranscriptionOutcome::default());
            }

            let mut outcome = FoundryTranscriptionOutcome {
                texts: Vec::with_capacity(audio_paths.len()),
                used_cpu_fallback: false,
                gpu_model_id: initial_gpu_failure
                    .as_ref()
                    .map(|failure| failure.gpu_model_id.clone())
                    .or_else(|| {
                        (adapter.execution_device() == FoundryExecutionDevice::Gpu)
                            .then(|| adapter.model_id().to_string())
                    }),
                cpu_model_id: None,
                primary_recovery: None,
            };
            let mut fallback_gpu_error = None;
            let mut fallback_started_at = None;
            let mut deadline = Instant::now()
                .checked_add(audio_timeout)
                .context("Foundry Local Whisper transcription timeout is too large")?;

            if let Some(initial) = initial_gpu_failure {
                let fallback_started = Instant::now();
                let alias = adapter.alias().to_string();
                log::warn!(
                    "[foundry-asr] event=gpu_fallback_detected alias={} gpu_model={} stage=load error_category={}",
                    alias,
                    initial.gpu_model_id,
                    initial.error_category
                );
                notices(FoundryFallbackNotice::SwitchingToCpu);
                let cpu = match adapter.switch_to_cpu(notices).await {
                    Ok(cpu) => cpu,
                    Err(cpu_error) => {
                        log::error!(
                            "[foundry-asr] event=gpu_fallback_failed alias={} gpu_model={} fallback_stage=cpu_prepare duration_ms={} error_category=cpu_prepare",
                            alias,
                            initial.gpu_model_id,
                            fallback_started.elapsed().as_millis()
                        );
                        return Err(anyhow::Error::new(FoundryCpuFallbackTerminalError {
                            gpu_error: redact_sensitive_paths(&initial.gpu_error),
                            cpu_error: redact_sensitive_paths(&format!("{cpu_error:#}")),
                        }));
                    }
                };
                log::warn!(
                    "[foundry-asr] event=gpu_fallback_cpu_ready alias={} gpu_model={} cpu_model={} cpu_cache_hit={} duration_ms={}",
                    alias,
                    initial.gpu_model_id,
                    cpu.model_id,
                    cpu.cache_hit,
                    fallback_started.elapsed().as_millis()
                );
                outcome.used_cpu_fallback = true;
                outcome.cpu_model_id = Some(cpu.model_id);
                fallback_gpu_error = Some(redact_sensitive_paths(&initial.gpu_error));
                fallback_started_at = Some(fallback_started);
                deadline = Instant::now()
                    .checked_add(audio_timeout)
                    .context("Foundry CPU fallback timeout is too large")?;
            }

            for (index, audio_path) in audio_paths.iter().enumerate() {
                let timeout = match remaining_transcription_timeout(deadline, Instant::now()) {
                    Ok(timeout) => timeout,
                    Err(timeout_error)
                        if !outcome.used_cpu_fallback
                            && adapter.execution_device() == FoundryExecutionDevice::Gpu =>
                    {
                        let gpu_error = format!(
                            "Foundry Local Whisper total timeout exhausted before chunk {}/{}: {timeout_error:#}",
                            index + 1,
                            audio_paths.len()
                        );
                        let fallback_started = Instant::now();
                        let alias = adapter.alias().to_string();
                        let gpu_model_id = adapter.model_id().to_string();
                        log::warn!(
                            "[foundry-asr] event=gpu_fallback_detected alias={} gpu_model={} chunk={}/{} error_category=process_failure",
                            alias,
                            gpu_model_id,
                            index + 1,
                            audio_paths.len()
                        );
                        notices(FoundryFallbackNotice::SwitchingToCpu);
                        let cpu = match adapter.switch_to_cpu(notices).await {
                            Ok(cpu) => cpu,
                            Err(cpu_error) => {
                                return Err(anyhow::Error::new(FoundryCpuFallbackTerminalError {
                                    gpu_error: redact_sensitive_paths(&gpu_error),
                                    cpu_error: redact_sensitive_paths(&format!("{cpu_error:#}")),
                                }));
                            }
                        };
                        outcome.used_cpu_fallback = true;
                        outcome.cpu_model_id = Some(cpu.model_id);
                        fallback_gpu_error = Some(redact_sensitive_paths(&gpu_error));
                        fallback_started_at = Some(fallback_started);
                        deadline = Instant::now()
                            .checked_add(audio_timeout)
                            .context("Foundry CPU fallback timeout is too large")?;
                        remaining_transcription_timeout(deadline, Instant::now())?
                    }
                    Err(timeout_error) if outcome.used_cpu_fallback => {
                        return Err(anyhow::Error::new(FoundryCpuFallbackTerminalError {
                            gpu_error: fallback_gpu_error
                                .clone()
                                .unwrap_or_else(|| "unknown GPU error".to_string()),
                            cpu_error: redact_sensitive_paths(&format!(
                                "Foundry Local Whisper total timeout exhausted before chunk {}/{}: {timeout_error:#}",
                                index + 1,
                                audio_paths.len()
                            )),
                        }));
                    }
                    Err(timeout_error) => {
                        return Err(timeout_error).with_context(|| {
                            format!(
                                "Foundry Local Whisper total timeout exhausted before chunk {}/{}",
                                index + 1,
                                audio_paths.len()
                            )
                        });
                    }
                };

                match adapter.transcribe(audio_path, timeout).await {
                    Ok(text) => outcome.texts.push(text),
                    Err(error)
                        if should_trigger_cpu_fallback(
                            outcome.used_cpu_fallback,
                            adapter.execution_device(),
                            adapter.execution_provider(),
                            &error,
                        ) =>
                    {
                        let gpu_error = error.display_text();
                        let error_category = error.category();
                        let fallback_started = Instant::now();
                        let alias = adapter.alias().to_string();
                        let gpu_model_id = adapter.model_id().to_string();
                        log::warn!(
                            "[foundry-asr] event=gpu_fallback_detected alias={} gpu_model={} chunk={}/{} error_category={}",
                            alias,
                            gpu_model_id,
                            index + 1,
                            audio_paths.len(),
                            error_category
                        );
                        notices(FoundryFallbackNotice::SwitchingToCpu);
                        let cpu = match adapter.switch_to_cpu(notices).await {
                            Ok(cpu) => cpu,
                            Err(cpu_error) => {
                                log::error!(
                                    "[foundry-asr] event=gpu_fallback_failed alias={} gpu_model={} fallback_stage=cpu_prepare duration_ms={} error_category=cpu_prepare",
                                    alias,
                                    gpu_model_id,
                                    fallback_started.elapsed().as_millis()
                                );
                                return Err(anyhow::Error::new(FoundryCpuFallbackTerminalError {
                                    gpu_error: redact_sensitive_paths(&gpu_error),
                                    cpu_error: redact_sensitive_paths(&format!("{cpu_error:#}")),
                                }));
                            }
                        };
                        log::warn!(
                            "[foundry-asr] event=gpu_fallback_cpu_ready alias={} gpu_model={} cpu_model={} cpu_cache_hit={} duration_ms={}",
                            alias,
                            gpu_model_id,
                            cpu.model_id,
                            cpu.cache_hit,
                            fallback_started.elapsed().as_millis()
                        );
                        outcome.used_cpu_fallback = true;
                        outcome.cpu_model_id = Some(cpu.model_id);
                        fallback_gpu_error = Some(redact_sensitive_paths(&gpu_error));
                        fallback_started_at = Some(fallback_started);
                        deadline = Instant::now()
                            .checked_add(audio_timeout)
                            .context("Foundry CPU fallback timeout is too large")?;
                        let retry_timeout =
                            remaining_transcription_timeout(deadline, Instant::now())?;
                        let text = match adapter.transcribe(audio_path, retry_timeout).await {
                            Ok(text) => text,
                            Err(cpu_error) => {
                                log::error!(
                                    "[foundry-asr] event=gpu_fallback_failed alias={} gpu_model={} cpu_model={} fallback_stage=cpu_inference duration_ms={} error_category=cpu_inference",
                                    alias,
                                    gpu_model_id,
                                    outcome.cpu_model_id.as_deref().unwrap_or("unknown"),
                                    fallback_started.elapsed().as_millis()
                                );
                                return Err(anyhow::Error::new(FoundryCpuFallbackTerminalError {
                                    gpu_error: fallback_gpu_error
                                        .clone()
                                        .unwrap_or_else(|| "unknown GPU error".to_string()),
                                    cpu_error: cpu_error.display_text(),
                                }));
                            }
                        };
                        outcome.texts.push(text);
                    }
                    Err(error) if outcome.used_cpu_fallback => {
                        log::error!(
                            "[foundry-asr] event=gpu_fallback_failed alias={} gpu_model={} cpu_model={} fallback_stage=cpu_inference duration_ms={} error_category=cpu_inference",
                            adapter.alias(),
                            outcome.gpu_model_id.as_deref().unwrap_or("unknown"),
                            outcome.cpu_model_id.as_deref().unwrap_or("unknown"),
                            fallback_started_at
                                .map(|started| started.elapsed().as_millis())
                                .unwrap_or_default()
                        );
                        return Err(anyhow::Error::new(FoundryCpuFallbackTerminalError {
                            gpu_error: fallback_gpu_error
                                .clone()
                                .unwrap_or_else(|| "unknown GPU error".to_string()),
                            cpu_error: error.display_text(),
                        }));
                    }
                    Err(error) => return Err(error.into_anyhow()),
                }
            }
            if outcome.used_cpu_fallback {
                log::info!(
                    "[foundry-asr] event=gpu_fallback_completed alias={} gpu_model={} cpu_model={} duration_ms={}",
                    adapter.alias(),
                    outcome.gpu_model_id.as_deref().unwrap_or("unknown"),
                    outcome.cpu_model_id.as_deref().unwrap_or("unknown"),
                    fallback_started_at
                        .map(|started| started.elapsed().as_millis())
                        .unwrap_or_default()
                );
            }
            Ok(outcome)
        }
        .await;

        if let Err(error) = adapter.finish().await {
            log::warn!("[foundry-asr] release temporary CPU fallback model failed: {error:#}");
        }
        result
    }

    fn remaining_transcription_timeout(deadline: Instant, now: Instant) -> Result<Duration> {
        deadline
            .checked_duration_since(now)
            .filter(|duration| !duration.is_zero())
            .ok_or_else(|| anyhow::anyhow!("Foundry Local Whisper total timeout exhausted"))
    }

    enum InitialLoadOutcome {
        Loaded(LoadedModelInfo),
        GpuFallback {
            primary: PrimaryModelInfo,
            failure: GpuFailureContext,
        },
    }

    struct FoundrySupervisedExecution<'a> {
        runtime: &'a FoundryLocalRuntime,
        alias: &'a str,
        paths: WorkerConfigPaths,
        language_hint: Option<String>,
        op: &'a ActiveOpGuard<'a>,
        primary: PrimaryModelInfo,
        loaded: Option<LoadedModelInfo>,
        cpu_supervisor: Option<(FoundryTemporaryCpuFallbackLease, LocalAsrSupervisor)>,
        using_temporary_cpu_fallback: bool,
    }

    impl FoundryExecutionAdapter for FoundrySupervisedExecution<'_> {
        fn alias(&self) -> &str {
            self.alias
        }

        fn execution_device(&self) -> FoundryExecutionDevice {
            self.loaded
                .as_ref()
                .map_or(self.primary.device, |loaded| loaded.device)
        }

        fn execution_provider(&self) -> Option<&str> {
            self.loaded
                .as_ref()
                .and_then(|loaded| loaded.execution_provider.as_deref())
                .or(self.primary.execution_provider.as_deref())
        }

        fn model_id(&self) -> &str {
            self.loaded
                .as_ref()
                .map_or(self.primary.model_id.as_str(), |loaded| {
                    loaded.model_id.as_str()
                })
        }

        async fn transcribe(
            &mut self,
            audio_path: &Path,
            timeout: Duration,
        ) -> std::result::Result<String, FoundryTranscribeError> {
            if self.op.is_cancelled() {
                return Err(FoundryTranscribeError::Cancelled(anyhow::anyhow!(
                    "Foundry Local Whisper transcription cancelled"
                )));
            }
            let Some(loaded) = self.loaded.as_ref() else {
                return Err(FoundryTranscribeError::Sdk(anyhow::anyhow!(
                    "Foundry model is not loaded for transcription"
                )));
            };
            let Some(audio_path_str) = audio_path.to_str() else {
                return Err(FoundryTranscribeError::Sdk(anyhow::anyhow!(
                    "Foundry audio file path is not valid UTF-8"
                )));
            };
            let model_id = loaded.model_id.clone();
            let request = WorkerRequest::TranscribeChunk {
                expected_model_id: model_id.clone(),
                audio_path: audio_path_str.to_string(),
                language_hint: self.language_hint.clone(),
            };
            let supervisor = if self.using_temporary_cpu_fallback {
                self.cpu_supervisor
                    .as_ref()
                    .map(|(_, supervisor)| supervisor)
                    .ok_or_else(|| {
                        FoundryTranscribeError::Sdk(anyhow::anyhow!(
                            "Foundry CPU fallback worker is not active"
                        ))
                    })?
            } else {
                &self.runtime.supervisor
            };

            match call_worker(
                supervisor,
                &request,
                timeout,
                &self.op.cancelled,
                &self.op.cancel_notify,
            )
            .await
            {
                WorkerCallOutcome::Reply(WorkerReply::Transcribed { text }) => Ok(text),
                WorkerCallOutcome::Reply(WorkerReply::Error(failure)) => {
                    if failure.kind == WorkerFailureKind::ModelNotLoaded && !self.using_temporary_cpu_fallback {
                        self.runtime.stop_primary_worker();
                        return Err(FoundryTranscribeError::ProcessFailure(anyhow::anyhow!(
                            "{}",
                            failure.message
                        )));
                    }
                    Err(FoundryTranscribeError::Sdk(anyhow::anyhow!(
                        "{}",
                        failure.message
                    )))
                }
                WorkerCallOutcome::Reply(_) => Err(FoundryTranscribeError::Sdk(anyhow::anyhow!(
                    "unexpected Foundry worker reply during transcription"
                ))),
                WorkerCallOutcome::Cancelled => Err(FoundryTranscribeError::Cancelled(
                    anyhow::anyhow!("Foundry Local Whisper transcription cancelled"),
                )),
                WorkerCallOutcome::ProcessFailure(message) => {
                    if self.using_temporary_cpu_fallback {
                        self.stop_temp_cpu();
                    } else {
                        self.runtime.stop_primary_worker();
                    }
                    Err(FoundryTranscribeError::ProcessFailure(anyhow::anyhow!(
                        "transcribe audio with Foundry model {model_id} failed: {message}"
                    )))
                }
                WorkerCallOutcome::TransportError(message) => Err(FoundryTranscribeError::Sdk(
                    anyhow::anyhow!("Foundry worker error for model {model_id}: {message}"),
                )),
            }
        }

        async fn switch_to_cpu(
            &mut self,
            notices: &FoundryFallbackNoticeCallback,
        ) -> Result<FoundryCpuSwitch> {
            self.op
                .check_cancelled("Foundry Local Whisper prepare cancelled")?;

            // Tear down the failed/tainted GPU worker so VRAM is freed immediately
            // and the CPU retry always runs inside an independent clean process.
            self.runtime.stop_primary_worker();
            self.loaded = None;

            let lease = self.runtime.next_temporary_cpu_fallback_lease();
            let cpu_supervisor = LocalAsrSupervisor::new(FOUNDRY_WORKER_BACKEND);
            if !self
                .op
                .set_temp_cpu_supervisor(lease, cpu_supervisor.clone())
            {
                anyhow::bail!("Foundry Local Whisper prepare cancelled");
            }
            self.cpu_supervisor = Some((lease, cpu_supervisor.clone()));

            let download_request = WorkerRequest::DownloadModel {
                paths: self.paths.clone(),
                alias: self.alias.to_string(),
                preferred_model_id: None,
                force_cpu: true,
            };
            let notices_for_download = Arc::clone(notices);
            let cancelled_for_download = Arc::clone(&self.op.cancelled);
            let download_outcome = call_worker_with_progress(
                &cpu_supervisor,
                &download_request,
                FOUNDRY_DOWNLOAD_TIMEOUT,
                &self.op.cancelled,
                &self.op.cancel_notify,
                move |event| {
                    if cancelled_for_download.load(Ordering::Acquire) {
                        return;
                    }
                    if matches!(event, WorkerProgress::DownloadingCpu) {
                        notices_for_download(FoundryFallbackNotice::DownloadingCpu);
                    }
                },
            )
            .await;

            let downloaded = match download_outcome {
                WorkerCallOutcome::Reply(WorkerReply::Downloaded(info)) => info,
                WorkerCallOutcome::Reply(WorkerReply::Error(failure)) => {
                    self.stop_temp_cpu();
                    anyhow::bail!("{}", failure.message);
                }
                WorkerCallOutcome::Reply(_) => {
                    self.stop_temp_cpu();
                    anyhow::bail!("unexpected Foundry worker reply during CPU model preparation");
                }
                WorkerCallOutcome::Cancelled => {
                    self.stop_temp_cpu();
                    anyhow::bail!("Foundry Local Whisper prepare cancelled during CPU download");
                }
                WorkerCallOutcome::ProcessFailure(message)
                | WorkerCallOutcome::TransportError(message) => {
                    self.stop_temp_cpu();
                    anyhow::bail!("prepare Foundry CPU model failed: {message}");
                }
            };

            if self.op.is_cancelled() {
                self.stop_temp_cpu();
                anyhow::bail!("Foundry Local Whisper prepare cancelled during CPU download");
            }

            let cpu_model_id = downloaded.model_id.clone();
            log::info!(
                "[foundry-asr] event=cpu_variant_selected alias={} gpu_model={} cpu_model={} cpu_cache_hit={}",
                self.alias,
                self.primary.model_id,
                cpu_model_id,
                downloaded.cache_hit
            );

            let pending_loaded = LoadedModelInfo {
                alias: self.alias.to_string(),
                model_id: cpu_model_id.clone(),
                device: FoundryExecutionDevice::Cpu,
                execution_provider: downloaded.execution_provider.clone(),
                temporary_cpu_fallback_lease: Some(lease),
            };
            self.runtime
                .set_temporary_cpu_loaded_if_active(self.op, pending_loaded);

            let load_request = WorkerRequest::LoadModel {
                paths: self.paths.clone(),
                alias: self.alias.to_string(),
                preferred_model_id: Some(cpu_model_id.clone()),
                force_cpu: true,
            };
            let load_result = match call_worker(
                &cpu_supervisor,
                &load_request,
                FOUNDRY_LOAD_TIMEOUT,
                &self.op.cancelled,
                &self.op.cancel_notify,
            )
            .await
            {
                WorkerCallOutcome::Reply(WorkerReply::Prepared(info)) => Ok(info),
                WorkerCallOutcome::Reply(WorkerReply::Error(failure)) => {
                    Err(anyhow::anyhow!("{}", failure.message))
                }
                WorkerCallOutcome::Reply(_) => Err(anyhow::anyhow!(
                    "unexpected Foundry worker reply during CPU load"
                )),
                WorkerCallOutcome::Cancelled => Err(anyhow::anyhow!(
                    "Foundry Local Whisper prepare cancelled during CPU load"
                )),
                WorkerCallOutcome::ProcessFailure(message)
                | WorkerCallOutcome::TransportError(message) => Err(anyhow::anyhow!(
                    "load Foundry CPU model {cpu_model_id} failed: {message}"
                )),
            };

            match cpu_load_completion(load_result.is_ok(), self.op.is_cancelled()) {
                FoundryCpuLoadCompletion::UseCpu => {
                    let prepared = load_result.expect("UseCpu requires Ok load result");
                    let loaded = LoadedModelInfo::from_prepared(prepared, Some(lease));
                    self.runtime
                        .set_temporary_cpu_loaded_if_active(self.op, loaded.clone());
                    self.loaded = Some(loaded);
                    self.using_temporary_cpu_fallback = true;
                    log::warn!(
                        "[foundry-asr] event=cpu_load_completed alias={} gpu_model={} cpu_model={} cpu_cache_hit={}",
                        self.alias,
                        self.primary.model_id,
                        cpu_model_id,
                        downloaded.cache_hit
                    );
                    Ok(FoundryCpuSwitch {
                        model_id: cpu_model_id,
                        cache_hit: downloaded.cache_hit,
                    })
                }
                FoundryCpuLoadCompletion::RestorePrimary => {
                    let error = load_result.expect_err("failed CPU load must carry an error");
                    self.stop_temp_cpu();
                    Err(error)
                }
                FoundryCpuLoadCompletion::Cancelled => {
                    self.stop_temp_cpu();
                    anyhow::bail!("Foundry Local Whisper prepare cancelled during CPU load");
                }
            }
        }

        async fn finish(&mut self) -> Result<()> {
            self.stop_temp_cpu();
            self.using_temporary_cpu_fallback = false;
            Ok(())
        }
    }

    impl FoundrySupervisedExecution<'_> {
        fn stop_temp_cpu(&mut self) {
            if let Some((lease, cpu_sup)) = self.cpu_supervisor.take() {
                cpu_sup.stop();
                self.runtime.clear_temporary_cpu_loaded(lease);
                self.op.clear_temp_cpu_supervisor();
            }
        }
    }

    pub struct FoundryLocalRuntime {
        lifecycle: AsyncMutex<()>,
        supervisor: LocalAsrSupervisor,
        cancel_prepare: Arc<AtomicBool>,
        temporary_cpu_fallback_sequence: AtomicU64,
        route_epoch: AtomicU64,
        op_sequence: AtomicU64,
        state: Mutex<RuntimeState>,
    }

    impl Default for FoundryLocalRuntime {
        fn default() -> Self {
            Self::new()
        }
    }

    impl FoundryLocalRuntime {
        pub fn new() -> Self {
            Self {
                lifecycle: AsyncMutex::new(()),
                supervisor: LocalAsrSupervisor::new(FOUNDRY_WORKER_BACKEND),
                cancel_prepare: Arc::new(AtomicBool::new(false)),
                temporary_cpu_fallback_sequence: AtomicU64::new(0),
                route_epoch: AtomicU64::new(0),
                op_sequence: AtomicU64::new(0),
                state: Mutex::new(RuntimeState::default()),
            }
        }

        pub async fn status_snapshot(
            &self,
            active_model: &str,
            runtime_source: &str,
        ) -> FoundryRuntimeStatus {
            let loaded_model_id = self
                .reconcile_loaded_snapshot()
                .map(|loaded| loaded.model_id);
            let native_ready = loaded_model_id.is_some();
            FoundryRuntimeStatus {
                provider_id: PROVIDER_ID.into(),
                available: true,
                runtime_ready: native_ready,
                runtime_source: foundry_native::normalize_runtime_source_str(runtime_source),
                active_model: active_model.to_string(),
                loaded_model_id,
                endpoint: None,
                error: None,
            }
        }

        pub(crate) fn is_loaded_for(&self, alias: &str) -> bool {
            self.reconcile_loaded_snapshot()
                .is_some_and(|loaded| loaded.alias == alias)
        }

        /// Process isolation tears down the Foundry SDK singleton with the worker process,
        /// so downloads and storage rebinds never require restarting OpenLess.
        pub fn restart_required(&self) -> bool {
            false
        }

        pub fn storage_configuration_locked(&self) -> bool {
            false
        }

        /// Immediately tears down any running worker so the next call binds the new storage root.
        pub fn rebind_storage(&self) {
            self.advance_route_epoch();
            let temp_cpu = {
                let mut state = self.state.lock();
                state.worker_epoch = state.worker_epoch.wrapping_add(1);
                state.loaded = None;
                state.primary_by_alias.clear();
                let mut temp = None;
                if let Some(op) = state.active_op.as_mut() {
                    op.cancelled.store(true, Ordering::SeqCst);
                    op.cancel_notify.notify_waiters();
                    if let Some((_, cpu_sup)) = op.temp_cpu_supervisor.take() {
                        temp = Some(cpu_sup);
                    }
                }
                temp
            };
            self.supervisor.stop();
            if let Some(cpu_sup) = temp_cpu {
                cpu_sup.stop();
            }
        }

        pub async fn download_with_progress<F>(
            &self,
            alias: &str,
            runtime_source: &str,
            progress: F,
        ) -> Result<()>
        where
            F: Fn(FoundryPrepareProgressPayload) + Send + Sync + 'static,
        {
            self.download_with_progress_inner(alias, runtime_source, progress)
                .await
                .map_err(sanitize_error)
        }

        async fn download_with_progress_inner<F>(
            &self,
            alias: &str,
            runtime_source: &str,
            progress: F,
        ) -> Result<()>
        where
            F: Fn(FoundryPrepareProgressPayload) + Send + Sync + 'static,
        {
            self.advance_route_epoch();
            let _lifecycle = self.lifecycle.lock().await;
            self.cancel_prepare.store(false, Ordering::SeqCst);
            let op = self.begin_active_op(ActiveOpKind::Prepare, None);
            let source = foundry_native::normalize_runtime_source(runtime_source);
            let progress: FoundryPrepareProgressCallback = Arc::new(progress);

            if !foundry_native::runtime_ready() {
                self.stop_primary_worker();
            }

            let result = async {
                self.ensure_native_runtime_cancellable(alias, source, &progress, &op)
                    .await?;
                op.check_cancelled("Foundry Local Whisper prepare cancelled")?;

                let paths = resolve_worker_config_paths();
                let request = WorkerRequest::DownloadModel {
                    paths,
                    alias: alias.to_string(),
                    preferred_model_id: None,
                    force_cpu: false,
                };
                let progress_cb = Arc::clone(&progress);
                let cancelled_for_cb = Arc::clone(&op.cancelled);
                let outcome = call_worker_with_progress(
                    &self.supervisor,
                    &request,
                    FOUNDRY_DOWNLOAD_TIMEOUT,
                    &op.cancelled,
                    &op.cancel_notify,
                    move |event| {
                        if cancelled_for_cb.load(Ordering::Acquire) {
                            return;
                        }
                        if let WorkerProgress::Prepare(payload) = event {
                            progress_cb(payload);
                        }
                    },
                )
                .await;

                let downloaded = match outcome {
                    WorkerCallOutcome::Reply(WorkerReply::Downloaded(info)) => info,
                    WorkerCallOutcome::Reply(WorkerReply::Error(failure)) => {
                        anyhow::bail!("{}", failure.message);
                    }
                    WorkerCallOutcome::Reply(_) => {
                        anyhow::bail!("unexpected Foundry worker reply during download");
                    }
                    WorkerCallOutcome::Cancelled => {
                        anyhow::bail!("Foundry Local Whisper prepare cancelled");
                    }
                    WorkerCallOutcome::ProcessFailure(message)
                    | WorkerCallOutcome::TransportError(message) => {
                        anyhow::bail!("download Foundry model {alias} failed: {message}");
                    }
                };
                op.check_cancelled("Foundry Local Whisper prepare cancelled")?;

                let path = downloaded
                    .model_path
                    .context("get downloaded Foundry model path")?;
                let cache_root = crate::persistence::foundry_model_cache_root()
                    .context("resolve Foundry model cache directory")?;
                super::super::native_model_receipt::record(&cache_root, alias, &path)
                    .context("record downloaded Foundry model receipt")?;
                progress(FoundryPrepareProgressPayload::finished(
                    alias,
                    format!("{} ready", model_display_label(alias)),
                ));
                Ok::<(), anyhow::Error>(())
            }
            .await;

            // Stop the download worker so resources and DLL handles are released cleanly.
            self.stop_primary_worker();
            result
        }

        pub async fn ensure_loaded(&self, alias: &str, runtime_source: &str) -> Result<String> {
            self.ensure_loaded_with_progress(alias, runtime_source, |_| {})
                .await
        }

        pub async fn ensure_loaded_with_progress<F>(
            &self,
            alias: &str,
            runtime_source: &str,
            progress: F,
        ) -> Result<String>
        where
            F: Fn(FoundryPrepareProgressPayload) + Send + Sync + 'static,
        {
            self.ensure_loaded_with_progress_inner(alias, runtime_source, progress)
                .await
                .map_err(sanitize_error)
        }

        async fn ensure_loaded_with_progress_inner<F>(
            &self,
            alias: &str,
            runtime_source: &str,
            progress: F,
        ) -> Result<String>
        where
            F: Fn(FoundryPrepareProgressPayload) + Send + Sync + 'static,
        {
            self.advance_route_epoch();
            let _lifecycle = self.lifecycle.lock().await;
            self.cancel_prepare.store(false, Ordering::SeqCst);
            let op = self.begin_active_op(ActiveOpKind::Prepare, None);
            let raw: FoundryPrepareProgressCallback = Arc::new(progress);
            let last_emit = Arc::new(AtomicU64::new(0));
            let progress: FoundryPrepareProgressCallback = Arc::new(move |payload| {
                let is_boundary = payload
                    .percent
                    .is_none_or(|percent| percent <= 0.0 || percent >= 100.0);
                if !is_boundary {
                    let now = now_millis();
                    if now.saturating_sub(last_emit.load(Ordering::Relaxed))
                        < PROGRESS_EMIT_MIN_INTERVAL_MS
                    {
                        return;
                    }
                    last_emit.store(now, Ordering::Relaxed);
                }
                raw(payload);
            });

            self.ensure_model_downloaded(alias)?;
            if let Some(loaded) = self.cached_loaded_model(alias) {
                progress(FoundryPrepareProgressPayload::finished(
                    alias,
                    "Foundry model already loaded",
                ));
                return Ok(loaded.model_id);
            }

            let source = foundry_native::normalize_runtime_source(runtime_source);
            self.ensure_native_runtime_cancellable(alias, source, &progress, &op)
                .await?;
            op.check_cancelled("Foundry Local Whisper prepare cancelled")?;

            let paths = resolve_worker_config_paths();
            let preferred_model_id = self
                .primary_model_snapshot(alias)
                .map(|primary| primary.model_id);
            let started_worker_epoch = self.worker_epoch_snapshot();
            let request = WorkerRequest::LoadModel {
                paths,
                alias: alias.to_string(),
                preferred_model_id,
                force_cpu: false,
            };

            let progress_cb = Arc::clone(&progress);
            let cancelled_for_cb = Arc::clone(&op.cancelled);
            let outcome = call_worker_with_progress(
                &self.supervisor,
                &request,
                FOUNDRY_LOAD_TIMEOUT,
                &op.cancelled,
                &op.cancel_notify,
                move |event| {
                    if cancelled_for_cb.load(Ordering::Acquire) {
                        return;
                    }
                    if let WorkerProgress::Prepare(payload) = event {
                        progress_cb(payload);
                    }
                },
            )
            .await;

            match outcome {
                WorkerCallOutcome::Reply(WorkerReply::Prepared(info)) => {
                    if let Some(cleared) = info.cleared_primary_model_id.as_deref() {
                        self.clear_primary_if_model_id(alias, cleared);
                    }
                    if op.is_cancelled() || self.worker_epoch_snapshot() != started_worker_epoch {
                        self.stop_primary_worker();
                        anyhow::bail!("Foundry Local Whisper prepare cancelled");
                    }
                    let model_id = info.model_id.clone();
                    let loaded = LoadedModelInfo::from_prepared(info, None);
                    if !self.set_primary_loaded_if_epoch(started_worker_epoch, loaded) {
                        self.stop_primary_worker();
                        anyhow::bail!("Foundry Local Whisper prepare cancelled");
                    }
                    Ok(model_id)
                }
                WorkerCallOutcome::Reply(WorkerReply::Error(failure)) => {
                    if let Some(cleared) = failure.cleared_primary_model_id.as_deref() {
                        self.clear_primary_if_model_id(alias, cleared);
                    }
                    if failure.kind == WorkerFailureKind::PrimaryLoadFailed {
                        self.stop_primary_worker();
                    }
                    anyhow::bail!("{}", failure.message)
                }
                WorkerCallOutcome::Reply(_) => {
                    self.stop_primary_worker();
                    anyhow::bail!("unexpected Foundry worker reply during load")
                }
                WorkerCallOutcome::Cancelled => {
                    self.stop_primary_worker();
                    anyhow::bail!("Foundry Local Whisper prepare cancelled")
                }
                WorkerCallOutcome::ProcessFailure(message)
                | WorkerCallOutcome::TransportError(message) => {
                    self.stop_primary_worker();
                    anyhow::bail!("load Foundry model {alias} failed: {message}")
                }
            }
        }

        pub fn request_cancel_prepare(&self) {
            self.advance_route_epoch();
            self.cancel_prepare.store(true, Ordering::SeqCst);
            let temp_cpu = {
                let mut state = self.state.lock();
                state.worker_epoch = state.worker_epoch.wrapping_add(1);
                state.loaded = None;
                let mut temp = None;
                if let Some(op) = state.active_op.as_mut() {
                    op.cancelled.store(true, Ordering::SeqCst);
                    op.cancel_notify.notify_waiters();
                    if let Some((_, cpu_sup)) = op.temp_cpu_supervisor.take() {
                        temp = Some(cpu_sup);
                    }
                }
                temp
            };
            self.supervisor.stop();
            if let Some(cpu_sup) = temp_cpu {
                cpu_sup.stop();
            }
        }

        pub(crate) fn request_cancel_transcription(
            &self,
            expected_epoch: FoundryRouteEpoch,
        ) -> Option<FoundryTemporaryCpuFallbackLease> {
            let (lease, stop_primary, stop_cpu) = {
                let mut state = self.state.lock();
                let is_current = self
                    .route_epoch
                    .compare_exchange(
                        expected_epoch.0,
                        expected_epoch.0.wrapping_add(1),
                        Ordering::SeqCst,
                        Ordering::SeqCst,
                    )
                    .is_ok();
                if is_current {
                    self.cancel_prepare.store(true, Ordering::SeqCst);
                }
                state.record_cancelled_route(expected_epoch);

                let mut lease = None;
                let mut stop_primary = false;
                let mut stop_cpu = None;

                if let Some(op) = state
                    .active_op
                    .as_mut()
                    .filter(|op| op.route_epoch == Some(expected_epoch))
                {
                    let first_cancel = !op.cancelled.swap(true, Ordering::SeqCst);
                    op.cancel_notify.notify_waiters();
                    if let Some((temp_lease, cpu_sup)) = op.temp_cpu_supervisor.take() {
                        lease = Some(temp_lease);
                        stop_cpu = Some(cpu_sup);
                        if state.loaded.as_ref().is_some_and(|loaded| {
                            loaded.temporary_cpu_fallback_lease == Some(temp_lease)
                        }) {
                            state.loaded.take();
                        }
                    } else if first_cancel {
                        stop_primary = true;
                        state.worker_epoch = state.worker_epoch.wrapping_add(1);
                        state
                            .loaded
                            .take_if(|loaded| !loaded.is_temporary_cpu_fallback());
                    }
                }
                (lease, stop_primary, stop_cpu)
            };

            if stop_primary {
                self.supervisor.stop();
            }
            if let Some(cpu_sup) = stop_cpu {
                cpu_sup.stop();
            }
            lease
        }

        #[cfg(test)]
        pub(crate) fn cancel_prepare_requested_for_tests(&self) -> bool {
            self.cancel_prepare.load(Ordering::SeqCst)
        }

        pub(crate) async fn transcribe_audio_files(
            &self,
            request: FoundryTranscribeRequest<'_>,
        ) -> Result<FoundryTranscriptionOutcome> {
            self.transcribe_audio_files_inner(request)
                .await
                .map_err(sanitize_error)
        }

        async fn transcribe_audio_files_inner(
            &self,
            request: FoundryTranscribeRequest<'_>,
        ) -> Result<FoundryTranscriptionOutcome> {
            let FoundryTranscribeRequest {
                route_epoch,
                alias,
                runtime_source,
                language_hint,
                audio_paths,
                audio_timeout,
                notices,
            } = request;

            let _lifecycle = self.lifecycle.lock().await;
            let op = self.try_begin_transcribe_op(route_epoch)?;
            let source = foundry_native::normalize_runtime_source(runtime_source);
            let paths = resolve_worker_config_paths();

            let initial = self
                .load_primary_for_transcribe(alias, source, &paths, &op)
                .await?;

            let (primary, loaded, initial_gpu_failure) = match initial {
                InitialLoadOutcome::Loaded(loaded) => {
                    let primary = PrimaryModelInfo::from_loaded(&loaded);
                    (primary, Some(loaded), None)
                }
                InitialLoadOutcome::GpuFallback { primary, failure } => {
                    (primary, None, Some(failure))
                }
            };

            let mut execution = FoundrySupervisedExecution {
                runtime: self,
                alias,
                paths,
                language_hint: normalized_language_hint(language_hint),
                op: &op,
                primary: primary.clone(),
                loaded,
                cpu_supervisor: None,
                using_temporary_cpu_fallback: false,
            };

            let mut outcome = transcribe_recording_with_initial_failure(
                &mut execution,
                audio_paths,
                audio_timeout,
                &notices,
                initial_gpu_failure,
            )
            .await?;

            if op.is_cancelled() {
                anyhow::bail!("Foundry Local Whisper transcription cancelled");
            }

            if outcome.used_cpu_fallback {
                outcome.primary_recovery = Some(FoundryPrimaryRecoveryToken::new(
                    alias,
                    primary.model_id,
                    route_epoch,
                ));
            }
            Ok(outcome)
        }

        async fn load_primary_for_transcribe(
            &self,
            alias: &str,
            runtime_source: RuntimeSource,
            paths: &WorkerConfigPaths,
            op: &ActiveOpGuard<'_>,
        ) -> Result<InitialLoadOutcome> {
            self.ensure_model_downloaded(alias)?;
            if let Some(loaded) = self.cached_loaded_model(alias) {
                return Ok(InitialLoadOutcome::Loaded(loaded));
            }

            let noop_progress: FoundryPrepareProgressCallback = Arc::new(|_| {});
            self.ensure_native_runtime_cancellable(alias, runtime_source, &noop_progress, op)
                .await?;
            op.check_cancelled("Foundry Local Whisper transcription cancelled")?;

            let prior_primary = self.primary_model_snapshot(alias);
            let preferred_model_id = prior_primary.as_ref().map(|primary| primary.model_id.clone());
            let started_worker_epoch = self.worker_epoch_snapshot();
            let request = WorkerRequest::LoadModel {
                paths: paths.clone(),
                alias: alias.to_string(),
                preferred_model_id,
                force_cpu: false,
            };

            let selected_primary: Arc<Mutex<Option<PrimaryModelInfo>>> = Arc::new(Mutex::new(None));
            let selected_for_cb = Arc::clone(&selected_primary);
            let outcome = call_worker_with_progress(
                &self.supervisor,
                &request,
                FOUNDRY_LOAD_TIMEOUT,
                &op.cancelled,
                &op.cancel_notify,
                move |event| {
                    if let WorkerProgress::SelectedPrimary {
                        alias,
                        model_id,
                        device,
                        execution_provider,
                    } = event
                    {
                        *selected_for_cb.lock() = Some(PrimaryModelInfo {
                            alias,
                            model_id,
                            device,
                            execution_provider,
                        });
                    }
                },
            )
            .await;

            match outcome {
                WorkerCallOutcome::Reply(WorkerReply::Prepared(info)) => {
                    if let Some(cleared) = info.cleared_primary_model_id.as_deref() {
                        self.clear_primary_if_model_id(alias, cleared);
                    }
                    if op.is_cancelled() || self.worker_epoch_snapshot() != started_worker_epoch {
                        self.stop_primary_worker();
                        anyhow::bail!("Foundry Local Whisper transcription cancelled");
                    }
                    let loaded = LoadedModelInfo::from_prepared(info, None);
                    if !self.set_primary_loaded_if_epoch(started_worker_epoch, loaded.clone()) {
                        self.stop_primary_worker();
                        anyhow::bail!("Foundry Local Whisper transcription cancelled");
                    }
                    Ok(InitialLoadOutcome::Loaded(loaded))
                }
                WorkerCallOutcome::Reply(WorkerReply::Error(failure)) => {
                    if let Some(cleared) = failure.cleared_primary_model_id.as_deref() {
                        self.clear_primary_if_model_id(alias, cleared);
                    }
                    if failure.kind == WorkerFailureKind::PrimaryLoadFailed {
                        self.stop_primary_worker();
                    }
                    let device = failure
                        .device
                        .or_else(|| selected_primary.lock().as_ref().map(|p| p.device))
                        .or_else(|| prior_primary.as_ref().map(|p| p.device))
                        .unwrap_or(FoundryExecutionDevice::Other);
                    let execution_provider = failure
                        .execution_provider
                        .clone()
                        .or_else(|| {
                            selected_primary
                                .lock()
                                .as_ref()
                                .and_then(|p| p.execution_provider.clone())
                        })
                        .or_else(|| {
                            prior_primary
                                .as_ref()
                                .and_then(|p| p.execution_provider.clone())
                        });
                    if failure.kind == WorkerFailureKind::PrimaryLoadFailed
                        && is_cuda_fallback_candidate(
                            device,
                            execution_provider.as_deref(),
                            &failure.message,
                        )
                    {
                        let model_id = failure
                            .model_id
                            .or_else(|| selected_primary.lock().as_ref().map(|p| p.model_id.clone()))
                            .or_else(|| prior_primary.as_ref().map(|p| p.model_id.clone()))
                            .unwrap_or_else(|| alias.to_string());
                        return Ok(InitialLoadOutcome::GpuFallback {
                            primary: PrimaryModelInfo {
                                alias: alias.to_string(),
                                model_id: model_id.clone(),
                                device,
                                execution_provider,
                            },
                            failure: GpuFailureContext {
                                gpu_model_id: model_id,
                                gpu_error: failure.message,
                                error_category: "cudnn_cuda",
                            },
                        });
                    }
                    anyhow::bail!("{}", failure.message)
                }
                WorkerCallOutcome::Reply(_) => {
                    self.stop_primary_worker();
                    anyhow::bail!("unexpected Foundry worker reply during load")
                }
                WorkerCallOutcome::Cancelled => {
                    self.stop_primary_worker();
                    anyhow::bail!("Foundry Local Whisper transcription cancelled")
                }
                WorkerCallOutcome::ProcessFailure(message) => {
                    self.stop_primary_worker();
                    let candidate = selected_primary.lock().clone().or(prior_primary);
                    if let Some(primary) =
                        candidate.filter(|info| info.device == FoundryExecutionDevice::Gpu)
                    {
                        let gpu_model_id = primary.model_id.clone();
                        return Ok(InitialLoadOutcome::GpuFallback {
                            primary,
                            failure: GpuFailureContext {
                                gpu_model_id,
                                gpu_error: format!("load Foundry model {alias} failed: {message}"),
                                error_category: "process_failure",
                            },
                        });
                    }
                    anyhow::bail!("load Foundry model {alias} failed: {message}")
                }
                WorkerCallOutcome::TransportError(message) => {
                    self.stop_primary_worker();
                    anyhow::bail!("load Foundry model {alias} failed: {message}")
                }
            }
        }

        pub async fn release_now(&self) -> Result<()> {
            self.advance_route_epoch();
            let wait_started = Instant::now();
            let _lifecycle = self.lifecycle.lock().await;
            let waited_ms = wait_started.elapsed().as_millis();
            if waited_ms >= 100 {
                log::info!(
                    "[foundry-asr] release_now waited {waited_ms} ms for lifecycle lock (in-flight transcribe/download)"
                );
            }
            self.stop_primary_worker();
            Ok(())
        }

        pub(crate) fn begin_route(&self) -> FoundryRouteEpoch {
            self.cancel_background_primary_recovery();
            self.advance_route_epoch()
        }

        pub(crate) fn route_epoch_snapshot(&self) -> FoundryRouteEpoch {
            FoundryRouteEpoch(self.route_epoch.load(Ordering::SeqCst))
        }

        pub fn invalidate_route(&self) {
            self.cancel_background_primary_recovery();
            self.advance_route_epoch();
        }

        pub(crate) async fn release_if_route_epoch(
            &self,
            expected_epoch: FoundryRouteEpoch,
        ) -> Result<bool> {
            let _lifecycle = self.lifecycle.lock().await;
            if self.route_epoch_snapshot() != expected_epoch {
                return Ok(false);
            }
            self.stop_primary_worker();
            self.advance_route_epoch();
            Ok(true)
        }

        pub(crate) async fn release_if_generation(
            &self,
            generation: &AtomicU64,
            expected: u64,
        ) -> Result<bool> {
            let _lifecycle = self.lifecycle.lock().await;
            if generation.load(Ordering::Acquire) != expected {
                return Ok(false);
            }
            self.stop_primary_worker();
            self.advance_route_epoch();
            Ok(true)
        }

        pub async fn release_temporary_cpu_fallback(
            &self,
            cancelled_lease: FoundryTemporaryCpuFallbackLease,
        ) -> Result<()> {
            let _lifecycle = self.lifecycle.lock().await;
            let mut stop_cpu = None;
            let released_info;
            {
                let mut state = self.state.lock();
                if let Some(op) = state.active_op.as_mut() {
                    if let Some((_, cpu_sup)) = op
                        .temp_cpu_supervisor
                        .take_if(|(lease, _)| *lease == cancelled_lease)
                    {
                        stop_cpu = Some(cpu_sup);
                    }
                }
                released_info = state.loaded.take_if(|loaded| {
                    should_release_temporary_cpu_fallback(
                        loaded.temporary_cpu_fallback_lease,
                        cancelled_lease,
                    )
                });
            }
            if let Some(cpu_sup) = stop_cpu {
                cpu_sup.stop();
            }
            if let Some(loaded) = released_info {
                log::info!(
                    "[foundry-asr] event=cpu_fallback_released alias={} cpu_model={}",
                    loaded.alias,
                    loaded.model_id
                );
            }
            Ok(())
        }

        pub async fn model_dir_for_alias(&self, alias: &str) -> Result<PathBuf> {
            self.model_dir_for_alias_inner(alias)
                .await
                .map_err(sanitize_error)
        }

        async fn model_dir_for_alias_inner(&self, alias: &str) -> Result<PathBuf> {
            let _lifecycle = self.lifecycle.lock().await;
            let root = crate::persistence::foundry_model_cache_root()
                .context("resolve Foundry model cache directory")?;
            if let Some(installed) = super::super::native_model_receipt::installed_dir(&root, alias)
            {
                return Ok(installed);
            }
            if !self.supervisor.is_running() {
                return Ok(root);
            }
            let op = self.begin_active_op(ActiveOpKind::Prepare, None);
            let request = WorkerRequest::ModelPath {
                paths: resolve_worker_config_paths(),
                alias: alias.to_string(),
            };
            match call_worker(
                &self.supervisor,
                &request,
                FOUNDRY_METADATA_TIMEOUT,
                &op.cancelled,
                &op.cancel_notify,
            )
            .await
            {
                WorkerCallOutcome::Reply(WorkerReply::ModelPath { path }) => Ok(path),
                WorkerCallOutcome::Reply(WorkerReply::Error(failure)) => {
                    anyhow::bail!("{}", failure.message)
                }
                WorkerCallOutcome::ProcessFailure(_) => {
                    self.stop_primary_worker();
                    Ok(root)
                }
                WorkerCallOutcome::Cancelled => {
                    anyhow::bail!("Foundry Local Whisper prepare cancelled")
                }
                WorkerCallOutcome::TransportError(message) => {
                    anyhow::bail!("get Foundry model path {alias} failed: {message}")
                }
                WorkerCallOutcome::Reply(_) => Ok(root),
            }
        }

        pub async fn inspect_models(
            &self,
            aliases: &[String],
        ) -> Result<Vec<super::FoundryNativeModelState>> {
            let root = crate::persistence::foundry_model_cache_root()
                .context("resolve Foundry model cache directory")
                .map_err(sanitize_error)?;
            Ok(aliases
                .iter()
                .map(|alias| super::FoundryNativeModelState {
                    alias: alias.clone(),
                    cached: super::super::native_model_receipt::installed_dir(&root, alias)
                        .is_some(),
                    size_bytes: None,
                    display_name: None,
                })
                .collect())
        }

        pub async fn delete_model(&self, alias: &str) -> Result<()> {
            self.delete_model_inner(alias).await.map_err(sanitize_error)
        }

        async fn delete_model_inner(&self, alias: &str) -> Result<()> {
            self.advance_route_epoch();
            let _lifecycle = self.lifecycle.lock().await;
            let root = crate::persistence::foundry_model_cache_root()
                .context("resolve Foundry model cache directory")?;
            self.state.lock().primary_by_alias.remove(alias);

            if !self.supervisor.is_running() {
                return super::super::native_model_receipt::remove(&root, alias)
                    .context("remove Foundry model files");
            }

            let op = self.begin_active_op(ActiveOpKind::Prepare, None);
            let request = WorkerRequest::DeleteModel {
                paths: resolve_worker_config_paths(),
                alias: alias.to_string(),
            };
            match call_worker(
                &self.supervisor,
                &request,
                FOUNDRY_METADATA_TIMEOUT,
                &op.cancelled,
                &op.cancel_notify,
            )
            .await
            {
                WorkerCallOutcome::Reply(WorkerReply::Deleted) => {
                    let mut state = self.state.lock();
                    if state
                        .loaded
                        .as_ref()
                        .is_some_and(|loaded| loaded.alias == alias)
                    {
                        state.loaded.take();
                    }
                    drop(state);
                    super::super::native_model_receipt::forget(&root, alias)
                        .context("forget Foundry model receipt")?;
                    Ok(())
                }
                WorkerCallOutcome::Reply(WorkerReply::Error(failure)) => {
                    anyhow::bail!("{}", failure.message)
                }
                WorkerCallOutcome::ProcessFailure(_) => {
                    self.stop_primary_worker();
                    super::super::native_model_receipt::remove(&root, alias)
                        .context("remove Foundry model files")
                }
                WorkerCallOutcome::Cancelled => {
                    anyhow::bail!("Foundry Local Whisper prepare cancelled")
                }
                WorkerCallOutcome::TransportError(message) => {
                    anyhow::bail!("remove Foundry model cache {alias} failed: {message}")
                }
                WorkerCallOutcome::Reply(_) => {
                    anyhow::bail!("unexpected Foundry worker reply during model deletion")
                }
            }
        }

        pub async fn restore_primary_for_keep_alive(
            &self,
            token: &FoundryPrimaryRecoveryToken,
        ) -> Result<bool> {
            self.restore_primary_for_keep_alive_inner(token)
                .await
                .map_err(sanitize_error)
        }

        async fn restore_primary_for_keep_alive_inner(
            &self,
            token: &FoundryPrimaryRecoveryToken,
        ) -> Result<bool> {
            let _lifecycle = self.lifecycle.lock().await;
            if !self.route_is_current(token) {
                return Ok(false);
            }

            if let Some(loaded) = self.reconcile_loaded_snapshot() {
                if loaded.model_id == token.primary_model_id && !loaded.is_temporary_cpu_fallback()
                {
                    return Ok(true);
                }
                if !loaded.is_temporary_cpu_fallback() {
                    return Ok(false);
                }
            }

            let Some(primary) = self
                .primary_model_snapshot(&token.alias)
                .filter(|primary| primary.model_id == token.primary_model_id)
            else {
                return Ok(false);
            };
            if primary.device != FoundryExecutionDevice::Gpu {
                self.clear_primary_if_model_id(&token.alias, &token.primary_model_id);
                return Ok(false);
            }

            let op = self.begin_active_op(ActiveOpKind::PrimaryRecovery, Some(token.route_epoch));
            let started_worker_epoch = self.worker_epoch_snapshot();
            let request = WorkerRequest::LoadModel {
                paths: resolve_worker_config_paths(),
                alias: primary.alias.clone(),
                preferred_model_id: Some(token.primary_model_id.clone()),
                force_cpu: false,
            };

            match call_worker(
                &self.supervisor,
                &request,
                FOUNDRY_LOAD_TIMEOUT,
                &op.cancelled,
                &op.cancel_notify,
            )
            .await
            {
                WorkerCallOutcome::Reply(WorkerReply::Prepared(info)) => {
                    if !self.route_is_current(token)
                        || op.is_cancelled()
                        || self.worker_epoch_snapshot() != started_worker_epoch
                    {
                        self.stop_primary_worker();
                        return Ok(false);
                    }
                    if info.model_id != token.primary_model_id {
                        self.clear_primary_if_model_id(&token.alias, &token.primary_model_id);
                        self.stop_primary_worker();
                        return Ok(false);
                    }
                    let loaded = LoadedModelInfo::from_prepared(info, None);
                    if !self.set_primary_loaded_if_epoch(started_worker_epoch, loaded) {
                        self.stop_primary_worker();
                        return Ok(false);
                    }
                    Ok(true)
                }
                WorkerCallOutcome::Reply(WorkerReply::Error(failure)) => {
                    self.clear_primary_if_model_id(&token.alias, &token.primary_model_id);
                    self.stop_primary_worker();
                    if failure.kind == WorkerFailureKind::NotDownloaded {
                        return Ok(false);
                    }
                    anyhow::bail!(
                        "restore Foundry primary model {} failed: {}",
                        token.primary_model_id,
                        failure.message
                    )
                }
                WorkerCallOutcome::Cancelled => {
                    self.stop_primary_worker();
                    Ok(false)
                }
                WorkerCallOutcome::ProcessFailure(message)
                | WorkerCallOutcome::TransportError(message) => {
                    self.clear_primary_if_model_id(&token.alias, &token.primary_model_id);
                    self.stop_primary_worker();
                    anyhow::bail!(
                        "restore Foundry primary model {} failed: {message}",
                        token.primary_model_id
                    )
                }
                WorkerCallOutcome::Reply(_) => {
                    self.stop_primary_worker();
                    Ok(false)
                }
            }
        }

        pub async fn release_primary_if_current(
            &self,
            token: &FoundryPrimaryRecoveryToken,
        ) -> Result<bool> {
            let _lifecycle = self.lifecycle.lock().await;
            if !self.route_is_current(token) {
                return Ok(false);
            }
            let Some(_loaded) = self.reconcile_loaded_snapshot().filter(|loaded| {
                loaded.model_id == token.primary_model_id && !loaded.is_temporary_cpu_fallback()
            }) else {
                return Ok(false);
            };
            self.stop_primary_worker();
            self.advance_route_epoch();
            Ok(true)
        }

        fn ensure_model_downloaded(&self, alias: &str) -> Result<()> {
            let root = crate::persistence::foundry_model_cache_root()
                .context("resolve Foundry model cache directory")?;
            anyhow::ensure!(
                foundry_native::runtime_ready()
                    && super::super::native_model_receipt::installed_dir(&root, alias).is_some(),
                "Foundry model is not downloaded; download it explicitly first"
            );
            Ok(())
        }

        async fn ensure_native_runtime_cancellable(
            &self,
            alias: &str,
            runtime_source: RuntimeSource,
            progress: &FoundryPrepareProgressCallback,
            op: &ActiveOpGuard<'_>,
        ) -> Result<()> {
            op.check_cancelled("Foundry Local Whisper prepare cancelled")?;
            let progress_cb = Arc::clone(progress);
            let alias_owned = alias.to_string();
            let cancelled_flag = Arc::clone(&op.cancelled);
            tokio::select! {
                biased;
                _ = wait_cancelled(&op.cancelled, &op.cancel_notify) => {
                    anyhow::bail!("Foundry Local Whisper prepare cancelled");
                }
                result = foundry_native::ensure_runtime(runtime_source, move |label, percent| {
                    if cancelled_flag.load(Ordering::Acquire) {
                        return;
                    }
                    progress_cb(FoundryPrepareProgressPayload::runtime(
                        alias_owned.clone(),
                        label.to_string(),
                        percent,
                    ));
                }) => {
                    result.context("download Foundry Local native runtime")?;
                }
            }
            op.check_cancelled("Foundry Local Whisper prepare cancelled")
        }

        fn try_begin_transcribe_op(
            &self,
            route_epoch: FoundryRouteEpoch,
        ) -> Result<ActiveOpGuard<'_>> {
            let id = self
                .op_sequence
                .fetch_add(1, Ordering::SeqCst)
                .wrapping_add(1);
            let cancelled = Arc::new(AtomicBool::new(false));
            let cancel_notify = Arc::new(Notify::new());
            let mut state = self.state.lock();
            if state.is_route_cancelled(route_epoch) {
                anyhow::bail!("Foundry Local Whisper transcription cancelled");
            }
            self.cancel_prepare.store(false, Ordering::SeqCst);
            state.active_op = Some(ActiveOperation {
                id,
                kind: ActiveOpKind::Transcribe,
                route_epoch: Some(route_epoch),
                cancelled: Arc::clone(&cancelled),
                cancel_notify: Arc::clone(&cancel_notify),
                temp_cpu_supervisor: None,
            });
            Ok(ActiveOpGuard {
                runtime: self,
                id,
                cancelled,
                cancel_notify,
            })
        }

        fn begin_active_op(
            &self,
            kind: ActiveOpKind,
            route_epoch: Option<FoundryRouteEpoch>,
        ) -> ActiveOpGuard<'_> {
            let id = self
                .op_sequence
                .fetch_add(1, Ordering::SeqCst)
                .wrapping_add(1);
            let cancelled = Arc::new(AtomicBool::new(false));
            let cancel_notify = Arc::new(Notify::new());
            let mut state = self.state.lock();
            state.active_op = Some(ActiveOperation {
                id,
                kind,
                route_epoch,
                cancelled: Arc::clone(&cancelled),
                cancel_notify: Arc::clone(&cancel_notify),
                temp_cpu_supervisor: None,
            });
            ActiveOpGuard {
                runtime: self,
                id,
                cancelled,
                cancel_notify,
            }
        }

        fn cancel_background_primary_recovery(&self) {
            let stop_primary = {
                let mut state = self.state.lock();
                if let Some(op) = state
                    .active_op
                    .as_mut()
                    .filter(|op| op.kind == ActiveOpKind::PrimaryRecovery)
                {
                    op.cancelled.store(true, Ordering::SeqCst);
                    op.cancel_notify.notify_waiters();
                    state.worker_epoch = state.worker_epoch.wrapping_add(1);
                    state.loaded = None;
                    true
                } else {
                    false
                }
            };
            if stop_primary {
                self.supervisor.stop();
            }
        }

        fn stop_primary_worker(&self) {
            {
                let mut state = self.state.lock();
                state.worker_epoch = state.worker_epoch.wrapping_add(1);
                if state
                    .loaded
                    .as_ref()
                    .is_some_and(|loaded| !loaded.is_temporary_cpu_fallback())
                {
                    state.loaded.take();
                }
            }
            self.supervisor.stop();
        }

        fn worker_epoch_snapshot(&self) -> u64 {
            self.state.lock().worker_epoch
        }

        fn reconcile_loaded_snapshot(&self) -> Option<LoadedModelInfo> {
            let mut state = self.state.lock();
            let loaded = state.loaded.as_ref()?;
            if loaded.is_temporary_cpu_fallback() {
                let cpu_alive = state
                    .active_op
                    .as_ref()
                    .and_then(|op| op.temp_cpu_supervisor.as_ref())
                    .is_some_and(|(lease, sup)| {
                        Some(*lease) == loaded.temporary_cpu_fallback_lease && sup.is_running()
                    });
                if cpu_alive {
                    return Some(loaded.clone());
                }
                state.loaded.take();
                return None;
            }
            if !self.supervisor.is_running() {
                state.loaded.take();
                return None;
            }
            Some(loaded.clone())
        }

        fn cached_loaded_model(&self, alias: &str) -> Option<LoadedModelInfo> {
            self.reconcile_loaded_snapshot().filter(|loaded| {
                may_reuse_loaded_model(&loaded.alias, alias, loaded.is_temporary_cpu_fallback())
            })
        }

        fn primary_model_snapshot(&self, alias: &str) -> Option<PrimaryModelInfo> {
            self.state.lock().primary_by_alias.get(alias).cloned()
        }

        fn set_primary_loaded_if_epoch(
            &self,
            expected_worker_epoch: u64,
            loaded: LoadedModelInfo,
        ) -> bool {
            debug_assert!(!loaded.is_temporary_cpu_fallback());
            if !self.supervisor.is_running() {
                return false;
            }
            let primary = PrimaryModelInfo::from_loaded(&loaded);
            let mut state = self.state.lock();
            if state.worker_epoch != expected_worker_epoch {
                return false;
            }
            state
                .primary_by_alias
                .insert(primary.alias.clone(), primary);
            state.loaded = Some(loaded);
            true
        }

        fn set_temporary_cpu_loaded_if_active(
            &self,
            op: &ActiveOpGuard<'_>,
            loaded: LoadedModelInfo,
        ) {
            debug_assert!(loaded.is_temporary_cpu_fallback());
            let mut state = self.state.lock();
            if !op.is_cancelled()
                && state
                    .active_op
                    .as_ref()
                    .is_some_and(|active| active.id == op.id)
            {
                state.loaded = Some(loaded);
            }
        }

        fn clear_temporary_cpu_loaded(&self, lease: FoundryTemporaryCpuFallbackLease) {
            let mut state = self.state.lock();
            if state
                .loaded
                .as_ref()
                .is_some_and(|loaded| loaded.temporary_cpu_fallback_lease == Some(lease))
            {
                state.loaded.take();
            }
        }

        fn clear_primary_if_model_id(&self, alias: &str, model_id: &str) {
            let mut state = self.state.lock();
            if state
                .primary_by_alias
                .get(alias)
                .is_some_and(|primary| primary.model_id == model_id)
            {
                state.primary_by_alias.remove(alias);
            }
        }

        fn next_temporary_cpu_fallback_lease(&self) -> FoundryTemporaryCpuFallbackLease {
            FoundryTemporaryCpuFallbackLease(
                self.temporary_cpu_fallback_sequence
                    .fetch_add(1, Ordering::SeqCst)
                    .wrapping_add(1),
            )
        }

        fn advance_route_epoch(&self) -> FoundryRouteEpoch {
            FoundryRouteEpoch(
                self.route_epoch
                    .fetch_add(1, Ordering::SeqCst)
                    .wrapping_add(1),
            )
        }

        fn route_is_current(&self, token: &FoundryPrimaryRecoveryToken) -> bool {
            self.route_epoch_snapshot() == token.route_epoch()
        }
    }

    fn resolve_worker_config_paths() -> WorkerConfigPaths {
        let runtime_dir = foundry_native::runtime_dir().ok();
        let candidates = foundry_native_dir_candidates(runtime_dir.as_deref());
        let library_path = select_foundry_native_dir(candidates);
        WorkerConfigPaths {
            app_data_dir: crate::persistence::foundry_app_data_root().ok(),
            model_cache_dir: crate::persistence::foundry_model_cache_root().ok(),
            logs_dir: crate::persistence::foundry_logs_root().ok(),
            library_path,
        }
    }

    fn foundry_native_dir_candidates(runtime_dir: Option<&Path>) -> Vec<PathBuf> {
        let mut candidates = Vec::new();
        if let Some(runtime_dir) = runtime_dir {
            candidates.push(runtime_dir.to_path_buf());
        }
        candidates
    }

    fn select_foundry_native_dir(candidates: Vec<PathBuf>) -> Option<PathBuf> {
        candidates
            .into_iter()
            .find(|dir| dir.join("Microsoft.AI.Foundry.Local.Core.dll").exists())
    }

    #[cfg(test)]
    mod lifecycle_tests {
        use std::{
            collections::VecDeque,
            fs,
            path::{Path, PathBuf},
            sync::Arc,
            time::Duration,
        };

        use anyhow::Result;
        use foundry_local_sdk::AudioTranscriptionResponse;

        use super::super::protocol::{
            is_cuda_cudnn_failure, is_cuda_fallback_candidate, normalized_language_hint,
            redact_sensitive_paths_with_roots, sanitize_error, select_cpu_variant_id,
            FoundryExecutionDevice, FoundryVariantDescriptor, WorkerConfigPaths, WorkerProgress,
            WorkerReply, WorkerRequest,
        };
        use super::super::worker::collect_foundry_transcription_text;
        use super::{
            cpu_load_completion, foundry_native_dir_candidates, may_reuse_loaded_model,
            select_foundry_native_dir, should_release_temporary_cpu_fallback,
            transcribe_recording_with_adapter, transcribe_recording_with_initial_failure,
            FoundryCpuLoadCompletion, FoundryCpuSwitch, FoundryExecutionAdapter,
            FoundryFallbackNotice, FoundryFallbackNoticeCallback, FoundryLocalRuntime,
            FoundryTranscribeError, GpuFailureContext, LoadedModelInfo, PrimaryModelInfo,
        };
        use crate::asr::local::foundry::FoundryPrepareProgressPayload;

        #[tokio::test]
        async fn release_generation_is_rechecked_after_waiting_for_native_lifecycle() {
            let runtime = FoundryLocalRuntime::new();
            let generation = std::sync::atomic::AtomicU64::new(1);
            let guard = runtime.lifecycle.lock().await;
            let release = runtime.release_if_generation(&generation, 1);
            tokio::pin!(release);
            assert!(
                tokio::time::timeout(Duration::from_millis(1), &mut release)
                    .await
                    .is_err()
            );
            generation.store(2, std::sync::atomic::Ordering::Release);
            drop(guard);
            assert!(
                !release.await.unwrap(),
                "stale cleanup must leave the newly-owned runtime intact"
            );
        }

        enum ScriptedTranscription {
            Text(&'static str),
            SdkError(&'static str),
            ProcessFailure(&'static str),
            Cancelled(&'static str),
        }

        enum ScriptedCpuSwitch {
            Success {
                model_id: &'static str,
                download_required: bool,
            },
            Error(&'static str),
        }

        struct ScriptedExecution {
            device: FoundryExecutionDevice,
            execution_provider: Option<&'static str>,
            model_id: String,
            transcriptions: VecDeque<ScriptedTranscription>,
            cpu_switch: Option<ScriptedCpuSwitch>,
            transcribe_devices: Vec<FoundryExecutionDevice>,
            transcribe_timeouts: Vec<Duration>,
            cpu_switch_delay: Duration,
            switch_count: usize,
            finish_count: usize,
            released_temporary_cpu: bool,
        }

        impl ScriptedExecution {
            fn gpu(
                transcriptions: impl IntoIterator<Item = ScriptedTranscription>,
                cpu_switch: ScriptedCpuSwitch,
            ) -> Self {
                Self {
                    device: FoundryExecutionDevice::Gpu,
                    execution_provider: Some("CUDAExecutionProvider"),
                    model_id: "whisper-medium-gpu:4".to_string(),
                    transcriptions: transcriptions.into_iter().collect(),
                    cpu_switch: Some(cpu_switch),
                    transcribe_devices: Vec::new(),
                    transcribe_timeouts: Vec::new(),
                    cpu_switch_delay: Duration::ZERO,
                    switch_count: 0,
                    finish_count: 0,
                    released_temporary_cpu: false,
                }
            }

            fn with_cpu_switch_delay(mut self, delay: Duration) -> Self {
                self.cpu_switch_delay = delay;
                self
            }
        }

        impl FoundryExecutionAdapter for ScriptedExecution {
            fn alias(&self) -> &str {
                "whisper-medium"
            }

            fn execution_device(&self) -> FoundryExecutionDevice {
                self.device
            }

            fn execution_provider(&self) -> Option<&str> {
                self.execution_provider
            }

            fn model_id(&self) -> &str {
                &self.model_id
            }

            async fn transcribe(
                &mut self,
                _audio_path: &Path,
                timeout: Duration,
            ) -> std::result::Result<String, FoundryTranscribeError> {
                self.transcribe_devices.push(self.device);
                self.transcribe_timeouts.push(timeout);
                match self
                    .transcriptions
                    .pop_front()
                    .expect("test script must provide every transcription result")
                {
                    ScriptedTranscription::Text(text) => Ok(text.to_string()),
                    ScriptedTranscription::SdkError(error) => {
                        Err(FoundryTranscribeError::Sdk(anyhow::anyhow!("{error}")))
                    }
                    ScriptedTranscription::ProcessFailure(error) => Err(
                        FoundryTranscribeError::ProcessFailure(anyhow::anyhow!("{error}")),
                    ),
                    ScriptedTranscription::Cancelled(error) => Err(
                        FoundryTranscribeError::Cancelled(anyhow::anyhow!("{error}")),
                    ),
                }
            }

            async fn switch_to_cpu(
                &mut self,
                notices: &FoundryFallbackNoticeCallback,
            ) -> Result<FoundryCpuSwitch> {
                self.switch_count += 1;
                if !self.cpu_switch_delay.is_zero() {
                    tokio::time::sleep(self.cpu_switch_delay).await;
                }
                match self
                    .cpu_switch
                    .take()
                    .expect("CPU switch may only be attempted once")
                {
                    ScriptedCpuSwitch::Success {
                        model_id,
                        download_required,
                    } => {
                        if download_required {
                            notices(FoundryFallbackNotice::DownloadingCpu);
                        }
                        self.device = FoundryExecutionDevice::Cpu;
                        self.execution_provider = Some("CPUExecutionProvider");
                        self.model_id = model_id.to_string();
                        Ok(FoundryCpuSwitch {
                            model_id: model_id.to_string(),
                            cache_hit: !download_required,
                        })
                    }
                    ScriptedCpuSwitch::Error(error) => anyhow::bail!("{error}"),
                }
            }

            async fn finish(&mut self) -> Result<()> {
                self.finish_count += 1;
                self.released_temporary_cpu = self.device == FoundryExecutionDevice::Cpu;
                Ok(())
            }
        }

        fn audio_paths(count: usize) -> Vec<PathBuf> {
            (1..=count)
                .map(|index| PathBuf::from(format!("chunk-{index}.wav")))
                .collect()
        }

        fn notices() -> (
            FoundryFallbackNoticeCallback,
            Arc<std::sync::Mutex<Vec<FoundryFallbackNotice>>>,
        ) {
            let received = Arc::new(std::sync::Mutex::new(Vec::new()));
            let callback_received = Arc::clone(&received);
            let callback: FoundryFallbackNoticeCallback = Arc::new(move |notice| {
                callback_received.lock().unwrap().push(notice);
            });
            (callback, received)
        }

        fn transcription_response(text: &str) -> AudioTranscriptionResponse {
            AudioTranscriptionResponse {
                text: text.to_string(),
                language: None,
                duration: None,
                segments: None,
                words: None,
            }
        }

        #[tokio::test]
        async fn foundry_streaming_transcription_concatenates_ordered_responses() {
            let stream = futures_util::stream::iter([
                Ok::<_, &'static str>(transcription_response("中文")),
                Ok(transcription_response("")),
                Ok(transcription_response("转写完成")),
            ]);

            assert_eq!(
                collect_foundry_transcription_text(stream).await.unwrap(),
                "中文转写完成"
            );
        }

        #[tokio::test]
        async fn foundry_streaming_transcription_propagates_chunk_errors() {
            let stream = futures_util::stream::iter([
                Ok(transcription_response("partial")),
                Err("stream failed"),
            ]);

            assert_eq!(
                collect_foundry_transcription_text(stream)
                    .await
                    .unwrap_err(),
                "stream failed"
            );
        }

        #[tokio::test]
        async fn cuda_failure_retries_the_failed_chunk_once_on_cpu_and_keeps_cpu_for_later_chunks()
        {
            let mut execution = ScriptedExecution::gpu(
                [
                    ScriptedTranscription::Text("first"),
                    ScriptedTranscription::SdkError(
                        "CUDNN_FE failure 11: CUDNN_BACKEND_API_FAILED",
                    ),
                    ScriptedTranscription::Text("second"),
                    ScriptedTranscription::Text("third"),
                ],
                ScriptedCpuSwitch::Success {
                    model_id: "whisper-medium-cpu:4",
                    download_required: true,
                },
            );
            let (callback, received) = notices();

            let outcome = transcribe_recording_with_adapter(
                &mut execution,
                &audio_paths(3),
                Duration::from_secs(30),
                &callback,
            )
            .await
            .unwrap();

            assert_eq!(outcome.texts, ["first", "second", "third"]);
            assert!(outcome.used_cpu_fallback);
            assert_eq!(
                outcome.gpu_model_id.as_deref(),
                Some("whisper-medium-gpu:4")
            );
            assert_eq!(
                outcome.cpu_model_id.as_deref(),
                Some("whisper-medium-cpu:4")
            );
            assert_eq!(execution.switch_count, 1);
            assert_eq!(
                execution.transcribe_devices,
                [
                    FoundryExecutionDevice::Gpu,
                    FoundryExecutionDevice::Gpu,
                    FoundryExecutionDevice::Cpu,
                    FoundryExecutionDevice::Cpu,
                ]
            );
            assert_eq!(execution.finish_count, 1);
            assert!(execution.released_temporary_cpu);
            assert_eq!(
                *received.lock().unwrap(),
                [
                    FoundryFallbackNotice::SwitchingToCpu,
                    FoundryFallbackNotice::DownloadingCpu,
                ]
            );
        }

        #[tokio::test]
        async fn gpu_process_timeout_or_crash_retries_once_on_clean_cpu_worker() {
            let mut execution = ScriptedExecution::gpu(
                [
                    ScriptedTranscription::Text("first"),
                    ScriptedTranscription::ProcessFailure("worker timed out after 30s"),
                    ScriptedTranscription::Text("second"),
                    ScriptedTranscription::Text("third"),
                ],
                ScriptedCpuSwitch::Success {
                    model_id: "whisper-medium-cpu:4",
                    download_required: false,
                },
            );
            // Works for any GPU provider (e.g. DirectML/WebGPU), not only CUDA.
            execution.execution_provider = Some("WebGpuExecutionProvider");
            let (callback, received) = notices();

            let outcome = transcribe_recording_with_adapter(
                &mut execution,
                &audio_paths(3),
                Duration::from_secs(30),
                &callback,
            )
            .await
            .unwrap();

            assert_eq!(outcome.texts, ["first", "second", "third"]);
            assert!(outcome.used_cpu_fallback);
            assert_eq!(execution.switch_count, 1);
            assert_eq!(
                execution.transcribe_devices,
                [
                    FoundryExecutionDevice::Gpu,
                    FoundryExecutionDevice::Gpu,
                    FoundryExecutionDevice::Cpu,
                    FoundryExecutionDevice::Cpu,
                ]
            );
            assert_eq!(execution.finish_count, 1);
            assert!(execution.released_temporary_cpu);
            assert_eq!(
                *received.lock().unwrap(),
                [FoundryFallbackNotice::SwitchingToCpu]
            );
        }

        #[tokio::test]
        async fn gpu_load_process_failure_recovers_on_cpu_once() {
            let mut execution = ScriptedExecution::gpu(
                [
                    ScriptedTranscription::Text("chunk-1"),
                    ScriptedTranscription::Text("chunk-2"),
                ],
                ScriptedCpuSwitch::Success {
                    model_id: "whisper-medium-cpu:4",
                    download_required: false,
                },
            );
            let (callback, received) = notices();

            let outcome = transcribe_recording_with_initial_failure(
                &mut execution,
                &audio_paths(2),
                Duration::from_secs(30),
                &callback,
                Some(GpuFailureContext {
                    gpu_model_id: "whisper-medium-gpu:4".to_string(),
                    gpu_error: "load Foundry model whisper-medium failed: worker timed out"
                        .to_string(),
                    error_category: "process_failure",
                }),
            )
            .await
            .unwrap();

            assert_eq!(outcome.texts, ["chunk-1", "chunk-2"]);
            assert!(outcome.used_cpu_fallback);
            assert_eq!(execution.switch_count, 1);
            assert_eq!(
                execution.transcribe_devices,
                [FoundryExecutionDevice::Cpu, FoundryExecutionDevice::Cpu]
            );
            assert_eq!(execution.finish_count, 1);
            assert!(execution.released_temporary_cpu);
            assert_eq!(
                *received.lock().unwrap(),
                [FoundryFallbackNotice::SwitchingToCpu]
            );
        }

        #[tokio::test]
        async fn gpu_timeout_followed_by_cpu_timeout_is_terminal_without_second_retry() {
            let mut execution = ScriptedExecution::gpu(
                [
                    ScriptedTranscription::ProcessFailure("GPU worker hung and was killed"),
                    ScriptedTranscription::ProcessFailure("CPU worker timed out"),
                ],
                ScriptedCpuSwitch::Success {
                    model_id: "whisper-medium-cpu:4",
                    download_required: false,
                },
            );
            let (callback, _) = notices();

            let error = transcribe_recording_with_adapter(
                &mut execution,
                &audio_paths(1),
                Duration::from_secs(30),
                &callback,
            )
            .await
            .unwrap_err();

            assert!(super::super::is_terminal_foundry_fallback_error(&error));
            assert_eq!(execution.switch_count, 1);
            assert_eq!(
                execution.transcribe_devices,
                [FoundryExecutionDevice::Gpu, FoundryExecutionDevice::Cpu]
            );
            assert_eq!(execution.finish_count, 1);
            assert!(execution.released_temporary_cpu);
        }

        #[tokio::test]
        async fn cpu_retry_receives_a_fresh_inference_budget_after_model_preparation() {
            let mut execution = ScriptedExecution::gpu(
                [
                    ScriptedTranscription::SdkError("CUDNN_BACKEND_API_FAILED during GPU inference"),
                    ScriptedTranscription::Text("recovered"),
                ],
                ScriptedCpuSwitch::Success {
                    model_id: "whisper-medium-cpu:4",
                    download_required: true,
                },
            )
            .with_cpu_switch_delay(Duration::from_millis(100));
            let (callback, _) = notices();

            let outcome = transcribe_recording_with_adapter(
                &mut execution,
                &audio_paths(1),
                Duration::from_millis(150),
                &callback,
            )
            .await
            .unwrap();

            assert_eq!(outcome.texts, ["recovered"]);
            assert_eq!(execution.transcribe_timeouts.len(), 2);
            assert!(
                execution.transcribe_timeouts[1] >= Duration::from_millis(120),
                "CPU retry should retain a fresh dynamic inference budget after preparation"
            );
        }

        #[tokio::test]
        async fn cancelled_gpu_transcription_does_not_trigger_cpu_fallback() {
            let mut execution = ScriptedExecution::gpu(
                [ScriptedTranscription::Cancelled(
                    "Foundry Local Whisper transcription cancelled",
                )],
                ScriptedCpuSwitch::Success {
                    model_id: "whisper-medium-cpu:4",
                    download_required: false,
                },
            );
            let (callback, received) = notices();

            let error = transcribe_recording_with_adapter(
                &mut execution,
                &audio_paths(1),
                Duration::from_secs(30),
                &callback,
            )
            .await
            .unwrap_err();

            assert!(error.to_string().contains("transcription cancelled"));
            assert!(!super::super::is_terminal_foundry_fallback_error(&error));
            assert_eq!(execution.switch_count, 0);
            assert_eq!(execution.finish_count, 1);
            assert!(received.lock().unwrap().is_empty());
        }

        #[tokio::test]
        async fn non_cuda_failure_keeps_the_existing_error_path_without_cpu_fallback() {
            let mut execution = ScriptedExecution::gpu(
                [ScriptedTranscription::SdkError("network request timed out")],
                ScriptedCpuSwitch::Success {
                    model_id: "whisper-medium-cpu:4",
                    download_required: false,
                },
            );
            let (callback, received) = notices();

            let error = transcribe_recording_with_adapter(
                &mut execution,
                &audio_paths(1),
                Duration::from_secs(30),
                &callback,
            )
            .await
            .unwrap_err();

            assert!(error.to_string().contains("network request timed out"));
            assert!(!super::super::is_terminal_foundry_fallback_error(&error));
            assert_eq!(execution.switch_count, 0);
            assert_eq!(execution.finish_count, 1);
            assert!(!execution.released_temporary_cpu);
            assert!(received.lock().unwrap().is_empty());
        }

        #[tokio::test]
        async fn process_failure_on_cpu_variant_does_not_trigger_cpu_fallback() {
            let mut execution = ScriptedExecution::gpu(
                [ScriptedTranscription::ProcessFailure(
                    "CPU worker timed out",
                )],
                ScriptedCpuSwitch::Success {
                    model_id: "whisper-medium-cpu:4",
                    download_required: false,
                },
            );
            execution.device = FoundryExecutionDevice::Cpu;
            execution.execution_provider = Some("CPUExecutionProvider");
            execution.model_id = "whisper-medium-cpu:4".to_string();
            let (callback, received) = notices();

            let error = transcribe_recording_with_adapter(
                &mut execution,
                &audio_paths(1),
                Duration::from_secs(30),
                &callback,
            )
            .await
            .unwrap_err();

            assert!(!super::super::is_terminal_foundry_fallback_error(&error));
            assert_eq!(execution.switch_count, 0);
            assert_eq!(execution.finish_count, 1);
            assert!(received.lock().unwrap().is_empty());
        }

        #[tokio::test]
        async fn unavailable_cpu_variant_is_a_terminal_fallback_error_without_a_second_gpu_attempt()
        {
            let mut execution = ScriptedExecution::gpu(
                [ScriptedTranscription::SdkError(
                    "Failed to initialize CUDNN Frontend",
                )],
                ScriptedCpuSwitch::Error("Foundry model whisper-medium has no CPU variant"),
            );
            let (callback, _) = notices();

            let error = transcribe_recording_with_adapter(
                &mut execution,
                &audio_paths(1),
                Duration::from_secs(30),
                &callback,
            )
            .await
            .unwrap_err();

            assert!(super::super::is_terminal_foundry_fallback_error(&error));
            assert!(error
                .to_string()
                .contains("Failed to initialize CUDNN Frontend"));
            assert!(error.to_string().contains("has no CPU variant"));
            assert_eq!(execution.switch_count, 1);
            assert_eq!(execution.transcribe_devices, [FoundryExecutionDevice::Gpu]);
            assert_eq!(execution.finish_count, 1);
        }

        #[tokio::test]
        async fn cpu_transcription_failure_is_terminal_and_still_releases_the_cpu_model() {
            let mut execution = ScriptedExecution::gpu(
                [
                    ScriptedTranscription::SdkError(
                        "Could not locate cudnn_engines_precompiled64_9.dll",
                    ),
                    ScriptedTranscription::SdkError("CPU model inference failed"),
                ],
                ScriptedCpuSwitch::Success {
                    model_id: "whisper-medium-cpu:4",
                    download_required: false,
                },
            );
            let (callback, _) = notices();

            let error = transcribe_recording_with_adapter(
                &mut execution,
                &audio_paths(1),
                Duration::from_secs(30),
                &callback,
            )
            .await
            .unwrap_err();

            assert!(super::super::is_terminal_foundry_fallback_error(&error));
            assert!(error.to_string().contains("CPU model inference failed"));
            assert_eq!(execution.switch_count, 1);
            assert_eq!(
                execution.transcribe_devices,
                [FoundryExecutionDevice::Gpu, FoundryExecutionDevice::Cpu]
            );
            assert_eq!(execution.finish_count, 1);
            assert!(execution.released_temporary_cpu);
        }

        #[test]
        fn cpu_load_completion_never_restores_primary_after_cancellation() {
            assert_eq!(
                cpu_load_completion(true, true),
                FoundryCpuLoadCompletion::Cancelled
            );
            assert_eq!(
                cpu_load_completion(false, true),
                FoundryCpuLoadCompletion::Cancelled
            );
            assert_eq!(
                cpu_load_completion(false, false),
                FoundryCpuLoadCompletion::RestorePrimary
            );
            assert_eq!(
                cpu_load_completion(true, false),
                FoundryCpuLoadCompletion::UseCpu
            );
        }

        #[test]
        fn cuda_fallback_requires_the_cuda_execution_provider() {
            let cudnn_error = "CUDNN_FE failure 11: CUDNN_BACKEND_API_FAILED";

            assert!(is_cuda_cudnn_failure(cudnn_error));
            assert!(is_cuda_fallback_candidate(
                FoundryExecutionDevice::Gpu,
                Some("CUDAExecutionProvider"),
                cudnn_error,
            ));
            assert!(!is_cuda_fallback_candidate(
                FoundryExecutionDevice::Gpu,
                Some("WebGpuExecutionProvider"),
                cudnn_error,
            ));
            assert!(!is_cuda_fallback_candidate(
                FoundryExecutionDevice::Cpu,
                Some("CPUExecutionProvider"),
                cudnn_error,
            ));
        }

        #[test]
        fn cpu_variant_selection_uses_device_type_and_highest_version() {
            let variants = [
                FoundryVariantDescriptor::new(
                    "whisper-medium-cuda-gpu:4",
                    4,
                    FoundryExecutionDevice::Gpu,
                ),
                FoundryVariantDescriptor::new(
                    "whisper-medium-generic-cpu:3",
                    3,
                    FoundryExecutionDevice::Cpu,
                ),
                FoundryVariantDescriptor::new(
                    "whisper-medium-generic-cpu:4",
                    4,
                    FoundryExecutionDevice::Cpu,
                ),
            ];

            assert_eq!(
                select_cpu_variant_id(&variants).as_deref(),
                Some("whisper-medium-generic-cpu:4")
            );
        }

        #[test]
        fn temporary_cpu_model_is_not_reused_by_the_next_recording() {
            assert!(may_reuse_loaded_model(
                "whisper-medium",
                "whisper-medium",
                false
            ));
            assert!(!may_reuse_loaded_model(
                "whisper-medium",
                "whisper-medium",
                true
            ));
            assert!(!may_reuse_loaded_model(
                "whisper-small",
                "whisper-medium",
                false
            ));
        }

        #[test]
        fn cancelled_recording_cleanup_matches_only_its_cpu_fallback_lease() {
            let runtime = FoundryLocalRuntime::new();
            let cancelled_lease = runtime.next_temporary_cpu_fallback_lease();
            let newer_lease = runtime.next_temporary_cpu_fallback_lease();

            assert!(should_release_temporary_cpu_fallback(
                Some(cancelled_lease),
                cancelled_lease
            ));
            assert!(!should_release_temporary_cpu_fallback(
                Some(newer_lease),
                cancelled_lease
            ));
        }

        #[test]
        fn stale_transcription_cancel_cannot_touch_the_current_route() {
            let runtime = FoundryLocalRuntime::new();
            let old_route = runtime.begin_route();
            let current_route = runtime.begin_route();

            assert_eq!(
                runtime.request_cancel_transcription(old_route),
                None,
                "a stale provider must not cancel the current route"
            );
            assert_eq!(runtime.route_epoch_snapshot(), current_route);
            assert!(!runtime.cancel_prepare_requested_for_tests());
        }

        #[test]
        fn current_transcription_cancel_invalidates_its_route() {
            let runtime = FoundryLocalRuntime::new();
            let route = runtime.begin_route();

            assert_eq!(runtime.request_cancel_transcription(route), None);
            assert_ne!(runtime.route_epoch_snapshot(), route);
            assert!(runtime.cancel_prepare_requested_for_tests());
        }

        #[tokio::test]
        async fn stale_transcription_cancel_still_cancels_owned_active_op_without_touching_new_route(
        ) {
            let runtime = FoundryLocalRuntime::new();
            let old_route = runtime.begin_route();
            let op = runtime.try_begin_transcribe_op(old_route).unwrap();
            let current_route = runtime.begin_route();
            let worker_epoch_before = runtime.worker_epoch_snapshot();
            let cancel_notify = Arc::clone(&op.cancel_notify);
            let notified = cancel_notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();

            assert_eq!(runtime.request_cancel_transcription(old_route), None);
            assert!(op.is_cancelled());
            tokio::time::timeout(Duration::from_millis(100), notified)
                .await
                .expect("stale active_op must wake on cancellation");
            assert_ne!(runtime.worker_epoch_snapshot(), worker_epoch_before);
            assert_eq!(runtime.route_epoch_snapshot(), current_route);
            assert!(!runtime.cancel_prepare_requested_for_tests());
            drop(op);

            // Temporary CPU fallback active_op owned by an older route must also
            // cancel and return its own lease without advancing the newer route.
            let cpu_route = runtime.begin_route();
            let cpu_op = runtime.try_begin_transcribe_op(cpu_route).unwrap();
            let lease = runtime.next_temporary_cpu_fallback_lease();
            assert!(cpu_op.set_temp_cpu_supervisor(
                lease,
                openless_asr_supervisor::LocalAsrSupervisor::new("foundry"),
            ));
            runtime.set_temporary_cpu_loaded_if_active(
                &cpu_op,
                LoadedModelInfo {
                    alias: "whisper-medium".into(),
                    model_id: "whisper-medium-cpu:4".into(),
                    device: FoundryExecutionDevice::Cpu,
                    execution_provider: Some("CPUExecutionProvider".into()),
                    temporary_cpu_fallback_lease: Some(lease),
                },
            );
            let newest_route = runtime.begin_route();

            assert_eq!(runtime.request_cancel_transcription(cpu_route), Some(lease));
            assert!(cpu_op.is_cancelled());
            assert!(runtime.state.lock().loaded.is_none());
            assert_eq!(runtime.route_epoch_snapshot(), newest_route);
            assert!(!runtime.cancel_prepare_requested_for_tests());
            drop(cpu_op);

            // Pre-cancelled stale route is rejected if it acquires lifecycle later,
            // while the newer route can still start cleanly.
            let queued_old = runtime.begin_route();
            let active_new = runtime.begin_route();
            assert_eq!(runtime.request_cancel_transcription(queued_old), None);
            assert!(runtime.try_begin_transcribe_op(queued_old).is_err());
            let new_op = runtime.try_begin_transcribe_op(active_new).unwrap();
            assert!(!new_op.is_cancelled());
        }

        #[test]
        fn stale_transcription_cancel_never_harms_newer_active_op_or_temp_cpu_lease() {
            let runtime = FoundryLocalRuntime::new();
            let old_route = runtime.begin_route();
            let current_route = runtime.begin_route();
            let current_op = runtime.try_begin_transcribe_op(current_route).unwrap();
            let current_lease = runtime.next_temporary_cpu_fallback_lease();
            assert!(current_op.set_temp_cpu_supervisor(
                current_lease,
                openless_asr_supervisor::LocalAsrSupervisor::new("foundry"),
            ));
            runtime.set_temporary_cpu_loaded_if_active(
                &current_op,
                LoadedModelInfo {
                    alias: "whisper-medium".into(),
                    model_id: "whisper-medium-cpu:4".into(),
                    device: FoundryExecutionDevice::Cpu,
                    execution_provider: Some("CPUExecutionProvider".into()),
                    temporary_cpu_fallback_lease: Some(current_lease),
                },
            );
            let worker_epoch_before = runtime.worker_epoch_snapshot();

            assert_eq!(runtime.request_cancel_transcription(old_route), None);
            assert!(!current_op.is_cancelled());
            assert_eq!(runtime.route_epoch_snapshot(), current_route);
            assert_eq!(runtime.worker_epoch_snapshot(), worker_epoch_before);
            assert!(!runtime.cancel_prepare_requested_for_tests());
            let state = runtime.state.lock();
            assert_eq!(
                state
                    .loaded
                    .as_ref()
                    .and_then(|loaded| loaded.temporary_cpu_fallback_lease),
                Some(current_lease)
            );
            assert!(state
                .active_op
                .as_ref()
                .and_then(|op| op.temp_cpu_supervisor.as_ref())
                .is_some());
        }

        #[test]
        fn a_new_route_invalidates_an_old_primary_recovery_token() {
            let runtime = FoundryLocalRuntime::new();
            let epoch = runtime.advance_route_epoch();
            let token = super::super::FoundryPrimaryRecoveryToken {
                alias: "whisper-medium".to_string(),
                primary_model_id: "whisper-medium-cuda-gpu:4".to_string(),
                route_epoch: epoch,
            };

            assert!(runtime.route_is_current(&token));
            runtime.advance_route_epoch();
            assert!(!runtime.route_is_current(&token));
        }

        #[test]
        fn rebind_storage_clears_state_without_requiring_restart() {
            let runtime = FoundryLocalRuntime::new();
            let initial_route = runtime.begin_route();
            let initial_worker_epoch = runtime.worker_epoch_snapshot();
            {
                let mut state = runtime.state.lock();
                state.primary_by_alias.insert(
                    "whisper-small".to_string(),
                    PrimaryModelInfo {
                        alias: "whisper-small".to_string(),
                        model_id: "whisper-small-gpu:1".to_string(),
                        device: FoundryExecutionDevice::Gpu,
                        execution_provider: Some("CUDAExecutionProvider".to_string()),
                    },
                );
                state.loaded = Some(LoadedModelInfo {
                    alias: "whisper-small".to_string(),
                    model_id: "whisper-small-gpu:1".to_string(),
                    device: FoundryExecutionDevice::Gpu,
                    execution_provider: Some("CUDAExecutionProvider".to_string()),
                    temporary_cpu_fallback_lease: None,
                });
            }

            assert!(!runtime.restart_required());
            assert!(!runtime.storage_configuration_locked());

            runtime.rebind_storage();

            assert!(!runtime.restart_required());
            assert!(!runtime.storage_configuration_locked());
            assert_ne!(runtime.route_epoch_snapshot(), initial_route);
            assert_ne!(runtime.worker_epoch_snapshot(), initial_worker_epoch);
            assert!(runtime.state.lock().loaded.is_none());
            assert!(runtime.state.lock().primary_by_alias.is_empty());
        }

        #[test]
        fn stale_worker_epoch_or_dead_worker_cannot_pollute_loaded_state() {
            let runtime = FoundryLocalRuntime::new();
            let stale_epoch = runtime.worker_epoch_snapshot();
            runtime.stop_primary_worker();

            let loaded = LoadedModelInfo {
                alias: "whisper-small".to_string(),
                model_id: "whisper-small-gpu:1".to_string(),
                device: FoundryExecutionDevice::Gpu,
                execution_provider: Some("CUDAExecutionProvider".to_string()),
                temporary_cpu_fallback_lease: None,
            };

            assert!(!runtime.set_primary_loaded_if_epoch(stale_epoch, loaded));
            assert!(!runtime.is_loaded_for("whisper-small"));
        }

        #[test]
        fn sensitive_path_redactor_scrubs_paths_and_preserves_diagnostics() {
            let roots = vec![
                r"C:\Users\Mary Jane Watson\AppData\Roaming".to_string(),
                r"C:\Users\Mary Jane Watson".to_string(),
            ];

            assert_eq!(
                redact_sensitive_paths_with_roots(
                    r"create C:\Users\Mary Jane Watson\AppData\Roaming\OpenLess\models failed: access denied",
                    &roots,
                ),
                "create <path> failed: access denied"
            );
            assert_eq!(
                redact_sensitive_paths_with_roots(
                    r#"open "C:\Users\Alice Smith\AppData\Local\Temp\OpenLess\foundry-whisper-1.wav" failed"#,
                    &roots,
                ),
                r#"open "<path>" failed"#
            );
            assert_eq!(
                redact_sensitive_paths_with_roots(
                    r"open \\fileserver\users\alice\secret.wav: permission denied",
                    &roots,
                ),
                "open <path>: permission denied"
            );
            assert_eq!(
                redact_sensitive_paths_with_roots(
                    "open /Users/alice/Library/Application Support/OpenLess/model.onnx: No such file",
                    &roots,
                ),
                "open <path>: No such file"
            );
            assert_eq!(
                redact_sensitive_paths_with_roots(
                    "Could not locate cudnn_engines_precompiled64_9.dll for whisper-medium-gpu:4",
                    &roots,
                ),
                "Could not locate cudnn_engines_precompiled64_9.dll for whisper-medium-gpu:4"
            );
            assert_eq!(
                redact_sensitive_paths_with_roots(
                    "Install from https://aka.ms/windowsappsdk/1.8/windowsappruntimeinstall-x64.exe",
                    &roots,
                ),
                "Install from https://aka.ms/windowsappsdk/1.8/windowsappruntimeinstall-x64.exe"
            );

            let terminal = sanitize_error(anyhow::Error::new(
                super::super::FoundryCpuFallbackTerminalError {
                    gpu_error: r"failed at C:\Users\Alice\AppData\Local\Temp\a.wav".to_string(),
                    cpu_error: r"failed at C:\Users\Alice\AppData\Local\Temp\b.wav".to_string(),
                },
            ));
            assert!(super::super::is_terminal_foundry_fallback_error(&terminal));
            assert!(!terminal.to_string().contains(r"C:\Users"));
            assert!(terminal.to_string().contains("<path>"));
        }

        #[test]
        fn worker_protocol_round_trips_requests_progress_and_replies() {
            let request = WorkerRequest::LoadModel {
                paths: WorkerConfigPaths {
                    app_data_dir: Some(PathBuf::from("app-data")),
                    model_cache_dir: Some(PathBuf::from("cache")),
                    logs_dir: Some(PathBuf::from("logs")),
                    library_path: Some(PathBuf::from("runtime")),
                },
                alias: "whisper-small".to_string(),
                preferred_model_id: Some("whisper-small-gpu:1".to_string()),
                force_cpu: false,
            };
            let encoded = serde_json::to_value(&request).unwrap();
            let decoded: WorkerRequest = serde_json::from_value(encoded).unwrap();
            assert_eq!(decoded, request);

            let progress = WorkerProgress::Prepare(FoundryPrepareProgressPayload::load(
                "whisper-small",
                "whisper-small",
                50.0,
            ));
            let encoded = serde_json::to_value(&progress).unwrap();
            let decoded: WorkerProgress = serde_json::from_value(encoded).unwrap();
            assert_eq!(decoded, progress);

            let reply = WorkerReply::Transcribed {
                text: "hello".to_string(),
            };
            let encoded = serde_json::to_value(&reply).unwrap();
            let decoded: WorkerReply = serde_json::from_value(encoded).unwrap();
            assert_eq!(decoded, reply);
        }

        #[test]
        fn runtime_normalizes_language_hint_before_audio_client() {
            assert_eq!(
                normalized_language_hint(Some(" zh ")),
                Some("zh".to_string())
            );
            assert_eq!(normalized_language_hint(Some("")), None);
            assert_eq!(normalized_language_hint(None), None);
        }

        #[test]
        fn runtime_finds_downloaded_foundry_native_runtime_dir() {
            let root = std::env::temp_dir().join(format!(
                "openless-foundry-native-test-{}",
                uuid::Uuid::new_v4()
            ));
            let native_dir = root.join("runtime");
            fs::create_dir_all(&native_dir).unwrap();
            fs::write(
                native_dir.join("Microsoft.AI.Foundry.Local.Core.dll"),
                b"placeholder",
            )
            .unwrap();

            let candidates = foundry_native_dir_candidates(Some(native_dir.as_path()));
            assert_eq!(select_foundry_native_dir(candidates).unwrap(), native_dir);

            fs::remove_dir_all(root).unwrap();
        }
    }
}

pub use imp::FoundryLocalRuntime;

#[cfg(test)]
mod tests {
    use super::FoundryLocalRuntime;

    #[tokio::test]
    async fn new_runtime_reports_native_audio_status_shape() {
        let runtime = FoundryLocalRuntime::new();
        let status = runtime.status_snapshot("whisper-small", "auto").await;

        assert_eq!(status.provider_id, crate::asr::local::foundry::PROVIDER_ID);
        assert_eq!(status.active_model, "whisper-small");
        assert_eq!(status.loaded_model_id, None);
        assert_eq!(status.endpoint, None);
        if status.available {
            assert_eq!(status.error, None);
        } else {
            assert!(status.error.is_some());
        }
    }

    #[tokio::test]
    async fn new_runtime_release_now_has_real_async_unload_contract() {
        let runtime = FoundryLocalRuntime::new();

        runtime.release_now().await.unwrap();

        let status = runtime.status_snapshot("whisper-small", "auto").await;
        assert_eq!(status.loaded_model_id, None);
    }
}
