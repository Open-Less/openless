//! Linux voice-activation ("语音唤醒听写") runtime.
//!
//! Standby capture is armed through the existing low-latency pending
//! capture path; raw frames are duplicated into `StandbyTap` and fed to a
//! dedicated streaming Zipformer recognizer. On the wake phrase the worker
//! publishes `WakeDetected`, Core starts dictation, and
//! `handoff_to_dictation` promotes the *same* capture (replaying the tap
//! pre-roll first). While dictating, the tap feeds a finish recognizer;
//! the finish phrase publishes `FinishDetected`. Pause (hotkey-linked)
//! stops recognizer input without tearing the microphone capture down.

use std::sync::{Arc, Condvar, Mutex};
use std::time::Instant;

use futures_util::future::BoxFuture;
use openless_core::ports::{
    AudioConsumer, CaptureStartRequest, PendingAudioCapture, RecordingProgressSink,
};
use openless_core::{
    AudioRecorder as _, BackendError, LocalAsrRuntime, LocalAsrTarget, SessionId,
    VoiceActivationCommand,
    VoiceActivationConfig, VoiceActivationError, VoiceActivationHandle, VoiceActivationRuntime,
    VoiceActivationSink, VoiceActivationSignal, VoiceCommandMatch, VoiceCommandRecognizer,
    VoiceDictationHandoff, VoiceDictationHandoffRequest,
};

use crate::audio::{LinuxCpalRecorder, StandbyCaptureHandle, StandbyTap};
use crate::local_asr::LinuxOnlineRecognizer;
use crate::qa::LinuxBackendSlot;

pub(crate) const VOICE_ACTIVATION_MODEL_ALIAS: &str = "zipformer-bilingual-zh-en-streaming";

/// Circuit breaker: a recognizer must not spin the CPU on a hot mic loop.
const MAX_CONSECUTIVE_FAILURES: u32 = 5;

#[derive(Default)]
struct NoopProgress;

impl RecordingProgressSink for NoopProgress {
    fn publish_level(&self, _elapsed_ms: u64, _level: f32) -> Result<(), BackendError> {
        Ok(())
    }
}

#[derive(Default)]
struct VaControl {
    paused: bool,
    stop: bool,
}

struct VaShared {
    config: VoiceActivationConfig,
    backend: LinuxBackendSlot,
    sink: Arc<dyn VoiceActivationSink>,
    bound_session: Mutex<Option<SessionId>>,
    control: Mutex<VaControl>,
    control_cv: Condvar,
    tap: StandbyTap,
    capture: Mutex<Option<StandbyCaptureHandle>>,
    worker: Mutex<Option<std::thread::JoinHandle<()>>>,
}

impl VaShared {
    fn publish(&self, signal: VoiceActivationSignal) {
        let _ = self.sink.publish(signal.clone());
        if let Some(backend) = self.backend.lock().expect("va backend slot poisoned").upgrade()
        {
            backend.handle_voice_activation_signal(signal);
        }
    }
    fn paused(&self) -> bool {
        self.control.lock().expect("va control poisoned").paused
    }
    fn stopped(&self) -> bool {
        self.control.lock().expect("va control poisoned").stop
    }
    fn set_paused(&self, paused: bool) {
        {
            let mut control = self.control.lock().expect("va control poisoned");
            control.paused = paused;
        }
        self.tap.set_paused(paused);
        self.control_cv.notify_all();
    }
    fn request_stop(&self) {
        {
            let mut control = self.control.lock().expect("va control poisoned");
            control.stop = true;
        }
        self.control_cv.notify_all();
    }
    fn wait_while_paused(&self) {
        let mut control = self.control.lock().expect("va control poisoned");
        while control.paused && !control.stop {
            control = self
                .control_cv
                .wait(control)
                .expect("va control poisoned");
        }
    }
}

fn pcm16_to_f32(pcm: &[u8]) -> Vec<f32> {
    pcm.as_chunks::<2>()
        .0
        .iter()
        .map(|s| i16::from_le_bytes([s[0], s[1]]) as f32 / 32768.0)
        .collect()
}

