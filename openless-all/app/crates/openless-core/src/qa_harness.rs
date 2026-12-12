//! Compile-gated real-app autonomous QA & E2E verification harness.
//!
//! Only compiled when `--features qa-harness` is explicitly enabled and only
//! activated when `OPENLESS_QA_HARNESS=1` is present in the process environment.
//! Never compiled into production release binaries.
//!
//! Provides:
//! 1. Hermetic `OPENLESS_DATA_DIR`-scoped credential/SIWC file vault (`QaFileVault`)
//!    so real app launches and restarts never prompt or pollute OS keychains.
//! 2. Deterministic synthetic audio recorder (`QaHarnessAudioRecorder`) that feeds
//!    real 16 kHz mono s16le PCM into the production `AudioProcessor`/ASR/LLM/WAL
//!    pipeline and writes real WAV archives for failed-recording recovery tests.
//! 3. Observable text inserter (`QaHarnessTextInserter`) that captures every write,
//!    final insertion, and copy-fallback outcome while supporting fault injection.
//! 4. Unified JSON state/metrics snapshot (`QaHarnessState::snapshot_json`) shared
//!    across Linux, macOS, Windows, and Android hosts.

use std::collections::{BTreeMap, VecDeque};
use std::ffi::OsStr;
use crate::fs_ops as fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use futures_util::future::BoxFuture;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use uuid::Uuid;

use crate::audio::{encode_dictation_wav, DICTATION_SAMPLE_RATE};
use crate::dictation_context::DictationContext;
use crate::errors::{BackendError, BackendErrorCode};
use crate::ports::{
    ActiveRecording, AudioConsumer, AudioRecorder, InsertOutcome, InsertWriteResult,
    RecordingArchive, RecordingEvent, RecordingProgressSink, TextInserter, TextInsertionSession,
};
use crate::types::SessionId;
use crate::OpenLessBackend;

const MAX_RECORDED_EVENTS: usize = 200;

/// Returns true only when `OPENLESS_QA_HARNESS=1` is set in the environment.
pub fn is_enabled() -> bool {
    std::env::var_os("OPENLESS_QA_HARNESS").as_deref() == Some(OsStr::new("1"))
}

/// Returns the isolated data directory override (`OPENLESS_DATA_DIR`) when non-empty.
pub fn data_dir_override() -> Option<PathBuf> {
    std::env::var_os("OPENLESS_DATA_DIR")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

/// Process-wide shared QA harness state singleton.
pub fn global() -> Arc<QaHarnessState> {
    static INSTANCE: OnceLock<Arc<QaHarnessState>> = OnceLock::new();
    Arc::clone(INSTANCE.get_or_init(|| Arc::new(QaHarnessState::new(data_dir_override()))))
}

fn now_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_millis() as u64)
}

/// Synthesizes deterministic 16 kHz mono s16le PCM (440 Hz tone with mild speech-like
/// envelope) so real WAV encoding, multipart upload, duration checks, and level meters work
/// end-to-end without hardware microphones.
pub fn synthesize_speech_pcm(duration_ms: u64) -> Vec<u8> {
    let clamped_ms = duration_ms.clamp(120, 30_000);
    let sample_rate = f64::from(DICTATION_SAMPLE_RATE);
    let total_samples = ((sample_rate * clamped_ms as f64) / 1000.0) as usize;
    let mut pcm = Vec::with_capacity(total_samples * 2);
    for idx in 0..total_samples {
        let t = idx as f64 / sample_rate;
        let envelope = 0.55 + 0.35 * (2.0 * std::f64::consts::PI * 3.5 * t).sin();
        let tone = (2.0 * std::f64::consts::PI * 440.0 * t).sin();
        let sample = (tone * envelope * 12_000.0).clamp(-32_767.0, 32_767.0) as i16;
        pcm.extend_from_slice(&sample.to_le_bytes());
    }
    pcm
}

