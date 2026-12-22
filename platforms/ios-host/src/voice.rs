//! Voice dictation, native local ASR bridge (`ios-sensevoice` & `apple-speech`),
//! staged PCM processing, and direct polish/translation orchestration.

use std::collections::{HashMap, HashSet, VecDeque};
use std::ffi::{CStr, CString};
use std::os::raw::c_char;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use futures_util::future::BoxFuture;
use openless_core::correction::apply_correction_rules;
use openless_core::credentials::{ChannelKind, CredentialNamespace, CredentialStore, ProviderSlot};
use openless_core::dictation_context::{
    DictationAudioSource, DictationContext, DictationOutputTarget, DictationStartOptions,
};
use openless_core::errors::{BackendError, BackendErrorCode};
use openless_core::ports::{
    ActiveRecording, AudioConsumer, AudioRecorder, RecordingArchive, RecordingProgressSink,
    TextPolisher, TextStreamChunk, TextStreamSink, TranscriptOutput, TranscriptionEngine,
    TranscriptionSession,
};
use openless_core::provider_rules;
use openless_core::shared_types::{effective_pipeline_mode, PipelineMode};
use openless_core::types::{
    DictationSession, HistoryInsertStatus, HistorySource, PolishMode, SessionId,
};
use openless_core::{ExternalAudioRecorder, OpenLessBackend, SharedAuxiliaryTextPolisher};
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::sync::oneshot;
use uuid::Uuid;

use crate::credentials::{
    IosCredentialStore, APPLE_SPEECH_CHANNEL_ID, APPLE_SPEECH_PROVIDER_TYPE,
    IOS_SENSEVOICE_CHANNEL_ID, IOS_SENSEVOICE_PROVIDER_TYPE,
};

pub type EventCallback = extern "C" fn(u64, *const u8, usize);
pub type PcmCallback = extern "C" fn(u64, *const c_char, *const u8, usize);

#[derive(Clone, Copy)]
pub struct NativeCallbacks {
    pub event: Option<EventCallback>,
    pub audio: Option<PcmCallback>,
    pub context: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct NativeReplyEnvelope {
    #[serde(alias = "requestID", alias = "id")]
    request_id: String,
    #[serde(default = "default_true")]
    ok: bool,
    #[serde(default)]
    value: Option<Value>,
    #[serde(default)]
    text: Option<String>,
    #[serde(default)]
    error: Option<String>,
}

fn default_true() -> bool {
    true
}

/// PCM16 aligned. A history replay can deliver five minutes in one slice.
const MAX_NATIVE_PCM_CALLBACK_BYTES: usize = 64 * 1024;
/// Default timeout for short native control IPC requests (`nativeCaptureStart`,
/// `nativeCaptureStop`, `nativeTranscribeStart`).
const DEFAULT_NATIVE_REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
/// Bounded deduplicating ring capacity for recently cancelled client sessions.
const MAX_CANCELLED_CLIENT_SESSIONS: usize = 256;
/// Upper bound on concurrent tracked pre-session staged or polish operations.
const MAX_ACTIVE_CLIENT_OPS: usize = 64;

struct PendingRequestGuard<'a> {
    broker: &'a NativeBroker,
    request_id: String,
}

impl Drop for PendingRequestGuard<'_> {
    fn drop(&mut self) {
        self.broker
            .pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&self.request_id);
    }
}

/// Thread-safe event/request/PCM bridge between Rust CoreHost and Swift.
pub struct NativeBroker {
    // Hold a read lease through the FFI call so close drains in-flight callbacks.
    callbacks: RwLock<Option<NativeCallbacks>>,
    pending: Mutex<HashMap<String, oneshot::Sender<Result<Value, BackendError>>>>,
    closed: AtomicBool,
}

impl NativeBroker {
    pub fn new(callbacks: NativeCallbacks) -> Self {
        Self {
            callbacks: RwLock::new(Some(callbacks)),
            pending: Mutex::new(HashMap::new()),
            closed: AtomicBool::new(false),
        }
    }

    pub fn close(&self) {
        self.closed.store(true, Ordering::Release);
        *self.callbacks.write().unwrap_or_else(|e| e.into_inner()) = None;
        let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        for (_, tx) in pending.drain() {
            let _ = tx.send(Err(BackendError::new(
                BackendErrorCode::Cancelled,
                "core host destroyed",
            )));
        }
    }

    pub fn emit_raw(&self, payload: Value) {
        if self.closed.load(Ordering::Acquire) {
            return;
        }
        let cb = self.callbacks.read().unwrap_or_else(|e| e.into_inner());
        if let Some(NativeCallbacks {
            event: Some(callback),
            context,
            ..
        }) = *cb
        {
            if let Ok(bytes) = serde_json::to_vec(&payload) {
                callback(context, bytes.as_ptr(), bytes.len());
            }
        }
    }

    pub fn emit_response(&self, id: &str, result: Result<Value, BackendError>) {
        let payload = match result {
            Ok(value) => json!({
                "kind": "response",
                "id": id,
                "ok": true,
                "value": value,
            }),
            Err(err) => {
                let reason = err
                    .details
                    .as_ref()
                    .and_then(|details| details.get("reason"))
                    .and_then(|value| value.as_str())
                    .filter(|s| !s.trim().is_empty());
                let audio_archived = err
                    .details
                    .as_ref()
                    .and_then(|details| details.get("audioArchived"))
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let wire_code = reason.unwrap_or_else(|| error_code_str(err.code));
                let mut body = json!({
                    "kind": "response",
                    "id": id,
                    "ok": false,
                    "error": err.message,
                    "code": wire_code,
                    "errorCode": error_code_str(err.code),
                });
                if audio_archived {
                    body["audioArchived"] = json!(true);
                }
                body
            }
        };
        self.emit_raw(payload);
    }

    pub fn emit_event(&self, event: &str, payload: Value) {
        self.emit_raw(json!({
            "kind": "event",
            "event": event,
            "payload": payload,
        }));
    }

    fn forward_pcm(&self, session: &CStr, pcm: &[u8], cancelled: &AtomicBool) -> usize {
        let mut sent = 0;
        for chunk in pcm.chunks(MAX_NATIVE_PCM_CALLBACK_BYTES) {
            // A close waits only for the individual callback already in flight.
            let callbacks = self.callbacks.read().unwrap_or_else(|e| e.into_inner());
            if self.closed.load(Ordering::Acquire) || cancelled.load(Ordering::Acquire) {
                break;
            }
            let Some(NativeCallbacks {
                audio: Some(callback),
                context,
                ..
            }) = *callbacks
            else {
                break;
            };
            callback(context, session.as_ptr(), chunk.as_ptr(), chunk.len());
            sent += chunk.len();
        }
        sent
    }

    pub async fn request(&self, event: &str, payload: Value) -> Result<Value, BackendError> {
        self.request_with_timeout(event, payload, DEFAULT_NATIVE_REQUEST_TIMEOUT)
            .await
    }

    pub async fn request_with_timeout(
        &self,
        event: &str,
        mut payload: Value,
        timeout: Duration,
    ) -> Result<Value, BackendError> {
        if self.closed.load(Ordering::Acquire) {
            return Err(BackendError::new(
                BackendErrorCode::Cancelled,
                "core host closed",
            ));
        }
        let request_id = Uuid::new_v4().to_string();
        if let Some(obj) = payload.as_object_mut() {
            obj.insert("requestId".into(), json!(request_id));
        }
        let (tx, rx) = oneshot::channel();
        {
            let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
            if self.closed.load(Ordering::Acquire) {
                return Err(BackendError::new(
                    BackendErrorCode::Cancelled,
                    "core host closed",
                ));
            }
            pending.insert(request_id.clone(), tx);
        }
        let _guard = PendingRequestGuard {
            broker: self,
            request_id,
        };
        self.emit_event(event, payload);

        let awaited = tokio::time::timeout(timeout, rx).await;

        match awaited {
            Ok(Ok(result)) => result,
            Ok(Err(_)) => Err(BackendError::new(
                BackendErrorCode::Cancelled,
                format!("native request cancelled: {event}"),
            )),
            Err(_) => Err(BackendError::new(
                BackendErrorCode::Platform,
                format!("native request timed out: {event}"),
            )),
        }
    }

