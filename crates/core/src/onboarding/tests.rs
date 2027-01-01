use super::*;
use crate::shared_types::{CredentialsStatus, PipelineMode, UserPreferences};
use DesktopPlatform::{Linux, MacOs, Windows};
use GuideStep::*;
use Permission::{Denied, Granted, NoDevice, Restricted, Unknown, Unsupported};

fn tutorial() -> Tutorial {
    Tutorial {
        id: "desktop-guide".into(),
        revision: 1,
        max_app_version: Some("2.0.3-Beta.4".into()),
    }
}

fn recovery(step: GuideStep, finished: bool) -> GuideSession {
    GuideSession {
        progress: Progress {
            step,
            ..Progress::default()
        },
        mode: GuideMode::Recovery { finished },
    }
}

#[test]
fn saved_answers_keep_only_supported_steps_and_values() {
    let input = json!({
        "version":1, "step": "features", "name": "界".repeat(41),
        "answers": {"shortcut":"later", "welcome":"done","unknown":"done","microphone":"maybe"}
    });
    let progress = serde_json::from_value::<Progress>(input)
        .unwrap()
        .sanitize()
        .unwrap();
    assert_eq!(progress.step, TutorialShortcut);
    assert_eq!(progress.name, "界".repeat(40));
    assert_eq!(progress.answers.len(), 2);
    assert_eq!(progress.answers["shortcut"], "later");
    for bad in [json!({"version":2}), json!({"step":"obsolete"})] {
        assert!(serde_json::from_value::<Progress>(bad)
            .ok()
            .and_then(Progress::sanitize)
            .is_none());
    }
    for step in GuideStep::ALL {
        assert_eq!(serde_json::to_value(step).unwrap(), step.id());
    }
}

#[test]
fn tutorial_is_gated_by_desktop_version_and_saved_revision() {
    let data = json!({"finished":true});
    for (version, due) in [
        ("2.0.3-Beta.4", true),
        ("2.0.3", false),
        ("2.0.5-Beta.5", false),
        ("?", false),
    ] {
        assert_eq!(
            Startup::from_document(data.clone(), &tutorial(), version).needs_guide(true, MacOs),
            due
        );
    }
    let saved = json!({"finished":true, "tutorials":{"desktop-guide":{"revision":1}}});
    assert!(!Startup::from_document(saved, &tutorial(), "2.0.3-Beta.4").needs_guide(true, MacOs));
}

fn guide_directory() -> crate::testing::TestDataDir {
    openless_adapters_storage::filesystem::install();
    let dir = crate::testing::TestDataDir::new("autostart-guide");
    crate::fs_ops::create_dir_all(dir.path()).unwrap();
    dir
}

#[test]
fn autostart_preserves_an_unreadable_guide() {
    let dir = guide_directory();
    let path = dir.path().join("desktop-onboarding.json");
    for saved in ["{", "[]", "null", r#"{"tutorials":false}"#] {
        crate::fs_ops::write(&path, saved).unwrap();
        assert!(initialize_autostart(dir.path(), || panic!("invalid guide")).is_err());
        assert_eq!(crate::fs_ops::read_to_string(&path).unwrap(), saved);
    }
}

#[test]
fn autostart_merges_progress_saved_during_the_os_call_and_only_attempts_once() {
    let dir = guide_directory();
    let root = dir.path();
    update_onboarding(root, |data| data["future"] = json!({"revision": 8})).unwrap();
    let attempt = initialize_autostart(root, || {
        update_onboarding(root, |data| data["finished"] = true.into())?;
        anyhow::bail!("OS declined")
    });
    assert!(attempt.is_err());
    initialize_autostart(root, || panic!("repeated OS request")).unwrap();
    assert_eq!(
        read_state(root).unwrap(),
        json!({"future":{"revision":8},"finished":true,"autostartInitialized":true})
    );
}

