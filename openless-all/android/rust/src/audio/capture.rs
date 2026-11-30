//! Actual Android AudioRecord path, extracted from recorder/android_capture.rs.
//! No Activity, Coordinator, Tauri, fake PCM or playback capture.
use super::{
    open_failure_cleanup, permission, platform, CaptureOwnership, CleanupState, PcmDeadline,
};
use jni::{
    objects::{GlobalRef, JValue},
    JavaVM,
};
use openless_core::{AudioDspConfig, BackendError};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex, OnceLock,
};

static OWNER: OnceLock<Arc<AtomicBool>> = OnceLock::new();
pub(super) const RATE: u32 = 48_000;
pub(super) const SAMPLES: usize = 960;
pub(super) struct OpenFailure {
    pub(super) error: BackendError,
    pub(super) cleanup: Option<Result<(), BackendError>>,
}

pub(super) struct Record {
    vm: JavaVM,
    recorder: GlobalRef,
    effects: Vec<GlobalRef>,
    owner: CaptureOwnership,
    cleanup: CleanupState,
    setup_cleanup_error: Option<BackendError>,
}
impl Record {
    pub(super) fn open(
        config: AudioDspConfig,
        authorize: impl Fn() -> Result<(), BackendError>,
        stop: &AtomicBool,
    ) -> Result<Self, OpenFailure> {
        let gate = Arc::clone(OWNER.get_or_init(|| Arc::new(AtomicBool::new(false))));
        let mut owner = CaptureOwnership::acquire(gate).map_err(|error| OpenFailure {
            error,
            cleanup: None,
        })?;
        let cleanup: CleanupState = Arc::new(Mutex::new(None));
        let acquired = AtomicBool::new(false);
        let mut authorization_failure = None;
        crate::context::with(|env, app, _| {
            let perm = env
                .new_string("android.permission.RECORD_AUDIO")
                .map_err(|_| "audio permission check failed")?;
            let grant = env
                .call_method(
                    app,
                    "checkSelfPermission",
                    "(Ljava/lang/String;)I",
                    &[JValue::Object(perm.as_ref())],
                )
                .and_then(|v| v.i())
                .map_err(|_| "audio permission check failed")?;
            if grant != 0 {
                return Err("record_audio_permission_denied".into());
            }
            let requested = [
                config.android_aec_enabled,
                config.android_noise_suppression_enabled,
                config.android_agc_enabled,
            ];
            let minimum = env
                .call_static_method(
                    "android/media/AudioRecord",
                    "getMinBufferSize",
                    "(III)I",
                    &[JValue::Int(RATE as i32), JValue::Int(16), JValue::Int(2)],
                )
                .and_then(|v| v.i())
                .map_err(|_| "AudioRecord minimum buffer unavailable")?;
            if minimum <= 0 {
                return Err("AudioRecord minimum buffer unavailable".into());
            }
            let vm = env.get_java_vm().map_err(|_| "audio JVM unavailable")?;
            if stop.load(Ordering::Acquire) {
                return Err("capture canceled before AudioRecord construction".into());
            }
            // Invoking the SDK constructor may allocate native state even if
            // it later throws and yields no JObject. From this exact point a
            // failed/unknown cleanup is a typed quarantine, never unopened.
            owner.resources_acquired();
            acquired.store(true, Ordering::Release);
            let object = env
                .new_object(
                    "android/media/AudioRecord",
                    "(IIIII)V",
                    &[
                        JValue::Int(if requested[0] { 7 } else { 6 }),
                        JValue::Int(RATE as i32),
                        JValue::Int(16),
                        JValue::Int(2),
                        JValue::Int(minimum.max((SAMPLES * 4) as i32)),
                    ],
                )
                .map_err(|_| "AudioRecord construction failed")?;
            // Establish release ownership before any fallible post-construction JNI.
            let recorder = match env.new_global_ref(&object) {
                Ok(reference) => reference,
                Err(_) => {
                    // JNI forbids ordinary calls with a pending exception.
                    // Preserve the failure result, clear only for owned cleanup.
                    let _ = env.exception_clear();
                    let result = env
                        .call_method(&object, "release", "()V", &[])
                        .map(|_| ())
                        .map_err(|_| platform("AudioRecord partial cleanup was not confirmed"));
                    let _ = env.exception_clear();
                    owner.cleanup_confirmed(result.is_ok());
                    if let Ok(mut status) = cleanup.lock() {
                        *status = Some(result);
                    } else {
                        owner.cleanup_confirmed(false);
                    }
                    return Err("audio global reference unavailable".into());
                }
            };
            let mut record = Self {
                vm,
                recorder,
                effects: Vec::new(),
                owner,
                cleanup: Arc::clone(&cleanup),
                setup_cleanup_error: None,
            };
            if env
                .call_method(&object, "getState", "()I", &[])
                .and_then(|v| v.i())
                .map_err(|_| "AudioRecord state unavailable")?
                != 1
            {
                return Err("AudioRecord initialization failed".into());
            }
            let session = env
                .call_method(&object, "getAudioSessionId", "()I", &[])
                .and_then(|v| v.i())
                .map_err(|_| "AudioRecord session unavailable")?;
            for (class, enabled) in [
                "android/media/audiofx/AcousticEchoCanceler",
                "android/media/audiofx/NoiseSuppressor",
                "android/media/audiofx/AutomaticGainControl",
            ]
            .into_iter()
            .zip(requested)
            {
                let available = env
                    .call_static_method(class, "isAvailable", "()Z", &[])
                    .and_then(|v| v.z());
                if available.is_err() {
                    let _ = env.exception_clear();
                }
                if !available.unwrap_or(false) {
                    if enabled {
                        return Err("requested Android audio effect unavailable".into());
                    }
                    continue;
                }
                let signature = format!("(I)L{class};");
                let effect = env
                    .call_static_method(class, "create", &signature, &[JValue::Int(session)])
                    .and_then(|v| v.l())
                    .map_err(|_| "Android audio effect construction failed")?;
                if effect.is_null() {
                    if enabled {
                        return Err("requested Android audio effect unavailable".into());
                    } else {
                        continue;
                    }
                }
                let owned_effect = match env.new_global_ref(&effect) {
                    Ok(reference) => reference,
                    Err(_) => {
                        let _ = env.exception_clear();
                        if env.call_method(&effect, "release", "()V", &[]).is_err() {
                            record.setup_cleanup_error =
                                Some(platform("Android effect partial cleanup was not confirmed"));
                        }
                        let _ = env.exception_clear();
                        return Err("audio effect global reference failed".into());
                    }
                };
                record.effects.push(owned_effect);
                let code = env
                    .call_method(
                        &effect,
                        "setEnabled",
                        "(Z)I",
                        &[JValue::Bool(u8::from(enabled))],
                    )
                    .and_then(|v| v.i())
                    .map_err(|_| "audio effect setting failed")?;
                let actual = env
                    .call_method(&effect, "getEnabled", "()Z", &[])
                    .and_then(|v| v.z())
                    .map_err(|_| "audio effect status failed")?;
                if code != 0 || actual != enabled {
                    return Err("Android audio effect rejected setting".into());
                }
            }
            // AEC/effect/JNI construction can take time. Recheck the actual
            // user/foreground authorization immediately before native start,
            // not merely before asynchronous initialization began.
            if stop.load(Ordering::Acquire) {
                return Err("capture canceled during AudioRecord setup".into());
            }
            if let Err(error) = authorize() {
                authorization_failure = Some(error);
                return Err("recording authorization was revoked during setup".into());
            }
            let grant = env
                .call_method(
                    app,
                    "checkSelfPermission",
                    "(Ljava/lang/String;)I",
                    &[JValue::Object(perm.as_ref())],
                )
                .and_then(|v| v.i())
                .map_err(|_| "audio permission recheck failed")?;
            if grant != 0 {
                return Err("record_audio_permission_denied".into());
            }
            env.call_method(&object, "startRecording", "()V", &[])
                .map_err(|_| "AudioRecord start failed")?;
            if env
                .call_method(&object, "getRecordingState", "()I", &[])
                .and_then(|v| v.i())
                .map_err(|_| "AudioRecord recording status failed")?
                != 3
            {
                return Err("AudioRecord failed to enter recording state".into());
            }
            Ok(record)
        })
        .map_err(|message| {
            let error = authorization_failure.unwrap_or_else(|| {
                if message == "record_audio_permission_denied" {
                    permission()
                } else {
                    platform(message)
                }
            });
            let outcome = open_failure_cleanup(acquired.load(Ordering::Acquire), &cleanup);
            OpenFailure {
                error,
                cleanup: outcome,
            }
        })
    }

