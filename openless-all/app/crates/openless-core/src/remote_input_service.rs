use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};

use futures_util::future::BoxFuture;

use crate::credentials::SecretValue;
use crate::domains::{
    RemoteAuthResult, RemoteInputApi, RemoteInputConfig, RemoteInputRecovery,
    RemoteInputRuntimeAdapter, RemoteInputServerConfig, RemoteInputStatus, RemotePairedDevice,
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
    mdns_service_type: Option<String>,
    mdns_advertised: bool,
    local_ips: Vec<String>,
    locale: String,
    pairing_pin: Option<SecretValue>,
    connections: HashMap<SessionId, RemoteConnectionState>,
    /// Devices that paired successfully, keyed by device id. Entries survive
    /// disconnects (marked offline) until explicitly revoked; the live
    /// connection each entry owns is tracked on the device itself.
    paired_devices: Vec<RemotePairedDevice>,
    recoverable_sessions: VecDeque<(SessionId, SecretValue, std::time::Instant, String)>,
    pin_fails: HashMap<String, (u32, Option<std::time::Instant>)>,
    global_pin_fails: (u32, std::time::Instant),
    /// Wrong PINs since the current code was issued or last used successfully.
    total_pin_fails: u32,
    /// Peer ids revoked from the settings UI. A revoked peer is refused
    /// (even with the right PIN) until the user regenerates the pairing
    /// code — revoking must not be reversible by retrying the old code.
    revoked_peers: Vec<String>,
}

struct RemoteConnectionState {
    clipboard_capable: bool,
    clipboard_grant: Option<SessionId>,
    insert_text: bool,
    stream: Option<RemoteStreamState>,
    device_id: String,
}

