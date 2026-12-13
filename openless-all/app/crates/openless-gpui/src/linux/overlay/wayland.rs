use super::{Action, Pointer, Rect, Scene, Surface};
use crate::platform_capsule::{HEIGHT, WIDTH};
use anyhow::{Context, Result, ensure};
use openless_core::{SessionId, shared_types::CapsuleDisplayMode};
use std::{
    fs::File,
    os::{
        fd::{AsFd, AsRawFd},
        unix::fs::FileExt,
    },
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use wayland_client::{
    Connection, Dispatch, EventQueue, QueueHandle, WEnum, delegate_noop,
    protocol::{
        wl_buffer, wl_compositor, wl_output, wl_pointer, wl_region, wl_registry, wl_seat, wl_shm,
        wl_shm_pool, wl_surface,
    },
};
use wayland_protocols_wlr::layer_shell::v1::client::{
    zwlr_layer_shell_v1 as shell, zwlr_layer_surface_v1 as layer,
};

#[derive(Default)]
struct State {
    compositor: Option<wl_compositor::WlCompositor>,
    shm: Option<wl_shm::WlShm>,
    shell: Option<shell::ZwlrLayerShellV1>,
    outputs: Vec<wl_output::WlOutput>,
    pointer: Option<wl_pointer::WlPointer>,
    events: Vec<Input>,
    configured: Vec<bool>,
    closed: bool,
    scale: u32,
}

enum Input {
    Move(f64, f64),
    Leave,
    Button(bool),
}

struct Buffer {
    file: File,
    buffer: wl_buffer::WlBuffer,
    busy: Arc<AtomicBool>,
}

struct Panel {
    surface: wl_surface::WlSurface,
    _layer: layer::ZwlrLayerSurfaceV1,
    buffers: Vec<Buffer>,
}

pub(super) struct Overlay {
    connection: Connection,
    queue: EventQueue<State>,
    state: State,
    panels: Vec<Panel>,
}

impl Overlay {
    pub(super) fn open(mode: CapsuleDisplayMode) -> Result<Self> {
        let connection = Connection::connect_to_env()?;
        let mut queue = connection.new_event_queue::<State>();
        let qh = queue.handle();
        let mut state = State {
            scale: 1,
            ..Default::default()
        };
        let _registry = connection.display().get_registry(&qh, ());
        queue.roundtrip(&mut state)?;
        let shell = state
            .shell
            .as_ref()
            .context("compositor does not offer wlr-layer-shell")?;
        let compositor = state.compositor.as_ref().context("wl_compositor v3")?;
        ensure!(state.shm.is_some(), "wl_shm unavailable");
        // Null output delegates placement to the compositor (usually the active output).
        let outputs: Vec<_> = match mode {
            CapsuleDisplayMode::AllScreens if !state.outputs.is_empty() => {
                state.outputs.iter().map(Some).collect()
            }
            CapsuleDisplayMode::PrimaryScreen => vec![state.outputs.first()],
            _ => vec![None],
        };
        let mut panels = Vec::new();
        for output in outputs {
            let surface = compositor.create_surface(&qh, ());
            let role = shell.get_layer_surface(
                &surface,
                output,
                shell::Layer::Overlay,
                env!("OPENLESS_APP_ID").into(),
                &qh,
                panels.len(),
            );
            role.set_keyboard_interactivity(layer::KeyboardInteractivity::None);
            role.set_anchor(layer::Anchor::Bottom);
            role.set_margin(0, 0, 54, 0);
            role.set_exclusive_zone(0);
            role.set_size(WIDTH, HEIGHT);
            let empty = compositor.create_region(&qh, ());
            surface.set_input_region(Some(&empty));
            empty.destroy();
            surface.commit();
            panels.push(Panel {
                surface,
                _layer: role,
                buffers: Vec::new(),
            });
        }
        state.configured.resize(panels.len(), false);
        queue.roundtrip(&mut state)?;
        ensure!(!state.closed, "layer surface refused");
        Ok(Self {
            connection,
            queue,
            state,
            panels,
        })
    }
}

impl Surface for Overlay {
    fn scale(&self) -> u32 {
        self.state.scale
    }

    fn events(&mut self, pointer: &mut Pointer, session: SessionId, scene: &Scene) -> Result<()> {
        self.queue.dispatch_pending(&mut self.state)?;
        if let Some(reader) = self.queue.prepare_read() {
            let mut fd = libc::pollfd {
                fd: reader.connection_fd().as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            };
            // SAFETY: one initialized pollfd, valid for the lifetime of the read guard.
            if unsafe { libc::poll(&mut fd, 1, 0) } > 0 {
                reader.read()?;
            }
        }
        self.queue.dispatch_pending(&mut self.state)?;
        ensure!(!self.state.closed, "layer surface closed");
        for event in self.state.events.drain(..) {
            match event {
                Input::Move(x, y) => pointer.position = Some((x as f32, y as f32)),
                Input::Leave => pointer.position = None,
                Input::Button(down) => pointer.button(down, session, scene),
            }
        }
        Ok(())
    }

    fn present(&mut self, pixels: &[u8], hits: &[(Rect, Action)]) -> Result<()> {
        let qh = self.queue.handle();
        let scale = self.state.scale as i32;
        let width = WIDTH as i32 * scale;
        let height = HEIGHT as i32 * scale;
        let region = self
            .state
            .compositor
            .as_ref()
            .unwrap()
            .create_region(&qh, ());
        for (rect, _) in hits {
            region.add(
                rect.x.round() as i32,
                rect.y.round() as i32,
                rect.w.round() as i32,
                rect.h.round() as i32,
            );
        }
        for (index, panel) in self.panels.iter_mut().enumerate() {
            if !self.state.configured[index] {
                continue;
            }
            // No reuse until wl_buffer.release. Drop frames under compositor backpressure.
            let slot = if let Some(buffer) = panel
                .buffers
                .iter()
                .find(|b| !b.busy.load(Ordering::Acquire))
            {
                buffer
            } else {
                if panel.buffers.len() >= 3 {
                    continue;
                }
                let file = tempfile::tempfile()?;
                file.set_len(pixels.len() as u64)?;
                let pool = self.state.shm.as_ref().unwrap().create_pool(
                    file.as_fd(),
                    pixels.len() as i32,
                    &qh,
                    (),
                );
                let busy = Arc::new(AtomicBool::new(false));
                let buffer = pool.create_buffer(
                    0,
                    width,
                    height,
                    width * 4,
                    wl_shm::Format::Argb8888,
                    &qh,
                    busy.clone(),
                );
                pool.destroy();
                panel.buffers.push(Buffer { file, buffer, busy });
                panel.buffers.last().unwrap()
            };
            slot.file.write_all_at(pixels, 0)?;
            slot.busy.store(true, Ordering::Release);
            panel.surface.set_buffer_scale(scale);
            panel.surface.set_input_region(Some(&region));
            panel.surface.attach(Some(&slot.buffer), 0, 0);
            panel.surface.damage(0, 0, WIDTH as i32, HEIGHT as i32);
            panel.surface.commit();
        }
        region.destroy();
        self.connection.flush()?;
        Ok(())
    }
}

impl Dispatch<wl_registry::WlRegistry, ()> for State {
    fn event(
        state: &mut Self,
        registry: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        let wl_registry::Event::Global {
            name,
            interface,
            version,
        } = event
        else {
            return;
        };
        match interface.as_str() {
            "wl_compositor" if version >= 3 => {
                state.compositor = Some(registry.bind(name, 3, qh, ()))
            }
            "wl_shm" => state.shm = Some(registry.bind(name, 1, qh, ())),
            "zwlr_layer_shell_v1" => state.shell = Some(registry.bind(name, 1, qh, ())),
            "wl_output" => state
                .outputs
                .push(registry.bind(name, version.min(2), qh, ())),
            "wl_seat" => {
                let _: wl_seat::WlSeat = registry.bind(name, version.min(5), qh, ());
            }
            _ => {}
        }
    }
}

impl Dispatch<wl_output::WlOutput, ()> for State {
    fn event(
        state: &mut Self,
        _: &wl_output::WlOutput,
        event: wl_output::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        // Supersample all panels at the highest advertised scale. The buffer pool
        // is fixed for the session, even when outputs change during recording.
        if let wl_output::Event::Scale { factor } = event
            && state.configured.iter().all(|ready| !ready)
        {
            state.scale = state.scale.max(factor.clamp(1, 4) as u32);
        }
    }
}

impl Dispatch<layer::ZwlrLayerSurfaceV1, usize> for State {
    fn event(
        state: &mut Self,
        role: &layer::ZwlrLayerSurfaceV1,
        event: layer::Event,
        index: &usize,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            layer::Event::Configure { serial, .. } => {
                role.ack_configure(serial);
                state.configured[*index] = true;
            }
            layer::Event::Closed => state.closed = true,
            _ => {}
        }
    }
}

