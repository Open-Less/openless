//! A GTK focus notification can precede publication of the X11 client metadata.
//! Use the existing focus listener's idle time. Never delay the hotkey thread.
use super::{TextAccess, X11Window};
use crate::active_window::{x11_focus, X11Focus};
use std::sync::{atomic::Ordering, Arc};
use std::time::{Duration, Instant};

#[cfg(test)]
mod activation_tests;
#[cfg(test)]
mod xvfb;

const IDLE: Duration = Duration::from_secs(1);
const ATTEMPTS_MS: [u64; 3] = [4, 16, 48];
const LIMIT: Duration = Duration::from_millis(80);

#[derive(Default)]
pub(super) struct GrabSequence {
    serial: u64,
    grab: Option<super::KeyboardGrab>,
    original: Option<Arc<()>>,
}

impl GrabSequence {
    pub(super) fn invalidate(&mut self) {
        self.serial = self.serial.wrapping_add(1);
        self.grab = None;
        self.original = None;
    }

    pub(super) fn begin(&mut self, press: u64, field: Option<Arc<()>>) {
        self.serial = self.serial.wrapping_add(1);
        self.grab = Some(super::KeyboardGrab::Held(press));
        self.original = field;
    }

    pub(super) fn finish(&mut self, press: u64) {
        if matches!(self.grab, Some(super::KeyboardGrab::Held(id)) if id == press) {
            self.grab = Some(super::KeyboardGrab::Released(Instant::now()));
        }
    }

    pub(super) fn permits(&self, field: &Arc<()>, now: Instant) -> bool {
        !self.grab.is_some_and(|grab| grab.active_at(now))
            || self
                .original
                .as_ref()
                .is_some_and(|id| Arc::ptr_eq(id, field))
    }

    pub(super) fn serial(&self) -> u64 {
        self.serial
    }
}

// Keep the identity independently of the idle retry schedule. Even if the
// WM publishes during the first read, only a fresh, announced sample can
// authorize this exact keyboard receiver and its PID-bearing ancestor.
#[derive(Clone, Copy)]
pub(super) struct KeyboardClient {
    expected: X11Focus,
    generation: u64,
    publication_started: Option<Instant>,
    initial_active: u32,
    missing_pid: bool,
}

impl KeyboardClient {
    pub(super) fn original(pid: u32, focus: Option<X11Focus>, generation: u64) -> Option<Self> {
        let focus = focus?;
        if pid == 0 || focus.pid != Some(pid) || focus.keyboard <= 1 || focus.client <= 1 {
            return None;
        }
        Some(Self {
            expected: X11Focus {
                active: focus.client,
                ..focus
            },
            generation,
            publication_started: (!focus.announced()).then(Instant::now),
            initial_active: focus.active,
            missing_pid: false,
        })
    }

    // A successful read of an absent PID identifies the receiver, but
    // cannot link it to the AT-SPI process. Keep the latter as a requirement,
    // never as evidence of ownership, even after idle retries have expired.
    pub(super) fn track(pid: u32, focus: Option<X11Focus>, generation: u64) -> Option<Self> {
        let focus = focus?;
        if focus.pid.is_some() || !focus.announced() {
            return Self::original(pid, Some(focus), generation);
        }
        let mut client = Self::original(
            pid,
            Some(X11Focus {
                pid: Some(pid),
                ..focus
            }),
            generation,
        )?;
        client.missing_pid = true;
        Some(client)
    }

    // Standalone clients never receive a generation bump. The deadline
    // belongs to the unannounced receiver, independent of event delivery.
    pub(super) fn publication_expired(self, now: Instant) -> bool {
        self.publication_started
            .is_some_and(|start| now.saturating_duration_since(start) >= LIMIT)
    }

    // PropertyNotify carries no XID for the new owner. Consume the single
    // possible initial announcement here, but authorize nothing until a
    // worker reads the exact announced keyboard/client/PID tuple.
    pub(super) fn at_generation(mut self, generation: u64, now: Instant) -> Option<Self> {
        if self.publication_expired(now) {
            return None;
        }
        if generation == self.generation {
            return Some(self);
        }
        if generation != self.generation.wrapping_add(1) || self.publication_started.is_none() {
            return None;
        }
        self.generation = generation;
        self.publication_started = None;
        Some(self)
    }

