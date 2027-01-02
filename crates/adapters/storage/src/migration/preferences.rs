use super::*;
use openless_dictation_contract::{
    Gesture, InsertionSettings, Key, NewlineMode, PasteShortcut, Script, Shortcut, Side,
};

pub(super) fn appearance(p: &Value, ui: &Value) -> Appearance {
    p.get("themeMode")
        .or_else(|| ui.get("theme"))
        .and_then(|v| parse(v).ok())
        .unwrap_or_default()
}

pub(super) fn desktop(p: &Value) -> DesktopSettings {
    let defaults = DesktopSettings::default();
    let mut remote = defaults.remote.clone();
    remote.enabled = p["remoteInputEnabled"].as_bool().unwrap_or(false);
    remote.port = parse::<u16>(&p["remoteInputPort"])
        .ok()
        .filter(|port| *port > 0)
        .unwrap_or(remote.port);
    remote.mode = parse(&p["remoteInputDefaultMode"]).unwrap_or_default();
    // Null/absent is the product default. Malformed input is distinct and
    // suppresses automatic pruning until the user selects a valid limit.
    let limit = |key: &str| {
        if p[key].is_null() {
            None
        } else {
            Some(parse::<u32>(&p[key]).unwrap_or(0))
        }
    };
    DesktopSettings {
        remote,
        display_target: parse(&p["capsuleDisplayModeV2"])
            .or_else(|_| parse(&p["capsuleDisplayMode"]))
            .unwrap_or_default(),
        update_channel: parse::<UpdateChannel>(&p["updateChannel"])
            .ok()
            .filter(|c| *c == UpdateChannel::Beta || p["updateChannelExplicit"] == true),
        automatic_updates: p["autoUpdateCheck"]
            .as_bool()
            .unwrap_or(defaults.automatic_updates),
        history_limit: limit("historyMaxEntries"),
        history_retention_days: parse(&p["historyRetentionDays"]).unwrap_or_default(),
        audio_limit: limit("audioRecordingMaxEntries"),
        debug_audio: match p.get("recordAudioForDebug") {
            None => p.is_object(),
            Some(value) => value == true,
        },
        archive_raw: p["debugArchiveRaw"]
            .as_bool()
            .unwrap_or(defaults.archive_raw),
        archive_processed: p["debugArchiveProcessed"]
            .as_bool()
            .unwrap_or(defaults.archive_processed),
        capsule_scale_percent: parse(&p["capsuleScalePercent"])
            .unwrap_or(defaults.capsule_scale_percent),
        start_minimized: p["startMinimized"]
            .as_bool()
            .unwrap_or(defaults.start_minimized),
        show_capsule: p["showCapsule"].as_bool().unwrap_or(defaults.show_capsule),
        capsule_transcript_enabled: p["capsuleTranscriptEnabled"]
            .as_bool()
            .unwrap_or(defaults.capsule_transcript_enabled),
        capsule_transcript_font_size: parse(&p["capsuleTranscriptFontSize"])
            .unwrap_or(defaults.capsule_transcript_font_size),
        stacked_row_layout: p["stackedRowLayout"].as_bool().unwrap_or_default(),
        overview_heatmap: p["showOverviewActivityHeatmap"]
            .as_bool()
            .unwrap_or(defaults.overview_heatmap),
        ..defaults
    }
}

