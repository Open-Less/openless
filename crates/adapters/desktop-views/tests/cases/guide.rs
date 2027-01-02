use super::*;

#[test]
fn permissions_and_first_run_follow_guide_actions_from_core() {
    let mut h = Harness::open();
    h.core.guide.replace(GuideState {
        dismissed: false,
        service_channel: None,
        steps: vec![GuideStep::Welcome, GuideStep::Microphone],
        done: vec![],
        step: Some(GuideStep::Welcome),
        name: String::new(),
        pending: false,
        action: GuideAction::Continue,
    });
    h.event(EventPayload::Changed(Feature::Lifecycle));
    h.see("desktopGuide.title");
    h.see("desktopGuide.intro");
    h.see("desktopGuide.welcomeBody");
    assert!(!h.visible("nav.history"));
    h.edit("desktopGuide.name", "李");
    h.click("desktopGuide.start");
    h.expect(
        |c| matches!(c,Command::Lifecycle(LifecycleCommand::SetGuideName(name)) if name=="李"),
    );
    h.expect(|c| {
        matches!(
            c,
            Command::Lifecycle(LifecycleCommand::NavigateGuide(GuideMove::Done))
        )
    });
    h.core.guide.replace(GuideState {
        dismissed: false,
        service_channel: None,
        steps: vec![GuideStep::Welcome, GuideStep::Microphone],
        done: vec![],
        step: Some(GuideStep::Microphone),
        name: "李".into(),
        pending: false,
        action: GuideAction::Authorize(Permission::Microphone),
    });
    h.event(EventPayload::Changed(Feature::Lifecycle));
    h.see("settings.permissions.granted");
    h.click("desktopGuide.authorize");
    h.expect(|c| matches!(c, Command::Lifecycle(LifecycleCommand::AdvanceOnboarding)));
    h.click("desktopGuide.later");
    h.expect(|c| {
        matches!(
            c,
            Command::Lifecycle(LifecycleCommand::NavigateGuide(GuideMove::Later))
        )
    });
}

#[test]
fn first_permission_grant_loads_current_page_providers_and_style_menu_immediately() {
    let mut h = Harness::with_gate(Some(Permission::Microphone));
    h.click("settings.permissions.micLabel");
    h.expect(|c| {
        matches!(
            c,
            Command::Lifecycle(LifecycleCommand::RequestPermission(Permission::Microphone))
        )
    });
    h.core.gate.replace(None);
    h.event(EventPayload::Changed(Feature::Lifecycle));
    h.see("语音记录");
    h.route("nav.group.style", "nav.polishMode");
    h.see("Scholar");
    h.click("shell.footer.settings");
    h.click("modal.sections.services");
    h.see("Cloud ASR");
}

#[test]
fn language_and_setup_are_available_before_permission_gate_completes() {
    let mut h = Harness::with_gate(Some(Permission::Microphone));
    h.core.guide.replace(GuideState {
        dismissed: false,
        service_channel: None,
        steps: vec![GuideStep::Welcome, GuideStep::Recognition],
        done: vec![],
        step: Some(GuideStep::Welcome),
        name: String::new(),
        pending: false,
        action: GuideAction::Continue,
    });
    h.event(EventPayload::Changed(Feature::Lifecycle));
    h.choose("settings.language.label", "中文");
    h.expect(|c|matches!(c,Command::Lifecycle(LifecycleCommand::ProposeSettings{expected_revision:Revision(8),settings})if settings.language==LanguageTag("zh".into())));
    h.core.guide.replace(GuideState {
        dismissed: false,
        service_channel: Some(ChannelId(34)),
        steps: vec![GuideStep::Welcome, GuideStep::Recognition],
        done: vec![GuideStep::Welcome],
        step: Some(GuideStep::Recognition),
        name: String::new(),
        pending: false,
        action: GuideAction::Check(SetupService::Asr),
    });
    h.event(EventPayload::Changed(Feature::Lifecycle));
    h.see("settings.providers.volcengineApiKeyConsole");
    h.click("desktopGuide.edit");
    h.see("settings.channels.nameLabel");
}

#[test]
fn skip_opens_the_workspace_without_a_microphone_grant() {
    let mut h = Harness::with_gate(Some(Permission::Microphone));
    let mut guide = h.core.guide.get();
    guide.steps = vec![GuideStep::Welcome, GuideStep::Microphone];
    guide.step = Some(GuideStep::Microphone);
    guide.action = GuideAction::Authorize(Permission::Microphone);
    h.core.guide.replace(guide);
    h.event(EventPayload::Changed(Feature::Lifecycle));
    h.click("desktopGuide.skipAll");
    h.expect(|c| matches!(c, Command::Lifecycle(LifecycleCommand::DismissGuide)));
    let mut guide = h.core.guide.get();
    guide.step = None;
    guide.dismissed = true;
    h.core.guide.replace(guide);
    h.event(EventPayload::Changed(Feature::Lifecycle));
    h.see("语音记录");
    h.click("nav.history");
    h.route("nav.group.style", "nav.polishMode");
    h.see("Scholar");
    h.click("shell.footer.settings");
    h.click("settings.generalPages.capsuleTitle");
    h.click("desktop.capsulePreview");
    assert!(h.has(Surface::Capsule));
    h.click("desktop.capsulePreview");
    assert!(!h.has(Surface::Capsule));
    assert!(!h.submitted(|c| matches!(
        c,
        Command::Dictation(_) | Command::Lifecycle(LifecycleCommand::RequestPermission(_))
    )));
    h.click("modal.sections.services");
    h.see("Cloud ASR");
}