#[test]
fn skip_and_reopen_preserve_shared_document_and_distinguish_silent_start() {
    let dir = crate::testing::TestDataDir::new("guide");
    let root = dir.path();
    let core = OpenLessBackend::new(
        crate::BackendConfig {
            data_dir: root.to_owned(),
            ..Default::default()
        },
        crate::BackendDependencies::unsupported(),
    )
    .unwrap();
    initialize_autostart(root, || Ok(())).unwrap();
    let mut session = GuideSession::default();
    let prefs = UserPreferences::default();
    session.set_name("  Ada  ");
    session
        .navigate(GuideMove::Done, MacOs, &prefs)
        .unwrap()
        .publish(&core, &tutorial(), "2.0.5-Beta.5")
        .unwrap();
    let saved = read_state(root).unwrap();
    assert_eq!(saved["guideProgress"]["step"], "microphone");
    assert_eq!(saved["guideProgress"]["name"], "Ada");
    assert!(!onboarding_complete(root));
    assert!(core.startup_guide_fallback(true).is_none());
    assert!(core.startup_guide_fallback(false).is_some());
    session
        .leave(false)
        .unwrap()
        .publish(&core, &tutorial(), "2.0.5-Beta.5")
        .unwrap();
    assert!(onboarding_complete(root));
    let saved = read_state(root).unwrap();
    assert_eq!(saved["finished"], false);
    assert_eq!(saved["dismissed"], true);
    assert_eq!(saved["autostartInitialized"], true);
    assert!(saved["tutorials"].is_null());
    assert!(GuideSession::reopened().leave(false).is_none());
    GuideSession::reopened()
        .leave(true)
        .unwrap()
        .publish(&core, &tutorial(), "2.0.5-Beta.5")
        .unwrap();
    let saved = read_state(root).unwrap();
    assert_eq!(
        saved["tutorials"]["desktop-guide"]["appVersion"],
        "2.0.5-Beta.5"
    );
    assert_eq!(saved["finished"], true);
    assert_eq!(saved["dismissed"], false);
}

#[test]
fn startup_guide_gate_defers_first_run_and_dialog_blocked_recovery() {
    let mut fresh = Startup::default();
    assert!(fresh.needs_permission_gate(false, true));
    assert!(fresh.needs_guide(false, MacOs));
    assert!(!fresh.reconcile_live_permissions(false, MacOs, Some(Granted), Some(Granted)));
    assert!(matches!(
        fresh.route(false, MacOs, false),
        StartupAction::Defer {
            platform_ready: false,
            ..
        }
    ));
    let dismissed = Startup {
        dismissed: true,
        ..Startup::default()
    };
    assert!(!dismissed.needs_permission_gate(false, true));
    assert!(!dismissed.needs_guide(false, MacOs));
    let onboarded = Startup {
        finished: true,
        tutorial: true,
        permissions: Some(PermissionSnapshot {
            microphone: Granted,
            accessibility: Granted,
        }),
        ..Startup::default()
    };
    assert!(!onboarded.needs_permission_gate(true, true));
    assert!(onboarded.needs_guide(true, MacOs));
    let StartupAction::Defer {
        mut startup,
        platform_ready: true,
    } = onboarded.route(true, MacOs, false)
    else {
        panic!("tutorial should not block platform startup")
    };
    startup.tutorial = false;
    startup.permissions.as_mut().unwrap().microphone = Denied;
    assert!(startup.needs_permission_gate(true, true));
    assert!(startup.reconcile_live_permissions(true, MacOs, Some(Granted), Some(Granted)));
    assert_eq!(startup.permissions.as_ref().unwrap().microphone, Granted);
    assert!(!startup.needs_permission_gate(true, true));
    assert!(!startup.needs_guide(true, MacOs));
}

#[test]
fn permission_recovery_precedes_tutorial_and_is_platform_sensitive() {
    for (platform, expected) in [
        (MacOs, Accessibility),
        (Linux, Microphone),
        (Windows, Shortcut),
    ] {
        let startup = Startup {
            finished: true,
            tutorial: true,
            hotkey_failed: platform == Windows,
            permissions: Some(PermissionSnapshot {
                microphone: Denied,
                accessibility: Denied,
            }),
            ..Startup::default()
        };
        let StartupAction::Open(session) = startup.route(true, platform, true) else {
            panic!("missing guide")
        };
        assert_eq!(session.step(), expected);
        assert_eq!(session.recovering(), platform != Windows);
    }
}

#[test]
fn grant_does_not_skip_the_permission_steps() {
    let mut session = GuideSession::default();
    for step in [Welcome, Microphone, Accessibility] {
        session.progress.step = step;
        assert!(session.waits_for_access(MacOs, Some(Granted)));
    }
    session.progress.step = Shortcut;
    assert!(session.waits_for_access(MacOs, None));
    assert!(session.waits_for_access(MacOs, Some(Denied)));
    assert!(!session.waits_for_access(MacOs, Some(Granted)));
}

