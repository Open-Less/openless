use std::{
    mem,
    ops::ControlFlow,
    ptr, slice,
    sync::{
        atomic::{AtomicU8, Ordering},
        mpsc::{channel, sync_channel, Receiver, Sender},
        Arc, Mutex,
    },
    thread::{self, JoinHandle},
    time::Duration,
};

use windows::Win32::{
    Foundation::{self, PROPERTYKEY, WAIT_OBJECT_0},
    Media::Audio,
    System::{Performance, SystemServices, Threading},
};

use super::{
    device::{Device, StreamTarget},
    logic::{self, BufferRelease, CaptureScratch, RawCapturePacket},
};
use crate::{
    host::{
        com, emit_error, equilibrium::fill_equilibrium, latch::Latch, try_emit_error,
        ErrorCallbackArc,
    },
    traits::StreamTrait,
    Data, Error, ErrorKind, FrameCount, InputCallbackInfo, InputStreamTimestamp,
    OutputCallbackInfo, OutputStreamTimestamp, ResultExt, SampleFormat, SampleRate, StreamConfig,
    StreamInstant,
};

const _: () = assert!(
    Audio::AUDCLNT_BUFFERFLAGS_DATA_DISCONTINUITY.0 as u32 == logic::CAPTURE_FLAG_DATA_DISCONTINUITY
);
const _: () = assert!(Audio::AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 == logic::CAPTURE_FLAG_SILENT);

/// Owns a kernel event, not a COM interface. The last owner closes the handle.
pub(super) struct OwnedEvent(Foundation::HANDLE);

// SAFETY: Windows event handles are process-wide synchronization objects, usable from
// any thread. No apartment-bound COM object is hidden in this wrapper.
unsafe impl Send for OwnedEvent {}
unsafe impl Sync for OwnedEvent {}

impl OwnedEvent {
    pub(super) fn new() -> Result<Self, windows::core::Error> {
        unsafe { Threading::CreateEventW(None, false, false, None).map(Self) }
    }

    pub(super) fn handle(&self) -> Foundation::HANDLE {
        self.0
    }
}

impl Drop for OwnedEvent {
    fn drop(&mut self) {
        unsafe {
            let _ = Foundation::CloseHandle(self.0);
        }
    }
}

/// Returns the current default audio endpoint for `flow`, or `None` if none exists.
///
/// Called only on the audio worker thread (never inside `IMMNotificationClient` callbacks)
/// when resolving whether a default-device change leaves a replacement endpoint or none.
fn get_current_default(flow: Audio::EDataFlow) -> Option<Audio::IMMDevice> {
    super::device::current_default_endpoint(flow)
}

/// Fires a Windows auto-reset event when the system default audio device changes.
///
/// Created, used, and destroyed strictly within the audio worker's COM apartment.
pub(crate) struct DefaultDeviceMonitor {
    enumerator: Audio::IMMDeviceEnumerator,
    client: Option<Audio::IMMNotificationClient>,
    // Borrowed from the registered callback, which owns the underlying event.
    event: Foundation::HANDLE,
    pub(crate) flow: Audio::EDataFlow,
    pub(crate) notification_flags: Arc<AtomicU8>,
    #[cfg(debug_assertions)]
    owner_thread: thread::ThreadId,
}

impl DefaultDeviceMonitor {
    pub fn new(
        enumerator: Audio::IMMDeviceEnumerator,
        flow: Audio::EDataFlow,
    ) -> Result<Self, Error> {
        let event = OwnedEvent::new().context("Failed to create default device monitor event")?;

        let notification_flags = Arc::new(AtomicU8::new(0));
        let event_handle = event.handle();
        let client: Audio::IMMNotificationClient = DefaultDeviceNotificationImpl {
            flow,
            event,
            notification_flags: notification_flags.clone(),
        }
        .into();

        unsafe {
            enumerator
                .RegisterEndpointNotificationCallback(&client)
                .map_err(Error::from)?;
        }

        Ok(Self {
            enumerator,
            client: Some(client),
            event: event_handle,
            flow,
            notification_flags,
            #[cfg(debug_assertions)]
            owner_thread: thread::current().id(),
        })
    }

    pub(crate) fn event_handle(&self) -> Foundation::HANDLE {
        self.event
    }

    /// Marks that the default endpoint already changed (e.g. between activation and
    /// monitor registration) and wakes the worker loop.
    pub(crate) fn notify_default_changed(&self) {
        self.notification_flags
            .fetch_or(logic::NOTIFY_DEFAULT_CHANGED, Ordering::Release);
        unsafe {
            let _ = Threading::SetEvent(self.event_handle());
        }
    }
}

