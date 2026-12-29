use std::collections::{HashMap, HashSet, VecDeque};

struct CaptureStream {
    _cpal: Option<cpal::Stream>,
}

impl From<cpal::Stream> for CaptureStream {
    fn from(stream: cpal::Stream) -> Self {
        Self {
            _cpal: Some(stream),
        }
    }
}
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{channel, sync_channel, Receiver, Sender, SyncSender, TrySendError};
use std::sync::{Arc, OnceLock};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::hang_diagnostics::{
    Event as DebugEvent, Facts as DebugFacts, Kind as DebugKind, Operation as DebugOperation,
    Outcome as DebugOutcome, Probe as DebugProbe,
};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{SampleFormat, StreamConfig};
pub use openless_desktop_audio::input::InputError as RecorderError;
use openless_desktop_audio::input::{
    capture_time, classify_input_error, device_name, select_input_device, start_native_input,
    try_input_candidates,
};
use parking_lot::Mutex;
use serde::Serialize;

const TARGET_SAMPLE_RATE: u32 = 16_000;
const LEVEL_RMS_GAIN: f32 = 4.0;
const AUDIO_PROCESSING_MAX_QUEUED_US: u64 = 3_000_000;
const AUDIO_PROCESSING_MAX_QUEUED_BYTES: usize = 8 * 1024 * 1024;
const AUDIO_PROCESSING_QUEUE_CAPACITY: usize = 4096;
const AUDIO_PROCESSING_SHED_ENHANCEMENT_US: u64 = 500_000;
static NEXT_CAPTURE_ID: AtomicU64 = AtomicU64::new(1);
pub(crate) const STAGED_CAPTURE_MAX_BYTES: usize = TARGET_SAMPLE_RATE as usize;
#[allow(dead_code)]
const VOICE_STAGED_CAPTURE_MAX_BYTES: usize = TARGET_SAMPLE_RATE as usize * 30 * 2;
const ACTIVATION_VAD_RMS_THRESHOLD: f32 = 0.015;
const ACTIVATION_VAD_PRE_ROLL_BYTES: usize = TARGET_SAMPLE_RATE as usize * 2 / 5;
const ACTIVATION_VAD_HANGOVER_CHUNKS: usize = 8;
#[allow(dead_code)]
const VOICE_CAPTURE_KEY_PREFIX: u64 = 1 << 63;

#[allow(dead_code)]
pub(crate) fn warm_capture_enabled(low_latency: bool, voice_activation: bool) -> bool {
    voice_activation || low_latency
}

#[allow(dead_code)]
fn voice_capture_key(generation: u64) -> u64 {
    generation | VOICE_CAPTURE_KEY_PREFIX
}

fn handle_microphone_stream_error(
    state: &StreamState,
    generation: u64,
    candidate: Option<&Mutex<InputReopenCandidate>>,
    error: cpal::Error,
    runtime_error_tx: &Sender<RecorderError>,
) {
    if !openless_desktop_audio::stream_has_failed(&error) {
        return;
    }
    if !state.is_current_stream(generation) {
        let Some(candidate) = candidate else { return };
        let mut candidate = candidate.lock();
        // Promotion takes the same lock. If it won the race this error is live.
        if !state.is_current_stream(generation) {
            *candidate = InputReopenCandidate::Failed(error);
            return;
        }
    }
    if !state.is_current_stream(generation) || !state.accepting_audio.load(Ordering::Acquire) {
        return;
    }
    log::error!("[recorder] stream error: {error}");
    let _ = runtime_error_tx.send(classify_input_error("input stream", error));
}

#[cfg_attr(target_os = "macos", path = "recorder/macos.rs")]
#[cfg_attr(windows, path = "recorder/windows.rs")]
mod playback_reference;

pub trait AudioConsumer: Send + Sync {
    fn consume_pcm_chunk(&self, pcm: &[u8]);

    fn finish_segment(&self) {}
}

pub(crate) struct AudioConsumerFanout {
    consumers: Vec<Arc<dyn AudioConsumer>>,
}

impl AudioConsumerFanout {
    pub(crate) fn new(consumers: Vec<Arc<dyn AudioConsumer>>) -> Arc<Self> {
        Arc::new(Self { consumers })
    }
}

impl AudioConsumer for AudioConsumerFanout {
    fn consume_pcm_chunk(&self, pcm: &[u8]) {
        for consumer in &self.consumers {
            consumer.consume_pcm_chunk(pcm);
        }
    }

    fn finish_segment(&self) {
        for consumer in &self.consumers {
            consumer.finish_segment();
        }
    }
}

