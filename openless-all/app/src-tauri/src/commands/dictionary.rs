use super::*;

#[tauri::command]
pub fn add_learned_vocab(core: CoreState<'_>, phrase: String) -> Result<(), String> {
    core.add_learned_vocabulary(phrase)
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn list_vocab(core: CoreState<'_>) -> Result<Vec<DictionaryEntry>, String> {
    core.list_vocabulary().map_err(|e| e.to_string())
}

#[tauri::command]
pub fn add_vocab(
    core: CoreState<'_>,
    phrase: String,
    note: Option<String>,
) -> Result<DictionaryEntry, String> {
    core.add_vocabulary(phrase, note).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn remove_vocab(core: CoreState<'_>, id: String) -> Result<(), String> {
    core.remove_vocabulary(&id).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn set_vocab_enabled(core: CoreState<'_>, id: String, enabled: bool) -> Result<(), String> {
    core.set_vocabulary_enabled(&id, enabled)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn update_vocab(core: CoreState<'_>, id: String, phrase: String) -> Result<(), String> {
    core.update_vocabulary_phrase(&id, phrase)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn list_correction_rules(core: CoreState<'_>) -> Result<Vec<CorrectionRule>, String> {
    core.list_correction_rules().map_err(|e| e.to_string())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServiceUsageSnapshot {
    records: Vec<openless_core::usage_ledger::UsageRecord>,
    dropped_or_failed: u64,
}

#[tauri::command]
pub async fn get_service_usage(
    window: Window,
    core: CoreState<'_>,
) -> Result<ServiceUsageSnapshot, String> {
    if window.label() != "main" {
        return Err("service usage is only available from the main window".into());
    }
    let recorder = core
        .services()
        .usage_recorder
        .clone()
        .ok_or("service usage is unavailable")?;
    let (records, dropped_or_failed) =
        tauri::async_runtime::spawn_blocking(move || recorder.snapshot())
            .await
            .map_err(|_| "service usage read failed".to_string())?
            .map_err(|error| error.to_string())?;
    Ok(ServiceUsageSnapshot {
        records,
        dropped_or_failed,
    })
}

#[tauri::command]
pub async fn clear_service_usage(window: Window, core: CoreState<'_>) -> Result<(), String> {
    if window.label() != "main" {
        return Err("service usage is only available from the main window".into());
    }
    let recorder = core
        .services()
        .usage_recorder
        .clone()
        .ok_or("service usage is unavailable")?;
    tauri::async_runtime::spawn_blocking(move || recorder.clear())
        .await
        .map_err(|_| "service usage clear failed".to_string())?
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn get_expression_profile(
    window: Window,
    core: CoreState<'_>,
) -> Result<Vec<openless_core::expression_observation::StableExpressionDirection>, String> {
    if window.label() != "main" {
        return Err("expression profile is only available from the main window".into());
    }
    core.expression_profile_directions()
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn clear_expression_profile(window: Window, core: CoreState<'_>) -> Result<(), String> {
    if window.label() != "main" {
        return Err("expression profile is only available from the main window".into());
    }
    core.clear_expression_profile()
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn add_correction_rule(
    core: CoreState<'_>,
    pattern: String,
    replacement: String,
) -> Result<CorrectionRule, String> {
    core.add_correction_rule(pattern, replacement)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn remove_correction_rule(core: CoreState<'_>, id: String) -> Result<(), String> {
    core.remove_correction_rule(&id).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn set_correction_rule_enabled(
    core: CoreState<'_>,
    id: String,
    enabled: bool,
) -> Result<(), String> {
    core.set_correction_rule_enabled(&id, enabled)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn list_vocab_presets(core: CoreState<'_>) -> Result<VocabPresetStore, String> {
    core.list_vocabulary_presets().map_err(|e| e.to_string())
}

#[tauri::command]
pub fn save_vocab_presets(core: CoreState<'_>, store: VocabPresetStore) -> Result<(), String> {
    core.save_vocabulary_presets(&store)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn list_vocab_groups(
    core: CoreState<'_>,
) -> Result<(Option<String>, Vec<openless_core::VocabPreset>), String> {
    core.vocabulary_groups().map_err(|error| error.to_string())
}

#[tauri::command]
pub fn set_active_vocab_group(core: CoreState<'_>, id: Option<String>) -> Result<(), String> {
    core.set_active_vocabulary_group(id.as_deref())
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn write_vocab_group(
    core: CoreState<'_>,
    expected: Option<openless_core::VocabPreset>,
    draft: openless_core::VocabPreset,
) -> Result<openless_core::VocabPreset, String> {
    core.write_vocabulary_group(expected, draft)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn append_vocab_phrases(
    core: CoreState<'_>,
    group_id: Option<String>,
    phrases: Vec<String>,
) -> Result<usize, String> {
    core.append_vocabulary_phrases(group_id.as_deref(), phrases)
        .map_err(|error| error.to_string())
}