/// Poll the tap, feed the recognizer and report wake/finish commands.
/// Runs on the worker thread until `stop` is requested.
fn run_worker(
    shared: Arc<VaShared>,
    recognizer: Option<LinuxOnlineRecognizer>,
    mut wake_recognizer: VoiceCommandRecognizer,
    recorder: LinuxCpalRecorder,
    request: CaptureStartRequest,
) {
    let generation = shared.config.activation_generation;
    let mut capture_started = false;
    let mut failures: u32 = 0;

    // Finish recognizer is created lazily at handoff (needs its own stream).
    let mut finish_recognizer: Option<VoiceCommandRecognizer> = None;
    let mut finish_stream = None;
    let mut wake_stream = None;

    loop {
        if shared.stopped() {
            break;
        }
        if shared.paused() {
            shared.wait_while_paused();
            if shared.stopped() {
                break;
            }
            wake_recognizer.reset();
            // Also reset the sherpa stream so pre-pause audio cannot
            // complete a wake phrase after resume.
            if let (Some(rec), Some(stream)) = (recognizer.as_ref(), wake_stream.as_ref()) {
                rec.reset(stream);
            }
            continue;
        }

        if !capture_started {
            match recorder.arm_standby(request.clone(), shared.tap.clone()) {
                Ok(handle) => {
                    if let Ok(mut slot) = shared.capture.lock() {
                        *slot = Some(handle);
                    }
                    capture_started = true;
                }
                Err(error) => {
                    shared.publish(VoiceActivationSignal::RuntimeStateChanged {
                        activation_generation: generation,
                        phase: match error.code {
                            openless_core::BackendErrorCode::PermissionDenied => {
                                openless_core::VoiceActivationPhase::PermissionDenied
                            }
                            openless_core::BackendErrorCode::Busy => {
                                openless_core::VoiceActivationPhase::MicBusy
                            }
                            _ => openless_core::VoiceActivationPhase::Failed,
                        },
                    });
                    shared.request_stop();
                    break;
                }
            }
        }

        let Some(recognizer_ref) = recognizer.as_ref() else {
            // No wake recognizer (hotkey-linked only): just keep the
            // capture armed so handoff can promote it instantly.
            std::thread::sleep(std::time::Duration::from_millis(20));
            continue;
        };

        let frames = shared.tap.take_live();
        if frames.is_empty() {
            std::thread::sleep(std::time::Duration::from_millis(10));
            continue;
        }
        for pcm in &frames {
            if shared.stopped() || shared.paused() {
                break;
            }
            let samples = pcm16_to_f32(pcm);
            match feed_stream(recognizer_ref, &samples, &mut wake_recognizer, &mut wake_stream) {
                Ok(Some(m)) if m.command == VoiceActivationCommand::Wake => {
                    shared.publish(VoiceActivationSignal::WakeDetected {
                        activation_generation: generation,
                    });
                    wake_recognizer.reset();
                    if let Some(stream) = wake_stream.as_ref() {
                        recognizer_ref.reset(stream);
                    }
                    failures = 0;
                }
                Ok(_) => {
                    failures = 0;
                }
                Err(_) => {
                    failures += 1;
                    if failures >= MAX_CONSECUTIVE_FAILURES {
                        shared.publish(VoiceActivationSignal::RuntimeStateChanged {
                            activation_generation: generation,
                            phase: openless_core::VoiceActivationPhase::Failed,
                        });
                        return;
                    }
                }
            }
        }
        // Finish-phase feeding (after handoff switched the tap). Only
        // when the user enabled finish-phrase detection; otherwise the
        // tap stays unused and dictation ends via timeout/hotkey.
        if shared.config.finish_enabled && shared.tap.is_finish_mode() {
            if finish_recognizer.is_none() {
                if let Ok(config) = VoiceCommandRecognizer::new(&shared.config) {
                    finish_recognizer = Some(config);
                    finish_stream = recognizer_ref.create_stream().ok();
                }
            }
            if let (Some(fr), Some(stream)) = (finish_recognizer.as_mut(), finish_stream.as_ref())
            {
                for pcm in shared.tap.take_finish_live() {
                    let samples = pcm16_to_f32(&pcm);
                    stream.accept_waveform(16_000, &samples);
                    while recognizer_ref.is_ready(stream) {
                        recognizer_ref.decode(stream);
                    }
                    let text = recognizer_ref.get_result(stream);
                    if let Some(m) = fr.observe(&text, VoiceActivationCommand::Finish) {
                        if let Ok(Some(session)) = shared.bound_session.lock().map(|s| *s) {
                            shared.publish(VoiceActivationSignal::FinishDetected {
                                activation_generation: generation,
                                session_id: session,
                            });
                        }
                        finish_recognizer = None;
                        finish_stream = None;
                        break;
                    }
                    if recognizer_ref.is_endpoint(stream) {
                        recognizer_ref.reset(stream);
                    }
                }
            }
        }
    }
}

