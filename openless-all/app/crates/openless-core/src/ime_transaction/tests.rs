use super::*;

fn normal() -> PrivacyPolicy {
    PrivacyPolicy {
        field: FieldKind::Normal,
        allow_personalization: true,
    }
}

fn session() -> ImeTransaction {
    let mut ime = ImeTransaction::new(SessionId(42));
    ime.enter_editor(normal(), Target::Verified).unwrap();
    ime.refresh(7..7, "nihao", "前文", "后文").unwrap();
    ime
}

fn publish(ime: &mut ImeTransaction, text: &str) -> u64 {
    let revision = ime.snapshot().unwrap().candidate_revision() + 1;
    ime.publish(
        ime.scope(),
        revision,
        CandidateSource::Local,
        vec![Candidate::new(CandidateId(1), text.into(), 0..5)],
    )
    .unwrap();
    revision
}

fn pending(ime: &mut ImeTransaction) {
    let lock = ime
        .preferred_press(ime.snapshot().unwrap().candidate_revision())
        .unwrap();
    ime.pending_commit(lock).unwrap();
}

fn write(ime: &mut ImeTransaction) -> HostWrite {
    match ime
        .host_write(ime.scope(), ime.replace_anchor(), Target::Verified)
        .unwrap()
    {
        Dispatch::Write(w) => w,
        Dispatch::Preview(_) => panic!("expected a verified host write"),
    }
}

#[test]
fn displayed_preferred_space_enter_and_raw_are_one_mapping() {
    let mut ime = session();
    let rev = publish(&mut ime, "你好");
    let snapshot = ime.snapshot().unwrap().clone();
    assert_eq!(snapshot.preferred().text(), "你好");
    assert_eq!(snapshot.raw().text(), "nihao");
    // Both key adapters use preferred_press; neither has a separate ranking decision.
    let space = ime.preferred_press(rev).unwrap();
    let enter = ime.preferred_press(rev).unwrap();
    assert_eq!(space.candidate.id, enter.candidate.id);
    assert_eq!(space.candidate.text, snapshot.preferred().text());
    ime.pending_commit(space).unwrap();
    let w = write(&mut ime);
    assert_eq!(w.text(), "你好");
    assert_eq!(w.consume_range, 0..5);
    assert_eq!(ime.ack(w.token, WriteResult::Applied).unwrap(), Some(0..5));
    assert_eq!(ime.phase(), Phase::Acked);
    assert_eq!(ime.pending_commit(enter), Err(Error::StaleScope));
    ime.refresh(9..9, "原始转写🙂", "", "").unwrap();
    let rev = ime.snapshot().unwrap().candidate_revision();
    let raw = ime.press(rev, CandidateId(0)).unwrap();
    ime.pending_commit(raw).unwrap();
    assert_eq!(write(&mut ime).text(), "原始转写🙂");
}

#[test]
fn asynchronous_reorder_cannot_change_pressed_candidate_even_if_id_reused() {
    let mut ime = session();
    let revision = publish(&mut ime, "你好");
    let lock = ime.press(revision, CandidateId(1)).unwrap();
    let newer = revision + 1;
    ime.publish(
        ime.scope(),
        newer,
        CandidateSource::Cloud,
        vec![Candidate::new(CandidateId(1), "拟好".into(), 0..2)],
    )
    .unwrap();
    assert_eq!(ime.snapshot().unwrap().preferred().text(), "拟好");
    // A stale keyboard rendering must not commit the new candidate accidentally.
    assert!(matches!(
        ime.preferred_press(revision),
        Err(Error::StaleRevision)
    ));
    ime.pending_commit(lock).unwrap();
    let w = write(&mut ime);
    assert_eq!(w.text(), "你好");
    assert_eq!(w.consume_range, 0..5);
    assert_eq!(w.candidate_revision, revision);
}