/// Strips a canonical 44-byte RIFF/WAVE header if present, returning raw PCM bytes.
pub fn normalize_wav_or_pcm(bytes: Vec<u8>) -> Vec<u8> {
    if bytes.len() >= 44 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WAVE" {
        let mut offset = 12usize;
        while offset + 8 <= bytes.len() {
            let chunk_id = &bytes[offset..offset + 4];
            let chunk_len = u32::from_le_bytes([
                bytes[offset + 4],
                bytes[offset + 5],
                bytes[offset + 6],
                bytes[offset + 7],
            ]) as usize;
            let data_start = offset + 8;
            if chunk_id == b"data" && data_start <= bytes.len() {
                let data_end = data_start.saturating_add(chunk_len).min(bytes.len());
                let mut pcm = bytes[data_start..data_end].to_vec();
                if pcm.len() % 2 == 1 {
                    pcm.pop();
                }
                return pcm;
            }
            offset = data_start.saturating_add(chunk_len + (chunk_len % 2));
        }
        return bytes[44..].to_vec();
    }
    let mut pcm = bytes;
    if pcm.len() % 2 == 1 {
        pcm.pop();
    }
    pcm
}

/// Sandboxed, restart-persistent file vault scoped strictly to `OPENLESS_DATA_DIR`.
/// Keeps macOS Keychain, Windows Credential Manager, and Linux Secret Service completely
/// untouched during automated verification while preserving credentials across app restarts.
pub struct QaFileVault;

