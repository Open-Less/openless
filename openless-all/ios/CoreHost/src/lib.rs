//! The iOS host owns only native adapters and executor/FFI lifetime.
//! Session, cancellation, history and insertion orchestration remain in Core.
use futures_util::future::BoxFuture;
use openless_core::credentials::{ChannelKind, ChannelMutation, ProviderSlot};
use openless_core::provider_registry::{
    DictationEngineRouter, TextPolisherRouter, TranscriptionRouter,
};
use openless_core::{
    SharedCloudTextPolisher, SharedCloudTranscriptionEngine, SharedOmniDictationEngine,
    SHARED_CLOUD_ASR_PROVIDER_TYPES, SHARED_CLOUD_LLM_PROVIDER_TYPES, SHARED_OMNI_PROVIDER_TYPES,
};
mod account_sync;
mod control;
mod credentials;
mod library;
mod vocabulary_bridge;
mod recording_maintenance;
mod recordings;
mod selection;
mod style_library;
mod voice_intent;
use control::ControlAction;
use openless_core::dictation_context::{DictationAudioSource, DictationContext, DictationStartOptions};
use openless_core::errors::{BackendError, BackendErrorCode};
use openless_core::ports::*;
use openless_core::shared_types::{CredentialsStatus, PlatformCapabilities, UserPreferences};
use openless_core::types::{PolishMode, SessionId};
use openless_core::{
    BackendConfig, BackendDependencies, BackendRepositories, CredentialStore, OpenLessBackend,
    PipelineDictationEngine,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    ffi::{c_char, CStr, CString},
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Mutex, OnceLock,
    },
    time::Duration,
};
use tokio::{
    runtime::{Handle, Runtime},
    sync::oneshot,
};
use uuid::Uuid;

#[cfg(test)]
mod account_sync_tests;
#[cfg(test)]
mod control_tests;
#[cfg(test)]
mod library_tests;
#[cfg(test)]
mod vocabulary_tests;
#[cfg(test)]
mod tests;

/// Preserves `TextPolisher::prepare` credential freezing for traditional compose/repolish
/// while delegating execution to `SharedAuxiliaryTextPolisher` so Multimodal still works.
struct IosAuxiliaryPolisher {
    traditional: Arc<TextPolisherRouter>,
    inner: openless_core::SharedAuxiliaryTextPolisher,
}

impl TextPolisher for IosAuxiliaryPolisher {
    fn prepare(
        &self,
        context: Arc<DictationContext>,
    ) -> BoxFuture<'static, Result<Option<Arc<dyn TextPolisher>>, BackendError>> {
        if context.pipeline_mode == openless_core::shared_types::PipelineMode::Multimodal {
            return Box::pin(async { Ok(None) });
        }
        self.traditional.prepare(context)
    }

    fn polish(
        &self,
        session_id: SessionId,
        context: Arc<DictationContext>,
        raw_text: String,
        partials: Arc<dyn TextStreamSink>,
    ) -> BoxFuture<'static, Result<PolishOutput, BackendError>> {
        self.inner.polish(session_id, context, raw_text, partials)
    }

    fn cancel(&self, session_id: SessionId) -> BoxFuture<'static, Result<(), BackendError>> {
        self.inner.cancel(session_id)
    }
}

type EventCallback = extern "C" fn(u64, *const u8, usize);
type PCMCallback = extern "C" fn(u64, *const c_char, *const u8, usize);
const MAX_JSON: usize = 256 * 1024;
const MAX_PCM: usize = 64 * 1024;

fn lock_unpoison<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub(crate) struct ControlBusyGuard {
    flag: Arc<AtomicBool>,
}
impl ControlBusyGuard {
    pub(crate) fn try_acquire(flag: &Arc<AtomicBool>) -> Option<Self> {
        (!flag.swap(true, Ordering::AcqRel)).then(|| Self { flag: flag.clone() })
    }
}
impl Drop for ControlBusyGuard {
    fn drop(&mut self) {
        self.flag.store(false, Ordering::Release);
    }
}

fn error(code: BackendErrorCode, message: &str) -> BackendError {
    BackendError::new(code, message)
}
fn cancelled() -> BackendError {
    error(BackendErrorCode::Cancelled, "native operation cancelled")
}

