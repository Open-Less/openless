use std::time::Instant;

const MAX_AUTOMATIC_RETRIES: u8 = 5;

#[derive(Default)]
pub(crate) struct WindowRecovery {
    generation: u64,
    pending: Option<Instant>,
    attempts: u8,
}

impl WindowRecovery {
    pub(crate) fn cancel(&mut self) {
        self.pending = None;
    }

    pub(crate) fn reset(&mut self) {
        // A detached timer can outlive a close/reopen, even at the same Instant.
        self.cancel();
        self.attempts = 0;
    }

    pub(crate) fn schedule(&mut self, stamp: Instant) -> Option<u64> {
        if self.pending == Some(stamp) || self.attempts >= MAX_AUTOMATIC_RETRIES {
            return None;
        }
        self.generation = self.generation.wrapping_add(1);
        self.pending = Some(stamp);
        Some(self.generation)
    }

    pub(crate) fn begin(&mut self, generation: u64, current: Option<Instant>) -> bool {
        if self.generation != generation {
            return false; // Never take a newer timer's slot.
        }
        let Some(stamp) = self.pending.take() else {
            return false;
        };
        if current != Some(stamp) {
            return false;
        }
        self.attempts += 1;
        true
    }
}

pub(crate) fn validate_meter_windows<T>(
    windows: &mut Vec<T>,
    level_changed: bool,
    mut update: impl FnMut(&T, bool) -> bool,
) -> bool {
    let before = windows.len();
    windows.retain(|window| update(window, level_changed));
    windows.len() != before
}

#[cfg(test)]
mod tests {
    use super::{WindowRecovery, validate_meter_windows};
    use std::time::{Duration, Instant};

    #[test]
    fn old_window_recovery_cannot_claim_a_replacement_even_at_the_same_instant() {
        let now = Instant::now();
        let mut recovery = WindowRecovery::default();
        let old = recovery.schedule(now).unwrap();
        assert!(recovery.schedule(now).is_none());
        recovery.reset();
        assert!(!recovery.begin(old, Some(now)));
        let next = recovery.schedule(now).unwrap();
        assert!(!recovery.begin(old, Some(now)));
        assert!(recovery.begin(next, Some(now)));
        assert!(!recovery.begin(next, Some(now)));
    }

    #[test]
    fn superseded_or_ineligible_window_recovery_does_not_spend_an_attempt() {
        let now = Instant::now();
        let later = now + Duration::from_secs(1);
        let mut recovery = WindowRecovery::default();
        let old = recovery.schedule(now).unwrap();
        let new = recovery.schedule(later).unwrap();
        assert!(!recovery.begin(old, Some(now)));
        assert!(!recovery.begin(new, None));
        let stale = recovery.schedule(now).unwrap();
        assert!(!recovery.begin(stale, Some(later)));
        assert_eq!(recovery.attempts, 0);
    }

    #[test]
    fn window_recovery_stops_after_five_failures_until_reset() {
        let now = Instant::now();
        let mut recovery = WindowRecovery::default();
        for second in 0..5 {
            let stamp = now + Duration::from_secs(second);
            let generation = recovery.schedule(stamp).unwrap();
            assert!(recovery.begin(generation, Some(stamp)));
            recovery.cancel(); // Another failed creation is not a new session.
        }
        assert!(recovery.schedule(now + Duration::from_secs(5)).is_none());
        recovery.reset();
        assert!(recovery.schedule(now + Duration::from_secs(6)).is_some());
    }

    #[test]
    fn lost_windows_are_detected_without_a_level_change() {
        let mut windows = vec![true, false];
        let mut checked = 0;
        let lost = validate_meter_windows(&mut windows, false, |alive, level_changed| {
            checked += 1;
            assert!(!level_changed);
            *alive
        });
        assert!(lost);
        assert_eq!(checked, 2);
        assert_eq!(windows, vec![true]);
    }

    #[test]
    fn live_windows_are_kept_without_a_level_change() {
        let mut windows = vec![true, true];
        let lost = validate_meter_windows(&mut windows, false, |alive, level_changed| {
            assert!(!level_changed);
            *alive
        });
        assert!(!lost);
        assert_eq!(windows, vec![true, true]);
    }
}