    pub fn handle_reply(&self, bytes: &[u8]) -> bool {
        let Ok(envelope) = serde_json::from_slice::<NativeReplyEnvelope>(bytes) else {
            return false;
        };
        let sender = self
            .pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&envelope.request_id);
        let Some(sender) = sender else {
            return false;
        };
        let result = if envelope.ok {
            let value = match (envelope.value, envelope.text) {
                (Some(v), _) => v,
                (None, Some(text)) => json!({ "text": text }),
                (None, None) => Value::Null,
            };
            Ok(value)
        } else {
            Err(BackendError::new(
                BackendErrorCode::Platform,
                envelope
                    .error
                    .unwrap_or_else(|| "native operation failed".into()),
            ))
        };
        sender.send(result).is_ok()
    }
}

pub fn error_code_str(code: BackendErrorCode) -> &'static str {
    match code {
        BackendErrorCode::InvalidArgument => "invalid_argument",
        BackendErrorCode::InvalidState => "invalid_state",
        BackendErrorCode::Busy => "busy",
        BackendErrorCode::PermissionDenied => "permission_denied",
        BackendErrorCode::Cancelled => "cancelled",
        BackendErrorCode::Persistence => "persistence",
        BackendErrorCode::Provider => "provider",
        BackendErrorCode::Platform => "platform",
        BackendErrorCode::Unsupported => "unsupported",
        BackendErrorCode::OutcomeUnknown => "outcome_unknown",
        BackendErrorCode::VaultLocked => "vault_locked",
        BackendErrorCode::Internal => "internal",
    }
}

struct BoundedSessionRing {
    capacity: usize,
    order: VecDeque<String>,
    members: HashSet<String>,
}

impl BoundedSessionRing {
    fn new(capacity: usize) -> Self {
        let capacity = capacity.max(1);
        Self {
            capacity,
            order: VecDeque::with_capacity(capacity.min(MAX_CANCELLED_CLIENT_SESSIONS)),
            members: HashSet::with_capacity(capacity.min(MAX_CANCELLED_CLIENT_SESSIONS)),
        }
    }

    fn contains(&self, key: &str) -> bool {
        self.members.contains(key)
    }

    fn insert(&mut self, key: String) {
        if key.is_empty() {
            return;
        }
        if self.members.insert(key.clone()) {
            self.order.push_back(key);
            if self.order.len() > self.capacity {
                if let Some(evicted) = self.order.pop_front() {
                    self.members.remove(&evicted);
                }
            }
        }
    }
}

#[derive(Clone)]
struct CancelSignal {
    token: u64,
    cancelled: Arc<AtomicBool>,
    notify: Arc<tokio::sync::Notify>,
}

impl CancelSignal {
    fn new(token: u64) -> Self {
        Self {
            token,
            cancelled: Arc::new(AtomicBool::new(false)),
            notify: Arc::new(tokio::sync::Notify::new()),
        }
    }

    fn trigger(&self) {
        self.cancelled.store(true, Ordering::Release);
        self.notify.notify_waiters();
    }

    fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }
}

#[derive(Clone)]
struct ActivePolish {
    polish_session_id: SessionId,
    signal: CancelSignal,
}

struct RegistryState {
    next_token: u64,
    client_to_core: HashMap<String, SessionId>,
    core_to_client: HashMap<SessionId, String>,
    staged_sessions: HashSet<SessionId>,
    active_staged_ops: HashMap<String, CancelSignal>,
    active_polishes: HashMap<String, ActivePolish>,
    cancelled_clients: BoundedSessionRing,
}

impl Default for RegistryState {
    fn default() -> Self {
        Self {
            next_token: 1,
            client_to_core: HashMap::new(),
            core_to_client: HashMap::new(),
            staged_sessions: HashSet::new(),
            active_staged_ops: HashMap::new(),
            active_polishes: HashMap::new(),
            cancelled_clients: BoundedSessionRing::new(MAX_CANCELLED_CLIENT_SESSIONS),
        }
    }
}

struct CancelTargets {
    core_session: Option<SessionId>,
    polish_session: Option<SessionId>,
}

struct StagedOpGuard {
    sessions: Arc<SessionRegistry>,
    client_session: String,
    signal: CancelSignal,
}

impl StagedOpGuard {
    fn is_cancelled(&self) -> bool {
        self.signal.is_cancelled() || self.sessions.is_cancelled(&self.client_session)
    }

    fn check_cancelled(&self) -> Result<(), BackendError> {
        if self.is_cancelled() {
            Err(BackendError::new(
                BackendErrorCode::Cancelled,
                "staged audio processing cancelled",
            ))
        } else {
            Ok(())
        }
    }

    fn notified(&self) -> tokio::sync::futures::Notified<'_> {
        self.signal.notify.notified()
    }
}

impl Drop for StagedOpGuard {
    fn drop(&mut self) {
        let mut state = self
            .sessions
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if state
            .active_staged_ops
            .get(&self.client_session)
            .is_some_and(|active| active.token == self.signal.token)
        {
            state.active_staged_ops.remove(&self.client_session);
        }
    }
}

struct PolishOpGuard {
    sessions: Arc<SessionRegistry>,
    client_session: String,
    polish_session_id: SessionId,
    signal: CancelSignal,
}

impl PolishOpGuard {
    fn session_id(&self) -> SessionId {
        self.polish_session_id
    }

    fn is_cancelled(&self) -> bool {
        self.signal.is_cancelled() || self.sessions.is_cancelled(&self.client_session)
    }

    fn check_cancelled(&self) -> Result<(), BackendError> {
        if self.is_cancelled() {
            Err(BackendError::new(
                BackendErrorCode::Cancelled,
                "polish session cancelled",
            ))
        } else {
            Ok(())
        }
    }

    fn notified(&self) -> tokio::sync::futures::Notified<'_> {
        self.signal.notify.notified()
    }
}

impl Drop for PolishOpGuard {
    fn drop(&mut self) {
        let mut state = self
            .sessions
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if state
            .active_polishes
            .get(&self.client_session)
            .is_some_and(|active| active.signal.token == self.signal.token)
        {
            state.active_polishes.remove(&self.client_session);
        }
    }
}

/// Maps client session identifiers to Core `SessionId`s, tracks staged/polish
/// ownership, and remembers recently cancelled client sessions in a bounded ring.
/// Bound deterministically inside `start_dictation_with_translation_target_and_observer`
/// BEFORE recorder or transcription startup — eliminating session ID mismatches,
/// cancel-before-begin races, and global staged-flag races.
///
/// The internal lock is strictly synchronous and never held across `.await`.
#[derive(Default)]
pub struct SessionRegistry {
    state: Mutex<RegistryState>,
}

impl SessionRegistry {
    #[cfg(test)]
    fn with_cancel_capacity(capacity: usize) -> Self {
        Self {
            state: Mutex::new(RegistryState {
                cancelled_clients: BoundedSessionRing::new(capacity),
                ..RegistryState::default()
            }),
        }
    }

    pub fn bind_if_not_cancelled(
        &self,
        client_session: String,
        core_session: SessionId,
        staged: bool,
    ) -> bool {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if state.cancelled_clients.contains(&client_session) {
            return false;
        }
        state
            .client_to_core
            .insert(client_session.clone(), core_session);
        state.core_to_client.insert(core_session, client_session);
        if staged {
            state.staged_sessions.insert(core_session);
        }
        true
    }

    pub fn is_cancelled(&self, client_session: &str) -> bool {
        !client_session.is_empty()
            && self
                .state
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .cancelled_clients
                .contains(client_session)
    }