impl Drop for DefaultDeviceMonitor {
    fn drop(&mut self) {
        #[cfg(debug_assertions)]
        debug_assert_eq!(self.owner_thread, thread::current().id());
        let Some(client) = self.client.take() else { return };
        // RegisterEndpointNotificationCallback borrows the interface without
        // AddRef. Only release our last reference after a successful unregister.
        // On failure Windows can still call the object, so keep the callback
        // and the event it owns alive together instead of leaving a dangling
        // pointer or signalling a recycled handle.
        if unsafe { self.enumerator.UnregisterEndpointNotificationCallback(&client) }.is_err() {
            mem::forget(client);
        }
    }
}

#[windows::core::implement(Audio::IMMNotificationClient)]
struct DefaultDeviceNotificationImpl {
    flow: Audio::EDataFlow,
    event: OwnedEvent,
    notification_flags: Arc<AtomicU8>,
}

impl Audio::IMMNotificationClient_Impl for DefaultDeviceNotificationImpl_Impl {
    fn OnDefaultDeviceChanged(
        &self,
        flow: Audio::EDataFlow,
        role: Audio::ERole,
        _pwstrdefaultdeviceid: &windows::core::PCWSTR,
    ) -> windows::core::Result<()> {
        if flow == self.flow && role == Audio::eConsole {
            self.notification_flags
                .fetch_or(logic::NOTIFY_DEFAULT_CHANGED, Ordering::Release);
            // SAFETY: the callback owns this event.
            unsafe {
                let _ = Threading::SetEvent(self.event.handle());
            }
        }
        Ok(())
    }

    fn OnDeviceStateChanged(
        &self,
        _pwstrdeviceid: &windows::core::PCWSTR,
        dwnewstate: Audio::DEVICE_STATE,
    ) -> windows::core::Result<()> {
        // `DEVICE_STATE_UNPLUGGED`: physical jack disconnected; endpoint still exists in the
        // collection but produces no audio. `OnDeviceRemoved` does *not* fire for this state.
        // `DEVICE_STATE_NOTPRESENT`: hardware absent; endpoint may persist as a ghost record.
        // `DEVICE_STATE_DISABLED`: device was manually disabled by the user.
        //
        // Never query or release MMDevice COM objects inside IMMNotificationClient callbacks;
        // let the audio worker check whether a replacement default still exists.
        let is_unavailable = dwnewstate == Audio::DEVICE_STATE_DISABLED
            || dwnewstate == Audio::DEVICE_STATE_NOTPRESENT
            || dwnewstate == Audio::DEVICE_STATE_UNPLUGGED;
        if is_unavailable {
            self.notification_flags
                .fetch_or(logic::NOTIFY_AVAILABILITY_CHANGED, Ordering::Release);
            // SAFETY: the callback owns this event.
            unsafe {
                let _ = Threading::SetEvent(self.event.handle());
            }
        }
        Ok(())
    }

    fn OnDeviceAdded(&self, _pwstrdeviceid: &windows::core::PCWSTR) -> windows::core::Result<()> {
        Ok(())
    }

    fn OnDeviceRemoved(&self, _pwstrdeviceid: &windows::core::PCWSTR) -> windows::core::Result<()> {
        // Defer checking whether a replacement default still exists to the audio worker thread.
        self.notification_flags
            .fetch_or(logic::NOTIFY_AVAILABILITY_CHANGED, Ordering::Release);
        // SAFETY: the callback owns this event.
        unsafe {
            let _ = Threading::SetEvent(self.event.handle());
        }
        Ok(())
    }

    fn OnPropertyValueChanged(
        &self,
        _pwstrdeviceid: &windows::core::PCWSTR,
        _key: &PROPERTYKEY,
    ) -> windows::core::Result<()> {
        Ok(())
    }
}

pub struct Stream {
    /// The high-priority audio processing thread calling callbacks.
    /// Option used for moving out in destructor.
    thread: Option<JoinHandle<()>>,

    // Commands processed by the `run()` method that is currently running.
    // Wrapped in `Mutex` so `Stream` is genuinely `Sync` without `unsafe impl Sync` over
    // `!Sync` `mpsc::Sender`. `pending_scheduled_event` is signalled after each command.
    commands: Mutex<Sender<Command>>,

    // Both the controller and worker retain this event until both have dropped, preventing
    // any use-after-close race even on self-join or worker error exit.
    pending_scheduled_event: Arc<OwnedEvent>,

    // Callback size in frames.
    period_frames: FrameCount,

    // QueryPerformanceFrequency result, cached at construction (constant for the system lifetime).
    qpc_frequency: u64,

    // Latch that ensures no callbacks fire before the caller receives the `Stream` handle.
    latch: Latch,
}

// Compile-time assertion that Stream is Send and Sync (automatically derived; no COM objects here).
crate::assert_stream_send!(Stream);
crate::assert_stream_sync!(Stream);

