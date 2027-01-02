use crate::{DateFormat, Desktop, Effect, runtime::page, shell::Page as Route, ui::*};
use openless_facade::{history::*, *};

mod calendar;
mod overview;
mod usage;
pub(crate) use overview::elapsed;

#[derive(Default)]
pub(super) struct Metrics {
    year: Option<Report>,
    ranking: bool,
    archive: Option<(u64, bool, bool)>,
    month: bool,
    metric: usize,
    report: Option<Report>,
    days: Vec<ActivityBucket>,
    daily: Vec<Report>,
    sequence: u64,
    provider: Option<String>,
    purpose: Option<UsagePurpose>,
    purposes: Vec<UsagePurpose>,
    tab: usage::Tab,
    entries: Vec<UsageEntry>,
    next: Option<PageCursor>,
}
impl Metrics {
    fn period(&self) -> usize {
        if self.month { 30 } else { 7 }
    }
}
impl Desktop {
    fn time_range(&self) -> Option<TimeRange> {
        let days = &self.env.days;
        let start = days.len().saturating_sub(self.metrics.period());
        Some(TimeRange {
            start_inclusive: days.get(start)?.start_inclusive,
            end_exclusive: days.last()?.end_exclusive,
        })
    }
    pub(super) fn read_metrics(&mut self) {
        if !matches!(self.nav.page, Route::Overview | Route::Usage) {
            return;
        }
        if let Some(range) = self.time_range() {
            let ledger = self.nav.page == Route::Usage;
            let purpose = self.metrics.purpose;
            self.query(
                move || {
                    if ledger {
                        SnapshotRequest::UsageReport {
                            time: range.clone(),
                            purpose,
                        }
                    } else {
                        SnapshotRequest::Report(range.clone())
                    }
                },
                move |d, p| {
                    if let Projection::Report(v) = p
                        && (d.nav.page == Route::Usage) == ledger
                    {
                        if ledger && purpose.is_none() {
                            d.metrics.purposes = v.by_purpose.keys().copied().collect();
                        }
                        d.metrics.report = Some(v.clone())
                    }
                },
            );
        }
        if self.nav.page == Route::Overview {
            self.read_overview();
            let days = self.env.days.clone();
            if let (Some(first), Some(last)) = (days.first(), days.last()) {
                let range = TimeRange {
                    start_inclusive: self
                        .env
                        .resources
                        .calendar_year(self.env.now)
                        .map_or(first.start_inclusive, |year| year.first_day),
                    end_exclusive: last.end_exclusive,
                };
                self.query_index(
                    2,
                    move || SnapshotRequest::Report(range.clone()),
                    |d, p| {
                        if let Projection::Report(report) = p {
                            d.metrics.year = Some(report.clone());
                        }
                    },
                );
            }
            self.query(
                move || SnapshotRequest::Activity(days.clone()),
                |d, p| {
                    if let Projection::Activity(v) = p {
                        d.metrics.days = v.clone()
                    }
                },
            );
        } else {
            self.read_usage(None);
            self.metrics.daily.clear();
            self.metrics.sequence = self.new_id();
            self.next_day(self.metrics.sequence);
        }
    }
    // Keep at most one daily report read in flight, including on a slow store.
    fn next_day(&mut self, sequence: u64) {
        if self.nav.page != Route::Usage || sequence != self.metrics.sequence {
            return;
        }
        let index =
            self.env.days.len().saturating_sub(self.metrics.period()) + self.metrics.daily.len();
        let Some(day) = self.env.days.get(index).cloned() else {
            return;
        };
        let purpose = self.metrics.purpose;
        self.query_index(
            1,
            move || SnapshotRequest::UsageReport {
                time: day.clone(),
                purpose,
            },
            move |d, p| {
                if let Projection::Report(report) = p
                    && sequence == d.metrics.sequence
                {
                    d.metrics.daily.push(report.clone());
                    d.next_day(sequence);
                }
            },
        );
    }
    fn read_usage(&mut self, cursor: Option<PageCursor>) {
        let append = cursor.is_some();
        let query = UsageQuery {
            time: self.time_range(),
            channel: None,
            page: page(cursor),
        };
        self.query(
            move || SnapshotRequest::Usage(query.clone()),
            move |d, p| {
                if let Projection::Usage(page) = p {
                    if !append {
                        d.metrics.entries.clear()
                    }
                    d.metrics.entries.extend_from_slice(&page.items);
                    d.metrics.next = page.next.clone();
                }
            },
        );
    }
    fn period_picker(&self, u: &Ui) -> Control {
        u.segments(
            [
                (false, "overview.period.last7Days"),
                (true, "overview.period.last30Days"),
            ]
            .into_iter()
            .map(|(month, key)| {
                u.segment(key, month == self.metrics.month, move |d| {
                    d.metrics.month = month;
                    d.read_metrics()
                })
            })
            .collect(),
        )
    }
    pub(super) fn read_overview(&mut self) {
        self.query(
            || SnapshotRequest::Overview,
            |d, p| {
                if let Projection::Overview {
                    total,
                    recognition_ready,
                    polish_ready,
                } = p
                {
                    d.metrics.archive = Some((*total, *recognition_ready, *polish_ready))
                }
            },
        );
    }
}
