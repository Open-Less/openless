//! macOS inference resource policy using cooperative CPU-second checkpoints.
use std::{
    cell::Cell,
    time::{Duration, Instant},
};

const IDLE_SHARE: f64 = 0.8;
const MAX_CPU_THREADS: i32 = 2;

#[derive(Clone, Copy, Debug)]
pub(super) struct Budget {
    pub(super) cores: f64,
    pub(super) threads: i32,
}
impl Budget {
    fn from_idle(logical_cores: usize, idle_fraction: f64) -> Self {
        let idle = if idle_fraction.is_finite() {
            idle_fraction.clamp(0.0, 1.0)
        } else {
            0.25
        };
        let cores =
            (logical_cores.max(1) as f64 * idle * IDLE_SHARE).clamp(0.05, MAX_CPU_THREADS as f64);
        Self {
            cores,
            threads: (cores.floor() as i32).clamp(1, MAX_CPU_THREADS),
        }
    }
    pub(super) fn capture() -> Self {
        let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
        let budget = Self::from_idle(cores, idle_fraction().unwrap_or(0.25));
        log::info!(
            "[experimental-asr] CPU budget={:.2} core(s), native threads={}, idle share=80%, aggregate cap=2 cores",
            budget.cores,
            budget.threads
        );
        budget
    }
}

fn idle_fraction() -> Option<f64> {
    None
}

fn cpu_seconds() -> Option<f64> {
    None
}

fn delay(cpu_used: f64, wall_used: f64, cores: f64) -> f64 {
    (cpu_used / cores - wall_used).max(0.0)
}

pub(super) struct Pacer {
    budget: Budget,
    wall: Cell<Instant>,
    cpu: Cell<Option<f64>>,
}
impl Pacer {
    pub(super) fn new(budget: Budget) -> Self {
        Self {
            budget,
            wall: Cell::new(Instant::now()),
            cpu: Cell::new(cpu_seconds()),
        }
    }
    pub(super) fn checkpoint(&self, cancelled: impl Fn() -> bool) -> bool {
        if cancelled() {
            return false;
        }
        if let Some((start, now)) = self.cpu.get().zip(cpu_seconds()) {
            let wait = delay(
                (now - start).max(0.0),
                self.wall.get().elapsed().as_secs_f64(),
                self.budget.cores,
            );
            let resume = Instant::now() + Duration::from_secs_f64(wait);
            while Instant::now() < resume {
                if cancelled() {
                    return false;
                }
                std::thread::sleep(
                    resume
                        .saturating_duration_since(Instant::now())
                        .min(Duration::from_millis(50)),
                );
            }
        }
        self.cpu.set(cpu_seconds());
        self.wall.set(Instant::now());
        !cancelled()
    }
}

pub(super) struct BackgroundScope {
}
impl BackgroundScope {
    pub(super) fn enter() -> Self {
        Self {}
    }
}
impl Drop for BackgroundScope {
    fn drop(&mut self) {
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn uses_eighty_percent_of_idle_capacity_with_two_core_aggregate_ceiling() {
        let budget = Budget::from_idle(10, 0.9);
        assert_eq!(budget.cores, 2.0);
        assert_eq!(budget.threads, 2);
        let busy = Budget::from_idle(10, 0.1);
        assert!((busy.cores - 0.8).abs() < 1e-9);
        assert_eq!(busy.threads, 1);
    }
    #[test]
    fn invalid_telemetry_and_tiny_machines_remain_bounded() {
        for idle in [f64::NAN, f64::INFINITY, -1.0, 0.0, 1.0, 8.0] {
            let budget = Budget::from_idle(1, idle);
            assert!(budget.cores.is_finite() && budget.cores > 0.0 && budget.cores <= 0.8);
            assert_eq!(budget.threads, 1);
        }
    }
    #[test]
    fn pacing_accounts_for_all_native_threads_and_gpu_wait_time() {
        assert!((delay(2.0, 1.0, 0.5) - 3.0).abs() < 1e-9);
        assert_eq!(delay(0.2, 2.0, 0.5), 0.0, "GPU/wait time is not CPU work");
    }

    #[test]
    fn cancellation_interrupts_pacing_without_sleeping() {
        let pacer = Pacer::new(Budget::from_idle(1, 0.1));
        assert!(!pacer.checkpoint(|| true));
    }
}