impl<T> AudioConsumer for T
where
    T: openless_core::AudioConsumer + ?Sized,
{
    fn consume_pcm_chunk(&self, pcm: &[u8]) {
        openless_core::AudioConsumer::consume_pcm_chunk(self, pcm);
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MicrophoneDevice {
    pub name: String,
    pub is_default: bool,
}

const MAX_ARCHIVE_QUEUE_BYTES: usize = 32 * 1024 * 1024;

#[derive(Clone, Default)]
pub(crate) struct WavArchiveStatus {
    error: Arc<Mutex<Option<String>>>,
    written_bytes: Arc<AtomicU64>,
}

impl WavArchiveStatus {
    pub(crate) fn record_error(&self, message: impl Into<String>) {
        let mut slot = self.error.lock();
        if slot.is_none() {
            *slot = Some(message.into());
        }
    }

    pub(crate) fn record_written(&self, bytes: usize) {
        self.written_bytes.fetch_add(bytes as u64, Ordering::AcqRel);
    }

    pub(crate) fn written_bytes(&self) -> u64 {
        self.written_bytes.load(Ordering::Acquire)
    }

    pub(crate) fn error(&self) -> Option<String> {
        self.error.lock().clone()
    }

    pub(crate) fn is_ok(&self) -> bool {
        self.error.lock().is_none()
    }
}

enum WavArchiveMessage {
    Pcm(Vec<u8>),
    Finish,
}

struct WavArchiveWriter {
    sender: Sender<WavArchiveMessage>,
    join_handle: Mutex<Option<JoinHandle<()>>>,
    queue_full_warned: AtomicBool,
    queued_bytes: Arc<AtomicUsize>,
    max_queue_bytes: usize,
    status: WavArchiveStatus,
}

impl WavArchiveWriter {
    fn create(path: &Path) -> std::io::Result<Self> {
        Self::create_with_max_queue(path, MAX_ARCHIVE_QUEUE_BYTES)
    }

    fn create_with_max_queue(path: &Path, max_queue_bytes: usize) -> std::io::Result<Self> {
        let archiver = WavArchiver::create(path)?;
        let (sender, receiver) = channel::<WavArchiveMessage>();
        let queued_bytes = Arc::new(AtomicUsize::new(0));
        let worker_queued = Arc::clone(&queued_bytes);
        let status = WavArchiveStatus::default();
        let worker_status = status.clone();
        let join_handle = thread::Builder::new()
            .name("openless-wav-archive".into())
            .spawn(move || {
                run_wav_archive_writer(archiver, receiver, worker_queued, worker_status);
            })?;
        Ok(Self {
            sender,
            join_handle: Mutex::new(Some(join_handle)),
            queue_full_warned: AtomicBool::new(false),
            queued_bytes,
            max_queue_bytes,
            status,
        })
    }

    fn status(&self) -> WavArchiveStatus {
        self.status.clone()
    }

    fn append(&self, pcm_bytes: &[u8]) {
        if pcm_bytes.is_empty() || !self.status.is_ok() {
            return;
        }
        let reserved =
            self.queued_bytes
                .try_update(Ordering::AcqRel, Ordering::Acquire, |current| {
                    current
                        .checked_add(pcm_bytes.len())
                        .filter(|&next| next <= self.max_queue_bytes)
                });
        if reserved.is_err() {
            const MIB: usize = 1024 * 1024;
            let limit = if self.max_queue_bytes.is_multiple_of(MIB) {
                format!("{} MiB", self.max_queue_bytes / MIB)
            } else {
                format!("{} bytes", self.max_queue_bytes)
            };
            self.status
                .record_error(format!("wav archive queue exceeded {limit} limit"));
            if !self.queue_full_warned.swap(true, Ordering::Relaxed) {
                log::warn!(
                    "[recorder] wav archive queue full ({} bytes limit); dropping further archive frames",
                    self.max_queue_bytes
                );
            }
            return;
        }
        if self
            .sender
            .send(WavArchiveMessage::Pcm(pcm_bytes.to_vec()))
            .is_err()
        {
            self.queued_bytes
                .fetch_sub(pcm_bytes.len(), Ordering::AcqRel);
            self.status
                .record_error("wav archive writer stopped before PCM was queued");
            if !self.queue_full_warned.swap(true, Ordering::Relaxed) {
                log::warn!("[recorder] wav archive writer stopped before PCM was queued");
            }
        }
    }

    fn finish(&self) {
        self.finish_observed(None);
    }

    fn finish_observed(&self, parent: Option<DebugOperation>) {
        let operation = DebugOperation::child(DebugProbe::P5, parent);
        let _scope = operation.scope();
        operation.record(
            DebugEvent::ArchiveSend,
            DebugOutcome::Observed,
            DebugFacts {
                kind: DebugKind::Archive,
                ..DebugFacts::default()
            },
        );
        let _ = self.sender.send(WavArchiveMessage::Finish);
        operation.mark(DebugEvent::ArchiveSent);
        operation.mark(DebugEvent::JoinLock);
        if let Some(handle) = self.join_handle.lock().take() {
            operation.mark(DebugEvent::JoinEntered);
            let result = handle.join();
            operation.record(
                DebugEvent::JoinReturned,
                if result.is_ok() {
                    DebugOutcome::Ok
                } else {
                    DebugOutcome::Error
                },
                DebugFacts::default(),
            );
            if let Err(error) = result {
                self.status
                    .record_error(format!("wav archive writer join failed: {error:?}"));
                log::warn!("[recorder] wav archive writer join failed: {error:?}");
            }
        }
        operation.record(
            DebugEvent::ArchiveReturned,
            DebugOutcome::Returned,
            DebugFacts::default(),
        );
    }
}

impl Drop for WavArchiveWriter {
    fn drop(&mut self) {
        if self.join_handle.lock().is_some() {
            self.finish();
        }
    }
}

#[derive(Clone, Default)]
pub(crate) struct ArchiveTargets {
    pub processed: Option<PathBuf>,
    pub raw: Option<PathBuf>,
    pub write_processed: bool,
}

impl ArchiveTargets {
    pub(crate) fn processed_only(path: Option<PathBuf>) -> Self {
        Self {
            processed: path,
            raw: None,
            write_processed: true,
        }
    }

    fn canonical(&self) -> Option<PathBuf> {
        self.processed.clone().or_else(|| self.raw.clone())
    }
}

#[derive(Clone)]
pub(crate) struct RawTap {
    raw_writer: Option<Arc<WavArchiveWriter>>,
    canonical: Option<Arc<WavArchiveWriter>>,
    write_processed: bool,
}

impl RawTap {
    fn new(
        canonical: Option<Arc<WavArchiveWriter>>,
        raw_writer: Option<Arc<WavArchiveWriter>>,
        write_processed: bool,
    ) -> Self {
        Self {
            raw_writer,
            canonical,
            write_processed,
        }
    }

    fn append_pcm(&self, pcm: &[u8]) {
        if self.raw_writer.is_none() && self.write_processed {
            return;
        }
        if let Some(raw) = self.raw_writer.as_ref() {
            raw.append(pcm);
        }
        if !self.write_processed {
            if let Some(canonical) = self.canonical.as_ref() {
                canonical.append(pcm);
            }
        }
    }
}

#[derive(Clone)]
struct ForwardTarget {
    consumer: Arc<dyn AudioConsumer>,
    level_handler: Arc<dyn Fn(f32) + Send + Sync>,
    archive: Option<Arc<WavArchiveWriter>>,
    raw_archive: Option<Arc<WavArchiveWriter>>,
    write_processed: bool,
}

enum CaptureSinkState {
    Staging { pcm: VecDeque<u8> },
    Promoted(ForwardTarget),
    Discarded,
}

struct CaptureSink {
    state: Mutex<CaptureSinkState>,
    delivery_gate: Mutex<()>,
    max_bytes: usize,
    raw_tap: Arc<Mutex<Option<Arc<RawTap>>>>,
}

impl CaptureSink {
    fn raw_tap_slot(&self) -> Arc<Mutex<Option<Arc<RawTap>>>> {
        Arc::clone(&self.raw_tap)
    }

    fn new(max_bytes: usize) -> Arc<Self> {
        let max_bytes = (max_bytes.max(2) & !1).min(STAGED_CAPTURE_MAX_BYTES.max(2));
        Arc::new(Self {
            state: Mutex::new(CaptureSinkState::Staging {
                pcm: VecDeque::with_capacity(max_bytes),
            }),
            delivery_gate: Mutex::new(()),
            max_bytes,
            raw_tap: Arc::new(Mutex::new(None)),
        })
    }

    fn deliver(target: &ForwardTarget, pcm: &[u8]) {
        target.consumer.consume_pcm_chunk(pcm);
        if let Some(archive) = target.archive.as_ref().filter(|_| target.write_processed) {
            archive.append(pcm);
        }
    }

    fn promote(
        &self,
        consumer: Arc<dyn AudioConsumer>,
        level_handler: Arc<dyn Fn(f32) + Send + Sync>,
        archive: Option<Arc<WavArchiveWriter>>,
        raw_tap: Option<Arc<RawTap>>,
    ) -> Result<(), RecorderError> {
        let write_processed = raw_tap.as_ref().is_none_or(|tap| tap.write_processed);
        let raw_archive = raw_tap.as_ref().and_then(|tap| tap.raw_writer.clone());
        let mut tap_slot = self.raw_tap.lock();
        let _delivery = self.delivery_gate.lock();
        *tap_slot = raw_tap;
        let prefix = {
            let mut state = self.state.lock();
            let CaptureSinkState::Staging { pcm } = &mut *state else {
                return match &*state {
                    CaptureSinkState::Discarded => Err(RecorderError::EngineFailed(
                        "provisional capture was discarded".into(),
                    )),
                    CaptureSinkState::Promoted(_) => Err(RecorderError::EngineFailed(
                        "provisional capture was already promoted".into(),
                    )),
                    CaptureSinkState::Staging { .. } => unreachable!(),
                };
            };
            let prefix = pcm.drain(..).collect::<Vec<_>>();
            *state = CaptureSinkState::Promoted(ForwardTarget {
                consumer,
                level_handler,
                archive,
                raw_archive,
                write_processed,
            });
            prefix
        };
        let target = {
            let state = self.state.lock();
            match &*state {
                CaptureSinkState::Promoted(target) => Some(target.clone()),
                CaptureSinkState::Staging { .. } | CaptureSinkState::Discarded => None,
            }
        };
        if let Some(target) = target {
            if !prefix.is_empty() {
                if !target.write_processed {
                    if let Some(archive) = &target.archive {
                        archive.append(&prefix);
                    }
                }
                Self::deliver(&target, &prefix);
                (target.level_handler)(pcm_rms_level(&prefix));
            }
        }
        Ok(())
    }

    fn discard(&self) {
        let _delivery = self.delivery_gate.lock();
        let mut state = self.state.lock();
        match &mut *state {
            CaptureSinkState::Staging { pcm } => {
                pcm.clear();
                *state = CaptureSinkState::Discarded;
            }
            CaptureSinkState::Discarded | CaptureSinkState::Promoted(_) => {}
        }
    }
}

impl AudioConsumer for CaptureSink {
    fn consume_pcm_chunk(&self, pcm: &[u8]) {
        if pcm.is_empty() {
            return;
        }
        let target = {
            let mut state = self.state.lock();
            match &mut *state {
                CaptureSinkState::Staging { pcm: buffered } => {
                    let even_len = pcm.len() & !1;
                    let capacity = self.max_bytes & !1;
                    let remaining = capacity.saturating_sub(buffered.len());
                    buffered.extend(pcm[..even_len.min(remaining)].iter().copied());
                    None
                }
                CaptureSinkState::Promoted(target) => Some(ForwardTarget {
                    consumer: Arc::clone(&target.consumer),
                    level_handler: Arc::clone(&target.level_handler),
                    archive: target.archive.clone(),
                    raw_archive: target.raw_archive.clone(),
                    write_processed: target.write_processed,
                }),
                CaptureSinkState::Discarded => None,
            }
        };
        if let Some(target) = target {
            let _delivery = self.delivery_gate.lock();
            Self::deliver(&target, pcm);
        }
    }
}

impl CaptureSink {
    fn publish_level(&self, level: f32) {
        let target = {
            let state = self.state.lock();
            match &*state {
                CaptureSinkState::Promoted(target) => Some(Arc::clone(&target.level_handler)),
                CaptureSinkState::Staging { .. } | CaptureSinkState::Discarded => None,
            }
        };
        if let Some(level_handler) = target {
            let _delivery = self.delivery_gate.lock();
            level_handler(level);
        }
    }
}

type ActivationFaultHandler = Arc<dyn Fn(RecorderError) + Send + Sync>;

struct WarmCaptureSink {
    state: Mutex<WarmCaptureSinkState>,
    preview: Mutex<Option<openless_desktop_audio::preview::Session>>,
    delivery_gate: Mutex<()>,
    activation_consumer: Mutex<Option<Arc<dyn AudioConsumer>>>,
    activation_consumer_during_capture: AtomicBool,
    activation_generation: Mutex<Option<u64>>,
    activation_fault_handler: Mutex<Option<(u64, ActivationFaultHandler)>>,
    activation_vad: Mutex<ActivationVad>,
    max_bytes: usize,
    raw_tap: Arc<Mutex<Option<Arc<RawTap>>>>,
}

struct ActivationVadOutput {
    pcm: Option<Vec<u8>>,
    end_of_speech: bool,
}

struct ActivationVad {
    pre_roll: VecDeque<u8>,
    speech_active: bool,
    hangover_chunks: usize,
}

impl Default for ActivationVad {
    fn default() -> Self {
        Self {
            pre_roll: VecDeque::with_capacity(ACTIVATION_VAD_PRE_ROLL_BYTES),
            speech_active: false,
            hangover_chunks: 0,
        }
    }
}

impl ActivationVad {
    #[allow(dead_code)]
    fn reset(&mut self) {
        self.pre_roll.clear();
        self.speech_active = false;
        self.hangover_chunks = 0;
    }

    fn gate(&mut self, pcm: &[u8]) -> ActivationVadOutput {
        if pcm.is_empty() {
            return ActivationVadOutput {
                pcm: None,
                end_of_speech: false,
            };
        }
        let speech = pcm_rms_level(pcm) >= ACTIVATION_VAD_RMS_THRESHOLD;
        if speech {
            let mut output = if self.speech_active {
                Vec::new()
            } else {
                self.pre_roll.iter().copied().collect()
            };
            output.extend_from_slice(pcm);
            self.pre_roll.clear();
            self.speech_active = true;
            self.hangover_chunks = ACTIVATION_VAD_HANGOVER_CHUNKS;
            return ActivationVadOutput {
                pcm: Some(output),
                end_of_speech: false,
            };
        }
        if self.speech_active && self.hangover_chunks > 0 {
            self.hangover_chunks -= 1;
            return ActivationVadOutput {
                pcm: Some(pcm.to_vec()),
                end_of_speech: false,
            };
        }
        WarmCaptureSink::append_bounded(&mut self.pre_roll, pcm, ACTIVATION_VAD_PRE_ROLL_BYTES);
        let end_of_speech = self.speech_active;
        self.speech_active = false;
        ActivationVadOutput {
            pcm: None,
            end_of_speech,
        }
    }
}

enum WarmCaptureSinkState {
    Ring {
        pcm: VecDeque<u8>,
        claims: HashMap<u64, WarmCaptureClaim>,
    },
}

#[allow(dead_code)]
enum WarmCaptureClaim {
    Staging {
        pcm: VecDeque<u8>,
        pre_roll_bytes: usize,
        allow_postroll_eviction: bool,
        max_bytes: usize,
        max_level: f32,
    },
    Promoted(ForwardTarget),
}

#[allow(dead_code)]
impl WarmCaptureSink {
    fn new(max_bytes: usize) -> Arc<Self> {
        let max_bytes = (max_bytes.max(2) & !1).min(STAGED_CAPTURE_MAX_BYTES.max(2));
        Arc::new(Self {
            state: Mutex::new(WarmCaptureSinkState::Ring {
                pcm: VecDeque::with_capacity(max_bytes),
                claims: HashMap::new(),
            }),
            preview: Mutex::new(None),
            delivery_gate: Mutex::new(()),
            activation_consumer: Mutex::new(None),
            activation_consumer_during_capture: AtomicBool::new(false),
            activation_generation: Mutex::new(None),
            activation_fault_handler: Mutex::new(None),
            activation_vad: Mutex::new(ActivationVad::default()),
            max_bytes,
            raw_tap: Arc::new(Mutex::new(None)),
        })
    }

    fn activation_consumer_during_capture(&self) -> Option<Arc<dyn AudioConsumer>> {
        self.activation_consumer_during_capture
            .load(Ordering::Acquire)
            .then(|| self.activation_consumer.lock().clone())
            .flatten()
    }

    fn set_activation_consumer(&self, consumer: Option<Arc<dyn AudioConsumer>>) {
        self.activation_consumer_during_capture
            .store(false, Ordering::Release);
        *self.activation_consumer.lock() = consumer;
        self.activation_vad.lock().reset();
    }

    fn set_activation_consumer_during_capture(&self, consumer: Option<Arc<dyn AudioConsumer>>) {
        self.activation_consumer_during_capture
            .store(consumer.is_some(), Ordering::Release);
        *self.activation_consumer.lock() = consumer;
        self.activation_vad.lock().reset();
    }

    fn deliver_activation(&self, consumer: &Arc<dyn AudioConsumer>, pcm: &[u8]) {
        let gated = self.activation_vad.lock().gate(pcm);
        if let Some(pcm) = gated.pcm {
            consumer.consume_pcm_chunk(&pcm);
        }
        if gated.end_of_speech {
            consumer.finish_segment();
        }
    }

    fn append_bounded(buffer: &mut VecDeque<u8>, pcm: &[u8], max_bytes: usize) {
        let even_len = pcm.len() & !1;
        buffer.extend(pcm[..even_len].iter().copied());
        while buffer.len() > max_bytes {
            let _ = buffer.pop_front();
            let _ = buffer.pop_front();
        }
    }

    fn append_staged(
        buffer: &mut VecDeque<u8>,
        pre_roll_bytes: &mut usize,
        allow_postroll_eviction: bool,
        pcm: &[u8],
        max_bytes: usize,
    ) {
        let even_len = pcm.len() & !1;
        let incoming = &pcm[..even_len];
        let excess = buffer
            .len()
            .saturating_add(incoming.len())
            .saturating_sub(max_bytes);
        let evictable_preroll = excess.min(*pre_roll_bytes);
        for _ in 0..(evictable_preroll / 2) {
            let _ = buffer.pop_front();
            let _ = buffer.pop_front();
        }
        *pre_roll_bytes -= evictable_preroll;
        let evictable_postroll = if allow_postroll_eviction {
            excess.saturating_sub(evictable_preroll)
        } else {
            0
        };
        for _ in 0..(evictable_postroll / 2) {
            let _ = buffer.pop_front();
            let _ = buffer.pop_front();
        }
        let available = max_bytes.saturating_sub(buffer.len()) & !1;
        buffer.extend(incoming[..incoming.len().min(available)].iter().copied());
    }

    fn arm(&self, press_id: u64, include_preroll: bool) -> Result<(), RecorderError> {
        self.arm_with_limit(press_id, include_preroll, self.max_bytes)
    }

    fn arm_with_limit(
        &self,
        press_id: u64,
        include_preroll: bool,
        max_bytes: usize,
    ) -> Result<(), RecorderError> {
        let _delivery = self.delivery_gate.lock();
        let mut state = self.state.lock();
        let WarmCaptureSinkState::Ring { pcm, claims } = &mut *state;
        if claims.contains_key(&press_id) {
            return Err(RecorderError::EngineFailed(
                "warm capture generation is already armed".into(),
            ));
        }
        let max_bytes = max_bytes.max(2) & !1;
        let staged = if include_preroll {
            pcm.clone()
        } else {
            Default::default()
        };
        claims.insert(
            press_id,
            WarmCaptureClaim::Staging {
                pre_roll_bytes: staged.len(),
                allow_postroll_eviction: !include_preroll,
                max_bytes,
                pcm: staged,
                max_level: 0.0,
            },
        );
        Ok(())
    }

    fn promote(
        &self,
        press_id: u64,
        consumer: Arc<dyn AudioConsumer>,
        level_handler: Arc<dyn Fn(f32) + Send + Sync>,
        archive: Option<Arc<WavArchiveWriter>>,
        raw_tap: Option<Arc<RawTap>>,
    ) -> Result<(), RecorderError> {
        let mut tap_slot = self.raw_tap.lock();
        let _delivery = self.delivery_gate.lock();
        let write_processed = raw_tap.as_ref().is_none_or(|tap| tap.write_processed);
        let raw_archive = raw_tap.as_ref().and_then(|tap| tap.raw_writer.clone());
        *tap_slot = raw_tap;
        let (prefix, staged_level) = {
            let mut state = self.state.lock();
            let WarmCaptureSinkState::Ring { claims, .. } = &mut *state;
            let Some(claim) = claims.remove(&press_id) else {
                return Err(RecorderError::EngineFailed(
                    "warm provisional capture was not armed".into(),
                ));
            };
            let WarmCaptureClaim::Staging { pcm, max_level, .. } = claim else {
                return Err(RecorderError::EngineFailed(
                    "warm provisional capture was already promoted".into(),
                ));
            };
            let prefix = pcm.into_iter().collect::<Vec<_>>();
            claims.insert(
                press_id,
                WarmCaptureClaim::Promoted(ForwardTarget {
                    consumer,
                    level_handler,
                    archive,
                    raw_archive,
                    write_processed,
                }),
            );
            (prefix, max_level)
        };
        let target = {
            let state = self.state.lock();
            let WarmCaptureSinkState::Ring { claims, .. } = &*state;
            match claims.get(&press_id) {
                Some(WarmCaptureClaim::Promoted(target)) => Some(target.clone()),
                Some(WarmCaptureClaim::Staging { .. }) | None => None,
            }
        };
        let activation = self
            .activation_consumer_during_capture
            .load(Ordering::Acquire)
            .then(|| self.activation_consumer.lock().clone())
            .flatten();
        if let Some(target) = target {
            if !prefix.is_empty() {
                if !target.write_processed {
                    if let Some(archive) = &target.archive {
                        archive.append(&prefix);
                    }
                }
                CaptureSink::deliver(&target, &prefix);
                if let Some(activation) = activation {
                    self.deliver_activation(&activation, &prefix);
                }
            }
            (target.level_handler)(staged_level);
        }
        Ok(())
    }

    fn discard(&self, press_id: u64) {
        let _delivery = self.delivery_gate.lock();
        let mut state = self.state.lock();
        let WarmCaptureSinkState::Ring { claims, .. } = &mut *state;
        claims.remove(&press_id);
    }

    fn take_claim(&self, press_id: u64) -> Option<ForwardTarget> {
        let _delivery = self.delivery_gate.lock();
        let mut state = self.state.lock();
        let WarmCaptureSinkState::Ring { claims, .. } = &mut *state;
        match claims.remove(&press_id) {
            Some(WarmCaptureClaim::Promoted(target)) => Some(target),
            Some(WarmCaptureClaim::Staging { .. }) | None => None,
        }
    }

    fn staging_claim_ids(&self) -> Vec<u64> {
        let _delivery = self.delivery_gate.lock();
        let state = self.state.lock();
        let WarmCaptureSinkState::Ring { claims, .. } = &*state;
        claims
            .iter()
            .filter_map(|(press_id, claim)| {
                matches!(claim, WarmCaptureClaim::Staging { .. }).then_some(*press_id)
            })
            .collect()
    }

    fn has_claims(&self) -> bool {
        let _delivery = self.delivery_gate.lock();
        let state = self.state.lock();
        let WarmCaptureSinkState::Ring { claims, .. } = &*state;
        !claims.is_empty()
    }

    fn has_promoted_claims(&self) -> bool {
        let _delivery = self.delivery_gate.lock();
        let state = self.state.lock();
        let WarmCaptureSinkState::Ring { claims, .. } = &*state;
        claims
            .values()
            .any(|claim| matches!(claim, WarmCaptureClaim::Promoted(_)))
    }

    fn is_last_promoted_claim(&self, press_id: u64) -> bool {
        let _delivery = self.delivery_gate.lock();
        let state = self.state.lock();
        let WarmCaptureSinkState::Ring { claims, .. } = &*state;
        matches!(claims.get(&press_id), Some(WarmCaptureClaim::Promoted(_)))
            && claims
                .values()
                .filter(|claim| matches!(claim, WarmCaptureClaim::Promoted(_)))
                .count()
                == 1
    }

    fn discard_feedback_prefix(&self, press_id: u64) {
        let _delivery = self.delivery_gate.lock();
        let mut state = self.state.lock();
        let WarmCaptureSinkState::Ring { pcm, claims } = &mut *state;
        pcm.clear();
        if let Some(WarmCaptureClaim::Staging {
            pcm,
            pre_roll_bytes,
            max_level,
            ..
        }) = claims.get_mut(&press_id)
        {
            pcm.clear();
            *pre_roll_bytes = 0;
            *max_level = 0.0;
        }
        self.activation_vad.lock().reset();
    }

    fn invalidate_staging(&self) {
        let _delivery = self.delivery_gate.lock();
        let mut state = self.state.lock();
        let WarmCaptureSinkState::Ring { pcm, claims } = &mut *state;
        pcm.clear();
        claims.retain(|_, claim| matches!(claim, WarmCaptureClaim::Promoted(_)));
    }

    fn clear(&self) -> Vec<Arc<WavArchiveWriter>> {
        let mut tap_slot = self.raw_tap.lock();
        let _delivery = self.delivery_gate.lock();
        *tap_slot = None;
        let mut state = self.state.lock();
        let WarmCaptureSinkState::Ring { pcm, claims } = &mut *state;
        pcm.clear();
        let claims = std::mem::take(claims);
        let mut archives = Vec::new();
        for claim in claims.into_values() {
            if let WarmCaptureClaim::Promoted(target) = claim {
                archives.extend(target.archive);
                archives.extend(target.raw_archive);
            }
        }
        archives
    }
}

impl AudioConsumer for WarmCaptureSink {
    fn consume_pcm_chunk(&self, pcm: &[u8]) {
        if pcm.is_empty() || openless_desktop_audio::cue::playing() {
            return;
        }
        let _delivery = self.delivery_gate.lock();
        let (targets, has_promoted_claim, has_staging_claim) = {
            let mut state = self.state.lock();
            let WarmCaptureSinkState::Ring { pcm: ring, claims } = &mut *state;
            Self::append_bounded(ring, pcm, self.max_bytes);
            let mut targets = Vec::new();
            let mut has_promoted_claim = false;
            let mut has_staging_claim = false;
            for claim in claims.values_mut() {
                match claim {
                    WarmCaptureClaim::Staging {
                        pcm: staged,
                        pre_roll_bytes,
                        allow_postroll_eviction,
                        max_bytes,
                        ..
                    } => {
                        has_staging_claim = true;
                        Self::append_staged(
                            staged,
                            pre_roll_bytes,
                            *allow_postroll_eviction,
                            pcm,
                            *max_bytes,
                        );
                    }
                    WarmCaptureClaim::Promoted(target) => {
                        has_promoted_claim = true;
                        targets.push(target.clone());
                    }
                }
            }
            (targets, has_promoted_claim, has_staging_claim)
        };
        let activation = ((!has_promoted_claim && !has_staging_claim)
            || (has_promoted_claim
                && self
                    .activation_consumer_during_capture
                    .load(Ordering::Acquire)))
        .then(|| self.activation_consumer.lock().clone())
        .flatten();
        for target in targets {
            CaptureSink::deliver(&target, pcm);
        }
        if let Some(activation) = activation {
            self.deliver_activation(&activation, pcm);
        }
    }
}

#[allow(dead_code)]
impl WarmCaptureSink {
    fn publish_level(&self, level: f32) {
        let _delivery = self.delivery_gate.lock();
        if let Some(meter) = self.preview.lock().as_ref() {
            meter.publish(level / LEVEL_RMS_GAIN);
        }
        let level_handlers = {
            let mut state = self.state.lock();
            let WarmCaptureSinkState::Ring { claims, .. } = &mut *state;
            let mut level_handlers = Vec::new();
            for claim in claims.values_mut() {
                match claim {
                    WarmCaptureClaim::Promoted(target) => {
                        level_handlers.push(Arc::clone(&target.level_handler));
                    }
                    WarmCaptureClaim::Staging { max_level, .. } => {
                        *max_level = (*max_level).max(level);
                    }
                }
            }
            level_handlers
        };
        for level_handler in level_handlers {
            level_handler(level);
        }
    }
}

pub(crate) struct WarmStagedRecorder {
    hub: Arc<WarmCaptureHub>,
    press_id: u64,
    consumed: bool,
}

pub(crate) struct WarmActiveCapture {
    hub: Arc<WarmCaptureHub>,
    press_id: u64,
    archive_status: Option<WavArchiveStatus>,
}

// During a voice-initiated recording the finish recognizer follows the
// selected input, with the same VAD and segment boundaries as warm capture.
struct FinishVoice {
    sink: Arc<WarmCaptureSink>,
    consumer: Arc<dyn AudioConsumer>,
}

impl AudioConsumer for FinishVoice {
    fn consume_pcm_chunk(&self, pcm: &[u8]) {
        self.sink.deliver_activation(&self.consumer, pcm);
    }
}

pub(crate) struct WarmHandoff {
    pub(crate) prefix: Vec<u8>,
    pub(crate) finish: Option<Arc<dyn AudioConsumer>>,
}

impl WarmStagedRecorder {
    pub(crate) fn discard_feedback_prefix(&self) {
        self.hub.sink.discard_feedback_prefix(self.press_id);
    }

    /// Claim the single-input prefix only when Core commits the dictation.
    /// The caller owns the cold reservation after a successful transfer.
    pub(crate) fn into_smart_handoff(mut self) -> Result<WarmHandoff, RecorderError> {
        let hub = &self.hub;
        let _lifecycle = hub.lifecycle_gate.lock();
        let fallback = hub.runtime_fallback_claims.lock().contains(&self.press_id);
        let staged = hub.sink.staging_claim_ids();
        if hub.sink.has_promoted_claims()
            || staged.iter().any(|id| *id != self.press_id)
            || (!fallback && staged.is_empty())
        {
            return Err(RecorderError::EngineFailed(
                "warm capture is no longer available".into(),
            ));
        }
        hub.begin_cold_capture_locked()?;
        hub.stream_generation.fetch_add(1, Ordering::AcqRel);
        // Drain the native stream while the staging claim can still receive
        // the final callbacks. No other microphone has opened at this point.
        hub.stop_recorder();
        let prefix = {
            let _delivery = hub.sink.delivery_gate.lock();
            let mut state = hub.sink.state.lock();
            let WarmCaptureSinkState::Ring { claims, .. } = &mut *state;
            match claims.remove(&self.press_id) {
                Some(WarmCaptureClaim::Staging { pcm, .. }) => Vec::from(pcm),
                _ => Vec::new(),
            }
        };
        self.consumed = true;
        hub.clear_suspended_capture();
        let finish = hub.activation_consumer_for_capture().map(|consumer| {
            Arc::new(FinishVoice {
                sink: hub.sink.clone(),
                consumer,
            }) as Arc<dyn AudioConsumer>
        });
        Ok(WarmHandoff { prefix, finish })
    }

    pub(crate) fn capture_hub(&self) -> Arc<WarmCaptureHub> {
        Arc::clone(&self.hub)
    }

    pub(crate) fn fallback_device_name(&self) -> Option<String> {
        self.hub.device_name.lock().clone()
    }

    pub(crate) fn commit(
        mut self,
        consumer: Arc<dyn AudioConsumer>,
        level_handler: Arc<dyn Fn(f32) + Send + Sync>,
        archives: ArchiveTargets,
    ) -> Result<(WarmActiveCapture, Receiver<RecorderError>, bool), RecorderError> {
        let archive_path = archives.canonical();
        let raw_writer = archives
            .raw
            .as_ref()
            .filter(|_| archives.processed.is_some())
            .and_then(|path| match WavArchiveWriter::create(path) {
                Ok(writer) => Some(Arc::new(writer)),
                Err(error) => {
                    log::warn!("[recorder] raw archive create failed at {path:?}: {error}");
                    None
                }
            });
        let archive_writer = archive_path
            .as_ref()
            .and_then(|path| match WavArchiveWriter::create(path) {
                Ok(writer) => Some(Arc::new(writer)),
                Err(error) => {
                    log::warn!("[recorder] wav archive create failed at {path:?}: {error}");
                    None
                }
            });
        let raw_tap = Some(Arc::new(RawTap::new(
            archive_writer.clone(),
            raw_writer.clone(),
            archives.write_processed,
        )));
        let archive_active = archive_writer.is_some();
        let archive_status = archive_writer.as_ref().map(|writer| writer.status());
        let result = self.hub.promote(
            self.press_id,
            consumer,
            level_handler,
            archive_writer.clone(),
            raw_tap.clone(),
        );
        let runtime_errors = match result {
            Ok(runtime_errors) => runtime_errors,
            Err(error) => {
                if let Some(archive) = archive_writer {
                    archive.finish();
                }
                if let Some(raw) = raw_writer {
                    raw.finish();
                }
                if let Some(path) = archive_path {
                    let _ = std::fs::remove_file(path);
                }
                if archives.processed.is_some() {
                    if let Some(raw_path) = archives.raw.as_ref() {
                        let _ = std::fs::remove_file(raw_path);
                    }
                }
                self.consumed = true;
                return Err(error);
            }
        };
        self.consumed = true;
        Ok((
            WarmActiveCapture {
                hub: Arc::clone(&self.hub),
                press_id: self.press_id,
                archive_status,
            },
            runtime_errors,
            archive_active,
        ))
    }

    pub(crate) fn discard(mut self) -> Result<(), RecorderError> {
        self.hub.release_claim(self.press_id);
        self.consumed = true;
        Ok(())
    }
}

impl Drop for WarmStagedRecorder {
    fn drop(&mut self) {
        if !self.consumed {
            self.hub.release_claim(self.press_id);
        }
    }
}

impl WarmActiveCapture {
    pub(crate) fn archive_status(&self) -> Option<WavArchiveStatus> {
        self.archive_status.clone()
    }
}

impl Drop for WarmActiveCapture {
    fn drop(&mut self) {
        self.hub.release_claim(self.press_id);
    }
}

pub(crate) struct WarmCaptureHub {
    sink: Arc<WarmCaptureSink>,
    recorder: Mutex<Option<Recorder>>,
    runtime_errors: Mutex<HashMap<u64, Sender<RecorderError>>>,
    runtime_fallback_claims: Mutex<HashSet<u64>>,
    enabled: AtomicBool,
    standby_policy: Mutex<(u64, bool)>,
    #[allow(dead_code)]
    standby_requested: AtomicBool,
    preview_active: AtomicBool,
    cold_capture_active: AtomicBool,
    pending_configuration:
        Mutex<Option<(bool, Option<String>, openless_core::AudioProcessingConfig)>>,
    processing_config: Mutex<openless_core::AudioProcessingConfig>,
    stream_generation: AtomicU64,
    lifecycle_gate: Mutex<()>,
    device_name: Mutex<Option<String>>,
}

#[allow(dead_code)]
impl WarmCaptureHub {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            sink: WarmCaptureSink::new(STAGED_CAPTURE_MAX_BYTES),
            recorder: Mutex::new(None),
            runtime_errors: Mutex::new(HashMap::new()),
            runtime_fallback_claims: Mutex::new(HashSet::new()),
            enabled: AtomicBool::new(false),
            standby_policy: Mutex::new((0, false)),
            standby_requested: AtomicBool::new(false),
            preview_active: AtomicBool::new(false),
            cold_capture_active: AtomicBool::new(false),
            pending_configuration: Mutex::new(None),
            processing_config: Mutex::new(openless_core::AudioProcessingConfig::default()),
            stream_generation: AtomicU64::new(0),
            lifecycle_gate: Mutex::new(()),
            device_name: Mutex::new(None),
        })
    }

    fn stop_recorder(&self) {
        if let Some(recorder) = self.recorder.lock().take() {
            recorder.stop();
        }
    }

    fn notify_runtime_error(&self, error: RecorderError) {
        let senders = std::mem::take(&mut *self.runtime_errors.lock());
        for sender in senders.into_values() {
            let _ = sender.send(error.clone());
        }
    }

    pub(crate) fn activation_consumer_for_capture(&self) -> Option<Arc<dyn AudioConsumer>> {
        self.sink.activation_consumer_during_capture()
    }

    pub(crate) fn set_activation_consumer(&self, consumer: Option<Arc<dyn AudioConsumer>>) {
        self.sink.set_activation_consumer(consumer);
    }

    pub(crate) fn set_activation_consumer_during_capture(
        &self,
        consumer: Option<Arc<dyn AudioConsumer>>,
    ) {
        self.sink.set_activation_consumer_during_capture(consumer);
    }

    pub(crate) fn set_activation_consumer_for_generation(
        &self,
        generation: u64,
        consumer: Option<Arc<dyn AudioConsumer>>,
        during_capture: bool,
    ) -> bool {
        let active_generation = self.sink.activation_generation.lock();
        if *active_generation != Some(generation) {
            return false;
        }
        if during_capture {
            self.sink.set_activation_consumer_during_capture(consumer);
        } else {
            self.sink.set_activation_consumer(consumer);
        }
        true
    }

    pub(crate) fn set_activation_generation(&self, generation: u64) {
        *self.sink.activation_generation.lock() = Some(generation);
    }

    pub(crate) fn clear_activation_generation_if(&self, generation: u64) -> bool {
        let mut active_generation = self.sink.activation_generation.lock();
        if *active_generation == Some(generation) {
            *active_generation = None;
            true
        } else {
            false
        }
    }

    pub(crate) fn activation_is_active(&self) -> bool {
        self.sink.activation_generation.lock().is_some()
    }

    pub(crate) fn is_cold_capture_active(&self) -> bool {
        self.cold_capture_active.load(Ordering::Acquire)
    }

    pub(crate) fn set_activation_fault_handler(
        &self,
        generation: u64,
        handler: Option<Arc<dyn Fn(RecorderError) + Send + Sync>>,
    ) {
        *self.sink.activation_fault_handler.lock() = handler.map(|handler| (generation, handler));
    }

    pub(crate) fn clear_activation_fault_handler_if(&self, generation: u64) {
        let mut handler = self.sink.activation_fault_handler.lock();
        if handler
            .as_ref()
            .is_some_and(|(current, _)| *current == generation)
        {
            *handler = None;
        }
    }

    pub(crate) fn set_capture_paused(&self, revision: u64, paused: bool) {
        let _lifecycle = self.lifecycle_gate.lock();
        {
            let mut policy = self.standby_policy.lock();
            if revision < policy.0 || *policy == (revision, paused) {
                return;
            }
            *policy = (revision, paused);
        }
        let device = self.device_name.lock().clone();
        let processing = *self.processing_config.lock();
        self.configure_locked(
            self.standby_requested.load(Ordering::Acquire),
            device,
            processing,
        );
    }

    pub(crate) fn configure(
        &self,
        enabled: bool,
        device_name: Option<String>,
        processing: openless_core::AudioProcessingConfig,
    ) {
        let _lifecycle = self.lifecycle_gate.lock();
        self.standby_requested.store(enabled, Ordering::Release);
        self.configure_locked(enabled, device_name, processing);
    }

    fn configure_locked(
        &self,
        enabled: bool,
        device_name: Option<String>,
        processing: openless_core::AudioProcessingConfig,
    ) {
        let paused = self.standby_policy.lock().1;
        let enabled = enabled && !paused;
        let device_changed = *self.device_name.lock() != device_name;
        let config_changed = *self.processing_config.lock() != processing;
        if self.cold_capture_active.load(Ordering::Acquire) {
            *self.pending_configuration.lock() = Some((enabled, device_name, processing));
            return;
        }
        if (device_changed || config_changed || !enabled) && self.sink.has_claims() {
            if paused {
                *self.pending_configuration.lock() = Some((enabled, device_name, processing));
                return;
            }
            let staging_claims = self.sink.staging_claim_ids();
            self.runtime_fallback_claims.lock().extend(staging_claims);
            *self.pending_configuration.lock() = Some((enabled, device_name, processing));
            self.sink.invalidate_staging();
            return;
        }
        self.pending_configuration.lock().take();
        *self.processing_config.lock() = processing;
        if !enabled {
            self.enabled.store(false, Ordering::Release);
            self.stream_generation.fetch_add(1, Ordering::AcqRel);
            let staging_claims = self.sink.staging_claim_ids();
            self.stop_recorder();
            let archives = self.sink.clear();
            self.runtime_fallback_claims.lock().extend(staging_claims);
            self.notify_runtime_error(RecorderError::EngineFailed(
                "warm capture configuration changed".into(),
            ));
            *self.device_name.lock() = device_name;
            for archive in archives {
                archive.finish();
            }
            return;
        }

        self.enabled.store(true, Ordering::Release);
        if device_changed || config_changed {
            self.stream_generation.fetch_add(1, Ordering::AcqRel);
            let staging_claims = self.sink.staging_claim_ids();
            self.stop_recorder();
            let archives = self.sink.clear();
            self.runtime_fallback_claims.lock().extend(staging_claims);
            self.notify_runtime_error(RecorderError::EngineFailed(
                "warm capture configuration changed".into(),
            ));
            *self.device_name.lock() = device_name.clone();
            for archive in archives {
                archive.finish();
            }
            if !self.preview_active.load(Ordering::Acquire) {
                let _ = self.ensure_started_locked(device_name);
            }
            return;
        }
        if self.preview_active.load(Ordering::Acquire) {
            return;
        }
        let _ = self.ensure_started_locked(device_name);
    }

    fn ensure_started(&self, device_name: Option<String>) -> Result<(), RecorderError> {
        let _lifecycle = self.lifecycle_gate.lock();
        self.ensure_started_locked(device_name)
    }

    fn ensure_started_locked(&self, device_name: Option<String>) -> Result<(), RecorderError> {
        if !self.enabled.load(Ordering::Acquire)
            || (self.standby_policy.lock().1 && !self.sink.has_promoted_claims())
        {
            return Err(RecorderError::EngineFailed(
                "warm capture is disabled".into(),
            ));
        }
        if self.preview_active.load(Ordering::Acquire) {
            return Err(RecorderError::EngineFailed(
                "warm capture is paused for microphone preview".into(),
            ));
        }
        if self.recorder.lock().is_some() {
            return Ok(());
        }
        let consumer: Arc<dyn AudioConsumer> = Arc::clone(&self.sink) as Arc<dyn AudioConsumer>;
        let sink_for_level = Arc::clone(&self.sink);
        let level_handler: Arc<dyn Fn(f32) + Send + Sync> = Arc::new(move |level| {
            sink_for_level.publish_level(level);
        });
        let (recorder, runtime_errors, _) = Recorder::start_with_archive_targets(
            device_name,
            consumer,
            level_handler,
            ArchiveTargets::default(),
            *self.processing_config.lock(),
            Some(Arc::clone(&self.sink.raw_tap)),
            || false,
        )?;
        recorder
            .state
            .input_dropout_detection
            .store(false, Ordering::Release);
        log::info!(
            "[recorder] capture={} input dropout detection off: pre-opened warm stream",
            recorder.state.capture_id
        );
        let generation = self.stream_generation.fetch_add(1, Ordering::AcqRel) + 1;
        *self.recorder.lock() = Some(recorder);
        let hub = warm_capture_hub();
        let _ = thread::Builder::new()
            .name("openless-warm-capture-watchdog".into())
            .spawn(move || {
                if let Ok(error) = runtime_errors.recv() {
                    log::warn!("[recorder] warm microphone stream stopped: {error}");
                    hub.stop_after_runtime_error(generation, error);
                }
            });
        Ok(())
    }

    fn stop_after_runtime_error(&self, generation: u64, error: RecorderError) {
        let _lifecycle = self.lifecycle_gate.lock();
        if self.stream_generation.load(Ordering::Acquire) != generation {
            return;
        }
        self.stream_generation.fetch_add(1, Ordering::AcqRel);
        let recorder_state = self
            .recorder
            .lock()
            .as_ref()
            .map(|recorder| Arc::clone(&recorder.state));
        self.stop_recorder();
        let drop_error = recorder_state
            .as_ref()
            .and_then(|state| state.archive_drop_error());
        let staging_claims = self.sink.staging_claim_ids();
        self.runtime_fallback_claims.lock().extend(staging_claims);
        let archives = self.sink.clear();
        if let Some(drop_error) = &drop_error {
            for archive in &archives {
                archive.status().record_error(drop_error.clone());
            }
        }
        self.notify_runtime_error(error.clone());
        let active_activation_generation = *self.sink.activation_generation.lock();
        let activation_handler = {
            let mut handler = self.sink.activation_fault_handler.lock();
            match handler.take() {
                Some((handler_generation, callback))
                    if active_activation_generation == Some(handler_generation) =>
                {
                    Some(callback)
                }
                Some(other) => {
                    *handler = Some(other);
                    None
                }
                None => None,
            }
        };
        for archive in archives {
            archive.finish();
        }
        if let Some(handler) = activation_handler {
            handler(error);
        }
    }

    fn promote(
        &self,
        press_id: u64,
        consumer: Arc<dyn AudioConsumer>,
        level_handler: Arc<dyn Fn(f32) + Send + Sync>,
        archive: Option<Arc<WavArchiveWriter>>,
        raw_tap: Option<Arc<RawTap>>,
    ) -> Result<Receiver<RecorderError>, RecorderError> {
        let _lifecycle = self.lifecycle_gate.lock();
        let (runtime_error_tx, runtime_error_rx) = channel();
        if let Err(error) = self
            .sink
            .promote(press_id, consumer, level_handler, archive, raw_tap)
        {
            let fallback_allowed = self.runtime_fallback_claims.lock().remove(&press_id);
            if !fallback_allowed
                && matches!(
                    &error,
                    RecorderError::EngineFailed(message)
                        if message == "warm provisional capture was not armed"
                )
            {
                return Err(RecorderError::EngineFailed(
                    "warm provisional capture was invalidated".into(),
                ));
            }
            return Err(error);
        }
        self.runtime_fallback_claims.lock().remove(&press_id);
        self.runtime_errors
            .lock()
            .insert(press_id, runtime_error_tx);
        Ok(runtime_error_rx)
    }

    pub(crate) fn arm(
        self: &Arc<Self>,
        press_id: u64,
        device_name: Option<String>,
        processing: openless_core::AudioProcessingConfig,
    ) -> Result<WarmStagedRecorder, RecorderError> {
        self.arm_internal(
            press_id,
            device_name,
            true,
            STAGED_CAPTURE_MAX_BYTES,
            Some(processing),
        )
    }

    #[cfg(windows)]
    pub(crate) fn arm_after_feedback(
        self: &Arc<Self>,
        device_name: Option<String>,
        processing: openless_core::AudioProcessingConfig,
    ) -> Result<WarmStagedRecorder, RecorderError> {
        // The upper bit belongs to voice activation. Deferred application
        // captures do not share physical press generations.
        let id = (1 << 62) | NEXT_CAPTURE_ID.fetch_add(1, Ordering::Relaxed);
        self.arm_internal(
            id,
            device_name,
            false,
            STAGED_CAPTURE_MAX_BYTES,
            Some(processing),
        )
    }

    pub(crate) fn arm_with_preroll(
        self: &Arc<Self>,
        press_id: u64,
        device_name: Option<String>,
    ) -> Result<WarmStagedRecorder, RecorderError> {
        self.arm_internal(
            voice_capture_key(press_id),
            device_name,
            true,
            VOICE_STAGED_CAPTURE_MAX_BYTES,
            None,
        )
    }

    pub(crate) fn arm_without_preroll(
        self: &Arc<Self>,
        press_id: u64,
        device_name: Option<String>,
    ) -> Result<WarmStagedRecorder, RecorderError> {
        self.arm_internal(
            voice_capture_key(press_id),
            device_name,
            false,
            VOICE_STAGED_CAPTURE_MAX_BYTES,
            None,
        )
    }

    fn arm_internal(
        self: &Arc<Self>,
        press_id: u64,
        device_name: Option<String>,
        include_preroll: bool,
        staged_max_bytes: usize,
        processing: Option<openless_core::AudioProcessingConfig>,
    ) -> Result<WarmStagedRecorder, RecorderError> {
        if !self.enabled.load(Ordering::Acquire) {
            return Err(RecorderError::EngineFailed(
                "warm capture is disabled".into(),
            ));
        }
        if self.cold_capture_active.load(Ordering::Acquire) {
            return Err(RecorderError::EngineFailed(
                "warm capture is unavailable during cold capture".into(),
            ));
        }
        loop {
            let lifecycle = self.lifecycle_gate.lock();
            if self.standby_policy.lock().1 {
                return Err(RecorderError::EngineFailed(
                    "standby capture is paused".into(),
                ));
            }
            let desired_processing = processing.unwrap_or(*self.processing_config.lock());
            if *self.device_name.lock() != device_name
                || *self.processing_config.lock() != desired_processing
            {
                if self.sink.has_promoted_claims() {
                    return Err(RecorderError::EngineFailed(
                        "warm capture device change is deferred while capture is active".into(),
                    ));
                }
                drop(lifecycle);
                self.configure(true, device_name.clone(), desired_processing);
                continue;
            }
            self.sink
                .arm_with_limit(press_id, include_preroll, staged_max_bytes)?;
            if let Err(error) = self.ensure_started_locked(device_name.clone()) {
                self.sink.discard(press_id);
                return Err(error);
            }
            drop(lifecycle);
            return Ok(WarmStagedRecorder {
                hub: Arc::clone(self),
                press_id,
                consumed: false,
            });
        }
    }

    fn release_claim(&self, press_id: u64) {
        let _lifecycle = self.lifecycle_gate.lock();
        self.runtime_fallback_claims.lock().remove(&press_id);
        if self.sink.is_last_promoted_claim(press_id) {
            if let Some(recorder) = self.recorder.lock().as_ref() {
                recorder.drain_pending_audio();
            }
        }
        let drop_error = self
            .recorder
            .lock()
            .as_ref()
            .and_then(|recorder| recorder.state.archive_drop_error());
        let target = self.sink.take_claim(press_id);
        self.runtime_errors.lock().remove(&press_id);
        if let Some(target) = target {
            if let Some(archive) = target.archive {
                if let Some(error) = &drop_error {
                    archive.status().record_error(error.clone());
                }
                archive.finish();
            }
            if let Some(raw_archive) = target.raw_archive {
                if let Some(error) = &drop_error {
                    raw_archive.status().record_error(error.clone());
                }
                raw_archive.finish();
            }
        }
        if !self.sink.has_promoted_claims() {
            *self.sink.raw_tap.lock() = None;
            let pending_configuration = self.pending_configuration.lock().take();
            if let Some((enabled, device_name, processing)) = pending_configuration {
                self.configure_locked(enabled, device_name, processing);
            }
        }
    }

    pub(crate) fn begin_cold_capture(&self) -> Result<(), RecorderError> {
        let _lifecycle = self.lifecycle_gate.lock();
        self.begin_cold_capture_locked()
    }

    pub(crate) fn begin_cold_capture_and_suspend(&self) -> Result<(), RecorderError> {
        let _lifecycle = self.lifecycle_gate.lock();
        self.begin_cold_capture_locked()?;
        self.suspend_for_cold_capture_locked();
        Ok(())
    }

    fn begin_cold_capture_locked(&self) -> Result<(), RecorderError> {
        if self.sink.has_promoted_claims() || self.cold_capture_active.swap(true, Ordering::AcqRel)
        {
            return Err(RecorderError::EngineFailed(
                "another microphone capture is already active".into(),
            ));
        }
        Ok(())
    }

    pub(crate) fn end_cold_capture(&self) {
        let _lifecycle = self.lifecycle_gate.lock();
        if !self.cold_capture_active.swap(false, Ordering::AcqRel) {
            return;
        }
        let pending_configuration = self.pending_configuration.lock().take();
        if let Some((enabled, device_name, processing)) = pending_configuration {
            self.configure_locked(enabled, device_name, processing);
        }
    }

    pub(crate) fn preview_input(
        &self,
        device: Option<&str>,
        session: &openless_desktop_audio::preview::Session,
    ) -> Result<(), RecorderError> {
        let attached = {
            let _lifecycle = self.lifecycle_gate.lock();
            if session.cancelled()
                || self.cold_capture_active.load(Ordering::Acquire)
                || self.sink.has_claims()
            {
                return Err(RecorderError::Cancelled);
            }
            if self.recorder.lock().is_some() {
                // Let a pending preference change reconfigure standby first.
                // Never tap the previous room or take down voice activation.
                if self.device_name.lock().as_deref() != device {
                    return Err(RecorderError::Cancelled);
                }
                *self.sink.preview.lock() = Some(session.clone());
                Some(self.stream_generation.load(Ordering::Acquire))
            } else {
                self.preview_active.store(true, Ordering::Release);
                None
            }
        };
        if let Some(generation) = attached {
            let result = session.listen(|| {
                self.stream_generation.load(Ordering::Acquire) == generation
            });
            self.sink.preview.lock().take();
            return result;
        }
        let result = session.listen_native(device);
        self.end_preview();
        result
    }

    pub(crate) fn begin_preview(&self) -> bool {
        let _lifecycle = self.lifecycle_gate.lock();
        if self.cold_capture_active.load(Ordering::Acquire) || self.sink.has_claims() {
            return false;
        }
        self.preview_active.store(true, Ordering::Release);
        self.stream_generation.fetch_add(1, Ordering::AcqRel);
        self.stop_recorder();
        let archives = self.sink.clear();
        self.runtime_fallback_claims.lock().clear();
        self.notify_runtime_error(RecorderError::EngineFailed(
            "warm capture paused for microphone preview".into(),
        ));
        for archive in archives {
            archive.finish();
        }
        true
    }

    pub(crate) fn end_preview(&self) {
        let _lifecycle = self.lifecycle_gate.lock();
        self.preview_active.store(false, Ordering::Release);
        if !self.enabled.load(Ordering::Acquire) || self.cold_capture_active.load(Ordering::Acquire)
        {
            return;
        }
        let device_name = self.device_name.lock().clone();
        if self.recorder.lock().is_none() {
            let _ = self.ensure_started_locked(device_name);
        }
    }

    pub(crate) fn stop(&self) {
        let _lifecycle = self.lifecycle_gate.lock();
        self.pending_configuration.lock().take();
        self.enabled.store(false, Ordering::Release);
        self.stream_generation.fetch_add(1, Ordering::AcqRel);
        self.stop_recorder();
        let archives = self.sink.clear();
        self.runtime_fallback_claims.lock().clear();
        self.notify_runtime_error(RecorderError::EngineFailed("warm capture stopped".into()));
        *self.device_name.lock() = None;
        for archive in archives {
            archive.finish();
        }
    }

    pub(crate) fn suspend_for_cold_capture(&self) {
        let _lifecycle = self.lifecycle_gate.lock();
        self.suspend_for_cold_capture_locked();
    }

    fn suspend_for_cold_capture_locked(&self) {
        self.stream_generation.fetch_add(1, Ordering::AcqRel);
        self.stop_recorder();
        self.clear_suspended_capture();
    }

    fn clear_suspended_capture(&self) {
        let archives = self.sink.clear();
        self.runtime_fallback_claims.lock().clear();
        self.notify_runtime_error(RecorderError::EngineFailed(
            "warm capture suspended for cold capture".into(),
        ));
        for archive in archives {
            archive.finish();
        }
    }

    pub(crate) fn resume_after_cold_capture(&self) {
        let _lifecycle = self.lifecycle_gate.lock();
        if !self.enabled.load(Ordering::Acquire)
            || self.preview_active.load(Ordering::Acquire)
            || self.recorder.lock().is_some()
        {
            return;
        }
        let device_name = self.device_name.lock().clone();
        let _ = self.ensure_started_locked(device_name);
    }
}

