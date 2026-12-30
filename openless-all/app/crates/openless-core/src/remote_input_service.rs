use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};

use futures_util::future::BoxFuture;
use sha2::{Digest, Sha256};
use tokio::time::Instant as CredentialInstant;

use crate::config::{TaskSpawner, TokioTaskSpawner};
use crate::credentials::SecretValue;
use crate::domains::{
    RemoteAuthResult, RemoteInputApi, RemoteInputAuthentication, RemoteInputConfig,
    RemoteInputCredential, RemoteInputRecovery, RemoteInputRuntimeAdapter, RemoteInputServerConfig,
    RemoteInputStatus,
};
use crate::errors::{BackendError, BackendErrorCode};
use crate::events::{
    BackendEventKind, BackendEventPublisher, RemoteInputErrorEvent, RemoteInputRuntimeEvent,
};
use crate::types::SessionId;

pub const REMOTE_INPUT_MAX_PCM_FRAME_BYTES: usize = 64 * 1024;
pub const REMOTE_INPUT_PAIRING_PIN_LEN: usize = 6;
const REMOTE_AUDIO_FRAME_HEADER_BYTES: usize = 4 + 16 + 8;
const REMOTE_AUDIO_FRAME_MAGIC: &[u8; 4] = b"OL20";
const SUPPORTED_LOCALES: [&str; 8] = ["zh-CN", "zh-TW", "en", "ja", "ko", "es", "fr", "de"];
const PIN_MAX_FAILS: u32 = 5;
const PIN_LOCK_SECS: u64 = 60;
const PIN_FAILS_MAX_ENTRIES: usize = 256;
const PIN_GLOBAL_MAX_FAILS: u32 = 20;
const PIN_GLOBAL_WINDOW_SECS: u64 = 60;
/// Total wrong PINs accepted for one pairing code before pairing locks until the
/// user regenerates the code on the PC. The windowed limits above only slow a
/// LAN attacker down (20/min still finds a 6-digit PIN within weeks); this
/// budget bounds the overall guess success probability to 100 / 10^6.
const PIN_MAX_TOTAL_FAILS: u32 = 100;
const RECOVERY_SESSION_CAP: usize = 64;
const RECOVERY_TTL: std::time::Duration = std::time::Duration::from_secs(24 * 60 * 60);
const PAIRING_PIN_TTL: std::time::Duration = std::time::Duration::from_secs(10 * 60);
const RECONNECT_TOKEN_TTL: std::time::Duration = std::time::Duration::from_secs(24 * 60 * 60);
const RECONNECT_TOKEN_CAP: usize = 64;

/// Shared by native WebSocket hosts. Secrets are returned only in the direct
/// authentication reply, never through the backend event bus.
pub async fn authenticate_remote_input_hello(
    remote: &dyn RemoteInputApi,
    connection_id: SessionId,
    peer: String,
    text: &str,
) -> Result<serde_json::Value, BackendError> {
    let hello = serde_json::from_str::<serde_json::Value>(text)
        .ok()
        .filter(|value| value.get("type").and_then(serde_json::Value::as_str) == Some("hello"));
    let token_field = hello.as_ref().and_then(|value| value.get("reconnectToken"));
    let credential = match token_field {
        Some(token) => RemoteInputCredential::ReconnectToken(SecretValue::new(
            token.as_str().unwrap_or_default(),
        )),
        None => RemoteInputCredential::PairingPin(SecretValue::new(
            hello
                .as_ref()
                .and_then(|value| value.get("pin"))
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default(),
        )),
    };
    let authentication = match remote
        .authenticate_connection(connection_id, peer, credential)
        .await
    {
        Ok(authentication) => authentication,
        Err(error) if error.code == BackendErrorCode::Busy => {
            return Ok(serde_json::json!({
                "type": "auth",
                "ok": false,
                "reason": "busy",
            }));
        }
        Err(error) => return Err(error),
    };
    let mut reply = serde_json::json!({
        "type": "auth",
        "ok": authentication.result == RemoteAuthResult::Ok,
    });
    match authentication.result {
        RemoteAuthResult::Ok => {
            if let Some(token) = authentication.reconnect_token {
                reply["reconnectToken"] = serde_json::Value::String(token.into_exposed());
            }
        }
        RemoteAuthResult::BadPin => {
            reply["reason"] = serde_json::json!(if token_field.is_some() {
                "bad-token"
            } else {
                "bad-pin"
            })
        }
        RemoteAuthResult::Locked => reply["reason"] = serde_json::json!("locked"),
    }
    Ok(reply)
}

pub async fn finish_remote_input_connection(
    remote: &dyn RemoteInputApi,
    connection_id: SessionId,
    session_id: Option<SessionId>,
    pending_stop: Option<BoxFuture<'static, Result<(), BackendError>>>,
) -> Result<(), BackendError> {
    let result = match pending_stop {
        Some(stopping) => stopping.await,
        None => match session_id {
            Some(session_id) => remote.stop_stream(connection_id, session_id).await,
            None => Ok(()),
        },
    };
    let cleanup = remote.disconnect(connection_id).await;
    result.and(cleanup)
}

pub fn validate_pairing_pin(pin: &str) -> bool {
    pin.len() == REMOTE_INPUT_PAIRING_PIN_LEN && pin.bytes().all(|byte| byte.is_ascii_digit())
}

pub fn constant_time_eq(left: &[u8], right: &[u8]) -> bool {
    let mut diff = u8::from(left.len() != right.len());
    let max = left.len().max(right.len());
    for index in 0..max {
        diff |= left.get(index).copied().unwrap_or(0) ^ right.get(index).copied().unwrap_or(0);
    }
    diff == 0
}

pub struct RemoteFrameCodec;

impl RemoteFrameCodec {
    pub fn encode(
        session_id: SessionId,
        sequence: u64,
        pcm_s16le: &[u8],
    ) -> Result<Vec<u8>, BackendError> {
        validate_remote_pcm(pcm_s16le)?;
        let mut frame = Vec::with_capacity(REMOTE_AUDIO_FRAME_HEADER_BYTES + pcm_s16le.len());
        frame.extend_from_slice(REMOTE_AUDIO_FRAME_MAGIC);
        frame.extend_from_slice(session_id.as_uuid().as_bytes());
        frame.extend_from_slice(&sequence.to_be_bytes());
        frame.extend_from_slice(pcm_s16le);
        Ok(frame)
    }

