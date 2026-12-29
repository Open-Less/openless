//! Speakers are shared across previews, CLI feedback and live recordings.
//! This module owns the interval from the first note to the last mute restore.
//! Device work runs on a host blocking worker, never under the arbitration lock.

use crate::{cue, mute::AudioMuteGuard};
use openless_domain::recording::{CaptureFeedback, StartCue};
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Condvar, Mutex,
    },
    time::{Duration, Instant},
};

static OUTPUT: Output = Output::new();
const CHECK: Duration = Duration::from_millis(8);

struct State {
    capturing: bool,
    retiring: usize,
    playback: Option<Arc<AtomicBool>>,
}

struct Output {
    state: Mutex<State>,
    released: Condvar,
}

// A stuck native call can outlive the waiter. Keep its playback slot on the
// worker until the driver actually returns. A later capture may still start
// without an optional cue, but cannot create a second playback worker.
pub(crate) struct Playback<'a> {
    output: &'a Output,
    pub(crate) cancel: Arc<AtomicBool>,
}

impl Drop for Playback<'_> {
    fn drop(&mut self) {
        self.output.state().playback = None;
        self.output.released.notify_all();
    }
}

struct Reservation<'a>(&'a Output);

impl Drop for Reservation<'_> {
    fn drop(&mut self) {
        self.0.state().capturing = false;
        self.0.released.notify_all();
    }
}

impl Output {
    const fn new() -> Self {
        Self {
            state: Mutex::new(State {
                capturing: false,
                retiring: 0,
                playback: None,
            }),
            released: Condvar::new(),
        }
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn playback(&self, capture: bool) -> Option<Playback<'_>> {
        let mut state = self.state();
        if state.capturing != capture || state.retiring != 0 || state.playback.is_some() {
            return None;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        state.playback = Some(cancel.clone());
        Some(Playback {
            output: self,
            cancel,
        })
    }

    fn try_arm(&self) -> Option<Reservation<'_>> {
        let mut state = self.state();
        if state.capturing || state.retiring != 0 || state.playback.is_some() {
            return None;
        }
        state.capturing = true;
        Some(Reservation(self))
    }

    fn capture(&self, cancelled: &impl Fn() -> bool) -> Result<Reservation<'_>, StartError> {
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            if cancelled() {
                return Err(StartError::Cancelled);
            }
            let mut state = self.state();
            if !state.capturing && state.retiring == 0 {
                state.capturing = true;
                if let Some(cancel) = &state.playback {
                    cancel.store(true, Ordering::Release);
                    // Allow a healthy preview to finish closing. A blocked device
                    // must not indefinitely deny capture or replay a late tone.
                    drop(self.released.wait_timeout_while(
                        state,
                        Duration::from_millis(120),
                        |s| s.playback.is_some(),
                    ));
                }
                return Ok(Reservation(self));
            }
            let remaining = deadline
                .checked_duration_since(Instant::now())
                .ok_or(StartError::Busy)?;
            drop(self.released.wait_timeout(state, remaining.min(CHECK)));
        }
    }
}

/// Wait for an acknowledged stream to close before restoring speakers.
/// A stuck native call gets a bounded grace period. Its join continues off
/// thread, blocking only new microphone reservations, never the UI or output.
pub fn abort_input_start(stop: &AtomicBool, worker: std::thread::JoinHandle<()>) {
    stop.store(true, Ordering::Release);
    worker.thread().unpark();
    if worker.is_finished() {
        let _ = worker.join();
        return;
    }

    struct Retiring;
    impl Drop for Retiring {
        fn drop(&mut self) {
            OUTPUT.state().retiring -= 1;
            OUTPUT.released.notify_all();
        }
    }
    OUTPUT.state().retiring += 1;
    let retiring = Retiring;
    let (closed, ready) = std::sync::mpsc::sync_channel(1);
    if std::thread::Builder::new()
        .name("openless-closing-input".into())
        .spawn(move || {
            let _ = worker.join();
            drop(retiring);
            let _ = closed.send(());
        })
        .is_ok()
    {
        let _ = ready.recv_timeout(Duration::from_millis(250));
    }
}

pub(crate) fn preview() -> Option<Playback<'static>> {
    OUTPUT.playback(false)
}

pub(crate) fn stop_preview() {
    let state = OUTPUT.state();
    if !state.capturing {
        if let Some(cancel) = &state.playback {
            cancel.store(true, Ordering::Release);
        }
    }
}

