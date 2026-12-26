//! Native PulseAudio protocol output sink mute over one persistent local Unix socket.
//!
//! Keeps a single connection open for the lifetime of the mute guard and subscribes to
//! sink events so an external unmute immediately relinquishes restore ownership, even if
//! the user later re-mutes the sink before recording ends.

use std::ffi::CString;
use std::io::{self, Cursor, Read, Write};
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc, Arc,
};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use pulseaudio::protocol::{self, Command, CommandReply};

const STARTUP_BUDGET: Duration = Duration::from_millis(750);
const RESTORE_BUDGET: Duration = Duration::from_millis(750);
const CANCEL_POLL_SLICE: Duration = Duration::from_millis(10);
const CONNECT_RETRY_SLICE: Duration = Duration::from_millis(5);
const MAX_FRAME_BYTES: usize = protocol::MAX_MEMBLOCKQ_LENGTH;
const MAX_COOKIE_BYTES: u64 = 4096;

#[derive(Clone, Copy)]
struct Budgets {
    startup: Duration,
    restore: Duration,
}

impl Budgets {
    const DEFAULT: Self = Self {
        startup: STARTUP_BUDGET,
        restore: RESTORE_BUDGET,
    };
}

/// Output mute guard backed by one persistent PulseAudio native protocol session.
pub(super) struct PulseMute {
    wake_tx: UnixStream,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl PulseMute {
    pub(super) fn activate(
        socket: &Path,
        cancelled: &impl Fn() -> bool,
    ) -> Result<Option<Self>, String> {
        if cancelled() {
            return Ok(None);
        }
        let deadline = Instant::now() + Budgets::DEFAULT.startup;
        let cookie = read_cookie();
        let stream = match connect_unix_bounded(socket, deadline, cancelled) {
            Ok(stream) => stream,
            Err(ConnectError::Cancelled) => return Ok(None),
            Err(ConnectError::Failed(error)) => return Err(error),
        };
        activate_on_stream(stream, cookie, Budgets::DEFAULT, deadline, cancelled)
    }
}

impl Drop for PulseMute {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        let _ = self.wake_tx.write(&[1]);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn read_cookie() -> Vec<u8> {
    let Some(path) = pulseaudio::cookie_path_from_env() else {
        return Vec::new();
    };
    let Ok(metadata) = std::fs::metadata(&path) else {
        return Vec::new();
    };
    if !metadata.is_file() || metadata.len() > MAX_COOKIE_BYTES {
        return Vec::new();
    }
    let Ok(file) = std::fs::File::open(path) else {
        return Vec::new();
    };
    let mut cookie = Vec::with_capacity(metadata.len() as usize);
    match file.take(MAX_COOKIE_BYTES).read_to_end(&mut cookie) {
        Ok(_) => cookie,
        Err(_) => Vec::new(),
    }
}

enum ConnectError {
    Cancelled,
    Failed(String),
}

fn connect_unix_bounded(
    path: &Path,
    deadline: Instant,
    cancelled: &impl Fn() -> bool,
) -> Result<UnixStream, ConnectError> {
    use socket2::{Domain, SockAddr, Socket, Type};
    let failure =
        |e: io::Error| ConnectError::Failed(format!("connect to local PulseAudio: {}", e.kind()));
    let address = SockAddr::unix(path).map_err(failure)?;
    // On Linux a full AF_UNIX accept queue returns EAGAIN for a nonblocking
    // socket. Retry only until the startup budget expires or the owner cancels.
    loop {
        if cancelled() {
            return Err(ConnectError::Cancelled);
        }
        let remaining = deadline
            .checked_duration_since(Instant::now())
            .ok_or_else(|| ConnectError::Failed("PulseAudio connection timed out".into()))?;
        let socket = Socket::new(Domain::UNIX, Type::STREAM, None).map_err(failure)?;
        socket.set_nonblocking(true).map_err(failure)?;
        match socket.connect(&address) {
            Ok(()) => return Ok(std::os::fd::OwnedFd::from(socket).into()),
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                thread::sleep(remaining.min(CONNECT_RETRY_SLICE))
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(failure(e)),
        }
    }
}

fn poll_fds(fds: &mut [libc::pollfd], timeout_ms: libc::c_int) -> io::Result<usize> {
    loop {
        // SAFETY: `fds` points to `fds.len()` valid `pollfd` structs.
        let rc = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, timeout_ms) };
        if rc >= 0 {
            return Ok(rc as usize);
        }
        let err = io::Error::last_os_error();
        if err.kind() != io::ErrorKind::Interrupted {
            return Err(err);
        }
    }
}

fn duration_to_poll_ms(duration: Duration) -> libc::c_int {
    if duration.is_zero() {
        return 0;
    }
    duration.as_millis().clamp(1, libc::c_int::MAX as u128) as libc::c_int
}

fn protocol_error_label(err: &protocol::ProtocolError) -> &'static str {
    match err {
        protocol::ProtocolError::UnsupportedVersion(_) => "unsupported protocol version",
        protocol::ProtocolError::UnexpectedCommand(_) => "unexpected command",
        protocol::ProtocolError::Invalid(_) => "invalid message",
        protocol::ProtocolError::Io(_) => "io error",
        protocol::ProtocolError::Unimplemented(_, _) => "unimplemented command",
        protocol::ProtocolError::ServerError(_) => "server error",
        protocol::ProtocolError::Timeout => "server timeout",
    }
}

