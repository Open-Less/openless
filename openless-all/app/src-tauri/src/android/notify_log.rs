use std::time::{Duration, Instant};

/// A bounded set of distinct bridge errors. Never suppress delivery itself.
#[derive(Default)]
pub(super) struct FailureWindow {
    recent: std::collections::VecDeque<(String, Instant, u64)>,
}

impl FailureWindow {
    pub(super) fn record(&mut self, error: &str, now: Instant) -> Option<u64> {
        if let Some((_, last, count)) = self.recent.iter_mut().find(|(key, _, _)| key == error) {
            if now.duration_since(*last) < Duration::from_secs(60) {
                *count = count.saturating_add(1);
                return None;
            }
            *last = now;
            return Some(std::mem::take(count));
        }
        if self.recent.len() == 8 {
            self.recent.pop_front();
        }
        self.recent.push_back((error.into(), now, 0));
        Some(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_failure_and_later_summary_only() {
        let mut window = FailureWindow::default();
        let now = Instant::now();
        assert_eq!(window.record("context", now), Some(0));
        assert_eq!(window.record("JNI", now), Some(0));
        for _ in 0..100 {
            assert_eq!(
                window.record("context", now + Duration::from_secs(59)),
                None
            );
        }
        assert_eq!(
            window.record("context", now + Duration::from_secs(60)),
            Some(100)
        );
        assert_eq!(
            window.record("context", now + Duration::from_secs(120)),
            Some(0)
        );
    }
}
