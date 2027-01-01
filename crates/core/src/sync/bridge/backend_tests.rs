//! Exercise the host API and persistent stores across distinct installations, using real HTTP.
#[cfg(test)]
mod channels;
#[cfg(test)]
mod dav;
#[cfg(test)]
mod device;
#[cfg(test)]
mod local_cloud;
#[cfg(test)]
mod official;
#[cfg(test)]
mod recovery;
#[cfg(test)]
mod revocation;

use crate::{
    credentials::SyncCredentials,
    fs_ops,
    sync::{ProbeState, SyncMode, SyncScope, SyncState},
    OpenLessBackend,
};
use dav::Dav;
use device::Device;
use serde_json::json;

const KEY: &str = "fixture-private-provider-key";
const HISTORY: &str = "fixture-private-transcript";

fn contains(data: &[u8], secret: &str) -> bool {
    data.windows(secret.len())
        .any(|window| window == secret.as_bytes())
}

fn assert_private(device: &Device, phrase: &str) {
    for name in ["openless.sqlite3", "openless.sqlite3-wal"] {
        let path = device.dir.path().join(name);
        if name.ends_with("-wal") && !fs_ops::is_file(&path) {
            continue;
        }
        let bytes = fs_ops::read(path).unwrap();
        assert!(!contains(&bytes, phrase));
        assert!(!contains(&bytes, KEY));
    }
    assert!(device
        .credentials
        .secrets
        .lock()
        .values()
        .all(|value| !value.expose_secret().contains(phrase)));
    let status = serde_json::to_string(&device.backend.sync_status().unwrap()).unwrap();
    assert!(!status.contains(KEY) && !status.contains(phrase));
}

async fn configure(backend: &OpenLessBackend, dav: &Dav) {
    let status = backend
        .sync_configure_custom_webdav(
            dav.url.clone(),
            "u".into(),
            "p".into(),
            [SyncScope::Core].into(),
        )
        .await
        .unwrap();
    assert_eq!(status.probe, ProbeState::Passed);
    assert_eq!(status.mode, SyncMode::CustomWebDav);
}

fn seed_sensitive_data(source: &Device) {
    *source.credentials.providers.lock() = Some(SyncCredentials {
        channels: vec![serde_json::from_value(json!({
            "id":"channel","providerType":"requesty","name":"Chat","namespace":"llm",
            "enabled":true,"order":0,"active":true
        }))
        .unwrap()],
        credentials: vec![serde_json::from_value(json!({
            "channelId":"channel","namespace":"llm","accounts":{"ark.api_key":KEY}
        }))
        .unwrap()],
    });
    source
        .backend
        .append_history(
            serde_json::from_value(json!({
                "id":"session","createdAt":crate::timestamps::now_utc_text(),"mode":"raw",
                "insertStatus":"inserted","rawTranscript":HISTORY,"finalText":HISTORY,
                "hasAudioRecording":true
            }))
            .unwrap(),
            0,
            None,
        )
        .unwrap();
    let dir = source.dir.path().join("recordings");
    fs_ops::create_dir_all(&dir).unwrap();
    fs_ops::write(dir.join("session.wav"), b"local-audio-fixture").unwrap();
}