#[derive(Clone, Copy)]
struct Callbacks {
    event: EventCallback,
    audio: PCMCallback,
    context: u64,
}
struct Capture {
    processing: Option<Mutex<(openless_core::AudioProcessor, Vec<f32>)>>,
    consumer: Arc<dyn AudioConsumer>,
    progress: Arc<dyn RecordingProgressSink>,
    bytes: AtomicU64,
    archive: Option<Arc<recordings::WavArchive>>,
}
impl Capture {
    fn feed(&self, bytes: &[u8]) -> Option<(u64, f32)> {
        let elapsed = self.bytes.fetch_add(bytes.len() as u64, Ordering::Relaxed)
            .saturating_add(bytes.len() as u64) * 1000 / 32_000;
        let processed = if let Some(processing) = &self.processing {
            let mut processing = processing.lock().unwrap();
            let (processor, samples) = &mut *processing;
            samples.clear();
            samples.extend(bytes.chunks_exact(2).map(|p| i16::from_le_bytes([p[0], p[1]]) as f32 / 32768.0));
            Some(processor.process(samples, 1, 16_000)?)
        } else {
            None
        };
        let bytes = processed.as_ref().map_or(bytes, |chunk| chunk.pcm_i16_le.as_slice());
        if let Some(archive) = &self.archive { archive.append(bytes); }
        self.consumer.consume_pcm_chunk(bytes);
        let level = openless_core::external_audio::pcm_i16_le_rms(bytes);
        let _ = self.progress.publish_level(elapsed, level);
        Some((elapsed, level))
    }
}
struct Broker {
    callbacks: Mutex<Option<Callbacks>>,
    pending: Mutex<HashMap<String, oneshot::Sender<Result<Value, BackendError>>>>,
    captures: Mutex<HashMap<SessionId, Arc<Capture>>>,
    partials: Mutex<HashMap<SessionId, Arc<dyn TextStreamSink>>>,
    closed: AtomicBool,
}
impl Broker {
    fn emit(&self, value: Value) {
        // Copy the callbacks under lock; native callback must never run while
        // holding a lock that can be reentered by a reply/feed call.
        let callback = *self.callbacks.lock().unwrap();
        if let Some(callback) = callback {
            if let Ok(data) = serde_json::to_vec(&value) {
                (callback.event)(callback.context, data.as_ptr(), data.len());
            }
        }
    }
    async fn request(
        &self,
        operation: &str,
        session: SessionId,
        extra: Value,
    ) -> Result<Value, BackendError> {
        if self.closed.load(Ordering::Acquire) {
            return Err(cancelled());
        }
        let id = Uuid::new_v4().to_string();
        let (tx, rx) = oneshot::channel();
        self.pending.lock().unwrap().insert(id.clone(), tx);
        self.emit(json!({"kind":"nativeRequest","requestID":id,"operation":operation,"sessionID":session.to_string(),"payload":extra}));
        let result = tokio::time::timeout(Duration::from_secs(30), rx).await;
        self.pending.lock().unwrap().remove(&id);
        match result {
            Ok(Ok(value)) => value,
            _ => {
                self.emit(
                    json!({"kind":"abortNative","sessionID":session.to_string(),"requestID":id}),
                );
                Err(error(
                    BackendErrorCode::Platform,
                    "native operation timed out",
                ))
            }
        }
    }
    fn reply(&self, response: Reply) -> bool {
        let sender = self.pending.lock().unwrap().remove(&response.request_id);
        if let Some(sender) = sender {
            let value = if response.ok {
                Ok(response.value.unwrap_or(Value::Null))
            } else {
                Err(error(
                    BackendErrorCode::InvalidState,
                    response
                        .error
                        .as_deref()
                        .unwrap_or("native operation failed"),
                ))
            };
            sender.send(value).is_ok()
        } else {
            false
        }
    }
    fn abort_pending(&self) {
        let senders = std::mem::take(&mut *self.pending.lock().unwrap());
        for (_, sender) in senders {
            let _ = sender.send(Err(cancelled()));
        }
    }
    fn close(&self) {
        self.closed.store(true, Ordering::Release);
        *self.callbacks.lock().unwrap() = None;
        self.abort_pending();
        self.captures.lock().unwrap().clear();
        self.partials.lock().unwrap().clear();
    }
}

struct NativeRecorder(Arc<Broker>, PathBuf);
struct Recording {
    broker: Arc<Broker>,
    id: SessionId,
    archive: Option<Arc<recordings::WavArchive>>,
    uses_native_capture: bool,
}

