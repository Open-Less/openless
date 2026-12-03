//! Env-gated per-second frame rate probe (`OPENLESS_FPS_LOG=1`, `OPENLESS_FPS_SETTINGS=1`).

use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

const REPORT_WINDOW: Duration = Duration::from_secs(1);

const FPS_LOG_ENV: &str = "OPENLESS_FPS_LOG";
const SETTINGS_ENV: &str = "OPENLESS_FPS_SETTINGS";

struct Window {
    label: &'static str,
    started: Instant,
    last: Instant,
    frames: u32,
    worst: Duration,
}

impl Window {
    fn new(label: &'static str, now: Instant) -> Self {
        Self {
            label,
            started: now,
            last: now,
            frames: 0,
            worst: Duration::ZERO,
        }
    }
}

/// 记一帧；跨过 [`REPORT_WINDOW`] 时返回 `(帧数, 窗口时长, 最慢一帧)` 并重置窗口。
fn record(window: &mut Window, now: Instant) -> Option<(u32, Duration, Duration)> {
    window.worst = window.worst.max(now.saturating_duration_since(window.last));
    window.last = now;
    window.frames += 1;
    let elapsed = now.saturating_duration_since(window.started);
    if elapsed < REPORT_WINDOW {
        return None;
    }
    let report = (window.frames, elapsed, window.worst);
    *window = Window::new(window.label, now);
    Some(report)
}

fn env_flag(name: &str) -> bool {
    matches!(std::env::var(name).as_deref(), Ok("1") | Ok("true"))
}

pub fn enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| env_flag(FPS_LOG_ENV))
}

pub fn settings_open_on_start() -> bool {
    env_flag(SETTINGS_ENV)
}

/// 每个渲染帧调用一次，按 `label` 记录帧率窗口。
pub fn tick(label: &'static str) {
    if !enabled() {
        return;
    }
    let now = Instant::now();
    let mut slot = WINDOW
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let stale = !matches!(slot.as_ref(), Some(window) if window.label == label);
    if stale {
        *slot = Some(Window::new(label, now));
    }
    let Some(window) = slot.as_mut() else {
        return;
    };
    if let Some((frames, elapsed, worst)) = record(window, now) {
        let message = format!(
            "[fps] {label}: {frames} frames / {:.0}ms = {:.1} fps, worst frame {:.1}ms",
            elapsed.as_secs_f64() * 1000.0,
            frames as f64 / elapsed.as_secs_f64(),
            worst.as_secs_f64() * 1000.0,
        );
        if log::log_enabled!(log::Level::Info) {
            log::info!("{message}");
        } else {
            eprintln!("{message}");
        }
    }
}

static WINDOW: Mutex<Option<Window>> = Mutex::new(None);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_are_reported_once_per_window() {
        let start = Instant::now();
        let mut window = Window::new("test", start);
        assert!(record(&mut window, start).is_none());
        for frame in 1..100 {
            assert!(record(
                &mut window,
                start + Duration::from_millis(frame as u64 * 10)
            )
            .is_none());
        }
        let report = record(&mut window, start + Duration::from_millis(1000));
        let (frames, elapsed, worst) = report.expect("the window closes after one second");
        assert_eq!(frames, 101);
        assert_eq!(elapsed, Duration::from_millis(1000));
        assert_eq!(worst, Duration::from_millis(10));
        assert!(record(&mut window, start + Duration::from_millis(1010)).is_none());
        let (frames, _, _) = record(&mut window, start + Duration::from_millis(2020))
            .expect("the next window reports its own frames");
        assert_eq!(frames, 2);
    }

    #[test]
    fn the_worst_frame_is_the_longest_interval_in_the_window() {
        let start = Instant::now();
        let mut window = Window::new("test", start);
        record(&mut window, start);
        record(&mut window, start + Duration::from_millis(10));
        record(&mut window, start + Duration::from_millis(210));
        let (frames, _, worst) =
            record(&mut window, start + Duration::from_millis(1000)).expect("report");
        assert_eq!(frames, 4);
        assert_eq!(worst, Duration::from_millis(790));
    }

    #[test]
    fn a_new_label_starts_a_fresh_window() {
        let start = Instant::now();
        let slot = Some(Window::new("main", start));
        let stale = !matches!(slot.as_ref(), Some(window) if window.label == "popup");
        assert!(stale, "a different label must reset the statistics");
    }
}