    // Return whether the field itself must be revoked. Outside a grab
    // or focus check the AT-SPI listener can still track the field, but
    // a lost keyboard binding cannot be recreated by a later WM event.
    pub(super) fn window_changed(
        slot: &mut Option<Self>,
        generation: u64,
        now: Instant,
        guarded: bool,
    ) -> bool {
        *slot = slot.and_then(|client| client.at_generation(generation, now));
        guarded && slot.is_none()
    }

    pub(super) fn still_pending(self, sample: Option<X11Focus>) -> bool {
        !self.publication_expired(Instant::now())
            && sample.is_some_and(|focus| {
                focus.keyboard == self.expected.keyboard
                    && focus.client == self.expected.client
                    && ((self.missing_pid && focus.announced() && focus.pid.is_none())
                        || (self.publication_started.is_some()
                            && focus.active == self.initial_active
                            && focus.pid == self.expected.pid))
            })
    }

    pub(super) fn verified_pid(&mut self) {
        self.missing_pid = false;
    }

    // A fully verified capture outlives the discovery deadline and must
    // reject every subsequent generation, including the very next one.
    pub(super) fn published(mut self) -> Self {
        self.missing_pid = false;
        self.publication_started = None;
        self
    }

    pub(super) fn expected_window(self) -> Option<X11Window> {
        self.expected.owner()
    }

    // Status is only a snapshot. Capture and commit still sample X11 again.
    pub(super) fn is_published(self, generation: u64, window: Option<X11Window>) -> bool {
        !self.missing_pid
            && self.publication_started.is_none()
            && self.generation == generation
            && window.is_some()
            && self.expected_window() == window
    }

