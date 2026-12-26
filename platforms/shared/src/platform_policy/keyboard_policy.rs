use openless_core::{
    settings::WindowsKeyboardRuntimeTarget,
    shared_types::{UserPreferences, WindowsInsertionMode},
};
pub fn target(preferences: &UserPreferences) -> WindowsKeyboardRuntimeTarget {
    let tsf_selected = preferences.windows_insertion_mode == WindowsInsertionMode::Tsf;
    WindowsKeyboardRuntimeTarget {
        tsf_selected,
        openless_language_profile_enabled: tsf_selected
            || preferences.windows_show_openless_in_keyboard_list,
    }
}
