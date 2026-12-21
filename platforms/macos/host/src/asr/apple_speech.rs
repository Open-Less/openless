use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Context, Result};
use block2::RcBlock;
use futures_util::future::BoxFuture;
use objc2::rc::{autoreleasepool, Retained};
use objc2::runtime::{AnyClass, AnyObject, Bool};
use objc2::{msg_send, sel};
use openless_core::{
    AudioConsumer, BackendError, BackendErrorCode, DictationContext, LocalAsrPreparePhase,
    LocalAsrPrepareProgress, LocalAsrRuntimeKind, SessionId, TextStreamSink, TranscriptOutput,
    TranscriptionEngine, TranscriptionSession,
};
use parking_lot::Mutex;

use crate::asr::wav::encode_wav_16k_mono;
use crate::asr::RawTranscript;

#[path = "apple_speech_analyzer.rs"]
mod analyzer;

const SF_AUTH_NOT_DETERMINED: i64 = 0;
const SF_AUTH_DENIED: i64 = 1;
const SF_AUTH_RESTRICTED: i64 = 2;
const SF_AUTH_AUTHORIZED: i64 = 3;

const RECOGNITION_WAIT: Duration = Duration::from_secs(60);
const RECOGNITION_POLL: Duration = Duration::from_millis(100);
const SF_TASK_STATE_COMPLETED: i64 = 4;
const COMPLETION_GRACE: Duration = Duration::from_millis(250);
const FINAL_QUIESCENCE: Duration = Duration::from_secs(5);
const AUTHORIZATION_WAIT: Duration = Duration::from_secs(30);
const AVAILABILITY_WAIT: Duration = Duration::from_secs(3);
const AVAILABILITY_POLL: Duration = Duration::from_millis(100);
const NO_SPEECH_ERROR_DOMAIN: &str = "kAFAssistantErrorDomain";
const NO_SPEECH_ERROR_CODE: i64 = 1110;

/// Raw-pointer wrapper for `SFSpeechRecognitionTask`, used only to store the
/// task handle from the spawn_blocking thread into
/// `AppleSpeechAsr::active_task` so any thread (including one being cancelled
/// on the tokio runtime) can call `-[SFSpeechRecognitionTask cancel]` to stop
/// recognition.
///
/// SAFETY: `SFSpeechRecognitionTask` is a standard objc/ARC object whose
/// `cancel` is documented by Speech.framework as safe to call from any thread
/// (it dispatches to its own queue internally). The pointer is only stored in
/// `active_task` or passed to `cancel` — never dereferenced or mutated. It is
/// held only while the recognition request is alive: `recognize_file` resets
/// `active_task` to `None` before returning, while recognizer / request still
/// strongly reference the task from the same stack frame, so it is not freed
/// early. Passing the raw pointer across threads and calling `cancel` is
/// therefore memory- and thread-safe. `Sync` is not implemented — the wrapper
/// is only used after being taken out under a `Mutex`, with no concurrent
/// shared references.
struct SendableTask(*mut AnyObject);

// SAFETY: see the `SendableTask` doc comment — the underlying
// SFSpeechRecognitionTask is thread-safe, `cancel` can be called
// cross-thread, and the wrapper only carries the pointer for storing and
// cancelling.
unsafe impl Send for SendableTask {}

pub struct AppleSpeechAsr {
    buffer: Mutex<Vec<u8>>,
    locale: Option<String>,
    cancel_flag: Arc<AtomicBool>,
    active_task: Arc<Mutex<Option<SendableTask>>>,
    model_progress: ModelProgress,
}

/// Receives the system speech model's download progress for the settings page.
pub type ModelProgress = Arc<dyn Fn(LocalAsrPrepareProgress) + Send + Sync>;

impl AppleSpeechAsr {
    pub fn new(locale: Option<String>, model_progress: ModelProgress) -> Self {
        Self {
            buffer: Mutex::new(Vec::new()),
            locale,
            cancel_flag: Arc::new(AtomicBool::new(false)),
            active_task: Arc::new(Mutex::new(None)),
            model_progress,
        }
    }

    #[cfg(test)]
    pub fn buffer_duration_ms(&self) -> u64 {
        (self.buffer.lock().len() as u64 / 2) * 1000 / 16_000
    }

    pub async fn transcribe(&self) -> Result<RawTranscript> {
        let pcm = self.buffer.lock().clone();
        if pcm.is_empty() {
            return Ok(RawTranscript {
                text: String::new(),
                duration_ms: 0,
            });
        }
        let duration_ms = (pcm.len() as u64 / 2) * 1000 / 16_000;
        let locale = self.locale.clone();

        if self.cancel_flag.load(Ordering::SeqCst) {
            bail!("语音识别已取消");
        }
        let cancel_flag = Arc::clone(&self.cancel_flag);
        let active_task = Arc::clone(&self.active_task);
        let model_progress = Arc::clone(&self.model_progress);

        let result = crate::desktop_host::runtime::spawn_blocking(move || {
            autoreleasepool(|_| {
                transcribe_pcm_blocking(
                    &pcm,
                    duration_ms,
                    locale.as_deref(),
                    &cancel_flag,
                    &active_task,
                    model_progress,
                )
            })
        })
        .await
        .context("apple-speech transcribe spawn_blocking join 失败")?;

        if result.is_ok() {
            self.buffer.lock().clear();
        }
        result
    }

    pub fn cancel(&self) {
        self.cancel_flag.store(true, Ordering::SeqCst);
        if let Some(task) = self.active_task.lock().take() {
            // SAFETY: `task.0` is the SFSpeechRecognitionTask pointer returned
            // by `recognitionTaskWithRequest:`. `-[SFSpeechRecognitionTask
            // cancel]` takes no arguments, returns nothing, and is documented
            // by Speech.framework as callable from any thread. Only cancel is
            // invoked, the pointer is not dereferenced, and the handle is not
            // used again (already taken out of the Option).
            let _: () = unsafe { msg_send![task.0, cancel] };
            log::info!("[apple-speech] recognition task cancelled");
        }
        self.buffer.lock().clear();
    }
}

impl Default for AppleSpeechAsr {
    fn default() -> Self {
        Self::new(None, Arc::new(|_| {}))
    }
}

impl crate::recorder::AudioConsumer for AppleSpeechAsr {
    fn consume_pcm_chunk(&self, pcm: &[u8]) {
        self.buffer.lock().extend_from_slice(pcm);
    }
}

