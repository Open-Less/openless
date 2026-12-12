//! OS-native watching of tray microphone device changes (issue #470).
//!
//! Purpose: replace the "poll `list_input_devices()` every 10s" idle wakeup with
//! platform-native device-change notifications — zero wakeups while idle, with the OS
//! callback triggering a refresh in real time on device plug/unplug or default-device switch.
//!
//! Platform split:
//! - macOS: CoreAudio `AudioObjectAddPropertyListener` on `kAudioHardwarePropertyDevices`,
//!   with a dedicated thread running a resident `CFRunLoop`.
//! - Windows / Linux: returns `false` for now; `lib.rs`'s 60s slow polling fallback covers
//!   them. (Native Windows `IMMNotificationClient` notifications are left for later; they
//!   need a Windows dev machine to verify.)
//!
//! Contract shared by all three platforms: `spawn_native_watcher(app, on_change)`.
//! `on_change` is the debounce closure provided by `lib.rs` (it internally reuses
//! `microphone_device_signature()` so it only refreshes+emits on real changes). The callback
//! does nothing but call `on_change`. Registration failure always returns `false` (warn
//! only, no panic) and the fallback polling takes over, guaranteeing devices are always
//! detected on all three platforms.

use tauri::AppHandle;

/// Registers the OS-native device-change watcher. Returns `true` on success, `false` when
/// the platform is unsupported or registration fails.
///
/// `on_change` is invoked on the OS callback thread (possibly concurrent/duplicated); its
/// internals handle debouncing and thread dispatch.

pub(crate) fn spawn_native_watcher<F>(_app: AppHandle, on_change: F) -> bool
where
    F: Fn() + Send + Sync + 'static,
{
    macos::spawn(on_change)
}

// ===================================================================================
// macOS — CoreAudio AudioObjectAddPropertyListener
// ===================================================================================

mod macos {
    use coreaudio_sys::{
        kAudioHardwarePropertyDefaultInputDevice, kAudioHardwarePropertyDevices,
        kAudioObjectPropertyElementMain, kAudioObjectPropertyScopeGlobal,
        kAudioObjectSystemObject, AudioObjectAddPropertyListener, AudioObjectID,
        AudioObjectPropertyAddress, AudioObjectRemovePropertyListener, OSStatus, UInt32,
    };
    use std::ffi::c_void;
    use std::sync::atomic::Ordering;
    use std::sync::Arc;

    use super::super::{wait_tray_microphone_stop, TRAY_MICROPHONE_WATCHER_STOPPING};

    /// Heap-allocated callback wrapper passed to CoreAudio via `Arc::as_ptr`.
    struct ListenerWrapper(Box<dyn Fn() + Send + Sync>);

    /// CoreAudio property-listener callback shim.
    /// Catches unwinds so a Rust panic can never cross the C FFI boundary.
    unsafe extern "C" fn listener_shim(
        _object: AudioObjectID,
        _num_addresses: UInt32,
        _addresses: *const AudioObjectPropertyAddress,
        user_data: *mut c_void,
    ) -> OSStatus {
        if user_data.is_null() || TRAY_MICROPHONE_WATCHER_STOPPING.load(Ordering::Acquire) {
            return 0;
        }
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let wrapper = &*(user_data as *const ListenerWrapper);
            (wrapper.0)();
        }));
        0
    }

    /// Registers CoreAudio listeners for both device-list and default-input changes,
    /// then parks at 0 Hz until application exit.
    pub(super) fn spawn<F>(on_change: F) -> bool
    where
        F: Fn() + Send + Sync + 'static,
    {
        let (tx, rx) = std::sync::mpsc::channel::<bool>();
        let spawn_result = std::thread::Builder::new()
            .name("openless-mic-coreaudio".into())
            .spawn(move || {
                let wrapper = Arc::new(ListenerWrapper(Box::new(on_change)));
                let user_data = Arc::as_ptr(&wrapper) as *mut c_void;
                let devices_address = AudioObjectPropertyAddress {
                    mSelector: kAudioHardwarePropertyDevices,
                    mScope: kAudioObjectPropertyScopeGlobal,
                    mElement: kAudioObjectPropertyElementMain,
                };
                let default_input_address = AudioObjectPropertyAddress {
                    mSelector: kAudioHardwarePropertyDefaultInputDevice,
                    mScope: kAudioObjectPropertyScopeGlobal,
                    mElement: kAudioObjectPropertyElementMain,
                };

                let devices_status: OSStatus = unsafe {
                    AudioObjectAddPropertyListener(
                        kAudioObjectSystemObject as AudioObjectID,
                        &devices_address as *const _,
                        Some(listener_shim),
                        user_data,
                    )
                };
                if devices_status != 0 {
                    log::warn!(
                        "[device_watch] AudioObjectAddPropertyListener(Devices) failed: OSStatus={devices_status}"
                    );
                    let _ = tx.send(false);
                    return;
                }
                let default_input_registered = unsafe {
                    AudioObjectAddPropertyListener(
                        kAudioObjectSystemObject as AudioObjectID,
                        &default_input_address as *const _,
                        Some(listener_shim),
                        user_data,
                    )
                } == 0;
                if !default_input_registered {
                    log::warn!(
                        "[device_watch] AudioObjectAddPropertyListener(DefaultInputDevice) failed"
                    );
                }
                let _ = tx.send(true);

                // CoreAudio delivers callbacks on its own internal HAL dispatch thread;
                // park at true 0 Hz until shutdown signals the condvar.
                wait_tray_microphone_stop(None);

                if default_input_registered {
                    let remove_default: OSStatus = unsafe {
                        AudioObjectRemovePropertyListener(
                            kAudioObjectSystemObject as AudioObjectID,
                            &default_input_address as *const _,
                            Some(listener_shim),
                            user_data,
                        )
                    };
                    if remove_default != 0 {
                        log::warn!(
                            "[device_watch] AudioObjectRemovePropertyListener(DefaultInputDevice) failed: OSStatus={remove_default}"
                        );
                    }
                }
                let remove_status: OSStatus = unsafe {
                    AudioObjectRemovePropertyListener(
                        kAudioObjectSystemObject as AudioObjectID,
                        &devices_address as *const _,
                        Some(listener_shim),
                        user_data,
                    )
                };
                if remove_status != 0 {
                    log::warn!(
                        "[device_watch] AudioObjectRemovePropertyListener(Devices) failed: OSStatus={remove_status}"
                    );
                }
                // Keep wrapper alive until all listeners are removed.
                drop(wrapper);
            });

        if let Err(err) = spawn_result {
            log::warn!("[device_watch] spawn CoreAudio watcher thread failed: {err}");
            return false;
        }

        rx.recv().unwrap_or(false)
    }
}