impl AudioRecorder for NativeRecorder {
    fn start(
        &self,
        id: SessionId,
        context: Arc<DictationContext>,
        consumer: Arc<dyn AudioConsumer>,
        progress: Arc<dyn RecordingProgressSink>,
    ) -> BoxFuture<'static, Result<Box<dyn ActiveRecording>, BackendError>> {
        let broker = self.0.clone();
        let directory = self.1.clone();
        Box::pin(async move {
            let uses_native_capture = context.audio_source == DictationAudioSource::Microphone;
            // Archiving is optional: storage failures must not disable typing or ASR.
            let archive = (uses_native_capture && context.recording.archive_enabled)
                .then(|| recordings::WavArchive::create(&directory, id).ok())
                .flatten();
            let processing = context.recording.audio_processing;
            broker.captures.lock().unwrap().insert(
                id,
                Arc::new(Capture {
                    processing: processing.enhancement_enabled.then(|| {
                        Mutex::new((openless_core::AudioProcessor::new(processing), Vec::new()))
                    }),
                    consumer,
                    progress,
                    bytes: AtomicU64::new(0),
                    archive: archive.clone(),
                }),
            );
            if uses_native_capture {
                if let Err(err) = broker.request("captureStart", id, Value::Null).await {
                    broker.captures.lock().unwrap().remove(&id);
                    if let Some(archive) = &archive { let _ = archive.discard().await; }
                    broker.emit(json!({"kind":"abortNative","sessionID":id.to_string()}));
                    return Err(err);
                }
            }
            Ok(Box::new(Recording { broker, id, archive, uses_native_capture }) as Box<dyn ActiveRecording>)
        })
    }

    fn feed_pcm(&self, id: SessionId, bytes: &[u8]) -> Result<(), BackendError> {
        let capture = self.0.captures.lock().unwrap().get(&id).cloned().ok_or_else(cancelled)?;
        let _ = capture.feed(bytes);
        Ok(())
    }
}
impl ActiveRecording for Recording {
    fn archive(&self) -> Option<Arc<dyn RecordingArchive>> {
        self.archive.clone().map(|archive| archive as Arc<dyn RecordingArchive>)
    }
    fn stop(self: Box<Self>) -> BoxFuture<'static, Result<(), BackendError>> {
        Box::pin(async move {
            let result = if self.uses_native_capture {
                // Swift stops the hardware, then drains already captured chunks.
                self.broker.request("captureStop", self.id, Value::Null).await.map(|_| ())
            } else {
                Ok(())
            };
            let capture = self.broker.captures.lock().unwrap().remove(&self.id);
            if result.is_ok() {
                if let Some(capture) = capture {
                    let tail = capture.processing.as_ref().and_then(|processing| processing.lock().unwrap().0.finish());
                    if let Some(tail) = tail {
                        capture.consumer.consume_pcm_chunk(&tail.pcm_i16_le);
                        if let Some(archive) = &capture.archive { archive.append(&tail.pcm_i16_le); }
                    }
                }
            }
            if let Some(archive) = &self.archive { archive.finish(); }
            result
        })
    }
}

