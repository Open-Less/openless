//! Process-owned download operation; Core owns catalog, requests, integrity and file commits.
use super::{required, Host};
use openless_core::{BackendEventKind, EventRecvError, LocalAsrMirror, LocalAsrRuntime, LocalAsrTarget};
use openless_core::model_store::{ModelCatalog, ModelFileSelector};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

pub(crate) const COMMANDS: &[&str] = &[
    "get_native_local_models",
    "start_native_model_download",
    "cancel_native_model_download",
    "cleanup_native_model",
    "delete_native_model",
    "activate_native_model",
    "disable_native_model",
];

#[derive(Clone)]
struct Download {
    id: String,
    phase: &'static str,
    bytes: u64,
    total: u64,
}
impl Download {
    fn active(&self) -> bool {
        matches!(self.phase, "downloading" | "cancelling")
    }
    fn value(&self) -> Value {
        json!({"modelId":self.id,"phase":self.phase,"bytesDownloaded":self.bytes,"bytesTotal":self.total})
    }
}
#[derive(Default, Clone)]
pub(crate) struct ModelOperations {
    download: Arc<Mutex<Option<Download>>>,
    // Short explicit lifecycle operations serialize against each other. Download IO runs in Core's task.
    operations: Arc<tokio::sync::Mutex<()>>,
}
const SHERPA: LocalAsrRuntime = LocalAsrRuntime::SherpaOnnx;
fn is_sherpa(provider: &str) -> bool {
    matches!(provider, "sherpa-onnx-local" | "sherpa-onnx")
}

fn supported_mirrors(catalog: &ModelCatalog, target: &LocalAsrTarget) -> Vec<LocalAsrMirror> {
    let Some(entry) = catalog.find(target.runtime, target.model_id()) else { return vec![]; };
    match &entry.selector {
        ModelFileSelector::Archive { url, .. } if url.starts_with("https://github.com/") => vec![LocalAsrMirror::GithubRelease],
        ModelFileSelector::Exact(_) | ModelFileSelector::QwenRepository => {
            let mut mirrors = vec![LocalAsrMirror::Huggingface, LocalAsrMirror::HfMirror];
            if entry.modelscope_repository.is_some() { mirrors.push(LocalAsrMirror::Modelscope); }
            mirrors
        },
        // Fixed artifacts have no interchangeable repository mirror.
        _ => vec![],
    }
}
fn download_mirror(catalog: &ModelCatalog, target: &LocalAsrTarget, requested: Option<LocalAsrMirror>, saved: &str) -> Result<Option<LocalAsrMirror>, String> {
    let allowed = supported_mirrors(catalog, target);
    if let Some(mirror) = requested {
        if !allowed.contains(&mirror) { return Err("Download source is unsupported for this model".into()); }
        return Ok(Some(mirror));
    }
    let saved = LocalAsrMirror::from_legacy(saved);
    Ok(if allowed.contains(&saved) { Some(saved) } else { allowed.first().copied() })
}

