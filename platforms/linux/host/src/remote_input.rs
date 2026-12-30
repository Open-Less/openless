use std::path::PathBuf;
use std::sync::Arc;

use futures_util::future::BoxFuture;
use openless_core::{
    BackendError, BackendErrorCode, DictationStartOptions, RemoteInputRuntimeAdapter,
    RemoteInputServerBinding, RemoteInputServerConfig, SecretValue, SessionId,
};

use crate::backend::LinuxBackendSlot;
use openless_desktop_host::remote_server::transport::RemoteServerHandle;

#[cfg(target_os = "linux")]
use openless_desktop_host::remote_server::{
    browser,
    transport::{
        self, Message, RemoteServerError, WsSession, AUDIO_IDLE_TIMEOUT_SECS, IDLE_TIMEOUT_SECS,
        KEEPALIVE_PING_SECS, WS_AUTH_TIMEOUT,
    },
};

pub(crate) fn remote_input_locale(locale: &str) -> &'static str {
    let locale = locale
        .split(['.', '@'])
        .next()
        .unwrap_or(locale)
        .replace('_', "-")
        .to_ascii_lowercase();
    if locale.starts_with("zh-tw") || locale.starts_with("zh-hk") || locale.starts_with("zh-mo") {
        "zh-TW"
    } else if locale.starts_with("zh") {
        "zh-CN"
    } else if locale.starts_with("ja") {
        "ja"
    } else if locale.starts_with("ko") {
        "ko"
    } else {
        "en"
    }
}

pub(crate) struct LinuxRemoteInputRuntime {
    backend: LinuxBackendSlot,
    data_dir: PathBuf,
    server: Arc<tokio::sync::Mutex<Option<RemoteServerHandle>>>,
}

impl LinuxRemoteInputRuntime {
    pub(crate) fn new(backend: LinuxBackendSlot, data_dir: PathBuf) -> Self {
        Self {
            backend,
            data_dir,
            server: Arc::new(tokio::sync::Mutex::new(None)),
        }
    }

    fn backend(&self) -> Result<Arc<openless_core::OpenLessBackend>, BackendError> {
        self.backend
            .lock()
            .expect("Linux backend slot lock poisoned")
            .upgrade()
            .ok_or_else(|| {
                BackendError::new(
                    BackendErrorCode::InvalidState,
                    "Linux Core backend is not bound yet",
                )
            })
    }
}

impl RemoteInputRuntimeAdapter for LinuxRemoteInputRuntime {
    fn load_paired_browsers(
        &self,
    ) -> BoxFuture<'static, Result<Vec<openless_core::domains::PairedBrowser>, BackendError>> {
        let directory = self.data_dir.join("remote-input");
        Box::pin(async move {
            openless_desktop_host::remote_server::browser::load_pairings(directory).await
        })
    }

    fn save_paired_browsers(
        &self,
        devices: Vec<openless_core::domains::PairedBrowser>,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let directory = self.data_dir.join("remote-input");
        Box::pin(async move {
            openless_desktop_host::remote_server::browser::save_pairings(directory, devices).await
        })
    }

    fn start_server(
        &self,
        config: RemoteInputServerConfig,
    ) -> BoxFuture<'static, Result<RemoteInputServerBinding, BackendError>> {
        let backend = self.backend();
        let data_dir = self.data_dir.clone();
        let server = Arc::clone(&self.server);
        Box::pin(async move {
            let handle = start_server(config.port, data_dir, backend?).await?;
            let binding = handle.binding.clone();
            *server.lock().await = Some(handle);
            Ok(binding)
        })
    }

    fn stop_server(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        let server = Arc::clone(&self.server);
        Box::pin(async move {
            if let Some(handle) = server.lock().await.take() {
                handle.shutdown().await;
            }
            Ok(())
        })
    }

    fn list_local_ips(&self) -> BoxFuture<'static, Result<Vec<String>, BackendError>> {
        Box::pin(async { Ok(local_lan_ipv4s()) })
    }

    fn start_audio_session(
        &self,
        insert_text: bool,
    ) -> BoxFuture<'static, Result<SessionId, BackendError>> {
        let backend = self.backend();
        Box::pin(async move {
            backend?
                .start_external_dictation_with_options(DictationStartOptions {
                    insert_text,
                    ..DictationStartOptions::default()
                })
                .await
        })
    }

    fn feed_audio(
        &self,
        session_id: SessionId,
        pcm_s16le: Vec<u8>,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let backend = self.backend();
        Box::pin(async move { backend?.feed_external_pcm(session_id, &pcm_s16le) })
    }

    fn stop_audio_session(
        &self,
        session_id: SessionId,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let backend = self.backend();
        Box::pin(async move {
            backend?
                .stop_dictation_session(session_id)
                .await
                .map(|_| ())
        })
    }

    fn cancel_audio_session(
        &self,
        session_id: SessionId,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let backend = self.backend();
        Box::pin(async move { backend?.cancel_dictation(Some(session_id)).await })
    }

    fn read_audio_history(
        &self,
        session_id: SessionId,
    ) -> BoxFuture<'static, Result<Option<openless_core::DictationSession>, BackendError>> {
        let backend = self.backend();
        Box::pin(async move { backend?.read_history_entry(&session_id.to_string()) })
    }
}

