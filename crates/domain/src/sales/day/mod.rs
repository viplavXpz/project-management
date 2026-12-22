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
/// A stored zone that is only the country's main zone (an import fills it from the country)
/// gives way to a settled area code.
pub fn lead_zone(stored: Option<&str>, country: Option<&str>, e164: Option<&str>) -> Tz {
    let main = country.and_then(crate::sales::phone::zone_for_country);
    let spans = country.is_none_or(|c| matches!(c.trim(), "US" | "CA" | "AU"));
    let by_phone = e164
        .filter(|_| spans)
        .and_then(crate::sales::phone::zone_for_phone)
        .and_then(|z| z.parse::<Tz>().ok());
    let stored_zone = stored.and_then(|s| s.trim().parse::<Tz>().ok());
    match (stored_zone, by_phone) {
        (Some(z), Some(p)) if main == Some(z.name()) => p,
        (Some(z), _) => z,
        (None, Some(p)) => p,
        (None, None) => zone_or_default(None, country),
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
