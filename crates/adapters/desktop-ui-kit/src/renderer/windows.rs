use super::*;
use crate::{
    Placement, WindowEvent, WindowScene,
    std::{collections::HashSet, mem::discriminant},
};
use gpui::{App, Bounds, Entity, WindowAppearance, WindowBounds, WindowHandle, point, px, size};

type Handler = Rc<RefCell<dyn FnMut(WindowEvent)>>;

struct Mounted {
    handle: WindowHandle<Root>,
    surface: Entity<Surface>,
    style: WindowStyle,
    placement: Option<Placement>,
}

impl Mounted {
    fn compatible(&self, next: &WindowScene) -> bool {
        if discriminant(&self.style) != discriminant(&next.style) {
            return false;
        }
        match (&self.style, &next.style) {
            (WindowStyle::Native { visible, .. }, WindowStyle::Native { visible: new, .. }) => {
                cfg!(target_os = "macos") || visible == new
            }
            _ => self.placement == next.placement,
        }
    }

    fn refresh(&mut self, frame: WindowScene, cx: &mut App) -> Result<(), String> {
        let WindowScene {
            style,
            scene,
            activate,
            ..
        } = frame;
        self.handle
            .update(cx, |_, window, cx| {
                match &style {
                    WindowStyle::Native { title, visible } => {
                        if let WindowStyle::Native {
                            title: previous,
                            visible: was_visible,
                        } = &self.style
                        {
                            if previous != title {
                                window.set_window_title(title);
                            }
                            if was_visible != visible {
                                #[cfg(target_os = "macos")]
                                if !accessibility::set_window_visible(window, *visible) {
                                    return Err("native window visibility".to_owned());
                                }
                            }
                        }
                    }
                    WindowStyle::Overlay { input_regions } => {
                        window.set_input_regions(input_regions)
                    }
                    WindowStyle::Panel => (),
                }
                if activate
                    && matches!(
                        style,
                        WindowStyle::Panel | WindowStyle::Native { visible: true, .. }
                    )
                {
                    cx.activate(false);
                    window.activate_window();
                }
                self.surface.update(cx, |surface, cx| {
                    let changed = scene.theme != surface.ui.scene.theme;
                    surface.ui.update(scene);
                    if changed {
                        surface.set_theme(window, cx);
                    }
                    surface.prepare(window, cx);
                    cx.notify();
                });
                Ok::<_, String>(())
            })
            .map_err(|e| e.to_string())??;
        self.style = style;
        Ok(())
    }

