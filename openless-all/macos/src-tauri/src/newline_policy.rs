//! Native insertion newline policy; legacy wire values remain unchanged.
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

pub fn resolve_macos_newline_mode(
    configured: MacosNewlineMode,
    front_app: Option<&str>,
) -> MacosNewlineMode {
    if configured != MacosNewlineMode::Auto {
        return configured;
    }
    let front =
        front_app.map(|label| openless_core::shared_types::split_front_app_label(label, true));
    let identity = front
        .as_ref()
        .and_then(|front| front.bundle_id.as_deref().or(front.name.as_deref()));
    if identity.is_some_and(|value| {
        let value = value.to_ascii_lowercase();
        TERMINAL_BUNDLE_PREFIXES
            .iter()
            .any(|prefix| value.starts_with(prefix))
    }) {
        MacosNewlineMode::LineFeed
    } else {
        MacosNewlineMode::ShiftReturn
    }
}
