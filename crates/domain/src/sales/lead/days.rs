//! A rep's day, in the rep's own time zone (design §9.4: every day boundary is the rep's).

use chrono::{DateTime, Datelike, Days, NaiveDate, TimeZone, Utc};
use chrono_tz::Tz;

/// The zone named, or Asia/Kolkata when the name is unknown.
pub fn zone(name: &str) -> Tz {
    name.parse().unwrap_or(chrono_tz::Asia::Kolkata)
}

/// The rep's local date at `now`.
pub fn local_today(now: DateTime<Utc>, tz: Tz) -> NaiveDate {
    now.with_timezone(&tz).date_naive()
}

/// The start of local `day` and of the day after, as instants.
pub fn day_bounds(day: NaiveDate, tz: Tz) -> (DateTime<Utc>, DateTime<Utc>) {
    (start_of(day, tz), start_of(day + Days::new(1), tz))
}

fn start_of(day: NaiveDate, tz: Tz) -> DateTime<Utc> {
    let midnight = day.and_hms_opt(0, 0, 0).expect("midnight exists");
    // A zone that skips midnight (a spring-forward at 00:00) starts the day at the first
    // instant that exists.
    tz.from_local_datetime(&midnight)
        .earliest()
        .or_else(|| {
            tz.from_local_datetime(&(midnight + chrono::Duration::hours(1)))
                .earliest()
        })
        .map_or_else(
            || Utc.from_utc_datetime(&midnight),
            |t| t.with_timezone(&Utc),
        )
}

/// The Monday of the week of `day`.
pub fn week_start(day: NaiveDate) -> NaiveDate {
    day - Days::new(u64::from(day.weekday().num_days_from_monday()))
}

/// The date the last `n` working days begin on: counting back from `today` (itself counted when
/// it is a working day), the date of the `n`th working day. `working_days` are ISO weekdays
/// (1 = Monday). No working day at all reads as `today`.
pub fn working_window_start(today: NaiveDate, working_days: &[u8], n: u8) -> NaiveDate {
    let mut day = today;
    let mut counted = 0u8;
    // A fortnight is more than enough to find three working days; stop there either way.
    for _ in 0..60 {
        if working_days.contains(&(day.weekday().number_from_monday() as u8)) {
            counted += 1;
            if counted >= n {
                return day;
            }
        }
        day = day - Days::new(1);
    }
    today
}

/// The leave ranges of a rep's `day.away` setting: a list of `{from, to}` days, both inclusive.
/// Entries that do not read are skipped.
pub fn parse_away(raw: Option<&serde_json::Value>) -> Vec<(NaiveDate, NaiveDate)> {
    let Some(list) = raw.and_then(serde_json::Value::as_array) else {
        return Vec::new();
    };
    list.iter()
        .filter_map(|e| {
            let day = |k: &str| e.get(k)?.as_str()?.parse::<NaiveDate>().ok();
            Some((day("from")?, day("to")?))
        })
        .collect()
}

/// Whether `today` falls in any of the ranges.
pub fn is_away(ranges: &[(NaiveDate, NaiveDate)], today: NaiveDate) -> bool {
    ranges
        .iter()
        .any(|(from, to)| *from <= today && today <= *to)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    #[test]
    fn a_day_is_the_reps_own() {
        // 20:00 UTC on 8 Dec is already 9 Dec in Kolkata (+5:30) and still 8 Dec in New York.
        let now = Utc.with_ymd_and_hms(2026, 12, 8, 20, 0, 0).unwrap();
        assert_eq!(local_today(now, zone("Asia/Kolkata")), d(2026, 12, 9));
        assert_eq!(local_today(now, zone("America/New_York")), d(2026, 12, 8));
        let (from, to) = day_bounds(d(2026, 12, 9), zone("Asia/Kolkata"));
        assert_eq!(from, Utc.with_ymd_and_hms(2026, 12, 8, 18, 30, 0).unwrap());
        assert_eq!(to, Utc.with_ymd_and_hms(2026, 12, 9, 18, 30, 0).unwrap());
    }

    #[test]
    fn leave_ranges_are_read_leniently() {
        let raw = serde_json::json!([{"from":"2026-12-07","to":"2026-12-09"},{"from":"nope","to":"2026-12-09"}]);
        let ranges = parse_away(Some(&raw));
        assert_eq!(ranges, vec![(d(2026, 12, 7), d(2026, 12, 9))]);
        assert!(is_away(&ranges, d(2026, 12, 9)));
        assert!(!is_away(&ranges, d(2026, 12, 10)));
        assert!(parse_away(None).is_empty());
    }

    #[test]
    fn an_unknown_zone_reads_as_kolkata() {
        assert_eq!(zone("Mars/Olympus"), chrono_tz::Asia::Kolkata);
    }

    #[test]
    fn the_week_starts_on_monday() {
        assert_eq!(week_start(d(2026, 12, 8)), d(2026, 12, 7)); // Tuesday
        assert_eq!(week_start(d(2026, 12, 7)), d(2026, 12, 7));
        assert_eq!(week_start(d(2026, 12, 13)), d(2026, 12, 7)); // Sunday
    }

    #[test]
    fn three_working_days_skip_the_weekend() {
        let mon_to_fri = [1, 2, 3, 4, 5];
        // Tuesday 8 Dec: Tue, Mon, then Fri 4 Dec.
        assert_eq!(
            working_window_start(d(2026, 12, 8), &mon_to_fri, 3),
            d(2026, 12, 4)
        );
        // Saturday 12 Dec is not a working day: Fri, Thu, Wed.
        assert_eq!(
            working_window_start(d(2026, 12, 12), &mon_to_fri, 3),
            d(2026, 12, 9)
        );
        assert_eq!(working_window_start(d(2026, 12, 8), &[], 3), d(2026, 12, 8));
    }
}