    pub fn decode(frame: &[u8]) -> Result<(SessionId, u64, Vec<u8>), BackendError> {
        if frame.len() <= REMOTE_AUDIO_FRAME_HEADER_BYTES
            || frame.len() > REMOTE_AUDIO_FRAME_HEADER_BYTES + REMOTE_INPUT_MAX_PCM_FRAME_BYTES
            || &frame[..4] != REMOTE_AUDIO_FRAME_MAGIC
        {
            return Err(BackendError::new(
                BackendErrorCode::InvalidArgument,
                "remote binary frame header or size is invalid",
            ));
        }
        let session_id = uuid::Uuid::from_slice(&frame[4..20])
            .map(SessionId::from_uuid)
            .map_err(|error| {
                BackendError::new(
                    BackendErrorCode::InvalidArgument,
                    format!("remote binary frame session UUID is invalid: {error}"),
                )
            })?;
        let sequence = u64::from_be_bytes(
            frame[20..28]
                .try_into()
                .expect("validated remote frame header has a complete sequence"),
        );
        let pcm_s16le = frame[REMOTE_AUDIO_FRAME_HEADER_BYTES..].to_vec();
        validate_remote_pcm(&pcm_s16le)?;
        Ok((session_id, sequence, pcm_s16le))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteStreamSequence {
    pub session_id: SessionId,
    next: u64,
}

impl RemoteStreamSequence {
    pub fn new(session_id: SessionId) -> Self {
        Self {
            session_id,
            next: 0,
        }
    }

    pub fn accept(&mut self, sequence: u64) -> Result<(), BackendError> {
        if sequence != self.next {
            return Err(BackendError::new(
                BackendErrorCode::InvalidArgument,
                "remote frame sequence is out of order or replayed",
            ));
        }
        self.next = self.next.saturating_add(1);
        Ok(())
    }
}

struct RemoteInputState {
    enabled: bool,
    running: bool,
    starting: bool,
    port: u16,
    urls: Vec<String>,
    urls_stale: bool,
    ca_fingerprint_sha256: Option<String>,
    locale: String,
    pairing_pin: Option<SecretValue>,
    pin_deadline: Option<CredentialInstant>,
    pin_timer: Option<tokio::sync::watch::Sender<CredentialInstant>>,
    reconnect_tokens: Vec<([u8; 32], CredentialInstant)>,
    connections: HashMap<SessionId, RemoteConnectionState>,
    recoverable_sessions: VecDeque<(SessionId, SecretValue, std::time::Instant)>,
    pin_fails: HashMap<String, (u32, Option<std::time::Instant>)>,
    global_pin_fails: (u32, std::time::Instant),
    /// Wrong PINs since the current code was issued or last used successfully.
    total_pin_fails: u32,
}

struct RemoteConnectionState {
    insert_text: bool,
    stream: Option<RemoteStreamState>,
}

struct RemoteStreamState {
    session_id: SessionId,
    sequence: RemoteStreamSequence,
    finishing: bool,
}

pub struct RemoteInputService {
    runtime: Arc<dyn RemoteInputRuntimeAdapter>,
    events: Arc<Mutex<Option<BackendEventPublisher>>>,
    lifecycle: Arc<tokio::sync::Mutex<()>>,
    state: Arc<Mutex<RemoteInputState>>,
    task_spawner: Arc<Mutex<Arc<dyn TaskSpawner>>>,
}

impl RemoteInputService {
    pub fn new(
        runtime: Arc<dyn RemoteInputRuntimeAdapter>,
        port: u16,
        locale: impl Into<String>,
    ) -> Result<Self, BackendError> {
        validate_remote_port(port)?;
        let locale = locale.into();
        validate_remote_locale(&locale)?;
        Ok(Self {
            runtime,
            events: Arc::new(Mutex::new(None)),
            lifecycle: Arc::new(tokio::sync::Mutex::new(())),
            task_spawner: Arc::new(Mutex::new(Arc::new(TokioTaskSpawner))),
            state: Arc::new(Mutex::new(RemoteInputState {
                enabled: false,
                running: false,
                starting: false,
                port,
                urls: Vec::new(),
                urls_stale: false,
                ca_fingerprint_sha256: None,
                locale,
                pairing_pin: None,
                pin_deadline: None,
                pin_timer: None,
                reconnect_tokens: Vec::new(),
                connections: HashMap::new(),
                recoverable_sessions: VecDeque::new(),
                pin_fails: HashMap::new(),
                global_pin_fails: (0, std::time::Instant::now()),
                total_pin_fails: 0,
            })),
        })
    }

    fn event_publisher(&self) -> BackendEventPublisher {
        self.events
            .lock()
            .expect("remote input event publisher lock poisoned")
            .clone()
            .expect("remote input service must be attached to an OpenLessBackend before use")
    }

    async fn ensure_pairing_pin(&self) -> Result<SecretValue, BackendError> {
        let (pin, changed) = {
            let mut state = self.state.lock().expect("remote input state lock poisoned");
            let changed = refresh_expired_pin(&mut state, CredentialInstant::now());
            (state.pairing_pin.clone().expect("PIN initialized"), changed)
        };
        if changed {
            self.publish_status();
        }
        Ok(pin)
    }

    fn start_pin_timer(&self) {
        let mut changed = {
            let mut state = self.state.lock().expect("remote input state lock poisoned");
            let (sender, receiver) =
                tokio::sync::watch::channel(state.pin_deadline.expect("running server has a PIN"));
            state.pin_timer = Some(sender);
            receiver
        };
        // The timer must neither retain the service/backend nor outlive a stopped listener.
        let state = Arc::downgrade(&self.state);
        let events = Arc::downgrade(&self.events);
        let task = Box::pin(async move {
            loop {
                let deadline = *changed.borrow_and_update();
                tokio::select! {
                    result = changed.changed() => {
                        if result.is_err() { break; }
                    }
                    _ = tokio::time::sleep_until(deadline) => {
                        let Some(state) = state.upgrade() else { break };
                        let event = {
                            let mut state = state.lock().expect("remote input state lock poisoned");
                            if !state.running || changed.has_changed().is_err() { break; }
                            refresh_expired_pin(&mut state, CredentialInstant::now())
                                .then(|| runtime_event(&state))
                        };
                        if let (Some(event), Some(events)) = (event, events.upgrade()) {
                            if let Some(publisher) = events.lock().expect("remote event lock poisoned").clone() {
                                publisher.publish(None, BackendEventKind::RemoteInputStatusChanged(event));
                            }
                        }
                    }
                }
            }
        });
        self.task_spawner
            .lock()
            .expect("remote task spawner lock poisoned")
            .spawn(task);
    }

    async fn stop_server_and_sessions(&self) -> Result<(), BackendError> {
        let sessions = {
            let mut state = self.state.lock().expect("remote input state lock poisoned");
            let sessions = state
                .connections
                .values_mut()
                .filter_map(|connection| connection.stream.take().map(|stream| stream.session_id))
                .collect::<Vec<_>>();
            state.connections.clear();
            state.recoverable_sessions.clear();
            state.reconnect_tokens.clear();
            state.pin_timer = None;
            state.running = false;
            state.starting = false;
            state.urls.clear();
            state.urls_stale = false;
            state.ca_fingerprint_sha256 = None;
            sessions
        };
        let mut first_error = None;
        for session_id in sessions {
            if let Err(error) = self.runtime.cancel_audio_session(session_id).await {
                first_error.get_or_insert(error);
            }
        }
        if let Err(error) = self.runtime.stop_server().await {
            first_error.get_or_insert(error);
        }
        self.publish_status();
        match first_error {
            Some(error) => Err(public_remote_error(&error)),
            None => Ok(()),
        }
    }

    async fn start_server(&self, port: u16) -> Result<(), BackendError> {
        self.ensure_pairing_pin().await?;
        {
            let mut state = self.state.lock().expect("remote input state lock poisoned");
            state.starting = true;
            state.running = false;
            state.urls.clear();
            state.urls_stale = false;
            state.ca_fingerprint_sha256 = None;
        }
        self.publish_status();
        match self
            .runtime
            .start_server(RemoteInputServerConfig { port })
            .await
        {
            Ok(binding) => {
                let mut state = self.state.lock().expect("remote input state lock poisoned");
                state.starting = false;
                state.running = true;
                state.port = binding.port;
                state.urls = binding.urls;
                state.urls_stale = binding.urls_stale;
                state.ca_fingerprint_sha256 = binding.ca_fingerprint_sha256;
                drop(state);
                self.start_pin_timer();
                self.publish_status();
                Ok(())
            }
            Err(error) => {
                {
                    let mut state = self.state.lock().expect("remote input state lock poisoned");
                    state.starting = false;
                    state.running = false;
                    state.urls.clear();
                    state.urls_stale = false;
                    state.ca_fingerprint_sha256 = None;
                }
                let public = public_remote_error(&error);
                self.event_publisher().publish(
                    None,
                    BackendEventKind::RemoteInputFailed(RemoteInputErrorEvent {
                        reason: public.message.clone(),
                        port,
                    }),
                );
                Err(public)
            }
        }
    }

    fn publish_status(&self) {
        let state = self.state.lock().expect("remote input state lock poisoned");
        self.event_publisher().publish(
            None,
            BackendEventKind::RemoteInputStatusChanged(runtime_event(&state)),
        );
    }

    async fn configure_inner(&self, config: RemoteInputConfig) -> Result<(), BackendError> {
        validate_remote_port(config.port)?;
        let _lifecycle = self.lifecycle.lock().await;
        let (was_running, old_port, old_enabled) = {
            let state = self.state.lock().expect("remote input state lock poisoned");
            (state.running, state.port, state.enabled)
        };
        if old_enabled == config.enabled
            && old_port == config.port
            && (!config.enabled || was_running)
        {
            return Ok(());
        }
        {
            let mut state = self.state.lock().expect("remote input state lock poisoned");
            state.enabled = config.enabled;
            state.port = config.port;
        }
        if was_running {
            self.stop_server_and_sessions().await?;
        }
        if config.enabled {
            self.start_server(config.port).await
        } else {
            self.publish_status();
            Ok(())
        }
    }

    async fn regenerate_pairing_pin_inner(&self) -> Result<(), BackendError> {
        let _lifecycle = self.lifecycle.lock().await;
        let (restart, port) = {
            let mut state = self.state.lock().expect("remote input state lock poisoned");
            replace_pairing_pin(&mut state, CredentialInstant::now());
            state.reconnect_tokens.clear();
            clear_pin_lockouts(&mut state);
            (state.running && state.enabled, state.port)
        };
        if restart {
            self.stop_server_and_sessions().await?;
            self.start_server(port).await?;
        }
        self.publish_status();
        Ok(())
    }

    async fn authenticate_inner(
        &self,
        connection_id: SessionId,
        peer: String,
        credential: RemoteInputCredential,
    ) -> Result<RemoteInputAuthentication, BackendError> {
        let _lifecycle = self.lifecycle.lock().await;
        let mut state = self.state.lock().expect("remote input state lock poisoned");
        if !state.running {
            return Err(BackendError::new(
                BackendErrorCode::InvalidState,
                "remote input server is not running",
            ));
        }
        let credential_now = CredentialInstant::now();
        // Expiration is enforced at admission even after system sleep or a delayed timer.
        if refresh_expired_pin(&mut state, credential_now) {
            self.event_publisher().publish(
                None,
                BackendEventKind::RemoteInputStatusChanged(runtime_event(&state)),
            );
        }
        state
            .reconnect_tokens
            .retain(|(_, deadline)| *deadline > credential_now);
        let is_pin = matches!(&credential, RemoteInputCredential::PairingPin(_));
        let now = std::time::Instant::now();
        // Cumulative PIN failure budget (#1431) locks PIN admission until explicit user refresh/revoke.
        if is_pin && state.total_pin_fails >= PIN_MAX_TOTAL_FAILS {
            return Ok(authentication_result(RemoteAuthResult::Locked));
        }
        if now.duration_since(state.global_pin_fails.1).as_secs() >= PIN_GLOBAL_WINDOW_SECS {
            state.global_pin_fails = (0, now);
        }
        if state.global_pin_fails.0 >= PIN_GLOBAL_MAX_FAILS {
            return Ok(authentication_result(RemoteAuthResult::Locked));
        }
        if let Some((_, Some(until))) = state.pin_fails.get(&peer) {
            if now < *until {
                return Ok(authentication_result(RemoteAuthResult::Locked));
            }
            state.pin_fails.remove(&peer);
        }
        let credential_ok = match &credential {
            RemoteInputCredential::PairingPin(candidate) => constant_time_eq(
                candidate.expose_secret().as_bytes(),
                state
                    .pairing_pin
                    .as_ref()
                    .expect("PIN initialized")
                    .expose_secret()
                    .as_bytes(),
            ),
            RemoteInputCredential::ReconnectToken(token) => {
                let digest: [u8; 32] = Sha256::digest(token.expose_secret().as_bytes()).into();
                token.expose_secret().len() == 64
                    && state
                        .reconnect_tokens
                        .iter()
                        .fold(false, |matched, (expected, _)| {
                            matched | constant_time_eq(&digest, expected)
                        })
            }
        };
        if credential_ok {
            if state.connections.contains_key(&connection_id) {
                return Err(BackendError::new(
                    BackendErrorCode::InvalidState,
                    "connection is already authenticated",
                ));
            }
            let reconnect_token = if is_pin {
                if state.reconnect_tokens.len() >= RECONNECT_TOKEN_CAP {
                    return Err(BackendError::new(
                        BackendErrorCode::Busy,
                        "remote pairing capacity reached",
                    ));
                }
                let mut bytes = [0u8; 32];
                getrandom::fill(&mut bytes).map_err(|_| {
                    BackendError::new(
                        BackendErrorCode::Platform,
                        "remote credential generation failed",
                    )
                })?;
                let token = SecretValue::new(hex::encode(bytes));
                state.reconnect_tokens.push((
                    Sha256::digest(token.expose_secret().as_bytes()).into(),
                    credential_now + RECONNECT_TOKEN_TTL,
                ));
                // Compare, authorize and consume under one lock: a PIN admits only one phone.
                replace_pairing_pin(&mut state, credential_now);
                state.total_pin_fails = 0;
                state.pin_fails.remove(&peer);
                state.global_pin_fails.0 = 0;
                Some(token)
            } else {
                None
            };
            state.connections.insert(
                connection_id,
                RemoteConnectionState {
                    insert_text: true,
                    stream: None,
                },
            );
            drop(state);
            self.publish_status();
            return Ok(RemoteInputAuthentication {
                result: RemoteAuthResult::Ok,
                reconnect_token,
            });
        }
        state.global_pin_fails.0 = state.global_pin_fails.0.saturating_add(1);
        if is_pin {
            state.total_pin_fails = state.total_pin_fails.saturating_add(1);
            if state.total_pin_fails >= PIN_MAX_TOTAL_FAILS {
                log::warn!(
                    "[remote-input] pairing locked after {PIN_MAX_TOTAL_FAILS} wrong PINs; refresh or revoke pairings to unlock"
                );
                return Ok(authentication_result(RemoteAuthResult::Locked));
            }
        }
        if state.global_pin_fails.0 >= PIN_GLOBAL_MAX_FAILS {
            return Ok(authentication_result(RemoteAuthResult::Locked));
        }
        if state.pin_fails.len() >= PIN_FAILS_MAX_ENTRIES {
            state
                .pin_fails
                .retain(|_, (_, until)| until.is_some_and(|until| until > now));
        }
        let failure = state.pin_fails.entry(peer).or_insert((0, None));
        failure.0 = failure.0.saturating_add(1);
        if failure.0 >= PIN_MAX_FAILS {
            failure.1 = Some(now + std::time::Duration::from_secs(PIN_LOCK_SECS));
        }
        drop(state);
        Ok(authentication_result(RemoteAuthResult::BadPin))
    }

    async fn disconnect_inner(&self, connection_id: SessionId) -> Result<(), BackendError> {
        let _lifecycle = self.lifecycle.lock().await;
        let session_id = self
            .state
            .lock()
            .expect("remote input state lock poisoned")
            .connections
            .remove(&connection_id)
            .and_then(|connection| connection.stream.map(|stream| stream.session_id));
        if let Some(session_id) = session_id {
            self.runtime
                .cancel_audio_session(session_id)
                .await
                .map_err(|error| public_remote_error(&error))?;
        }
        self.publish_status();
        Ok(())
    }

    async fn start_stream_inner(
        &self,
        connection_id: SessionId,
    ) -> Result<SessionId, BackendError> {
        let _lifecycle = self.lifecycle.lock().await;
        {
            let state = self.state.lock().expect("remote input state lock poisoned");
            match state.connections.get(&connection_id) {
                Some(RemoteConnectionState { stream: None, .. }) if state.running => {}
                Some(RemoteConnectionState {
                    stream: Some(_), ..
                }) => {
                    return Err(BackendError::new(
                        BackendErrorCode::Busy,
                        "remote input connection already has an active stream",
                    ));
                }
                _ => {
                    return Err(BackendError::new(
                        BackendErrorCode::Cancelled,
                        "remote input connection is no longer active",
                    ));
                }
            }
        }
        let insert_text = self
            .state
            .lock()
            .expect("remote input state lock poisoned")
            .connections
            .get(&connection_id)
            .map(|connection| connection.insert_text)
            .ok_or_else(|| {
                BackendError::new(
                    BackendErrorCode::Cancelled,
                    "remote input connection is no longer active",
                )
            })?;
        let session_id = self
            .runtime
            .start_audio_session(insert_text)
            .await
            .map_err(|error| public_remote_error(&error))?;
        let accepted = {
            let mut state = self.state.lock().expect("remote input state lock poisoned");
            let running = state.running;
            match state.connections.get_mut(&connection_id) {
                Some(connection) if connection.stream.is_none() && running => {
                    connection.stream = Some(RemoteStreamState {
                        session_id,
                        sequence: RemoteStreamSequence::new(session_id),
                        finishing: false,
                    });
                    let now = std::time::Instant::now();
                    state
                        .recoverable_sessions
                        .retain(|(_, _, created)| now.duration_since(*created) < RECOVERY_TTL);
                    state.recoverable_sessions.push_back((
                        session_id,
                        SecretValue::new(uuid::Uuid::new_v4().to_string()),
                        now,
                    ));
                    while state.recoverable_sessions.len() > RECOVERY_SESSION_CAP {
                        state.recoverable_sessions.pop_front();
                    }
                    true
                }
                _ => false,
            }
        };
        if !accepted {
            let _ = self.runtime.cancel_audio_session(session_id).await;
            return Err(BackendError::new(
                BackendErrorCode::Cancelled,
                "remote input connection closed while the stream was starting",
            ));
        }
        self.publish_status();
        Ok(session_id)
    }

    async fn feed_pcm_inner(
        &self,
        connection_id: SessionId,
        session_id: SessionId,
        sequence: u64,
        pcm_s16le: Vec<u8>,
    ) -> Result<(), BackendError> {
        validate_remote_pcm(&pcm_s16le)?;
        let _lifecycle = self.lifecycle.lock().await;
        {
            let mut state = self.state.lock().expect("remote input state lock poisoned");
            let stream = ensure_remote_stream_mut(&mut state, connection_id, session_id)?;
            if stream.finishing {
                return Err(BackendError::new(
                    BackendErrorCode::Cancelled,
                    "remote audio stream is already finalizing",
                ));
            }
            stream.sequence.accept(sequence)?;
        }
        self.runtime
            .feed_audio(session_id, pcm_s16le)
            .await
            .map_err(|error| public_remote_error(&error))
    }

    async fn finish_stream_inner(
        &self,
        connection_id: SessionId,
        session_id: SessionId,
        cancel: bool,
    ) -> Result<(), BackendError> {
        {
            let _lifecycle = self.lifecycle.lock().await;
            let mut state = self.state.lock().expect("remote input state lock poisoned");
            let stream = ensure_remote_stream_mut(&mut state, connection_id, session_id)?;
            if cancel {
                state.connections.get_mut(&connection_id).unwrap().stream = None;
                state
                    .recoverable_sessions
                    .retain(|(id, _, _)| *id != session_id);
            } else {
                if stream.finishing {
                    return Err(BackendError::new(
                        BackendErrorCode::Busy,
                        "remote audio stream is already finalizing",
                    ));
                }
                stream.finishing = true;
            }
        }
        let result = if cancel {
            self.runtime.cancel_audio_session(session_id).await
        } else {
            self.runtime.stop_audio_session(session_id).await
        };
        if !cancel {
            let mut state = self.state.lock().expect("remote input state lock poisoned");
            let connection = state.connections.get_mut(&connection_id);
            match connection {
                Some(connection)
                    if connection
                        .stream
                        .as_ref()
                        .is_some_and(|stream| stream.session_id == session_id) =>
                {
                    connection.stream = None;
                }
                _ => {
                    return Err(BackendError::new(
                        BackendErrorCode::Cancelled,
                        "remote audio stream was cancelled during finalization",
                    ));
                }
            }
        }
        self.publish_status();
        result.map_err(|error| public_remote_error(&error))
    }
}

impl RemoteInputApi for RemoteInputService {
    fn bind_task_spawner(&self, spawner: Arc<dyn TaskSpawner>) {
        *self
            .task_spawner
            .lock()
            .expect("remote task spawner lock poisoned") = spawner;
    }

    fn bind_event_publisher(&self, publisher: BackendEventPublisher) {
        *self
            .events
            .lock()
            .expect("remote input event publisher lock poisoned") = Some(publisher);
    }

    fn status(&self) -> Result<RemoteInputStatus, BackendError> {
        let state = self.state.lock().expect("remote input state lock poisoned");
        Ok(RemoteInputStatus {
            enabled: state.enabled,
            running: state.running,
            starting: state.starting,
            port: state.port,
            urls: state.urls.clone(),
            urls_stale: state.urls_stale,
            ca_fingerprint_sha256: state.ca_fingerprint_sha256.clone(),
            locale: state.locale.clone(),
            connection_count: state.connections.len(),
            active_session_id: state
                .connections
                .values()
                .find_map(|connection| connection.stream.as_ref().map(|stream| stream.session_id)),
        })
    }

    fn read_pairing_pin(&self) -> BoxFuture<'static, Result<SecretValue, BackendError>> {
        let service = self.clone();
        Box::pin(async move { service.ensure_pairing_pin().await })
    }

    fn regenerate_pairing_pin(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        let service = self.clone();
        Box::pin(async move { service.regenerate_pairing_pin_inner().await })
    }

    fn rotate_pairing_pin(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        let service = self.clone();
        Box::pin(async move {
            {
                let mut state = service
                    .state
                    .lock()
                    .expect("remote input state lock poisoned");
                replace_pairing_pin(&mut state, CredentialInstant::now());
                clear_pin_lockouts(&mut state);
            }
            service.publish_status();
            Ok(())
        })
    }

    fn authenticate_connection(
        &self,
        connection_id: SessionId,
        peer: String,
        credential: RemoteInputCredential,
    ) -> BoxFuture<'static, Result<RemoteInputAuthentication, BackendError>> {
        let service = self.clone();
        Box::pin(async move {
            service
                .authenticate_inner(connection_id, peer, credential)
                .await
        })
    }

