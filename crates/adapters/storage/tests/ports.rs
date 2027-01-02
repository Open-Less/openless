use futures::executor::block_on;
use openless_adapter_storage::Storage;
use openless_credentials_contract::*;
use openless_history_contract::*;
use openless_knowledge_contract::*;
use openless_lifecycle_contract::*;
use openless_providers_contract::*;
use openless_sync_contract::*;
use openless_values::*;
use serde_json::json;
use std::{
    collections::HashMap,
    fs,
    sync::{Arc, Mutex},
    time::Duration,
};
#[derive(Default)]
struct Items(Mutex<HashMap<String, Box<[u8]>>>);
fn vault_id(key: ItemKey) -> String {
    if key.namespace == "official" {
        key.account
    } else {
        format!("{}/{}", key.namespace, key.account)
    }
}
impl SecureItems for Items {
    fn read(&self, key: ItemKey) -> VaultResult<'_, ProtectedValue> {
        Box::pin(async move {
            self.0
                .lock()
                .unwrap()
                .get(&vault_id(key))
                .cloned()
                .map(ProtectedValue)
                .ok_or(CredentialError::Missing)
        })
    }
    fn write(&self, key: ItemKey, value: ProtectedValue) -> VaultResult<'_, ()> {
        Box::pin(async move {
            self.0.lock().unwrap().insert(vault_id(key), value.0);
            Ok(())
        })
    }
    fn remove(&self, key: ItemKey) -> VaultResult<'_, ()> {
        Box::pin(async move {
            self.0.lock().unwrap().remove(&vault_id(key));
            Ok(())
        })
    }
}
#[derive(Default, Clone)]
struct Vault {
    items: Arc<Items>,
    adopted: Arc<Mutex<HashMap<String, Box<[u8]>>>>,
    stop_after: Option<usize>,
}
impl CredentialVault for Vault {
    fn store(
        &self,
        purpose: SecretPurpose,
        input: ProtectedInput,
    ) -> VaultResult<'_, CredentialRef> {
        Box::pin(async move {
            let reference = CredentialRef(format!("{purpose:?}"));
            self.adopted
                .lock()
                .unwrap()
                .insert(reference.0.clone(), input.0);
            Ok(reference)
        })
    }
    fn resolve(&self, r: CredentialRef) -> VaultResult<'_, ProtectedValue> {
        Box::pin(async move {
            self.adopted
                .lock()
                .unwrap()
                .get(&r.0)
                .cloned()
                .map(ProtectedValue)
                .ok_or(CredentialError::Missing)
        })
    }
    fn remove(&self, r: CredentialRef) -> VaultResult<'_, ()> {
        Box::pin(async move {
            self.adopted.lock().unwrap().remove(&r.0);
            Ok(())
        })
    }
}
impl Vault {
    fn open(&self, root: &tempfile::TempDir) -> Storage {
        let saved = self.adopted.clone();
        let stop = self.stop_after;
        Storage::open(
            &root.path().join("new"),
            root.path(),
            "official",
            self.items.clone(),
            Arc::new(self.clone()),
            Arc::new(move |purpose, value| {
                let saved = saved.clone();
                Box::pin(async move {
                    let mut map = saved.lock().unwrap();
                    let id = format!("{purpose:?}");
                    let reference = CredentialRef(id.clone());
                    if map.contains_key(&id) {
                        return Ok(AdoptionOutcome::PreservedExisting(reference));
                    }
                    if Some(map.len()) == stop {
                        return Err(CredentialError::Locked);
                    }
                    map.insert(id, value.0);
                    Ok(AdoptionOutcome::Adopted(reference))
                })
            }),
            {
                let vault = self.clone();
                Arc::new(move |_, reference| {
                    let vault = vault.clone();
                    Box::pin(async move { vault.resolve(reference).await })
                })
            },
        )
        .unwrap()
    }
}
fn page() -> PageRequest {
    PageRequest {
        limit: 10.try_into().unwrap(),
        after: None,
    }
}
fn history() -> HistoryQuery {
    HistoryQuery {
        text: None,
        time: None,
        channel: None,
        page: page(),
    }
}
async fn next(
    s: &mut BoxStream<'static, Result<AudioFrame, RecordingError>>,
) -> Option<Result<AudioFrame, RecordingError>> {
    std::future::poll_fn(|cx| s.as_mut().poll_next(cx)).await
}
#[test]
fn official_upgrade_resumes_without_loss_and_never_replays_after_edits() {
    block_on(async {
        let root = tempfile::tempdir().unwrap();
        let mut vault = Vault {
            stop_after: Some(1),
            ..Default::default()
        };
        let db = rusqlite::Connection::open(root.path().join("openless.sqlite3")).unwrap();
        db.execute_batch("PRAGMA user_version=3;
CREATE TABLE store_document(name TEXT PRIMARY KEY,payload TEXT,revision INTEGER,updated_at_ms INTEGER);
CREATE TABLE dictionary_entry(id TEXT PRIMARY KEY,seq INTEGER,payload TEXT);
CREATE TABLE correction_rule(id TEXT PRIMARY KEY,seq INTEGER,payload TEXT);
CREATE TABLE style_pack(id TEXT PRIMARY KEY,seq INTEGER,payload TEXT);
CREATE TABLE history_session(id TEXT PRIMARY KEY,seq INTEGER,payload TEXT);
CREATE TABLE usage_record(id TEXT PRIMARY KEY,occurred_at_ms INTEGER,payload TEXT);
CREATE TABLE activity_day(date TEXT PRIMARY KEY,count INTEGER,chars INTEGER,duration_ms INTEGER);
INSERT INTO activity_day VALUES('2023-01-01',5,72,1023);").unwrap();
        let settings = json!({
            "launchAtLogin": true,
            "voiceActivationEnabled": true,
            "translationTargetLanguage": "de",
            "activeStylePackId": "pack",
            "pipelineMode": "multimodal",
            "localAsrFallbackEnabled": true,
            "activeAsrProvider": "fast",
            "language": "zh-CN",
            "recordAudioForDebug": true
        });
        db.execute(
            "INSERT INTO store_document VALUES('preferences.json',?,7,12)",
            [settings.to_string()],
        )
        .unwrap();
        for (table, row) in [
            (
                "history_session",
                json!({
                    "id": "entry",
                    "createdAt": "2023-01-01T01:00:00Z",
                    "rawTranscript": "draft",
                    "finalText": "final",
                    "durationMs": 55,
                    "stylePackId": "pack",
                    "asrProvider": "fast",
                    "llmProvider": "editor",
                    "hasAudioRecording": true
                }),
            ),
            (
                "dictionary_entry",
                json!({"id":"word","phrase":"OpenLess","enabled":false,"notes":"user note","hitCount":4}),
            ),
            (
                "correction_rule",
                json!({"id":"fix","pattern":"open less","replacement":"OpenLess","enabled":true}),
            ),
            (
                "style_pack",
                json!({
                    "id": "pack",
                    "name": "Book",
                    "description": "user",
                    "prompt": "Edit",
                    "active": true,
                    "examples": [
                        {
                            "input": "i",
                            "output": "I"
                        }
                    ]
                }),
            ),
            (
                "usage_record",
                json!({
                    "id": "usage",
                    "occurredAtMs": 1672534800000_i64,
                    "channel": "editor",
                    "provider": "ark",
                    "model": "m",
                    "inputTokens": 4,
                    "outputTokens": 9,
                    "audioMs": 55
                }),
            ),
        ] {
            db.execute(
                &format!("INSERT INTO {table} VALUES(?,0,?)"),
                [row["id"].as_str().unwrap(), &row.to_string()],
            )
            .unwrap();
        }
        let envelope = json!({
            "version": 2,
            "active": {
                "asr": "fast",
                "llm": "editor"
            },
            "providers": {
                "asr": {
                    "fast": {
                        "providerType": "openai",
                        "order": 0,
                        "displayName": "Speech",
                        "apiKey": "secret-fast",
                        "baseURL": "https://speech.test",
                        "model": "large"
                    },
                    "slow": {
                        "providerType": "whisper",
                        "order": 1,
                        "enabled": false,
                        "apiKey": "secret-slow"
                    }
                },
                "llm": {
                    "editor": {
                        "providerType": "ark",
                        "apiKey": "secret-editor"
                    }
                }
            },
            "omni": {
                "providers": {
                    "vision": {
                        "providerType": "custom",
                        "apiKey": "secret-vision"
                    }
                }
            },
            "marketplace": {
                "githubAccessToken": "secret-market"
            }
        });
        vault.items.0.lock().unwrap().insert(
            "credentials.v2".into(),
            envelope.to_string().into_bytes().into(),
        );
        fs::create_dir(root.path().join("recordings")).unwrap();
        let mut audio = hound::WavWriter::create(
            root.path().join("recordings/entry.wav"),
            hound::WavSpec {
                channels: 1,
                sample_rate: 16000,
                bits_per_sample: 16,
                sample_format: hound::SampleFormat::Int,
            },
        )
        .unwrap();
        audio.write_sample(16384_i16).unwrap();
        audio.finalize().unwrap();
        let store = vault.open(&root);
        assert_eq!(
            store.migrate().await,
            Err(MigrationError::CredentialStoreLocked)
        );
        assert!(PreferenceStore::load(&store).await.is_err());
        assert!(store.search(history()).await.is_err());
        drop(store);
        let first = vault.adopted.lock().unwrap().keys().next().unwrap().clone();
        vault
            .adopted
            .lock()
            .unwrap()
            .insert(first.clone(), b"edited".to_vec().into());
        vault.stop_after = None;
        let store = vault.open(&root);
        let report = store.migrate().await.unwrap();
        assert!(matches!(report, MigrationReport::Completed(_)));
        assert_eq!(vault.adopted.lock().unwrap().len(), 5);
        assert_eq!(vault.adopted.lock().unwrap()[&first].as_ref(), b"edited");
        assert_eq!(
            vault.items.0.lock().unwrap()["credentials.v2"].as_ref(),
            envelope.to_string().as_bytes()
        );
        let prefs = PreferenceStore::load(&store).await.unwrap().unwrap();
        assert!(prefs.settings.launch_at_login && prefs.settings.voice_activation);
        assert_eq!(
            prefs.settings.translation_language,
            Some(LanguageTag("de".into()))
        );
        let mut cfg = ChannelStore::load(&store).await.unwrap();
        assert_eq!(cfg.pipeline, Pipeline::Multimodal);
        assert!(cfg.local_asr_backup);
        assert_eq!(cfg.channels.len(), 4);
        let fast = cfg.channels.iter().find(|c| c.name == "Speech").unwrap();
        let ChannelTarget::Cloud(ref target) = fast.target else {
            panic!()
        };
        assert_eq!(target.service.0, "openai");
        assert_eq!(target.model.as_ref().unwrap().0, "large");
        assert_eq!(target.endpoint.as_deref(), Some("https://speech.test"));
        assert!(target.credential.is_some());
        let slow = cfg.channels.iter().find(|c| c.name == "slow").unwrap();
        assert!(!slow.enabled);
        assert!(slow.priority > fast.priority);
        {
            let adopted = vault.adopted.lock().unwrap();
            for (name, key) in [
                ("Speech", "secret-fast"),
                ("slow", "secret-slow"),
                ("editor", "secret-editor"),
                ("vision", "secret-vision"),
            ] {
                let ch = cfg.channels.iter().find(|c| c.name == name).unwrap();
                let ChannelTarget::Cloud(cloud) = &ch.target else {
                    panic!()
                };
                let handle = &cloud.credential.as_ref().unwrap().0;
                assert_eq!(handle, &format!("{:?}", SecretPurpose::Provider(ch.id)));
                assert_eq!(
                    adopted[handle].as_ref(),
                    if handle == &first {
                        b"edited"
                    } else {
                        key.as_bytes()
                    }
                );
            }
            assert_eq!(adopted["Marketplace"].as_ref(), b"secret-market");
        }
        assert_eq!(
            store.state().await.unwrap().retention,
            RecordingRetention::KeepIndefinitely
        );
        let knowledge = KnowledgeStore::load(&store).await.unwrap();
        assert_eq!(knowledge.vocabulary[0].term, "OpenLess");
        assert!(!knowledge.vocabulary[0].enabled);
        assert_eq!(knowledge.corrections[0].replacement, "OpenLess");
        assert_eq!(knowledge.styles[0].document.examples[0].output, "I");
        assert_eq!(knowledge.active_style, Some(knowledge.styles[0].id));
        let rows = store.search(history()).await.unwrap().items;
        assert_eq!(rows.len(), 1);
        let record = &rows[0];
        assert_eq!(record.style, knowledge.active_style);
        assert_eq!(record.captured_at, WallTimestamp(1672534800000));
        assert_eq!(prefs.settings.language, LanguageTag("zh-CN".into()));
        assert_eq!(knowledge.styles[0].document.instruction, "Edit");
        assert_eq!(knowledge.corrections[0].original, "open less");
        assert_eq!(record.recognition_channel, Some(fast.id));
        assert_eq!(record.duration, Duration::from_millis(55));
        assert_eq!(record.original_text, "draft");
        assert_eq!(record.final_text, "final");
        let mut stream = RecordingStore::read(&store, record.recording.unwrap())
            .await
            .unwrap();
        assert_eq!(next(&mut stream).await.unwrap().unwrap().samples, vec![0.5]);
        let usage = store
            .usage(UsageQuery {
                time: None,
                channel: record.polish_channel,
                page: page(),
            })
            .await
            .unwrap()
            .items;
        assert_eq!(usage.len(), 1);
        assert_eq!(usage[0].input_tokens, Some(4));
        assert_eq!(Some(usage[0].channel), record.polish_channel);
        let day = TimeRange {
            start_inclusive: WallTimestamp(1672531200000),
            end_exclusive: WallTimestamp(1672617600000),
        };
        let bucket = &store.activity(vec![day]).await.unwrap()[0];
        assert_eq!(
            (bucket.dictation_count, bucket.word_count, bucket.duration),
            (5, 72, Duration::from_millis(1023))
        );
        let mut changed = prefs.settings;
        changed.launch_at_login = false;
        PreferenceStore::save(&store, Some(prefs.revision), changed.clone())
            .await
            .unwrap();
        assert!(matches!(
            PreferenceStore::save(&store, None, changed.clone()).await,
            Err(PreferenceError::Conflict { .. })
        ));
        cfg.channels.clear();
        ChannelStore::save(&store, cfg).await.unwrap();
        KnowledgeStore::commit(
            &store,
            KnowledgeCommit {
                expected_revision: knowledge.revision,
                changes: vec![KnowledgeChange::DeleteVocabulary(
                    knowledge.vocabulary[0].id,
                )],
            },
        )
        .await
        .unwrap();
        drop(store);
        let store = vault.open(&root);
        assert_eq!(
            store.migrate().await.unwrap(),
            MigrationReport::AlreadyComplete
        );
        assert_eq!(
            PreferenceStore::load(&store)
                .await
                .unwrap()
                .unwrap()
                .settings,
            changed
        );
        assert_eq!(store.search(history()).await.unwrap().items, rows);
        assert!(
            ChannelStore::load(&store)
                .await
                .unwrap()
                .channels
                .is_empty()
        );
        assert!(
            KnowledgeStore::load(&store)
                .await
                .unwrap()
                .vocabulary
                .is_empty()
        );
        let original: String = db
            .query_row("SELECT payload FROM dictionary_entry", [], |r| r.get(0))
            .unwrap();
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&original).unwrap(),
            json!({"id":"word","phrase":"OpenLess","enabled":false,"notes":"user note","hitCount":4})
        );
        assert_eq!(
            db.query_row("SELECT payload FROM store_document", [], |r| r
                .get::<_, String>(0))
                .unwrap(),
            settings.to_string()
        );
    })
}
#[test]
fn corrupt_documents_stay_untouched_and_repaired_sources_can_retry() {
    block_on(async {
        let root = tempfile::tempdir().unwrap();
        let vault = Vault::default();
        let prefs = root.path().join("preferences.json");
        fs::write(&prefs, "{broken").unwrap();
        let store = vault.open(&root);
        assert_eq!(store.migrate().await, Err(MigrationError::SourceUnreadable));
        assert_eq!(fs::read_to_string(&prefs).unwrap(), "{broken");
        fs::write(&prefs, r#"{"launchAtLogin":true}"#).unwrap();
        fs::write(
            root.path().join("dictionary.json"),
            r#"[{},{"id":"a","phrase":"keep"}]"#,
        )
        .unwrap();
        let MigrationReport::Completed(counts) = store.migrate().await.unwrap() else {
            panic!()
        };
        assert!(
            counts.iter().any(|c| c.scope == MigrationScope::Dictionary
                && c.imported == 1
                && c.preserved == 1)
        );
        assert_eq!(
            KnowledgeStore::load(&store).await.unwrap().vocabulary[0].term,
            "keep"
        );
    })
}
#[test]
fn atomic_edits_and_stable_history_retry() {
    block_on(async {
        let root = tempfile::tempdir().unwrap();
        let store = Vault::default().open(&root);
        assert_eq!(
            store.migrate().await.unwrap(),
            MigrationReport::NoLegacyData
        );
        let config = ChannelStore::load(&store).await;
        assert!(config.is_ok());
        let cfg = config.unwrap();
        let mut invalid = cfg.clone();
        invalid.channels.push(Channel {
            id: ChannelId(1),
            name: "test".into(),
            role: ProviderRole::Asr,
            enabled: true,
            priority: 0,
            target: ChannelTarget::Cloud(CloudChannel {
                service: ServiceId("cloud".into()),
                endpoint: Some("https://key@cloud.test".into()),
                model: None,
                credential: None,
            }),
        });
        assert_eq!(
            ChannelStore::save(&store, invalid).await,
            Err(ChannelStoreError::InvalidConfiguration)
        );
        let state = KnowledgeStore::load(&store).await.unwrap();
        let term = VocabularyEntry {
            id: VocabularyId(1),
            term: "term".into(),
            pronunciation: None,
            language: None,
            enabled: true,
        };
        let changes = vec![
            KnowledgeChange::SaveVocabulary(term.clone()),
            KnowledgeChange::SelectStyle(Some(StyleId(55))),
        ];
        assert!(
            KnowledgeStore::commit(
                &store,
                KnowledgeCommit {
                    expected_revision: state.revision,
                    changes
                }
            )
            .await
            .is_err()
        );
        assert_eq!(KnowledgeStore::load(&store).await.unwrap(), state);
        let record = DictationRecord {
            id: RecordId(33),
            revision: Revision(1),
            captured_at: WallTimestamp(400),
            duration: Duration::from_nanos(45),
            original_text: "words".into(),
            final_text: "Words!".into(),
            word_count: 1,
            style: None,
            recognition_channel: None,
            polish_channel: None,
            recording: Some(RecordingId(99)),
        };
        let usage = UsageEntry {
            occurred_at: record.captured_at,
            channel: ChannelId(7),
            service: "service".into(),
            model: None,
            record: Some(record.id),
            input_tokens: Some(7),
            output_tokens: None,
            input_audio: None,
            output_audio: None,
        };
        let capture = HistoryCommit {
            operation: OperationId(10),
            change: HistoryChange::Capture {
                record: record.clone(),
                usage: vec![usage.clone()],
            },
        };
        HistoryStore::commit(&store, capture.clone()).await.unwrap();
        HistoryStore::commit(&store, capture).await.unwrap();
        assert_eq!(
            HistoryStore::read(&store, record.id)
                .await
                .unwrap()
                .unwrap(),
            record
        );
        assert_eq!(
            store
                .usage(UsageQuery {
                    time: None,
                    channel: None,
                    page: page()
                })
                .await
                .unwrap()
                .items,
            vec![usage]
        );
        let mut delete = HistoryCommit {
            operation: OperationId(10),
            change: HistoryChange::Delete {
                record: record.id,
                expected_revision: record.revision,
            },
        };
        assert!(HistoryStore::commit(&store, delete.clone()).await.is_err());
        delete.operation = OperationId(11);
        HistoryStore::commit(&store, delete).await.unwrap();
        assert_eq!(
            store
                .recordings_due_for_removal(page())
                .await
                .unwrap()
                .items,
            vec![RecordingId(99)]
        );
        HistoryStore::commit(
            &store,
            HistoryCommit {
                operation: OperationId(12),
                change: HistoryChange::AcknowledgeRecordingRemoval(RecordingId(99)),
            },
        )
        .await
        .unwrap();
        assert!(
            store
                .recordings_due_for_removal(page())
                .await
                .unwrap()
                .items
                .is_empty()
        );
    })
}
#[test]
fn published_cut_survives_restart_and_keeps_later_edits() {
    block_on(async {
        let root = tempfile::tempdir().unwrap();
        let vault = Vault::default();
        let store = vault.open(&root);
        store.migrate().await.unwrap();
        let scopes = Scopes::from([Scope::Core]);
        let proposal = DisclosureProposal {
            revision: Revision(1),
            disclosure: Revision(42),
            config: SyncConfig {
                destination: Destination::Official,
                scopes: scopes.clone(),
            },
        };
        let rev =
            SyncPreferences::save(&store, Revision(0), SyncSettings::Pending(proposal.clone()))
                .await;
        assert!(rev.is_ok());
        let rev = rev.unwrap();
        let mut stale = proposal.clone();
        stale.disclosure = Revision(43);
        assert!(
            SyncPreferences::save(&store, rev, SyncSettings::Accepted(Consent(stale)))
                .await
                .is_err()
        );
        SyncPreferences::save(
            &store,
            rev,
            SyncSettings::Accepted(Consent(proposal.clone())),
        )
        .await
        .unwrap();
        store
            .bind(Binding {
                vault: "vault".into(),
                device_identity: "device".into(),
            })
            .unwrap();
        let mut prefs = Preferences {
            language: LanguageTag("en".into()),
            launch_at_login: true,
            voice_activation: false,
            translation_language: None,
            onboarding: Onboarding::Complete,
        };
        let first = PreferenceStore::save(&store, None, prefs.clone())
            .await
            .unwrap();
        let head = store.head(&scopes).unwrap();
        assert!(head.pending_through.0 > 0);
        store
            .apply(
                head.generation,
                JournalChange::Freeze(Publication {
                    expected: None,
                    cut: head.pending_through,
                    scopes: scopes.clone(),
                    head: vec![1].into(),
                    objects: ["obj".into()].into(),
                    uploaded: Default::default(),
                    intent: vec![2].into(),
                }),
            )
            .unwrap();
        assert!(
            store
                .apply(
                    head.generation,
                    JournalChange::ConfirmUpload {
                        head: vec![3].into(),
                        object: "obj".into()
                    }
                )
                .is_err()
        );
        store
            .apply(
                head.generation,
                JournalChange::ConfirmUpload {
                    head: vec![1].into(),
                    object: "obj".into(),
                },
            )
            .unwrap();
        prefs.voice_activation = true;
        PreferenceStore::save(&store, Some(first), prefs.clone())
            .await
            .unwrap();
        drop(store);
        let store = vault.open(&root);
        store.migrate().await.unwrap();
        assert!(
            matches!(SyncPreferences::load(&store).await.unwrap().1,SyncSettings::Accepted(Consent(p)) if p==proposal)
        );
        assert!(
            SyncJournal::load(&store)
                .unwrap()
                .unwrap()
                .uploaded
                .contains("obj")
        );
        let current = store.head(&scopes).unwrap();
        assert_eq!(
            SyncData::commit(&store, head.generation, ReplicaChange::Disconnect),
            Err(SyncError::Conflict)
        );
        let next = SyncData::commit(
            &store,
            current.generation,
            ReplicaChange::Settle {
                anchor: Anchor {
                    validator: "v".into(),
                    checkpoint: vec![1].into(),
                    complete: scopes.clone(),
                },
                settlement: Settlement::Published,
                merge: |_, _, _| panic!(),
            },
        )
        .unwrap();
        assert!(SyncJournal::load(&store).unwrap().is_none());
        assert!(store.head(&scopes).unwrap().pending_through > head.pending_through);
        SyncData::commit(&store, next, ReplicaChange::Disconnect).unwrap();
        assert_eq!(
            PreferenceStore::load(&store)
                .await
                .unwrap()
                .unwrap()
                .settings,
            prefs
        );
        assert!(matches!(
            SyncPreferences::load(&store).await.unwrap().1,
            SyncSettings::Disconnected
        ));
    })
}
#[test]
fn chunked_legacy_vault_and_sqlite_recover_after_partial_input() {
    block_on(async {
        let root = tempfile::tempdir().unwrap();
        let vault = Vault::default();
        let source = root.path().join("openless.sqlite3");
        fs::write(&source, b"not sqlite").unwrap();
        let store = vault.open(&root);
        assert_eq!(store.migrate().await, Err(MigrationError::SourceUnreadable));
        assert_eq!(fs::read(&source).unwrap(), b"not sqlite");
        fs::remove_file(source).unwrap();
        let manifest = json!({"version":1,"openless_credentials_storage":"chunked","chunks":2,"generation":"g1"});
        let raw = json!({
            "version": 2,
            "providers": {
                "asr": {
                    "speech": {
                        "providerType": "openai",
                        "order": 0,
                        "apiKey": "key-from-chunks"
                    },
                    "system": {
                        "providerType": "apple-speech",
                        "order": 1
                    }
                }
            },
            "web_search": "private-search-settings"
        })
        .to_string()
        .into_bytes();
        let (a, b) = raw.split_at(24);
        {
            let mut map = vault.items.0.lock().unwrap();
            map.insert("sync.session_token".into(), b"token".to_vec().into());
            map.insert("sync.dav_password".into(), b"password".to_vec().into());
            map.insert(
                "credentials.v1".into(),
                manifest.to_string().into_bytes().into(),
            );
            map.insert("credentials.v1.chunk.g1.0".into(), a.into());
        }
        assert_eq!(store.migrate().await, Err(MigrationError::SourceUnreadable));
        assert!(vault.adopted.lock().unwrap().is_empty());
        vault
            .items
            .0
            .lock()
            .unwrap()
            .insert("credentials.v1.chunk.g1.1".into(), b.into());
        store.migrate().await.unwrap();
        let cfg = ChannelStore::load(&store).await.unwrap();
        assert!(
            matches!(&cfg.channels[1].target,ChannelTarget::LocalAsr{model} if model.0=="apple-speech")
        );
        let map = vault.items.0.lock().unwrap();
        assert_eq!(
            map["official.migration.v1/credentials.v1.chunk.g1.0"].as_ref(),
            a
        );
        assert_eq!(
            map["official.migration.v1/credentials.v1.chunk.g1.1"].as_ref(),
            b
        );
        assert_eq!(
            map["official.migration.v1/sync.dav_password"].as_ref(),
            b"password"
        );
        assert_eq!(
            map["official.migration.v1/sync.session_token"].as_ref(),
            b"token"
        );
        assert_eq!(
            vault.adopted.lock().unwrap()["SyncAccount"].as_ref(),
            b"token"
        );
        let ChannelTarget::Cloud(cloud) = &cfg.channels[0].target else {
            panic!()
        };
        assert_eq!(
            vault.adopted.lock().unwrap()[&cloud.credential.as_ref().unwrap().0].as_ref(),
            b"key-from-chunks"
        );
    })
}

fn incoming(
    _: Option<&[Candidate]>,
    _: &[Candidate],
    received: &[Candidate],
) -> Result<Vec<Candidate>, SyncError> {
    Ok(received
        .iter()
        .map(|c| match c {
            Candidate::Deleted => Candidate::Deleted,
            Candidate::Value(v) => Candidate::Value(ProtectedValue(v.0.clone())),
        })
        .collect())
}
#[test]
fn pull_restores_protected_conflicts_and_resolves_only_the_reviewed_set() {
    block_on(async {
        let root = tempfile::tempdir().unwrap();
        let vault = Vault::default();
        let store = vault.open(&root);
        store.migrate().await.unwrap();
        store
            .bind(Binding {
                vault: "vault".into(),
                device_identity: "device".into(),
            })
            .unwrap();
        let scopes = Scopes::from([Scope::Credentials]);
        let g = store.head(&scopes).unwrap().generation;
        let g = SyncData::commit(&store, g, ReplicaChange::BeginPull).unwrap();
        let row = ReplicaRecord {
            key: RecordKey {
                scope: Scope::Credentials,
                id: "key".into(),
            },
            versions: vec![
                Candidate::Value(ProtectedValue(vec![3, 4, 5].into())),
                Candidate::Deleted,
            ],
        };
        let g = SyncData::commit(&store, g, ReplicaChange::Stage(vec![row])).unwrap();
        assert!(store.conflicts(&scopes).unwrap().is_empty());
        drop(store);
        let store = vault.open(&root);
        store.migrate().await.unwrap();
        let change = |merge| ReplicaChange::Settle {
            anchor: Anchor {
                validator: "v".into(),
                checkpoint: vec![42].into(),
                complete: scopes.clone(),
            },
            settlement: Settlement::Pulled,
            merge,
        };
        assert_eq!(
            SyncData::commit(&store, g, change(|_, _, _| Err(SyncError::Integrity))),
            Err(SyncError::Integrity)
        );
        assert!(store.head(&scopes).unwrap().anchor.is_none());
        let g = SyncData::commit(&store, g, change(incoming)).unwrap();
        let mut reviewed = store.conflicts(&scopes).unwrap().pop().unwrap();
        assert!(matches!(&reviewed.versions[0],Candidate::Value(v) if v.0.as_ref()==[3,4,5]));
        reviewed.versions.pop();
        assert!(
            SyncData::commit(
                &store,
                g,
                ReplicaChange::Resolve {
                    reviewed,
                    choice: Candidate::Deleted
                }
            )
            .is_err()
        );
        let reviewed = store.conflicts(&scopes).unwrap().pop().unwrap();
        SyncData::commit(
            &store,
            g,
            ReplicaChange::Resolve {
                reviewed,
                choice: Candidate::Deleted,
            },
        )
        .unwrap();
        let mut deleted = 0;
        store
            .scan(&scopes, Scan::Pending, &mut |row| {
                if matches!(row.versions.as_slice(), [Candidate::Deleted]) {
                    deleted += 1
                };
                Ok(())
            })
            .unwrap();
        assert_eq!(deleted, 1);
    })
}

struct Frames(std::collections::VecDeque<Result<AudioFrame, RecordingError>>);
impl Stream for Frames {
    type Item = Result<AudioFrame, RecordingError>;
    fn poll_next(
        mut self: std::pin::Pin<&mut Self>,
        _: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Self::Item>> {
        std::task::Poll::Ready(self.0.pop_front())
    }
}
#[test]
fn interrupted_recording_is_invisible_and_can_be_retried_once() {
    block_on(async {
        let root = tempfile::tempdir().unwrap();
        let vault = Vault::default();
        let store = vault.open(&root);
        store.migrate().await.unwrap();
        let id = RecordingId(71);
        let frame = AudioFrame {
            sequence: SequenceNo(91),
            timestamp: MonotonicTick(854),
            sample_rate: 48000.try_into().unwrap(),
            channels: 2.try_into().unwrap(),
            samples: vec![0.25, -0.75],
            discontinuity: true,
        };
        let write = |items| RecordingWrite {
            id,
            audio: Box::pin(Frames(items)),
        };
        assert_eq!(
            store
                .write(write(
                    [Ok(frame.clone()), Err(RecordingError::Interrupted)].into()
                ))
                .await,
            Err(RecordingError::Interrupted)
        );
        assert!(matches!(
            RecordingStore::read(&store, id).await,
            Err(RecordingError::NotFound)
        ));
        let mut second = frame.clone();
        second.sequence = SequenceNo(92);
        second.timestamp = MonotonicTick(955);
        second.discontinuity = false;
        store
            .write(write([Ok(frame.clone()), Ok(second.clone())].into()))
            .await
            .unwrap();
        assert_eq!(
            store.write(write([Ok(frame.clone())].into())).await,
            Err(RecordingError::Conflict)
        );
        drop(store);
        let store = vault.open(&root);
        store.migrate().await.unwrap();
        let mut playback = RecordingStore::read(&store, id).await.unwrap();
        assert_eq!(next(&mut playback).await, Some(Ok(frame.clone())));
        assert_eq!(next(&mut playback).await, Some(Ok(second.clone())));
        assert!(next(&mut playback).await.is_none());
        let mut interrupted = RecordingStore::read(&store, id).await.unwrap();
        assert_eq!(next(&mut interrupted).await, Some(Ok(frame.clone())));
        store.remove(id).await.unwrap();
        assert_eq!(
            next(&mut interrupted).await,
            Some(Err(RecordingError::Interrupted))
        );
        assert!(next(&mut interrupted).await.is_none());
        store
            .write(write([Ok(frame.clone()), Ok(second.clone())].into()))
            .await
            .unwrap();
        let mut replaced = RecordingStore::read(&store, id).await.unwrap();
        store.remove(id).await.unwrap();
        store
            .write(write([Ok(frame), Ok(second)].into()))
            .await
            .unwrap();
        assert_eq!(
            next(&mut replaced).await,
            Some(Err(RecordingError::Interrupted))
        );
        store.remove(id).await.unwrap();
        store.remove(id).await.unwrap();
        assert!(matches!(
            RecordingStore::read(&store, id).await,
            Err(RecordingError::NotFound)
        ));
    })
}

fn checkpoint(store: &Storage, scope: Scope) -> Vec<ReplicaRecord> {
    let mut rows = vec![];
    store
        .scan(&Scopes::from([scope]), Scan::Checkpoint, &mut |row| {
            rows.push(row);
            Ok(())
        })
        .unwrap();
    rows
}
fn receive(store: &Storage, scope: Scope, rows: Vec<ReplicaRecord>) {
    let scopes = Scopes::from([scope]);
    let g = store.head(&scopes).unwrap().generation;
    let g = SyncData::commit(store, g, ReplicaChange::BeginPull).unwrap();
    let g = SyncData::commit(store, g, ReplicaChange::Stage(rows)).unwrap();
    SyncData::commit(
        store,
        g,
        ReplicaChange::Settle {
            anchor: Anchor {
                validator: "next".into(),
                checkpoint: vec![4].into(),
                complete: scopes,
            },
            settlement: Settlement::Pulled,
            merge: incoming,
        },
    )
    .unwrap();
}

#[test]
fn portable_settings_exclude_device_choices_and_channels_require_credentials_opt_in() {
    block_on(async {
        let a = tempfile::tempdir().unwrap();
        let b = tempfile::tempdir().unwrap();
        let source = Vault::default();
        let destination = Vault::default();
        let left = source.open(&a);
        let right = destination.open(&b);
        left.migrate().await.unwrap();
        right.migrate().await.unwrap();
        let mut prefs = Preferences {
            language: LanguageTag("de".into()),
            launch_at_login: true,
            voice_activation: true,
            translation_language: None,
            onboarding: Onboarding::Complete,
        };
        PreferenceStore::save(&left, None, prefs.clone())
            .await
            .unwrap();
        prefs.launch_at_login = false;
        prefs.onboarding = Onboarding::Welcome;
        prefs.language = LanguageTag("en".into());
        PreferenceStore::save(&right, None, prefs).await.unwrap();
        let id = ChannelId(7);
        source.adopted.lock().unwrap().insert(
            "left-only".into(),
            Box::from(&b"synthetic provider secret"[..]),
        );
        let config = ProviderConfiguration {
            revision: Revision(0),
            pipeline: Pipeline::Traditional,
            local_asr_backup: true,
            channels: vec![
                Channel {
                    id,
                    name: "Office".into(),
                    role: ProviderRole::Asr,
                    enabled: true,
                    priority: 0,
                    target: ChannelTarget::Cloud(CloudChannel {
                        service: ServiceId("openai".into()),
                        endpoint: None,
                        model: None,
                        credential: Some(CredentialRef("left-only".into())),
                    }),
                },
                Channel {
                    id: ChannelId(8),
                    name: "Offline".into(),
                    role: ProviderRole::Asr,
                    enabled: true,
                    priority: 1,
                    target: ChannelTarget::LocalAsr {
                        model: LocalModelId("my local file".into()),
                    },
                },
            ],
        };
        let config = ChannelStore::save(&left, config).await.unwrap();
        receive(&right, Scope::Core, checkpoint(&left, Scope::Core));
        assert!(
            ChannelStore::load(&right)
                .await
                .unwrap()
                .channels
                .is_empty()
        );
        let merged = PreferenceStore::load(&right)
            .await
            .unwrap()
            .unwrap()
            .settings;
        assert_eq!(merged.language, LanguageTag("de".into()));
        assert!(!merged.launch_at_login);
        assert_eq!(merged.onboarding, Onboarding::Welcome);
        receive(
            &right,
            Scope::Credentials,
            checkpoint(&left, Scope::Credentials),
        );
        drop(right);
        let right = destination.open(&b);
        right.migrate().await.unwrap();
        let saved = ChannelStore::load(&right).await.unwrap();
        assert_eq!(saved.channels.len(), 1);
        assert!(!saved.local_asr_backup);
        let ChannelTarget::Cloud(target) = &saved.channels[0].target else {
            panic!("expected cloud channel")
        };
        let reference = target.credential.as_ref().unwrap();
        assert_eq!(
            destination.adopted.lock().unwrap()[&reference.0].as_ref(),
            b"synthetic provider secret"
        );
        source
            .adopted
            .lock()
            .unwrap()
            .insert("left-only".into(), Box::from(&b"rotated"[..]));
        ChannelStore::save(&left, config).await.unwrap();
        receive(
            &right,
            Scope::Credentials,
            checkpoint(&left, Scope::Credentials),
        );
        let updated = ChannelStore::load(&right).await.unwrap();
        let ChannelTarget::Cloud(target) = &updated.channels[0].target else {
            panic!("expected cloud channel")
        };
        assert_eq!(
            destination.adopted.lock().unwrap()[&target.credential.as_ref().unwrap().0].as_ref(),
            b"rotated"
        );
    })
}

#[test]
fn local_guide_progress_survives_upgrade_and_updates_atomically_with_the_stage() {
    block_on(async {
        let root = tempfile::tempdir().unwrap();
        let vault = Vault::default();
        let first = json!({"guideProgress":{"version":1,"step":"recognition","name":"Test"},"autostartInitialized":true});
        fs::write(
            root.path().join("desktop-onboarding.json"),
            first.to_string(),
        )
        .unwrap();
        fs::write(root.path().join("preferences.json"), r#"{"language":"en"}"#).unwrap();
        let db = vault.open(&root);
        db.migrate().await.unwrap();
        let prefs = PreferenceStore::load(&db).await.unwrap().unwrap();
        assert_eq!(prefs.settings.onboarding, Onboarding::ProviderSetup);
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&db.guide_checkpoint().unwrap()).unwrap(),
            first
        );
        let mut second = first.clone();
        second["guideProgress"]["step"] = json!("polish");
        let next = second.to_string().into_bytes();
        let rev = db
            .save_guide(prefs.revision, prefs.settings.clone(), &next)
            .unwrap();
        assert_eq!(
            db.save_guide(
                prefs.revision,
                prefs.settings,
                &first.to_string().into_bytes()
            ),
            Err(PreferenceError::Conflict { current: rev })
        );
        drop(db);
        let db = vault.open(&root);
        db.migrate().await.unwrap();
        assert_eq!(db.guide_checkpoint().unwrap(), next);
        assert_eq!(
            PreferenceStore::load(&db).await.unwrap().unwrap().revision,
            rev
        );
    })
}