struct NativeTranscriber(Arc<Broker>);
struct NativeSpeechSession {
    broker: Arc<Broker>,
    id: SessionId,
    c_id: CString,
}
impl TranscriptionEngine for NativeTranscriber {
    fn start(
        &self,
        id: SessionId,
        context: Arc<DictationContext>,
        partials: Arc<dyn TextStreamSink>,
    ) -> BoxFuture<'static, Result<Arc<dyn TranscriptionSession>, BackendError>> {
        let broker = self.0.clone();
        Box::pin(async move {
            let provider = match context.asr.provider_type.as_str() {
                "ios-sensevoice" => "sensevoice",
                "apple-speech" => "apple-speech",
                _ => {
                    return Err(error(
                        BackendErrorCode::Unsupported,
                        "unknown native speech provider",
                    ))
                }
            };
            broker.partials.lock().unwrap().insert(id, partials);
            if let Err(err) = broker
                .request("speechStart", id, json!({"provider":provider}))
                .await
            {
                broker.partials.lock().unwrap().remove(&id);
                return Err(err);
            }
            let c_id = CString::new(id.to_string())
                .map_err(|_| error(BackendErrorCode::Internal, "invalid session id"))?;
            Ok(Arc::new(NativeSpeechSession { broker, id, c_id }) as Arc<dyn TranscriptionSession>)
        })
    }
}
impl AudioConsumer for NativeSpeechSession {
    fn consume_pcm_chunk(&self, pcm: &[u8]) {
        let callback = *lock_unpoison(&self.broker.callbacks);
        if let Some(callback) = callback {
            (callback.audio)(callback.context, self.c_id.as_ptr(), pcm.as_ptr(), pcm.len());
        }
    }
}
impl TranscriptionSession for NativeSpeechSession {
    fn finish(&self) -> BoxFuture<'static, Result<TranscriptOutput, BackendError>> {
        let broker = self.broker.clone();
        let id = self.id;
        Box::pin(async move {
            let result = broker.request("speechFinish", id, Value::Null).await;
            broker.partials.lock().unwrap().remove(&id);
            let result = result?;
            let text = result["text"].as_str().ok_or_else(|| {
                error(
                    BackendErrorCode::InvalidArgument,
                    "invalid transcription response",
                )
            })?;
            if text.len() > 128 * 1024 {
                return Err(error(
                    BackendErrorCode::InvalidArgument,
                    "transcript too large",
                ));
            }
            Ok(TranscriptOutput {
                text: text.into(),
                duration_ms: result["durationMs"].as_u64().unwrap_or(0),
            })
        })
    }
    fn cancel(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        let broker = self.broker.clone();
        let id = self.id;
        Box::pin(async move {
            broker.partials.lock().unwrap().remove(&id);
            broker
                .request("speechCancel", id, Value::Null)
                .await
                .map(|_| ())
        })
    }
}
struct KeyboardInserter(Arc<Broker>);
struct KeyboardInsertion {
    broker: Arc<Broker>,
    id: SessionId,
}
impl TextInserter for KeyboardInserter {
    fn begin(
        &self,
        id: SessionId,
        _context: Arc<DictationContext>,
    ) -> BoxFuture<'static, Result<Arc<dyn TextInsertionSession>, BackendError>> {
        let broker = self.0.clone();
        Box::pin(async move {
            Ok(Arc::new(KeyboardInsertion { broker, id }) as Arc<dyn TextInsertionSession>)
        })
    }
}
impl TextInsertionSession for KeyboardInsertion {
    fn supports_streaming(&self) -> bool {
        false
    }
    fn write(&self, _text: String) -> BoxFuture<'static, Result<InsertWriteResult, BackendError>> {
        Box::pin(async {
            Err(error(
                BackendErrorCode::Unsupported,
                "iOS uses final insertion receipts",
            ))
        })
    }
    fn copy(&self, _text: String) -> BoxFuture<'static, Result<(), BackendError>> {
        Box::pin(async {
            Err(error(
                BackendErrorCode::Unsupported,
                "automatic clipboard access is disabled",
            ))
        })
    }
    fn finish(&self, text: String) -> BoxFuture<'static, Result<InsertOutcome, BackendError>> {
        let broker = self.broker.clone();
        let id = self.id;
        Box::pin(async move {
            let response = broker.request("insert", id, json!({"text":text})).await?;
            match response["status"].as_str() {
                Some("verified") => Ok(InsertOutcome::Inserted),
                Some("submitted") => Ok(InsertOutcome::PasteSent),
                _ => Err(error(
                    BackendErrorCode::InvalidState,
                    "text retained for manual confirmation",
                )),
            }
        })
    }
    fn cancel(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        Box::pin(async { Ok(()) })
    }
}
pub(crate) struct Spawner(pub(crate) Handle);
impl openless_core::TaskSpawner for Spawner {
    fn spawn(&self, future: BoxFuture<'static, ()>) {
        self.0.spawn(future);
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Config {
    data_dir: PathBuf,
    #[serde(default)]
    developer_mode: bool,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Reply {
    #[serde(rename = "requestID")]
    request_id: String,
    ok: bool,
    value: Option<Value>,
    error: Option<String>,
}
#[derive(Deserialize)]
#[serde(tag = "operation", rename_all = "camelCase", deny_unknown_fields)]
enum Command {
    Start {
        #[serde(rename = "clientSessionID")]
        client: Uuid,
        #[serde(default)]
        insert: bool,
        #[serde(default)]
        intent: Option<voice_intent::VoiceIntent>,
    },
    Stop {
        #[serde(rename = "clientSessionID")]
        client: Uuid,
    },
    Cancel {
        #[serde(rename = "clientSessionID")]
        client: Uuid,
    },
    History,
    ClearHistory,
    Transcript {
        #[serde(rename = "sessionID")]
        session: SessionId,
        text: String,
    },
}
struct Admission {
    client: Uuid,
    finishing: bool,
    cancelled: bool,
    execution: Arc<voice_intent::Execution>,
}
struct Host {
    account_sync: account_sync::AccountSync,
    credentials: Arc<credentials::IosCredentialStore>,
    backend: Arc<OpenLessBackend>,
    polisher: Arc<dyn TextPolisher>,
    broker: Arc<Broker>,
    admission: Mutex<Option<Admission>>,
    executor: Handle,
    developer_mode: bool,
    recordings_directory: PathBuf,
    control_busy: Arc<AtomicBool>,
}
struct Entry {
    host: Arc<Host>,
    runtime: Runtime,
}
static HOSTS: OnceLock<Mutex<HashMap<u64, Entry>>> = OnceLock::new();
static NEXT_HANDLE: AtomicU64 = AtomicU64::new(1);
fn hosts() -> &'static Mutex<HashMap<u64, Entry>> {
    HOSTS.get_or_init(Default::default)
}
fn host(id: u64) -> Option<Arc<Host>> {
    hosts()
        .lock()
        .ok()?
        .get(&id)
        .map(|entry| entry.host.clone())
}

fn public_error_message(err: &BackendError) -> String {
    if err.code == BackendErrorCode::Provider
        && !matches!(err.message.as_str(), "transport_failed" | "rate_limited")
    {
        "provider request failed; check endpoint, model and credentials".into()
    } else {
        err.message.clone()
    }
}

struct IosRestoreRuntimeEffects {
    backend: std::sync::Weak<OpenLessBackend>,
}

impl openless_core::config::RestoreRuntimeEffects for IosRestoreRuntimeEffects {
    fn apply_target(
        &self,
        target: UserPreferences,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let weak = self.backend.clone();
        Box::pin(async move {
            openless_core::net::set_use_system_proxy(target.use_system_proxy);
            if let Some(backend) = weak.upgrade() {
                backend.reset_restored_runtime_preferences();
            }
            Ok(())
        })
    }
}

impl Host {
    fn failed(&self, client: Uuid, err: &BackendError) {
        self.broker.emit(json!({"kind":"failed","clientSessionID":client,"message":public_error_message(err),"code":format!("{:?}",err.code)}));
    }
    fn dispatch(self: &Arc<Self>, command: Command) -> Result<(), BackendError> {
        match command {
            Command::Start { client, insert, intent } => self.start_voice(client, insert, intent)?,
            Command::Stop { client } => self.stop_voice(client)?,
            Command::Cancel { client } => self.cancel_voice(client)?,
            Command::History => {
                let entries = self.backend.list_history()?;
                let entries: Vec<_> = entries.iter().map(library::history_summary).collect();
                self.broker.emit(json!({"kind":"history","entries":entries}));
            }
            Command::ClearHistory => {
                let admission = lock_unpoison(&self.admission);
                if admission.is_some() {
                    return Err(error(BackendErrorCode::Busy, "recording or management is active"));
                }
                let Some(_busy_guard) = ControlBusyGuard::try_acquire(&self.control_busy) else {
                    return Err(error(BackendErrorCode::Busy, "recording or management is active"));
                };
                drop(admission);
                let result = self.clear_history_with_recordings();
                drop(_busy_guard);
                result?;
                self.dispatch(Command::History)?;
            }
            Command::Transcript { session, text } => {
                if text.len() > 128 * 1024 {
                    return Err(error(
                        BackendErrorCode::InvalidArgument,
                        "transcript too large",
                    ));
                }
                let sink = self.broker.partials.lock().unwrap().get(&session).cloned();
                if let Some(sink) = sink {
                    sink.publish(TextStreamChunk { text, offset: 0 })?;
                }
            }
        }
        Ok(())
    }
}

#[cfg(not(test))]
fn create(config: Config, callbacks: Callbacks) -> Result<u64, BackendError> {
    if !config.data_dir.is_absolute() {
        return Err(error(
            BackendErrorCode::InvalidArgument,
            "absolute data directory required",
        ));
    }
    let credentials = Arc::new(credentials::IosCredentialStore::keychain(config.developer_mode)?);
    create_with_store(config, callbacks, credentials)
}
#[cfg(test)]
fn create(_config: Config, _callbacks: Callbacks) -> Result<u64, BackendError> {
    Err(error(
        BackendErrorCode::Unsupported,
        "tests must inject an explicit memory vault",
    ))
}

fn create_with_store(
    config: Config,
    callbacks: Callbacks,
    credentials: Arc<credentials::IosCredentialStore>,
) -> Result<u64, BackendError> {
    let marketplace = openless_core::MarketplaceConfig::production().with_encrypted_sync(
        openless_core::cloud_sync_e2ee::EncryptedSyncConfig {
            service_origin: openless_core::cloud_sync_e2ee::DEFAULT_SYNC_SERVICE_ORIGIN.into(),
            app_version: env!("CARGO_PKG_VERSION").into(),
        },
    );
    create_with_marketplace(config, callbacks, credentials, marketplace)
}

fn reconcile_startup_defaults(
    runtime: &Runtime,
    credentials: &Arc<dyn CredentialStore>,
    repos: &BackendRepositories,
    data_dir: &std::path::Path,
) -> Result<(), BackendError> {
    let initialized_asr = runtime.block_on(async {
        if !credentials.active_provider(ProviderSlot::Asr).await?.is_empty() {
            return Ok(None);
        }
        if credentials.list_channels(ChannelKind::Asr).await?
            .iter().any(|channel| channel.enabled)
        {
            // Legacy channel directories can select the first enabled entry without an active ID.
            return Ok(None);
        }
        let id = match credentials
            .mutate_channel(ChannelMutation::Create {
                kind: ChannelKind::Asr,
                provider_type: "ios-sensevoice".into(),
                name: "SenseVoice (iOS)".into(),
            })
            .await?
        {
            openless_core::credentials::ChannelMutationResult::Created(id) => id,
            _ => return Err(error(BackendErrorCode::Internal, "native channel missing")),
        };
        credentials.set_active_provider(ProviderSlot::Asr, id.clone()).await?;
        Ok::<_, BackendError>(Some(id))
    })?;
    let has_saved_preferences = data_dir.join("preferences.json").is_file();
    let original_prefs: UserPreferences = repos.preferences.get();
    let mut prefs = original_prefs.clone();
    if let Some(id) = initialized_asr {
        prefs.active_asr_provider = id;
    }
    if !has_saved_preferences {
        prefs.default_mode = PolishMode::Raw;
        prefs.active_style_pack_id = "builtin.raw".into();
    }
    // iOS never streams insertion or performs desktop hardware side effects.
    prefs.streaming_insert = false;
    prefs.streaming_insert_save_clipboard = false;
    prefs.stable_transcription_enabled = false;
    prefs.record_audio_for_debug = false;
    prefs.auto_update_check = false;
    prefs.audio_cue_on_record = false;
    prefs.mute_during_recording = false;
    prefs.silence_auto_stop_enabled = false;
    prefs.selection_polish_output_mode =
        openless_core::shared_types::SelectionPolishOutputMode::PreviewConfirm;
    let changed = !has_saved_preferences
        || serde_json::to_value(&prefs).ok() != serde_json::to_value(&original_prefs).ok();
    if changed {
        repos.preferences.set(prefs)?;
    }
    Ok(())
}

/// Removes strictly orphaned encrypted-sync cache files when the device's Keychain wrapping
/// key is missing (e.g. after an IPA re-sign/reinstall) AND no journaled restore is pending.
/// Native user stores (preferences, dictionary, history, styles, recordings) are never touched.
fn reconcile_orphaned_sync_cache(
    data_dir: &std::path::Path,
    credentials: &Arc<dyn CredentialStore>,
    runtime: &Runtime,
) {
    let sync_root = data_dir.join("encrypted-sync");
    let protected_dir = sync_root.join("protected");
    let Ok(entries) = std::fs::read_dir(&protected_dir) else {
        return;
    };
    let enc_files: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "enc"))
        .collect();
    if enc_files.is_empty() {
        return;
    }
    let generation_path = sync_root.join("generation.json");
    if let Ok(raw) = std::fs::read(&generation_path) {
        if let Ok(value) = serde_json::from_slice::<Value>(&raw) {
            if value.get("pendingRestore").is_some_and(|v| !v.is_null())
                || value.get("pending_restore").is_some_and(|v| !v.is_null())
            {
                return;
            }
        } else {
            return;
        }
    }
    let device_id_path = sync_root.join("device-id");
    let Ok(device_id) = std::fs::read_to_string(&device_id_path) else {
        return;
    };
    let device_id = device_id.trim();
    if device_id.is_empty() {
        return;
    }
    let Ok(aad) = serde_json::to_vec(&[
        "openless.local-sync.v1",
        openless_core::cloud_sync_e2ee::DEFAULT_SYNC_SERVICE_ORIGIN,
        device_id,
        "device",
        "storage-key",
    ]) else {
        return;
    };
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(aad);
    let mut hex = String::with_capacity(digest.len() * 2);
    for byte in digest {
        use std::fmt::Write;
        let _ = write!(&mut hex, "{byte:02x}");
    }
    let Ok(account) = openless_core::credentials::SyncSecretAccount::new(format!(
        "cloud-sync.e2ee.local.{hex}"
    )) else {
        return;
    };
    // Only purge orphaned `.enc` cache files when Keychain definitively reports `Ok(None)`.
    // Never delete cache files on transient Keychain read errors (e.g. device locked).
    let definitively_missing = matches!(
        runtime.block_on(credentials.read_sync_secret(account)),
        Ok(None)
    );
    if definitively_missing {
        for path in enc_files {
            let _ = std::fs::remove_file(path);
        }
    }
}