    pub fn is_registered(&self, core_session: SessionId) -> bool {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .core_to_client
            .contains_key(&core_session)
    }

    pub fn is_staged(&self, core_session: SessionId) -> bool {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .staged_sessions
            .contains(&core_session)
    }

    pub fn resolve_core(&self, session: &str) -> Option<SessionId> {
        let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        Self::resolve_core_locked(&state, session)
    }

    fn resolve_core_locked(state: &RegistryState, session: &str) -> Option<SessionId> {
        if let Some(id) = state.client_to_core.get(session).copied() {
            return Some(id);
        }
        if let Ok(uuid) = Uuid::parse_str(session) {
            let core_id = SessionId::from_uuid(uuid);
            if state.core_to_client.contains_key(&core_id) {
                return Some(core_id);
            }
        }
        None
    }

    pub fn client_label(&self, core_session: SessionId) -> String {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .core_to_client
            .get(&core_session)
            .cloned()
            .unwrap_or_else(|| core_session.to_string())
    }

    pub fn remove_by_core(&self, core_session: SessionId) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state.staged_sessions.remove(&core_session);
        if let Some(client) = state.core_to_client.remove(&core_session) {
            if state.client_to_core.get(&client) == Some(&core_session) {
                state.client_to_core.remove(&client);
            }
        }
    }

    fn begin_staged_op(
        self: &Arc<Self>,
        client_session: &str,
    ) -> Result<StagedOpGuard, BackendError> {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if state.cancelled_clients.contains(client_session) {
            return Err(BackendError::new(
                BackendErrorCode::Cancelled,
                "staged audio processing cancelled",
            ));
        }
        if state.active_staged_ops.contains_key(client_session)
            || state.client_to_core.contains_key(client_session)
        {
            return Err(BackendError::new(
                BackendErrorCode::Busy,
                "staged audio session already in progress",
            ));
        }
        if state.active_staged_ops.len() >= MAX_ACTIVE_CLIENT_OPS {
            return Err(BackendError::new(
                BackendErrorCode::Busy,
                "too many active staged audio operations",
            ));
        }
        let token = state.next_token;
        state.next_token = state.next_token.wrapping_add(1).max(1);
        let signal = CancelSignal::new(token);
        state
            .active_staged_ops
            .insert(client_session.to_owned(), signal.clone());
        Ok(StagedOpGuard {
            sessions: Arc::clone(self),
            client_session: client_session.to_owned(),
            signal,
        })
    }

    fn begin_polish(
        self: &Arc<Self>,
        client_session: &str,
    ) -> Result<PolishOpGuard, BackendError> {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if state.cancelled_clients.contains(client_session) {
            return Err(BackendError::new(
                BackendErrorCode::Cancelled,
                "polish session cancelled",
            ));
        }
        if state.active_polishes.contains_key(client_session) {
            return Err(BackendError::new(
                BackendErrorCode::Busy,
                "polish session already in progress",
            ));
        }
        if state.active_polishes.len() >= MAX_ACTIVE_CLIENT_OPS {
            return Err(BackendError::new(
                BackendErrorCode::Busy,
                "too many active polish operations",
            ));
        }
        let token = state.next_token;
        state.next_token = state.next_token.wrapping_add(1).max(1);
        let polish_session_id = SessionId::new();
        let signal = CancelSignal::new(token);
        state.active_polishes.insert(
            client_session.to_owned(),
            ActivePolish {
                polish_session_id,
                signal: signal.clone(),
            },
        );
        Ok(PolishOpGuard {
            sessions: Arc::clone(self),
            client_session: client_session.to_owned(),
            polish_session_id,
            signal,
        })
    }

    fn cancel_client_session(
        &self,
        requested: &str,
        fallback_core: Option<SessionId>,
    ) -> CancelTargets {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let requested = requested.trim();
        if !requested.is_empty() {
            state.cancelled_clients.insert(requested.to_owned());
            let core_session = Self::resolve_core_locked(&state, requested);
            let canonical_client = core_session
                .and_then(|id| state.core_to_client.get(&id).cloned())
                .filter(|label| label != requested);
            if let Some(ref label) = canonical_client {
                state.cancelled_clients.insert(label.clone());
            }
            if let Some(op) = state.active_staged_ops.get(requested) {
                op.trigger();
            }
            if let Some(ref label) = canonical_client {
                if let Some(op) = state.active_staged_ops.get(label) {
                    op.trigger();
                }
            }
            let polish_session = state
                .active_polishes
                .get(requested)
                .or_else(|| {
                    canonical_client
                        .as_deref()
                        .and_then(|label| state.active_polishes.get(label))
                })
                .map(|active| {
                    active.signal.trigger();
                    active.polish_session_id
                });
            return CancelTargets {
                core_session,
                polish_session,
            };
        }

        let mut polish_session = None;
        if let Some(core_id) = fallback_core {
            if let Some(label) = state.core_to_client.get(&core_id).cloned() {
                state.cancelled_clients.insert(label.clone());
                if let Some(op) = state.active_staged_ops.get(&label) {
                    op.trigger();
                }
                if let Some(active) = state.active_polishes.get(&label) {
                    active.signal.trigger();
                    polish_session = Some(active.polish_session_id);
                }
            }
        }
        CancelTargets {
            core_session: fallback_core,
            polish_session,
        }
    }
}

/// Wraps `openless_core::ExternalAudioRecorder` and notifies Swift for live
/// microphone sessions (`nativeCaptureStart` / `nativeCaptureStop`).
pub struct IosAudioRecorder {
    inner: ExternalAudioRecorder,
    broker: Arc<NativeBroker>,
    sessions: Arc<SessionRegistry>,
}

impl IosAudioRecorder {
    pub fn new(
        recordings_dir: PathBuf,
        broker: Arc<NativeBroker>,
        sessions: Arc<SessionRegistry>,
    ) -> Self {
        Self {
            inner: ExternalAudioRecorder::with_recordings_directory(recordings_dir)
                .with_memory_first_ephemeral_archive(true),
            broker,
            sessions,
        }
    }
}

struct IosActiveRecording {
    inner: Box<dyn ActiveRecording>,
    broker: Arc<NativeBroker>,
    session_label: String,
    notify_native_capture: bool,
}

impl ActiveRecording for IosActiveRecording {
    fn archive(&self) -> Option<Arc<dyn RecordingArchive>> {
        self.inner.archive()
    }

    fn stop(self: Box<Self>) -> BoxFuture<'static, Result<(), BackendError>> {
        Box::pin(async move {
            if self.notify_native_capture {
                let _ = self
                    .broker
                    .request(
                        "nativeCaptureStop",
                        json!({ "session": self.session_label }),
                    )
                    .await;
            }
            self.inner.stop().await
        })
    }
}

impl AudioRecorder for IosAudioRecorder {
    fn start(
        &self,
        session_id: SessionId,
        context: Arc<DictationContext>,
        consumer: Arc<dyn AudioConsumer>,
        progress: Arc<dyn RecordingProgressSink>,
    ) -> BoxFuture<'static, Result<Box<dyn ActiveRecording>, BackendError>> {
        let inner_fut = self.inner.start(session_id, context, consumer, progress);
        let broker = Arc::clone(&self.broker);
        let sessions = Arc::clone(&self.sessions);
        let staged = sessions.is_staged(session_id);
        Box::pin(async move {
            let active = inner_fut.await?;
            let session_label = sessions.client_label(session_id);
            if !staged {
                if let Err(err) = broker
                    .request(
                        "nativeCaptureStart",
                        json!({ "session": session_label }),
                    )
                    .await
                {
                    let _ = active.stop().await;
                    return Err(err);
                }
            }
            Ok(Box::new(IosActiveRecording {
                inner: active,
                broker,
                session_label,
                notify_native_capture: !staged,
            }) as Box<dyn ActiveRecording>)
        })
    }

    fn feed_pcm(&self, session_id: SessionId, pcm: &[u8]) -> Result<(), BackendError> {
        self.inner.feed_pcm(session_id, pcm)
    }
}