#[cfg(target_os = "linux")]
use std::time::{Duration, Instant};

#[cfg(target_os = "linux")]
use transport::local_lan_ipv4s;

#[cfg(not(target_os = "linux"))]
fn local_lan_ipv4s() -> Vec<String> {
    Vec::new()
}

#[cfg(target_os = "linux")]
async fn start_server(
    port: u16,
    data_dir: PathBuf,
    backend: Arc<openless_core::OpenLessBackend>,
) -> Result<RemoteServerHandle, BackendError> {
    transport::start(
        transport::RemoteServerConfig {
            port,
            cert_dir: data_dir.join("remote-input"),
            backend,
            runtime: tokio::runtime::Handle::current(),
        },
        websocket_session,
    )
    .await
    .map_err(|error| match error {
        RemoteServerError::Tls(message) => remote_platform_error(message),
        RemoteServerError::Bind(error) => {
            remote_platform_error(format!("remote input bind failed: {error}"))
        }
    })
}

#[cfg(not(target_os = "linux"))]
async fn start_server(
    _port: u16,
    _data_dir: PathBuf,
    _backend: Arc<openless_core::OpenLessBackend>,
) -> Result<RemoteServerHandle, BackendError> {
    Err(BackendError::new(
        BackendErrorCode::Unsupported,
        "Linux remote input transport is only available on Linux",
    ))
}

