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
