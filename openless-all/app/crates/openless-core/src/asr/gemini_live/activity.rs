//! Retain one activity so a provider cut can be mapped back to exact PCM samples.

use std::time::Duration;

use super::CHUNK_BYTES;

const BYTES_PER_SECOND: usize = 32_000;
const PAUSE_BYTES: usize = BYTES_PER_SECOND / 2;
const SILENCE_PEAK: u16 = 180;
pub(super) const MAX_ACTIVITY: Duration = Duration::from_secs(180);

#[derive(Default)]
pub(super) struct Audio {
    pub pcm: Vec<u8>,
    quiet_bytes: usize,
}

impl Audio {
    pub fn is_quiet(&self) -> bool {
        self.quiet_bytes == self.pcm.len()
    }

    /// Prefer a half-second pause. Bound continuous speech even when no pause arrives.
    pub fn push(&mut self, frame: &[u8], retry: bool) -> bool {
        self.pcm.extend_from_slice(frame);
        self.quiet_bytes = if quiet(frame) {
            self.quiet_bytes + frame.len()
        } else {
            0
        };
        let (target, maximum) = if retry {
            (75, 90)
        } else {
            (150, MAX_ACTIVITY.as_secs() as usize)
        };
        self.pcm.len() >= maximum * BYTES_PER_SECOND
            || (self.pcm.len() >= target * BYTES_PER_SECOND && self.quiet_bytes >= PAUSE_BYTES)
    }

    /// An offset during speech can omit an entire phrase even when every sample
    /// after the offset is replayed. Only trust coverage at a known pause.
    pub fn safe_cut(&self, offset: Option<usize>) -> Option<usize> {
        let end = offset?;
        let pause = self.pcm.get(end.checked_sub(PAUSE_BYTES)?..end)?;
        quiet(pause).then_some(end)
    }
}

fn quiet(pcm: &[u8]) -> bool {
    pcm.as_chunks::<2>()
        .0
        .iter()
        .all(|sample| i16::from_le_bytes(*sample).unsigned_abs() <= SILENCE_PEAK)
}

pub(super) fn frame_duration(bytes: usize) -> Duration {
    debug_assert!(bytes <= CHUNK_BYTES);
    Duration::from_nanos(bytes as u64 * 1_000_000_000 / BYTES_PER_SECOND as u64)
}
