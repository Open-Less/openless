//! Portable fallbacks for hosts without Foundation calendar services.
//! Use UTC consistently with SystemClock::local_day.
use super::*;
pub use openless_os_common::SystemClock as DeviceClock;
pub const BUNDLE_ID: &str = "com.openless.app";

pub fn report_startup_failure(reason: &'static str) {
    eprintln!("OpenLess could not start ({reason})");
}

pub fn preferences(_: &str, _: &str) -> std::result::Result<Option<Vec<u8>>, PlatformError> {
    Ok(None)
}

pub fn language() -> String {
    ["LC_ALL", "LC_MESSAGES", "LANG"]
        .into_iter()
        .filter_map(|key| std::env::var(key).ok())
        .find(|s| !s.is_empty())
        .map(|s| s.split('.').next().unwrap_or("en").replace('_', "-"))
        .unwrap_or_else(|| "en".into())
}

pub fn days(now: WallTimestamp, count: usize) -> Vec<i64> {
    let next = now.0.div_euclid(86_400_000) + 1;
    (0..=count)
        .rev()
        .map(|n| (next - n as i64) * 86_400_000)
        .collect()
}

pub fn timestamp(when: WallTimestamp, _: &str, format: &str) -> String {
    let Ok(t) = time::OffsetDateTime::from_unix_timestamp(when.0.div_euclid(1000)) else {
        return String::new();
    };
    let clock = || format!("{:02}:{:02}", t.hour(), t.minute());
    match format {
        "MMM" => t.month().to_string(),
        "EEE" => t.weekday().to_string(),
        "d" => t.day().to_string(),
        "jm" => clock(),
        "yMMMdjm" => format!("{} {}", t.date(), clock()),
        _ => t.date().to_string(),
    }
}

pub fn pick(_: bool) -> Result<Option<PathBuf>> {
    Err("native file chooser unavailable")
}
pub fn save_as(_: &str) -> Result<Option<PathBuf>> {
    Err("native save dialog unavailable")
}