fn feed_stream(
    recognizer: &LinuxOnlineRecognizer,
    samples: &[f32],
    matcher: &mut VoiceCommandRecognizer,
    stream_holder: &mut Option<crate::local_asr::LinuxOnlineStream>,
) -> Result<Option<VoiceCommandMatch>, VoiceActivationError> {
    if stream_holder.is_none() {
        *stream_holder = Some(
            recognizer
                .create_stream()
                .map_err(|e| VoiceActivationError::Runtime(e.to_string()))?,
        );
    }
    let stream = stream_holder.as_ref().expect("stream just created");
    stream.accept_waveform(16_000, samples);
    while recognizer.is_ready(stream) {
        recognizer.decode(stream);
    }
    let text = recognizer.get_result(stream);
    let matched = matcher.observe(&text, VoiceActivationCommand::Wake);
    if recognizer.is_endpoint(stream) {
        recognizer.reset(stream);
    }
    Ok(matched)
}

/// Pending-capture fallback used when handoff happens without an armed
/// standby capture (e.g. wake recognizer disabled): starts a fresh Linux
/// recording on commit so dictation still works end-to-end.
struct FreshPendingCapture {
    recorder: LinuxCpalRecorder,
}

impl PendingAudioCapture for FreshPendingCapture {
    fn commit(
        self: Box<Self>,
        session_id: SessionId,
        context: Arc<openless_core::DictationContext>,
        consumer: Arc<dyn AudioConsumer>,
        progress: Arc<dyn RecordingProgressSink>,
    ) -> BoxFuture<'static, Result<Box<dyn openless_core::ActiveRecording>, BackendError>> {
        self.recorder.start(session_id, context, consumer, progress)
    }
    fn discard(self: Box<Self>) -> BoxFuture<'static, Result<(), BackendError>> {
        Box::pin(async { Ok(()) })
    }
}

pub struct LinuxVoiceActivationRuntime {
    data_dir: std::path::PathBuf,
    model_store: Option<Arc<openless_core::ModelStore>>,
    preferences: Arc<openless_core::PreferencesStore>,
    recorder: LinuxCpalRecorder,
    backend: LinuxBackendSlot,
    active: Arc<Mutex<Option<Arc<VaShared>>>>,
}

impl LinuxVoiceActivationRuntime {
    pub fn new(
        data_dir: std::path::PathBuf,
        model_store: Option<Arc<openless_core::ModelStore>>,
        preferences: Arc<openless_core::PreferencesStore>,
        backend: LinuxBackendSlot,
    ) -> Self {
        Self {
            data_dir,
            model_store,
            preferences,
            recorder: LinuxCpalRecorder::default(),
            backend,
            active: Arc::new(Mutex::new(None)),
        }
    }
}

impl VoiceActivationRuntime for LinuxVoiceActivationRuntime {
    fn set_capture_paused(&self, _revision: u64, paused: bool) {
        if let Ok(active) = self.active.lock() {
            if let Some(shared) = active.as_ref() {
                shared.set_paused(paused);
            }
        }
    }

