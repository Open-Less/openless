use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use futures_util::future::BoxFuture;
use openless_core::{
    BackendConfig, BackendDependencies, BackendError, BackendErrorCode, BackendEventKind,
    OpenLessBackend, RemoteAuthResult, RemoteFrameCodec, RemoteInputApi, RemoteInputConfig,
    RemoteInputRuntimeAdapter, RemoteInputServerBinding, RemoteInputServerConfig,
    RemoteInputService, SecretValue, SessionId, REMOTE_INPUT_MAX_PCM_FRAME_BYTES,
};

#[derive(Default)]
struct FixtureRemoteRuntime {
    persisted_pin: Mutex<Option<String>>,
    ca_fingerprint_sha256: Mutex<Option<String>>,
    persist_count: AtomicUsize,
    reject_persist: AtomicBool,
    start_count: AtomicUsize,
    stop_count: AtomicUsize,
    fail_start: AtomicBool,
    audio_start_count: AtomicUsize,
    audio_stop_count: AtomicUsize,
    audio_cancel_count: AtomicUsize,
    history_reads: AtomicUsize,
    history: Mutex<Vec<openless_core::DictationSession>>,
    frames: Mutex<Vec<(SessionId, Vec<u8>)>>,
    insert_preferences: Mutex<Vec<bool>>,
    stop_started: Option<Arc<tokio::sync::Notify>>,
    release_stop: Option<Arc<tokio::sync::Notify>>,
    persist_started: Option<Arc<tokio::sync::Notify>>,
    release_persist: Option<Arc<tokio::sync::Notify>>,
}

impl RemoteInputRuntimeAdapter for FixtureRemoteRuntime {
    fn load_pairing_pin(&self) -> BoxFuture<'static, Result<Option<SecretValue>, BackendError>> {
        let pin = self
            .persisted_pin
            .lock()
            .unwrap()
            .clone()
            .map(SecretValue::new);
        Box::pin(async move { Ok(pin) })
    }

    fn persist_pairing_pin(
        &self,
        pin: SecretValue,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        if self.reject_persist.load(Ordering::Acquire) {
            return Box::pin(async {
                Err(BackendError::new(
                    BackendErrorCode::Persistence,
                    "secret persistence details",
                ))
            });
        }
        self.persist_count.fetch_add(1, Ordering::AcqRel);
        *self.persisted_pin.lock().unwrap() = Some(pin.into_exposed());
        let started = self.persist_started.clone();
        let release = self.release_persist.clone();
        Box::pin(async move {
            if let Some(started) = started {
                started.notify_one();
            }
            if let Some(release) = release {
                release.notified().await;
            }
            Ok(())
        })
    }

    fn start_server(
        &self,
        config: RemoteInputServerConfig,
    ) -> BoxFuture<'static, Result<RemoteInputServerBinding, BackendError>> {
        self.start_count.fetch_add(1, Ordering::AcqRel);
        let fail = self.fail_start.load(Ordering::Acquire);
        let ca_fingerprint_sha256 = self.ca_fingerprint_sha256.lock().unwrap().clone();
        Box::pin(async move {
            if fail {
                return Err(BackendError::new(BackendErrorCode::Platform, "port-in-use"));
            }
            Ok(RemoteInputServerBinding {
                port: config.port,
                urls: vec![format!("https://192.168.1.2:{}", config.port)],
                urls_stale: false,
                ca_fingerprint_sha256,
            })
        })
    }

    fn stop_server(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        self.stop_count.fetch_add(1, Ordering::AcqRel);
        Box::pin(async { Ok(()) })
    }

    fn list_local_ips(&self) -> BoxFuture<'static, Result<Vec<String>, BackendError>> {
        Box::pin(async { Ok(vec!["192.168.1.2".to_string()]) })
    }

    fn start_audio_session(
        &self,
        insert_text: bool,
    ) -> BoxFuture<'static, Result<SessionId, BackendError>> {
        self.audio_start_count.fetch_add(1, Ordering::AcqRel);
        self.insert_preferences.lock().unwrap().push(insert_text);
        Box::pin(async { Ok(SessionId::new()) })
    }

    fn feed_audio(
        &self,
        session_id: SessionId,
        pcm_s16le: Vec<u8>,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        self.frames.lock().unwrap().push((session_id, pcm_s16le));
        Box::pin(async { Ok(()) })
    }

    fn stop_audio_session(
        &self,
        _session_id: SessionId,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        self.audio_stop_count.fetch_add(1, Ordering::AcqRel);
        let started = self.stop_started.clone();
        let release = self.release_stop.clone();
        Box::pin(async move {
            if let Some(started) = started {
                started.notify_one();
            }
            if let Some(release) = release {
                release.notified().await;
            }
            Ok(())
        })
    }

    fn cancel_audio_session(
        &self,
        _session_id: SessionId,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        self.audio_cancel_count.fetch_add(1, Ordering::AcqRel);
        Box::pin(async { Ok(()) })
    }

    fn read_audio_history(
        &self,
        session_id: SessionId,
    ) -> BoxFuture<'static, Result<Option<openless_core::DictationSession>, BackendError>> {
        self.history_reads.fetch_add(1, Ordering::AcqRel);
        let entry = self
            .history
            .lock()
            .unwrap()
            .iter()
            .find(|entry| entry.id == session_id.to_string())
            .cloned();
        Box::pin(async move { Ok(entry) })
    }
}

