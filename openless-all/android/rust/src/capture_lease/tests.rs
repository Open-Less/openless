use super::*;

fn owner(origin: CaptureOrigin) -> OwnerEvidence {
    OwnerEvidence {
        origin,
        owner_generation: 1,
        target_epoch: if origin == CaptureOrigin::Ime { 9 } else { 0 },
        active: true,
        visible_resumed: origin == CaptureOrigin::Main,
        window_attached: origin == CaptureOrigin::Overlay,
    }
}
fn action(origin: CaptureOrigin, number: u64) -> UserAction {
    let owner = owner(origin);
    UserAction {
        origin,
        request_id: number,
        owner_generation: owner.owner_generation,
        target_epoch: owner.target_epoch,
        permission_epoch: 1,
        action_id: number,
    }
}
fn registry(origin: CaptureOrigin) -> CaptureLeaseRegistry {
    let r = CaptureLeaseRegistry::new();
    r.set_permission(1, true).unwrap();
    r.set_owner(owner(origin)).unwrap();
    r
}
fn begin(
    r: &CaptureLeaseRegistry,
    origin: CaptureOrigin,
    number: u64,
    now: Instant,
) -> AdmissionId {
    r.begin(action(origin, number), now, Duration::from_secs(10))
        .unwrap()
}
fn receipt(id: AdmissionId, action: UserAction, generation: u64) -> PromotionReceipt {
    PromotionReceipt {
        admission_id: id,
        origin: action.origin,
        request_id: action.request_id,
        owner_generation: action.owner_generation,
        target_epoch: action.target_epoch,
        permission_epoch: action.permission_epoch,
        service_generation: generation,
    }
}
fn live(origin: CaptureOrigin, service: Option<u64>) -> LiveEvidence {
    LiveEvidence {
        owner: owner(origin),
        permission_epoch: 1,
        permission_granted: true,
        promoted_service_generation: service,
    }
}

