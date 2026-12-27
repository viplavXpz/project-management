//! Reminder steps for anything waiting on the client (D18, owner answers): 1 working day
//! before the due day, on the due day, then every 2 working days while overdue, at most 3
//! overdue reminders. Reminders go on studio working days only (IST calendar), never on the day
//! the item started waiting. A sent plan or date-change request is due 2 working days after it
//! was sent (second owner batch).

use chrono::{Duration, NaiveDate};

use crate::schedule::Calendar;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Step {
    DayBefore,
    DueDay,
    /// 1..=[`MAX_OVERDUE`].
    Overdue(u8),
}

impl Step {
    /// The text used in dedupe keys: `day_before`, `due_day`, `overdue_1` … `overdue_3`.
    pub fn as_str(self) -> &'static str {
        match self {
            Step::DayBefore => "day_before",
            Step::DueDay => "due_day",
            Step::Overdue(1) => "overdue_1",
            Step::Overdue(2) => "overdue_2",
            Step::Overdue(_) => "overdue_3",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "day_before" => Some(Step::DayBefore),
            "due_day" => Some(Step::DueDay),
            "overdue_1" => Some(Step::Overdue(1)),
            "overdue_2" => Some(Step::Overdue(2)),
            "overdue_3" => Some(Step::Overdue(3)),
            _ => None,
        }
    }
}

pub const MAX_OVERDUE: u8 = 3;
pub const OVERDUE_EVERY_WORKING_DAYS: u32 = 2;
/// Owner answer (Q1): a sent plan or date-change request is due 2 working days after sending.
pub const DEFAULT_DUE_WORKING_DAYS: u32 = 2;

/// Upper bound on the days searched for a working day (a calendar with no working day at all
/// would otherwise never end).
const SEARCH_DAYS: i64 = 366;

fn next_working(from: NaiveDate, cal: &Calendar) -> Option<NaiveDate> {
    (1..=SEARCH_DAYS)
        .map(|n| from + Duration::days(n))
        .find(|d| cal.is_working(*d))
}

fn prev_working(from: NaiveDate, cal: &Calendar) -> Option<NaiveDate> {
    (1..=SEARCH_DAYS)
        .map(|n| from - Duration::days(n))
        .find(|d| cal.is_working(*d))
}

/// The `n`-th working day after `from` (`n >= 1`).
fn nth_working_after(from: NaiveDate, n: u32, cal: &Calendar) -> Option<NaiveDate> {
    let mut d = from;
    for _ in 0..n {
        d = next_working(d, cal)?;
    }
    Some(d)
}

/// The day reminders treat as due: `due` itself when it is a working day, else the next one.
pub fn effective_due(due: NaiveDate, cal: &Calendar) -> NaiveDate {
    if cal.is_working(due) {
        due
    } else {
        next_working(due, cal).unwrap_or(due)
    }
}

/// The reminder step that falls on `today` for an item due on `due` that has waited since
/// `waiting_since`, or `None` when no reminder goes today.
pub fn step_for(
    today: NaiveDate,
    due: NaiveDate,
    waiting_since: NaiveDate,
    cal: &Calendar,
) -> Option<Step> {
    if !cal.is_working(today) || today <= waiting_since {
        return None;
    }
    let due = effective_due(due, cal);
    if today == due {
        return Some(Step::DueDay);
    }
    if today < due {
        return (prev_working(due, cal) == Some(today)).then_some(Step::DayBefore);
    }
    (1..=MAX_OVERDUE)
        .find(|n| {
            nth_working_after(due, u32::from(*n) * OVERDUE_EVERY_WORKING_DAYS, cal) == Some(today)
        })
        .map(Step::Overdue)
}

/// Whether the next working day after `today` is the due day of an item that has waited since
/// `waiting_since` (not started today): the day a client behind IST is sent the due-day reminder,
/// in their evening (owner, 23 Dec 2026: audit D15).
pub fn due_next_working_day(
    today: NaiveDate,
    due: NaiveDate,
    waiting_since: NaiveDate,
    cal: &Calendar,
) -> bool {
    cal.is_working(today)
        && today > waiting_since
        && next_working(today, cal) == Some(effective_due(due, cal))
}

