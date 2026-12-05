use std::time::{Duration, Instant};

const MODIFIER_GRACE_PERIOD: Duration = Duration::from_secs(3);

#[derive(Clone, Copy)]
pub enum Phase {
    Recording,
    Transcribing,
    WaitingForModifiers { deadline: Instant },
}

impl Phase {
    pub fn label(self) -> &'static str {
        match self {
            Self::Recording => "录音中…",
            Self::Transcribing => "转写中…",
            Self::WaitingForModifiers { .. } => "请松开修饰键…",
        }
    }

    pub fn wait_for_modifiers(now: Instant) -> Self {
        Self::WaitingForModifiers {
            deadline: now + MODIFIER_GRACE_PERIOD,
        }
    }

    pub fn writeback_expired(self, now: Instant) -> bool {
        matches!(self, Self::WaitingForModifiers { deadline } if now >= deadline)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modifier_wait_allows_slow_release_and_expires_on_the_original_deadline() {
        let transcribed_at = Instant::now();
        let waiting = Phase::wait_for_modifiers(transcribed_at);
        assert_eq!(waiting.label(), "请松开修饰键…");
        assert!(!waiting.writeback_expired(transcribed_at + Duration::from_millis(1600)));
        assert!(!waiting.writeback_expired(transcribed_at + Duration::from_millis(2999)));
        assert!(waiting.writeback_expired(transcribed_at + Duration::from_secs(3)));
    }

    #[test]
    fn recording_and_transcription_do_not_consume_the_modifier_wait() {
        let later = Instant::now() + Duration::from_secs(30);
        assert_eq!(Phase::Recording.label(), "录音中…");
        assert_eq!(Phase::Transcribing.label(), "转写中…");
        assert!(!Phase::Recording.writeback_expired(later));
        assert!(!Phase::Transcribing.writeback_expired(later));
    }
}
