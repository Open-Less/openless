//! Standalone Shift taps. No timer can outlive a recording: expiry is checked on input.
use std::collections::BTreeSet;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShiftTranslationContext {
    pub session_id: openless_core::SessionId,
    pub preferences_revision: u64,
    pub tap_count: u8,
    /// The native recording controller may stay held while Shift is tapped.
    pub held_recording_key: Option<u16>,
}

pub type ShiftTranslationSource =
    std::sync::Arc<dyn Fn() -> Option<ShiftTranslationContext> + Send + Sync>;

const TAP_MAX: Duration = Duration::from_millis(350);
const TAP_GAP: Duration = Duration::from_millis(400);

#[derive(Default)]
pub struct ShiftTranslationGesture {
    context: Option<ShiftTranslationContext>,
    held: BTreeSet<u16>,
    press: Option<(u16, Instant)>,
    taps: u8,
    last_release: Option<Instant>,
}

impl ShiftTranslationGesture {
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Every keyboard/button edge is observed, including events consumed by another shortcut.
    /// `other_modifiers` also rejects modifiers held before this listener was installed.
    pub fn observe(
        &mut self,
        context: Option<ShiftTranslationContext>,
        key: u16,
        shift: bool,
        down: bool,
        other_modifiers: bool,
        now: Instant,
    ) -> Option<ShiftTranslationContext> {
        if self.context != context {
            self.context = context;
            self.invalidate();
        }
        let controller = context.and_then(|value| value.held_recording_key);
        if down {
            let alone = self.held.iter().all(|held| Some(*held) == controller);
            let fresh = self.held.insert(key);
            if !shift || !alone || !fresh || other_modifiers || context.is_none() {
                self.invalidate();
                return None;
            }
            if self
                .last_release
                .is_some_and(|at| now.saturating_duration_since(at) > TAP_GAP)
            {
                self.taps = 0;
            }
            self.press = Some((key, now));
            return None;
        }
        self.held.remove(&key);
        if Some(key) == controller {
            self.invalidate();
            return None;
        }
        let Some((pressed_key, at)) = self.press else {
            return None;
        };
        if pressed_key != key {
            return None;
        }
        self.press = None;
        if !shift
            || other_modifiers
            || self.held.iter().any(|held| Some(*held) != controller)
            || now.saturating_duration_since(at) > TAP_MAX
        {
            self.invalidate();
            return None;
        }
        let context = context?;
        self.taps += 1;
        self.last_release = Some(now);
        if self.taps == context.tap_count {
            self.invalidate();
            Some(context)
        } else {
            None
        }
    }

    pub fn invalidate(&mut self) {
        self.press = None;
        self.taps = 0;
        self.last_release = None;
    }
}