#[test]
fn fast_typing_rejects_old_results_and_pending_commits() {
    let mut ime = session();
    let scope = ime.scope();
    let rev = publish(&mut ime, "你好");
    let old_press = ime.press(rev, CandidateId(1)).unwrap();
    pending(&mut ime);
    ime.refresh(7..7, "nihaoma", "新上下文", "").unwrap();
    assert_eq!(ime.phase(), Phase::Cancelled);
    assert_eq!(ime.pending_commit(old_press), Err(Error::StaleScope));
    assert_eq!(
        ime.publish(scope, rev + 100, CandidateSource::Cloud, vec![]),
        Err(Error::StaleScope)
    );
    assert!(matches!(
        ime.host_write(scope, ime.replace_anchor(), Target::Verified),
        Err(Error::InvalidState)
    ));
    assert_eq!(ime.snapshot().unwrap().raw().text(), "nihaoma");
}

#[test]
fn focus_switch_clear_and_cursor_move_invalidate_locks_and_anchors() {
    for event in 0..4 {
        let mut ime = session();
        let rev = publish(&mut ime, "你好");
        let lock = ime.press(rev, CandidateId(1)).unwrap();
        let old_scope = ime.scope();
        let old_anchor = ime.replace_anchor();
        match event {
            0 => {
                ime.enter_editor(normal(), Target::Verified).unwrap();
            }
            1 => {
                ime.enter_editor(normal(), Target::Uncertain).unwrap();
            }
            2 => {
                ime.refresh(2..2, "nihao", "新", "文").unwrap();
            }
            _ => {
                ime.refresh(0..0, "", "", "").unwrap();
            }
        }
        assert_ne!(old_scope, ime.scope());
        assert_ne!(old_anchor, ime.replace_anchor());
        assert_eq!(ime.pending_commit(lock), Err(Error::StaleScope));
        assert_eq!(
            ime.publish(old_scope, rev + 1, CandidateSource::Cloud, vec![]),
            Err(Error::StaleScope)
        );
        if event < 2 {
            assert!(ime.snapshot().is_none());
            assert!(ime.context().is_none());
        }
    }
}

#[test]
fn backspace_refreshes_bounded_unicode_context_and_selection_anchor() {
    let mut ime = session();
    let old = ime.scope();
    let before = "🙂".repeat(200);
    let after = "界".repeat(180);
    ime.refresh(3..6, "niha", &before, &after).unwrap();
    assert_ne!(old, ime.scope());
    let (left, right) = ime.context().unwrap();
    assert_eq!(left.chars().count(), 128);
    assert_eq!(right.chars().count(), 128);
    assert_eq!(ime.replace_anchor().start, 3);
    assert_eq!(ime.replace_anchor().end, 6);
    assert_eq!(ime.snapshot().unwrap().raw().consume_range(), 0..4);
}

#[test]
fn out_of_order_and_invalid_candidates_are_rejected_atomically() {
    let mut ime = session();
    let rev = publish(&mut ime, "你好");
    assert_eq!(
        ime.publish(ime.scope(), rev, CandidateSource::Local, vec![]),
        Err(Error::StaleRevision)
    );
    assert_eq!(
        ime.publish(ime.scope(), rev - 1, CandidateSource::Cloud, vec![]),
        Err(Error::StaleRevision)
    );
    for (candidates, error) in [
        (
            vec![Candidate::new(CandidateId(0), "冒名原文".into(), 0..5)],
            Error::InvalidCandidate,
        ),
        (
            vec![
                Candidate::new(CandidateId(1), "a".into(), 0..5),
                Candidate::new(CandidateId(1), "b".into(), 0..5),
            ],
            Error::InvalidCandidate,
        ),
        (
            vec![Candidate::new(CandidateId(1), "a".into(), 0..6)],
            Error::InvalidRange,
        ),
        (
            vec![Candidate::new(CandidateId(1), "a".into(), 1..3)],
            Error::InvalidRange,
        ),
        (
            vec![Candidate::new(CandidateId(1), "a".into(), 0..0)],
            Error::InvalidRange,
        ),
    ] {
        assert_eq!(
            ime.publish(ime.scope(), rev + 1, CandidateSource::Local, candidates),
            Err(error)
        );
        assert_eq!(ime.snapshot().unwrap().candidate_revision(), rev);
        assert_eq!(ime.snapshot().unwrap().preferred().text(), "你好");
    }
    assert!(matches!(
        ime.press(rev, CandidateId(99)),
        Err(Error::InvalidCandidate)
    ));
}