fn backend(runtime: Arc<FixtureRemoteRuntime>) -> (OpenLessBackend, std::path::PathBuf) {
    let data_dir = std::env::temp_dir().join(format!(
        "openless-remote-input-contract-{}",
        uuid::Uuid::new_v4().simple()
    ));
    let mut dependencies = BackendDependencies::unsupported();
    dependencies.services.remote_input =
        Arc::new(RemoteInputService::new(runtime, 8443, "zh-CN").expect("fixture config is valid"));
    let backend = OpenLessBackend::new(
        BackendConfig {
            data_dir: data_dir.clone(),
            ..BackendConfig::default()
        },
        dependencies,
    )
    .unwrap();
    (backend, data_dir)
}

async fn authenticate(remote: &dyn RemoteInputApi, connection_id: SessionId) {
    let pin = remote.read_pairing_pin().await.unwrap();
    assert_eq!(
        remote
            .authenticate(connection_id, "192.168.1.8".to_string(), pin)
            .await
            .unwrap(),
        RemoteAuthResult::Ok
    );
}

async fn pair_phone(remote: &dyn RemoteInputApi, connection: SessionId) -> String {
    let pin = remote.read_pairing_pin().await.unwrap();
    let hello = serde_json::json!({ "type": "hello", "pin": pin.expose_secret() });
    let reply = openless_core::authenticate_remote_input_hello(
        remote,
        connection,
        "192.168.1.8".into(),
        &hello.to_string(),
    )
    .await
    .unwrap();
    assert_eq!(reply["ok"], true);
    let token = reply["reconnectToken"].as_str().unwrap().to_string();
    assert_eq!(token.len(), 64);
    token
}

async fn reconnect_phone(
    remote: &dyn RemoteInputApi,
    connection: SessionId,
    token: &str,
) -> serde_json::Value {
    openless_core::authenticate_remote_input_hello(
        remote,
        connection,
        "192.168.1.8".into(),
        &serde_json::json!({"type": "hello", "reconnectToken": token}).to_string(),
    )
    .await
    .unwrap()
}

#[tokio::test(start_paused = true)]
async fn timed_rotation_preserves_connected_phones_audio_and_recovery_credentials() {
    let runtime = Arc::new(FixtureRemoteRuntime::default());
    let (backend, data_dir) = backend(Arc::clone(&runtime));
    let remote = &backend.services().remote_input;
    remote
        .configure(RemoteInputConfig {
            enabled: true,
            port: 8443,
        })
        .await
        .unwrap();
    let recording_phone = SessionId::new();
    let token = pair_phone(remote.as_ref(), recording_phone).await;
    let idle_phone = SessionId::new();
    pair_phone(remote.as_ref(), idle_phone).await;
    remote.set_insert(recording_phone, false).await.unwrap();
    let session = remote.start_stream(recording_phone).await.unwrap();
    let recovery_key = remote.recovery_key(recording_phone, session).unwrap();
    remote
        .feed_pcm(recording_phone, session, 0, vec![1, 0])
        .await
        .unwrap();
    let old_pin = remote.read_pairing_pin().await.unwrap();
    let before_rotation = backend.replay_events_after(0).latest_sequence;

    tokio::task::yield_now().await;
    tokio::time::advance(std::time::Duration::from_secs(601)).await;
    tokio::task::yield_now().await;
    assert!(
        backend
            .replay_events_after(before_rotation)
            .events
            .iter()
            .any(|event| { matches!(event.kind, BackendEventKind::RemoteInputStatusChanged(_)) }),
        "the timer must publish the refresh without a status/PIN query"
    );
    let status = remote.status().unwrap();
    assert!(status.running);
    assert_eq!(status.connection_count, 2);
    assert_eq!(status.active_session_id, Some(session));
    assert_ne!(
        remote.read_pairing_pin().await.unwrap().expose_secret(),
        old_pin.expose_secret()
    );
    assert_eq!(
        remote.recovery_key(recording_phone, session).unwrap(),
        recovery_key
    );
    assert_eq!(
        remote
            .authenticate(SessionId::new(), "192.168.1.9".into(), old_pin)
            .await
            .unwrap(),
        RemoteAuthResult::BadPin
    );
    remote
        .feed_pcm(recording_phone, session, 1, vec![2, 0])
        .await
        .unwrap();
    remote.stop_stream(recording_phone, session).await.unwrap();
    let next = remote.start_stream(recording_phone).await.unwrap();
    remote
        .feed_pcm(recording_phone, next, 0, vec![3, 0])
        .await
        .unwrap();
    assert_eq!(runtime.frames.lock().unwrap().len(), 3);
    assert_eq!(
        *runtime.insert_preferences.lock().unwrap(),
        vec![false, false]
    );
    assert_eq!(runtime.start_count.load(Ordering::Acquire), 1);
    assert_eq!(runtime.stop_count.load(Ordering::Acquire), 0);
    assert_eq!(runtime.audio_cancel_count.load(Ordering::Acquire), 0);
    assert_eq!(
        reconnect_phone(remote.as_ref(), SessionId::new(), &token).await["ok"],
        true
    );
    let public = serde_json::to_string(&backend.replay_events_after(0)).unwrap();
    assert!(!public.contains(&token));
    assert!(!public.contains(remote.read_pairing_pin().await.unwrap().expose_secret()));
    let _ = std::fs::remove_dir_all(data_dir);
}

