use super::*;
use crate::shared_types::{HotkeyMode, ShortcutBinding};
use std::time::{Duration, Instant};
use DictationHotkeyEdge::{Combined, Pressed, Released};

fn configure(backend: &OpenLessBackend, mode: HotkeyMode) {
    let mut prefs = backend.get_preferences();
    prefs.hotkey.mode = mode;
    prefs.dictation_hotkey = ShortcutBinding {
        primary: "F11".into(),
        modifiers: vec!["ctrl".into()],
    };
    backend
        .update_settings(
            prefs,
            crate::SettingsUpdateOptions::STRICT,
            &crate::NoopSettingsRuntime,
        )
        .unwrap();
}

#[tokio::test]
async fn a_lost_toggle_keyup_never_discards_the_recording_on_the_next_press() {
    let (core, _) = backend();
    configure(&core, HotkeyMode::Toggle);
    core.start().await.unwrap();
    let at = Instant::now();
    let down = core
        .dispatch_dictation_hotkey_edge(Pressed { press_id: 1, at })
        .await
        .unwrap();
    let CliDispatchOutcome::DictationStarted(id) = down else {
        panic!("first toggle did not start")
    };
    let at = at + Duration::from_secs(1);
    // A stale X11 grab, listener switch or interrupted registration closes
    // the missing physical gesture before the next key-down.
    for edge in [Combined { press_id: 1, at }, Released { press_id: 1, at }] {
        assert_eq!(
            core.dispatch_dictation_hotkey_edge(edge).await.unwrap(),
            CliDispatchOutcome::Noop
        );
        assert_eq!(core.snapshot().dictation.session_id, Some(id));
    }
    let stop = core
        .dispatch_dictation_hotkey_edge(Pressed { press_id: 2, at })
        .await
        .unwrap();
    assert!(matches!(stop, CliDispatchOutcome::DictationCompleted(_)));
    assert_eq!(core.snapshot().dictation.phase, DictationPhase::Idle);
}

#[tokio::test]
async fn holding_through_a_settings_change_preserves_the_original_release_rule() {
    for mode in [HotkeyMode::Hold, HotkeyMode::Auto] {
        let (core, _) = backend();
        configure(&core, mode);
        core.start().await.unwrap();
        let at = Instant::now();
        let down = core
            .dispatch_dictation_hotkey_edge(Pressed { press_id: 1, at })
            .await
            .unwrap();
        assert!(matches!(down, CliDispatchOutcome::DictationStarted(_)));
        configure(&core, HotkeyMode::Toggle);
        let up = core
            .dispatch_dictation_hotkey_edge(Released {
                press_id: 1,
                at: at + Duration::from_secs(1),
            })
            .await
            .unwrap();
        assert!(matches!(up, CliDispatchOutcome::DictationCompleted(_)));
        assert_eq!(core.snapshot().dictation.phase, DictationPhase::Idle);
    }
}

#[tokio::test]
async fn cancelled_hold_cannot_reach_a_later_cli_session() {
    for companion in [true, false] {
        let (core, _) = backend();
        configure(&core, HotkeyMode::Hold);
        core.start().await.unwrap();
        let at = Instant::now();
        core.dispatch_dictation_hotkey_edge(Pressed { press_id: 4, at })
            .await
            .unwrap();
        core.cancel_dictation(None).await.unwrap();
        let successor = core.start_dictation().await.unwrap();
        let edge = if companion {
            Combined { press_id: 4, at }
        } else {
            Released { press_id: 4, at }
        };
        assert_eq!(
            core.dispatch_dictation_hotkey_edge(edge).await.unwrap(),
            CliDispatchOutcome::Noop
        );
        assert_eq!(core.snapshot().dictation.session_id, Some(successor));
        core.cancel_dictation(Some(successor)).await.unwrap();
    }
}

#[tokio::test]
async fn an_unrelated_rebind_preserves_early_interrupts_for_a_queued_press() {
    for companion in [false, true] {
        let (test, _) = backend();
        let core = Arc::new(test.backend);
        configure(&core, HotkeyMode::Hold);
        core.start().await.unwrap();
        let gate = core.hotkey_dispatch_gate.lock().await;
        let at = Instant::now();
        let pending =
            core.submit_dictation_hotkey_edge(Pressed { press_id: 11, at }, Default::default());
        let early = if companion {
            Combined { press_id: 11, at }
        } else {
            Released { press_id: 11, at }
        };
        core.dispatch_dictation_hotkey_edge(early).await.unwrap();
        let mut settings = core.get_preferences();
        settings.open_app_hotkey = Some(ShortcutBinding {
            primary: "F10".into(),
            modifiers: vec!["ctrl".into()],
        });
        core.update_settings(
            settings,
            crate::SettingsUpdateOptions::STRICT,
            &crate::NoopSettingsRuntime,
        )
        .unwrap();
        drop(gate);
        assert_eq!(pending.await.unwrap(), CliDispatchOutcome::Noop);
        assert_eq!(core.snapshot().dictation.phase, DictationPhase::Idle);
    }
}

#[tokio::test]
async fn a_new_modifier_tap_cannot_replace_the_original_held_owner() {
    for mode in [HotkeyMode::Hold, HotkeyMode::Auto] {
        let (core, _) = backend();
        configure(&core, mode);
        core.start().await.unwrap();
        let at = Instant::now();
        core.dispatch_dictation_hotkey_edge(Pressed { press_id: 1, at })
            .await
            .unwrap();
        let mut prefs = core.get_preferences();
        prefs.hotkey.mode = HotkeyMode::Toggle;
        prefs.dictation_hotkey = ShortcutBinding {
            primary: "LeftOption".into(),
            modifiers: vec![],
        };
        core.set_preferences(prefs).unwrap();
        let at = at + Duration::from_secs(1);
        for edge in [
            Pressed { press_id: 2, at },
            Combined { press_id: 2, at },
            Released { press_id: 2, at },
        ] {
            assert_eq!(
                core.dispatch_dictation_hotkey_edge(edge).await.unwrap(),
                CliDispatchOutcome::Noop
            );
        }
        let result = core
            .dispatch_dictation_hotkey_edge(Released { press_id: 1, at })
            .await
            .unwrap();
        assert!(matches!(result, CliDispatchOutcome::DictationCompleted(_)));
    }
}