#[test]
fn known_failed_write_can_retry_only_exact_transaction_with_new_attempt() {
    let mut ime = session();
    publish(&mut ime, "你好");
    pending(&mut ime);
    assert_eq!(ime.phase(), Phase::PendingCommit);
    let first = write(&mut ime);
    assert_eq!(ime.phase(), Phase::HostWrite);
    assert!(matches!(
        ime.host_write(ime.scope(), ime.replace_anchor(), Target::Verified),
        Err(Error::InvalidState)
    ));
    assert_eq!(ime.ack(first.token, WriteResult::NotApplied).unwrap(), None);
    assert_eq!(ime.phase(), Phase::Retryable);
    let retry = write(&mut ime);
    assert_eq!(retry.token.transaction_id, first.token.transaction_id);
    assert_eq!(retry.token.attempt, first.token.attempt + 1);
    assert_eq!(retry.text(), first.text());
    assert_eq!(
        ime.ack(first.token, WriteResult::Applied),
        Err(Error::StaleRevision)
    );
    assert_eq!(
        ime.ack(retry.token, WriteResult::Applied).unwrap(),
        Some(0..5)
    );
    assert_eq!(
        ime.ack(retry.token, WriteResult::Applied),
        Err(Error::InvalidState)
    );
}

#[test]
fn outcome_unknown_is_a_barrier_across_focus_cancel_and_refresh() {
    let mut ime = session();
    pending(&mut ime);
    let w = write(&mut ime);
    ime.ack(w.token, WriteResult::OutcomeUnknown).unwrap();
    assert_eq!(ime.phase(), Phase::OutcomeUnknown);
    assert_eq!(ime.cancel(), Err(Error::Busy));
    assert!(matches!(
        ime.host_write(ime.scope(), ime.replace_anchor(), Target::Verified),
        Err(Error::InvalidState)
    ));
    ime.enter_editor(normal(), Target::Verified).unwrap();
    ime.refresh(1..1, "new", "", "").unwrap();
    let lock = ime
        .preferred_press(ime.snapshot().unwrap().candidate_revision())
        .unwrap();
    assert_eq!(ime.pending_commit(lock), Err(Error::Busy));
    assert_eq!(
        ime.ack(w.token, WriteResult::Applied),
        Err(Error::InvalidState)
    );
    let scope = ime.scope();
    ime.reconcile_unknown(normal(), Target::Verified).unwrap();
    assert!(ime.scope().editor_generation > scope.editor_generation);
    assert!(ime.snapshot().is_none());
    ime.refresh(1..1, "verified new", "", "").unwrap();
    pending(&mut ime);
    assert_ne!(write(&mut ime).token.transaction_id, w.token.transaction_id);
}

#[test]
fn delayed_ack_after_focus_change_never_consumes_new_composition() {
    for outcome in [
        WriteResult::Applied,
        WriteResult::NotApplied,
        WriteResult::OutcomeUnknown,
    ] {
        let mut ime = session();
        pending(&mut ime);
        let w = write(&mut ime);
        assert_eq!(ime.cancel(), Err(Error::Busy));
        ime.enter_editor(normal(), Target::Verified).unwrap();
        ime.refresh(0..0, "other editor", "", "").unwrap();
        assert_eq!(ime.ack(w.token, outcome).unwrap(), None);
        assert_eq!(ime.snapshot().unwrap().raw().text(), "other editor");
        let expected = match outcome {
            WriteResult::Applied => Phase::Acked,
            WriteResult::NotApplied => Phase::Cancelled,
            WriteResult::OutcomeUnknown => Phase::OutcomeUnknown,
        };
        assert_eq!(ime.phase(), expected);
    }
}

