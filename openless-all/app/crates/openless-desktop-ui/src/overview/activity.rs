use super::*;

pub(super) struct ActivityCache {
    pub(super) revision: u64,
    pub(super) days: std::collections::BTreeMap<String, (u64, u64, u64)>,
    pub(super) year: i32,
    pub(super) year_dates: Vec<String>,
    pub(super) year_counts: Vec<u64>,
    pub(super) year_total: u64,
    pub(super) year_peak: u64,
    pub(super) year_active: u64,
}

impl Overview {
    pub(super) fn text(view: &View<'_>, key: &'static str) -> String {
        view.t(key).to_owned()
    }

    pub(super) fn translated(view: &View<'_>, key: &'static str, name: &str, value: &str) -> String {
        view.t(key).replace(name, value)
    }

    pub(super) fn number(view: &View<'_>, value: u64) -> String {
        let digits = value.to_string();
        let mut output = String::with_capacity(digits.len() + digits.len() / 3);
        for (index, character) in digits.chars().enumerate() {
            if index > 0 && (digits.len() - index) % 3 == 0 {
                output.push(match view.locale {
                    "fr" => '\u{202f}',
                    "es" | "de" => '.',
                    _ => ',',
                });
            }
            output.push(character);
        }
        output
    }

    pub(super) fn duration(view: &View<'_>, milliseconds: u64) -> String {
        if milliseconds < 60_000 {
            return crate::history::presentation::format_duration(view, milliseconds);
        }
        format!("{}:{:02}", milliseconds / 60_000, milliseconds / 1000 % 60)
    }

    pub(super) fn period_value(view: &View<'_>, value: u64, metric: usize) -> String {
        if metric != 2 {
            return Self::number(view, value);
        }
        if value == 0 {
            return "0".to_owned();
        }
        let seconds = value.saturating_add(500) / 1000;
        if seconds < 60 {
            return Self::translated(
                view,
                "common.durationSeconds",
                "{{value}}",
                &Self::number(view, seconds),
            );
        }
        let minutes = seconds / 60;
        if minutes < 60 {
            return Self::translated(
                view,
                "overview.period.minutes",
                "{{value}}",
                &Self::number(view, minutes),
            );
        }
        let hours = minutes / 60;
        let remaining_minutes = minutes % 60;
        view.t("overview.period.hoursMinutes")
            .replace("{{hours}}", &Self::number(view, hours))
            .replace("{{minutes}}", &Self::number(view, remaining_minutes))
    }

    pub(super) fn field<'a>(value: &'a Value, camel: &str, snake: &str) -> Option<&'a Value> {
        value.get(camel).or_else(|| value.get(snake))
    }

    pub(super) fn activity_values(&self, date: &str) -> (u64, u64, u64) {
        self.activity_cache
            .as_ref()
            .and_then(|cache| cache.days.get(date).copied())
            .unwrap_or((0, 0, 0))
    }

    pub(super) fn update_activity_cache(&mut self, source: &Value, year: i32, revision: u64) {
        if self
            .activity_cache
            .as_ref()
            .is_some_and(|cache| cache.revision == revision && cache.year == year)
        {
            return;
        }
        let Some(entries) = source.as_array() else {
            self.activity_cache = None;
            return;
        };
        let mut days = std::collections::BTreeMap::new();
        for entry in entries {
            let Some(date) = Self::field(entry, "date", "date").and_then(Value::as_str) else {
                continue;
            };
            days.insert(
                date.to_owned(),
                (
                    Self::field(entry, "count", "count")
                        .and_then(Value::as_u64)
                        .unwrap_or(0),
                    Self::field(entry, "chars", "chars")
                        .and_then(Value::as_u64)
                        .unwrap_or(0),
                    Self::field(entry, "durationMs", "duration_ms")
                        .and_then(Value::as_u64)
                        .unwrap_or(0),
                ),
            );
        }
        let year_dates = (0..days_in_year(year))
            .filter_map(|index| ordinal_date(year, index))
            .map(date_string)
            .collect::<Vec<_>>();
        let year_counts = year_dates
            .iter()
            .map(|date| days.get(date).map_or(0, |values| values.0))
            .collect::<Vec<_>>();
        let year_total = year_counts.iter().sum();
        let year_peak = year_counts.iter().copied().max().unwrap_or(0);
        let year_active = year_counts.iter().filter(|count| **count > 0).count() as u64;
        self.activity_cache = Some(ActivityCache {
            revision,
            days,
            year,
            year_dates,
            year_counts,
            year_total,
            year_peak,
            year_active,
        });
    }
}
