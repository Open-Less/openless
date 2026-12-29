use super::*;
use rusqlite::{types::Value, Connection};
use std::collections::BTreeMap;

fn database(device: &Device) -> Connection {
    let db = Connection::open(crate::store::database_path(device.dir.path())).unwrap();
    let integrity: String = db
        .query_row("PRAGMA integrity_check", [], |r| r.get(0))
        .unwrap();
    assert_eq!(integrity, "ok");
    db
}

pub(super) fn intent_rows(device: &Device) -> i64 {
    database(device)
        .query_row("SELECT count(*) FROM sync_intent", [], |r| r.get(0))
        .unwrap()
}

fn user_rows(device: &Device) -> BTreeMap<&'static str, Vec<Vec<Value>>> {
    let db = database(device);
    let mut snapshot = BTreeMap::new();
    for table in [
        "store_document",
        "source_document",
        "dictionary_entry",
        "history_session",
        "style_pack",
        "correction_rule",
        "activity_day",
        "activity_source",
        "activity_app_count",
        "usage_record",
    ] {
        let mut stmt = db
            .prepare(&format!("SELECT * FROM {table} ORDER BY rowid"))
            .unwrap();
        let columns = stmt.column_count();
        let rows = stmt
            .query_map([], |r| (0..columns).map(|i| r.get(i)).collect())
            .unwrap();
        snapshot.insert(
            table,
            rows.collect::<rusqlite::Result<Vec<Vec<Value>>>>().unwrap(),
        );
    }
    snapshot
}

pub(super) fn assert_data(first: &Device, other: &Device) {
    let a = &first.backend;
    let b = &other.backend;
    let sorted = |backend: &OpenLessBackend| {
        let mut words = backend.list_vocabulary().unwrap();
        words.sort_by(|x, y| x.id.cmp(&y.id));
        words
    };
    assert_eq!(sorted(a), sorted(b));
    assert!(sorted(b).iter().any(|e| e.phrase == fixture("WORD")));
    let prefs = b.get_preferences();
    assert_eq!(
        prefs.working_languages,
        a.get_preferences().working_languages
    );
    assert_eq!(prefs.translation_target_language, "日本語");
    assert_eq!(
        prefs.active_style_pack_id,
        a.get_preferences().active_style_pack_id
    );
    assert_eq!(
        b.get_style_pack(&prefs.active_style_pack_id).unwrap().name,
        fixture("STYLE")
    );
    assert_eq!(
        *other.credentials.providers.lock(),
        *first.credentials.providers.lock()
    );
    assert!(provider_received(other));
    let mut history = a.list_history().unwrap();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].final_text, HISTORY);
    history[0].has_audio_recording = Some(false);
    assert_eq!(b.list_history().unwrap(), history);
    assert!(!fs_ops::is_file(
        other.dir.path().join("recordings/session.wav")
    ));
}

pub(super) async fn reset_after_key_loss(device: &Device) {
    let prior = device.backend.sync_status().unwrap();
    let ui = device.backend.sync_ui_preferences_snapshot().await.unwrap();
    assert_eq!(
        serde_json::to_value(&ui.preferences).unwrap()["locale"],
        "zh-TW"
    );
    let rows = user_rows(device);
    for table in [
        "store_document",
        "dictionary_entry",
        "history_session",
        "style_pack",
    ] {
        assert!(!rows[table].is_empty());
    }
    let providers = device.credentials.providers.lock().clone().unwrap();
    let prefs = device.backend.get_preferences();
    let styles = device
        .backend
        .list_style_packs(&prefs.active_style_pack_id)
        .unwrap();
    device.backend.shutdown().await.unwrap();
    assert!(device
        .credentials
        .secrets
        .lock()
        .remove("sync.device_seed")
        .is_some());
    let reopened = device.reopen().await;
    assert_eq!(
        reopened.sync_now().await.unwrap_err().message,
        "recovery_required"
    );
    assert_eq!(
        reopened.sync_status().unwrap().state,
        SyncState::NeedsRecovery
    );
    assert_eq!(
        reopened.sync_disconnect(true).await.unwrap(),
        crate::sync::SyncStatus::default()
    );
    // The separate local wrapping key still protects the UI mirror after disconnect.
    assert!(device
        .credentials
        .secrets
        .lock()
        .keys()
        .all(|key| key.starts_with("cloud-sync.e2ee.local.")));
    assert_eq!(reopened.sync_ui_preferences_snapshot().await.unwrap(), ui);
    assert!(user_rows(device) == rows);
    assert!(json!(reopened.get_preferences()) == json!(prefs));
    assert_eq!(
        reopened
            .list_style_packs(&prefs.active_style_pack_id)
            .unwrap(),
        styles
    );
    assert_eq!(
        device.credentials.providers.lock().as_ref(),
        Some(&providers)
    );
    let total: usize = rows.values().map(Vec::len).sum();
    println!(
        "RESET tables={} rows={total} changed=0 providers={} sync_secrets_cleared=true local_ui_preserved=true",
        rows.len(),
        providers.credentials.len()
    );
    custom(&reopened).await;
    let fresh = reopened.sync_create_vault(None).await.unwrap();
    assert_eq!(fresh.status.state, SyncState::Ready);
    assert_ne!(fresh.status.vault_address, prior.vault_address);
    assert_ne!(fresh.status.device_id, prior.device_id);
    assert_eq!(reopened.sync_now().await.unwrap().pending_changes, 0);
    assert!(user_rows(device) == rows);
    assert_eq!(
        device.credentials.providers.lock().as_ref(),
        Some(&providers)
    );
    reopened.shutdown().await.unwrap();
}
