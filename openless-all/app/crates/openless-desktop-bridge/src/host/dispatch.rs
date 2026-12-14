use super::Dispatch;
use openless_core::OpenLessBackend;
use serde_json::Value;
use std::io;
use std::sync::Arc;

pub(super) fn usage_history(core: &OpenLessBackend) -> Result<Value, String> {
    // recent_history_within_minutes is a 32-turn context window for polish.
    // Usage needs every retained voice record in the displayed period.
    let history = core.list_history().map_err(|error| error.to_string())?;
    let cutoff = chrono::Utc::now() - chrono::Duration::days(31);
    let mut rows = Vec::new();
    for entry in history {
        if entry.source != openless_core::HistorySource::Voice {
            continue;
        }
        let Ok(timestamp) = chrono::DateTime::parse_from_rfc3339(&entry.created_at) else {
            continue;
        };
        if timestamp < cutoff {
            continue;
        }
        rows.push(serde_json::json!({
            "source": entry.source,
            "createdAt": timestamp.with_timezone(&chrono::Local).to_rfc3339(),
            "durationMs": entry.duration_ms,
            "asrProvider": entry.asr_provider,
            "asrModel": entry.asr_model,
            "llmProvider": entry.llm_provider,
            "llmModel": entry.llm_model,
            "translationActive": entry.translation_active,
            "pipelineMode": entry.pipeline_mode,
        }));
    }
    Ok(Value::Array(rows))
}

pub(super) fn save_rule(core: &OpenLessBackend, args: &Value) -> Result<Value, String> {
    let id = args["id"].as_str();
    let pattern = args["pattern"].as_str().ok_or("missing pattern")?;
    let replacement = args["replacement"].as_str().ok_or("missing replacement")?;
    let rule = core
        .save_correction_rule(
            id,
            pattern.to_owned(),
            replacement.to_owned(),
            args["enabled"].as_bool(),
        )
        .map_err(|error| error.to_string())?;
    serde_json::to_value(rule).map_err(|error| error.to_string())
}

pub(super) fn guide_progress(
    core: &OpenLessBackend,
    handler: &Arc<Dispatch>,
    command: &str,
    args: &Value,
) -> Result<Value, String> {
    let path = core.data_dir().join("desktop-guide-progress.json");
    if command == "get_desktop_onboarding_state" {
        let mut state = handler(command, args)?;
        state["progress"] = match std::fs::read(path) {
            Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or(Value::Null),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Value::Null,
            Err(error) => return Err(error.to_string()),
        };
        return Ok(state);
    }
    if let Some(progress) = args.get("progress") {
        let bytes = serde_json::to_vec(progress).map_err(|error| error.to_string())?;
        if progress["version"] != 1 || bytes.len() > 4096 {
            return Err("Invalid guide progress".into());
        }
        openless_core::fs_ops::write_private_atomic(&path, &bytes)
            .map_err(|error| error.to_string())?;
    }
    if command == "set_desktop_onboarding_finished" {
        return handler(command, args);
    }
    Ok(Value::Null)
}

pub(super) fn history_learning(core: &OpenLessBackend, command: &str, args: &Value) -> Result<Value, String> {
    let text = |field: &str| {
        args[field]
            .as_str()
            .ok_or_else(|| format!("missing {field}"))
    };
    match command {
        "begin_history_learning" => serde_json::to_value(
            core.begin_history_learning(text("historyId")?)
                .map_err(|error| error.message)?,
        ),
        "submit_history_learning" => serde_json::to_value(
            core.submit_history_learning(
                text("token")?,
                text("correctedText")?.to_owned(),
                args["requestVocabulary"]
                    .as_bool()
                    .ok_or("missing requestVocabulary")?,
                args["requestExpression"]
                    .as_bool()
                    .ok_or("missing requestExpression")?,
            )
            .map_err(|error| error.message)?,
        ),
        "accept_history_learning" => serde_json::to_value(
            core.accept_history_learning(text("token")?, text("candidateId")?)
                .map_err(|error| error.message)?,
        ),
        "cancel_history_learning" => {
            core.cancel_history_learning(text("token")?);
            return Ok(Value::Null);
        }
        _ => return Err("Unsupported learning command".into()),
    }
    .map_err(|error| error.to_string())
}

pub(super) fn save_typography(
    core: &OpenLessBackend,
    handler: &Arc<Dispatch>,
    args: &Value,
) -> Result<Value, String> {
    if cfg!(target_os = "linux") {
        return handler("set_linux_typography", args);
    }
    let bytes = serde_json::to_vec(&args["typography"]).map_err(|error| error.to_string())?;
    let value = crate::typography::parse(&bytes)?;
    let bytes = serde_json::to_vec(&value).map_err(|error| error.to_string())?;
    openless_core::fs_ops::write_private_atomic(&core.data_dir().join("typography.json"), &bytes)
        .map_err(|error| error.to_string())?;
    Ok(Value::Null)
}

pub(super) fn debug_asr_hotwords(args: &Value) -> Result<Value, String> {
    let action = args["action"]
        .as_str()
        .ok_or_else(|| "Missing hotword action".to_owned())?;
    let capture_id = args["captureId"]
        .as_str()
        .ok_or_else(|| "Missing captureId".to_owned())?;
    let rows = openless_core::asr::hotword_trace::control(action, capture_id)?;
    serde_json::to_value(rows).map_err(|error| error.to_string())
}

pub(super) async fn read_channel_credentials(
    core: &OpenLessBackend,
    args: &Value,
) -> Result<Value, String> {
    let provider = args["provider"]
        .as_str()
        .filter(|value| !value.is_empty());
    let accounts = args["accounts"]
        .as_array()
        .ok_or_else(|| "Missing accounts list".to_owned())?;
    let mut values = serde_json::Map::with_capacity(accounts.len());
    for entry in accounts {
        let Some(account) = entry.as_str().filter(|value| !value.is_empty()) else {
            continue;
        };
        let Ok(key) = openless_core::credential_accounts::credential_key(
            account,
            provider.map(str::to_owned),
        ) else {
            continue;
        };
        let secret = core
            .read_credential(key)
            .await
            .map_err(|error| error.to_string())?;
        values.insert(
            account.to_owned(),
            Value::String(
                secret
                    .map(openless_core::SecretValue::into_exposed)
                    .unwrap_or_default(),
            ),
        );
    }
    Ok(Value::Object(values))
}