    pub(super) fn cleanup_state(&self) -> CleanupState {
        Arc::clone(&self.cleanup)
    }

    pub(super) fn pump(
        &self,
        stop: &AtomicBool,
        mut consume: impl FnMut(&[f32]) -> Result<(), BackendError>,
    ) -> Result<(), BackendError> {
        let mut env = self
            .vm
            .attach_current_thread()
            .map_err(|_| platform("attach audio thread failed"))?;
        if env
            .call_static_method(
                "android/os/Process",
                "setThreadPriority",
                "(I)V",
                &[JValue::Int(-16)],
            )
            .is_err()
        {
            let _ = env.exception_clear();
        }
        let array = env
            .new_short_array(SAMPLES as i32)
            .map_err(|_| platform("audio buffer allocation failed"))?;
        let mut integers = [0i16; SAMPLES];
        let mut samples = [0f32; SAMPLES];
        let mut deadline = PcmDeadline::new(std::time::Instant::now());
        while !stop.load(Ordering::Acquire) {
            // READ_NON_BLOCKING=1, channel mono=16, ENCODING_PCM_16BIT=2.
            let count = env
                .call_method(
                    self.recorder.as_obj(),
                    "read",
                    "([SIII)I",
                    &[
                        JValue::Object(array.as_ref()),
                        JValue::Int(0),
                        JValue::Int(SAMPLES as i32),
                        JValue::Int(1),
                    ],
                )
                .and_then(|v| v.i());
            if stop.load(Ordering::Acquire) {
                break;
            }
            let count = match count {
                Ok(value) if value >= 0 && value <= SAMPLES as i32 => value as usize,
                _ => {
                    let _ = env.exception_clear();
                    return Err(platform("AudioRecord read failed"));
                }
            };
            if count == 0 {
                if deadline.expired(std::time::Instant::now()) {
                    return Err(platform("Android microphone stopped producing PCM"));
                }
                std::thread::sleep(std::time::Duration::from_millis(2));
                continue;
            }
            deadline.note(std::time::Instant::now());
            env.get_short_array_region(&array, 0, &mut integers[..count])
                .map_err(|_| platform("audio sample copy failed"))?;
            if stop.load(Ordering::Acquire) {
                break;
            }
            for (sample, integer) in samples[..count].iter_mut().zip(&integers[..count]) {
                *sample = f32::from(*integer) / 32768.0;
            }
            consume(&samples[..count])?;
        }
        Ok(())
    }
}
impl Drop for Record {
    fn drop(&mut self) {
        // Preserve a previous partial-setup failure even if the remaining
        // resource releases succeed. SDK success is not a physical-OEM proof.
        let mut error = self.setup_cleanup_error.take();
        if let Ok(mut env) = self.vm.attach_current_thread() {
            // An earlier setup/read operation may have left an exception.
            // Clear it only to perform owned cleanup, never to report success.
            let _ = env.exception_clear();
            let _ = env.call_method(self.recorder.as_obj(), "stop", "()V", &[]);
            let _ = env.exception_clear();
            for effect in &self.effects {
                if env
                    .call_method(effect.as_obj(), "release", "()V", &[])
                    .is_err()
                {
                    error.get_or_insert_with(|| {
                        platform("Android audio effect release was not confirmed")
                    });
                }
                let _ = env.exception_clear();
            }
            if env
                .call_method(self.recorder.as_obj(), "release", "()V", &[])
                .is_err()
            {
                error.get_or_insert_with(|| platform("AudioRecord release was not confirmed"));
            }
            let _ = env.exception_clear();
        } else {
            error.get_or_insert_with(|| platform("JVM unavailable during microphone release"));
        }
        let outcome = error.map_or(Ok(()), Err);
        // Quarantined means the process-wide gate deliberately stays held even
        // after this Rust object is gone. No new capture may overlap unknown SDK
        // resources, and the host receives Err rather than a demote permission.
        self.owner.cleanup_confirmed(outcome.is_ok());
        if let Ok(mut status) = self.cleanup.lock() {
            *status = Some(outcome);
        } else {
            self.owner.cleanup_confirmed(false);
        }
    }
}