#[cfg(target_os = "linux")]
async fn websocket_session(session: WsSession) {
    let WsSession {
        mut socket,
        peer_ip: peer,
        browser_cookie,
        backend,
        mut shutdown,
    } = session;
    let connection_id = SessionId::new();
    let auth =
        match transport::bounded_handshake(socket.recv(), &mut shutdown, WS_AUTH_TIMEOUT).await {
            Some(Some(Ok(Message::Text(text)))) => {
                browser::authenticate_ws_hello(
                    &text,
                    backend.services().remote_input.as_ref(),
                    connection_id,
                    peer,
                    browser_cookie,
                )
                .await
            }
            _ => return,
        };
    let Ok((auth, _)) = auth else {
        return;
    };
    let (ok, reason) = match auth {
        openless_core::RemoteAuthResult::Ok => (true, None),
        openless_core::RemoteAuthResult::BadPin => (false, Some("bad-pin")),
        openless_core::RemoteAuthResult::Locked => (false, Some("locked")),
    };
    if socket
        .send(json_message(serde_json::json!({
            "type": "auth",
            "ok": ok,
            "reason": reason,
        })))
        .await
        .is_err()
    {
        if ok {
            let _ = backend
                .services()
                .remote_input
                .disconnect(connection_id)
                .await;
        }
        return;
    }
    if !ok {
        let _ = socket.send(Message::Close(None)).await;
        return;
    }
    let mut events = backend.subscribe();
    let mut remote_session = None;
    let mut pending_stop: Option<(SessionId, BoxFuture<'static, Result<(), BackendError>>)> = None;
    let mut keepalive = tokio::time::interval(Duration::from_secs(KEEPALIVE_PING_SECS));
    keepalive.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut last_received = Instant::now();
    let mut last_audio = Instant::now();
    let mut audio_watchdog = tokio::time::interval(Duration::from_secs(2));
    audio_watchdog.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut preserve_audio = true;
    let mut receiving_audio = false;
    'connection: loop {
        tokio::select! {
            incoming = socket.recv() => {
                last_received = Instant::now();
                match incoming {
                    Some(Ok(Message::Binary(frame))) => {
                        if !receiving_audio { continue; }
                        if let Ok((session_id, sequence, pcm)) = openless_core::RemoteFrameCodec::decode(&frame) {
                            if backend.services().remote_input
                                .feed_pcm(connection_id, session_id, sequence, pcm).await.is_ok() {
                                last_audio = Instant::now();
                            }
                        }
                    }
                    Some(Ok(Message::Text(text))) => {
                        let previous_session = remote_session;
                        if let Some(reply) = apply_control(
                            &text,
                            backend.services().remote_input.as_ref(),
                            connection_id,
                            &mut remote_session,
                            &mut pending_stop,
                        ).await {
                            if socket.send(json_message(reply)).await.is_err() { break; }
                        }
                        if remote_session != previous_session {
                            last_audio = Instant::now();
                            receiving_audio = remote_session.is_some();
                        }
                        if pending_stop.is_some() { receiving_audio = false; }
                    }
                    Some(Ok(Message::Close(_))) => {
                        // Tungstenite queues the reply when it reads a close frame.
                        let _ = futures_util::SinkExt::flush(&mut socket).await;
                        break;
                    }
                    None | Some(Err(_)) => break,
                    _ => {}
                }
            }
            event = events.recv() => {
                let Ok(event) = event else { continue };
                if remote_session.is_none() || event.session_id != remote_session { continue; }
                let terminal = matches!(&event.kind,
                    openless_core::BackendEventKind::DictationCompleted(_)
                    | openless_core::BackendEventKind::DictationStateChanged(openless_core::DictationStateSnapshot {
                        phase: openless_core::DictationPhase::Cancelled | openless_core::DictationPhase::Failed, ..
                    }));
                for reply in remote_event(event.kind) {
                    if socket.send(json_message(reply)).await.is_err() {
                        break 'connection;
                    }
                }
                if terminal { remote_session = None; }
            }
            result = async { pending_stop.as_mut().expect("guarded pending stop").1.as_mut().await }, if pending_stop.is_some() => {
                let (session_id, _) = pending_stop.take().expect("completed pending stop");
                if let Err(error) = result {
                    if remote_session == Some(session_id) {
                        remote_session = None;
                        if socket.send(json_message(serde_json::json!({"type":"status", "kind":"error", "message":error.to_string()}))).await.is_err() { break; }
                    }
                }
            }
            _ = keepalive.tick() => {
                if last_received.elapsed() > Duration::from_secs(IDLE_TIMEOUT_SECS)
                    || socket.send(Message::Ping(Vec::new().into())).await.is_err()
                {
                    break;
                }
            }
            _ = audio_watchdog.tick(), if receiving_audio && pending_stop.is_none() && remote_session.is_some() => {
                if last_audio.elapsed() >= Duration::from_secs(AUDIO_IDLE_TIMEOUT_SECS) {
                    receiving_audio = false;
                    let session_id = remote_session.unwrap();
                    pending_stop = Some((session_id, backend.services().remote_input.stop_stream(connection_id, session_id)));
                }
            }
            changed = shutdown.changed() => {
                if changed.is_err() || *shutdown.borrow() { preserve_audio = false; break; }
            }
        }
    }
    drop(socket);
    if preserve_audio && !*shutdown.borrow() {
        let finishing = openless_core::finish_remote_input_connection(
            backend.services().remote_input.as_ref(),
            connection_id,
            remote_session,
            pending_stop.take().map(|(_, future)| future),
        );
        tokio::pin!(finishing);
        tokio::select! {
            result = &mut finishing => {
                if let Err(error) = result { log::warn!("[remote-input] 断线录音收尾：{error}"); }
            }
            _ = shutdown.changed() => {
                let _ = backend.services().remote_input.disconnect(connection_id).await;
            }
        }
        return;
    }
    let _ = backend
        .services()
        .remote_input
        .disconnect(connection_id)
        .await;
}

