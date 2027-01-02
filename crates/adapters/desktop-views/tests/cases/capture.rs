use super::*;

#[test]
fn microphone_monitor_ends_on_navigation_and_translation_saves_through_a_plan() {
    let mut h = Harness::open();
    h.click("shell.footer.settings");
    h.click("settings.generalPages.recordingTitle");
    h.choose("settings.recording.microphoneLabel", "Studio");
    h.expect(|c|matches!(c,Command::Lifecycle(LifecycleCommand::ProposeSettings{expected_revision:Revision(8),settings}) if settings.capture.microphone.as_deref()==Some("input-2")));
    h.expect(|c| matches!(c, Command::Lifecycle(LifecycleCommand::ConfirmSettings(_))));
    h.click("settings.recording.monitor");
    h.expect(|c| matches!(c, Command::Dictation(DictationCommand::MonitorMicrophone)));
    let operation = h.last_id();
    h.event(EventPayload::MicrophoneLevel {
        operation,
        per_mille: 666,
    });
    h.meter(666);
    h.click("uiRefinement.back");
    h.expect(|c| matches!(c,Command::Cancel(id) if *id==operation));
    h.route("nav.group.tools", "nav.translation");
    h.choose("translation.target.title", "中文");
    h.expect(|c|matches!(c,Command::Lifecycle(LifecycleCommand::ProposeSettings{settings,..}) if settings.translation_language==Some(LanguageTag("zh".into()))));
}

#[test]
fn shortcut_recording_uses_side_specific_keys_and_a_gesture() {
    let mut h = Harness::open();
    h.click("shell.footer.settings");
    h.click("modal.sections.shortcuts");
    h.click("settings.shortcuts.startStop");
    h.click("settings.shortcuts.recordBase");
    assert!(
        h.effects()
            .iter()
            .any(|e| matches!(e, Effect::CaptureShortcut))
    );
    h.host(openless_desktop_views::HostEvent::Chord(vec![
        dictation::Key::Control(Side::Right),
        dictation::Key::Named("R".into()),
    ]));
    h.choose(
        "settings.recording.modeLabel",
        "settings.recording.modeHold",
    );
    h.click("channelEditor.save");
    h.expect(|c|matches!(c,Command::Lifecycle(LifecycleCommand::ProposeSettings{settings,..}) if settings.capture.shortcuts.contains(&(HotkeyAction::Dictation,Shortcut{chord:vec![dictation::Key::Control(Side::Right),dictation::Key::Named("R".into())],gesture:Gesture::Hold}))));
}

#[test]
fn capture_preferences_and_diagnostics_submit_explicit_choices() {
    let mut h = Harness::open();
    h.click("shell.footer.settings");
    h.click("settings.generalPages.recordingTitle");
    h.click("settings.recording.enterToFinishLabel");
    h.expect(|c|matches!(c,Command::Lifecycle(LifecycleCommand::ProposeSettings{settings,..})if settings.capture.enter_to_finish));
    h.click("modal.sections.advanced");
    h.click("settings.advancedPages.voiceEnhancementTitle");
    h.click("settings.recording.dsp.vad");
    h.expect(|c|matches!(c,Command::Lifecycle(LifecycleCommand::ProposeSettings{settings,..})if settings.capture.dsp.vad_enabled));
    h.click("modal.back");
    h.click("settings.debug.title");
    h.click("uiRefinement.startup");
    h.see("common.durationMillis 72");
    h.click("modal.back");
    h.click("settings.advancedPages.webSearchTitle");
    h.choose("desktop.searchProvider", "search.tavily");
    h.edit("settings.providers.apiKeyLabel", "private");
    h.choose("desktop.searchProvider", "search.searx");
    assert!(!h.visible("settings.providers.apiKeyLabel"));
    h.edit("desktop.searchEndpoint", "https://example.invalid/search");
    h.click("channelEditor.save");
    h.expect(|c|matches!(c,Command::ConfigureSearch{settings,expected_revision:Revision(8),secret:None}if settings.endpoint.as_deref()==Some("https://example.invalid/search")));
}

