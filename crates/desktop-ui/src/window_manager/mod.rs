//! Orthogonal desktop window & floating overlay lifecycle manager.
//!
//! Owns all platform window primitives behind one cohesive boundary so UI views never call
//! Win32, AppKit, or X11/Wayland APIs directly and so the three desktop window lifecycles stay
//! strictly isolated:
//! 1. **Main window** (`MainWindowController`): normal workspace shell, Dock/tray visibility,
//!    and saved bounds — opening/presenting the main window never triggers or revives the
//!    recording capsule or injects synthetic keyboard input (`VK_MENU`).
//! 2. **Auxiliary / tool windows** (`ToolWindow`, startup loader): floating dialog-like windows
//!    (e.g. selection polish preview) sized against display work areas.
//! 3. **Non-activating floating overlays** (recording capsule, insert fallback & vocabulary cards):
//!    topmost transparent popups with authoritative logical sizes, ceiling pixel rounding,
//!    per-monitor DPI/work-area tracking, and input pass-through regions.

pub(crate) mod geometry;
pub(crate) mod layout;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod windows;

#[cfg(target_os = "linux")]
use linux as native;
#[cfg(target_os = "macos")]
use macos as native;
#[cfg(windows)]
use windows as native;

pub(crate) use geometry::{
    OverlayAnchor, PhysicalRect, logical_size_ceil, place_popup_in_work_area,
};
pub(crate) use layout::{
    BASE_STAGE_WIDTH, CapsuleMetrics, combine_capsule_scale, parse_ui_scale,
};

use crate::shell::{MainShell, Workspace};
use anyhow::Result;
use gpui::{prelude::*, *};
use gpui_component::Root;
use openless_core::{CapsuleDisplayMode, shared_types::ThemeMode};
use std::{rc::Rc, time::Instant};

/// Tracks the isolated main-window lifecycle state without holding or mutating any floating
/// capsule or auxiliary overlay windows.
#[derive(Default)]
pub(crate) struct WindowOverlayManager {
    main_window: Option<WindowHandle<Root>>,
    pending_initial_bounds: Option<WindowBounds>,
}

/// Owned handle to a single floating non-activating overlay window along with its authoritative
/// logical target size and anchor so repositions never read back shrunk client viewports.
pub(crate) struct ManagedOverlay<V: 'static> {
    pub handle: WindowHandle<V>,
    pub display: DisplayId,
    pub logical_size: Size<Pixels>,
    pub anchor: OverlayAnchor,
}

impl<V: 'static> ManagedOverlay<V> {
    pub(crate) fn reposition(&self, cx: &mut App) {
        let _ = self.handle.update(cx, |_, window, cx| {
            native::reposition_overlay(window, self.display, self.logical_size, self.anchor, cx);
        });
    }

    pub(crate) fn close(self, cx: &mut App) {
        let _ = self.handle.update(cx, |_, window, _| window.remove_window());
    }
}

pub(crate) fn transitions_disabled() -> bool {
    static DISABLED: std::sync::LazyLock<bool> =
        std::sync::LazyLock::new(|| std::env::var_os("OPENLESS_NO_TRANSITION").is_some());
    *DISABLED
}

pub(crate) fn reduced_motion() -> bool {
    if transitions_disabled() {
        return true;
    }
    thread_local! {
        static CACHE: std::cell::Cell<Option<(Instant, bool)>> = const { std::cell::Cell::new(None) };
    }
    CACHE.with(|cache| {
        if let Some((when, value)) = cache.get()
            && when.elapsed().as_millis() < 200
        {
            return value;
        }
        let value = native::system_reduced_motion();
        cache.set(Some((Instant::now(), value)));
        value
    })
}

pub(crate) fn system_text_scale() -> f32 {
    native::system_text_scale()
}

pub(crate) fn effective_capsule_scale(app_scale_name: &str) -> f32 {
    combine_capsule_scale(parse_ui_scale(app_scale_name), system_text_scale())
}

pub(crate) fn set_dock_visible(visible: bool) {
    native::set_dock_visible(visible);
}