    fn set_locale(&self, locale: String) -> BoxFuture<'static, Result<(), BackendError>> {
        let service = self.clone();
        Box::pin(async move {
            validate_remote_locale(&locale)?;
            let _lifecycle = service.lifecycle.lock().await;
            {
                let mut state = service
                    .state
                    .lock()
                    .expect("remote input state lock poisoned");
                if state.locale == locale {
                    return Ok(());
                }
                state.locale = locale;
            }
            service.publish_status();
            Ok(())
        })
    }

    fn list_local_ips(&self) -> BoxFuture<'static, Result<Vec<String>, BackendError>> {
        self.runtime.list_local_ips()
    }

    fn configure(&self, config: RemoteInputConfig) -> BoxFuture<'static, Result<(), BackendError>> {
        let service = self.clone();
        Box::pin(async move { service.configure_inner(config).await })
    }

    fn authenticate(
        &self,
        connection_id: SessionId,
        peer: String,
        pin: SecretValue,
    ) -> BoxFuture<'static, Result<RemoteAuthResult, BackendError>> {
        let service = self.clone();
        Box::pin(async move {
            service
                .authenticate_inner(connection_id, peer, RemoteInputCredential::PairingPin(pin))
                .await
                .map(|authentication| authentication.result)
        })
    }

    fn disconnect(&self, connection_id: SessionId) -> BoxFuture<'static, Result<(), BackendError>> {
        let service = self.clone();
        Box::pin(async move { service.disconnect_inner(connection_id).await })
    }

    fn recover_stream(
        &self,
        connection_id: SessionId,
        session_id: SessionId,
        recovery_key: SecretValue,
    ) -> BoxFuture<'static, Result<RemoteInputRecovery, BackendError>> {
        let service = self.clone();
        Box::pin(async move {
            let allowed = |state: &RemoteInputState| {
                state.running
                    && state.connections.contains_key(&connection_id)
                    && state.recoverable_sessions.iter().any(|(id, key, created)| {
                        *id == session_id
                            && created.elapsed() < RECOVERY_TTL
                            && constant_time_eq(
                                key.expose_secret().as_bytes(),
                                recovery_key.expose_secret().as_bytes(),
                            )
                    })
            };
            let was_pending = {
                let state = service
                    .state
                    .lock()
                    .expect("remote input state lock poisoned");
                if !allowed(&state) {
                    return Ok(RemoteInputRecovery::Unavailable);
                }
                state.connections.values().any(|connection| {
                    connection
                        .stream
                        .as_ref()
                        .is_some_and(|stream| stream.session_id == session_id)
                })
            };
            let history = service.runtime.read_audio_history(session_id).await?;
            let state = service
                .state
                .lock()
                .expect("remote input state lock poisoned");
            if !allowed(&state) {
                return Ok(RemoteInputRecovery::Unavailable);
            }
            if let Some(entry) = history {
                let text = if entry.final_text.trim().is_empty() {
                    entry.raw_transcript
                } else {
                    entry.final_text
                };
                return Ok(if text.trim().is_empty() {
                    RemoteInputRecovery::Failed {
                        has_audio_recording: entry.has_audio_recording == Some(true),
                    }
                } else {
                    RemoteInputRecovery::Completed { text }
                });
            }
            Ok(
                if was_pending
                    || state.connections.values().any(|connection| {
                        connection
                            .stream
                            .as_ref()
                            .is_some_and(|stream| stream.session_id == session_id)
                    })
                {
                    RemoteInputRecovery::Pending
                } else {
                    RemoteInputRecovery::Unavailable
                },
            )
        })
    }

    fn recovery_key(
        &self,
        connection_id: SessionId,
        session_id: SessionId,
    ) -> Result<SecretValue, BackendError> {
        let state = self.state.lock().expect("remote input state lock poisoned");
        let owns_stream = state.running
            && state
                .connections
                .get(&connection_id)
                .and_then(|connection| connection.stream.as_ref())
                .is_some_and(|stream| stream.session_id == session_id);
        if owns_stream {
            if let Some((_, key, _)) = state
                .recoverable_sessions
                .iter()
                .find(|(id, _, _)| *id == session_id)
            {
                return Ok(key.clone());
            }
        }
        Err(BackendError::new(
            BackendErrorCode::Cancelled,
            "remote recovery is unavailable",
        ))
    }

    fn start_stream(
        &self,
        connection_id: SessionId,
    ) -> BoxFuture<'static, Result<SessionId, BackendError>> {
        let service = self.clone();
        Box::pin(async move { service.start_stream_inner(connection_id).await })
    }

    fn feed_pcm(
        &self,
        connection_id: SessionId,
        session_id: SessionId,
        sequence: u64,
        pcm_s16le: Vec<u8>,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let service = self.clone();
        Box::pin(async move {
            service
                .feed_pcm_inner(connection_id, session_id, sequence, pcm_s16le)
                .await
        })
    }

    fn set_insert(
        &self,
        connection_id: SessionId,
        insert_text: bool,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let state = Arc::clone(&self.state);
        Box::pin(async move {
            let mut state = state.lock().expect("remote input state lock poisoned");
            let connection = state.connections.get_mut(&connection_id).ok_or_else(|| {
                BackendError::new(
                    BackendErrorCode::Cancelled,
                    "remote input connection is no longer active",
                )
            })?;
            if connection.stream.is_some() {
                return Err(BackendError::new(
                    BackendErrorCode::Busy,
                    "remote insert preference cannot change during an active stream",
                ));
            }
            connection.insert_text = insert_text;
            Ok(())
        })
    }

    fn stop_stream(
        &self,
        connection_id: SessionId,
        session_id: SessionId,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let service = self.clone();
        Box::pin(async move {
            service
                .finish_stream_inner(connection_id, session_id, false)
                .await
        })
    }

    fn cancel_stream(
        &self,
        connection_id: SessionId,
        session_id: SessionId,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let service = self.clone();
        Box::pin(async move {
            service
                .finish_stream_inner(connection_id, session_id, true)
                .await
        })
    }
}