// Constructed, used, and destroyed exclusively within the audio worker.
// Intentionally !Send: none of its COM interfaces may cross into another thread.
struct RunContext {
    // Field declaration order is destruction order: stop and release `StreamInner` before
    // unregistering `DefaultDeviceMonitor`, and keep `_pending_scheduled_event` alive until
    // the worker can no longer wait on it.
    stream: StreamInner,
    _default_device_monitor: Option<DefaultDeviceMonitor>,
    handles: Vec<Foundation::HANDLE>,
    commands: Receiver<Command>,
    notification_flags: Option<Arc<AtomicU8>>,
    default_device_flow: Option<Audio::EDataFlow>,
    _pending_scheduled_event: Arc<OwnedEvent>,
}

pub enum Command {
    PlayStream,
    PauseStream,
    Terminate,
}

pub enum AudioClientFlow {
    Render {
        render_client: Audio::IAudioRenderClient,
    },
    Capture {
        capture_client: Audio::IAudioCaptureClient,
    },
}

pub struct StreamInner {
    // Field declaration order is destruction order: release all services before
    // the audio client, then close its event. All GetService/Release calls occur
    // in this same worker, including failed startup and callback unwinding.
    pub client_flow: AudioClientFlow,
    pub audio_clock: Audio::IAudioClock,
    pub audio_client: Audio::IAudioClient,
    // True if the stream is currently playing. False if paused.
    pub playing: bool,
    // Number of frames of audio data in the underlying buffer allocated by WASAPI.
    pub max_frames_in_buffer: FrameCount,
    // Callback size in frames.
    pub period_frames: FrameCount,
    // Number of bytes that each frame occupies.
    pub bytes_per_frame: u16,
    // The configuration with which the stream was created.
    pub config: StreamConfig,
    // The sample format with which the stream was created.
    pub sample_format: SampleFormat,
    // Hardware pipeline latency.
    pub stream_latency: Duration,
    #[cfg(debug_assertions)]
    pub owner_thread: thread::ThreadId,
    // Event that is signalled by WASAPI whenever audio data must be processed.
    pub(super) event: OwnedEvent,
}

impl Stream {
    pub(super) fn new_input<D>(
        target: StreamTarget,
        config: StreamConfig,
        sample_format: SampleFormat,
        mut data_callback: D,
        error_callback: ErrorCallbackArc,
    ) -> Result<Stream, Error>
    where
        D: FnMut(&Data, &InputCallbackInfo) + Send + 'static,
    {
        Self::spawn(
            "cpal_wasapi_in",
            move || {
                let device = Device::from_stream_target(&target)?;
                let (stream_inner, activated_default) =
                    device.build_input_stream_raw_inner(config, sample_format)?;
                let monitor = device.default_device_monitor(activated_default.as_ref())?;
                Ok((stream_inner, monitor))
            },
            move |context| run_input(context, &mut data_callback, &error_callback),
        )
    }

    pub(super) fn new_output<D>(
        target: StreamTarget,
        config: StreamConfig,
        sample_format: SampleFormat,
        mut data_callback: D,
        error_callback: ErrorCallbackArc,
    ) -> Result<Stream, Error>
    where
        D: FnMut(&mut Data, &OutputCallbackInfo) + Send + 'static,
    {
        Self::spawn(
            "cpal_wasapi_out",
            move || {
                let device = Device::from_stream_target(&target)?;
                let (stream_inner, activated_default) =
                    device.build_output_stream_raw_inner(config, sample_format)?;
                let monitor = device.default_device_monitor(activated_default.as_ref())?;
                Ok((stream_inner, monitor))
            },
            move |context| run_output(context, &mut data_callback, &error_callback),
        )
    }

