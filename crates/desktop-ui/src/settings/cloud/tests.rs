use super::{
    Cloud, Command, ConnectionView, Outcome, WebDav, events, forms::Form, safe_conflict,
    warning_key,
};
use openless_core::sync::{
    CreatedVault, PairingRequest, SyncConflict, SyncMode, SyncScope, SyncState, SyncStatus,
};

fn submit<const N: usize>(form: Form, values: [&str; N]) -> Command {
    form.command(values.map(str::to_owned).into()).unwrap()
}

#[test]
fn sync_attention_survives_navigation_transient_states_and_partial_resolution() {
    let mut status = SyncStatus::default();
    assert!(events::attention_cleared(&status));
    for state in [SyncState::Ready, SyncState::Unconfigured] {
        status.state = state;
        status.conflict_count = 1;
        assert!(!events::attention_cleared(&status));
        status.conflict_count = 0;
        status.error_code = Some("transport_failed".into());
        assert!(!events::attention_cleared(&status));
        status.error_code = None;
        for warning in ["cleanup_pending", "session_revocation_unconfirmed"] {
            status.warning_code = Some(warning.into());
            assert!(!events::attention_cleared(&status));
        }
        status.warning_code = None;
        assert!(events::attention_cleared(&status));
    }
    for state in [
        SyncState::Conflict,
        SyncState::Syncing,
        SyncState::Locked,
        SyncState::Error,
        SyncState::NeedsRecovery,
        SyncState::Revoked,
    ] {
        status.state = state;
        assert!(!events::attention_cleared(&status));
    }
}

#[test]
fn official_login_is_required_and_disconnect_preserves_it() {
    let mut state = Cloud::default();
    assert!(state.official().is_none());
    state.marketplace = Some(false);
    assert!(state.official().is_none());
    state.marketplace = Some(true);
    assert!(matches!(state.official(), Some(Command::Official)));
    state.clear_stale_official_sign_in("sign_in_required", false);
    assert_eq!(state.marketplace, Some(true));
    state.clear_stale_official_sign_in("sign_in_required", true);
    assert_eq!(state.marketplace, Some(false));
    assert!(state.official().is_none());
    state.marketplace = Some(true);
    state.apply(Outcome::Devices(vec!["one".into()]));
    state.apply(Outcome::Clear);
    assert_eq!(state.marketplace, Some(true));
    assert!(state.devices.is_none());
    assert_eq!(
        warning_key(&SyncStatus {
            warning_code: Some("session_revocation_unconfirmed".into()),
            ..Default::default()
        }),
        Some("vaultSync.unconfirmed")
    );
}

#[test]
fn webdav_connect_consumes_only_the_tested_endpoint_and_secret() {
    let mut state = Cloud::default();
    for invalid in [
        "http://dav.example/",
        "https://user:pass@dav.example/",
        "https://dav.example/?token=x",
    ] {
        assert!(WebDav::new(invalid.into(), String::new(), "token".into()).is_none());
    }
    for username in ["", "alice"] {
        let Command::Probe(login) = submit(
            Form::Custom,
            ["https://dav.example/path/", username, " pass "],
        ) else {
            panic!()
        };
        assert!(state.connect().is_none());
        state.apply(Outcome::Tested(login));
        let Some(Command::Connect(login)) = state.connect() else {
            panic!()
        };
        assert_eq!(login.username, username);
        assert_eq!(login.password.expose_secret(), " pass ");
        assert_eq!(login.url, "https://dav.example/path/");
        assert!(state.connect().is_none());
    }
}

#[test]
fn key_gate_survives_navigation_and_an_unconfirmed_remote_commit() {
    let mut state = Cloud {
        checked: true,
        ..Default::default()
    };
    assert!(matches!(submit(Form::Create, [""]), Command::Create(None)));
    assert!(Form::Create.command(vec!["a".repeat(11)]).is_err());
    assert!(Form::Create.command(vec!["a".repeat(513)]).is_err());
    assert!(matches!(
        submit(Form::Create, ["十二字节"]),
        Command::Create(Some(_))
    ));
    state.apply(Outcome::Created(CreatedVault {
        recovery_phrase: "synthetic".into(),
        status: SyncStatus {
            state: SyncState::Error,
            ..Default::default()
        },
    }));
    state.leave();
    assert!(!state.acknowledge());
    assert!(state.created.is_some());
    state.checked = true;
    assert!(state.acknowledge());
    assert!(state.created.is_none());
    assert!(!state.acknowledge());
}

