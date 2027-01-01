//! The runner stages a real cloud-sync binary and supplies only temporary loopback credentials.
mod checks;

use super::*;
use crate::{sync::TEST_BROKER_ORIGIN, SecretValue, MARKETPLACE_GITHUB_TOKEN_ACCOUNT};
use std::{path::PathBuf, time::Instant};

fn fixture(key: &str) -> String {
    std::env::var(format!("OPENLESS_TEST_{key}"))
        .expect("run crates/core/tests/local_cloud_sync.py")
}

fn origin() -> String {
    let port: u16 = fixture("PORT").parse().unwrap();
    format!("http://127.0.0.1:{port}")
}

async fn custom(backend: &OpenLessBackend) {
    let status = backend
        .sync_configure_custom_webdav(
            format!("{}/dav/{}/", origin(), fixture("TENANT")),
            String::new(),
            fixture("STATIC_TOKEN"),
            SyncScope::ALL.into(),
        )
        .await
        .unwrap();
    assert_eq!(status.probe, ProbeState::Passed);
    assert_eq!(status.mode, SyncMode::CustomWebDav);
}

async fn create(first: &Device) -> String {
    let a = &first.backend;
    first.credentials.secrets.lock().insert(
        MARKETPLACE_GITHUB_TOKEN_ACCOUNT.into(),
        SecretValue::new("fixture-github"),
    );
    let login = a
        .sync_configure_official(SyncScope::ALL.into())
        .await
        .unwrap();
    assert_eq!(login.mode, SyncMode::OfficialWebDav);
    assert_eq!(login.probe, ProbeState::Passed);
    let vault = a.sync_create_vault(None).await.unwrap();
    assert_eq!(vault.status.state, SyncState::Ready);
    let phrase = vault.recovery_phrase.clone();
    vault.status.check_recovery_key(&phrase, None).unwrap();
    let mut prefs = a.get_preferences();
    prefs.working_languages = vec!["简体中文".into(), "English".into()];
    prefs.translation_target_languages = vec!["日本語".into(), "English".into()];
    prefs.translation_target_language = "日本語".into();
    a.set_preferences(prefs).unwrap();
    a.sync_set_ui_preferences_checked("zh-TW".into(), "medium".into(), None)
        .await
        .unwrap();
    a.add_vocabulary(fixture("WORD"), Some("音频服务".into()))
        .unwrap();
    let mut style = a.get_style_pack("builtin.light").unwrap();
    style.id = "team-minutes".into();
    style.name = fixture("STYLE");
    let style = a.create_style_pack(style).unwrap();
    a.activate_style_pack(&style.id).unwrap();
    assert!(fixture("KEY") == KEY && fixture("HISTORY") == HISTORY);
    seed_sensitive_data(first);
    official::expire_session(first);
    let status = a.sync_now().await.unwrap();
    assert_eq!(status.state, SyncState::Ready);
    assert_eq!(status.device_id, vault.status.device_id);
    assert!(first.credentials.secrets.lock()["sync.session_token"]
        .expose_secret()
        .contains("session-2"));
    println!(
        "CREATE official_login=true renewed=true scopes={} seed_data=true",
        status.scopes.len()
    );
    phrase
}

async fn pair(a: &OpenLessBackend, b: &OpenLessBackend) -> String {
    custom(b).await;
    let status = a.sync_status().unwrap();
    let request = b
        .sync_pairing_request(status.vault_address.unwrap(), status.remote_pin.unwrap())
        .await
        .unwrap();
    let id = request.device_fingerprint;
    let receipt = a
        .sync_approve_device(request.request_json, id.clone())
        .await
        .unwrap();
    let joined = b.sync_enroll_device(receipt, None).await.unwrap();
    assert_eq!(joined.state, SyncState::Ready);
    assert_eq!(joined.conflict_count, 0);
    assert!(a.sync_list_devices().await.unwrap().contains(&id));
    id
}