impl Clone for RemoteInputService {
    fn clone(&self) -> Self {
        Self {
            runtime: Arc::clone(&self.runtime),
            events: Arc::clone(&self.events),
            lifecycle: Arc::clone(&self.lifecycle),
            state: Arc::clone(&self.state),
            task_spawner: Arc::clone(&self.task_spawner),
        }
    }
}

fn ensure_remote_stream_mut(
    state: &mut RemoteInputState,
    connection_id: SessionId,
    session_id: SessionId,
) -> Result<&mut RemoteStreamState, BackendError> {
    if !state.running {
        return Err(BackendError::new(
            BackendErrorCode::Cancelled,
            "remote input stream is no longer active",
        ));
    }
    state
        .connections
        .get_mut(&connection_id)
        .and_then(|connection| connection.stream.as_mut())
        .filter(|stream| stream.session_id == session_id)
        .ok_or_else(|| {
            BackendError::new(
                BackendErrorCode::Cancelled,
                "remote input stream is no longer active",
            )
        })
}

fn validate_remote_port(port: u16) -> Result<(), BackendError> {
    if port == 0 {
        return Err(BackendError::new(
            BackendErrorCode::InvalidArgument,
            "remote input port must be between 1 and 65535",
        ));
    }
    Ok(())
}

fn validate_remote_pcm(pcm_s16le: &[u8]) -> Result<(), BackendError> {
    if pcm_s16le.len() < 2
        || !pcm_s16le.len().is_multiple_of(2)
        || pcm_s16le.len() > REMOTE_INPUT_MAX_PCM_FRAME_BYTES
    {
        return Err(BackendError::new(
            BackendErrorCode::InvalidArgument,
            "remote PCM frame must be non-empty signed Int16LE and at most 65536 bytes",
        ));
    }
    Ok(())
}

