use super::*;
fn stamp() -> Stamp {
    Stamp {
        session: 1,
        capture_epoch: 2,
        editor_epoch: 3,
        draft_token: 4,
        online_generation: 5,
        offline_generation: 6,
    }
}
fn lease() -> EditorLease {
    EditorLease {
        editor_epoch: 3,
        connection_token: 10,
        context_revision: 20,
        range: 0..0,
        selection: 0..0,
        expected_source: String::new(),
    }
}
#[test]
fn local_postprocessing_never_overwrites_user_edits_or_authorizes_writes() {
    let mut s = SpeechCoordinator::new(stamp(), None, 0).with_postprocess(postprocess::Options {
        punctuation: true,
        remove_fillers: true,
        code_scene: false,
    });
    event(
        &mut s,
        1,
        Event::UnalignedHypothesis {
            text: "嗯 今天好吗".into(),
            final_result: false,
        },
    );
    assert_eq!(s.raw_asr(), "嗯 今天好吗");
    assert_eq!(s.text, "今天好吗");
    event(
        &mut s,
        2,
        Event::UnalignedHypothesis {
            text: "嗯 今天好吗".into(),
            final_result: true,
        },
    );
    assert_eq!(s.text, "今天好吗？");
    assert_eq!(s.host, Host::DraftOnly);
    event(&mut s, 3, Event::UserEdit("用户保留 ￥12.30".into()));
    event(
        &mut s,
        4,
        Event::UnalignedHypothesis {
            text: "错误文本".into(),
            final_result: true,
        },
    );
    assert_eq!(s.text, "用户保留 ￥12.30");
    assert_eq!(s.raw_asr(), "嗯 今天好吗");
    assert!(s.lease.is_none());
}
fn session() -> SpeechCoordinator {
    SpeechCoordinator::new(stamp(), Some(lease()), 0)
}
fn event(s: &mut SpeechCoordinator, now: u64, e: Event) -> Vec<Action> {
    s.reduce(stamp(), now, e)
}
fn pcm(s: &mut SpeechCoordinator) {
    event(s, 10, Event::Pcm { samples: 0..16000 });
}
fn hypothesis(s: &mut SpeechCoordinator, now: u64, source: Source, text: &str, final_result: bool) {
    let base_revision = s.revision();
    event(
        s,
        now,
        Event::Hypothesis(Hypothesis {
            source,
            generation: if source == Source::Online { 5 } else { 6 },
            segment_revision: 1,
            base_revision,
            coverage: 0..16000,
            text: text.into(),
            final_result,
        }),
    );
}
fn ready() -> SpeechCoordinator {
    let mut s = session();
    pcm(&mut s);
    hypothesis(&mut s, 20, Source::Online, "好好", false);
    event(&mut s, 30, Event::Stop);
    s.advance(3030);
    s
}
#[test]
fn final_final_out_of_order_never_regresses_coverage_and_single_source_finishes() {
    for short_first in [false, true] {
        let mut s = session();
        pcm(&mut s);
        event(&mut s, 15, Event::Stop);
        for (i, short) in [short_first, !short_first].into_iter().enumerate() {
            let base_revision = s.revision();
            event(
                &mut s,
                20 + i as u64,
                Event::Hypothesis(Hypothesis {
                    source: if short {
                        Source::Offline
                    } else {
                        Source::Online
                    },
                    generation: if short { 6 } else { 5 },
                    segment_revision: 1,
                    base_revision,
                    coverage: if short { 0..8000 } else { 0..16000 },
                    text: if short { "short" } else { "complete" }.into(),
                    final_result: true,
                }),
            );
        }
        assert_eq!(s.text(), "complete");
        assert!(s.gaps().is_empty());
        assert_eq!(s.states().1, Asr::Ready);
        assert!(s.hypotheses.iter().all(Option::is_some));
    }
    let mut s = session().with_sources(true, false);
    pcm(&mut s);
    event(&mut s, 15, Event::Stop);
    hypothesis(&mut s, 20, Source::Online, "single", true);
    assert_eq!(s.states().1, Asr::Ready);
    assert!(!s.deadlines().iter().any(|d| d.stage == Stage::AsrDrain));
}
#[test]
fn resampling_vad_and_replay_return_to_original_capture_clock() {
    let map = SampleMap {
        capture_epoch: 2,
        local_origin: 100,
        capture_origin: 48000,
        local_rate: 16000,
        capture_rate: 48000,
    };
    assert_eq!(map.original(2, 100..16100), Some(48000..96000));
    assert_eq!(map.original(2, 100..101), Some(48000..48003));
    assert!(map.original(3, 100..101).is_none());
    assert!(map.original(2, 99..101).is_none());
    assert!(SampleMap {
        capture_origin: u64::MAX,
        ..map
    }
    .original(2, 100..101)
    .is_none());
    assert!(SampleMap {
        local_rate: 0,
        ..map
    }
    .original(2, 100..101)
    .is_none());
}
#[test]
fn microphone_requires_pcm_stale_and_early_timers_have_no_authority() {
    let mut s = session();
    let d = s.deadlines()[0];
    assert!(event(&mut s, 1499, Event::Timeout(d)).is_empty());
    assert_eq!(s.states().0, Capture::Starting);
    let actions = s.advance(1500);
    assert!(actions.contains(&Action::TimedOut(Stage::Microphone)));
    pcm(&mut s);
    assert_eq!(s.states().0, Capture::Closed);
    assert!(s.advance(9999).is_empty());
    assert!(s.confirm(1, 0, &lease()).is_none());
    let mut s = session();
    pcm(&mut s);
    assert!(event(&mut s, 1500, Event::Timeout(d)).is_empty());
    assert_eq!(s.states().0, Capture::Recording);
}
#[test]
fn independent_drain_and_polish_deadlines_preserve_last_usable_not_delta() {
    let mut s = ready();
    assert_eq!(s.text(), "好好");
    hypothesis(&mut s, 3031, Source::Offline, "迟到", true);
    assert_eq!(s.text(), "好好");
    event(&mut s, 4000, Event::BeginPolish);
    let old_first = *s
        .deadlines()
        .iter()
        .find(|d| d.stage == Stage::PolishFirst)
        .unwrap();
    let revision = s.revision();
    event(
        &mut s,
        4100,
        Event::PolishDelta {
            base_revision: revision,
            text: "不完整".into(),
        },
    );
    assert!(event(&mut s, 5200, Event::Timeout(old_first)).is_empty());
    event(
        &mut s,
        7900,
        Event::PolishDelta {
            base_revision: revision,
            text: "仍不完整".into(),
        },
    );
    assert!(s
        .advance(8000)
        .contains(&Action::TimedOut(Stage::PolishTotal)));
    assert_eq!(s.text(), "好好");
    assert_eq!(s.preview(), "");
    event(
        &mut s,
        8001,
        Event::PolishCompleted {
            base_revision: revision,
            text: "迟到润色".into(),
        },
    );
    assert_eq!(s.text(), "好好");
    assert!(s.confirm(7, revision, &lease()).is_some());
}
#[test]
fn first_event_timeout_eof_and_empty_completed_fall_back() {
    for mode in 0..3 {
        let mut s = ready();
        event(&mut s, 3100, Event::BeginPolish);
        let revision = s.revision();
        match mode {
            0 => {
                assert!(s
                    .advance(4300)
                    .contains(&Action::TimedOut(Stage::PolishFirst)));
            }
            1 => {
                event(&mut s, 3200, Event::PolishEof);
            }
            _ => {
                event(
                    &mut s,
                    3200,
                    Event::PolishCompleted {
                        base_revision: revision,
                        text: " ".into(),
                    },
                );
            }
        }
        assert_eq!(s.states().2, Polish::Fallback);
        assert_eq!(s.text(), "好好");
        assert!(s.deadlines().is_empty());
    }
}
#[test]
fn valid_completed_only_and_user_edit_wins() {
    let mut s = ready();
    event(&mut s, 3100, Event::BeginPolish);
    let revision = s.revision();
    event(
        &mut s,
        3200,
        Event::PolishCompleted {
            base_revision: revision,
            text: "好，好。".into(),
        },
    );
    assert_eq!(s.text(), "好，好。");
    assert_eq!(s.revision(), revision + 1);
    let mut s = ready();
    event(&mut s, 3100, Event::BeginPolish);
    let revision = s.revision();
    event(&mut s, 3200, Event::UserEdit("我的修改".into()));
    event(
        &mut s,
        3201,
        Event::PolishCompleted {
            base_revision: revision,
            text: "错误覆盖".into(),
        },
    );
    assert_eq!(s.text(), "我的修改");
    assert!(s.confirm(1, s.revision(), &lease()).is_none()); // lease invalidated by edit
    let mut fresh = lease();
    fresh.context_revision += 1;
    assert!(!s.renew_lease_for_confirmation(stamp(), revision, fresh.clone()));
    assert!(s.renew_lease_for_confirmation(stamp(), s.revision(), fresh.clone()));
    let effect = s.confirm(1, s.revision(), &fresh).unwrap();
    assert_eq!(effect.text, "我的修改");
    assert!(!s.renew_lease_for_confirmation(stamp(), s.revision(), fresh));
}
#[test]
fn unknown_host_result_never_retries_even_with_new_operation_id() {
    let mut s = ready();
    let revision = s.revision();
    let effect = s.confirm(42, revision, &lease()).unwrap();
    assert_eq!(effect.text, "好好");
    assert!(!s.acknowledge(42, Host::Unknown)); // not yet dispatched
    assert!(s.begin_effect(42, &lease()));
    assert!(!s.begin_effect(42, &lease()));
    assert!(!s.acknowledge(41, Host::Verified));
    assert!(s.acknowledge(42, Host::Unknown));
    assert!(!s.acknowledge(42, Host::Verified));
    for id in [42, 43] {
        assert!(s.confirm(id, revision, &lease()).is_none());
    }
    hypothesis(&mut s, 9999, Source::Offline, "再追加", true);
    assert_eq!(s.text(), "好好");
}
#[test]
fn editor_change_cancel_wrong_lease_and_stale_stamp_are_safe() {
    let mut s = ready();
    let r = s.revision();
    let mut wrong = lease();
    wrong.context_revision += 1;
    assert!(s.confirm(1, r, &wrong).is_none());
    let mut old = stamp();
    old.capture_epoch += 1;
    s.reduce(old, 4000, Event::Cancel);
    assert!(s.confirm(1, r, &lease()).is_some());
    assert!(s.begin_effect(1, &lease()));
    event(&mut s, 4100, Event::Cancel);
    assert_eq!(s.states().3, Host::Applying);
    assert!(s.acknowledge(1, Host::Unknown));
    for e in [Event::EditorChanged, Event::Cancel] {
        let mut s = ready();
        event(&mut s, 4000, e);
        assert_eq!(s.text(), "好好");
        assert!(s.confirm(1, s.revision(), &lease()).is_none());
    }
}
#[test]
fn cancel_or_editor_change_before_dispatch_revokes_pending_authority() {
    for e in [
        Event::Cancel,
        Event::EditorChanged,
        Event::UserEdit("新编辑".into()),
    ] {
        let mut s = ready();
        assert!(s.confirm(1, s.revision(), &lease()).is_some());
        event(&mut s, 4000, e);
        assert!(!s.begin_effect(1, &lease()));
        assert!(!s.acknowledge(1, Host::Verified));
        assert_eq!(s.text(), "好好");
    }
}
#[test]
fn continuous_asr_advances_without_retagging_base_and_rejects_replay_or_rollback() {
    let mut s = session();
    pcm(&mut s);
    for (sequence, end, text) in [
        (1, 8000, "好"),
        (2, 16000, "好好"),
        (1, 16000, "重放"),
        (3, 8000, "倒退"),
    ] {
        event(
            &mut s,
            20 + sequence,
            Event::Hypothesis(Hypothesis {
                source: Source::Online,
                generation: 5,
                segment_revision: sequence,
                base_revision: 0,
                coverage: 0..end,
                text: text.into(),
                final_result: false,
            }),
        );
    }
    assert_eq!(s.text(), "好好");
    assert_eq!(s.revision(), 2);
}
#[test]
fn retained_draft_storage_is_bounded_by_allocated_capacity() {
    let mut s = ready();
    let mut oversized = String::with_capacity(MAX_TEXT + 1);
    oversized.push('小');
    event(&mut s, 3100, Event::UserEdit(oversized));
    assert_eq!(s.text(), "好好");
    let mut invalid = lease();
    invalid.range = 0..1;
    assert!(!s.renew_lease_for_confirmation(stamp(), s.revision(), invalid));
}
#[test]
fn available_final_is_not_displaced_by_a_late_partial() {
    let mut s = session();
    pcm(&mut s);
    hypothesis(&mut s, 20, Source::Online, "完整结果", true);
    hypothesis(&mut s, 21, Source::Offline, "较低质量部分", false);
    assert_eq!(s.text(), "完整结果");
    event(&mut s, 30, Event::Stop);
    s.advance(3030);
    assert_eq!(s.text(), "完整结果");
}
#[test]
fn original_sample_timeline_gaps_replay_and_generations() {
    let mut s = session();
    pcm(&mut s);
    event(&mut s, 11, Event::Pcm { samples: 0..100 }); // replay is not new capture
    event(
        &mut s,
        12,
        Event::Pcm {
            samples: 17000..18000,
        },
    ); // reject discontinuity
    let bad = Hypothesis {
        source: Source::Online,
        generation: 4,
        segment_revision: 1,
        base_revision: 0,
        coverage: 0..16000,
        text: "错代".into(),
        final_result: true,
    };
    event(&mut s, 13, Event::Hypothesis(bad));
    assert_eq!(s.text(), "");
    event(
        &mut s,
        14,
        Event::Hypothesis(Hypothesis {
            source: Source::Online,
            generation: 5,
            segment_revision: 1,
            base_revision: 0,
            coverage: 100..15000,
            text: "好好".into(),
            final_result: true,
        }),
    );
    assert_eq!(s.gaps(), vec![0..100, 15000..16000]);
    event(&mut s, 15, Event::Stop);
    assert_eq!(s.states().1, Asr::Draining); // one final never means complete
    hypothesis(&mut s, 16, Source::Offline, "好好", true);
    assert_eq!(s.text(), "好好"); // never concatenate identical texts from two paths
    assert_eq!(s.gaps(), Vec::<Range<u64>>::new());
    assert_eq!(s.states().1, Asr::Ready);
}
#[test]
fn deterministic_adversarial_sequences_preserve_confirm_and_cancel_invariants() {
    // 100,000 deterministic interleavings; no external SDK/clock/audio/corpus.
    let mut seed = 123u64;
    for _ in 0..1000 {
        let mut s = ready();
        let mut issued = 0;
        let mut frozen = None;
        for tick in 0..100 {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            let now = 4000 + tick * 100;
            match seed % 7 {
                0 => {
                    if let Some(e) = s.confirm(seed, s.revision(), &lease()) {
                        issued += 1;
                        frozen = Some(e.text);
                    }
                }
                1 => {
                    event(&mut s, now, Event::BeginPolish);
                }
                2 => {
                    let revision = s.revision();
                    event(
                        &mut s,
                        now,
                        Event::PolishCompleted {
                            base_revision: revision,
                            text: "新草稿".into(),
                        },
                    );
                }
                3 => {
                    event(&mut s, now, Event::Cancel);
                }
                4 => {
                    event(&mut s, now, Event::EditorChanged);
                }
                5 => {
                    event(&mut s, now, Event::UserEdit("用户".into()));
                }
                _ => {
                    s.advance(now);
                }
            }
            assert!(issued <= 1);
            if let Some(text) = &frozen {
                assert_eq!(s.text(), text);
            }
        }
    }
}