fn transcribe_pcm_blocking(
    pcm: &[u8],
    duration_ms: u64,
    locale: Option<&str>,
    cancel_flag: &AtomicBool,
    active_task: &Mutex<Option<SendableTask>>,
    model_progress: ModelProgress,
) -> Result<RawTranscript> {
    let samples: Vec<i16> = pcm
        .as_chunks::<2>()
        .0
        .iter()
        .map(|chunk| i16::from_le_bytes(*chunk))
        .collect();
    let cancelled = || cancel_flag.load(Ordering::SeqCst);
    match analyzer::transcribe(&samples, duration_ms, locale, &cancelled) {
        analyzer::Outcome::Text(text) => {
            log::info!(
                "[apple-speech] SpeechAnalyzer finished: {} chars",
                text.chars().count()
            );
            return Ok(RawTranscript { text, duration_ms });
        }
        analyzer::Outcome::Stopped => bail!("语音识别已取消"),
        analyzer::Outcome::ModelMissing => install_model(locale, model_progress),
        analyzer::Outcome::Unsupported => {}
        analyzer::Outcome::Failed(error) => {
            log::warn!("[apple-speech] SpeechAnalyzer failed: {error}")
        }
    }
    log::info!("[apple-speech] using SFSpeechRecognizer");

    ensure_authorized()?;
    let wav = encode_wav_16k_mono(&samples);

    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let path = std::env::temp_dir().join(format!(
        "openless-apple-speech-{}.wav",
        uuid::Uuid::new_v4()
    ));
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&path)
        .with_context(|| format!("创建私有语音文件失败: {}", path.display()))?;
    let _cleanup = TempFileGuard(&path);
    file.write_all(&wav)
        .with_context(|| format!("写临时 wav 失败: {}", path.display()))?;

    let path_str = path
        .to_str()
        .ok_or_else(|| anyhow!("临时 wav 路径含非 UTF-8 字符: {}", path.display()))?;
    let text = recognize_file(path_str, locale, duration_ms, cancel_flag, active_task)?;

    Ok(RawTranscript { text, duration_ms })
}

/// Downloads the model in the background; dictation uses the old engine meanwhile.
fn install_model(locale: Option<&str>, report: ModelProgress) {
    static INSTALLING: AtomicBool = AtomicBool::new(false);
    if INSTALLING.swap(true, Ordering::AcqRel) {
        return;
    }
    let locale = locale.map(str::to_owned);
    std::thread::spawn(move || {
        let publish = |phase, percent, error| {
            report(LocalAsrPrepareProgress {
                runtime: LocalAsrRuntimeKind::Generic,
                phase,
                model_alias: PROVIDER_ID.into(),
                label: locale.clone().unwrap_or_default(),
                percent,
                error,
            })
        };
        log::info!("[apple-speech] downloading the SpeechAnalyzer model");
        let last = std::cell::Cell::new(-1);
        let outcome = analyzer::install(locale.as_deref(), &|fraction| {
            let percent = (fraction * 100.0) as i32;
            if last.replace(percent) != percent {
                publish(LocalAsrPreparePhase::Model, Some(percent.into()), None);
            }
        });
        // Cleared first so a dictation started from this event can retry.
        INSTALLING.store(false, Ordering::Release);
        if let analyzer::Outcome::Failed(error) = outcome {
            log::warn!("[apple-speech] SpeechAnalyzer model download failed: {error}");
            publish(LocalAsrPreparePhase::Failed, None, Some(error));
        } else {
            log::info!("[apple-speech] SpeechAnalyzer model is ready");
            publish(LocalAsrPreparePhase::Finished, None, None);
        }
    });
}

fn ensure_authorized() -> Result<()> {
    let cls = speech_recognizer_class()?;

    // SFSpeechRecognizer.authorizationStatus (class method).
    // SAFETY: `cls` is the resolved `SFSpeechRecognizer` class object;
    // `authorizationStatus` is a no-argument class method returning NSInteger
    // (i64).
    let status: i64 = unsafe { msg_send![cls, authorizationStatus] };
    if status == SF_AUTH_AUTHORIZED {
        return Ok(());
    }
    if status == SF_AUTH_DENIED {
        bail!("语音识别权限被拒绝，请在 系统设置 → 隐私与安全性 → 语音识别 中允许 OpenLess");
    }
    if status == SF_AUTH_RESTRICTED {
        bail!("此设备的语音识别功能受限（可能由家长控制或 MDM 策略禁用）");
    }
    if status != SF_AUTH_NOT_DETERMINED {
        bail!("语音识别授权状态未知: {status}");
    }

    let (tx, rx) = mpsc::channel();
    let block = RcBlock::new(move |granted_status: i64| {
        let _ = tx.send(granted_status);
    });
    log::info!("[apple-speech] requesting SFSpeechRecognizer authorization");
    // SAFETY: `requestAuthorization:` takes a
    // `void(^)(SFSpeechRecognizerAuthorizationStatus)` block whose callback
    // argument is NSInteger (i64). `&*block` is a stable block2 pointer and
    // the block is owned by `block` until end of scope — the callback fires
    // after the user answers the system prompt, before `rx.recv_timeout`
    // returns, so the block outlives the callback.
    let _: () = unsafe { msg_send![cls, requestAuthorization: &*block] };

    let granted = match rx.recv_timeout(AUTHORIZATION_WAIT) {
        Ok(s) => s,
        Err(err) => bail!("等待语音识别授权超时或失败: {err}"),
    };
    match granted {
        SF_AUTH_AUTHORIZED => Ok(()),
        SF_AUTH_DENIED => {
            bail!("语音识别权限被拒绝，请在 系统设置 → 隐私与安全性 → 语音识别 中允许 OpenLess")
        }
        SF_AUTH_RESTRICTED => bail!("此设备的语音识别功能受限"),
        other => bail!("语音识别未获授权（状态 {other}）"),
    }
}

