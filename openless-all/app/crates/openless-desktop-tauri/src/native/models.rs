use super::{argument, reply};
use crate::commands::{self, CoreState};
use openless_core::{
    BackendEventKind, LocalAsrActivationRequest, LocalAsrRuntime, LocalAsrRuntimeKind,
    LocalAsrTarget,
};
use serde_json::{json, Value};
use tauri::{AppHandle, Manager};

pub(super) async fn dispatch(
    app: &AppHandle,
    command: &str,
    args: &Value,
) -> Result<Value, String> {
    let core: CoreState<'_> = app.state();
    match command {
        "desktop_about" => Ok(
            json!({"version":crate::hooks::hooks().app_version(), "os":std::env::consts::OS, "arch":std::env::consts::ARCH}),
        ),
        "desktop_model_catalog" if args["progressOnly"] == true => {
            let alias: String = argument(args, "modelAlias")?;
            let after: u64 = argument(args, "after")?;
            let runtime: LocalAsrRuntimeKind = argument(args, "runtime")?;
            let replay = core.replay_events_after(after);
            let progress = replay
                .events
                .into_iter()
                .rev()
                .find_map(|event| match event.kind {
                    BackendEventKind::LocalAsrPrepareProgress(item)
                        if item.runtime == runtime && item.model_alias == alias =>
                    {
                        Some(json!({"percent": item.percent, "phase": item.phase}))
                    }
                    BackendEventKind::LocalAsrDownloadProgress(item)
                        if item.runtime == runtime && item.model_id == alias =>
                    {
                        Some(json!({
                            "bytes": item.bytes_downloaded,
                            "total": item.bytes_total,
                            "phase": item.phase
                        }))
                    }
                    _ => None,
                });
            Ok(
                json!({"sequence":replay.latest_sequence,"progress":progress,"alias":alias,"runtime":runtime}),
            )
        }
        "desktop_model_catalog" => {
            let (models, status) = match args["runtime"].as_str() {
                Some("sherpa_onnx") => (
                    reply(commands::sherpa_onnx_asr_catalog(app.state()).await)?,
                    reply(commands::sherpa_onnx_asr_status(app.state()).await)?,
                ),
                Some("foundry") if cfg!(windows) => (
                    reply(commands::foundry_local_asr_catalog(app.state()).await)?,
                    reply(commands::foundry_local_asr_status(app.state()).await)?,
                ),
                _ => return Err("Unsupported local ASR runtime".into()),
            };
            let sequence = core.replay_events_after(u64::MAX).latest_sequence;
            let settings = commands::local_asr_get_settings(core).await?;
            Ok(
                json!({"models":models,"status":status,"mirror":settings.mirror,"root":settings.models_root_dir,"sequence":sequence}),
            )
        }
        "desktop_model_action" | "desktop_model_download" | "desktop_model_cancel" => {
            let runtime: LocalAsrRuntime = argument(args, "runtime")?;
            let sherpa = runtime == LocalAsrRuntime::SherpaOnnx;
            if !sherpa && !(cfg!(windows) && runtime == LocalAsrRuntime::Foundry) {
                return Err("Unsupported local ASR runtime".into());
            }
            let action = match command {
                "desktop_model_download" => "download",
                "desktop_model_cancel" => "cancel",
                _ => args["action"].as_str().unwrap_or_default(),
            };
            let id = || argument::<String>(args, "modelAlias");
            match action {
                "download" if sherpa => {
                    commands::sherpa_onnx_asr_download_model(core, id()?, argument(args, "mirror")?)
                        .await?
                }
                "download" => commands::foundry_local_asr_download(core, id()?).await?,
                "cancel" if sherpa => {
                    commands::sherpa_onnx_asr_cancel_download(core, id()?).await?
                }
                "cancel" => commands::foundry_local_asr_cancel_prepare(core).await?,
                "activate" => {
                    let target =
                        LocalAsrTarget::parse(runtime, id()?).map_err(|e| e.to_string())?;
                    let provider_id = if sherpa {
                        "sherpa-onnx-local"
                    } else {
                        "foundry-local-whisper"
                    };
                    commands::local_asr_activate(
                        core,
                        LocalAsrActivationRequest {
                            target,
                            provider_id: provider_id.into(),
                        },
                    )
                    .await?;
                }
                "select" if sherpa => commands::sherpa_onnx_asr_set_model(core, id()?).await?,
                "select" => commands::foundry_local_asr_set_model(core, id()?).await?,
                "delete" if sherpa => commands::sherpa_onnx_asr_delete_model(core, id()?).await?,
                "delete" => commands::foundry_local_asr_delete_model(core, id()?).await?,
                "reveal" if sherpa => {
                    commands::sherpa_onnx_asr_reveal_model_dir(core, id()?).await?
                }
                "reveal" => commands::foundry_local_asr_reveal_model_dir(core, id()?).await?,
                "load" if sherpa => {
                    commands::sherpa_onnx_asr_prepare(core, id()?).await?;
                }
                "load" => {
                    commands::foundry_local_asr_prepare(core, id()?).await?;
                }
                "release" if sherpa => commands::sherpa_onnx_asr_release(core).await?,
                "release" => commands::foundry_local_asr_release(core).await?,
                "mirror" => commands::local_asr_set_mirror(core, argument(args, "mirror")?).await?,
                "language" if sherpa => {
                    commands::sherpa_onnx_asr_set_language_hint(
                        core,
                        argument(args, "languageHint")?,
                    )
                    .await?
                }
                "language" => {
                    commands::foundry_local_asr_set_language_hint(
                        core,
                        argument(args, "languageHint")?,
                    )
                    .await?
                }
                "source" if !sherpa => {
                    commands::foundry_local_asr_set_runtime_source(core, argument(args, "source")?)
                        .await?
                }
                "keep" if !sherpa => {
                    commands::foundry_local_asr_set_keep_loaded_secs(
                        core,
                        argument(args, "seconds")?,
                    )
                    .await?
                }
                "root" => commands::local_asr_reveal_models_root(core).await?,
                _ => return Err("Unknown local ASR action".into()),
            }
            Ok(Value::Null)
        }
        _ => Err("Unknown desktop model request".into()),
    }
}
