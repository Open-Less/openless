//! One passive microphone meter per desktop process. The UI owns a reader,
//! the worker owns the stream, and both capture entry points can revoke it.
#[cfg(any(target_os = "macos", windows, test))]
mod native;
use crate::{input::InputError, CaptureLease};
use std::{
    sync::{
        atomic::{AtomicBool, AtomicU32, Ordering},
        mpsc, Arc, Condvar, Mutex,
    },
    thread::{self, Thread},
    time::{Duration, Instant},
};

static INPUT: Gate = Gate::new();
const RENEW: Duration = Duration::from_millis(500);

struct Gate {
    current: Mutex<Option<(Thread, Session)>>,
    released: Condvar,
}

struct Lease<'a>(&'a Gate);
impl Drop for Lease<'_> {
    fn drop(&mut self) {
        let mut current = self.0.current.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, session)) = current.take() {
            session.0.listening.store(false, Ordering::Release);
        }
        self.0.released.notify_all();
    }
}

impl Gate {
    const fn new() -> Self {
        Self {
            current: Mutex::new(None),
            released: Condvar::new(),
        }
    }

    fn enter(&self, session: &Session, busy: &impl Fn() -> bool) -> Option<Lease<'_>> {
        let mut current = self.current.lock().unwrap_or_else(|e| e.into_inner());
        // Capture reserves its slot before asking for this lock. A racing
        // preview either sees the reservation or is revoked by the new owner.
        if current.is_some() || busy() || session.0.closed.load(Ordering::Acquire) {
            return None;
        }
        session.0.interrupted.store(false, Ordering::Release);
        *current = Some((thread::current(), session.clone()));
        Some(Lease(self))
    }

    fn interrupt(&self) {
        let current = self.current.lock().unwrap_or_else(|e| e.into_inner());
        let Some((thread, session)) = current.as_ref() else {
            return;
        };
        session.0.interrupted.store(true, Ordering::Release);
        thread.unpark();
        if !session.0.listening.load(Ordering::Acquire) {
            return;
        }
        // Release a working driver before opening it for dictation. Never
        // queue behind a stuck driver or wait for a UI tick to acknowledge.
        drop(
            self.released
                .wait_timeout_while(current, Duration::from_millis(32), |slot| slot.is_some()),
        );
    }
}

pub(crate) fn yield_to_capture() {
    INPUT.interrupt();
}

struct Shared {
    closed: AtomicBool,
    interrupted: AtomicBool,
    listening: AtomicBool,
    renewed: Mutex<Instant>,
    peak: AtomicU32,
}

#[derive(Clone)]
pub struct Session(Arc<Shared>);

impl Session {
    pub fn cancelled(&self) -> bool {
        self.0.closed.load(Ordering::Acquire) || self.0.interrupted.load(Ordering::Acquire)
    }

    fn expired(&self) -> bool {
        self.0
            .renewed
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .elapsed()
            >= Duration::from_secs(3)
    }

    /// Called from the audio callback. Only a non-negative peak RMS leaves
    /// the callback; there are no allocations, locks or PCM queues.
    pub fn publish(&self, rms: f32) {
        if !rms.is_finite() || self.cancelled() {
            return;
        }
        // For positive finite floats, bit patterns have the same ordering.
        let level = rms.clamp(0., 1.).abs().to_bits();
        self.0.peak.fetch_max(level, Ordering::Relaxed);
    }

    /// A driver with its own passive lease can check/renew it here.
    pub fn listen(&self, mut healthy: impl FnMut() -> bool) -> Result<(), InputError> {
        self.0.listening.store(true, Ordering::Release);
        while !self.cancelled() && !self.expired() {
            if !healthy() {
                return Err(InputError::NoInputDevice);
            }
            thread::park_timeout(RENEW);
        }
        Ok(())
    }
}

pub struct InputPreview {
    session: Session,
    worker: Thread,
    error: mpsc::Receiver<InputError>,
    level: f32,
}

impl Drop for InputPreview {
    fn drop(&mut self) {
        self.session.0.closed.store(true, Ordering::Release);
        self.worker.unpark();
    }
}

impl InputPreview {
    /// Return immediately. Device enumeration, opening and closing are all
    /// confined to the worker. A new device waits for the old stream to drop.
    pub fn start(
        run: impl Fn(&Session) -> Result<(), InputError> + Send + 'static,
    ) -> std::io::Result<Self> {
        Self::spawn(&INPUT, CaptureLease::active, run)
    }

    fn spawn(
        gate: &'static Gate,
        busy: impl Fn() -> bool + Send + 'static,
        run: impl Fn(&Session) -> Result<(), InputError> + Send + 'static,
    ) -> std::io::Result<Self> {
        let session = Session(Arc::new(Shared {
            closed: AtomicBool::new(false),
            interrupted: AtomicBool::new(false),
            listening: AtomicBool::new(false),
            renewed: Mutex::new(Instant::now()),
            peak: AtomicU32::new(0),
        }));
        let source = session.clone();
        let (send, error) = mpsc::channel();
        let worker = thread::Builder::new()
            .name("openless-input-preview".into())
            .spawn(move || {
                while !source.0.closed.load(Ordering::Acquire) && !source.expired() {
                    let Some(lease) = gate.enter(&source, &busy) else {
                        thread::park_timeout(Duration::from_millis(50));
                        continue;
                    };
                    let result = run(&source);
                    source.0.peak.store(0, Ordering::Release);
                    drop(lease);
                    if matches!(result, Err(InputError::Cancelled)) && !source.cancelled() {
                        // A provisional claim or a pending standby device switch
                        // can outlive admission. Never fight it or hold the gate.
                        thread::park_timeout(Duration::from_millis(100));
                        continue;
                    }
                    if !source.cancelled() {
                        let _ = send.send(result.err().unwrap_or(InputError::NoInputDevice));
                        return;
                    }
                }
            })?
            .thread()
            .clone();
        Ok(Self {
            session,
            worker,
            error,
            level: 0.,
        })
    }

