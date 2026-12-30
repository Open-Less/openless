use super::{Cloud, Command, Outcome, WebDav, forms::Form, warning_key};
use openless_core::sync::{CreatedVault, PairingRequest, SyncMode, SyncState, SyncStatus};

fn submit<const N: usize>(form: Form, values: [&str; N]) -> Command {
    form.command(values.map(str::to_owned).into()).unwrap()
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