impl QaFileVault {
    fn lock() -> &'static Mutex<()> {
        static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
        LOCK.get_or_init(|| Mutex::new(()))
    }

    fn path_for(data_dir: &Path, namespace: &str) -> PathBuf {
        data_dir.join(format!(".qa-vault-{namespace}.json"))
    }

    fn load_map(path: &Path) -> Result<BTreeMap<String, String>, String> {
        match fs::read(path) {
            Ok(bytes) if !bytes.is_empty() => serde_json::from_slice(&bytes)
                .map_err(|err| format!("decode qa vault {}: {err}", path.display())),
            Ok(_) => Ok(BTreeMap::new()),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(BTreeMap::new()),
            Err(err) => Err(format!("read qa vault {}: {err}", path.display())),
        }
    }

    fn save_map(path: &Path, map: &BTreeMap<String, String>) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .map_err(|err| format!("create qa vault dir {}: {err}", parent.display()))?;
        }
        let encoded = serde_json::to_vec_pretty(map)
            .map_err(|err| format!("encode qa vault: {err}"))?;
        let tmp = path.with_file_name(format!(
            "{}.tmp-{}",
            path.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "qa-vault".into()),
            Uuid::new_v4().simple()
        ));
        fs::write(&tmp, encoded)
            .map_err(|err| format!("write qa vault tmp {}: {err}", tmp.display()))?;
        if let Err(err) = fs::rename(&tmp, path) {
            let _ = fs::remove_file(&tmp);
            return Err(format!("rename qa vault {}: {err}", path.display()));
        }
        Ok(())
    }

    pub fn read(data_dir: &Path, namespace: &str, key: &str) -> Result<Option<String>, String> {
        let _guard = Self::lock().lock();
        let path = Self::path_for(data_dir, namespace);
        Ok(Self::load_map(&path)?.remove(key))
    }

    pub fn write(data_dir: &Path, namespace: &str, key: &str, value: &str) -> Result<(), String> {
        let _guard = Self::lock().lock();
        let path = Self::path_for(data_dir, namespace);
        let mut map = Self::load_map(&path)?;
        map.insert(key.to_owned(), value.to_owned());
        Self::save_map(&path, &map)
    }

    pub fn remove(data_dir: &Path, namespace: &str, key: &str) -> Result<(), String> {
        let _guard = Self::lock().lock();
        let path = Self::path_for(data_dir, namespace);
        let mut map = Self::load_map(&path)?;
        if map.remove(key).is_some() {
            Self::save_map(&path, &map)?;
        }
        Ok(())
    }

    pub fn compare_and_swap(
        data_dir: &Path,
        namespace: &str,
        key: &str,
        expected: Option<&str>,
        next: &str,
    ) -> Result<bool, String> {
        let _guard = Self::lock().lock();
        let path = Self::path_for(data_dir, namespace);
        let mut map = Self::load_map(&path)?;
        if map.get(key).map(String::as_str) != expected {
            return Ok(false);
        }
        map.insert(key.to_owned(), next.to_owned());
        Self::save_map(&path, &map)?;
        Ok(true)
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct QaFaultConfig {
    pub mic_denied: bool,
    pub empty_audio: bool,
    pub insert_fail: bool,
    pub copy_fallback: bool,
    pub default_audio_ms: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QaQueuedAudio {
    pub label: Option<String>,
    pub pcm: Vec<u8>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QaAudioSessionRecord {
    pub session_id: String,
    pub label: Option<String>,
    pub pcm_bytes: usize,
    pub duration_ms: u64,
    pub started_at_ms: u64,
    pub stopped_at_ms: Option<u64>,
    pub archive_path: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QaInsertionRecord {
    pub session_id: String,
    pub event: String,
    pub text: String,
    pub outcome: String,
    pub timestamp_ms: u64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QaAudioInjectRequest {
    pub label: Option<String>,
    pub duration_ms: Option<u64>,
    pub wav_base64: Option<String>,
    pub pcm_base64: Option<String>,
}

pub struct QaHarnessState {
    data_dir: Mutex<Option<PathBuf>>,
    audio_queue: Mutex<VecDeque<QaQueuedAudio>>,
    faults: Mutex<QaFaultConfig>,
    audio_sessions: Mutex<Vec<QaAudioSessionRecord>>,
    insertions: Mutex<Vec<QaInsertionRecord>>,
    active_consumers: Mutex<BTreeMap<String, Arc<dyn AudioConsumer>>>,
}

impl QaHarnessState {
    pub fn new(data_dir: Option<PathBuf>) -> Self {
        Self {
            data_dir: Mutex::new(data_dir),
            audio_queue: Mutex::new(VecDeque::new()),
            faults: Mutex::new(QaFaultConfig::default()),
            audio_sessions: Mutex::new(Vec::new()),
            insertions: Mutex::new(Vec::new()),
            active_consumers: Mutex::new(BTreeMap::new()),
        }
    }

    pub fn set_data_dir(&self, dir: PathBuf) {
        *self.data_dir.lock() = Some(dir);
    }

    pub fn data_dir(&self) -> PathBuf {
        self.data_dir
            .lock()
            .clone()
            .or_else(data_dir_override)
            .unwrap_or_else(|| std::env::temp_dir().join("openless-qa-harness"))
    }

    pub fn enqueue_audio(&self, request: QaAudioInjectRequest) -> Result<Value, String> {
        let pcm = if let Some(b64) = request.wav_base64.as_deref() {
            let decoded = base64::engine::general_purpose::STANDARD
                .decode(b64.trim())
                .map_err(|err| format!("invalid wavBase64: {err}"))?;
            normalize_wav_or_pcm(decoded)
        } else if let Some(b64) = request.pcm_base64.as_deref() {
            let mut decoded = base64::engine::general_purpose::STANDARD
                .decode(b64.trim())
                .map_err(|err| format!("invalid pcmBase64: {err}"))?;
            if decoded.len() % 2 == 1 {
                decoded.pop();
            }
            decoded
        } else {
            synthesize_speech_pcm(request.duration_ms.unwrap_or(1_000))
        };
        let bytes = pcm.len();
        let duration_ms = (bytes as u64).saturating_mul(1_000) / (u64::from(DICTATION_SAMPLE_RATE) * 2);
        let mut queue = self.audio_queue.lock();
        queue.push_back(QaQueuedAudio {
            label: request.label.clone(),
            pcm,
        });
        Ok(json!({
            "queued": queue.len(),
            "pcmBytes": bytes,
            "durationMs": duration_ms,
            "label": request.label,
        }))
    }

    pub fn set_faults(&self, faults: QaFaultConfig) -> QaFaultConfig {
        *self.faults.lock() = faults.clone();
        faults
    }

    pub fn faults(&self) -> QaFaultConfig {
        self.faults.lock().clone()
    }

    pub fn reset(&self) {
        self.audio_queue.lock().clear();
        *self.faults.lock() = QaFaultConfig::default();
        self.audio_sessions.lock().clear();
        self.insertions.lock().clear();
        self.active_consumers.lock().clear();
    }

    pub fn recorder(self: &Arc<Self>) -> Arc<dyn AudioRecorder> {
        Arc::new(QaHarnessAudioRecorder {
            state: Arc::clone(self),
        })
    }

    pub fn inserter(self: &Arc<Self>) -> Arc<dyn TextInserter> {
        Arc::new(QaHarnessTextInserter {
            state: Arc::clone(self),
        })
    }

    fn push_audio_session(&self, record: QaAudioSessionRecord) {
        let mut list = self.audio_sessions.lock();
        if list.len() >= MAX_RECORDED_EVENTS {
            list.remove(0);
        }
        list.push(record);
    }

    fn mark_audio_stopped(&self, session_id: &str) {
        let mut list = self.audio_sessions.lock();
        if let Some(record) = list.iter_mut().rev().find(|item| item.session_id == session_id) {
            record.stopped_at_ms = Some(now_unix_ms());
        }
    }

    fn push_insertion(&self, record: QaInsertionRecord) {
        let mut list = self.insertions.lock();
        if list.len() >= MAX_RECORDED_EVENTS {
            list.remove(0);
        }
        list.push(record);
    }

    pub fn snapshot_json(&self, backend: &OpenLessBackend, extra: Value) -> Value {
        let snapshot = backend.snapshot();
        let preferences = backend.get_preferences();
        let history = backend.list_history().unwrap_or_default();
        let data_dir = self.data_dir();
        let database_bytes = fs::metadata(crate::store::database_path(&data_dir))
            .map(|meta| meta.len())
            .unwrap_or(0);
        let wal_bytes = fs::metadata(data_dir.join(format!("{}-wal", crate::store::DB_FILE_NAME)))
            .map(|meta| meta.len())
            .unwrap_or(0);
        json!({
            "enabled": is_enabled(),
            "pid": std::process::id(),
            "timestampMs": now_unix_ms(),
            "dataDir": data_dir.to_string_lossy(),
            "voiceRuntimeIdle": backend.voice_runtime_idle(),
            "snapshot": snapshot,
            "preferences": preferences,
            "historyCount": history.len(),
            "historyLatest": history.first(),
            "storage": {
                "sqliteBytes": database_bytes,
                "sqliteWalBytes": wal_bytes,
            },
            "faults": self.faults.lock().clone(),
            "queuedAudioCount": self.audio_queue.lock().len(),
            "audioSessions": self.audio_sessions.lock().clone(),
            "insertions": self.insertions.lock().clone(),
            "metrics": read_process_metrics(),
            "extra": extra,
        })
    }
}

/// Portable, zero-dependency process metric probe (populates RSS/threads on Linux `/proc`;
/// macOS & Windows launchers complement this with OS-native `ps`/`WorkingSet64` sampling).
pub fn read_process_metrics() -> Value {
    let mut rss_kib: Option<u64> = None;
    let mut threads: Option<u64> = None;
    if let Ok(status) = fs::read_to_string("/proc/self/status") {
        for line in status.lines() {
            if let Some(rest) = line.strip_prefix("VmRSS:") {
                rss_kib = rest
                    .split_whitespace()
                    .next()
                    .and_then(|value| value.parse::<u64>().ok());
            } else if let Some(rest) = line.strip_prefix("Threads:") {
                threads = rest
                    .split_whitespace()
                    .next()
                    .and_then(|value| value.parse::<u64>().ok());
            }
        }
    }
    json!({
        "pid": std::process::id(),
        "rssKiB": rss_kib,
        "threads": threads,
    })
}

struct QaHarnessArchive {
    path: PathBuf,
    pcm_bytes: usize,
}

impl RecordingArchive for QaHarnessArchive {
    fn is_available(&self) -> bool {
        self.path.exists()
    }

    fn pcm_byte_len(&self) -> BoxFuture<'static, Result<u64, BackendError>> {
        let len = self.pcm_bytes as u64;
        Box::pin(async move { Ok(len) })
    }

    fn read_pcm(&self) -> BoxFuture<'static, Result<Vec<u8>, BackendError>> {
        let path = self.path.clone();
        Box::pin(async move {
            let bytes = fs::read(&path).map_err(|err| {
                BackendError::new(
                    BackendErrorCode::Persistence,
                    format!("read qa archive {}: {err}", path.display()),
                )
            })?;
            Ok(normalize_wav_or_pcm(bytes))
        })
    }

    fn discard(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        let path = self.path.clone();
        Box::pin(async move {
            let _ = fs::remove_file(&path);
            Ok(())
        })
    }
}

struct QaHarnessActiveRecording {
    state: Arc<QaHarnessState>,
    session_id: String,
    archive: Option<Arc<dyn RecordingArchive>>,
}

impl ActiveRecording for QaHarnessActiveRecording {
    fn archive(&self) -> Option<Arc<dyn RecordingArchive>> {
        self.archive.clone()
    }

    fn stop(self: Box<Self>) -> BoxFuture<'static, Result<(), BackendError>> {
        let state = self.state;
        let session_id = self.session_id;
        Box::pin(async move {
            state.active_consumers.lock().remove(&session_id);
            state.mark_audio_stopped(&session_id);
            Ok(())
        })
    }
}

struct QaHarnessAudioRecorder {
    state: Arc<QaHarnessState>,
}

impl AudioRecorder for QaHarnessAudioRecorder {
    fn start(
        &self,
        session_id: SessionId,
        _context: Arc<DictationContext>,
        consumer: Arc<dyn AudioConsumer>,
        progress: Arc<dyn RecordingProgressSink>,
    ) -> BoxFuture<'static, Result<Box<dyn ActiveRecording>, BackendError>> {
        let state = Arc::clone(&self.state);
        Box::pin(async move {
            let faults = state.faults();
            if faults.mic_denied {
                return Err(BackendError::new(
                    BackendErrorCode::PermissionDenied,
                    "qa-harness injected microphone permission denied",
                ));
            }
            let queued = state.audio_queue.lock().pop_front();
            let (label, pcm) = if faults.empty_audio {
                (Some("fault:empty-audio".into()), Vec::new())
            } else if let Some(item) = queued {
                (item.label, item.pcm)
            } else {
                let ms = faults.default_audio_ms.unwrap_or(1_000);
                (Some(format!("auto-{ms}ms")), synthesize_speech_pcm(ms))
            };

            let sid = session_id.to_string();
            state
                .active_consumers
                .lock()
                .insert(sid.clone(), Arc::clone(&consumer));

            // Feed in realistic 100ms chunks (3,200 bytes @ 16kHz s16le) so streaming
            // consumers and level meters observe incremental delivery.
            let chunk_bytes = (DICTATION_SAMPLE_RATE as usize * 2) / 10;
            let mut elapsed_ms = 0u64;
            for chunk in pcm.chunks(chunk_bytes) {
                consumer.consume_pcm_chunk(chunk);
                elapsed_ms = elapsed_ms.saturating_add(100);
                let _ = progress.publish(RecordingEvent::Level {
                    elapsed_ms,
                    level: 0.42,
                });
            }

            let archive: Option<Arc<dyn RecordingArchive>> = if !pcm.is_empty() {
                let dir = state.data_dir().join("qa-recordings");
                let _ = fs::create_dir_all(&dir);
                let path = dir.join(format!("{sid}.wav"));
                if let Ok(wav) = encode_dictation_wav(&pcm) {
                    if fs::write(&path, wav).is_ok() {
                        Some(Arc::new(QaHarnessArchive {
                            path,
                            pcm_bytes: pcm.len(),
                        }))
                    } else {
                        None
                    }
                } else {
                    None
                }
            } else {
                None
            };

            let duration_ms =
                (pcm.len() as u64).saturating_mul(1_000) / (u64::from(DICTATION_SAMPLE_RATE) * 2);
            state.push_audio_session(QaAudioSessionRecord {
                session_id: sid.clone(),
                label,
                pcm_bytes: pcm.len(),
                duration_ms,
                started_at_ms: now_unix_ms(),
                stopped_at_ms: None,
                archive_path: archive
                    .as_ref()
                    .map(|_| state.data_dir().join("qa-recordings").join(format!("{sid}.wav")).to_string_lossy().into_owned()),
            });

            Ok(Box::new(QaHarnessActiveRecording {
                state,
                session_id: sid,
                archive,
            }) as Box<dyn ActiveRecording>)
        })
    }

    fn feed_pcm(&self, session_id: SessionId, pcm: &[u8]) -> Result<(), BackendError> {
        let sid = session_id.to_string();
        let consumer = self.state.active_consumers.lock().get(&sid).cloned();
        if let Some(consumer) = consumer {
            consumer.consume_pcm_chunk(pcm);
            Ok(())
        } else {
            Err(BackendError::new(
                BackendErrorCode::InvalidState,
                "no active qa-harness recording session",
            ))
        }
    }
}

struct QaHarnessTextInserter {
    state: Arc<QaHarnessState>,
}

struct QaHarnessInsertionSession {
    state: Arc<QaHarnessState>,
    session_id: String,
}

impl TextInserter for QaHarnessTextInserter {
    fn begin(
        &self,
        session_id: SessionId,
        _context: Arc<DictationContext>,
    ) -> BoxFuture<'static, Result<Arc<dyn TextInsertionSession>, BackendError>> {
        let state = Arc::clone(&self.state);
        Box::pin(async move {
            Ok(Arc::new(QaHarnessInsertionSession {
                state,
                session_id: session_id.to_string(),
            }) as Arc<dyn TextInsertionSession>)
        })
    }
}

