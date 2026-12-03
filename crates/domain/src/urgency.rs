//! How far along a waiting day count is (the bar): "Day 3 of 6, 3 working days left".
//!
//! Pure, on the studio's working calendar, so the client's pages, the studio's lists and the
//! reminders count the same days. The due day goes through [`effective_due`] first (a due day
//! that is not a working day is the next working day, as the reminders have it). Day 1 is the
//! first working day on or after the day it started waiting.
//!
//! Whether anything may move is never decided here: `delivery_on` is only the agreed delivery
//! date, passed through so the words can name it (D3).

use chrono::NaiveDate;
use serde::Serialize;

use crate::notify::remind::effective_due;
use crate::schedule::Calendar;

/// Where the item stands against its due day.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum UrgencyState {
    /// Time left after today.
    OnTime,
    /// Today is the last day, or the due day passed without a working day in between yet.
    LastDay,
    /// At least one working day past the due day.
    Late,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, utoipa::ToSchema)]
pub struct Urgency {
    /// Working day number, 1 to `total` (the last one while late).
    pub day: u32,
    /// Working days from the start to the due day, both included; at least 1.
    pub total: u32,
    /// Working days after today up to the due day; 0 on the last day and when late.
    pub left: u32,
    /// Working days past the due day.
    pub late: u32,
    pub state: UrgencyState,
    /// The agreed delivery date, when there is one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub delivery_on: Option<NaiveDate>,
}

/// Upper bound on the days looked at (a calendar without a working day must not loop).
const SEARCH_DAYS: i64 = 366;

/// Working days in `from..=to` (0 when `to < from`), bounded.
fn count(from: NaiveDate, to: NaiveDate, cal: &Calendar) -> u32 {
    if to < from {
        return 0;
    }
    let days = (to - from).num_days().min(SEARCH_DAYS * 5);
    (0..=days)
        .filter(|n| cal.is_working(from + chrono::Duration::days(*n)))
        .count() as u32
}

/// The first working day on or after `d`, else `d` itself.
fn first_working_from(d: NaiveDate, cal: &Calendar) -> NaiveDate {
    (0..=SEARCH_DAYS)
        .map(|n| d + chrono::Duration::days(n))
        .find(|x| cal.is_working(*x))
        .unwrap_or(d)
}

/// The bar of something that started waiting on `since`, is due on `due`, seen on `today`.
/// Never panics: a due day before the start still gives a total of 1.
pub fn urgency(
    since: NaiveDate,
    due: NaiveDate,
    today: NaiveDate,
    delivery: Option<NaiveDate>,
    cal: &Calendar,
) -> Urgency {
    let due = effective_due(due, cal);
    let start = first_working_from(since, cal);
    let total = count(start, due, cal).max(1);
    let late = count(due.succ_opt().unwrap_or(due), today, cal);
    let (day, left, state) = if late > 0 {
        (total, 0, UrgencyState::Late)
    } else if today >= due {
        // The due day itself, or a day after it that is not a working day (a Sunday after a
        // Saturday): the last day, never "late" by zero days.
        (total, 0, UrgencyState::LastDay)
    } else {
        let day = count(start, today, cal).clamp(1, total);
        (day, total - day, UrgencyState::OnTime)
    };
    Urgency {
        day,
        total,
        left,
        late,
        state,
        delivery_on: delivery,
    }
}

