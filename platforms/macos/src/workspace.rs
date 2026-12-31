//! Native `NSWorkspace` URL/reveal execution and macOS settings-pane URL mapping.
use openless_core::SettingsPane;
use std::ffi::CString;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

unsafe extern "C" {
    fn openless_macos_workspace_open_url(url: *const std::os::raw::c_char) -> i32;
    fn openless_macos_workspace_reveal_path(path: *const std::os::raw::c_char) -> i32;
}

/// Modern macOS settings deep link for a pane. `scopes_available` selects the
/// macOS 27.3 per-target Accessibility pane (`Privacy_AccessibilityApps`) for
/// `Accessibility`. Screen recording is intentionally never a target.
pub fn settings_pane_url(pane: SettingsPane, scopes_available: bool) -> &'static str {
    match pane {
        SettingsPane::Microphone => {
            "x-apple.systempreferences:com.apple.settings.PrivacySecurity.extension?Privacy_Microphone"
        }
        SettingsPane::Accessibility if scopes_available => {
            "x-apple.systempreferences:com.apple.settings.PrivacySecurity.extension?Privacy_AccessibilityApps"
        }
        SettingsPane::Accessibility => {
            "x-apple.systempreferences:com.apple.settings.PrivacySecurity.extension?Privacy_Accessibility"
        }
        SettingsPane::InputMonitoring => {
            "x-apple.systempreferences:com.apple.settings.PrivacySecurity.extension?Privacy_ListenEvent"
        }
        SettingsPane::Speech => {
            "x-apple.systempreferences:com.apple.settings.PrivacySecurity.extension?Privacy_SpeechRecognition"
        }
        SettingsPane::Shortcuts => "x-apple.systempreferences:com.apple.Keyboard-Settings.extension",
        SettingsPane::LoginItems => {
            "x-apple.systempreferences:com.apple.settings.LoginItems-Settings.extension"
        }
        SettingsPane::Privacy => {
            "x-apple.systempreferences:com.apple.settings.PrivacySecurity.extension?Privacy"
        }
    }
}

/// Older `com.apple.preference.*` fallback URL when a modern deep link fails to open.
pub fn settings_pane_fallback_url(pane: SettingsPane) -> Option<&'static str> {
    match pane {
        SettingsPane::Microphone => Some("x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone"),
        SettingsPane::Accessibility => Some("x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility"),
        SettingsPane::InputMonitoring => Some("x-apple.systempreferences:com.apple.preference.security?Privacy_ListenEvent"),
        SettingsPane::Speech => Some("x-apple.systempreferences:com.apple.preference.security?Privacy_SpeechRecognition"),
        SettingsPane::Shortcuts => Some("x-apple.systempreferences:com.apple.preference.keyboard"),
        SettingsPane::LoginItems => Some("x-apple.systempreferences:com.apple.preference.users"),
        SettingsPane::Privacy => Some("x-apple.systempreferences:com.apple.preference.security?Privacy"),
    }
}

/// Opens a settings pane via `NSWorkspace` with legacy fallback on failure.
pub fn open_settings_pane_url(pane: SettingsPane, scopes_available: bool) -> bool {
    if open_url(settings_pane_url(pane, scopes_available)) {
        return true;
    }
    settings_pane_fallback_url(pane).is_some_and(open_url)
}

/// Opens an http/https URL (or a settings deep link from `settings_pane_url`) via `NSWorkspace`.
pub fn open_url(url: &str) -> bool {
    let Ok(c_url) = CString::new(url) else {
        return false;
    };
    unsafe { openless_macos_workspace_open_url(c_url.as_ptr()) == 1 }
}

/// Reveals a file in Finder via `NSWorkspace activateFileViewerSelectingURLs:`.
pub fn reveal_path(path: &Path) -> bool {
    let Ok(c_path) = CString::new(path.as_os_str().as_bytes()) else {
        return false;
    };
    unsafe { openless_macos_workspace_reveal_path(c_path.as_ptr()) == 1 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accessibility_scoped_and_legacy_urls_match_macos_version_capability() {
        assert!(settings_pane_url(SettingsPane::Accessibility, true).ends_with("?Privacy_AccessibilityApps"));
        assert!(settings_pane_url(SettingsPane::Accessibility, false).ends_with("?Privacy_Accessibility"));
    }

    #[test]
    fn all_seven_panes_map_to_known_urls_without_screen_recording() {
        let panes = [
            SettingsPane::Microphone,
            SettingsPane::Accessibility,
            SettingsPane::InputMonitoring,
            SettingsPane::Speech,
            SettingsPane::Shortcuts,
            SettingsPane::LoginItems,
            SettingsPane::Privacy,
        ];
        for pane in panes {
            for scopes in [false, true] {
                let url = settings_pane_url(pane, scopes);
                assert!(url.starts_with("x-apple.systempreferences:"), "{url}");
                assert!(!url.contains("ScreenCapture"), "{url}");
                assert!(!url.contains("ScreenRecording"), "{url}");
                assert!(settings_pane_fallback_url(pane).is_some());
            }
        }
        assert!(settings_pane_url(SettingsPane::InputMonitoring, false).ends_with("?Privacy_ListenEvent"));
        assert!(settings_pane_url(SettingsPane::Microphone, false).ends_with("?Privacy_Microphone"));
        assert!(settings_pane_url(SettingsPane::Speech, false).ends_with("?Privacy_SpeechRecognition"));
        assert!(settings_pane_fallback_url(SettingsPane::Privacy).unwrap().starts_with("x-apple.systempreferences:com.apple.preference.security?"));
    }
}
