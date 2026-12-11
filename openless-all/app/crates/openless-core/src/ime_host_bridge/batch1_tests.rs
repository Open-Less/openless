use super::*;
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