#[test]
fn bootstrap_or_unknown_session_never_auto_admits() {
    let r = CaptureLeaseRegistry::new();
    let now = Instant::now();
    assert!(r
        .authorize(SessionId::new(), now, live(CaptureOrigin::Main, None))
        .is_err());
    assert!(r
        .begin(action(CaptureOrigin::Main, 1), now, Duration::from_secs(1))
        .is_err());
    assert!(!r.is_quarantined());
}
#[test]
fn main_visible_admission_binds_exactly_once_and_authorize_is_read_only() {
    let r = registry(CaptureOrigin::Main);
    let now = Instant::now();
    let id = begin(&r, CaptureOrigin::Main, 1, now);
    let session = SessionId::new();
    r.bind(id, session, now).unwrap();
    r.authorize(session, now, live(CaptureOrigin::Main, None))
        .unwrap();
    r.authorize(session, now, live(CaptureOrigin::Main, None))
        .unwrap();
    assert!(r.bind(id, SessionId::new(), now).is_err());
    assert!(r
        .authorize(SessionId::new(), now, live(CaptureOrigin::Main, None))
        .is_err());
    assert_eq!(r.identity(session).unwrap().admission_id, id);
}
#[test]
fn permission_backend_or_current_ime_alone_cannot_capture() {
    for origin in [CaptureOrigin::Ime, CaptureOrigin::Overlay] {
        let r = registry(origin);
        let now = Instant::now();
        let id = begin(&r, origin, 1, now);
        // No promoted receipt: even active IME or attached overlay is not permission.
        assert!(r.bind(id, SessionId::new(), now).is_err());
        // Merely saying that a service generation exists in live state does not admit.
        assert!(r
            .authorize(SessionId::new(), now, live(origin, Some(1)))
            .is_err());
    }
}
#[test]
fn queued_promotion_never_counts_as_success_and_matching_receipt_does() {
    let r = registry(CaptureOrigin::Ime);
    let now = Instant::now();
    let id = begin(&r, CaptureOrigin::Ime, 1, now);
    let session = SessionId::new();
    assert!(r.bind(id, session, now).is_err());
    r.promoted(receipt(id, action(CaptureOrigin::Ime, 1), 20), now)
        .unwrap();
    r.bind(id, session, now).unwrap();
    r.authorize(session, now, live(CaptureOrigin::Ime, Some(20)))
        .unwrap();
    assert!(r
        .authorize(session, now, live(CaptureOrigin::Ime, None))
        .is_err());
    assert!(r
        .authorize(session, now, live(CaptureOrigin::Ime, Some(19)))
        .is_err());
}
#[test]
fn promotion_identity_and_duplicates_are_rejected_without_stealing_service() {
    let r = registry(CaptureOrigin::Overlay);
    let now = Instant::now();
    let id = begin(&r, CaptureOrigin::Overlay, 1, now);
    let p = receipt(id, action(CaptureOrigin::Overlay, 1), 10);
    for wrong in [
        PromotionReceipt { request_id: 2, ..p },
        PromotionReceipt {
            origin: CaptureOrigin::Main,
            ..p
        },
        PromotionReceipt {
            target_epoch: 2,
            ..p
        },
        PromotionReceipt {
            permission_epoch: 2,
            ..p
        },
        PromotionReceipt {
            owner_generation: 2,
            ..p
        },
    ] {
        assert!(r.promoted(wrong, now).is_err());
    }
    r.promoted(p, now).unwrap();
    assert!(r.promoted(p, now).is_err());
    let session = SessionId::new();
    r.bind(id, session, now).unwrap();
    r.authorize(session, now, live(CaptureOrigin::Overlay, Some(10)))
        .unwrap();
}
#[test]
fn duplicate_or_expired_user_actions_cannot_be_replayed() {
    let r = registry(CaptureOrigin::Main);
    let now = Instant::now();
    let id = begin(&r, CaptureOrigin::Main, 1, now);
    assert!(r
        .begin(action(CaptureOrigin::Main, 1), now, Duration::from_secs(1))
        .is_err());
    assert!(r
        .bind(id, SessionId::new(), now + Duration::from_secs(10))
        .is_err());
    assert!(r
        .begin(action(CaptureOrigin::Main, 2), now, Duration::ZERO)
        .is_err());
    assert!(r
        .begin(action(CaptureOrigin::Main, 2), now, Duration::from_secs(31))
        .is_err());
}
#[test]
fn permission_regrant_does_not_revive_consumed_or_bound_requests() {
    let r = registry(CaptureOrigin::Main);
    let now = Instant::now();
    let id = begin(&r, CaptureOrigin::Main, 1, now);
    let session = SessionId::new();
    r.bind(id, session, now).unwrap();
    let revocations = r.set_permission(2, false).unwrap();
    assert_eq!(revocations.len(), 1);
    assert_eq!(revocations[0].session_to_cancel, Some(session));
    r.set_permission(3, true).unwrap();
    assert!(r
        .authorize(
            session,
            now,
            LiveEvidence {
                permission_epoch: 3,
                ..live(CaptureOrigin::Main, None)
            }
        )
        .is_err());
    assert!(r
        .begin(
            UserAction {
                permission_epoch: 3,
                ..action(CaptureOrigin::Main, 1)
            },
            now,
            Duration::from_secs(1)
        )
        .is_err());
}
#[test]
fn failed_permission_attempt_consumes_action_instead_of_auto_replaying_after_prompt() {
    let r = CaptureLeaseRegistry::new();
    let now = Instant::now();
    r.set_owner(owner(CaptureOrigin::Main)).unwrap();
    assert!(r
        .begin(action(CaptureOrigin::Main, 1), now, Duration::from_secs(1))
        .is_err());
    r.set_permission(1, true).unwrap();
    assert!(r
        .begin(action(CaptureOrigin::Main, 1), now, Duration::from_secs(1))
        .is_err());
    begin(&r, CaptureOrigin::Main, 2, now);
}
#[test]
fn invisible_main_attempt_does_not_replay_on_resume() {
    let r = registry(CaptureOrigin::Main);
    let now = Instant::now();
    r.set_owner(OwnerEvidence {
        visible_resumed: false,
        ..owner(CaptureOrigin::Main)
    })
    .unwrap();
    assert!(r
        .begin(action(CaptureOrigin::Main, 1), now, Duration::from_secs(1))
        .is_err());
    r.set_owner(owner(CaptureOrigin::Main)).unwrap();
    assert!(r
        .begin(action(CaptureOrigin::Main, 1), now, Duration::from_secs(1))
        .is_err());
}
#[test]
fn live_permission_and_target_are_rechecked_not_copied_from_binding() {
    let r = registry(CaptureOrigin::Ime);
    let now = Instant::now();
    let id = begin(&r, CaptureOrigin::Ime, 1, now);
    r.promoted(receipt(id, action(CaptureOrigin::Ime, 1), 3), now)
        .unwrap();
    let session = SessionId::new();
    r.bind(id, session, now).unwrap();
    assert!(r
        .authorize(
            session,
            now,
            LiveEvidence {
                permission_granted: false,
                ..live(CaptureOrigin::Ime, Some(3))
            }
        )
        .is_err());
    assert!(r
        .authorize(
            session,
            now,
            LiveEvidence {
                owner: OwnerEvidence {
                    target_epoch: 10,
                    ..owner(CaptureOrigin::Ime)
                },
                ..live(CaptureOrigin::Ime, Some(3))
            }
        )
        .is_err());
    assert!(r
        .authorize(
            session,
            now,
            LiveEvidence {
                owner: OwnerEvidence {
                    active: false,
                    ..owner(CaptureOrigin::Ime)
                },
                ..live(CaptureOrigin::Ime, Some(3))
            }
        )
        .is_err());
}
#[test]
fn replacing_owner_or_target_revokes_old_session_not_new_owner() {
    let r = registry(CaptureOrigin::Ime);
    let now = Instant::now();
    let id = begin(&r, CaptureOrigin::Ime, 1, now);
    r.promoted(receipt(id, action(CaptureOrigin::Ime, 1), 1), now)
        .unwrap();
    let session = SessionId::new();
    r.bind(id, session, now).unwrap();
    let revoked = r
        .set_owner(OwnerEvidence {
            target_epoch: 10,
            ..owner(CaptureOrigin::Ime)
        })
        .unwrap();
    assert_eq!(revoked[0].session_to_cancel, Some(session));
    assert!(r.set_owner(owner(CaptureOrigin::Ime)).is_err());
    assert!(r
        .authorize(session, now, live(CaptureOrigin::Ime, Some(1)))
        .is_err());
}
#[test]
fn loss_of_main_ui_requires_an_already_promoted_matching_service() {
    for promoted in [false, true] {
        let r = registry(CaptureOrigin::Main);
        let now = Instant::now();
        let id = begin(&r, CaptureOrigin::Main, 1, now);
        let session = SessionId::new();
        r.bind(id, session, now).unwrap();
        if promoted {
            r.promoted(receipt(id, action(CaptureOrigin::Main, 1), 7), now)
                .unwrap();
        }
        let background = OwnerEvidence {
            visible_resumed: false,
            ..owner(CaptureOrigin::Main)
        };
        let revoked = r.set_owner(background).unwrap();
        if promoted {
            assert!(revoked.is_empty());
            r.authorize(
                session,
                now,
                LiveEvidence {
                    owner: background,
                    ..live(CaptureOrigin::Main, Some(7))
                },
            )
            .unwrap();
        } else {
            assert_eq!(revoked[0].session_to_cancel, Some(session));
        }
    }
}
#[test]
fn revoke_or_core_terminal_is_not_a_release_permit() {
    let r = registry(CaptureOrigin::Overlay);
    let now = Instant::now();
    let id = begin(&r, CaptureOrigin::Overlay, 1, now);
    r.promoted(receipt(id, action(CaptureOrigin::Overlay, 1), 1), now)
        .unwrap();
    let session = SessionId::new();
    r.bind(id, session, now).unwrap();
    assert_eq!(
        r.revoke_request(id).unwrap()[0].session_to_cancel,
        Some(session)
    );
    assert!(r.abandon_unbound(id).is_err());
    let next = begin(&r, CaptureOrigin::Overlay, 2, now);
    assert!(r
        .promoted(receipt(next, action(CaptureOrigin::Overlay, 2), 2), now)
        .is_err());
    let released = r.released(session, Ok(())).unwrap();
    assert!(
        matches!(released, ReleaseDisposition::Confirmed(ReleasePermit { identity: LeaseIdentity { service_generation: Some(1), session_id: Some(s), .. } }) if s == session)
    );
    r.promoted(receipt(next, action(CaptureOrigin::Overlay, 2), 2), now)
        .unwrap();
}
#[test]
fn typed_release_error_quarantines_globally_and_stale_ok_cannot_clear_it() {
    let r = registry(CaptureOrigin::Ime);
    let now = Instant::now();
    let id = begin(&r, CaptureOrigin::Ime, 1, now);
    r.promoted(receipt(id, action(CaptureOrigin::Ime, 1), 1), now)
        .unwrap();
    let session = SessionId::new();
    r.bind(id, session, now).unwrap();
    assert!(matches!(
        r.released(session, Err(invalid("SDK release unknown")))
            .unwrap(),
        ReleaseDisposition::Quarantined { .. }
    ));
    assert!(r.is_quarantined());
    assert!(r.released(session, Ok(())).is_err());
    r.set_owner(owner(CaptureOrigin::Main)).unwrap();
    assert!(r
        .begin(action(CaptureOrigin::Main, 1), now, Duration::from_secs(1))
        .is_err());
}
#[test]
fn old_release_and_old_service_destroy_never_affect_new_owner() {
    let r = registry(CaptureOrigin::Ime);
    let now = Instant::now();
    let a = begin(&r, CaptureOrigin::Ime, 1, now);
    let old = SessionId::new();
    r.promoted(receipt(a, action(CaptureOrigin::Ime, 1), 10), now)
        .unwrap();
    r.bind(a, old, now).unwrap();
    r.released(old, Ok(())).unwrap();
    let b = begin(&r, CaptureOrigin::Ime, 2, now);
    let current = SessionId::new();
    r.promoted(receipt(b, action(CaptureOrigin::Ime, 2), 11), now)
        .unwrap();
    r.bind(b, current, now).unwrap();
    assert!(r.service_destroyed(10).unwrap().is_empty());
    assert!(r
        .released(old, Err(invalid("late old release error")))
        .is_err());
    assert!(!r.is_quarantined());
    assert!(r.released(SessionId::new(), Ok(())).is_err());
    r.authorize(current, now, live(CaptureOrigin::Ime, Some(11)))
        .unwrap();
    assert_eq!(
        r.service_destroyed(11).unwrap()[0].session_to_cancel,
        Some(current)
    );
    assert!(r
        .authorize(current, now, live(CaptureOrigin::Ime, Some(11)))
        .is_err());
}
#[test]
fn independent_origin_revocation_cannot_cancel_another_producer() {
    let r = registry(CaptureOrigin::Main);
    r.set_owner(owner(CaptureOrigin::Ime)).unwrap();
    let now = Instant::now();
    let a = begin(&r, CaptureOrigin::Main, 1, now);
    let main = SessionId::new();
    r.bind(a, main, now).unwrap();
    let b = begin(&r, CaptureOrigin::Ime, 1, now);
    let revoked = r.revoke_owner(CaptureOrigin::Ime, 1).unwrap();
    assert_eq!(revoked.len(), 1);
    assert_eq!(revoked[0].identity.admission_id, b);
    assert_eq!(revoked[0].session_to_cancel, None);
    r.authorize(main, now, live(CaptureOrigin::Main, None))
        .unwrap();
}
#[test]
fn unbound_abandon_prevents_late_core_bind_and_is_the_only_early_safe_retire() {
    let r = registry(CaptureOrigin::Ime);
    let now = Instant::now();
    let a = begin(&r, CaptureOrigin::Ime, 1, now);
    r.promoted(receipt(a, action(CaptureOrigin::Ime, 1), 1), now)
        .unwrap();
    let permit = r.abandon_unbound(a).unwrap();
    assert_eq!(permit.identity.session_id, None);
    assert_eq!(permit.identity.service_generation, Some(1));
    assert!(r.bind(a, SessionId::new(), now).is_err());
    assert!(r.abandon_unbound(a).is_err());
}
#[test]
fn actual_started_ack_allows_long_capture_but_not_revoked_capture() {
    let r = registry(CaptureOrigin::Main);
    let now = Instant::now();
    let a = begin(&r, CaptureOrigin::Main, 1, now);
    let session = SessionId::new();
    r.bind(a, session, now).unwrap();
    r.capture_started(session, now).unwrap();
    r.authorize(
        session,
        now + Duration::from_secs(3600),
        live(CaptureOrigin::Main, None),
    )
    .unwrap();
    r.revoke_request(a).unwrap();
    assert!(r.capture_started(session, now).is_err());
    assert!(r
        .authorize(session, now, live(CaptureOrigin::Main, None))
        .is_err());
}
#[test]
fn unopened_start_settlement_requires_exact_pending_identity() {
    let r = registry(CaptureOrigin::Main);
    let now = Instant::now();
    let a = begin(&r, CaptureOrigin::Main, 1, now);
    let session = SessionId::new();
    r.bind(a, session, now).unwrap();
    assert!(r
        .settle_start_without_native_capture(a, SessionId::new())
        .is_err());
    r.capture_started(session, now).unwrap();
    assert!(r.settle_start_without_native_capture(a, session).is_err());
    r.released(session, Ok(())).unwrap();
}
#[test]
fn initial_permission_epoch_zero_is_explicit_not_implicit_authorization() {
    let r = CaptureLeaseRegistry::new();
    r.set_owner(owner(CaptureOrigin::Main)).unwrap();
    let now = Instant::now();
    assert!(r
        .begin(
            UserAction {
                permission_epoch: 0,
                ..action(CaptureOrigin::Main, 1)
            },
            now,
            Duration::from_secs(1)
        )
        .is_err());
    r.set_permission(0, true).unwrap();
    let a = r
        .begin(
            UserAction {
                permission_epoch: 0,
                ..action(CaptureOrigin::Main, 2)
            },
            now,
            Duration::from_secs(1),
        )
        .unwrap();
    r.bind(a, SessionId::new(), now).unwrap();
    assert!(r.set_permission(0, false).is_err());
}
#[test]
fn signed_bridge_identity_range_is_not_silently_wrapped() {
    assert!(AdmissionId::from_raw(0).is_err());
    assert!(AdmissionId::from_raw(u64::MAX).is_err());
    let r = registry(CaptureOrigin::Main);
    assert!(r.set_permission(u64::MAX, true).is_err());
    assert!(r
        .begin(
            UserAction {
                request_id: u64::MAX,
                ..action(CaptureOrigin::Main, 1)
            },
            Instant::now(),
            Duration::from_secs(1)
        )
        .is_err());
}
