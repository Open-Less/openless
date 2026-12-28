//! Bind one dictation to the GTK field that owned the shortcut.
use super::{
    changed, revoke, unavailable, x11_focus, InsertionTarget, KeyboardClient, NativeTarget,
    Position, TextAccess, X11Window, GRAB_RETURN_LIMIT,
};
use openless_core::BackendError;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::time::Instant;

impl TextAccess {
    pub(crate) fn capture_insertion(&self) -> Result<InsertionTarget, BackendError> {
        let (initial, serial, window_generation) = {
            let current = self.target.lock().unwrap();
            let initial = current.as_ref().ok_or_else(unavailable)?;
            let grabs = self.grabs.lock().unwrap();
            if !grabs.permits(&initial.field, Instant::now())
                || !initial.has_verified_receiver(self.window_generation.load(Ordering::Acquire))
            {
                return Err(changed());
            }
            (
                initial.clone(),
                grabs.serial(),
                self.window_generation.load(Ordering::Acquire),
            )
        };
        let confirm = |client: Option<KeyboardClient>, generation| {
            if !initial.native_x11 {
                return Ok(None);
            }
            let client = client.ok_or_else(changed)?;
            let sample = x11_focus();
            if let Some(window) = client.confirm(generation, || sample) {
                return Ok(Some(window));
            }
            // A conflicting or unreadable receiver must never be revived
            // merely because it later returns to the original XIDs.
            log::debug!("[text-target] frozen keyboard identity not confirmed");
            if !client.still_pending(sample) {
                let mut current = self.target.lock().unwrap();
                if current
                    .as_ref()
                    .is_some_and(|live| Arc::ptr_eq(&live.field, &initial.field))
                {
                    revoke(&mut current);
                    self.focus_changed.notify_all();
                }
            }
            Err(changed())
        };
        let window = confirm(initial.keyboard_client, window_generation)?;
        if window.is_some() {
            let mut current = self.target.lock().unwrap();
            let live = current
                .as_mut()
                .filter(|live| Arc::ptr_eq(&live.field, &initial.field))
                .ok_or_else(changed)?;
            live.keyboard_client
                .as_mut()
                .ok_or_else(changed)?
                .verified_pid();
        }
        log::debug!(
            "[text-target] capture editable={} live={} grab={} blurred={}",
            initial.editable,
            initial.alive.load(Ordering::Acquire),
            initial.grab_active(),
            initial.blurred.is_some()
        );
        let (mut target, position) = if initial.editable && initial.grab_active() {
            // A quick key-up can outrun GTK's focus-restored event. The same
            // field can freeze offsets during that gap. Reading text and the
            // eventual single write still require independently verified focus.
            let mut metadata = initial.clone();
            metadata.alive = Arc::new(AtomicBool::new(true));
            metadata.validate_mode(false).inspect_err(|_| {
                log::debug!("[text-target] original field metadata unavailable during grab")
            })?;
            let position = metadata.position().inspect_err(|_| {
                log::debug!("[text-target] original caret unavailable during grab")
            })?;
            if position.selection.is_some() {
                return Err(unavailable());
            }
            (initial.clone(), position)
        } else {
            self.insertion_position(&initial.field)?
        };
        let (client, generation) =
            self.confirm_capture(&initial, serial, window_generation, window, confirm, || {
                log::debug!("[text-target] awaiting classification on the original field")
            })?;
        target.keyboard_client = client.map(KeyboardClient::published);
        target.x11_window = window;
        Ok(InsertionTarget {
            access: self.clone(),
            target,
            position,
            window_generation: generation,
        })
    }

