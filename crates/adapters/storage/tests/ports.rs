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
    fn stage(&self, p: SecretPurpose, input: ProtectedInput) -> VaultResult<'_, CredentialRef> {
        Box::pin(async move {
            let mut values = self.adopted.lock().unwrap();
            let key = format!("{p:?}.candidate.{}", values.len());
            values.insert(key.clone(), input.0);
            Ok(CredentialRef(key))
        })
    }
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
        source: None,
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
        fs::write(
            root.path().join("typography.json"),
            json!({
                "version": 1, "sidebar_groups": [true, false], "width": "wide",
                "scrollbar_visibility": "when_scrolling",
                "fonts": {"ui": "cjk", "body": "song", "title": "serif", "code": "mono", "numbers": "humanist"}
            }).to_string()
        ).unwrap();
        let settings = json!({
            "stackedRowLayout": true,
            "launchAtLogin": true,
            "workingLanguages":["zh-CN","fr"],
            "remoteInputPort":41533,
            "remoteInputDefaultMode":"hold",
            "capsuleDisplayModeV2":"foregroundWindowScreen",
            "audioDsp":{"noiseStrength":66,"gainDb":6,"vadEnabled":true,"vadThresholdDb":-27,"equalizerBandsDb":[0,1,2,3,4,5,4,3,2,1]},
            "enterToFinishRecording":true,
            "autoEnterAfterInsert":true,
            "autoEnterAfterInsertDelayMs":650,
            "historyMaxEntries":123,
            "audioRecordingMaxEntries":17,
            "polishContextWindowMinutes":4,
            "historyRetentionDays":21,
            "autoUpdateCheck":false,
            "microphoneDeviceName": "Desk input",
            "themeMode": "dark",
            "showCapsule": false,
            "capsuleTranscriptFontSize": 17,
            "startMinimized": true,
            "silenceAutoStopEnabled": true,
            "silenceAutoStopSeconds": 2.5,
            "echoCancellationEnabled": true,
            "chineseScriptPreference": "traditional",
            "translationShiftTapCount": 2,
            "dictationHotkey":{"primary":"rightAlt","modifiers":[]},
            "qaHotkey":{"primary":"q","modifiers":["cmd"]},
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
        db.execute("INSERT INTO store_document VALUES('app-style-routing.json',?,8,12)",
            [json!({"categories":{"email":"pack"},"memberships":{"macos:Mail":"email","macos:Writer":"email"},"apps":{"macos:Writer":{"stylePackId":"pack","seen":true}}}).to_string()]).unwrap();
        for (table, row) in [
            (
                "history_session",
                json!({
                    "id": "entry",
                    "createdAt": "2023-01-01T01:00:00Z",
                    "rawTranscript": "draft",
                    "source":"quick_note", "appName":"Editor","insertStatus":"pasteSent",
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
                json!({"id":"fix","pattern":"open less","replacement":"OpenLess","enabled":true,"isRegex":true,"source":"learned"}),
            ),
            (
                "style_pack",
                json!({
                    "id": "pack",
                    "name": "Book",
                    "description": "user",
                    "prompt": "Edit","selectionPrompt":"Translate","kind":"builtin",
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
                    "inputTokens": 4,"cachedInputTokens":3,"cacheWriteInputTokens":1,"purpose":"selection",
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
            "web_search":json!({"provider":"brave","apiKey":"synthetic-search-key"}).to_string(),
            "active": {
                "asr": "fast",
                "llm": "editor"
            },
            "providers": {
                "asr": {
                    "fast": {
                        "providerType": "openai","serviceTier":"priority","advancedConfig":{"enableItn":true,"chunkDurationMs":2500},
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
                        "requestFormat":"messages","messagesThinking":"budget","thinkingBudget":"2048","maxTokens":"4096",
                        "polishContextWindowMinutes":"3","extraHeaders":{"X-Title":"sample","Authorization":"private legacy key"},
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
        assert_eq!(vault.adopted.lock().unwrap().len(), 6);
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
        assert_eq!(prefs.settings.appearance, Appearance::Dark);
        let visual = prefs.settings.desktop.typography;
        assert_eq!(visual.sidebar_groups, [true, false]);
        assert_eq!(visual.width, ReadingWidth::Wide);
        assert_eq!(
            visual.scrollbar_visibility,
            ScrollbarVisibility::WhenScrolling
        );
        assert_eq!(visual.fonts.ui, FontFamily::Cjk);
        assert_eq!(visual.fonts.title, FontFamily::Serif);
        assert_eq!(visual.fonts.body, FontFamily::Song);
        assert_eq!(visual.fonts.code, FontFamily::Mono);
        assert_eq!(visual.fonts.numbers, FontFamily::Humanist);
        assert!(prefs.settings.desktop.stacked_row_layout);
        assert_eq!(
            prefs.settings.desktop.search.service,
            openless_assist_contract::SearchService::Brave
        );
        let key = prefs.settings.desktop.search.credential.clone().unwrap();
        assert_eq!(
            vault.resolve(key).await.unwrap().0.as_ref(),
            b"synthetic-search-key"
        );
        for row in checkpoint(&store, Scope::Core) {
            for value in row.versions {
                if let Candidate::Value(value) = value {
                    assert!(!String::from_utf8_lossy(&value.0).contains("synthetic-search-key"));
                }
            }
        }
        assert_eq!(
            prefs.settings.capture.working_languages,
            [LanguageTag("zh-CN".into()), LanguageTag("fr".into())]
        );
        assert_eq!(prefs.settings.capture.dsp.gain_db, 6);
        assert_eq!(prefs.settings.capture.dsp.noise_strength, 66);
        assert!(prefs.settings.capture.enter_to_finish);
        assert_eq!(prefs.settings.capture.insertion.auto_enter_delay_ms, 650);
        assert_eq!(prefs.settings.desktop.remote.port, 41533);
        assert_eq!(
            prefs.settings.desktop.display_target,
            DisplayTarget::ForegroundWindowScreen
        );
        assert!(!prefs.settings.desktop.automatic_updates);
        assert_eq!(prefs.settings.desktop.audio_limit, Some(17));
        assert_eq!(prefs.settings.desktop.history_limit, Some(123));
        assert_eq!(prefs.settings.desktop.history_retention_days, 21);
        assert_eq!(prefs.settings.capture.polish_context_minutes, 4);
        assert_eq!(
            prefs.settings.capture.microphone.as_deref(),
            Some("Desk input")
        );
        assert_eq!(prefs.settings.capture.quick_translate_taps, Some(2));
        assert_eq!(prefs.settings.capture.silence_ms, Some(2500));
        assert!(prefs.settings.capture.echo_cancellation);
        assert_eq!(prefs.settings.capture.shortcuts.len(), 2);
        assert_eq!(prefs.settings.desktop.capsule_transcript_font_size, 17);
        assert!(prefs.settings.desktop.start_minimized && !prefs.settings.desktop.show_capsule);
        let mut cfg = ChannelStore::load(&store).await.unwrap();
        assert_eq!(cfg.pipeline, Pipeline::Multimodal);
        assert!(cfg.local_asr_backup);
        assert_eq!(cfg.channels.len(), 4);
        let fast = cfg.channels.iter().find(|c| c.name == "Speech").unwrap();
        let ChannelTarget::Cloud(ref target) = fast.target else {
            panic!()
        };
        assert_eq!(target.service.0, "openai");
        assert_eq!(target.advanced.tier, ServiceTier::Priority);
        assert_eq!(target.advanced.enable_itn, Some(true));
        assert_eq!(target.advanced.chunk_ms, Some(2500));
        assert_eq!(target.model.as_ref().unwrap().0, "large");
        assert_eq!(target.endpoint.as_deref(), Some("https://speech.test"));
        assert!(target.credential.is_some());
        let editor = cfg.channels.iter().find(|c| c.name == "editor").unwrap();
        let ChannelTarget::Cloud(editor) = &editor.target else {
            panic!()
        };
        assert_eq!(editor.advanced.format, RequestFormat::Messages);
        assert_eq!(editor.advanced.thinking, Thinking::Budget(2048));
        assert_eq!(editor.advanced.max_tokens, Some(4096));
        assert_eq!(editor.advanced.context_minutes, Some(3));
        assert_eq!(
            editor.advanced.headers,
            [("X-Title".into(), "sample".into())]
        );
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
        assert_eq!(knowledge.categories[0].style, knowledge.active_style);
        assert_eq!(knowledge.memberships.len(), 2);
        assert_eq!(knowledge.routing_rules.len(), 1);
        let rows = store.search(history()).await.unwrap().items;
        assert_eq!(rows.len(), 1);
        let record = &rows[0];
        assert_eq!(record.style, knowledge.active_style);
        assert_eq!(record.source, RecordSource::QuickNote);
        assert_eq!(record.delivery, Some(DeliveryStatus::Unknown));
        assert_eq!(record.application.as_deref(), Some("Editor"));
        assert!(knowledge.styles[0].builtin);
        assert_eq!(
            knowledge.styles[0].document.selection_prompt.as_deref(),
            Some("Translate")
        );
        assert!(knowledge.corrections[0].learned && knowledge.corrections[0].is_regex);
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
        assert_eq!(usage[0].purpose, UsagePurpose::Selection);
        assert_eq!(usage[0].cached_input_tokens, Some(3));
        assert_eq!(usage[0].cache_write_tokens, Some(1));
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
        changed.desktop.typography.sidebar_groups = [false, true];
        changed.desktop.typography.width = ReadingWidth::Narrow;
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
fn damaged_rows_and_files_leave_valid_official_data_usable_after_restart() {
    block_on(async {
        let root = tempfile::tempdir().unwrap();
        let vault = Vault::default();
        let db = rusqlite::Connection::open(root.path().join("openless.sqlite3")).unwrap();
        db.execute_batch(r#"
            CREATE TABLE store_document(name TEXT PRIMARY KEY,payload TEXT);
            INSERT INTO store_document VALUES('desktop-onboarding.json','{bad');
            INSERT INTO store_document VALUES('app-style-routing.json','{"memberships":{"":"invalid","editor":"   ","mail":"letters"}}');
            INSERT INTO store_document VALUES('preferences.json','{"language":"ja","marketplaceBaseUrl":"https://catalog.test/api"}');
            CREATE TABLE dictionary_entry(id TEXT PRIMARY KEY,seq INTEGER,payload TEXT);
            INSERT INTO dictionary_entry VALUES(NULL,0,'{}');
            INSERT INTO dictionary_entry VALUES('a',1,'{"id":"a","phrase":"手帳","note":"日本語","hits":17}');
            INSERT INTO dictionary_entry VALUES('b',2,'{"id":"b","phrase":"工具","notes":"legacy","hitCount":9}');
            CREATE TABLE activity_day(date TEXT PRIMARY KEY,count INTEGER,chars INTEGER,duration_ms INTEGER);
            INSERT INTO activity_day VALUES('2023-01-01',5,72,1023),('2023-01-02','bad',0,0);
        "#).unwrap();
        let broken = root.path().join("style-packs.json");
        fs::write(&broken, "[{").unwrap();
        fs::write(root.path().join("correction-rules.json"), "{}").unwrap();
        fs::write(root.path().join("history.json"), json!([
            {"id":"auto","createdAt":"2024-01-02T00:00:00Z","rawTranscript":"raw","finalText":"中文テスト OpenLess"},
            {"id":"stored","createdAt":"2024-01-01T00:00:00Z","rawTranscript":"raw","finalText":"中文","wordCount":7}
        ]).to_string()).unwrap();
        let store = vault.open(&root);
        let MigrationReport::Completed(counts) = store.migrate().await.unwrap() else {
            panic!()
        };
        for scope in [
            MigrationScope::Preferences,
            MigrationScope::Dictionary,
            MigrationScope::StylePacks,
            MigrationScope::Corrections,
            MigrationScope::ActivityAndUsage,
        ] {
            assert!(
                counts.iter().any(|c| c.scope == scope && c.preserved == 1),
                "{scope:?}"
            );
        }
        let known = KnowledgeStore::load(&store).await.unwrap();
        assert_eq!(
            known.memberships,
            [(ApplicationId("mail".into()), "letters".into())]
        );
        let mut word = known.vocabulary[0].clone();
        word.term = "手帳を開く".into();
        KnowledgeStore::commit(
            &store,
            KnowledgeCommit {
                expected_revision: known.revision,
                changes: vec![KnowledgeChange::SaveVocabulary(word)],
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
        let prefs = PreferenceStore::load(&store)
            .await
            .unwrap()
            .unwrap()
            .settings;
        assert_eq!(prefs.language, LanguageTag("ja".into()));
        assert!(prefs.desktop.debug_audio);
        assert_eq!(
            store.state().await.unwrap().retention,
            RecordingRetention::KeepIndefinitely
        );
        let rows = store.search(history()).await.unwrap().items;
        assert_eq!(
            rows.iter().map(|r| r.word_count).collect::<Vec<_>>(),
            [6, 7]
        );
        let words = KnowledgeStore::load(&store).await.unwrap().vocabulary;
        assert_eq!(words.len(), 2);
        assert_eq!(words[0].term, "手帳を開く");
        assert_eq!(
            (words[0].note.as_deref(), words[0].hits),
            (Some("日本語"), 17)
        );
        assert_eq!(
            (words[1].note.as_deref(), words[1].hits),
            (Some("legacy"), 9)
        );
        assert_eq!(
            store.marketplace_base_url().as_deref(),
            Some("https://catalog.test/api")
        );
        assert_eq!(fs::read(&broken).unwrap(), b"[{");
        assert_eq!(
            db.query_row(
                "SELECT payload FROM store_document WHERE name='desktop-onboarding.json'",
                [],
                |r| r.get::<_, String>(0)
            )
            .unwrap(),
            "{bad"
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
        let usage = root.path().join("service-usage.json");
        fs::write(&usage, r#"{"version":2,"records":[]}"#).unwrap();
        assert_eq!(
            store.migrate().await,
            Err(MigrationError::UnsupportedVersion)
        );
        fs::write(&usage, r#"{"version":1,"records":[]}"#).unwrap();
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
                advanced: Default::default(),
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
            learned: false,
            id: VocabularyId(1),
            term: "term".into(),
            note: None,
            hits: 0,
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
            pipeline: Default::default(),
            delivery: Some(DeliveryStatus::Unknown),
            source: RecordSource::QuickNote,
            application: Some("Research".into()),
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
            provenance: Default::default(),
            role: None,
            speech_chars: None,
            purpose: UsagePurpose::Polish,
            cached_input_tokens: Some(2),
            cache_write_tokens: Some(0),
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
        let mut notes = history();
        notes.source = Some(RecordSource::Dictation);
        assert!(store.search(notes.clone()).await.unwrap().items.is_empty());
        notes.source = Some(RecordSource::QuickNote);
        assert_eq!(
            store.search(notes).await.unwrap().items,
            std::slice::from_ref(&record)
        );
        HistoryStore::commit(
            &store,
            HistoryCommit {
                operation: OperationId(13),
                change: HistoryChange::ClearUsage,
            },
        )
        .await
        .unwrap();
        assert!(
            store
                .usage(UsageQuery {
                    time: None,
                    channel: None,
                    page: page()
                })
                .await
                .unwrap()
                .items
                .is_empty()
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
            desktop: DesktopSettings::default(),
            capture: CaptureSettings::default(),
            appearance: Appearance::default(),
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
        let synced = WallTimestamp(1_798_888_800_123);
        store
            .mark_synced(&Consent(proposal.clone()), synced)
            .unwrap();
        drop(store);
        let store = vault.open(&root);
        store.migrate().await.unwrap();
        assert_eq!(store.head(&scopes).unwrap().last_synced_at, Some(synced));
        assert_eq!(
            SyncData::commit(
                &store,
                next,
                ReplicaChange::DisconnectReviewed(Revision(888))
            ),
            Err(SyncError::Conflict)
        );
        assert_eq!(store.head(&scopes).unwrap().last_synced_at, Some(synced));
        SyncData::commit(&store, next, ReplicaChange::Disconnect).unwrap();
        assert_eq!(store.head(&scopes).unwrap().last_synced_at, None);
        assert_eq!(
            store.mark_synced(&Consent(proposal), synced),
            Err(SyncError::ConsentRequired)
        );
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
fn windows_password(value: &str) -> Box<[u8]> {
    value.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

#[test]
fn legacy_vault_imports_utf16_passwords_and_keeps_embedded_sync_out_of_live_slots() {
    block_on(async {
        let root = tempfile::tempdir().unwrap();
        let items = Arc::new(Items::default());
        let (store, vault) = isolated_profile(&root, items.clone());
        let prefs = root.path().join("preferences.json");
        let input = br#"{"remoteInputPin":"012345"}"#;
        fs::write(&prefs, input).unwrap();
        let bytes = windows_password(&json!({
            "version": 1,
            "providers": {"asr": {"speech": {"displayName": "中文🎙", "apiKey": "音频-key"}}},
            "_macosLocalSyncKeys": {"sync.device_seed": "seed", "sync.session_token": "login", "sync.dav_password": "dav"}
        }).to_string());
        items
            .0
            .lock()
            .unwrap()
            .insert("synthetic/credentials.v1".into(), bytes.clone());
        store.migrate().await.unwrap();
        let cfg = ChannelStore::load(&store).await.unwrap();
        assert_eq!(cfg.channels[0].name, "中文🎙");
        let ChannelTarget::Cloud(c) = &cfg.channels[0].target else {
            panic!()
        };
        let key = vault
            .clone()
            .read_provider(cfg.channels[0].id, c.credential.clone().unwrap())
            .await
            .unwrap();
        assert_eq!(key.0.as_ref(), "音频-key".as_bytes());
        let pin = vault.reference(SecretPurpose::RemotePairing);
        assert_eq!(
            vault.resolve(pin.clone()).await.unwrap().0.as_ref(),
            b"012345"
        );
        for purpose in [SecretPurpose::SyncDevice, SecretPurpose::SyncAccount] {
            assert!(matches!(
                vault.resolve(vault.reference(purpose)).await,
                Err(CredentialError::Missing)
            ));
        }
        assert_eq!(fs::read(&prefs).unwrap(), input);
        assert_eq!(items.0.lock().unwrap()["synthetic/credentials.v1"], bytes);
        vault
            .store(SecretPurpose::RemotePairing, submitted("246810"))
            .await
            .unwrap();
        drop(store);
        let (store, vault) = isolated_profile(&root, items.clone());
        assert_eq!(store.migrate().await, Ok(MigrationReport::AlreadyComplete));
        assert_eq!(vault.resolve(pin).await.unwrap().0.as_ref(), b"246810");
        let map = items.0.lock().unwrap();
        for (account, value) in [
            ("device_seed", "seed"),
            ("session_token", "login"),
            ("dav_password", "dav"),
        ] {
            assert_eq!(
                map[&format!("synthetic.migration.v1/sync.{account}")].as_ref(),
                value.as_bytes()
            );
        }
    })
}

#[test]
fn legacy_vault_uses_injected_file_fallback_and_preserves_existing_secrets() {
    block_on(async {
        let root = tempfile::tempdir().unwrap();
        let items = Arc::new(Items::default());
        let (store, vault) = isolated_profile(&root, items.clone());
        let home = tempfile::tempdir().unwrap();
        let path = home.path().join("credentials.json");
        let bytes = json!({
            "version": 2,
            "marketplace": {"githubAccessToken": "file-token"},
            "providers": {"llm": "bad", "asr": {"voice": {"apiKey": "key"}}}
        })
        .to_string();
        fs::write(&path, &bytes).unwrap();
        fs::write(
            root.path().join("preferences.json"),
            br#"{"remoteInputPin":"012345"}"#,
        )
        .unwrap();
        let pin = vault
            .store(SecretPurpose::RemotePairing, submitted("654321"))
            .await
            .unwrap();
        let account = vault
            .store(SecretPurpose::SyncAccount, submitted("current"))
            .await
            .unwrap();
        {
            let mut map = items.0.lock().unwrap();
            map.insert(
                "synthetic/sync.session_token".into(),
                b"old".as_slice().into(),
            );
            map.insert(
                "synthetic/web_search.config".into(),
                b"{broken".as_slice().into(),
            );
        }
        let store = store.with_legacy_credentials(path.clone());
        store.migrate().await.unwrap();
        let token = vault.reference(SecretPurpose::Marketplace);
        assert_eq!(
            vault.resolve(token).await.unwrap().0.as_ref(),
            b"file-token"
        );
        assert_eq!(ChannelStore::load(&store).await.unwrap().channels.len(), 1);
        assert_eq!(vault.resolve(pin).await.unwrap().0.as_ref(), b"654321");
        assert_eq!(vault.resolve(account).await.unwrap().0.as_ref(), b"current");
        assert_eq!(fs::read_to_string(&path).unwrap(), bytes);
    })
}

#[test]
fn legacy_vault_preserves_other_data_when_optional_credentials_are_malformed() {
    block_on(async {
        let root = tempfile::tempdir().unwrap();
        let items = Arc::new(Items::default());
        let (store, vault) = isolated_profile(&root, items.clone());
        fs::write(
            root.path().join("preferences.json"),
            br#"{"launchAtLogin":true,"remoteInputPin":"bad"}"#,
        )
        .unwrap();
        items.0.lock().unwrap().insert(
            "synthetic/credentials.v2".into(),
            b"{broken".as_slice().into(),
        );
        store.migrate().await.unwrap();
        assert!(
            PreferenceStore::load(&store)
                .await
                .unwrap()
                .unwrap()
                .settings
                .launch_at_login
        );
        assert!(matches!(
            vault
                .resolve(vault.reference(SecretPurpose::RemotePairing))
                .await,
            Err(CredentialError::Missing)
        ));
        assert_eq!(
            items.0.lock().unwrap()["synthetic/credentials.v2"].as_ref(),
            b"{broken"
        );
    })
}

#[test]
fn chunked_legacy_vault_and_sqlite_recover_after_partial_input() {
    check_chunked_vault(|value| value.as_bytes().into());
    check_chunked_vault(windows_password);
}

fn check_chunked_vault(encode: fn(&str) -> Box<[u8]>) {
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
        .to_string();
        let raw = encode(&raw);
        let (a, b) = raw.split_at(24);
        {
            let mut map = vault.items.0.lock().unwrap();
            map.insert("sync.session_token".into(), b"token".to_vec().into());
            map.insert("sync.dav_password".into(), b"password".to_vec().into());
            map.insert("credentials.v1".into(), encode(&manifest.to_string()));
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
        assert!(!vault.adopted.lock().unwrap().contains_key("SyncAccount"));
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
            desktop: DesktopSettings::default(),
            capture: CaptureSettings::default(),
            appearance: Appearance::default(),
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
        prefs.capture.microphone = Some("usb:headset".into());
        prefs.appearance = Appearance::Dark;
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
                        advanced: Default::default(),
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
        assert_eq!(merged.capture.microphone.as_deref(), Some("usb:headset"));
        assert_eq!(merged.appearance, Appearance::Dark);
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
        assert_eq!(PreferenceStore::guide_checkpoint(&db).await.unwrap(), next);
        assert_eq!(
            PreferenceStore::load(&db).await.unwrap().unwrap().revision,
            rev
        );
    })
}

fn isolated_profile(
    root: &tempfile::TempDir,
    items: Arc<Items>,
) -> (Storage, Arc<openless_adapter_credentials::Vault>) {
    let vault = Arc::new(openless_adapter_credentials::Vault::new(
        "synthetic",
        items.clone(),
    ));
    let adopt = vault.clone();
    let read = vault.clone();
    let db = Storage::open(
        &root.path().join("profile"),
        root.path(),
        "synthetic",
        items,
        vault.clone(),
        Arc::new(move |purpose, input| adopt.clone().adopt_input(purpose, input)),
        Arc::new(move |id, reference| read.clone().read_provider(id, reference)),
    )
    .unwrap();
    (db, vault)
}
fn submitted(value: &str) -> ProtectedInput {
    ProtectedInput(value.as_bytes().into())
}
#[test]
fn provider_rejected_rotation_preserves_the_published_secret_across_restart_and_sync() {
    block_on(async {
        let root = tempfile::tempdir().unwrap();
        let items = Arc::new(Items::default());
        let (store, vault) = isolated_profile(&root, items.clone());
        store.migrate().await.unwrap();
        let id = ChannelId(35);
        let live = vault
            .store(SecretPurpose::Provider(id), submitted("published"))
            .await
            .unwrap();
        let draft = |rev, reference, url: &str| ProviderConfiguration {
            revision: Revision(rev),
            pipeline: Pipeline::Traditional,
            local_asr_backup: false,
            channels: vec![Channel {
                id,
                name: "Speech".into(),
                role: ProviderRole::Asr,
                enabled: true,
                priority: 0,
                target: ChannelTarget::Cloud(CloudChannel {
                    service: ServiceId("openai".into()),
                    model: None,
                    credential: Some(reference),
                    endpoint: Some(url.into()),
                    advanced: ProviderOptions::default(),
                }),
            }],
        };
        let url = "https://speech.test/v1";
        let active = ChannelStore::save(&store, draft(0, live.clone(), url))
            .await
            .unwrap();
        let attempt = vault
            .stage(SecretPurpose::Provider(id), submitted("unpublished"))
            .await
            .unwrap();
        assert!(matches!(
            ChannelStore::save(&store, draft(0, attempt.clone(), url)).await,
            Err(ChannelStoreError::Conflict { .. })
        ));
        assert_eq!(
            ChannelStore::save(
                &store,
                draft(1, attempt.clone(), "https://invalid@host.test")
            )
            .await,
            Err(ChannelStoreError::InvalidConfiguration)
        );
        assert_eq!(
            ChannelStore::save(&store, draft(1, live.clone(), "https://different.test")).await,
            Err(ChannelStoreError::InvalidConfiguration)
        );
        drop(store);
        let (store, vault) = isolated_profile(&root, items);
        store.migrate().await.unwrap();
        assert_eq!(ChannelStore::load(&store).await.unwrap(), active);
        assert_eq!(vault.resolve(live).await.unwrap().0.as_ref(), b"published");
        let second = tempfile::tempdir().unwrap();
        let (destination, remote) = isolated_profile(&second, Arc::new(Items::default()));
        destination.migrate().await.unwrap();
        receive(
            &destination,
            Scope::Credentials,
            checkpoint(&store, Scope::Credentials),
        );
        let imported = ChannelStore::load(&destination).await.unwrap();
        let ChannelTarget::Cloud(target) = &imported.channels[0].target else {
            panic!()
        };
        assert_eq!(
            remote
                .resolve(target.credential.clone().unwrap())
                .await
                .unwrap()
                .0
                .as_ref(),
            b"published"
        );
        vault.remove(attempt).await.unwrap();
    });
}
#[test]
fn webdav_rejected_rotation_does_not_change_accepted_destination_or_its_account() {
    block_on(async {
        use openless_adapter_sync::WebDav;
        let root = tempfile::tempdir().unwrap();
        let items = Arc::new(Items::default());
        let (store, vault) = isolated_profile(&root, items.clone());
        store.migrate().await.unwrap();
        let url = "https://dav.test/folder";
        let credentials =
            |secret| WebDav::credentials(url, Some("user"), submitted(secret)).unwrap();
        let saved = vault
            .stage(SecretPurpose::SyncAccount, credentials("previous"))
            .await
            .unwrap();
        let proposal = |account, endpoint: &str| DisclosureProposal {
            revision: Revision(1),
            disclosure: Revision(7),
            config: SyncConfig {
                destination: Destination::WebDav {
                    endpoint: endpoint.into(),
                    account,
                },
                scopes: Scopes::from([Scope::Core]),
            },
        };
        let original = proposal(saved.clone(), url);
        let rev =
            SyncPreferences::save(&store, Revision(0), SyncSettings::Pending(original.clone()))
                .await
                .unwrap();
        let accepted = SyncSettings::Accepted(Consent(original.clone()));
        let current = SyncPreferences::save(&store, rev, accepted).await.unwrap();
        let candidate = vault
            .stage(SecretPurpose::SyncAccount, credentials("new"))
            .await
            .unwrap();
        assert_eq!(
            SyncPreferences::save(
                &store,
                rev,
                SyncSettings::Pending(proposal(candidate.clone(), url))
            )
            .await,
            Err(SyncError::Conflict)
        );
        assert_eq!(
            SyncPreferences::save(
                &store,
                current,
                SyncSettings::Pending(proposal(saved.clone(), "https://other.test"))
            )
            .await,
            Err(SyncError::InvalidData)
        );
        vault.remove(candidate).await.unwrap();
        drop(store);
        let (store, vault) = isolated_profile(&root, items);
        store.migrate().await.unwrap();
        assert!(
            matches!(SyncPreferences::load(&store).await.unwrap(),(value,SyncSettings::Accepted(Consent(p))) if value==current && p==original)
        );
        assert_eq!(
            vault.resolve(saved).await.unwrap().0,
            credentials("previous").0
        );
        assert!(checkpoint(&store, Scope::Credentials).is_empty());
    });
}

#[test]
fn published_handles_cannot_be_rebound_after_rotation_or_deletion() {
    block_on(async {
        let dir = tempfile::tempdir().unwrap();
        let items = Arc::new(Items::default());
        let (store, vault) = isolated_profile(&dir, items.clone());
        store.migrate().await.unwrap();
        let id = ChannelId(902);
        let candidate = |revision, credential, endpoint: &str| ProviderConfiguration {
            revision: Revision(revision),
            pipeline: Pipeline::Traditional,
            local_asr_backup: false,
            channels: vec![Channel {
                id,
                enabled: true,
                name: "Office".into(),
                role: ProviderRole::LanguageModel,
                priority: 0,
                target: ChannelTarget::Cloud(CloudChannel {
                    service: ServiceId("openai".into()),
                    model: None,
                    endpoint: Some(endpoint.into()),
                    credential,
                    advanced: Default::default(),
                }),
            }],
        };
        let first = vault
            .store(SecretPurpose::Provider(id), submitted("initial"))
            .await
            .unwrap();
        let old = "https://first.test/v1";
        let next = "https://second.test/v1";
        ChannelStore::save(&store, candidate(0, Some(first.clone()), old))
            .await
            .unwrap();
        let replacement = vault
            .stage(SecretPurpose::Provider(id), submitted("rotated"))
            .await
            .unwrap();
        let published = ChannelStore::save(&store, candidate(1, Some(replacement.clone()), old))
            .await
            .unwrap();
        drop(store);
        let (store, vault) = isolated_profile(&dir, items.clone());
        store.migrate().await.unwrap();
        let mut headers = candidate(2, Some(replacement.clone()), old);
        if let ChannelTarget::Cloud(target) = &mut headers.channels[0].target {
            target
                .advanced
                .headers
                .push(("X-Workspace".into(), "other".into()));
        }
        for rejected in [
            candidate(2, Some(first), next),
            candidate(2, None, next),
            headers,
        ] {
            assert_eq!(
                ChannelStore::save(&store, rejected).await,
                Err(ChannelStoreError::InvalidConfiguration)
            );
            assert_eq!(ChannelStore::load(&store).await.unwrap(), published);
        }
        assert_eq!(
            &*vault.resolve(replacement.clone()).await.unwrap().0,
            b"rotated"
        );
        let fresh = vault
            .stage(SecretPurpose::Provider(id), submitted("replacement"))
            .await
            .unwrap();
        let mut changed = ChannelStore::save(&store, candidate(2, Some(fresh.clone()), next))
            .await
            .unwrap();
        changed.channels.clear();
        ChannelStore::save(&store, changed).await.unwrap();
        drop(store);
        let (store, _) = isolated_profile(&dir, items);
        store.migrate().await.unwrap();
        assert_eq!(
            ChannelStore::save(&store, candidate(4, Some(fresh), old)).await,
            Err(ChannelStoreError::InvalidConfiguration)
        );
        let mut optional = candidate(4, None, old);
        if let ChannelTarget::Cloud(target) = &mut optional.channels[0].target {
            target.service = ServiceId("custom".into())
        }
        ChannelStore::save(&store, optional).await.unwrap();
    })
}

#[test]
fn upgrade_normalizes_native_language_names_and_preserves_unknown_values_across_edits() {
    block_on(async {
        let dir = tempfile::tempdir().unwrap();
        let items = Arc::new(Items::default());
        let source = json!({
            "workingLanguages":["English","日本語","简体中文","Esperanto-zz"],
            "translationTargetLanguage":"日本語","translationShiftTapCount":2,
            "voiceActivationHotkeyLinked":true,"stableTranscriptionEnabled":true,
            "lowLatencyDictationEnabled":true,"historyMaxEntries":0,"audioRecordingMaxEntries":0,
            "autoEnterAfterInsert":true,"autoEnterAfterInsertDelayMs":60000,"audioDsp":{"gainDb":99}
        });
        fs::write(dir.path().join("preferences.json"), source.to_string()).unwrap();
        let (store, _) = isolated_profile(&dir, items.clone());
        store.migrate().await.unwrap();
        let mut p = PreferenceStore::load(&store).await.unwrap().unwrap();
        assert_eq!(
            p.settings.translation_language,
            Some(LanguageTag("ja".into()))
        );
        let c = &p.settings.capture;
        assert_eq!(
            c.working_languages
                .iter()
                .map(|tag| tag.0.as_str())
                .collect::<Vec<_>>(),
            ["en", "ja", "zh-Hans", "Esperanto-zz"]
        );
        assert_eq!(c.quick_translate_taps, Some(2));
        assert!(c.stable_transcription && c.link_shortcut && c.low_latency);
        // Invalid counts must remain distinguishable from the destructive
        // implicit 200-entry default until the policy is explicitly corrected.
        assert_eq!(p.settings.desktop.history_limit, Some(0));
        assert_eq!(p.settings.desktop.audio_limit, Some(0));
        assert!(!c.insertion.auto_enter);
        assert!(c.insertion.auto_enter_delay_ms <= 1000);
        assert_eq!(c.dsp.gain_db, 0);
        p.settings.launch_at_login = !p.settings.launch_at_login;
        PreferenceStore::save(&store, Some(p.revision), p.settings.clone())
            .await
            .unwrap();
        drop(store);
        let (store, _) = isolated_profile(&dir, items);
        store.migrate().await.unwrap();
        assert_eq!(
            PreferenceStore::load(&store)
                .await
                .unwrap()
                .unwrap()
                .settings,
            p.settings
        );
        let preserved: serde_json::Value =
            serde_json::from_slice(&fs::read(dir.path().join("preferences.json")).unwrap())
                .unwrap();
        assert_eq!(preserved, source);
    })
}
#[test]
fn dual_auth_import_uses_the_selected_credential_and_keeps_its_mode_on_restart() {
    block_on(async {
        let root = tempfile::tempdir().unwrap();
        let items = Arc::new(Items::default());
        let official = json!({"version":2,"providers":{"asr":{"voice":{"providerType":"volcengine","authMode":"app_id_token",
            "appKey":"synthetic_app","accessKey":"synthetic_access","resourceId":"synthetic_resource","volcengineApiKey":"inactive"}}}});
        items.0.lock().unwrap().insert(
            "synthetic/credentials.v2".into(),
            official.to_string().into_bytes().into(),
        );
        let (store, _) = isolated_profile(&root, items.clone());
        store.migrate().await.unwrap();
        let settings = ChannelStore::load(&store).await.unwrap();
        let saved = ChannelStore::save(&store, settings).await.unwrap();
        drop(store);
        let (store, vault) = isolated_profile(&root, items);
        store.migrate().await.unwrap();
        let loaded = ChannelStore::load(&store).await.unwrap();
        assert_eq!(loaded, saved);
        let ChannelTarget::Cloud(c) = &loaded.channels[0].target else {
            panic!()
        };
        assert!(c.advanced.volc_dual_auth);
        let pair = vault
            .read_provider(loaded.channels[0].id, c.credential.clone().unwrap())
            .await
            .unwrap();
        let pair: serde_json::Value = serde_json::from_slice(&pair.0).unwrap();
        assert!(pair["appKey"] == "synthetic_app" && pair["accessKey"] == "synthetic_access");
        assert!(!format!("{loaded:?}").contains("synthetic_access"));
    })
}

#[test]
fn invalid_live_recording_fails_before_awaiting_more_audio_and_pending_writes_are_isolated() {
    struct Partial(Option<AudioFrame>);
    impl Stream for Partial {
        type Item = Result<AudioFrame, RecordingError>;
        fn poll_next(
            mut self: std::pin::Pin<&mut Self>,
            _: &mut std::task::Context<'_>,
        ) -> std::task::Poll<Option<Self::Item>> {
            match self.0.take() {
                Some(value) => std::task::Poll::Ready(Some(Ok(value))),
                None => std::task::Poll::Pending,
            }
        }
    }
    block_on(async {
        let root = tempfile::tempdir().unwrap();
        let store = Vault::default().open(&root);
        store.migrate().await.unwrap();
        let id = RecordingId(77);
        let frame = AudioFrame {
            sequence: SequenceNo(4),
            timestamp: MonotonicTick(1234),
            sample_rate: 16_000.try_into().unwrap(),
            channels: std::num::NonZeroU16::MIN,
            samples: vec![0.125; 1600],
            discontinuity: false,
        };
        let open = |data| RecordingWrite {
            id,
            audio: Box::pin(Partial(Some(data))),
        };
        let mut bad = frame.clone();
        bad.samples[0] = f32::NAN;
        let mut failed = store.write(open(bad));
        assert_eq!(
            futures::poll!(&mut failed),
            std::task::Poll::Ready(Err(RecordingError::UnsupportedFormat))
        );
        let mut partial = store.write(open(frame.clone()));
        assert!(futures::poll!(&mut partial).is_pending());
        assert!(matches!(
            RecordingStore::read(&store, id).await,
            Err(RecordingError::NotFound)
        ));
        let mut winner = frame.clone();
        winner.samples.fill(0.5);
        store
            .write(RecordingWrite {
                id,
                audio: Box::pin(Frames([Ok(winner.clone())].into())),
            })
            .await
            .unwrap();
        drop(partial);
        let mut audio = RecordingStore::read(&store, id).await.unwrap();
        assert_eq!(next(&mut audio).await, Some(Ok(winner)));
        assert!(next(&mut audio).await.is_none());
    })
}

#[test]
fn visual_metadata_survives_official_upgrade_edits_and_reopen() {
    block_on(async {
        let root = tempfile::tempdir().unwrap();
        let vault = Vault::default();
        let source = rusqlite::Connection::open(root.path().join("openless.sqlite3")).unwrap();
        source.execute_batch("PRAGMA user_version=3;
            CREATE TABLE activity_app_count(apps_file TEXT,date TEXT,app TEXT,count INTEGER);
            INSERT INTO activity_app_count VALUES ('activity-apps.json','2023-01-01','Writer',4),('activity-apps.json','2023-01-01','Mail',2),('activity-apps.json','2022-12-31','Other',90);
            CREATE TABLE activity_day(date TEXT,count INTEGER,chars INTEGER,duration_ms INTEGER);
            INSERT INTO activity_day VALUES ('2023-01-01',6,23,9000);").unwrap();
        drop(source);
        let write = |name: &str, v: serde_json::Value| {
            fs::write(root.path().join(name), v.to_string()).unwrap()
        };
        let assets = root.path().join("style-pack-assets/brief");
        fs::create_dir_all(&assets).unwrap();
        let mut icon = std::io::Cursor::new(Vec::new());
        image::DynamicImage::new_rgb8(10, 10)
            .write_to(&mut icon, image::ImageFormat::Png)
            .unwrap();
        let png = icon.into_inner();
        fs::write(assets.join("icon-a5a.png"), &png).unwrap();
        write(
            "style-packs.json",
            json!([{
                "id":"brief","iconPath":"/moved/style-pack-assets/brief/icon-a5a.png","name":"Brief","description":"Short notes","prompt":"Shorten","baseMode":"formal","author":"Ada","version":"2.2","tags":["work","meetings"],
                "recommendedModel":"a","compatibleAppVersion":"1.0","originAuthorLogin":"alice","originPackId":"public-2",
                "examples":[{"title":"Open","input":"hello","output":"Hello!"}],"selectionPrompt":"Select","voiceEditPrompt":"Voice","updatedAt":"2023-01-01T00:00:00Z"
            }]),
        );
        write(
            "history.json",
            json!([
               {"id":"a","createdAt":"2023-01-01T09:00:00Z","appName":"Writer","appBundleId":"org.writer","rawTranscript":"draft","asrTranscript":"uncorrected",
                "finalText":"final","stylePackId":"brief","mode":"formal","asrProvider":"Primary","asrModel":"m1","asrMs":200,"llmProvider":"Backup","llmModel":"m2","polishMs":321,
                "errorCode":"polishFailed","pipelineMode":"multimodal","translationActive":true,"polishSource":"cloud"},
               {"id":"b","createdAt":"2023-01-02T09:00:00Z","appName":"Writer","rawTranscript":"a","finalText":"b"}
            ]),
        );
        write(
            "service-usage.json",
            json!([
              {"id":"u","kind":"tts","purpose":"question","service":"T","occurredAtMs":1672531200000_i64,"synthesizedCharacters":55},
              {"id":"s","kind":"multimodal","purpose":"quickNote","service":"O","occurredAtMs":1672531200000_i64,"inputTokens":11}
            ]),
        );
        let db = vault.open(&root);
        db.migrate().await.unwrap();
        let state = KnowledgeStore::load(&db).await.unwrap();
        let mut pack = state.styles[0].clone();
        assert_eq!(pack.metadata.author.as_deref(), Some("Ada"));
        assert_eq!(pack.metadata.icon_png.as_ref(), Some(&png));
        fs::remove_file(assets.join("icon-a5a.png")).unwrap();
        assert_eq!(pack.metadata.base_mode, Some(StyleMode::Formal));
        assert_eq!(pack.metadata.updated_at, Some(WallTimestamp(1672531200000)));
        assert_eq!(pack.metadata.example_titles, vec![Some("Open".into())]);
        assert_eq!(pack.metadata.origin_author_login.as_deref(), Some("alice"));
        assert_eq!(pack.metadata.tags, ["work", "meetings"]);
        assert_eq!(pack.metadata.voice_edit_prompt.as_deref(), Some("Voice"));
        pack.document.name = "Edited".into();
        KnowledgeStore::commit(
            &db,
            KnowledgeCommit {
                expected_revision: state.revision,
                changes: vec![KnowledgeChange::SaveStyle(pack.clone())],
            },
        )
        .await
        .unwrap();
        drop(db);
        let db = vault.open(&root);
        db.migrate().await.unwrap();
        assert_eq!(KnowledgeStore::load(&db).await.unwrap().styles[0], pack);
        let rows = db.search(history()).await.unwrap().items;
        assert_eq!(rows[0].pipeline.recognition, PipelineStage::default());
        let facts = &rows[1].pipeline;
        assert_eq!(facts.recognition.provider.as_deref(), Some("Primary"));
        assert_eq!(facts.recognition.model.as_deref(), Some("m1"));
        assert_eq!(facts.recognition.latency_ms, Some(200));
        assert_eq!(facts.polish.latency_ms, Some(321));
        assert_eq!(facts.mode.as_deref(), Some("multimodal"));
        assert_eq!(facts.app_bundle_id.as_deref(), Some("org.writer"));
        assert_eq!(facts.asr_transcript.as_deref(), Some("uncorrected"));
        assert_eq!(facts.error_code.as_deref(), Some("polishFailed"));
        let range = TimeRange {
            start_inclusive: WallTimestamp(1672531200000),
            end_exclusive: WallTimestamp(1704067200000),
        };
        let activity = db
            .application_activity(range.clone())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(activity.len(), 2);
        assert_eq!(activity["Writer"].dictation_count, 5);
        assert_eq!(activity["Mail"].dictation_count, 2);
        assert_eq!(
            db.activity(vec![range]).await.unwrap()[0].dictation_count,
            7
        );
        let usage = db
            .usage(UsageQuery {
                time: None,
                channel: None,
                page: page(),
            })
            .await
            .unwrap()
            .items;
        assert!(
            usage
                .iter()
                .any(|e| e.role == Some(UsageRole::Tts) && e.speech_chars == Some(55))
        );
        assert!(
            usage
                .iter()
                .any(|e| e.role == Some(UsageRole::Omni) && e.purpose == UsagePurpose::QuickNote)
        );
    })
}

#[test]
fn dictation_disclosure_and_explicit_update_channel_survive_a_restart() {
    block_on(async {
        for (settings, expected, refs) in [
            (json!({"updateChannel":"stable"}), None, true),
            (
                json!({"updateChannel":"beta","dictationReferencesEnabled":false}),
                Some(UpdateChannel::Beta),
                false,
            ),
            (
                json!({"updateChannel":"stable","updateChannelExplicit":true,"dictationReferencesEnabled":true}),
                Some(UpdateChannel::Stable),
                true,
            ),
            (
                json!({"updateChannel":"unknown","updateChannelExplicit":true}),
                None,
                true,
            ),
        ] {
            let root = tempfile::tempdir().unwrap();
            let vault = Vault::default();
            fs::write(root.path().join("preferences.json"), settings.to_string()).unwrap();
            for _ in 0..2 {
                let store = vault.open(&root);
                store.migrate().await.unwrap();
                let current = PreferenceStore::load(&store)
                    .await
                    .unwrap()
                    .unwrap()
                    .settings;
                assert_eq!(current.desktop.update_channel, expected);
                assert_eq!(current.capture.dictation_references_enabled, refs);
            }
        }
    })
}

#[test]
fn archived_materials_require_a_safe_session_image_and_follow_history_without_audio() {
    block_on(async {
        use openless_dictation_contract::MaterialKind;
        let root = tempfile::tempdir().unwrap();
        let vault = Vault::default();
        let images = root.path().join("history-materials/own-session");
        fs::create_dir_all(&images).unwrap();
        let mut raster = std::io::Cursor::new(Vec::new());
        image::DynamicImage::new_rgb8(7, 4)
            .write_to(&mut raster, image::ImageFormat::Png)
            .unwrap();
        let original = raster.into_inner();
        fs::write(images.join("image-1.png"), &original).unwrap();
        fs::write(images.join("image-3.png"), b"not a raster").unwrap();
        let linked = root.path().join("fixture");
        fs::write(&linked, &original).unwrap();
        fs::hard_link(linked, images.join("image-8.png")).unwrap();
        fs::write(images.join("image-9.jpg"), &original).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(images.join("image-1.png"), images.join("image-4.png")).unwrap();
        fs::write(root.path().join("history.json"),json!([{
        "id":"own-session","createdAt":"2026-01-01T01:00:00Z","rawTranscript":"spoken","finalText":"document",
        "references":[
          {"sequence":1,"kind":"image","imageIndex":1,"storedFile":"image-1.png"},
          {"sequence":2,"kind":"image","imageIndex":2,"storedFile":"../own-session/image-1.png"},
          {"sequence":3,"kind":"image","imageIndex":3,"storedFile":"image-3.png"},
          {"sequence":4,"kind":"image","imageIndex":4,"storedFile":"image-4.png"},
          {"sequence":5,"kind":"file","name":"private document","storedFile":"image-1.png"},
          {"sequence":6,"kind":"text","text":"never public"},
          {"sequence":7,"kind":"directory","name":"private/path"},
          {"sequence":8,"kind":"image","imageIndex":8,"storedFile":"image-8.png"},
          {"sequence":9,"kind":"image","imageIndex":9,"storedFile":"image-9.jpg"}
        ]
    }]).to_string()).unwrap();
        let db = vault.open(&root);
        db.migrate().await.unwrap();
        assert_eq!(
            db.state().await.unwrap().retention,
            RecordingRetention::Disabled
        );
        let r = db.search(history()).await.unwrap().items.remove(0);
        let items = db.materials(r.id, r.revision).await.unwrap();
        assert_eq!(items.len(), 9);
        assert_eq!(
            items[0],
            HistoryMaterial {
                sequence: 1,
                kind: MaterialKind::Image,
                available: true
            }
        );
        assert!(items[1..].iter().all(|m| !m.available));
        assert!(matches!(
            db.preview_material(r.id, Revision(0), 1).await,
            Err(HistoryError::Conflict { .. })
        ));
        assert!(db.preview_material(r.id, r.revision, 4).await.is_err());
        let bytes = db.preview_material(r.id, r.revision, 1).await.unwrap();
        let clean = image::load_from_memory_with_format(&bytes, image::ImageFormat::Png).unwrap();
        assert_eq!((clean.width(), clean.height()), (7, 4));
        drop(db);
        let db = vault.open(&root);
        db.migrate().await.unwrap();
        assert_eq!(
            db.preview_material(r.id, r.revision, 1).await.unwrap(),
            bytes
        );
        db.remove_material(r.id, r.revision, 1).await.unwrap();
        assert!(db.preview_material(r.id, r.revision, 1).await.is_err());
        assert!(!db.materials(r.id, r.revision).await.unwrap()[0].available);
        assert_eq!(fs::read(images.join("image-1.png")).unwrap(), original);
        HistoryStore::commit(
            &db,
            HistoryCommit {
                operation: OperationId(450),
                change: HistoryChange::Delete {
                    record: r.id,
                    expected_revision: r.revision,
                },
            },
        )
        .await
        .unwrap();
        assert!(db.materials(r.id, r.revision).await.is_err());

        // New deliveries use the same local projection. An old successful capture
        // cannot put an explicitly removed preview back on replay.
        let capture = HistoryCommit {
            operation: OperationId(451),
            change: HistoryChange::Capture {
                record: r.clone(),
                usage: vec![],
            },
        };
        let item = |bytes: Vec<u8>| {
            vec![RetainedMaterial {
                sequence: 1,
                kind: MaterialKind::Image,
                image: Some(bytes),
            }]
        };
        let mut private = original.clone();
        private.extend_from_slice(b"private trailing metadata");
        db.capture_with_materials(capture.clone(), item(private.clone()))
            .await
            .unwrap();
        assert_eq!(
            db.preview_material(r.id, r.revision, 1).await.unwrap(),
            bytes
        );
        db.remove_material(r.id, r.revision, 1).await.unwrap();
        db.capture_with_materials(capture.clone(), item(private))
            .await
            .unwrap();
        assert!(matches!(
            db.preview_material(r.id, r.revision, 1).await,
            Err(HistoryError::NotFound)
        ));
        assert!(matches!(
            db.capture_with_materials(capture, item(original)).await,
            Err(HistoryError::InvalidChange)
        ));
        let mut changed = r.clone();
        changed.id = RecordId(110);
        db.capture_with_materials(
            HistoryCommit {
                operation: OperationId(452),
                change: HistoryChange::Capture {
                    record: changed.clone(),
                    usage: vec![],
                },
            },
            item(b"invalid".to_vec()),
        )
        .await
        .unwrap();
        assert!(!db.materials(changed.id, changed.revision).await.unwrap()[0].available);
        assert_eq!(
            HistoryStore::read(&db, changed.id).await.unwrap(),
            Some(changed)
        );
    })
}

#[test]
fn legacy_image_codecs_deliver_stripped_png_and_reject_invalid_dimensions() {
    block_on(async {
        use image::ImageFormat::*;
        let root = tempfile::tempdir().unwrap();
        let vault = Vault::default();
        let images = root.path().join("history-materials/codec-session");
        fs::create_dir_all(&images).unwrap();
        let mut references = vec![];
        for (index, (format, extension)) in [
            (Gif, "gif"),
            (Jpeg, "jpg"),
            (WebP, "webp"),
            (Bmp, "bmp"),
            (Tiff, "tiff"),
            (Png, "png"),
        ]
        .iter()
        .enumerate()
        {
            let mut data = std::io::Cursor::new(Vec::new());
            image::DynamicImage::new_rgb8(20, 10)
                .write_to(&mut data, *format)
                .unwrap();
            let number = index + 1;
            let name = format!("image-{number}.{extension}");
            fs::write(images.join(&name), data.into_inner()).unwrap();
            references.push(
                json!({"sequence":number,"kind":"image","imageIndex":number,"storedFile":name}),
            );
        }
        for (number, bytes) in [
            (7, b"GIF89a\xff\xff\xff\xff".as_slice()),
            (8, b"\x00\x00\x00\x14ftypheic\x00\x00\x00\x00heic"),
            (9, b"unknown"),
        ] {
            let ext = if number == 7 { "gif" } else { "heic" };
            let name = format!("image-{number}.{ext}");
            fs::write(images.join(&name), bytes).unwrap();
            references.push(
                json!({"sequence":number,"kind":"image","imageIndex":number,"storedFile":name}),
            );
        }
        fs::write(root.path().join("history.json"),json!([{
        "id":"codec-session","createdAt":"2026-01-01T01:00:00Z","rawTranscript":"words","finalText":"speech","references":references
    }]).to_string()).unwrap();
        let db = vault.open(&root).with_heic_decoder(Arc::new(|bytes| {
            assert_eq!(bytes.len(), 20);
            let mut data = std::io::Cursor::new(Vec::new());
            image::DynamicImage::new_rgb8(20, 10)
                .write_to(&mut data, Png)
                .unwrap();
            Some(data.into_inner())
        }));
        db.migrate().await.unwrap();
        let record = db.search(history()).await.unwrap().items.remove(0);
        for sequence in [1, 2, 3, 4, 5, 6, 8] {
            let bytes = db
                .preview_material(record.id, record.revision, sequence)
                .await
                .unwrap();
            let decoded = image::load_from_memory_with_format(&bytes, Png).unwrap();
            assert_eq!((decoded.width(), decoded.height()), (20, 10));
        }
        for seq in [7, 9] {
            assert!(
                db.preview_material(record.id, record.revision, seq)
                    .await
                    .is_err()
            )
        }
    })
}

#[test]
fn only_local_archive_tokens_are_hidden_on_sync_and_reprocessing() {
    block_on(async {
        let root = tempfile::tempdir().unwrap();
        let vault = Vault::default();
        let marker = "file:///private/demo%20文件.png";
        let path = "/fixture/截图 一.png";
        let text = format!(
            "I said /ordinary/path and https://public.invalid/private/guide {marker} then {path}."
        );
        let exported = "I said /ordinary/path and https://public.invalid/private/guide 📎 then 📎.";
        fs::write(
            root.path().join("history.json"),
            json!([{
                "id":"private-markers","createdAt":"2026-01-01T01:00:00Z",
                "rawTranscript":text,"finalText":text,"asrTranscript":text,"polishSource":text,
                "references":[
                  {"sequence":1,"kind":"file","renderedToken":marker,"name":"private fixture"},
                  {"sequence":2,"kind":"image","renderedToken":path},
                  {"sequence":3,"kind":"link","renderedToken":"https://public.invalid"},
                  {"sequence":4,"kind":"text","text":"/ordinary/path"},
                  {"sequence":5,"kind":"file","renderedToken":"/private/guide"}
                ]
            }])
            .to_string(),
        )
        .unwrap();
        let db = vault.open(&root);
        db.migrate().await.unwrap();
        let row = db.search(history()).await.unwrap().items.remove(0);
        assert_eq!(row.original_text, text);
        assert_eq!(row.final_text, text);
        let public = db.for_inference(row.clone()).await.unwrap();
        assert_eq!(public.original_text, exported);
        assert_eq!(public.final_text, exported);
        assert_eq!(public.pipeline.polish_source.as_deref(), Some(exported));
        let remote = tempfile::tempdir().unwrap();
        let target = Vault::default().open(&remote);
        target.migrate().await.unwrap();
        receive(&target, Scope::History, checkpoint(&db, Scope::History));
        let received = HistoryStore::read(&target, row.id).await.unwrap().unwrap();
        assert_eq!(received.original_text, exported);
        assert_eq!(received.final_text, exported);
        assert!(
            target
                .materials(received.id, received.revision)
                .await
                .unwrap()
                .is_empty()
        );
        receive(&db, Scope::History, checkpoint(&target, Scope::History));
        assert_eq!(HistoryStore::read(&db, row.id).await.unwrap().unwrap(), row);
        drop(db);
        let db = vault.open(&root);
        db.migrate().await.unwrap();
        let mut edited = row.clone();
        edited.revision = Revision(2);
        edited.final_text = "a revision".into();
        HistoryStore::commit(
            &db,
            HistoryCommit {
                operation: OperationId(811),
                change: HistoryChange::Reprocess {
                    expected_revision: row.revision,
                    record: edited.clone(),
                    usage: vec![],
                },
            },
        )
        .await
        .unwrap();
        receive(&target, Scope::History, checkpoint(&db, Scope::History));
        let revised = HistoryStore::read(&target, row.id).await.unwrap().unwrap();
        assert_eq!(revised.original_text, exported);
        assert_eq!(revised.final_text, "a revision");
        assert_eq!(
            HistoryStore::read(&db, row.id).await.unwrap().unwrap(),
            edited
        );
    })
}

#[test]
fn upgraded_quick_notes_and_pending_work_survive_normal_cleanup_and_restart() {
    block_on(async {
        use openless_domain_history::History;
        let root = tempfile::tempdir().unwrap();
        let vault = Vault::default();
        fs::create_dir(root.path().join("recordings")).unwrap();
        fs::create_dir_all(root.path().join("quick-notes/recordings")).unwrap();
        let mut rows = vec![];
        let mut legacy_audio = vec![];
        for (key, source, error) in [
            ("note", "quick_note", None),
            ("speech", "voice", None),
            ("future", "future_source", None),
            ("active", "voice", Some("recording")),
            ("draft", "voice", Some("selectionProcessing")),
        ] {
            let directory = if key == "note" {
                "quick-notes/recordings"
            } else {
                "recordings"
            };
            let path = root.path().join(directory).join(format!("{key}.wav"));
            let mut wav = hound::WavWriter::create(
                &path,
                hound::WavSpec {
                    channels: 1,
                    sample_rate: 16000,
                    bits_per_sample: 16,
                    sample_format: hound::SampleFormat::Int,
                },
            )
            .unwrap();
            wav.write_sample(if key == "note" { 8192_i16 } else { 16384_i16 })
                .unwrap();
            wav.finalize().unwrap();
            legacy_audio.push((path.clone(), fs::read(path).unwrap()));
            rows.push(json!({"id":key,"source":source,"createdAt":"2020-01-01T00:00:00Z","rawTranscript":key,"finalText":key,"hasAudioRecording":true,"errorCode":error}));
        }
        fs::write(
            root.path().join("preferences.json"),
            json!({"recordAudioForDebug":false}).to_string(),
        )
        .unwrap();
        fs::write(
            root.path().join("history.json"),
            serde_json::to_vec(&rows).unwrap(),
        )
        .unwrap();
        #[cfg(unix)]
        let linked_recording = {
            let link = root.path().join("recordings/note.wav");
            let target = root.path().join("recordings/speech.wav");
            std::os::unix::fs::symlink(&target, &link).unwrap();
            (link, target)
        };
        let store = vault.open(&root);
        store.migrate().await.unwrap();
        let loaded = store.search(history()).await.unwrap().items;
        let note = loaded
            .iter()
            .find(|r| r.source == RecordSource::QuickNote)
            .unwrap();
        let audio = note.recording.unwrap();
        let ordinary = loaded
            .iter()
            .find(|r| r.final_text == "speech")
            .unwrap()
            .recording
            .unwrap();
        let mut speech = RecordingStore::read(&store, ordinary).await.unwrap();
        assert_eq!(next(&mut speech).await.unwrap().unwrap().samples, [0.5]);
        drop(speech);
        let mut n = 1;
        let mut id = || {
            n += 1;
            OperationId(n)
        };
        let now = WallTimestamp(1800000000000);
        let service = History::new(&store, &store);
        service.cleanup(now, &mut id).await.unwrap();
        assert!(matches!(
            RecordingStore::read(&store, ordinary).await,
            Err(RecordingError::NotFound)
        ));
        let mut stream = RecordingStore::read(&store, audio).await.unwrap();
        assert_eq!(next(&mut stream).await.unwrap().unwrap().samples, [0.25]);
        drop(stream);
        service
            .prune(now, 1, Some(5), Some(1), &mut id)
            .await
            .unwrap();
        drop(store);
        let store = vault.open(&root);
        store.migrate().await.unwrap();
        let kept = store.search(history()).await.unwrap().items;
        assert_eq!(kept.len(), 4);
        for row in kept {
            let mut audio = RecordingStore::read(&store, row.recording.unwrap())
                .await
                .unwrap();
            let expected = if row.source == RecordSource::QuickNote {
                0.25
            } else {
                0.5
            };
            assert_eq!(next(&mut audio).await.unwrap().unwrap().samples, [expected]);
        }
        History::new(&store, &store)
            .delete(&[(note.id, note.revision)], &mut id)
            .await
            .unwrap();
        assert!(matches!(
            RecordingStore::read(&store, audio).await,
            Err(RecordingError::NotFound)
        ));
        assert!(HistoryStore::read(&store, note.id).await.unwrap().is_none());
        #[cfg(unix)]
        assert_eq!(
            fs::read_link(linked_recording.0).unwrap(),
            linked_recording.1
        );
        for (path, bytes) in legacy_audio {
            assert_eq!(fs::read(path).unwrap(), bytes);
        }
    })
}

#[test]
fn recorded_usage_keeps_private_safe_identity_and_actual_input_accounting_after_restart() {
    block_on(async {
        let root = tempfile::tempdir().unwrap();
        let vault = Vault::default();
        let mut rows = vec![];
        for (index, accounting, channel, protocol) in [
            (1, Some("inclusive"), "alpha", "responses"),
            (2, Some("excludesCache"), "alpha", "messages"),
            (3, None, "beta", "responses"),
            (
                4,
                Some("unknown"),
                "sk-secret",
                "https://user:pass@private.invalid",
            ),
        ] {
            rows.push(json!({"id":format!("test-{index}"),"occurredAtMs":index,"service":"service","model":"same","kind":"llm","channel":channel,"protocol":protocol,"inputAccounting":accounting,"inputTokens":10,"cachedInputTokens":4,"cacheWriteInputTokens":1}));
        }
        fs::write(
            root.path().join("service-usage.json"),
            serde_json::to_vec(&rows).unwrap(),
        )
        .unwrap();
        for _ in 0..2 {
            let db = vault.open(&root);
            db.migrate().await.unwrap();
            let report = openless_domain_history::History::new(&db, &db)
                .report(
                    TimeRange {
                        start_inclusive: WallTimestamp(0),
                        end_exclusive: WallTimestamp(9),
                    },
                    |_| None,
                )
                .await
                .unwrap();
            let metrics = report.cache_total();
            assert_eq!(metrics.cache_eligible_calls, 4);
            assert_eq!(metrics.input_tokens, 45);
            assert_eq!(metrics.cache_sample_calls, 2);
            assert_eq!(metrics.cache_hit_percent(), Some(32.0));
            assert_eq!(
                report.by_model["service · alpha · same · messages"].input_tokens,
                15
            );
            assert_eq!(
                report.by_model["service · alpha · same · responses"].input_tokens,
                10
            );
            assert_eq!(
                report.by_model["service · beta · same · responses"].cache_status(),
                [CacheStatus::Uncomparable]
            );
            assert_eq!(report.by_model["service · same"].cache_sample_calls, 0);
            let raw = db
                .usage(UsageQuery {
                    time: None,
                    channel: None,
                    page: page(),
                })
                .await
                .unwrap()
                .items;
            assert!(raw.iter().all(|u| u.input_tokens == Some(10)));
            let private = raw
                .iter()
                .find(|u| u.occurred_at == WallTimestamp(4))
                .unwrap();
            assert_eq!(private.provenance, UsageProvenance::default());
        }
    })
}

#[test]
fn cumulative_capture_activity_survives_clear_restart_and_retry() {
    block_on(async {
        let root = tempfile::tempdir().unwrap();
        let vault = Vault::default();
        fs::write(root.path().join("history.json"),json!([{"id":"old","createdAt":"2023-02-02T12:00:00Z","appName":"Mail","rawTranscript":"old","finalText":"old","durationMs":1000,"wordCount":1}]).to_string()).unwrap();
        let db = vault.open(&root);
        db.migrate().await.unwrap();
        let old = db.search(history()).await.unwrap().items.remove(0);
        let mut fresh = old.clone();
        fresh.id = RecordId(234);
        fresh.application = Some("Editor".into());
        fresh.word_count = 6;
        fresh.duration = Duration::from_secs(2);
        let commit = HistoryCommit {
            operation: OperationId(44),
            change: HistoryChange::Capture {
                record: fresh.clone(),
                usage: vec![],
            },
        };
        let time = TimeRange {
            start_inclusive: WallTimestamp(0),
            end_exclusive: WallTimestamp(2_000_000_000_000),
        };
        for _ in 0..2 {
            HistoryStore::commit(&db, commit.clone()).await.unwrap();
        }
        let expected = db.activity(vec![time.clone()]).await.unwrap();
        assert_eq!(
            (
                expected[0].dictation_count,
                expected[0].word_count,
                expected[0].duration
            ),
            (2, 7, Duration::from_secs(3))
        );
        for (n, r) in [(56, old), (57, fresh)] {
            HistoryStore::commit(
                &db,
                HistoryCommit {
                    operation: OperationId(n),
                    change: HistoryChange::Delete {
                        record: r.id,
                        expected_revision: r.revision,
                    },
                },
            )
            .await
            .unwrap();
        }
        drop(db);
        let db = vault.open(&root);
        db.migrate().await.unwrap();
        HistoryStore::commit(&db, commit).await.unwrap();
        assert!(db.search(history()).await.unwrap().items.is_empty());
        assert_eq!(db.activity(vec![time.clone()]).await.unwrap(), expected);
        let apps = db.application_activity(time).await.unwrap().unwrap();
        assert_eq!(apps["Mail"].word_count, 1);
        assert_eq!(apps["Editor"].duration, Duration::from_secs(2));
    })
}

#[test]
fn private_formatting_evidence_migrates_without_replaying_after_local_clear() {
    block_on(async {
        let root = tempfile::tempdir().unwrap();
        let vault = Vault::default();
        let evidence:Vec<_>=(1..=10).map(|i|json!({"sessionId":format!("3424da6c-0000-4587-abcd-{i:012}"),"day":700000+i,"signal":{"lineBreaks":1,"exclamations":-1,"terminalPunctuation":0}})).collect();
        fs::write(
            root.path().join("expression-profile.json"),
            json!({"version":1,"evidence":evidence}).to_string(),
        )
        .unwrap();
        let db = vault.open(&root);
        db.migrate().await.unwrap();
        let original = db.expression_profile().await.unwrap();
        assert_eq!(original.samples.len(), 10);
        assert!(
            original
                .samples
                .iter()
                .all(|s| s.signals == [1, -1, 0, 0, 0, 0])
        );
        db.save_expression(original.revision, vec![]).await.unwrap();
        assert!(matches!(
            db.save_expression(original.revision, original.samples)
                .await,
            Err(KnowledgeStoreError::Conflict { .. })
        ));
        drop(db);
        let db = vault.open(&root);
        db.migrate().await.unwrap();
        let cleared = db.expression_profile().await.unwrap();
        assert!(cleared.samples.is_empty());
        let sample = ExpressionSample {
            record: RecordId(4),
            day: 17,
            signals: [0, 0, 0, -1, 1, 1],
        };
        db.save_expression(cleared.revision, vec![sample.clone()])
            .await
            .unwrap();
        drop(db);
        let db = vault.open(&root);
        db.migrate().await.unwrap();
        assert_eq!(db.expression_profile().await.unwrap().samples, [sample]);
        let peer = tempfile::tempdir().unwrap();
        let replica = Vault::default().open(&peer);
        replica.migrate().await.unwrap();
        for scope in [Scope::Core, Scope::History] {
            let rows = checkpoint(&db, scope);
            if !rows.is_empty() {
                receive(&replica, scope, rows)
            }
        }
        assert!(
            replica
                .expression_profile()
                .await
                .unwrap()
                .samples
                .is_empty()
        );
    })
}

#[test]
fn learning_and_strategy_are_migrated_and_saved_locally_only() {
    block_on(async {
        let root = tempfile::tempdir().unwrap();
        let vault = Vault::default();
        let script = r#"fn strategy(input){ #{action:"skip"} }"#;
        fs::write(root.path().join("preferences.json"),json!({
    "polishStrategyEnabled":true,"polishStrategyScript":script,"expressionLearningEnabled":false,
    "vocabularyLearningSettings":{"observationSeconds":25,"suggestionSeconds":18,"maxPhraseChars":99,"suggestionPosition":"bottomRight"}
  }).to_string()).unwrap();
        let db = vault.open(&root);
        db.migrate().await.unwrap();
        let mut prefs = PreferenceStore::load(&db).await.unwrap().unwrap();
        let advanced = &mut prefs.settings.capture;
        assert!(advanced.polish_strategy_enabled);
        assert_eq!(advanced.polish_strategy_script, script);
        assert!(!advanced.expression_learning_enabled);
        assert_eq!(
            advanced.vocabulary_learning_settings,
            VocabularyLearningSettings {
                observation_seconds: 25,
                suggestion_seconds: 18,
                max_phrase_chars: 32,
                suggestion_position: SuggestionPosition::BottomRight
            }
        );
        advanced.vocabulary_learning_settings.max_phrase_chars = 3;
        PreferenceStore::save(&db, Some(prefs.revision), prefs.settings.clone())
            .await
            .unwrap();
        drop(db);
        let db = vault.open(&root);
        db.migrate().await.unwrap();
        assert_eq!(
            PreferenceStore::load(&db).await.unwrap().unwrap().settings,
            prefs.settings
        );
        let peer = tempfile::tempdir().unwrap();
        let replica = Vault::default().open(&peer);
        replica.migrate().await.unwrap();
        receive(&replica, Scope::Core, checkpoint(&db, Scope::Core));
        let remote = PreferenceStore::load(&replica)
            .await
            .unwrap()
            .unwrap()
            .settings
            .capture;
        assert!(!remote.polish_strategy_enabled);
        assert!(remote.polish_strategy_script.is_empty());
        let state = KnowledgeStore::load(&db).await.unwrap();
        let suggestion = |n, record| {
            KnowledgeChange::AddSuggestion(KnowledgeSuggestion {
                record,
                id: SuggestionId(n),
                change: SuggestedChange::Vocabulary {
                    term: format!("item{n}"),
                    language: None,
                },
            })
        };
        KnowledgeStore::commit(
            &db,
            KnowledgeCommit {
                expected_revision: state.revision,
                changes: vec![suggestion(1, None), suggestion(2, Some(RecordId(2)))],
            },
        )
        .await
        .unwrap();
        assert_eq!(
            KnowledgeStore::load(&db).await.unwrap().suggestions.len(),
            2
        );
        drop(db);
        let db = vault.open(&root);
        db.migrate().await.unwrap();
        let saved = KnowledgeStore::load(&db).await.unwrap().suggestions;
        assert_eq!(saved.len(), 1);
        assert_eq!(saved[0].record, Some(RecordId(2)));
    })
}

#[test]
fn approved_directories_are_local_and_native_settings_are_adopted_once() {
    let root = tempfile::tempdir().unwrap();
    let vault = Vault::default();
    let notes = root.path().join("Notes");
    std::fs::create_dir(&notes).unwrap();
    let model = root.path().join("Models");
    std::fs::create_dir(&model).unwrap();
    let native = |key: &str| {
        Ok(match key {
            "ApprovedLocations" => Some(serde_json::to_vec(&json!({"8":notes})).unwrap()),
            "NoteDirectory" => Some(8u64.to_le_bytes().to_vec()),
            _ => None,
        })
    };
    let open = || {
        vault
            .open(&root)
            .directories(root.path().join("default"), native)
            .unwrap()
    };
    let local = open();
    assert_eq!(local.note_directory(), Some(LocationId(8)));
    assert_eq!(local.location(LocationId(8)), Some(notes.clone()));
    assert!(local.set_note_directory(Some(LocationId(77))).is_err());
    let id = local.grant(model.clone()).unwrap();
    assert_ne!(id, LocationId(8));
    local.set_note_directory(Some(id)).unwrap();
    drop(local);
    let reopened = open();
    assert_eq!(reopened.grant(model).unwrap(), id);
    assert_eq!(reopened.note_directory(), Some(id));
    reopened.set_note_directory(None).unwrap();
    drop(reopened);
    assert_eq!(open().note_directory(), None);
}