pub(crate) fn register_main_window(window: &Window, cx: &App) {
    native::register_main_window(window, cx);
}

pub(crate) use native::{hide_main_window, present_main_window};

pub(crate) fn set_app_appearance(mode: ThemeMode) {
    native::set_app_appearance(mode);
}

pub(crate) fn targets(mode: CapsuleDisplayMode, cx: &App) -> Vec<Rc<dyn PlatformDisplay>> {
    if mode == CapsuleDisplayMode::AllScreens {
        return cx.displays();
    }
    if mode != CapsuleDisplayMode::PrimaryScreen {
        let foreground = mode == CapsuleDisplayMode::ForegroundWindowScreen;
        if let Some(index) = native::display_index(foreground, cx)
            && let Some(screen) = cx.displays().get(index)
        {
            return vec![screen.clone()];
        }
    }
    cx.primary_display().into_iter().collect()
}

pub(crate) fn work_area(display: &dyn PlatformDisplay) -> Bounds<Pixels> {
    native::work_area(display)
}

pub(crate) fn set_overlay_regions(window: &Window, areas: &[[f32; 4]]) {
    native::set_overlay_regions(window, areas);
}

pub(crate) fn main_window_options(saved: Option<WindowBounds>, cx: &mut App) -> WindowOptions {
    let display = cx
        .primary_display()
        .map(|d| work_area(d.as_ref()).size)
        .unwrap_or(size(px(1440.), px(960.)));
    let width = (display.width - px(32.)).clamp(px(740.), px(1400.));
    let height = (display.height - px(70.)).clamp(px(520.), px(900.));
    let bounds = Bounds::centered(None, size(width, height), cx);
    let bounds = native::fit_main_bounds(bounds, cx);
    let window_bounds = saved.unwrap_or(WindowBounds::Windowed(bounds));
    WindowOptions {
        window_bounds: Some(window_bounds),
        window_min_size: Some(main_minimum_size(bounds.size)),
        titlebar: Some(TitlebarOptions {
            title: Some("OpenLess".into()),
            appears_transparent: cfg!(target_os = "macos"),
            traffic_light_position: Some(point(px(13.), px(13.))),
        }),
        show: !cfg!(windows),
        focus: !cfg!(windows),
        app_id: Some("OpenLess".into()),
        ..Default::default()
    }
}

fn main_minimum_size(available: Size<Pixels>) -> Size<Pixels> {
    size(
        available.width.min(px(760.)),
        available.height.min(px(520.)),
    )
}

/// Opens a non-activating floating overlay popup (`WindowKind::PopUp`) on `display` using
/// shared ceiling-rounded geometry while preserving Linux X11/Wayland focus isolation.
pub(crate) fn open_popup_overlay<V: Render + 'static>(
    display: DisplayId,
    screen_work_area: Bounds<Pixels>,
    desired_size: Size<Pixels>,
    anchor: OverlayAnchor,
    cx: &mut App,
    build: impl FnOnce(&mut Window, &mut App) -> Entity<V>,
) -> Result<ManagedOverlay<V>> {
    let placed = place_popup_in_work_area(screen_work_area, desired_size, anchor);
    let logical_size = placed.size;
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(placed)),
        titlebar: None,
        kind: WindowKind::PopUp,
        #[cfg(target_os = "linux")]
        window_decorations: Some(WindowDecorations::Client),
        focus: false,
        show: !cfg!(windows),
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        display_id: Some(display),
        window_background: WindowBackgroundAppearance::Transparent,
        app_id: Some("OpenLess".into()),
        ..Default::default()
    };
    let handle = cx.open_window(options, |window, cx| {
        native::prepare_overlay(window, display, logical_size, anchor, cx);
        build(window, cx)
    })?;
    Ok(ManagedOverlay {
        handle,
        display,
        logical_size,
        anchor,
    })
}

