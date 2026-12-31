//! OpenLess: popups that must not take focus, on compositors without layer-shell.
//!
//! GNOME focuses every new xdg toplevel, so such a popup takes the keyboard away from the
//! app that is waiting for text. An X11 override-redirect window is the one kind of window
//! GNOME shows above the others without focusing it. Only these popups go through XWayland;
//! every other window stays on the native Wayland connection.

use std::{cell::RefCell, rc::Rc, sync::Arc, time::Duration};

use anyhow::Context as _;
use calloop::{
    EventLoop, Interest, LoopHandle, Mode, PostAction,
    generic::Generic,
    timer::{TimeoutAction, Timer},
};
use util::ResultExt as _;
use x11rb::protocol::xproto::ConnectionExt as _;
use x11rb::{connection::Connection as _, protocol::randr::ConnectionExt as _};

use super::client::{Output, WaylandClientStatePtr};
use crate::{
    AnyWindowHandle, Bounds, CursorStyle, Pixels, PlatformTextSystem, PlatformWindow, WindowParams,
    platform::{
        blade::BladeContext,
        linux::{LinuxClient, X11Client},
    },
    point, px, size,
};

/// The X11 loop keeps its frame timers to itself, so it is polled while a popup is open.
const FRAME_POLL: Duration = Duration::from_millis(8);

#[derive(Clone)]
pub(super) struct XwaylandPopups {
    client: X11Client,
    event_loop: Rc<RefCell<EventLoop<'static, X11Client>>>,
    polling: Rc<RefCell<bool>>,
}

impl XwaylandPopups {
    pub(super) fn connect(
        gpu_context: BladeContext,
        text_system: Arc<dyn PlatformTextSystem>,
        handle: &LoopHandle<'static, WaylandClientStatePtr>,
    ) -> anyhow::Result<Self> {
        anyhow::ensure!(
            std::env::var_os("DISPLAY").is_some_and(|display| !display.is_empty()),
            "XWayland is not running"
        );
        let client = X11Client::with_shared(Some((gpu_context, text_system)))?;
        let event_loop = client
            .0
            .borrow_mut()
            .event_loop
            .take()
            .context("the X11 event loop is already running")?;
        let fd = std::os::fd::AsFd::as_fd(&event_loop).try_clone_to_owned()?;
        let popups = Self {
            client,
            event_loop: Rc::new(RefCell::new(event_loop)),
            polling: Rc::default(),
        };
        handle
            .insert_source(Generic::new(fd, Interest::READ, Mode::Level), {
                let popups = popups.clone();
                move |_, _, client| {
                    Ok(if popups.dispatch(client) {
                        PostAction::Continue
                    } else {
                        PostAction::Remove
                    })
                }
            })
            .map_err(|err| anyhow::anyhow!("Failed to watch the X11 connection: {err:?}"))?;
        Ok(popups)
    }

    /// Runs pending X11 work. Returns false once the connection is gone.
    fn dispatch(&self, client: &WaylandClientStatePtr) -> bool {
        let result = self
            .event_loop
            .borrow_mut()
            .dispatch(Duration::ZERO, &mut self.client.clone());
        // Opening a window waits for replies, which can move its MapNotify from the socket into
        // xcb's queue. The loop above only watches the socket, and the popup would stay blank.
        let connection = self.client.0.borrow().xcb_connection.clone();
        self.client.process_x11_events(&connection).log_err();
        // XWayland may exit or crash on its own; the next popup connects again.
        let lost = result.log_err().is_none() || connection.flush().is_err();
        if lost {
            client.get_client().borrow_mut().forget_xwayland(self);
        }
        !lost
    }

    pub(super) fn is(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.event_loop, &other.event_loop)
    }

    pub(super) fn open(
        &self,
        window: AnyWindowHandle,
        mut params: WindowParams,
        output: Option<&Output>,
        handle: &LoopHandle<'static, WaylandClientStatePtr>,
    ) -> anyhow::Result<Box<dyn PlatformWindow>> {
        if self.client.0.borrow().windows.is_empty() {
            self.client.refresh_scale_factor();
        }
        if let Some(output) = output {
            let screen = output.bounds.to_pixels(output.scale.max(1) as f32);
            if let Some(monitor) = self.monitor(output.name.as_deref()) {
                params.bounds = place(params.bounds, screen, monitor);
            }
        }
        // Wayland outputs are not X11 screens.
        params.display_id = None;
        let popup = self.client.open_window(window, params)?;
        if !self.polling.replace(true) {
            let popups = self.clone();
            handle
                .insert_source(Timer::from_duration(FRAME_POLL), move |_, _, client| {
                    if popups.dispatch(client) && !popups.client.0.borrow().windows.is_empty() {
                        TimeoutAction::ToDuration(FRAME_POLL)
                    } else {
                        popups.polling.replace(false);
                        TimeoutAction::Drop
                    }
                })
                .map_err(|err| anyhow::anyhow!("Failed to start the popup timer: {err:?}"))?;
        }
        Ok(popup)
    }

    /// Bounds of the named output in X11 coordinates, which differ from Wayland's when scaled.
    fn monitor(&self, name: Option<&str>) -> Option<Bounds<Pixels>> {
        let state = self.client.0.borrow();
        let connection = &state.xcb_connection;
        let root = connection.setup().roots.get(state.x_root_index)?.root;
        let monitors = connection
            .randr_get_monitors(root, true)
            .log_err()?
            .reply()
            .log_err()?
            .monitors;
        let named = monitors.iter().find(|monitor| {
            name.is_some_and(|name| {
                connection
                    .get_atom_name(monitor.name)
                    .ok()
                    .and_then(|cookie| cookie.reply().ok())
                    .is_some_and(|reply| reply.name == name.as_bytes())
            })
        });
        let monitor = named
            .or_else(|| monitors.iter().find(|monitor| monitor.primary))
            .or_else(|| monitors.first())?;
        let scaled = |value: f32| px(value / state.scale_factor);
        Some(Bounds::new(
            point(scaled(monitor.x as f32), scaled(monitor.y as f32)),
            size(scaled(monitor.width as f32), scaled(monitor.height as f32)),
        ))
    }

    /// Returns false when the pointer is not over a popup.
    pub(super) fn set_cursor_style(&self, style: CursorStyle) -> bool {
        let hovered = self.client.0.borrow().mouse_focused_window.is_some();
        if hovered {
            self.client.set_cursor_style(style);
        }
        hovered
    }
}

/// Keeps the popup's distance to the bottom edge, and either its centering or its distance to
/// the right edge, when moving it from the Wayland description of a screen to the X11 one.
fn place(popup: Bounds<Pixels>, screen: Bounds<Pixels>, monitor: Bounds<Pixels>) -> Bounds<Pixels> {
    let centered = (screen.center().x - popup.center().x).0.abs() <= 1.;
    let x = if centered {
        monitor.center().x - popup.size.width * 0.5
    } else {
        monitor.right() - popup.size.width - (screen.right() - popup.right()).max(px(0.))
    };
    let y = monitor.bottom() - popup.size.height - (screen.bottom() - popup.bottom()).max(px(0.));
    Bounds::new(point(x, y), popup.size)
}
