use openless_core::shared_types::MacosNewlineMode;
const TERMINAL_BUNDLE_PREFIXES: &[&str] = &[
    "com.apple.terminal",
    "com.googlecode.iterm2",
    "dev.warp.warp",
    "com.github.wez.wezterm",
    "io.alacritty",
    "org.alacritty",
    "net.kovidgoyal.kitty",
    "co.zeit.hyper",
    "org.tabby",
    "com.tabby",
    "com.mitchellh.ghostty",
];

pub(crate) fn is_terminal_bundle_id(bundle: &str) -> bool {
    let lower = bundle.to_ascii_lowercase();
    TERMINAL_BUNDLE_PREFIXES
        .iter()
        .any(|prefix| lower.starts_with(prefix))
}

pub(crate) fn is_terminal_target_metadata(bundle: Option<&str>, front_app: Option<&str>) -> bool {
    if bundle.is_some_and(is_terminal_bundle_id) {
        return true;
    }
    front_app.is_some_and(|label| {
        let front = openless_core::shared_types::split_front_app_label(label, true);
        if let Some(bundle) = front.bundle_id.as_deref() {
            return is_terminal_bundle_id(bundle);
        }
        front.name.as_deref().is_some_and(|name| {
            is_terminal_bundle_id(name)
                || matches!(
                    name.to_ascii_lowercase().as_str(),
                    "terminal"
                        | "iterm"
                        | "iterm2"
                        | "ghostty"
                        | "wezterm"
                        | "warp"
                        | "alacritty"
                        | "kitty"
                        | "hyper"
                        | "tabby"
                )
        })
    })
}

pub fn resolve_macos_newline_mode(
    configured: MacosNewlineMode,
    front_app: Option<&str>,
) -> MacosNewlineMode {
    if configured != MacosNewlineMode::Auto {
        return configured;
    }
    if is_terminal_target_metadata(None, front_app) {
        MacosNewlineMode::LineFeed
    } else {
        MacosNewlineMode::ShiftReturn
    }
}