    // An OpenLess overlay can emit a focus event during either unlocked
    // keyboard query. Only classification of the original field is allowed
    // to complete here. A new grab, editor, or window invalidates the claim.
    pub(super) fn confirm_capture(
        &self,
        initial: &NativeTarget,
        serial: u64,
        original_generation: u64,
        expected: Option<X11Window>,
        mut confirm: impl FnMut(Option<KeyboardClient>, u64) -> Result<Option<X11Window>, BackendError>,
        mut on_wait: impl FnMut(),
    ) -> Result<(Option<KeyboardClient>, u64), BackendError> {
        let deadline = Instant::now() + GRAB_RETURN_LIMIT;
        let same = |live: &NativeTarget| Arc::ptr_eq(&live.field, &initial.field);
        let mut current = self.target.lock().unwrap();
        let mut checked_generation = None;
        loop {
            if current
                .as_ref()
                .is_some_and(|t| same(t) && t.checking_focus)
            {
                on_wait();
                let (guard, wait) = self
                    .focus_changed
                    .wait_timeout_while(
                        current,
                        deadline.saturating_duration_since(Instant::now()),
                        |slot| slot.as_ref().is_some_and(|t| same(t) && t.checking_focus),
                    )
                    .unwrap();
                current = guard;
                if wait.timed_out() || Instant::now() >= deadline {
                    log::debug!("[text-target] focus classification timed out");
                    return Err(changed());
                }
            }
            let live = current.as_ref().filter(|t| same(t)).ok_or_else(changed)?;
            let generation = self.window_generation.load(Ordering::Acquire);
            // Discovery is finished before capture. No WM change is admissible.
            if generation != original_generation
                || checked_generation.is_some_and(|prior| prior != generation)
                || self.grabs.lock().unwrap().serial() != serial
                || (initial.native_x11 && live.keyboard_client.is_none())
                || !(live.alive.load(Ordering::Acquire) || live.grab_return_pending())
            {
                return Err(changed());
            }
            let client = live.keyboard_client;
            drop(current);
            if confirm(client, generation)? != expected {
                return Err(changed());
            }
            current = self.target.lock().unwrap();
            let live = current.as_ref().filter(|t| same(t)).ok_or_else(changed)?;
            if self.window_generation.load(Ordering::Acquire) != generation
                || self.grabs.lock().unwrap().serial() != serial
                || (initial.native_x11 && live.keyboard_client.is_none())
            {
                return Err(changed());
            }
            if live.checking_focus {
                // Discard the sample taken during classification. Only retry
                // this read, never a text request, paste, or insertion.
                checked_generation = Some(generation);
                continue;
            }
            if !live.alive.load(Ordering::Acquire) && !live.grab_return_pending() {
                return Err(changed());
            }
            return Ok((client, generation));
        }
    }

    /// Read-only validation can be repeated across one grab. Once the editor
    /// is asked to mutate text we never retry or follow focus to another field.
    pub(super) fn insertion_position(
        &self,
        field: &Arc<()>,
    ) -> Result<(NativeTarget, Position), BackendError> {
        let deadline = Instant::now() + GRAB_RETURN_LIMIT;
        loop {
            let target =
                {
                    let current = self.target.lock().unwrap();
                    let (current, _) = self
                        .focus_changed
                        .wait_timeout_while(
                            current,
                            deadline.saturating_duration_since(Instant::now()),
                            |entry| {
                                entry.as_ref().is_some_and(|t| {
                                    Arc::ptr_eq(&t.field, field)
                                        && (t.checking_focus || t.grab_return_pending())
                                })
                            },
                        )
                        .unwrap();
                    current
                        .as_ref()
                        .filter(|t| Arc::ptr_eq(&t.field, field) && t.alive.load(Ordering::Acquire))
                        .cloned()
                        .ok_or_else(|| {
                            log::debug!(
                            "[text-target] frozen field unavailable current={} same={} pending={}",
                            current.is_some(),
                            current.as_ref().is_some_and(|live| Arc::ptr_eq(&live.field, field)),
                            current.as_ref().is_some_and(NativeTarget::grab_return_pending)
                        );
                            changed()
                        })?
                };
            let read = target
                .validate()
                .and_then(|_| target.position())
                .and_then(|position| {
                    if position.selection.is_some() {
                        return Err(unavailable());
                    }
                    target.validate_focus()?;
                    Ok(position)
                });
            if target.alive.load(Ordering::Acquire) || Instant::now() >= deadline {
                return read.map(|position| (target, position));
            }
        }
    }
}