fn validate_remote_locale(locale: &str) -> Result<(), BackendError> {
    if !SUPPORTED_LOCALES.contains(&locale) {
        return Err(BackendError::new(
            BackendErrorCode::InvalidArgument,
            format!("unsupported remote input locale: {locale}"),
        ));
    }
    Ok(())
}

fn authentication_result(result: RemoteAuthResult) -> RemoteInputAuthentication {
    RemoteInputAuthentication {
        result,
        reconnect_token: None,
    }
}

fn runtime_event(state: &RemoteInputState) -> RemoteInputRuntimeEvent {
    RemoteInputRuntimeEvent {
        running: state.running,
        port: state.running.then_some(state.port),
        urls: state.urls.clone(),
    }
}

fn clear_pin_lockouts(state: &mut RemoteInputState) {
    state.total_pin_fails = 0;
    state.pin_fails.clear();
    state.global_pin_fails = (0, std::time::Instant::now());
}

fn refresh_expired_pin(state: &mut RemoteInputState, now: CredentialInstant) -> bool {
    if state.pin_deadline.is_none_or(|deadline| deadline <= now) {
        replace_pairing_pin(state, now);
        true
    } else {
        false
    }
}

fn replace_pairing_pin(state: &mut RemoteInputState, now: CredentialInstant) {
    let pin = loop {
        let pin = generate_pairing_pin();
        if state
            .pairing_pin
            .as_ref()
            .is_none_or(|previous| previous.expose_secret() != pin)
        {
            break pin;
        }
    };
    state.pairing_pin = Some(SecretValue::new(pin));
    let deadline = now + PAIRING_PIN_TTL;
    state.pin_deadline = Some(deadline);
    if let Some(timer) = &state.pin_timer {
        timer.send_replace(deadline);
    }
}