impl Dispatch<wl_seat::WlSeat, ()> for State {
    fn event(
        state: &mut Self,
        seat: &wl_seat::WlSeat,
        event: wl_seat::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let wl_seat::Event::Capabilities {
            capabilities: WEnum::Value(caps),
        } = event
        {
            if caps.contains(wl_seat::Capability::Pointer) {
                state
                    .pointer
                    .get_or_insert_with(|| seat.get_pointer(qh, ()));
            } else {
                state.pointer = None;
                state.events.push(Input::Leave);
            }
        }
    }
}

impl Dispatch<wl_pointer::WlPointer, ()> for State {
    fn event(
        state: &mut Self,
        _: &wl_pointer::WlPointer,
        event: wl_pointer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let input = match event {
            wl_pointer::Event::Enter {
                surface_x,
                surface_y,
                ..
            }
            | wl_pointer::Event::Motion {
                surface_x,
                surface_y,
                ..
            } => Input::Move(surface_x, surface_y),
            wl_pointer::Event::Leave { .. } => Input::Leave,
            wl_pointer::Event::Button {
                button: 0x110,
                state: WEnum::Value(button),
                ..
            } => Input::Button(button == wl_pointer::ButtonState::Pressed),
            _ => return,
        };
        state.events.push(input);
    }
}

impl Dispatch<wl_buffer::WlBuffer, Arc<AtomicBool>> for State {
    fn event(
        _: &mut Self,
        _: &wl_buffer::WlBuffer,
        _: wl_buffer::Event,
        busy: &Arc<AtomicBool>,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        busy.store(false, Ordering::Release);
    }
}

delegate_noop!(State: ignore wl_compositor::WlCompositor);
delegate_noop!(State: ignore wl_shm::WlShm);
delegate_noop!(State: ignore wl_shm_pool::WlShmPool);
delegate_noop!(State: ignore wl_surface::WlSurface);
delegate_noop!(State: ignore wl_region::WlRegion);
delegate_noop!(State: ignore shell::ZwlrLayerShellV1);
