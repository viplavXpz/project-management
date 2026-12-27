//! The rep's day (lane B): settings, the retry rule, Today and sharing out fresh leads. Every
//! rule here is a pure function that takes "now" as an argument (never the database clock).

pub mod cover;
pub mod retry;
pub mod settings;
pub mod today;
pub mod topup;

use chrono::{DateTime, NaiveDate, NaiveDateTime, NaiveTime, TimeZone, Utc};
use chrono_tz::Tz;

/// The zone named `stored`, else the zone of `country`, else India.
pub fn zone_or_default(stored: Option<&str>, country: Option<&str>) -> Tz {
    stored
        .and_then(|s| s.trim().parse::<Tz>().ok())
        .or_else(|| {
            country
                .and_then(crate::sales::phone::zone_for_country)
                .and_then(|z| z.parse::<Tz>().ok())
        })
        .unwrap_or(chrono_tz::Asia::Kolkata)
}

/// A lead's own zone (22 Dec 2026): the zone stored on the lead, else, in the US, Canada and
/// Australia, the zone of the main number's area code, else the country's main zone, else India.
/// The country is the lead's, else its main number's. An area code counts only when the number
/// is of the lead's country (a +1 number for a lead in the UK says nothing of London's clock).
/// A stored zone that is only the country's main zone (an import fills it from the country)
/// gives way to a settled area code.
pub fn lead_zone(stored: Option<&str>, country: Option<&str>, e164: Option<&str>) -> Tz {
    // The number is read for its country only when the lead has none (a full parse is slow,
    // and Today works this out for every row).
    let country = country
        .map(str::trim)
        .filter(|c| !c.is_empty())
        .map(str::to_ascii_uppercase)
        .or_else(|| {
            e164.and_then(crate::sales::phone::country_of_phone)
                .map(str::to_string)
        });
    let main = country
        .as_deref()
        .and_then(crate::sales::phone::zone_for_country);
    // An area code counts for a number of the lead's own dialling plan: +1 for the US and
    // Canada, +61 for Australia.
    let plan = e164.map(str::trim);
    let spans = match country.as_deref() {
        Some("US" | "CA") => plan.is_some_and(|p| p.starts_with("+1")),
        Some("AU") => plan.is_some_and(|p| p.starts_with("+61")),
        _ => false,
    };
    let by_phone = e164
        .filter(|_| spans)
        .and_then(crate::sales::phone::zone_for_phone)
        .and_then(|z| z.parse::<Tz>().ok());
    let stored_zone = stored.and_then(|s| s.trim().parse::<Tz>().ok());
    match (stored_zone, by_phone) {
        (Some(z), Some(p)) if main == Some(z.name()) => p,
        (Some(z), _) => z,
        (None, Some(p)) => p,
        (None, None) => zone_or_default(None, country.as_deref()),
    }
}

/// The instant of `date` at `time` in `zone`: the earlier one when the clock goes back, and an
/// hour later when the time does not exist that day (clocks going forward).
pub fn local_instant(zone: Tz, date: NaiveDate, time: NaiveTime) -> DateTime<Utc> {
    let naive = NaiveDateTime::new(date, time);
    zone.from_local_datetime(&naive)
        .earliest()
        .or_else(|| {
            zone.from_local_datetime(&(naive + chrono::Duration::hours(1)))
                .earliest()
        })
        .map(|t| t.with_timezone(&Utc))
        .unwrap_or_else(|| Utc.from_utc_datetime(&naive))
}

/// The calendar day of `now` in `zone`.
pub fn local_day(now: DateTime<Utc>, zone: Tz) -> NaiveDate {
    now.with_timezone(&zone).date_naive()
}

/// Start (inclusive) and end (exclusive) of `day` in `zone`.
pub fn day_bounds(day: NaiveDate, zone: Tz) -> (DateTime<Utc>, DateTime<Utc>) {
    let start = local_instant(zone, day, NaiveTime::MIN);
    let next = day.succ_opt().unwrap_or(day);
    (start, local_instant(zone, next, NaiveTime::MIN))
}

/// Where the morning ends on a clock: the retry rule's own line between a morning and an
/// afternoon try.
pub const AFTERNOON_FROM: NaiveTime = match NaiveTime::from_hms_opt(13, 0, 0) {
    Some(t) => t,
    None => NaiveTime::MIN,
};

/// The start of the half-day `at` falls in on `zone`'s clock: midnight, or 13:00 (D11, the owner,
/// 23 Dec: at most one counted try per lead per half-day).
pub fn half_day_start(at: DateTime<Utc>, zone: Tz) -> DateTime<Utc> {
    let local = at.with_timezone(&zone);
    let from = if local.time() < AFTERNOON_FROM {
        NaiveTime::MIN
    } else {
        AFTERNOON_FROM
    };
    local_instant(zone, local.date_naive(), from)
}

/// Do `a` and `b` fall in the same half-day of `zone`?
pub fn same_half_day(a: DateTime<Utc>, b: DateTime<Utc>, zone: Tz) -> bool {
    half_day_start(a, zone) == half_day_start(b, zone)
}

#[cfg(test)]
mod half_day_tests {
    use super::*;

    fn ist(d: u32, h: u32, m: u32) -> DateTime<Utc> {
        local_instant(
            chrono_tz::Asia::Kolkata,
            NaiveDate::from_ymd_opt(2026, 12, d).unwrap(),
            NaiveTime::from_hms_opt(h, m, 0).unwrap(),
        )
    }

    #[test]
    fn a_half_day_is_the_morning_or_the_afternoon_of_one_day() {
        let z = chrono_tz::Asia::Kolkata;
        assert!(same_half_day(ist(7, 9, 0), ist(7, 12, 59), z));
        assert!(!same_half_day(ist(7, 12, 59), ist(7, 13, 0), z));
        assert!(same_half_day(ist(7, 13, 0), ist(7, 23, 59), z));
        assert!(!same_half_day(ist(7, 23, 59), ist(8, 0, 1), z));
        assert_eq!(half_day_start(ist(7, 15, 30), z), ist(7, 13, 0));
        assert_eq!(half_day_start(ist(7, 10, 30), z), ist(7, 0, 0));
    }
}