fn create_with_marketplace(
    mut config: Config,
    callbacks: Callbacks,
    ios_credentials: Arc<credentials::IosCredentialStore>,
    marketplace: openless_core::MarketplaceConfig,
) -> Result<u64, BackendError> {
    let credentials: Arc<dyn CredentialStore> = ios_credentials.clone();
    if !config.data_dir.is_absolute() {
        return Err(error(
            BackendErrorCode::InvalidArgument,
            "absolute data directory required",
        ));
    }
    std::fs::create_dir_all(&config.data_dir)
        .map_err(|_| error(BackendErrorCode::Persistence, "data directory is unavailable"))?;
    config.data_dir = std::fs::canonicalize(&config.data_dir)
        .map_err(|_| error(BackendErrorCode::Persistence, "data directory is unavailable"))?;
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .map_err(|_| error(BackendErrorCode::InvalidState, "executor unavailable"))?;
    let broker = Arc::new(Broker {
        callbacks: Mutex::new(Some(callbacks)),
        pending: Mutex::new(HashMap::new()),
        captures: Mutex::new(HashMap::new()),
        partials: Mutex::new(HashMap::new()),
        closed: AtomicBool::new(false),
    });
    let developer_mode = config.developer_mode;
    let recordings_directory = config.data_dir.join("recordings");
    let canonical_data_dir = config.data_dir.clone();
    let backend_config = BackendConfig {
        cache_dir: config.data_dir.join("cache"),
        data_dir: config.data_dir,
        platform: PlatformCapabilities {
            platform: "ios".into(),
            supports_ime_input: true,
            supports_local_asr: true,
            supports_in_app_dictation: true,
            ..Default::default()
        },
        locale: "zh-CN".into(),
        ..Default::default()
    };

    // Heal strictly orphaned unreadable `.enc` cache files before Core opens the sync store.
    reconcile_orphaned_sync_cache(&canonical_data_dir, &credentials, &runtime);

    // Open the durable write gate and repositories read-only BEFORE any writes.
    // If local sync journal/storage is unavailable or corrupt, expose a fenced
    // recoverable Host rather than failing Core startup permanently.
    let storage_init: Result<_, BackendError> = (|| {
        let write_gate =
            openless_core::cloud_sync_e2ee_store::gate::open_for_data_dir(&canonical_data_dir)
                .map_err(|failure| error(BackendErrorCode::Persistence, &failure.to_string()))?;
        let repos = BackendRepositories::open(&canonical_data_dir)?;
        Ok((write_gate, repos))
    })();

    let (backend, polisher): (_, Arc<dyn TextPolisher>) = match storage_init {
        Err(storage_error) => (
            Arc::new(OpenLessBackend::blocked_startup(
                backend_config,
                storage_error,
            )),
            Arc::new(TextPolisherRouter::default()),
        ),
        Ok((write_gate, repos)) => {
            let repos_for_startup = repos.clone();
            let spawner = Arc::new(Spawner(runtime.handle().clone()));
            let transcription = Arc::new(TranscriptionRouter::default());
            let cloud_asr = Arc::new(SharedCloudTranscriptionEngine::with_task_spawner(
                credentials.clone(),
                spawner.clone(),
            ));
            for provider in SHARED_CLOUD_ASR_PROVIDER_TYPES {
                transcription.register(*provider, cloud_asr.clone())?;
            }
            let native = Arc::new(NativeTranscriber(broker.clone()));
            transcription.register("ios-sensevoice", native.clone())?;
            transcription.register("apple-speech", native)?;
            let polisher = Arc::new(TextPolisherRouter::default());
            let cloud_llm = Arc::new(SharedCloudTextPolisher::new(credentials.clone()));
            for provider in SHARED_CLOUD_LLM_PROVIDER_TYPES
                .iter()
                .filter(|&&provider| {
                    provider != "codex_oauth" && provider != openless_core::siwc::PROVIDER_ID
                })
            {
                polisher.register(*provider, cloud_llm.clone())?;
            }
            style_library::prepare_staging(&canonical_data_dir)?;
            library::prepare_audio_staging(&canonical_data_dir)?;
            let recorder = Arc::new(NativeRecorder(broker.clone(), recordings_directory.clone()));
            let traditional = Arc::new(
                PipelineDictationEngine::new(recorder.clone(), transcription.clone(), polisher.clone())
                    .with_polish_failure_policy(openless_core::dictation_engine::PolishFailurePolicy::Fail),
            );
            let dictation = Arc::new(DictationEngineRouter::new(traditional));
            let omni = Arc::new(SharedOmniDictationEngine::new(
                credentials.clone(),
                recorder,
            ));
            for provider in SHARED_OMNI_PROVIDER_TYPES {
                dictation.register_omni(*provider, omni.clone())?;
            }
            let mut deps = BackendDependencies::unsupported();
            deps.task_spawner = spawner.clone();
            deps.credential_store = credentials.clone();
            deps.dictation_engine = dictation;
            #[cfg(not(test))]
            let provider_service =
                openless_core::ProviderService::new(credentials.clone(), spawner);
            #[cfg(test)]
            let provider_service = openless_core::ProviderService::new_with_transport(
                credentials.clone(),
                spawner,
                Arc::new(control_tests::ModelListFixture),
            );
            deps.services.provider =
                Arc::new(provider_service.with_native_transcription(transcription.clone()));
            // Constructing the public marketplace service performs no request.
            deps.marketplace_config = Some(marketplace);
            let auxiliary_polisher: Arc<dyn TextPolisher> = Arc::new(IosAuxiliaryPolisher {
                traditional: polisher.clone(),
                inner: openless_core::SharedAuxiliaryTextPolisher::new(
                    credentials.clone(),
                    polisher.clone(),
                ),
            });
            deps.services
                .configure_auxiliary_runtime(auxiliary_polisher.clone(), transcription);
            deps.selection_runtime = Some(Arc::new(selection::SuppliedTextRuntime));
            deps.selection_polisher = Some(polisher.clone());
            deps.host_actions = Arc::new(selection::SelectionPreviewActions);
            deps.text_inserter = Arc::new(KeyboardInserter(broker.clone()));

            let backend = Arc::new(OpenLessBackend::new_with_repositories(
                backend_config,
                deps,
                repos,
            )?);
            backend.bind_restore_runtime_effects(Arc::new(IosRestoreRuntimeEffects {
                backend: Arc::downgrade(&backend),
            }))?;
            // Run Core journal recovery FIRST before any startup default writes.
            runtime.block_on(backend.start())?;

            let recovery_pending = write_gate.recovery_required().unwrap_or(true)
                || !write_gate
                    .registered_recovery_scopes()
                    .unwrap_or_default()
                    .is_empty()
                || backend
                    .cloud_sync_e2ee_status()
                    .is_ok_and(|status| status.recovery_required);
            if !recovery_pending {
                if let Err(err) = reconcile_startup_defaults(
                    &runtime,
                    &credentials,
                    &repos_for_startup,
                    &canonical_data_dir,
                ) {
                    broker.close();
                    let _ = runtime.block_on(async {
                        tokio::time::timeout(Duration::from_secs(2), backend.shutdown()).await
                    });
                    runtime.shutdown_timeout(Duration::from_secs(1));
                    return Err(err);
                }
                let _ = runtime.block_on(backend.get_credentials_status());
                // Before publishing the Host handle; never scan an active capture.
                match recording_maintenance::at_startup(&backend, &recordings_directory) {
                    Ok(report)
                        if !report.recovered.is_empty()
                            || !report.quarantined.is_empty()
                            || !report.removed.is_empty()
                            || !report.rejected.is_empty() =>
                    {
                        broker.emit(json!({"kind":"recordingMaintenance","report":report}))
                    }
                    Ok(_) => {}
                    Err(_) => broker.emit(json!({
                        "kind":"recordingMaintenance",
                        "error":"recording maintenance is unavailable"
                    })),
                }
            }
            openless_core::net::set_use_system_proxy(backend.get_preferences().use_system_proxy);
            control::forward_previews(&backend, broker.clone(), runtime.handle());
            (backend, auxiliary_polisher)
        }
    };
    let owner = Arc::new(Host {
        account_sync: account_sync::AccountSync::with_backend(backend.clone(), credentials),
        credentials: ios_credentials,
        backend,
        polisher,
        broker,
        admission: Mutex::new(None),
        executor: runtime.handle().clone(),
        developer_mode,
        recordings_directory,
        control_busy: Arc::new(AtomicBool::new(false)),
    });
    let id = NEXT_HANDLE.fetch_add(1, Ordering::Relaxed);
    lock_unpoison(hosts()).insert(
        id,
        Entry {
            host: owner,
            runtime,
        },
    );
    Ok(id)
}