    pub(super) fn confirm(
        self,
        generation: u64,
        read: impl FnOnce() -> Option<X11Focus>,
    ) -> Option<X11Window> {
        self.at_generation(generation, Instant::now())?;
        if read()? != self.expected || self.publication_expired(Instant::now()) {
            return None;
        }
        self.expected_window()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct ProbeEpoch {
    stream: u64,
    listening: bool,
    window: u64,
    grab: u64,
}

#[derive(Clone, Copy)]
pub(super) struct WindowProbe {
    pid: u32,
    epoch: ProbeEpoch,
    anchor: X11Focus,
    started: Instant,
    attempt: usize,
}

impl WindowProbe {
    pub(super) fn for_incomplete_focus(
        pid: u32,
        observed: Option<X11Focus>,
        initial: Option<ProbeEpoch>,
        published: Option<ProbeEpoch>,
    ) -> Option<Self> {
        let anchor = observed?;
        if pid == 0 || anchor.owner().is_some() || anchor.keyboard <= 1 || anchor.client <= 1 {
            return None;
        }
        if !anchor.announced() && anchor.pid != Some(pid) {
            return None;
        }
        let probe = Self {
            pid,
            epoch: initial?,
            anchor,
            started: Instant::now(),
            attempt: 0,
        };
        // The first WM publication may race the initial X11 read itself.
        probe.delay(probe.started, published)?;
        Some(probe)
    }

    fn delay(self, now: Instant, epoch: Option<ProbeEpoch>) -> Option<Duration> {
        let elapsed = now.saturating_duration_since(self.started);
        let current = epoch?;
        // When the hint was absent or stale, allow one publication for the
        // already identified keyboard XID, client XID and PID. observe()
        // checks all three twice. Captured insertions never get this exception.
        let first_publication =
            !self.anchor.announced() && current.window == self.epoch.window.wrapping_add(1);
        if current.stream != self.epoch.stream
            || current.grab != self.epoch.grab
            || (current.window != self.epoch.window && !first_publication)
            || elapsed >= LIMIT
        {
            return None;
        }
        if let Some(&due) = ATTEMPTS_MS.get(self.attempt) {
            return Some(Duration::from_millis(due).saturating_sub(elapsed));
        }
        if self.anchor.announced() {
            return None;
        }
        if current.listening {
            // Keep the final sample for the first WM event. Let the existing
            // D-Bus loop process blur/defunct while checking only the epoch
            // every 2 ms. No more X11 or GetState calls until publication.
            if self.attempt != ATTEMPTS_MS.len() {
                return None;
            }
            return Some(if first_publication {
                Duration::ZERO
            } else {
                (LIMIT - elapsed).min(Duration::from_millis(2))
            });
        }
        // A standalone client has no PropertyNotify source.
        let due = *[64, 72, 76].get(self.attempt - ATTEMPTS_MS.len())?;
        Some(Duration::from_millis(due).saturating_sub(elapsed))
    }

    fn observe(
        self,
        mut read: impl FnMut() -> Option<X11Focus>,
        focused: impl FnOnce() -> bool,
    ) -> Observation {
        let Some(first) = read() else {
            return Observation::Changed;
        };
        if first.keyboard != self.anchor.keyboard
            || first.client != self.anchor.client
            || first.pid.is_some_and(|pid| pid != self.pid)
            || (!first.announced() && first.active != self.anchor.active)
        {
            return Observation::Changed;
        }
        if self.anchor.pid.is_some() && first.pid.is_none() {
            return Observation::Changed;
        }
        let Some(window) = first.owner() else {
            return Observation::Missing;
        };
        if !focused() || read() != Some(first) {
            return Observation::Changed;
        }
        Observation::Verified(window)
    }
}

enum Observation {
    Missing,
    Changed,
    Verified(X11Window),
}

// Acquiring the publication guard and reading the final notification
// generation are one operation. Never run X11 or D-Bus under this guard.
pub(super) struct InitialFocus<'a> {
    pub(super) current: std::sync::MutexGuard<'a, Option<super::NativeTarget>>,
    pub(super) observed: Option<X11Focus>,
    pub(super) client: Option<KeyboardClient>,
}

impl TextAccess {
    // The WM can update its property before our separate key-listener
    // connection processes the corresponding PropertyNotify. Only a new,
    // unpublished AT-SPI field may reconcile this race. Never rebind a
    // captured target or carry it through another grab or window switch.
    pub(super) fn initial_keyboard_focus(
        &self,
        pid: u32,
        initial: Option<ProbeEpoch>,
        mut read: impl FnMut() -> Option<X11Focus>,
        mut focused: impl FnMut() -> Option<bool>,
    ) -> InitialFocus<'_> {
        let started = Instant::now();
        let observed = read();
        let announced = observed.is_some_and(X11Focus::announced);
        let ordered = !announced || self.sync_window_events(started + LIMIT);
        let current = self.target.lock().unwrap();
        let rejected = |current| InitialFocus {
            current,
            observed: None,
            client: None,
        };
        let Some((before, after)) = initial.zip(self.probe_epoch()) else {
            return rejected(current);
        };
        let generation = before.window;
        if !ordered
            || before.stream != after.stream
            || before.grab != after.grab
            || (generation != after.window && after.window != generation.wrapping_add(1))
        {
            return rejected(current);
        }
        let client = KeyboardClient::track(pid, observed, generation);
        if generation == after.window || !announced {
            return InitialFocus {
                current,
                observed,
                client,
            };
        }
        drop(current);
        let intact = || started.elapsed() < LIMIT && self.probe_epoch() == Some(after);
        let anchored = observed.is_some_and(|f| f.pid == Some(pid))
            && client.is_some()
            && intact()
            && read() == observed
            && intact();
        // GTK's focus signal can precede the FOCUSED state bit. Only an
        // intact, non-defunct reply may be sampled once more, between two
        // observations of the original receiver. Never retry a D-Bus error.
        let ready = anchored
            && match focused() {
                Some(true) => true,
                Some(false) => {
                    log::debug!("[text-target] GTK focus state pending on initial notification");
                    intact() && read() == observed && intact() && focused() == Some(true)
                }
                None => false,
            };
        let verified = ready && intact() && read() == observed;
        let current = self.target.lock().unwrap();
        let unchanged = self.probe_epoch() == Some(after);
        if !verified || !unchanged || started.elapsed() >= LIMIT {
            log::debug!(
                "[text-target] initial notification rejected: anchored={anchored} ready={ready} verified={verified} unchanged={unchanged} expired={}",
                started.elapsed() >= LIMIT
            );
            return rejected(current);
        }
        log::debug!("[text-target] verified active client across initial notification");
        InitialFocus {
            current,
            observed,
            client: KeyboardClient::track(pid, observed, after.window),
        }
    }

