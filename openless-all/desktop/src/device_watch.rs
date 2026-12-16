use openless_core::{BackendEventKind, OpenLessBackend};
use parking_lot::Mutex;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::Duration;

static STOPPING: AtomicBool = AtomicBool::new(false);
static STARTED: AtomicBool = AtomicBool::new(false);

type Signature = Vec<(String, bool)>;

fn device_signature() -> Option<Signature> {
    match crate::recorder::list_input_devices() {
        Ok(devices) => Some(devices.into_iter().map(|d| (d.name, d.is_default)).collect()),
        Err(err) => {
            log::warn!("[device_watch] list input devices failed: {err}");
            None
        }
    }
}

fn check_and_publish(core: &Arc<OpenLessBackend>, last: &Mutex<Option<Signature>>, initial: bool) {
    let Some(signature) = device_signature() else {
        return;
    };
    let changed = {
        let mut guard = last.lock();
        let prev = guard.as_ref();
        let diff = prev != Some(&signature);
        if diff {
            let had_prev = prev.is_some();
            *guard = Some(signature);
            !initial && had_prev
        } else {
            false
        }
    };
    if changed {
        core.event_publisher()
            .publish(None, BackendEventKind::MicrophoneDevicesChanged);
    }
}

pub fn start(core: Arc<OpenLessBackend>) {
    if STARTED.swap(true, Ordering::AcqRel) {
        return;
    }
    STOPPING.store(false, Ordering::Release);
    let last: Arc<Mutex<Option<Signature>>> = Arc::new(Mutex::new(None));

    #[cfg(target_os = "macos")]
    {
        let core_cb = Arc::clone(&core);
        let last_cb = Arc::clone(&last);
        let in_flight = Arc::new(AtomicBool::new(false));
        let on_change = move || {
            if STOPPING.load(Ordering::Acquire) || in_flight.swap(true, Ordering::AcqRel) {
                return;
            }
            let core_inner = Arc::clone(&core_cb);
            let last_inner = Arc::clone(&last_cb);
            let flag = Arc::clone(&in_flight);
            if std::thread::Builder::new()
                .name("openless-mic-refresh".into())
                .spawn(move || {
                    check_and_publish(&core_inner, &last_inner, false);
                    flag.store(false, Ordering::Release);
                })
                .is_err()
            {
                in_flight.store(false, Ordering::Release);
            }
        };
        macos::spawn(on_change);
    }

    let _ = std::thread::Builder::new()
        .name("openless-mic-poll".into())
        .spawn(move || {
            check_and_publish(&core, &last, true);
            while !STOPPING.load(Ordering::Acquire) {
                for _ in 0..60 {
                    if STOPPING.load(Ordering::Acquire) {
                        return;
                    }
                    std::thread::sleep(Duration::from_secs(1));
                }
                if STOPPING.load(Ordering::Acquire) {
                    break;
                }
                check_and_publish(&core, &last, false);
            }
        });
}

pub fn stop() {
    STOPPING.store(true, Ordering::Release);
    STARTED.store(false, Ordering::Release);
}

#[cfg(target_os = "macos")]
mod macos {
    use super::STOPPING;
    use core_foundation::runloop::{CFRunLoop, CFRunLoopRunResult, kCFRunLoopDefaultMode};
    use coreaudio_sys::{
        AudioObjectAddPropertyListener, AudioObjectID, AudioObjectPropertyAddress,
        AudioObjectRemovePropertyListener, OSStatus, UInt32,
        kAudioHardwarePropertyDefaultInputDevice, kAudioHardwarePropertyDevices,
        kAudioObjectPropertyElementMain, kAudioObjectPropertyScopeGlobal, kAudioObjectSystemObject,
    };
    use std::ffi::c_void;
    use std::sync::atomic::Ordering;
    use std::time::Duration;

    struct ListenerWrapper(Box<dyn Fn() + Send + Sync>);

    unsafe extern "C" fn listener_shim(
        _object: AudioObjectID,
        _num_addresses: UInt32,
        _addresses: *const AudioObjectPropertyAddress,
        user_data: *mut c_void,
    ) -> OSStatus {
        // SAFETY: `user_data` points to `wrapper` on the listener thread's stack, which remains
        // alive until both CoreAudio listeners are removed before the thread exits.
        let wrapper = unsafe { &*(user_data as *const ListenerWrapper) };
        (wrapper.0)();
        0
    }

    pub(super) fn spawn<F>(on_change: F)
    where
        F: Fn() + Send + Sync + 'static,
    {
        let _ = std::thread::Builder::new()
            .name("openless-mic-coreaudio".into())
            .spawn(move || {
                let wrapper = ListenerWrapper(Box::new(on_change));
                let addresses = [
                    AudioObjectPropertyAddress {
                        mSelector: kAudioHardwarePropertyDevices,
                        mScope: kAudioObjectPropertyScopeGlobal,
                        mElement: kAudioObjectPropertyElementMain,
                    },
                    AudioObjectPropertyAddress {
                        mSelector: kAudioHardwarePropertyDefaultInputDevice,
                        mScope: kAudioObjectPropertyScopeGlobal,
                        mElement: kAudioObjectPropertyElementMain,
                    },
                ];
                let mut registered = [false; 2];
                for (slot, addr) in registered.iter_mut().zip(addresses.iter()) {
                    // SAFETY: `kAudioObjectSystemObject` is the system audio object, `addr` and
                    // `wrapper` live on this thread's stack for the entire listener lifetime.
                    let status = unsafe {
                        AudioObjectAddPropertyListener(
                            kAudioObjectSystemObject as AudioObjectID,
                            addr as *const _,
                            Some(listener_shim),
                            &wrapper as *const _ as *mut c_void,
                        )
                    };
                    if status == 0 {
                        *slot = true;
                    } else {
                        log::warn!(
                            "[device_watch] AudioObjectAddPropertyListener failed: OSStatus={status}"
                        );
                    }
                }
                if !registered.iter().any(|ok| *ok) {
                    return;
                }
                while !STOPPING.load(Ordering::Acquire) {
                    // SAFETY: `kCFRunLoopDefaultMode` is a static CoreFoundation mode constant.
                    let mode = unsafe { kCFRunLoopDefaultMode };
                    let result = CFRunLoop::run_in_mode(mode, Duration::from_secs(1), false);
                    if matches!(result, CFRunLoopRunResult::Finished) {
                        std::thread::sleep(Duration::from_millis(200));
                    }
                }
                for (ok, addr) in registered.iter().zip(addresses.iter()) {
                    if *ok {
                        // SAFETY: matches the exact `(object, addr, shim, user_data)` tuple
                        // passed to `AudioObjectAddPropertyListener` above while `wrapper` is live.
                        let _ = unsafe {
                            AudioObjectRemovePropertyListener(
                                kAudioObjectSystemObject as AudioObjectID,
                                addr as *const _,
                                Some(listener_shim),
                                &wrapper as *const _ as *mut c_void,
                            )
                        };
                    }
                }
                let _ = &wrapper;
            });
    }
}