#[test]
fn typing_during_write_keeps_barrier_and_never_consumes_unrelated_input() {
    let mut ime = session();
    pending(&mut ime);
    let w = write(&mut ime);
    ime.refresh(7..7, "nihaoma", "", "").unwrap();
    let lock = ime
        .preferred_press(ime.snapshot().unwrap().candidate_revision())
        .unwrap();
    assert_eq!(ime.pending_commit(lock), Err(Error::Busy));
    assert_eq!(ime.ack(w.token, WriteResult::Applied).unwrap(), None);
    assert!(
        ime.snapshot().is_none(),
        "must rebase composition after an overlapping write"
    );
    ime.refresh(9..9, "ma", "你好", "").unwrap();
    pending(&mut ime);
    assert_eq!(write(&mut ime).text(), "ma");
}

#[test]
fn uncertain_target_returns_preview_not_a_host_write() {
    for initially_verified in [true, false] {
        let mut ime = session();
        if !initially_verified {
            ime.enter_editor(normal(), Target::Uncertain).unwrap();
            ime.refresh(0..0, "nihao", "", "").unwrap();
        }
        publish(&mut ime, "你好");
        pending(&mut ime);
        let target = if initially_verified {
            Target::Uncertain
        } else {
            Target::Verified
        };
        match ime
            .host_write(ime.scope(), ime.replace_anchor(), target)
            .unwrap()
        {
            Dispatch::Preview(p) => assert_eq!(p.text(), "你好"),
            Dispatch::Write(_) => panic!("uncertain target must not be written"),
        }
        assert_eq!(ime.phase(), Phase::Cancelled);
    }
}

#[test]
fn stale_host_scope_anchor_or_ack_token_does_not_mutate_transaction() {
    let mut ime = session();
    pending(&mut ime);
    let mut bad_anchor = ime.replace_anchor();
    bad_anchor.start += 1;
    assert!(matches!(
        ime.host_write(ime.scope(), bad_anchor, Target::Verified),
        Err(Error::StaleScope)
    ));
    assert_eq!(ime.phase(), Phase::PendingCommit);
    let w = write(&mut ime);
    let mut token = w.token;
    token.session_id = SessionId(99);
    assert_eq!(
        ime.ack(token, WriteResult::Applied),
        Err(Error::StaleRevision)
    );
    assert_eq!(ime.phase(), Phase::HostWrite);
    ime.ack(w.token, WriteResult::Applied).unwrap();
}

#[test]
fn restricted_fields_are_raw_only_without_context_cloud_learning_or_logs() {
    for field in [FieldKind::Password, FieldKind::Unknown] {
        let mut ime = session();
        let old_scope = ime.scope();
        let old_lock = ime
            .preferred_press(ime.snapshot().unwrap().candidate_revision())
            .unwrap();
        ime.enter_editor(
            PrivacyPolicy {
                field,
                allow_personalization: true,
            },
            Target::Verified,
        )
        .unwrap();
        for usage in [
            DataUse::LocalCandidates,
            DataUse::CloudCandidates,
            DataUse::Context,
            DataUse::Learning,
            DataUse::ContentLog,
        ] {
            assert!(!ime.policy().permits(usage));
        }
        assert_eq!(
            ime.refresh(0..0, "secret", "private", ""),
            Err(Error::PrivacyDenied)
        );
        assert!(ime.context().is_none());
        assert!(ime.snapshot().is_none());
        ime.refresh(0..0, "secret", "", "").unwrap();
        assert!(ime.context().is_none());
        for source in [CandidateSource::Local, CandidateSource::Cloud] {
            assert_eq!(
                ime.publish(ime.scope(), 999, source, vec![]),
                Err(Error::PrivacyDenied)
            );
        }
        assert_eq!(ime.pending_commit(old_lock), Err(Error::StaleScope));
        assert_eq!(
            ime.publish(old_scope, 1000, CandidateSource::Cloud, vec![]),
            Err(Error::StaleScope)
        );
        pending(&mut ime);
        assert_eq!(write(&mut ime).text(), "secret");
    }
}