fn generate_pairing_pin() -> String {
    const LIMIT: u32 = u32::MAX - (u32::MAX % 1_000_000);
    loop {
        let bytes = uuid::Uuid::new_v4().into_bytes();
        let value = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
        if value < LIMIT {
            return format!("{:06}", value % 1_000_000);
        }
    }
}

fn public_remote_error(error: &BackendError) -> BackendError {
    let message = if error.message == "port-in-use" {
        "port-in-use"
    } else {
        match error.code {
            BackendErrorCode::PermissionDenied => "remote input permission denied",
            BackendErrorCode::Unsupported => "remote input is unsupported by this host",
            BackendErrorCode::Cancelled => "remote input operation was cancelled",
            _ => "remote input operation failed",
        }
    };
    BackendError::new(error.code, message).retryable(error.retryable)
}

#[cfg(test)]
mod protocol_tests {
    use super::*;

    #[test]
    fn pairing_validation_and_comparison_are_constant_time_safe() {
        assert!(validate_pairing_pin("123456"));
        assert!(!validate_pairing_pin("12345"));
        assert!(!validate_pairing_pin("12345x"));
        assert!(constant_time_eq(b"123456", b"123456"));
        assert!(!constant_time_eq(b"123456", b"123457"));
        assert!(!constant_time_eq(b"123456", b"123"));
    }

