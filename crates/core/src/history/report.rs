//! Local history and activity counters have independent retention policies.

use crate::{timestamps, ActivityDay, DayStats, DictationSession};
use jiff::{civil::Date, tz::TimeZone, Span};
use std::{collections::HashMap, sync::Arc};

pub struct HistorySnapshot {
    pub revision: u64,
    pub records: Vec<DictationSession>,
    pub overview: OverviewReport,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ReportPeriod {
    #[default]
    Last7Days,
    Last30Days,
}

impl ReportPeriod {
    pub fn days(self) -> usize {
        match self {
            Self::Last7Days => 7,
            Self::Last30Days => 30,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ActivityMetric {
    #[default]
    Count,
    Characters,
    Duration,
}

impl ActivityMetric {
    pub fn value(self, day: &DayStats) -> u64 {
        match self {
            Self::Count => u64::from(day.count),
            Self::Characters => day.chars,
            Self::Duration => day.duration_ms,
        }
    }
}

#[derive(Default)]
pub struct OverviewReport {
    pub today: DayStats,
    pub year: i16,
    pub active_days: usize,
    pub peak: u32,
    pub total: u64,
    pub days_in_year: u64,
    pub calendar: Arc<Vec<(Date, u32)>>,
    pub recent: Vec<(Date, DayStats)>,
    pub apps: Vec<(String, u32)>,
    pub activity_unavailable: bool,
    pub ranking_unavailable: bool,
}

impl OverviewReport {
    pub(crate) fn summarize(
        today: Date,
        zone: &TimeZone,
        records: &[DictationSession],
        activity: Option<Vec<ActivityDay>>,
        ranking: Option<Vec<(String, u32)>>,
    ) -> Self {
        let year = today.year();
        let mut report = Self {
            year,
            activity_unavailable: activity.is_none(),
            ranking_unavailable: ranking.is_none(),
            // ActivityStore already sorts by count, then by name.
            apps: ranking.unwrap_or_default().into_iter().take(5).collect(),
            ..Self::default()
        };
        for record in records {
            let Some(time) = timestamps::parse_timestamp(&record.created_at) else {
                continue;
            };
            if time.to_zoned_datetime(zone.clone()).date() == today {
                report.today.chars += record.final_text.chars().count() as u64;
                report.today.count += 1;
                report.today.duration_ms += record.duration_ms.unwrap_or(0);
            }
        }
        let activity = activity
            .unwrap_or_default()
            .into_iter()
            .filter_map(|entry| {
                let day = timestamps::parse_day(&entry.date)?;
                Some((
                    day,
                    DayStats {
                        count: entry.count,
                        chars: entry.chars,
                        duration_ms: entry.duration_ms,
                    },
                ))
            })
            .collect::<HashMap<_, _>>();
        report.recent = (0..ReportPeriod::Last30Days.days())
            .rev()
            .filter_map(|offset| today.checked_sub(Span::new().days(offset as i64)).ok())
            .map(|date| (date, activity.get(&date).copied().unwrap_or_default()))
            .collect();
        report.days_in_year = today.days_in_year() as u64;
        if !report.activity_unavailable {
            report.populate_calendar(&activity);
        }
        report
    }

    fn populate_calendar(&mut self, activity: &HashMap<Date, DayStats>) {
        let (Ok(first), Ok(last)) = (Date::new(self.year, 1, 1), Date::new(self.year, 12, 31))
        else {
            return;
        };
        let lead = i64::from(first.weekday().to_sunday_zero_offset());
        let Ok(mut day) = first.checked_sub(Span::new().days(lead)) else {
            return;
        };
        let mut calendar = Vec::with_capacity(378);
        // Weeks are complete, but days from adjacent years never contribute.
        while day <= last || !calendar.len().is_multiple_of(7) {
            let count = if day.year() == self.year {
                activity.get(&day).map_or(0, |entry| entry.count)
            } else {
                0
            };
            self.active_days += usize::from(count > 0);
            self.peak = self.peak.max(count);
            self.total += u64::from(count);
            calendar.push((day, count));
            let Ok(next) = day.tomorrow() else { break };
            day = next;
        }
        self.calendar = Arc::new(calendar);
    }

    /// A failed source may use last-known values. A successful empty read must clear them.
    pub fn with_fallback(mut self, previous: &Self) -> Self {
        if previous.year == self.year {
            if self.activity_unavailable && !previous.calendar.is_empty() {
                self.calendar = previous.calendar.clone();
                self.recent.clone_from(&previous.recent);
                self.active_days = previous.active_days;
                self.peak = previous.peak;
                self.total = previous.total;
            }
            if self.ranking_unavailable {
                self.apps.clone_from(&previous.apps);
            }
        }
        self
    }

    pub fn average_duration_ms(&self) -> u64 {
        self.today
            .duration_ms
            .checked_div(u64::from(self.today.count))
            .unwrap_or_default()
    }

    pub fn daily_average(&self) -> f64 {
        self.total as f64 / self.days_in_year.max(1) as f64
    }

    pub fn points(&self, period: ReportPeriod) -> &[(Date, DayStats)] {
        &self.recent[self.recent.len().saturating_sub(period.days())..]
    }

    pub fn trend(&self, period: ReportPeriod, metric: ActivityMetric) -> (u64, u64) {
        let points = self.points(period);
        let total: u64 = points.iter().map(|(_, day)| metric.value(day)).sum();
        let count = points.len().max(1) as u64;
        (total, total.saturating_add(count / 2) / count)
    }
}
