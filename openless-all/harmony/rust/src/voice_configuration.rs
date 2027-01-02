//! Sandbox-isolated voice configuration exchange via the app-scoped secure vault.
use super::*;

const FIELDS: &[&str] = &[
    "pipelineMode",
    "multimodalPipelineEnabled",
    "activeAsrProvider",
    "activeLlmProvider",
    "activeOmniProvider",
    "microphoneDeviceName",
    "harmonySystemSpeechEnabled",
    "defaultMode",
    "activeStylePackId",
    "workingLanguages",
    "translationTargetLanguage",
    "chineseScriptPreference",
    "outputLanguagePreference",
    "llmThinkingEnabled",
    "polishSkipMaxChars",
    "polishStrategyEnabled",
    "polishStrategyScript",
    "stableTranscriptionEnabled",
    "audioEnhancementEnabled",
    "audioDsp",
    "recordAudioForDebug",
];

pub(super) fn export(host: &Host) -> Result<Value, String> {
    let all = json!(host.backend.get_preferences());
    let preferences: serde_json::Map<String, Value> = FIELDS
        .iter()
        .filter_map(|key| all.get(*key).map(|value| ((*key).into(), value.clone())))
        .collect();
    let path = host.backend.config().data_dir.join("channels.json");
    let channels: openless_core::credentials::CredentialMetadata = match std::fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| e.to_string())?,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Default::default(),
        Err(error) => return Err(error.to_string()),
    };
    let mut snapshot = json!({"version":1,"preferences":preferences,"channels":channels});
    let omni = host.credentials.omni.load()?;
    if !omni.channels.is_empty() || omni.selected.is_some() {
        snapshot["omniChannels"] = json!(omni);
    }
    ime_style_catalog::attach(host, &mut snapshot);
    Ok(snapshot)
}

pub(super) fn import(host: &Host, mut snapshot: Value) -> Result<Value, String> {
    // Strip private definitions before marker comparison and persistence. Even an
    // unchanged voice configuration may carry edited or deleted styles.
    let catalog = ime_style_catalog::extract(&mut snapshot)?;
    let result = import_settings(host, snapshot)?;
    ime_style_catalog::replace(host, catalog)?;
    Ok(result)
}