#[test]
fn transient_permission_recovery_releases_onboarded_users_and_unblocks_platform_start() {
    for step in [Accessibility, Microphone] {
        assert!(!recovery(step, true).waits_for_access(MacOs, Some(Granted)));
    }
    assert!(recovery(Accessibility, true).waits_for_access(MacOs, Some(Denied)));
    assert!(!recovery(Microphone, true).waits_for_access(Linux, Some(Unsupported)));
    let denied_mic = PermissionSnapshot {
        microphone: Denied,
        accessibility: Granted,
    };
    let denied_access = PermissionSnapshot {
        microphone: Granted,
        accessibility: Restricted,
    };
    assert!(needs_startup_recheck(&denied_mic, true));
    assert!(needs_startup_recheck(&denied_access, true));
    assert!(!needs_startup_recheck(&denied_access, false));
    assert!(!needs_startup_recheck(
        &PermissionSnapshot {
            microphone: Unknown,
            accessibility: Granted
        },
        true
    ));

    let mut session = recovery(Accessibility, true);
    assert_eq!(
        session.recover(MacOs, Some(Granted), Some(Granted), true),
        RecoveryAction::Defer
    );
    assert_eq!(
        session.recover(MacOs, Some(Granted), Some(Granted), false),
        RecoveryAction::Exit
    );
    assert_eq!(
        session.recover(MacOs, Some(Granted), Some(Denied), false),
        RecoveryAction::Moved
    );
    assert_eq!(session.step(), Microphone);
    assert_eq!(
        session.recover(MacOs, Some(Granted), Some(Unknown), false),
        RecoveryAction::Exit
    );
    assert_eq!(
        recovery(Microphone, false).recover(MacOs, Some(Granted), Some(Unknown), false),
        RecoveryAction::Stay
    );
    assert_eq!(
        session.recover(Linux, Some(Denied), Some(NoDevice), false),
        RecoveryAction::Exit
    );
}

#[test]
fn deferred_platform_start_gates_on_guide_check_not_data_snapshot() {
    assert!(!can_start_deferred_platform(false, true, false));
    assert!(!can_start_deferred_platform(true, false, false));
    assert!(!can_start_deferred_platform(true, true, true));
    assert!(can_start_deferred_platform(true, true, false));
}

#[test]
fn navigation_tracks_answers_and_follows_active_pipeline() {
    let mut session = GuideSession::default();
    let mut prefs = UserPreferences::default();
    assert!(!session.steps(Windows, &prefs).contains(&Accessibility));
    assert!(session.steps(MacOs, &prefs).contains(&Accessibility));
    assert!(session.steps(Linux, &prefs).contains(&Polish));
    session
        .navigate(GuideMove::Jump(Recognition), Linux, &prefs)
        .unwrap();
    session.navigate(GuideMove::Later, Linux, &prefs).unwrap();
    assert!(session.has_pending());
    assert_eq!(session.step(), Polish);
    prefs.multimodal_pipeline_enabled = true;
    prefs.pipeline_mode = PipelineMode::Multimodal;
    session.resume(Linux, &prefs);
    assert_eq!(session.step(), Recognition);
    assert!(session
        .navigate(GuideMove::Jump(Polish), Linux, &prefs)
        .is_none());
    assert_eq!(
        session.step().action(&prefs, None, None),
        Some(GuideAction::Check(SetupService::Omni))
    );
    session.navigate(GuideMove::Done, Linux, &prefs).unwrap();
    assert_eq!(session.step(), Shortcut);
    assert!(session.done(Recognition));
    assert!(!session.has_pending());
    assert_eq!(Microphone.action(&prefs, Some(NoDevice), None), None);
    assert_eq!(
        Microphone.action(&prefs, Some(Denied), None),
        Some(GuideAction::Authorize(
            crate::permissions::PermissionTarget::Microphone
        ))
    );
    prefs.pipeline_mode = PipelineMode::Deepseek;
    assert_eq!(Mode.action(&prefs, None, None), None);
}