    fn spawn(
        name: &str,
        build: impl FnOnce() -> Result<(StreamInner, Option<DefaultDeviceMonitor>), Error>
            + Send
            + 'static,
        run: impl FnOnce(RunContext) + Send + 'static,
    ) -> Result<Stream, Error> {
        let mut qpc_frequency: i64 = 0;
        unsafe {
            Performance::QueryPerformanceFrequency(&mut qpc_frequency)
                .context("QueryPerformanceFrequency failed")?;
        }
        if qpc_frequency <= 0 {
            return Err(Error::with_message(
                ErrorKind::BackendError,
                "QueryPerformanceFrequency returned non-positive frequency",
            ));
        }

        let pending_scheduled_event = Arc::new(
            OwnedEvent::new().context("Failed to create stream control event")?,
        );
        let worker_event = Arc::clone(&pending_scheduled_event);
        let (commands, receiver) = channel();
        let (ready, startup) = sync_channel(1);

        // The latch is released just before `Stream` is returned so the worker cannot fire any
        // callbacks before the caller has the handle.
        let mut latch = Latch::new();
        let waiter = latch.waiter();

        let thread = thread::Builder::new()
            .name(name.to_owned())
            .spawn(move || {
                // No COM interface has crossed the thread boundary. The TLS guard
                // outlives every worker stack value, including during panic unwinding.
                let initialized = com::try_com_initialized()
                    .map_err(Error::from)
                    .and_then(|()| build());
                let (stream, default_device_monitor) = match initialized {
                    Ok(pair) => pair,
                    Err(error) => {
                        let _ = ready.send(Err(error));
                        return;
                    }
                };
                let period_frames = stream.period_frames;
                let mut handles = vec![worker_event.handle(), stream.event.handle()];
                if let Some(ref monitor) = default_device_monitor {
                    handles.push(monitor.event_handle());
                }
                let notification_flags = default_device_monitor
                    .as_ref()
                    .map(|m| m.notification_flags.clone());
                let default_device_flow = default_device_monitor.as_ref().map(|m| m.flow);
                let context = RunContext {
                    stream,
                    _default_device_monitor: default_device_monitor,
                    handles,
                    commands: receiver,
                    notification_flags,
                    default_device_flow,
                    _pending_scheduled_event: worker_event,
                };
                // Report success only once Activate/Initialize/GetService/monitor succeeded.
                // If the builder went away or dropped the latch, dropping context releases
                // every COM interface on this thread before TLS COM cleanup.
                if ready.send(Ok(period_frames)).is_ok() && waiter.wait() {
                    run(context);
                }
            })
            .map_err(|e| {
                Error::with_message(
                    ErrorKind::ResourceExhausted,
                    format!("Failed to create audio thread: {e}"),
                )
            })?;

        latch.add_thread(thread.thread().clone());

        match startup.recv() {
            Ok(Ok(period_frames)) => {
                let stream = Stream {
                    thread: Some(thread),
                    commands: Mutex::new(commands),
                    pending_scheduled_event,
                    period_frames,
                    qpc_frequency: qpc_frequency as u64,
                    latch,
                };
                stream.signal_ready();
                Ok(stream)
            }
            Ok(Err(error)) => {
                drop(latch);
                let _ = thread.join();
                Err(error)
            }
            Err(_) => {
                drop(latch);
                let _ = thread.join();
                Err(Error::with_message(
                    ErrorKind::BackendError,
                    "WASAPI stream worker exited before reporting startup",
                ))
            }
        }
    }

    /// Releases the latch so the worker thread can begin processing audio callbacks.
    fn signal_ready(&self) {
        self.latch.release();
    }

    fn push_command(&self, command: Command) -> Result<(), Error> {
        let invalidated = || {
            Error::with_message(
                ErrorKind::StreamInvalidated,
                "Stream command channel closed",
            )
        };
        let sender = self
            .commands
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        sender.send(command).map_err(|_| invalidated())?;
        drop(sender);
        unsafe {
            Threading::SetEvent(self.pending_scheduled_event.handle()).map_err(|_| invalidated())?;
        }
        Ok(())
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        // Release the latch in case the stream is dropped before signal_ready() was called.
        self.signal_ready();

        let _ = self.push_command(Command::Terminate);
        // A failed callback can already have disconnected commands. Still join (except on
        // self-join); never skip cleanup or panic again while another panic is unwinding.
        if let Some(handle) = self.thread.take() {
            if handle.thread().id() != std::thread::current().id() {
                let _ = handle.join();
            }
        }
        // pending_scheduled_event closes only after both controller and worker drop it.
    }
}

impl StreamTrait for Stream {
    fn play(&self) -> Result<(), Error> {
        self.push_command(Command::PlayStream)
    }

    fn pause(&self) -> Result<(), Error> {
        self.push_command(Command::PauseStream)
    }

    fn now(&self) -> StreamInstant {
        let mut counter: i64 = 0;
        unsafe {
            Performance::QueryPerformanceCounter(&mut counter)
                .expect("QueryPerformanceCounter failed");
        }
        // Convert to 100-nanosecond units first, matching the precision of WASAPI QPCPosition
        // values delivered to callbacks. This keeps `now()` on the same 100 ns grid as
        // callback/capture/playback instants, avoiding false sub-100 ns deltas.
        let units_100ns = counter as u128 * 10_000_000 / self.qpc_frequency as u128;
        let nanos = units_100ns * 100;
        StreamInstant::new(
            (nanos / 1_000_000_000) as u64,
            (nanos % 1_000_000_000) as u32,
        )
    }

    fn buffer_size(&self) -> Result<FrameCount, Error> {
        Ok(self.period_frames)
    }
}

impl Drop for StreamInner {
    fn drop(&mut self) {
        #[cfg(debug_assertions)]
        debug_assert_eq!(self.owner_thread, thread::current().id());
        if self.playing {
            unsafe {
                let _ = self.audio_client.Stop();
            }
            self.playing = false;
        }
        // Fields release services/client/event here in declaration order, before worker TLS COM cleanup.
    }
}