/// Bridges `openless-core`'s `TranscriptionEngine` trait to Swift's on-device
/// `NativeSpeechService` (`"ios-sensevoice"` & `"apple-speech"`).
pub struct NativeTranscriptionEngine {
    broker: Arc<NativeBroker>,
    sessions: Arc<SessionRegistry>,
}

impl NativeTranscriptionEngine {
    pub fn new(broker: Arc<NativeBroker>, sessions: Arc<SessionRegistry>) -> Self {
        Self { broker, sessions }
    }
}

/// Aligns `nativeTranscribeFinish` IPC wait budget with Core's canonical
/// duration-scaled local ASR timeout so 30-minute recordings and history
/// retranscriptions are never truncated by a fixed 30s timeout.
pub fn native_transcribe_finish_timeout(provider: &str, duration_ms: u64) -> Duration {
    let provider_type = if provider == IOS_SENSEVOICE_CHANNEL_ID {
        IOS_SENSEVOICE_PROVIDER_TYPE
    } else {
        provider
    };
    provider_rules::native_transcribe_timeout(provider_type, duration_ms)
}

struct NativeTranscriptionSession {
    broker: Arc<NativeBroker>,
    session_label: String,
    session_cstr: CString,
    provider: &'static str,
    bytes_sent: AtomicU64,
    cancelled: Arc<AtomicBool>,
    cancel_notify: Arc<tokio::sync::Notify>,
    // Keeps multi-chunk sends contiguous per session without blocking cancel(),
    // finish(), or unrelated sessions.
    forward_lock: Mutex<()>,
}

impl AudioConsumer for NativeTranscriptionSession {
    fn consume_pcm_chunk(&self, pcm: &[u8]) {
        if self.cancelled.load(Ordering::Acquire) || pcm.is_empty() {
            return;
        }
        let _guard = self.forward_lock.lock().unwrap_or_else(|e| e.into_inner());
        let sent = self
            .broker
            .forward_pcm(&self.session_cstr, pcm, &self.cancelled);
        self.bytes_sent.fetch_add(sent as u64, Ordering::Release);
    }
}

impl TranscriptionSession for NativeTranscriptionSession {
    fn asr_call_label(&self) -> Option<openless_core::auxiliary::AsrCallLabel> {
        Some(openless_core::auxiliary::AsrCallLabel::new(
            self.provider,
            None,
        ))
    }

    fn finish(&self) -> BoxFuture<'static, Result<TranscriptOutput, BackendError>> {
        let broker = Arc::clone(&self.broker);
        let session_label = self.session_label.clone();
        let provider = self.provider;
        let bytes = self.bytes_sent.load(Ordering::Acquire);
        let duration_ms = bytes.saturating_mul(1_000) / 32_000;
        let timeout = native_transcribe_finish_timeout(provider, duration_ms);
        let cancelled = Arc::clone(&self.cancelled);
        let cancel_notify = Arc::clone(&self.cancel_notify);
        Box::pin(async move {
            let notified = cancel_notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if cancelled.load(Ordering::Acquire) {
                return Err(BackendError::new(
                    BackendErrorCode::Cancelled,
                    "native transcription cancelled",
                ));
            }
            let request = broker.request_with_timeout(
                "nativeTranscribeFinish",
                json!({
                    "session": session_label,
                    "provider": provider,
                    "durationMs": duration_ms,
                    "timeoutMs": u64::try_from(timeout.as_millis()).unwrap_or(u64::MAX),
                }),
                timeout,
            );
            let reply = tokio::select! {
                biased;
                _ = notified => {
                    return Err(BackendError::new(
                        BackendErrorCode::Cancelled,
                        "native transcription cancelled",
                    ));
                }
                reply = request => reply?,
            };
            let text = reply
                .get("text")
                .and_then(Value::as_str)
                .or_else(|| reply.as_str())
                .unwrap_or_default()
                .trim()
                .to_owned();
            Ok(TranscriptOutput { text, duration_ms })
        })
    }

    fn cancel(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        self.cancelled.store(true, Ordering::Release);
        self.cancel_notify.notify_waiters();
        let broker = Arc::clone(&self.broker);
        let session_label = self.session_label.clone();
        Box::pin(async move {
            broker.emit_event(
                "nativeTranscribeCancel",
                json!({ "session": session_label }),
            );
            Ok(())
        })
    }
}

pub fn native_provider_wire_name(provider_type: &str, provider_id: &str) -> Option<&'static str> {
    match provider_type {
        IOS_SENSEVOICE_PROVIDER_TYPE | IOS_SENSEVOICE_CHANNEL_ID => Some(IOS_SENSEVOICE_CHANNEL_ID),
        APPLE_SPEECH_PROVIDER_TYPE => Some(APPLE_SPEECH_CHANNEL_ID),
        _ => match provider_id {
            IOS_SENSEVOICE_CHANNEL_ID => Some(IOS_SENSEVOICE_CHANNEL_ID),
            APPLE_SPEECH_CHANNEL_ID => Some(APPLE_SPEECH_CHANNEL_ID),
            _ => None,
        },
    }
}

impl TranscriptionEngine for NativeTranscriptionEngine {
    fn start(
        &self,
        session_id: SessionId,
        context: Arc<DictationContext>,
        _partials: Arc<dyn TextStreamSink>,
    ) -> BoxFuture<'static, Result<Arc<dyn TranscriptionSession>, BackendError>> {
        let broker = Arc::clone(&self.broker);
        let sessions = Arc::clone(&self.sessions);
        Box::pin(async move {
            let provider =
                native_provider_wire_name(&context.asr.provider_type, &context.asr.provider_id)
                    .ok_or_else(|| {
                        BackendError::new(
                            BackendErrorCode::Unsupported,
                            format!(
                                "unsupported native iOS transcription provider: {}",
                                context.asr.provider_type
                            ),
                        )
                    })?;
            let session_label = sessions.client_label(session_id);
            let is_auxiliary = context.llm.provider_id == "auxiliary-unused-llm"
                && !sessions.is_registered(session_id);
            let language = context
                .asr
                .language
                .clone()
                .unwrap_or_else(|| "auto".into());
            let hotwords: Vec<String> = context.polish.hotwords.iter().take(100).cloned().collect();
            if let Err(err) = broker
                .request(
                    "nativeTranscribeStart",
                    json!({
                        "session": session_label,
                        "provider": provider,
                        "language": language,
                        "hotwords": hotwords,
                        "auxiliary": is_auxiliary,
                    }),
                )
                .await
            {
                broker.emit_event(
                    "nativeTranscribeCancel",
                    json!({ "session": session_label }),
                );
                return Err(err);
            }
            let session_cstr = CString::new(session_label.as_str())
                .unwrap_or_else(|_| CString::new("session").expect("static cstr"));
            Ok(Arc::new(NativeTranscriptionSession {
                broker,
                session_label,
                session_cstr,
                provider,
                bytes_sent: AtomicU64::new(0),
                cancelled: Arc::new(AtomicBool::new(false)),
                cancel_notify: Arc::new(tokio::sync::Notify::new()),
                forward_lock: Mutex::new(()),
            }) as Arc<dyn TranscriptionSession>)
        })
    }
}

struct DiscardTextStream;

impl TextStreamSink for DiscardTextStream {
    fn publish(&self, _chunk: TextStreamChunk) -> Result<(), BackendError> {
        Ok(())
    }
}