fn recognize_file(
    wav_path: &str,
    locale: Option<&str>,
    duration_ms: u64,
    cancel_flag: &AtomicBool,
    active_task: &Mutex<Option<SendableTask>>,
) -> Result<String> {
    let recognizer_owner = create_recognizer(locale)?;
    let recognizer = Retained::as_ptr(&recognizer_owner) as *mut AnyObject;

    wait_until_available(recognizer)?;

    let url = file_url(wav_path)?;
    let request_owner = create_url_request(url)?;
    let request = Retained::as_ptr(&request_owner) as *mut AnyObject;

    configure_on_device(recognizer, request);

    // Enable partial results explicitly: utterance boundary signals (results
    // with non-null speechRecognitionMetadata) arrive in non-final callbacks;
    // without partials there are no boundaries to accumulate on.
    // SAFETY: `request` is an SFSpeechURLRecognitionRequest (the BOOL setter
    // comes from the parent class).
    let _: () = unsafe { msg_send![request, setShouldReportPartialResults: Bool::new(true)] };
    // SAFETY: as above; the property exists since macOS 13.
    let _: () = unsafe { msg_send![request, setAddsPunctuation: Bool::new(true)] };

    let shared = Arc::new(Mutex::new(RecognitionShared::default()));
    let shared_cb = Arc::clone(&shared);
    let block = RcBlock::new(move |result: *mut AnyObject, error: *mut AnyObject| {
        let (recognized, callback_error) = extract_callback(result, error);
        let mut s = shared_cb.lock();
        s.record_callback(recognized, callback_error, Instant::now());
    });

    log::info!("[apple-speech] starting recognitionTaskWithRequest");
    // SAFETY: `recognizer` is valid; `request` is a valid
    // `SFSpeechURLRecognitionRequest`; `&*block` is a stable block pointer and
    // the block is owned by `block` until end of scope. The returned
    // `SFSpeechRecognitionTask` is strongly referenced by the recognizer until
    // completion; we additionally store the handle in `active_task` so
    // `cancel()` can terminate it from another thread (see the SendableTask
    // docs).
    let task: *mut AnyObject = unsafe {
        msg_send![
            recognizer,
            recognitionTaskWithRequest: request,
            resultHandler: &*block
        ]
    };

    // SAFETY: the framework returned an autoreleased task. Hold a strong
    // reference on this worker until the cross-thread slot has been cleared.
    let task_owner =
        unsafe { Retained::retain(task) }.ok_or_else(|| anyhow!("无法创建 Apple 语音识别任务"))?;
    let _task_owner = RecognitionTaskGuard(task_owner);

    *active_task.lock() = Some(SendableTask(task));
    let _task_guard = ActiveTaskGuard(active_task);

    let deadline = Instant::now() + recognition_wait_budget(duration_ms);
    loop {
        let now = Instant::now();
        let mut s = shared.lock();
        let decision = s.lifecycle.decide(
            now,
            cancel_flag.load(Ordering::SeqCst),
            s.error.is_some(),
            now >= deadline,
        );
        match decision {
            RecognitionDecision::Cancel => {
                drop(s);
                if let Some(t) = active_task.lock().take() {
                    // SAFETY: see the SendableTask docs — `cancel` takes no
                    // arguments, is callable cross-thread, and is only invoked,
                    // never dereferenced.
                    let _: () = unsafe { msg_send![t.0, cancel] };
                }
                bail!("语音识别已取消");
            }
            RecognitionDecision::Error => {
                let Some(err) = s.error.take() else {
                    bail!("语音识别失败：终止状态缺少错误详情");
                };
                let salvaged = s.acc.salvage();
                if salvaged.is_empty() {
                    bail!("语音识别失败: {err}");
                }
                log::warn!(
                    "[apple-speech] recognition error after {} segment(s); returning salvaged text: {err}",
                    s.acc.segment_count()
                );
                return Ok(salvaged);
            }
            RecognitionDecision::Finish => {
                let text = s.acc.salvage();
                log::info!(
                    "[apple-speech] recognition finished: {} segment(s), {} chars",
                    s.acc.segment_count(),
                    text.chars().count()
                );
                return Ok(text);
            }
            RecognitionDecision::Timeout => bail!("等待语音识别结果超时"),
            RecognitionDecision::Wait => drop(s),
        }

        std::thread::sleep(RECOGNITION_POLL);
        // SAFETY: `task` stays alive, strongly referenced by the recognizer
        // within this stack frame (see above); `state` is a no-argument
        // read-only property returning NSInteger (i64). Reading an integer
        // property across threads at worst yields a momentarily stale value,
        // caught up on the next round (~100ms), without affecting correctness.
        let state: i64 = unsafe { msg_send![task, state] };
        if state == SF_TASK_STATE_COMPLETED {
            shared.lock().lifecycle.record_completed(Instant::now());
        }
    }
}

fn recognition_wait_budget(duration_ms: u64) -> Duration {
    RECOGNITION_WAIT.max(Duration::from_millis(duration_ms).saturating_add(Duration::from_secs(30)))
}

struct ActiveTaskGuard<'a>(&'a Mutex<Option<SendableTask>>);

struct RecognitionTaskGuard(Retained<AnyObject>);

impl Drop for RecognitionTaskGuard {
    fn drop(&mut self) {
        // SAFETY: this guard owns the task; cancel is valid even after completion.
        let _: () = unsafe { msg_send![&*self.0, cancel] };
    }
}

impl Drop for ActiveTaskGuard<'_> {
    fn drop(&mut self) {
        *self.0.lock() = None;
    }
}

fn wait_until_available(recognizer: *mut AnyObject) -> Result<()> {
    let deadline = std::time::Instant::now() + AVAILABILITY_WAIT;
    loop {
        // SAFETY: `recognizer` is valid; `isAvailable` is a no-argument call
        // returning BOOL.
        let available: Bool = unsafe { msg_send![recognizer, isAvailable] };
        if available.as_bool() {
            return Ok(());
        }
        if std::time::Instant::now() >= deadline {
            bail!(
                "当前语言的语音识别暂不可用：系统可能仍在准备识别资源，或需在 系统设置 → 键盘 → 听写 中下载对应语言。可稍后重试，或改用其它 ASR。"
            );
        }
        std::thread::sleep(AVAILABILITY_POLL);
    }
}

fn configure_on_device(recognizer: *mut AnyObject, request: *mut AnyObject) {
    // SFSpeechRecognizer.supportsOnDeviceRecognition (macOS 10.15+, BOOL
    // property).
    // SAFETY: `recognizer` is valid; no-argument call returning BOOL.
    let supports: Bool = unsafe { msg_send![recognizer, supportsOnDeviceRecognition] };
    if supports.as_bool() {
        // SFSpeechRecognitionRequest.requiresOnDeviceRecognition = YES.
        // SAFETY: `request` is an SFSpeechURLRecognitionRequest (the setter is
        // provided by the parent class SFSpeechRecognitionRequest); BOOL
        // argument.
        let _: () = unsafe { msg_send![request, setRequiresOnDeviceRecognition: Bool::new(true)] };
        log::info!("[apple-speech] on-device recognition enabled");
    } else {
        log::info!(
            "[apple-speech] on-device unsupported for current locale; using default (may use network)"
        );
    }
}

#[derive(Default)]
struct RecognitionShared {
    acc: SegmentAccumulator,
    lifecycle: RecognitionLifecycle,
    error: Option<String>,
}

struct RecognizedCallback {
    text: String,
    utterance_ended: bool,
    is_final: bool,
}