// Process any pending commands that are queued within the `RunContext`.
// Returns `true` if the loop should continue running, `false` if it should terminate.
fn process_commands(run_context: &mut RunContext) -> Result<bool, Error> {
    // Process the pending commands.
    for command in run_context.commands.try_iter() {
        match command {
            Command::PlayStream => unsafe {
                if !run_context.stream.playing {
                    run_context
                        .stream
                        .audio_client
                        .Start()
                        .context("Failed to start audio client")?;
                    run_context.stream.playing = true;
                }
            },
            Command::PauseStream => unsafe {
                if run_context.stream.playing {
                    run_context
                        .stream
                        .audio_client
                        .Stop()
                        .context("Failed to stop audio client")?;
                    run_context.stream.playing = false;
                }
            },
            Command::Terminate => {
                return Ok(false);
            }
        }
    }

    Ok(true)
}

// Wait for any of the given handles to be signalled.
//
// Returns the index of the `handle` that was signalled, or an `Err` if
// `WaitForMultipleObjectsEx` fails.
//
// This is called when the `run` thread is ready to wait for the next event. The
// next event might be some command submitted by the user (the first handle) or
// might indicate that one of the streams is ready to deliver or receive audio.
fn wait_for_handle_signal(handles: &[Foundation::HANDLE]) -> Result<usize, Error> {
    debug_assert!(handles.len() <= SystemServices::MAXIMUM_WAIT_OBJECTS as usize);
    let result = unsafe {
        Threading::WaitForMultipleObjectsEx(
            handles,
            false,               // Don't wait for all, just wait for the first
            Threading::INFINITE, // TODO: allow setting a timeout
            false,               // irrelevant parameter here
        )
    };
    if result == Foundation::WAIT_FAILED {
        return Err(Error::with_message(
            ErrorKind::StreamInvalidated,
            "Failed to wait for audio event",
        ));
    }
    // Notifying the corresponding task handler.
    let handle_idx = (result.0 - WAIT_OBJECT_0.0) as usize;
    Ok(handle_idx)
}

// Get the number of available frames that are available for writing/reading.
#[inline]
fn get_available_frames(stream: &StreamInner) -> Result<FrameCount, Error> {
    unsafe {
        let padding = stream
            .audio_client
            .GetCurrentPadding()
            .context("Failed to get current padding")?;
        Ok(stream.max_frames_in_buffer - padding)
    }
}

fn run_input(
    mut run_ctxt: RunContext,
    data_callback: &mut dyn FnMut(&Data, &InputCallbackInfo),
    error_callback: &ErrorCallbackArc,
) {
    #[cfg(feature = "realtime")]
    if let Err(err) = boost_current_thread_priority(
        run_ctxt.stream.period_frames,
        run_ctxt.stream.config.sample_rate,
    ) {
        emit_error(error_callback, err);
    }
    #[cfg(not(feature = "realtime"))]
    boost_current_thread_priority_best_effort();

    let stream = &run_ctxt.stream;
    let max_bytes = (stream.max_frames_in_buffer as usize)
        .saturating_mul(stream.bytes_per_frame as usize);
    let mut scratch_buffer = CaptureScratch::with_byte_capacity(max_bytes);

    loop {
        match process_commands_and_await_signal(&mut run_ctxt, error_callback) {
            ControlFlow::Break(()) => break,
            ControlFlow::Continue(false) => continue,
            ControlFlow::Continue(true) => {}
        }
        let capture_client = match run_ctxt.stream.client_flow {
            AudioClientFlow::Capture { ref capture_client } => capture_client,
            _ => unreachable!(),
        };
        if let Err(err) = process_input(
            &run_ctxt.stream,
            capture_client,
            data_callback,
            error_callback,
            &mut scratch_buffer,
        ) {
            emit_error(error_callback, err);
            break;
        }
    }
}

fn run_output(
    mut run_ctxt: RunContext,
    data_callback: &mut dyn FnMut(&mut Data, &OutputCallbackInfo),
    error_callback: &ErrorCallbackArc,
) {
    #[cfg(feature = "realtime")]
    if let Err(err) = boost_current_thread_priority(
        run_ctxt.stream.period_frames,
        run_ctxt.stream.config.sample_rate,
    ) {
        emit_error(error_callback, err);
    }
    #[cfg(not(feature = "realtime"))]
    boost_current_thread_priority_best_effort();

    // The clock frequency is constant for the stream's lifetime.
    let clock_frequency = match unsafe { run_ctxt.stream.audio_clock.GetFrequency() }
        .context("Failed to get audio clock frequency")
    {
        Ok(0) => {
            emit_error(
                error_callback,
                Error::with_message(
                    ErrorKind::BackendError,
                    "IAudioClock::GetFrequency returned zero",
                ),
            );
            return;
        }
        Ok(frequency) => frequency,
        Err(err) => {
            emit_error(error_callback, err);
            return;
        }
    };
    let mut frames_written: u64 = 0;

    loop {
        match process_commands_and_await_signal(&mut run_ctxt, error_callback) {
            ControlFlow::Break(()) => break,
            ControlFlow::Continue(false) => continue,
            ControlFlow::Continue(true) => {}
        }
        let render_client = match run_ctxt.stream.client_flow {
            AudioClientFlow::Render { ref render_client } => render_client,
            _ => unreachable!(),
        };
        if let Err(err) = process_output(
            &run_ctxt.stream,
            render_client,
            data_callback,
            clock_frequency,
            &mut frames_written,
        ) {
            emit_error(error_callback, err);
            break;
        }
    }
}

