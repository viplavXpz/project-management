//! The retry rule (design §9.1): after an unanswered call the person comes back on the retry
//! date, a set number of working days later, alternating morning and afternoon; when the tries
//! run out the lead is parked.

use chrono::{DateTime, NaiveDate, NaiveTime, Utc};
use chrono_tz::Tz;

use super::settings::{Hours, RetryRule};

/// When the person comes back after a miss.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Retry {
    At(DateTime<Utc>),
    Park,
}

/// The next try after the `tries_after`-th miss at `tried_at`, in the person's zone. A try
/// before 13:00 their time is followed by one at 14:30, otherwise at 10:30 (without
/// alternation: the same half of the day). The time is kept inside working `hours`.
pub fn next_try(
    rule: &RetryRule,
    tries_after: u8,
    tried_at: DateTime<Utc>,
    person_zone: Tz,
    hours: &Hours,
    is_working_day: impl Fn(NaiveDate) -> bool,
) -> Retry {
    if tries_after >= rule.max_tries {
        return Retry::Park;
    }
    let local = tried_at.with_timezone(&person_zone);
    let mut day = local.date_naive();
    let mut left = rule.gap_working_days.max(1);
    // At most a year ahead: a calendar with no working day at all still gets an answer.
    for _ in 0..366 {
        day = day.succ_opt().unwrap_or(day);
        if is_working_day(day) {
            left -= 1;
            if left == 0 {
                break;
            }
        }
    }
    let morning = local.time() < hm(13, 0);
    let next_in_morning = if rule.alternate_half_day {
        !morning
    } else {
        morning
    };
    let slot = if next_in_morning {
        hm(10, 30)
    } else {
        hm(14, 30)
    };
    Retry::At(super::local_instant(person_zone, day, inside(slot, hours)))
}

fn hm(h: u32, m: u32) -> NaiveTime {
    NaiveTime::from_hms_opt(h, m, 0).unwrap_or(NaiveTime::MIN)
}

/// `t` moved inside working hours: to the start when too early, an hour before the end (never
/// before the start) when too late.
fn inside(t: NaiveTime, hours: &Hours) -> NaiveTime {
    if t < hours.start {
        hours.start
    } else if t >= hours.end {
        (hours.end - chrono::Duration::hours(1)).max(hours.start)
    } else {
        t
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Datelike, TimeZone, Weekday};

    fn ist() -> Tz {
        chrono_tz::Asia::Kolkata
    }

    fn at(zone: Tz, d: (i32, u32, u32), h: u32, m: u32) -> DateTime<Utc> {
        zone.with_ymd_and_hms(d.0, d.1, d.2, h, m, 0)
            .unwrap()
            .with_timezone(&Utc)
    }

    fn weekdays(d: NaiveDate) -> bool {
        !matches!(d.weekday(), Weekday::Sat | Weekday::Sun)
    }

    const MON: (i32, u32, u32) = (2026, 12, 7);
    const WED: (i32, u32, u32) = (2026, 12, 9);
    const THU: (i32, u32, u32) = (2026, 12, 10);

    #[test]
    fn first_miss_on_monday_morning_comes_back_wednesday_afternoon() {
        let r = next_try(
            &RetryRule::default(),
            1,
            at(ist(), MON, 10, 0),
            ist(),
            &Hours::default(),
            weekdays,
        );
        assert_eq!(r, Retry::At(at(ist(), WED, 14, 30)));
    }

    #[test]
    fn afternoon_miss_comes_back_in_the_morning() {
        let r = next_try(
            &RetryRule::default(),
            1,
            at(ist(), MON, 16, 0),
            ist(),
            &Hours::default(),
            weekdays,
        );
        assert_eq!(r, Retry::At(at(ist(), WED, 10, 30)));
    }

    #[test]
    fn weekend_and_holiday_are_skipped() {
        let r = next_try(
            &RetryRule::default(),
            2,
            at(ist(), THU, 10, 0),
            ist(),
            &Hours::default(),
            weekdays,
        );
        assert_eq!(r, Retry::At(at(ist(), (2026, 12, 14), 14, 30)));
        let holiday = NaiveDate::from_ymd_opt(2026, 12, 14).unwrap();
        let r = next_try(
            &RetryRule::default(),
            2,
            at(ist(), THU, 10, 0),
            ist(),
            &Hours::default(),
            |d| weekdays(d) && d != holiday,
        );
        assert_eq!(r, Retry::At(at(ist(), (2026, 12, 15), 14, 30)));
    }

    #[test]
    fn the_last_try_parks() {
        // Five tries by default (the sales lead, Dec 2026).
        let r = next_try(
            &RetryRule::default(),
            5,
            at(ist(), MON, 10, 0),
            ist(),
            &Hours::default(),
            weekdays,
        );
        assert_eq!(r, Retry::Park);
        let r = next_try(
            &RetryRule::default(),
            4,
            at(ist(), MON, 10, 0),
            ist(),
            &Hours::default(),
            weekdays,
        );
        assert!(matches!(r, Retry::At(_)));
    }

    #[test]
    fn a_person_in_dubai_uses_dubai_time() {
        let dubai: Tz = chrono_tz::Asia::Dubai;
        let r = next_try(
            &RetryRule::default(),
            1,
            at(dubai, MON, 10, 0),
            dubai,
            &Hours::default(),
            weekdays,
        );
        assert_eq!(r, Retry::At(at(dubai, WED, 14, 30)));
    }

    #[test]
    fn without_alternation_it_keeps_the_same_time_of_day() {
        let rule = RetryRule {
            alternate_half_day: false,
            ..RetryRule::default()
        };
        let r = next_try(
            &rule,
            1,
            at(ist(), MON, 10, 0),
            ist(),
            &Hours::default(),
            weekdays,
        );
        assert_eq!(r, Retry::At(at(ist(), WED, 10, 30)));
        let r = next_try(
            &rule,
            1,
            at(ist(), MON, 16, 0),
            ist(),
            &Hours::default(),
            weekdays,
        );
        assert_eq!(r, Retry::At(at(ist(), WED, 14, 30)));
    }

    #[test]
    fn the_time_stays_inside_working_hours() {
        let hours = Hours {
            start: NaiveTime::from_hms_opt(11, 0, 0).unwrap(),
            end: NaiveTime::from_hms_opt(14, 0, 0).unwrap(),
        };
        let r = next_try(
            &RetryRule::default(),
            1,
            at(ist(), MON, 16, 0),
            ist(),
            &hours,
            weekdays,
        );
        assert_eq!(r, Retry::At(at(ist(), WED, 11, 0)));
        let r = next_try(
            &RetryRule::default(),
            1,
            at(ist(), MON, 10, 0),
            ist(),
            &hours,
            weekdays,
        );
        assert_eq!(r, Retry::At(at(ist(), WED, 13, 0)));
    }

    #[test]
    fn a_calendar_with_no_working_day_still_answers() {
        let r = next_try(
            &RetryRule::default(),
            1,
            at(ist(), MON, 10, 0),
            ist(),
            &Hours::default(),
            |_| false,
        );
        assert!(matches!(r, Retry::At(_)));
    }
}
