//! Dates and times as sheets write them. Day first: `12/11/2026` is 12 November. A date that is
//! not a real calendar day, or whose reading would be a guess (`12/13/26`), is refused: never
//! silently wrong.

use chrono::{Duration, NaiveDate, NaiveTime};

/// `2026-11-12` (a time after it is ignored), `12/11/2026`, `12-11-2026`, `12-Nov-2026`,
/// `12 November 2026`, `12 Nov '26`, and Excel day numbers (`46338`).
pub fn parse_date(s: &str) -> Option<NaiveDate> {
    let t = s.trim().trim_end_matches('.').trim();
    if t.is_empty() {
        return None;
    }
    if let Some(n) = excel_serial(t) {
        return Some(n);
    }
    let t = match t.find('T') {
        Some(i) if i >= 8 => &t[..i],
        _ => t,
    };
    let tokens: Vec<&str> = t
        .split_whitespace()
        .filter(|w| {
            let l = w.to_ascii_lowercase();
            !w.contains(':') && l != "am" && l != "pm"
        })
        .collect();
    match tokens.as_slice() {
        [one] => numeric(one).or_else(|| named(one)),
        _ => named(&tokens.join(" ")),
    }
}

fn excel_serial(t: &str) -> Option<NaiveDate> {
    let (whole, frac) = match t.split_once('.') {
        Some((w, f)) => (w, f),
        None => (t, ""),
    };
    if whole.is_empty()
        || !whole.bytes().all(|b| b.is_ascii_digit())
        || !frac.bytes().all(|b| b.is_ascii_digit())
        || whole.len() > 6
    {
        return None;
    }
    let days: i64 = whole.parse().ok()?;
    // 1982 to 2091: anything else is a number, not a date.
    if !(30_000..=70_000).contains(&days) {
        return None;
    }
    NaiveDate::from_ymd_opt(1899, 12, 30)?.checked_add_signed(Duration::days(days))
}

fn numeric(t: &str) -> Option<NaiveDate> {
    let parts: Vec<&str> = t.split(['/', '-']).collect();
    let [a, b, c] = parts.as_slice() else {
        return None;
    };
    let digits = |s: &str, max: usize| {
        !s.is_empty() && s.len() <= max && s.bytes().all(|b| b.is_ascii_digit())
    };
    if a.len() == 4 && digits(a, 4) && digits(b, 2) && digits(c, 2) {
        return NaiveDate::from_ymd_opt(a.parse().ok()?, b.parse().ok()?, c.parse().ok()?);
    }
    if c.len() == 4 && digits(a, 2) && digits(b, 2) && digits(c, 4) {
        // Day first.
        return NaiveDate::from_ymd_opt(c.parse().ok()?, b.parse().ok()?, a.parse().ok()?);
    }
    None
}

fn named(t: &str) -> Option<NaiveDate> {
    let cleaned: String = t
        .chars()
        .map(|c| {
            if matches!(c, '-' | '/' | ',' | '\'') {
                ' '
            } else {
                c
            }
        })
        .collect();
    let parts: Vec<&str> = cleaned.split_whitespace().collect();
    let [d, m, y] = parts.as_slice() else {
        return None;
    };
    if d.is_empty() || d.len() > 2 || !d.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let month = month_number(m)?;
    let year: i32 = match y.len() {
        4 if y.bytes().all(|b| b.is_ascii_digit()) => y.parse().ok()?,
        // A year like `'26` is written on purpose with its apostrophe in the old sheets.
        2 if t.contains('\'') && y.bytes().all(|b| b.is_ascii_digit()) => {
            2000 + y.parse::<i32>().ok()?
        }
        _ => return None,
    };
    NaiveDate::from_ymd_opt(year, month, d.parse().ok()?)
}

fn month_number(m: &str) -> Option<u32> {
    const MONTHS: [&str; 12] = [
        "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
    ];
    let l = m.to_ascii_lowercase();
    if l.len() < 3 || !l.bytes().all(|b| b.is_ascii_alphabetic()) {
        return None;
    }
    let i = MONTHS.iter().position(|p| l.starts_with(p))?;
    // `sept` and full names are fine; `janet` is not a month.
    const FULL: [&str; 12] = [
        "january",
        "february",
        "march",
        "april",
        "may",
        "june",
        "july",
        "august",
        "september",
        "october",
        "november",
        "december",
    ];
    (l.len() == 3 || FULL[i].starts_with(&l) || (l == "sept")).then_some(i as u32 + 1)
}