/// Evaluates whether polish and translation intents can be executed using the
/// ACTIVE pipeline mode's configured providers (Traditional -> enabled LLM channel;
/// Multimodal -> enabled Omni channel). Never advertises false cross-pipeline capability.
pub async fn evaluate_polish_translate_capabilities(
    backend: &OpenLessBackend,
    credentials: &IosCredentialStore,
) -> (bool, bool) {
    let prefs = backend.get_preferences();
    let mode = effective_pipeline_mode(prefs.multimodal_pipeline_enabled, prefs.pipeline_mode);
    match mode {
        PipelineMode::Traditional | PipelineMode::Deepseek => {
            if let Ok(status) = credentials.status(prefs.clone()).await {
                if status.llm_configured {
                    return (true, true);
                }
            }
            if let Ok(llm_channels) = credentials.list_channels(ChannelKind::Llm).await {
                for ch in llm_channels.into_iter().filter(|c| c.enabled) {
                    let cfg = credentials.credential_configuration(CredentialNamespace::Llm, &ch.id);
                    if provider_rules::llm_configured(&ch.provider_type, &cfg) {
                        return (true, true);
                    }
                }
            }
            (false, false)
        }
        PipelineMode::Multimodal => {
            if let Ok(status) = credentials.status(prefs.clone()).await {
                if status.omni_configured {
                    return (true, true);
                }
            }
            for omni in credentials
                .list_omni_channels()
                .into_iter()
                .filter(|c| c.enabled)
            {
                let ptype = if omni.provider_type.is_empty() {
                    omni.id.as_str()
                } else {
                    omni.provider_type.as_str()
                };
                let cfg = credentials.credential_configuration(CredentialNamespace::Omni, &omni.id);
                if provider_rules::omni_configured(ptype, &cfg) {
                    return (true, true);
                }
            }
            (false, false)
        }
    }
}

/// Ensures the active pipeline mode has a usable configured LLM (Traditional) or
/// Omni (Multimodal) channel selected before polish or translation runs.
async fn ensure_usable_polish_slot(
    backend: &OpenLessBackend,
    credentials: &IosCredentialStore,
) -> Result<(), BackendError> {
    let prefs = backend.get_preferences();
    let mode = effective_pipeline_mode(prefs.multimodal_pipeline_enabled, prefs.pipeline_mode);
    match mode {
        PipelineMode::Traditional | PipelineMode::Deepseek => {
            if let Ok(status) = credentials.status(prefs.clone()).await {
                if status.llm_configured {
                    return Ok(());
                }
            }
            if let Ok(llm_channels) = credentials.list_channels(ChannelKind::Llm).await {
                for ch in llm_channels.into_iter().filter(|c| c.enabled) {
                    let cfg = credentials.credential_configuration(CredentialNamespace::Llm, &ch.id);
                    if provider_rules::llm_configured(&ch.provider_type, &cfg) {
                        let _ = backend.set_active_provider(ProviderSlot::Llm, ch.id).await;
                        return Ok(());
                    }
                }
            }
        }
        PipelineMode::Multimodal => {
            if let Ok(status) = credentials.status(prefs.clone()).await {
                if status.omni_configured {
                    return Ok(());
                }
            }
            for omni in credentials
                .list_omni_channels()
                .into_iter()
                .filter(|c| c.enabled)
            {
                let ptype = if omni.provider_type.is_empty() {
                    omni.id.as_str()
                } else {
                    omni.provider_type.as_str()
                };
                let cfg = credentials.credential_configuration(CredentialNamespace::Omni, &omni.id);
                if provider_rules::omni_configured(ptype, &cfg) {
                    let _ = backend.set_active_provider(ProviderSlot::Omni, omni.id).await;
                    return Ok(());
                }
            }
        }
    }
    Ok(())
}

fn style_pack_uses_llm(pack: &openless_core::style_packs::StylePack) -> bool {
    if pack.base_mode != PolishMode::Raw {
        return true;
    }
    let default_raw =
        openless_core::style_packs::default_style_system_prompt_for_mode(PolishMode::Raw);
    !pack.prompt.trim().is_empty() && pack.prompt.trim() != default_raw.trim()
}

fn resolve_explicit_translation_target(
    backend: &OpenLessBackend,
    requested: Option<String>,
) -> Option<String> {
    let from_arg = requested
        .as_deref()
        .map(openless_core::settings::canonical_translation_target)
        .filter(|s| !s.is_empty());
    if from_arg.is_some() {
        return from_arg;
    }
    let (targets, default_lang) = backend.list_translation_targets();
    let default_canonical = openless_core::settings::canonical_translation_target(&default_lang);
    if !default_canonical.is_empty() {
        return Some(default_canonical);
    }
    targets
        .into_iter()
        .map(|t| openless_core::settings::canonical_translation_target(&t))
        .find(|t| !t.is_empty())
}

/// Extracts raw 16kHz Int16 mono PCM bytes from either a raw `.pcm` file or a
/// canonical RIFF/WAV file.
pub async fn read_staged_pcm_bytes(path: PathBuf) -> Result<Vec<u8>, BackendError> {
    tokio::task::spawn_blocking(move || read_pcm_file(&path))
        .await
        .map_err(|_| BackendError::new(BackendErrorCode::Internal, "staged audio reader failed"))?
}

fn read_pcm_file(path: &std::path::Path) -> Result<Vec<u8>, BackendError> {
    let bytes = std::fs::read(path).map_err(|err| {
        BackendError::new(
            BackendErrorCode::InvalidArgument,
            format!("unable to read staged audio file: {err}"),
        )
    })?;
    extract_pcm_from_bytes(bytes)
}

pub fn extract_pcm_from_bytes(bytes: Vec<u8>) -> Result<Vec<u8>, BackendError> {
    let pcm = if bytes.len() >= 44 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WAVE" {
        // Walk RIFF chunks to find the `data` chunk safely.
        let mut offset = 12usize;
        let mut found = None;
        while offset + 8 <= bytes.len() {
            let chunk_id = &bytes[offset..offset + 4];
            let chunk_len = u32::from_le_bytes([
                bytes[offset + 4],
                bytes[offset + 5],
                bytes[offset + 6],
                bytes[offset + 7],
            ]) as usize;
            let data_start = offset + 8;
            let data_end = data_start.saturating_add(chunk_len).min(bytes.len());
            if chunk_id == b"data" {
                found = Some(bytes[data_start..data_end].to_vec());
                break;
            }
            offset = data_end + (chunk_len % 2);
        }
        found.unwrap_or_else(|| bytes[44..].to_vec())
    } else {
        bytes
    };
    if pcm.is_empty() || !pcm.len().is_multiple_of(2) {
        return Err(BackendError::new(
            BackendErrorCode::InvalidArgument,
            "staged audio must contain non-empty 16-bit PCM samples",
        ));
    }
    Ok(pcm)
}

pub struct VoiceController {
    backend: Arc<OpenLessBackend>,
    credentials: Arc<IosCredentialStore>,
    broker: Arc<NativeBroker>,
    sessions: Arc<SessionRegistry>,
    polisher: Arc<SharedAuxiliaryTextPolisher>,
}

impl VoiceController {
    pub fn new(
        backend: Arc<OpenLessBackend>,
        credentials: Arc<IosCredentialStore>,
        broker: Arc<NativeBroker>,
        sessions: Arc<SessionRegistry>,
        polisher: Arc<SharedAuxiliaryTextPolisher>,
    ) -> Self {
        Self {
            backend,
            credentials,
            broker,
            sessions,
            polisher,
        }
    }

    fn resolve_session(&self, session: &str) -> Option<SessionId> {
        if session.is_empty() {
            self.backend.snapshot().dictation.session_id
        } else {
            self.sessions.resolve_core(session)
        }
    }

    pub fn feed_pcm(&self, session: &str, pcm: &[u8]) -> Result<(), BackendError> {
        let core_session = self.resolve_session(session).ok_or_else(|| {
            BackendError::new(
                BackendErrorCode::InvalidState,
                "no matching dictation session for PCM feed",
            )
        })?;
        self.backend.feed_external_pcm(core_session, pcm)
    }