    fn configure(
        &self,
        config: VoiceActivationConfig,
        sink: Arc<dyn VoiceActivationSink>,
    ) -> BoxFuture<
        'static,
        Result<Box<dyn VoiceActivationHandle>, VoiceActivationError>,
    > {
        let config = match config.normalized() {
            Ok(c) => c,
            Err(e) => {
                return Box::pin(async move {
                    Err(VoiceActivationError::InvalidConfig(e.to_string()))
                })
            }
        };
        let data_dir = self.data_dir.clone();
        let model_store = self.model_store.clone();
        let preferences = Arc::clone(&self.preferences);
        let recorder = self.recorder.clone();
        let backend = self.backend.clone();
        let active_slot = Arc::clone(&self.active);
        Box::pin(async move {
            let target = LocalAsrTarget::parse(LocalAsrRuntime::SherpaOnnx, VOICE_ACTIVATION_MODEL_ALIAS)
                .map_err(|e| VoiceActivationError::InvalidConfig(e.to_string()))?;
            let Some(model_store) = model_store else {
                return Err(VoiceActivationError::ModelMissing);
            };
            if !model_store
                .is_installed(&target)
                .map_err(|e| VoiceActivationError::Runtime(e.to_string()))?
            {
                return Err(VoiceActivationError::ModelMissing);
            }
            let model_dir = model_store
                .runtime_model_dir(&target)
                .map_err(|e| VoiceActivationError::Runtime(e.to_string()))?;

            let prefs = preferences.get();
            let request = CaptureStartRequest {
                press_id: 0,
                pressed_at: Instant::now(),
                microphone_device_name: config.microphone_device_name.clone(),
                low_latency: true,
                pre_roll_ms: 2_000,
                audio_processing: openless_core::AudioProcessingConfig {
                    enhancement_enabled: prefs.audio_enhancement_enabled,
                    echo_cancellation_enabled: prefs.echo_cancellation_enabled,
                    dsp: prefs.audio_dsp,
                },
            };

            let recognizer = if config.wake_enabled || config.finish_enabled {
                Some(
                    LinuxOnlineRecognizer::create(data_dir, model_dir)
                        .await
                        .map_err(|e| VoiceActivationError::Runtime(e.to_string()))?,
                )
            } else {
                None
            };
            let wake_recognizer = VoiceCommandRecognizer::new(&config)
                .map_err(|e| VoiceActivationError::InvalidConfig(e.to_string()))?;

            let shared = Arc::new(VaShared {
                config: config.clone(),
                backend,
                sink: Arc::clone(&sink),
                bound_session: Mutex::new(None),
                control: Mutex::new(VaControl::default()),
                control_cv: Condvar::new(),
                tap: StandbyTap::default(),
                capture: Mutex::new(None),
                worker: Mutex::new(None),
            });
            if let Ok(mut slot) = active_slot.lock() {
                *slot = Some(Arc::clone(&shared));
            }

            let worker_shared = Arc::clone(&shared);
            let worker_recorder = recorder.clone();
            let worker_request = request.clone();
            let handle = std::thread::Builder::new()
                .name("openless-linux-voice-activation".into())
                .spawn(move || {
                    run_worker(
                        worker_shared,
                        recognizer,
                        wake_recognizer,
                        worker_recorder,
                        worker_request,
                    )
                })
                .map_err(|e| VoiceActivationError::Runtime(e.to_string()))?;
            if let Ok(mut slot) = shared.worker.lock() {
                *slot = Some(handle);
            }

            let _ = sink.publish(VoiceActivationSignal::RuntimeStateChanged {
                activation_generation: config.activation_generation,
                phase: openless_core::VoiceActivationPhase::ListeningForWake,
            });

            Ok(Box::new(LinuxVoiceActivationHandle {
                shared,
                recorder,
            }) as Box<dyn VoiceActivationHandle>)
        })
    }
}

struct LinuxVoiceActivationHandle {
    shared: Arc<VaShared>,
    recorder: LinuxCpalRecorder,
}

impl VoiceActivationHandle for LinuxVoiceActivationHandle {
    fn bind_dictation_session(&self, session_id: SessionId) {
        if let Ok(mut slot) = self.shared.bound_session.lock() {
            *slot = Some(session_id);
        }
    }

    fn handoff_to_dictation(
        &self,
        _request: VoiceDictationHandoffRequest,
    ) -> BoxFuture<'static, Result<VoiceDictationHandoff, VoiceActivationError>> {
        let pending = {
            let mut slot = self.shared.capture.lock().expect("va capture poisoned");
            slot.take().map(|handle| handle.into_pending())
        };
        let capture: Box<dyn PendingAudioCapture> = match pending {
            Some(p) => p,
            None => Box::new(FreshPendingCapture {
                recorder: self.recorder.clone(),
            }),
        };
        self.shared.tap.set_finish_mode(true);
        self.shared.tap.take_finish_live();
        Box::pin(async move { Ok(VoiceDictationHandoff { capture }) })
    }

    fn stop(
        &self,
        _reason: openless_core::VoiceActivationStopReason,
    ) -> BoxFuture<'static, Result<(), VoiceActivationError>> {
        self.shared.request_stop();
        self.shared.tap.set_finish_mode(false);
        let shared = Arc::clone(&self.shared);
        // Joining the worker (and discarding the standby capture) blocks;
        // do it off the async runtime so backend stop/teardown cannot
        // deadlock when `stop` is awaited from a runtime thread. The
        // worker thread itself never touches tokio.
        Box::pin(async move {
            let _ = tokio::task::spawn_blocking(move || {
                if let Ok(mut worker) = shared.worker.lock() {
                    if let Some(handle) = worker.take() {
                        let _ = handle.join();
                    }
                }
                if let Ok(mut capture) = shared.capture.lock() {
                    if let Some(handle) = capture.take() {
                        // Drop signals the capture threads to stop.
                        drop(handle);
                    }
                }
            })
            .await;
            Ok(())
        })
    }
}
