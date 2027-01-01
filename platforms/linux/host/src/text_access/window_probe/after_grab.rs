//! A fresh focused=1 can arrive while an earlier shortcut still owns the
//! keyboard. Retain evidence for the next press, never a usable binding.
use super::{KeyboardClient, ProbeEpoch, TextAccess, X11Focus, IDLE, LIMIT};
use crate::text_access::{revoke, NativeTarget};
use std::sync::Arc;
use std::time::{Duration, Instant};

// events.process waits on D-Bus, not the key listener's condition variable.
// Bound that wait only while the new field is waiting for this key release.
pub(super) const RELEASE_WAIT: Duration = Duration::from_millis(16);

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::text_access) struct DeferredFocus {
    receiver: X11Focus,
    released: ProbeEpoch,
    announcement_deadline: Option<Instant>,
}

impl DeferredFocus {
    pub(super) fn anchor(
        pid: u32,
        observed: Option<X11Focus>,
        epoch: ProbeEpoch,
        deadline: Instant,
    ) -> Option<Self> {
        let sample = observed?;
        let receiver = KeyboardClient::original(pid, Some(sample), epoch.window)?.expected;
        Some(Self {
            receiver,
            announcement_deadline: (epoch.held && !sample.announced()).then_some(deadline),
            released: ProbeEpoch {
                held: false,
                ..epoch
            },
        })
    }

    // While the original shortcut is held, an unannounced receiver can
    // receive its first publication. This never grants a usable binding.
    pub(in crate::text_access) fn announcement(
        &mut self,
        generation: u64,
        grabs: &super::GrabSequence,
    ) -> bool {
        if self
            .announcement_deadline
            .is_none_or(|deadline| Instant::now() >= deadline)
            || generation != self.released.window.wrapping_add(1)
            || !grabs.held()
            || grabs.serial() != self.released.grab
        {
            return false;
        }
        self.announcement_deadline = None;
        self.released.window = generation;
        true
    }

    pub(super) fn waiting(self, current: Option<ProbeEpoch>) -> bool {
        current
            == Some(ProbeEpoch {
                held: true,
                ..self.released
            })
    }

    fn eligible(self, field: &NativeTarget) -> bool {
        field.deferred_focus == Some(self)
            && field.native_x11
            && field.editable
            && field.keyboard_client.is_none()
            && field.x11_window.is_none()
            && field.window_probe.is_none()
            && !field.checking_focus
            && field.grab.is_none()
            && field.blurred.is_none()
            && field.ensure_live().is_ok()
    }

    fn verify(
        self,
        access: &TextAccess,
        started: Instant,
        mut read: impl FnMut() -> Option<X11Focus>,
        mut focused: impl FnMut() -> bool,
    ) -> Option<KeyboardClient> {
        if self
            .announcement_deadline
            .is_some_and(|deadline| started >= deadline)
            || access.probe_epoch() != Some(self.released)
            || access.begin_proof(self.released, started) != Some(self.released)
            || !access.verify_receiver(self.receiver, self.released, started, read()?, read, || {
                focused().then_some(true)
            })
        {
            return None;
        }
        KeyboardClient::original(
            self.receiver.pid?,
            Some(self.receiver),
            self.released.window,
        )
    }
}