#[tokio::test]
async fn queued_down_from_a_retired_binding_is_discarded() {
    let (test, _) = backend();
    let core = Arc::new(test.backend);
    configure(&core, HotkeyMode::Hold);
    core.start().await.unwrap();
    let gate = core.hotkey_dispatch_gate.lock().await;
    let pending = core.submit_dictation_hotkey_edge(
        Pressed {
            press_id: 1,
            at: Instant::now(),
        },
        Default::default(),
    );
    configure(&core, HotkeyMode::Toggle);
    drop(gate);
    assert_eq!(pending.await.unwrap(), CliDispatchOutcome::Noop);
    assert_eq!(core.snapshot().dictation.phase, DictationPhase::Idle);
}

#[tokio::test]
async fn a_blocked_foreground_query_does_not_hold_the_receiver_or_allow_late_feedback() {
    struct SlowFocus {
        entered: Arc<tokio::sync::Notify>,
        resume: Mutex<std::sync::mpsc::Receiver<()>>,
    }
    impl TextInserter for SlowFocus {
        fn capture_target_for_session(
            &self,
            _: SessionId,
        ) -> Option<crate::ports::CapturedTextTarget> {
            self.entered.notify_one();
            self.resume
                .lock()
                .unwrap()
                .recv_timeout(Duration::from_secs(5))
                .expect("blocked receiver");
            None
        }
        fn begin(
            &self,
            id: SessionId,
            context: Arc<DictationContext>,
        ) -> BoxFuture<'static, Result<Arc<dyn TextInsertionSession>, BackendError>> {
            FakeInserter.begin(id, context)
        }
    }
    let (mut test, host) = backend();
    let entered = Arc::new(tokio::sync::Notify::new());
    let (resume, rx) = std::sync::mpsc::channel();
    test.backend.deps.text_inserter = Arc::new(SlowFocus {
        entered: entered.clone(),
        resume: Mutex::new(rx),
    });
    let core = Arc::new(test.backend);
    configure(&core, HotkeyMode::Hold);
    core.start().await.unwrap();
    let at = Instant::now();
    let start = tokio::spawn(
        core.submit_dictation_hotkey_edge(Pressed { press_id: 5, at }, Default::default()),
    );
    tokio::time::timeout(Duration::from_secs(2), entered.notified())
        .await
        .unwrap();
    assert_eq!(core.snapshot().dictation.phase, DictationPhase::Starting);
    assert!(core.hotkey.try_lock().is_ok());
    assert!(core.hotkey_dispatch_gate.try_lock().is_ok());
    let cancel =
        core.submit_dictation_hotkey_edge(Combined { press_id: 5, at }, Default::default());
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(2), cancel)
            .await
            .unwrap()
            .unwrap(),
        CliDispatchOutcome::DictationCancelled
    );
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(2), start)
            .await
            .unwrap()
            .unwrap()
            .unwrap_err()
            .code,
        BackendErrorCode::Cancelled
    );
    assert_eq!(core.snapshot().dictation.phase, DictationPhase::Idle);
    assert!(!host
        .0
        .lock()
        .unwrap()
        .iter()
        .any(|action| matches!(action, HostAction::ShowDictationFeedback)));
    // A blocked platform query must no longer pin the next voice session.
    let next = core
        .start_dictation_with_options(DictationStartOptions {
            insert_text: false,
            ..Default::default()
        })
        .await
        .unwrap();
    resume.send(()).unwrap();
    assert_eq!(core.snapshot().dictation.session_id, Some(next));
    core.cancel_dictation(Some(next)).await.unwrap();
}

#[tokio::test]
async fn modifier_chord_companion_does_not_start_dictation_engine() {
    for mode in [
        crate::shared_types::HotkeyMode::Hold,
        crate::shared_types::HotkeyMode::Auto,
        crate::shared_types::HotkeyMode::Toggle,
    ] {
        let data_dir = TestDataDir::new("modifier-chord-companion");
        let engine = crate::testing::FixtureDictationEngine::successful("raw", "polished");
        let backend =
            backend_with_dictation_engine(data_dir.path().to_path_buf(), Arc::new(engine.clone()));
        backend.start().await.unwrap();
        let mut preferences = backend.get_preferences();
        preferences.hotkey.mode = mode;
        preferences.dictation_hotkey = crate::shared_types::ShortcutBinding {
            primary: "ModifierChord".into(),
            modifiers: vec!["ctrl-left".into(), "cmd-left".into()],
        };
        backend.set_preferences(preferences).unwrap();

        let backend = Arc::new(backend);
        let at = std::time::Instant::now();
        let press = backend.submit_dictation_hotkey_edge(
            DictationHotkeyEdge::Pressed { press_id: 1, at },
            Default::default(),
        );
        assert_eq!(backend.snapshot().dictation.phase, DictationPhase::Idle);
        assert!(engine.actions().is_empty());
        assert_eq!(
            backend
                .dispatch_dictation_hotkey_edge(DictationHotkeyEdge::Combined {
                    press_id: 1,
                    at: at + std::time::Duration::from_millis(1),
                })
                .await
                .unwrap(),
            CliDispatchOutcome::Noop
        );
        assert_eq!(press.await.unwrap(), CliDispatchOutcome::Noop);
        assert!(engine.actions().is_empty());

        // A later chord without a companion remains a working trigger.
        let at = at + std::time::Duration::from_secs(1);
        let down = backend
            .dispatch_dictation_hotkey_edge(DictationHotkeyEdge::Pressed { press_id: 2, at })
            .await
            .unwrap();
        if mode == crate::shared_types::HotkeyMode::Toggle {
            assert_eq!(down, CliDispatchOutcome::Noop);
            assert!(engine.actions().is_empty());
            assert!(matches!(
                backend
                    .dispatch_dictation_hotkey_edge(DictationHotkeyEdge::Released {
                        press_id: 2,
                        at
                    })
                    .await
                    .unwrap(),
                CliDispatchOutcome::DictationStarted(_)
            ));
        } else {
            assert!(matches!(down, CliDispatchOutcome::DictationStarted(_)));
        }
        backend.cancel_dictation(None).await.unwrap();
    }
}