static WARM_CAPTURE_HUB: OnceLock<Arc<WarmCaptureHub>> = OnceLock::new();

pub(crate) fn warm_capture_hub() -> Arc<WarmCaptureHub> {
    Arc::clone(WARM_CAPTURE_HUB.get_or_init(WarmCaptureHub::new))
}

fn run_wav_archive_writer(
    mut archiver: WavArchiver,
    receiver: Receiver<WavArchiveMessage>,
    queued_bytes: Arc<AtomicUsize>,
    status: WavArchiveStatus,
) {
    while let Ok(message) = receiver.recv() {
        match message {
            WavArchiveMessage::Pcm(pcm_bytes) => {
                queued_bytes.fetch_sub(pcm_bytes.len(), Ordering::AcqRel);
                match archiver.append(&pcm_bytes) {
                    Ok(()) => status.record_written(pcm_bytes.len()),
                    Err(error) => status.record_error(error),
                }
            }
            WavArchiveMessage::Finish => break,
        }
    }
    if let Err(error) = archiver.finalize() {
        status.record_error(error);
    }
}

pub struct Recorder {
    stop_flag: Arc<AtomicBool>,
    join_handle: Mutex<Option<JoinHandle<()>>>,
    archive_writer: Option<Arc<WavArchiveWriter>>,
    raw_archive_writer: Option<Arc<WavArchiveWriter>>,
    state: Arc<StreamState>,
}