/// Checks whether a parked non-activating overlay matches the target display, logical stage
/// size, and backing scale factor so reuse never introduces cross-monitor scaling glitches.
#[cfg(any(target_os = "macos", test))]
pub(crate) fn overlay_reusable(
    parked_display: u32,
    parked_size: Size<Pixels>,
    parked_scale: f32,
    target_display: u32,
    target_size: Size<Pixels>,
    target_scale: f32,
) -> bool {
    parked_display == target_display
        && parked_size == target_size
        && parked_scale.is_finite()
        && target_scale.is_finite()
        && parked_scale > 0.0
        && (parked_scale - target_scale).abs() < 1e-3
}

/// Opens a recording-capsule popup. On macOS, defers native visibility until the first fresh
/// frame is drawn and presented so default panel chrome or position never flashes on screen.
#[cfg(target_os = "macos")]
pub(crate) fn open_capsule_overlay<V: Render + 'static>(
    display: DisplayId,
    screen_work_area: Bounds<Pixels>,
    desired_size: Size<Pixels>,
    anchor: OverlayAnchor,
    cx: &mut App,
    build: impl FnOnce(&mut Window, &mut App) -> Entity<V>,
) -> Result<ManagedOverlay<V>> {
    let placed = place_popup_in_work_area(screen_work_area, desired_size, anchor);
    let logical_size = placed.size;
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(placed)),
        titlebar: None,
        kind: WindowKind::PopUp,
        focus: false,
        show: false,
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        display_id: Some(display),
        window_background: WindowBackgroundAppearance::Transparent,
        app_id: Some("OpenLess".into()),
        ..Default::default()
    };
    let handle = cx.open_window(options, |window, cx| {
        if !native::prepare_deferred_overlay(window, display, placed) {
            native::prepare_overlay(window, display, logical_size, anchor, cx);
        }
        build(window, cx)
    })?;
    Ok(ManagedOverlay {
        handle,
        display,
        logical_size,
        anchor,
    })
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn open_capsule_overlay<V: Render + 'static>(
    display: DisplayId,
    screen_work_area: Bounds<Pixels>,
    desired_size: Size<Pixels>,
    anchor: OverlayAnchor,
    cx: &mut App,
    build: impl FnOnce(&mut Window, &mut App) -> Entity<V>,
) -> Result<ManagedOverlay<V>> {
    open_popup_overlay(display, screen_work_area, desired_size, anchor, cx, build)
}

#[cfg(target_os = "macos")]
pub(crate) fn display_scale(display: DisplayId) -> Option<f32> {
    native::display_scale(display)
}

#[cfg(target_os = "macos")]
pub(crate) fn prepare_reused_overlay(
    window: &Window,
    display: DisplayId,
    screen_work_area: Bounds<Pixels>,
    desired_size: Size<Pixels>,
    anchor: OverlayAnchor,
) -> bool {
    let placed = place_popup_in_work_area(screen_work_area, desired_size, anchor);
    native::prepare_deferred_overlay(window, display, placed)
}

#[cfg(target_os = "macos")]
pub(crate) fn reveal_overlay(window: &Window) {
    native::reveal_overlay(window);
}

#[cfg(target_os = "macos")]
pub(crate) fn park_overlay(window: &Window) {
    native::park_overlay(window);
}

fn attach_main_workspace(view: &Entity<Workspace>, window: &mut Window, cx: &mut App) {
    native::register_main_window(window, cx);
    let focus = view.read(cx).focus.clone();
    window.focus(&focus);
    window.on_next_frame(move |w, cx| {
        openless_core::startup::mark(openless_core::startup::Step::Frame);
        if w.focused(cx).is_none() {
            w.focus(&focus);
        }
    });
    view.update(cx, |_, cx| {
        cx.observe_window_activation(window, |s, w, cx| {
            crate::access::activation(w, cx);
            if w.is_window_active() {
                s.activated(cx);
            }
        })
        .detach();
    });
    let weak = view.downgrade();
    window.on_window_should_close(cx, move |w, cx| {
        weak.update(cx, |s, cx| {
            let allow = s.can_close(w, cx);
            if allow {
                s.saved_bounds = Some(w.window_bounds());
            }
            allow
        })
        .unwrap_or(true)
    });
    let weak = view.downgrade();
    window
        .observe_window_appearance(move |_, cx| {
            let _ = weak.update(cx, |_, cx| cx.notify());
        })
        .detach();
}