#[tokio::test]
async fn hotkey_combined_edge_cancels_the_same_generation_during_start_await() {
    let entered = Arc::new(tokio::sync::Notify::new());
    let release = Arc::new(tokio::sync::Notify::new());
    let data_dir = TestDataDir::new("hotkey-combined-during-start");
    let backend = Arc::new(backend_with_dictation_engine(
        data_dir.path().to_path_buf(),
        Arc::new(BlockingStartEngine {
            entered: Arc::clone(&entered),
            release: Arc::clone(&release),
        }),
    ));
    backend.start().await.unwrap();
    let mut preferences = backend.get_preferences();
    preferences.hotkey.mode = crate::shared_types::HotkeyMode::Hold;
    // An explicit combo has no modifier-only ambiguity, so this test
    // isolates the start/Combined race instead of waiting for grace.
    preferences.dictation_hotkey = crate::shared_types::ShortcutBinding {
        primary: "F9".into(),
        modifiers: vec!["ctrl".into()],
    };
    backend.set_preferences(preferences).unwrap();

    let pressed_at = std::time::Instant::now();
    let starting_backend = Arc::clone(&backend);
    let start_task = tokio::spawn(async move {
        starting_backend
            .dispatch_dictation_hotkey_edge(DictationHotkeyEdge::Pressed {
                press_id: 41,
                at: pressed_at,
            })
            .await
    });
    entered.notified().await;

    // Combined bypasses the serialized Pressed/Released gate. The stable
    // press id lets it cancel only the session opened by this physical key.
    assert_eq!(
        backend
            .dispatch_dictation_hotkey_edge(DictationHotkeyEdge::Combined {
                press_id: 41,
                at: pressed_at + std::time::Duration::from_millis(1),
            })
            .await
            .unwrap(),
        CliDispatchOutcome::DictationCancelled
    );
    release.notify_one();
    assert_eq!(
        start_task.await.unwrap().unwrap_err().code,
        BackendErrorCode::Cancelled
    );
    assert_eq!(backend.snapshot().dictation.phase, DictationPhase::Idle);
}

#[tokio::test]
async fn shared_hotkey_edges_own_hold_auto_and_combo_abort_semantics() {
    let (backend, _) = backend();
    backend.start().await.unwrap();

    let mut preferences = backend.get_preferences();
    preferences.hotkey.mode = crate::shared_types::HotkeyMode::Hold;
    backend.set_preferences(preferences).unwrap();
    let pressed_at = std::time::Instant::now();
    assert!(matches!(
        backend
            .dispatch_dictation_hotkey_edge(DictationHotkeyEdge::Pressed {
                press_id: 1,
                at: pressed_at,
            })
            .await
            .unwrap(),
        CliDispatchOutcome::DictationStarted(_)
    ));
    assert!(matches!(
        backend
            .dispatch_dictation_hotkey_edge(DictationHotkeyEdge::Released {
                press_id: 1,
                at: pressed_at + std::time::Duration::from_millis(50),
            })
            .await
            .unwrap(),
        CliDispatchOutcome::DictationCompleted(_)
    ));

    let mut preferences = backend.get_preferences();
    preferences.hotkey.mode = crate::shared_types::HotkeyMode::Auto;
    backend.set_preferences(preferences).unwrap();
    let short_press = std::time::Instant::now() + std::time::Duration::from_secs(1);
    backend
        .dispatch_dictation_hotkey_edge(DictationHotkeyEdge::Pressed {
            press_id: 2,
            at: short_press,
        })
        .await
        .unwrap();
    assert_eq!(
        backend
            .dispatch_dictation_hotkey_edge(DictationHotkeyEdge::Released {
                press_id: 2,
                at: short_press + std::time::Duration::from_millis(100),
            })
            .await
            .unwrap(),
        CliDispatchOutcome::Noop
    );
    assert_eq!(
        backend.snapshot().dictation.phase,
        DictationPhase::Recording
    );
    assert!(matches!(
        backend
            .dispatch_dictation_hotkey_edge(DictationHotkeyEdge::Pressed {
                press_id: 3,
                at: short_press + std::time::Duration::from_millis(500),
            })
            .await
            .unwrap(),
        CliDispatchOutcome::DictationCompleted(_)
    ));

    let long_press = short_press + std::time::Duration::from_secs(2);
    assert!(matches!(
        backend
            .dispatch_dictation_hotkey_edge(DictationHotkeyEdge::Pressed {
                press_id: 4,
                at: long_press,
            })
            .await
            .unwrap(),
        CliDispatchOutcome::DictationStarted(_)
    ));
    assert!(matches!(
        backend
            .dispatch_dictation_hotkey_edge(DictationHotkeyEdge::Released {
                press_id: 4,
                at: long_press + std::time::Duration::from_millis(500),
            })
            .await
            .unwrap(),
        CliDispatchOutcome::DictationCompleted(_)
    ));

    backend
        .dispatch_dictation_hotkey_edge(DictationHotkeyEdge::Pressed {
            press_id: 5,
            at: long_press + std::time::Duration::from_secs(2),
        })
        .await
        .unwrap();
    assert_eq!(
        backend
            .dispatch_dictation_hotkey_edge(DictationHotkeyEdge::Combined {
                press_id: 5,
                at: long_press + std::time::Duration::from_secs(2),
            })
            .await
            .unwrap(),
        CliDispatchOutcome::DictationCancelled
    );
    assert_eq!(backend.snapshot().dictation.phase, DictationPhase::Idle);
}

#[tokio::test]
async fn shared_toggle_hotkey_applies_stop_time_translation_options() {
    use crate::testing::FixtureEngineAction;

    let data_dir = std::env::temp_dir().join(format!(
        "openless-hotkey-stop-translation-{}",
        uuid::Uuid::new_v4().simple()
    ));
    let engine = crate::testing::FixtureDictationEngine::successful("raw", "translated");
    let backend = backend_with_dictation_engine(data_dir.clone(), Arc::new(engine.clone()));
    backend.start().await.unwrap();
    let mut preferences = backend.get_preferences();
    preferences.hotkey.mode = crate::shared_types::HotkeyMode::Toggle;
    preferences.dictation_hotkey = crate::shared_types::ShortcutBinding {
        primary: "F13".into(),
        modifiers: Vec::new(),
    };
    preferences.translation_target_language = "English".to_string();
    preferences.working_languages = vec!["简体中文".to_string()];
    backend.set_preferences(preferences).unwrap();

    let pressed_at = std::time::Instant::now();
    let session_id = match backend
        .dispatch_dictation_hotkey_edge(DictationHotkeyEdge::Pressed {
            press_id: 1,
            at: pressed_at,
        })
        .await
        .unwrap()
    {
        CliDispatchOutcome::DictationStarted(session_id) => session_id,
        other => panic!("unexpected start outcome: {other:?}"),
    };
    let outcome = backend
        .dispatch_dictation_hotkey_edge_with_session_options(
            DictationHotkeyEdge::Pressed {
                press_id: 2,
                at: pressed_at + std::time::Duration::from_secs(1),
            },
            DictationHotkeyDispatchOptions {
                start: DictationStartOptions::default(),
                stop: DictationStopOptions {
                    translation_requested: Some(true),
                    ..DictationStopOptions::default()
                },
            },
        )
        .await
        .unwrap();
    assert!(matches!(outcome, CliDispatchOutcome::DictationCompleted(_)));
    assert_eq!(
        engine.actions(),
        vec![
            FixtureEngineAction::Start(session_id),
            FixtureEngineAction::UpdateContext(session_id),
            FixtureEngineAction::Finish(session_id),
        ]
    );
    assert!(backend.list_history().unwrap()[0].translation_active);

    backend.shutdown().await.unwrap();
    let _ = crate::fs_ops::remove_dir_all(data_dir);
}