pub(crate) struct StagedRecorder {
    recorder: Option<Recorder>,
    runtime_errors: Option<Receiver<RecorderError>>,
    sink: Arc<CaptureSink>,
}

impl Recorder {
    pub fn start(
        microphone_device_name: Option<String>,
        consumer: Arc<dyn AudioConsumer>,
        level_handler: Arc<dyn Fn(f32) + Send + Sync>,
        audio_archive_path: Option<PathBuf>,
    ) -> Result<(Self, Receiver<RecorderError>, bool), RecorderError> {
        Self::start_with_processing(
            microphone_device_name,
            consumer,
            level_handler,
            audio_archive_path,
            openless_core::AudioProcessingConfig::default(),
        )
    }

    pub fn start_with_processing(
        microphone_device_name: Option<String>,
        consumer: Arc<dyn AudioConsumer>,
        level_handler: Arc<dyn Fn(f32) + Send + Sync>,
        audio_archive_path: Option<PathBuf>,
        processing: openless_core::AudioProcessingConfig,
    ) -> Result<(Self, Receiver<RecorderError>, bool), RecorderError> {
        Self::start_with_archive_targets(
            microphone_device_name,
            consumer,
            level_handler,
            ArchiveTargets::processed_only(audio_archive_path),
            processing,
            None,
            || false,
        )
    }