#[test]
fn auto_enter_delay_rejects_out_of_range_edits_without_losing_input() {
    let mut h = Harness::open();
    let mut saved = h.core.saved.get();
    saved.settings.capture.insertion.auto_enter_delay_ms = 50;
    h.core.saved.replace(saved);
    h.event(EventPayload::Changed(Feature::Lifecycle));
    h.click("shell.footer.settings");
    h.click("settings.generalPages.textInputTitle");
    let key = "settings.recording.autoEnterAfterInsertDelayLabel";
    h.edit(key, "1001");
    h.click("channelEditor.save");
    assert!(!h.submitted(|c| matches!(
        c,
        Command::Lifecycle(LifecycleCommand::ProposeSettings { .. })
    )));
    assert_eq!(h.value(key).as_deref(), Some("1001"));
    for v in ["0", "1000"] {
        h.edit(key, v);
        h.click("channelEditor.save");
        h.expect(|c|matches!(c,Command::Lifecycle(LifecycleCommand::ProposeSettings{settings,..})if settings.capture.insertion.auto_enter_delay_ms==v.parse::<u32>().unwrap()));
    }
}

#[test]
fn recording_shows_local_readiness_and_explicit_setup_with_independent_modes() {
    let mut h = Harness::open();
    let mut saved = h.core.saved.get();
    saved.settings.voice_activation = true;
    h.core.saved.replace(saved);
    h.core.standby.replace(StandbyState::MissingModel);
    h.event(EventPayload::Changed(Feature::Lifecycle));
    h.event(EventPayload::Changed(Feature::Dictation));
    h.click("shell.footer.settings");
    h.click("settings.generalPages.recordingTitle");
    h.see("settings.recording.wakeModelMissing");
    h.see("settings.recording.wakePrivacy");
    assert!(
        !h.submitted(|c| matches!(c, Command::Providers(ProviderCommand::ChangeLocalModel(_))))
    );
    let gate = h.defer();
    h.click("settings.recording.wakeDownload");
    h.expect(|c|matches!(c,Command::Providers(ProviderCommand::ChangeLocalModel(LocalModelChange::Install{model,mirror:None})) if model.0==WAKE_MODEL_ID));
    h.event(EventPayload::ModelProgress {
        operation: h.last_id(),
        update: LocalModelEvent::Verifying,
    });
    h.see("localAsr.sherpaEngineVerifying");
    h.core.standby.replace(StandbyState::Paused);
    h.release(gate);
    h.event(EventPayload::Changed(Feature::Dictation));
    h.see("settings.recording.voiceActivationPaused");
    h.click("settings.recording.voiceActivationResume");
    h.expect(|c| matches!(c, Command::Dictation(DictationCommand::SetStandby(true))));
    h.core.standby.replace(StandbyState::Listening);
    h.event(EventPayload::Changed(Feature::Dictation));
    h.see("settings.recording.voiceActivationListening");
    h.click("settings.recording.voiceActivationPause");
    h.expect(|c| matches!(c, Command::Dictation(DictationCommand::SetStandby(false))));
    h.click("settings.recording.voiceActivationHotkeyLinked");
    h.expect(|c|matches!(c,Command::Lifecycle(LifecycleCommand::ProposeSettings{settings,..})if settings.capture.link_shortcut));
    h.click("settings.recording.stableTranscriptionLabel");
    h.expect(|c|matches!(c,Command::Lifecycle(LifecycleCommand::ProposeSettings{settings,..})if settings.capture.stable_transcription&&!settings.capture.low_latency));
    h.click("settings.recording.lowLatencyDictationLabel");
    h.expect(|c|matches!(c,Command::Lifecycle(LifecycleCommand::ProposeSettings{settings,..})if settings.capture.low_latency&&!settings.capture.stable_transcription));
    h.core.standby.replace(StandbyState::Failed);
    h.event(EventPayload::Changed(Feature::Dictation));
    h.see("settings.recording.voiceActivationError");
    h.click("emptyStates.tryAgain");
}