#[tokio::test]
async fn enter_to_finish_is_opt_in_toggle_only_and_preserves_legacy_preferences() {
    // Default preferences have both #1214 and #1321 off, and legacy JSON without
    // these fields deserializes with both off and delay=0.
    let legacy_json = r#"{"hotkey":{"trigger":"rightOption","mode":"toggle"}}"#;
    let legacy: UserPreferences = serde_json::from_str(legacy_json).unwrap();
    assert!(!legacy.enter_to_finish_recording);
    assert!(!legacy.auto_enter_after_insert);
    assert_eq!(legacy.auto_enter_after_insert_delay_ms, 0);

    let (core, _) = backend();
    configure(&core, HotkeyMode::Toggle);
    core.start().await.unwrap();

    // Default OFF: active Toggle recording must not expose an Enter finish target.
    let at = Instant::now();
    let CliDispatchOutcome::DictationStarted(session_id) = core
        .dispatch_dictation_hotkey_edge(Pressed { press_id: 1, at })
        .await
        .unwrap()
    else {
        panic!("toggle press did not start recording");
    };
    assert_eq!(core.dictation_enter_finish_target(), None);
    assert_eq!(
        core.finish_dictation_by_enter(session_id).await.unwrap(),
        CliDispatchOutcome::Noop
    );
    assert_eq!(core.snapshot().dictation.session_id, Some(session_id));

    // Esc cancel continues to work normally.
    core.cancel_dictation(Some(session_id)).await.unwrap();
    assert_eq!(core.snapshot().dictation.phase, DictationPhase::Idle);

    // Enable ONLY #1214 (keep #1321 off).
    let mut prefs = core.get_preferences();
    prefs.enter_to_finish_recording = true;
    prefs.auto_enter_after_insert = false;
    core.set_preferences(prefs).unwrap();

    // Idle phase never exposes an Enter finish target.
    assert_eq!(core.dictation_enter_finish_target(), None);

    // Toggle active recording exposes the exact active session and finishes via Enter.
    let CliDispatchOutcome::DictationStarted(toggle_id) = core
        .dispatch_dictation_hotkey_edge(Pressed {
            press_id: 2,
            at: at + Duration::from_secs(1),
        })
        .await
        .unwrap()
    else {
        panic!("toggle press did not start recording");
    };
    assert_eq!(core.dictation_enter_finish_target(), Some(toggle_id));
    // Stale session id is rejected safely without stopping the live session.
    assert_eq!(
        core.finish_dictation_by_enter(SessionId::new())
            .await
            .unwrap(),
        CliDispatchOutcome::Noop
    );
    assert_eq!(core.snapshot().dictation.session_id, Some(toggle_id));

    assert!(matches!(
        core.finish_dictation_by_enter(toggle_id).await.unwrap(),
        CliDispatchOutcome::DictationCompleted(_)
    ));
    assert_eq!(core.snapshot().dictation.phase, DictationPhase::Idle);
    assert_eq!(core.dictation_enter_finish_target(), None);

    // Original dictation hotkey still starts AND stops Toggle recording while #1214 is enabled.
    let CliDispatchOutcome::DictationStarted(hotkey_id) = core
        .dispatch_dictation_hotkey_edge(Pressed {
            press_id: 3,
            at: at + Duration::from_secs(2),
        })
        .await
        .unwrap()
    else {
        panic!("toggle press did not start recording");
    };
    assert_eq!(core.dictation_enter_finish_target(), Some(hotkey_id));
    assert!(matches!(
        core.dispatch_dictation_hotkey_edge(Pressed {
            press_id: 4,
            at: at + Duration::from_secs(3),
        })
        .await
        .unwrap(),
        CliDispatchOutcome::DictationCompleted(_)
    ));
    assert_eq!(core.snapshot().dictation.phase, DictationPhase::Idle);

    // Hold and Auto modes must NEVER expose Enter-to-finish.
    for mode in [HotkeyMode::Hold, HotkeyMode::Auto] {
        configure(&core, mode);
        let mut prefs = core.get_preferences();
        prefs.enter_to_finish_recording = true;
        core.set_preferences(prefs).unwrap();
        let CliDispatchOutcome::DictationStarted(id) = core
            .dispatch_dictation_hotkey_edge(Pressed {
                press_id: 10,
                at: Instant::now(),
            })
            .await
            .unwrap()
        else {
            panic!("mode {mode:?} did not start");
        };
        assert_eq!(core.dictation_enter_finish_target(), None);
        assert_eq!(
            core.finish_dictation_by_enter(id).await.unwrap(),
            CliDispatchOutcome::Noop
        );
        core.cancel_dictation(Some(id)).await.unwrap();
    }

    // Non-foreground output target (QuickNote) and bare-Return dictation binding
    // must NOT be hijacked by Enter-to-finish.
    configure(&core, HotkeyMode::Toggle);
    let mut prefs = core.get_preferences();
    prefs.enter_to_finish_recording = true;
    core.set_preferences(prefs).unwrap();

    let note_id = core
        .start_dictation_with_options(DictationStartOptions {
            output_target: DictationOutputTarget::QuickNote,
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(core.dictation_enter_finish_target(), None);
    core.cancel_dictation(Some(note_id)).await.unwrap();

    let mut bare_enter = core.get_preferences();
    bare_enter.dictation_hotkey = ShortcutBinding {
        primary: "Return".into(),
        modifiers: Vec::new(),
    };
    core.set_preferences(bare_enter).unwrap();
    let id = core.start_dictation().await.unwrap();
    assert_eq!(core.dictation_enter_finish_target(), None);
    core.cancel_dictation(Some(id)).await.unwrap();
}

#[tokio::test]
async fn auto_enter_after_insert_runs_once_for_clean_foreground_whole_text_and_respects_delay() {
    use crate::testing::{FixtureDictationEngine, FixtureInsertionAction, FixtureTextInserter};

    let (mut test, _) = backend();
    let inserter = FixtureTextInserter::with_outcome(InsertOutcome::Inserted);
    test.backend.deps.text_inserter = Arc::new(inserter.clone());
    test.backend.deps.dictation_engine =
        Arc::new(FixtureDictationEngine::successful("hello", "hello world"));
    let core = &test.backend;
    core.start().await.unwrap();

    // Default OFF: even when #1214 is enabled, no SendReturn is emitted.
    let mut prefs = core.get_preferences();
    prefs.enter_to_finish_recording = true;
    prefs.auto_enter_after_insert = false;
    prefs.auto_enter_after_insert_delay_ms = 25;
    core.set_preferences(prefs).unwrap();

    let _id_off = core.start_dictation().await.unwrap();
    core.stop_dictation().await.unwrap();
    assert!(
        !inserter
            .actions()
            .iter()
            .any(|action| matches!(action, FixtureInsertionAction::SendReturn(_))),
        "auto-enter must not run when disabled"
    );

    // Enable ONLY #1321 (keep #1214 off) with a 40ms delay, and verify >1000ms clamps to 1000ms.
    let mut clamped = core.get_preferences();
    clamped.enter_to_finish_recording = false;
    clamped.auto_enter_after_insert = true;
    clamped.auto_enter_after_insert_delay_ms = 5_000;
    core.update_settings(
        clamped,
        crate::SettingsUpdateOptions::STRICT,
        &crate::NoopSettingsRuntime,
    )
    .unwrap();
    assert_eq!(
        core.get_preferences().auto_enter_after_insert_delay_ms,
        crate::AUTO_ENTER_AFTER_INSERT_MAX_DELAY_MS
    );

    let mut delayed = core.get_preferences();
    delayed.auto_enter_after_insert_delay_ms = 40;
    core.set_preferences(delayed).unwrap();

    let id_on = core.start_dictation().await.unwrap();
    assert_eq!(
        core.dictation_enter_finish_target(),
        None,
        "#1321 must remain independent from #1214"
    );
    let started = Instant::now();
    core.stop_dictation().await.unwrap();
    assert!(
        started.elapsed() >= Duration::from_millis(35),
        "configured post-insert delay should elapse before Return"
    );
    let returns: Vec<_> = inserter
        .actions()
        .into_iter()
        .filter(|action| matches!(action, FixtureInsertionAction::SendReturn(id) if *id == id_on))
        .collect();
    assert_eq!(
        returns,
        vec![FixtureInsertionAction::SendReturn(id_on)],
        "expected exactly one SendReturn for clean whole-text foreground insertion"
    );
}

#[tokio::test]
async fn auto_enter_after_insert_is_blocked_on_empty_fallback_error_streaming_materials_and_non_foreground(
) {
    use crate::testing::{FixtureDictationEngine, FixtureInsertionAction, FixtureTextInserter};

    let assert_no_return = |actions: &[FixtureInsertionAction], label: &str| {
        assert!(
            !actions
                .iter()
                .any(|action| matches!(action, FixtureInsertionAction::SendReturn(_))),
            "SendReturn must be blocked for {label}, got {actions:?}"
        );
    };

    // 1. Whitespace-only transcript
    {
        let (mut test, _) = backend();
        let inserter = FixtureTextInserter::with_outcome(InsertOutcome::Inserted);
        test.backend.deps.text_inserter = Arc::new(inserter.clone());
        test.backend.deps.dictation_engine =
            Arc::new(FixtureDictationEngine::successful("   ", " \n\t "));
        let core = &test.backend;
        core.start().await.unwrap();
        let mut prefs = core.get_preferences();
        prefs.auto_enter_after_insert = true;
        core.set_preferences(prefs).unwrap();
        let _id = core.start_dictation().await.unwrap();
        let _ = core.stop_dictation().await;
        assert_no_return(&inserter.actions(), "whitespace-only transcript");
    }

    // 2. Neither fallback copying nor unacknowledged paste dispatch is a commit.
    for outcome in [InsertOutcome::CopiedFallback, InsertOutcome::PasteSent] {
        let (mut test, _) = backend();
        let inserter = FixtureTextInserter::with_outcome(outcome);
        test.backend.deps.text_inserter = Arc::new(inserter.clone());
        test.backend.deps.dictation_engine =
            Arc::new(FixtureDictationEngine::successful("hi", "hi"));
        let core = &test.backend;
        core.start().await.unwrap();
        let mut prefs = core.get_preferences();
        prefs.auto_enter_after_insert = true;
        core.set_preferences(prefs).unwrap();
        let _id = core.start_dictation().await.unwrap();
        core.stop_dictation().await.unwrap();
        assert_no_return(&inserter.actions(), &format!("{outcome:?}"));
    }

    // 3. Insertion failure & OutcomeUnknown
    for error_code in [BackendErrorCode::Platform, BackendErrorCode::OutcomeUnknown] {
        let (mut test, _) = backend();
        let inserter = FixtureTextInserter::failing(BackendError::new(error_code, "boom"));
        test.backend.deps.text_inserter = Arc::new(inserter.clone());
        test.backend.deps.dictation_engine =
            Arc::new(FixtureDictationEngine::successful("hi", "hi"));
        let core = &test.backend;
        core.start().await.unwrap();
        let mut prefs = core.get_preferences();
        prefs.auto_enter_after_insert = true;
        core.set_preferences(prefs).unwrap();
        let _id = core.start_dictation().await.unwrap();
        let _ = core.stop_dictation().await;
        assert_no_return(
            &inserter.actions(),
            &format!("insertion error {error_code:?}"),
        );
    }

    // 4. Real streaming session (LLM polisher configured + streaming_insert=true):
    // blocked both when chunks are streamed and when zero chunks are typed.
    for (expect_write, deltas) in [
        (
            true,
            vec![crate::PolishDelta {
                text: "streamed".into(),
                offset: 0,
                is_final: false,
            }],
        ),
        (false, Vec::new()),
    ] {
        let (mut test, _) = backend();
        let inserter = FixtureTextInserter::with_outcome(InsertOutcome::Inserted);
        test.backend.deps.credential_store = llm_configured_credentials();
        test.backend.deps.text_inserter = Arc::new(inserter.clone());
        test.backend.deps.dictation_engine = Arc::new(
            FixtureDictationEngine::successful("streamed", "streamed").with_polish_deltas(deltas),
        );
        let core = &test.backend;
        core.start().await.unwrap();
        let mut prefs = core.get_preferences();
        prefs.auto_enter_after_insert = true;
        prefs.streaming_insert = true;
        prefs.windows_insertion_mode = crate::shared_types::WindowsInsertionMode::SendInput;
        core.set_preferences(prefs).unwrap();
        let _id = core.start_dictation().await.unwrap();
        core.stop_dictation().await.unwrap();
        let actions = inserter.actions();
        if expect_write {
            assert!(
                actions
                    .iter()
                    .any(|action| matches!(action, FixtureInsertionAction::Write { .. })),
                "expected real streaming Write in {actions:?}"
            );
        }
        assert_no_return(&actions, "streaming insertion");
    }

    // 5. Non-foreground targets (QuickNote and insert_text=false)
    for options in [
        DictationStartOptions {
            output_target: DictationOutputTarget::QuickNote,
            ..Default::default()
        },
        DictationStartOptions {
            insert_text: false,
            ..Default::default()
        },
    ] {
        let (mut test, _) = backend();
        let inserter = FixtureTextInserter::with_outcome(InsertOutcome::Inserted);
        test.backend.deps.text_inserter = Arc::new(inserter.clone());
        test.backend.deps.dictation_engine =
            Arc::new(FixtureDictationEngine::successful("note", "note"));
        let core = &test.backend;
        core.start().await.unwrap();
        let mut prefs = core.get_preferences();
        prefs.auto_enter_after_insert = true;
        core.set_preferences(prefs).unwrap();
        let _id = core.start_dictation_with_options(options).await.unwrap();
        core.stop_dictation().await.unwrap();
        assert_no_return(&inserter.actions(), "non-foreground output");
    }

    // 6. Material / reference delivery attached to session
    {
        struct ReferenceInserter {
            inner: FixtureTextInserter,
        }
        impl TextInserter for ReferenceInserter {
            fn dictation_references(
                &self,
                _: SessionId,
            ) -> Vec<crate::dictation_references::Reference> {
                vec![crate::dictation_references::Reference {
                    kind: crate::dictation_references::ReferenceKind::ClipboardText,
                    elapsed_ms: 1,
                    sequence: 1,
                    path: "/owned/ref.txt".into(),
                    source: "clipboard".into(),
                    size: 4,
                    name: "ref".into(),
                    original_url: None,
                    inline: Some("clip".into()),
                    transcript_chars: Some(0),
                    original_only: false,
                }]
            }
            fn begin(
                &self,
                id: SessionId,
                context: Arc<DictationContext>,
            ) -> BoxFuture<'static, Result<Arc<dyn TextInsertionSession>, BackendError>>
            {
                self.inner.begin(id, context)
            }
        }
        let (mut test, _) = backend();
        let inner = FixtureTextInserter::with_outcome(InsertOutcome::Inserted);
        test.backend.deps.text_inserter = Arc::new(ReferenceInserter {
            inner: inner.clone(),
        });
        test.backend.deps.dictation_engine =
            Arc::new(FixtureDictationEngine::successful("hi", "hi"));
        let core = &test.backend;
        core.start().await.unwrap();
        let mut prefs = core.get_preferences();
        prefs.auto_enter_after_insert = true;
        core.set_preferences(prefs).unwrap();
        let _id = core.start_dictation().await.unwrap();
        core.stop_dictation().await.unwrap();
        assert_no_return(&inner.actions(), "material/reference delivery");
    }

    // 7. Live composition policy blocks auto-enter
    {
        struct CompositionInserter {
            inner: FixtureTextInserter,
        }
        impl TextInserter for CompositionInserter {
            fn resolve_session_policy(
                &self,
                _: &UserPreferences,
                _: Option<&str>,
            ) -> crate::InsertionSessionPolicy {
                crate::InsertionSessionPolicy {
                    allow_streaming: false,
                    composition_input: true,
                }
            }
            fn begin(
                &self,
                id: SessionId,
                context: Arc<DictationContext>,
            ) -> BoxFuture<'static, Result<Arc<dyn TextInsertionSession>, BackendError>>
            {
                self.inner.begin(id, context)
            }
        }
        let (mut test, _) = backend();
        let inner = FixtureTextInserter::with_outcome(InsertOutcome::Inserted);
        test.backend.deps.text_inserter = Arc::new(CompositionInserter {
            inner: inner.clone(),
        });
        test.backend.deps.dictation_engine =
            Arc::new(FixtureDictationEngine::successful("hi", "hi"));
        let core = &test.backend;
        core.start().await.unwrap();
        let mut prefs = core.get_preferences();
        prefs.auto_enter_after_insert = true;
        core.set_preferences(prefs).unwrap();
        let _id = core.start_dictation().await.unwrap();
        core.stop_dictation().await.unwrap();
        assert_no_return(&inner.actions(), "live composition session");
    }
}

#[tokio::test]
async fn auto_enter_after_insert_is_cancelled_when_cancelled_or_new_session_starts_during_delay() {
    use crate::testing::{FixtureDictationEngine, FixtureInsertionAction, FixtureTextInserter};

    // Case A: cancel_dictation during post-insert delay aborts SendReturn.
    {
        let (mut test, _) = backend();
        let inserter = FixtureTextInserter::with_outcome(InsertOutcome::Inserted);
        test.backend.deps.text_inserter = Arc::new(inserter.clone());
        test.backend.deps.dictation_engine =
            Arc::new(FixtureDictationEngine::successful("hello", "hello"));
        let core = Arc::new(test.backend);
        core.start().await.unwrap();
        let mut prefs = core.get_preferences();
        prefs.auto_enter_after_insert = true;
        prefs.auto_enter_after_insert_delay_ms = 250;
        core.set_preferences(prefs).unwrap();

        let id = core.start_dictation().await.unwrap();
        let finish_core = Arc::clone(&core);
        let finish_task = tokio::spawn(async move { finish_core.stop_dictation().await });
        tokio::time::sleep(Duration::from_millis(40)).await;
        core.cancel_dictation(Some(id)).await.unwrap();
        let _ = finish_task.await.unwrap();
        assert!(
            !inserter
                .actions()
                .iter()
                .any(|action| matches!(action, FixtureInsertionAction::SendReturn(_))),
            "cancel during delay must abort SendReturn"
        );
    }

    // Case B: starting a new dictation during post-insert delay aborts SendReturn.
    {
        struct OverlappingEngine(FixtureDictationEngine);
        impl DictationEngine for OverlappingEngine {
            fn start(
                &self,
                session_id: SessionId,
                context: Arc<DictationContext>,
                progress: Arc<dyn crate::ports::EngineProgressSink>,
            ) -> BoxFuture<'static, Result<(), BackendError>> {
                self.0.start(session_id, context, progress)
            }
            fn stop_recording(
                &self,
                _: SessionId,
            ) -> BoxFuture<'static, Result<bool, BackendError>> {
                Box::pin(async { Ok(true) })
            }
            fn finish(
                &self,
                session_id: SessionId,
                progress: Arc<dyn crate::ports::EngineProgressSink>,
            ) -> BoxFuture<'static, Result<crate::ports::EngineResult, crate::ports::EngineFailure>>
            {
                self.0.finish(session_id, progress)
            }
            fn feed_audio(&self, session_id: SessionId, pcm: &[u8]) -> Result<(), BackendError> {
                self.0.feed_audio(session_id, pcm)
            }
            fn cancel(
                &self,
                session_id: SessionId,
            ) -> BoxFuture<'static, Result<(), BackendError>> {
                self.0.cancel(session_id)
            }
        }
        let (mut test, _) = backend();
        let inserter = FixtureTextInserter::with_outcome(InsertOutcome::Inserted);
        test.backend.deps.text_inserter = Arc::new(inserter.clone());
        test.backend.deps.dictation_engine = Arc::new(OverlappingEngine(
            FixtureDictationEngine::successful("hello", "hello"),
        ));
        let core = Arc::new(test.backend);
        core.start().await.unwrap();
        let mut prefs = core.get_preferences();
        prefs.auto_enter_after_insert = true;
        prefs.auto_enter_after_insert_delay_ms = 200;
        core.set_preferences(prefs).unwrap();

        let first = core.start_dictation().await.unwrap();
        let finish_core = Arc::clone(&core);
        let finish_task = tokio::spawn(async move { finish_core.stop_dictation().await });
        tokio::time::sleep(Duration::from_millis(40)).await;
        let second = core.start_dictation().await.unwrap();
        let _ = finish_task.await.unwrap();
        core.cancel_dictation(Some(second)).await.unwrap();
        assert!(
            !inserter.actions().iter().any(
                |action| matches!(action, FixtureInsertionAction::SendReturn(id) if *id == first)
            ),
            "starting a newer session during delay must abort SendReturn for the prior session"
        );
    }
}