fn provider_received(device: &Device) -> bool {
    device
        .credentials
        .providers
        .lock()
        .as_ref()
        .is_some_and(|image| {
            image.credentials.iter().any(|credential| {
                credential
                    .accounts
                    .get("ark.api_key")
                    .is_some_and(|value| value == KEY)
            })
        })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn core_only_vault_creation_publishes_portable_settings_and_words_immediately() {
    let dav = Dav::start().await;
    let first = Device::new().await;
    let second = Device::new().await;
    let (a, b) = (&first.backend, &second.backend);
    configure(a, &dav).await;
    let word = a.add_vocabulary("before-creation".into(), None).unwrap();
    let local = b.get_preferences();
    let mut prefs = a.get_preferences();
    prefs.cursor_context_enabled = !local.cursor_context_enabled;
    prefs.streaming_insert = !local.streaming_insert;
    prefs.streaming_insert_save_clipboard = !local.streaming_insert_save_clipboard;
    prefs.history_retention_days = 30;
    prefs.history_max_entries = Some(100);
    prefs.record_audio_for_debug = !local.record_audio_for_debug;
    prefs.insert_at_current_cursor = !local.insert_at_current_cursor;
    prefs.restore_clipboard_after_paste = !local.restore_clipboard_after_paste;
    a.set_preferences(prefs).unwrap();
    seed_sensitive_data(&first);
    let source = a.get_preferences();
    let device =
        |p: &crate::UserPreferences| (p.insert_at_current_cursor, p.restore_clipboard_after_paste);
    assert_eq!(
        device(&source),
        (
            !local.insert_at_current_cursor,
            !local.restore_clipboard_after_paste
        )
    );
    let created = a.sync_create_vault(None).await.unwrap();
    assert_eq!(created.status.scopes, [SyncScope::Core].into());
    // No explicit sync or approval on the writer can publish missing initial data.
    a.shutdown().await.unwrap();

    configure(b, &dav).await;
    let restored = b
        .sync_recover_with_phrase(created.recovery_phrase.clone(), None, None)
        .await
        .unwrap();
    assert_eq!(restored.state, SyncState::Ready);
    assert_eq!(b.list_vocabulary().unwrap(), [word]);
    let received = b.get_preferences();
    assert_ne!(
        received.cursor_context_enabled,
        local.cursor_context_enabled
    );
    assert_ne!(received.streaming_insert, local.streaming_insert);
    assert_ne!(
        received.streaming_insert_save_clipboard,
        local.streaming_insert_save_clipboard
    );
    assert_eq!(received.history_retention_days, 30);
    assert_eq!(received.history_max_entries, Some(100));
    assert_ne!(
        received.record_audio_for_debug,
        local.record_audio_for_debug
    );
    assert_eq!(device(&received), device(&local));
    assert!(b.list_history().unwrap().is_empty());
    assert!(!provider_received(&second));
    b.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn two_backends_sync_merge_revoke_recover_and_disconnect_over_dav() {
    let dav = Dav::start().await;
    let first = Device::new().await;
    let second = Device::new().await;
    let (a, b) = (&first.backend, &second.backend);
    let item = a.add_vocabulary("fixture-dictionary".into(), None).unwrap();
    let mut style = a.get_style_pack("builtin.light").unwrap();
    style.id = "fixture-style".into();
    style.name = "Fixture style".into();
    let style = a.create_style_pack(style).unwrap();
    a.activate_style_pack(&style.id).unwrap();
    seed_sensitive_data(&first);
    configure(a, &dav).await;
    let created = a.sync_create_vault(None).await.unwrap();
    let status = a.sync_now().await.unwrap();
    assert_eq!(status.state, SyncState::Ready);
    configure(b, &dav).await;
    let pairing = b
        .sync_pairing_request(status.vault_address.unwrap(), status.remote_pin.unwrap())
        .await
        .unwrap();
    let fingerprint = pairing.device_fingerprint;
    let receipt = a
        .sync_approve_device(pairing.request_json, fingerprint.clone())
        .await
        .unwrap();
    let enrolled = b.sync_enroll_device(receipt, None).await.unwrap();
    assert_eq!(enrolled.conflict_count, 0);
    assert_eq!(b.list_vocabulary().unwrap()[0], item);
    assert_eq!(b.get_style_pack(&style.id).unwrap().name, style.name);
    assert_eq!(b.get_preferences().active_style_pack_id, style.id);
    assert!(b.list_history().unwrap().is_empty());
    assert!(!provider_received(&second));
    assert!(a.sync_list_devices().await.unwrap().contains(&fingerprint));

    a.update_vocabulary_phrase(&item.id, "edited-on-A".into())
        .unwrap();
    b.update_vocabulary_phrase(&item.id, "edited-on-B".into())
        .unwrap();
    let (left, right) = tokio::join!(Box::pin(a.sync_now()), Box::pin(b.sync_now()));
    left.unwrap();
    right.unwrap();
    a.sync_now().await.unwrap();
    b.sync_now().await.unwrap();
    let mut conflicts = b.sync_list_conflicts().await.unwrap();
    assert_eq!(conflicts.len(), 1);
    let conflict = conflicts.pop().unwrap();
    assert_eq!(conflict.reviewed_versions.len(), 2);
    let choice = conflict.reviewed_versions.first().unwrap().clone();
    b.sync_resolve_conflict(conflict.conflict_id, conflict.reviewed_versions, choice)
        .await
        .unwrap();
    b.sync_now().await.unwrap();
    a.sync_now().await.unwrap();
    assert!(a.sync_list_conflicts().await.unwrap().is_empty());
    let result = a.list_vocabulary().unwrap();
    assert_eq!(result, b.list_vocabulary().unwrap());
    assert!(matches!(
        result[0].phrase.as_str(),
        "edited-on-A" | "edited-on-B"
    ));

    a.sync_set_scopes(SyncScope::ALL.into()).await.unwrap();
    a.sync_now().await.unwrap();
    b.sync_set_scopes(SyncScope::ALL.into()).await.unwrap();
    b.sync_now().await.unwrap();
    assert!(provider_received(&second));
    let history = b.list_history().unwrap();
    assert_eq!(history[0].final_text, HISTORY);
    assert_eq!(history[0].has_audio_recording, Some(false));
    assert!(!fs_ops::is_file(
        second.dir.path().join("recordings/session.wav")
    ));
    a.sync_now().await.unwrap();
    a.sync_revoke_device(fingerprint).await.unwrap();
    assert!(b.sync_now().await.is_err());
    assert_eq!(b.sync_status().unwrap().state, SyncState::Revoked);
    assert_private(&first, &created.recovery_phrase);
    assert_private(&second, &created.recovery_phrase);
    b.sync_disconnect(true).await.unwrap();
    assert_eq!(b.list_vocabulary().unwrap(), result);
    assert!(provider_received(&second));
    assert_eq!(b.list_history().unwrap()[0].final_text, HISTORY);

    let restored = Device::new().await;
    let c = &restored.backend;
    configure(c, &dav).await;
    let status = c
        .sync_recover_with_phrase(created.recovery_phrase.clone(), None, None)
        .await
        .unwrap();
    assert!(status.warning_code.is_some());
    assert_eq!(c.list_vocabulary().unwrap(), result);
    assert_eq!(c.get_preferences().active_style_pack_id, style.id);
    assert_private(&restored, &created.recovery_phrase);
    for upload in dav.uploads.lock().iter() {
        for secret in [
            created.recovery_phrase.as_str(),
            KEY,
            HISTORY,
            "fixture-dictionary",
            "local-audio-fixture",
        ] {
            assert!(!contains(upload, secret));
        }
    }
    let disconnected = a.sync_disconnect(true).await.unwrap();
    assert_eq!(disconnected.mode, SyncMode::Disabled);
    assert_eq!(a.list_vocabulary().unwrap(), result);
    assert!(provider_received(&first));
    assert_eq!(a.list_history().unwrap()[0].final_text, HISTORY);
    assert_eq!(a.get_preferences().active_style_pack_id, style.id);
    assert_eq!(
        fs_ops::read(first.dir.path().join("recordings/session.wav")).unwrap(),
        b"local-audio-fixture"
    );
    assert!(!first
        .credentials
        .secrets
        .lock()
        .contains_key("sync.device_seed"));
    assert!(!first
        .credentials
        .secrets
        .lock()
        .contains_key("sync.dav_password"));
    for backend in [a, b, c] {
        backend.shutdown().await.unwrap();
    }
}