fn insertion(p: &Value) -> InsertionSettings {
    let defaults = InsertionSettings::default();
    let delay = match p.get("autoEnterAfterInsertDelayMs") {
        None => Some(defaults.auto_enter_delay_ms),
        Some(value) => parse::<u32>(value).ok().filter(|v| *v <= AUTO_ENTER_MAX_MS),
    };
    let newline = p["macosNewlineMode"]
        .as_str()
        .or_else(|| p["windowsSendinputNewlineMode"].as_str());
    InsertionSettings {
        at_cursor: p["insertAtCurrentCursor"]
            .as_bool()
            .unwrap_or(defaults.at_cursor),
        mode: parse(&p["windowsInsertionMode"]).unwrap_or_default(),
        newline: match newline {
            Some("shiftReturn" | "shiftEnter") => NewlineMode::ShiftEnter,
            Some("return" | "enter") => NewlineMode::Enter,
            Some("lineFeed") => NewlineMode::LineFeed,
            Some("crLf") => NewlineMode::CrLf,
            _ => defaults.newline,
        },
        paste_shortcut: match p["pasteShortcut"].as_str() {
            Some("ctrlV") => PasteShortcut::ControlV,
            Some("ctrlShiftV") => PasteShortcut::ControlShiftV,
            Some("shiftInsert") => PasteShortcut::ShiftInsert,
            _ => defaults.paste_shortcut,
        },
        restore_clipboard: p["restoreClipboardAfterPaste"]
            .as_bool()
            .unwrap_or(defaults.restore_clipboard),
        auto_enter: p["autoEnterAfterInsert"] == true && delay.is_some(),
        auto_enter_delay_ms: delay.unwrap_or_default(),
        preview_selection: p["selectionPolishOutputMode"]
            .as_str()
            .map_or(defaults.preview_selection, |mode| mode != "directReplace"),
        cursor_context: p["cursorContextEnabled"]
            .as_bool()
            .unwrap_or(defaults.cursor_context),
    }
}