impl RecognitionShared {
    fn record_callback(
        &mut self,
        recognized: Option<RecognizedCallback>,
        error: Option<String>,
        at: Instant,
    ) {
        if let Some(result) = recognized {
            if result.utterance_ended {
                log::info!(
                    "[apple-speech] utterance boundary: segment captured ({} chars)",
                    result.text.chars().count()
                );
            }
            self.acc
                .fold(&result.text, result.utterance_ended, result.is_final);
            self.lifecycle.record_callback(at, result.is_final);
        }
        if self.error.is_none() {
            self.error = error;
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RecognitionDecision {
    Wait,
    Finish,
    Cancel,
    Error,
    Timeout,
}

#[derive(Default)]
struct RecognitionLifecycle {
    completed_at: Option<Instant>,
    last_callback_at: Option<Instant>,
    saw_final: bool,
}

impl RecognitionLifecycle {
    fn record_callback(&mut self, at: Instant, is_final: bool) {
        self.last_callback_at = Some(at);
        self.saw_final |= is_final;
    }

    fn record_completed(&mut self, at: Instant) {
        self.completed_at.get_or_insert(at);
    }

    fn decide(
        &self,
        now: Instant,
        cancelled: bool,
        has_error: bool,
        deadline_reached: bool,
    ) -> RecognitionDecision {
        if cancelled {
            return RecognitionDecision::Cancel;
        }
        if has_error {
            return RecognitionDecision::Error;
        }

        let completion_settled = self
            .completed_at
            .map(|at| now.saturating_duration_since(at) >= COMPLETION_GRACE)
            .unwrap_or(false)
            && self
                .last_callback_at
                .map(|at| now.saturating_duration_since(at) >= COMPLETION_GRACE)
                .unwrap_or(true);
        let final_quiesced = self.saw_final
            && self
                .last_callback_at
                .map(|at| now.saturating_duration_since(at) >= FINAL_QUIESCENCE)
                .unwrap_or(false);
        if completion_settled || final_quiesced {
            return RecognitionDecision::Finish;
        }
        if deadline_reached {
            return RecognitionDecision::Timeout;
        }
        RecognitionDecision::Wait
    }
}

fn extract_callback(
    result: *mut AnyObject,
    error: *mut AnyObject,
) -> (Option<RecognizedCallback>, Option<String>) {
    if is_no_speech_error(error) {
        // Silence is an empty transcript, not a failure; text already heard is kept.
        return (
            Some(RecognizedCallback {
                text: String::new(),
                utterance_ended: false,
                is_final: true,
            }),
            None,
        );
    }
    let callback_error = if !error.is_null() {
        Some(ns_error_description(error))
    } else if result.is_null() {
        Some("识别返回空结果".to_string())
    } else {
        None
    };
    if result.is_null() {
        return (None, callback_error);
    }
    // SAFETY: `result` is non-null and an `SFSpeechRecognitionResult`;
    // `isFinal` is a no-argument call returning BOOL.
    let is_final: Bool = unsafe { msg_send![result, isFinal] };
    // Non-null speechRecognitionMetadata = an utterance ends (macOS 11.3+).
    // Older systems lack the selector; probe with respondsToSelector first to
    // avoid crashing on an unknown selector.
    // SAFETY: `respondsToSelector:` is an NSObject protocol method taking a Sel
    // and returning BOOL.
    let has_metadata_sel: Bool =
        unsafe { msg_send![result, respondsToSelector: sel!(speechRecognitionMetadata)] };
    let utterance_ended = if has_metadata_sel.as_bool() {
        // SAFETY: the selector's existence was confirmed above; no-argument
        // call returning an object pointer (possibly nil).
        let metadata: *mut AnyObject = unsafe { msg_send![result, speechRecognitionMetadata] };
        !metadata.is_null()
    } else {
        false
    };
    // result.bestTranscription.formattedString → NSString → Rust String.
    // SAFETY: `result` is non-null; `bestTranscription` returns SFTranscription
    // (possibly nil), `formattedString` returns NSString.
    let transcription: *mut AnyObject = unsafe { msg_send![result, bestTranscription] };
    let text = if transcription.is_null() {
        String::new()
    } else {
        let formatted: *mut AnyObject = unsafe { msg_send![transcription, formattedString] };
        ns_string_to_rust(formatted)
    };
    let recognized = RecognizedCallback {
        text,
        utterance_ended,
        is_final: is_final.as_bool(),
    };
    (Some(recognized), callback_error)
}

#[derive(Default)]
struct SegmentAccumulator {
    segments: Vec<String>,
    current: String,
    current_generation_active: bool,
    cumulative_replay_candidate: Option<String>,
}

impl SegmentAccumulator {
    fn fold(&mut self, text: &str, utterance_ended: bool, is_final: bool) {
        if utterance_ended {
            let segment = if text.trim().is_empty() {
                std::mem::take(&mut self.current)
            } else {
                text.to_string()
            };
            self.push_segment(&segment);
            self.current.clear();
            self.current_generation_active = false;
            self.cumulative_replay_candidate = Some(normalized(&self.joined()));
        } else if is_final {
            let segment = if text.trim().is_empty() {
                std::mem::take(&mut self.current)
            } else {
                text.to_string()
            };
            let normalized_segment = normalized(&segment);
            let is_cumulative_replay = !self.current_generation_active
                && self.cumulative_replay_candidate.as_deref() == Some(normalized_segment.as_str());
            if !is_cumulative_replay {
                self.push_segment(&segment);
                self.cumulative_replay_candidate = None;
            }
            self.current.clear();
            self.current_generation_active = false;
        } else if self.reset_detected(text) {
            let previous = std::mem::take(&mut self.current);
            self.push_segment(&previous);
            self.current = text.to_string();
            self.current_generation_active = true;
            self.cumulative_replay_candidate = None;
        } else {
            self.current = text.to_string();
            self.current_generation_active = true;
            self.cumulative_replay_candidate = None;
        }
    }

    fn reset_detected(&self, text: &str) -> bool {
        let current_chars = self.current.chars().count();
        let new_chars = text.chars().count();
        current_chars >= 12 && new_chars.saturating_mul(3) < current_chars
    }

    fn push_segment(&mut self, text: &str) {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return;
        }
        self.segments.push(trimmed.to_string());
    }

    fn salvage(&mut self) -> String {
        if self.current_generation_active {
            let current = std::mem::take(&mut self.current);
            self.push_segment(&current);
            self.current_generation_active = false;
        }
        self.joined()
    }

    fn segment_count(&self) -> usize {
        self.segments.len()
    }

    fn joined(&self) -> String {
        let mut out = String::new();
        for segment in &self.segments {
            if out.is_empty() {
                out.push_str(segment);
                continue;
            }
            let join_bare = matches!(
                (out.chars().last(), segment.chars().next()),
                (Some(prev), Some(next)) if should_join_without_space(prev, next)
            );
            if !join_bare {
                out.push(' ');
            }
            out.push_str(segment);
        }
        out
    }
}

fn should_join_without_space(prev: char, next: char) -> bool {
    (is_han_or_japanese(prev) && is_han_or_japanese(next))
        || (is_cjk_punctuation(prev) && is_han_or_japanese(next))
        || (is_han_or_japanese(prev) && is_cjk_punctuation(next))
        || is_opening_punctuation(prev)
        || is_closing_punctuation(next)
}

fn is_han_or_japanese(c: char) -> bool {
    matches!(
        c as u32,
        0x3400..=0x4DBF
            | 0x4E00..=0x9FFF
            | 0xF900..=0xFAFF
            | 0x20000..=0x2FA1F
            | 0x3040..=0x30FF
            | 0x31F0..=0x31FF
            | 0xFF66..=0xFF9D
    )
}

fn is_cjk_punctuation(c: char) -> bool {
    matches!(
        c,
        '、' | '。'
            | '，'
            | '！'
            | '？'
            | '：'
            | '；'
            | '「'
            | '」'
            | '『'
            | '』'
            | '【'
            | '】'
            | '《'
            | '》'
            | '〈'
            | '〉'
            | '・'
            | '〜'
            | '…'
            | '—'
    )
}

fn is_opening_punctuation(c: char) -> bool {
    matches!(
        c,
        '(' | '[' | '{' | '（' | '［' | '｛' | '「' | '『' | '【' | '《' | '〈'
    )
}

fn is_closing_punctuation(c: char) -> bool {
    matches!(
        c,
        ',' | '.'
            | '!'
            | '?'
            | ':'
            | ';'
            | ')'
            | ']'
            | '}'
            | '，'
            | '。'
            | '！'
            | '？'
            | '：'
            | '；'
            | '）'
            | '］'
            | '｝'
            | '、'
            | '」'
            | '』'
            | '】'
            | '》'
            | '〉'
    )
}

fn normalized(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace()).collect()
}

fn speech_recognizer_class() -> Result<&'static AnyClass> {
    AnyClass::get("SFSpeechRecognizer").ok_or_else(|| {
        anyhow!("SFSpeechRecognizer 类不可用（需要 macOS 10.15+ 并链接 Speech.framework）")
    })
}

