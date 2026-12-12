use super::*;

#[test]
fn ime_scene_transition_revokes_candidates_and_enforces_sensitive_isolation() {
    for platform in [Platform::Android, Platform::Harmony] {
        for scene in [
            crate::ime_scene::Scene::Code,
            crate::ime_scene::Scene::Email,
            crate::ime_scene::Scene::Number,
            crate::ime_scene::Scene::Password,
            crate::ime_scene::Scene::Otp,
            crate::ime_scene::Scene::Unknown,
        ] {
            let mut d = Driver::new(platform);
            d.publish("你好");
            let response = d.send(Command::ConfigureScene { scene });
            ok(&response);
            assert!(response.events.iter().any(
                |e| matches!(e, Event::ScenePolicy { policy } if policy.literal && !policy.learning)
            ));
            assert!(!d
                .bridge
                .controller
                .transaction
                .policy()
                .permits(tx::DataUse::Learning));
            assert!(!d
                .bridge
                .controller
                .transaction
                .policy()
                .permits(tx::DataUse::CloudCandidates));
            assert!(d.bridge.controller.transaction.snapshot().is_none());
            d.refresh("Rust_API1");
            let raw = d.send(Command::LockAndCommit {
                revision: d.revision(),
                candidate: None,
                learning: None,
            });
            ok(&raw);
            assert!(
                d.bridge.executor.documents[&d.bridge.executor.state.editor].ends_with("Rust_API1")
            );
            let result = d.send(Command::Rank32WordSuggestions);
            assert!(result.events.iter().any(|e| matches!(
                e,
                Event::Rejected {
                    code: Error::PrivacyDenied
                }
            )));
        }
    }
}

