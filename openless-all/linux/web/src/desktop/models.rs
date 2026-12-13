use crate::Host;
use openless_core::{LocalAsrActivationRequest, LocalAsrRuntime, LocalAsrTarget};
use serde_json::{json, Value};

pub(super) fn dispatch(host: &Host, command: &str, args: &Value) -> Result<Value, String> {
    if args["runtime"] != "sherpa_onnx" {
        return Err("Unsupported local ASR runtime".into());
    }
    let call = |operation, parameters: &Value| {
        crate::local_asr::dispatch(host, operation, parameters)
            .ok_or_else(|| format!("Unknown local ASR operation: {operation}"))?
    };
    let operation = match command {
        "desktop_model_catalog" => {
            let settings = call("local_asr_get_settings", args)?;
            return Ok(json!({
                "models": call("sherpa_onnx_asr_catalog", args)?,
                "status": call("sherpa_onnx_asr_status", args)?,
                "mirror": settings["mirror"],
                "root": settings["modelsRootDir"],
            }));
        }
        "desktop_model_cancel" => "sherpa_onnx_asr_cancel_download",
        "desktop_model_download" => "sherpa_onnx_asr_download_model",
        "desktop_model_action" => match args["action"].as_str() {
            Some("activate") => {
                let alias = args["modelAlias"].as_str().ok_or("Missing model alias")?;
                let target = LocalAsrTarget::parse(LocalAsrRuntime::SherpaOnnx, alias)
                    .map_err(|error| error.to_string())?;
                let request = LocalAsrActivationRequest {
                    target,
                    provider_id: "sherpa-onnx-local".into(),
                };
                return call("local_asr_activate", &json!({ "request":request }));
            }
            Some("select") => "sherpa_onnx_asr_set_model",
            Some("delete") => "sherpa_onnx_asr_delete_model",
            Some("reveal") => "sherpa_onnx_asr_reveal_model_dir",
            Some("load") => "sherpa_onnx_asr_prepare",
            Some("release") => "sherpa_onnx_asr_release",
            Some("mirror") => "local_asr_set_mirror",
            Some("language") => "sherpa_onnx_asr_set_language_hint",
            Some("root") => "local_asr_reveal_models_root",
            _ => return Err("Unsupported local ASR action".into()),
        },
        _ => return Err("Unsupported local ASR command".into()),
    };
    call(operation, args)
}