#[test]
fn configured_provider_id_uses_real_credentials_status() {
    let status = CredentialsStatus {
        active_asr_provider: "volcengine".into(),
        active_llm_provider: "deepseek".into(),
        pipeline_mode: PipelineMode::Traditional,
        asr_configured: true,
        llm_configured: false,
        omni_configured: false,
        volcengine_configured: true,
        ark_configured: false,
    };
    assert_eq!(
        SetupService::Asr.configured_provider(&status),
        Some("volcengine")
    );
    assert_eq!(SetupService::Omni.configured_provider(&status), None);
    assert_eq!(SetupService::Polish.configured_provider(&status), None);
}

#[tokio::test(start_paused = true)]
async fn passive_startup_verifies_a_transient_denial_without_prompting_or_scanning() {
    use crate::{
        BackendConfig, BackendDependencies, BackendError, HotkeyStatus, MicrophoneDevice,
        PlatformApi, PlatformCapabilities,
    };
    use futures_util::future::BoxFuture;
    use std::sync::{Arc, Mutex};

    struct StartupPlatform(Mutex<std::vec::IntoIter<Permission>>);
    impl PlatformApi for StartupPlatform {
        fn capabilities(&self) -> BoxFuture<'static, Result<PlatformCapabilities, BackendError>> {
            panic!("unexpected capability scan")
        }
        fn microphone_devices(
            &self,
        ) -> BoxFuture<'static, Result<Vec<MicrophoneDevice>, BackendError>> {
            panic!("a denied microphone must not be scanned")
        }
        fn request_permission(
            &self,
            _: crate::permissions::PermissionTarget,
        ) -> BoxFuture<'static, Result<PermissionSnapshot, BackendError>> {
            panic!("passive checks must not request permission")
        }
        fn permission_snapshot(
            &self,
        ) -> BoxFuture<'static, Result<PermissionSnapshot, BackendError>> {
            let microphone = self
                .0
                .lock()
                .unwrap()
                .next()
                .expect("unexpected permission query");
            Box::pin(async move {
                Ok(PermissionSnapshot {
                    microphone,
                    accessibility: Granted,
                })
            })
        }
        fn hotkey_status(&self) -> BoxFuture<'static, Result<HotkeyStatus, BackendError>> {
            panic!("macOS startup should not query the hotkey adapter")
        }
    }

    static RELEASE: std::sync::LazyLock<Tutorial> = std::sync::LazyLock::new(tutorial);
    let dir = crate::testing::TestDataDir::new("guide-startup");
    let root = dir.path();
    crate::fs_ops::create_dir_all(root).unwrap();
    update_onboarding(root, |v| v["finished"] = true.into()).unwrap();
    let config = BackendConfig {
        data_dir: root.to_owned(),
        cache_dir: root.join("cache"),
        ..BackendConfig::default()
    };
    let mut deps = BackendDependencies::unsupported();
    deps.services.platform = Arc::new(StartupPlatform(Mutex::new(
        vec![Denied, Granted, Restricted].into_iter(),
    )));
    let core = OpenLessBackend::new(config, deps).unwrap();
    let startup = core
        .startup_guide(&RELEASE, "2.0.5-Beta.5", true, MacOs)
        .await
        .unwrap();
    assert_eq!(startup.permissions.as_ref().unwrap().microphone, Granted);
    assert!(matches!(
        startup.route(true, MacOs, true),
        StartupAction::Proceed
    ));
    let (permission, devices) = core.scan_microphones(MacOs, Some(Denied)).await.unwrap();
    assert_eq!(permission, Denied);
    assert!(devices.is_empty());
    let (permission, devices) = core.scan_microphones(MacOs, None).await.unwrap();
    assert_eq!(permission, Restricted);
    assert!(devices.is_empty());
}

#[test]
fn autostart_requires_room_to_record_the_attempt_before_calling_the_os() {
    let dir = guide_directory();
    let root = dir.path();
    let payload = json!({"future": "x".repeat(1024 * 1024 - 32)});
    let bytes = serde_json::to_vec_pretty(&payload).unwrap();
    crate::fs_ops::write(root.join("desktop-onboarding.json"), &bytes).unwrap();
    assert_eq!(read_state(root).unwrap(), payload);
    assert!(initialize_autostart(root, || panic!("guide cannot record another field")).is_err());
    assert_eq!(read_state(root).unwrap(), payload);
}