    /// Read at screen cadence (~30 Hz). Attack is quicker than release, and
    /// missed callbacks decay instead of freezing the last loud sample.
    pub fn read(&mut self) -> Result<Option<f32>, InputError> {
        match self.error.try_recv() {
            Ok(error) => return Err(error),
            Err(mpsc::TryRecvError::Disconnected) => return Err(InputError::Cancelled),
            Err(mpsc::TryRecvError::Empty) => {}
        }
        *self
            .session
            .0
            .renewed
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Instant::now();
        let bits = self.session.0.peak.swap(0, Ordering::AcqRel);
        if self.session.cancelled() || !self.session.0.listening.load(Ordering::Acquire) {
            self.level = 0.;
            return Ok(None);
        }
        let sample = f32::from_bits(bits);
        self.level = smooth(self.level, sample);
        Ok(Some(self.level))
    }
}

fn smooth(level: f32, sample: f32) -> f32 {
    let next = level + (sample - level) * if sample > level { 0.68 } else { 0.26 };
    if next < 0.0001 {
        0.
    } else {
        next
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openless_domain::recording::CaptureFeedback;
    use std::sync::mpsc::{channel, Receiver, Sender};

    const TIMEOUT: Duration = Duration::from_secs(3);

    #[derive(Debug, PartialEq)]
    enum Event {
        Open(&'static str),
        Closed(&'static str),
    }

    fn fake_stream(
        device: &'static str,
        events: Sender<Event>,
    ) -> impl Fn(&Session) -> Result<(), InputError> {
        move |session| {
            let mut opened = false;
            session.listen(|| {
                if !opened {
                    session.publish(0.25);
                    events.send(Event::Open(device)).unwrap();
                    opened = true;
                }
                true
            })?;
            events.send(Event::Closed(device)).unwrap();
            Ok(())
        }
    }

    fn next(rx: &Receiver<Event>) -> Event {
        rx.recv_timeout(TIMEOUT)
            .expect("meter worker did not respond")
    }

    #[test]
    fn switching_devices_releases_the_previous_stream_before_starting_another() {
        static GATE: Gate = Gate::new();
        let (send, rx) = channel();
        let mut first =
            InputPreview::spawn(&GATE, || false, fake_stream("USB", send.clone())).unwrap();
        assert_eq!(next(&rx), Event::Open("USB"));
        assert!(first.read().unwrap().unwrap() > 0.);
        drop(first);
        let second = InputPreview::spawn(&GATE, || false, fake_stream("default", send)).unwrap();
        assert_eq!(next(&rx), Event::Closed("USB"));
        assert_eq!(next(&rx), Event::Open("default"));
        drop(second);
        assert_eq!(next(&rx), Event::Closed("default"));
        assert!(rx.recv_timeout(TIMEOUT).is_err());
    }

    #[test]
    fn real_capture_revokes_the_meter_before_feedback_and_prevents_reopening() {
        let (send, rx) = channel();
        let mut preview = InputPreview::start(fake_stream("mic", send)).unwrap();
        assert_eq!(next(&rx), Event::Open("mic"));
        let owner = CaptureLease::begin_after_preview(
            CaptureFeedback::microphone(false, false),
            || false,
            || {
                assert_eq!(next(&rx), Event::Closed("mic"));
                assert_eq!(preview.read().unwrap(), None);
            },
        )
        .unwrap();
        assert!(rx.recv_timeout(Duration::from_millis(110)).is_err());
        drop(owner);
        assert_eq!(next(&rx), Event::Open("mic"));
        drop(preview);
        assert_eq!(next(&rx), Event::Closed("mic"));
    }

    #[test]
    fn delayed_start_is_cancelled_and_cannot_publish_after_the_reader_is_gone() {
        static GATE: Gate = Gate::new();
        let (send, rx) = channel();
        let (resume, waiting) = channel();
        let meter = InputPreview::spawn(
            &GATE,
            || false,
            move |session| {
                send.send(false).unwrap();
                waiting.recv_timeout(TIMEOUT).unwrap();
                session.publish(1.);
                send.send(session.cancelled() && session.0.peak.load(Ordering::Relaxed) == 0)
                    .unwrap();
                Ok(())
            },
        )
        .unwrap();
        assert!(!rx.recv_timeout(TIMEOUT).unwrap());
        drop(meter);
        resume.send(()).unwrap();
        assert!(rx.recv_timeout(TIMEOUT).unwrap());
        assert!(rx.recv_timeout(TIMEOUT).is_err());
    }

    #[test]
    fn peak_is_bounded_attack_is_fast_and_silence_decays_to_rest() {
        static GATE: Gate = Gate::new();
        let (send, rx) = channel();
        let mut meter = InputPreview::spawn(&GATE, || false, fake_stream("input", send)).unwrap();
        assert_eq!(next(&rx), Event::Open("input"));
        for level in [3., f32::NAN, f32::INFINITY, -1., 0.1] {
            meter.session.publish(level);
        }
        let peak = meter.read().unwrap().unwrap();
        assert!((peak - 0.68).abs() < 0.0001);
        let release = meter.read().unwrap().unwrap();
        assert!(release > peak * 0.5 && release < peak);
        for _ in 0..40 {
            assert!((0.0..=1.0).contains(&meter.read().unwrap().unwrap()));
        }
        assert_eq!(meter.read().unwrap(), Some(0.));
        drop(meter);
        assert_eq!(next(&rx), Event::Closed("input"));
    }
}