#[test]
fn no_personalization_disables_learning_but_not_normal_candidates() {
    let mut ime = session();
    ime.enter_editor(
        PrivacyPolicy {
            field: FieldKind::Normal,
            allow_personalization: false,
        },
        Target::Verified,
    )
    .unwrap();
    ime.refresh(0..0, "nihao", "上下文", "").unwrap();
    assert!(ime.policy().permits(DataUse::Context));
    assert!(ime.policy().permits(DataUse::LocalCandidates));
    assert!(ime.policy().permits(DataUse::CloudCandidates));
    assert!(!ime.policy().permits(DataUse::Learning));
    assert!(!ime.policy().permits(DataUse::ContentLog));
    publish(&mut ime, "你好");
}

#[test]
fn cancel_before_dispatch_invalidates_all_locks_and_drops_pending() {
    let mut ime = session();
    let lock = ime
        .preferred_press(ime.snapshot().unwrap().candidate_revision())
        .unwrap();
    pending(&mut ime);
    ime.cancel().unwrap();
    assert_eq!(ime.phase(), Phase::Cancelled);
    assert!(ime.snapshot().is_none());
    assert!(ime.context().is_none());
    assert_eq!(ime.pending_commit(lock), Err(Error::StaleScope));
}

#[test]
fn malformed_refresh_and_counter_exhaustion_fail_closed() {
    let mut ime = session();
    let scope = ime.scope();
    assert_eq!(ime.refresh(4..3, "", "", ""), Err(Error::InvalidRange));
    assert_eq!(ime.scope(), scope);
    ime.next_revision = u64::MAX;
    assert_eq!(ime.refresh(0..0, "", "", ""), Err(Error::CounterExhausted));
    assert!(ime.snapshot().is_none());
    ime.scope.editor_generation = u64::MAX;
    assert_eq!(
        ime.enter_editor(normal(), Target::Verified),
        Err(Error::CounterExhausted)
    );
}

#[test]
fn learning_is_one_shot_and_only_after_confirmed_current_allowed_candidate() {
    let mut ime = session();
    publish(&mut ime, "你好");
    pending(&mut ime);
    assert!(ime.take_learning().is_none());
    let w = write(&mut ime);
    assert!(ime.take_learning().is_none());
    ime.ack(w.token, WriteResult::NotApplied).unwrap();
    assert!(ime.take_learning().is_none());
    let w = write(&mut ime);
    ime.ack(w.token, WriteResult::Applied).unwrap();
    let sample = ime
        .take_learning()
        .expect("confirmed non-raw candidate may be learned");
    assert_eq!(sample.text(), "你好");
    assert_eq!(sample.candidate_id, CandidateId(1));
    assert_eq!(
        sample.scope.editor_generation,
        ime.scope().editor_generation
    );
    assert!(ime.take_learning().is_none());
}

