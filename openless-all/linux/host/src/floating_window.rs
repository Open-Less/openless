//! Native floating-window (capsule / selection-polish notice) backend
//! selection for Linux desktops.
//!
//! The capsule is a GPUI `WindowKind::PopUp` + `focus: false` window, so the
//! actual surface is created by the vendored GPUI Linux backends. This module
//! is the single decision point those backends (and the capability snapshot)
//! consult, so the policy is testable without a display:
//!
//! * Wayland session + compositor advertises `zwlr_layer_shell_v1`
//!   -> `WaylandLayerShell`: native layer-shell surface on the Overlay layer,
//!   no decorations, no keyboard interactivity, empty input region by
//!   default. Never an XWayland window.
//! * Wayland session without layer-shell (GNOME/Mutter)
//!   -> `WaylandXdgToplevel`: native `xdg_toplevel` fallback. Client-side
//!   decorations are requested and the window is never focused, so Mutter
//!   keeps it borderless; it stays visible instead of disappearing or
//!   crashing for lack of `zwlr_layer_shell_v1`.
//! * Native X11 session (no Wayland display)
//!   -> `X11Popup`: GPUI's X11 backend creates the window with
//!   `override_redirect`, `_NET_WM_WINDOW_TYPE_NOTIFICATION` and an empty
//!   input shape before mapping it.
//! * Wayland session whose display vanishes mid-start, or no display at all
//!   -> `Unavailable`: callers must not spin up an XWayland client as a
//!   fallback. The overlay is simply not shown.

/// Which native backend a floating window must use on this desktop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FloatingBackend {
    /// `wlr-layer-shell` overlay surface (borderless, unfocused, top layer).
    WaylandLayerShell,
    /// Plain `xdg_toplevel` for compositors without layer-shell (GNOME/Mutter).
    WaylandXdgToplevel,
    /// Native X11 override-redirect popup (`_NET_WM_WINDOW_TYPE_NOTIFICATION`).
    X11Popup,
    /// No usable display/compositor: show no floating window.
    Unavailable,
}

fn non_empty(value: Option<&str>) -> bool {
    value.is_some_and(|value| !value.trim().is_empty())
}

/// Decide the floating-window backend from session facts.
///
/// `layer_shell_advertised` is `Some(true/false)` when the Wayland registry
/// was probed, `None` when probing was impossible (connection failed). A
/// failed probe on a Wayland session still resolves to the xdg fallback
/// rather than to XWayland: the surface simply needs a backend that exists.
pub fn floating_backend(
    wayland_display: Option<&str>,
    x11_display: Option<&str>,
    layer_shell_advertised: Option<bool>,
) -> FloatingBackend {
    if non_empty(wayland_display) {
        if layer_shell_advertised == Some(true) {
            FloatingBackend::WaylandLayerShell
        } else {
            FloatingBackend::WaylandXdgToplevel
        }
    } else if non_empty(x11_display) {
        FloatingBackend::X11Popup
    } else {
        FloatingBackend::Unavailable
    }
}

impl FloatingBackend {
    /// Whether a floating window can be shown at all on this backend.
    pub fn supports_overlay(self) -> bool {
        self != FloatingBackend::Unavailable
    }

    /// Whether the window must be created without any compositor
    /// decorations. Layer-shell surfaces have none by construction; the
    /// xdg fallback and the X11 popup must explicitly request client-side
    /// (i.e. no) decorations so Mutter/Wayland do not draw a titlebar.
    pub fn borderless(self) -> bool {
        self.supports_overlay()
    }

    /// Whether the floating window must never take keyboard focus.
    pub fn focusless(self) -> bool {
        self.supports_overlay()
    }
}

/// Parse `XDG_CURRENT_DESKTOP` (colon-separated, case-insensitive) for GNOME.
pub fn is_gnome_desktop(current_desktop: Option<&str>) -> bool {
    current_desktop
        .map(|value| value.split(':').any(|part| part.eq_ignore_ascii_case("GNOME")))
        .unwrap_or(false)
}

/// Resolve the backend from the live session environment, probing the
/// Wayland registry for `zwlr_layer_shell_v1` when on Wayland. Unlike the
/// previous GPUI platform guesser this never falls back to an XWayland
/// client on a Wayland session.
#[cfg(target_os = "linux")]
pub fn floating_backend_for_environment() -> FloatingBackend {
    let wayland = std::env::var("WAYLAND_DISPLAY").ok();
    let x11 = std::env::var("DISPLAY").ok();
    let advertised = if non_empty(wayland.as_deref()) {
        crate::wayland_layer_shell_advertised()
    } else {
        None
    };
    floating_backend(wayland.as_deref(), x11.as_deref(), advertised)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wayland_with_layer_shell_uses_native_layer_surface() {
        assert_eq!(
            floating_backend(Some("wayland-1"), Some(":0"), Some(true)),
            FloatingBackend::WaylandLayerShell,
            "a Wayland session with an XWayland DISPLAY must still use layer-shell, never XWayland"
        );
        assert_eq!(
            floating_backend(Some("wayland-1"), None, Some(true)),
            FloatingBackend::WaylandLayerShell
        );
    }

    #[test]
    fn wayland_without_layer_shell_uses_xdg_toplevel_not_xwayland() {
        // GNOME/Mutter: no zwlr_layer_shell_v1 global.
        for advertised in [Some(false), None] {
            let backend = floating_backend(Some("wayland-1"), Some(":0"), advertised);
            assert_eq!(backend, FloatingBackend::WaylandXdgToplevel);
            assert!(backend.supports_overlay());
            assert!(backend.borderless() && backend.focusless());
        }
    }

    #[test]
    fn native_x11_uses_popup_backend() {
        for advertised in [Some(true), Some(false), None] {
            assert_eq!(
                floating_backend(None, Some(":0"), advertised),
                FloatingBackend::X11Popup
            );
            assert_eq!(
                floating_backend(Some("  "), Some(":0"), advertised),
                FloatingBackend::X11Popup
            );
        }
    }

    #[test]
    fn headless_never_claims_an_overlay() {
        for (wayland, x11) in [(None, None), (Some(""), Some("")), (Some(" "), None)] {
            let backend = floating_backend(wayland, x11, Some(true));
            assert_eq!(backend, FloatingBackend::Unavailable);
            assert!(!backend.supports_overlay());
        }
    }

    #[test]
    fn gnome_detection_is_colon_and_case_insensitive() {
        assert!(is_gnome_desktop(Some("GNOME")));
        assert!(is_gnome_desktop(Some("ubuntu:GNOME")));
        assert!(is_gnome_desktop(Some("gnome")));
        assert!(!is_gnome_desktop(Some("KDE")));
        assert!(!is_gnome_desktop(Some("GNOME-Shell-Extra")));
        assert!(!is_gnome_desktop(None));
        assert!(!is_gnome_desktop(Some("")));
    }
}
