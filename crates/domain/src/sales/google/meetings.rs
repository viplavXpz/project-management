//! Meetings: the ready text to paste into WhatsApp, with the time in both zones.

use chrono::{DateTime, Offset, TimeZone, Utc};
use chrono_tz::Tz;

/// Lengths offered when booking.
pub const LENGTHS: [i32; 3] = [30, 45, 60];

fn zone(name: &str) -> Tz {
    name.parse().unwrap_or(chrono_tz::Asia::Kolkata)
}

/// "3:30 pm", "10 am" style.
fn clock(t: &DateTime<Tz>) -> String {
    let s = t.format("%-I:%M %P").to_string();
    s.replace(":00 ", " ")
}

/// The zone's short name ("IST"), or "GMT+4" where the database has only an offset.
pub(crate) fn abbrev(t: &DateTime<Tz>) -> String {
    let a = t.format("%Z").to_string();
    if a.starts_with('+') || a.starts_with('-') {
        let secs = t.offset().fix().local_minus_utc();
        let (h, m) = (secs.abs() / 3600, (secs.abs() % 3600) / 60);
        let sign = if secs < 0 { '-' } else { '+' };
        if m == 0 {
            format!("GMT{sign}{h}")
        } else {
            format!("GMT{sign}{h}:{m:02}")
        }
    } else {
        a
    }
}

/// "Hi Anita, confirming our call on Thu 11 Dec at 3:30 pm IST (2:00 pm your time). Join here:
/// <link>. — Asha, Xperienz". The person's time is shown only when it differs from the rep's
/// (with its day when that differs too).
pub fn copy_text(
    person_first_name: Option<&str>,
    at: DateTime<Utc>,
    rep_zone: &str,
    person_zone: Option<&str>,
    meet_url: Option<&str>,
    rep_name: &str,
) -> String {
    let rep_t = at.with_timezone(&zone(rep_zone));
    let mut when = format!(
        "{} at {} {}",
        rep_t.format("%a %-d %b"),
        clock(&rep_t),
        abbrev(&rep_t)
    );
    if let Some(pz) = person_zone {
        let p_t = at.with_timezone(&zone(pz));
        if p_t.offset().fix() != rep_t.offset().fix() {
            if p_t.date_naive() == rep_t.date_naive() {
                when.push_str(&format!(" ({} your time)", clock(&p_t)));
            } else {
                when.push_str(&format!(
                    " ({} {} your time)",
                    p_t.format("%a"),
                    clock(&p_t)
                ));
            }
        }
    }
    let hello = match person_first_name.map(str::trim).filter(|s| !s.is_empty()) {
        Some(n) => format!("Hi {n}"),
        None => "Hi".to_string(),
    };
    let join = match meet_url {
        Some(u) => format!(" Join here: {u}."),
        None => String::new(),
    };
    let rep = rep_name.split_whitespace().next().unwrap_or(rep_name);
    format!("{hello}, confirming our call on {when}.{join} — {rep}, Xperienz")
}

/// "Fri 11 Dec, 15:30 IST": a meeting time on the timeline, in the rep's zone (the app's one
/// 24-hour clock, UX review 2.2; messages to the lead keep "3:30 pm", see `clock`).
pub fn when_label(at: DateTime<Utc>, zone_name: &str) -> String {
    let t = at.with_timezone(&zone(zone_name));
    format!(
        "{}, {} {}",
        t.format("%a %-d %b"),
        t.format("%H:%M"),
        abbrev(&t)
    )
}

/// The instant of a wall-clock time in `zone_name`; `None` when it does not exist (a DST gap).
pub fn local_to_utc(zone_name: &str, local: chrono::NaiveDateTime) -> Option<DateTime<Utc>> {
    zone(zone_name)
        .from_local_datetime(&local)
        .earliest()
        .map(|t| t.with_timezone(&Utc))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(h: u32, m: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 11, h, m, 0).unwrap()
    }

    #[test]
    fn the_same_zone_shows_one_time() {
        // 10:00 UTC = 3:30 pm in Kolkata.
        let t = copy_text(
            Some("Anita"),
            at(10, 0),
            "Asia/Kolkata",
            Some("Asia/Kolkata"),
            Some("https://meet.google.com/abc"),
            "Asha Rao",
        );
        assert_eq!(
            t,
            "Hi Anita, confirming our call on Fri 11 Dec at 3:30 pm IST. \
             Join here: https://meet.google.com/abc. — Asha, Xperienz"
        );
    }

    #[test]
    fn another_zone_shows_both_times() {
        // 10:00 UTC = 3:30 pm IST = 2 pm in Dubai.
        let t = copy_text(
            Some("Anita"),
            at(10, 0),
            "Asia/Kolkata",
            Some("Asia/Dubai"),
            None,
            "Asha",
        );
        assert_eq!(
            t,
            "Hi Anita, confirming our call on Fri 11 Dec at 3:30 pm IST (2 pm your time). \
             — Asha, Xperienz"
        );
    }

    #[test]
    fn a_half_hour_zone_and_another_day() {
        // A rep in New York books 8 pm on Thu 10 Dec = 6:30 am Fri in Kolkata.
        let t = copy_text(
            Some("Ravi"),
            Utc.with_ymd_and_hms(2026, 12, 11, 1, 0, 0).unwrap(),
            "America/New_York",
            Some("Asia/Kolkata"),
            None,
            "Sam",
        );
        assert!(
            t.contains("on Thu 10 Dec at 8 pm EST (Fri 6:30 am your time)"),
            "{t}"
        );
    }

    #[test]
    fn a_meeting_time_reads_in_the_reps_zone() {
        assert_eq!(
            when_label(at(10, 0), "Asia/Kolkata"),
            "Fri 11 Dec, 15:30 IST"
        );
        assert_eq!(
            when_label(at(10, 0), "Asia/Dubai"),
            "Fri 11 Dec, 14:00 GMT+4"
        );
    }

    #[test]
    fn a_local_time_becomes_the_right_instant() {
        let local = chrono::NaiveDate::from_ymd_opt(2026, 12, 11)
            .unwrap()
            .and_hms_opt(15, 30, 0)
            .unwrap();
        assert_eq!(local_to_utc("Asia/Kolkata", local), Some(at(10, 0)));
    }
}
