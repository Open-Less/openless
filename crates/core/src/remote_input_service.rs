use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::future::BoxFuture;
use sha2::{Digest, Sha256};

use crate::config::{TaskSpawner, TokioTaskSpawner};
use crate::credentials::SecretValue;
use crate::domains::{
    PairedBrowser, RemoteAuthResult, RemoteInputApi, RemoteInputConfig, RemoteInputRecovery,
    RemoteInputRuntimeAdapter, RemoteInputServerConfig, RemoteInputStatus,
    BROWSER_PAIRING_LIFETIME_SECS,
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
/// Total wrong PINs accepted for one pairing code before the code is retired and
/// automatically rotated while keeping the rate-limit cooldown active.
const PIN_MAX_TOTAL_FAILS: u32 = 100;
const DEFAULT_PAIRING_CODE_TTL: Duration = Duration::from_secs(5 * 60);
const RETIRED_PIN_HISTORY_CAP: usize = 64;
const MAX_PAIRED_BROWSERS: usize = 32;
const RECOVERY_SESSION_CAP: usize = 64;
const RECOVERY_TTL: Duration = Duration::from_secs(24 * 60 * 60);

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

#[derive(Clone)]
struct ActivePairingCode {
    pin: SecretValue,
    expires_at: tokio::time::Instant,
    generation: u64,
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
    pairing_code: Option<ActivePairingCode>,
    pairing_generation: u64,
    paired_browsers: Vec<PairedBrowser>,
    retired_pin_digests: VecDeque<[u8; 32]>,
    rotation_cancel: Option<tokio::sync::oneshot::Sender<()>>,
    connections: HashMap<SessionId, RemoteConnectionState>,
    recoverable_sessions: VecDeque<(SessionId, SecretValue, std::time::Instant)>,
    pin_fails: HashMap<String, (u32, Option<tokio::time::Instant>)>,
    global_pin_fails: (u32, tokio::time::Instant),
    /// Wrong PINs since the current code was issued or last rotated.
    total_pin_fails: u32,
}

impl RemoteInputState {
    fn is_pin_retired(&self, pin: &str) -> bool {
        let digest = sha256_bytes(pin.as_bytes());
        self.retired_pin_digests
            .iter()
            .any(|entry| constant_time_eq(entry, &digest))
    }

    fn is_pin_active_or_retired(&self, pin: &str) -> bool {
        self.pairing_code.as_ref().is_some_and(|code| {
            constant_time_eq(code.pin.expose_secret().as_bytes(), pin.as_bytes())
        }) || self.is_pin_retired(pin)
    }

    fn retire_pin_value(&mut self, pin: &str) {
        let digest = sha256_bytes(pin.as_bytes());
        if !self
            .retired_pin_digests
            .iter()
            .any(|entry| constant_time_eq(entry, &digest))
        {
            self.retired_pin_digests.push_back(digest);
            while self.retired_pin_digests.len() > RETIRED_PIN_HISTORY_CAP {
                self.retired_pin_digests.pop_front();
            }
        }
    }

    fn cancel_rotation_timer(&mut self) {
        let _ = self.rotation_cancel.take();
    }

    fn retire_active_code(&mut self) -> bool {
        self.cancel_rotation_timer();
        if let Some(code) = self.pairing_code.take() {
            self.retire_pin_value(code.pin.expose_secret());
            true
        } else {
            false
        }
    }

    fn commit_pairing_code(
        &mut self,
        pin: SecretValue,
        ttl: Duration,
    ) -> (u64, tokio::time::Instant) {
        self.pairing_generation = self.pairing_generation.wrapping_add(1).max(1);
        let generation = self.pairing_generation;
        let expires_at = tokio::time::Instant::now() + ttl;
        self.pairing_code = Some(ActivePairingCode {
            pin,
            expires_at,
            generation,
        });
        (generation, expires_at)
    }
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

struct RemoteInputInner {
    runtime: Arc<dyn RemoteInputRuntimeAdapter>,
    task_spawner: Arc<dyn TaskSpawner>,
    events: Mutex<Option<BackendEventPublisher>>,
    lifecycle: tokio::sync::Mutex<()>,
    state: Mutex<RemoteInputState>,
    pairing_code_ttl: Duration,
}

impl Drop for RemoteInputInner {
    fn drop(&mut self) {
        if let Ok(mut state) = self.state.lock() {
            state.cancel_rotation_timer();
        }
    }
}

pub struct RemoteInputService {
    inner: Arc<RemoteInputInner>,
}

impl RemoteInputService {
    pub const DEFAULT_PAIRING_CODE_TTL: Duration = DEFAULT_PAIRING_CODE_TTL;

    pub fn new(
        runtime: Arc<dyn RemoteInputRuntimeAdapter>,
        port: u16,
        locale: impl Into<String>,
    ) -> Result<Self, BackendError> {
        validate_remote_port(port)?;
        let locale = locale.into();
        validate_remote_locale(&locale)?;
        Ok(Self {
            inner: Arc::new(RemoteInputInner {
                runtime,
                task_spawner: Arc::new(TokioTaskSpawner),
                events: Mutex::new(None),
                lifecycle: tokio::sync::Mutex::new(()),
                state: Mutex::new(RemoteInputState {
                    enabled: false,
                    running: false,
                    starting: false,
                    port,
                    urls: Vec::new(),
                    urls_stale: false,
                    ca_fingerprint_sha256: None,
                    locale,
                    pairing_code: None,
                    pairing_generation: 0,
                    paired_browsers: Vec::new(),
                    retired_pin_digests: VecDeque::new(),
                    rotation_cancel: None,
                    connections: HashMap::new(),
                    recoverable_sessions: VecDeque::new(),
                    pin_fails: HashMap::new(),
                    global_pin_fails: (0, tokio::time::Instant::now()),
                    total_pin_fails: 0,
                }),
                pairing_code_ttl: DEFAULT_PAIRING_CODE_TTL,
            }),
        })
    }

    pub fn with_pairing_code_ttl(self, ttl: Duration) -> Result<Self, BackendError> {
        if ttl.is_zero() {
            return Err(BackendError::new(
                BackendErrorCode::InvalidArgument,
                "remote input pairing code TTL must be greater than zero",
            ));
        }
        let mut inner = Arc::try_unwrap(self.inner).map_err(|_| {
            BackendError::new(
                BackendErrorCode::InvalidState,
                "pairing code TTL must be configured before sharing RemoteInputService",
            )
        })?;
        inner.pairing_code_ttl = ttl;
        Ok(Self {
            inner: Arc::new(inner),
        })
    }

    pub fn with_task_spawner(
        self,
        task_spawner: Arc<dyn TaskSpawner>,
    ) -> Result<Self, BackendError> {
        let mut inner = Arc::try_unwrap(self.inner).map_err(|_| {
            BackendError::new(
                BackendErrorCode::InvalidState,
                "task spawner must be configured before sharing RemoteInputService",
            )
        })?;
        inner.task_spawner = task_spawner;
        Ok(Self {
            inner: Arc::new(inner),
        })
    }

    fn lock_state(&self) -> std::sync::MutexGuard<'_, RemoteInputState> {
        self.inner
            .state
            .lock()
            .expect("remote input state lock poisoned")
    }

    fn event_publisher(&self) -> BackendEventPublisher {
        self.inner
            .events
            .lock()
            .expect("remote input event publisher lock poisoned")
            .clone()
            .expect("remote input service must be attached to an OpenLessBackend before use")
    }

    fn arm_rotation_timer(&self, generation: u64, expires_at: tokio::time::Instant) {
        let (cancel_tx, mut cancel_rx) = tokio::sync::oneshot::channel::<()>();
        {
            let mut state = self.lock_state();
            if !state.running
                || state
                    .pairing_code
                    .as_ref()
                    .is_none_or(|code| code.generation != generation)
            {
                return;
            }
            state.rotation_cancel = Some(cancel_tx);
        }
        let weak = Arc::downgrade(&self.inner);
        self.inner.task_spawner.spawn(Box::pin(async move {
            tokio::select! {
                _ = &mut cancel_rx => return,
                _ = tokio::time::sleep_until(expires_at) => {}
            }
            let Some(inner) = weak.upgrade() else {
                return;
            };
            let service = RemoteInputService { inner };
            service.rotate_expired_pairing_code(generation).await;
        }));
    }

    async fn rotate_expired_pairing_code(&self, expected_generation: u64) {
        let _lifecycle = self.inner.lifecycle.lock().await;
        let next_timer = {
            let mut state = self.lock_state();
            if !state.running {
                return;
            }
            let expired = state.pairing_code.as_ref().is_some_and(|code| {
                code.generation == expected_generation
                    && tokio::time::Instant::now() >= code.expires_at
            });
            if !expired {
                return;
            }
            state.retire_active_code();
            state.total_pin_fails = 0;
            let fresh = SecretValue::new(generate_pairing_pin_excluding(&state));
            Some(state.commit_pairing_code(fresh, self.inner.pairing_code_ttl))
        };
        if let Some((generation, expires_at)) = next_timer {
            log::info!("[remote-input] pairing short code rotated after timeout");
            self.arm_rotation_timer(generation, expires_at);
            self.publish_status();
        }
    }

    fn ensure_pairing_pin(&self) -> SecretValue {
        let (pin, running, timer) = {
            let mut state = self.lock_state();
            if let Some(code) = state
                .pairing_code
                .as_ref()
                .filter(|code| tokio::time::Instant::now() < code.expires_at)
            {
                return code.pin.clone();
            }
            state.retire_active_code();
            state.total_pin_fails = 0;
            let pin = SecretValue::new(generate_pairing_pin_excluding(&state));
            let timer = state.commit_pairing_code(pin.clone(), self.inner.pairing_code_ttl);
            (pin, state.running, timer)
        };
        if running {
            self.arm_rotation_timer(timer.0, timer.1);
            self.publish_status();
        }
        pin
    }

    async fn stop_server_and_sessions(&self) -> Result<(), BackendError> {
        let sessions = {
            let mut state = self.lock_state();
            state.retire_active_code();
            state.paired_browsers.clear();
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
            sessions
        };
        let mut first_error = None;
        for session_id in sessions {
            if let Err(error) = self.inner.runtime.cancel_audio_session(session_id).await {
                first_error.get_or_insert(error);
            }
        }
        if let Err(error) = self.inner.runtime.stop_server().await {
            first_error.get_or_insert(error);
        }
        self.publish_status();
        match first_error {
            Some(error) => Err(public_remote_error(&error)),
            None => Ok(()),
        }
    }

    async fn start_server(&self, port: u16) -> Result<(), BackendError> {
        let mut paired = self
            .inner
            .runtime
            .load_paired_browsers()
            .await
            .map_err(|e| public_remote_error(&e))?;
        let now = jiff::Timestamp::now().as_second();
        paired.retain(|entry| {
            entry.expires_at > now && entry.expires_at <= now + BROWSER_PAIRING_LIFETIME_SECS
        });
        paired.truncate(MAX_PAIRED_BROWSERS);
        self.ensure_pairing_pin();
        {
            let mut state = self.lock_state();
            state.starting = true;
            state.running = false;
            state.urls.clear();
            state.urls_stale = false;
            state.ca_fingerprint_sha256 = None;
        }
        self.publish_status();
        match self
            .inner
            .runtime
            .start_server(RemoteInputServerConfig { port })
            .await
        {
            Ok(binding) => {
                let timer_target = {
                    let mut state = self.lock_state();
                    state.starting = false;
                    state.running = true;
                    state.paired_browsers = paired;
                    state.port = binding.port;
                    state.urls = binding.urls;
                    state.urls_stale = binding.urls_stale;
                    state.ca_fingerprint_sha256 = binding.ca_fingerprint_sha256;
                    state
                        .pairing_code
                        .as_ref()
                        .map(|code| (code.generation, code.expires_at))
                };
                if let Some((generation, expires_at)) = timer_target {
                    self.arm_rotation_timer(generation, expires_at);
                }
                self.publish_status();
                Ok(())
            }
            Err(error) => {
                {
                    let mut state = self.lock_state();
                    state.cancel_rotation_timer();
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
        let state = self.lock_state();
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
        let _lifecycle = self.inner.lifecycle.lock().await;
        let (was_running, old_port, old_enabled) = {
            let state = self.lock_state();
            (state.running, state.port, state.enabled)
        };
        if old_enabled == config.enabled
            && old_port == config.port
            && (!config.enabled || was_running)
        {
            return Ok(());
        }
        {
            let mut state = self.lock_state();
            state.enabled = config.enabled;
            state.port = config.port;
        }
        if was_running {
            self.stop_server_and_sessions().await?;
        }
        if config.enabled {
            self.start_server(config.port).await
        } else {
            self.lock_state().retire_active_code();
            self.publish_status();
            Ok(())
        }
    }

    async fn revoke_paired_browsers_inner(&self) -> Result<(), BackendError> {
        let _lifecycle = self.inner.lifecycle.lock().await;
        self.inner
            .runtime
            .save_paired_browsers(Vec::new())
            .await
            .map_err(|e| public_remote_error(&e))?;
        let (restart, port) = {
            let mut state = self.lock_state();
            state.paired_browsers.clear();
            state.retire_active_code();
            state.total_pin_fails = 0;
            state.pin_fails.clear();
            state.global_pin_fails = (0, tokio::time::Instant::now());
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
        browser_cookie: Option<SecretValue>,
    ) -> Result<RemoteAuthResult, BackendError> {
        let _lifecycle = self.inner.lifecycle.lock().await;
        let digest = browser_cookie
            .as_ref()
            .map(SecretValue::expose_secret)
            .filter(|value| value.len() == 64 && value.bytes().all(|b| b.is_ascii_hexdigit()))
            .map(|token| sha256_bytes(token.as_bytes()));
        let now_unix = jiff::Timestamp::now().as_second();
        {
            let mut state = self.lock_state();
            if !state.running {
                return Err(BackendError::new(
                    BackendErrorCode::InvalidState,
                    "remote input server is not running",
                ));
            }
            // A reconnect is authenticated by the HTTPS transport cookie alone.
            // An absent or expired cookie must not spend the PIN retry budget.
            if candidate.expose_secret().is_empty() {
                if !digest.is_some_and(|digest| {
                    state.paired_browsers.iter().any(|entry| {
                        entry.expires_at > now_unix && constant_time_eq(&entry.digest, &digest)
                    })
                }) {
                    return Ok(RemoteAuthResult::BadPin);
                }
                state.connections.insert(
                    connection_id,
                    RemoteConnectionState {
                        insert_text: true,
                        stream: None,
                    },
                );
                drop(state);
                self.publish_status();
                return Ok(RemoteAuthResult::Ok);
            }
            let now = tokio::time::Instant::now();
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
        }

        let expected = self.ensure_pairing_pin();
        let outcome = {
            let mut state = self.lock_state();
            if !state.running {
                return Err(BackendError::new(
                    BackendErrorCode::InvalidState,
                    "remote input server is not running",
                ));
            }
            let now = tokio::time::Instant::now();
            let pin_ok = state.pairing_code.as_ref().is_some_and(|code| {
                now < code.expires_at
                    && constant_time_eq(
                        code.pin.expose_secret().as_bytes(),
                        expected.expose_secret().as_bytes(),
                    )
                    && constant_time_eq(
                        candidate.expose_secret().as_bytes(),
                        expected.expose_secret().as_bytes(),
                    )
            });
            if pin_ok {
                // Atomically consume the one-time short code and immediately issue a fresh
                // replacement while preserving all existing authenticated sessions.
                state.retire_active_code();
                let next_pin = SecretValue::new(generate_pairing_pin_excluding(&state));
                let next_timer = state.commit_pairing_code(next_pin, self.inner.pairing_code_ttl);
                state.pin_fails.remove(&peer);
                state.global_pin_fails.0 = 0;
                state.total_pin_fails = 0;
                state.connections.insert(
                    connection_id,
                    RemoteConnectionState {
                        insert_text: true,
                        stream: None,
                    },
                );
                (RemoteAuthResult::Ok, Some(next_timer), true)
            } else {
                state.global_pin_fails.0 = state.global_pin_fails.0.saturating_add(1);
                state.total_pin_fails = state.total_pin_fails.saturating_add(1);
                if state.pin_fails.len() >= PIN_FAILS_MAX_ENTRIES {
                    state
                        .pin_fails
                        .retain(|_, (_, until)| until.is_some_and(|until| until > now));
                }
                let failure = state.pin_fails.entry(peer).or_insert((0, None));
                failure.0 = failure.0.saturating_add(1);
                if failure.0 >= PIN_MAX_FAILS {
                    failure.1 = Some(now + Duration::from_secs(PIN_LOCK_SECS));
                }
                let budget_exhausted = state.total_pin_fails >= PIN_MAX_TOTAL_FAILS
                    || state.global_pin_fails.0 >= PIN_GLOBAL_MAX_FAILS;
                if budget_exhausted {
                    log::warn!(
                        "[remote-input] pairing short code rotated after repeated failed attempts; rate limit remains active"
                    );
                    state.retire_active_code();
                    state.total_pin_fails = 0;
                    state.global_pin_fails = (PIN_GLOBAL_MAX_FAILS, now);
                    let next_pin = SecretValue::new(generate_pairing_pin_excluding(&state));
                    let next_timer =
                        state.commit_pairing_code(next_pin, self.inner.pairing_code_ttl);
                    (RemoteAuthResult::Locked, Some(next_timer), true)
                } else {
                    (RemoteAuthResult::BadPin, None, false)
                }
            }
        };
        if let Some((generation, expires_at)) = outcome.1 {
            self.arm_rotation_timer(generation, expires_at);
        }
        if outcome.2 {
            self.publish_status();
        }
        if let (RemoteAuthResult::Ok, Some(digest)) = (&outcome.0, digest) {
            let entries = {
                let mut state = self.lock_state();
                let entries = &mut state.paired_browsers;
                entries
                    .retain(|d| d.expires_at > now_unix && !constant_time_eq(&d.digest, &digest));
                entries.insert(
                    0,
                    PairedBrowser {
                        digest,
                        expires_at: now_unix + BROWSER_PAIRING_LIFETIME_SECS,
                    },
                );
                entries.truncate(MAX_PAIRED_BROWSERS);
                entries.clone()
            };
            // Pairing was already consumed. A disk failure only limits this
            // browser's reconnect capability to the lifetime of this server.
            if self
                .inner
                .runtime
                .save_paired_browsers(entries)
                .await
                .is_err()
            {
                log::warn!("[remote-input] device pairing could not be saved");
            }
        }
        Ok(outcome.0)
    }

    async fn disconnect_inner(&self, connection_id: SessionId) -> Result<(), BackendError> {
        let _lifecycle = self.inner.lifecycle.lock().await;
        let session_id = self
            .lock_state()
            .connections
            .remove(&connection_id)
            .and_then(|connection| connection.stream.map(|stream| stream.session_id));
        if let Some(session_id) = session_id {
            self.inner
                .runtime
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
        let _lifecycle = self.inner.lifecycle.lock().await;
        {
            let state = self.lock_state();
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
            .lock_state()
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
            .inner
            .runtime
            .start_audio_session(insert_text)
            .await
            .map_err(|error| public_remote_error(&error))?;
        let accepted = {
            let mut state = self.lock_state();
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
            let _ = self.inner.runtime.cancel_audio_session(session_id).await;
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
        let _lifecycle = self.inner.lifecycle.lock().await;
        {
            let mut state = self.lock_state();
            let stream = ensure_remote_stream_mut(&mut state, connection_id, session_id)?;
            if stream.finishing {
                return Err(BackendError::new(
                    BackendErrorCode::Cancelled,
                    "remote audio stream is already finalizing",
                ));
            }
            stream.sequence.accept(sequence)?;
        }
        self.inner
            .runtime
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
            let _lifecycle = self.inner.lifecycle.lock().await;
            let mut state = self.lock_state();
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
            self.inner.runtime.cancel_audio_session(session_id).await
        } else {
            self.inner.runtime.stop_audio_session(session_id).await
        };
        if !cancel {
            let mut state = self.lock_state();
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
            .inner
            .events
            .lock()
            .expect("remote input event publisher lock poisoned") = Some(publisher);
    }

    fn status(&self) -> Result<RemoteInputStatus, BackendError> {
        let state = self.lock_state();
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
        Box::pin(async move {
            let _lifecycle = service.inner.lifecycle.lock().await;
            Ok(service.ensure_pairing_pin())
        })
    }

    fn revoke_paired_browsers(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        let service = self.clone();
        Box::pin(async move { service.revoke_paired_browsers_inner().await })
    }

    fn set_locale(&self, locale: String) -> BoxFuture<'static, Result<(), BackendError>> {
        let service = self.clone();
        Box::pin(async move {
            validate_remote_locale(&locale)?;
            let _lifecycle = service.inner.lifecycle.lock().await;
            {
                let mut state = service.lock_state();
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
        self.inner.runtime.list_local_ips()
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
        browser_cookie: Option<SecretValue>,
    ) -> BoxFuture<'static, Result<RemoteAuthResult, BackendError>> {
        let service = self.clone();
        Box::pin(async move {
            service
                .authenticate_inner(connection_id, peer, pin, browser_cookie)
                .await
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
                let state = service.lock_state();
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
            let history = service.inner.runtime.read_audio_history(session_id).await?;
            let state = service.lock_state();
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
        let state = self.lock_state();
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
        let service = self.clone();
        Box::pin(async move {
            let mut state = service.lock_state();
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
            inner: Arc::clone(&self.inner),
        }
    }
}

fn sha256_bytes(data: &[u8]) -> [u8; 32] {
    Sha256::digest(data).into()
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

fn generate_pairing_pin_excluding(state: &RemoteInputState) -> String {
    const LIMIT: u32 = u32::MAX - (u32::MAX % 1_000_000);
    loop {
        let mut bytes = [0u8; 4];
        if getrandom::fill(&mut bytes).is_err() {
            bytes.copy_from_slice(&uuid::Uuid::new_v4().into_bytes()[..4]);
        }
        let value = u32::from_le_bytes(bytes);
        if value < LIMIT {
            let pin = format!("{:06}", value % 1_000_000);
            if !state.is_pin_active_or_retired(&pin) {
                return pin;
            }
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

    fn test_service(ttl: Duration) -> (RemoteInputService, Arc<crate::events::EventBus>) {
        let bus = Arc::new(crate::events::EventBus::new(64));
        let service = RemoteInputService::new(
            Arc::new(crate::testing::RecordingRemoteInputRuntime::default()),
            8443,
            "zh-CN",
        )
        .unwrap()
        .with_pairing_code_ttl(ttl)
        .unwrap();
        service.bind_event_publisher(BackendEventPublisher::new(Arc::clone(&bus)));
        (service, bus)
    }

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
    async fn pairing_short_code_is_one_time_atomically_consumed_and_preserves_existing_sessions() {
        let (service, bus) = test_service(Duration::from_secs(300));
        service
            .configure(RemoteInputConfig {
                enabled: true,
                port: 8443,
            })
            .await
            .unwrap();
        let initial = service.read_pairing_pin().await.unwrap();
        let mut events = bus.subscribe();

        let first_conn = SessionId::new();
        assert_eq!(
            service
                .authenticate(first_conn, "192.168.1.20".into(), initial.clone(), None)
                .await
                .unwrap(),
            RemoteAuthResult::Ok
        );
        let first_stream = service.start_stream(first_conn).await.unwrap();
        let rotated = service.read_pairing_pin().await.unwrap();
        assert_ne!(
            rotated.expose_secret(),
            initial.expose_secret(),
            "successful pairing must immediately rotate the short code"
        );
        assert!(matches!(
            events.try_recv().unwrap().kind,
            BackendEventKind::RemoteInputStatusChanged(_)
        ));

        assert_eq!(
            service
                .authenticate(SessionId::new(), "192.168.1.21".into(), initial, None)
                .await
                .unwrap(),
            RemoteAuthResult::BadPin,
            "consumed short code must never be accepted again"
        );

        let second_conn = SessionId::new();
        assert_eq!(
            service
                .authenticate(second_conn, "192.168.1.22".into(), rotated.clone(), None)
                .await
                .unwrap(),
            RemoteAuthResult::Ok
        );
        assert_eq!(
            service.status().unwrap().connection_count,
            2,
            "automatic short-code rotation must preserve existing paired connections"
        );
        assert_eq!(
            service.status().unwrap().active_session_id,
            Some(first_stream),
            "automatic short-code rotation must not interrupt an active stream"
        );
        service
            .cancel_stream(first_conn, first_stream)
            .await
            .unwrap();
        service
            .configure(RemoteInputConfig {
                enabled: false,
                port: 8443,
            })
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn concurrent_authentications_cannot_reuse_a_single_pairing_short_code() {
        let (service, _) = test_service(Duration::from_secs(300));
        service
            .configure(RemoteInputConfig {
                enabled: true,
                port: 8443,
            })
            .await
            .unwrap();
        let code = service.read_pairing_pin().await.unwrap();

        let mut tasks = Vec::new();
        for index in 0..8 {
            let service = service.clone();
            let code = code.clone();
            tasks.push(tokio::spawn(async move {
                service
                    .authenticate(
                        SessionId::new(),
                        format!("192.168.1.{}", 30 + index),
                        code,
                        None,
                    )
                    .await
                    .unwrap()
            }));
        }
        let mut results = Vec::new();
        for task in tasks {
            results.push(task.await.unwrap());
        }
        assert_eq!(
            results
                .iter()
                .filter(|result| **result == RemoteAuthResult::Ok)
                .count(),
            1,
            "exactly one concurrent caller may consume the one-time short code"
        );
        assert_eq!(
            results
                .iter()
                .filter(|result| **result == RemoteAuthResult::BadPin)
                .count(),
            7
        );
        assert_eq!(service.status().unwrap().connection_count, 1);
        assert_ne!(
            service.read_pairing_pin().await.unwrap().expose_secret(),
            code.expose_secret()
        );
        service
            .configure(RemoteInputConfig {
                enabled: false,
                port: 8443,
            })
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn pairing_short_code_auto_rotates_on_timeout_and_emits_status_without_dropping_sessions()
    {
        let (service, bus) = test_service(Duration::from_millis(60));
        service
            .configure(RemoteInputConfig {
                enabled: true,
                port: 8443,
            })
            .await
            .unwrap();
        let initial = service.read_pairing_pin().await.unwrap();
        let existing_conn = SessionId::new();
        assert_eq!(
            service
                .authenticate(existing_conn, "192.168.1.25".into(), initial, None)
                .await
                .unwrap(),
            RemoteAuthResult::Ok
        );
        let active_stream = service.start_stream(existing_conn).await.unwrap();
        let code_before_timeout = service.read_pairing_pin().await.unwrap();
        let mut events = bus.subscribe();

        let event = tokio::time::timeout(Duration::from_secs(2), events.recv())
            .await
            .expect("timeout auto-rotation must emit a status event")
            .unwrap();
        assert!(matches!(
            event.kind,
            BackendEventKind::RemoteInputStatusChanged(RemoteInputRuntimeEvent {
                running: true,
                ..
            })
        ));
        let code_after_timeout = service.read_pairing_pin().await.unwrap();
        assert_ne!(
            code_after_timeout.expose_secret(),
            code_before_timeout.expose_secret()
        );
        assert_eq!(
            service
                .authenticate(
                    SessionId::new(),
                    "192.168.1.26".into(),
                    code_before_timeout,
                    None
                )
                .await
                .unwrap(),
            RemoteAuthResult::BadPin,
            "expired short code must be rejected after timeout rotation"
        );
        assert_eq!(service.status().unwrap().connection_count, 1);
        assert_eq!(
            service.status().unwrap().active_session_id,
            Some(active_stream)
        );
        service
            .cancel_stream(existing_conn, active_stream)
            .await
            .unwrap();
        service
            .configure(RemoteInputConfig {
                enabled: false,
                port: 8443,
            })
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn exhausted_pin_budget_rotates_the_code_and_rejects_reuse() {
        let (service, bus) = test_service(Duration::from_secs(300));
        let pin = SecretValue::new("123456");
        {
            let mut state = service.lock_state();
            state.running = true;
            state.commit_pairing_code(pin.clone(), Duration::from_secs(300));
            state.total_pin_fails = PIN_MAX_TOTAL_FAILS - 1;
        }
        let mut events = bus.subscribe();
        let peer = || "192.168.1.20".to_string();
        assert_eq!(
            service
                .authenticate_inner(SessionId::new(), peer(), SecretValue::new("000000"), None)
                .await
                .unwrap(),
            RemoteAuthResult::Locked
        );
        assert!(matches!(
            events.try_recv().unwrap().kind,
            BackendEventKind::RemoteInputStatusChanged(_)
        ));
        let fresh = service.read_pairing_pin().await.unwrap();
        assert_ne!(
            fresh.expose_secret(),
            pin.expose_secret(),
            "exhausted short code must automatically rotate instead of waiting for manual refresh"
        );
        assert_eq!(
            service
                .authenticate_inner(SessionId::new(), peer(), pin.clone(), None)
                .await
                .unwrap(),
            RemoteAuthResult::Locked,
            "rate limit cooldown remains active immediately after budget exhaustion"
        );

        // Once the rate-limit window elapses, the old exhausted code is still rejected
        // while the auto-rotated code works without manual regeneration.
        {
            let mut state = service.lock_state();
            state.pin_fails.clear();
            state.global_pin_fails = (
                0,
                tokio::time::Instant::now()
                    .checked_sub(Duration::from_secs(PIN_GLOBAL_WINDOW_SECS + 1))
                    .unwrap_or_else(tokio::time::Instant::now),
            );
        }
        assert_eq!(
            service
                .authenticate_inner(SessionId::new(), peer(), pin, None)
                .await
                .unwrap(),
            RemoteAuthResult::BadPin
        );
        assert_eq!(
            service
                .authenticate_inner(SessionId::new(), peer(), fresh, None)
                .await
                .unwrap(),
            RemoteAuthResult::Ok
        );
    }
}