#[test]
fn pairing_keeps_signed_json_and_entire_fingerprint_unchanged() {
    let address = r#"{ "address": 1 }"#;
    let pin = r#"{ "pin": 2 }"#;
    let request = r#"{ "z": 1, "a": 2 }"#;
    let receipt = r#"{ "signature": "opaque" }"#;
    let fingerprint = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";
    assert!(matches!(submit(Form::Pair,[address,pin]),Command::Pair(a,p) if a==address && p==pin));
    let mut state = Cloud::default();
    state.apply(Outcome::Request(PairingRequest {
        request_json: request.into(),
        device_fingerprint: fingerprint.into(),
    }));
    let displayed = state.pairing.as_ref().unwrap();
    assert_eq!(displayed.device_fingerprint, fingerprint);
    assert!(
        Form::Approve
            .command(vec![request.into(), String::new()])
            .is_err()
    );
    assert!(
        matches!(submit(Form::Approve,[&displayed.request_json,fingerprint]),Command::Approve(r,f) if r==request && f==fingerprint)
    );
    state.apply(Outcome::Receipt(receipt.into()));
    assert!(
        matches!(submit(Form::Enroll,[state.receipt.as_deref().unwrap(),""]),Command::Enroll(r,None) if r==receipt)
    );
}

#[test]
fn recovery_handles_optional_anchor_and_warns_honestly() {
    assert!(matches!(
        submit(Form::Recover, ["phrase", "", ""]),
        Command::Recover(_, None, None)
    ));
    assert!(
        matches!(submit(Form::Recover,["phrase","{ }",""]),Command::Recover(_,Some(r),None) if r=="{ }")
    );
    let status = SyncStatus {
        warning_code: Some("recovery_without_anchor".into()),
        ..Default::default()
    };
    assert_eq!(warning_key(&status), Some("vaultSync.noAnchor"));
    assert_eq!(warning_key(&SyncStatus::default()), None);
}

#[test]
fn revocation_requires_a_known_other_device() {
    let mut state = Cloud::default();
    state.apply(Outcome::Devices(vec!["here".into(), "there".into()]));
    assert!(state.revoke(Some("here"), "here").is_none());
    assert!(state.revoke(Some("here"), "unknown").is_none());
    assert!(matches!(state.revoke(Some("here"),"there"),Some(Command::Revoke(id)) if id=="there"));
}

#[test]
fn optional_scopes_are_independent_and_core_cannot_be_removed() {
    let scopes = SyncStatus::default().scopes;
    assert_eq!(scopes, [SyncScope::Core].into());
    let Command::Scopes(scopes) = Command::scope(scopes, SyncScope::Credentials, true) else {
        panic!()
    };
    assert_eq!(scopes, [SyncScope::Core, SyncScope::Credentials].into());
    let Command::Scopes(scopes) = Command::scope(scopes, SyncScope::History, true) else {
        panic!()
    };
    let Command::Scopes(scopes) = Command::scope(scopes, SyncScope::Credentials, false) else {
        panic!()
    };
    let Command::Scopes(scopes) = Command::scope(scopes, SyncScope::Core, false) else {
        panic!()
    };
    assert_eq!(scopes, [SyncScope::Core, SyncScope::History].into());
}

#[test]
fn conflict_submission_includes_exact_reviewed_set_and_explicit_deletion() {
    let mut item = SyncConflict {
        conflict_id: "credentials:opaque".into(),
        scope: SyncScope::Credentials,
        reviewed_versions: [
            Some("fingerprint-1".into()),
            Some("fingerprint-2".into()),
            None,
        ]
        .into(),
    };
    for choice in &item.reviewed_versions {
        let Some(Command::Resolve(id, versions, selected)) =
            Command::resolve(&item, choice.clone())
        else {
            panic!()
        };
        assert_eq!(id, item.conflict_id);
        assert_eq!(versions, item.reviewed_versions);
        assert_eq!(&selected, choice);
    }
    assert!(Command::resolve(&item, Some("unreviewed".into())).is_none());
    item.reviewed_versions.remove(&None);
    assert!(Command::resolve(&item, None).is_none());
}

#[test]
fn locked_or_incomplete_vault_never_runs_automatically() {
    let mut status = SyncStatus {
        mode: SyncMode::OfficialWebDav,
        device_id: Some("id".into()),
        ..Default::default()
    };
    assert!(!events::can_sync(&status));
    status.remote_pin = Some("{}".into());
    for state in [
        SyncState::Locked,
        SyncState::NeedsRecovery,
        SyncState::Revoked,
        SyncState::Syncing,
    ] {
        status.state = state;
        assert!(!events::can_sync(&status));
    }
    status.state = SyncState::Ready;
    assert!(events::can_sync(&status));
    assert!(matches!(submit(Form::Unlock,[""]),Command::Unlock(p) if p.is_empty()));
    assert!(matches!(
        submit(Form::Change, ["current", ""]),
        Command::Change(Some(_), None)
    ));
}