pub(crate) fn dispatch(host: &Host, command: &str, args: &Value) -> Result<Value, String> {
    let b = &host.backend;
    let service = &b.services().local_asr;
    if !service.engine_available(SHERPA) {
        return Err("Sherpa runtime is unavailable on this build".into());
    }
    let state = &host.model_operations;
    if command == "get_native_local_models" {
        return host.runtime.block_on(async {
            let models = service.list_models(SHERPA).await.map_err(|e| e.to_string())?.into_iter().map(|model| {
                let mirrors = supported_mirrors(host.models.catalog(), &model.target);
                let mut value = json!(model);
                value["supportedMirrors"] = json!(mirrors);
                value
            }).collect::<Vec<_>>();
            let prefs = b.get_preferences();
            let selected = b.active_provider(openless_core::ProviderSlot::Asr).await.map_err(|e| e.to_string())?;
            let local = b.list_channels(openless_core::ChannelKind::Asr).await.map_err(|e| e.to_string())?.into_iter()
                .find(|channel| channel.id == selected && channel.enabled && is_sherpa(&channel.provider_type));
            let snapshot = state.download.lock().map_err(|_| "Download status unavailable")?.as_ref().map(Download::value);
            Ok(json!({"models":models,"activeModel":local.as_ref().map(|_|&prefs.sherpa_onnx_model),
                "fallbackEnabled":prefs.local_asr_fallback_enabled,"fallbackModel":prefs.sherpa_onnx_model,
                "download":snapshot}))
        });
    }
    let target =
        LocalAsrTarget::parse(SHERPA, required(args, "modelId")?).map_err(|e| e.to_string())?;
    let id = target.model_id().to_owned();
    let _operation = host.runtime.block_on(state.operations.lock());
    if command == "cancel_native_model_download" {
        let mut current = state
            .download
            .lock()
            .map_err(|_| "Download status unavailable")?;
        let running = current
            .as_mut()
            .filter(|item| item.id == id && item.active())
            .ok_or("No matching active download")?;
        // Accept a cancellation even in the small window before Core registers the task.
        // The owner continues retrying the Core cancellation until the operation terminates.
        host.models
            .cancel_download(&target)
            .map_err(|e| e.to_string())?;
        running.phase = "cancelling";
        return Ok(Value::Null);
    }
    if state
        .download
        .lock()
        .map_err(|_| "Download status unavailable")?
        .as_ref()
        .is_some_and(Download::active)
    {
        return Err("Wait for the active Sherpa download to finish or cancel it first".into());
    }
    match command {
        "start_native_model_download" => {
            if !host
                .runtime
                .block_on(service.list_models(SHERPA))
                .map_err(|e| e.to_string())?
                .into_iter()
                .any(|model| model.target == target && !model.installed)
            {
                return Err("Model is not downloadable or is already installed".into());
            }
            let mirror = if args["mirror"].is_null() {
                None
            } else {
                Some(serde_json::from_value(args["mirror"].clone()).map_err(|_| "Invalid mirror")?)
            };
            let mirror = download_mirror(host.models.catalog(), &target, mirror, &b.get_preferences().local_asr_mirror)?;
            let mut events = b.subscribe();
            let operation = service.start_download(target.clone(), mirror);
            let models = host.models.clone();
            *state
                .download
                .lock()
                .map_err(|_| "Download status unavailable")? = Some(Download {
                id: id.clone(),
                phase: "downloading",
                bytes: 0,
                total: 0,
            });
            let status = state.download.clone();
            host.runtime.spawn(async move {
                tokio::pin!(operation);
                let mut cancellation_check = tokio::time::interval(std::time::Duration::from_millis(150));
                cancellation_check.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
                let result = loop {
                    tokio::select! {
                        result = &mut operation => break result,
                        _ = cancellation_check.tick() => {
                            let requested = status.lock().is_ok_and(|entry| entry.as_ref().is_some_and(|entry| entry.phase == "cancelling"));
                            if requested { let _ = models.cancel_download(&target); }
                        },
                        event = events.recv() => match event {
                            Ok(event) => if let BackendEventKind::LocalAsrDownloadProgress(progress) = &event.kind {
                                if progress.model_id == id {
                                    if let Ok(mut entry) = status.lock() {
                                        if let Some(entry) = entry.as_mut() { entry.bytes = progress.bytes_downloaded; entry.total = progress.bytes_total; }
                                    }
                                }
                            },
                            Err(EventRecvError::Closed) => break operation.await,
                            Err(_) => (),
                        }
                    }
                };
                if let Ok(mut entry) = status.lock() {
                    if let Some(entry) = entry.as_mut() {
                        entry.phase = match result {
                            Ok(()) => "finished",
                            Err(error) if error.code == openless_core::BackendErrorCode::Cancelled => "cancelled",
                            Err(_) => "failed",
                        };
                    }
                }
            });
            Ok(Value::Null)
        }
        "cleanup_native_model" => host
            .runtime
            .block_on(service.cleanup_incomplete(target))
            .map(|()| Value::Null)
            .map_err(|e| e.to_string()),
        "delete_native_model" => host.runtime.block_on(async {
            let prefs = b.get_preferences();
            let active = b
                .active_provider(openless_core::ProviderSlot::Asr)
                .await
                .map_err(|e| e.to_string())?;
            let local = b
                .list_channels(openless_core::ChannelKind::Asr)
                .await
                .map_err(|e| e.to_string())?
                .iter()
                .any(|item| item.enabled && item.id == active && is_sherpa(&item.provider_type));
            if prefs.sherpa_onnx_model == id && (prefs.local_asr_fallback_enabled || local) {
                return Err("Disable this model and cloud fallback before deleting it".into());
            }
            if id == openless_core::SHERPA_ZIPFORMER_ZH_14M_ID {
                // Persist the explicit opt-out before deletion, even if the
                // process exits between recording the choice and deleting files.
                super::bundled_asr::record_opt_out(&host.data)
                    .map_err(|e| format!("Could not persist bundled model opt-out: {e}"))?;
            }
            service
                .delete_model(target)
                .await
                .map(|()| Value::Null)
                .map_err(|e| e.to_string())
        }),
        "activate_native_model" => host.runtime.block_on(async {
            let request = openless_core::domains::LocalAsrActivationRequest {
                target,
                provider_id: SHERPA.provider_id().into(),
            };
            b.activate_local_asr(request)
                .await
                .map(|reply| json!(reply))
                .map_err(|e| e.to_string())
        }),
        "disable_native_model" => host.runtime.block_on(async {
            if b.get_preferences().sherpa_onnx_model != id {
                return Err("The selected model changed; refresh status".into());
            }
            let active = b
                .active_provider(openless_core::ProviderSlot::Asr)
                .await
                .map_err(|e| e.to_string())?;
            let channel = b
                .list_channels(openless_core::ChannelKind::Asr)
                .await
                .map_err(|e| e.to_string())?
                .into_iter()
                .find(|item| item.enabled && item.id == active && is_sherpa(&item.provider_type))
                .ok_or("Sherpa is not the active channel")?;
            b.set_channel_enabled(openless_core::ChannelKind::Asr, channel.id, false)
                .await
                .map(|()| Value::Null)
                .map_err(|e| e.to_string())
        }),
        _ => Err("Unknown local model operation".into()),
    }
}

#[cfg(test)]
mod tests;