    pub fn start_with_archive_targets(
        microphone_device_name: Option<String>,
        consumer: Arc<dyn AudioConsumer>,
        level_handler: Arc<dyn Fn(f32) + Send + Sync>,
        archives: ArchiveTargets,
        processing: openless_core::AudioProcessingConfig,
        raw_tap_slot: Option<Arc<Mutex<Option<Arc<RawTap>>>>>,
        cancelled: impl Fn() -> bool,
    ) -> Result<(Self, Receiver<RecorderError>, bool), RecorderError> {
        let (startup_tx, startup_rx) = channel::<Result<(), RecorderError>>();
        let (runtime_error_tx, runtime_error_rx) = channel::<RecorderError>();
        let stop_flag = Arc::new(AtomicBool::new(false));
        let stop_for_thread = Arc::clone(&stop_flag);
        let state = Arc::new(StreamState::new());
        let state_for_thread = Arc::clone(&state);

        let archive_writer =
            archives
                .canonical()
                .and_then(|path| match WavArchiveWriter::create(&path) {
                    Ok(writer) => Some(Arc::new(writer)),
                    Err(err) => {
                        log::warn!("[recorder] wav archive create failed at {path:?}: {err}");
                        None
                    }
                });
        let raw_writer = archives
            .raw
            .as_ref()
            .filter(|_| archives.processed.is_some())
            .and_then(|path| match WavArchiveWriter::create(path) {
                Ok(writer) => Some(Arc::new(writer)),
                Err(err) => {
                    log::warn!("[recorder] raw archive create failed at {path:?}: {err}");
                    None
                }
            });
        let write_processed = archives.write_processed;
        if let Some(writer) = archive_writer.as_ref() {
            state.register_archive_status(writer.status());
        }
        if let Some(writer) = raw_writer.as_ref() {
            state.register_archive_status(writer.status());
        }
        let archive_active = archive_writer.is_some();
        let archive_for_thread = archive_writer.clone();
        let raw_for_thread = raw_writer.clone();
        let far_end = (!processing.echo_cancellation_enabled
            && processing.enhancement_enabled
            && processing.dsp.aec_mode != openless_core::AecMode::Off)
            .then(openless_core::FarEndQueue::default);
        let far_end_for_thread = far_end.clone();
        let raw_tap_slot_for_thread = raw_tap_slot.clone();

        let join_handle = match thread::Builder::new()
            .name("openless-recorder".into())
            .spawn(move || {
                run_audio_thread(
                    microphone_device_name,
                    consumer,
                    level_handler,
                    archive_for_thread,
                    raw_for_thread,
                    write_processed,
                    far_end_for_thread,
                    raw_tap_slot_for_thread,
                    processing,
                    state_for_thread,
                    stop_for_thread,
                    startup_tx,
                    runtime_error_tx,
                );
            }) {
            Ok(handle) => handle,
            Err(error) => {
                if let Some(archive) = archive_writer.as_ref() {
                    archive.finish();
                }
                if let Some(raw) = raw_writer.as_ref() {
                    raw.finish();
                }
                return Err(RecorderError::EngineFailed(format!(
                    "spawn audio thread: {error}"
                )));
            }
        };

        let startup_result = match openless_desktop_audio::wait_for_input(&startup_rx, cancelled) {
            Ok(result) => result,
            Err(error) => {
                openless_desktop_audio::abort_input_start(&stop_flag, join_handle);
                return Err(match error {
                    openless_desktop_audio::InputStartError::Cancelled => RecorderError::Cancelled,
                    _ => RecorderError::EngineFailed(error.to_string()),
                });
            }
        };
        if let Err(error) = startup_result {
            let _ = join_handle.join();
            if let Some(archive) = archive_writer.as_ref() {
                archive.finish();
            }
            if let Some(raw) = raw_writer.as_ref() {
                raw.finish();
            }
            return Err(error);
        }

        Ok((
            Self {
                stop_flag,
                join_handle: Mutex::new(Some(join_handle)),
                archive_writer,
                raw_archive_writer: raw_writer,
                state,
            },
            runtime_error_rx,
            archive_active,
        ))
    }

    pub(crate) fn archive_status(&self) -> Option<WavArchiveStatus> {
        self.archive_writer.as_ref().map(|writer| writer.status())
    }

    pub(crate) fn drain_pending_audio(&self) {
        let sender = self.state.processor_sender.lock().clone();
        let Some(sender) = sender else {
            return;
        };
        let (done_tx, done_rx) = channel();
        if sender.send(AudioProcessingMessage::Flush(done_tx)).is_ok()
            && done_rx.recv_timeout(Duration::from_secs(2)).is_err()
        {
            log::warn!("[recorder] audio processor did not acknowledge the final flush");
        }
    }

    pub fn stop(self) {
        drop(self);
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        let operation = DebugOperation::new(DebugProbe::P5);
        let _scope = operation.scope();
        operation.record(
            DebugEvent::Entered,
            DebugOutcome::Observed,
            DebugFacts {
                kind: DebugKind::Recorder,
                ..DebugFacts::default()
            },
        );
        let Self {
            stop_flag,
            join_handle,
            archive_writer,
            raw_archive_writer,
            state,
        } = self;
        operation.mark(DebugEvent::ProcessorLock);
        *state.processor_sender.lock() = None;
        operation.mark(DebugEvent::ProcessorReleased);
        stop_flag.store(true, Ordering::SeqCst);
        operation.mark(DebugEvent::StopSignalled);
        operation.mark(DebugEvent::JoinLock);
        if let Some(handle) = join_handle.get_mut().take() {
            handle.thread().unpark();
            if handle.thread().id() == thread::current().id() {
                return;
            }
            operation.mark(DebugEvent::JoinEntered);
            let result = handle.join();
            operation.record(
                DebugEvent::JoinReturned,
                if result.is_ok() {
                    DebugOutcome::Ok
                } else {
                    DebugOutcome::Error
                },
                DebugFacts::default(),
            );
            if let Err(err) = result {
                log::warn!("[recorder] recorder thread failed: {err:?}");
            }
        }
        if let Some(archive) = archive_writer {
            operation.mark(DebugEvent::ArchiveFinish);
            archive.finish_observed(Some(operation));
        }
        if let Some(raw_archive) = raw_archive_writer {
            raw_archive.finish();
        }
        operation.record(
            DebugEvent::Returned,
            DebugOutcome::Returned,
            DebugFacts::default(),
        );
    }
}

impl Recorder {
    pub(crate) fn start_staged_with_processing(
        microphone_device_name: Option<String>,
        max_buffer_bytes: usize,
        processing: openless_core::AudioProcessingConfig,
        cancelled: impl Fn() -> bool,
    ) -> Result<StagedRecorder, RecorderError> {
        let sink = CaptureSink::new(max_buffer_bytes);
        let consumer: Arc<dyn AudioConsumer> = Arc::clone(&sink) as Arc<dyn AudioConsumer>;
        let sink_for_level = Arc::clone(&sink);
        let level_handler: Arc<dyn Fn(f32) + Send + Sync> = Arc::new(move |level| {
            sink_for_level.publish_level(level);
        });
        let raw_tap_slot = sink.raw_tap_slot();
        let (recorder, runtime_errors, _) = Recorder::start_with_archive_targets(
            microphone_device_name,
            consumer,
            level_handler,
            ArchiveTargets::default(),
            processing,
            Some(raw_tap_slot),
            cancelled,
        )?;
        Ok(StagedRecorder {
            recorder: Some(recorder),
            runtime_errors: Some(runtime_errors),
            sink,
        })
    }
}

impl StagedRecorder {
    pub(crate) fn prepend_warm_audio(&self, prefix: Vec<u8>) {
        if let CaptureSinkState::Staging { pcm } = &mut *self.sink.state.lock() {
            let mut combined = VecDeque::from(prefix);
            combined.append(pcm);
            *pcm = combined;
        }
    }

    pub(crate) fn capture_id(&self) -> u64 {
        self.recorder
            .as_ref()
            .map(|recorder| recorder.state.capture_id)
            .unwrap_or(0)
    }

    pub(crate) fn commit(
        mut self,
        consumer: Arc<dyn AudioConsumer>,
        level_handler: Arc<dyn Fn(f32) + Send + Sync>,
        archives: ArchiveTargets,
    ) -> Result<(Recorder, Receiver<RecorderError>, bool), RecorderError> {
        let archive_path = archives.canonical();
        let archive_writer = archive_path
            .as_ref()
            .and_then(|path| match WavArchiveWriter::create(path) {
                Ok(writer) => Some(Arc::new(writer)),
                Err(error) => {
                    log::warn!("[recorder] wav archive create failed at {path:?}: {error}");
                    None
                }
            });
        let raw_writer = archives
            .raw
            .as_ref()
            .filter(|_| archives.processed.is_some())
            .and_then(|path| match WavArchiveWriter::create(path) {
                Ok(writer) => Some(Arc::new(writer)),
                Err(error) => {
                    log::warn!("[recorder] raw archive create failed at {path:?}: {error}");
                    None
                }
            });
        let raw_tap = Some(Arc::new(RawTap::new(
            archive_writer.clone(),
            raw_writer.clone(),
            archives.write_processed,
        )));
        let archive_active = archive_writer.is_some();
        if let Some(recorder) = self.recorder.as_ref() {
            if let Some(writer) = archive_writer.as_ref() {
                recorder.state.register_archive_status(writer.status());
            }
            if let Some(writer) = raw_writer.as_ref() {
                recorder.state.register_archive_status(writer.status());
            }
        }
        if let Err(error) =
            self.sink
                .promote(consumer, level_handler, archive_writer.clone(), raw_tap)
        {
            if let Some(archive) = archive_writer {
                archive.finish();
            }
            if let Some(raw) = raw_writer {
                raw.finish();
            }
            if let Some(path) = archive_path {
                let _ = std::fs::remove_file(path);
            }
            if archives.processed.is_some() {
                if let Some(raw_path) = archives.raw.as_ref() {
                    let _ = std::fs::remove_file(raw_path);
                }
            }
            if let Some(recorder) = self.recorder.take() {
                recorder.stop();
            }
            return Err(error);
        }
        let mut recorder = self.recorder.take().ok_or_else(|| {
            RecorderError::EngineFailed("provisional recorder was already stopped".into())
        })?;
        recorder.archive_writer = archive_writer;
        recorder.raw_archive_writer = raw_writer;
        let runtime_errors = self.runtime_errors.take().ok_or_else(|| {
            RecorderError::EngineFailed(
                "provisional recorder runtime channel was unavailable".into(),
            )
        })?;
        Ok((recorder, runtime_errors, archive_active))
    }

    pub(crate) fn discard(mut self) -> Result<(), RecorderError> {
        self.sink.discard();
        if let Some(recorder) = self.recorder.take() {
            recorder.stop();
        }
        Ok(())
    }
}

impl Drop for StagedRecorder {
    fn drop(&mut self) {
        self.sink.discard();
        if let Some(recorder) = self.recorder.take() {
            recorder.stop();
        }
    }
}

pub fn list_input_devices() -> Result<Vec<MicrophoneDevice>, RecorderError> {
    let host = cpal::default_host();
    let default_name = host
        .default_input_device()
        .and_then(|device| device_name(&device).ok());
    let devices = host
        .input_devices()
        .map_err(|e| classify_input_error("input_devices", e))?;

    let mut result = Vec::new();
    for device in devices {
        let name = match device_name(&device) {
            Ok(name) => name,
            Err(err) => {
                log::warn!("[recorder] failed to read input device name: {err}");
                continue;
            }
        };
        result.push(MicrophoneDevice {
            is_default: default_name.as_deref() == Some(name.as_str()),
            name,
        });
    }
    Ok(result)
}

fn start_reference_stream(
    stop_flag: &Arc<AtomicBool>,
    queue: &openless_core::FarEndQueue,
) -> Result<cpal::Stream, RecorderError> {
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

    let host = cpal::default_host();
    let device = host
        .default_output_device()
        .ok_or_else(|| RecorderError::EngineFailed("no default output device".into()))?;
    let device =
        openless_desktop_audio::session_device(device).map_err(classify_build_stream_err)?;
    let supported = device
        .default_output_config()
        .map_err(|error| RecorderError::EngineFailed(format!("default output config: {error}")))?;
    let config = supported.config();
    let channels = usize::from(config.channels);
    let rate = config.sample_rate;
    let device_name = device_name(&device).unwrap_or_default();
    let queue = queue.clone();
    let stop_for_callback = Arc::clone(stop_flag);

    macro_rules! make_reference_stream {
        ($t:ty, $to_f32:expr) => {{
            let queue = queue.clone();
            let stop_for_callback = Arc::clone(&stop_for_callback);
            device.build_input_stream(
                config,
                move |data: &[$t], _: &cpal::InputCallbackInfo| {
                    if stop_for_callback.load(Ordering::Acquire) {
                        return;
                    }
                    let samples: Vec<f32> = data.iter().copied().map($to_f32).collect();
                    queue.push(&samples, channels, rate);
                },
                |error| log::warn!("[recorder] speaker reference stream error: {error}"),
                None,
            )
        }};
    }

    let stream = match supported.sample_format() {
        SampleFormat::F32 => make_reference_stream!(f32, |sample: f32| sample),
        SampleFormat::F64 => make_reference_stream!(f64, |sample: f64| sample as f32),
        SampleFormat::I24 => make_reference_stream!(cpal::I24, |sample: cpal::I24| {
            <f32 as cpal::Sample>::from_sample(sample)
        }),
        SampleFormat::U24 => make_reference_stream!(cpal::U24, |sample: cpal::U24| {
            <f32 as cpal::Sample>::from_sample(sample)
        }),
        SampleFormat::I16 => {
            make_reference_stream!(i16, |sample: i16| sample as f32 / i16::MAX as f32)
        }
        SampleFormat::U16 => {
            make_reference_stream!(u16, |sample: u16| (sample as f32 - 32768.0) / 32768.0)
        }
        SampleFormat::I32 => {
            make_reference_stream!(i32, |sample: i32| sample as f32 / i32::MAX as f32)
        }
        SampleFormat::I8 => make_reference_stream!(i8, |sample: i8| sample as f32 / i8::MAX as f32),
        SampleFormat::U8 => {
            make_reference_stream!(u8, |sample: u8| (sample as f32 - 128.0) / 128.0)
        }
        other => {
            return Err(RecorderError::EngineFailed(format!(
                "unsupported speaker reference sample format: {other:?}"
            )))
        }
    }
    .map_err(|error| {
        RecorderError::EngineFailed(format!("build speaker reference stream: {error}"))
    })?;
    stream
        .play()
        .map_err(|error| RecorderError::EngineFailed(format!("play speaker reference: {error}")))?;
    log::info!(
        "[recorder] speaker reference capturing outputDevice={} rate={} channels={channels}",
        device_name,
        rate
    );
    Ok(stream)
}

