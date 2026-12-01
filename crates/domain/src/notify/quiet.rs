//! Quiet hours (D8, owner answer): email and WhatsApp messages created between 21:00 and 09:00
//! in the recipient's time zone wait until 09:00 their time. In-app notices, live updates,
//! sign-in codes, invitations and admin alerts are never held.

use chrono::{DateTime, Duration, LocalResult, NaiveTime, TimeZone, Utc};

use crate::clock::studio_tz;

pub const QUIET_FROM_HOUR: u32 = 21;
pub const QUIET_UNTIL_HOUR: u32 = 9;

/// The recipient's time zone: the stored IANA name, or IST when none is stored or it is not a
/// known zone (D9).
pub fn time_zone(stored: Option<&str>) -> chrono_tz::Tz {
    stored
        .and_then(|s| s.trim().parse::<chrono_tz::Tz>().ok())
        .unwrap_or_else(studio_tz)
}

/// Whether `name` is a known IANA time zone (`PUT /api/me/time-zone`).
pub fn is_valid_time_zone(name: &str) -> bool {
    name.trim() == name && !name.is_empty() && name.parse::<chrono_tz::Tz>().is_ok()
}

/// When a message created at `created` may go to someone in `tz`: at once outside
/// [21:00, 09:00) local time, else at the next 09:00 local time.
///
/// DST-safe: when 09:00 does not exist that day (a spring-forward gap) the message goes at the
/// first instant after the gap; when it exists twice, at the earlier one.
pub fn release_at(created: DateTime<Utc>, tz: chrono_tz::Tz) -> DateTime<Utc> {
    let local = created.with_timezone(&tz);
    let time = local.time();
    let nine = NaiveTime::from_hms_opt(QUIET_UNTIL_HOUR, 0, 0).expect("valid time");
    let nine_pm = NaiveTime::from_hms_opt(QUIET_FROM_HOUR, 0, 0).expect("valid time");
    let release_day = if time >= nine_pm {
        local.date_naive() + Duration::days(1)
    } else if time < nine {
        local.date_naive()
    } else {
        return created;
    };
    let wanted = release_day.and_time(nine);
    let at = match tz.from_local_datetime(&wanted) {
        LocalResult::Single(t) => t,
        LocalResult::Ambiguous(early, _) => early,
        // 09:00 falls in a gap: step forward a minute at a time until local time exists.
        LocalResult::None => {
            let mut probe = wanted;
            loop {
                probe += Duration::minutes(1);
                if let Some(t) = tz.from_local_datetime(&probe).earliest() {
                    break t;
                }
            }
        }
    };
    at.with_timezone(&Utc).max(created)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;

    fn at(tz: chrono_tz::Tz, y: i32, mo: u32, d: u32, h: u32, mi: u32) -> DateTime<Utc> {
        tz.from_local_datetime(
            &NaiveDate::from_ymd_opt(y, mo, d)
                .unwrap()
                .and_hms_opt(h, mi, 0)
                .unwrap(),
        )
        .earliest()
        .unwrap()
        .with_timezone(&Utc)
    }

    #[test]
    fn quiet_hours_table() {
        let ist = studio_tz();
        // IST around both edges.
        let t = at(ist, 2026, 12, 1, 20, 59);
        assert_eq!(release_at(t, ist), t);
        assert_eq!(
            release_at(at(ist, 2026, 12, 1, 21, 0), ist),
            at(ist, 2026, 12, 2, 9, 0)
        );
        assert_eq!(
            release_at(at(ist, 2026, 12, 1, 23, 30), ist),
            at(ist, 2026, 12, 2, 9, 0)
        );
        assert_eq!(
            release_at(at(ist, 2026, 12, 2, 0, 0), ist),
            at(ist, 2026, 12, 2, 9, 0)
        );
        assert_eq!(
            release_at(at(ist, 2026, 12, 2, 8, 59), ist),
            at(ist, 2026, 12, 2, 9, 0)
        );
        let nine = at(ist, 2026, 12, 2, 9, 0);
        assert_eq!(release_at(nine, ist), nine);
        // Month and year ends.
        assert_eq!(
            release_at(at(ist, 2026, 12, 31, 22, 0), ist),
            at(ist, 2027, 1, 1, 9, 0)
        );

        // Los Angeles: spring forward (8 Mar 2026, 02:00 → 03:00) and fall back (1 Nov 2026).
        let la = chrono_tz::America::Los_Angeles;
        let r = release_at(at(la, 2026, 3, 7, 22, 0), la);
        assert_eq!(r, at(la, 2026, 3, 8, 9, 0));
        assert_eq!(r.with_timezone(&la).format("%H:%M").to_string(), "09:00");
        assert_eq!(r - at(la, 2026, 3, 7, 22, 0), Duration::hours(10)); // one hour lost
        let r = release_at(at(la, 2026, 10, 31, 22, 0), la);
        assert_eq!(r.with_timezone(&la).format("%H:%M").to_string(), "09:00");
        assert_eq!(r - at(la, 2026, 10, 31, 22, 0), Duration::hours(12)); // one hour gained
        // Created at 01:30 on the fall-back night (the first 01:30).
        let early = la
            .from_local_datetime(
                &NaiveDate::from_ymd_opt(2026, 11, 1)
                    .unwrap()
                    .and_hms_opt(1, 30, 0)
                    .unwrap(),
            )
            .earliest()
            .unwrap()
            .with_timezone(&Utc);
        assert_eq!(release_at(early, la), at(la, 2026, 11, 1, 9, 0));

        // Auckland: an IST-afternoon message is night there.
        let akl = chrono_tz::Pacific::Auckland;
        let ist_afternoon = at(ist, 2026, 12, 1, 15, 0); // 22:30 NZDT
        let r = release_at(ist_afternoon, akl);
        assert_eq!(r, at(akl, 2026, 12, 2, 9, 0));
        assert_eq!(release_at(ist_afternoon, ist), ist_afternoon);

        // A gap at 09:00 never panics and never goes before `created`.
        let created = at(ist, 2026, 12, 1, 12, 0);
        assert!(release_at(created, la) >= created);
    }

    #[test]
    fn time_zone_falls_back_to_ist() {
        assert_eq!(time_zone(None), studio_tz());
        assert_eq!(time_zone(Some("Not/AZone")), studio_tz());
        assert_eq!(time_zone(Some("")), studio_tz());
        assert_eq!(
            time_zone(Some("America/Los_Angeles")),
            chrono_tz::America::Los_Angeles
        );
        assert!(is_valid_time_zone("Pacific/Auckland"));
        assert!(!is_valid_time_zone("Pacific/Atlantis"));
        assert!(!is_valid_time_zone(" Asia/Kolkata"));
    }
}