async fn conflict_and_delete(a: &OpenLessBackend, b: &OpenLessBackend) {
    let item = b.add_vocabulary("Shared term".into(), None).unwrap();
    b.sync_now().await.unwrap();
    a.sync_now().await.unwrap();
    assert!(a.list_vocabulary().unwrap().contains(&item));
    let obsolete = a
        .add_vocabulary("This will be removed".into(), None)
        .unwrap();
    a.sync_now().await.unwrap();
    b.sync_now().await.unwrap();
    assert!(b.list_vocabulary().unwrap().contains(&obsolete));
    a.update_vocabulary_phrase(&item.id, "Edited on A".into())
        .unwrap();
    b.update_vocabulary_phrase(&item.id, "Edited on B".into())
        .unwrap();
    let (left, right) = tokio::join!(Box::pin(a.sync_now()), Box::pin(b.sync_now()));
    left.unwrap();
    right.unwrap();
    for backend in [a, b] {
        let status = backend.sync_now().await.unwrap();
        assert_eq!(status.state, SyncState::Conflict);
        assert_eq!(status.conflict_count, 1);
    }
    let mut conflicts = b.sync_list_conflicts().await.unwrap();
    assert_eq!(conflicts.len(), 1);
    let conflict = conflicts.pop().unwrap();
    assert_eq!(conflict.conflict_id, format!("dictionary:{}", item.id));
    let versions = conflict.reviewed_versions;
    assert_eq!(versions.len(), 2);
    let version = |s: &str| {
        versions
            .iter()
            .flatten()
            .find(|v| v.contains(s))
            .unwrap()
            .clone()
    };
    let selected = Some(version("Edited on B"));
    assert_ne!(Some(version("Edited on A")), selected);
    let stale = b
        .sync_resolve_conflict(
            conflict.conflict_id.clone(),
            [selected.clone()].into(),
            selected.clone(),
        )
        .await
        .unwrap_err();
    assert_eq!(stale.message, "busy");
    // A chooses first. B still has exactly the candidates it reviewed.
    let left = a.sync_list_conflicts().await.unwrap().pop().unwrap();
    assert_eq!(left.reviewed_versions, versions);
    let resolved = a
        .sync_resolve_conflict(
            left.conflict_id,
            left.reviewed_versions,
            Some(version("Edited on A")),
        )
        .await
        .unwrap();
    assert_eq!(resolved.state, SyncState::Ready);
    assert_ne!(resolved.remote_pin, b.sync_status().unwrap().remote_pin);
    let raced = b
        .sync_resolve_conflict(
            conflict.conflict_id.clone(),
            versions.clone(),
            selected.clone(),
        )
        .await
        .unwrap();
    assert_eq!(raced.state, SyncState::Conflict);
    assert_eq!(raced.conflict_count, 1);
    assert_eq!(
        b.sync_list_conflicts().await.unwrap()[0].reviewed_versions,
        versions
    );

    // Once a third local edit is visible, the original review is out of date.
    b.update_vocabulary_phrase(&item.id, "New local edit".into())
        .unwrap();
    let latest = b.sync_list_conflicts().await.unwrap().pop().unwrap();
    assert_eq!(latest.reviewed_versions.len(), 3);
    assert!(latest.reviewed_versions.is_superset(&versions));
    let stale = b
        .sync_resolve_conflict(conflict.conflict_id, versions, selected.clone())
        .await
        .unwrap_err();
    assert_eq!(stale.message, "busy");
    b.sync_resolve_conflict(latest.conflict_id, latest.reviewed_versions, selected)
        .await
        .unwrap();
    println!("REVIEW remote_unseen=conflict local_candidates=3 old_review=busy");
    a.sync_now().await.unwrap();
    for backend in [a, b] {
        assert!(backend.sync_list_conflicts().await.unwrap().is_empty());
        assert!(backend
            .list_vocabulary()
            .unwrap()
            .iter()
            .any(|e| e.id == item.id && e.phrase == "Edited on B"));
    }
    a.remove_vocabulary(&obsolete.id).unwrap();
    a.sync_now().await.unwrap();
    b.sync_now().await.unwrap();
    assert!(!b
        .list_vocabulary()
        .unwrap()
        .iter()
        .any(|e| e.id == obsolete.id));
    println!("PAIR custom_webdav=true bidirectional=true conflict_versions=2 stale_rejected=true resolved=true deleted=1");
}

async fn lost_ack(first: &Device, b: &OpenLessBackend) {
    let a = &first.backend;
    let root = PathBuf::from(fixture("ROOT"));
    let pending = a
        .add_vocabulary("Lost acknowledgement".into(), None)
        .unwrap();
    fs_ops::write(root.join("arm"), b"").unwrap();
    assert_eq!(a.sync_now().await.unwrap_err().message, "transport_failed");
    assert!(fs_ops::is_file(root.join("offline")));
    assert_eq!(checks::intent_rows(first), 2);
    b.sync_now().await.unwrap();
    assert!(b.list_vocabulary().unwrap().contains(&pending));
    let intervening = b
        .add_vocabulary("While A was offline".into(), None)
        .unwrap();
    b.sync_now().await.unwrap();
    let newer = a.add_vocabulary("Before retry".into(), None).unwrap();
    fs_ops::remove_file(root.join("offline")).unwrap();
    assert_eq!(a.sync_now().await.unwrap().pending_changes, 0);
    assert_eq!(checks::intent_rows(first), 0);
    b.sync_now().await.unwrap();
    let pin = a.sync_status().unwrap().remote_pin;
    for backend in [a, b] {
        assert_eq!(backend.sync_now().await.unwrap().remote_pin, pin);
        let words = backend.list_vocabulary().unwrap();
        for row in [&pending, &intervening, &newer] {
            assert_eq!(words.iter().filter(|word| *word == row).count(), 1);
        }
    }
    println!("RETRY server_commit_seen=true intervening_write=true new_offline_write=true pending=0 duplicates=0");
}

