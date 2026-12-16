use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU64, Ordering},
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
pub struct Clip {
    pub id: String,
    pub controls: Arc<Transport>,
}
impl Drop for Clip {
    fn drop(&mut self) {
        self.controls.stop();
    }
}
impl Clip {
    pub fn seek(&self, ratio: f32) {
        self.controls.seek_ratio(ratio);
    }
    pub fn toggle(&self) {
        self.controls
            .pause(!self.controls.paused.load(Ordering::Acquire));
    }
}