/// `14:30`, `14:30:00`, `2:30 PM`, `2pm`, `14.30`, and a day fraction from Excel (`0.5833`).
pub fn parse_time(s: &str) -> Option<NaiveTime> {
    let t = s.trim().to_ascii_lowercase();
    if t.is_empty() {
        return None;
    }
    if let Ok(f) = t.parse::<f64>()
        && t.contains('.')
        && (0.0..1.0).contains(&f)
        && !t.contains(':')
        && t.starts_with("0.")
        && t.len() >= 5
    {
        let secs = (f * 86_400.0).round() as u32;
        return NaiveTime::from_num_seconds_from_midnight_opt(secs.min(86_399), 0);
    }
    let (body, pm) = if let Some(b) = t.strip_suffix("pm") {
        (b.trim(), Some(true))
    } else if let Some(b) = t.strip_suffix("am") {
        (b.trim(), Some(false))
    } else {
        (t.as_str(), None)
    };
    let parts: Vec<&str> = body.split([':', '.']).collect();
    let num = |p: &str| -> Option<u32> {
        (!p.is_empty() && p.len() <= 2 && p.bytes().all(|b| b.is_ascii_digit()))
            .then(|| p.parse().ok())
            .flatten()
    };
    let (mut h, m, sec) = match parts.as_slice() {
        [h] => (num(h)?, 0, 0),
        [h, m] => (num(h)?, num(m)?, 0),
        [h, m, s] => (num(h)?, num(m)?, num(s)?),
        _ => return None,
    };
    match pm {
        Some(true) if (1..=12).contains(&h) => h = h % 12 + 12,
        Some(false) if (1..=12).contains(&h) => h %= 12,
        Some(_) => return None,
        None => {}
    }
    NaiveTime::from_hms_opt(h, m, sec)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(y: i32, m: u32, day: u32) -> Option<NaiveDate> {
        NaiveDate::from_ymd_opt(y, m, day)
    }

    #[test]
    fn the_forms_the_old_sheets_use() {
        assert_eq!(parse_date("2026-11-12"), d(2026, 11, 12));
        assert_eq!(parse_date("12/11/2026"), d(2026, 11, 12));
        assert_eq!(parse_date("12-11-2026"), d(2026, 11, 12));
        assert_eq!(parse_date("2/3/2026"), d(2026, 3, 2));
        assert_eq!(parse_date("12-Nov-2026"), d(2026, 11, 12));
        assert_eq!(parse_date("12 November 2026"), d(2026, 11, 12));
        assert_eq!(parse_date("3 Sept 2026"), d(2026, 9, 3));
        assert_eq!(parse_date("12 Nov '26"), d(2026, 11, 12));
        assert_eq!(parse_date("  12/11/2026. "), d(2026, 11, 12));
    }

    #[test]
    fn a_time_after_the_date_is_ignored() {
        assert_eq!(parse_date("2026-11-12T10:30:00Z"), d(2026, 11, 12));
        assert_eq!(parse_date("2026-11-12 10:30:00"), d(2026, 11, 12));
        assert_eq!(parse_date("12/11/2026 4:05 PM"), d(2026, 11, 12));
    }

    #[test]
    fn excel_day_numbers() {
        assert_eq!(parse_date("46338"), d(2026, 11, 12));
        assert_eq!(parse_date("46338.5"), d(2026, 11, 12));
        // A phone-number-sized number is not a date.
        assert_eq!(parse_date("9876501234"), None);
        assert_eq!(parse_date("12345"), None);
    }

    #[test]
    fn guesses_and_impossible_days_are_refused() {
        assert_eq!(parse_date("12/13/2026"), None, "month 13");
        assert_eq!(parse_date("31/02/2026"), None);
        assert_eq!(
            parse_date("12/11/26"),
            None,
            "two-digit year without an apostrophe"
        );
        assert_eq!(parse_date("2026-13-01"), None);
        assert_eq!(parse_date("tomorrow"), None);
        assert_eq!(parse_date("12 Janet 2026"), None);
        assert_eq!(parse_date(""), None);
    }

    #[test]
    fn times() {
        let t = |h, m| NaiveTime::from_hms_opt(h, m, 0);
        assert_eq!(parse_time("14:30"), t(14, 30));
        assert_eq!(parse_time("2:30 PM"), t(14, 30));
        assert_eq!(parse_time("2pm"), t(14, 0));
        assert_eq!(parse_time("12 am"), t(0, 0));
        assert_eq!(parse_time("12:15 pm"), t(12, 15));
        assert_eq!(parse_time("14.30"), t(14, 30));
        assert_eq!(parse_time("0.5000"), t(12, 0));
        assert_eq!(parse_time("25:00"), None);
        assert_eq!(parse_time("13 pm"), None);
        assert_eq!(parse_time("soon"), None);
    }
}