/// The due day of a sent plan or date-change request: [`DEFAULT_DUE_WORKING_DAYS`] working
/// days after the IST day it was sent.
pub fn default_due(sent_on: NaiveDate, cal: &Calendar) -> NaiveDate {
    nth_working_after(sent_on, DEFAULT_DUE_WORKING_DAYS, cal).unwrap_or(sent_on)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Weekday;

    const MON_FRI: &[Weekday] = &[
        Weekday::Mon,
        Weekday::Tue,
        Weekday::Wed,
        Weekday::Thu,
        Weekday::Fri,
    ];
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

    /// Every step from `since + 1` for 30 days.
    fn walk(due: NaiveDate, since: NaiveDate, cal: &Calendar) -> Vec<(NaiveDate, Step)> {
        (1..=30)
            .map(|n| since + Duration::days(n))
            .filter_map(|t| step_for(t, due, since, cal).map(|s| (t, s)))
            .collect()
    }

    #[test]
    fn reminder_steps_table() {
        let cal = Calendar {
            weekdays: MON_FRI,
            holidays: &[],
        };
        // Due Wed 9 Dec 2026, waiting since Thu 3 Dec.
        assert_eq!(
            walk(d(12, 9), d(12, 3), &cal),
            vec![
                (d(12, 8), Step::DayBefore),   // Tue
                (d(12, 9), Step::DueDay),      // Wed
                (d(12, 11), Step::Overdue(1)), // Fri
                (d(12, 15), Step::Overdue(2)), // next Tue (weekend skipped)
                (d(12, 17), Step::Overdue(3)), // Thu
            ]
        );

        // Due on a holiday (Thu 10 Dec): due day moves to Fri 11; day before is Wed 9.
        let holidays = [d(12, 10)];
        let hol = Calendar {
            weekdays: MON_FRI,
            holidays: &holidays,
        };
        let steps = walk(d(12, 10), d(12, 3), &hol);
        assert_eq!(steps[0], (d(12, 9), Step::DayBefore));
        assert_eq!(steps[1], (d(12, 11), Step::DueDay));
        assert!(steps.iter().all(|(t, _)| *t != d(12, 10)));
        // Due on a Sunday: due day is Monday.
        assert_eq!(
            step_for(d(12, 14), d(12, 13), d(12, 1), &cal),
            Some(Step::DueDay)
        );

        // Waiting since the day before the due day: no DayBefore (no reminder on day one).
        let steps = walk(d(12, 9), d(12, 8), &cal);
        assert_eq!(steps[0], (d(12, 9), Step::DueDay));
        // Waiting since the due day itself: nothing that day, overdue steps still follow.
        let steps = walk(d(12, 9), d(12, 9), &cal);
        assert_eq!(steps[0], (d(12, 11), Step::Overdue(1)));

        // Monday due with Saturday working: DayBefore on Saturday.
        let six = Calendar {
            weekdays: MON_SAT,
            holidays: &[],
        };
        assert_eq!(
            step_for(d(12, 12), d(12, 14), d(12, 1), &six),
            Some(Step::DayBefore)
        );
        assert_eq!(step_for(d(12, 13), d(12, 14), d(12, 1), &six), None); // Sunday
        assert_eq!(step_for(d(12, 12), d(12, 14), d(12, 1), &cal), None); // Saturday off
        assert_eq!(
            step_for(d(12, 11), d(12, 14), d(12, 1), &cal),
            Some(Step::DayBefore)
        );

        // Never more than three overdue reminders.
        let all = walk(d(12, 9), d(12, 3), &cal);
        assert_eq!(
            all.iter()
                .filter(|(_, s)| matches!(s, Step::Overdue(_)))
                .count(),
            3
        );

        for s in [
            Step::DayBefore,
            Step::DueDay,
            Step::Overdue(1),
            Step::Overdue(2),
            Step::Overdue(3),
        ] {
            assert_eq!(Step::parse(s.as_str()), Some(s));
        }
    }

    #[test]
    fn plans_and_requests_are_due_two_working_days_after_sending() {
        let cal = Calendar {
            weekdays: MON_FRI,
            holidays: &[],
        };
        assert_eq!(default_due(d(12, 1), &cal), d(12, 3)); // Tue → Thu
        assert_eq!(default_due(d(12, 3), &cal), d(12, 7)); // Thu → Mon
        assert_eq!(default_due(d(12, 5), &cal), d(12, 8)); // Sat → Tue
        let holidays = [d(12, 2)];
        let hol = Calendar {
            weekdays: MON_FRI,
            holidays: &holidays,
        };
        assert_eq!(default_due(d(12, 1), &hol), d(12, 4));
        // Sent Tue, due Thu: "due tomorrow" on Wed, "due today" Thu.
        assert_eq!(
            step_for(d(12, 2), d(12, 3), d(12, 1), &cal),
            Some(Step::DayBefore)
        );
        assert_eq!(
            step_for(d(12, 3), d(12, 3), d(12, 1), &cal),
            Some(Step::DueDay)
        );
    }
}
