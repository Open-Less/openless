//! Voice dictation, native local ASR bridge (`ios-sensevoice` & `apple-speech`),
//! staged PCM processing, and direct polish/translation orchestration.

use std::collections::{HashMap, HashSet};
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
                let wire_code = reason.unwrap_or_else(|| error_code_str(err.code));
                json!({
                    "kind": "response",
                    "id": id,
                    "ok": false,
                    "error": err.message,
                    "code": wire_code,
                    "errorCode": error_code_str(err.code),
                })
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

    pub async fn request(&self, event: &str, mut payload: Value) -> Result<Value, BackendError> {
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
        self.emit_event(event, payload);

        let awaited = tokio::time::timeout(Duration::from_secs(30), rx).await;
        self.pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&request_id);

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

/// Maps client session identifiers to Core `SessionId`s and tracks whether a
/// session uses staged audio (skipping live microphone capture callbacks).
/// Bound deterministically inside `start_dictation_with_translation_target_and_observer`
/// BEFORE recorder or transcription startup — eliminating session ID mismatches
/// and global staged-flag races.
#[derive(Default)]
pub struct SessionRegistry {
    client_to_core: Mutex<HashMap<String, SessionId>>,
    core_to_client: Mutex<HashMap<SessionId, String>>,
    staged_sessions: Mutex<HashSet<SessionId>>,
}

impl SessionRegistry {
    pub fn bind(&self, client_session: String, core_session: SessionId, staged: bool) {
        self.client_to_core
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(client_session.clone(), core_session);
        self.core_to_client
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(core_session, client_session);
        if staged {
            self.staged_sessions
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(core_session);
        }
    }

    pub fn is_registered(&self, core_session: SessionId) -> bool {
        self.core_to_client
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains_key(&core_session)
    }

    pub fn is_staged(&self, core_session: SessionId) -> bool {
        self.staged_sessions
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains(&core_session)
    }

    pub fn resolve_core(&self, session: &str) -> Option<SessionId> {
        if let Some(id) = self
            .client_to_core
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(session)
            .copied()
        {
            return Some(id);
        }
        if let Ok(uuid) = Uuid::parse_str(session) {
            let core_id = SessionId::from_uuid(uuid);
            if self
                .core_to_client
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .contains_key(&core_id)
            {
                return Some(core_id);
            }
        }
        None
    }

    pub fn client_label(&self, core_session: SessionId) -> String {
        self.core_to_client
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&core_session)
            .cloned()
            .unwrap_or_else(|| core_session.to_string())
    }

    pub fn remove_by_core(&self, core_session: SessionId) {
        self.staged_sessions
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&core_session);
        if let Some(client) = self
            .core_to_client
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&core_session)
        {
            let mut clients = self
                .client_to_core
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if clients.get(&client) == Some(&core_session) {
                clients.remove(&client);
            }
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

struct NativeTranscriptionSession {
    broker: Arc<NativeBroker>,
    session_label: String,
    session_cstr: CString,
    provider: &'static str,
    bytes_sent: AtomicU64,
    cancelled: AtomicBool,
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
        Box::pin(async move {
            let reply = broker
                .request(
                    "nativeTranscribeFinish",
                    json!({
                        "session": session_label,
                        "provider": provider,
                    }),
                )
                .await?;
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
            broker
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
                .await?;
            let session_cstr = CString::new(session_label.as_str())
                .unwrap_or_else(|_| CString::new("session").expect("static cstr"));
            Ok(Arc::new(NativeTranscriptionSession {
                broker,
                session_label,
                session_cstr,
                provider,
                bytes_sent: AtomicU64::new(0),
                cancelled: AtomicBool::new(false),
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
        let mut reserved = None;
        let result = self
            .backend
            .start_dictation_with_translation_target_and_observer(options, target_language, |id| {
                self.sessions.bind(client_session.to_owned(), id, staged);
                reserved = Some(id);
                Ok(())
            })
            .await;
        if result.is_err() {
            if let Some(id) = reserved {
                self.sessions.remove_by_core(id);
            }
        }
        result
    }

    pub async fn start_dictation(&self, args: Value) -> Result<Value, BackendError> {
        let client_session = args["session"]
            .as_str()
            .filter(|s| !s.trim().is_empty())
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

        if let Some(override_provider) = args["providerOverride"]
            .as_str()
            .filter(|s| !s.trim().is_empty())
        {
            let resolved = crate::providers::resolve_asr_channel_id(
                &self.credentials,
                override_provider,
            )
            .await?;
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

        if let Some(audio_path) = staged_audio_path {
            return self
                .process_staged_audio_inner(
                    client_session,
                    audio_path,
                    is_translation,
                    style_pack_id,
                    resolved_target_language,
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
        let requested = args["session"].as_str().unwrap_or_default();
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

    async fn finalize_dictation(
        &self,
        core_session: SessionId,
        label: String,
    ) -> Result<Value, BackendError> {
        let result = self.backend.stop_dictation_session_fast(core_session).await;
        if result.is_err() {
            // Finalization can fail before the core relinquishes its capture reservation.
            // Keep the mapping until the same session has been retired.
            let _ = self.backend.cancel_dictation(Some(core_session)).await;
        }
        self.sessions.remove_by_core(core_session);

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
            Err(err) => {
                self.broker.emit_event(
                    "dictationFailed",
                    json!({
                        "session": label,
                        "error": err.message,
                    }),
                );
                Err(err)
            }
        }
    }

    pub async fn cancel_dictation(&self, args: Value) -> Result<Value, BackendError> {
        let requested = args["session"].as_str().unwrap_or_default();
        if let Some(session_id) = self.resolve_session(requested) {
            let _ = self.backend.cancel_dictation(Some(session_id)).await;
            self.sessions.remove_by_core(session_id);
        }
        Ok(json!({ "cancelled": true }))
    }

    pub async fn process_staged_audio(&self, args: Value) -> Result<Value, BackendError> {
        let client_session = args["session"]
            .as_str()
            .filter(|s| !s.trim().is_empty())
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

        self.process_staged_audio_inner(
            client_session,
            audio_path,
            is_translation,
            style_pack_id,
            resolved_target_language,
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
    ) -> Result<Value, BackendError> {
        let pcm = read_staged_pcm_bytes(audio_path).await?;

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
            if let Err(err) = self.backend.feed_external_pcm(core_session, chunk) {
                let _ = self.backend.cancel_dictation(Some(core_session)).await;
                self.sessions.remove_by_core(core_session);
                self.broker.emit_event(
                    "dictationFailed",
                    json!({
                        "session": client_session,
                        "error": err.message,
                    }),
                );
                return Err(err);
            }
        }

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
        if is_translation && !can_translate {
            return Err(BackendError::new(
                BackendErrorCode::InvalidState,
                "translation requires a configured LLM or Omni provider",
            ));
        }
        if is_translation || can_polish {
            let _ = ensure_usable_polish_slot(&self.backend, &self.credentials).await;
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

            let output = self
                .polisher
                .polish(
                    SessionId::new(),
                    Arc::new(ctx),
                    corrected.clone(),
                    Arc::new(DiscardTextStream),
                )
                .await?;
            let cleaned = output.text.trim();
            if !cleaned.is_empty() {
                final_text = cleaned.to_owned();
                polish_applied = true;
            }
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
