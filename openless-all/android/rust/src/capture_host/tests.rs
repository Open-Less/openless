use super::*;
struct Inline;
impl TaskSpawner for Inline {
    fn spawn(&self, task: BoxFuture<'static, ()>) {
        drop(task);
    }
}
fn host() -> Arc<CaptureHost> {
    CaptureHost::with_emitter(Arc::new(Inline), Arc::new(|_| {}))
}
fn setup(h: &CaptureHost, origin: &str) -> Value {
    h.control(&json!({"op":"set_permission","epoch":1,"granted":true}))
        .unwrap();
    h.control(
        &json!({"op":"set_owner","origin":origin,"ownerGeneration":1,"targetEpoch":0,
        "active":true,"visibleResumed":origin=="MAIN","windowAttached":origin=="OVERLAY"}),
    )
    .unwrap();
    h.control(
        &json!({"op":"begin","origin":origin,"requestId":1,"ownerGeneration":1,"targetEpoch":0,
        "permissionEpoch":1,"actionId":1,"ttlMs":10000}),
    )
    .unwrap()
}
fn op(mut v: Value, name: &str) -> Value {
    v["op"] = json!(name);
    v
}
fn claim(h: &CaptureHost, request: &Value) -> Value {
    let mut lease = request.clone();
    lease["serviceGeneration"] = json!(1);
    assert_eq!(
        h.control(&op(lease.clone(), "claim_service")).unwrap(),
        json!(true)
    );
    lease
}
#[test]
fn scheduling_is_not_promotion_and_tuple_mismatch_is_rejected() {
    let h = host();
    let request = setup(&h, "MAIN");
    let lease = claim(&h, &request);
    let id = AdmissionId::from_raw(request["admissionId"].as_u64().unwrap()).unwrap();
    assert!(!h.lock().unwrap().entries[&id].promoted);
    let mut bad = lease.clone();
    bad["ownerGeneration"] = json!(2);
    assert_eq!(h.control(&op(bad, "promoted")).unwrap(), json!(false));
    assert_eq!(
        h.control(&op(lease.clone(), "promoted")).unwrap(),
        json!(true)
    );
    assert_eq!(h.control(&op(lease, "promoted")).unwrap(), json!(false));
}
#[test]
fn abandon_requires_full_identity_and_cannot_bind_after_retirement() {
    let h = host();
    let request = setup(&h, "MAIN");
    let lease = claim(&h, &request);
    let mut bad = request.clone();
    bad["requestId"] = json!(9);
    assert!(h.control(&op(bad, "abandon")).is_err());
    h.control(&op(request.clone(), "abandon")).unwrap();
    assert_eq!(
        h.control(&op(request, "validate_launch")).unwrap(),
        json!(false)
    );
    let replay = h.control(&op(lease, "snapshot")).unwrap();
    assert_eq!(replay[0]["kind"], "unbound-retired");
}
#[test]
fn owner_revocation_retires_promoted_unbound_request() {
    let h = host();
    let request = setup(&h, "OVERLAY");
    let lease = claim(&h, &request);
    h.control(&op(lease.clone(), "promoted")).unwrap();
    h.control(
        &json!({"op":"set_owner","origin":"OVERLAY","ownerGeneration":1,"targetEpoch":0,
        "active":false,"visibleResumed":false,"windowAttached":false}),
    )
    .unwrap();
    let replay = h.control(&op(lease, "snapshot")).unwrap();
    assert_eq!(replay[0]["kind"], "unbound-retired");
}
#[test]
fn stale_service_destruction_does_not_retire_live_claim() {
    let h = host();
    let request = setup(&h, "MAIN");
    let lease = claim(&h, &request);
    h.control(&op(lease.clone(), "promoted")).unwrap();
    let mut old = lease.clone();
    old["serviceGeneration"] = json!(99);
    assert!(h.control(&op(old, "revoke_service")).is_err());
    assert_eq!(h.control(&op(lease, "snapshot")).unwrap(), json!([]));
}
#[test]
fn bootstrap_unknown_controls_and_signed_domain_fail_closed() {
    let h = host();
    assert!(h.control(&json!({"op":"begin"})).is_err());
    assert!(h
        .control(&json!({"op":"set_permission","epoch":u64::MAX,"granted":true}))
        .is_err());
    assert!(h.control(&json!({"op":"grant_all"})).is_err());
    assert!(h.control(&json!([])).is_err());
}
#[test]
fn snapshots_are_lease_bound_and_do_not_expose_other_attempts() {
    let h = host();
    let request = setup(&h, "MAIN");
    let lease = claim(&h, &request);
    let mut wrong = lease.clone();
    wrong["origin"] = json!("IME");
    assert!(h.control(&op(wrong, "snapshot")).is_err());
    assert_eq!(h.control(&op(lease, "snapshot")).unwrap(), json!([]));
}
#[test]
fn typed_release_error_is_permanent_and_late_success_cannot_clear_it() {
    let h = host();
    let request = setup(&h, "MAIN");
    let lease = claim(&h, &request);
    h.control(&op(lease.clone(), "promoted")).unwrap();
    let id = AdmissionId::from_raw(request["admissionId"].as_u64().unwrap()).unwrap();
    let sid = SessionId::new();
    {
        let mut s = h.lock().unwrap();
        h.registry.bind(id, sid, Instant::now()).unwrap();
        s.entries.get_mut(&id).unwrap().session = Some(sid);
        CaptureHost::event(&mut s, id, "bound");
    }
    h.resource_result(sid, Err(denied("fixture release unconfirmed")), false);
    h.resource_result(sid, Ok(()), false);
    let replay = h.control(&op(lease, "snapshot")).unwrap();
    assert_eq!(replay[0]["kind"], "bound");
    assert_eq!(replay[1]["kind"], "quarantined");
    assert!(h.registry.is_quarantined());
}
#[test]
fn permission_regrant_does_not_revive_old_action() {
    let h = host();
    let request = setup(&h, "MAIN");
    h.control(&json!({"op":"set_permission","epoch":2,"granted":false}))
        .unwrap();
    h.control(&json!({"op":"set_permission","epoch":3,"granted":true}))
        .unwrap();
    assert_eq!(
        h.control(&op(request, "validate_launch")).unwrap(),
        json!(false)
    );
}

