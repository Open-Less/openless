#[cfg(target_os = "linux")]
use cpal_linux as cpal;
#[cfg(not(target_os = "linux"))]
use cpal_native as cpal;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use openless_core::audio::{canonical_archive_pcm_len, read_canonical_archive_pcm_range};
use openless_core::history_retranscription::{find_recording_file, validate_session_uuid};
use serde::Deserialize;
use serde_json::{json, Value};
use std::fs::{self, File, OpenOptions};
use std::sync::atomic::{AtomicBool, AtomicI16, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

const SOURCE_RATE: u64 = 16_000;
const WINDOW_SAMPLES: usize = 32_768;
const READ_SAMPLES: usize = 8_192;

#[derive(Clone, Default)]
pub(crate) struct Playback {
    connection: Arc<Connection>,
}

#[derive(Default)]
struct Connection {
    worker: Mutex<Option<Worker>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Arguments {
    session_id: String,
    action: Action,
    position_ms: Option<u64>,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Action {
    Play,
    Pause,
    Resume,
    Seek,
    Stop,
    Status,
}

impl Playback {
    pub(crate) fn execute(
        &self,
        backend: &openless_core::OpenLessBackend,
        args: &Value,
    ) -> Result<Value, String> {
        let arguments =
            Arguments::deserialize(args).map_err(|_| "invalid playback arguments".to_string())?;
        validate_session_uuid(&arguments.session_id)
            .map_err(|_| "invalid playback session id".to_string())?;
        if matches!(arguments.action, Action::Seek) && arguments.position_ms.is_none()
            || !matches!(arguments.action, Action::Play | Action::Seek)
                && arguments.position_ms.is_some()
        {
            return Err("invalid playback position".into());
        }
        let mut worker = self
            .connection
            .worker
            .lock()
            .map_err(|_| "playback connection unavailable".to_string())?;
        let archive = if matches!(arguments.action, Action::Play) {
            Some(Archive::open(backend, &arguments.session_id)?)
        } else {
            None
        };
        if worker.is_none() {
            if !matches!(arguments.action, Action::Play) {
                return if matches!(arguments.action, Action::Status | Action::Stop) {
                    Ok(snapshot(&arguments.session_id, false, 0, 0, true))
                } else {
                    Err("playback session is not active".into())
                };
            }
            *worker = Some(Worker::start()?);
        }
        let (reply, result) = mpsc::sync_channel(1);
        worker
            .as_ref()
            .ok_or_else(|| "playback worker unavailable".to_string())?
            .sender
            .send(Work::Execute(Request {
                arguments,
                archive,
                reply,
            }))
            .map_err(|_| "playback worker unavailable".to_string())?;
        result
            .recv()
            .map_err(|_| "playback worker unavailable".to_string())?
    }
}

struct Archive {
    file: File,
    samples: u64,
}

impl Archive {
    fn open(backend: &openless_core::OpenLessBackend, session_id: &str) -> Result<Self, String> {
        let entry = backend
            .history_entry(session_id)
            .map_err(|_| "recording permission check failed".to_string())?
            .ok_or_else(|| "recording unavailable".to_string())?;
        if entry.id != session_id || entry.has_audio_recording != Some(true) {
            return Err("recording unavailable".into());
        }
        let unavailable = || "recording unavailable".to_string();
        let path = find_recording_file(backend.data_dir(), session_id)
            .map_err(|_| unavailable())?
            .ok_or_else(unavailable)?;
        let root = backend
            .data_dir()
            .canonicalize()
            .map_err(|_| unavailable())?;
        let relative = path
            .strip_prefix(backend.data_dir())
            .map_err(|_| unavailable())?;
        let expected = root.join(relative);
        if path.canonicalize().map_err(|_| unavailable())? != expected {
            return Err(unavailable());
        }
        let before = fs::symlink_metadata(&path).map_err(|_| unavailable())?;
        if !before.is_file() {
            return Err(unavailable());
        }
        let mut options = OpenOptions::new();
        options.read(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            options.custom_flags(0x0020_0000);
        }
        let mut file = options.open(&path).map_err(|_| unavailable())?;
        let opened = file.metadata().map_err(|_| unavailable())?;
        if !opened.is_file() || path.canonicalize().map_err(|_| unavailable())? != expected {
            return Err(unavailable());
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            if before.dev() != opened.dev() || before.ino() != opened.ino() {
                return Err(unavailable());
            }
        }
        let bytes = canonical_archive_pcm_len(&mut file)
            .map_err(|_| "invalid playback recording".to_string())?;
        if bytes == 0 {
            return Err("empty playback recording".into());
        }
        Ok(Self {
            file,
            samples: bytes / 2,
        })
    }
}

struct Request {
    arguments: Arguments,
    archive: Option<Archive>,
    reply: mpsc::SyncSender<Result<Value, String>>,
}

enum Work {
    Execute(Request),
    Close,
}

struct Worker {
    sender: mpsc::Sender<Work>,
    thread: Option<JoinHandle<()>>,
}

impl Worker {
    fn start() -> Result<Self, String> {
        let (sender, receiver) = mpsc::channel();
        let thread = thread::Builder::new()
            .name("recording-playback".into())
            .spawn(move || run(receiver))
            .map_err(|_| "could not start playback worker".to_string())?;
        Ok(Self {
            sender,
            thread: Some(thread),
        })
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.sender.send(Work::Close);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn run(receiver: mpsc::Receiver<Work>) {
    let mut active: Option<Recording> = None;
    loop {
        if let Some(recording) = active.as_mut() {
            recording.pump();
        }
        let work = if active
            .as_ref()
            .is_some_and(|recording| recording.output.is_some())
        {
            match receiver.recv_timeout(Duration::from_millis(10)) {
                Ok(work) => work,
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        } else {
            match receiver.recv() {
                Ok(work) => work,
                Err(_) => break,
            }
        };
        match work {
            Work::Close => break,
            Work::Execute(request) => {
                let result = apply(&mut active, request.arguments, request.archive);
                let _ = request.reply.send(result);
            }
        }
    }
}

fn apply(
    active: &mut Option<Recording>,
    arguments: Arguments,
    archive: Option<Archive>,
) -> Result<Value, String> {
    let matches_session = active
        .as_ref()
        .is_some_and(|recording| recording.session_id == arguments.session_id);
    if matches!(arguments.action, Action::Play) {
        let archive = archive.ok_or_else(|| "recording unavailable".to_string())?;
        *active = None;
        let mut recording = Recording {
            session_id: arguments.session_id,
            archive,
            position: 0,
            output: None,
            error: None,
        };
        recording.seek(arguments.position_ms.unwrap_or(0));
        let result = recording.start();
        *active = Some(recording);
        result?;
    } else if !matches_session {
        if matches!(arguments.action, Action::Status | Action::Stop) {
            return Ok(snapshot(&arguments.session_id, false, 0, 0, true));
        }
        return Err("playback session is not active".into());
    } else if matches!(arguments.action, Action::Stop) {
        let samples = active
            .as_ref()
            .map_or(0, |recording| recording.archive.samples);
        *active = None;
        return Ok(snapshot(&arguments.session_id, false, 0, samples, true));
    } else {
        let recording = active
            .as_mut()
            .ok_or_else(|| "playback session is not active".to_string())?;
        recording.refresh();
        match arguments.action {
            Action::Pause => recording.halt(),
            Action::Resume => recording.start()?,
            Action::Seek => {
                let playing = recording.output.is_some();
                recording.halt();
                recording.seek(arguments.position_ms.unwrap_or(0));
                if playing {
                    recording.start()?;
                }
            }
            Action::Status => {}
            Action::Play | Action::Stop => unreachable!(),
        }
    }
    let recording = active
        .as_mut()
        .ok_or_else(|| "playback session is not active".to_string())?;
    recording.refresh();
    if let Some(error) = recording.error {
        return Err(error.into());
    }
    Ok(snapshot(
        &recording.session_id,
        recording.output.is_some(),
        recording.position(),
        recording.archive.samples,
        recording.output.is_none() && recording.position() >= recording.archive.samples,
    ))
}

fn snapshot(session_id: &str, playing: bool, position: u64, samples: u64, finished: bool) -> Value {
    json!({
        "sessionId": session_id,
        "playing": playing,
        "positionMs": position * 1000 / SOURCE_RATE,
        "durationMs": samples * 1000 / SOURCE_RATE,
        "finished": finished,
    })
}

struct Recording {
    session_id: String,
    archive: Archive,
    position: u64,
    output: Option<Output>,
    error: Option<&'static str>,
}

impl Recording {
    fn position(&self) -> u64 {
        self.output.as_ref().map_or(self.position, |output| {
            output.buffer.position.load(Ordering::Acquire)
        })
    }

    fn seek(&mut self, milliseconds: u64) {
        self.position = (u128::from(milliseconds) * u128::from(SOURCE_RATE) / 1000)
            .min(u128::from(self.archive.samples)) as u64;
        self.error = None;
    }

    fn halt(&mut self) {
        if let Some(output) = self.output.take() {
            let buffer = output.buffer.clone();
            drop(output);
            self.position = buffer.position.load(Ordering::Acquire);
        }
    }

    fn refresh(&mut self) {
        if let Some(output) = self.output.as_ref() {
            if output.buffer.failed.load(Ordering::Acquire) {
                self.error = Some("audio output failed");
                self.halt();
            } else if output.buffer.finished.load(Ordering::Acquire) {
                self.halt();
            }
        }
    }

    fn pump(&mut self) {
        self.refresh();
        if let Some(output) = self.output.as_ref() {
            if let Err(error) = output.buffer.fill(&mut self.archive.file) {
                self.error = Some(error);
                self.halt();
            }
        }
    }

    fn start(&mut self) -> Result<(), String> {
        self.refresh();
        if self.output.is_some() {
            return Ok(());
        }
        self.error = None;
        if self.position >= self.archive.samples {
            return Ok(());
        }
        let result = Output::open(&mut self.archive, self.position);
        match result {
            Ok(output) => {
                self.output = Some(output);
                Ok(())
            }
            Err(error) => {
                self.error = Some(error);
                Err(error.into())
            }
        }
    }
}

struct Buffer {
    samples: Box<[AtomicI16]>,
    total: u64,
    position: AtomicU64,
    written: AtomicU64,
    enabled: AtomicBool,
    failed: AtomicBool,
    finished: AtomicBool,
}

impl Buffer {
    fn new(position: u64, total: u64) -> Self {
        Self {
            samples: (0..WINDOW_SAMPLES).map(|_| AtomicI16::new(0)).collect(),
            total,
            position: AtomicU64::new(position),
            written: AtomicU64::new(position),
            enabled: AtomicBool::new(false),
            failed: AtomicBool::new(false),
            finished: AtomicBool::new(false),
        }
    }

    fn fill(&self, file: &mut File) -> Result<(), &'static str> {
        let mut written = self.written.load(Ordering::Relaxed);
        let consumed = self.position.load(Ordering::Acquire).min(written);
        let free = WINDOW_SAMPLES as u64 - (written - consumed);
        let remaining = self.total - written;
        let available = if remaining <= free {
            remaining
        } else {
            free / READ_SAMPLES as u64 * READ_SAMPLES as u64
        };
        let end = written + available;
        while written < end {
            let count = (end - written).min(READ_SAMPLES as u64) as usize;
            let bytes = read_canonical_archive_pcm_range(file, written * 2, count * 2)
                .map_err(|_| "could not read playback recording")?;
            for pair in bytes.chunks_exact(2) {
                self.samples[written as usize % WINDOW_SAMPLES]
                    .store(i16::from_le_bytes([pair[0], pair[1]]), Ordering::Relaxed);
                written += 1;
            }
            self.written.store(written, Ordering::Release);
        }
        Ok(())
    }

    fn write<OutputSample>(
        &self,
        output: &mut [OutputSample],
        cursor: &mut u64,
        rate: u64,
        channels: usize,
    ) -> usize
    where
        OutputSample: cpal::SizedSample + cpal::FromSample<f32>,
    {
        output.fill(OutputSample::EQUILIBRIUM);
        if !self.enabled.load(Ordering::Acquire) || self.failed.load(Ordering::Acquire) {
            return 0;
        }
        let written = self.written.load(Ordering::Acquire);
        let mut frames = 0;
        for frame in output.chunks_exact_mut(channels) {
            let source = *cursor / rate;
            if source >= self.total {
                break;
            }
            let next = (source + 1).min(self.total - 1);
            if next >= written {
                break;
            }
            let first = self.samples[source as usize % WINDOW_SAMPLES].load(Ordering::Relaxed);
            let second = self.samples[next as usize % WINDOW_SAMPLES].load(Ordering::Relaxed);
            let fraction = (*cursor % rate) as f32 / rate as f32;
            let value =
                (f32::from(first) + (f32::from(second) - f32::from(first)) * fraction) / 32_768.0;
            frame.fill(OutputSample::from_sample(value));
            *cursor = (*cursor + SOURCE_RATE).min(self.total * rate);
            frames += 1;
        }
        self.position.store(*cursor / rate, Ordering::Release);
        frames
    }
}

struct Output {
    stream: cpal::Stream,
    buffer: Arc<Buffer>,
}

impl Output {
    fn open(archive: &mut Archive, position: u64) -> Result<Self, &'static str> {
        let device = cpal::default_host()
            .default_output_device()
            .ok_or("no audio output device")?;
        let supported = device
            .default_output_config()
            .map_err(|_| "could not configure audio output")?;
        #[cfg(target_os = "linux")]
        let rate = supported.sample_rate();
        #[cfg(not(target_os = "linux"))]
        let rate = supported.sample_rate().0;
        let channels = usize::from(supported.channels());
        if rate == 0 || channels == 0 {
            return Err("invalid audio output configuration");
        }
        let buffer = Arc::new(Buffer::new(position, archive.samples));
        buffer.fill(&mut archive.file)?;
        let config = supported.config();
        macro_rules! build {
            ($sample:ty) => {{
                let writer = buffer.clone();
                let errors = buffer.clone();
                let mut cursor = position * u64::from(rate);
                let mut drain_until = None;
                #[cfg(target_os = "linux")]
                let stream_config = config;
                #[cfg(not(target_os = "linux"))]
                let stream_config = &config;
                device.build_output_stream(
                    stream_config,
                    move |output: &mut [$sample], info: &cpal::OutputCallbackInfo| {
                        let frames = writer.write(output, &mut cursor, u64::from(rate), channels);
                        let timestamp = info.timestamp();
                        if let Some(deadline) = drain_until {
                            if timestamp.callback >= deadline {
                                writer.finished.store(true, Ordering::Release);
                            }
                        } else if cursor == writer.total * u64::from(rate) {
                            let tail = Duration::from_secs_f64(frames as f64 / f64::from(rate));
                            #[cfg(target_os = "linux")]
                            let deadline = timestamp.playback.checked_add(tail);
                            #[cfg(not(target_os = "linux"))]
                            let deadline = timestamp.playback.add(tail);
                            drain_until = deadline;
                            if deadline.is_none() {
                                writer.failed.store(true, Ordering::Release);
                            }
                        }
                    },
                    move |_| {
                        errors.failed.store(true, Ordering::Release);
                    },
                    None,
                )
            }};
        }
        let stream = match supported.sample_format() {
            cpal::SampleFormat::I8 => build!(i8),
            cpal::SampleFormat::I16 => build!(i16),
            cpal::SampleFormat::I32 => build!(i32),
            cpal::SampleFormat::I64 => build!(i64),
            cpal::SampleFormat::U8 => build!(u8),
            cpal::SampleFormat::U16 => build!(u16),
            cpal::SampleFormat::U32 => build!(u32),
            cpal::SampleFormat::U64 => build!(u64),
            cpal::SampleFormat::F32 => build!(f32),
            cpal::SampleFormat::F64 => build!(f64),
            #[cfg(target_os = "linux")]
            cpal::SampleFormat::I24 => build!(cpal::I24),
            #[cfg(target_os = "linux")]
            cpal::SampleFormat::U24 => build!(cpal::U24),
            _ => return Err("unsupported audio output format"),
        }
        .map_err(|_| "could not create audio output")?;
        let output = Self { stream, buffer };
        output.buffer.enabled.store(true, Ordering::Release);
        output
            .stream
            .play()
            .map_err(|_| "could not start audio output")?;
        Ok(output)
    }
}

impl Drop for Output {
    fn drop(&mut self) {
        self.buffer.enabled.store(false, Ordering::Release);
    }
}
