//! Windows language-profile registration policy. The public effect DTO is unchanged.
use openless_core::{
    settings::WindowsKeyboardRuntimeTarget,
    shared_types::{UserPreferences, WindowsInsertionMode},
};
pub fn target(preferences: &UserPreferences) -> WindowsKeyboardRuntimeTarget {
    WindowsKeyboardRuntimeTarget {
        openless_language_profile_enabled: !matches!(
            preferences.windows_insertion_mode,
            WindowsInsertionMode::SendInput | WindowsInsertionMode::Paste
        ) || preferences.windows_show_openless_in_keyboard_list,
    }
}