#[test]
fn ime_scene_privacy_transition_precedes_cold_personal_recovery() {
    let dir = std::env::temp_dir().join(format!("ime-scene-no-io-{}", uuid::Uuid::new_v4()));
    let mut d = Driver::new(Platform::Android);
    d.bridge.configure_personal_storage(dir.clone());
    ok(&d.send(Command::ConfigureScene {
        scene: crate::ime_scene::Scene::Password,
    }));
    assert!(!dir.exists());
    assert!(!d
        .bridge
        .controller
        .rank32_journal
        .as_ref()
        .unwrap()
        .is_loaded());
}
#[test]
fn ime_scene_address_and_search_cannot_bypass_cloud_or_association_policy() {
    for scene in [
        crate::ime_scene::Scene::Address,
        crate::ime_scene::Scene::Search,
    ] {
        let mut d = Driver::new(Platform::Harmony);
        ok(&d.send(Command::ConfigureScene { scene }));
        if scene == crate::ime_scene::Scene::Address {
            let r = d.send(Command::ReserveCandidates {
                source: tx::CandidateSource::Cloud,
            });
            assert!(r.events.iter().any(|e| matches!(
                e,
                Event::Rejected {
                    code: Error::PrivacyDenied
                }
            )));
        } else {
            let scope = d.bridge.controller.transaction.scope().into();
            let r = d.send(Command::PredictNext {
                scope,
                dictionary: vec![],
                limit: 3,
            });
            assert!(r.events.iter().any(|e| matches!(
                e,
                Event::Rejected {
                    code: Error::PrivacyDenied
                }
            )));
        }
    }
}
fn publish_real_pro(d: &mut Driver) -> Response {
    publish_pro_evidence(d, true)
}
fn publish_pro_evidence(d: &mut Driver, native: bool) -> Response {
    let response = d.send(Command::PlanPro {
        scope: d.bridge.controller.transaction.scope().into(),
        input: "nihao".into(),
        english: false,
    });
    ok(&response);
    let (ticket, queries) = response
        .events
        .iter()
        .find_map(|e| match e {
            Event::ProPlanned {
                ticket, queries, ..
            } => Some((*ticket, queries.len())),
            _ => None,
        })
        .unwrap();
    d.send(Command::PublishPro {
        ticket,
        evidence: (0..if native { queries } else { 0 })
            .map(|_| {
                (0..16)
                    .map(|rank| {
                        Some(rerank::NativeEvidence {
                            rank,
                            consume_start: 0,
                            consume_end: 5,
                        })
                    })
                    .collect()
            })
            .collect(),
        results: (0..queries)
            .map(|_| (0..16).map(|i| format!("候选{i:02}")).collect())
            .collect(),
        clock: crate::ime_pro::Clock {
            year: 2026,
            month: 1,
            day: 1,
            hour: 12,
            minute: 0,
        },
    })
}
#[test]
fn production_pro_shadow_apply_fallback_keep_commit_identity() {
    fn snapshot(d: &Driver) -> Vec<(u64, String, std::ops::Range<usize>)> {
        d.bridge
            .controller
            .transaction
            .snapshot()
            .unwrap()
            .candidates()
            .iter()
            .map(|c| (c.id().0, c.text().to_owned(), c.consume_range()))
            .collect()
    }
    let mut baseline = Driver::new(Platform::Android);
    ok(&baseline.send(Command::ConfigureRank32Shadow { enabled: false }));
    ok(&publish_real_pro(&mut baseline));
    let original = snapshot(&baseline);
    let bytes = rerank::rank32::tests::reverse_rank_fixture();
    let mut shadow = Driver::new(Platform::Android);
    ok(&shadow.send(Command::ConfigureRank32 {
        enabled: true,
        model: Some(bytes.clone()),
    }));
    let response = publish_real_pro(&mut shadow);
    ok(&response);
    assert_eq!(snapshot(&shadow), original);
    assert!(response.events.iter().any(|e| matches!(
        e,
        Event::Rank32Telemetry {
            shadow: true,
            fallback: false,
            ..
        }
    )));
    let mut external = Driver::new(Platform::Android);
    ok(&external.send(Command::ConfigureRank32 {
        enabled: true,
        model: Some(bytes.clone()),
    }));
    ok(&external.send(Command::ConfigureRank32Shadow { enabled: false }));
    ok(&publish_pro_evidence(&mut external, false));
    assert_eq!(
        snapshot(&external),
        original,
        "external rows cannot acquire fabricated Rime ranks"
    );
    let mut applied = Driver::new(Platform::Android);
    ok(&applied.send(Command::ConfigureRank32 {
        enabled: true,
        model: Some(bytes),
    }));
    ok(&applied.send(Command::ConfigureRank32Shadow { enabled: false }));
    ok(&publish_real_pro(&mut applied));
    let reordered = snapshot(&applied);
    assert_ne!(
        reordered, original,
        "synthetic reverse-rank model must reach publish_pro"
    );
    assert!(reordered.iter().all(|c| original.contains(c)));
    assert_eq!(reordered.len(), original.len());
    let chosen = reordered[0].clone();
    let revision = applied.revision();
    ok(&applied.send(Command::LockAndCommit {
        revision,
        candidate: Some(Id(chosen.0)),
        learning: None,
    }));
    // Commit still refers to the original candidate object, not its new display position.
    assert!(applied
        .bridge
        .executor
        .documents
        .values()
        .any(|text| text.contains(&chosen.1)));
    let mut fallback = Driver::new(Platform::Android);
    enable(&mut fallback);
    ok(&fallback.send(Command::ConfigureRank32Shadow { enabled: false }));
    let r = publish_real_pro(&mut fallback);
    ok(&r);
    assert_eq!(snapshot(&fallback), original);
    assert!(r
        .events
        .iter()
        .any(|e| matches!(e, Event::Rank32Telemetry { fallback: true, .. })));
}
#[test]
fn personal_storage_survives_actor_recreation_editor_switch_and_duplicate_ack() {
    let dir = std::env::temp_dir().join(format!("ime-owner-{}", uuid::Uuid::new_v4()));
    let mut first = Driver::new(Platform::Android);
    first.bridge.configure_personal_storage(dir.clone());
    first.bridge.prepare_personal().unwrap();
    enable(&mut first);
    first.publish("你好");
    let response = select(&mut first);
    ok(&response);
    assert_eq!(count(&mut first), 1);
    let token = write_token(&response);
    let _ = first.send(Command::AckHostWrite {
        token,
        outcome: tx::WriteResult::Applied,
    });
    assert_eq!(count(&mut first), 1);
    first.bridge.executor.switch(21, tx::FieldKind::Normal);
    first.enter();
    assert_eq!(count(&mut first), 1);
    first.bridge.shutdown();
    drop(first);
    let mut second = Driver {
        bridge: HostBridge::new(
            Id(u64::MAX - 1),
            1,
            u128::MAX,
            FakeHost::new(Platform::Android),
        )
        .unwrap(),
        request: 0,
    };
    second.bridge.configure_personal_storage(dir.clone());
    second.enter();
    second.bridge.prepare_personal().unwrap();
    second.refresh("nihao");
    enable(&mut second);
    assert_eq!(count(&mut second), 1);
    let _ = second.send(Command::AckHostWrite {
        token,
        outcome: tx::WriteResult::Applied,
    });
    assert_eq!(count(&mut second), 1);
    second.publish("你好");
    ok(&select(&mut second));
    assert_eq!(count(&mut second), 2);
    ok(&second.send(Command::ClearRank32Learning));
    assert_eq!(count(&mut second), 0);
    drop(second);
    let mut third = Driver::new(Platform::Harmony);
    third.bridge.configure_personal_storage(dir.clone());
    third.bridge.prepare_personal().unwrap();
    assert_eq!(count(&mut third), 0);
    drop(third);
    crate::fs_ops::remove_dir_all(dir).unwrap();
}
#[test]
fn personal_recovery_never_blocks_startup_or_explicit_commit() {
    for platform in [Platform::Android, Platform::Harmony] {
        for failure in ["invalid-epoch", "oversize-wal", "unwritable-path", "lease"] {
            let dir = std::env::temp_dir().join(format!("ime-optional-{}", uuid::Uuid::new_v4()));
            crate::fs_ops::create_dir_all(&dir).unwrap();
            let mut lease = None;
            match failure {
                "invalid-epoch" => crate::fs_ops::write(dir.join("epoch"), b"bad").unwrap(),
                "oversize-wal" => crate::fs_ops::create_file(dir.join("wal"))
                    .unwrap()
                    .set_len(40 * 1024 * 1024)
                    .unwrap(),
                "unwritable-path" => {
                    crate::fs_ops::remove_dir(&dir).unwrap();
                    crate::fs_ops::write(&dir, b"not a directory").unwrap();
                }
                _ => {
                    let f = crate::fs_ops::create_file(dir.join("owner.lock")).unwrap();
                    f.try_lock().unwrap();
                    lease = Some(f);
                }
            }
            let mut d = Driver::new(platform);
            d.bridge.configure_personal_storage(dir.clone());
            d.enter();
            d.refresh("nihao");
            enable(&mut d);
            d.publish("你好");
            ok(&select(&mut d));
            // Even if recovery finishes with an error, the next editor stays usable.
            let _ = d.bridge.prepare_personal();
            d.enter();
            d.refresh("nihao");
            d.publish("你好");
            ok(&select(&mut d));
            drop(d);
            drop(lease);
            if dir.is_dir() {
                crate::fs_ops::remove_dir_all(dir).unwrap();
            } else {
                crate::fs_ops::remove_file(dir).unwrap();
            }
        }
    }
}
#[test]
fn cold_learning_disabled_actor_can_erase_without_reading_records() {
    for platform in [Platform::Android, Platform::Harmony] {
        let dir = std::env::temp_dir().join(format!("ime-cold-erase-{}", uuid::Uuid::new_v4()));
        let mut first = Driver::new(platform);
        first.bridge.configure_personal_storage(dir.clone());
        first.bridge.prepare_personal().unwrap();
        enable(&mut first);
        first.publish("你好");
        ok(&select(&mut first));
        assert_eq!(count(&mut first), 1);
        drop(first);
        // An oversized/unreadable-as-ledger WAL proves explicit erase does not read records.
        crate::fs_ops::OpenOptions::new()
            .write(true)
            .open(dir.join("wal"))
            .unwrap()
            .set_len(40 * 1024 * 1024)
            .unwrap();
        let mut cold = Driver::new(platform);
        cold.bridge.configure_personal_storage(dir.clone());
        let state = cold.bridge.executor.state;
        ok(&cold.send(Command::EnterEditor {
            editor: state.editor,
            field: state.field,
            allow_learning: false,
            target: tx::Target::Verified,
        }));
        // One request must enqueue deletion; production callers do not retry Busy.
        ok(&cold.send(Command::DeleteAllLearning));
        assert!(!cold
            .bridge
            .controller
            .transaction
            .policy()
            .permits(tx::DataUse::Learning));
        drop(cold);
        let mut restored = Driver::new(platform);
        restored.bridge.configure_personal_storage(dir.clone());
        restored.bridge.prepare_personal().unwrap();
        assert_eq!(count(&mut restored), 0);
        drop(restored);
        crate::fs_ops::remove_dir_all(dir).unwrap();
    }
}
#[test]
fn password_focus_does_not_trigger_lazy_personal_io_from_previous_normal_policy() {
    let dir = std::env::temp_dir().join(format!("ime-private-focus-{}", uuid::Uuid::new_v4()));
    let mut d = Driver::new(Platform::Android);
    d.bridge.configure_personal_storage(dir.clone());
    d.bridge.executor.switch(22, tx::FieldKind::Password);
    d.enter();
    assert!(!dir.exists());
    let _ = d.send(Command::Rank32LearningStats);
    assert!(!dir.exists());
}
#[test]
fn partial_commit_uses_consumed_reading_and_stable_semantic_identity() {
    let mut d = Driver::new(Platform::Android);
    enable(&mut d);
    ok(&d.send(Command::ConfigureRank32Identity {
        schema_id: Id(42),
        mode: 3,
    }));
    configure_correction(&mut d);
    d.refresh("ni hao");
    let ticket = d.reserve(tx::CandidateSource::Local);
    ok(&d.send(Command::PublishCandidates {
        ticket,
        candidates: vec![Candidate {
            id: Id(1),
            text: "你好".into(),
            consume_end: 2,
        }],
        raw_preferred: false,
    }));
    ok(&select(&mut d));
    let s = &d.bridge.controller.rank32_stats;
    let policy = d.bridge.controller.transaction.policy();
    let short = rerank::personal::Key::new(
        rerank::personal::Namespace::Learned,
        42,
        3,
        "ni",
        "你好",
        None,
    )
    .unwrap();
    let whole = rerank::personal::Key::new(
        rerank::personal::Namespace::Learned,
        42,
        3,
        "nihao",
        "你好",
        None,
    )
    .unwrap();
    assert!(s.features(policy, &short, s.latest_day()).get(18).unwrap() > 0.);
    assert_eq!(s.features(policy, &whole, s.latest_day()).get(18), Some(0.));
    assert_eq!(d.bridge.controller.rank32_schema_id, 42);
}
fn enable(d: &mut Driver) {
    ok(&d.send(Command::ConfigureRank32 {
        enabled: true,
        model: None,
    }));
}
fn count(d: &mut Driver) -> u32 {
    let r = d.send(Command::Rank32LearningStats);
    ok(&r);
    r.events
        .iter()
        .find_map(|e| {
            if let Event::Rank32LearningStats { events } = e {
                Some(*events)
            } else {
                None
            }
        })
        .unwrap()
}
fn select(d: &mut Driver) -> Response {
    d.send(Command::LockAndCommit {
        revision: d.revision(),
        candidate: Some(Id(1)),
        learning: Some(LearningIntent::FrequentWord),
    })
}
fn configure_correction(d: &mut Driver) {
    ok(&d.send(Command::ConfigureCorrection {
        layout_gen: Id(1),
        schema_gen: Id(1),
        syllables: vec!["ni".into(), "hao".into()],
        keys: vec![CorrectionKeyWire {
            letter: b'a',
            center: [0., 0.],
            min: [-0.5, -0.5],
            max: [0.5, 0.5],
            cluster: 0,
        }],
        clusters: vec![CorrectionRectWire {
            min: [-0.5, -0.5],
            max: [0.5, 0.5],
        }],
    }));
}
#[test]
fn context_lexicon_reads_sidecar_and_never_learns_external_candidates() {
    let mut d = Driver::new(Platform::Android);
    enable(&mut d);
    for _ in 0..2 {
        d.refresh("nihao");
        d.publish("你好");
        ok(&select(&mut d));
    }
    d.refresh("nihao");
    let export = || Command::ExportVoiceHotwords {
        budget: context_lexicon::VoiceBudget {
            max_words: 8,
            max_bytes: 256,
        },
    };
    let response = d.send(export());
    assert!(response.events.iter().any(|e| matches!(e, Event::VoiceHotwords { hotwords }
        if hotwords.len() == 1 && hotwords[0].source == context_lexicon::Source::Learned && hotwords[0].text == "你好")));
    assert!(
        publish_real_pro(&mut d)
            .events
            .iter()
            .any(|e| matches!(e, Event::LexiconMatches { matches, .. }
        if matches[0].text == "你好"))
    );
    ok(&d.send(Command::RejectRank32 {
        reading: "nihao".into(),
        word: "你好".into(),
    }));
    assert!(
        d.send(export())
            .events
            .iter()
            .any(|e| matches!(e, Event::VoiceHotwords { hotwords } if hotwords.is_empty()))
    );
    ok(&d.send(Command::UpdateContactsContext {
        entries: vec![context_lexicon::ContactContext {
            name: context_lexicon::ContextTerm {
                text: "柅豪".into(),
                readings: vec!["ni'hao".into()],
            },
            nickname: None,
            note: None,
        }],
    }));
    ok(&publish_real_pro(&mut d));
    let s = d.bridge.controller.transaction.snapshot().unwrap();
    let revision = Id(s.candidate_revision());
    let id = Id(s
        .candidates()
        .iter()
        .find(|c| c.text() == "柅豪")
        .unwrap()
        .id()
        .0);
    rejected(
        &d.send(Command::CaptureRejection {
            revision,
            chosen: id,
        }),
        Error::PrivacyDenied,
    );
    let before = count(&mut d);
    let response = d.send(Command::LockAndCommit {
        revision,
        candidate: Some(id),
        learning: Some(LearningIntent::FrequentWord),
    });
    ok(&response);
    assert_eq!(count(&mut d), before);
    assert!(
        !response
            .events
            .iter()
            .any(|e| matches!(e, Event::Learned { .. }))
    );
    ok(&d.send(Command::ClearExternalContext {
        layer: context_lexicon::ExternalContext::All,
    }));
    d.refresh("nihao");
    assert!(
        d.send(export())
            .events
            .iter()
            .any(|e| matches!(e, Event::VoiceHotwords { hotwords } if hotwords.is_empty()))
    );
}

