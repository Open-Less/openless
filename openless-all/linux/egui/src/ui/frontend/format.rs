//! Locale-aware value formatting shared by overview and history pages.

use chrono::{Datelike, Timelike};
use openless_linux_egui::{fmt_l10n, Lang};

/// Format recording duration (`—`, seconds, or minutes).
pub fn history_duration(ms: Option<u64>, lang: Lang) -> String {
    let Some(ms) = ms else {
        return "—".to_string();
    };
    if ms == 0 {
        return "—".to_string();
    }
    let seconds = ms as f64 / 1000.0;
    if seconds < 60.0 {
        return fmt_l10n(lang, "dur.sec", &[&format!("{seconds:.1}")]);
    }
    fmt_l10n(
        lang,
        "common.duration_minutes",
        &[&format!("{:.1}", seconds / 60.0)],
    )
}

/// Format one pipeline step's duration.
pub fn step_duration(ms: u64, lang: Lang) -> String {
    if ms < 1000 {
        return fmt_l10n(lang, "dur.ms", &[&ms]);
    }
    history_duration(Some(ms), lang)
}

/// Format an RFC3339 timestamp as a compact local label.
pub fn time_label(created_at: &str) -> String {
    let Ok(instant) = chrono::DateTime::parse_from_rfc3339(created_at) else {
        return created_at.to_string();
    };
    let local = instant.with_timezone(&chrono::Local);
    let now = chrono::Local::now();
    if local.date_naive() == now.date_naive() {
        format!("{:02}:{:02}", local.hour(), local.minute())
    } else if local.year() == now.year() {
        format!(
            "{}/{} {:02}:{:02}",
            local.month(),
            local.day(),
            local.hour(),
            local.minute()
        )
    } else {
        format!(
            "{}/{}/{} {:02}:{:02}",
            local.year(),
            local.month(),
            local.day(),
            local.hour(),
            local.minute()
        )
    }
}