fn create_recognizer(locale: Option<&str>) -> Result<Retained<AnyObject>> {
    let cls = speech_recognizer_class()?;
    let requested_locale = locale
        .map(|locale| {
            ns_locale(locale).ok_or_else(|| anyhow!("Apple Speech 无法使用所选语言 {locale}"))
        })
        .transpose()?;
    let recognizer: *mut AnyObject = match requested_locale {
        Some(ns_loc) => {
            log::info!(
                "[apple-speech] recognizer locale = {}",
                locale.unwrap_or("")
            );
            // SAFETY: `cls` is the SFSpeechRecognizer class; `alloc` yields an
            // uninitialized instance, `initWithLocale:` initializes it with a
            // valid NSLocale, and the returned instance is handed to the
            // caller (ARC-managed).
            unsafe {
                let alloc: *mut AnyObject = msg_send![cls, alloc];
                msg_send![alloc, initWithLocale: ns_loc]
            }
        }
        None => {
            // SAFETY: as above; `init` uses the system default locale.
            unsafe {
                let alloc: *mut AnyObject = msg_send![cls, alloc];
                msg_send![alloc, init]
            }
        }
    };
    // SAFETY: alloc/init returned a +1 reference; adopt it exactly once.
    unsafe { Retained::from_raw(recognizer) }
        .ok_or_else(|| anyhow!("无法创建 SFSpeechRecognizer（当前语言可能不支持语音识别）"))
}

fn ns_locale(identifier: &str) -> Option<*mut AnyObject> {
    let ns_id = ns_string_from_str(identifier).ok()?;
    let cls = AnyClass::get("NSLocale")?;
    // SAFETY: `cls` is NSLocale; `localeWithLocaleIdentifier:` takes an
    // NSString (`ns_id` is valid) and returns an autoreleased NSLocale (alive
    // in the spawn_blocking thread's autorelease pool).
    let loc: *mut AnyObject = unsafe { msg_send![cls, localeWithLocaleIdentifier: ns_id] };
    if loc.is_null() {
        None
    } else {
        Some(loc)
    }
}

pub fn native_name_to_apple_locale(native_name: &str) -> Option<String> {
    openless_core::language_catalog::apple_speech_locale(native_name)
}

fn file_url(path: &str) -> Result<*mut AnyObject> {
    let ns_path = ns_string_from_str(path)?;
    let cls = AnyClass::get("NSURL").ok_or_else(|| anyhow!("NSURL 类不可用"))?;
    // SAFETY: `cls` is NSURL; `fileURLWithPath:` takes an NSString (`ns_path`
    // is valid) and returns an autoreleased NSURL (alive in the spawn_blocking
    // thread's implicit autorelease pool).
    let url: *mut AnyObject = unsafe { msg_send![cls, fileURLWithPath: ns_path] };
    if url.is_null() {
        bail!("构造文件 URL 失败: {path}");
    }
    Ok(url)
}

fn create_url_request(url: *mut AnyObject) -> Result<Retained<AnyObject>> {
    let cls = AnyClass::get("SFSpeechURLRecognitionRequest")
        .ok_or_else(|| anyhow!("SFSpeechURLRecognitionRequest 类不可用"))?;
    // SAFETY: `cls` is the request class; `alloc`+`initWithURL:` initializes
    // the request instance with the valid `url`.
    let request: *mut AnyObject = unsafe {
        let alloc: *mut AnyObject = msg_send![cls, alloc];
        msg_send![alloc, initWithURL: url]
    };
    // SAFETY: alloc/init returned a +1 reference; adopt it exactly once.
    unsafe { Retained::from_raw(request) }
        .ok_or_else(|| anyhow!("构造 SFSpeechURLRecognitionRequest 失败"))
}

fn ns_string_from_str(s: &str) -> Result<*mut AnyObject> {
    let c = std::ffi::CString::new(s).context("字符串含 NUL，无法构造 NSString")?;
    let cls = AnyClass::get("NSString").ok_or_else(|| anyhow!("NSString 类不可用"))?;
    // SAFETY: `cls` is NSString; `stringWithUTF8String:` takes a
    // NUL-terminated C string (`c.as_ptr()` is valid while `c` lives, the call
    // completes synchronously, and NSString copies the contents).
    let ns: *mut AnyObject = unsafe { msg_send![cls, stringWithUTF8String: c.as_ptr()] };
    if ns.is_null() {
        bail!("stringWithUTF8String 返回 nil");
    }
    Ok(ns)
}