impl TextInsertionSession for QaHarnessInsertionSession {
    fn supports_streaming(&self) -> bool {
        false
    }

    fn write(&self, text: String) -> BoxFuture<'static, Result<InsertWriteResult, BackendError>> {
        let state = Arc::clone(&self.state);
        let session_id = self.session_id.clone();
        Box::pin(async move {
            let written_chars = text.chars().count();
            state.push_insertion(QaInsertionRecord {
                session_id,
                event: "write".into(),
                text,
                outcome: "written".into(),
                timestamp_ms: now_unix_ms(),
            });
            Ok(InsertWriteResult { written_chars })
        })
    }

    fn copy(&self, text: String) -> BoxFuture<'static, Result<(), BackendError>> {
        let state = Arc::clone(&self.state);
        let session_id = self.session_id.clone();
        Box::pin(async move {
            state.push_insertion(QaInsertionRecord {
                session_id,
                event: "copy".into(),
                text,
                outcome: "copied".into(),
                timestamp_ms: now_unix_ms(),
            });
            Ok(())
        })
    }

    fn finish(
        &self,
        final_text: String,
    ) -> BoxFuture<'static, Result<InsertOutcome, BackendError>> {
        let state = Arc::clone(&self.state);
        let session_id = self.session_id.clone();
        Box::pin(async move {
            let faults = state.faults();
            if faults.insert_fail {
                state.push_insertion(QaInsertionRecord {
                    session_id,
                    event: "finish".into(),
                    text: final_text,
                    outcome: "error".into(),
                    timestamp_ms: now_unix_ms(),
                });
                return Err(BackendError::new(
                    BackendErrorCode::Platform,
                    "qa-harness injected text insertion failure",
                ));
            }
            let outcome = if faults.copy_fallback {
                InsertOutcome::CopiedFallback
            } else {
                InsertOutcome::Inserted
            };
            state.push_insertion(QaInsertionRecord {
                session_id,
                event: "finish".into(),
                text: final_text,
                outcome: format!("{outcome:?}"),
                timestamp_ms: now_unix_ms(),
            });
            Ok(outcome)
        })
    }

    fn cancel(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        let state = Arc::clone(&self.state);
        let session_id = self.session_id.clone();
        Box::pin(async move {
            state.push_insertion(QaInsertionRecord {
                session_id,
                event: "cancel".into(),
                text: String::new(),
                outcome: "cancelled".into(),
                timestamp_ms: now_unix_ms(),
            });
            Ok(())
        })
    }
}