/// Attempts to elevate the current thread to real-time or high-priority scheduling.
#[cfg(feature = "realtime")]
fn boost_current_thread_priority(
    period_frames: FrameCount,
    sample_rate: SampleRate,
) -> Result<(), Error> {
    match audio_thread_priority::promote_current_thread_to_real_time(period_frames, sample_rate) {
        Ok(_) => Ok(()),
        Err(_) => unsafe {
            let thread_handle = Threading::GetCurrentThread();
            Threading::SetThreadPriority(thread_handle, Threading::THREAD_PRIORITY_TIME_CRITICAL)
                .map_err(|err| {
                    Error::with_message(
                        ErrorKind::RealtimeDenied,
                        format!("Failed to promote audio thread to real-time priority: {err}"),
                    )
                })
        },
    }
}

/// Best-effort priority boost when the `realtime` feature is not enabled.
/// Always passes the current-thread pseudo-handle from `GetCurrentThread()`, never a thread ID.
#[cfg(not(feature = "realtime"))]
fn boost_current_thread_priority_best_effort() {
    unsafe {
        let thread_handle = Threading::GetCurrentThread();
        let _ = Threading::SetThreadPriority(
            thread_handle,
            Threading::THREAD_PRIORITY_TIME_CRITICAL,
        );
    }
}

// WASAPI never rebinds the IAudioClient, so report what's actually true instead of DeviceChanged.
fn drain_default_device_notification(
    run_context: &RunContext,
    error_callback: &ErrorCallbackArc,
) {
    let (Some(ref flags), Some(flow)) = (
        &run_context.notification_flags,
        run_context.default_device_flow,
    ) else {
        return;
    };
    let pending = flags.swap(0, Ordering::AcqRel);
    if let Some(kind) =
        logic::resolve_default_device_notification(pending, || get_current_default(flow).is_some())
    {
        emit_error(error_callback, kind.into());
    }
}

fn process_commands_and_await_signal(
    run_context: &mut RunContext,
    error_callback: &ErrorCallbackArc,
) -> ControlFlow<(), bool> {
    // Process queued commands.
    match process_commands(run_context) {
        Ok(true) => (),
        Ok(false) => return ControlFlow::Break(()),
        Err(err) => {
            emit_error(error_callback, err);
            return ControlFlow::Break(());
        }
    };

    drain_default_device_notification(run_context, error_callback);

    // Wait for any of the handles to be signalled.
    let handle_idx = match wait_for_handle_signal(&run_context.handles) {
        Ok(idx) => idx,
        Err(err) => {
            emit_error(error_callback, err);
            return ControlFlow::Break(());
        }
    };

    // Handle layout: 0 = pending_scheduled_event (commands), 1 = WASAPI audio event,
    // 2+ = default-device change event (only present for default-device streams).
    // Continue(true)  = audio event fired, proceed to process audio this iteration.
    // Continue(false) = command or device-change event, loop around and wait again.
    if handle_idx >= 2 {
        drain_default_device_notification(run_context, error_callback);
        return ControlFlow::Continue(false);
    }
    ControlFlow::Continue(handle_idx != 0)
}

// The loop for processing pending input data.
fn process_input(
    stream: &StreamInner,
    capture_client: &Audio::IAudioCaptureClient,
    data_callback: &mut dyn FnMut(&Data, &InputCallbackInfo),
    error_callback: &ErrorCallbackArc,
    scratch_buffer: &mut CaptureScratch,
) -> Result<(), Error> {
    unsafe {
        logic::process_capture_packets(
            stream.bytes_per_frame,
            stream.sample_format,
            scratch_buffer,
            || capture_client.GetNextPacketSize().map_err(Error::from),
            || {
                let mut buffer: *mut u8 = ptr::null_mut();
                let mut frames_available: u32 = 0;
                let mut flags: u32 = 0;
                let mut qpc_position: u64 = 0;
                let mut device_position: u64 = 0;
                capture_client
                    .GetBuffer(
                        &mut buffer,
                        &mut frames_available,
                        &mut flags,
                        Some(&mut device_position),
                        Some(&mut qpc_position),
                    )
                    .map_err(Error::from)?;
                Ok(RawCapturePacket {
                    buffer,
                    frames_available,
                    flags,
                    device_position,
                    qpc_position,
                })
            },
            |frames| {
                capture_client
                    .ReleaseBuffer(frames)
                    .context("Failed to release capture buffer")
            },
            |qpc_position| input_timestamp(stream, qpc_position),
            data_callback,
            |err| {
                let _ = try_emit_error(error_callback, err);
            },
        )
    }
}