fn ns_string_to_rust(ns: *mut AnyObject) -> String {
    if ns.is_null() {
        return String::new();
    }
    // SAFETY: `ns` is non-null and an NSString; `UTF8String` returns a pointer
    // into the NSString's internal NUL-terminated UTF-8 buffer, valid while
    // the autorelease pool lives. Copied into an owned String immediately.
    let ptr: *const std::os::raw::c_char = unsafe { msg_send![ns, UTF8String] };
    if ptr.is_null() {
        return String::new();
    }
    // SAFETY: `ptr` is a valid NUL-terminated C string (from
    // NSString.UTF8String).
    unsafe { std::ffi::CStr::from_ptr(ptr) }
        .to_string_lossy()
        .into_owned()
}

/// Matched by domain and code because the description is localized.
fn is_no_speech_error(error: *mut AnyObject) -> bool {
    if error.is_null() {
        return false;
    }
    // SAFETY: `error` is a non-null NSError; `code` returns NSInteger (i64) and
    // `domain` returns NSString.
    let (code, domain): (i64, *mut AnyObject) =
        unsafe { (msg_send![error, code], msg_send![error, domain]) };
    code == NO_SPEECH_ERROR_CODE && ns_string_to_rust(domain) == NO_SPEECH_ERROR_DOMAIN
}

fn ns_error_description(error: *mut AnyObject) -> String {
    if error.is_null() {
        return "未知错误".to_string();
    }
    // SAFETY: `error` is non-null and an NSError; `localizedDescription`
    // returns NSString.
    let desc: *mut AnyObject = unsafe { msg_send![error, localizedDescription] };
    let message = ns_string_to_rust(desc);
    if message.is_empty() {
        "未知错误".to_string()
    } else {
        message
    }
}

#[cfg(test)]
fn unique_suffix() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    COUNTER.fetch_add(1, Ordering::Relaxed)
}

struct TempFileGuard<'a>(&'a std::path::Path);

impl Drop for TempFileGuard<'_> {
    fn drop(&mut self) {
        if let Err(err) = std::fs::remove_file(self.0) {
            log::warn!(
                "[apple-speech] 删除临时 wav 失败 {}: {err}",
                self.0.display()
            );
        }
    }
}

pub(crate) const PROVIDER_ID: &str = "apple-speech";

pub(crate) struct AppleSpeechTranscriptionEngine {
    pub model_progress: ModelProgress,
}

struct AppleSpeechSession {
    provider: Arc<AppleSpeechAsr>,
    finished: AtomicBool,
}

fn speech_error(error: impl std::fmt::Display) -> BackendError {
    BackendError::new(BackendErrorCode::Provider, error.to_string())
}

impl TranscriptionEngine for AppleSpeechTranscriptionEngine {
    fn start(
        &self,
        _session_id: SessionId,
        context: Arc<DictationContext>,
        _partials: Arc<dyn TextStreamSink>,
    ) -> BoxFuture<'static, Result<Arc<dyn TranscriptionSession>, BackendError>> {
        let model_progress = Arc::clone(&self.model_progress);
        Box::pin(async move {
            let locale = context
                .polish
                .working_languages
                .first()
                .map(|language| {
                    native_name_to_apple_locale(language).ok_or_else(|| {
                        speech_error(format!("Apple 语音识别不支持所选语言 {language}"))
                    })
                })
                .transpose()?;
            crate::desktop_host::runtime::spawn_blocking(|| autoreleasepool(|_| ensure_authorized()))
                .await
                .map_err(speech_error)?
                .map_err(speech_error)?;
            Ok(Arc::new(AppleSpeechSession {
                provider: Arc::new(AppleSpeechAsr::new(locale, model_progress)),
                finished: AtomicBool::new(false),
            }) as Arc<dyn TranscriptionSession>)
        })
    }
}

impl AudioConsumer for AppleSpeechSession {
    fn consume_pcm_chunk(&self, pcm: &[u8]) {
        if !self.finished.load(Ordering::Acquire) {
            crate::recorder::AudioConsumer::consume_pcm_chunk(&*self.provider, pcm);
        }
    }
}

impl TranscriptionSession for AppleSpeechSession {
    fn asr_call_label(&self) -> Option<openless_core::AsrCallLabel> {
        Some(openless_core::AsrCallLabel::new(PROVIDER_ID, None))
    }

