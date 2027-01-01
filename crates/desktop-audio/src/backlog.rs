//! Bound pending microphone work independently of the driver's callback size.
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;

// Also bound channel metadata for zero-length and sub-millisecond callbacks.
pub const MAX_CALLBACKS: usize = 4096;
const MAX_MICROS: u64 = 3_000_000;
const MAX_BYTES: usize = 8 * 1024 * 1024;

#[derive(Default)]
pub struct Backlog {
    micros: AtomicU64,
    bytes: AtomicUsize,
}

impl Backlog {
    pub fn micros(&self) -> u64 {
        self.micros.load(Ordering::Acquire)
    }

    pub fn bytes(&self) -> usize {
        self.bytes.load(Ordering::Acquire)
    }

    pub fn reserve(
        self: &Arc<Self>,
        samples: &[f32],
        channels: usize,
        sample_rate: u32,
    ) -> Option<Reservation> {
        let rate = u64::from(sample_rate).checked_mul(channels as u64)?;
        if rate == 0 {
            return None;
        }
        let bytes = std::mem::size_of_val(samples);
        self.bytes
            .try_update(Ordering::AcqRel, Ordering::Acquire, |used| {
                used.checked_add(bytes).filter(|next| *next <= MAX_BYTES)
            })
            .ok()?;
        let micros = (samples.len() as u64 * 1_000_000).div_ceil(rate);
        if self
            .micros
            .try_update(Ordering::AcqRel, Ordering::Acquire, |used| {
                used.checked_add(micros).filter(|next| *next <= MAX_MICROS)
            })
            .is_err()
        {
            self.bytes.fetch_sub(bytes, Ordering::AcqRel);
            return None;
        }
        Some(Reservation {
            backlog: Arc::clone(self),
            micros,
            bytes,
        })
    }
}

#[must_use = "keep the reservation with the frame until processing completes"]
pub struct Reservation {
    backlog: Arc<Backlog>,
    micros: u64,
    bytes: usize,
}

impl Drop for Reservation {
    fn drop(&mut self) {
        self.backlog.micros.fetch_sub(self.micros, Ordering::AcqRel);
        self.backlog.bytes.fetch_sub(self.bytes, Ordering::AcqRel);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalid_formats_and_partial_frames_cannot_understate_the_backlog() {
        let queue = Arc::new(Backlog::default());
        assert!(queue.reserve(&[0.], 0, 48_000).is_none());
        assert!(queue.reserve(&[0.], 1, 0).is_none());
        assert_eq!((queue.bytes(), queue.micros()), (0, 0));
        let sample = queue.reserve(&[0.], 2, 44_100).unwrap();
        assert_eq!((queue.bytes(), queue.micros()), (4, 12));
        drop(sample);
        assert_eq!((queue.bytes(), queue.micros()), (0, 0));
    }

    #[test]
    fn concurrent_producers_share_one_budget_and_release_every_reservation() {
        let queue = Arc::new(Backlog::default());
        let barrier = std::sync::Barrier::new(8);
        let admitted = std::thread::scope(|scope| {
            let threads = (0..8)
                .map(|_| {
                    scope.spawn(|| {
                        barrier.wait();
                        queue.reserve(&[0.; 16_000], 1, 16_000)
                    })
                })
                .collect::<Vec<_>>();
            threads
                .into_iter()
                .filter_map(|t| t.join().unwrap())
                .collect::<Vec<_>>()
        });
        assert_eq!(admitted.len(), 3);
        assert_eq!((queue.bytes(), queue.micros()), (192_000, 3_000_000));
        drop(admitted);
        assert_eq!((queue.bytes(), queue.micros()), (0, 0));
    }
}
