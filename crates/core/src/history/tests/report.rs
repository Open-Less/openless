use super::session;
use crate::{
    history::report::{ActivityMetric, OverviewReport, ReportPeriod},
    ActivityDay, HistorySource,
};
use jiff::{civil::date, tz::TimeZone};

fn counts(date: &str, count: u32) -> ActivityDay {
    ActivityDay {
        date: date.to_owned(),
        count,
        chars: 10 * u64::from(count),
        duration_ms: 1000 * u64::from(count),
    }
}

#[test]
fn local_today_counts_all_visible_sessions_independently_of_activity() {
    let mut note = session("note", "2026-03-01T16:05:00Z".into());
    note.source = HistorySource::QuickNote;
    note.duration_ms = None;
    note.final_text = "中a🎈".into();
    let voice = session("voice", "2026-03-02T10:00:00Z".into());
    let old = session("old", "2026-03-01T15:59:59Z".into());
    let malformed = session("bad", "unknown".into());
    let report = OverviewReport::summarize(
        date(2026, 3, 2),
        &TimeZone::get("Asia/Shanghai").unwrap(),
        &[note, voice, old, malformed],
        Some(vec![
            counts("2026-03-02", 3),
            counts("2026-02-22", 4),
            counts("wrong", 8),
        ]),
        Some(
            ["A", "B", "C", "D", "E", "F"]
                .into_iter()
                .map(|name| (name.to_owned(), 1))
                .collect(),
        ),
    );
    assert_eq!(
        (
            report.today.count,
            report.today.chars,
            report.today.duration_ms
        ),
        (2, 8, 1000)
    );
    assert_eq!(report.average_duration_ms(), 500);
    assert_eq!(
        report.trend(ReportPeriod::Last7Days, ActivityMetric::Count),
        (3, 0)
    );
    assert_eq!(
        report.trend(ReportPeriod::Last30Days, ActivityMetric::Characters),
        (70, 2)
    );
    assert_eq!(
        report.trend(ReportPeriod::Last7Days, ActivityMetric::Duration),
        (3000, 429)
    );
    assert_eq!(report.apps.len(), 5);
    assert_eq!(report.apps[4].0, "E");
}

#[test]
fn recent_buckets_cross_year_and_leap_day() {
    let report = OverviewReport::summarize(
        date(2024, 3, 10),
        &TimeZone::UTC,
        &[],
        Some(vec![counts("2024-02-29", 4), counts("2024-03-10", 2)]),
        None,
    );
    assert_eq!(report.recent.len(), 30);
    assert_eq!(report.recent[0].0, date(2024, 2, 10));
    assert_eq!(report.recent[29].1.duration_ms, 2000);
    assert_eq!(report.recent[19].1.chars, 40);
    let crossed =
        OverviewReport::summarize(date(2026, 1, 10), &TimeZone::UTC, &[], Some(vec![]), None);
    assert_eq!(crossed.recent[0].0, date(2025, 12, 12));
    assert_eq!(crossed.recent[29].0, date(2026, 1, 10));
}

#[test]
fn annual_counts_exclude_days_from_adjacent_years() {
    let report = OverviewReport::summarize(
        date(2024, 12, 31),
        &TimeZone::UTC,
        &[],
        Some(vec![
            counts("2023-12-31", 99),
            counts("2024-02-29", 5),
            counts("2024-12-31", 3),
            counts("2025-01-01", 88),
        ]),
        None,
    );
    assert_eq!(
        (
            report.days_in_year,
            report.active_days,
            report.peak,
            report.total
        ),
        (366, 2, 5, 8)
    );
    assert_eq!(report.calendar.len(), 371);
    assert_eq!(report.calendar[0], (date(2023, 12, 31), 0));
    assert_eq!(report.calendar[370], (date(2025, 1, 4), 0));
    for (i, (day, _)) in report.calendar.iter().enumerate() {
        assert_eq!(day.weekday().to_sunday_zero_offset() as usize, i % 7);
    }
    let leap = OverviewReport::summarize(date(2028, 1, 1), &TimeZone::UTC, &[], Some(vec![]), None);
    assert_eq!(leap.days_in_year, 366);
    assert_eq!(leap.calendar.len(), 378);
    assert_eq!(leap.calendar[0].0, date(2027, 12, 26));
    assert_eq!(leap.calendar[377].0, date(2029, 1, 6));
}

#[test]
fn activity_and_ranking_fail_independently_within_one_year() {
    let day = date(2026, 3, 2);
    let current = OverviewReport::summarize(
        day,
        &TimeZone::UTC,
        &[],
        Some(vec![counts("2026-03-02", 3)]),
        Some(vec![("Editor".into(), 2)]),
    );
    let voice = session("voice", "2026-03-02T00:00:00Z".into());
    let stale = OverviewReport::summarize(
        day,
        &TimeZone::UTC,
        &[voice],
        None,
        Some(vec![("Terminal".into(), 5)]),
    )
    .with_fallback(&current);
    assert!(stale.activity_unavailable);
    assert_eq!(stale.today.count, 1);
    assert_eq!(stale.total, 3);
    assert_eq!(stale.recent[29].1.duration_ms, 3000);
    assert_eq!(stale.apps, [("Terminal".into(), 5)]);
    let empty = OverviewReport::summarize(day, &TimeZone::UTC, &[], Some(vec![]), None)
        .with_fallback(&stale);
    assert_eq!(empty.total, 0);
    assert_eq!(empty.apps, [("Terminal".into(), 5)]);
    let next = OverviewReport::summarize(date(2027, 1, 1), &TimeZone::UTC, &[], None, None)
        .with_fallback(&stale);
    assert!(next.apps.is_empty());
    assert!(next.calendar.is_empty());
    assert_eq!(next.days_in_year, 365);
}