#[allow(clippy::too_many_arguments)]
fn run_audio_thread(
    microphone_device_name: Option<String>,
    consumer: Arc<dyn AudioConsumer>,
    level_handler: Arc<dyn Fn(f32) + Send + Sync>,
    archiver: Option<Arc<WavArchiveWriter>>,
    raw_archiver: Option<Arc<WavArchiveWriter>>,
    write_processed: bool,
    far_end: Option<openless_core::FarEndQueue>,
    raw_tap_slot: Option<Arc<Mutex<Option<Arc<RawTap>>>>>,
    processing: openless_core::AudioProcessingConfig,
    state: Arc<StreamState>,
    stop_flag: Arc<AtomicBool>,
    startup_tx: Sender<Result<(), RecorderError>>,
    runtime_error_tx: Sender<RecorderError>,
) {
    let far_end_for_reference = far_end.clone();
    let _ = state.owner.set(thread::current());
    let (processor, frame_tx) = match AudioProcessingWorker::start_with_targets(
        processing,
        consumer,
        level_handler,
        archiver,
        raw_archiver,
        Arc::clone(&state),
        write_processed,
        far_end,
        raw_tap_slot,
    ) {
        Ok(worker) => worker,
        Err(error) => {
            let _ = startup_tx.send(Err(error));
            return;
        }
    };
    *state.processor_sender.lock() = Some(frame_tx.clone());
    let (mut stream, input_device) = match build_input_stream(
        microphone_device_name,
        frame_tx.clone(),
        Arc::clone(&state),
        Arc::clone(&stop_flag),
        runtime_error_tx.clone(),
        processing,
    ) {
        Ok(s) => s,
        Err(err) => {
            *state.processor_sender.lock() = None;
            drop(frame_tx);
            processor.finish();
            let _ = startup_tx.send(Err(err));
            return;
        }
    };

    if startup_tx.send(Ok(())).is_err() || stop_flag.load(Ordering::Acquire) {
        stop_flag.store(true, Ordering::Release);
        release_capture_stream(stream);
        *state.processor_sender.lock() = None;
        drop(frame_tx);
        processor.finish();
        return;
    }
    let playback_reference =
        if processing.echo_cancellation_enabled && !stop_flag.load(Ordering::Acquire) {
            let stop = Arc::clone(&stop_flag);
            let reference_state = Arc::clone(&state);
            thread::Builder::new()
                .name("openless-playback-reference".into())
                .spawn(move || match playback_reference::start(&stop) {
                    Ok((stream, buffer)) => {
                        *reference_state.reference.lock() = Some(buffer);
                        while !stop.load(Ordering::Acquire) {
                            thread::park_timeout(Duration::from_secs(1));
                        }
                        drop(stream);
                    }
                    Err(error) => log::warn!(
                        "[recorder] playback reference unavailable, recording without AEC: {error}"
                    ),
                })
                .ok()
        } else {
            None
        };
    let speaker_reference = far_end_for_reference
        .as_ref()
        .filter(|_| !stop_flag.load(Ordering::Acquire))
        .and_then(|queue| match start_reference_stream(&stop_flag, queue) {
            Ok(stream) => Some(stream),
            Err(error) => {
                log::warn!(
                    "[recorder] speaker reference unavailable; continuing without AEC: {error}"
                );
                None
            }
        });

    let watchdog_stop = Arc::clone(&stop_flag);
    let watchdog_state = Arc::clone(&state);
    let watchdog_tx = runtime_error_tx.clone();
    let watchdog_handle = thread::Builder::new()
        .name("openless-recorder-watchdog".into())
        .spawn(move || {
            let started = Instant::now();
            while !watchdog_stop.load(Ordering::Acquire) {
                thread::park_timeout(Duration::from_secs(1));
                let last = *watchdog_state.last_callback_time.lock();
                let fault = match last {
                    Some(t) if t.elapsed() >= Duration::from_secs(4) => {
                        "Microphone callbacks stopped"
                    }
                    None if started.elapsed() >= Duration::from_secs(6) => {
                        "Microphone did not deliver audio"
                    }
                    _ => continue,
                };
                if !watchdog_stop.load(Ordering::Acquire) {
                    log::error!("[recorder] {fault}");
                    let _ = watchdog_tx.send(RecorderError::EngineFailed(fault.into()));
                }
                return;
            }
        })
        .ok();

    while !stop_flag.load(Ordering::Acquire) {
        handle_input_reopen_request(
            &state,
            &stop_flag,
            &mut stream,
            |generation, candidate| {
                reopen_same_input_stream(
                    &input_device,
                    frame_tx.clone(),
                    &state,
                    &stop_flag,
                    runtime_error_tx.clone(),
                    (generation, candidate),
                )
            },
            |frame| {
                frame_tx
                    .try_send(AudioProcessingMessage::Frame(frame))
                    .is_ok()
            },
            release_capture_stream,
        );
        thread::park_timeout(Duration::from_secs(1));
    }

    state.accepting_audio.store(false, Ordering::Release);
    if let Some(handle) = &watchdog_handle {
        handle.thread().unpark();
    }
    if let Some(handle) = &playback_reference {
        handle.thread().unpark();
    }
    release_capture_stream(stream);
    drop(speaker_reference);
    log::info!("[recorder] cpal Stream dropped (mic released)");
    *state.processor_sender.lock() = None;
    drop(frame_tx);
    processor.finish();
    log::info!("[recorder] audio processor stopped (accepted frames drained)");

    if let Some(handle) = watchdog_handle {
        let _ = handle.join();
    }
    drop(playback_reference);
}

fn release_capture_stream(stream: CaptureStream) {
    if let Some(cpal_stream) = &stream._cpal {
        if let Err(err) = cpal_stream.pause() {
            log::warn!("[recorder] cpal Stream pause before drop failed: {err}");
        }
    }
    drop(stream);
}

fn build_input_stream(
    microphone_device_name: Option<String>,
    frame_tx: AudioProcessingSender,
    state: Arc<StreamState>,
    stop_flag: Arc<AtomicBool>,
    runtime_error_tx: Sender<RecorderError>,
    _processing: openless_core::AudioProcessingConfig,
) -> Result<(CaptureStream, cpal::Device), RecorderError> {
    if stop_flag.load(Ordering::Acquire) {
        return Err(RecorderError::Cancelled);
    }
    let selecting_at = std::time::Instant::now();
    let host = cpal::default_host();
    let selected = select_input_device(&host, microphone_device_name.as_deref())?;
    state.log_startup_phase("device_selected", selecting_at.elapsed());
    let start = |device: cpal::Device| {
        start_device_stream(&device, &frame_tx, &state, &stop_flag, &runtime_error_tx)
            .map(|stream| (stream.into(), device))
    };
    let initial_error = match start_device_stream(&selected, &frame_tx, &state, &stop_flag, &runtime_error_tx) {
        Ok(stream) => return Ok((stream.into(), selected)),
        Err(error) if error.stops_retry() => return Err(error),
        Err(error) => error,
    };
    // Device descriptions can require a native metadata query. Only the
    // fallback deduplicator needs the name of the selected input.
    let selected_name = device_name(&selected).ok();
    log::warn!("[recorder] selected microphone failed: {initial_error}; trying other inputs");
    let default = host
        .default_input_device()
        .map(openless_desktop_audio::session_device)
        .transpose()
        .map_err(|error| classify_input_error("snapshot fallback input", error))?;
    let default_name = default.as_ref().and_then(|device| device_name(device).ok());
    let mut candidates = Vec::new();
    if let Some(default) = default {
        if default_name != selected_name {
            candidates.push(default);
        }
    }
    match host.input_devices() {
        Ok(devices) => candidates.extend(devices.filter(|device| {
            let name = device_name(device).ok();
            name.is_none() || (name != selected_name && name != default_name)
        })),
        Err(error) => {
            let reason = classify_input_error("enumerate fallback inputs", error);
            if reason.stops_retry() {
                return Err(reason);
            }
            log::warn!("[recorder] alternate microphone enumeration failed: {reason}");
        }
    }
    try_input_candidates(candidates, initial_error, start)
}

fn start_device_stream(
    device: &cpal::Device,
    frame_tx: &AudioProcessingSender,
    state: &Arc<StreamState>,
    stop_flag: &Arc<AtomicBool>,
    runtime_error_tx: &Sender<RecorderError>,
) -> Result<cpal::Stream, RecorderError> {
    if stop_flag.load(Ordering::Acquire) {
        return Err(RecorderError::Cancelled);
    }
    start_native_input(device, |config| {
        start_native_config(
            device,
            config,
            frame_tx,
            state,
            stop_flag,
            runtime_error_tx,
            None,
        )
    })
}

fn start_native_config(
    device: &cpal::Device,
    supported: cpal::SupportedStreamConfig,
    frame_tx: &AudioProcessingSender,
    state: &Arc<StreamState>,
    stop_flag: &Arc<AtomicBool>,
    runtime_error_tx: &Sender<RecorderError>,
    reopen: Option<(u64, Arc<Mutex<InputReopenCandidate>>)>,
) -> Result<cpal::Stream, RecorderError> {
    let config = supported.config();
    let building_at = std::time::Instant::now();
    let initial_open = reopen.is_none();
    let (generation, candidate) = match reopen {
        Some((generation, candidate)) => (generation, Some(candidate)),
        None => (state.next_stream_generation(), None),
    };
    if initial_open {
        state.accepting_audio.store(false, Ordering::Release);
    }
    let stream = build_stream_for_format(
        device,
        config,
        supported.sample_format(),
        frame_tx.clone(),
        Arc::clone(state),
        Arc::clone(stop_flag),
        config.sample_rate,
        config.channels as usize,
        runtime_error_tx.clone(),
        generation,
        candidate,
    )?;
    state.log_startup_phase("stream_built", building_at.elapsed());
    if stop_flag.load(Ordering::Acquire) {
        return Err(RecorderError::Cancelled);
    }
    let playing_at = std::time::Instant::now();
    if initial_open {
        // A backend may synchronously notify a failure or produce a first frame
        // as soon as play is requested. Publish this generation before that.
        state
            .current_stream_generation
            .store(generation, Ordering::Release);
        state.accepting_audio.store(true, Ordering::Release);
    }
    if let Err(error) = stream.play() {
        if initial_open {
            state.accepting_audio.store(false, Ordering::Release);
        }
        return Err(classify_build_stream_err(error));
    }
    if !initial_open {
        return Ok(stream);
    }
    state.log_startup_phase("stream_playing", playing_at.elapsed());
    log::debug!(
        "[recorder] inputDevice={}",
        device_name(device).ok().as_deref().unwrap_or("<unknown>")
    );
    log::info!(
        "[recorder] inputFormat sampleRate={} channels={} fmt={:?}",
        config.sample_rate,
        config.channels,
        supported.sample_format()
    );
    #[cfg(target_os = "macos")]
    {
        let mic_mode = crate::macos_mic_mode::snapshot();
        log::info!(
            "[recorder] capture={} macos_mic_mode active={} preferred={}",
            state.capture_id,
            mic_mode.active.label(),
            mic_mode.preferred.label(),
        );
        if mic_mode.voice_isolation_active {
            state
                .input_dropout_detection
                .store(false, Ordering::Release);
            log::info!(
                "[recorder] capture={} input dropout detection off: Voice Isolation can emit exact zeros in pauses",
                state.capture_id
            );
        }
        if mic_mode.voice_isolation_active {
            log::warn!(
                "[recorder] capture={} macOS Voice Isolation is active (active={} preferred={}); short or rapid captures may be gated before entering OpenLess",
                state.capture_id,
                mic_mode.active.label(),
                mic_mode.preferred.label(),
            );
        }
    }
    Ok(stream)
}

fn classify_build_stream_err(error: cpal::Error) -> RecorderError {
    classify_input_error("build_input_stream", error)
}

#[allow(clippy::too_many_arguments)]
fn build_stream_for_format(
    device: &cpal::Device,
    config: StreamConfig,
    sample_format: SampleFormat,
    frame_tx: AudioProcessingSender,
    state: Arc<StreamState>,
    stop_flag: Arc<AtomicBool>,
    input_sr: u32,
    channels: usize,
    runtime_error_tx: Sender<RecorderError>,
    generation: u64,
    candidate: Option<Arc<Mutex<InputReopenCandidate>>>,
) -> Result<cpal::Stream, RecorderError> {
    macro_rules! make_stream {
        ($t:ty, $to_f32:expr) => {{
            let frame_tx = frame_tx.clone();
            let state = Arc::clone(&state);
            let stop_flag = Arc::clone(&stop_flag);
            let runtime_error_for_callback = runtime_error_tx.clone();
            let runtime_error_for_error = runtime_error_tx.clone();
            let error_state = Arc::clone(&state);
            let error_candidate = candidate.clone();
            let data_candidate = candidate.clone();
            let err_cb = move |err| {
                handle_microphone_stream_error(
                    &error_state,
                    generation,
                    error_candidate.as_deref(),
                    err,
                    &runtime_error_for_error,
                );
            };
            device
                .build_input_stream::<$t, _, _>(
                    config,
                    move |data: &[$t], info| {
                        let read_frame = || RawAudioFrame {
                            captured_at: capture_time(info),
                            samples: data.iter().map(|sample| $to_f32(*sample)).collect(),
                            channels,
                            input_sample_rate: input_sr,
                            generation,
                        };
                        if !state.is_current_stream(generation) {
                            let Some(candidate) = &data_candidate else { return };
                            let mut candidate = candidate.lock();
                            if !state.is_current_stream(generation) {
                                if channels != 0 && data.len() >= channels && data.len().is_multiple_of(channels)
                                    && matches!(*candidate, InputReopenCandidate::Waiting)
                                {
                                    *candidate = InputReopenCandidate::FirstFrame(read_frame(), Instant::now());
                                }
                                return;
                            }
                        }
                        if !state.accepting_audio.load(Ordering::Acquire) {
                            return;
                        }
                        if !data.is_empty() {
                            state.note_first_pcm(false);
                        }
                        let frame = read_frame();
                        *state.last_callback_time.lock() = Some(Instant::now());
                        enqueue_audio_frame(
                            &frame_tx,
                            frame,
                            &state,
                            &stop_flag,
                            &runtime_error_for_callback,
                        );
                    },
                    err_cb,
                    None,
                )
                .map_err(classify_build_stream_err)
        }};
    }

    match sample_format {
        SampleFormat::F32 => make_stream!(f32, |s: f32| s),
        SampleFormat::F64 => make_stream!(f64, |s: f64| s as f32),
        SampleFormat::I64 => make_stream!(i64, |s: i64| (s as f64 / i64::MAX as f64) as f32),
        SampleFormat::U64 => make_stream!(u64, |s: u64| ((s as f64 / u64::MAX as f64) * 2.0 - 1.0)
            as f32),
        SampleFormat::U32 => make_stream!(u32, |s: u32| (s as f64 / u32::MAX as f64 * 2.0 - 1.0)
            as f32),
        SampleFormat::I24 => make_stream!(cpal::I24, |s: cpal::I24| {
            <f32 as cpal::Sample>::from_sample(s)
        }),
        SampleFormat::U24 => make_stream!(cpal::U24, |s: cpal::U24| {
            <f32 as cpal::Sample>::from_sample(s)
        }),
        SampleFormat::I16 => make_stream!(i16, |s: i16| s as f32 / i16::MAX as f32),
        SampleFormat::U16 => {
            make_stream!(u16, |s: u16| (s as f32 - 32768.0) / 32768.0)
        }
        SampleFormat::I32 => {
            make_stream!(i32, |s: i32| s as f32 / i32::MAX as f32)
        }
        SampleFormat::I8 => make_stream!(i8, |s: i8| s as f32 / i8::MAX as f32),
        SampleFormat::U8 => {
            make_stream!(u8, |s: u8| (s as f32 - 128.0) / 128.0)
        }
        other => Err(RecorderError::EngineFailed(format!(
            "unsupported sample format: {other:?}"
        ))),
    }
}

struct RawAudioFrame {
    captured_at: std::time::Instant,
    samples: Vec<f32>,
    channels: usize,
    input_sample_rate: u32,
    generation: u64,
}

enum AudioProcessingMessage {
    Frame(RawAudioFrame),
    Flush(Sender<()>),
    Shutdown,
}

#[derive(Default)]
struct AudioProcessingBacklog {
    micros: AtomicU64,
    bytes: AtomicUsize,
}

struct AudioProcessingReservation {
    backlog: Arc<AudioProcessingBacklog>,
    micros: u64,
    bytes: usize,
}

impl Drop for AudioProcessingReservation {
    fn drop(&mut self) {
        self.backlog.micros.fetch_sub(self.micros, Ordering::AcqRel);
        self.backlog.bytes.fetch_sub(self.bytes, Ordering::AcqRel);
    }
}

struct QueuedAudioProcessingMessage {
    message: AudioProcessingMessage,
    _reservation: Option<AudioProcessingReservation>,
}

#[derive(Clone)]
struct AudioProcessingSender {
    sender: SyncSender<QueuedAudioProcessingMessage>,
    backlog: Arc<AudioProcessingBacklog>,
}