impl WindowOverlayManager {
    /// Adopts a startup loader window or opens the main workspace window according to platform
    /// silent-start policy. Never opens, touches, or revives floating capsule overlays.
    pub(crate) fn initialize_main(
        &mut self,
        view: &Entity<Workspace>,
        startup_window: Option<WindowHandle<Root>>,
        silent: bool,
        cx: &mut App,
    ) -> Result<()> {
        let needs_window = !silent || cfg!(windows);
        if let Some(window) = startup_window {
            let adopted = window
                .update(cx, |_, w, cx| {
                    if silent {
                        #[cfg(target_os = "macos")]
                        {
                            w.remove_window();
                            set_dock_visible(false);
                            return;
                        }
                        #[cfg(not(target_os = "macos"))]
                        hide_main_window(w, cx);
                    }
                    attach_main_workspace(view, w, cx);
                    let shell = MainShell::new(view.clone(), w, cx);
                    w.replace_root(cx, |w, cx| Root::new(shell, w, cx));
                    if !silent {
                        // Startup window was already positioned and presented when opened.
                        present_main_window(w, None, cx);
                    }
                })
                .is_ok();
            if adopted && needs_window {
                self.main_window = Some(window);
                self.pending_initial_bounds = None;
            }
        }
        if silent && cfg!(target_os = "macos") {
            set_dock_visible(false);
        }
        if needs_window && self.main_window.is_none() {
            self.open_main(view, silent, cx)?;
        }
        Ok(())
    }

    pub(crate) fn open_main(
        &mut self,
        view: &Entity<Workspace>,
        silent: bool,
        cx: &mut App,
    ) -> Result<()> {
        if !silent {
            set_dock_visible(true);
        }
        let saved = view.read(cx).saved_bounds;
        let mut options = main_window_options(saved, cx);
        let initial_bounds = options.window_bounds;
        options.show &= !silent;
        options.focus &= !silent;
        let window = cx.open_window(options, |window, cx| {
            crate::access::attach(window, cx);
            attach_main_workspace(view, window, cx);
            let shell = MainShell::new(view.clone(), window, cx);
            cx.new(|cx| Root::new(shell, window, cx))
        })?;
        if silent {
            window.update(cx, |_, w, cx| hide_main_window(w, cx))?;
            self.pending_initial_bounds = initial_bounds;
        } else {
            #[cfg(any(target_os = "macos", windows))]
            window.update(cx, |_, w, cx| present_main_window(w, initial_bounds, cx))?;
            self.pending_initial_bounds = None;
            cx.activate(true);
        }
        self.main_window = Some(window);
        Ok(())
    }

    /// Shows and focuses the main workspace window. Strictly isolated from the recording
    /// capsule and auxiliary windows (never triggers synthetic Alt input or capsule display).
    pub(crate) fn activate_main(&mut self, view: &Entity<Workspace>, cx: &mut App) {
        let initial_bounds = self.pending_initial_bounds.take();
        let reused = self.main_window.is_some_and(|handle| {
            handle
                .update(cx, |_, win, cx| {
                    if view.read(cx).hidden {
                        view.update(cx, |s, cx| {
                            s.hidden = false;
                            cx.notify();
                        });
                    }
                    present_main_window(win, initial_bounds, cx);
                })
                .is_ok()
        });
        if !reused {
            self.main_window = None;
            if let Err(err) = self.open_main(view, false, cx) {
                log::error!("Window: {err}");
            }
        }
        cx.activate(true);
    }
}

/// Independent auxiliary floating tool window (e.g. Selection Polish Preview).
pub(crate) struct ToolWindow<T: Render> {
    pub handle: WindowHandle<Root>,
    _marker: std::marker::PhantomData<T>,
}

