use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use foundry_local_sdk::{
    AudioTranscriptionResponse, DeviceType, FoundryLocalConfig, FoundryLocalManager, LogLevel,
    Model,
};
use futures_util::{Stream, StreamExt};
use openless_asr_supervisor::Progress;

use super::protocol::{
    model_display_label, normalized_language_hint, redact_sensitive_paths, select_cpu_variant_id,
    DownloadedModelInfo, FoundryExecutionDevice, FoundryVariantDescriptor, PreparedModelInfo,
    WorkerConfigPaths, WorkerFailure, WorkerFailureKind, WorkerProgress, WorkerReply,
    WorkerRequest,
};
use crate::asr::local::foundry::FoundryPrepareProgressPayload;

const PROGRESS_EMIT_MIN_INTERVAL_MS: u64 = 100;

fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or_default()
}

fn device_from_model(model: &Model) -> FoundryExecutionDevice {
    match model
        .info()
        .runtime
        .as_ref()
        .map(|runtime| &runtime.device_type)
    {
        Some(DeviceType::CPU) => FoundryExecutionDevice::Cpu,
        Some(DeviceType::GPU) => FoundryExecutionDevice::Gpu,
        _ => FoundryExecutionDevice::Other,
    }
}

fn execution_provider_from_model(model: &Model) -> Option<String> {
    model
        .info()
        .runtime
        .as_ref()
        .map(|runtime| runtime.execution_provider.clone())
}

pub(super) async fn collect_foundry_transcription_text<S, E>(
    mut stream: S,
) -> std::result::Result<String, E>
where
    S: Stream<Item = std::result::Result<AudioTranscriptionResponse, E>> + Unpin,
{
    let mut text = String::new();
    while let Some(chunk) = stream.next().await {
        text.push_str(&chunk?.text);
    }
    Ok(text)
}

fn emit_progress(progress: &Progress, event: &WorkerProgress) {
    let _ = progress.send(event);
}

fn emit_throttled_prepare_progress(
    progress: &Progress,
    last_emit: &AtomicU64,
    payload: FoundryPrepareProgressPayload,
) {
    let is_boundary = payload
        .percent
        .is_none_or(|percent| percent <= 0.0 || percent >= 100.0);
    if !is_boundary {
        let now = now_millis();
        let previous = last_emit.load(Ordering::Relaxed);
        if now.saturating_sub(previous) < PROGRESS_EMIT_MIN_INTERVAL_MS {
            return;
        }
        last_emit.store(now, Ordering::Relaxed);
    }
    emit_progress(progress, &WorkerProgress::Prepare(payload));
}

struct WorkerLoadedModel {
    alias: String,
    model_id: String,
    model: Arc<Model>,
    device: FoundryExecutionDevice,
    execution_provider: Option<String>,
}

struct FoundryWorkerEngine {
    manager: Option<&'static FoundryLocalManager>,
    initialized_paths: Option<WorkerConfigPaths>,
    execution_providers_ready: bool,
    loaded: Option<WorkerLoadedModel>,
}

impl FoundryWorkerEngine {
    fn new() -> Self {
        Self {
            manager: None,
            initialized_paths: None,
            execution_providers_ready: false,
            loaded: None,
        }
    }

    async fn handle(&mut self, request: WorkerRequest, progress: Progress) -> WorkerReply {
        match request {
            WorkerRequest::DownloadModel {
                paths,
                alias,
                preferred_model_id,
                force_cpu,
            } => {
                self.handle_download_model(paths, alias, preferred_model_id, force_cpu, progress)
                    .await
            }
            WorkerRequest::LoadModel {
                paths,
                alias,
                preferred_model_id,
                force_cpu,
            } => {
                self.handle_load_model(paths, alias, preferred_model_id, force_cpu, progress)
                    .await
            }
            WorkerRequest::TranscribeChunk {
                expected_model_id,
                audio_path,
                language_hint,
            } => {
                self.handle_transcribe_chunk(expected_model_id, audio_path, language_hint)
                    .await
            }
            WorkerRequest::ModelPath { paths, alias } => {
                self.handle_model_path(paths, alias).await
            }
            WorkerRequest::DeleteModel { paths, alias } => {
                self.handle_delete_model(paths, alias).await
            }
        }
    }