// The loop for writing output data.
fn process_output(
    stream: &StreamInner,
    render_client: &Audio::IAudioRenderClient,
    data_callback: &mut dyn FnMut(&mut Data, &OutputCallbackInfo),
    clock_frequency: u64,
    frames_written: &mut u64,
) -> Result<(), Error> {
    // The number of frames available for writing.
    let frames_available = match get_available_frames(stream)? {
        0 => return Ok(()), // TODO: Can this happen?
        n => n,
    };

    unsafe {
        let buffer = render_client.GetBuffer(frames_available)?;

        let packet = BufferRelease::new(|aborted| {
            let flags = if aborted {
                Audio::AUDCLNT_BUFFERFLAGS_SILENT.0 as u32
            } else {
                0
            };
            render_client.ReleaseBuffer(frames_available, flags)
        });

        if buffer.is_null() {
            return Err(Error::with_message(
                ErrorKind::BackendError,
                "WASAPI render buffer pointer was null",
            ));
        }

        let byte_count = frames_available as usize * stream.bytes_per_frame as usize;
        let buffer_slice = std::slice::from_raw_parts_mut(buffer, byte_count);
        fill_equilibrium(buffer_slice, stream.sample_format);

        let data = buffer as *mut ();
        let len = byte_count / stream.sample_format.sample_size();
        let mut data = Data::from_parts(data, len, stream.sample_format);
        let sample_rate = stream.config.sample_rate;
        let timestamp = output_timestamp(stream, sample_rate, clock_frequency, *frames_written)?;
        let info = OutputCallbackInfo { timestamp };
        data_callback(&mut data, &info);

        if stream.sample_format == SampleFormat::I24 {
            // WASAPI stores i24 in the upper bits
            #[expect(
                clippy::cast_ptr_alignment,
                reason = "WASAPI guarantees the buffer to be aligned to a frame boundary"
            )]
            let buffer_slice_i32 = slice::from_raw_parts_mut(buffer.cast::<i32>(), len);
            for sample in buffer_slice_i32 {
                *sample <<= 8;
            }
        }

        packet.finish()?;

        *frames_written += frames_available as u64;
    }

    Ok(())
}

/// Reads the stream's `IAudioClock` in a single `GetPosition` call, returning the callback
/// [`StreamInstant`] together with the device position from that same snapshot.
#[inline]
fn clock_position(stream: &StreamInner) -> Result<(StreamInstant, u64), Error> {
    let mut position: u64 = 0;
    let mut qpc_position: u64 = 0;
    unsafe {
        stream
            .audio_clock
            .GetPosition(&mut position, Some(&mut qpc_position))
            .context("Failed to get clock position")?;
    };
    // The `qpc_position` is in 100-nanosecond units.
    let nanos = qpc_position as u128 * 100;
    let instant = StreamInstant::new(
        (nanos / 1_000_000_000) as u64,
        (nanos % 1_000_000_000) as u32,
    );
    Ok((instant, position))
}

/// Produce the input stream timestamp.
///
/// `buffer_qpc_position` is the `qpc_position` returned via the `GetBuffer` call on the capture
/// client. It represents the instant at which the first sample of the retrieved buffer was
/// captured.
#[inline]
fn input_timestamp(
    stream: &StreamInner,
    buffer_qpc_position: u64,
) -> Result<InputStreamTimestamp, Error> {
    // The `qpc_position` is in 100-nanosecond units.
    let nanos = buffer_qpc_position as u128 * 100;
    let capture = StreamInstant::new(
        (nanos / 1_000_000_000) as u64,
        (nanos % 1_000_000_000) as u32,
    );
    let (callback, _position) = clock_position(stream)?;
    Ok(InputStreamTimestamp { capture, callback })
}

/// Produce the output stream timestamp.
///
/// `sample_rate` is the rate at which audio frames are processed by the device.
///
/// `clock_frequency` is the device clock's constant tick rate, used to convert the reported clock
/// position into a played-out duration.
///
/// `frames_written` is the running total of frames submitted to the render buffer so far, used to
/// derive how much audio is buffered ahead of the device position.
#[inline]
fn output_timestamp(
    stream: &StreamInner,
    sample_rate: SampleRate,
    clock_frequency: u64,
    frames_written: u64,
) -> Result<OutputStreamTimestamp, Error> {
    let (callback, position) = clock_position(stream)?;
    // `buffered` is the amount of audio we've already submitted that has not yet been consumed by
    // the device at this instant; it determines when the next written frame will be heard.
    let consumed_nanos = position as u128 * 1_000_000_000 / clock_frequency as u128;
    let written_nanos = frames_written as u128 * 1_000_000_000 / sample_rate as u128;
    let buffered_nanos =
        u64::try_from(written_nanos.saturating_sub(consumed_nanos)).unwrap_or(u64::MAX);
    let buffered = Duration::from_nanos(buffered_nanos);

    let playback = callback + (buffered + stream.stream_latency);
    Ok(OutputStreamTimestamp { callback, playback })
}

