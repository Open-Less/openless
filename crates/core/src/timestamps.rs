//! The local store, exports and V2 use the same timestamp text.
//! Keep the historical UTC offset and 0/3/6/9 fractional digits on writes.

use std::sync::LazyLock;

use jiff::{
    civil::{date, Date},
    tz::{Offset, TimeZone},
    Timestamp, ZonedDateTime,
};
use regex::Regex;

fn with_offset(time: Timestamp, offset: Offset) -> String {
    let nanos = time.subsec_nanosecond();
    let digits = if nanos == 0 {
        0
    } else if nanos % 1_000_000 == 0 {
        3
    } else if nanos % 1_000 == 0 {
        6
    } else {
        9
    };
    format!("{:.digits$}", time.display_with_offset(offset))
}

pub fn utc_text(time: Timestamp) -> String {
    with_offset(time, Offset::UTC)
}

pub fn now_utc_text() -> String {
    utc_text(Timestamp::now())
}

pub fn now_local_text() -> String {
    let now = ZonedDateTime::now();
    with_offset(now.timestamp(), now.offset())
}

/// Jiff also accepts compact dates, offset seconds and zone annotations.
/// The persisted RFC 3339 contract permits none of those extensions.
pub fn parse_timestamp(raw: &str) -> Option<Timestamp> {
    static SHAPE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"\A[0-9]{4}-[0-9]{2}-[0-9]{2}[Tt ][0-9]{2}:[0-9]{2}:[0-9]{2}",
            r"(?:\.[0-9]+)?(?:[Zz]|[+-](?:[01][0-9]|2[0-3]):[0-5][0-9])\z",
        ))
        .unwrap()
    });
    if !SHAPE.is_match(raw) {
        return None;
    }
    // Older clients accepted and truncated sub-nanosecond precision.
    let zone = if raw.ends_with(['z', 'Z']) {
        raw.len() - 1
    } else {
        raw.len() - 6
    };
    let time = if zone > 29 {
        format!("{}{}", &raw[..29], &raw[zone..]).parse().ok()?
    } else {
        raw.parse::<Timestamp>().ok()?
    };
    // Jiff folds leap seconds to :59. Retain the legacy Unix index for :60.
    if &raw[17..19] == "60" {
        time.checked_add(std::time::Duration::from_secs(1)).ok()
    } else {
        Some(time)
    }
}

pub(crate) fn valid_utc_timestamp(raw: &str) -> bool {
    (raw.ends_with(['Z', 'z']) || raw.ends_with("+00:00") || raw.ends_with("-00:00"))
        && parse_timestamp(raw).is_some()
}

pub fn local_timestamp(raw: &str) -> Option<ZonedDateTime> {
    Some(parse_timestamp(raw)?.to_zoned_datetime(TimeZone::system()))
}

// Persisted indices round down even for times just before the Unix epoch.
pub(crate) fn epoch_millis(time: Timestamp) -> i64 {
    time.as_nanosecond().div_euclid(1_000_000) as i64
}

pub(crate) fn epoch_micros(time: Timestamp) -> i64 {
    time.as_nanosecond().div_euclid(1_000) as i64
}

pub fn parse_day(raw: &str) -> Option<Date> {
    if raw.len() != 10 {
        return None;
    }
    raw.parse::<Date>()
        .ok()
        .filter(|day| day.to_string() == raw)
}

/// Vocabulary learning stores days counted from 1 January of year 1 (day 1).
pub(crate) fn learning_day(day: Date) -> i32 {
    (day - date(1, 1, 1)).get_days() + 1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stored_utc_text_preserves_precision_and_offsets() {
        for fraction in [
            "",
            ".010",
            ".100",
            ".010500",
            ".123456",
            ".000000001",
            ".123456780",
        ] {
            let utc = format!("2026-01-01T00:00:00{fraction}+00:00");
            for input in [
                utc.clone(),
                format!("2026-01-01t00:00:00{fraction}z"),
                format!("2026-01-01 05:45:00{fraction}+05:45"),
                format!("2025-12-31T16:00:00{fraction}-08:00"),
            ] {
                assert_eq!(utc_text(parse_timestamp(&input).unwrap()), utc, "{input}");
            }
        }
        assert_eq!(
            utc_text(parse_timestamp("1999-01-01T01:02:03.123456789999Z").unwrap()),
            "1999-01-01T01:02:03.123456789+00:00"
        );
    }

    #[test]
    fn wire_dates_do_not_admit_new_temporal_syntax_or_nonzero_utc_offsets() {
        for stamp in [
            "2026-02-29T01:02:03Z",
            "2026-02-28T01:02:03.1Z[UTC]",
            "20260228T010203Z",
            "2026-02-28T01:02Z",
            "2026-02-28T01:02:03+24:00",
            "2026-02-28T01:02:03+01:00:00",
            "2026-02-28T01:02:03+0100",
            "2026-02-28T01:02:03",
            "2026-02-28T01:02:03Z\n",
            "字",
        ] {
            assert!(parse_timestamp(stamp).is_none(), "{stamp}");
        }
        for zone in ["Z", "z", "+00:00", "-00:00"] {
            assert!(valid_utc_timestamp(&format!("2024-02-29T00:00:00{zone}")));
        }
        assert!(!valid_utc_timestamp("2024-02-29T00:00:00+00:01"));
        for day in [
            "20240229",
            "2026-02-29",
            "2024-02-29T00:00:00Z",
            "2026-1-5",
            "",
        ] {
            assert!(parse_day(day).is_none());
        }
        assert_eq!(parse_day("2024-02-29"), Some(date(2024, 2, 29)));
    }

    #[test]
    fn legacy_indexes_survive_epoch_and_calendar_boundaries() {
        let negative = parse_timestamp("1969-12-31T23:59:59.999999999Z").unwrap();
        assert_eq!(epoch_millis(negative), -1);
        assert_eq!(epoch_micros(negative), -1);
        assert_eq!(utc_text(negative), "1969-12-31T23:59:59.999999999+00:00");
        assert_eq!(
            epoch_millis(parse_timestamp("2016-12-31T23:59:60.500Z").unwrap()),
            1_483_228_800_500
        );
        assert_eq!(learning_day(date(1, 1, 1)), 1);
        assert_eq!(learning_day(date(1970, 1, 1)), 719_163);
        assert_eq!(
            learning_day(date(2000, 3, 1)) - learning_day(date(2000, 2, 28)),
            2
        );
    }
}