fn import_settings(host: &Host, snapshot: Value) -> Result<Value, String> {
    if !matches!(
        host.backend.snapshot().dictation.phase,
        openless_core::DictationPhase::Idle
            | openless_core::DictationPhase::Completed
            | openless_core::DictationPhase::Cancelled
            | openless_core::DictationPhase::Failed
    ) {
        return Err("voice backend is busy".into());
    }
    if snapshot["version"] != 1 {
        return Err("unsupported voice configuration version".into());
    }
    let fields = snapshot["preferences"]
        .as_object()
        .ok_or("voice preferences required")?;
    if fields.keys().any(|key| !FIELDS.contains(&key.as_str())) {
        return Err("unsupported voice preference".into());
    }
    let channels: openless_core::credentials::CredentialMetadata =
        serde_json::from_value(snapshot["channels"].clone()).map_err(|e| e.to_string())?;
    let omni = match snapshot.get("omniChannels") {
        Some(value) => serde_json::from_value(value.clone()).map_err(|e| e.to_string())?,
        None => omni_channels::OmniChannels::default(),
    };
    let directory = &host.backend.config().data_dir;
    let marker = directory.join("ime-voice-configuration.json");
    if std::fs::read(&marker)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        .as_ref()
        == Some(&snapshot)
    {
        return Ok(json!(false));
    }
    let (base, revision) = host.backend.settings_snapshot();
    let mut preferences = json!(base);
    for (key, value) in fields {
        preferences[key] = value.clone();
    }
    let preferences = serde_json::from_value(preferences).map_err(|e| e.to_string())?;
    match std::fs::remove_file(&marker) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.to_string()),
    }
    let temporary = directory.join("ime-voice-channels.tmp");
    std::fs::write(
        &temporary,
        serde_json::to_vec(&channels).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    std::fs::rename(temporary, directory.join("channels.json")).map_err(|e| e.to_string())?;
    host.credentials.omni.update(|metadata| {
        *metadata = omni;
        Ok(())
    })?;
    let _entered = host.runtime.enter();
    host.backend
        .update_settings(
            preferences,
            openless_core::SettingsUpdateOptions::SETTINGS_DOCUMENT.at_revision(revision),
            &openless_core::settings::NoopSettingsRuntime,
        )
        .map_err(|e| e.to_string())?;
    let temporary = directory.join("ime-voice-configuration.tmp");
    std::fs::write(
        &temporary,
        serde_json::to_vec(&snapshot).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    std::fs::rename(temporary, marker).map_err(|e| e.to_string())?;
    Ok(json!(true))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn polish_strategy_crosses_independent_sandboxes_and_survives_reload() {
        let root = std::env::temp_dir().join(format!(
            "openless-polish-strategy-sandboxes-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let runtime = Arc::new(tokio::runtime::Runtime::new().unwrap());
        let main = build_host(root.join("main"), root.join("main-cache"), runtime.clone()).unwrap();
        let ime = build_host(root.join("ime"), root.join("ime-cache"), runtime.clone()).unwrap();
        let script = "fn strategy(input) { #{ action: \"skip\" } }";
        let mut prefs = json!(main.backend.get_preferences());
        prefs["polishStrategyEnabled"] = json!(true);
        prefs["polishStrategyScript"] = json!(script);
        dispatch(&main, "set_settings", json!({"prefs":prefs})).unwrap();

        let snapshot = export(&main).unwrap();
        assert_eq!(snapshot["preferences"]["polishStrategyEnabled"], true);
        assert_eq!(snapshot["preferences"]["polishStrategyScript"], script);
        assert_eq!(import(&ime, snapshot.clone()).unwrap(), true);
        assert_eq!(import(&ime, snapshot).unwrap(), false);
        let preferences = ime.backend.get_preferences();
        assert!(preferences.polish_strategy_enabled);
        assert_eq!(preferences.polish_strategy_script, script);

        let restored = build_host(root.join("ime"), root.join("ime-cache"), runtime).unwrap();
        let preferences = restored.backend.get_preferences();
        assert!(preferences.polish_strategy_enabled);
        assert_eq!(preferences.polish_strategy_script, script);

        let next_script = "fn strategy(input) { #{ action: \"polish\" } }";
        let mut prefs = json!(main.backend.get_preferences());
        prefs["polishStrategyEnabled"] = json!(false);
        prefs["polishStrategyScript"] = json!(next_script);
        dispatch(&main, "set_settings", json!({"prefs":prefs})).unwrap();
        assert_eq!(import(&restored, export(&main).unwrap()).unwrap(), true);
        let preferences = restored.backend.get_preferences();
        assert!(!preferences.polish_strategy_enabled);
        assert_eq!(preferences.polish_strategy_script, next_script);

        for host in [main, ime, restored] {
            host.runtime.block_on(host.backend.shutdown()).unwrap();
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn voice_configuration_crosses_independent_sandboxes_before_recording() {
        let root = std::env::temp_dir().join(format!(
            "openless-voice-sandboxes-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let runtime = Arc::new(tokio::runtime::Runtime::new().unwrap());
        let main = build_host(root.join("main"), root.join("main-cache"), runtime.clone()).unwrap();
        let ime = build_host(root.join("ime"), root.join("ime-cache"), runtime.clone()).unwrap();
        dispatch(
            &main,
            "set_active_omni_provider",
            json!({"provider":"dashscope-omni"}),
        )
        .unwrap();
        let mut prefs = json!(main.backend.get_preferences());
        prefs["pipelineMode"] = json!("multimodal");
        prefs["multimodalPipelineEnabled"] = json!(true);
        dispatch(&main, "set_settings", json!({"prefs":prefs})).unwrap();
        assert_eq!(
            dispatch(&ime, "get_credentials", json!({})).unwrap()["pipelineMode"],
            "traditional"
        );
        let snapshot = export(&main).unwrap();
        assert!(snapshot["preferences"]
            .get("syncCustomServerOrigin")
            .is_none());
        assert_eq!(import(&ime, snapshot.clone()).unwrap(), true);
        assert_eq!(import(&ime, snapshot.clone()).unwrap(), false);
        let restored = build_host(root.join("ime"), root.join("ime-cache"), runtime).unwrap();
        dispatch(
            &restored,
            "__hydrate_credential",
            json!({"account":"omni.api_key","value":"fixture-only"}),
        )
        .unwrap();
        let status = dispatch(&restored, "get_credentials", json!({})).unwrap();
        assert_eq!(status["pipelineMode"], "multimodal");
        assert_eq!(status["omniConfigured"], true);
        let session = dispatch(&restored, "start_dictation", json!({})).unwrap();
        dispatch(&restored, "cancel_dictation", json!({"session":session})).unwrap();
        dispatch(&ime, "set_default_polish_mode", json!({"mode":"raw"})).unwrap();
        assert_eq!(
            import(&ime, snapshot.clone()).unwrap(),
            false,
            "unchanged main settings preserve keyboard mode"
        );
        assert_eq!(json!(ime.backend.get_preferences())["defaultMode"], "raw");
        let mut invalid = snapshot;
        invalid["preferences"]["syncAutoSync"] = json!(true);
        assert!(import(&ime, invalid).is_err());
        for host in [main, ime, restored] {
            host.runtime.block_on(host.backend.shutdown()).unwrap();
        }
        std::fs::remove_dir_all(root).unwrap();
    }
}