    #[test]
    fn sequence_guard_rejects_replay_and_out_of_order_frames() {
        let mut guard = RemoteStreamSequence::new(SessionId::new());
        assert!(guard.accept(0).is_ok());
        assert!(guard.accept(0).is_err());
        assert!(guard.accept(2).is_err());
        assert!(guard.accept(1).is_ok());
    }

    #[tokio::test]
    async fn exhausted_pin_budget_locks_pairing_until_the_code_is_regenerated() {
        let service = RemoteInputService::new(
            Arc::new(crate::testing::RecordingRemoteInputRuntime::default()),
            8443,
            "zh-CN",
        )
        .unwrap();
        service.bind_event_publisher(BackendEventPublisher::new(Arc::new(
            crate::events::EventBus::new(16),
        )));
        let pin = SecretValue::new("123456");
        {
            let mut state = service.state.lock().unwrap();
            state.running = true;
            state.pairing_pin = Some(pin.clone());
            state.pin_deadline = Some(CredentialInstant::now() + PAIRING_PIN_TTL);
            // The windowed limits cap real attempts at 20/min; start one short of the budget.
            state.total_pin_fails = PIN_MAX_TOTAL_FAILS - 1;
        }
        let peer = || "192.168.1.20".to_string();
        assert_eq!(
            service
                .authenticate_inner(
                    SessionId::new(),
                    peer(),
                    RemoteInputCredential::PairingPin(SecretValue::new("000000")),
                )
                .await
                .unwrap()
                .result,
            RemoteAuthResult::Locked
        );
        assert_eq!(
            service
                .authenticate_inner(
                    SessionId::new(),
                    peer(),
                    RemoteInputCredential::PairingPin(pin.clone()),
                )
                .await
                .unwrap()
                .result,
            RemoteAuthResult::Locked,
            "the correct PIN must not unlock an exhausted pairing code"
        );

        service.regenerate_pairing_pin_inner().await.unwrap();
        let fresh = service.state.lock().unwrap().pairing_pin.clone().unwrap();
        assert_eq!(
            service
                .authenticate_inner(
                    SessionId::new(),
                    peer(),
                    RemoteInputCredential::PairingPin(fresh),
                )
                .await
                .unwrap()
                .result,
            RemoteAuthResult::Ok
        );
    }

    #[tokio::test(start_paused = true)]
    async fn exhausted_pin_budget_survives_timed_refresh_allows_reconnect_and_unlocks_on_manual_rotate(
    ) {
        let service = RemoteInputService::new(
            Arc::new(crate::testing::RecordingRemoteInputRuntime::default()),
            8443,
            "zh-CN",
        )
        .unwrap();
        service.bind_event_publisher(BackendEventPublisher::new(Arc::new(
            crate::events::EventBus::new(16),
        )));
        service
            .configure(RemoteInputConfig {
                enabled: true,
                port: 8443,
            })
            .await
            .unwrap();

        let first_pin = service.read_pairing_pin().await.unwrap();
        let paired = service
            .authenticate_inner(
                SessionId::new(),
                "192.168.1.10".into(),
                RemoteInputCredential::PairingPin(first_pin),
            )
            .await
            .unwrap();
        assert_eq!(paired.result, RemoteAuthResult::Ok);
        let reconnect_token = paired
            .reconnect_token
            .expect("pairing issues a reconnect token");

        // Simulate 99 prior wrong PIN attempts and trigger the 100th lockout.
        service.state.lock().unwrap().total_pin_fails = PIN_MAX_TOTAL_FAILS - 1;
        assert_eq!(
            service
                .authenticate_inner(
                    SessionId::new(),
                    "192.168.1.20".into(),
                    RemoteInputCredential::PairingPin(SecretValue::new("000000")),
                )
                .await
                .unwrap()
                .result,
            RemoteAuthResult::Locked
        );

        // Advance past the 10-minute auto-refresh window: PIN rotates, but lockout stays enforced.
        tokio::time::advance(PAIRING_PIN_TTL + std::time::Duration::from_secs(1)).await;
        let auto_rotated_pin = service.read_pairing_pin().await.unwrap();
        assert_eq!(
            service
                .authenticate_inner(
                    SessionId::new(),
                    "192.168.1.21".into(),
                    RemoteInputCredential::PairingPin(auto_rotated_pin.clone()),
                )
                .await
                .unwrap()
                .result,
            RemoteAuthResult::Locked,
            "unattended 10-minute auto-refresh must not grant fresh PIN guesses while locked"
        );

        // Already-paired phones can still reconnect with their 256-bit token, without resetting PIN lockout.
        assert_eq!(
            service
                .authenticate_inner(
                    SessionId::new(),
                    "192.168.1.10".into(),
                    RemoteInputCredential::ReconnectToken(reconnect_token.clone()),
                )
                .await
                .unwrap()
                .result,
            RemoteAuthResult::Ok
        );
        assert_eq!(
            service
                .authenticate_inner(
                    SessionId::new(),
                    "192.168.1.22".into(),
                    RemoteInputCredential::PairingPin(auto_rotated_pin),
                )
                .await
                .unwrap()
                .result,
            RemoteAuthResult::Locked,
            "token reconnection must not clear an exhausted PIN lockout"
        );

        // Manual refresh on the PC unlocks PIN pairing while preserving paired connections & tokens.
        service.rotate_pairing_pin().await.unwrap();
        let manual_pin = service.read_pairing_pin().await.unwrap();
        assert_eq!(
            service
                .authenticate_inner(
                    SessionId::new(),
                    "192.168.1.23".into(),
                    RemoteInputCredential::PairingPin(manual_pin),
                )
                .await
                .unwrap()
                .result,
            RemoteAuthResult::Ok
        );
        assert_eq!(service.status().unwrap().connection_count, 3);
        assert_eq!(
            service
                .authenticate_inner(
                    SessionId::new(),
                    "192.168.1.10".into(),
                    RemoteInputCredential::ReconnectToken(reconnect_token),
                )
                .await
                .unwrap()
                .result,
            RemoteAuthResult::Ok
        );
    }