#[tokio::test]
async fn starting_and_feedback_precede_blocking_pre_record() {
    struct SlowArm {
        entered: Arc<tokio::sync::Notify>,
        resume: Mutex<std::sync::mpsc::Receiver<()>>,
    }
    impl DictationEngine for SlowArm {
        fn arm_audio_capture(
            &self,
            request: CaptureStartRequest,
        ) -> Result<Box<dyn PendingAudioCapture>, BackendError> {
            assert_eq!(request.press_id, 42);
            self.entered.notify_one();
            self.resume
                .lock()
                .unwrap()
                .recv_timeout(Duration::from_secs(3))
                .unwrap();
            Err(BackendError::new(BackendErrorCode::Unsupported, "fixture"))
        }
        fn start(
            &self,
            id: SessionId,
            ctx: Arc<DictationContext>,
            progress: Arc<dyn EngineProgressSink>,
        ) -> BoxFuture<'static, Result<(), BackendError>> {
            FakeEngine.start(id, ctx, progress)
        }
        fn finish(
            &self,
            id: SessionId,
            progress: Arc<dyn EngineProgressSink>,
        ) -> BoxFuture<'static, Result<EngineResult, EngineFailure>> {
            FakeEngine.finish(id, progress)
        }
        fn cancel(&self, id: SessionId) -> BoxFuture<'static, Result<(), BackendError>> {
            FakeEngine.cancel(id)
        }
    }
    let (mut test, host) = backend();
    let (resume, rx) = std::sync::mpsc::channel();
    let entered = Arc::new(tokio::sync::Notify::new());
    test.backend.deps.dictation_engine = Arc::new(SlowArm {
        entered: entered.clone(),
        resume: Mutex::new(rx),
    });
    let core = Arc::new(test.backend);
    configure(&core, HotkeyMode::Hold);
    let mut prefs = core.get_preferences();
    prefs.low_latency_dictation_enabled = true;
    prefs.audio_cue_on_record = false;
    prefs.mute_during_recording = false;
    core.set_preferences(prefs).unwrap();
    core.start().await.unwrap();
    let start = tokio::spawn(core.submit_dictation_hotkey_edge(
        Pressed {
            press_id: 42,
            at: Instant::now(),
        },
        Default::default(),
    ));
    tokio::time::timeout(Duration::from_secs(2), entered.notified())
        .await
        .unwrap();
    let snapshot = core.snapshot().dictation;
    assert_eq!(snapshot.phase, DictationPhase::Starting);
    assert!(!snapshot.recording_ready);
    assert!(host
        .0
        .lock()
        .unwrap()
        .iter()
        .any(|a| matches!(a, HostAction::ShowDictationFeedback)));
    assert!(core.hotkey_dispatch_gate.try_lock().is_ok());
    resume.send(()).unwrap();
    assert!(matches!(
        start.await.unwrap().unwrap(),
        CliDispatchOutcome::DictationStarted(_)
    ));
    core.cancel_dictation(snapshot.session_id).await.unwrap();
}

