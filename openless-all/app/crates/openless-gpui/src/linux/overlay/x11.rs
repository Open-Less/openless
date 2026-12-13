use super::{Action, Pointer, Rect, Scene, Surface};
use crate::platform_capsule::{HEIGHT, WIDTH};
use anyhow::{Result, ensure};
use openless_core::{SessionId, shared_types::CapsuleDisplayMode};
use x11rb::{
    connection::{Connection, RequestConnection},
    protocol::{
        Event,
        randr::ConnectionExt as _,
        render::ConnectionExt as _,
        shape::{ConnectionExt as _, SK, SO},
        xproto::*,
    },
    rust_connection::RustConnection,
    wrapper::ConnectionExt as _,
};

pub(super) struct Overlay {
    connection: RustConnection,
    windows: Vec<Window>,
    gc: Gcontext,
    depth: u8,
    scale: u32,
    mapped: bool,
    input: Vec<Rectangle>,
}

impl Overlay {
    pub(super) fn open(mode: CapsuleDisplayMode) -> Result<Self> {
        let (connection, index) = x11rb::connect(None)?;
        let screen = &connection.setup().roots[index];
        let root = screen.root;
        let atom = |name: &str| -> Result<Atom> {
            Ok(connection
                .intern_atom(false, name.as_bytes())?
                .reply()?
                .atom)
        };
        // Refuse a rectangular input fallback if the server has no ShapeInput.
        let shape = connection.shape_query_version()?.reply()?;
        ensure!(
            (shape.major_version, shape.minor_version) >= (1, 1),
            "X Shape 1.1 required"
        );
        let compositor = connection
            .get_selection_owner(atom(&format!("_NET_WM_CM_S{index}"))?)?
            .reply()?
            .owner;
        let formats = connection.render_query_pict_formats()?.reply()?;
        let argb = formats.screens[index]
            .depths
            .iter()
            .filter(|d| d.depth == 32)
            .flat_map(|d| d.visuals.iter())
            .find(|v| {
                formats.formats.iter().any(|f| {
                    f.id == v.format
                        && f.direct.alpha_mask == 255
                        && f.direct.alpha_shift == 24
                        && f.direct.red_shift == 16
                        && f.direct.green_shift == 8
                        && f.direct.blue_shift == 0
                })
            });
        let (depth, visual) = match argb {
            Some(v) if compositor != 0 || std::env::var_os("WAYLAND_DISPLAY").is_some() => {
                (32, v.visual)
            }
            _ => (screen.root_depth, screen.root_visual),
        };
        ensure!(matches!(depth, 24 | 32), "unsupported X11 depth {depth}");
        let colormap = connection.generate_id()?;
        connection
            .create_colormap(ColormapAlloc::NONE, colormap, root, visual)?
            .check()?;
        let pointer = connection.query_pointer(root)?.reply()?;
        let mut location = (pointer.root_x, pointer.root_y);
        if mode == CapsuleDisplayMode::ForegroundWindowScreen {
            let focus = connection.get_input_focus()?.reply()?.focus;
            if focus > 1
                && let Ok(geometry) = connection.get_geometry(focus)?.reply()
                && let Ok(point) = connection
                    .translate_coordinates(
                        focus,
                        root,
                        (geometry.width / 2) as i16,
                        (geometry.height / 2) as i16,
                    )?
                    .reply()
            {
                location = (point.dst_x, point.dst_y);
            }
        }
        let mut monitors = connection
            .randr_get_monitors(root, true)
            .ok()
            .and_then(|cookie| cookie.reply().ok())
            .map(|reply| reply.monitors)
            .unwrap_or_default();
        if monitors.is_empty() {
            monitors.push(x11rb::protocol::randr::MonitorInfo {
                width: screen.width_in_pixels,
                height: screen.height_in_pixels,
                primary: true,
                ..Default::default()
            });
        }
        let selected = monitors
            .iter()
            .position(|m| {
                mode != CapsuleDisplayMode::PrimaryScreen
                    && location.0 >= m.x
                    && location.1 >= m.y
                    && i32::from(location.0) < i32::from(m.x) + i32::from(m.width)
                    && i32::from(location.1) < i32::from(m.y) + i32::from(m.height)
            })
            .or_else(|| monitors.iter().position(|m| m.primary))
            .unwrap_or(0);
        let scale = std::env::var("GDK_SCALE")
            .ok()
            .and_then(|s| s.parse::<u32>().ok())
            .unwrap_or(1)
            .clamp(1, 4);
        let width = (WIDTH * scale) as u16;
        let height = (HEIGHT * scale) as u16;
        let mut windows = Vec::new();
        for (i, monitor) in monitors.iter().enumerate() {
            if mode != CapsuleDisplayMode::AllScreens && i != selected {
                continue;
            }
            let x = monitor.x + (monitor.width as i16 - width as i16) / 2;
            let y = monitor.y + monitor.height as i16 - height as i16 - 54 * scale as i16;
            let window = connection.generate_id()?;
            let attrs = CreateWindowAux::new()
                .background_pixel(0)
                .border_pixel(0)
                .colormap(colormap)
                .override_redirect(1)
                .event_mask(
                    EventMask::BUTTON_PRESS
                        | EventMask::BUTTON_RELEASE
                        | EventMask::POINTER_MOTION
                        | EventMask::LEAVE_WINDOW,
                );
            connection
                .create_window(
                    depth,
                    window,
                    root,
                    x,
                    y,
                    width,
                    height,
                    0,
                    WindowClass::INPUT_OUTPUT,
                    visual,
                    &attrs,
                )?
                .check()?;
            connection.change_property32(
                PropMode::REPLACE,
                window,
                AtomEnum::WM_HINTS,
                AtomEnum::WM_HINTS,
                &[1, 0, 0, 0, 0, 0, 0, 0, 0],
            )?;
            connection.change_property32(
                PropMode::REPLACE,
                window,
                atom("_NET_WM_WINDOW_TYPE")?,
                AtomEnum::ATOM,
                &[atom("_NET_WM_WINDOW_TYPE_NOTIFICATION")?],
            )?;
            connection.change_property32(
                PropMode::REPLACE,
                window,
                atom("_NET_WM_STATE")?,
                AtomEnum::ATOM,
                &[
                    atom("_NET_WM_STATE_ABOVE")?,
                    atom("_NET_WM_STATE_SKIP_TASKBAR")?,
                    atom("_NET_WM_STATE_SKIP_PAGER")?,
                ],
            )?;
            connection
                .shape_rectangles(
                    SO::SET,
                    SK::INPUT,
                    ClipOrdering::UNSORTED,
                    window,
                    0,
                    0,
                    &[],
                )?
                .check()?;
            windows.push(window);
        }
        let gc = connection.generate_id()?;
        connection
            .create_gc(gc, windows[0], &CreateGCAux::new())?
            .check()?;
        Ok(Self {
            connection,
            windows,
            gc,
            depth,
            scale,
            mapped: false,
            input: Vec::new(),
        })
    }
}