pub use openless_domain::recording::CaptureStartError as StartError;

/// Hold until the input stream is closed. Rust drops fields in declaration
/// order, so a following cue can never start while the last mute is unwinding.
pub struct CaptureLease {
    _mute: Option<AudioMuteGuard>,
    _owner: Reservation<'static>,
}

impl CaptureLease {
    /// Low-latency staging must never wait behind or interrupt a live capture.
    /// Carry this same reservation into commit so there is no admission gap.
    pub fn try_arm() -> Result<Self, StartError> {
        let owner = OUTPUT.try_arm().ok_or(StartError::Busy)?;
        crate::preview::yield_to_capture();
        Ok(Self {
            _owner: owner,
            _mute: None,
        })
    }

    pub fn begin(
        feedback: CaptureFeedback,
        cancelled: impl Fn() -> bool,
    ) -> Result<Self, StartError> {
        Self::begin_after_preview(feedback, cancelled, || {})
    }

    pub fn active() -> bool {
        let state = OUTPUT.state();
        state.capturing || state.retiring != 0
    }

    /// Exclude new microphone previews before the host closes its current meter.
    pub fn begin_after_preview(
        feedback: CaptureFeedback,
        cancelled: impl Fn() -> bool,
        stop_monitor: impl FnOnce(),
    ) -> Result<Self, StartError> {
        let owner = OUTPUT.capture(&cancelled)?;
        crate::preview::yield_to_capture();
        stop_monitor();
        let mute = prepare(
            feedback,
            &cancelled,
            || {
                let playback = OUTPUT
                    .playback(true)
                    .ok_or_else(|| StartError::Cue("Audio output busy".into()))?;
                cue::before_capture(playback, feedback.cue, &cancelled)
            },
            || AudioMuteGuard::activate(&cancelled),
        )?;
        Ok(Self {
            _mute: mute,
            _owner: owner,
        })
    }
}