#[tokio::test]
async fn follow_caret_audio_does_not_wait_for_optional_document_or_revive_revoked_content() {
    struct LateInput(Arc<tokio::sync::Notify>);
    impl HostContextAdapter for LateInput {
        fn background_input_context(
            &self,
            _: Instant,
        ) -> Option<BoxFuture<'static, crate::BackgroundInputContext>> {
            let gate = self.0.clone();
            Some(boxed(async move {
                gate.notified().await;
                (
                    Some(crate::host_document::CursorContext {
                        before: "fixture text".into(),
                        after: String::new(),
                        selection: String::new(),
                    }),
                    Some("editor".into()),
                )
            }))
        }
        fn capture_document_context(
            &self,
        ) -> BoxFuture<'static, Option<crate::host_document::CursorContext>> {
            panic!("the optional context must not be read twice")
        }
        fn capture(&self, _: bool) -> BoxFuture<'static, Result<HostContextCapture, BackendError>> {
            boxed(async { Ok(HostContextCapture::default()) })
        }
    }
    for expired in [false, true] {
        let (mut test, _) = backend();
        let gate = Arc::new(tokio::sync::Notify::new());
        test.backend.deps.services.host_context = Arc::new(LateInput(gate.clone()));
        let core = Arc::new(test.backend);
        configure(&core, HotkeyMode::Hold);
        let mut prefs = core.get_preferences();
        prefs.insert_at_current_cursor = true;
        prefs.cursor_context_enabled = true;
        core.set_preferences(prefs.clone()).unwrap();
        core.start().await.unwrap();
        tokio::time::pause();
        let start = core.submit_dictation_hotkey_edge(
            Pressed {
                press_id: 1,
                at: Instant::now(),
            },
            Default::default(),
        );
        let CliDispatchOutcome::DictationStarted(id) = start.await.unwrap() else {
            panic!()
        };
        let context = core
            .state
            .read()
            .unwrap()
            .dictation_context
            .clone()
            .unwrap();
        assert_eq!(core.snapshot().dictation.phase, DictationPhase::Recording);
        assert!(context.request_cursor_context().is_none());
        if expired {
            tokio::time::advance(Duration::from_millis(251)).await;
        }
        gate.notify_one();
        tokio::task::yield_now().await;
        assert_eq!(context.request_cursor_context().is_some(), !expired);
        tokio::time::resume();
        prefs.cursor_context_enabled = false;
        core.set_preferences(prefs.clone()).unwrap();
        prefs.cursor_context_enabled = true;
        core.set_preferences(prefs).unwrap();
        assert!(context.request_cursor_context().is_none());
        core.cancel_dictation(Some(id)).await.unwrap();
    }
}

