use std::collections::BTreeSet;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShiftTranslationContext {
    pub session_id: crate::SessionId,
    pub preferences_revision: u64,
    pub tap_count: u8,
    pub held_recording_key: Option<u16>,
}

impl ShiftTranslationContext {
    /// Bind both edges to the same capture and preference revision. The
    /// recording key, if any, is filled in by the native listener.
    pub fn for_recording(core: &crate::OpenLessBackend) -> Option<Self> {
        let state = core.snapshot();
        if !matches!(
            state.dictation.phase,
            crate::DictationPhase::Starting | crate::DictationPhase::Recording
        ) {
            return None;
        }
        Some(Self {
            session_id: state.dictation.session_id?,
            preferences_revision: state.preferences_revision,
            tap_count: core.get_preferences().translation_shift_tap_count(),
            held_recording_key: None,
        })
    }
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
        let (pressed_key, at) = self.press?;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn taps_never_cross_a_recording_or_settings_change() {
        let mut keys = ShiftTranslationGesture::default();
        let first = ShiftTranslationContext {
            session_id: crate::SessionId::new(),
            preferences_revision: 7,
            tap_count: 2,
            held_recording_key: None,
        };
        let next = ShiftTranslationContext {
            session_id: crate::SessionId::new(),
            ..first
        };
        let changed = ShiftTranslationContext {
            preferences_revision: 8,
            ..next
        };
        let now = Instant::now();
        let mut edge = |context, down, at| {
            keys.observe(
                Some(context),
                50,
                true,
                down,
                false,
                now + Duration::from_millis(at),
            )
        };
        for (context, start) in [(first, 0), (next, 80), (changed, 160)] {
            assert_eq!(edge(context, true, start), None);
            assert_eq!(edge(context, false, start + 40), None);
        }
        assert_eq!(edge(changed, true, 230), None);
        assert_eq!(edge(changed, false, 265), Some(changed));
        assert_eq!(edge(changed, true, 300), None);
        assert_eq!(edge(changed, false, 735), None);
        assert_eq!(edge(changed, true, 750), None);
        assert_eq!(edge(changed, false, 780), None);
    }
}