#[cfg(target_os = "linux")]
fn json_message(value: serde_json::Value) -> Message {
    Message::Text(value.to_string().into())
}

#[cfg(target_os = "linux")]
async fn apply_control(
    text: &str,
    remote: &dyn openless_core::RemoteInputApi,
    connection_id: SessionId,
    remote_session: &mut Option<SessionId>,
    pending_stop: &mut Option<(SessionId, BoxFuture<'static, Result<(), BackendError>>)>,
) -> Option<serde_json::Value> {
    let value = serde_json::from_str::<serde_json::Value>(text).ok()?;
    match value.get("type").and_then(serde_json::Value::as_str)? {
        "start" if pending_stop.is_some() => {
            Some(serde_json::json!({"type":"busy", "reason":"previous stream is still finishing"}))
        }
        "start" => match remote.start_stream(connection_id).await {
            Ok(session_id) => {
                *remote_session = Some(session_id);
                Some(
                    serde_json::json!({"type":"started", "sessionId":session_id.to_string(),
                    "recoveryKey":remote.recovery_key(connection_id, session_id).ok().map(|key| key.into_exposed())}),
                )
            }
            Err(error) => Some(serde_json::json!({"type":"busy", "reason":error.to_string()})),
        },
        "stop" => {
            if pending_stop.is_none() {
                if let Some(session_id) = *remote_session {
                    *pending_stop =
                        Some((session_id, remote.stop_stream(connection_id, session_id)));
                }
            }
            None
        }
        "cancel" => {
            if let Some(session_id) = remote_session.take() {
                let _ = remote.cancel_stream(connection_id, session_id).await;
                *pending_stop = None;
                return Some(serde_json::json!({"type":"status", "kind":"done"}));
            }
            None
        }
        "recover" => {
            let session_id = value
                .get("sessionId")
                .and_then(|value| value.as_str())
                .and_then(|value| uuid::Uuid::parse_str(value).ok())
                .map(SessionId::from_uuid);
            let recovery = match session_id {
                Some(session_id) => remote
                    .recover_stream(
                        connection_id,
                        session_id,
                        SecretValue::new(
                            value
                                .get("recoveryKey")
                                .and_then(|value| value.as_str())
                                .unwrap_or_default(),
                        ),
                    )
                    .await
                    .unwrap_or(openless_core::RemoteInputRecovery::Unavailable),
                None => openless_core::RemoteInputRecovery::Unavailable,
            };
            Some(
                serde_json::json!({"type":"recovery", "sessionId":session_id, "recovery":recovery}),
            )
        }
        "set_insert" => {
            let insert = value
                .get("value")
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(true);
            remote
                .set_insert(connection_id, insert)
                .await
                .err()
                .map(|error| serde_json::json!({"type":"busy", "reason":error.to_string()}))
        }
        _ => None,
    }
}

#[cfg(target_os = "linux")]
fn remote_event(kind: openless_core::BackendEventKind) -> Vec<serde_json::Value> {
    match kind {
        openless_core::BackendEventKind::DictationStateChanged(state) => {
            let kind = match state.phase {
                openless_core::DictationPhase::Starting
                | openless_core::DictationPhase::Recording => "recording",
                openless_core::DictationPhase::Transcribing => "transcribing",
                openless_core::DictationPhase::Polishing
                | openless_core::DictationPhase::Inserting => "polishing",
                openless_core::DictationPhase::Cancelled => "done",
                openless_core::DictationPhase::Failed => "error",
                _ => return Vec::new(),
            };
            vec![serde_json::json!({
                "type":"status",
                "kind":kind,
                "level":state.level,
                "message":state.message,
            })]
        }
        openless_core::BackendEventKind::DictationCompleted(result) => vec![
            serde_json::json!({
                "type":"status",
                "kind":"done",
                "insertedChars":result.polished_text.chars().count(),
            }),
            serde_json::json!({"type":"result", "text":result.polished_text}),
        ],
        _ => Vec::new(),
    }
}

#[cfg(target_os = "linux")]
fn remote_platform_error(message: String) -> BackendError {
    BackendError::new(BackendErrorCode::Platform, message)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_locales_map_to_shipped_remote_input_bundles() {
        assert_eq!(remote_input_locale("en_US.UTF-8"), "en");
        assert_eq!(remote_input_locale("zh_HK.UTF-8"), "zh-TW");
        assert_eq!(remote_input_locale("zh_CN.UTF-8"), "zh-CN");
        assert_eq!(remote_input_locale("ja_JP"), "ja");
        assert_eq!(remote_input_locale("ko_KR"), "ko");
        assert_eq!(remote_input_locale("fr_FR.UTF-8"), "en");
    }

    #[cfg(target_os = "linux")]
    async fn connected_remote_fixture(
        runtime: Arc<dyn RemoteInputRuntimeAdapter>,
    ) -> (openless_core::OpenLessBackend, SessionId, PathBuf) {
        use openless_core::{
            BackendConfig, BackendDependencies, RemoteInputConfig, RemoteInputService,
        };
        let data_dir =
            std::env::temp_dir().join(format!("openless-remote-wire-{}", uuid::Uuid::new_v4()));
        let mut dependencies = BackendDependencies::unsupported();
        dependencies.services.remote_input =
            Arc::new(RemoteInputService::new(runtime, 8443, "en").unwrap());
        crate::install_host_ports().unwrap();
        let backend = openless_core::OpenLessBackend::new(
            BackendConfig {
                data_dir: data_dir.clone(),
                platform_profile: crate::default_linux_platform_profile(),
                ..Default::default()
            },
            dependencies,
        )
        .unwrap();
        let remote = Arc::clone(&backend.services().remote_input);
        remote
            .configure(RemoteInputConfig {
                enabled: true,
                port: 8443,
            })
            .await
            .unwrap();
        let connection = SessionId::new();
        remote
            .authenticate(
                connection,
                "127.0.0.1".into(),
                remote.read_pairing_pin().await.unwrap(),
                None,
            )
            .await
            .unwrap();
        (backend, connection, data_dir)
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn stop_keeps_the_session_owner_for_terminal_websocket_events() {
        let (backend, connection, data_dir) = connected_remote_fixture(Arc::new(
            openless_core::testing::RecordingRemoteInputRuntime::default(),
        ))
        .await;
        let remote = &backend.services().remote_input;
        let mut owner = None;
        let mut pending_stop = None;
        apply_control(
            r#"{"type":"start"}"#,
            remote.as_ref(),
            connection,
            &mut owner,
            &mut pending_stop,
        )
        .await
        .unwrap();
        let started = owner.unwrap();
        apply_control(
            r#"{"type":"stop"}"#,
            remote.as_ref(),
            connection,
            &mut owner,
            &mut pending_stop,
        )
        .await;
        pending_stop.take().unwrap().1.await.unwrap();
        assert_eq!(
            owner,
            Some(started),
            "queued done/result must retain their outbound owner after stop"
        );
        remote.disconnect(connection).await.unwrap();
        let _ = std::fs::remove_dir_all(data_dir);
    }

    #[cfg(target_os = "linux")]
    #[derive(Default)]
    struct NeverFinishingRuntime(openless_core::testing::RecordingRemoteInputRuntime);

    #[cfg(target_os = "linux")]
    impl RemoteInputRuntimeAdapter for NeverFinishingRuntime {
        fn load_paired_browsers(
            &self,
        ) -> BoxFuture<'static, Result<Vec<openless_core::domains::PairedBrowser>, BackendError>>
        {
            self.0.load_paired_browsers()
        }

        fn save_paired_browsers(
            &self,
            devices: Vec<openless_core::domains::PairedBrowser>,
        ) -> BoxFuture<'static, Result<(), BackendError>> {
            self.0.save_paired_browsers(devices)
        }

        fn start_server(
            &self,
            config: RemoteInputServerConfig,
        ) -> BoxFuture<'static, Result<RemoteInputServerBinding, BackendError>> {
            self.0.start_server(config)
        }
        fn stop_server(&self) -> BoxFuture<'static, Result<(), BackendError>> {
            self.0.stop_server()
        }
        fn list_local_ips(&self) -> BoxFuture<'static, Result<Vec<String>, BackendError>> {
            self.0.list_local_ips()
        }
        fn start_audio_session(
            &self,
            insert: bool,
        ) -> BoxFuture<'static, Result<SessionId, BackendError>> {
            self.0.start_audio_session(insert)
        }
        fn feed_audio(
            &self,
            session: SessionId,
            pcm: Vec<u8>,
        ) -> BoxFuture<'static, Result<(), BackendError>> {
            self.0.feed_audio(session, pcm)
        }
        fn stop_audio_session(&self, _: SessionId) -> BoxFuture<'static, Result<(), BackendError>> {
            Box::pin(std::future::pending())
        }
        fn cancel_audio_session(
            &self,
            session: SessionId,
        ) -> BoxFuture<'static, Result<(), BackendError>> {
            self.0.cancel_audio_session(session)
        }
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn cancel_releases_a_never_finishing_stop_before_the_next_start() {
        let runtime = Arc::new(NeverFinishingRuntime::default());
        let (backend, connection, data_dir) = connected_remote_fixture(runtime.clone()).await;
        let remote = &backend.services().remote_input;
        let mut owner = None;
        let mut pending_stop = None;
        apply_control(
            r#"{"type":"start"}"#,
            remote.as_ref(),
            connection,
            &mut owner,
            &mut pending_stop,
        )
        .await;
        let first = owner.unwrap();
        apply_control(
            r#"{"type":"stop"}"#,
            remote.as_ref(),
            connection,
            &mut owner,
            &mut pending_stop,
        )
        .await;
        assert!(futures_util::poll!(pending_stop.as_mut().unwrap().1.as_mut()).is_pending());
        assert_eq!(remote.status().unwrap().active_session_id, Some(first));
        apply_control(
            r#"{"type":"cancel"}"#,
            remote.as_ref(),
            connection,
            &mut owner,
            &mut pending_stop,
        )
        .await;
        assert_eq!(runtime.0.audio_cancel_count(), 1);
        let response = apply_control(
            r#"{"type":"start"}"#,
            remote.as_ref(),
            connection,
            &mut owner,
            &mut pending_stop,
        )
        .await
        .unwrap();
        assert_eq!(
            response["type"], "started",
            "cancel must permit a new recording before the old HTTP timeout"
        );
        assert_ne!(owner, Some(first));

        remote.disconnect(connection).await.unwrap();
        owner = None;
        pending_stop = Some((first, Box::pin(async { Ok(()) })));
        apply_control(
            r#"{"type":"cancel"}"#,
            remote.as_ref(),
            connection,
            &mut owner,
            &mut pending_stop,
        )
        .await;
        pending_stop
            .take()
            .expect("a terminal already removed the owner; its cleanup must finish")
            .1
            .await
            .unwrap();
        let _ = std::fs::remove_dir_all(data_dir);
    }
}