impl<T: Render> ToolWindow<T> {
    pub(crate) fn open(
        title: SharedString,
        initial: [f32; 2],
        minimum: [f32; 2],
        cx: &mut App,
        create: impl FnOnce(&mut Window, &mut Context<T>) -> T + 'static,
        close: fn(&mut T, &mut Window, &mut Context<T>) -> bool,
    ) -> Result<Self> {
        let area = targets(CapsuleDisplayMode::ForegroundWindowScreen, cx)
            .into_iter()
            .next();
        let display_id = area.as_ref().map(|display| display.id());
        let mut dimensions = logical_size_ceil(initial[0], initial[1]);
        let initial_bounds = if let Some(display) = area {
            let work = work_area(display.as_ref());
            dimensions.width = dimensions
                .width
                .min((work.size.width - px(32.)).max(px(300.)));
            dimensions.height = dimensions
                .height
                .min((work.size.height - px(64.)).max(px(240.)));
            geometry::fit_bounds_in_work_area(
                Bounds::new(work.origin, dimensions),
                work,
                32.0,
                64.0,
                300.0,
                240.0,
            )
        } else {
            Bounds::centered(display_id, dimensions, cx)
        };
        let options = WindowOptions {
            kind: WindowKind::Floating,
            show: !cfg!(windows),
            focus: !cfg!(windows),
            titlebar: Some(TitlebarOptions {
                title: Some(title),
                ..Default::default()
            }),
            window_bounds: Some(WindowBounds::Windowed(initial_bounds)),
            window_min_size: Some(size(
                initial_bounds.size.width.min(px(minimum[0])),
                initial_bounds.size.height.min(px(minimum[1])),
            )),
            display_id,
            app_id: Some("OpenLess".into()),
            ..Default::default()
        };
        let handle = cx.open_window(options, |w, cx| {
            crate::access::attach(w, cx);
            let view = cx.new(|cx| {
                cx.observe_window_activation(w, |_, w, cx| crate::access::activation(w, cx))
                    .detach();
                create(w, cx)
            });
            let owner = view.downgrade();
            w.on_window_should_close(cx, move |w, cx| {
                owner.update(cx, |s, cx| close(s, w, cx)).unwrap_or(true)
            });
            cx.new(|cx| Root::new(view, w, cx))
        })?;
        handle.update(cx, |_, w, cx| {
            native::present_tool_window(w, display_id, initial_bounds, cx)
        })?;
        Ok(Self {
            handle,
            _marker: std::marker::PhantomData,
        })
    }

    pub(crate) fn dismiss(self, cx: &mut App) {
        let _ = self.handle.update(cx, |_, w, _| w.remove_window());
    }
}

#[cfg(test)]
mod tests {
    use super::{main_minimum_size, overlay_reusable};
    use gpui::{px, size};

    #[test]
    fn main_window_can_reach_single_column_history_at_every_scale() {
        let min = main_minimum_size(size(px(1400.), px(900.)));
        assert_eq!(min, size(px(760.), px(520.)));
        for scale in [0.9, 1., 1.1] {
            assert!(f32::from(min.width) / scale - crate::shell::SIDEBAR_WIDTH_DP - 48. < 680.);
        }
        let small = size(px(740.), px(500.));
        assert_eq!(main_minimum_size(small), small);
    }

    #[test]
    fn overlay_reusable_requires_matching_display_size_and_scale() {
        let s1 = size(px(460.0), px(172.0));
        let s2 = size(px(560.0), px(188.0));

        assert!(overlay_reusable(1, s1, 2.0, 1, s1, 2.0));
        assert!(overlay_reusable(1, s1, 2.0, 1, s1, 2.0005));
        assert!(!overlay_reusable(1, s1, 2.0, 2, s1, 2.0));
        assert!(!overlay_reusable(1, s1, 2.0, 1, s2, 2.0));
        assert!(!overlay_reusable(1, s1, 1.0, 1, s1, 2.0));
        assert!(!overlay_reusable(1, s1, 1.25, 1, s1, 1.5));
        assert!(!overlay_reusable(1, s1, 0.0, 1, s1, 0.0));
        assert!(!overlay_reusable(1, s1, f32::NAN, 1, s1, 2.0));
        assert!(!overlay_reusable(1, s1, 2.0, 1, s1, f32::INFINITY));
    }
}