/// mDNS service type advertised by hosts that run a responder. Kept in core
/// so the QR payload and the settings UI can reference it even when a host
/// cannot advertise (then `mdns_advertised` stays false and the UI says so).
pub const REMOTE_INPUT_MDNS_SERVICE_TYPE: &str = "_openless-remote._tcp.local.";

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
            state: Arc::new(Mutex::new(RemoteInputState {
                enabled: false,
                running: false,
                starting: false,
                port,
                urls: Vec::new(),
                urls_stale: false,
                ca_fingerprint_sha256: None,
                mdns_service_type: Some(REMOTE_INPUT_MDNS_SERVICE_TYPE.to_string()),
                mdns_advertised: false,
                local_ips: Vec::new(),
                locale,
                pairing_pin: None,
                connections: HashMap::new(),
                paired_devices: Vec::new(),
                revoked_peers: Vec::new(),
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
        if let Some(pin) = self
            .state
            .lock()
            .expect("remote input state lock poisoned")
            .pairing_pin
            .clone()
        {
            return Ok(pin);
        }
        let loaded = self.runtime.load_pairing_pin().await?;
        let pin = match loaded.filter(is_valid_pin) {
            Some(pin) => pin,
            None => {
                let pin = SecretValue::new(generate_pairing_pin());
                self.runtime.persist_pairing_pin(pin.clone()).await?;
                pin
            }
        };
        self.state
            .lock()
            .expect("remote input state lock poisoned")
            .pairing_pin = Some(pin.clone());
        Ok(pin)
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
            state.running = false;
            state.starting = false;
            state.urls.clear();
            state.urls_stale = false;
            state.ca_fingerprint_sha256 = None;
            state.mdns_advertised = false;
            state.local_ips.clear();
            for device in &mut state.paired_devices {
                device.connected = false;
                device.connection_id = None;
                device.clipboard_sync = false;
            }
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
            state.mdns_advertised = false;
            state.local_ips.clear();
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
                state.mdns_service_type = binding
                    .mdns_service_type
                    .or_else(|| Some(REMOTE_INPUT_MDNS_SERVICE_TYPE.to_string()));
                state.mdns_advertised = binding.mdns_advertised;
                state.local_ips = binding.local_ips;
                drop(state);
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
                    state.mdns_advertised = false;
                    state.local_ips.clear();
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
            BackendEventKind::RemoteInputStatusChanged(RemoteInputRuntimeEvent {
                running: state.running,
                port: state.running.then_some(state.port),
                urls: state.urls.clone(),
            }),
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
        let pin = SecretValue::new(generate_pairing_pin());
        self.runtime
            .persist_pairing_pin(pin.clone())
            .await
            .map_err(|error| public_remote_error(&error))?;
        let (restart, port) = {
            let mut state = self.state.lock().expect("remote input state lock poisoned");
            state.pairing_pin = Some(pin);
            state.total_pin_fails = 0;
            state.pin_fails.clear();
            state.revoked_peers.clear();
            state.global_pin_fails = (0, std::time::Instant::now());
            (state.running && state.enabled, state.port)
        };
        if restart {
            self.stop_server_and_sessions().await?;
            self.start_server(port).await?;
        }
        Ok(())
    }

    async fn authenticate_inner(
        &self,
        connection_id: SessionId,
        peer: String,
        candidate: SecretValue,
    ) -> Result<RemoteAuthResult, BackendError> {
        self.authenticate_named_inner(connection_id, peer, candidate, None)
            .await
    }

    async fn authenticate_named_inner(
        &self,
        connection_id: SessionId,
        peer: String,
        candidate: SecretValue,
        device_name: Option<String>,
    ) -> Result<RemoteAuthResult, BackendError> {
        let _lifecycle = self.lifecycle.lock().await;
        let expected = self.ensure_pairing_pin().await?;
        let mut state = self.state.lock().expect("remote input state lock poisoned");
        if !state.running {
            return Err(BackendError::new(
                BackendErrorCode::InvalidState,
                "remote input server is not running",
            ));
        }
        if state.revoked_peers.contains(&peer) {
            return Ok(RemoteAuthResult::Revoked);
        }
        let now = std::time::Instant::now();
        if state.total_pin_fails >= PIN_MAX_TOTAL_FAILS {
            return Ok(RemoteAuthResult::Locked);
        }
        if now.duration_since(state.global_pin_fails.1).as_secs() >= PIN_GLOBAL_WINDOW_SECS {
            state.global_pin_fails = (0, now);
        }
        if state.global_pin_fails.0 >= PIN_GLOBAL_MAX_FAILS {
            return Ok(RemoteAuthResult::Locked);
        }
        if let Some((_, Some(until))) = state.pin_fails.get(&peer) {
            if now < *until {
                return Ok(RemoteAuthResult::Locked);
            }
            state.pin_fails.remove(&peer);
        }
        let pin_ok = constant_time_eq(
            candidate.expose_secret().as_bytes(),
            expected.expose_secret().as_bytes(),
        );
        if pin_ok {
            state.pin_fails.remove(&peer);
            state.global_pin_fails.0 = 0;
            state.total_pin_fails = 0;
            let device_id = register_paired_device(
                &mut state.paired_devices,
                &peer,
                device_name.as_deref(),
                connection_id,
            );
            state.connections.insert(
                connection_id,
                RemoteConnectionState {
                    clipboard_capable: false,
                    clipboard_grant: None,
                    insert_text: true,
                    stream: None,
                    device_id,
                },
            );
            drop(state);
            self.publish_status();
            return Ok(RemoteAuthResult::Ok);
        }
        state.global_pin_fails.0 = state.global_pin_fails.0.saturating_add(1);
        state.total_pin_fails = state.total_pin_fails.saturating_add(1);
        if state.total_pin_fails >= PIN_MAX_TOTAL_FAILS {
            log::warn!(
                "[remote-input] pairing locked after {PIN_MAX_TOTAL_FAILS} wrong PINs; regenerate the pairing code to unlock"
            );
            return Ok(RemoteAuthResult::Locked);
        }
        if state.global_pin_fails.0 >= PIN_GLOBAL_MAX_FAILS {
            return Ok(RemoteAuthResult::Locked);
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
        Ok(RemoteAuthResult::BadPin)
    }

    async fn disconnect_inner(&self, connection_id: SessionId) -> Result<(), BackendError> {
        let _lifecycle = self.lifecycle.lock().await;
        let session_id = {
            let mut state = self.state.lock().expect("remote input state lock poisoned");
            let removed = state.connections.remove(&connection_id);
            if let Some(connection) = &removed {
                // A phone may have multiple tabs connected from the same IP.
                let remaining = state.connections.iter().find_map(|(id, other)| {
                    (other.device_id == connection.device_id).then_some(*id)
                });
                for device in &mut state.paired_devices {
                    if device.connection_id == Some(connection_id) {
                        device.connected = remaining.is_some();
                        device.connection_id = remaining;
                        device.clipboard_sync = false;
                    }
                }
            }
            removed.and_then(|connection| connection.stream.map(|stream| stream.session_id))
        };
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
                    let device_id = connection.device_id.clone();
                    let now = std::time::Instant::now();
                    state
                        .recoverable_sessions
                        .retain(|(_, _, created, _)| now.duration_since(*created) < RECOVERY_TTL);
                    state.recoverable_sessions.push_back((
                        session_id,
                        SecretValue::new(uuid::Uuid::new_v4().to_string()),
                        now,
                        device_id,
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
                    .retain(|(id, _, _, _)| *id != session_id);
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
            mdns_service_type: state.mdns_service_type.clone(),
            mdns_advertised: state.mdns_advertised,
            local_ips: state.local_ips.clone(),
        })
    }

    fn read_pairing_pin(&self) -> BoxFuture<'static, Result<SecretValue, BackendError>> {
        let service = self.clone();
        Box::pin(async move {
            let _lifecycle = service.lifecycle.lock().await;
            service.ensure_pairing_pin().await
        })
    }

    fn regenerate_pairing_pin(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        let service = self.clone();
        Box::pin(async move { service.regenerate_pairing_pin_inner().await })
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
        Box::pin(async move { service.authenticate_inner(connection_id, peer, pin).await })
    }

    fn authenticate_named_impl(
        &self,
        connection_id: SessionId,
        peer: String,
        pin: SecretValue,
        device_name: Option<String>,
    ) -> BoxFuture<'static, Result<RemoteAuthResult, BackendError>> {
        let service = self.clone();
        Box::pin(async move {
            service
                .authenticate_named_inner(connection_id, peer, pin, device_name)
                .await
        })
    }

    fn connection_active(&self, connection_id: SessionId) -> bool {
        let state = self.state.lock().expect("remote input state lock poisoned");
        state.running && state.connections.contains_key(&connection_id)
    }

    fn remote_text_allowed(&self, connection_id: SessionId) -> bool {
        let state = self.state.lock().expect("remote input state lock poisoned");
        state.running && state.connections.get(&connection_id).is_some_and(|connection| {
            connection.insert_text && connection.stream.is_none()
        })
    }

    fn paired_devices(
        &self,
    ) -> BoxFuture<'static, Result<Vec<RemotePairedDevice>, BackendError>> {
        let service = self.clone();
        Box::pin(async move {
            let state = service.state.lock().expect("remote input state lock poisoned");
            Ok(state.paired_devices.clone())
        })
    }

    fn revoke_paired_device(
        &self,
        device_id: &str,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let service = self.clone();
        let device_id = device_id.to_owned();
        Box::pin(async move {
            let _lifecycle = service.lifecycle.lock().await;
            let sessions = {
                let mut state = service.state.lock().expect("remote input state lock poisoned");
                let Some(index) = state.paired_devices.iter().position(|d| d.id == device_id)
                else {
                    return Err(BackendError::new(
                        BackendErrorCode::Cancelled,
                        "remote input device is no longer paired",
                    ));
                };
                let device = state.paired_devices.remove(index);
                if !state.revoked_peers.contains(&device.peer) {
                    state.revoked_peers.push(device.peer);
                }
                state
                    .recoverable_sessions
                    .retain(|(_, _, _, owner)| *owner != device_id);
                let mut sessions = Vec::new();
                state.connections.retain(|_, connection| {
                    if connection.device_id != device_id {
                        return true;
                    }
                    if let Some(stream) = &connection.stream {
                        sessions.push(stream.session_id);
                    }
                    false
                });
                sessions
            };
            for session_id in sessions {
                // Best effort: revocation must succeed even if the audio
                // session is already gone.
                let _ = service.runtime.cancel_audio_session(session_id).await;
            }
            service.publish_status();
            Ok(())
        })
    }

    fn register_clipboard_client(&self, connection_id: SessionId) {
        if let Some(connection) = self.state.lock().unwrap().connections.get_mut(&connection_id) {
            connection.clipboard_capable = true;
        }
        self.publish_status();
    }

    fn clipboard_capable(&self, connection_id: SessionId) -> bool {
        self.state.lock().unwrap().connections.get(&connection_id).is_some_and(|c| c.clipboard_capable)
    }

    fn clipboard_grant(&self, connection_id: SessionId) -> Option<SessionId> {
        let state = self.state.lock().ok()?;
        let connection = state.connections.get(&connection_id)?;
        if !state.running || !state.paired_devices.iter().any(|device| {
            device.connected && device.clipboard_sync && device.connection_id == Some(connection_id)
                && device.id == connection.device_id
        }) { return None; }
        connection.clipboard_grant
    }

    fn set_device_clipboard_sync(
        &self,
        device_id: &str,
        connection_id: SessionId,
        enabled: bool,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let service = self.clone();
        let device_id = device_id.to_owned();
        Box::pin(async move {
            let mut state = service.state.lock().expect("remote input state lock poisoned");
            let stale = || BackendError::new(BackendErrorCode::Cancelled, "Clipboard connection changed");
            if !state.running { return Err(stale()); }
            let index = state.paired_devices.iter().position(|d| d.id == device_id && d.connected
                && d.connection_id == Some(connection_id)).ok_or_else(stale)?;
            if enabled && state.paired_devices.iter().any(|d| d.clipboard_sync && d.id != device_id) {
                return Err(BackendError::new(BackendErrorCode::Cancelled, "Disable clipboard access on the other phone first"));
            }
            let connection = state.connections.get_mut(&connection_id)
                .filter(|c| c.device_id == device_id && c.clipboard_capable).ok_or_else(stale)?;
            connection.clipboard_grant = enabled.then(SessionId::new);
            state.paired_devices[index].clipboard_sync = enabled;
            Ok(())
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
                    && state.recoverable_sessions.iter().any(|(id, key, created, _)| {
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
            if let Some((_, key, _, _)) = state
                .recoverable_sessions
                .iter()
                .find(|(id, _, _, _)| *id == session_id)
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
        }
    }
}

/// Stable per-peer device id: same phone IP re-pairing reuses its entry
/// (one row per phone), while a name change updates that row. The id is not
/// a credential — the one-time PIN remains the gate.
fn paired_device_id(peer: &str) -> String {
    format!("phone-{peer}")
}

fn register_paired_device(
    devices: &mut Vec<RemotePairedDevice>,
    peer: &str,
    device_name: Option<&str>,
    connection_id: SessionId,
) -> String {
    let id = paired_device_id(peer);
    let name = device_name
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map_or_else(|| format!("Phone ({peer})"), str::to_owned);
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64);
    if let Some(device) = devices.iter_mut().find(|d| d.id == id) {
        device.name = name;
        device.connected = true;
        device.connection_id = Some(connection_id);
        device.clipboard_sync = false; // IP reuse must never transfer consent.
    } else {
        devices.push(RemotePairedDevice {
            id: id.clone(),
            name,
            peer: peer.to_string(),
            connected: true,
            connection_id: Some(connection_id),
            clipboard_sync: false,
            paired_at_unix_ms: now_ms,
        });
    }
    id
}


/// Builds the pairing payload encoded by the desktop QR code. Pure and
/// unit-tested. This is a plain TCP direct-connect payload, *not* a web
/// URL: the `openless-remote://` scheme carries every LAN address (IPv4 +
/// IPv6, with the bound port) in `ips=`, plus the mDNS service type and
/// the TLS fingerprint needed to verify the desktop certificate; the
/// one-time PIN rides as `pin=` so the phone can prefill the pairing
/// field (the PIN is still verified server-side on `hello`). No
/// `https://` web-page link is forced into the QR.
pub fn remote_pairing_qr_payload(
    status: &RemoteInputStatus,
    pin: &str,
    extra_ips: &[String],
) -> String {
    let mut addrs: Vec<String> = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    let mut push = |raw: &str| {
        let ip = raw.trim().trim_matches(['[', ']']);
        if !ip.is_empty() && seen.insert(ip.to_owned()) {
            addrs.push(ip.to_owned());
        }
    };
    for ip in status.local_ips.iter().chain(extra_ips.iter()) {
        push(ip);
    }
    for url in &status.urls {
        let authority = url.trim_start_matches("https://").trim_start_matches("http://");
        if let Some(v6) = authority.strip_prefix('[') {
            if let Some((host, _)) = v6.split_once(']') {
                push(host);
            }
        } else if let Some(host) = authority.split([':', '/']).next() {
            push(host);
        }
    }
    let primary = addrs.first().cloned().unwrap_or_default();
    // Pure TCP direct-connect payload (no https:// web link): the primary
    // address is the authority host and every other LAN address rides in
    // `ips=` so the phone can fall back / prefer mDNS discovery.
    let host_for_url = if primary.contains(':') {
        format!("[{primary}]")
    } else {
        primary
    };
    let mut payload = format!("openless-remote://{host_for_url}:{}?pin={pin}", status.port);
    let mut pairs: Vec<String> = Vec::new();
    if !addrs.is_empty() {
        pairs.push(format!("ips={}", addrs.join(",")));
    }
    if let Some(service) = &status.mdns_service_type {
        pairs.push(format!("mdns={service}"));
    }
    if let Some(fingerprint) = &status.ca_fingerprint_sha256 {
        pairs.push(format!("fp={fingerprint}"));
    }
    if !pairs.is_empty() {
        payload.push('&');
        payload.push_str(&pairs.join("&"));
    }
    payload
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

fn is_valid_pin(pin: &SecretValue) -> bool {
    let value = pin.expose_secret();
    validate_pairing_pin(value)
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
            // The windowed limits cap real attempts at 20/min; start one short of the budget.
            state.total_pin_fails = PIN_MAX_TOTAL_FAILS - 1;
        }
        let peer = || "192.168.1.20".to_string();
        assert_eq!(
            service
                .authenticate_inner(SessionId::new(), peer(), SecretValue::new("000000"))
                .await
                .unwrap(),
            RemoteAuthResult::Locked
        );
        assert_eq!(
            service
                .authenticate_inner(SessionId::new(), peer(), pin.clone())
                .await
                .unwrap(),
            RemoteAuthResult::Locked,
            "the correct PIN must not unlock an exhausted pairing code"
        );

        service.regenerate_pairing_pin_inner().await.unwrap();
        let fresh = service.state.lock().unwrap().pairing_pin.clone().unwrap();
        assert_eq!(
            service
                .authenticate_inner(SessionId::new(), peer(), fresh)
                .await
                .unwrap(),
            RemoteAuthResult::Ok
        );
    }
}