    pub(super) fn probe_epoch(&self) -> Option<ProbeEpoch> {
        let stream = self.window_listener.lock().unwrap();
        let (revision, listening) = stream.epoch()?;
        let grabs = self.grabs.lock().unwrap();
        (!matches!(grabs.grab, Some(super::KeyboardGrab::Held(_)))).then(|| ProbeEpoch {
            stream: revision,
            listening,
            window: self.window_generation.load(Ordering::Acquire),
            grab: grabs.serial,
        })
    }

    pub(super) fn next_focus_wait(&self, epoch: u64) -> Duration {
        let (candidate, mut probe) = {
            let mut current = self.target.lock().unwrap();
            let Some(field) = current.as_mut().filter(|f| f.epoch == epoch) else {
                return IDLE;
            };
            let Some(probe) = field.window_probe else {
                return IDLE;
            };
            match probe.delay(Instant::now(), self.probe_epoch()) {
                None => {
                    field.window_probe = None;
                    return IDLE;
                }
                Some(wait) if !wait.is_zero() => return wait,
                Some(_) => (field.clone(), probe),
            }
        };
        // Neither X11 nor D-Bus is called with the field lock held. A grab,
        // blur, or revocation clears the pending probe while we are away.
        let observed = probe.observe(x11_focus, || {
            let remaining = (probe.started + LIMIT).saturating_duration_since(Instant::now());
            !remaining.is_zero()
                && candidate
                    .validate_focus_within(remaining.min(Duration::from_millis(20)))
                    .is_ok()
        });
        let observed = match observed {
            Observation::Verified(_) if !self.sync_window_events(probe.started + LIMIT) => {
                Observation::Changed
            }
            other => other,
        };
        let mut current = self.target.lock().unwrap();
        let Some(field) = current.as_mut().filter(|f| {
            Arc::ptr_eq(&candidate.field, &f.field) && Arc::ptr_eq(&candidate.alive, &f.alive)
        }) else {
            return IDLE;
        };
        let now = Instant::now();
        let cancelled = field.window_probe.take().is_none()
            || field
                .keyboard_client
                .is_none_or(|client| client.publication_expired(now))
            || field.x11_window.is_some()
            || field.blurred.is_some()
            || field.grab.is_some()
            || field.checking_focus
            || field.ensure_live().is_err()
            || probe.delay(now, self.probe_epoch()).is_none();
        match observed {
            // A grab may have cancelled the retry while the worker saw a
            // replacement. Never revive that original field on a later read.
            Observation::Changed => {
                super::revoke(&mut current);
                self.focus_changed.notify_all();
                log::debug!("[text-target] window probe lost its original focus");
            }
            _ if cancelled => return IDLE,
            Observation::Verified(window) => {
                field.x11_window = Some(window);
                field.keyboard_client = field.keyboard_client.map(KeyboardClient::published);
                log::debug!("[text-target] verified late X11 metadata on the original field");
            }
            Observation::Missing => {
                probe.attempt += 1;
                if let Some(wait) = probe.delay(now, self.probe_epoch()) {
                    field.window_probe = Some(probe);
                    return wait;
                }
                log::debug!("[text-target] keyboard window still unavailable");
            }
        }
        IDLE
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ANCHOR: X11Focus = X11Focus {
        keyboard: 21,
        client: 11,
        pid: None,
        active: 11,
    };
    const EDITOR: X11Focus = X11Focus {
        pid: Some(77),
        ..ANCHOR
    };

    fn pending(access: &TextAccess) -> WindowProbe {
        let epoch = access.probe_epoch();
        WindowProbe::for_incomplete_focus(77, Some(ANCHOR), epoch, epoch).unwrap()
    }

    #[test]
    fn final_initial_focus_sample_and_field_publication_share_the_window_lock() {
        let access = TextAccess::default();
        let editor = access.initial_keyboard_focus(
            77,
            access.probe_epoch(),
            || {
                assert!(access.target.try_lock().is_ok());
                Some(EDITOR)
            },
            || panic!("stable editor"),
        );
        assert!(editor.client.is_some());
        assert!(access.target.try_lock().is_err());
        drop(editor);
        assert!(access.target.try_lock().is_ok());
    }

    #[test]
    fn already_announced_editor_can_cross_one_initial_property_notification() {
        let access = TextAccess::default();
        let mut reads = 0;
        let InitialFocus {
            observed: sample,
            client,
            ..
        } = access.initial_keyboard_focus(
            77,
            access.probe_epoch(),
            || {
                reads += 1;
                if reads == 1 {
                    access.active_window_changed();
                }
                Some(EDITOR)
            },
            || Some(true),
        );
        assert_eq!(reads, 3);
        assert!(sample == Some(EDITOR));
        let bound = client.unwrap();
        assert!(bound.confirm(1, || Some(EDITOR)).is_some());
        assert!(bound.confirm(2, || Some(EDITOR)).is_none());
        let InitialFocus { client: stable, .. } = access.initial_keyboard_focus(
            77,
            access.probe_epoch(),
            || Some(EDITOR),
            || panic!("stable"),
        );
        assert!(stable.unwrap().confirm(1, || Some(EDITOR)).is_some());
    }

    #[test]
    fn initial_publication_never_follows_a_changed_receiver_or_intervening_grab() {
        for replacement in [
            None,
            Some(ANCHOR),
            Some(X11Focus {
                active: 0,
                ..EDITOR
            }),
            Some(X11Focus {
                keyboard: 22,
                ..EDITOR
            }),
            Some(X11Focus {
                client: 12,
                ..EDITOR
            }),
            Some(X11Focus {
                pid: Some(19),
                ..EDITOR
            }),
        ] {
            for changed_at in [2, 3] {
                let access = TextAccess::default();
                let mut reads = 0;
                let InitialFocus { client, .. } = access.initial_keyboard_focus(
                    77,
                    access.probe_epoch(),
                    || {
                        reads += 1;
                        if reads == 1 {
                            access.active_window_changed();
                        }
                        if reads == changed_at {
                            replacement
                        } else {
                            Some(EDITOR)
                        }
                    },
                    || Some(true),
                );
                assert!(client.is_none());
            }
        }
        for interference in 0..4 {
            let access = TextAccess::default();
            let mut first = true;
            let InitialFocus { client, .. } = access.initial_keyboard_focus(
                77,
                access.probe_epoch(),
                || {
                    if first {
                        first = false;
                        access.active_window_changed();
                    }
                    Some(EDITOR)
                },
                || {
                    match interference {
                        0 => return Some(false),
                        1 => access.active_window_changed(),
                        2 => access.note_x11_grab(5),
                        _ => {
                            access.note_x11_grab(6);
                            access.finish_x11_grab(6);
                        }
                    }
                    Some(true)
                },
            );
            assert!(client.is_none());
        }
    }

    #[test]
    fn expired_or_cancelled_pid_discovery_keeps_only_the_original_receiver() {
        let access = TextAccess::default();
        let probe = pending(&access);
        let client = KeyboardClient::track(77, Some(ANCHOR), 0).unwrap();
        assert!(probe
            .delay(probe.started + LIMIT, access.probe_epoch())
            .is_none());
        assert!(client.confirm(0, || Some(EDITOR)).is_some());
        access.note_x11_grab(9);
        assert!(probe.delay(probe.started, access.probe_epoch()).is_none());
        assert!(client.confirm(0, || Some(EDITOR)).is_some());
        for sample in [
            None,
            Some(X11Focus {
                keyboard: 22,
                ..EDITOR
            }),
            Some(X11Focus {
                client: 12,
                ..EDITOR
            }),
            Some(X11Focus {
                pid: Some(99),
                ..EDITOR
            }),
            Some(X11Focus {
                active: 0,
                ..EDITOR
            }),
        ] {
            assert!(!client.still_pending(sample));
            assert!(client.confirm(0, || sample).is_none());
        }
        for generation in [1, 2] {
            assert!(client.confirm(generation, || panic!("WM switch")).is_none());
        }
    }

    #[test]
    fn stable_absence_is_retryable_but_never_proves_process_ownership() {
        let mut client = KeyboardClient::track(77, Some(ANCHOR), 7).unwrap();
        assert!(client.still_pending(Some(ANCHOR)));
        assert!(client.confirm(7, || Some(ANCHOR)).is_none());
        assert!(KeyboardClient::track(0, Some(ANCHOR), 7).is_none());
        for invalid in [
            None,
            Some(X11Focus {
                active: 0,
                ..ANCHOR
            }),
            Some(X11Focus {
                keyboard: 1,
                ..ANCHOR
            }),
            Some(X11Focus {
                client: 0,
                ..ANCHOR
            }),
            Some(X11Focus {
                pid: Some(0),
                ..ANCHOR
            }),
            Some(X11Focus {
                pid: Some(88),
                ..ANCHOR
            }),
        ] {
            assert!(KeyboardClient::track(77, invalid, 7).is_none());
            assert!(!client.still_pending(invalid));
        }
        client.verified_pid();
        assert!(!client.still_pending(Some(ANCHOR)));
    }

    #[test]
    fn publication_during_capture_is_consumed_once_and_only_within_the_deadline() {
        let provisional = X11Focus {
            active: 0,
            ..EDITOR
        };
        let before = KeyboardClient::track(77, Some(provisional), 3).unwrap();
        let started = before.publication_started.unwrap();
        assert!(before.confirm(3, || Some(EDITOR)).is_some());
        assert!(before.at_generation(4, started + LIMIT).is_none());
        let after = before.at_generation(4, started).unwrap();
        assert!(after.confirm(4, || Some(EDITOR)).is_some());
        assert!(after.at_generation(5, started).is_none());
        assert!(before.at_generation(5, started).is_none());
        assert!(!after.still_pending(Some(provisional)));
        for replacement in [
            None,
            Some(provisional),
            Some(X11Focus {
                keyboard: 22,
                ..EDITOR
            }),
            Some(X11Focus {
                client: 12,
                ..EDITOR
            }),
            Some(X11Focus {
                pid: Some(88),
                ..EDITOR
            }),
        ] {
            assert!(after.confirm(4, || replacement).is_none());
        }
        let known = KeyboardClient::track(77, Some(EDITOR), 3).unwrap();
        assert!(known.at_generation(4, started).is_none());
    }

    #[test]
    fn guarded_publication_preserves_only_the_first_event_and_never_rebinds() {
        let provisional = X11Focus {
            active: 0,
            ..EDITOR
        };
        for guarded in [true, false] {
            let mut slot = KeyboardClient::track(77, Some(provisional), 9);
            let now = slot.unwrap().publication_started.unwrap();
            assert!(!KeyboardClient::window_changed(&mut slot, 10, now, guarded));
            assert!(slot.unwrap().confirm(10, || Some(EDITOR)).is_some());
            assert_eq!(
                KeyboardClient::window_changed(&mut slot, 11, now, guarded),
                guarded
            );
            assert!(slot.is_none());
            assert!(KeyboardClient::window_changed(&mut slot, 12, now, true));
            assert!(slot.is_none());
            for focus in [ANCHOR, EDITOR] {
                let mut known = KeyboardClient::track(77, Some(focus), 9);
                assert_eq!(
                    KeyboardClient::window_changed(&mut known, 10, now, guarded),
                    guarded
                );
                assert!(known.is_none());
            }
        }
    }

    #[test]
    fn first_grab_keeps_the_original_child_across_own_ui_without_an_idle_probe() {
        let access = TextAccess::default();
        let before_metadata = access.probe_epoch();
        access.active_window_changed();
        let sampled = access.window_generation.load(Ordering::Acquire);
        let provisional = X11Focus {
            active: 0,
            ..EDITOR
        };
        let client = KeyboardClient::original(77, Some(provisional), sampled).unwrap();
        access.active_window_changed();
        assert!(WindowProbe::for_incomplete_focus(
            77,
            Some(provisional),
            before_metadata,
            access.probe_epoch()
        )
        .is_none());

        let field = Arc::new(());
        let mut grabs = GrabSequence::default();
        grabs.begin(5, Some(field.clone()));
        let generation = access.window_generation.load(Ordering::Acquire);
        let gui = 900;
        let own_signal = |sample| {
            super::super::background_access_update(gui, Some(gui), client.expected_window(), || {
                client.confirm(generation, || sample)
            })
        };
        assert!(own_signal(Some(EDITOR)));
        assert!(!own_signal(None));
        assert!(!own_signal(Some(provisional)));
        assert!(!own_signal(Some(X11Focus {
            keyboard: 22,
            ..EDITOR
        })));
        let replacement = Arc::new(());
        let capture = |grabs: &GrabSequence, id, sample| {
            grabs.permits(id, Instant::now()) && client.confirm(generation, || sample).is_some()
        };
        assert!(capture(&grabs, &field, Some(EDITOR)));
        assert!(!capture(&grabs, &replacement, Some(EDITOR)));
        grabs.finish(5);
        let released = match grabs.grab {
            Some(super::super::KeyboardGrab::Released(at)) => at,
            _ => panic!("missing key release"),
        };
        assert!(grabs.permits(&field, released));
        assert!(!grabs.permits(&replacement, released));
        grabs.begin(6, None);
        assert!(!grabs.permits(&replacement, released));
    }

    #[test]
    fn provisional_capture_rejects_changed_or_missing_identity_and_second_switch() {
        let provisional = X11Focus {
            active: 0,
            ..EDITOR
        };
        let client = KeyboardClient::original(77, Some(provisional), 4).unwrap();
        for invalid in [
            None,
            Some(X11Focus {
                keyboard: 1,
                ..EDITOR
            }),
            Some(X11Focus {
                client: 0,
                ..EDITOR
            }),
            Some(X11Focus {
                pid: None,
                ..EDITOR
            }),
            Some(X11Focus {
                pid: Some(88),
                ..EDITOR
            }),
        ] {
            assert!(KeyboardClient::original(77, invalid, 4).is_none());
            assert!(client.confirm(5, || invalid).is_none());
        }
        assert!(KeyboardClient::original(
            0,
            Some(X11Focus {
                pid: Some(0),
                ..EDITOR
            }),
            4
        )
        .is_none());
        for changed in [
            provisional,
            X11Focus {
                keyboard: 22,
                ..EDITOR
            },
            X11Focus {
                client: 12,
                ..EDITOR
            },
        ] {
            assert!(client.confirm(5, || Some(changed)).is_none());
        }
        assert!(client
            .confirm(6, || panic!("switched away and back"))
            .is_none());
    }

    #[test]
    fn late_window_metadata_requires_the_live_field_and_exact_window_twice() {
        let probe = pending(&TextAccess::default());
        assert!(matches!(
            probe.observe(|| Some(ANCHOR), || panic!("no owner")),
            Observation::Missing
        ));
        assert!(
            matches!(probe.observe(|| Some(EDITOR), || true), Observation::Verified(w) if Some(w) == EDITOR.owner())
        );
        assert!(matches!(
            probe.observe(|| Some(EDITOR), || false),
            Observation::Changed
        ));
        for other in [
            None,
            Some(X11Focus {
                client: 12,
                ..EDITOR
            }),
            Some(X11Focus {
                keyboard: 23,
                ..EDITOR
            }),
            Some(X11Focus {
                pid: Some(99),
                ..EDITOR
            }),
        ] {
            assert!(matches!(
                probe.observe(|| other, || panic!("wrong client")),
                Observation::Changed
            ));
            let mut observations = [Some(EDITOR), other].into_iter();
            assert!(matches!(
                probe.observe(|| observations.next().unwrap(), || true),
                Observation::Changed
            ));
        }
    }

    #[test]
    fn missing_window_probes_are_bounded_and_never_replace_known_owners() {
        let access = TextAccess::default();
        let mut probe = pending(&access);
        let start = probe.started;
        let epoch = access.probe_epoch();
        assert!(WindowProbe::for_incomplete_focus(77, None, epoch, epoch).is_none());
        assert!(WindowProbe::for_incomplete_focus(77, Some(EDITOR), epoch, epoch).is_none());
        assert_eq!(probe.delay(start, epoch), Some(Duration::from_millis(4)));
        assert_eq!(probe.delay(start + LIMIT, epoch), None);
        for ms in ATTEMPTS_MS {
            assert_eq!(
                probe.delay(start + Duration::from_millis(ms), epoch),
                Some(Duration::ZERO)
            );
            probe.attempt += 1;
        }
        assert_eq!(probe.delay(start + Duration::from_millis(50), epoch), None);
    }

    #[test]
    fn first_wm_publication_must_confirm_the_already_identified_keyboard_client() {
        let access = TextAccess::default();
        let initial = access.probe_epoch();
        let keyboard = X11Focus {
            keyboard: 11,
            client: 11,
            pid: Some(77),
            active: 0,
        };
        assert!(keyboard.owner().is_none());
        let probe =
            WindowProbe::for_incomplete_focus(77, Some(keyboard), initial, initial).unwrap();
        for unknown in [
            X11Focus {
                pid: None,
                ..keyboard
            },
            X11Focus {
                pid: Some(88),
                ..keyboard
            },
            X11Focus {
                keyboard: 0,
                ..keyboard
            },
            X11Focus {
                client: 1,
                ..keyboard
            },
        ] {
            assert!(
                WindowProbe::for_incomplete_focus(77, Some(unknown), initial, initial).is_none()
            );
        }
        access.active_window_changed();
        assert!(probe.delay(probe.started, access.probe_epoch()).is_some());
        let active = X11Focus {
            active: 11,
            ..keyboard
        };
        let changed_child = X11Focus {
            keyboard: 22,
            ..active
        };
        assert!(matches!(
            probe.observe(|| Some(changed_child), || panic!("new keyboard window")),
            Observation::Changed
        ));
        assert!(
            matches!(probe.observe(|| Some(active), || true), Observation::Verified(w) if Some(w) == active.owner())
        );
        let other = X11Focus {
            client: 12,
            keyboard: 12,
            ..active
        };
        assert!(matches!(
            probe.observe(|| Some(other), || true),
            Observation::Changed
        ));
        access.active_window_changed();
        assert_eq!(probe.delay(probe.started, access.probe_epoch()), None);
    }

    #[test]
    fn grabs_and_window_changes_during_publication_or_sampling_cancel_discovery() {
        let access = TextAccess::default();
        let probe = pending(&access);
        let before = access.probe_epoch();
        let check = || {
            let now = access.probe_epoch();
            assert!(WindowProbe::for_incomplete_focus(77, Some(ANCHOR), before, now).is_none());
            assert_eq!(probe.delay(probe.started, now), None);
        };
        access.note_x11_grab(5);
        check();
        assert!(WindowProbe::for_incomplete_focus(77, Some(ANCHOR), None, None).is_none());
        access.finish_x11_grab(4);
        assert!(access.probe_epoch().is_none());
        access.finish_x11_grab(5);
        assert!(access.probe_epoch().is_some());
        check();
        let fresh = pending(&access);
        let start = access.probe_epoch();
        access.active_window_changed();
        access.active_window_changed();
        assert_eq!(fresh.delay(fresh.started, access.probe_epoch()), None);
        assert!(
            WindowProbe::for_incomplete_focus(77, Some(ANCHOR), start, access.probe_epoch())
                .is_none()
        );
    }
}