    fn open(
        frame: WindowScene,
        event: Handler,
        exit_on_close: bool,
        cx: &mut App,
    ) -> Result<Self, String> {
        let WindowScene {
            id,
            style,
            placement,
            scene,
            activate,
        } = frame;
        let mut options = match &style {
            WindowStyle::Native { title, visible } => WindowOptions {
                // AppKit computes traffic light margins, title height and vibrancy.
                show: *visible,
                focus: *visible,
                titlebar: Some(TitlebarOptions {
                    title: Some(title.clone().into()),
                    appears_transparent: cfg!(target_os = "macos"),
                    ..Default::default()
                }),
                window_background: if cfg!(target_os = "macos") {
                    WindowBackgroundAppearance::Blurred
                } else {
                    WindowBackgroundAppearance::Opaque
                },
                ..Default::default()
            },
            WindowStyle::Overlay { .. } | WindowStyle::Panel => {
                let panel = matches!(style, WindowStyle::Panel);
                WindowOptions {
                    titlebar: None,
                    kind: if panel {
                        WindowKind::Floating
                    } else {
                        WindowKind::PopUp
                    },
                    focus: panel && activate,
                    is_movable: panel,
                    is_resizable: false,
                    is_minimizable: false,
                    window_background: WindowBackgroundAppearance::Transparent,
                    ..Default::default()
                }
            }
        };
        if let Some(where_to) = placement {
            let display = match where_to {
                Placement::BottomOn { display, .. } => cx
                    .displays()
                    .into_iter()
                    .find(|d| u32::from(d.id()) == display),
                _ => None,
            }
            .or_else(|| cx.primary_display());
            options.display_id = display.as_ref().map(|d| d.id());
            options.window_bounds = Some(placement_bounds(
                where_to,
                display.map(|d| d.bounds().size),
            )?);
        }
        if activate
            && !matches!(
                style,
                WindowStyle::Overlay { .. } | WindowStyle::Native { visible: false, .. }
            )
        {
            cx.activate(false);
        }
        let mut entity = None;
        let handle = cx
            .open_window(options, |window, cx| {
                if let WindowStyle::Overlay { input_regions } = &style {
                    window.set_input_regions(input_regions);
                }
                let on_close = event.clone();
                window.on_window_should_close(cx, move |_, _| {
                    (on_close.borrow_mut())(WindowEvent::CloseRequested(id));
                    // Multiwindow hosts publish an approved change through
                    // present(). Programmatic removal skips this callback.
                    exit_on_close
                });
                let surface = cx.new(|cx| {
                    observe(id, window, event.clone(), cx);
                    let mut surface = Surface {
                        ui: Interface::new(scene),
                        movie: None,
                        anchors: Default::default(),
                        visible: Default::default(),
                        motion: Default::default(),
                        #[cfg(target_os = "macos")]
                        accessibility: accessibility::Accessibility::attach(window, cx),
                        intent: Box::new(move |action| {
                            (event.borrow_mut())(WindowEvent::Input(id, action))
                        }),
                        focus: cx.focus_handle(),
                        editors: HashMap::new(),
                        menu_scroll: gpui::ScrollHandle::new(),
                        scrolls: HashMap::new(),
                        revealed: None,
                        reveal: None,
                        page_scroll: gpui::ScrollHandle::new(),
                        dialog_scroll: gpui::ScrollHandle::new(),
                        overlay: !matches!(style, WindowStyle::Native { .. }),
                        focusable: !matches!(style, WindowStyle::Overlay { .. }),
                    };
                    surface.set_theme(window, cx);
                    surface.prepare(window, cx);
                    surface
                });
                entity = Some(surface.clone());
                cx.new(|cx| Root::new(surface, window, cx))
            })
            .map_err(|e| e.to_string())?;
        Ok(Self {
            handle,
            surface: entity.expect("open_window installs its root synchronously"),
            style,
            placement,
        })
    }
}

fn observe(id: Id, window: &mut Window, event: Handler, cx: &mut Context<Surface>) {
    let viewport = event.clone();
    let report = move |w: &Window| {
        let size = w.viewport_size();
        (viewport.borrow_mut())(WindowEvent::Viewport(
            id,
            [size.width.into(), size.height.into()],
        ));
    };
    report(window);
    cx.observe_window_bounds(window, move |_, w, _| report(w))
        .detach();
    let active = event.clone();
    (active.borrow_mut())(WindowEvent::Active(id, window.is_window_active()));
    cx.observe_window_activation(window, move |_, w, _| {
        (active.borrow_mut())(WindowEvent::Active(id, w.is_window_active()));
    })
    .detach();
    cx.observe_window_appearance(window, move |_, w, _| {
        let theme = match w.appearance() {
            WindowAppearance::Dark | WindowAppearance::VibrantDark => Theme::Dark,
            WindowAppearance::Light | WindowAppearance::VibrantLight => Theme::Light,
        };
        (event.borrow_mut())(WindowEvent::Appearance(id, theme));
    })
    .detach();
}