async fn soak(a: &OpenLessBackend, b: &OpenLessBackend) {
    let iterations =
        std::env::var("OPENLESS_SYNC_ITERATIONS").map_or(64, |s| s.parse::<usize>().unwrap());
    let item = a.add_vocabulary("Soak baseline".into(), None).unwrap();
    a.sync_now().await.unwrap();
    b.sync_now().await.unwrap();
    let count = a.list_vocabulary().unwrap().len();
    for i in 0..iterations {
        let (writer, reader) = if i % 2 == 0 { (a, b) } else { (b, a) };
        let phrase = format!("迭代 {i} / meeting notes");
        let start = Instant::now();
        writer
            .update_vocabulary_phrase(&item.id, phrase.clone())
            .unwrap();
        let pushed = writer.sync_now().await.unwrap();
        let pulled = reader.sync_now().await.unwrap();
        assert_eq!(pushed.pending_changes, 0);
        assert_eq!(pulled.conflict_count, 0);
        assert_eq!(pushed.remote_pin, pulled.remote_pin);
        let words = reader.list_vocabulary().unwrap();
        assert_eq!(words.len(), count);
        assert!(words.iter().any(|e| e.id == item.id && e.phrase == phrase));
        println!(
            "SAMPLE sync {i} {} {}",
            start.elapsed().as_micros(),
            std::process::id()
        );
    }
}

async fn revoke(a: &OpenLessBackend, b: &OpenLessBackend, id: String) {
    let revoked = a.sync_revoke_device(id.clone()).await.unwrap();
    assert!(!a.sync_list_devices().await.unwrap().contains(&id));
    assert_eq!(b.sync_now().await.unwrap_err().message, "device_revoked");
    assert_eq!(b.sync_status().unwrap().state, SyncState::Revoked);
    let blocked = b
        .add_vocabulary("Revoked local change".into(), None)
        .unwrap();
    assert_eq!(b.sync_now().await.unwrap_err().message, "device_revoked");
    assert!(b.list_vocabulary().unwrap().contains(&blocked));
    assert_eq!(a.sync_now().await.unwrap().remote_pin, revoked.remote_pin);
    assert!(!a.list_vocabulary().unwrap().contains(&blocked));
    let rotated = a.sync_rotate_keys().await.unwrap();
    assert_eq!(rotated.state, SyncState::Ready);
    assert_ne!(rotated.remote_pin, revoked.remote_pin);
    println!("REVOKE revoked=true remote_unchanged=true local_preserved=true rotated=true");
}

async fn lifecycle() {
    let first = Device::new().await;
    let second = Device::new().await;
    assert_ne!(first.dir.path(), second.dir.path());
    let (a, b) = (&first.backend, &second.backend);
    let phrase = Box::pin(create(&first)).await;
    let id = Box::pin(pair(a, b)).await;
    checks::assert_data(&first, &second);
    Box::pin(conflict_and_delete(a, b)).await;
    Box::pin(lost_ack(&first, b)).await;
    Box::pin(soak(a, b)).await;
    checks::assert_data(&first, &second);
    Box::pin(revoke(a, b, id)).await;
    b.shutdown().await.unwrap();
    let restarted = second.reopen().await;
    assert_eq!(restarted.sync_status().unwrap().state, SyncState::Revoked);
    assert_eq!(
        restarted.sync_now().await.unwrap_err().message,
        "device_revoked"
    );
    restarted.shutdown().await.unwrap();
    println!("RESTART revoked=true");
    let third = Device::new().await;
    assert_ne!(third.dir.path(), first.dir.path());
    assert_ne!(third.dir.path(), second.dir.path());
    let c = &third.backend;
    assert!(c.list_vocabulary().unwrap().is_empty());
    custom(c).await;
    let recovered = c
        .sync_recover_with_phrase(phrase.clone(), None, None)
        .await
        .unwrap();
    assert_eq!(recovered.state, SyncState::Ready);
    assert_eq!(
        recovered.warning_code.as_deref(),
        Some("recovery_without_anchor")
    );
    assert_eq!(
        recovered.vault_address,
        a.sync_status().unwrap().vault_address
    );
    checks::assert_data(&first, &third);
    assert_eq!(a.sync_now().await.unwrap().remote_pin, recovered.remote_pin);
    for device in [&first, &second, &third] {
        assert_private(device, &phrase);
    }
    println!(
        "RECOVER phrase_only=true distinct_databases=3 all_scopes=true local_audio_excluded=true"
    );
    Box::pin(checks::reset_after_key_loss(&third)).await;
    assert_eq!(a.sync_now().await.unwrap().remote_pin, recovered.remote_pin);
    assert_eq!(
        a.sync_disconnect(true).await.unwrap().mode,
        SyncMode::Disabled
    );
    assert_eq!(
        fs_ops::read(first.dir.path().join("recordings/session.wav")).unwrap(),
        b"local-audio-fixture"
    );
    a.shutdown().await.unwrap();
    println!("FRESH new_vault=true original_intact=true");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires a staged server, run python3 crates/core/tests/local_cloud_sync.py"]
async fn real_local_cloud_lifecycle() {
    TEST_BROKER_ORIGIN
        .scope(origin(), Box::pin(lifecycle()))
        .await;
}