    #[tokio::test]
    async fn token_reconnect_does_not_reset_pin_rate_limits() {
        let service = RemoteInputService::new(
            Arc::new(crate::testing::RecordingRemoteInputRuntime::default()),
            8443,
            "zh-CN",
        )
        .unwrap();
        service.bind_event_publisher(BackendEventPublisher::new(Arc::new(
            crate::events::EventBus::new(32),
        )));
        service
            .configure(RemoteInputConfig {
                enabled: true,
                port: 8443,
            })
            .await
            .unwrap();

        let pin = service.read_pairing_pin().await.unwrap();
        let paired = service
            .authenticate_inner(
                SessionId::new(),
                "192.168.1.10".into(),
                RemoteInputCredential::PairingPin(pin),
            )
            .await
            .unwrap();
        let reconnect_token = paired.reconnect_token.expect("reconnect token issued");

        // Accumulate PIN_MAX_FAILS - 1 wrong PINs on the same peer.
        for _ in 0..(PIN_MAX_FAILS - 1) {
            assert_eq!(
                service
                    .authenticate_inner(
                        SessionId::new(),
                        "192.168.1.10".into(),
                        RemoteInputCredential::PairingPin(SecretValue::new("000000")),
                    )
                    .await
                    .unwrap()
                    .result,
                RemoteAuthResult::BadPin
            );
        }

        // Valid token reconnect from the same peer must succeed without resetting pin_fails or global_pin_fails.
        assert_eq!(
            service
                .authenticate_inner(
                    SessionId::new(),
                    "192.168.1.10".into(),
                    RemoteInputCredential::ReconnectToken(reconnect_token.clone()),
                )
                .await
                .unwrap()
                .result,
            RemoteAuthResult::Ok
        );
        {
            let state = service.state.lock().unwrap();
            assert_eq!(
                state.pin_fails.get("192.168.1.10").map(|(c, _)| *c),
                Some(PIN_MAX_FAILS - 1)
            );
            assert_eq!(state.global_pin_fails.0, PIN_MAX_FAILS - 1);
        }

        // One more wrong PIN hits the per-peer lockout, locking subsequent attempts from that peer.
        assert_eq!(
            service
                .authenticate_inner(
                    SessionId::new(),
                    "192.168.1.10".into(),
                    RemoteInputCredential::PairingPin(SecretValue::new("000000")),
                )
                .await
                .unwrap()
                .result,
            RemoteAuthResult::BadPin
        );
        let current_pin = service.read_pairing_pin().await.unwrap();
        assert_eq!(
            service
                .authenticate_inner(
                    SessionId::new(),
                    "192.168.1.10".into(),
                    RemoteInputCredential::PairingPin(current_pin),
                )
                .await
                .unwrap()
                .result,
            RemoteAuthResult::Locked
        );

        // Global counter also survives token reconnect from another peer.
        service.state.lock().unwrap().global_pin_fails.0 = PIN_GLOBAL_MAX_FAILS - 1;
        assert_eq!(
            service
                .authenticate_inner(
                    SessionId::new(),
                    "192.168.1.11".into(),
                    RemoteInputCredential::ReconnectToken(reconnect_token),
                )
                .await
                .unwrap()
                .result,
            RemoteAuthResult::Ok
        );
        assert_eq!(
            service.state.lock().unwrap().global_pin_fails.0,
            PIN_GLOBAL_MAX_FAILS - 1
        );
        assert_eq!(
            service
                .authenticate_inner(
                    SessionId::new(),
                    "192.168.1.12".into(),
                    RemoteInputCredential::PairingPin(SecretValue::new("000000")),
                )
                .await
                .unwrap()
                .result,
            RemoteAuthResult::Locked
        );
    }

    #[tokio::test]
    async fn pin_refresh_timer_exits_on_disable_and_service_drop() {
        struct TrackingSpawner {
            handles: Mutex<Vec<tokio::task::JoinHandle<()>>>,
        }
        impl TaskSpawner for TrackingSpawner {
            fn spawn(&self, task: BoxFuture<'static, ()>) {
                self.handles.lock().unwrap().push(tokio::spawn(task));
            }
        }

        let spawner = Arc::new(TrackingSpawner {
            handles: Mutex::new(Vec::new()),
        });
        let service = RemoteInputService::new(
            Arc::new(crate::testing::RecordingRemoteInputRuntime::default()),
            8443,
            "zh-CN",
        )
        .unwrap();
        service.bind_event_publisher(BackendEventPublisher::new(Arc::new(
            crate::events::EventBus::new(16),
        )));
        service.bind_task_spawner(spawner.clone());

        // Case 1: configure(enabled: false) stops the timer task cleanly.
        service
            .configure(RemoteInputConfig {
                enabled: true,
                port: 8443,
            })
            .await
            .unwrap();
        let first_timer = spawner
            .handles
            .lock()
            .unwrap()
            .pop()
            .expect("timer spawned on start");
        assert!(!first_timer.is_finished());

        service
            .configure(RemoteInputConfig {
                enabled: false,
                port: 8443,
            })
            .await
            .unwrap();
        tokio::time::timeout(std::time::Duration::from_secs(1), first_timer)
            .await
            .expect("timer must exit promptly when disabled")
            .unwrap();

        // Case 2: dropping the service stops the timer task without retaining strong refs.
        service
            .configure(RemoteInputConfig {
                enabled: true,
                port: 8443,
            })
            .await
            .unwrap();
        let second_timer = spawner
            .handles
            .lock()
            .unwrap()
            .pop()
            .expect("timer spawned on restart");
        assert!(!second_timer.is_finished());

        drop(service);
        tokio::time::timeout(std::time::Duration::from_secs(1), second_timer)
            .await
            .expect("timer must exit promptly when service is dropped")
            .unwrap();
    }
}