#[tokio::test]
async fn cancellation_discards_claimed_pre_record_before_context_and_holds_mic_until_closed() {
    use tokio::sync::Notify;
    use tokio::time::timeout;

    #[derive(Default)]
    struct Gates {
        handoff: Notify,
        reading: Notify,
        closing: Notify,
        release: Notify,
    }
    struct Staged(Arc<Gates>);
    impl PendingAudioCapture for Staged {
        fn commit(
            self: Box<Self>,
            _: SessionId,
            _: Arc<DictationContext>,
            _: Arc<dyn AudioConsumer>,
            _: Arc<dyn crate::RecordingProgressSink>,
        ) -> BoxFuture<'static, Result<Box<dyn ActiveRecording>, BackendError>> {
            panic!("cancelled pre-record must never commit")
        }
        fn discard(self: Box<Self>) -> BoxFuture<'static, Result<(), BackendError>> {
            boxed(async move {
                self.0.closing.notify_one();
                self.0.release.notified().await;
                Ok(())
            })
        }
    }
    struct Fixture(Arc<Gates>);
    impl DictationEngine for Fixture {
        fn arm_audio_capture(
            &self,
            _: CaptureStartRequest,
        ) -> Result<Box<dyn PendingAudioCapture>, BackendError> {
            Ok(Box::new(Staged(self.0.clone())))
        }
        fn start(
            &self,
            _: SessionId,
            _: Arc<DictationContext>,
            _: Arc<dyn EngineProgressSink>,
        ) -> BoxFuture<'static, Result<(), BackendError>> {
            panic!("context never resolves")
        }
        fn finish(
            &self,
            _: SessionId,
            _: Arc<dyn EngineProgressSink>,
        ) -> BoxFuture<'static, Result<EngineResult, EngineFailure>> {
            panic!("nothing to finish")
        }
        fn cancel(&self, id: SessionId) -> BoxFuture<'static, Result<(), BackendError>> {
            FakeEngine.cancel(id)
        }
    }
    impl HostContextAdapter for Fixture {
        fn capture(&self, _: bool) -> BoxFuture<'static, Result<HostContextCapture, BackendError>> {
            self.0.reading.notify_one();
            boxed(std::future::pending())
        }
    }
    impl TaskSpawner for Fixture {
        fn spawn(&self, task: BoxFuture<'static, ()>) {
            let gates = self.0.clone();
            tokio::spawn(async move {
                task.await;
                // own_voice_start completes only after the caller claims the handle.
                gates.handoff.notify_one();
            });
        }
    }
    let (mut test, _) = backend();
    configure(&test, HotkeyMode::Hold);
    let mut prefs = test.get_preferences();
    prefs.low_latency_dictation_enabled = true;
    prefs.audio_cue_on_record = false;
    prefs.mute_during_recording = false;
    test.set_preferences(prefs).unwrap();
    test.start().await.unwrap();
    let gates = Arc::new(Gates::default());
    let fixture = Arc::new(Fixture(gates.clone()));
    test.backend.deps.task_spawner = fixture.clone();
    test.backend.deps.services.host_context = fixture.clone();
    test.backend.deps.dictation_engine = fixture;
    let core = Arc::new(test.backend);
    let start = tokio::spawn(core.submit_dictation_hotkey_edge(
        Pressed {
            press_id: 99,
            at: Instant::now(),
        },
        Default::default(),
    ));
    let bound = Duration::from_secs(3);
    timeout(bound, gates.reading.notified()).await.unwrap();
    timeout(bound, gates.handoff.notified()).await.unwrap();
    core.cancel_dictation(None).await.unwrap();
    timeout(bound, gates.closing.notified()).await.unwrap();
    assert_eq!(
        timeout(bound, start)
            .await
            .unwrap()
            .unwrap()
            .unwrap_err()
            .code,
        BackendErrorCode::Cancelled
    );
    let reserve = || {
        core.reserve_dictation_session(
            &DictationStartOptions {
                insert_text: false,
                ..Default::default()
            },
            None,
        )
    };
    assert!(matches!(reserve(), Err(e) if e.code == BackendErrorCode::Busy));
    gates.release.notify_one();
    timeout(bound, async {
        while !core.voice_sessions.microphone_available() {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    let next = reserve().unwrap();
    core.reset_dictation_session(next.session_id);
}