#[test]
fn learning_denied_for_raw_restricted_disabled_unknown_stale_and_preview() {
    for scenario in 0..8 {
        let mut ime = session();
        match scenario {
            1 => {
                ime.enter_editor(
                    PrivacyPolicy {
                        field: FieldKind::Password,
                        allow_personalization: true,
                    },
                    Target::Verified,
                )
                .unwrap();
                ime.refresh(0..0, "secret", "", "").unwrap();
            }
            2 => {
                ime.enter_editor(
                    PrivacyPolicy {
                        field: FieldKind::Normal,
                        allow_personalization: false,
                    },
                    Target::Verified,
                )
                .unwrap();
                ime.refresh(0..0, "nihao", "", "").unwrap();
                publish(&mut ime, "你好");
            }
            _ if scenario != 0 => {
                publish(&mut ime, "你好");
            }
            _ => {}
        }
        pending(&mut ime);
        if scenario == 5 {
            assert!(matches!(
                ime.host_write(ime.scope(), ime.replace_anchor(), Target::Uncertain)
                    .unwrap(),
                Dispatch::Preview(_)
            ));
        } else {
            let w = write(&mut ime);
            if scenario == 4 {
                ime.enter_editor(normal(), Target::Verified).unwrap();
            }
            let outcome = if scenario == 3 {
                WriteResult::OutcomeUnknown
            } else {
                WriteResult::Applied
            };
            ime.ack(w.token, outcome).unwrap();
            if scenario == 6 {
                ime.refresh(9..9, "new", "", "").unwrap();
            }
            if scenario == 7 {
                ime.enter_editor(
                    PrivacyPolicy {
                        field: FieldKind::Unknown,
                        allow_personalization: false,
                    },
                    Target::Uncertain,
                )
                .unwrap();
            }
        }
        assert!(ime.take_learning().is_none(), "scenario {scenario}");
    }
}

#[test]
fn partial_prefix_consumption_preserves_suffix_until_ack_and_refresh() {
    let mut ime = session();
    let rev = ime.snapshot().unwrap().candidate_revision() + 1;
    ime.publish(
        ime.scope(),
        rev,
        CandidateSource::Local,
        vec![Candidate::new(CandidateId(2), "你".into(), 0..2)],
    )
    .unwrap();
    pending(&mut ime);
    let w = write(&mut ime);
    assert_eq!(w.text(), "你");
    assert_eq!(ime.snapshot().unwrap().raw().text(), "nihao");
    assert_eq!(ime.ack(w.token, WriteResult::Applied).unwrap(), Some(0..2));
    assert!(ime.snapshot().is_none());
    ime.refresh(8..8, "hao", "你", "").unwrap();
    assert_eq!(ime.snapshot().unwrap().raw().text(), "hao");
}

#[test]
fn empty_composition_cannot_erase_a_selection_via_raw_commit() {
    let mut ime = session();
    ime.refresh(0..4, "", "", "").unwrap();
    let lock = ime
        .preferred_press(ime.snapshot().unwrap().candidate_revision())
        .unwrap();
    assert_eq!(ime.pending_commit(lock), Err(Error::InvalidRange));
}

/// Fixed event trace baseline: no clock, network, random seed, platform, or executor dependency.
#[test]
fn deterministic_baseline_1000_fast_input_reorder_click_ack_cycles() {
    let mut ime = session();
    let mut applied = 0;
    let mut rejected = 0;
    for n in 0..1000 {
        ime.refresh(n..n, "nihao", "前", "后").unwrap();
        let scope = ime.scope();
        let rev = publish(&mut ime, "你好");
        let pressed = ime.press(rev, CandidateId(1)).unwrap();
        publish(&mut ime, "拟好");
        if n % 5 == 0 {
            ime.refresh(n..n, "nihaoma", "", "").unwrap();
            assert_eq!(ime.pending_commit(pressed), Err(Error::StaleScope));
            assert_eq!(
                ime.publish(scope, rev + 100, CandidateSource::Cloud, vec![]),
                Err(Error::StaleScope)
            );
            rejected += 1;
        } else {
            ime.pending_commit(pressed).unwrap();
            let w = write(&mut ime);
            assert_eq!(w.text(), "你好");
            assert_eq!(ime.ack(w.token, WriteResult::Applied).unwrap(), Some(0..5));
            applied += 1;
        }
    }
    assert_eq!((applied, rejected), (800, 200));
}
