//! Local-model commands shared by HTTP invoke and `ctl invoke` (including headless).
use crate::Host;
use openless_core::{LocalAsrMirror, LocalAsrRuntime as Runtime, LocalAsrTarget};
use serde_json::{json, Value};

type Result<T> = std::result::Result<T, String>;
fn arg(args: &Value, key: &str) -> Result<String> {
    args.get(key)
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| format!("Missing string argument: {key}"))
}
fn model(model: openless_core::LocalAsrModel, sherpa: bool) -> Value {
    if sherpa {
        let family = match model.family.as_str() {
            "sense_voice" => "senseVoice",
            "qwen3_asr" => "qwen3Asr",
            other => other,
        };
        json!({"alias":model.target.model_id(), "displayName":model.display_name, "family":family,
            "mode":model.mode, "languages":model.languages, "cached":model.installed,
            "downloadedBytes":model.downloaded_bytes, "fileSizeMb":model.size_bytes.map(|n| n / (1024*1024))})
    } else {
        json!({"id":model.target.model_id(), "runtime":model.target.runtime, "hfRepo":model.repository.unwrap_or_default(),
            "displayName":model.display_name, "family":model.family, "mode":model.mode, "languages":model.languages,
            "downloadedBytes":model.downloaded_bytes, "sizeBytes":model.size_bytes, "isDownloaded":model.installed})
    }
}
fn storage_settings(settings: openless_core::LocalAsrStorageSettings) -> Value {
    json!({"modelsBaseDir":settings.models_base_dir,"modelsRootDir":settings.models_root_dir,
        "isDefault":settings.is_default,"restartRequired":settings.restart_required})
}
fn test_result(result: openless_core::LocalAsrTestResult) -> Value {
    json!({"backend":result.backend,"modelId":result.target.model_id(),"expectedText":result.expected_text,
        "transcribedText":result.transcribed_text,"audioMs":result.audio_ms,"loadMs":result.load_ms,"transcribeMs":result.transcribe_ms})
}
pub const COMMANDS: &[&str] = &[
    "sherpa_engine_status",
    "sherpa_engine_prepare",
    "sherpa_engine_cancel",
    "sherpa_engine_delete",
    "local_asr_activate",
    "local_asr_get_settings",
    "local_asr_storage_settings",
    "local_asr_set_models_base_dir",
    "local_asr_set_active_model",
    "local_asr_set_mirror",
    "local_asr_list_models",
    "local_asr_fetch_remote_info",
    "local_asr_fetch_hf_card",
    "local_asr_download_model",
    "local_asr_cancel_download",
    "local_asr_delete_model",
    "local_asr_cleanup_incomplete",
    "local_asr_model_dir",
    "local_asr_reveal_model_dir",
    "local_asr_reveal_models_root",
    "local_asr_test_model",
    "local_asr_test_channel",
    "local_asr_engine_status",
    "local_asr_release_engine",
    "local_asr_preload",
    "local_asr_set_keep_loaded_secs",
    "sherpa_onnx_asr_status",
    "sherpa_onnx_asr_catalog",
    "sherpa_onnx_asr_fetch_remote_info",
    "sherpa_onnx_asr_download_model",
    "sherpa_onnx_asr_cancel_download",
    "sherpa_onnx_asr_set_model",
    "sherpa_onnx_asr_set_language_hint",
    "sherpa_onnx_asr_prepare",
    "sherpa_onnx_asr_test_model",
    "sherpa_onnx_asr_cancel_prepare",
    "sherpa_onnx_asr_release",
    "sherpa_onnx_asr_model_dir",
    "sherpa_onnx_asr_delete_model",
    "sherpa_onnx_asr_reveal_model_dir",
    "foundry_local_asr_status",
    "foundry_local_asr_catalog",
    "foundry_local_asr_set_model",
    "foundry_local_asr_set_language_hint",
    "foundry_local_asr_set_runtime_source",
    "foundry_local_asr_set_keep_loaded_secs",
    "foundry_local_asr_download",
    "foundry_local_asr_prepare",
    "foundry_local_asr_cancel_prepare",
    "foundry_local_asr_release",
    "foundry_local_asr_model_dir",
    "foundry_local_asr_delete_model",
    "foundry_local_asr_reveal_model_dir",
];
pub fn dispatch(host: &Host, command: &str, args: &Value) -> Option<Result<Value>> {
    if !COMMANDS.contains(&command) {
        return None;
    }
    Some((|| {
        let backend = host.backend.as_deref().ok_or("Backend is not ready")?;
        let executor = host
            .runtime
            .as_ref()
            .ok_or("Backend runtime is not ready")?;
        executor.block_on(async {
            if let Some(operation) = command.strip_prefix("sherpa_engine_") {
                return openless_linux_host::local_asr::engine_command(operation, crate::data_dir()).await.map_err(|e|e.to_string());
            }
            let api = &backend.services().local_asr;
            let sherpa = command.starts_with("sherpa_");
            let foundry = command.starts_with("foundry_");
            let runtime = if sherpa { Runtime::SherpaOnnx } else if foundry { Runtime::Foundry } else { Runtime::Generic };
            let operation = command.strip_prefix("sherpa_onnx_asr_").or_else(|| command.strip_prefix("foundry_local_asr_"))
                .or_else(|| command.strip_prefix("local_asr_")).unwrap();
            let target = || LocalAsrTarget::parse(runtime, arg(args, if sherpa || foundry { "modelAlias" } else { "modelId" })?)
                .map_err(|e| e.to_string());
            let mirror = args.get("mirror").and_then(Value::as_str).map(LocalAsrMirror::from_legacy);
            macro_rules! call { ($e:expr) => { $e.await.map_err(|e| e.to_string())? }; }
            match operation {
                "activate" => {
                    let request = serde_json::from_value(args.get("request").cloned().ok_or("Missing request")?).map_err(|e| e.to_string())?;
                    Ok(json!(call!(backend.activate_local_asr(request))))
                }
                "get_settings" => {
                    let s = call!(api.settings(runtime));
                    Ok(json!({"providerId":s.provider_id,"activeModel":s.active_model,"mirror":s.mirror.as_str(),
                        "modelsBaseDir":s.models_base_dir,"modelsRootDir":s.models_root_dir,"engineAvailable":s.engine_available}))
                }
                "storage_settings" => Ok(storage_settings(call!(api.storage_settings()))),
                "set_models_base_dir" => {
                    let path = args.get("modelsBaseDir").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(Into::into);
                    Ok(storage_settings(call!(api.set_models_base_dir(path))))
                }
                "set_active_model" | "set_model" => { call!(api.set_active_model(target()?)); Ok(Value::Null) }
                "set_mirror" => { call!(api.set_mirror(LocalAsrMirror::from_legacy(&arg(args,"mirror")?))); Ok(Value::Null) }
                "set_language_hint" => { call!(api.set_language_hint(runtime,arg(args,"languageHint")?)); Ok(Value::Null) }
                "set_runtime_source" => {
                    let source = openless_core::FoundryRuntimeSource::from_legacy(&arg(args,"source")?);
                    call!(api.set_foundry_runtime_source(source)); Ok(Value::Null)
                }
                "list_models" | "catalog" => {
                    let models = call!(api.list_models(runtime));
                    Ok(Value::Array(models.into_iter().map(|m| if foundry {
                        json!({"alias":m.target.model_id(),"displayName":m.display_name,"cached":m.installed,"fileSizeMb":m.size_bytes.map(|n|n/(1024*1024))})
                    } else { model(m,sherpa) }).collect()))
                }
                "fetch_remote_info" => {
                    let info = call!(api.remote_info(target()?,mirror));
                    if sherpa { Ok(json!({"modelAlias":info.target.model_id(),"mirror":info.mirror.as_str(),"totalBytes":info.total_bytes,
                        "files":info.files.into_iter().map(|f|json!({"path":f.path,"localPath":f.local_path.unwrap_or(f.path.clone()),"size":f.size_bytes,"sha256":f.sha256})).collect::<Vec<_>>()})) }
                    else { Ok(json!({"modelId":info.target.model_id(),"mirror":info.mirror.as_str(),"totalBytes":info.total_bytes,
                        "files":info.files.into_iter().map(|f|json!({"path":f.path,"size":f.size_bytes})).collect::<Vec<_>>()})) }
                }
                "fetch_hf_card" => {
                    let c = call!(api.model_card(target()?,mirror));
                    Ok(json!({"modelId":c.target.model_id(),"mirror":c.mirror.as_str(),"downloads":c.downloads,"likes":c.likes,"description":c.description}))
                }
                "download_model" | "download" => { call!(api.start_download(target()?,mirror)); Ok(Value::Null) }
                "cancel_download" => { call!(api.cancel_download(target()?)); Ok(Value::Null) }
                "delete_model" => { call!(api.delete_model(target()?)); Ok(Value::Null) }
                "cleanup_incomplete" => { call!(api.cleanup_incomplete(target()?)); Ok(Value::Null) }
                "model_dir" => Ok(json!(call!(api.model_dir(target()?)).display().to_string())),
                "reveal_model_dir" | "reveal_models_root" => {
                    if host.headless { return Err("File manager is unavailable in headless mode".into()); }
                    let path = if operation == "reveal_models_root" { call!(api.storage_settings()).models_root_dir } else { call!(api.model_dir(target()?)) };
                    std::fs::create_dir_all(&path).map_err(|e|e.to_string())?;
                    std::process::Command::new("xdg-open").arg(path).spawn().map_err(|e|e.to_string())?;
                    Ok(Value::Null)
                }
                "test_model" => Ok(test_result(call!(api.test_model(target()?)))),
                "test_channel" => Ok(test_result(call!(api.test_channel(arg(args,"channelId")?)))),
                "engine_status" | "status" => {
                    let s = call!(api.runtime_status(runtime));
                    if sherpa { Ok(json!({"providerId":s.provider_id,"available":s.available,"runtimeReady":s.loaded,"activeModel":s.active_model,
                        "loadedModelId":s.model_id,"error":s.error,"lastPrepareMs":s.last_prepare_ms,"lastTranscribeMs":s.last_transcribe_ms,"lastAudioMs":s.last_audio_ms,"lastError":s.last_error})) }
                    else if foundry { Ok(json!({"providerId":s.provider_id,"available":s.available,"runtimeReady":s.loaded,
                        "restartRequired":s.restart_required,"runtimeSource":s.runtime_source.unwrap_or_default().as_str(),
                        "activeModel":s.active_model,"loadedModelId":s.model_id,"keepLoadedSecs":s.keep_loaded_secs,"endpoint":s.endpoint,"error":s.error})) }
                    else { Ok(json!({"loaded":s.loaded,"modelId":s.model_id,"keepLoadedSecs":s.keep_loaded_secs})) }
                }
                "release_engine" | "release" => { call!(api.release(runtime)); Ok(Value::Null) }
                "preload" => { call!(api.preload(runtime)); Ok(Value::Null) }
                "prepare" => Ok(json!(call!(api.prepare(target()?)))),
                "cancel_prepare" => { call!(api.cancel_prepare(runtime)); Ok(Value::Null) }
                "set_keep_loaded_secs" => {
                    let seconds = args.get("seconds").and_then(Value::as_u64).and_then(|n|u32::try_from(n).ok()).ok_or("Invalid seconds")?;
                    call!(api.set_keep_loaded_secs(runtime,seconds)); Ok(Value::Null)
                }
                _ => unreachable!("command inventory and dispatch must agree"),
            }
        })
    })())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn all_tauri_model_commands_are_exposed_to_both_transports() {
        for source in [
            include_str!("../../../app/crates/openless-desktop-tauri/src/commands/local_asr.rs"),
            include_str!("../../../app/crates/openless-desktop-tauri/src/commands/sherpa_asr.rs"),
            include_str!("../../../app/crates/openless-desktop-tauri/src/commands/foundry_asr.rs"),
        ] {
            for line in source
                .lines()
                .filter_map(|l| l.strip_prefix("pub async fn "))
            {
                let name = line.split('(').next().unwrap();
                assert!(
                    COMMANDS.contains(&name),
                    "missing local-model command: {name}"
                );
            }
        }
    }
    #[test]
    fn missing_arguments_are_errors_not_default_model_mutations() {
        assert!(arg(&json!({}), "modelId").is_err());
        assert!(arg(&json!({"modelId":42}), "modelId").is_err());
    }
}