fn prepare<M>(
    feedback: CaptureFeedback,
    cancelled: &impl Fn() -> bool,
    play: impl FnOnce() -> Result<(), StartError>,
    mute: impl FnOnce() -> Result<Option<M>, String>,
) -> Result<Option<M>, StartError> {
    if cancelled() {
        return Err(StartError::Cancelled);
    }
    if feedback.cue != StartCue::Off {
        match play() {
            Ok(()) => {}
            Err(StartError::Cue(error)) if feedback.cue == StartCue::Optional => {
                log::warn!("[audio-cue] recording without feedback: {error}");
            }
            Err(error) => return Err(error),
        }
    }
    if cancelled() {
        return Err(StartError::Cancelled);
    }
    let guard = if feedback.mute_output {
        mute()
            .map_err(|error| log::warn!("[audio-mute] {error}"))
            .ok()
            .flatten()
    } else {
        None
    };
    if cancelled() {
        return Err(StartError::Cancelled);
    }
    Ok(guard)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    #[test]
    fn early_capture_cannot_preempt_a_preview_or_overlap_another_capture() {
        let output = Output::new();
        let preview = output.playback(false).unwrap();
        assert!(output.try_arm().is_none());
        drop(preview);
        let armed = output.try_arm().unwrap();
        assert!(output.playback(false).is_none());
        assert!(output.try_arm().is_none());
        drop(armed);
        let live = output.capture(&|| false).unwrap();
        assert!(output.try_arm().is_none());
        drop(live);
        assert!(output.try_arm().is_some());
    }

    #[test]
    fn capture_preempts_a_preview_and_holds_the_output_through_rollback() {
        let output = Output::new();
        let preview = output.playback(false).unwrap();
        let cancelled = preview.cancel.clone();
        std::thread::scope(|scope| {
            scope.spawn(|| {
                while !cancelled.load(Ordering::Acquire) {
                    std::thread::yield_now();
                }
                drop(preview);
            });
            let capture = output.capture(&|| false).unwrap();
            assert!(output.playback(false).is_none());
            assert!(matches!(
                output.capture(&|| true),
                Err(StartError::Cancelled)
            ));
            drop(capture);
            assert!(output.playback(false).is_some());
        });
    }

    #[test]
    fn blocked_preview_or_cancelled_start_cannot_spawn_more_workers_or_release_a_new_owner() {
        let output = Output::new();
        let preview = output.playback(false).unwrap();
        let current = output.capture(&|| false).unwrap();
        assert!(preview.cancel.load(Ordering::Acquire));
        assert!(output.playback(false).is_none());
        assert!(output.playback(true).is_none());
        drop(preview);
        assert!(output.playback(false).is_none());

        let stale_start = output.playback(true).unwrap();
        drop(current);
        let next = output.capture(&|| false).unwrap();
        assert!(stale_start.cancel.load(Ordering::Acquire));
        drop(stale_start);
        assert!(output.playback(false).is_none());
        drop(next);
        assert!(output.playback(false).is_some());
    }

    #[test]
    fn deadline_and_cancellation_do_not_clear_in_flight_playback() {
        static OUTPUT: Output = Output::new();
        let _owner = OUTPUT.capture(&|| false).unwrap();
        for cancelled in [true, false] {
            let playback = OUTPUT.playback(true).unwrap();
            let cancel = playback.cancel.clone();
            let (release, blocked) = std::sync::mpsc::channel();
            let result = cue::play_and_wait(playback, &|| cancelled, Duration::ZERO, move |flag| {
                blocked.recv().unwrap();
                assert!(flag.load(Ordering::Acquire));
                Ok(())
            });
            assert!(matches!(result, Err(StartError::Cancelled)) == cancelled);
            if !cancelled {
                assert!(matches!(result, Err(StartError::Cue(_))));
            }
            assert!(cancel.load(Ordering::Acquire));
            assert!(OUTPUT.playback(true).is_none());
            release.send(()).unwrap();
            let (state, _) = OUTPUT
                .released
                .wait_timeout_while(OUTPUT.state(), Duration::from_secs(1), |s| {
                    s.playback.is_some()
                })
                .unwrap();
            assert!(state.playback.is_none());
        }
        for _ in 0..4 {
            cue::play_and_wait(
                OUTPUT.playback(true).unwrap(),
                &|| false,
                Duration::from_secs(1),
                |_| Ok(()),
            )
            .unwrap();
        }
    }

    struct Mute<'a>(&'a RefCell<Vec<&'static str>>);
    impl Drop for Mute<'_> {
        fn drop(&mut self) {
            self.0.borrow_mut().push("restore");
        }
    }

    #[test]
    fn cue_must_finish_before_mute_and_open_and_a_failed_open_restores_once() {
        let effects = RefCell::new(Vec::new());
        let guard = prepare(
            CaptureFeedback::microphone(true, true),
            &|| false,
            || {
                effects.borrow_mut().push("cue done");
                Ok(())
            },
            || {
                effects.borrow_mut().push("mute");
                Ok(Some(Mute(&effects)))
            },
        )
        .unwrap();
        effects.borrow_mut().push("open failed");
        drop(guard);
        assert_eq!(
            *effects.borrow(),
            ["cue done", "mute", "open failed", "restore"]
        );
    }

    #[test]
    fn cancellation_at_either_boundary_prevents_open_and_unwinds_held_effects() {
        for during_mute in [false, true] {
            let cancelled = Cell::new(false);
            let events = RefCell::new(Vec::new());
            let result = prepare(
                CaptureFeedback::microphone(true, true),
                &|| cancelled.get(),
                || {
                    cancelled.set(!during_mute);
                    Ok(())
                },
                || {
                    assert!(during_mute);
                    cancelled.set(true);
                    Ok(Some(Mute(&events)))
                },
            );
            assert!(matches!(result, Err(StartError::Cancelled)));
            assert_eq!(events.borrow().len(), usize::from(during_mute));
        }
    }

    #[test]
    fn unavailable_speaker_is_fatal_only_for_an_explicit_required_cue() {
        let missing = || Err(StartError::Cue("no output".into()));
        let mut feedback = CaptureFeedback::microphone(true, true);
        assert_eq!(
            prepare(feedback, &|| false, missing, || Ok(Some(1))),
            Ok(Some(1))
        );
        feedback.cue = StartCue::Required;
        assert!(matches!(
            prepare::<()>(feedback, &|| false, missing, || panic!()),
            Err(StartError::Cue(_))
        ));
        feedback.cue = StartCue::Off;
        assert_eq!(
            prepare(feedback, &|| false, || panic!(), || Ok(Some(2))),
            Ok(Some(2))
        );
    }
}
