//! OS-native audio device-change watcher (CoreAudio listener on macOS).

use tauri::AppHandle;

/// Registers the CoreAudio device-change watcher, invoking `on_change` on updates.
#[cfg(target_os = "macos")]
pub(crate) fn spawn_native_watcher<F>(_app: AppHandle, on_change: F) -> bool
where
    F: Fn() + Send + Sync + 'static,
{
    macos::spawn(on_change)
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn spawn_native_watcher<F>(_app: AppHandle, _on_change: F) -> bool
where
    F: Fn() + Send + Sync + 'static,
{
    false
}

#[cfg(target_os = "macos")]
mod macos {
    use coreaudio_sys::{
        kAudioHardwarePropertyDevices, kAudioObjectPropertyElementMain,
        kAudioObjectPropertyScopeGlobal, kAudioObjectSystemObject, AudioObjectAddPropertyListener,
        AudioObjectID, AudioObjectPropertyAddress, AudioObjectRemovePropertyListener, OSStatus,
        UInt32,
    };
    use std::ffi::c_void;
    use std::sync::atomic::Ordering;
    use std::time::Duration;

    use core_foundation::runloop::{kCFRunLoopDefaultMode, CFRunLoop, CFRunLoopRunResult};

    use super::super::TRAY_MICROPHONE_WATCHER_STOPPING;

    /// Heap-boxed closure wrapper passed as `user_data` to CoreAudio.
    struct ListenerWrapper(Box<dyn Fn() + Send + Sync>);

    /// CoreAudio listener shim; `user_data` must be a live `*const ListenerWrapper`.
    unsafe extern "C" fn listener_shim(
        _object: AudioObjectID,
        _num_addresses: UInt32,
        _addresses: *const AudioObjectPropertyAddress,
        user_data: *mut c_void,
    ) -> OSStatus {
        // SAFETY: `user_data` is a live `&ListenerWrapper` owned by the resident watcher thread.
        let wrapper = &*(user_data as *const ListenerWrapper);
        (wrapper.0)();
        0
    }

    pub(super) fn spawn<F>(on_change: F) -> bool
    where
        F: Fn() + Send + Sync + 'static,
    {
        let (tx, rx) = std::sync::mpsc::channel::<bool>();
        let spawn_result = std::thread::Builder::new()
            .name("openless-mic-coreaudio".into())
            .spawn(move || {
                let wrapper = ListenerWrapper(Box::new(on_change));
                let address = AudioObjectPropertyAddress {
                    mSelector: kAudioHardwarePropertyDevices,
                    mScope: kAudioObjectPropertyScopeGlobal,
                    mElement: kAudioObjectPropertyElementMain,
                };

                // SAFETY: `address` and `&wrapper` stay valid on this thread until the listener is removed.
                let status: OSStatus = unsafe {
                    AudioObjectAddPropertyListener(
                        kAudioObjectSystemObject as AudioObjectID,
                        &address as *const _,
                        Some(listener_shim),
                        &wrapper as *const _ as *mut c_void,
                    )
                };

                if status != 0 {
                    log::warn!(
                        "[device_watch] AudioObjectAddPropertyListener failed: OSStatus={status}"
                    );
                    let _ = tx.send(false);
                    return;
                }
                let _ = tx.send(true);

                while !TRAY_MICROPHONE_WATCHER_STOPPING.load(Ordering::Relaxed) {
                    // SAFETY: kCFRunLoopDefaultMode is a 'static constant string provided
                    // by CoreFoundation.
                    let mode = unsafe { kCFRunLoopDefaultMode };
                    let result = CFRunLoop::run_in_mode(mode, Duration::from_secs(1), false);
                    if matches!(result, CFRunLoopRunResult::Finished) {
                        std::thread::sleep(Duration::from_millis(200));
                    }
                }

                // SAFETY: unregisters the matching listener tuple while `wrapper` is still alive.
                let remove_status: OSStatus = unsafe {
                    AudioObjectRemovePropertyListener(
                        kAudioObjectSystemObject as AudioObjectID,
                        &address as *const _,
                        Some(listener_shim),
                        &wrapper as *const _ as *mut c_void,
                    )
                };
                if remove_status != 0 {
                    log::warn!(
                        "[device_watch] AudioObjectRemovePropertyListener failed: OSStatus={remove_status}"
                    );
                }
                let _ = &wrapper;
            });

        if let Err(err) = spawn_result {
            log::warn!("[device_watch] spawn CoreAudio watcher thread failed: {err}");
            return false;
        }

        rx.recv().unwrap_or(false)
    }
}