#[test]
fn malformed_credential_candidates_never_reach_the_review_surface() {
    let mut item = SyncConflict {
        conflict_id: format!("credentials:{}", "a".repeat(43)),
        scope: SyncScope::Credentials,
        reviewed_versions: [Some("a".repeat(43)), None].into(),
    };
    assert!(safe_conflict(&item));
    item.reviewed_versions
        .insert(Some("synthetic-plaintext".into()));
    assert!(!safe_conflict(&item));
    assert!(
        Form::Approve
            .command(vec!["{}".into(), "truncated".into()])
            .is_err()
    );
}

#[test]
fn interrupted_disconnect_replaces_setup_until_cleanup_finishes() {
    let mut status = SyncStatus {
        mode: SyncMode::Disabled,
        warning_code: Some("cleanup_pending".into()),
        ..Default::default()
    };
    let login =
        || WebDav::new("https://dav.example/".into(), String::new(), "token".into()).unwrap();
    let setup = [
        Command::Official,
        Command::Probe(login()),
        Command::Connect(login()),
    ];
    for (state, error) in [
        (SyncState::Error, Some("cleanup_pending")),
        (SyncState::Error, Some("local_storage_unavailable")),
        (SyncState::Unconfigured, None),
        (
            SyncState::Unconfigured,
            Some("session_revocation_unconfirmed"),
        ),
    ] {
        status.state = state;
        status.error_code = error.map(str::to_owned);
        assert_eq!(
            ConnectionView::from_status(&status),
            ConnectionView::RetryDisconnect
        );
        assert!(!Command::Disconnect.blocked_by_cleanup(&status));
        assert!(
            setup
                .iter()
                .all(|command| command.blocked_by_cleanup(&status))
        );
    }

    for warning in [None, Some("session_revocation_unconfirmed")] {
        let cleared = SyncStatus {
            warning_code: warning.map(str::to_owned),
            ..Default::default()
        };
        assert_eq!(
            ConnectionView::from_status(&cleared),
            ConnectionView::Configure
        );
        assert!(
            setup
                .iter()
                .all(|command| !command.blocked_by_cleanup(&cleared))
        );
    }
}

#[test]
fn journey_prioritizes_unacknowledged_keys_and_recovery_over_setup() {
    use super::Screen;
    let mut cloud = Cloud::default();
    let mut status = SyncStatus::default();
    assert_eq!(cloud.screen(&status), Screen::Method);
    status.mode = SyncMode::OfficialWebDav;
    assert_eq!(cloud.screen(&status), Screen::Vault);
    status.device_id = Some("pending-pair".into());
    assert_eq!(cloud.screen(&status), Screen::Vault);
    status.remote_pin = Some("current".into());
    status.state = SyncState::Ready;
    assert_eq!(cloud.screen(&status), Screen::Manage);
    for state in [
        SyncState::Locked,
        SyncState::Revoked,
        SyncState::NeedsRecovery,
    ] {
        status.state = state;
        assert_eq!(cloud.screen(&status), Screen::Blocked);
    }
    status.warning_code = Some("cleanup_pending".into());
    assert_eq!(cloud.screen(&status), Screen::Cleanup);
    cloud.apply(Outcome::Created(CreatedVault {
        recovery_phrase: "fixture-only".into(),
        status: status.clone(),
    }));
    cloud.checked = true;
    cloud.leave();
    assert_eq!(cloud.screen(&status), Screen::SaveKey);
    assert!(!cloud.acknowledge());
    cloud.checked = true;
    assert!(cloud.acknowledge());
    assert_eq!(cloud.screen(&status), Screen::Cleanup);
}

#[test]
fn restart_clears_old_connection_and_nonsecret_guide_state_only() {
    let mut cloud = Cloud {
        marketplace: Some(true),
        panel: super::Panel::LostKey,
        custom_origin: Some("https://dav.example".into()),
        devices: Some(vec!["bound".into()]),
        ..Default::default()
    };
    cloud.apply(Outcome::Restart(None));
    assert!(cloud.reset);
    assert!(cloud.devices.is_none() && cloud.custom_origin.is_none());
    assert!(cloud.official().is_some());
    assert_eq!(cloud.panel, super::Panel::Closed);
    assert!(
        Form::Recover
            .command(vec!["  ".into(), "".into(), "".into()])
            .is_err()
    );
}