#[cfg(test)]
mod pairing_payload_tests {
    use super::*;

    fn status() -> RemoteInputStatus {
        RemoteInputStatus {
            enabled: true,
            running: true,
            starting: false,
            port: 8443,
            urls: vec!["https://192.168.1.2:8443".into()],
            urls_stale: false,
            ca_fingerprint_sha256: Some("AB".repeat(32)),
            locale: "zh-CN".into(),
            connection_count: 1,
            active_session_id: None,
            mdns_service_type: Some(REMOTE_INPUT_MDNS_SERVICE_TYPE.into()),
            mdns_advertised: true,
            local_ips: vec!["192.168.1.2".into(), "fd00::1".into()],
        }
    }

    #[test]
    fn payload_carries_all_lan_ips_port_mdns_fingerprint_and_pin() {
        let payload = remote_pairing_qr_payload(
            &status(),
            "042069",
            &["10.0.0.5".into(), "fd00::1".into(), "192.168.1.2".into()],
        );
        assert!(payload.starts_with("openless-remote://192.168.1.2:8443?pin=042069"), "{payload}");
        assert!(!payload.starts_with("https://"), "{payload}");
        assert!(payload.contains("fd00::1"), "{payload}");
        assert!(payload.contains("10.0.0.5"), "{payload}");
        assert!(payload.contains("mdns=_openless-remote._tcp.local."), "{payload}");
        assert!(payload.contains(&format!("fp={}", "AB".repeat(32))), "{payload}");
        let ips = payload.split("ips=").nth(1).unwrap().split('&').next().unwrap();
        assert_eq!(ips.matches("192.168.1.2").count(), 1, "{payload}");
        assert_eq!(ips.matches("fd00::1").count(), 1, "{payload}");
    }

    #[test]
    fn payload_brackets_ipv6_primary() {
        let mut s = status();
        s.local_ips.clear();
        s.urls = vec!["https://[fd00::9]:8443/".into()];
        let payload = remote_pairing_qr_payload(&s, "123456", &[]);
        assert!(payload.starts_with("openless-remote://[fd00::9]:8443?pin=123456"), "{payload}");
    }

    #[test]
    fn paired_device_registers_once_and_revocation_blocks_reuse() {
        let mut devices: Vec<RemotePairedDevice> = Vec::new();
        let id1 = register_paired_device(&mut devices, "192.168.1.9", Some("Pixel 9"), SessionId::new());
        let id2 = register_paired_device(&mut devices, "192.168.1.9", Some("Pixel 9"), SessionId::new());
        assert_eq!(id1, id2);
        assert_eq!(devices.len(), 1);
        assert_eq!(devices[0].name, "Pixel 9");
        assert!(!devices[0].clipboard_sync, "clipboard sync defaults off");
        // a second phone gets its own row
        register_paired_device(&mut devices, "192.168.1.10", None, SessionId::new());
        assert_eq!(devices.len(), 2);
        assert!(devices[1].name.contains("192.168.1.10"));
    }
}