impl AudioProcessingSender {
    fn reserve(
        &self,
        message: AudioProcessingMessage,
    ) -> Result<QueuedAudioProcessingMessage, AudioProcessingMessage> {
        let reservation = if let AudioProcessingMessage::Frame(frame) = &message {
            let rate = u64::from(frame.input_sample_rate) * frame.channels as u64;
            if rate == 0 {
                return Err(message);
            }
            let micros = (frame.samples.len() as u64 * 1_000_000).div_ceil(rate);
            let bytes = frame.samples.len() * std::mem::size_of::<f32>();
            if self
                .backlog
                .bytes
                .try_update(Ordering::AcqRel, Ordering::Acquire, |used| {
                    used.checked_add(bytes)
                        .filter(|next| *next <= AUDIO_PROCESSING_MAX_QUEUED_BYTES)
                })
                .is_err()
            {
                return Err(message);
            }
            if self
                .backlog
                .micros
                .try_update(Ordering::AcqRel, Ordering::Acquire, |used| {
                    used.checked_add(micros)
                        .filter(|next| *next <= AUDIO_PROCESSING_MAX_QUEUED_US)
                })
                .is_err()
            {
                self.backlog.bytes.fetch_sub(bytes, Ordering::AcqRel);
                return Err(message);
            }
            Some(AudioProcessingReservation {
                backlog: Arc::clone(&self.backlog),
                micros,
                bytes,
            })
        } else {
            None
        };
        Ok(QueuedAudioProcessingMessage {
            message,
            _reservation: reservation,
        })
    }

    fn try_send(
        &self,
        message: AudioProcessingMessage,
    ) -> Result<(), TrySendError<AudioProcessingMessage>> {
        let queued = self.reserve(message).map_err(TrySendError::Full)?;
        self.sender.try_send(queued).map_err(|error| match error {
            TrySendError::Full(queued) => TrySendError::Full(queued.message),
            TrySendError::Disconnected(queued) => TrySendError::Disconnected(queued.message),
        })
    }

    fn send(
        &self,
        message: AudioProcessingMessage,
    ) -> Result<(), std::sync::mpsc::SendError<AudioProcessingMessage>> {
        let queued = self.reserve(message).map_err(std::sync::mpsc::SendError)?;
        self.sender
            .send(queued)
            .map_err(|error| std::sync::mpsc::SendError(error.0.message))
    }
}

#[derive(Default)]
struct WorkerAudioSummary {
    samples: std::cell::Cell<u64>,
    nonzero: std::cell::Cell<u64>,
    peak_abs_i16: std::cell::Cell<u16>,
}

impl WorkerAudioSummary {
    fn record_output(&self, pcm_i16_le: &[u8]) {
        let mut samples = self.samples.get();
        let mut nonzero = self.nonzero.get();
        let mut peak = self.peak_abs_i16.get();
        for pair in pcm_i16_le.as_chunks::<2>().0 {
            let sample = i16::from_le_bytes(*pair);
            samples += 1;
            if sample != 0 {
                nonzero += 1;
            }
            peak = peak.max(sample.unsigned_abs());
        }
        self.samples.set(samples);
        self.nonzero.set(nonzero);
        self.peak_abs_i16.set(peak);
    }

    fn log_and_reset(&self, state: &StreamState) {
        let samples = self.samples.replace(0);
        let nonzero = self.nonzero.replace(0);
        let peak_abs_i16 = self.peak_abs_i16.replace(0);
        let pk_in = state.peak_input_rms_milli.swap(0, Ordering::Relaxed) as f32 / 1000.0;
        let pk_out = state.peak_output_rms_milli.swap(0, Ordering::Relaxed) as f32 / 1000.0;
        log::info!(
            "[recorder] capture={} audio summary samples={} nonzero={} peak_i16={} peakIn={:.5} peakOut={:.5}",
            state.capture_id,
            samples,
            nonzero,
            peak_abs_i16,
            pk_in,
            pk_out
        );
        let mostly_zero = samples > 0 && nonzero.saturating_mul(4) < samples;
        let upstream_suppressed = samples > 0
            && (nonzero == 0
                || (peak_abs_i16 <= 96 && nonzero.saturating_mul(5) < samples)
                || (peak_abs_i16 < 800 && mostly_zero));
        if upstream_suppressed {
            log::warn!(
                "[recorder] capture={} very low input signal, nonzero={}/{} peak_i16={}",
                state.capture_id,
                nonzero,
                samples,
                peak_abs_i16
            );
        }
    }
}

const DROPOUT_MIN_SIGNAL_SECS: f64 = 0.2;
const DROPOUT_MIN_ZERO_SECS: f64 = 2.0;
const MAX_INPUT_REOPENS: u32 = 2;
const REOPEN_FIRST_FRAME_TIMEOUT: Duration = Duration::from_secs(1);

#[derive(Default)]
enum InputReopenCandidate {
    #[default]
    Waiting,
    FirstFrame(RawAudioFrame, Instant),
    Failed(cpal::Error),
}

#[derive(Default)]
struct InputDropoutDetector {
    signal_secs: f64,
    zero_run_secs: f64,
    fired: bool,
}

impl InputDropoutDetector {
    fn feed(&mut self, pcm_i16_le: &[u8]) -> Option<f64> {
        let frame_secs = 1.0 / 16_000.0;
        let mut fired_now = None;
        for &bytes in pcm_i16_le.as_chunks::<2>().0 {
            if i16::from_le_bytes(bytes) != 0 {
                self.signal_secs += frame_secs;
                self.rearm();
                fired_now = None;
                continue;
            }
            self.zero_run_secs += frame_secs;
            if !self.fired
                && self.signal_secs >= DROPOUT_MIN_SIGNAL_SECS
                && self.zero_run_secs >= DROPOUT_MIN_ZERO_SECS
            {
                self.fired = true;
                fired_now = Some(self.zero_run_secs);
            }
        }
        fired_now
    }

    fn rearm(&mut self) {
        self.zero_run_secs = 0.0;
        self.fired = false;
    }
}

fn reopen_same_input_stream(
    device: &cpal::Device,
    frame_tx: AudioProcessingSender,
    state: &Arc<StreamState>,
    stop_flag: &Arc<AtomicBool>,
    runtime_error_tx: Sender<RecorderError>,
    reopen: (u64, Arc<Mutex<InputReopenCandidate>>),
) -> Result<(CaptureStream, String), RecorderError> {
    let name = device_name(device).unwrap_or_else(|_| "<unknown>".into());
    let supported = device
        .default_input_config()
        .map_err(|error| classify_input_error("default_input_config", error))?;
    let detail = format!(
        "device={name} sampleRate={} channels={} fmt={:?}",
        supported.sample_rate(),
        supported.channels(),
        supported.sample_format()
    );
    let stream = start_native_config(
        device,
        supported,
        &frame_tx,
        state,
        stop_flag,
        &runtime_error_tx,
        Some(reopen),
    )?;
    Ok((stream.into(), detail))
}

fn handle_input_reopen_request<S>(
    state: &StreamState,
    stop_flag: &AtomicBool,
    stream: &mut S,
    build: impl FnOnce(u64, Arc<Mutex<InputReopenCandidate>>) -> Result<(S, String), RecorderError>,
    enqueue_first_frame: impl FnOnce(RawAudioFrame) -> bool,
    release: impl FnOnce(S),
) {
    let request = {
        let mut pending = state.input_reopen_request.lock();
        if stop_flag.load(Ordering::SeqCst) {
            *pending = None;
            return;
        }
        let Some(request) = *pending else { return };
        request
    };
    let attempts = state.input_reopen_attempts.load(Ordering::Acquire);
    if attempts >= MAX_INPUT_REOPENS {
        let mut pending = state.input_reopen_request.lock();
        if *pending == Some(request) {
            *pending = None;
            log::warn!(
                "[recorder] capture={} input still silent after reopen ({} reopens used)",
                state.capture_id,
                MAX_INPUT_REOPENS
            );
        }
        return;
    }
    let attempt = attempts + 1;
    state
        .input_reopen_attempts
        .store(attempt, Ordering::Release);
    let generation = state.next_stream_generation();
    let candidate = Arc::new(Mutex::new(InputReopenCandidate::Waiting));
    let error = match build(generation, Arc::clone(&candidate)) {
        Ok((reopened, detail)) => {
            let activated = activate_input_reopen(
                state,
                stop_flag,
                &candidate,
                generation,
                request,
                enqueue_first_frame,
            );
            match activated {
                Ok(true) => {
                    release(std::mem::replace(stream, reopened));
                    log::info!(
                        "[recorder] capture={} reopened input stream (attempt {}/{}) {detail}",
                        state.capture_id,
                        attempt,
                        MAX_INPUT_REOPENS
                    );
                    return;
                }
                Ok(false) => {
                    release(reopened);
                    return;
                }
                Err(error) => {
                    release(reopened);
                    error
                }
            }
        }
        Err(error) => error,
    };
    {
        let mut pending = state.input_reopen_request.lock();
        if *pending == Some(request) {
            *pending = None;
            state.input_reopen_rearms.fetch_add(1, Ordering::AcqRel);
        }
    }
    log::warn!(
        "[recorder] capture={} input stream reopen failed (attempt {}/{}); keeping the previous stream: {error}",
        state.capture_id,
        attempt,
        MAX_INPUT_REOPENS
    );
}

fn activate_input_reopen(
    state: &StreamState,
    stop_flag: &AtomicBool,
    candidate: &Mutex<InputReopenCandidate>,
    generation: u64,
    request: u64,
    enqueue_first_frame: impl FnOnce(RawAudioFrame) -> bool,
) -> Result<bool, RecorderError> {
    let deadline = Instant::now() + REOPEN_FIRST_FRAME_TIMEOUT;
    loop {
        {
            let mut candidate = candidate.lock();
            let mut pending = state.input_reopen_request.lock();
            if stop_flag.load(Ordering::SeqCst) {
                *pending = None;
                return Ok(false);
            }
            if *pending != Some(request) {
                return Ok(false);
            }
            match std::mem::take(&mut *candidate) {
                InputReopenCandidate::FirstFrame(frame, received_at) => {
                    if !enqueue_first_frame(frame) {
                        return Err(RecorderError::EngineFailed(
                            "could not queue first input frame after reopen".into(),
                        ));
                    }
                    *pending = None;
                    *state.last_callback_time.lock() = Some(received_at);
                    state
                        .current_stream_generation
                        .store(generation, Ordering::Release);
                    return Ok(true);
                }
                InputReopenCandidate::Failed(error) => {
                    return Err(classify_input_error("input stream", error));
                }
                InputReopenCandidate::Waiting => {}
            }
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(RecorderError::EngineFailed(
                "no input callback after reopen".into(),
            ));
        }
        thread::sleep(remaining.min(Duration::from_millis(10)));
    }
}

fn enqueue_audio_frame(
    frame_tx: &AudioProcessingSender,
    frame: RawAudioFrame,
    state: &StreamState,
    stop_flag: &AtomicBool,
    runtime_error_tx: &Sender<RecorderError>,
) {
    let callback_samples = frame.samples.len();
    let input_sr = frame.input_sample_rate;
    let channels = frame.channels;
    match frame_tx.try_send(AudioProcessingMessage::Frame(frame)) {
        Ok(()) => {}
        Err(TrySendError::Disconnected(_)) => {
            if state.accepting_audio.swap(false, Ordering::AcqRel) {
                let message = "audio processing worker disconnected";
                state.record_archive_error(message);
                let _ = runtime_error_tx.send(RecorderError::EngineFailed(message.into()));
            }
            stop_flag.store(true, Ordering::Release);
            state.wake_owner();
        }
        Err(TrySendError::Full(_)) => {
            if state.accepting_audio.swap(false, Ordering::AcqRel) {
                let message = format!(
                    "audio processing backlog exceeded limit: queued_us={} queued_bytes={} callback_samples={} sample_rate={} channels={}",
                    frame_tx.backlog.micros.load(Ordering::Acquire),
                    frame_tx.backlog.bytes.load(Ordering::Acquire),
                    callback_samples,
                    input_sr,
                    channels,
                );
                state.record_archive_error(message.clone());
                let _ = runtime_error_tx.send(RecorderError::EngineFailed(message));
            }
            stop_flag.store(true, Ordering::Release);
            state.wake_owner();
        }
    }
}

struct AudioProcessingWorker {
    join_handle: Option<JoinHandle<()>>,
    shutdown: AudioProcessingSender,
    state: Arc<StreamState>,
}

