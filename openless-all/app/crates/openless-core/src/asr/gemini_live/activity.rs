//! Bound one manual speech activity and retain its audio for a single retry.

use std::time::Duration;

const SILENCE_PEAK: u16 = 180;
const PAUSE: Duration = Duration::from_millis(500);

#[derive(Clone, Copy)]
pub(super) struct Limits {
    pub target: Duration,
    pub maximum: Duration,
    pub session: Duration,
}

impl Limits {
    pub const DEFAULT: Self = Self {
        target: Duration::from_secs(150),
        maximum: Duration::from_secs(180),
        // Leave a margin before the provider's ten-minute connection limit.
        session: Duration::from_secs(540),
    };

    pub fn renew_after(self, elapsed: Duration) -> bool {
        elapsed + self.maximum + super::FINISH_TIMEOUT >= self.session
    }
}

#[derive(Default)]
pub(super) struct Audio {
    pub pcm: Vec<u8>,
    quiet_bytes: usize,
}

impl Audio {
    pub fn is_quiet(&self) -> bool {
        self.quiet_bytes == self.pcm.len()
    }

    /// Use the same noise floor for detecting pauses and finishing quiet turns.
    pub fn push(&mut self, frame: &[u8], limits: Limits) -> bool {
        self.pcm.extend_from_slice(frame);
        let quiet = frame
            .as_chunks::<2>()
            .0
            .iter()
            .all(|sample| i16::from_le_bytes(*sample).unsigned_abs() <= SILENCE_PEAK);
        self.quiet_bytes = if quiet {
            self.quiet_bytes + frame.len()
        } else {
            0
        };
        let elapsed = duration(self.pcm.len());
        elapsed >= limits.maximum
            || (elapsed >= limits.target && duration(self.quiet_bytes) >= PAUSE)
    }
}

/// Exact sample time for 16 kHz mono PCM16, including short trailing frames.
pub(super) fn duration(bytes: usize) -> Duration {
    Duration::from_nanos(bytes as u64 * 1_000_000_000 / 32_000)
}