    async fn begin_session(
        &self,
        client_session: &str,
        options: DictationStartOptions,
        target_language: Option<String>,
        staged: bool,
    ) -> Result<SessionId, BackendError> {
        if self.sessions.is_cancelled(client_session) {
            return Err(BackendError::new(
                BackendErrorCode::Cancelled,
                "dictation session cancelled before start",
            ));
        }
        let mut reserved = None;
        let result = self
            .backend
            .start_dictation_with_translation_target_and_observer(options, target_language, |id| {
                if !self
                    .sessions
                    .bind_if_not_cancelled(client_session.to_owned(), id, staged)
                {
                    return Err(BackendError::new(
                        BackendErrorCode::Cancelled,
                        "dictation session cancelled during start",
                    ));
                }
                reserved = Some(id);
                Ok(())
            })
            .await;
        match result {
            Ok(id) => {
                if self.sessions.is_cancelled(client_session) {
                    let _ = self.backend.cancel_dictation(Some(id)).await;
                    self.sessions.remove_by_core(id);
                    return Err(BackendError::new(
                        BackendErrorCode::Cancelled,
                        "dictation session cancelled during start",
                    ));
                }
                Ok(id)
            }
            Err(err) => {
                if let Some(id) = reserved {
                    self.sessions.remove_by_core(id);
                }
                if self.sessions.is_cancelled(client_session) {
                    return Err(BackendError::new(
                        BackendErrorCode::Cancelled,
                        "dictation session cancelled during start",
                    ));
                }
                Err(err)
            }
        }
    }

    pub async fn start_dictation(&self, args: Value) -> Result<Value, BackendError> {
        let client_session = args["session"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| Uuid::new_v4().to_string());
        let mode = args["mode"].as_str().unwrap_or("dictation");
        let is_translation = mode.eq_ignore_ascii_case("translation");
        let style_pack_id = args["stylePackId"]
            .as_str()
            .or_else(|| args["stylePackID"].as_str())
            .filter(|s| !s.trim().is_empty())
            .map(str::to_owned);
        let target_language = args["targetLanguage"]
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .map(str::to_owned);
        let staged_audio_path = args["stagedAudioPath"]
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .map(PathBuf::from);

        let staged_op = if staged_audio_path.is_some() {
            Some(self.sessions.begin_staged_op(&client_session)?)
        } else {
            if self.sessions.is_cancelled(&client_session) {
                return Err(BackendError::new(
                    BackendErrorCode::Cancelled,
                    "dictation session cancelled before start",
                ));
            }
            None
        };

        if let Some(override_provider) = args["providerOverride"]
            .as_str()
            .filter(|s| !s.trim().is_empty())
        {
            let resolved = crate::providers::resolve_asr_channel_id(
                &self.credentials,
                override_provider,
            )
            .await?;
            if staged_op
                .as_ref()
                .is_some_and(StagedOpGuard::is_cancelled)
                || self.sessions.is_cancelled(&client_session)
            {
                return Err(BackendError::new(
                    BackendErrorCode::Cancelled,
                    "dictation session cancelled before start",
                ));
            }
            self.backend
                .set_active_provider(ProviderSlot::Asr, resolved)
                .await?;
        }

        let resolved_target_language = if is_translation {
            resolve_explicit_translation_target(&self.backend, target_language)
        } else {
            target_language
        };
        let is_translation =
            self.is_effective_translation(is_translation, resolved_target_language.as_deref());
        if is_translation {
            let (_, can_translate) =
                evaluate_polish_translate_capabilities(&self.backend, &self.credentials).await;
            if !can_translate {
                return Err(BackendError::new(
                    BackendErrorCode::InvalidState,
                    "translation requires a configured LLM or Omni provider",
                ));
            }
            ensure_usable_polish_slot(&self.backend, &self.credentials).await?;
        } else if style_pack_id.as_deref() != Some("builtin.raw") {
            let _ = ensure_usable_polish_slot(&self.backend, &self.credentials).await;
        }

        if let (Some(audio_path), Some(op)) = (staged_audio_path, staged_op) {
            op.check_cancelled()?;
            return self
                .process_staged_audio_inner(
                    client_session,
                    audio_path,
                    is_translation,
                    style_pack_id,
                    resolved_target_language,
                    op,
                )
                .await;
        }

        let options = DictationStartOptions {
            translation_requested: is_translation,
            audio_source: DictationAudioSource::External,
            insert_text: false,
            output_target: DictationOutputTarget::ForegroundApp,
            style_pack_id: style_pack_id.clone(),
            ..DictationStartOptions::default()
        };

        let core_session = self
            .begin_session(&client_session, options, resolved_target_language, false)
            .await?;
        // Fire-and-forget DNS + TCP + TLS + HTTP/2 pre-warm for cloud polish/translate
        // while the user is speaking so post-stop LLM latency skips handshake RTT (~150-400ms).
        if is_translation || style_pack_id.as_deref() != Some("builtin.raw") {
            self.spawn_llm_connection_prewarm();
        }
        self.broker.emit_event(
            "dictationProgress",
            json!({
                "session": client_session,
                "stage": "recording",
                "detail": "recording started",
            }),
        );
        Ok(json!({
            "session": client_session,
            "coreSessionId": core_session.to_string(),
        }))
    }