    fn finish(&self) -> BoxFuture<'static, Result<TranscriptOutput, BackendError>> {
        let already_finished = self.finished.swap(true, Ordering::AcqRel);
        let provider = Arc::clone(&self.provider);
        Box::pin(async move {
            if already_finished || provider.cancel_flag.load(Ordering::SeqCst) {
                return Err(BackendError::new(
                    BackendErrorCode::Cancelled,
                    "Apple 语音识别已结束或取消",
                ));
            }
            let result = provider.transcribe().await.map_err(speech_error)?;
            if provider.cancel_flag.load(Ordering::SeqCst) {
                return Err(BackendError::new(
                    BackendErrorCode::Cancelled,
                    "Apple 语音识别已取消",
                ));
            }
            Ok(TranscriptOutput {
                text: result.text,
                duration_ms: result.duration_ms,
            })
        })
    }

    fn cancel(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        self.finished.store(true, Ordering::Release);
        self.provider.cancel();
        Box::pin(async { Ok(()) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::recorder::AudioConsumer;

    #[test]
    fn system_speech_framework_is_linked_without_requesting_authorization() {
        assert!(speech_recognizer_class().is_ok());
    }

    #[test]
    fn buffer_duration_tracks_consumed_pcm() {
        let asr = AppleSpeechAsr::default();
        assert_eq!(asr.buffer_duration_ms(), 0);
        asr.consume_pcm_chunk(&vec![0u8; 32_000]);
        assert_eq!(asr.buffer_duration_ms(), 1_000);
        asr.consume_pcm_chunk(&vec![0u8; 16_000]);
        assert_eq!(asr.buffer_duration_ms(), 1_500);
    }

    #[tokio::test]
    async fn cancelled_buffer_is_not_reactivated_by_transcribe() {
        let asr = AppleSpeechAsr::default();
        asr.consume_pcm_chunk(&vec![0u8; 32_000]);
        asr.cancel_flag.store(true, Ordering::SeqCst);
        assert!(asr
            .transcribe()
            .await
            .unwrap_err()
            .to_string()
            .contains("取消"));
        assert!(asr.cancel_flag.load(Ordering::SeqCst));
    }

    #[tokio::test]
    async fn cancelling_before_finish_is_polled_never_starts_recognition() {
        let session = AppleSpeechSession {
            provider: Arc::new(AppleSpeechAsr::default()),
            finished: AtomicBool::new(false),
        };
        AudioConsumer::consume_pcm_chunk(&session, &vec![0u8; 32_000]);
        let finish = session.finish();
        session.cancel().await.unwrap();
        assert_eq!(finish.await.unwrap_err().code, BackendErrorCode::Cancelled);
        assert_eq!(session.provider.buffer_duration_ms(), 0);
    }

    #[test]
    fn cancel_clears_buffer() {
        let asr = AppleSpeechAsr::default();
        asr.consume_pcm_chunk(&vec![0u8; 32_000]);
        asr.cancel();
        assert_eq!(asr.buffer_duration_ms(), 0);
    }

    #[tokio::test]
    async fn transcribe_empty_buffer_returns_empty() {
        let asr = AppleSpeechAsr::default();
        let transcript = asr.transcribe().await.unwrap();
        assert_eq!(transcript.text, "");
        assert_eq!(transcript.duration_ms, 0);
    }

    #[test]
    fn temp_file_guard_removes_file_on_drop() {
        let path = std::env::temp_dir().join(format!(
            "openless-apple-speech-test-{}.wav",
            unique_suffix()
        ));
        std::fs::write(&path, b"x").unwrap();
        assert!(path.exists());
        {
            let _guard = TempFileGuard(&path);
        }
        assert!(!path.exists());
    }

    #[test]
    fn unique_suffix_is_monotonic() {
        let a = unique_suffix();
        let b = unique_suffix();
        assert!(b > a);
    }

    #[test]
    fn cancel_flag_defaults_false_and_set_by_cancel() {
        let asr = AppleSpeechAsr::default();
        assert!(
            !asr.cancel_flag.load(Ordering::SeqCst),
            "取消标志初值应为 false"
        );
        asr.cancel();
        assert!(
            asr.cancel_flag.load(Ordering::SeqCst),
            "cancel() 应把取消标志置位，让等待轮询下一轮退出"
        );
    }

    #[test]
    fn active_task_defaults_none() {
        let asr = AppleSpeechAsr::default();
        assert!(
            asr.active_task.lock().is_none(),
            "尚未发起识别时 active_task 应为 None"
        );
    }

    #[test]
    fn active_task_guard_clears_handle_on_drop() {
        let slot: Mutex<Option<SendableTask>> = Mutex::new(None);
        *slot.lock() = Some(SendableTask(std::ptr::null_mut()));
        assert!(slot.lock().is_some());
        {
            let _guard = ActiveTaskGuard(&slot);
        }
        assert!(
            slot.lock().is_none(),
            "ActiveTaskGuard drop 后 active_task 必须清空，避免悬挂句柄"
        );
    }

    #[test]
    fn cancel_on_empty_active_task_is_noop_and_sets_flag() {
        let asr = AppleSpeechAsr::default();
        assert!(asr.active_task.lock().is_none());
        asr.cancel();
        assert!(asr.cancel_flag.load(Ordering::SeqCst));
        assert!(asr.active_task.lock().is_none());
    }

    #[tokio::test]
    async fn transcribe_empty_buffer_short_circuits_before_flag_reset() {
        let asr = AppleSpeechAsr::default();
        asr.cancel_flag.store(true, Ordering::SeqCst);
        let out = asr.transcribe().await.unwrap();
        assert_eq!(out.text, "");
        assert!(asr.cancel_flag.load(Ordering::SeqCst));
    }

    #[test]
    fn sendable_task_is_send() {
        fn assert_send<T: Send>() {}
        assert_send::<SendableTask>();
        assert_send::<Arc<Mutex<Option<SendableTask>>>>();
    }

    #[test]
    fn server_style_growing_partials_keep_full_final() {
        let mut acc = SegmentAccumulator::default();
        acc.fold("hello", false, false);
        acc.fold("hello there", false, false);
        acc.fold("hello there how are you", false, true);
        assert_eq!(acc.salvage(), "hello there how are you");
    }

    #[test]
    fn on_device_pause_segments_are_all_kept() {
        let mut acc = SegmentAccumulator::default();
        acc.fold("今天天气", false, false);
        acc.fold("今天天气很好", true, false);
        acc.fold("我们", false, false);
        acc.fold("我们去公园", false, true);
        assert_eq!(acc.salvage(), "今天天气很好我们去公园");
    }

    #[test]
    fn per_segment_finals_are_all_kept() {
        let mut acc = SegmentAccumulator::default();
        acc.fold("第一段内容", false, true);
        acc.fold("第二段内容", false, true);
        assert_eq!(acc.salvage(), "第一段内容第二段内容");
    }

    #[test]
    fn repeated_per_segment_finals_are_distinct_utterances() {
        let mut acc = SegmentAccumulator::default();
        acc.fold("hello", false, true);
        acc.fold("hello", false, true);
        assert_eq!(acc.salvage(), "hello hello");
    }

    #[test]
    fn silent_reset_without_metadata_is_salvaged() {

        let mut acc = SegmentAccumulator::default();
        acc.fold("这是停顿之前说的很长一段话啊", false, false);
        acc.fold("后", false, false);
        acc.fold("后半段", false, true);
        assert_eq!(acc.salvage(), "这是停顿之前说的很长一段话啊后半段");
    }

    #[test]
    fn small_revision_is_not_treated_as_reset() {
        let mut acc = SegmentAccumulator::default();
        acc.fold("hello there my friend", false, false);
        acc.fold("hello there my frien", false, false);
        acc.fold("hello there my friends", false, true);
        assert_eq!(acc.salvage(), "hello there my friends");
    }

    #[test]
    fn equal_boundary_segments_are_distinct_utterances() {
        let mut acc = SegmentAccumulator::default();
        acc.fold("hello", true, false);
        acc.fold("hello", true, false);
        assert_eq!(acc.salvage(), "hello hello");
    }

    #[test]
    fn longer_prefix_boundary_segment_is_not_a_cumulative_replay() {
        let mut acc = SegmentAccumulator::default();
        acc.fold("好的", true, false);
        acc.fold("好的我们继续", true, false);
        assert_eq!(acc.salvage(), "好的好的我们继续");
    }

    #[test]
    fn shorter_prefix_boundary_segment_is_not_a_cumulative_replay() {
        let mut acc = SegmentAccumulator::default();
        acc.fold("好的我们继续", true, false);
        acc.fold("好的", true, false);
        assert_eq!(acc.salvage(), "好的我们继续好的");
    }

    #[test]
    fn full_text_replay_at_final_is_not_duplicated() {
        let mut acc = SegmentAccumulator::default();
        acc.fold("今天天气很好", true, false);
        acc.fold("我们去公园", true, false);
        acc.fold("今天天气很好 我们去公园", false, true);
        assert_eq!(acc.salvage(), "今天天气很好我们去公园");
    }

    #[test]
    fn empty_boundary_text_falls_back_to_partial() {
        let mut acc = SegmentAccumulator::default();
        acc.fold("前半句", false, false);
        acc.fold("", true, false);
        acc.fold("后半句", false, true);
        assert_eq!(acc.salvage(), "前半句后半句");
    }

    #[test]
    fn salvage_includes_residual_partial() {
        let mut acc = SegmentAccumulator::default();
        acc.fold("说到一半", false, false);
        assert_eq!(acc.salvage(), "说到一半");
    }

    #[test]
    fn ascii_segments_join_with_space_cjk_join_bare() {
        let mut acc = SegmentAccumulator::default();
        acc.fold("first part", true, false);
        acc.fold("second part", true, false);
        assert_eq!(acc.salvage(), "first part second part");

        let mut mixed = SegmentAccumulator::default();
        mixed.fold("中文段落", true, false);
        mixed.fold("english tail", true, false);
        assert_eq!(mixed.salvage(), "中文段落 english tail");
    }

    #[test]
    fn non_cjk_non_ascii_segments_keep_word_spaces() {
        for (first, second, expected) in [
            ("привет", "мир", "привет мир"),
            ("مرحبا", "بالعالم", "مرحبا بالعالم"),
            ("안녕", "하세요", "안녕 하세요"),
        ] {
            let mut acc = SegmentAccumulator::default();
            acc.fold(first, true, false);
            acc.fold(second, true, false);
            assert_eq!(acc.salvage(), expected);
        }
    }

    #[test]
    fn chinese_and_japanese_scripts_join_without_spaces_around_native_punctuation() {
        let mut chinese = SegmentAccumulator::default();
        chinese.fold("你好，", true, false);
        chinese.fold("我们继续", true, false);
        assert_eq!(chinese.salvage(), "你好，我们继续");

        let mut japanese = SegmentAccumulator::default();
        japanese.fold("今日は", true, false);
        japanese.fold("晴れです。", true, false);
        assert_eq!(japanese.salvage(), "今日は晴れです。");
    }

    #[test]
    fn recognition_wait_budget_scales_with_audio_length() {
        assert_eq!(recognition_wait_budget(5_000), RECOGNITION_WAIT);
        assert_eq!(recognition_wait_budget(300_000), Duration::from_secs(330));
    }

    #[test]
    fn completed_task_waits_for_the_full_grace_period() {
        let start = Instant::now();
        let mut lifecycle = RecognitionLifecycle::default();
        lifecycle.record_completed(start);

        assert_eq!(
            lifecycle.decide(
                start + COMPLETION_GRACE - Duration::from_millis(1),
                false,
                false,
                false
            ),
            RecognitionDecision::Wait
        );
        assert_eq!(
            lifecycle.decide(start + COMPLETION_GRACE, false, false, false),
            RecognitionDecision::Finish
        );
    }

    #[test]
    fn callback_after_completed_restarts_the_grace_window() {
        let start = Instant::now();
        let late = start + Duration::from_millis(200);
        let mut lifecycle = RecognitionLifecycle::default();
        lifecycle.record_completed(start);
        lifecycle.record_callback(late, false);

        assert_eq!(
            lifecycle.decide(
                late + COMPLETION_GRACE - Duration::from_millis(1),
                false,
                false,
                false
            ),
            RecognitionDecision::Wait
        );
        assert_eq!(
            lifecycle.decide(late + COMPLETION_GRACE, false, false, false),
            RecognitionDecision::Finish
        );
    }

    #[test]
    fn final_callback_without_completed_uses_silent_fallback() {
        let start = Instant::now();
        let mut lifecycle = RecognitionLifecycle::default();
        lifecycle.record_callback(start, true);

        assert_eq!(
            lifecycle.decide(
                start + FINAL_QUIESCENCE - Duration::from_millis(1),
                false,
                false,
                false
            ),
            RecognitionDecision::Wait
        );
        assert_eq!(
            lifecycle.decide(start + FINAL_QUIESCENCE, false, false, false),
            RecognitionDecision::Finish
        );
    }

    #[test]
    fn cancellation_wins_over_error_timeout_and_completion() {
        let start = Instant::now();
        let mut lifecycle = RecognitionLifecycle::default();
        lifecycle.record_completed(start);
        assert_eq!(
            lifecycle.decide(start + COMPLETION_GRACE, true, true, true),
            RecognitionDecision::Cancel
        );
    }

    #[test]
    fn error_wins_over_timeout_and_completion_when_not_cancelled() {
        let start = Instant::now();
        let mut lifecycle = RecognitionLifecycle::default();
        lifecycle.record_completed(start);
        assert_eq!(
            lifecycle.decide(start + COMPLETION_GRACE, false, true, true),
            RecognitionDecision::Error
        );
    }

    #[test]
    fn result_and_error_in_one_callback_salvages_the_result_once() {
        let start = Instant::now();
        let mut shared = RecognitionShared::default();
        shared.record_callback(
            Some(RecognizedCallback {
                text: "已经识别的内容".to_string(),
                utterance_ended: false,
                is_final: true,
            }),
            Some("尾部错误".to_string()),
            start,
        );

        assert_eq!(
            shared
                .lifecycle
                .decide(start, false, shared.error.is_some(), false),
            RecognitionDecision::Error
        );
        assert_eq!(shared.acc.salvage(), "已经识别的内容");
        assert_eq!(shared.acc.salvage(), "已经识别的内容");
    }

    #[test]
    fn only_the_no_speech_error_becomes_an_empty_final_result() {
        autoreleasepool(|_| {
            let ns_error = |domain: &str, code: i64| -> *mut AnyObject {
                let domain = ns_string_from_str(domain).unwrap();
                let cls = AnyClass::get("NSError").unwrap();
                let info: *mut AnyObject = std::ptr::null_mut();
                // SAFETY: valid NSString domain, NSInteger code and nil userInfo.
                unsafe { msg_send![cls, errorWithDomain: domain, code: code, userInfo: info] }
            };
            let nil = std::ptr::null_mut();

            let (result, error) =
                extract_callback(nil, ns_error(NO_SPEECH_ERROR_DOMAIN, NO_SPEECH_ERROR_CODE));
            let result = result.unwrap();
            assert!(result.is_final && result.text.is_empty() && error.is_none());

            for (domain, code) in [(NO_SPEECH_ERROR_DOMAIN, 1), ("other", NO_SPEECH_ERROR_CODE)] {
                let (result, error) = extract_callback(nil, ns_error(domain, code));
                assert!(result.is_none() && error.is_some());
            }
        });
    }

    #[test]
    fn settled_completion_wins_over_timeout_but_timeout_ends_plain_waiting() {
        let start = Instant::now();
        let mut completed = RecognitionLifecycle::default();
        completed.record_completed(start);
        assert_eq!(
            completed.decide(start + COMPLETION_GRACE, false, false, true),
            RecognitionDecision::Finish
        );

        assert_eq!(
            RecognitionLifecycle::default().decide(start, false, false, true),
            RecognitionDecision::Timeout
        );
    }
}