pub(super) fn capture(p: &Value) -> CaptureSettings {
    let defaults = CaptureSettings::default();
    let when_enabled = |flag: &str, value: &str, default: Option<String>| {
        p[flag]
            .as_bool()
            .unwrap_or(true)
            .then(|| text(p, value).or(default))
            .flatten()
    };
    let mut capture = CaptureSettings {
        insertion: insertion(p),
        enter_to_finish: p["enterToFinishRecording"] == true,
        dictation_references_enabled: p["dictationReferencesEnabled"].as_bool().unwrap_or(true),
        low_latency: p["lowLatencyDictationEnabled"] == true,
        stable_transcription: p["stableTranscriptionEnabled"] == true,
        link_shortcut: p["voiceActivationHotkeyLinked"] == true,
        mute_during_recording: p["muteDuringRecording"] == true,
        audio_cue: p["audioCueOnRecord"].as_bool().unwrap_or(true),
        wake_phrase: when_enabled(
            "voiceActivationWakeEnabled",
            "voiceActivationWakePhrase",
            defaults.wake_phrase,
        ),
        finish_phrase: when_enabled(
            "voiceActivationFinishEnabled",
            "voiceActivationFinishPhrase",
            defaults.finish_phrase,
        ),
        voice_timeout_seconds: p["voiceActivationTimeoutEnabled"]
            .as_bool()
            .unwrap_or(true)
            .then(|| {
                parse::<u32>(&p["voiceActivationTimeoutSeconds"])
                    .ok()
                    .filter(|v| *v > 0)
                    .or(defaults.voice_timeout_seconds)
            })
            .flatten(),
        working_languages: p["workingLanguages"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .filter_map(languages::tag)
            .collect(),
        dsp: parse(&p["audioDsp"]).unwrap_or_default(),
        polish_context_minutes: parse(&p["polishContextWindowMinutes"]).unwrap_or_default(),
        polish_skip_chars: parse(&p["polishSkipMaxChars"]).unwrap_or_default(),
        microphone: text(p, "microphoneDeviceName").filter(|s| !s.trim().is_empty()),
        quick_translate_taps: parse::<u8>(&p["translationShiftTapCount"])
            .ok()
            .filter(|t| *t > 0),
        echo_cancellation: p["echoCancellationEnabled"] == true,
        noise_reduction: p["audioEnhancementEnabled"] == true,
        streaming_insert: p["streamingInsert"].as_bool().unwrap_or(true),
        vocabulary_learning: p["vocabularyLearningEnabled"].as_bool().unwrap_or(true),
        vocabulary_learning_settings: parse::<VocabularyLearningSettings>(
            &p["vocabularyLearningSettings"],
        )
        .unwrap_or_default()
        .normalized(),
        expression_learning_enabled: p["expressionLearningEnabled"].as_bool().unwrap_or(true),
        polish_strategy_enabled: p["polishStrategyEnabled"] == true
            && p["polishStrategyScript"]
                .as_str()
                .is_some_and(|s| s.len() <= MAX_STRATEGY_BYTES),
        polish_strategy_script: p["polishStrategyScript"]
            .as_str()
            .filter(|s| s.len() <= MAX_STRATEGY_BYTES)
            .unwrap_or_default()
            .to_owned(),
        script: match p["chineseScriptPreference"].as_str() {
            Some("simplified") => Script::Simplified,
            Some("traditional") => Script::Traditional,
            _ => Script::Preserve,
        },
        ..Default::default()
    };
    if !(-50..=50).contains(&capture.dsp.gain_db) {
        capture.dsp.gain_db = 0;
    }
    if p["silenceAutoStopEnabled"] == true {
        capture.silence_ms = p["silenceAutoStopSeconds"]
            .as_f64()
            .map(|v| (v * 1000.).round() as u32)
            .filter(|ms| *ms > 0);
    }
    use HotkeyAction::*;
    for (name, action) in [
        ("dictationHotkey", Dictation),
        ("qaHotkey", Qa),
        ("switchStyleHotkey", SwitchStyle),
        ("translationHotkey", Translation),
        ("selectionPolishHotkey", SelectionPolish),
        ("selectionVoiceHotkey", SelectionVoice),
        ("quickNoteHotkey", QuickNote),
        ("skipAutoStyleHotkey", SkipAutoStyle),
        ("openAppHotkey", OpenApp),
        ("codingAgentVoiceHotkey", LessComputerVoice),
        ("codingAgentPanelHotkey", LessComputerPanel),
        ("codingAgentQuickHotkey", LessComputerQuick),
    ] {
        let mut shortcut = shortcut(&p[name]);
        if action == Dictation && p.get(name).is_none() {
            shortcut = p["hotkey"]["trigger"]
                .as_str()
                .filter(|k| *k != "custom")
                .and_then(key)
                .map(|key| Shortcut {
                    chord: vec![key],
                    gesture: Gesture::Toggle,
                });
        }
        if let Some(mut binding) = shortcut {
            binding.gesture = match action {
                Dictation => match p["hotkey"]["mode"].as_str() {
                    Some("hold") => Gesture::Hold,
                    Some("doubleTap" | "double_tap") => Gesture::DoubleTap,
                    _ => Gesture::Toggle,
                },
                LessComputerVoice => Gesture::Hold,
                _ => Gesture::Toggle,
            };
            capture.shortcuts.push((action, binding));
        }
    }
    for row in p["stylePackHotkeys"].as_array().into_iter().flatten() {
        if let (Some(id), Some(binding)) = (row["packId"].as_str(), shortcut(&row["binding"])) {
            capture
                .shortcuts
                .push((StylePack(StyleId(stable("style", id))), binding));
        }
    }
    capture
}

fn shortcut(value: &Value) -> Option<Shortcut> {
    let primary = key(value["primary"].as_str()?)?;
    let mut chord: Vec<_> = value["modifiers"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str().and_then(key))
        .collect();
    chord.push(primary);
    Some(Shortcut {
        chord,
        gesture: Gesture::Toggle,
    })
}

fn key(raw: &str) -> Option<Key> {
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    let normalized = raw.to_ascii_lowercase().replace(['-', '_'], "");
    for (edge, side) in [("left", Side::Left), ("right", Side::Right)] {
        if let Some(modifier) = normalized
            .strip_prefix(edge)
            .or_else(|| normalized.strip_suffix(edge))
        {
            match modifier {
                "cmd" | "command" | "meta" | "super" | "win" => return Some(Key::Meta(side)),
                "ctrl" | "control" => return Some(Key::Control(side)),
                "alt" | "option" | "opt" => return Some(Key::Alt(side)),
                "shift" => return Some(Key::Shift(side)),
                _ => (),
            }
        }
    }
    Some(Key::Named(if raw.len() == 1 {
        raw.to_ascii_uppercase()
    } else {
        raw.into()
    }))
}