#[test]
fn intercepted_finish_cannot_be_registered_as_a_shortcut_and_standby_shows_recording_status() {
    let mut h = Harness::open();
    let mut saved = h.core.saved.get();
    saved.settings.voice_activation = true;
    h.core.saved.replace(saved);
    h.event(EventPayload::Changed(Feature::Lifecycle));
    h.click("shell.footer.settings");
    h.click("modal.sections.shortcuts");
    h.click("settings.shortcuts.startStop");
    h.click("settings.shortcuts.recordBase");
    h.host(openless_desktop_views::HostEvent::Chord(vec![
        dictation::Key::FinishRecording,
    ]));
    h.host(openless_desktop_views::HostEvent::Chord(vec![
        dictation::Key::Named("T".into()),
    ]));
    h.click("channelEditor.save");
    h.expect(|c|matches!(c,Command::Lifecycle(LifecycleCommand::ProposeSettings{settings,..}) if settings.capture.shortcuts.iter().any(|(a,s)|*a==HotkeyAction::Dictation&&s.chord==[dictation::Key::Named("T".into())])));
    h.click("modal.sections.general");
    h.click("settings.generalPages.recordingTitle");
    h.core.standby.replace(StandbyState::Prewarmed);
    h.event(EventPayload::Changed(Feature::Dictation));
    h.see("settings.recording.microphoneReady");
    h.core.dictation.replace(DictationState::Listening {
        session: SessionId(501),
        target: DictationTarget {
            style: StyleTarget::Automatic,
            translate_to: None,
        },
        level_per_mille: 43,
    });
    h.event(EventPayload::Changed(Feature::Dictation));
    h.see("settings.recording.voiceActivationDictating");
    assert!(!h.visible("settings.recording.microphoneReady"));
}

#[test]
fn shortcut_category_and_more_actions_preserve_recording_and_style_choices() {
    let mut h = Harness::open();
    h.click("shell.footer.settings");
    h.click("modal.sections.shortcuts");
    h.click("uiRefinement.styles");
    assert!(!h.visible("settings.shortcuts.startStop"));
    h.see("settings.shortcuts.switchStyle");
    h.click("desktop.shortcutActions");
    h.click("desktop.rebindShortcut");
    h.see("settings.shortcuts.recordBase");
    h.input(Input::Key(Key::Escape));
    h.choose("settings.shortcuts.stylePackAdd", "Scholar");
    h.click("settings.shortcuts.recordBase");
    h.host(openless_desktop_views::HostEvent::Chord(vec![
        dictation::Key::Named("F8".into()),
    ]));
    h.click("channelEditor.save");
    h.expect(|c|matches!(c,Command::Lifecycle(LifecycleCommand::ProposeSettings{settings,..})if settings.capture.shortcuts.iter().any(|(action,key)|*action==HotkeyAction::StylePack(StyleId(43))&&key.chord==[dictation::Key::Named("F8".into())])));
}

#[test]
fn capsule_preview_and_help_controls_do_not_request_recording_or_permission() {
    let mut h = Harness::open();
    h.click("shell.footer.settings");
    h.click("settings.generalPages.capsuleTitle");
    h.click("settings.recording.capsuleDesc");
    h.see("common.close");
    assert!(!h.visible("desktop.capsulePreview"));
    h.see("settings.recording.capsuleDesc");
    h.input(Input::Key(Key::Escape));
    h.click("desktop.capsulePreview");
    assert!(h.has(Surface::Capsule));
    h.click("desktop.capsulePreview");
    assert!(!h.has(Surface::Capsule));
    assert!(!h.submitted(|c| matches!(
        c,
        Command::Dictation(_) | Command::Lifecycle(LifecycleCommand::RequestPermission(_))
    )));
}