/// The client's home order: what is late first, the one latest by working days first, then the
/// order the list already has (stable). The one place this order is decided.
pub fn late_first<T>(items: &mut [T], urgency: impl Fn(&T) -> Option<&Urgency>) {
    let late = |i: &T| match urgency(i) {
        Some(u) if u.state == UrgencyState::Late => u.late,
        _ => 0,
    };
    items.sort_by_key(|i| std::cmp::Reverse(late(i)));
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Weekday;

    const MON_SAT: &[Weekday] = &[
        Weekday::Mon,
        Weekday::Tue,
        Weekday::Wed,
        Weekday::Thu,
        Weekday::Fri,
        Weekday::Sat,
    ];

    fn d(m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, m, day).unwrap()
    }

    fn cal<'a>(holidays: &'a [NaiveDate]) -> Calendar<'a> {
        Calendar {
            weekdays: MON_SAT,
            holidays,
        }
    }

    fn at(since: NaiveDate, due: NaiveDate, today: NaiveDate, c: &Calendar) -> Urgency {
        urgency(since, due, today, None, c)
    }

    #[test]
    fn urgency_table() {
        let c = cal(&[]);
        let (since, due) = (d(12, 1), d(12, 7));
        let u = at(since, due, d(12, 1), &c);
        assert_eq!((u.day, u.total, u.left), (1, 6, 5));
        assert_eq!(u.state, UrgencyState::OnTime);
        let u = at(since, due, d(12, 3), &c);
        assert_eq!((u.day, u.total, u.left), (3, 6, 3));
        // Sunday: nothing worked, the count stays at Saturday's.
        let u = at(since, due, d(12, 6), &c);
        assert_eq!((u.day, u.total, u.left), (5, 6, 1));
        let u = at(since, due, d(12, 7), &c);
        assert_eq!((u.state, u.left, u.late), (UrgencyState::LastDay, 0, 0));
        assert_eq!((u.day, u.total), (6, 6));
        let u = at(since, due, d(12, 9), &c);
        assert_eq!((u.state, u.late, u.left), (UrgencyState::Late, 2, 0));
        assert_eq!((u.day, u.total), (6, 6));
        // A holiday inside the span takes a day off the total.
        let hol = [d(12, 4)];
        let u = at(since, due, d(12, 1), &cal(&hol));
        assert_eq!((u.day, u.total, u.left), (1, 5, 4));
        // Shared on a Sunday: day 1 is Monday.
        let u = at(d(12, 6), due, d(12, 6), &c);
        assert_eq!((u.day, u.total, u.left), (1, 1, 0));
        let u = at(d(12, 6), d(12, 9), d(12, 6), &c);
        assert_eq!((u.day, u.total, u.left), (1, 3, 2));
        // A due day that is not a working day is the next working day.
        let u = at(d(12, 1), d(12, 6), d(12, 7), &c);
        assert_eq!(u.state, UrgencyState::LastDay);
        assert_eq!(u.total, 6);
        // Due before shared: never panics, total at least 1.
        let u = at(d(12, 7), d(12, 1), d(12, 8), &c);
        assert!(u.total >= 1);
        assert_eq!(u.state, UrgencyState::Late);
        let u = at(d(12, 7), d(12, 1), d(12, 7), &c);
        assert!(u.total >= 1 && u.day <= u.total);
    }

    #[test]
    fn a_sunday_after_a_saturday_due_is_the_last_day_not_late_by_nothing() {
        let c = cal(&[]);
        let u = at(d(12, 1), d(12, 5), d(12, 6), &c);
        assert_eq!((u.state, u.late, u.left), (UrgencyState::LastDay, 0, 0));
        let u = at(d(12, 1), d(12, 5), d(12, 7), &c);
        assert_eq!((u.state, u.late), (UrgencyState::Late, 1));
    }

    #[test]
    fn the_agreed_delivery_is_passed_through() {
        let c = cal(&[]);
        let u = urgency(d(12, 1), d(12, 7), d(12, 9), Some(d(12, 22)), &c);
        assert_eq!(u.delivery_on, Some(d(12, 22)));
        let json = serde_json::to_value(at(d(12, 1), d(12, 7), d(12, 3), &c)).unwrap();
        assert!(json.get("delivery_on").is_none());
        assert_eq!(json["state"], "on_time");
    }

    #[test]
    fn urgency_properties() {
        let hol = [d(12, 4), d(12, 25)];
        for holidays in [&[][..], &hol[..]] {
            let c = cal(holidays);
            for since in 0..20 {
                for due in 0..30 {
                    for today in 0..40 {
                        let day = |n: i64| d(12, 1) + chrono::Duration::days(n);
                        let u = at(day(since), day(due), day(today), &c);
                        assert!(u.day >= 1 && u.day <= u.total, "{u:?}");
                        if u.state != UrgencyState::Late {
                            assert_eq!(u.day + u.left, u.total, "{u:?}");
                            assert_eq!(u.late, 0);
                        }
                        assert_eq!(u.late > 0, u.state == UrgencyState::Late, "{u:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn late_first_orders_by_working_days_late_and_keeps_the_rest() {
        let u = |state, late| {
            Some(Urgency {
                day: 6,
                total: 6,
                left: 0,
                late,
                state,
                delivery_on: None,
            })
        };
        // (name, urgency)
        let mut items = vec![
            ("a", u(UrgencyState::OnTime, 0)),
            ("b", u(UrgencyState::Late, 1)),
            ("c", None),
            ("d", u(UrgencyState::Late, 3)),
            ("e", u(UrgencyState::LastDay, 0)),
            ("f", u(UrgencyState::Late, 1)),
        ];
        late_first(&mut items, |i| i.1.as_ref());
        let order: Vec<_> = items.iter().map(|i| i.0).collect();
        assert_eq!(order, ["d", "b", "f", "a", "c", "e"]);
    }
}