#[cfg(test)]
mod lifecycle_tests {
    use super::*;
    use windows::Win32::System::Com::{CoGetApartmentType, APTTYPE, APTTYPEQUALIFIER};

    #[test]
    fn startup_failure_is_returned_after_worker_cleanup() {
        let caller = thread::current().id();
        let (tx, rx) = channel();
        struct BeforeComCleanup(Sender<thread::ThreadId>);
        impl Drop for BeforeComCleanup {
            fn drop(&mut self) {
                let mut apartment = APTTYPE::default();
                let mut qualifier = APTTYPEQUALIFIER::default();
                unsafe { CoGetApartmentType(&mut apartment, &mut qualifier) }
                    .expect("worker values must drop before COM is uninitialized");
                self.0.send(thread::current().id()).unwrap();
            }
        }
        let result = Stream::spawn(
            "cpal_startup_failure_test",
            move || {
                let _cleanup = BeforeComCleanup(tx);
                Err(Error::new(ErrorKind::UnsupportedConfig))
            },
            |_| panic!("a failed stream must not enter its callback loop"),
        );
        assert!(matches!(
            result,
            Err(err) if err.kind() == ErrorKind::UnsupportedConfig
        ));
        assert_ne!(rx.recv().unwrap(), caller);
    }

    #[test]
    fn acquired_packet_releases_once_on_success_error_and_unwind() {
        use std::cell::RefCell;
        use std::panic::{catch_unwind, AssertUnwindSafe};
        let releases = RefCell::new(Vec::new());
        BufferRelease::new(|aborted| -> Result<(), windows::core::Error> {
            releases.borrow_mut().push(aborted);
            Ok(())
        })
        .finish()
        .unwrap();
        let failed = BufferRelease::new(|aborted| -> Result<(), windows::core::Error> {
            releases.borrow_mut().push(aborted);
            Err(windows::core::Error::from_hresult(Foundation::E_FAIL))
        })
        .finish();
        assert!(failed.is_err());
        let panic = catch_unwind(AssertUnwindSafe(|| {
            let _packet = BufferRelease::new(|aborted| -> Result<(), windows::core::Error> {
                releases.borrow_mut().push(aborted);
                Ok(())
            });
            panic!("callback failure while a packet is acquired");
        }));
        assert!(panic.is_err());
        assert_eq!(*releases.borrow(), [false, false, true]);
    }

    #[test]
    fn missing_endpoint_hresult_reaches_the_builder_as_device_not_available() {
        let result = Stream::spawn(
            "cpal_missing_endpoint_test",
            || {
                Err(Error::from(windows::core::Error::from_hresult(
                    Foundation::ERROR_NOT_FOUND.to_hresult(),
                )))
            },
            |_| panic!("a missing endpoint cannot start a stream"),
        );
        assert!(matches!(
            result,
            Err(err) if err.kind() == ErrorKind::DeviceNotAvailable
        ));
    }

    #[test]
    fn unresolved_endpoint_propagates_native_failure_without_callbacks() {
        // Only Windows can issue an endpoint ID. A synthetic ID can fail
        // earlier than E_NOTFOUND, especially on a server without audio.
        let id: Vec<u16> = "openless-invalid-endpoint-id"
            .encode_utf16()
            .chain(Some(0))
            .collect();
        let failure = Device::from_id(&id)
            .err()
            .expect("the synthetic endpoint must not exist");
        let expected = Error::from(failure);
        let (tx, rx) = channel();
        let error_tx = tx.clone();
        let error_callback: ErrorCallbackArc = Arc::new(Mutex::new(move |_| {
            error_tx.send("error").unwrap();
        }));
        let result = Stream::new_input(
            StreamTarget::Specific(id),
            StreamConfig {
                channels: 1,
                sample_rate: 16_000,
                buffer_size: crate::BufferSize::Default,
            },
            SampleFormat::F32,
            move |_, _| tx.send("data").unwrap(),
            error_callback,
        );
        assert_eq!(result.err(), Some(expected));
        assert_eq!(rx.try_iter().next(), None);
    }

    #[test]
    fn startup_panic_returns_an_error_instead_of_panicking_in_drop() {
        let result = Stream::spawn(
            "cpal_startup_panic_test",
            || panic!("intentional startup panic"),
            |_| panic!("startup never completed"),
        );
        assert!(matches!(
            result,
            Err(err) if err.kind() == ErrorKind::BackendError
        ));
    }
}
