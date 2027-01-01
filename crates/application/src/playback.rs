use std::sync::{
    atomic::{AtomicBool, AtomicU64, Ordering},
    Arc,
};

#[derive(Default)]
pub struct Transport {
    pub stopped: AtomicBool,
    pub paused: AtomicBool,
    pub position: AtomicU64,
    pub duration: AtomicU64,
    seek: AtomicU64,
    pub failed: AtomicBool,
    worker: std::sync::OnceLock<std::thread::Thread>,
}
const FRACTION: u64 = 1 << 63;
impl Transport {
    pub fn take_seek_ms(&self) -> Option<u64> {
        let request = self.seek.swap(0, Ordering::AcqRel);
        if request == 0 {
            return None;
        }
        let end = self.duration.load(Ordering::Acquire).saturating_sub(1);
        let ms = if request & FRACTION != 0 {
            let fraction = f32::from_bits(request as u32);
            (fraction as f64 * end as f64) as u64
        } else {
            request - 1
        };
        Some(ms.min(end))
    }
    pub fn seek_ratio(&self, value: f32) {
        let ratio = value.clamp(0., 1.);
        self.position.store(
            (ratio as f64 * self.duration.load(Ordering::Acquire) as f64) as u64,
            Ordering::Release,
        );
        self.seek
            .store(FRACTION | u64::from(ratio.to_bits()), Ordering::Release);
        self.wake();
    }

    pub fn attach(&self) {
        let _ = self.worker.set(std::thread::current());
    }
    pub fn wake(&self) {
        if let Some(t) = self.worker.get() {
            t.unpark()
        }
    }
    pub fn stop(&self) {
        self.stopped.store(true, Ordering::Release);
        self.wake()
    }
    pub fn pause(&self, paused: bool) {
        self.paused.store(paused, Ordering::Release);
        self.wake()
    }
    pub fn seek_ms(&self, value: u64) {
        let duration = self.duration.load(Ordering::Acquire);
        let target = if duration == 0 {
            value
        } else {
            value.min(duration.saturating_sub(1))
        };
        self.position.store(target, Ordering::Release);
        self.seek.store(
            target.saturating_add(1).min(FRACTION - 1),
            Ordering::Release,
        );
        self.wake()
    }
}
/// Archived recordings are streamed. Short bundled tutorial clips are decoded
/// once in memory and reused between loops without a temporary filesystem path.
#[derive(Clone)]
pub enum PlaybackSource {
    Recording(std::path::PathBuf),
    Tutorial(Arc<[u8]>),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_latest_seek_is_consumed_and_it_uses_the_decoded_duration() {
        let player = Transport::default();
        player.seek_ms(700);
        player.seek_ratio(0.25);
        player.duration.store(4001, Ordering::Release);
        assert_eq!(player.take_seek_ms(), Some(1000));
        assert_eq!(player.take_seek_ms(), None);

        player.seek_ratio(2.);
        assert_eq!(player.take_seek_ms(), Some(4000));
        player.seek_ms(u64::MAX);
        assert_eq!(player.take_seek_ms(), Some(4000));
        player.seek_ms(0);
        assert_eq!(player.take_seek_ms(), Some(0));
        assert_eq!(player.take_seek_ms(), None);
    }

    #[test]
    fn stopping_a_paused_worker_wakes_it_and_releases_the_session() {
        let player = Arc::new(Transport::default());
        let weak = Arc::downgrade(&player);
        player.pause(true);
        let worker = player.clone();
        let (ready, waiting) = std::sync::mpsc::channel();
        let handle = std::thread::spawn(move || {
            worker.attach();
            assert!(worker.paused.load(Ordering::Acquire));
            ready.send(()).unwrap();
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
            loop {
                std::thread::park_timeout(
                    deadline.saturating_duration_since(std::time::Instant::now()),
                );
                assert!(std::time::Instant::now() < deadline, "worker was not woken");
                if worker.stopped.load(Ordering::Acquire) {
                    break;
                }
            }
        });
        waiting.recv().unwrap();
        player.stop();
        player.stop();
        drop(player);
        handle.join().unwrap();
        assert!(weak.upgrade().is_none());
    }
}