unsafe fn json_input<T: for<'de> Deserialize<'de>>(data: *const u8, len: usize) -> Option<T> {
    if data.is_null() || len == 0 || len > MAX_JSON {
        return None;
    }
    serde_json::from_slice(unsafe { std::slice::from_raw_parts(data, len) }).ok()
}
#[no_mangle]
pub extern "C" fn ol_ios_contract_version() -> u32 {
    1
}
#[no_mangle]
pub unsafe extern "C" fn ol_ios_create(
    data: *const u8,
    len: usize,
    event: Option<EventCallback>,
    audio: Option<PCMCallback>,
    context: u64,
) -> u64 {
    std::panic::catch_unwind(|| {
        let (Some(config), Some(event), Some(audio)) =
            (unsafe { json_input::<Config>(data, len) }, event, audio)
        else {
            return 0;
        };
        create(
            config,
            Callbacks {
                event,
                audio,
                context,
            },
        )
        .unwrap_or(0)
    })
    .unwrap_or(0)
}
#[no_mangle]
pub unsafe extern "C" fn ol_ios_command(id: u64, data: *const u8, len: usize) -> i32 {
    std::panic::catch_unwind(|| {
        let (Some(owner), Some(value)) = (host(id), unsafe { json_input::<Value>(data, len) }) else { return -1; };
        if value["operation"] == "control" {
            let Some(request_id) = value["requestID"].as_str().map(str::to_string) else { return -1; };
            match serde_json::from_value::<ControlAction>(value) {
                Ok(action) => owner.dispatch_control(request_id, action),
                Err(_) => owner.broker.emit(json!({"kind":"controlResult","requestID":request_id,"ok":false,"message":"invalid control fields"})),
            }
            return 0;
        }
        let Ok(command) = serde_json::from_value::<Command>(value) else { return -1; };
        match owner.dispatch(command) {
            Ok(()) => 0,
            Err(err) => {
                owner
                    .broker
                    .emit(json!({"kind":"commandError","message":err.message}));
                -2
            }
        }
    })
    .unwrap_or(-3)
}
#[no_mangle]
pub unsafe extern "C" fn ol_ios_reply(id: u64, data: *const u8, len: usize) -> i32 {
    std::panic::catch_unwind(|| {
        let (Some(owner), Some(reply)) = (host(id), unsafe { json_input::<Reply>(data, len) })
        else {
            return -1;
        };
        if owner.broker.reply(reply) {
            0
        } else {
            1
        }
    })
    .unwrap_or(-3)
}
#[no_mangle]
pub unsafe extern "C" fn ol_ios_feed_pcm(
    id: u64,
    session: *const c_char,
    pcm: *const u8,
    len: usize,
) -> i32 {
    std::panic::catch_unwind(|| {
        if pcm.is_null() || session.is_null() || len == 0 || len > MAX_PCM || len % 2 != 0 { return -1; }
        let Some(owner) = host(id) else { return -1; };
        let Some(session) = unsafe { CStr::from_ptr(session) }.to_str().ok().and_then(|s|Uuid::parse_str(s).ok()).map(SessionId::from_uuid) else { return -1; };
        let capture = owner.broker.captures.lock().unwrap().get(&session).cloned();
        let Some(capture) = capture else { return 1; };
        let bytes = unsafe { std::slice::from_raw_parts(pcm,len) };
        if let Some((elapsed, level)) = capture.feed(bytes) {
            owner.broker.emit(json!({"kind":"level","sessionID":session.to_string(),"level":level,"elapsedMs":elapsed}));
        }
        0
    }).unwrap_or(-3)
}
#[no_mangle]
pub extern "C" fn ol_ios_destroy(id: u64) {
    let _ = std::panic::catch_unwind(|| {
        let entry = hosts().lock().unwrap().remove(&id);
        if let Some(entry) = entry {
            entry.host.close_voice();
            entry.host.broker.close();
            let _ = entry.runtime.block_on(async {
                tokio::time::timeout(Duration::from_secs(2), entry.host.backend.shutdown()).await
            });
            entry.runtime.shutdown_timeout(Duration::from_secs(1));
        }
    });
}