impl Surface for Overlay {
    fn scale(&self) -> u32 {
        self.scale
    }

    fn events(&mut self, pointer: &mut Pointer, session: SessionId, scene: &Scene) -> Result<()> {
        let scale = self.scale as f32;
        let position = |x: i16, y: i16| Some((x as f32 / scale, y as f32 / scale));
        while let Some(event) = self.connection.poll_for_event()? {
            match event {
                Event::MotionNotify(event) => {
                    pointer.position = position(event.event_x, event.event_y)
                }
                Event::LeaveNotify(_) => pointer.position = None,
                Event::ButtonPress(event) | Event::ButtonRelease(event) if event.detail == 1 => {
                    pointer.position = position(event.event_x, event.event_y);
                    pointer.button(
                        event.response_type & 0x7f == BUTTON_PRESS_EVENT,
                        session,
                        scene,
                    );
                }
                Event::Error(error) => anyhow::bail!("X11 capsule: {error:?}"),
                _ => {}
            }
        }
        Ok(())
    }

    fn present(&mut self, pixels: &[u8], hits: &[(Rect, Action)]) -> Result<()> {
        let scale = self.scale as f32;
        let input: Vec<_> = hits
            .iter()
            .map(|(rect, _)| Rectangle {
                x: (rect.x * scale).round() as i16,
                y: (rect.y * scale).round() as i16,
                width: (rect.w * scale).round() as u16,
                height: (rect.h * scale).round() as u16,
            })
            .collect();
        let width = (WIDTH * self.scale) as usize;
        let stride = width * 4;
        let rows = ((self.connection.maximum_request_bytes() - 64) / stride).max(1);
        let mut mask = Vec::new();
        if self.depth == 24 {
            // A non-composited desktop needs a real bounding shape, not a black ARGB canvas.
            for (y, row) in pixels.chunks_exact(stride).enumerate() {
                let alpha = if cfg!(target_endian = "little") { 3 } else { 0 };
                let mut x = 0;
                while x < width {
                    let start = x;
                    while x < width && row[x * 4 + alpha] >= 128 {
                        x += 1;
                    }
                    if x > start {
                        mask.push(Rectangle {
                            x: start as i16,
                            y: y as i16,
                            width: (x - start) as u16,
                            height: 1,
                        });
                    }
                    x += 1;
                }
            }
        }
        for &window in &self.windows {
            let connection = &self.connection;
            if self.input != input {
                connection.shape_rectangles(
                    SO::SET,
                    SK::INPUT,
                    ClipOrdering::UNSORTED,
                    window,
                    0,
                    0,
                    &input,
                )?;
            }
            if self.depth == 24 {
                connection.shape_rectangles(
                    SO::SET,
                    SK::BOUNDING,
                    ClipOrdering::UNSORTED,
                    window,
                    0,
                    0,
                    &mask,
                )?;
            }
            if !self.mapped {
                connection.map_window(window)?;
                connection.configure_window(
                    window,
                    &ConfigureWindowAux::new().stack_mode(StackMode::ABOVE),
                )?;
            }
            for (i, chunk) in pixels.chunks(stride * rows).enumerate() {
                connection.put_image(
                    ImageFormat::Z_PIXMAP,
                    window,
                    self.gc,
                    width as u16,
                    (chunk.len() / stride) as u16,
                    0,
                    (i * rows) as i16,
                    0,
                    self.depth,
                    chunk,
                )?;
            }
        }
        self.connection.flush()?;
        self.input = input;
        self.mapped = true;
        Ok(())
    }
}