#[test]
fn guide_identifies_accessibility_and_input_monitoring_independently() {
    let mut h = Harness::with_gate(Some(Permission::GlobalInput));
    let state = |step, permission| GuideState {
        dismissed: false,
        service_channel: None,
        steps: vec![GuideStep::Accessibility, GuideStep::InputMonitoring],
        done: vec![],
        step: Some(step),
        name: String::new(),
        pending: false,
        action: GuideAction::Authorize(permission),
    };
    h.core
        .guide
        .replace(state(GuideStep::Accessibility, Permission::DocumentAccess));
    h.event(EventPayload::Changed(Feature::Lifecycle));
    h.see("settings.permissions.accLabel");
    assert!(!h.visible("desktopGuide.inputMonitoringTitle"));
    h.host(openless_desktop_views::HostEvent::Reactivated);
    h.core
        .guide
        .replace(state(GuideStep::InputMonitoring, Permission::GlobalInput));
    h.event(EventPayload::Changed(Feature::Lifecycle));
    h.see("desktopGuide.inputMonitoringTitle");
    assert!(!h.visible("settings.permissions.accLabel"));
    h.click("desktopGuide.openPermissions");
    h.expect(|c| matches!(c, Command::Lifecycle(LifecycleCommand::AdvanceOnboarding)));
}

#[test]
fn tutorial_controls_keep_audio_muted_until_requested_and_stop_on_navigation() {
    let mut h = Harness::open();
    let mut guide = h.core.guide.get();
    guide.step = Some(GuideStep::TutorialShortcut);
    guide.steps = vec![GuideStep::TutorialShortcut, GuideStep::TutorialAdvanced];
    guide.action = GuideAction::Continue;
    h.core.guide.replace(guide.clone());
    h.event(EventPayload::Changed(Feature::Lifecycle));
    h.see("desktopGuide.unmute");
    h.see("desktopGuide.expand");
    use openless_desktop_ui_kit::MediaState;
    let title = "desktopGuide.tutorialShortcutBody";
    let player = h.tutorial_state(title, MediaState::Failed);
    h.see("emptyStates.failed.videoTitle");
    h.click("emptyStates.tryAgain");
    let progress = MediaState::Progress {
        position_ms: 0,
        duration_ms: 12000,
    };
    h.tutorial_state(title, progress);
    assert!(
        !h.effects()
            .iter()
            .any(|e| matches!(e, Effect::PlayTutorial { .. }))
    );
    h.click("desktopGuide.expand");
    h.see("common.close");
    assert_eq!(h.tutorial_state(title, progress), player);
    h.input(Input::Key(Key::Escape));
    h.see("desktopGuide.expand");
    h.click("desktopGuide.expand");
    h.see("desktopGuide.collapse");
    h.click("desktopGuide.unmute");
    h.see("desktopGuide.mute");
    h.tutorial_seek(0.5);
    assert!(matches!(
        h.effects().last(),
        Some(Effect::PlayTutorial {
            position_ms: 6000,
            ..
        })
    ));
    h.click("desktopGuide.pause");
    h.expect_tutorial_stop();
    h.click("desktopGuide.play");
    guide.step = Some(GuideStep::TutorialAdvanced);
    h.core.guide.replace(guide);
    h.event(EventPayload::Changed(Feature::Lifecycle));
    h.see("desktopGuide.unmute");
    assert!(!h.visible("desktopGuide.tutorialAdvancedSelection uiRefinement.unassigned"));
    h.see("modal.sections.helpCenter");
    h.expect_tutorial_stop();
}

#[test]
fn mac_app_access_labels_and_hints_follow_the_host_in_all_permission_surfaces() {
    for (scoped, label, hint, wrong_label, wrong_hint) in [
        (
            false,
            "settings.permissions.accLabel",
            "desktopGuide.accessibilityHint",
            "desktop.appAccessLabel",
            "desktop.appAccessHint",
        ),
        (
            true,
            "desktop.appAccessLabel",
            "desktop.appAccessHint",
            "settings.permissions.accLabel",
            "desktopGuide.accessibilityHint",
        ),
    ] {
        let mut h = Harness::open();
        h.app_access(scoped);
        h.see(label);
        assert!(!h.visible(wrong_label));
        assert!(
            h.tooltip(label)
                .is_some_and(|s| s.contains(hint) && !s.contains(wrong_hint))
        );
        h.click("shell.footer.settings");
        h.click("modal.sections.privacy");
        h.see(label);
        assert!(
            h.tooltip(label)
                .is_some_and(|s| s.contains(hint) && !s.contains(wrong_hint))
        );
        assert!(!h.visible(wrong_label));
        let mut state = h.core.guide.get();
        state.steps = vec![GuideStep::Accessibility];
        state.step = Some(GuideStep::Accessibility);
        state.action = GuideAction::Authorize(Permission::DocumentAccess);
        h.core.guide.replace(state);
        h.event(EventPayload::Changed(Feature::Lifecycle));
        h.see(label);
        h.see(hint);
        assert!(!h.visible(wrong_label));
        assert!(!h.visible(wrong_hint));
        if scoped {
            assert!(!h.visible("desktopGuide.accessibilityBody"));
        }
        assert!(!h.submitted(|c| matches!(
            c,
            Command::Lifecycle(
                LifecycleCommand::RequestPermission(_) | LifecycleCommand::AdvanceOnboarding
            )
        )));
    }
}