fn decode_reply<T: CommandReply>(body: &[u8], protocol_version: u16) -> Result<T, String> {
    let mut cursor = Cursor::new(body);
    let mut ts = protocol::TagStructReader::new(&mut cursor, protocol_version);
    ts.read::<T>().map_err(|err| {
        format!(
            "decode PulseAudio reply failed: {}",
            protocol_error_label(&err)
        )
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct TargetSink {
    index: u32,
    name: CString,
    owner_module_index: Option<u32>,
}

impl TargetSink {
    fn from_info(info: &protocol::SinkInfo) -> Result<Self, String> {
        if info.name.as_bytes().is_empty() {
            return Err("PulseAudio server reported an unnamed sink".into());
        }
        Ok(Self {
            index: info.index,
            name: info.name.clone(),
            owner_module_index: info.owner_module_index,
        })
    }

    fn matches(&self, info: &protocol::SinkInfo) -> bool {
        self.index == info.index
            && self.name == info.name
            && self.owner_module_index == info.owner_module_index
    }

    fn get_info_command(&self) -> Command {
        Command::GetSinkInfo(protocol::GetSinkInfo {
            index: Some(self.index),
            name: None,
        })
    }

    fn set_mute_command(&self, mute: bool) -> Command {
        Command::SetSinkMute(protocol::SetDeviceMuteParams {
            device_index: Some(self.index),
            device_name: None,
            mute,
        })
    }
}

#[derive(Debug)]
enum IncomingFrame {
    Reply {
        seq: u32,
        body: Vec<u8>,
    },
    Error {
        seq: u32,
        error: protocol::PulseError,
    },
    SubscribeEvent(protocol::SubscriptionEvent),
    Exit,
    Ignored,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SinkEvent {
    None,
    Changed,
    Removed,
}

fn classify_sink_event(frame: &IncomingFrame, target_index: u32) -> SinkEvent {
    let IncomingFrame::SubscribeEvent(event) = frame else {
        return SinkEvent::None;
    };
    if event.event_facility != protocol::SubscriptionEventFacility::Sink
        || event.index != Some(target_index)
    {
        return SinkEvent::None;
    }
    match event.event_type {
        protocol::SubscriptionEventType::Removed => SinkEvent::Removed,
        protocol::SubscriptionEventType::Changed | protocol::SubscriptionEventType::New => {
            SinkEvent::Changed
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ReadProgress {
    ReadMore,
    WouldBlock,
    Eof,
}

#[derive(Debug)]
enum FlushOutcome {
    Sent,
    CancelledNotStarted,
    CancelledPartial,
    FailedNotStarted(String),
    FailedPartial(String),
}

#[derive(Debug)]
enum WaitOutcome<T> {
    Value(T),
    Cancelled,
}

#[derive(Debug)]
enum RoundtripError {
    Server(protocol::PulseError),
    Disconnected,
    TimedOut,
    Protocol(String),
    Io(io::ErrorKind),
}

impl RoundtripError {
    fn into_message(self, context: &str) -> String {
        match self {
            Self::Server(err) => format!("{context} rejected by PulseAudio: {err:?}"),
            Self::Disconnected => format!("{context}: PulseAudio disconnected"),
            Self::TimedOut => format!("{context}: timed out"),
            Self::Protocol(msg) => format!("{context}: {msg}"),
            Self::Io(kind) => format!("{context}: socket error ({kind})"),
        }
    }
}

struct Connection {
    stream: UnixStream,
    protocol_version: u16,
    next_seq: u32,
    read_buf: Vec<u8>,
    write_buf: Vec<u8>,
    write_pos: usize,
}

impl Connection {
    fn new(stream: UnixStream) -> Result<Self, String> {
        stream
            .set_nonblocking(true)
            .map_err(|err| format!("set PulseAudio socket nonblocking failed: {}", err.kind()))?;
        Ok(Self {
            stream,
            protocol_version: protocol::MAX_VERSION,
            next_seq: 0,
            read_buf: Vec::with_capacity(4096),
            write_buf: Vec::with_capacity(256),
            write_pos: 0,
        })
    }

    fn raw_fd(&self) -> RawFd {
        self.stream.as_raw_fd()
    }

    fn has_unsent_bytes(&self) -> bool {
        self.write_pos < self.write_buf.len()
    }

    fn alloc_seq(&mut self) -> u32 {
        let seq = self.next_seq;
        self.next_seq = self.next_seq.wrapping_add(1);
        if self.next_seq == u32::MAX {
            self.next_seq = 0;
        }
        seq
    }

    fn enqueue_command(&mut self, command: &Command) -> Result<u32, String> {
        if self.has_unsent_bytes() {
            return Err("PulseAudio command queue already has unsent bytes".into());
        }
        let seq = self.alloc_seq();
        self.write_buf.clear();
        self.write_pos = 0;
        protocol::encode_command_message(&mut self.write_buf, seq, command, self.protocol_version)
            .map_err(|err| {
                format!(
                    "encode PulseAudio command failed: {}",
                    protocol_error_label(&err)
                )
            })?;
        Ok(seq)
    }

    fn flush_once(&mut self) -> Result<bool, io::Error> {
        while self.write_pos < self.write_buf.len() {
            match self.stream.write(&self.write_buf[self.write_pos..]) {
                Ok(0) => {
                    return Err(io::Error::new(
                        io::ErrorKind::WriteZero,
                        "PulseAudio socket write returned zero",
                    ));
                }
                Ok(n) => self.write_pos += n,
                Err(err) if err.kind() == io::ErrorKind::WouldBlock => return Ok(false),
                Err(err) => return Err(err),
            }
        }
        self.write_buf.clear();
        self.write_pos = 0;
        Ok(true)
    }

    fn finish_flush_error(&mut self, msg: String) -> FlushOutcome {
        if self.write_pos == 0 {
            self.write_buf.clear();
            FlushOutcome::FailedNotStarted(msg)
        } else {
            FlushOutcome::FailedPartial(msg)
        }
    }

    fn flush_until(&mut self, deadline: Instant, cancelled: &impl Fn() -> bool) -> FlushOutcome {
        loop {
            if cancelled() {
                return if self.write_pos == 0 {
                    self.write_buf.clear();
                    FlushOutcome::CancelledNotStarted
                } else {
                    FlushOutcome::CancelledPartial
                };
            }
            match self.flush_once() {
                Ok(true) => return FlushOutcome::Sent,
                Ok(false) => {}
                Err(err) => {
                    return self.finish_flush_error(format!(
                        "PulseAudio socket write failed: {}",
                        err.kind()
                    ));
                }
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return self.finish_flush_error("PulseAudio socket write timed out".into());
            }
            let mut pfd = [libc::pollfd {
                fd: self.raw_fd(),
                events: libc::POLLOUT,
                revents: 0,
            }];
            if let Err(err) = poll_fds(
                &mut pfd,
                duration_to_poll_ms(remaining.min(CANCEL_POLL_SLICE)),
            ) {
                return self.finish_flush_error(format!(
                    "poll PulseAudio socket write failed: {}",
                    err.kind()
                ));
            }
        }
    }

    fn read_once(&mut self) -> Result<ReadProgress, io::Error> {
        let mut chunk = [0u8; 4096];
        loop {
            match self.stream.read(&mut chunk) {
                Ok(0) => return Ok(ReadProgress::Eof),
                Ok(n) => {
                    self.read_buf.extend_from_slice(&chunk[..n]);
                    return Ok(ReadProgress::ReadMore);
                }
                Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
                Err(err) if err.kind() == io::ErrorKind::WouldBlock => {
                    return Ok(ReadProgress::WouldBlock);
                }
                Err(err) => return Err(err),
            }
        }
    }

    fn try_pop_frame(&mut self) -> Result<Option<IncomingFrame>, String> {
        if self.read_buf.len() < protocol::DESCRIPTOR_SIZE {
            return Ok(None);
        }
        let desc = protocol::read_descriptor(&mut Cursor::new(
            &self.read_buf[..protocol::DESCRIPTOR_SIZE],
        ))
        .map_err(|err| {
            format!(
                "read PulseAudio descriptor failed: {}",
                protocol_error_label(&err)
            )
        })?;
        let payload_len = desc.length as usize;
        if payload_len > MAX_FRAME_BYTES {
            return Err("PulseAudio frame exceeded maximum size".into());
        }
        let total = protocol::DESCRIPTOR_SIZE + payload_len;
        if self.read_buf.len() < total {
            return Ok(None);
        }

        let frame = if desc.channel != u32::MAX || !desc.flags.is_empty() {
            IncomingFrame::Ignored
        } else {
            let mut cursor = Cursor::new(&self.read_buf[protocol::DESCRIPTOR_SIZE..total]);
            match Command::read_tag_prefixed(&mut cursor, self.protocol_version) {
                Ok((seq, Command::Reply)) => {
                    let pos = cursor.position() as usize;
                    IncomingFrame::Reply {
                        seq,
                        body: cursor.into_inner()[pos..].to_vec(),
                    }
                }
                Ok((seq, Command::Error(error))) => IncomingFrame::Error { seq, error },
                Ok((_, Command::SubscribeEvent(event))) => IncomingFrame::SubscribeEvent(event),
                Ok((_, Command::Exit)) => IncomingFrame::Exit,
                Ok(_) | Err(protocol::ProtocolError::Unimplemented(_, _)) => IncomingFrame::Ignored,
                Err(err) => {
                    self.read_buf.drain(..total);
                    return Err(format!(
                        "decode PulseAudio command failed: {}",
                        protocol_error_label(&err)
                    ));
                }
            }
        };

        self.read_buf.drain(..total);
        Ok(Some(frame))
    }

    fn drain_nonblocking(
        &mut self,
        on_frame: &mut impl FnMut(IncomingFrame),
    ) -> Result<(), RoundtripError> {
        loop {
            while let Some(frame) = self.try_pop_frame().map_err(RoundtripError::Protocol)? {
                let is_exit = matches!(frame, IncomingFrame::Exit);
                on_frame(frame);
                if is_exit {
                    return Err(RoundtripError::Disconnected);
                }
            }
            match self.read_once() {
                Ok(ReadProgress::ReadMore) => continue,
                Ok(ReadProgress::WouldBlock) => return Ok(()),
                Ok(ReadProgress::Eof) => return Err(RoundtripError::Disconnected),
                Err(err) => return Err(RoundtripError::Io(err.kind())),
            }
        }
    }

    fn recv_reply_body(
        &mut self,
        expected_seq: u32,
        deadline: Instant,
        cancelled: &impl Fn() -> bool,
        on_other: &mut impl FnMut(&IncomingFrame) -> bool,
    ) -> Result<WaitOutcome<Vec<u8>>, RoundtripError> {
        loop {
            while let Some(frame) = self.try_pop_frame().map_err(RoundtripError::Protocol)? {
                match frame {
                    IncomingFrame::Reply { seq, body } if seq == expected_seq => {
                        return Ok(WaitOutcome::Value(body));
                    }
                    IncomingFrame::Error { seq, error } if seq == expected_seq => {
                        return Err(RoundtripError::Server(error));
                    }
                    IncomingFrame::Exit => return Err(RoundtripError::Disconnected),
                    other => {
                        if on_other(&other) {
                            return Ok(WaitOutcome::Cancelled);
                        }
                    }
                }
            }
            if cancelled() {
                return Ok(WaitOutcome::Cancelled);
            }
            match self.read_once() {
                Ok(ReadProgress::ReadMore) => continue,
                Ok(ReadProgress::Eof) => return Err(RoundtripError::Disconnected),
                Ok(ReadProgress::WouldBlock) => {}
                Err(err) => return Err(RoundtripError::Io(err.kind())),
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(RoundtripError::TimedOut);
            }
            let mut pfd = [libc::pollfd {
                fd: self.raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            }];
            poll_fds(
                &mut pfd,
                duration_to_poll_ms(remaining.min(CANCEL_POLL_SLICE)),
            )
            .map_err(|err| RoundtripError::Io(err.kind()))?;
        }
    }

    fn roundtrip_body(
        &mut self,
        command: &Command,
        deadline: Instant,
        cancelled: &impl Fn() -> bool,
        on_other: &mut impl FnMut(&IncomingFrame) -> bool,
    ) -> Result<WaitOutcome<Vec<u8>>, RoundtripError> {
        let seq = self
            .enqueue_command(command)
            .map_err(RoundtripError::Protocol)?;
        match self.flush_until(deadline, cancelled) {
            FlushOutcome::Sent => self.recv_reply_body(seq, deadline, cancelled, on_other),
            FlushOutcome::CancelledNotStarted | FlushOutcome::CancelledPartial => {
                Ok(WaitOutcome::Cancelled)
            }
            FlushOutcome::FailedNotStarted(msg) | FlushOutcome::FailedPartial(msg) => {
                Err(RoundtripError::Protocol(msg))
            }
        }
    }

    fn roundtrip_reply<T: CommandReply>(
        &mut self,
        command: &Command,
        deadline: Instant,
        cancelled: &impl Fn() -> bool,
        on_other: &mut impl FnMut(&IncomingFrame) -> bool,
    ) -> Result<WaitOutcome<T>, RoundtripError> {
        match self.roundtrip_body(command, deadline, cancelled, on_other)? {
            WaitOutcome::Value(body) => decode_reply::<T>(&body, self.protocol_version)
                .map(WaitOutcome::Value)
                .map_err(RoundtripError::Protocol),
            WaitOutcome::Cancelled => Ok(WaitOutcome::Cancelled),
        }
    }

    fn roundtrip_ack(
        &mut self,
        command: &Command,
        deadline: Instant,
        cancelled: &impl Fn() -> bool,
    ) -> Result<WaitOutcome<()>, RoundtripError> {
        self.roundtrip_body(command, deadline, cancelled, &mut |_| false)
            .map(|outcome| match outcome {
                WaitOutcome::Value(_) => WaitOutcome::Value(()),
                WaitOutcome::Cancelled => WaitOutcome::Cancelled,
            })
    }
}

fn activate_on_stream(
    stream: UnixStream,
    cookie: Vec<u8>,
    budgets: Budgets,
    deadline: Instant,
    cancelled: &impl Fn() -> bool,
) -> Result<Option<PulseMute>, String> {
    let mut conn = Connection::new(stream)?;
    if cancelled() {
        return Ok(None);
    }

    // 1. Handshake & protocol version negotiation.
    let auth = Command::Auth(protocol::AuthParams {
        version: protocol::MAX_VERSION,
        supports_shm: false,
        supports_memfd: false,
        cookie,
    });
    let auth_reply =
        match conn
            .roundtrip_reply::<protocol::AuthReply>(&auth, deadline, cancelled, &mut |_| false)
        {
            Ok(WaitOutcome::Value(reply)) => reply,
            Ok(WaitOutcome::Cancelled) => return Ok(None),
            Err(err) => return Err(err.into_message("PulseAudio auth")),
        };
    let negotiated = auth_reply.version.min(protocol::MAX_VERSION);
    if negotiated < protocol::MIN_VERSION {
        return Err(format!(
            "unsupported PulseAudio protocol version {negotiated}"
        ));
    }
    conn.protocol_version = negotiated;

    // 2. Register a minimal, privacy-safe client name.
    let mut props = protocol::Props::new();
    props.set(protocol::Prop::ApplicationName, c"OpenLess");
    match conn.roundtrip_reply::<protocol::SetClientNameReply>(
        &Command::SetClientName(props),
        deadline,
        cancelled,
        &mut |_| false,
    ) {
        Ok(WaitOutcome::Value(_)) => {}
        Ok(WaitOutcome::Cancelled) => return Ok(None),
        Err(err) => return Err(err.into_message("PulseAudio set client name")),
    }

    // 3. Subscribe to sink events BEFORE reading initial sink state so no
    //    change or removal can slip into a blind window before muting.
    match conn.roundtrip_ack(
        &Command::Subscribe(protocol::SubscriptionMask::SINK),
        deadline,
        cancelled,
    ) {
        Ok(WaitOutcome::Value(())) => {}
        Ok(WaitOutcome::Cancelled) => return Ok(None),
        Err(err) => return Err(err.into_message("PulseAudio subscribe sink events")),
    }

    // 4. Query the current default sink and capture its immutable session identity.
    let Some(initial_info) = query_default_sink(&mut conn, deadline, cancelled)? else {
        return Ok(None);
    };
    let target = TargetSink::from_info(&initial_info)?;
    if initial_info.muted || cancelled() {
        return Ok(None);
    }

    // 5. Re-check any sink event delivered between the initial query and muting.
    let mut pre_changed = false;
    let mut pre_removed = false;
    conn.drain_nonblocking(
        &mut |frame| match classify_sink_event(&frame, target.index) {
            SinkEvent::Removed => pre_removed = true,
            SinkEvent::Changed => pre_changed = true,
            SinkEvent::None => {}
        },
    )
    .map_err(|err| err.into_message("PulseAudio pre-mute check"))?;
    if pre_removed {
        return Err("PulseAudio sink disappeared before muting".into());
    }
    if pre_changed {
        let mut removed = false;
        let fresh = match conn.roundtrip_reply::<protocol::SinkInfo>(
            &target.get_info_command(),
            deadline,
            cancelled,
            &mut |frame| {
                removed = classify_sink_event(frame, target.index) == SinkEvent::Removed;
                removed
            },
        ) {
            Ok(WaitOutcome::Value(info)) => info,
            Ok(WaitOutcome::Cancelled) if removed => {
                return Err("PulseAudio sink disappeared before muting".into());
            }
            Ok(WaitOutcome::Cancelled) => return Ok(None),
            Err(err) => return Err(err.into_message("PulseAudio pre-mute re-read")),
        };
        if !target.matches(&fresh) {
            return Err("PulseAudio sink changed before muting".into());
        }
        if fresh.muted || cancelled() {
            return Ok(None);
        }
    }

    // 6. Send SetSinkMute(true) targeting the exact sink index.
    let mute_seq = conn.enqueue_command(&target.set_mute_command(true))?;
    match conn.flush_until(deadline, cancelled) {
        FlushOutcome::Sent => {}
        FlushOutcome::CancelledNotStarted | FlushOutcome::CancelledPartial => return Ok(None),
        FlushOutcome::FailedNotStarted(msg) | FlushOutcome::FailedPartial(msg) => return Err(msg),
    }

    // From this point on, the server may have muted the target sink. Any timeout,
    // cancellation, or read-back failure must read back and unwind the same sink.
    let mut removed = false;
    match conn.recv_reply_body(mute_seq, deadline, cancelled, &mut |frame| {
        removed = classify_sink_event(frame, target.index) == SinkEvent::Removed;
        removed
    }) {
        Ok(WaitOutcome::Value(_)) => {}
        Ok(WaitOutcome::Cancelled) if removed => {
            return Err("PulseAudio sink was removed during mute".into());
        }
        Ok(WaitOutcome::Cancelled) => {
            rollback_uncertain_mute(&mut conn, &target, Some(mute_seq), None, budgets.restore);
            return Ok(None);
        }
        Err(RoundtripError::Server(err)) => {
            return Err(format!("PulseAudio set sink mute rejected: {err:?}"));
        }
        Err(RoundtripError::Disconnected) => {
            return Err("PulseAudio disconnected during mute".into());
        }
        Err(err) => {
            rollback_uncertain_mute(&mut conn, &target, Some(mute_seq), None, budgets.restore);
            return Err(err.into_message("PulseAudio set sink mute"));
        }
    }

    // 7. Confirm on the same sink index that the mute took effect and the sink matches.
    let confirm_seq = match conn.enqueue_command(&target.get_info_command()) {
        Ok(seq) => seq,
        Err(err) => {
            rollback_uncertain_mute(&mut conn, &target, None, None, budgets.restore);
            return Err(err);
        }
    };
    match conn.flush_until(deadline, cancelled) {
        FlushOutcome::Sent => {}
        FlushOutcome::CancelledNotStarted => {
            rollback_uncertain_mute(&mut conn, &target, None, None, budgets.restore);
            return Ok(None);
        }
        FlushOutcome::FailedNotStarted(msg) => {
            rollback_uncertain_mute(&mut conn, &target, None, None, budgets.restore);
            return Err(msg);
        }
        FlushOutcome::CancelledPartial => {
            rollback_uncertain_mute(&mut conn, &target, None, Some(confirm_seq), budgets.restore);
            return Ok(None);
        }
        FlushOutcome::FailedPartial(msg) => {
            rollback_uncertain_mute(&mut conn, &target, None, Some(confirm_seq), budgets.restore);
            return Err(msg);
        }
    }

    let confirm_body = match conn.recv_reply_body(confirm_seq, deadline, cancelled, &mut |frame| {
        removed = classify_sink_event(frame, target.index) == SinkEvent::Removed;
        removed
    }) {
        Ok(WaitOutcome::Value(body)) => body,
        Ok(WaitOutcome::Cancelled) if removed => {
            return Err("PulseAudio sink was removed before mute confirmation".into());
        }
        Ok(WaitOutcome::Cancelled) => {
            rollback_uncertain_mute(&mut conn, &target, None, Some(confirm_seq), budgets.restore);
            return Ok(None);
        }
        Err(RoundtripError::Server(protocol::PulseError::NoEntity)) => {
            return Err("PulseAudio sink disappeared before mute confirmation".into());
        }
        Err(RoundtripError::Disconnected) => {
            return Err("PulseAudio disconnected before mute confirmation".into());
        }
        Err(err) => {
            rollback_uncertain_mute(&mut conn, &target, None, Some(confirm_seq), budgets.restore);
            return Err(err.into_message("PulseAudio confirm sink mute"));
        }
    };

    let confirmed = match decode_reply::<protocol::SinkInfo>(&confirm_body, conn.protocol_version) {
        Ok(info) => info,
        Err(err) => {
            rollback_uncertain_mute(&mut conn, &target, None, None, budgets.restore);
            return Err(err);
        }
    };
    if !target.matches(&confirmed) {
        return Err("PulseAudio sink identity changed during mute".into());
    }
    if !confirmed.muted {
        return Err("PulseAudio server did not confirm output mute".into());
    }
    if cancelled() {
        rollback_uncertain_mute(&mut conn, &target, None, None, budgets.restore);
        return Ok(None);
    }

    // 8. Hand off the persistent connection to the event-driven watcher thread.
    //    Pass `conn` via sync_channel after spawn succeeds so any spawn failure
    //    rolls back the mute synchronously on the same connection.
    let (wake_tx, wake_rx) = match create_wake_pair() {
        Ok(pair) => pair,
        Err(err) => {
            rollback_uncertain_mute(&mut conn, &target, None, None, budgets.restore);
            return Err(err);
        }
    };
    let stop = Arc::new(AtomicBool::new(false));
    let worker_stop = Arc::clone(&stop);
    let (conn_tx, conn_rx) = mpsc::sync_channel::<Connection>(1);
    let worker_target = target.clone();
    let restore_budget = budgets.restore;
    let worker = match thread::Builder::new()
        .name("openless-pulse-mute".into())
        .spawn(move || {
            if let Ok(conn) = conn_rx.recv() {
                watch_and_restore(conn, worker_target, wake_rx, worker_stop, restore_budget);
            }
        }) {
        Ok(worker) => worker,
        Err(err) => {
            rollback_uncertain_mute(&mut conn, &target, None, None, budgets.restore);
            return Err(format!(
                "spawn PulseAudio mute watcher failed: {}",
                err.kind()
            ));
        }
    };
    if let Err(mpsc::SendError(mut conn)) = conn_tx.send(conn) {
        let _ = worker.join();
        rollback_uncertain_mute(&mut conn, &target, None, None, budgets.restore);
        return Err("PulseAudio mute watcher exited before handoff".into());
    }

    Ok(Some(PulseMute {
        wake_tx,
        stop,
        worker: Some(worker),
    }))
}

fn create_wake_pair() -> Result<(UnixStream, UnixStream), String> {
    let (tx, rx) = UnixStream::pair()
        .map_err(|err| format!("create wake socket pair failed: {}", err.kind()))?;
    tx.set_nonblocking(true)
        .map_err(|err| format!("configure wake writer failed: {}", err.kind()))?;
    rx.set_nonblocking(true)
        .map_err(|err| format!("configure wake reader failed: {}", err.kind()))?;
    Ok((tx, rx))
}

fn query_default_sink(
    conn: &mut Connection,
    deadline: Instant,
    cancelled: &impl Fn() -> bool,
) -> Result<Option<protocol::SinkInfo>, String> {
    let by_alias = Command::GetSinkInfo(protocol::GetSinkInfo {
        index: None,
        name: Some(protocol::DEFAULT_SINK.to_owned()),
    });
    match conn.roundtrip_reply::<protocol::SinkInfo>(&by_alias, deadline, cancelled, &mut |_| false)
    {
        Ok(WaitOutcome::Value(info)) => Ok(Some(info)),
        Ok(WaitOutcome::Cancelled) => Ok(None),
        Err(RoundtripError::Server(
            protocol::PulseError::NoEntity | protocol::PulseError::Invalid,
        )) => {
            let server_info = match conn.roundtrip_reply::<protocol::ServerInfo>(
                &Command::GetServerInfo,
                deadline,
                cancelled,
                &mut |_| false,
            ) {
                Ok(WaitOutcome::Value(info)) => info,
                Ok(WaitOutcome::Cancelled) => return Ok(None),
                Err(err) => return Err(err.into_message("PulseAudio get server info")),
            };
            let Some(default_name) = server_info
                .default_sink_name
                .filter(|name| !name.as_bytes().is_empty())
            else {
                return Err("PulseAudio server reported no default sink".into());
            };
            let by_name = Command::GetSinkInfo(protocol::GetSinkInfo {
                index: None,
                name: Some(default_name),
            });
            match conn.roundtrip_reply::<protocol::SinkInfo>(
                &by_name,
                deadline,
                cancelled,
                &mut |_| false,
            ) {
                Ok(WaitOutcome::Value(info)) => Ok(Some(info)),
                Ok(WaitOutcome::Cancelled) => Ok(None),
                Err(err) => Err(err.into_message("PulseAudio get default sink")),
            }
        }
        Err(err) => Err(err.into_message("PulseAudio get default sink")),
    }
}

fn unmute_sink_logged(
    conn: &mut Connection,
    target: &TargetSink,
    deadline: Instant,
    context: &str,
) {
    let never = || false;
    match conn.roundtrip_ack(&target.set_mute_command(false), deadline, &never) {
        Ok(_)
        | Err(RoundtripError::Server(protocol::PulseError::NoEntity))
        | Err(RoundtripError::Disconnected) => {}
        Err(err) => log::warn!("[audio-mute] {}", err.into_message(context)),
    }
}

fn rollback_uncertain_mute(
    conn: &mut Connection,
    target: &TargetSink,
    pending_mute_seq: Option<u32>,
    pending_confirm_seq: Option<u32>,
    budget: Duration,
) {
    let deadline = Instant::now() + budget;
    let never = || false;

    if conn.has_unsent_bytes() && !matches!(conn.flush_until(deadline, &never), FlushOutcome::Sent)
    {
        log::warn!("[audio-mute] PulseAudio rollback pending write failed");
        return;
    }

    let check_seq = if let Some(seq) = pending_confirm_seq {
        seq
    } else {
        let Ok(seq) = conn.enqueue_command(&target.get_info_command()) else {
            return;
        };
        if !matches!(conn.flush_until(deadline, &never), FlushOutcome::Sent) {
            log::warn!("[audio-mute] PulseAudio rollback read-back write failed");
            return;
        }
        seq
    };

    let body = match conn.recv_reply_body(check_seq, deadline, &never, &mut |frame| {
        if classify_sink_event(frame, target.index) == SinkEvent::Removed {
            return true;
        }
        matches!(
            (pending_mute_seq, frame),
            (Some(mute_seq), IncomingFrame::Error { seq, .. }) if *seq == mute_seq
        )
    }) {
        Ok(WaitOutcome::Value(body)) => body,
        Ok(WaitOutcome::Cancelled)
        | Err(RoundtripError::Server(protocol::PulseError::NoEntity))
        | Err(RoundtripError::Disconnected) => return,
        Err(err) => {
            log::warn!(
                "[audio-mute] {}",
                err.into_message("PulseAudio rollback read-back")
            );
            return;
        }
    };

    let Ok(info) = decode_reply::<protocol::SinkInfo>(&body, conn.protocol_version) else {
        log::warn!("[audio-mute] PulseAudio rollback read-back decode failed");
        return;
    };
    if target.matches(&info) && info.muted {
        unmute_sink_logged(conn, target, deadline, "PulseAudio rollback unmute");
    }
}

fn watch_and_restore(
    mut conn: Connection,
    target: TargetSink,
    mut wake_rx: UnixStream,
    stop: Arc<AtomicBool>,
    restore_budget: Duration,
) {
    let mut probe_needed = false;
    let mut pending_probe_seq: Option<u32> = None;

    loop {
        // 1. Drain any already-buffered complete frames before deciding to poll.
        loop {
            match conn.try_pop_frame() {
                Ok(Some(frame)) => {
                    if !handle_watch_frame(
                        frame,
                        &target,
                        conn.protocol_version,
                        &mut probe_needed,
                        &mut pending_probe_seq,
                    ) {
                        return;
                    }
                }
                Ok(None) => break,
                Err(_) => return,
            }
        }

        if stop.load(Ordering::Acquire) {
            restore_on_drop(&mut conn, &target, pending_probe_seq, restore_budget);
            return;
        }

        // 2. If a target sink change was observed, issue one coalesced read-back.
        if probe_needed && pending_probe_seq.is_none() && !conn.has_unsent_bytes() {
            probe_needed = false;
            let Ok(seq) = conn.enqueue_command(&target.get_info_command()) else {
                return;
            };
            pending_probe_seq = Some(seq);
        }

        // 3. Flush outbound probe bytes non-blockingly.
        if conn.has_unsent_bytes() && conn.flush_once().is_err() {
            return;
        }

        // 4. Read any already-ready socket bytes non-blockingly before sleeping in poll.
        match conn.read_once() {
            Ok(ReadProgress::ReadMore) => continue,
            Ok(ReadProgress::Eof) | Err(_) => return,
            Ok(ReadProgress::WouldBlock) => {}
        }

        if stop.load(Ordering::Acquire) {
            restore_on_drop(&mut conn, &target, pending_probe_seq, restore_budget);
            return;
        }

        // 5. Block indefinitely in poll until the server sends data, the socket
        //    accepts more probe bytes, or Drop signals `wake_rx`.
        let sock_events = if conn.has_unsent_bytes() {
            libc::POLLIN | libc::POLLOUT
        } else {
            libc::POLLIN
        };
        let mut fds = [
            libc::pollfd {
                fd: conn.raw_fd(),
                events: sock_events,
                revents: 0,
            },
            libc::pollfd {
                fd: wake_rx.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            },
        ];
        if poll_fds(&mut fds, -1).is_err() {
            return;
        }
        if fds[1].revents != 0 {
            drain_wake(&mut wake_rx);
            if stop.load(Ordering::Acquire) {
                restore_on_drop(&mut conn, &target, pending_probe_seq, restore_budget);
                return;
            }
            if fds[1].revents & (libc::POLLHUP | libc::POLLERR | libc::POLLNVAL) != 0 {
                return;
            }
        }
        if fds[0].revents & libc::POLLNVAL != 0 {
            return;
        }
    }
}

/// Returns `true` to remain armed and keep watching, or `false` to relinquish
/// restore ownership permanently and exit the watcher.
fn handle_watch_frame(
    frame: IncomingFrame,
    target: &TargetSink,
    protocol_version: u16,
    probe_needed: &mut bool,
    pending_probe_seq: &mut Option<u32>,
) -> bool {
    match frame {
        IncomingFrame::SubscribeEvent(_) => match classify_sink_event(&frame, target.index) {
            SinkEvent::Removed => false,
            SinkEvent::Changed => {
                *probe_needed = true;
                true
            }
            SinkEvent::None => true,
        },
        IncomingFrame::Reply { seq, body } if *pending_probe_seq == Some(seq) => {
            *pending_probe_seq = None;
            decode_reply::<protocol::SinkInfo>(&body, protocol_version)
                .is_ok_and(|info| target.matches(&info) && info.muted)
        }
        IncomingFrame::Error { seq, .. } if *pending_probe_seq == Some(seq) => {
            *pending_probe_seq = None;
            false
        }
        IncomingFrame::Exit => false,
        IncomingFrame::Reply { .. } | IncomingFrame::Error { .. } | IncomingFrame::Ignored => true,
    }
}

fn drain_wake(wake_rx: &mut UnixStream) {
    let mut buf = [0u8; 64];
    loop {
        match wake_rx.read(&mut buf) {
            Ok(0) => break,
            Ok(_) => continue,
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        }
    }
}

fn restore_on_drop(
    conn: &mut Connection,
    target: &TargetSink,
    mut pending_probe_seq: Option<u32>,
    restore_budget: Duration,
) {
    let deadline = Instant::now() + restore_budget;
    let never = || false;

    // 1. Finish flushing any partially written probe frame so protocol framing stays intact.
    if conn.has_unsent_bytes() && !matches!(conn.flush_until(deadline, &never), FlushOutcome::Sent)
    {
        log::warn!("[audio-mute] PulseAudio restore aborted: pending write did not complete");
        return;
    }

    // 2. If a change-triggered read-back probe was already in flight when Drop arrived,
    //    inspect its result first so a concurrent unmute is never overwritten.
    if let Some(probe_seq) = pending_probe_seq.take() {
        let body = match conn.recv_reply_body(probe_seq, deadline, &never, &mut |frame| {
            classify_sink_event(frame, target.index) == SinkEvent::Removed
        }) {
            Ok(WaitOutcome::Value(body)) => body,
            Ok(WaitOutcome::Cancelled)
            | Err(RoundtripError::Server(protocol::PulseError::NoEntity))
            | Err(RoundtripError::Disconnected) => return,
            Err(err) => {
                log::warn!(
                    "[audio-mute] {}",
                    err.into_message("PulseAudio restore pending probe")
                );
                return;
            }
        };
        let Ok(info) = decode_reply::<protocol::SinkInfo>(&body, conn.protocol_version) else {
            log::warn!("[audio-mute] PulseAudio restore pending probe decode failed");
            return;
        };
        if !target.matches(&info) || !info.muted {
            return;
        }
    }

    // 3. Drain any queued events (e.g. sink removal or disconnect) before querying.
    let mut removed = false;
    if let Err(err) = conn.drain_nonblocking(&mut |frame| {
        if classify_sink_event(&frame, target.index) == SinkEvent::Removed {
            removed = true;
        }
    }) {
        if !matches!(err, RoundtripError::Disconnected) {
            log::warn!(
                "[audio-mute] {}",
                err.into_message("PulseAudio restore event drain")
            );
        }
        return;
    }
    if removed {
        return;
    }

    // 4. Authoritative live read-back on the original sink index before unmuting.
    let live_info = match conn.roundtrip_reply::<protocol::SinkInfo>(
        &target.get_info_command(),
        deadline,
        &never,
        &mut |frame| classify_sink_event(frame, target.index) == SinkEvent::Removed,
    ) {
        Ok(WaitOutcome::Value(info)) => info,
        Ok(WaitOutcome::Cancelled)
        | Err(RoundtripError::Server(protocol::PulseError::NoEntity))
        | Err(RoundtripError::Disconnected) => return,
        Err(err) => {
            log::warn!(
                "[audio-mute] {}",
                err.into_message("PulseAudio restore read-back")
            );
            return;
        }
    };
    if target.matches(&live_info) && live_info.muted {
        unmute_sink_logged(conn, target, deadline, "PulseAudio restore unmute");
    }
}

#[cfg(test)]
mod tests;