impl AudioProcessingWorker {
    #[cfg(test)]
    fn start(
        processing: openless_core::AudioProcessingConfig,
        consumer: Arc<dyn AudioConsumer>,
        level_handler: Arc<dyn Fn(f32) + Send + Sync>,
        archiver: Option<Arc<WavArchiveWriter>>,
        state: Arc<StreamState>,
    ) -> Result<(Self, AudioProcessingSender), RecorderError> {
        Self::start_with_targets(
            processing,
            consumer,
            level_handler,
            archiver,
            None,
            state,
            true,
            None,
            None,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn start_with_targets(
        processing: openless_core::AudioProcessingConfig,
        consumer: Arc<dyn AudioConsumer>,
        level_handler: Arc<dyn Fn(f32) + Send + Sync>,
        archiver: Option<Arc<WavArchiveWriter>>,
        raw_archiver: Option<Arc<WavArchiveWriter>>,
        state: Arc<StreamState>,
        write_processed: bool,
        far_end: Option<openless_core::FarEndQueue>,
        raw_tap_slot: Option<Arc<Mutex<Option<Arc<RawTap>>>>>,
    ) -> Result<(Self, AudioProcessingSender), RecorderError> {
        let (sender, receiver) =
            sync_channel::<QueuedAudioProcessingMessage>(AUDIO_PROCESSING_QUEUE_CAPACITY);
        let backlog = Arc::new(AudioProcessingBacklog::default());
        let sender = AudioProcessingSender {
            sender,
            backlog: Arc::clone(&backlog),
        };
        let state_for_worker = Arc::clone(&state);
        let join_handle = thread::Builder::new()
            .name("openless-audio-processor".into())
            .spawn(move || {
                let state = state_for_worker;

                let new_processor = || {
                    let mut processor = openless_core::AudioProcessor::new(processing);
                    if let Some(queue) = far_end.clone() {
                        processor.attach_far_end(queue);
                    }
                    processor
                };
                let mut processor = new_processor();
                let mut raw_normalizer = openless_core::audio::PcmNormalizer::default();
                let plain_input = !processing.enhancement_enabled
                    && !processing.echo_cancellation_enabled && far_end.is_none();
                let mut enhancement_enabled = processing.enhancement_enabled;
                let summary = WorkerAudioSummary::default();
                let mut dropout = InputDropoutDetector::default();
                let mut dropout_request_id = 0;
                let mut dropout_armed_at = 0;
                let mut newest_generation = 0;
                let mut input_format: Option<(u32, usize)> = None;
                let deliver = |chunk: openless_core::audio::NormalizedPcmChunk| {
                    state.note_first_pcm(true);
                    summary.record_output(&chunk.pcm_i16_le);
                    consumer.consume_pcm_chunk(&chunk.pcm_i16_le);
                    if write_processed {
                        if let Some(archiver) = &archiver {
                            archiver.append(&chunk.pcm_i16_le);
                        }
                    }
                    level_handler(chunk.level);
                    update_peak(&state.peak_output_rms_milli, chunk.level);
                };
                while let Ok(queued) = receiver.recv() {
                    let QueuedAudioProcessingMessage { message, _reservation } = queued;
                    match message {
                        AudioProcessingMessage::Frame(frame) => {
                            if frame.generation < newest_generation {
                                continue;
                            }
                            if frame.generation > newest_generation {
                                newest_generation = frame.generation;
                                dropout.rearm();
                            }
                            update_peak(&state.peak_input_rms_milli, rms(&frame.samples));
                            let rearms = state.input_reopen_rearms.load(Ordering::Acquire);
                            if rearms != dropout_armed_at {
                                dropout_armed_at = rearms;
                                dropout.rearm();
                            }
                            let tap_slot = raw_tap_slot.as_ref().map(|slot| slot.lock());
                            let tap = tap_slot.as_ref().and_then(|slot| slot.as_ref());
                            let monitor_dropout = state.input_dropout_detection.load(Ordering::Acquire);
                            let need_raw = plain_input || monitor_dropout || raw_archiver.is_some()
                                || (!write_processed && archiver.is_some())
                                || tap.is_some_and(|tap| tap.raw_writer.is_some() || !tap.write_processed);
                            let raw = if need_raw {
                                raw_normalizer.process(&frame.samples, frame.channels, frame.input_sample_rate)
                            } else {
                                None
                            };
                            if let Some(raw_chunk) = &raw {
                                if monitor_dropout {
                                    let was_fired = dropout.fired;
                                    if let Some(zero_secs) = dropout.feed(&raw_chunk.pcm_i16_le) {
                                        let mut pending = state.input_reopen_request.lock();
                                        if state.is_current_stream(frame.generation) {
                                            dropout_request_id += 1;
                                            *pending = Some(dropout_request_id);
                                            drop(pending);
                                            state.wake_owner();
                                            log::warn!("[recorder] capture={} input went silent after real signal ({:.1}s of zero output); requesting stream reopen", state.capture_id, zero_secs);
                                        }
                                    } else if was_fired && !dropout.fired {
                                        let mut pending = state.input_reopen_request.lock();
                                        if state.is_current_stream(frame.generation) {
                                            *pending = None;
                                        }
                                    }
                                }
                                if let Some(raw) = &raw_archiver {
                                    raw.append(&raw_chunk.pcm_i16_le);
                                }
                                if !write_processed {
                                    if let Some(canonical) = &archiver {
                                        canonical.append(&raw_chunk.pcm_i16_le);
                                    }
                                }
                                if let Some(tap) = tap {
                                    tap.append_pcm(&raw_chunk.pcm_i16_le);
                                }
                            }
                            if plain_input {
                                if let Some(chunk) = raw {
                                    deliver(chunk);
                                }
                                continue;
                            }
                            let queued_us = backlog.micros.load(Ordering::Acquire);
                            if enhancement_enabled && queued_us >= AUDIO_PROCESSING_SHED_ENHANCEMENT_US {
                                log::warn!("[recorder] disabling enhancement for this capture: processing backlog {} ms", queued_us / 1_000);
                                if let Some(tail) = processor.disable_enhancement() {
                                    deliver(tail);
                                }
                                enhancement_enabled = false;
                            }
                            let format = (frame.input_sample_rate, frame.channels);
                            if input_format.is_some_and(|previous| previous != format) && !processing.echo_cancellation_enabled {
                                log::info!("[recorder] capture={} input format changed to {} Hz x{}; restarting audio processor", state.capture_id, format.0, format.1);
                                if let Some(tail) = processor.finish() {
                                    deliver(tail);
                                }
                                processor = new_processor();
                                if !enhancement_enabled {
                                    processor.disable_enhancement();
                                }
                            }
                            input_format = Some(format);
                            let reference = if processing.echo_cancellation_enabled {
                                state.reference.lock().clone()
                            } else {
                                None
                            };
                            let render = reference.and_then(|buffer| buffer.take_for_input_at(frame.samples.len()/frame.channels.max(1), frame.input_sample_rate, frame.captured_at));
                            if let Some(chunk) = processor.process_with_reference(
                                &frame.samples,
                                frame.channels,
                                frame.input_sample_rate,
                                render.as_deref(),
                            ) {
                                deliver(chunk);
                            }
                            drop(tap_slot);

                        }
                        AudioProcessingMessage::Flush(done) => {
                            if let Some(chunk) = processor.finish() {
                                deliver(chunk);
                            }
                            summary.log_and_reset(&state);
                            processor = new_processor();
                            raw_normalizer = openless_core::audio::PcmNormalizer::default();
                            enhancement_enabled = processing.enhancement_enabled;
                            input_format = None;
                            dropout = InputDropoutDetector::default();
                            *state.input_reopen_request.lock() = None;
                            state.input_reopen_attempts.store(0, Ordering::Release);
                            state.input_reopen_rearms.store(0, Ordering::Release);
                            dropout_armed_at = 0;
                            let _ = done.send(());
                        }
                        AudioProcessingMessage::Shutdown => {
                            if let Some(chunk) = processor.finish() {
                                deliver(chunk);
                            }
                            summary.log_and_reset(&state);
                            break;
                        }
                    }
                }
            })
            .map_err(|error| {
                RecorderError::EngineFailed(format!("spawn audio processor: {error}"))
            })?;
        Ok((
            Self {
                join_handle: Some(join_handle),
                shutdown: sender.clone(),
                state,
            },
            sender,
        ))
    }

    fn finish(mut self) {
        if self
            .shutdown
            .send(AudioProcessingMessage::Shutdown)
            .is_err()
        {
            self.state
                .record_archive_error("audio processing worker stopped before final drain");
        }
        if let Some(handle) = self.join_handle.take() {
            if let Err(error) = handle.join() {
                self.state.record_archive_error(format!(
                    "audio processing worker join failed: {error:?}"
                ));
                log::warn!("audio processor thread join failed: {:?}", error);
            }
        }
    }
}

#[derive(Default)]
struct ArchiveStatusTracker {
    statuses: Vec<WavArchiveStatus>,
    drop_error: Option<String>,
}

struct StreamState {
    owner: OnceLock<thread::Thread>,
    reference: Mutex<Option<Arc<openless_core::ReferenceAudioBuffer>>>,
    capture_id: u64,
    created_at: std::time::Instant,
    first_raw_pcm_us: AtomicU64,
    first_output_pcm_us: AtomicU64,
    processor_sender: Mutex<Option<AudioProcessingSender>>,
    archive_tracker: Mutex<ArchiveStatusTracker>,
    accepting_audio: AtomicBool,
    peak_input_rms_milli: AtomicUsize,
    peak_output_rms_milli: AtomicUsize,
    last_callback_time: Mutex<Option<std::time::Instant>>,
    input_reopen_request: Mutex<Option<u64>>,
    input_reopen_attempts: AtomicU32,
    input_reopen_rearms: AtomicU32,
    input_dropout_detection: AtomicBool,
    current_stream_generation: AtomicU64,
    last_stream_generation: AtomicU64,
}

impl StreamState {
    fn new() -> Self {
        Self {
            capture_id: NEXT_CAPTURE_ID.fetch_add(1, Ordering::Relaxed),
            owner: OnceLock::new(),
            reference: Mutex::new(None),
            created_at: std::time::Instant::now(),
            first_raw_pcm_us: AtomicU64::new(0),
            first_output_pcm_us: AtomicU64::new(0),
            processor_sender: Mutex::new(None),
            archive_tracker: Mutex::new(ArchiveStatusTracker::default()),
            accepting_audio: AtomicBool::new(true),
            peak_input_rms_milli: AtomicUsize::new(0),
            peak_output_rms_milli: AtomicUsize::new(0),
            last_callback_time: Mutex::new(None),
            input_reopen_request: Mutex::new(None),
            input_reopen_attempts: AtomicU32::new(0),
            input_reopen_rearms: AtomicU32::new(0),
            input_dropout_detection: AtomicBool::new(cfg!(any(target_os = "macos", test))),
            current_stream_generation: AtomicU64::new(0),
            last_stream_generation: AtomicU64::new(0),
        }
    }

    fn register_archive_status(&self, status: WavArchiveStatus) {
        let mut tracker = self.archive_tracker.lock();
        if let Some(error) = &tracker.drop_error {
            status.record_error(error.clone());
        }
        tracker.statuses.push(status);
    }

    fn record_archive_error(&self, message: impl Into<String>) {
        let mut tracker = self.archive_tracker.lock();
        let error = tracker
            .drop_error
            .get_or_insert_with(|| message.into())
            .clone();
        for status in &tracker.statuses {
            status.record_error(error.clone());
        }
    }

    fn archive_drop_error(&self) -> Option<String> {
        self.archive_tracker.lock().drop_error.clone()
    }

    fn wake_owner(&self) {
        if let Some(owner) = self.owner.get() {
            owner.unpark();
        }
    }

    fn next_stream_generation(&self) -> u64 {
        self.last_stream_generation.fetch_add(1, Ordering::AcqRel) + 1
    }

    fn is_current_stream(&self, generation: u64) -> bool {
        self.current_stream_generation.load(Ordering::Acquire) == generation
    }

    fn log_startup_phase(&self, phase: &'static str, duration: std::time::Duration) {
        log::info!(
            "[audio-startup] capture={} phase={} duration_us={} since_open_us={}",
            self.capture_id,
            phase,
            duration.as_micros(),
            self.created_at.elapsed().as_micros()
        );
    }

    fn note_first_pcm(&self, processed: bool) {
        let slot = if processed {
            &self.first_output_pcm_us
        } else {
            &self.first_raw_pcm_us
        };
        let elapsed = self.created_at.elapsed().as_micros().max(1) as u64;
        if slot
            .compare_exchange(0, elapsed, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
        {
            log::info!(
                "[audio-startup] capture={} phase={} since_open_us={}",
                self.capture_id,
                if processed {
                    "first_output_pcm"
                } else {
                    "first_raw_pcm"
                },
                elapsed
            );
        }
    }
}

fn rms(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    let mut sum_sq = 0.0f64;
    for &s in samples {
        let n = s as f64;
        sum_sq += n * n;
    }
    (sum_sq / samples.len() as f64).sqrt() as f32
}

fn pcm_rms_level(pcm: &[u8]) -> f32 {
    let samples = pcm.as_chunks::<2>().0;
    if samples.is_empty() {
        return 0.0;
    }
    let sum_sq = samples
        .iter()
        .map(|sample| i16::from_le_bytes([sample[0], sample[1]]) as f64)
        .map(|sample| sample * sample)
        .sum::<f64>();
    let rms = (sum_sq / samples.len() as f64).sqrt() / i16::MAX as f64;
    (rms as f32 * LEVEL_RMS_GAIN).clamp(0.0, 1.0)
}

fn update_peak(slot: &AtomicUsize, current: f32) {
    let scaled = (current * 1000.0).round().max(0.0) as usize;
    let mut prev = slot.load(Ordering::Relaxed);
    while scaled > prev {
        match slot.compare_exchange_weak(prev, scaled, Ordering::Relaxed, Ordering::Relaxed) {
            Ok(_) => break,
            Err(observed) => prev = observed,
        }
    }
}

struct WavArchiver {
    file: Option<std::fs::File>,
    path: PathBuf,
    data_bytes: u64,
    last_checkpoint_bytes: u64,
    failed: Option<String>,
    finalized: bool,
}

impl WavArchiver {
    fn create(path: &Path) -> std::io::Result<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut file = std::fs::File::create(path)?;
        use std::io::Write;
        file.write_all(&build_wav_header(0))?;
        Ok(Self {
            file: Some(file),
            path: path.to_path_buf(),
            data_bytes: 0,
            last_checkpoint_bytes: 0,
            failed: None,
            finalized: false,
        })
    }

    fn append(&mut self, pcm_bytes: &[u8]) -> Result<(), String> {
        if let Some(error) = &self.failed {
            return Err(error.clone());
        }
        let Some(file) = self.file.as_mut() else {
            let message = "wav archive file is already closed".to_string();
            return Err(self.failed.get_or_insert(message).clone());
        };
        use std::io::Write;
        if let Err(error) = file.write_all(pcm_bytes) {
            let _ = file.set_len(44 + self.data_bytes);
            let _ = file.sync_data();
            let message = format!("wav archive write failed: {error}");
            self.failed = Some(message.clone());
            return Err(message);
        }
        self.data_bytes = self.data_bytes.saturating_add(pcm_bytes.len() as u64);
        const CHECKPOINT_INTERVAL_BYTES: u64 = 160_000;
        if self.data_bytes.saturating_sub(self.last_checkpoint_bytes) >= CHECKPOINT_INTERVAL_BYTES {
            self.checkpoint_header()?;
        }
        Ok(())
    }

    fn checkpoint_header(&mut self) -> Result<(), String> {
        let Some(header) = checked_wav_header(self.data_bytes) else {
            let message = "wav archive exceeds 4 GiB RIFF limit".to_string();
            return Err(self.failed.get_or_insert(message).clone());
        };
        let Some(file) = self.file.as_mut() else {
            let message = "wav archive file is already closed".to_string();
            return Err(self.failed.get_or_insert(message).clone());
        };
        use std::io::{Seek, SeekFrom, Write};
        let result = (|| -> std::io::Result<()> {
            file.seek(SeekFrom::Start(0))?;
            file.write_all(&header)?;
            file.seek(SeekFrom::Start(44 + self.data_bytes))?;
            file.sync_data()?;
            Ok(())
        })();
        match result {
            Ok(()) => {
                self.last_checkpoint_bytes = self.data_bytes;
                Ok(())
            }
            Err(error) => {
                let message = format!("wav archive header update failed: {error}");
                Err(self.failed.get_or_insert(message).clone())
            }
        }
    }

    fn finalize(&mut self) -> Result<(), String> {
        if self.finalized {
            return self.failed.clone().map_or(Ok(()), Err);
        }
        self.finalized = true;
        if self.data_bytes == 0 {
            drop(self.file.take());
            if let Err(error) = std::fs::remove_file(&self.path) {
                if error.kind() != std::io::ErrorKind::NotFound {
                    let message = format!("wav archive empty cleanup failed: {error}");
                    log::warn!("[recordings] {message}");
                    self.failed.get_or_insert(message);
                }
            }
            return self.failed.clone().map_or(Ok(()), Err);
        }
        let len_mismatch = self
            .file
            .as_ref()
            .and_then(|file| file.metadata().map(|metadata| metadata.len()).ok())
            != Some(44 + self.data_bytes);
        if self.failed.is_some() && len_mismatch {
            if let Some(file) = self.file.as_ref() {
                if let Err(error) = file.set_len(44 + self.data_bytes) {
                    log::warn!("[recordings] failed to truncate retained PCM: {error}");
                    return self.failed.clone().map_or(Ok(()), Err);
                }
            }
        }
        let _ = self.checkpoint_header();
        if let Some(file) = self.file.as_ref() {
            if let Err(error) = file.sync_all() {
                self.failed
                    .get_or_insert_with(|| format!("wav archive sync failed: {error}"));
            }
        }
        self.failed.clone().map_or(Ok(()), Err)
    }
}

impl Drop for WavArchiver {
    fn drop(&mut self) {
        if !self.finalized {
            let _ = self.finalize();
        }
    }
}

fn checked_wav_header(data_bytes: u64) -> Option<[u8; 44]> {
    let data_size = u32::try_from(data_bytes).ok()?;
    let _total_size = data_size.checked_add(36)?;
    Some(build_wav_header(data_size))
}

fn build_wav_header(data_size: u32) -> [u8; 44] {
    let total_size = data_size.saturating_add(36);
    let mut h = [0u8; 44];
    h[0..4].copy_from_slice(b"RIFF");
    h[4..8].copy_from_slice(&total_size.to_le_bytes());
    h[8..12].copy_from_slice(b"WAVE");
    h[12..16].copy_from_slice(b"fmt ");
    h[16..20].copy_from_slice(&16u32.to_le_bytes());
    h[20..22].copy_from_slice(&1u16.to_le_bytes());
    h[22..24].copy_from_slice(&1u16.to_le_bytes());
    h[24..28].copy_from_slice(&(TARGET_SAMPLE_RATE).to_le_bytes());
    h[28..32].copy_from_slice(&(TARGET_SAMPLE_RATE * 2).to_le_bytes());
    h[32..34].copy_from_slice(&2u16.to_le_bytes());
    h[34..36].copy_from_slice(&16u16.to_le_bytes());
    h[36..40].copy_from_slice(b"data");
    h[40..44].copy_from_slice(&data_size.to_le_bytes());
    h
}

pub(crate) mod smart_mic;
pub(crate) use smart_mic::{
    SmartMicRecorder, SmartMicStagedRecorder, SmartMicStagedStartOutcome, SmartMicStatusHandler,
};

#[cfg(test)]
mod tests;