fn placement_bounds(
    position: Placement,
    screen: Option<gpui::Size<gpui::Pixels>>,
) -> Result<WindowBounds, String> {
    let [x, y, w, h] = match position {
        Placement::At(rect) => rect,
        Placement::Centered([w, h])
        | Placement::Bottom { size: [w, h], .. }
        | Placement::BottomOn { size: [w, h], .. } => {
            let screen = screen.ok_or("no desktop display")?;
            let top = match position {
                Placement::Bottom { inset, .. } | Placement::BottomOn { inset, .. } => {
                    f32::from(screen.height) - h - inset
                }
                _ => (f32::from(screen.height) - h) * 0.5,
            };
            [(f32::from(screen.width) - w) * 0.5, top.max(0.), w, h]
        }
    };
    if ![x, y, w, h].into_iter().all(f32::is_finite) || w <= 0. || h <= 0. {
        return Err("invalid window bounds".into());
    }
    Ok(WindowBounds::Windowed(Bounds::new(
        point(px(x), px(y)),
        size(px(w), px(h)),
    )))
}

struct Desktop {
    mounted: HashMap<Id, Mounted>,
    event: Handler,
    exit_on_close: bool,
}

impl Desktop {
    fn present(&mut self, frames: Vec<WindowScene>, cx: &mut App) -> Result<(), String> {
        let mut wanted = HashSet::new();
        for frame in &frames {
            if !wanted.insert(frame.id) {
                return Err("duplicate window ID".into());
            }
        }
        self.mounted.retain(|id, window| {
            if wanted.contains(id) {
                return true;
            }
            let _ = window.handle.update(cx, |_, w, _| w.remove_window());
            false
        });
        for frame in frames {
            if let Some(mounted) = self.mounted.get_mut(&frame.id) {
                if mounted.compatible(&frame) && mounted.handle.read(cx).is_ok() {
                    mounted.refresh(frame, cx)?;
                    continue;
                }
                let _ = mounted.handle.update(cx, |_, w, _| w.remove_window());
            }
            let id = frame.id;
            let window = Mounted::open(frame, self.event.clone(), self.exit_on_close, cx)?;
            self.mounted.insert(id, window);
        }
        Ok(())
    }
}

pub(crate) fn run(
    initial: Vec<WindowScene>,
    event: impl FnMut(WindowEvent) + 'static,
    mut updates: impl AsyncFnMut() -> Option<Vec<WindowScene>> + 'static,
    exit_on_close: bool,
) -> Result<(), String> {
    let outcome = Rc::new(RefCell::new(Ok(())));
    let result = outcome.clone();
    let app = Application::new().with_assets(assets::Resources::new()?);
    let event: Handler = Rc::new(RefCell::new(event));
    if !exit_on_close {
        let reopen = event.clone();
        app.on_reopen(move |_| (reopen.borrow_mut())(WindowEvent::Reopen));
        let quit = event.clone();
        app.on_quit_request(move || (quit.borrow_mut())(WindowEvent::QuitRequested));
    }
    app.run(move |cx| {
        gpui_component::init(cx);
        #[cfg(target_os = "macos")]
        if !exit_on_close {
            accessibility::install_application_menu();
        }
        let mut desktop = Desktop {
            mounted: HashMap::new(),
            event,
            exit_on_close,
        };
        if let Err(e) = desktop.present(initial, cx) {
            *result.borrow_mut() = Err(e);
            cx.stop_event_loop();
            return;
        }
        if exit_on_close {
            cx.on_window_closed(|cx| {
                if cx.windows().is_empty() {
                    cx.stop_event_loop()
                }
            })
            .detach();
        }
        cx.spawn(async move |cx| {
            loop {
                let frame = updates().await;
                let keep_running = cx.update(|cx| {
                    if let Some(frame) = frame {
                        match desktop.present(frame, cx) {
                            Ok(()) => return true,
                            Err(e) => *result.borrow_mut() = Err(e),
                        }
                    }
                    for (_, window) in desktop.mounted.drain() {
                        let _ = window.handle.update(cx, |_, w, _| w.remove_window());
                    }
                    cx.stop_event_loop();
                    false
                });
                if !matches!(keep_running, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
    });
    outcome.replace(Ok(()))
}
