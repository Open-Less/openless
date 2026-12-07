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

/// Non-macOS (Windows / Linux): no locally verified native path yet; returns `false` and
/// relies entirely on `lib.rs`'s 60s slow polling fallback. Native Windows
/// `IMMNotificationClient` is left for later (needs a Windows dev machine to verify).
pub(crate) fn spawn_native_watcher<F>(_app: AppHandle, _on_change: F) -> bool
where
    F: Fn() + Send + Sync + 'static,
{
    false
}

// ===================================================================================
// macOS — CoreAudio AudioObjectAddPropertyListener
// ===================================================================================