#[tokio::test(start_paused = true)]
async fn delayed_timer_cannot_admit_an_expired_pin() {
    let runtime = Arc::new(FixtureRemoteRuntime::default());
    let (backend, data_dir) = backend(runtime);
    let remote = &backend.services().remote_input;
    // Suppress the background timer to model host scheduling delays/system sleep.
    struct NoTimer;
    impl openless_core::TaskSpawner for NoTimer {
        fn spawn(&self, _task: BoxFuture<'static, ()>) {}
    }
    remote.bind_task_spawner(Arc::new(NoTimer));
    remote
        .configure(RemoteInputConfig {
            enabled: true,
            port: 8443,
        })
        .await
        .unwrap();
    let pin = remote.read_pairing_pin().await.unwrap();
    tokio::time::advance(std::time::Duration::from_secs(600)).await;
    assert_eq!(
        remote
            .authenticate(SessionId::new(), "192.168.1.8".into(), pin)
            .await
            .unwrap(),
        RemoteAuthResult::BadPin
    );
    assert_eq!(remote.status().unwrap().connection_count, 0);
    let _ = std::fs::remove_dir_all(data_dir);
}

#[tokio::test]
async fn admission_rotation_during_finalization_keeps_the_result_and_connection() {
    let release = Arc::new(tokio::sync::Notify::new());
    let runtime = Arc::new(FixtureRemoteRuntime {
        release_stop: Some(Arc::clone(&release)),
        ..Default::default()
    });
    let (backend, data_dir) = backend(Arc::clone(&runtime));
    let remote = &backend.services().remote_input;
    remote
        .configure(RemoteInputConfig {
            enabled: true,
            port: 8443,
        })
        .await
        .unwrap();
    let phone = SessionId::new();
    pair_phone(remote.as_ref(), phone).await;
    let session = remote.start_stream(phone).await.unwrap();
    let mut finishing = remote.stop_stream(phone, session);
    assert!(futures_util::poll!(finishing.as_mut()).is_pending());
    remote.rotate_pairing_pin().await.unwrap();
    let other_phone = SessionId::new();
    pair_phone(remote.as_ref(), other_phone).await;
    assert_eq!(remote.status().unwrap().active_session_id, Some(session));
    assert_eq!(remote.status().unwrap().connection_count, 2);
    assert_eq!(runtime.audio_cancel_count.load(Ordering::Acquire), 0);
    release.notify_one();
    finishing.await.unwrap();
    assert_eq!(remote.status().unwrap().connection_count, 2);
    remote.start_stream(phone).await.unwrap();
    assert_eq!(runtime.start_count.load(Ordering::Acquire), 1);
    assert_eq!(runtime.stop_count.load(Ordering::Acquire), 0);
    let _ = std::fs::remove_dir_all(data_dir);
}

#[tokio::test(start_paused = true)]
async fn reconnect_credentials_survive_rotation_but_expire_and_are_revocable() {
    let runtime = Arc::new(FixtureRemoteRuntime::default());
    let (backend, data_dir) = backend(runtime);
    let remote = &backend.services().remote_input;
    remote
        .configure(RemoteInputConfig {
            enabled: true,
            port: 8443,
        })
        .await
        .unwrap();
    let phone = SessionId::new();
    let token = pair_phone(remote.as_ref(), phone).await;
    remote.disconnect(phone).await.unwrap();
    remote.rotate_pairing_pin().await.unwrap();
    let reconnected = SessionId::new();
    assert_eq!(
        reconnect_phone(remote.as_ref(), reconnected, &token).await["ok"],
        true
    );
    assert_eq!(
        reconnect_phone(remote.as_ref(), SessionId::new(), &"0".repeat(64)).await["reason"],
        "bad-token"
    );
    remote.regenerate_pairing_pin().await.unwrap();
    assert_eq!(remote.status().unwrap().connection_count, 0);
    assert_eq!(
        reconnect_phone(remote.as_ref(), SessionId::new(), &token).await["ok"],
        false
    );
    let phone = SessionId::new();
    let token = pair_phone(remote.as_ref(), phone).await;
    let session = remote.start_stream(phone).await.unwrap();
    tokio::time::advance(std::time::Duration::from_secs(24 * 60 * 60)).await;
    assert_eq!(
        reconnect_phone(remote.as_ref(), SessionId::new(), &token).await["ok"],
        false
    );
    // Credential expiration is an admission rule, not cancellation of an active recording.
    remote
        .feed_pcm(phone, session, 0, vec![1, 0])
        .await
        .unwrap();
    remote.stop_stream(phone, session).await.unwrap();
    assert_eq!(remote.status().unwrap().connection_count, 1);
    let _ = std::fs::remove_dir_all(data_dir);
}

#[tokio::test]
async fn handshake_requires_hello_and_never_falls_back_from_a_bad_token_to_a_pin() {
    let runtime = Arc::new(FixtureRemoteRuntime::default());
    let (backend, data_dir) = backend(runtime);
    let remote = &backend.services().remote_input;
    remote
        .configure(RemoteInputConfig {
            enabled: true,
            port: 8443,
        })
        .await
        .unwrap();
    let pin = remote.read_pairing_pin().await.unwrap();
    for hello in [
        serde_json::json!({"type": "other", "pin": pin.expose_secret()}),
        serde_json::json!({"type": "hello", "pin": pin.expose_secret(), "reconnectToken": "invalid"}),
        serde_json::json!({"type": "hello", "pin": pin.expose_secret(), "reconnectToken": null}),
        serde_json::json!({"type": "hello", "pin": pin.expose_secret(), "reconnectToken": 123}),
    ] {
        let reply = openless_core::authenticate_remote_input_hello(
            remote.as_ref(),
            SessionId::new(),
            "192.168.1.8".into(),
            &hello.to_string(),
        )
        .await
        .unwrap();
        assert_eq!(reply["ok"], false);
        assert!(reply.get("reconnectToken").is_none());
    }
    assert_eq!(remote.read_pairing_pin().await.unwrap(), pin);
    let _ = std::fs::remove_dir_all(data_dir);
}

#[tokio::test]
async fn a_pairing_pin_is_consumed_atomically_by_only_one_phone() {
    let runtime = Arc::new(FixtureRemoteRuntime::default());
    let (backend, data_dir) = backend(Arc::clone(&runtime));
    let remote = &backend.services().remote_input;
    remote
        .configure(RemoteInputConfig {
            enabled: true,
            port: 8443,
        })
        .await
        .unwrap();
    let pin = remote.read_pairing_pin().await.unwrap();
    let (first, second) = tokio::join!(
        remote.authenticate(SessionId::new(), "192.168.1.8".into(), pin.clone()),
        remote.authenticate(SessionId::new(), "192.168.1.9".into(), pin.clone()),
    );
    let results = [first.unwrap(), second.unwrap()];
    assert_eq!(
        results
            .iter()
            .filter(|result| **result == RemoteAuthResult::Ok)
            .count(),
        1
    );
    assert_eq!(
        results
            .iter()
            .filter(|result| **result == RemoteAuthResult::BadPin)
            .count(),
        1
    );
    assert_ne!(
        remote.read_pairing_pin().await.unwrap().expose_secret(),
        pin.expose_secret()
    );
    assert_eq!(remote.status().unwrap().connection_count, 1);
    assert_eq!(runtime.stop_count.load(Ordering::Acquire), 0);
    let _ = std::fs::remove_dir_all(data_dir);
}

#[tokio::test]
async fn reconnect_token_capacity_rejects_excess_pairings_without_evicting_existing_phones() {
    let runtime = Arc::new(FixtureRemoteRuntime::default());
    let (backend, data_dir) = backend(runtime);
    let remote = &backend.services().remote_input;
    remote
        .configure(RemoteInputConfig {
            enabled: true,
            port: 8443,
        })
        .await
        .unwrap();
    let mut tokens = Vec::new();
    for _ in 0..64 {
        tokens.push(pair_phone(remote.as_ref(), SessionId::new()).await);
    }
    let pin = remote.read_pairing_pin().await.unwrap();
    let err = remote
        .authenticate(SessionId::new(), "192.168.1.9".into(), pin.clone())
        .await
        .unwrap_err();
    assert_eq!(err.code, BackendErrorCode::Busy);
    let busy_reply = openless_core::authenticate_remote_input_hello(
        remote.as_ref(),
        SessionId::new(),
        "192.168.1.9".into(),
        &serde_json::json!({"type": "hello", "pin": pin.expose_secret()}).to_string(),
    )
    .await
    .unwrap();
    assert_eq!(busy_reply["type"], "auth");
    assert_eq!(busy_reply["ok"], false);
    assert_eq!(busy_reply["reason"], "busy");
    assert_eq!(
        reconnect_phone(remote.as_ref(), SessionId::new(), &tokens[0]).await["ok"],
        true
    );
    let _ = std::fs::remove_dir_all(data_dir);
}

#[test]
fn contract_2_audio_frames_use_ol20_uuid_big_endian_sequence_and_pcm() {
    let session_id = SessionId::from_uuid(
        uuid::Uuid::parse_str("00112233-4455-6677-8899-aabbccddeeff").unwrap(),
    );
    let expected = vec![
        0x4f, 0x4c, 0x32, 0x30, 0x00, 0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x99, 0xaa,
        0xbb, 0xcc, 0xdd, 0xee, 0xff, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x34, 0x12,
        0xcc, 0xff,
    ];

    assert_eq!(
        RemoteFrameCodec::encode(session_id, 0x0102_0304_0506_0708, &[0x34, 0x12, 0xcc, 0xff])
            .unwrap(),
        expected
    );
    assert_eq!(
        RemoteFrameCodec::decode(&expected).unwrap(),
        (
            session_id,
            0x0102_0304_0506_0708,
            vec![0x34, 0x12, 0xcc, 0xff]
        )
    );
}

#[test]
fn contract_2_audio_frames_reject_invalid_headers_and_pcm() {
    let session_id = SessionId::new();
    assert_eq!(
        RemoteFrameCodec::encode(session_id, 0, &[])
            .unwrap_err()
            .code,
        BackendErrorCode::InvalidArgument
    );
    assert_eq!(
        RemoteFrameCodec::encode(session_id, 0, &[0])
            .unwrap_err()
            .code,
        BackendErrorCode::InvalidArgument
    );
    assert_eq!(
        RemoteFrameCodec::encode(
            session_id,
            0,
            &vec![0; REMOTE_INPUT_MAX_PCM_FRAME_BYTES + 2]
        )
        .unwrap_err()
        .code,
        BackendErrorCode::InvalidArgument
    );

    let mut frame = RemoteFrameCodec::encode(session_id, 0, &[0, 0]).unwrap();
    frame[0] = b'X';
    assert_eq!(
        RemoteFrameCodec::decode(&frame).unwrap_err().code,
        BackendErrorCode::InvalidArgument
    );
    assert_eq!(
        RemoteFrameCodec::decode(b"OL20").unwrap_err().code,
        BackendErrorCode::InvalidArgument
    );
}

#[tokio::test]
async fn ca_fingerprint_tracks_the_running_listener_and_clears_on_stop_or_failure() {
    let runtime = Arc::new(FixtureRemoteRuntime::default());
    let first = "ab".repeat(32);
    let replacement = "cd".repeat(32);
    *runtime.ca_fingerprint_sha256.lock().unwrap() = Some(first.clone());
    let (backend, data_dir) = backend(Arc::clone(&runtime));
    let remote = &backend.services().remote_input;
    assert_eq!(remote.status().unwrap().ca_fingerprint_sha256, None);

    remote
        .configure(RemoteInputConfig {
            enabled: true,
            port: 8443,
        })
        .await
        .unwrap();
    assert_eq!(
        remote.status().unwrap().ca_fingerprint_sha256,
        Some(first.clone())
    );
    assert_eq!(
        serde_json::to_value(remote.status().unwrap()).unwrap()["caFingerprintSha256"],
        first
    );

    remote
        .configure(RemoteInputConfig {
            enabled: false,
            port: 8443,
        })
        .await
        .unwrap();
    assert_eq!(remote.status().unwrap().ca_fingerprint_sha256, None);
    assert!(serde_json::to_value(remote.status().unwrap())
        .unwrap()
        .get("caFingerprintSha256")
        .is_none());

    *runtime.ca_fingerprint_sha256.lock().unwrap() = Some(replacement.clone());
    runtime.fail_start.store(true, Ordering::Release);
    assert!(remote
        .configure(RemoteInputConfig {
            enabled: true,
            port: 9443,
        })
        .await
        .is_err());
    assert_eq!(remote.status().unwrap().ca_fingerprint_sha256, None);

    runtime.fail_start.store(false, Ordering::Release);
    remote
        .configure(RemoteInputConfig {
            enabled: true,
            port: 9443,
        })
        .await
        .unwrap();
    assert_eq!(
        remote.status().unwrap().ca_fingerprint_sha256,
        Some(replacement)
    );
    remote
        .configure(RemoteInputConfig {
            enabled: false,
            port: 9443,
        })
        .await
        .unwrap();
    let _ = std::fs::remove_dir_all(data_dir);
}

#[tokio::test]
async fn pairing_pin_is_ephemeral_and_absent_from_public_surfaces() {
    let runtime = Arc::new(FixtureRemoteRuntime::default());
    let (backend, data_dir) = backend(Arc::clone(&runtime));
    let remote = &backend.services().remote_input;

    let pin = remote.read_pairing_pin().await.unwrap();
    assert_eq!(pin.expose_secret().len(), 6);
    assert!(pin
        .expose_secret()
        .bytes()
        .all(|byte| byte.is_ascii_digit()));
    assert_eq!(runtime.persist_count.load(Ordering::Acquire), 0);
    assert_eq!(
        remote.read_pairing_pin().await.unwrap().expose_secret(),
        pin.expose_secret()
    );
    assert_eq!(runtime.persist_count.load(Ordering::Acquire), 0);

    let json = format!(
        "{} {}",
        serde_json::to_string(&remote.status().unwrap()).unwrap(),
        serde_json::to_string(&backend.replay_events_after(0)).unwrap()
    )
    .to_ascii_lowercase();
    assert!(!json.contains(pin.expose_secret()));
    assert!(!json.contains("\"pin\""));
    let _ = std::fs::remove_dir_all(data_dir);
}

#[tokio::test]
async fn enable_disable_and_port_change_are_idempotent_and_evented() {
    let runtime = Arc::new(FixtureRemoteRuntime::default());
    let (backend, data_dir) = backend(Arc::clone(&runtime));
    let remote = &backend.services().remote_input;

    remote
        .configure(RemoteInputConfig {
            enabled: true,
            port: 8443,
        })
        .await
        .unwrap();
    remote
        .configure(RemoteInputConfig {
            enabled: true,
            port: 8443,
        })
        .await
        .unwrap();
    assert_eq!(runtime.start_count.load(Ordering::Acquire), 1);
    assert!(remote.status().unwrap().running);

    remote
        .configure(RemoteInputConfig {
            enabled: true,
            port: 9443,
        })
        .await
        .unwrap();
    assert_eq!(runtime.start_count.load(Ordering::Acquire), 2);
    assert_eq!(runtime.stop_count.load(Ordering::Acquire), 1);
    assert_eq!(remote.status().unwrap().port, 9443);

    remote
        .configure(RemoteInputConfig {
            enabled: false,
            port: 9443,
        })
        .await
        .unwrap();
    remote
        .configure(RemoteInputConfig {
            enabled: false,
            port: 9443,
        })
        .await
        .unwrap();
    assert_eq!(runtime.stop_count.load(Ordering::Acquire), 2);
    assert!(!remote.status().unwrap().running);
    assert!(backend
        .replay_events_after(0)
        .events
        .iter()
        .any(|event| matches!(event.kind, BackendEventKind::RemoteInputStatusChanged(_))));
    let _ = std::fs::remove_dir_all(data_dir);
}

#[tokio::test]
async fn port_conflict_is_classified_without_leaking_runtime_details() {
    let runtime = Arc::new(FixtureRemoteRuntime::default());
    runtime.fail_start.store(true, Ordering::Release);
    let (backend, data_dir) = backend(runtime);
    let error = backend
        .services()
        .remote_input
        .configure(RemoteInputConfig {
            enabled: true,
            port: 8443,
        })
        .await
        .unwrap_err();
    assert_eq!(error.code, BackendErrorCode::Platform);
    assert_eq!(error.message, "port-in-use");
    assert!(backend
        .replay_events_after(0)
        .events
        .iter()
        .any(|event| matches!(
            event.kind,
            BackendEventKind::RemoteInputFailed(ref failure)
                if failure.reason == "port-in-use" && failure.port == 8443
        )));
    let _ = std::fs::remove_dir_all(data_dir);
}

#[tokio::test]
async fn stream_association_validates_frames_and_rejects_duplicates_and_late_pcm() {
    let runtime = Arc::new(FixtureRemoteRuntime::default());
    let (backend, data_dir) = backend(Arc::clone(&runtime));
    let remote = &backend.services().remote_input;
    remote
        .configure(RemoteInputConfig {
            enabled: true,
            port: 8443,
        })
        .await
        .unwrap();
    let connection_id = SessionId::new();
    authenticate(remote.as_ref(), connection_id).await;
    let session_id = remote.start_stream(connection_id).await.unwrap();
    assert_eq!(
        remote.start_stream(connection_id).await.unwrap_err().code,
        BackendErrorCode::Busy
    );
    assert_eq!(
        remote
            .feed_pcm(connection_id, session_id, 0, vec![0])
            .await
            .unwrap_err()
            .code,
        BackendErrorCode::InvalidArgument
    );
    assert_eq!(
        remote
            .feed_pcm(
                connection_id,
                session_id,
                0,
                vec![0; REMOTE_INPUT_MAX_PCM_FRAME_BYTES + 2],
            )
            .await
            .unwrap_err()
            .code,
        BackendErrorCode::InvalidArgument
    );
    remote
        .feed_pcm(connection_id, session_id, 0, vec![0, 1, 2, 3])
        .await
        .unwrap();
    assert_eq!(
        remote
            .feed_pcm(connection_id, session_id, 0, vec![0, 1])
            .await
            .unwrap_err()
            .code,
        BackendErrorCode::InvalidArgument
    );
    assert_eq!(
        remote
            .feed_pcm(connection_id, session_id, 2, vec![0, 1])
            .await
            .unwrap_err()
            .code,
        BackendErrorCode::InvalidArgument
    );
    remote
        .feed_pcm(connection_id, session_id, 1, vec![0, 1])
        .await
        .unwrap();
    remote.stop_stream(connection_id, session_id).await.unwrap();
    assert_eq!(runtime.audio_stop_count.load(Ordering::Acquire), 1);
    assert_eq!(runtime.frames.lock().unwrap().len(), 2);
    assert_eq!(
        remote
            .feed_pcm(connection_id, session_id, 2, vec![0, 0])
            .await
            .unwrap_err()
            .code,
        BackendErrorCode::Cancelled
    );
    let _ = std::fs::remove_dir_all(data_dir);
}

#[tokio::test]
async fn interrupted_connection_finishes_two_minutes_of_received_pcm_without_cancelling() {
    let runtime = Arc::new(FixtureRemoteRuntime::default());
    let (backend, data_dir) = backend(Arc::clone(&runtime));
    let remote = &backend.services().remote_input;
    remote
        .configure(RemoteInputConfig {
            enabled: true,
            port: 8443,
        })
        .await
        .unwrap();
    let connection = SessionId::new();
    authenticate(remote.as_ref(), connection).await;
    let session = remote.start_stream(connection).await.unwrap();
    for second in 0..120 {
        remote
            .feed_pcm(connection, session, second, vec![second as u8; 32_000])
            .await
            .unwrap();
    }
    openless_core::finish_remote_input_connection(remote.as_ref(), connection, Some(session), None)
        .await
        .unwrap();
    assert_eq!(runtime.audio_stop_count.load(Ordering::Acquire), 1);
    assert_eq!(runtime.audio_cancel_count.load(Ordering::Acquire), 0);
    assert_eq!(
        runtime
            .frames
            .lock()
            .unwrap()
            .iter()
            .map(|(_, pcm)| pcm.len())
            .sum::<usize>(),
        120 * 32_000
    );
    assert_eq!(remote.status().unwrap().connection_count, 0);
    assert!(remote
        .feed_pcm(connection, session, 120, vec![1, 0])
        .await
        .is_err());
    let _ = std::fs::remove_dir_all(data_dir);
}

#[tokio::test]
async fn disconnect_keeps_an_inflight_stop_but_pin_rotation_can_still_revoke_it() {
    for revoke in [false, true] {
        let started = Arc::new(tokio::sync::Notify::new());
        let release = Arc::new(tokio::sync::Notify::new());
        let runtime = Arc::new(FixtureRemoteRuntime {
            stop_started: Some(started),
            release_stop: Some(Arc::clone(&release)),
            ..Default::default()
        });
        let (backend, data_dir) = backend(Arc::clone(&runtime));
        let remote = Arc::clone(&backend.services().remote_input);
        remote
            .configure(RemoteInputConfig {
                enabled: true,
                port: 8443,
            })
            .await
            .unwrap();
        let connection = SessionId::new();
        authenticate(remote.as_ref(), connection).await;
        let session = remote.start_stream(connection).await.unwrap();
        let mut stopping = remote.stop_stream(connection, session);
        assert!(futures_util::poll!(stopping.as_mut()).is_pending());
        let finishing = {
            let remote = Arc::clone(&remote);
            tokio::spawn(async move {
                openless_core::finish_remote_input_connection(
                    remote.as_ref(),
                    connection,
                    Some(session),
                    Some(stopping),
                )
                .await
            })
        };
        tokio::task::yield_now().await;
        assert_eq!(runtime.audio_stop_count.load(Ordering::Acquire), 1);
        assert_eq!(runtime.audio_cancel_count.load(Ordering::Acquire), 0);
        if revoke {
            remote.regenerate_pairing_pin().await.unwrap();
        }
        release.notify_one();
        let result = finishing.await.unwrap();
        if revoke {
            assert_eq!(result.unwrap_err().code, BackendErrorCode::Cancelled);
        } else {
            result.unwrap();
        }
        assert_eq!(
            runtime.audio_cancel_count.load(Ordering::Acquire),
            usize::from(revoke)
        );
        assert_eq!(remote.status().unwrap().connection_count, 0);
        let _ = std::fs::remove_dir_all(data_dir);
    }
}

#[tokio::test]
async fn recovery_requires_authentication_and_a_separate_key_and_obeys_revocation() {
    use openless_core::RemoteInputRecovery;
    let runtime = Arc::new(FixtureRemoteRuntime::default());
    let (backend, data_dir) = backend(Arc::clone(&runtime));
    let remote = &backend.services().remote_input;
    remote
        .configure(RemoteInputConfig {
            enabled: true,
            port: 8443,
        })
        .await
        .unwrap();
    let connection = SessionId::new();
    authenticate(remote.as_ref(), connection).await;
    let session = remote.start_stream(connection).await.unwrap();
    let key = remote.recovery_key(connection, session).unwrap();
    let stranger = SessionId::new();
    assert_eq!(
        remote
            .recover_stream(stranger, session, key.clone())
            .await
            .unwrap(),
        RemoteInputRecovery::Unavailable
    );
    authenticate(remote.as_ref(), stranger).await;
    assert!(remote.recovery_key(stranger, session).is_err());
    assert_eq!(
        remote
            .recover_stream(stranger, session, SecretValue::new(session.to_string()))
            .await
            .unwrap(),
        RemoteInputRecovery::Unavailable
    );
    assert_eq!(
        remote
            .recover_stream(stranger, SessionId::new(), key.clone())
            .await
            .unwrap(),
        RemoteInputRecovery::Unavailable
    );
    assert_eq!(runtime.history_reads.load(Ordering::Acquire), 0);
    assert_eq!(
        remote
            .recover_stream(stranger, session, key.clone())
            .await
            .unwrap(),
        RemoteInputRecovery::Pending
    );
    let public = format!(
        "{} {}",
        serde_json::to_string(&remote.status().unwrap()).unwrap(),
        serde_json::to_string(&backend.replay_events_after(0)).unwrap()
    );
    assert!(!public.contains(key.expose_secret()));
    openless_core::finish_remote_input_connection(remote.as_ref(), connection, Some(session), None)
        .await
        .unwrap();
    runtime.history.lock().unwrap().push(serde_json::from_value(serde_json::json!({
        "id": session.to_string(), "createdAt":"2026-09-10T00:00:00Z", "rawTranscript":"received audio",
        "finalText":"recovered text", "mode":"raw", "insertStatus":"notRequested", "hasAudioRecording":true,
        "appName":"private desktop metadata"
    })).unwrap());
    assert_eq!(
        remote
            .recover_stream(stranger, session, key.clone())
            .await
            .unwrap(),
        RemoteInputRecovery::Completed {
            text: "recovered text".into()
        }
    );
    {
        let mut history = runtime.history.lock().unwrap();
        history[0].raw_transcript.clear();
        history[0].final_text.clear();
        history[0].error_code = Some("transcribeFailed".into());
    }
    assert_eq!(
        remote
            .recover_stream(stranger, session, key.clone())
            .await
            .unwrap(),
        RemoteInputRecovery::Failed {
            has_audio_recording: true
        }
    );
    remote.regenerate_pairing_pin().await.unwrap();
    authenticate(remote.as_ref(), stranger).await;
    assert_eq!(
        remote.recover_stream(stranger, session, key).await.unwrap(),
        RemoteInputRecovery::Unavailable
    );
    let cancelled = remote.start_stream(stranger).await.unwrap();
    let cancelled_key = remote.recovery_key(stranger, cancelled).unwrap();
    remote.cancel_stream(stranger, cancelled).await.unwrap();
    assert_eq!(
        remote
            .recover_stream(stranger, cancelled, cancelled_key)
            .await
            .unwrap(),
        RemoteInputRecovery::Unavailable
    );
    remote.disconnect(stranger).await.unwrap();
    let _ = std::fs::remove_dir_all(data_dir);
}

#[tokio::test]
async fn slow_finalization_remains_cancellable_and_cannot_clear_a_new_stream() {
    for disconnect in [false, true] {
        let started = Arc::new(tokio::sync::Notify::new());
        let release = Arc::new(tokio::sync::Notify::new());
        let runtime = Arc::new(FixtureRemoteRuntime {
            stop_started: Some(Arc::clone(&started)),
            release_stop: Some(Arc::clone(&release)),
            ..Default::default()
        });
        let (backend, data_dir) = backend(Arc::clone(&runtime));
        let remote = Arc::clone(&backend.services().remote_input);
        remote
            .configure(RemoteInputConfig {
                enabled: true,
                port: 8443,
            })
            .await
            .unwrap();
        let connection_id = SessionId::new();
        authenticate(remote.as_ref(), connection_id).await;
        let old_session = remote.start_stream(connection_id).await.unwrap();
        let stopping = {
            let remote = Arc::clone(&remote);
            tokio::spawn(async move { remote.stop_stream(connection_id, old_session).await })
        };
        started.notified().await;

        tokio::time::timeout(std::time::Duration::from_millis(250), async {
            if disconnect {
                remote.disconnect(connection_id).await
            } else {
                remote.cancel_stream(connection_id, old_session).await
            }
        })
        .await
        .expect("cancel/disconnect must not wait for finalization")
        .unwrap();
        assert_eq!(runtime.audio_cancel_count.load(Ordering::Acquire), 1);
        if disconnect {
            authenticate(remote.as_ref(), connection_id).await;
        }
        let new_session = remote.start_stream(connection_id).await.unwrap();
        release.notify_one();
        assert_eq!(
            stopping.await.unwrap().unwrap_err().code,
            BackendErrorCode::Cancelled
        );
        assert_eq!(
            remote.status().unwrap().active_session_id,
            Some(new_session)
        );
        remote
            .cancel_stream(connection_id, new_session)
            .await
            .unwrap();
        let _ = std::fs::remove_dir_all(data_dir);
    }
}

#[tokio::test]
async fn authentication_lockout_and_insert_preference_are_core_owned() {
    let runtime = Arc::new(FixtureRemoteRuntime::default());
    let (backend, data_dir) = backend(Arc::clone(&runtime));
    let remote = &backend.services().remote_input;
    remote
        .configure(RemoteInputConfig {
            enabled: true,
            port: 8443,
        })
        .await
        .unwrap();

    for _ in 0..5 {
        assert_eq!(
            remote
                .authenticate(
                    SessionId::new(),
                    "192.168.1.9".to_string(),
                    SecretValue::new("invalid"),
                )
                .await
                .unwrap(),
            RemoteAuthResult::BadPin
        );
    }
    let valid_pin = remote.read_pairing_pin().await.unwrap();
    assert_eq!(
        remote
            .authenticate(SessionId::new(), "192.168.1.9".to_string(), valid_pin,)
            .await
            .unwrap(),
        RemoteAuthResult::Locked
    );

    let connection_id = SessionId::new();
    authenticate(remote.as_ref(), connection_id).await;
    remote.set_insert(connection_id, false).await.unwrap();
    remote.start_stream(connection_id).await.unwrap();
    assert_eq!(*runtime.insert_preferences.lock().unwrap(), vec![false]);
    assert_eq!(
        remote
            .set_insert(connection_id, true)
            .await
            .unwrap_err()
            .code,
        BackendErrorCode::Busy
    );

    let _ = std::fs::remove_dir_all(data_dir);
}

#[tokio::test]
async fn disconnect_and_pin_rotation_cancel_active_streams_before_transport_restart() {
    let runtime = Arc::new(FixtureRemoteRuntime::default());
    let (backend, data_dir) = backend(Arc::clone(&runtime));
    let remote = &backend.services().remote_input;
    remote
        .configure(RemoteInputConfig {
            enabled: true,
            port: 8443,
        })
        .await
        .unwrap();
    let first_connection = SessionId::new();
    authenticate(remote.as_ref(), first_connection).await;
    remote.start_stream(first_connection).await.unwrap();
    remote.disconnect(first_connection).await.unwrap();
    remote.disconnect(first_connection).await.unwrap();
    assert_eq!(runtime.audio_cancel_count.load(Ordering::Acquire), 1);

    let second_connection = SessionId::new();
    authenticate(remote.as_ref(), second_connection).await;
    remote.start_stream(second_connection).await.unwrap();
    remote.regenerate_pairing_pin().await.unwrap();
    assert_eq!(runtime.audio_cancel_count.load(Ordering::Acquire), 2);
    assert_eq!(runtime.start_count.load(Ordering::Acquire), 2);
    assert_eq!(runtime.stop_count.load(Ordering::Acquire), 1);
    assert_eq!(remote.status().unwrap().connection_count, 0);
    let _ = std::fs::remove_dir_all(data_dir);
}

#[tokio::test]
async fn rotation_does_not_read_or_write_legacy_pin_storage() {
    let runtime = Arc::new(FixtureRemoteRuntime {
        persisted_pin: Mutex::new(Some("legacy-invalid-value".into())),
        reject_persist: AtomicBool::new(true),
        ..Default::default()
    });
    let (backend, data_dir) = backend(Arc::clone(&runtime));
    let remote = &backend.services().remote_input;
    remote
        .configure(RemoteInputConfig {
            enabled: true,
            port: 8443,
        })
        .await
        .unwrap();
    remote.rotate_pairing_pin().await.unwrap();
    remote.regenerate_pairing_pin().await.unwrap();
    let pin = remote.read_pairing_pin().await.unwrap();
    assert_eq!(pin.expose_secret().len(), 6);
    assert_eq!(runtime.persist_count.load(Ordering::Acquire), 0);
    assert_eq!(
        runtime.persisted_pin.lock().unwrap().as_deref(),
        Some("legacy-invalid-value")
    );
    let _ = std::fs::remove_dir_all(data_dir);
}

#[tokio::test]
async fn locale_and_connection_status_are_core_owned() {
    let runtime = Arc::new(FixtureRemoteRuntime::default());
    let (backend, data_dir) = backend(runtime);
    let remote = &backend.services().remote_input;
    for locale in ["en", "es", "fr", "de"] {
        remote.set_locale(locale.to_string()).await.unwrap();
        assert_eq!(remote.status().unwrap().locale, locale);
    }
    assert_eq!(
        remote
            .set_locale("invalid-locale".to_string())
            .await
            .unwrap_err()
            .code,
        BackendErrorCode::InvalidArgument
    );
    assert_eq!(
        remote
            .configure(RemoteInputConfig {
                enabled: true,
                port: 0,
            })
            .await
            .unwrap_err()
            .code,
        BackendErrorCode::InvalidArgument
    );
    assert_eq!(remote.list_local_ips().await.unwrap(), vec!["192.168.1.2"]);
    let _ = std::fs::remove_dir_all(data_dir);
}

#[tokio::test]
async fn backend_shutdown_stops_transport_and_cancels_active_remote_audio() {
    let runtime = Arc::new(FixtureRemoteRuntime::default());
    let (backend, data_dir) = backend(Arc::clone(&runtime));
    backend.start().await.unwrap();
    let remote = &backend.services().remote_input;
    remote
        .configure(RemoteInputConfig {
            enabled: true,
            port: 8443,
        })
        .await
        .unwrap();
    let connection_id = SessionId::new();
    authenticate(remote.as_ref(), connection_id).await;
    remote.start_stream(connection_id).await.unwrap();

    backend.shutdown().await.unwrap();

    let status = remote.status().unwrap();
    assert!(!status.enabled);
    assert!(!status.running);
    assert_eq!(runtime.audio_cancel_count.load(Ordering::Acquire), 1);
    assert_eq!(runtime.stop_count.load(Ordering::Acquire), 1);
    let _ = std::fs::remove_dir_all(data_dir);
}
