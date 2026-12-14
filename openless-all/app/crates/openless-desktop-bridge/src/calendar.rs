//! Pure Gregorian calendar helpers shared between desktop UI and bridge analytics.

pub fn parse_date(date: &str) -> Option<(i32, u32, u32)> {
    let mut parts = date.split('-');
    Some((
        parts.next()?.parse().ok()?,
        parts.next()?.parse().ok()?,
        parts.next()?.parse().ok()?,
    ))
}

pub fn date_string((year, month, day): (i32, u32, u32)) -> String {
    format!("{year:04}-{month:02}-{day:02}")
}

pub fn is_leap(year: i32) -> bool {
    year % 4 == 0 && (year % 100 != 0 || year % 400 == 0)
}

pub fn days_in_year(year: i32) -> usize {
    if is_leap(year) { 366 } else { 365 }
}

pub fn days_in_month(year: i32, month: u32) -> u32 {
    match month {
        2 if is_leap(year) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

pub fn shift_date(
    mut year: i32,
    mut month: u32,
    mut day: u32,
    offset: i32,
) -> Option<(i32, u32, u32)> {
    for _ in 0..offset.unsigned_abs() {
        if offset < 0 {
            if day > 1 {
                day -= 1;
            } else if month > 1 {
                month -= 1;
                day = days_in_month(year, month);
            } else {
                year -= 1;
                month = 12;
                day = 31;
            }
        } else if day < days_in_month(year, month) {
            day += 1;
        } else if month < 12 {
            month += 1;
            day = 1;
        } else {
            year += 1;
            month = 1;
            day = 1;
        }
    }
    Some((year, month, day))
}

pub fn weekday(year: i32, month: u32, day: u32) -> u32 {
    let offsets = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let adjusted_year = if month < 3 { year - 1 } else { year };
    (adjusted_year + adjusted_year / 4 - adjusted_year / 100
        + adjusted_year / 400
        + offsets[(month - 1) as usize]
        + day as i32) as u32
        % 7
}

pub fn ordinal_date(year: i32, ordinal: usize) -> Option<(i32, u32, u32)> {
    let mut remaining = ordinal;
    for month in 1..=12 {
        let length = days_in_month(year, month) as usize;
        if remaining < length {
            return Some((year, month, remaining as u32 + 1));
        }
        remaining -= length;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leap_year_and_shift_work_across_boundaries() {
        assert!(is_leap(2024));
        assert!(!is_leap(2026));
        assert_eq!(days_in_year(2024), 366);
        assert_eq!(days_in_month(2024, 2), 29);
        assert_eq!(shift_date(2024, 3, 1, -1), Some((2024, 2, 29)));
        assert_eq!(shift_date(2026, 12, 31, 1), Some((2027, 1, 1)));
        assert_eq!(ordinal_date(2024, 59), Some((2024, 2, 29)));
        assert_eq!(parse_date("2026-12-14"), Some((2026, 12, 14)));
        assert_eq!(date_string((2026, 12, 14)), "2026-12-14");
    }
}