    fn ensure_manager(&mut self, paths: &WorkerConfigPaths) -> Result<&'static FoundryLocalManager> {
        if let Some(manager) = self.manager {
            anyhow::ensure!(
                self.initialized_paths.as_ref() == Some(paths),
                "Foundry worker storage configuration changed"
            );
            return Ok(manager);
        }

        let mut config = FoundryLocalConfig::new("openless")
            .log_level(LogLevel::Warn)
            .additional_setting("Bootstrap", "false");
        if let Some(dir) = paths.app_data_dir.as_ref() {
            config = config.app_data_dir(dir.to_string_lossy().to_string());
        }
        if let Some(dir) = paths.model_cache_dir.as_ref() {
            config = config.model_cache_dir(dir.to_string_lossy().to_string());
        }
        if let Some(dir) = paths.logs_dir.as_ref() {
            config = config.logs_dir(dir.to_string_lossy().to_string());
        }
        if let Some(native_dir) = paths.library_path.as_ref() {
            config = config.library_path(native_dir.to_string_lossy().to_string());
        }

        let manager =
            FoundryLocalManager::create(config).context("initialize Foundry Local manager")?;
        self.manager = Some(manager);
        self.initialized_paths = Some(paths.clone());
        Ok(manager)
    }

    async fn ensure_execution_providers(
        &mut self,
        manager: &'static FoundryLocalManager,
        alias: &str,
        emit_prepare_progress: bool,
        progress: &Progress,
    ) -> Result<()> {
        if self.execution_providers_ready {
            if emit_prepare_progress {
                emit_progress(
                    progress,
                    &WorkerProgress::Prepare(FoundryPrepareProgressPayload::runtime(
                        alias,
                        "Foundry Local runtime components",
                        100.0,
                    )),
                );
            }
            return Ok(());
        }

        if emit_prepare_progress {
            emit_progress(
                progress,
                &WorkerProgress::Prepare(FoundryPrepareProgressPayload::runtime(
                    alias,
                    "Foundry Local runtime components",
                    0.0,
                )),
            );
        }

        let progress_clone = progress.clone();
        let alias_owned = alias.to_string();
        let last_emit = Arc::new(AtomicU64::new(0));
        manager
            .download_and_register_eps_with_progress(None, move |ep_name: &str, percent: f64| {
                if !emit_prepare_progress {
                    return;
                }
                let label = if ep_name.trim().is_empty() {
                    "Foundry Local runtime components".to_string()
                } else {
                    format!("Foundry Local runtime component: {ep_name}")
                };
                emit_throttled_prepare_progress(
                    &progress_clone,
                    &last_emit,
                    FoundryPrepareProgressPayload::runtime(alias_owned.clone(), label, percent),
                );
            })
            .await
            .context("download/register Foundry execution providers")?;

        self.execution_providers_ready = true;
        if emit_prepare_progress {
            emit_progress(
                progress,
                &WorkerProgress::Prepare(FoundryPrepareProgressPayload::runtime(
                    alias,
                    "Foundry Local runtime components",
                    100.0,
                )),
            );
        }
        Ok(())
    }

    async fn cpu_variant_model(
        manager: &'static FoundryLocalManager,
        alias: &str,
    ) -> std::result::Result<Arc<Model>, WorkerFailure> {
        let catalog = manager.catalog();
        let model = catalog.get_model(alias).await.map_err(|error| {
            WorkerFailure::simple(
                WorkerFailureKind::SdkError,
                format!("get Foundry model variants for {alias}: {error:#}"),
            )
        })?;
        let variants = model
            .variants()
            .into_iter()
            .map(|variant| {
                FoundryVariantDescriptor::new(
                    variant.id(),
                    variant.info().version,
                    device_from_model(&variant),
                )
            })
            .collect::<Vec<_>>();
        let cpu_variant_id = select_cpu_variant_id(&variants).ok_or_else(|| {
            WorkerFailure::simple(
                WorkerFailureKind::NoCpuVariant,
                format!("Foundry model {alias} has no CPU variant for GPU fallback"),
            )
        })?;
        catalog
            .get_model_variant(&cpu_variant_id)
            .await
            .map_err(|error| {
                WorkerFailure::simple(
                    WorkerFailureKind::SdkError,
                    format!("get Foundry CPU model variant {cpu_variant_id}: {error:#}"),
                )
            })
    }

    async fn handle_download_model(
        &mut self,
        paths: WorkerConfigPaths,
        alias: String,
        preferred_model_id: Option<String>,
        force_cpu: bool,
        progress: Progress,
    ) -> WorkerReply {
        let manager = match self.ensure_manager(&paths) {
            Ok(manager) => manager,
            Err(error) => {
                return WorkerReply::Error(WorkerFailure::simple(
                    WorkerFailureKind::SdkError,
                    format!("{error:#}"),
                ));
            }
        };
        if let Err(error) = self
            .ensure_execution_providers(manager, &alias, !force_cpu, &progress)
            .await
        {
            return WorkerReply::Error(WorkerFailure::simple(
                WorkerFailureKind::SdkError,
                format!("{error:#}"),
            ));
        }

        if force_cpu {
            let cpu_model = match Self::cpu_variant_model(manager, &alias).await {
                Ok(model) => model,
                Err(failure) => return WorkerReply::Error(failure),
            };
            let cpu_model_id = cpu_model.id().to_string();
            let cached = match cpu_model.is_cached().await {
                Ok(cached) => cached,
                Err(error) => {
                    return WorkerReply::Error(WorkerFailure {
                        kind: WorkerFailureKind::CpuDownloadFailed,
                        message: redact_sensitive_paths(&format!(
                            "check Foundry CPU model cache {cpu_model_id}: {error:#}"
                        )),
                        model_id: Some(cpu_model_id),
                        device: Some(FoundryExecutionDevice::Cpu),
                        execution_provider: execution_provider_from_model(&cpu_model),
                        cleared_primary_model_id: None,
                    });
                }
            };
            if !cached {
                emit_progress(&progress, &WorkerProgress::DownloadingCpu);
                log::info!(
                    "[foundry-worker] event=cpu_download_started alias={} cpu_model={}",
                    alias,
                    cpu_model_id
                );
                if let Err(error) = cpu_model.download_builder().run().await {
                    return WorkerReply::Error(WorkerFailure {
                        kind: WorkerFailureKind::CpuDownloadFailed,
                        message: redact_sensitive_paths(&format!(
                            "download Foundry CPU model {cpu_model_id}: {error:#}"
                        )),
                        model_id: Some(cpu_model_id),
                        device: Some(FoundryExecutionDevice::Cpu),
                        execution_provider: execution_provider_from_model(&cpu_model),
                        cleared_primary_model_id: None,
                    });
                }
                log::info!(
                    "[foundry-worker] event=cpu_download_completed alias={} cpu_model={}",
                    alias,
                    cpu_model_id
                );
            }
            let model_path = cpu_model.path().await.ok();
            return WorkerReply::Downloaded(DownloadedModelInfo {
                model_id: cpu_model_id,
                execution_provider: execution_provider_from_model(&cpu_model),
                model_path,
                cache_hit: cached,
            });
        }

        let model = match preferred_model_id.as_deref() {
            Some(model_id) => match manager.catalog().get_model_variant(model_id).await {
                Ok(model) => model,
                Err(_) => match manager.catalog().get_model(&alias).await {
                    Ok(model) => model,
                    Err(error) => {
                        return WorkerReply::Error(WorkerFailure::simple(
                            WorkerFailureKind::SdkError,
                            format!("get Foundry model {alias}: {error:#}"),
                        ));
                    }
                },
            },
            None => match manager.catalog().get_model(&alias).await {
                Ok(model) => model,
                Err(error) => {
                    return WorkerReply::Error(WorkerFailure::simple(
                        WorkerFailureKind::SdkError,
                        format!("get Foundry model {alias}: {error:#}"),
                    ));
                }
            },
        };

        let cached = match model.is_cached().await {
            Ok(cached) => cached,
            Err(error) => {
                return WorkerReply::Error(WorkerFailure::simple(
                    WorkerFailureKind::SdkError,
                    format!("check Foundry model cache {alias}: {error:#}"),
                ));
            }
        };

        let model_label = model_display_label(&alias);
        if !cached {
            emit_progress(
                &progress,
                &WorkerProgress::Prepare(FoundryPrepareProgressPayload::model(
                    &alias,
                    model_label.clone(),
                    0.0,
                )),
            );
            let progress_clone = progress.clone();
            let model_alias = alias.clone();
            let label_for_progress = model_label.clone();
            let last_emit = Arc::new(AtomicU64::new(0));
            if let Err(error) = model
                .download(Some(move |percent: f64| {
                    emit_throttled_prepare_progress(
                        &progress_clone,
                        &last_emit,
                        FoundryPrepareProgressPayload::model(
                            model_alias.clone(),
                            label_for_progress.clone(),
                            percent,
                        ),
                    );
                }))
                .await
            {
                return WorkerReply::Error(WorkerFailure::simple(
                    WorkerFailureKind::SdkError,
                    format!("download Foundry model {alias}: {error:#}"),
                ));
            }
            emit_progress(
                &progress,
                &WorkerProgress::Prepare(FoundryPrepareProgressPayload::model(
                    &alias,
                    model_label,
                    100.0,
                )),
            );
        } else {
            emit_progress(
                &progress,
                &WorkerProgress::Prepare(FoundryPrepareProgressPayload::model(
                    &alias,
                    format!("{model_label} already downloaded"),
                    100.0,
                )),
            );
        }

        let model_path = match model.path().await {
            Ok(path) => path,
            Err(error) => {
                return WorkerReply::Error(WorkerFailure::simple(
                    WorkerFailureKind::SdkError,
                    format!("get downloaded Foundry model path {alias}: {error:#}"),
                ));
            }
        };

        WorkerReply::Downloaded(DownloadedModelInfo {
            model_id: model.id().to_string(),
            execution_provider: execution_provider_from_model(&model),
            model_path: Some(model_path),
            cache_hit: cached,
        })
    }

    async fn handle_load_model(
        &mut self,
        paths: WorkerConfigPaths,
        alias: String,
        preferred_model_id: Option<String>,
        force_cpu: bool,
        progress: Progress,
    ) -> WorkerReply {
        let manager = match self.ensure_manager(&paths) {
            Ok(manager) => manager,
            Err(error) => {
                return WorkerReply::Error(WorkerFailure::simple(
                    WorkerFailureKind::SdkError,
                    format!("{error:#}"),
                ));
            }
        };
        if let Err(error) = self
            .ensure_execution_providers(manager, &alias, !force_cpu, &progress)
            .await
        {
            return WorkerReply::Error(WorkerFailure::simple(
                WorkerFailureKind::SdkError,
                format!("{error:#}"),
            ));
        }

        let mut cleared_primary_model_id: Option<String> = None;
        let mut using_recorded_primary = false;

        let mut model = if force_cpu {
            if let Some(model_id) = preferred_model_id.as_deref() {
                match manager.catalog().get_model_variant(model_id).await {
                    Ok(model) => model,
                    Err(error) => {
                        return WorkerReply::Error(WorkerFailure {
                            kind: WorkerFailureKind::CpuLoadFailed,
                            message: redact_sensitive_paths(&format!(
                                "get Foundry CPU model variant {model_id}: {error:#}"
                            )),
                            model_id: Some(model_id.to_string()),
                            device: Some(FoundryExecutionDevice::Cpu),
                            execution_provider: None,
                            cleared_primary_model_id: None,
                        });
                    }
                }
            } else {
                match Self::cpu_variant_model(manager, &alias).await {
                    Ok(model) => model,
                    Err(failure) => return WorkerReply::Error(failure),
                }
            }
        } else if let Some(model_id) = preferred_model_id.as_deref() {
            match manager.catalog().get_model_variant(model_id).await {
                Ok(model) => {
                    using_recorded_primary = true;
                    model
                }
                Err(error) => {
                    log::warn!(
                        "[foundry-worker] recorded primary variant unavailable alias={} model={}: {error:#}",
                        alias,
                        model_id
                    );
                    cleared_primary_model_id = Some(model_id.to_string());
                    match manager.catalog().get_model(&alias).await {
                        Ok(model) => model,
                        Err(catalog_error) => {
                            return WorkerReply::Error(WorkerFailure {
                                kind: WorkerFailureKind::SdkError,
                                message: redact_sensitive_paths(&format!(
                                    "get Foundry model {alias}: {catalog_error:#}"
                                )),
                                model_id: None,
                                device: None,
                                execution_provider: None,
                                cleared_primary_model_id,
                            });
                        }
                    }
                }
            }
        } else {
            match manager.catalog().get_model(&alias).await {
                Ok(model) => model,
                Err(error) => {
                    return WorkerReply::Error(WorkerFailure::simple(
                        WorkerFailureKind::SdkError,
                        format!("get Foundry model {alias}: {error:#}"),
                    ));
                }
            }
        };

        let cached = match model.is_cached().await {
            Ok(cached) => cached,
            Err(error) => {
                return WorkerReply::Error(WorkerFailure {
                    kind: WorkerFailureKind::SdkError,
                    message: redact_sensitive_paths(&format!(
                        "check Foundry model cache {alias}: {error:#}"
                    )),
                    model_id: Some(model.id().to_string()),
                    device: Some(device_from_model(&model)),
                    execution_provider: execution_provider_from_model(&model),
                    cleared_primary_model_id,
                });
            }
        };
        if !cached {
            return WorkerReply::Error(WorkerFailure {
                kind: WorkerFailureKind::NotDownloaded,
                message: "Foundry model variant is not downloaded; download it explicitly first"
                    .to_string(),
                model_id: Some(model.id().to_string()),
                device: Some(device_from_model(&model)),
                execution_provider: execution_provider_from_model(&model),
                cleared_primary_model_id,
            });
        }

        let model_label = model_display_label(&alias);
        if !force_cpu {
            emit_progress(
                &progress,
                &WorkerProgress::Prepare(FoundryPrepareProgressPayload::model(
                    &alias,
                    format!("{model_label} already downloaded"),
                    100.0,
                )),
            );
        }

        let target_model_id = model.id().to_string();
        if let Some(loaded) = self.loaded.as_ref() {
            if loaded.alias == alias && loaded.model_id == target_model_id {
                if !force_cpu {
                    emit_progress(
                        &progress,
                        &WorkerProgress::Prepare(FoundryPrepareProgressPayload::load(
                            &alias,
                            model_label.clone(),
                            100.0,
                        )),
                    );
                    emit_progress(
                        &progress,
                        &WorkerProgress::Prepare(FoundryPrepareProgressPayload::finished(
                            &alias,
                            format!("{model_label} ready"),
                        )),
                    );
                }
                return WorkerReply::Prepared(PreparedModelInfo {
                    alias: loaded.alias.clone(),
                    model_id: loaded.model_id.clone(),
                    device: loaded.device,
                    execution_provider: loaded.execution_provider.clone(),
                    cleared_primary_model_id,
                });
            }
        }

        if let Some(prev) = self.loaded.take() {
            if let Err(error) = prev.model.unload().await {
                log::warn!(
                    "[foundry-worker] unload previous Foundry model {} failed: {error:#}",
                    prev.model_id
                );
            }
        }

        let mut device = device_from_model(&model);
        let mut execution_provider = execution_provider_from_model(&model);
        if !force_cpu {
            emit_progress(
                &progress,
                &WorkerProgress::SelectedPrimary {
                    alias: alias.clone(),
                    model_id: model.id().to_string(),
                    device,
                    execution_provider: execution_provider.clone(),
                },
            );
            emit_progress(
                &progress,
                &WorkerProgress::Prepare(FoundryPrepareProgressPayload::load(
                    &alias,
                    model_label.clone(),
                    0.0,
                )),
            );
        } else {
            log::info!(
                "[foundry-worker] event=cpu_load_started alias={} cpu_model={}",
                alias,
                model.id()
            );
        }

        if let Err(load_error) = model.load().await {
            let mut active_error = format!("load Foundry model {alias}: {load_error:#}");
            let mut recovered = false;

            if !force_cpu && using_recorded_primary {
                let failed_primary_id = model.id().to_string();
                cleared_primary_model_id = Some(failed_primary_id.clone());
                if let Ok(alias_model) = manager.catalog().get_model(&alias).await {
                    if alias_model.id() != failed_primary_id
                        && alias_model.is_cached().await.unwrap_or(false)
                    {
                        log::warn!(
                            "[foundry-worker] recorded primary {} failed to load; reselected {} for alias {}",
                            failed_primary_id,
                            alias_model.id(),
                            alias
                        );
                        device = device_from_model(&alias_model);
                        execution_provider = execution_provider_from_model(&alias_model);
                        emit_progress(
                            &progress,
                            &WorkerProgress::SelectedPrimary {
                                alias: alias.clone(),
                                model_id: alias_model.id().to_string(),
                                device,
                                execution_provider: execution_provider.clone(),
                            },
                        );
                        match alias_model.load().await {
                            Ok(()) => {
                                model = alias_model;
                                recovered = true;
                            }
                            Err(reselect_error) => {
                                active_error = format!(
                                    "load reselected Foundry model {alias}: {reselect_error:#}"
                                );
                            }
                        }
                    }
                }
            }

            if !recovered {
                return WorkerReply::Error(WorkerFailure {
                    kind: if force_cpu {
                        WorkerFailureKind::CpuLoadFailed
                    } else {
                        WorkerFailureKind::PrimaryLoadFailed
                    },
                    message: redact_sensitive_paths(&active_error),
                    model_id: Some(model.id().to_string()),
                    device: Some(device),
                    execution_provider,
                    cleared_primary_model_id,
                });
            }
        }

        let loaded_model_id = model.id().to_string();
        device = device_from_model(&model);
        execution_provider = execution_provider_from_model(&model);

        self.loaded = Some(WorkerLoadedModel {
            alias: alias.clone(),
            model_id: loaded_model_id.clone(),
            model,
            device,
            execution_provider: execution_provider.clone(),
        });

        if !force_cpu {
            emit_progress(
                &progress,
                &WorkerProgress::Prepare(FoundryPrepareProgressPayload::load(
                    &alias,
                    model_label.clone(),
                    100.0,
                )),
            );
            emit_progress(
                &progress,
                &WorkerProgress::Prepare(FoundryPrepareProgressPayload::finished(
                    &alias,
                    format!("{model_label} ready"),
                )),
            );
        }

        WorkerReply::Prepared(PreparedModelInfo {
            alias,
            model_id: loaded_model_id,
            device,
            execution_provider,
            cleared_primary_model_id,
        })
    }

    async fn handle_transcribe_chunk(
        &mut self,
        expected_model_id: String,
        audio_path: String,
        language_hint: Option<String>,
    ) -> WorkerReply {
        let Some(loaded) = self.loaded.as_ref() else {
            return WorkerReply::Error(WorkerFailure {
                kind: WorkerFailureKind::ModelNotLoaded,
                message: format!("Foundry model {expected_model_id} is not loaded"),
                model_id: Some(expected_model_id),
                device: None,
                execution_provider: None,
                cleared_primary_model_id: None,
            });
        };
        if loaded.model_id != expected_model_id {
            return WorkerReply::Error(WorkerFailure {
                kind: WorkerFailureKind::ModelNotLoaded,
                message: format!(
                    "Foundry worker model mismatch: expected {expected_model_id}, loaded {}",
                    loaded.model_id
                ),
                model_id: Some(loaded.model_id.clone()),
                device: Some(loaded.device),
                execution_provider: loaded.execution_provider.clone(),
                cleared_primary_model_id: None,
            });
        }

        let mut client = loaded.model.create_audio_client();
        if let Some(hint) = normalized_language_hint(language_hint.as_deref()) {
            client = client.language(hint);
        }

        let stream = match client.transcribe_streaming(Path::new(&audio_path)).await {
            Ok(stream) => stream,
            Err(error) => {
                return WorkerReply::Error(WorkerFailure {
                    kind: WorkerFailureKind::SdkError,
                    message: redact_sensitive_paths(&format!(
                        "transcribe audio with Foundry model {}: {error:#}",
                        loaded.model_id
                    )),
                    model_id: Some(loaded.model_id.clone()),
                    device: Some(loaded.device),
                    execution_provider: loaded.execution_provider.clone(),
                    cleared_primary_model_id: None,
                });
            }
        };

        match collect_foundry_transcription_text(stream).await {
            Ok(text) => WorkerReply::Transcribed { text },
            Err(error) => WorkerReply::Error(WorkerFailure {
                kind: WorkerFailureKind::SdkError,
                message: redact_sensitive_paths(&format!(
                    "transcribe audio with Foundry model {}: {error:#}",
                    loaded.model_id
                )),
                model_id: Some(loaded.model_id.clone()),
                device: Some(loaded.device),
                execution_provider: loaded.execution_provider.clone(),
                cleared_primary_model_id: None,
            }),
        }
    }

    async fn handle_model_path(&mut self, paths: WorkerConfigPaths, alias: String) -> WorkerReply {
        let manager = match self.ensure_manager(&paths) {
            Ok(manager) => manager,
            Err(error) => {
                return WorkerReply::Error(WorkerFailure::simple(
                    WorkerFailureKind::SdkError,
                    format!("{error:#}"),
                ));
            }
        };
        let model = match manager.catalog().get_model(&alias).await {
            Ok(model) => model,
            Err(error) => {
                return WorkerReply::Error(WorkerFailure::simple(
                    WorkerFailureKind::SdkError,
                    format!("get Foundry model {alias}: {error:#}"),
                ));
            }
        };
        match model.path().await {
            Ok(path) => WorkerReply::ModelPath { path },
            Err(error) => WorkerReply::Error(WorkerFailure::simple(
                WorkerFailureKind::SdkError,
                format!("get Foundry model path {alias}: {error:#}"),
            )),
        }
    }

    async fn handle_delete_model(&mut self, paths: WorkerConfigPaths, alias: String) -> WorkerReply {
        let manager = match self.ensure_manager(&paths) {
            Ok(manager) => manager,
            Err(error) => {
                return WorkerReply::Error(WorkerFailure::simple(
                    WorkerFailureKind::SdkError,
                    format!("{error:#}"),
                ));
            }
        };
        let model = match manager.catalog().get_model(&alias).await {
            Ok(model) => model,
            Err(error) => {
                return WorkerReply::Error(WorkerFailure::simple(
                    WorkerFailureKind::SdkError,
                    format!("get Foundry model {alias}: {error:#}"),
                ));
            }
        };
        if let Some(loaded) = self.loaded.take_if(|loaded| loaded.alias == alias) {
            if let Err(error) = loaded.model.unload().await {
                return WorkerReply::Error(WorkerFailure::simple(
                    WorkerFailureKind::SdkError,
                    format!("unload Foundry model {}: {error:#}", loaded.model_id),
                ));
            }
        }
        match model.remove_from_cache().await {
            Ok(_) => WorkerReply::Deleted,
            Err(error) => WorkerReply::Error(WorkerFailure::simple(
                WorkerFailureKind::SdkError,
                format!("remove Foundry model cache {alias}: {error:#}"),
            )),
        }
    }
}

pub(super) fn run_worker() -> i32 {
    let _ = env_logger::Builder::from_default_env()
        .target(env_logger::Target::Stderr)
        .try_init();

    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            log::error!("[foundry-worker] failed to build worker tokio runtime: {error:#}");
            return 1;
        }
    };

    let engine = tokio::sync::Mutex::new(FoundryWorkerEngine::new());
    openless_asr_supervisor::serve(
        move |request: WorkerRequest, _pcm: Vec<u8>, progress: Progress| -> Result<WorkerReply> {
            Ok(runtime.block_on(async {
                let mut guard = engine.lock().await;
                guard.handle(request, progress).await
            }))
        },
    )
}