    /// Lightweight fire-and-forget TLS + keep-alive connection pre-warmer that runs
    /// while the user speaks so `reqwest`'s pooled client already holds a hot
    /// socket when polish/translation fires after ASR completes.
    fn spawn_llm_connection_prewarm(&self) {
        let prefs = self.backend.get_preferences();
        let mode = effective_pipeline_mode(prefs.multimodal_pipeline_enabled, prefs.pipeline_mode);
        let endpoint = match mode {
            PipelineMode::Traditional | PipelineMode::Deepseek => self
                .credentials
                .cached_endpoint(CredentialNamespace::Llm, &prefs.active_llm_provider),
            PipelineMode::Multimodal => self
                .credentials
                .cached_endpoint(CredentialNamespace::Omni, &prefs.active_omni_provider),
        };
        let Some(base_url) = endpoint else {
            return;
        };
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            handle.spawn(async move {
                match mode {
                    PipelineMode::Traditional | PipelineMode::Deepseek => {
                        openless_core::net::prewarm_llm_origin(&base_url).await
                    }
                    PipelineMode::Multimodal => {
                        openless_core::net::prewarm_omni_origin(&base_url).await
                    }
                }
            });
        }
    }

    pub async fn finish_dictation(&self, args: Value) -> Result<Value, BackendError> {
        let requested = args["session"].as_str().unwrap_or_default().trim();
        if !requested.is_empty() && self.sessions.is_cancelled(requested) {
            return Err(BackendError::new(
                BackendErrorCode::Cancelled,
                "dictation session cancelled",
            ));
        }
        let core_session = self.resolve_session(requested).ok_or_else(|| {
            BackendError::new(
                BackendErrorCode::InvalidState,
                "no matching dictation session to finish",
            )
        })?;
        let label = self.sessions.client_label(core_session);

        self.broker.emit_event(
            "dictationProgress",
            json!({
                "session": label,
                "stage": "processing",
                "detail": "transcribing and polishing",
            }),
        );

        self.finalize_dictation(core_session, label).await
    }

    fn session_recording_archived(&self, core_session: SessionId) -> bool {
        let id = core_session.to_string();
        let wav = self
            .backend
            .data_dir()
            .join("recordings")
            .join(format!("{id}.wav"));
        if !wav.is_file() {
            return false;
        }
        self.backend.list_history().ok().is_some_and(|items| {
            items
                .iter()
                .any(|item| item.id == id && item.has_audio_recording == Some(true))
        })
    }

    async fn finalize_dictation(
        &self,
        core_session: SessionId,
        label: String,
    ) -> Result<Value, BackendError> {
        if self.sessions.is_cancelled(&label) {
            let _ = self.backend.cancel_dictation(Some(core_session)).await;
            self.sessions.remove_by_core(core_session);
            return Err(BackendError::new(
                BackendErrorCode::Cancelled,
                "dictation session cancelled",
            ));
        }

        // Never hold any registry lock across the async dictation finish so
        // cancellation and next-session preemption remain immediately responsive.
        let result = self.backend.stop_dictation_session_fast(core_session).await;
        let cancelled = self.sessions.is_cancelled(&label);
        if result.is_err() || cancelled {
            // Finalization can fail before the core relinquishes its capture reservation.
            // Keep the mapping until the same session has been retired.
            let _ = self.backend.cancel_dictation(Some(core_session)).await;
        }
        self.sessions.remove_by_core(core_session);

        if cancelled || self.sessions.is_cancelled(&label) {
            return Err(BackendError::new(
                BackendErrorCode::Cancelled,
                "dictation session cancelled",
            ));
        }

        match result {
            Ok(outcome) => {
                let polish_applied = !outcome.polish_failed
                    && (outcome.polished_text != outcome.raw_text || outcome.polish_source.is_some());
                let history_id = outcome.session_id.to_string();
                let payload = json!({
                    "session": label,
                    "rawText": outcome.raw_text,
                    "finalText": outcome.polished_text,
                    "polishApplied": polish_applied,
                    "polishFailed": outcome.polish_failed,
                    "errorMessage": outcome.polish_failed.then_some("润色未完成，原文已保留"),
                    "historyId": history_id,
                    "durationMs": outcome.duration_ms,
                });
                self.broker.emit_event("dictationFinished", payload.clone());
                Ok(payload)
            }
            Err(mut err) => {
                let audio_archived = self.session_recording_archived(core_session);
                if audio_archived {
                    mark_error_audio_archived(&mut err, core_session);
                }
                self.broker.emit_event(
                    "dictationFailed",
                    json!({
                        "session": label,
                        "error": err.message,
                        "audioArchived": audio_archived,
                        "historyId": audio_archived.then(|| core_session.to_string()),
                    }),
                );
                Err(err)
            }
        }
    }

    pub async fn cancel_dictation(&self, args: Value) -> Result<Value, BackendError> {
        let requested = args["session"].as_str().unwrap_or_default().trim();
        let fallback_core = if requested.is_empty() {
            self.backend.snapshot().dictation.session_id
        } else {
            None
        };
        let targets = self
            .sessions
            .cancel_client_session(requested, fallback_core);
        if let Some(polish_id) = targets.polish_session {
            let _ = self.polisher.cancel(polish_id).await;
        }
        if let Some(session_id) = targets.core_session {
            let _ = self.backend.cancel_dictation(Some(session_id)).await;
            self.sessions.remove_by_core(session_id);
        }
        Ok(json!({ "cancelled": true }))
    }

    pub async fn process_staged_audio(&self, args: Value) -> Result<Value, BackendError> {
        let client_session = args["session"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| Uuid::new_v4().to_string());
        let audio_path = args["audioPath"]
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .map(PathBuf::from)
            .ok_or_else(|| {
                BackendError::new(
                    BackendErrorCode::InvalidArgument,
                    "audioPath is required",
                )
            })?;
        let op = self.sessions.begin_staged_op(&client_session)?;
        let mode = args["mode"].as_str().unwrap_or("dictation");
        let is_translation = mode.eq_ignore_ascii_case("translation");
        let style_pack_id = args["stylePackId"]
            .as_str()
            .or_else(|| args["stylePackID"].as_str())
            .filter(|s| !s.trim().is_empty())
            .map(str::to_owned);
        let target_language = args["targetLanguage"]
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .map(str::to_owned);

        let resolved_target_language = if is_translation {
            resolve_explicit_translation_target(&self.backend, target_language)
        } else {
            target_language
        };
        let is_translation =
            self.is_effective_translation(is_translation, resolved_target_language.as_deref());
        if is_translation {
            let (_, can_translate) =
                evaluate_polish_translate_capabilities(&self.backend, &self.credentials).await;
            op.check_cancelled()?;
            if !can_translate {
                return Err(BackendError::new(
                    BackendErrorCode::InvalidState,
                    "translation requires a configured LLM or Omni provider",
                ));
            }
            ensure_usable_polish_slot(&self.backend, &self.credentials).await?;
            op.check_cancelled()?;
        } else if style_pack_id.as_deref() != Some("builtin.raw") {
            let _ = ensure_usable_polish_slot(&self.backend, &self.credentials).await;
            op.check_cancelled()?;
        }

        self.process_staged_audio_inner(
            client_session,
            audio_path,
            is_translation,
            style_pack_id,
            resolved_target_language,
            op,
        )
        .await
    }

    async fn process_staged_audio_inner(
        &self,
        client_session: String,
        audio_path: PathBuf,
        is_translation: bool,
        style_pack_id: Option<String>,
        target_language: Option<String>,
        op: StagedOpGuard,
    ) -> Result<Value, BackendError> {
        let pcm = {
            let notified = op.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            op.check_cancelled()?;
            tokio::select! {
                biased;
                _ = notified => {
                    return Err(BackendError::new(
                        BackendErrorCode::Cancelled,
                        "staged audio processing cancelled",
                    ));
                }
                pcm = read_staged_pcm_bytes(audio_path) => pcm?,
            }
        };
        op.check_cancelled()?;

        let options = DictationStartOptions {
            translation_requested: is_translation,
            audio_source: DictationAudioSource::External,
            insert_text: false,
            output_target: DictationOutputTarget::ForegroundApp,
            style_pack_id,
            ..DictationStartOptions::default()
        };

        let core_session = self
            .begin_session(&client_session, options, target_language, true)
            .await?;

        self.broker.emit_event(
            "dictationProgress",
            json!({
                "session": client_session,
                "stage": "processing",
                "detail": "streaming staged audio",
            }),
        );

        // Stream 16 KiB chunks (0.5s of 16kHz 16-bit mono PCM) through Core's recorder/pipeline.
        for chunk in pcm.chunks(16 * 1024) {
            if op.is_cancelled() {
                let _ = self.backend.cancel_dictation(Some(core_session)).await;
                self.sessions.remove_by_core(core_session);
                return Err(BackendError::new(
                    BackendErrorCode::Cancelled,
                    "staged audio processing cancelled",
                ));
            }
            if let Err(err) = self.backend.feed_external_pcm(core_session, chunk) {
                let _ = self.backend.cancel_dictation(Some(core_session)).await;
                self.sessions.remove_by_core(core_session);
                if !op.is_cancelled() {
                    self.broker.emit_event(
                        "dictationFailed",
                        json!({
                            "session": client_session,
                            "error": err.message,
                            "audioArchived": false,
                        }),
                    );
                }
                return Err(err);
            }
        }

        // Release the pre-finish staged slot before entering async finish; from
        // this point `client_to_core` and `cancelled_clients` own cancellation.
        drop(op);
        self.finalize_dictation(core_session, client_session).await
    }

    fn is_effective_translation(&self, requested: bool, target: Option<&str>) -> bool {
        requested
            && openless_core::shared_types::translation_effective(
                requested,
                target.unwrap_or_default(),
                &self.backend.get_preferences().working_languages,
            )
    }

    pub async fn polish_text(&self, args: Value) -> Result<Value, BackendError> {
        let client_session = args["session"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        let polish_op = match client_session.as_deref() {
            Some(label) => Some(self.sessions.begin_polish(label)?),
            None => None,
        };
        let raw_input = args["text"]
            .as_str()
            .ok_or_else(|| BackendError::new(BackendErrorCode::InvalidArgument, "text is required"))?;
        let raw_trimmed = raw_input.trim().to_owned();
        if raw_trimmed.is_empty() {
            return Err(BackendError::new(
                BackendErrorCode::InvalidArgument,
                "text must not be empty",
            ));
        }

        let mode = args["mode"].as_str().unwrap_or("dictation");
        let is_translation = mode.eq_ignore_ascii_case("translation");
        let style_pack_id = args["stylePackId"]
            .as_str()
            .or_else(|| args["stylePackID"].as_str())
            .filter(|s| !s.trim().is_empty())
            .map(str::to_owned);
        let target_language = args["targetLanguage"]
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .map(str::to_owned);
        let record_history = args["recordHistory"].as_bool().unwrap_or(true);
        let duration_ms = args["durationMs"].as_u64().unwrap_or(0);
        let skip_corrections = args["skipCorrections"].as_bool().unwrap_or(false);
        let asr_provider_override = args["asrProvider"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        let final_text_override = args["finalText"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);

        // Apply deterministic user correction rules first (unless already applied in cold keyboard).
        let corrected = if skip_corrections {
            final_text_override.unwrap_or_else(|| raw_trimmed.clone())
        } else {
            let rules: Vec<_> = self
                .backend
                .list_correction_rules()
                .unwrap_or_default()
                .into_iter()
                .filter(|r| r.enabled)
                .collect();
            apply_correction_rules(&raw_trimmed, &rules)
        };

        let target = resolve_explicit_translation_target(&self.backend, target_language);
        let is_translation = self.is_effective_translation(is_translation, target.as_deref());
        let (can_polish, can_translate) =
            evaluate_polish_translate_capabilities(&self.backend, &self.credentials).await;
        if let Some(ref op) = polish_op {
            op.check_cancelled()?;
        }
        if is_translation && !can_translate {
            return Err(BackendError::new(
                BackendErrorCode::InvalidState,
                "translation requires a configured LLM or Omni provider",
            ));
        }
        if is_translation || can_polish {
            let _ = ensure_usable_polish_slot(&self.backend, &self.credentials).await;
            if let Some(ref op) = polish_op {
                op.check_cancelled()?;
            }
        }

        let prefs = self.backend.get_preferences();
        let effective_style_id = style_pack_id
            .clone()
            .unwrap_or_else(|| prefs.active_style_pack_id.clone());
        let style_pack = self
            .backend
            .get_style_pack(&effective_style_id)
            .or_else(|_| self.backend.get_active_style_pack(&prefs.active_style_pack_id))?;

        let should_run_model =
            is_translation || (can_polish && style_pack_uses_llm(&style_pack));

        let mut final_text = corrected.clone();
        let mut polish_applied = false;
        let mut llm_provider_used = None;
        let mut llm_model_used = None;

        if should_run_model {
            let options = DictationStartOptions {
                translation_requested: is_translation,
                audio_source: DictationAudioSource::External,
                insert_text: false,
                output_target: DictationOutputTarget::ForegroundApp,
                style_pack_id: Some(style_pack.id.clone()),
                ..DictationStartOptions::default()
            };
            let base_ctx = self.backend.capture_host_dictation_context(options).await?;
            if let Some(ref op) = polish_op {
                op.check_cancelled()?;
            }
            let mut ctx = (*base_ctx).clone();
            ctx.pipeline_mode =
                effective_pipeline_mode(prefs.multimodal_pipeline_enabled, prefs.pipeline_mode);

            if is_translation {
                ctx.apply_session_translation_target(target.unwrap_or_default(), true);
                if ctx.polish.translation_active && ctx.polish.mode == PolishMode::Raw {
                    ctx.polish.mode = PolishMode::Light;
                }
            }

            llm_provider_used = if ctx.pipeline_mode == PipelineMode::Multimodal {
                Some(ctx.omni.provider_id.clone())
            } else {
                Some(ctx.llm.provider_id.clone())
            };
            llm_model_used = if ctx.pipeline_mode == PipelineMode::Multimodal {
                ctx.omni.model.clone()
            } else {
                ctx.llm.model.clone()
            };

            let polish_session_id = polish_op
                .as_ref()
                .map(PolishOpGuard::session_id)
                .unwrap_or_else(SessionId::new);
            let output = if let Some(ref op) = polish_op {
                let notified = op.notified();
                tokio::pin!(notified);
                notified.as_mut().enable();
                op.check_cancelled()?;
                let polish_fut = self.polisher.polish(
                    polish_session_id,
                    Arc::new(ctx),
                    corrected.clone(),
                    Arc::new(DiscardTextStream),
                );
                tokio::select! {
                    biased;
                    _ = notified => {
                        let _ = self.polisher.cancel(polish_session_id).await;
                        return Err(BackendError::new(
                            BackendErrorCode::Cancelled,
                            "polish session cancelled",
                        ));
                    }
                    res = polish_fut => res?,
                }
            } else {
                self.polisher
                    .polish(
                        polish_session_id,
                        Arc::new(ctx),
                        corrected.clone(),
                        Arc::new(DiscardTextStream),
                    )
                    .await?
            };
            if let Some(ref op) = polish_op {
                op.check_cancelled()?;
            }
            let cleaned = output.text.trim();
            if !cleaned.is_empty() {
                final_text = cleaned.to_owned();
                polish_applied = true;
            }
        }

        if let Some(ref op) = polish_op {
            op.check_cancelled()?;
        }

        if args["requirePolish"].as_bool() == Some(true) {
            // The keyboard already recorded the original utterance. A disabled
            // model or an empty answer must keep the draft available for retry.
            if !polish_applied {
                return Err(BackendError::new(
                    BackendErrorCode::Provider,
                    "polishing did not return a result",
                ));
            }
        } else {
            let _ = self.backend.record_vocabulary_hits(&final_text);
        }

        let history_id = if record_history {
            let id = Uuid::new_v4().to_string();
            let entry = DictationSession {
                id: id.clone(),
                created_at: chrono::Utc::now().to_rfc3339(),
                source: HistorySource::default(),
                raw_transcript: raw_trimmed.clone(),
                asr_transcript: Some(raw_trimmed.clone()),
                final_text: final_text.clone(),
                mode: if is_translation || polish_applied {
                    style_pack.base_mode
                } else {
                    PolishMode::Raw
                },
                style_pack_id: Some(style_pack.id.clone()),
                translation_active: is_translation,
                polish_source: polish_applied.then(|| "core_polish".into()),
                app_bundle_id: None,
                app_name: None,
                insert_status: HistoryInsertStatus::Inserted,
                error_code: None,
                duration_ms: (duration_ms > 0).then_some(duration_ms),
                dictionary_entry_count: None,
                has_audio_recording: Some(false),
                asr_provider: Some(
                    asr_provider_override.unwrap_or_else(|| prefs.active_asr_provider.clone()),
                ),
                asr_model: None,
                llm_provider: llm_provider_used,
                llm_model: llm_model_used,
                pipeline_mode: Some(
                    if effective_pipeline_mode(
                        prefs.multimodal_pipeline_enabled,
                        prefs.pipeline_mode,
                    ) == PipelineMode::Multimodal
                    {
                        "multimodal".into()
                    } else {
                        "traditional".into()
                    },
                ),
                asr_ms: None,
                polish_ms: None,
                references: Vec::new(),
            };
            let _ = self.backend.append_history(
                entry,
                prefs.history_retention_days,
                prefs.history_max_entries,
            );
            let today = chrono::Utc::now().format("%Y-%m-%d").to_string();
            let _ = self.backend.record_activity(
                &today,
                final_text.chars().count() as u64,
                duration_ms,
            );
            Some(id)
        } else {
            None
        };

        Ok(json!({
            "rawText": raw_trimmed,
            "finalText": final_text,
            "polishApplied": polish_applied,
            "historyId": history_id,
        }))
    }
}

fn mark_error_audio_archived(err: &mut BackendError, core_session: SessionId) {
    let details = err
        .details
        .get_or_insert_with(|| json!({}))
        .as_object_mut();
    if let Some(map) = details {
        map.insert("audioArchived".into(), json!(true));
        map.insert("historyId".into(), json!(core_session.to_string()));
        let has_reason = map
            .get("reason")
            .and_then(Value::as_str)
            .is_some_and(|s| !s.trim().is_empty());
        if !has_reason {
            map.insert("reason".into(), json!("audio_archived"));
        }
    }
}

#[cfg(test)]
mod tests;