fn bound_operation() -> (Arc<CaptureHost>, Value) {
    let h = host();
    let request = setup(&h, "OVERLAY");
    let mut lease = claim(&h, &request);
    h.control(&op(lease.clone(), "promoted")).unwrap();
    let id = AdmissionId::from_raw(request["admissionId"].as_u64().unwrap()).unwrap();
    let sid = SessionId::new();
    {
        let mut state = h.lock().unwrap();
        h.registry.bind(id, sid, Instant::now()).unwrap();
        state.entries.get_mut(&id).unwrap().session = Some(sid);
    }
    lease["sessionId"] = json!(sid);
    (h, lease)
}
#[test]
fn queued_worker_effect_requires_current_owner_even_with_matching_session() {
    let (h, args) = bound_operation();
    assert!(h.owned_session(&args).is_ok());
    h.control(&json!({"op":"set_owner","origin":"OVERLAY","ownerGeneration":1,"targetEpoch":0,"active":false,"visibleResumed":false,"windowAttached":false})).unwrap();
    assert!(h.owned_session(&args).is_err());
}
#[test]
fn queued_worker_effect_requires_same_permission_epoch() {
    let (h, args) = bound_operation();
    h.control(&json!({"op":"set_permission","epoch":2,"granted":false}))
        .unwrap();
    h.control(&json!({"op":"set_permission","epoch":3,"granted":true}))
        .unwrap();
    assert!(h.owned_session(&args).is_err());
}
#[test]
fn worker_effect_cannot_retarget_a_new_overlay_root() {
    let (h, args) = bound_operation();
    h.control(&json!({"op":"set_owner","origin":"OVERLAY","ownerGeneration":1,"targetEpoch":1,"active":true,"visibleResumed":false,"windowAttached":true})).unwrap();
    assert!(h.owned_session(&args).is_err());
}

#[test]
fn queued_worker_effect_is_fenced_before_async_admission_cancel_runs() {
    let (h, args) = bound_operation();
    assert!(h.owned_session(&args).is_ok());
    // This fixture has no backend, so enqueue fails after the identity fence;
    // queued data effects must still be rejected rather than racing the cancel.
    let _ = h.control(&op(args.clone(), "cancel_admission"));
    assert!(h.owned_session(&args).is_err());
}