impl TextAccess {
    // Only the AT-SPI worker executes the queries. A release during the
    // initial metadata calls takes the same path without needing a wakeup.
    pub(super) fn resume_after_grab(
        &self,
        candidate: &NativeTarget,
        deferred: DeferredFocus,
        read: impl FnMut() -> Option<X11Focus>,
        focused: impl FnMut() -> bool,
    ) -> Duration {
        let started = Instant::now();
        let verified = if deferred.eligible(candidate) {
            deferred.verify(self, started, read, focused)
        } else {
            None
        };
        let mut current = self.target.lock().unwrap();
        let Some(field) = current.as_mut().filter(|field| {
            Arc::ptr_eq(&candidate.field, &field.field)
                && Arc::ptr_eq(&candidate.alive, &field.alive)
                && field.deferred_focus == Some(deferred)
        }) else {
            return IDLE;
        };
        if let Some(client) = verified.filter(|_| {
            deferred.eligible(field)
                && self.probe_epoch() == Some(deferred.released)
                && started.elapsed() < LIMIT
        }) {
            field.keyboard_client = Some(client);
            field.x11_window = client.expected_window();
            field.deferred_focus = None;
            log::debug!("[text-target] verified fresh editor after shortcut release");
        } else {
            revoke(&mut current);
            log::debug!("[text-target] rejected deferred editor after shortcut release");
        }
        self.focus_changed.notify_all();
        IDLE
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EDITOR: X11Focus = X11Focus {
        keyboard: 33,
        client: 22,
        active: 22,
        pid: Some(71),
        previous: None,
    };

    fn defer(access: &TextAccess, release_during_metadata: bool) -> DeferredFocus {
        access.note_x11_grab(6);
        let signal = access.signal_epoch();
        assert!(access.probe_epoch().is_none());
        if release_during_metadata {
            access.finish_x11_grab(6);
        }
        let result = access.initial_keyboard_focus(
            71,
            signal,
            || Some(EDITOR),
            || panic!("held field is not verified yet"),
        );
        assert!(result.client.is_none() && result.observed.is_none() && result.probe.is_none());
        result.deferred.unwrap()
    }

    #[test]
    fn only_release_of_the_original_press_can_authorize_new_field_verification() {
        for early in [false, true] {
            let access = TextAccess::default();
            let pending = defer(&access, early);
            if !early {
                access.finish_x11_grab(99);
                assert!(pending.waiting(access.signal_epoch()));
                assert!(pending
                    .verify(&access, Instant::now(), || panic!(), || panic!())
                    .is_none());
                access.finish_x11_grab(6);
            }
            assert!(!pending.waiting(access.signal_epoch()));
            let mut reads = 0;
            let mut checks = 0;
            let client = pending
                .verify(
                    &access,
                    Instant::now(),
                    || {
                        assert!(access.target.try_lock().is_ok());
                        reads += 1;
                        Some(EDITOR)
                    },
                    || {
                        assert!(access.target.try_lock().is_ok());
                        checks += 1;
                        true
                    },
                )
                .unwrap();
            assert_eq!((reads, checks), (2, 1));
            assert!(client.is_published(0, EDITOR.owner()));
            assert!(client.confirm(1, || panic!("new switch")).is_none());
        }
    }

    #[test]
    fn held_focus_is_not_a_retry_for_missing_evidence_or_a_later_grab() {
        for observed in [
            None,
            Some(X11Focus {
                pid: None,
                ..EDITOR
            }),
            Some(X11Focus {
                pid: Some(72),
                ..EDITOR
            }),
        ] {
            let access = TextAccess::default();
            access.note_x11_grab(6);
            let result = access.initial_keyboard_focus(
                71,
                access.signal_epoch(),
                || observed,
                || panic!("no receiver"),
            );
            assert!(result.deferred.is_none() && result.client.is_none());
        }
        let access = TextAccess::default();
        access.note_x11_grab(6);
        let signal = access.signal_epoch();
        access.finish_x11_grab(6);
        access.note_x11_grab(7);
        let result =
            access.initial_keyboard_focus(71, signal, || Some(EDITOR), || panic!("different grab"));
        assert!(result.deferred.is_none() && result.client.is_none());
    }

    #[test]
    fn release_verification_rejects_changed_focus_grabs_errors_and_timeouts() {
        for wrong in [
            None,
            Some(X11Focus {
                keyboard: 34,
                ..EDITOR
            }),
            Some(X11Focus {
                active: 44,
                client: 44,
                ..EDITOR
            }),
            Some(X11Focus {
                active: 0,
                ..EDITOR
            }),
            Some(X11Focus {
                pid: Some(72),
                ..EDITOR
            }),
            Some(X11Focus {
                pid: None,
                ..EDITOR
            }),
        ] {
            for change in [1, 2] {
                let access = TextAccess::default();
                let pending = defer(&access, true);
                let mut reads = 0;
                assert!(pending
                    .verify(
                        &access,
                        Instant::now(),
                        || {
                            reads += 1;
                            if reads == change {
                                wrong
                            } else {
                                Some(EDITOR)
                            }
                        },
                        || true
                    )
                    .is_none());
            }
        }
        for interference in 0..5 {
            let access = TextAccess::default();
            let pending = defer(&access, true);
            let started = if interference == 4 {
                Instant::now() - LIMIT
            } else {
                Instant::now()
            };
            assert!(pending
                .verify(
                    &access,
                    started,
                    || Some(EDITOR),
                    || {
                        match interference {
                            0 => return false,
                            1 => access.active_window_changed(),
                            2 => access.note_x11_grab(7),
                            3 => {
                                access.note_x11_grab(7);
                                access.finish_x11_grab(7);
                            }
                            _ => panic!("expired before GTK query"),
                        }
                        true
                    }
                )
                .is_none());
        }
    }

    #[test]
    fn held_backlog_can_only_complete_one_outstanding_announcement() {
        for announced in [false, true] {
            let access = TextAccess::default();
            access.note_x11_grab(6);
            let signal = access.signal_epoch();
            for _ in 0..7 {
                access.active_window_changed();
            }
            let sample = X11Focus {
                active: if announced { EDITOR.client } else { 0 },
                ..EDITOR
            };
            let mut deferred = access
                .initial_keyboard_focus(71, signal, || Some(sample), || panic!("held"))
                .deferred
                .unwrap();
            assert_eq!(deferred.released.window, 7);
            if !announced {
                access.active_window_changed();
                assert!(deferred.announcement(8, &access.grabs.lock().unwrap()));
                assert_eq!(deferred.released.window, 8);
            }
            assert!(
                !deferred.announcement(deferred.released.window + 1, &access.grabs.lock().unwrap())
            );
            assert!(deferred.waiting(access.signal_epoch()));
            access.finish_x11_grab(6);
            let client = deferred
                .verify(&access, Instant::now(), || Some(EDITOR), || true)
                .unwrap();
            assert!(client.is_published(deferred.released.window, EDITOR.owner()));
            access.active_window_changed();
            assert!(deferred
                .verify(&access, Instant::now(), || panic!(), || panic!())
                .is_none());
        }
    }

    #[test]
    fn deferred_announcement_cannot_cross_a_deadline_or_a_different_grab() {
        let access = TextAccess::default();
        access.note_x11_grab(6);
        let signal = access.signal_epoch().unwrap();
        let sample = Some(X11Focus {
            active: 0,
            ..EDITOR
        });
        let mut expired = DeferredFocus::anchor(71, sample, signal, Instant::now()).unwrap();
        assert!(!expired.announcement(1, &access.grabs.lock().unwrap()));
        let mut pending =
            DeferredFocus::anchor(71, sample, signal, Instant::now() + LIMIT).unwrap();
        access.finish_x11_grab(6);
        assert!(!pending.announcement(1, &access.grabs.lock().unwrap()));
        access.note_x11_grab(7);
        assert!(!pending.announcement(1, &access.grabs.lock().unwrap()));
    }
}
