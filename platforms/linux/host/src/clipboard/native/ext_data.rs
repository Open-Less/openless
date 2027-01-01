use super::*;
use std::{
    collections::HashMap,
    io::{Read, Write},
    os::{
        fd::{AsFd, AsRawFd},
        unix::net::UnixStream,
    },
    sync::Arc,
    time::{Duration, Instant},
};
use wayland_client::{
    globals::{registry_queue_init, GlobalListContents},
    protocol::{wl_registry, wl_seat},
    Connection, Dispatch, EventQueue, Proxy, QueueHandle,
};
use wayland_protocols::ext::data_control::v1::client::{
    ext_data_control_device_v1 as device, ext_data_control_manager_v1 as manager,
    ext_data_control_offer_v1 as offer, ext_data_control_source_v1 as source,
};
const OWN: &str = "application/x-openless-clipboard";
const TEXT: &str = "text/plain;charset=utf-8";
#[derive(Default)]
struct State {
    revision: u64,
    selected: Option<offer::ExtDataControlOfferV1>,
    mimes: HashMap<wayland_client::backend::ObjectId, Vec<String>>,
    finished: bool,
}
pub(in crate::clipboard) struct Clipboard {
    connection: Connection,
    queue: EventQueue<State>,
    state: State,
    manager: manager::ExtDataControlManagerV1,
    device: device::ExtDataControlDeviceV1,
    source: Option<source::ExtDataControlSourceV1>,
}
impl Clipboard {
    pub fn connect() -> Option<Self> {
        let connection = Connection::connect_to_env().ok()?;
        let (globals, mut queue) = registry_queue_init::<State>(&connection).ok()?;
        let qh = queue.handle();
        let manager: manager::ExtDataControlManagerV1 = globals.bind(&qh, 1..=1, ()).ok()?;
        let seat: wl_seat::WlSeat = globals.bind(&qh, 1..=1, ()).ok()?;
        let device = manager.get_data_device(&seat, &qh, ());
        let mut state = State::default();
        queue.roundtrip(&mut state).ok()?;
        if state.finished {
            return None;
        }
        Some(Self {
            connection,
            queue,
            state,
            manager,
            device,
            source: None,
        })
    }
    pub(super) fn observed_revision(&mut self) -> Option<u64> {
        if let Some(reader) = self.queue.prepare_read() {
            let mut fd = libc::pollfd {
                fd: reader.connection_fd().as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            };
            if unsafe { libc::poll(&mut fd, 1, 0) } > 0 {
                if let Err(error) = reader.read() {
                    if !matches!(error, wayland_client::backend::WaylandError::Io(ref e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::Interrupted))
                    {
                        self.state.finished = true;
                    }
                }
            }
        }
        if self.queue.dispatch_pending(&mut self.state).is_err() || self.connection.flush().is_err()
        {
            self.state.finished = true;
        }
        (!self.state.finished).then_some(self.state.revision)
    }
    pub fn revision(&mut self) -> Option<u64> {
        self.queue.roundtrip(&mut self.state).ok()?;
        (!self.state.finished).then_some(self.state.revision)
    }
    pub fn clear_if_owned(&mut self, expected: &Receipt) -> bool {
        if !self.owns(expected) {
            return false;
        }
        self.device.set_selection(None);
        if let Some(old) = self.source.take() {
            old.destroy();
        }
        self.queue.roundtrip(&mut self.state).is_ok()
            && !self.state.finished
            && self.state.selected.is_none()
    }
    pub fn read(&mut self) -> Option<Snapshot> {
        self.queue.roundtrip(&mut self.state).ok()?;
        if self.state.finished {
            return None;
        }
        let revision = self.state.revision;
        let Some(offer) = self.state.selected.clone() else {
            return Some(Snapshot::empty(revision));
        };
        let mimes = self.state.mimes.get(&offer.id())?;
        if mimes.iter().any(|mime| mime == "x-kde-passwordManagerHint") {
            return Some(Snapshot::offer(revision, false, None, false));
        }
        if mimes.iter().any(|m| m == OWN) {
            return Some(Snapshot::offer(revision, true, None, false));
        }
        let text_only = super::plain_text_only(mimes);
        let mime = [
            "text/uri-list",
            "image/png",
            "image/jpeg",
            "image/tiff",
            TEXT,
            "text/plain",
        ]
        .into_iter()
        .find(|mime| mimes.iter().any(|m| m == mime));
        let Some(mime) = mime else {
            return Some(Snapshot::offer(revision, false, None, false));
        };
        let (mut reader, writer) = UnixStream::pair().ok()?;
        reader.set_nonblocking(true).ok()?;
        offer.receive(mime.into(), writer.as_fd());
        self.connection.flush().ok()?;
        drop(writer);
        let mut bytes = Vec::new();
        let deadline = Instant::now() + Duration::from_millis(150);
        loop {
            let remaining = deadline
                .saturating_duration_since(Instant::now())
                .as_millis();
            if remaining == 0 {
                return None;
            }
            let mut fd = libc::pollfd {
                fd: reader.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            };
            if unsafe { libc::poll(&mut fd, 1, remaining as i32) } <= 0 {
                return None;
            }
            let mut chunk = [0; 65536];
            match reader.read(&mut chunk) {
                Ok(0) => break,
                Ok(n) => {
                    bytes.extend_from_slice(&chunk[..n]);
                    if bytes.len() as u64 > openless_core::dictation_references::MAX_BYTES {
                        break;
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => continue,
                Err(_) => return None,
            }
        }
        self.queue.roundtrip(&mut self.state).ok()?;
        if self.state.revision != revision {
            return None;
        }
        Some(Snapshot::offer(
            revision,
            false,
            super::content(mime, bytes),
            text_only,
        ))
    }
    pub fn write(&mut self, text: String) -> Option<Receipt> {
        self.write_bytes(TEXT, text.into_bytes())
    }
    pub fn write_bytes(&mut self, mime: &str, bytes: Vec<u8>) -> Option<Receipt> {
        if self.state.finished {
            return None;
        }
        let qh = self.queue.handle();
        let source = self.manager.create_data_source(&qh, Arc::new(bytes));
        source.offer(mime.into());
        if mime == TEXT {
            source.offer("text/plain".into());
        }
        source.offer(OWN.into());
        let token = format!("{OWN};id={}", uuid::Uuid::new_v4());
        source.offer(token.clone());
        self.device.set_selection(Some(&source));
        if let Some(old) = self.source.replace(source) {
            old.destroy();
        }
        self.queue.roundtrip(&mut self.state).ok()?;
        let receipt = Receipt {
            revision: self.state.revision,
            token,
        };
        self.owns(&receipt).then_some(receipt)
    }
    pub(super) fn source_bytes(&self) -> Option<Arc<Vec<u8>>> {
        self.source.as_ref()?.data::<Arc<Vec<u8>>>().cloned()
    }
    pub fn owns(&mut self, receipt: &Receipt) -> bool {
        if self.queue.roundtrip(&mut self.state).is_err()
            || self.state.finished
            || self.state.revision != receipt.revision
        {
            return false;
        }
        self.state
            .selected
            .as_ref()
            .and_then(|offer| self.state.mimes.get(&offer.id()))
            .is_some_and(|mimes| {
                mimes.contains(&receipt.token) && mimes.iter().any(|mime| mime == OWN)
            })
    }
}
impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for State {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}
wayland_client::delegate_noop!(State: ignore wl_seat::WlSeat);
wayland_client::delegate_noop!(State: ignore manager::ExtDataControlManagerV1);
impl Dispatch<device::ExtDataControlDeviceV1, ()> for State {
    fn event(
        state: &mut Self,
        _: &device::ExtDataControlDeviceV1,
        event: device::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            device::Event::Selection { id } => {
                state.revision = state.revision.wrapping_add(1);
                if let Some(old) = state.selected.take() {
                    state.mimes.remove(&old.id());
                    old.destroy();
                }
                state.selected = id;
            }
            device::Event::Finished => state.finished = true,
            device::Event::PrimarySelection { id: Some(offer) } => {
                state.mimes.remove(&offer.id());
                offer.destroy();
            }
            _ => {}
        }
    }
    wayland_client::event_created_child!(State, device::ExtDataControlDeviceV1, [0 => (offer::ExtDataControlOfferV1, ())]);
}
impl Dispatch<offer::ExtDataControlOfferV1, ()> for State {
    fn event(
        state: &mut Self,
        proxy: &offer::ExtDataControlOfferV1,
        event: offer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let offer::Event::Offer { mime_type } = event {
            state.mimes.entry(proxy.id()).or_default().push(mime_type);
        }
    }
}
impl Dispatch<source::ExtDataControlSourceV1, Arc<Vec<u8>>> for State {
    fn event(
        _: &mut Self,
        _: &source::ExtDataControlSourceV1,
        event: source::Event,
        data: &Arc<Vec<u8>>,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let source::Event::Send { mime_type, fd } = event {
            let mut bytes = if mime_type == OWN {
                b"OpenLess".as_slice()
            } else {
                data.as_slice()
            };
            let mut file = std::fs::File::from(fd);
            let flags = unsafe { libc::fcntl(file.as_raw_fd(), libc::F_GETFL) };
            if flags < 0
                || unsafe { libc::fcntl(file.as_raw_fd(), libc::F_SETFL, flags | libc::O_NONBLOCK) }
                    < 0
            {
                return;
            }
            let deadline = Instant::now() + Duration::from_millis(750);
            while !bytes.is_empty() && Instant::now() < deadline {
                let mut fd = libc::pollfd {
                    fd: file.as_raw_fd(),
                    events: libc::POLLOUT,
                    revents: 0,
                };
                let remaining = deadline
                    .saturating_duration_since(Instant::now())
                    .as_millis() as i32;
                if unsafe { libc::poll(&mut fd, 1, remaining) } <= 0 {
                    break;
                }
                match file.write(bytes) {
                    Ok(0) => break,
                    Ok(n) => bytes = &bytes[n..],
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                    Err(_) => break,
                }
            }
        }
    }
}