#[test]
fn explicit_success_learns_once_and_undo_has_exact_event_identity() {
    let mut d = Driver::new(Platform::Android);
    enable(&mut d);
    d.publish("你好");
    let r = select(&mut d);
    ok(&r);
    let id = r
        .events
        .iter()
        .find_map(|e| {
            if let Event::Rank32LearningChanged { operation } = e {
                Some(*operation)
            } else {
                None
            }
        })
        .unwrap();
    assert_eq!(count(&mut d), 1);
    let token = write_token(&r);
    rejected(
        &d.send(Command::AckHostWrite {
            token,
            outcome: tx::WriteResult::Applied,
        }),
        Error::InvalidState,
    );
    assert_eq!(count(&mut d), 1);
    ok(&d.send(Command::UndoRank32Learning { operation: id }));
    assert_eq!(count(&mut d), 0);
    ok(&d.send(Command::UndoRank32Learning { operation: id }));
    assert_eq!(count(&mut d), 0);
}
#[test]
fn default_accept_failed_stale_and_unknown_ack_never_learn() {
    let mut d = Driver::new(Platform::Android);
    enable(&mut d);
    d.publish("你好");
    ok(&d.commit(true));
    assert_eq!(count(&mut d), 0);
    for fault in [
        Fault::NotApplied,
        Fault::Unknown,
        Fault::SwitchBeforeMutation,
    ] {
        let mut d = Driver::new(Platform::Android);
        enable(&mut d);
        d.publish("你好");
        d.bridge.executor.fault = fault;
        let _ = select(&mut d);
        assert_eq!(count(&mut d), 0);
    }
    let mut d = Driver::new(Platform::Android);
    enable(&mut d);
    d.publish("你好");
    d.bridge.executor.fault = Fault::Slow;
    let r = select(&mut d);
    ok(&r);
    let token = write_token(&r);
    d.bridge.executor.switch(20, tx::FieldKind::Normal);
    d.enter();
    d.refresh("xian");
    let _ = d.send(Command::AckHostWrite {
        token,
        outcome: tx::WriteResult::Applied,
    });
    assert_eq!(count(&mut d), 0);
}
#[test]
fn privacy_stats_reject_and_shadow_are_denied_clear_is_always_possible() {
    for field in [tx::FieldKind::Password, tx::FieldKind::Unknown] {
        let mut d = Driver::new(Platform::Android);
        enable(&mut d);
        d.bridge.executor.switch(20, field);
        d.enter();
        rejected(&d.send(Command::Rank32LearningStats), Error::PrivacyDenied);
        rejected(
            &d.send(Command::RejectRank32 {
                reading: "nihao".into(),
                word: "你好".into(),
            }),
            Error::PrivacyDenied,
        );
        let scope = d.bridge.controller.transaction.scope().into();
        rejected(
            &d.send(Command::CorrectionShadow {
                scope,
                layout_gen: Id(1),
                schema_gen: Id(1),
                model_gen: Id(0),
                observations: vec![],
            }),
            Error::PrivacyDenied,
        );
        ok(&d.send(Command::ClearRank32Learning));
    }
}
#[test]
fn correction_shadow_keeps_composition_and_host_untouched_and_rejects_old_generations() {
    let mut d = Driver::new(Platform::Android);
    configure_correction(&mut d);
    let scope = d.bridge.controller.transaction.scope().into();
    let before = d.bridge.controller.composition.clone();
    let writes = d.bridge.executor.writes;
    let r = d.send(Command::CorrectionShadow {
        scope,
        layout_gen: Id(1),
        schema_gen: Id(1),
        model_gen: Id(0),
        observations: vec![],
    });
    ok(&r);
    assert!(r
        .events
        .iter()
        .any(|e| matches!(e, Event::CorrectionShadowReady { .. })));
    assert_eq!(d.bridge.controller.composition, before);
    assert_eq!(d.bridge.executor.writes, writes);
    rejected(
        &d.send(Command::CorrectionShadow {
            scope,
            layout_gen: Id(2),
            schema_gen: Id(1),
            model_gen: Id(0),
            observations: vec![],
        }),
        Error::StaleScope,
    );
    d.refresh("xian");
    rejected(
        &d.send(Command::CorrectionShadow {
            scope,
            layout_gen: Id(1),
            schema_gen: Id(1),
            model_gen: Id(0),
            observations: vec![],
        }),
        Error::StaleScope,
    );
}
#[test]
fn only_confirmed_explicit_raw_touch_is_calibrated() {
    for (fault, expected) in [
        (Fault::Applied, 1),
        (Fault::NotApplied, 0),
        (Fault::Unknown, 0),
        (Fault::SwitchBeforeMutation, 0),
    ] {
        let mut d = Driver::new(Platform::Android);
        configure_correction(&mut d);
        d.refresh("a");
        let scope = d.bridge.controller.transaction.scope().into();
        ok(&d.send(Command::CorrectionTapFinal {
            scope,
            layout_gen: Id(1),
            sequence: Id(1),
            raw_offset: 0,
            letter: b'a',
            point: [1., 1.5],
            pointer_count: 1,
            cancelled: false,
        }));
        let policy = d.bridge.controller.transaction.policy();
        assert_eq!(
            d.bridge.controller.calibration.stats(policy).unwrap().count,
            0
        );
        d.bridge.executor.fault = fault;
        let _ = d.send(Command::CommitTouchRaw {
            revision: d.revision(),
        });
        assert_eq!(
            d.bridge.controller.calibration.stats(policy).unwrap().count,
            expected
        );
    }
}
#[test]
fn tap_terminal_runs_shadow_on_both_hosts_and_cancel_clears_without_raw_or_write_effects() {
    for platform in [Platform::Android, Platform::Harmony] {
        let mut d = Driver::new(platform);
        configure_correction(&mut d);
        d.refresh("ni");
        let scope = d.bridge.controller.transaction.scope().into();
        let writes = d.bridge.executor.writes;
        let r = d.send(Command::CorrectionTapFinal {
            scope,
            layout_gen: Id(1),
            sequence: Id(1),
            raw_offset: 1,
            letter: b'i',
            point: [0., 0.],
            pointer_count: 1,
            cancelled: false,
        });
        ok(&r);
        assert!(r
            .events
            .iter()
            .any(|e| matches!(e, Event::CorrectionShadowReady { .. })));
        assert!(d.bridge.controller.correction_touches.observations()[1].is_some());
        let r = d.send(Command::CorrectionTapFinal {
            scope,
            layout_gen: Id(1),
            sequence: Id(2),
            raw_offset: 1,
            letter: b'i',
            point: [0., 0.],
            pointer_count: 2,
            cancelled: true,
        });
        ok(&r);
        assert!(d
            .bridge
            .controller
            .correction_touches
            .observations()
            .iter()
            .all(Option::is_none));
        assert_eq!(d.bridge.controller.composition, "ni");
        assert_eq!(d.bridge.executor.writes, writes);
        d.refresh("n");
        rejected(
            &d.send(Command::CorrectionTapFinal {
                scope,
                layout_gen: Id(1),
                sequence: Id(3),
                raw_offset: 1,
                letter: b'i',
                point: [0., 0.],
                pointer_count: 1,
                cancelled: false,
            }),
            Error::StaleScope,
        );
    }
}
#[test]
fn model_configuration_invalidates_tickets_and_invalid_model_is_atomic() {
    let mut d = Driver::new(Platform::Android);
    enable(&mut d);
    let candidates = vec![
        RerankCandidateWire {
            id: Id(0),
            text: "nihao".into(),
            origin: rerank::Origin::Raw,
            raw_fidelity: true,
            context_match: false,
            lexicon_hit: false,
        },
        RerankCandidateWire {
            id: Id(9),
            text: "你好".into(),
            origin: rerank::Origin::Local,
            raw_fidelity: false,
            context_match: false,
            lexicon_hit: false,
        },
    ];
    let r = d.send(Command::ReserveRerank {
        input: "nihao".into(),
        candidates,
        context: None,
    });
    ok(&r);
    let ticket = r
        .events
        .iter()
        .find_map(|e| {
            if let Event::RerankQueued { ticket, .. } = e {
                Some(*ticket)
            } else {
                None
            }
        })
        .unwrap();
    rejected(
        &d.send(Command::ConfigureRank32 {
            enabled: false,
            model: Some(vec![0; 64]),
        }),
        Error::InvalidInput,
    );
    assert!(d.bridge.controller.rank32_enabled);
    let r = d.send(Command::RerankScores {
        ticket,
        scores: None,
    });
    ok(&r);
    let ranked = r
        .events
        .iter()
        .find_map(|e| {
            if let Event::RerankReady { ranked, .. } = e {
                Some(ranked)
            } else {
                None
            }
        })
        .unwrap();
    assert_eq!(ranked[0].id, Id(0));
    assert_eq!(ranked[1].id, Id(9));
    assert!(ranked[1]
        .features
        .iter()
        .any(|f| f.feature == rerank::Feature::Rank32Base));
    ok(&d.send(Command::ConfigureRank32 {
        enabled: false,
        model: None,
    }));
    rejected(
        &d.send(Command::RerankScores {
            ticket,
            scores: None,
        }),
        Error::StaleHandle,
    );
}
#[test]
fn legacy_undo_pause_and_forget_cannot_leave_hidden_sidecar_preferences() {
    let mut d = Driver::new(Platform::Android);
    enable(&mut d);
    d.publish("你好");
    let r = select(&mut d);
    ok(&r);
    let id = learned(&r);
    assert_eq!(count(&mut d), 1);
    ok(&d.send(Command::UndoLearning { id }));
    assert_eq!(count(&mut d), 0);
    let mut d = Driver::new(Platform::Android);
    enable(&mut d);
    d.publish("你好");
    ok(&d.send(Command::PauseLearning {
        class: learning::Class::FrequentWord,
        paused: true,
    }));
    let _ = select(&mut d);
    assert_eq!(count(&mut d), 0);
    let mut d = Driver::new(Platform::Android);
    enable(&mut d);
    d.publish("你好");
    ok(&select(&mut d));
    ok(&d.send(Command::DeleteLearning {
        class: learning::Class::FrequentWord,
        context: None,
        word: "你好".into(),
    }));
    assert_eq!(count(&mut d), 0);
}
#[test]
fn exposure_is_not_rejection_and_full_clear_removes_sidecar() {
    let mut d = Driver::new(Platform::Android);
    enable(&mut d);
    d.publish("你好");
    assert_eq!(count(&mut d), 0);
    ok(&d.send(Command::RejectRank32 {
        reading: "nihao".into(),
        word: "你好".into(),
    }));
    assert_eq!(count(&mut d), 1);
    ok(&d.send(Command::DeleteAllLearning));
    assert_eq!(count(&mut d), 0);
}
