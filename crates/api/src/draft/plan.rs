//! The project draft's calendar work, without a database: dating the plan back from the delivery
//! (the Create form's own rule, `routes::projects::spread_plan`), how many working days a plan
//! needs, the first delivery date that gives them, and how many of a milestone's days someone is
//! already booked.

use chrono::{Duration, NaiveDate};
use domain::planning::MilestoneKind;
use domain::schedule::Calendar;

/// The furthest ahead a later delivery is looked for (two years of calendar days).
const LOOK_AHEAD_DAYS: i64 = 730;

/// One row of the plan as the draft gives it: the dates the person set, if any.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RowDates {
    pub kind: MilestoneKind,
    pub length_days: Option<i32>,
    pub start: Option<NaiveDate>,
    pub end: Option<NaiveDate>,
}

/// A row's dates once worked out: `worked_out` when the server chose either of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Dated {
    pub start: NaiveDate,
    pub end: NaiveDate,
    pub worked_out: bool,
}

/// Date every row: the plan is spread back from `delivery` over the working days as a new
/// project's is, then each date the person gave replaces the one worked out (a start alone keeps
/// the worked-out end unless that falls before it, and the other way round). `too_soon`: fewer
/// working days are left than the plan needs.
pub fn date_rows(
    rows: &[RowDates],
    today: NaiveDate,
    delivery: NaiveDate,
    cal: &Calendar<'_>,
) -> (Vec<Dated>, bool) {
    let items: Vec<(MilestoneKind, Option<i32>)> =
        rows.iter().map(|r| (r.kind, r.length_days)).collect();
    let (spread, too_soon) = crate::routes::projects::spread_plan(&items, today, delivery, cal);
    let dated = rows
        .iter()
        .zip(spread)
        .map(|(row, (start, end))| match (row.start, row.end) {
            (Some(s), Some(e)) => Dated {
                start: s,
                end: e,
                worked_out: false,
            },
            (Some(s), None) => Dated {
                start: s,
                end: end.max(s),
                worked_out: true,
            },
            (None, Some(e)) => Dated {
                start: start.min(e),
                end: e,
                worked_out: true,
            },
            (None, None) => Dated {
                start,
                end,
                worked_out: true,
            },
        })
        .collect();
    (dated, too_soon)
}

/// The person's own plan with a length for every milestone, when some have one (the template's) and
/// some do not (those they added): a new milestone takes about as long as the others do, and the
/// delivery a day. Otherwise one milestone added would share the time out equally and move every
/// other one, the final delivery into weeks of its own.
pub fn with_lengths(rows: &[RowDates]) -> Vec<RowDates> {
    let known: Vec<i32> = rows
        .iter()
        .filter(|r| r.kind != MilestoneKind::Delivery)
        .filter_map(|r| r.length_days.filter(|l| *l > 0))
        .collect();
    let Ok(n) = i32::try_from(known.len()) else {
        return rows.to_vec();
    };
    if n == 0 {
        return rows.to_vec();
    }
    let usual = ((known.iter().sum::<i32>() + n / 2) / n).max(1);
    rows.iter()
        .map(|r| RowDates {
            length_days: r.length_days.or(Some(if r.kind == MilestoneKind::Delivery {
                1
            } else {
                usual
            })),
            ..*r
        })
        .collect()
}

/// How many working days the plan needs up to its delivery: one per milestone, or the
/// template's lengths added up when every one is known (`domain::spread`'s own rule).
pub fn needed_days(rows: &[RowDates]) -> u64 {
    let upto = rows
        .iter()
        .position(|r| r.kind == MilestoneKind::Delivery)
        .map_or(rows.len(), |i| i + 1);
    let head = &rows[..upto];
    let known: Option<Vec<u64>> = head
        .iter()
        .map(|r| {
            r.length_days
                .and_then(|l| u64::try_from(l).ok())
                .filter(|l| *l > 0)
        })
        .collect();
    known.map_or(head.len() as u64, |k| {
        k.iter().sum::<u64>().max(head.len() as u64)
    })
}

/// Working days from `from` to `to`, both included (none when `to` is before `from`).
pub fn working_days(from: NaiveDate, to: NaiveDate, cal: &Calendar<'_>) -> u32 {
    if to < from {
        return 0;
    }
    from.iter_days()
        .take_while(|d| *d <= to)
        .filter(|d| cal.is_working(*d))
        .count() as u32
}

/// The first working day on which `needed` working days have passed since `today` (today
/// counted when it is one): the earliest delivery the plan fits. `None` when none comes within
/// two years.
pub fn earliest_delivery(needed: u64, today: NaiveDate, cal: &Calendar<'_>) -> Option<NaiveDate> {
    let mut count = 0_u64;
    let last = today + Duration::days(LOOK_AHEAD_DAYS);
    for d in today.iter_days().take_while(|d| *d <= last) {
        if cal.is_working(d) {
            count += 1;
            if count >= needed.max(1) {
                return Some(d);
            }
        }
    }
    None
}

/// The working day nearest before `day` and not before `today`; else the first one after it.
pub fn nearest_working_day(
    day: NaiveDate,
    today: NaiveDate,
    cal: &Calendar<'_>,
) -> Option<NaiveDate> {
    let mut d = day;
    while d > today {
        d = d.pred_opt()?;
        if cal.is_working(d) {
            return Some(d);
        }
    }
    day.iter_days()
        .skip(1)
        .take(LOOK_AHEAD_DAYS as usize)
        .find(|d| cal.is_working(*d))
}

/// On how many working days of `start..=end` someone has at least one of `bookings`
/// (`(from, to)` each).
pub fn busy_days(
    bookings: &[(NaiveDate, NaiveDate)],
    start: NaiveDate,
    end: NaiveDate,
    cal: &Calendar<'_>,
) -> u32 {
    // Only the days the bookings cover are walked, however long the milestone (a draft's dates
    // may span decades; the bookings are read for a bounded window).
    let (Some(first), Some(last)) = (
        bookings.iter().map(|(f, _)| *f).min(),
        bookings.iter().map(|(_, t)| *t).max(),
    ) else {
        return 0;
    };
    let (from, to) = (start.max(first), end.min(last));
    if to < from {
        return 0;
    }
    from.iter_days()
        .take_while(|d| *d <= to)
        .filter(|d| cal.is_working(*d) && bookings.iter().any(|(f, t)| f <= d && d <= t))
        .count() as u32
}

/// The first working day of `start..=end` on which someone has none of `bookings`: `None` when
/// they are booked on every one (or none comes within two years of `start`).
pub fn free_from(
    bookings: &[(NaiveDate, NaiveDate)],
    start: NaiveDate,
    end: NaiveDate,
    cal: &Calendar<'_>,
) -> Option<NaiveDate> {
    start
        .iter_days()
        .take_while(|d| *d <= end)
        .take(LOOK_AHEAD_DAYS as usize)
        .find(|d| cal.is_working(*d) && !bookings.iter().any(|(f, t)| f <= d && d <= t))
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Weekday;

    const WEEK: [Weekday; 5] = [
        Weekday::Mon,
        Weekday::Tue,
        Weekday::Wed,
        Weekday::Thu,
        Weekday::Fri,
    ];

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    fn row(kind: MilestoneKind, len: Option<i32>) -> RowDates {
        RowDates {
            kind,
            length_days: len,
            start: None,
            end: None,
        }
    }

    #[test]
    fn rows_are_spread_back_and_given_dates_win() {
        let holidays = [];
        let cal = Calendar {
            weekdays: &WEEK,
            holidays: &holidays,
        };
        // Tue 1 Dec 2026 to Fri 11 Dec: 9 working days.
        let mut rows = vec![
            row(MilestoneKind::Internal, Some(2)),
            row(MilestoneKind::Review, Some(2)),
            row(MilestoneKind::Delivery, Some(1)),
        ];
        rows[1].start = Some(d(2026, 12, 7));
        let (dated, too_soon) = date_rows(&rows, d(2026, 12, 1), d(2026, 12, 11), &cal);
        assert!(!too_soon);
        assert_eq!(dated[2].end, d(2026, 12, 11));
        assert!(dated[0].worked_out);
        assert_eq!(dated[1].start, d(2026, 12, 7));
        assert!(dated[1].end >= dated[1].start);
        rows[0].start = Some(d(2026, 12, 2));
        rows[0].end = Some(d(2026, 12, 3));
        let (dated, _) = date_rows(&rows, d(2026, 12, 1), d(2026, 12, 11), &cal);
        assert_eq!(
            dated[0],
            Dated {
                start: d(2026, 12, 2),
                end: d(2026, 12, 3),
                worked_out: false
            }
        );
    }

    #[test]
    fn a_milestone_added_to_a_templates_plan_takes_about_as_long_as_the_others() {
        use MilestoneKind::{Delivery, Internal, Review};
        let lengths = |rows: &[RowDates]| -> Vec<Option<i32>> {
            with_lengths(rows).iter().map(|r| r.length_days).collect()
        };
        let rows = [
            row(Internal, Some(8)),
            row(Internal, None),
            row(Review, Some(3)),
            row(Delivery, None),
        ];
        assert_eq!(lengths(&rows), [Some(8), Some(6), Some(3), Some(1)]);
        // Nobody gave any: the time is shared equally, as ever.
        let rows = [row(Internal, None), row(Delivery, Some(1))];
        assert_eq!(lengths(&rows), [None, Some(1)]);
    }

    #[test]
    fn too_few_days_suggest_the_first_date_that_fits() {
        let holidays = [d(2026, 12, 4)];
        let cal = Calendar {
            weekdays: &WEEK,
            holidays: &holidays,
        };
        let rows = vec![
            row(MilestoneKind::Internal, Some(5)),
            row(MilestoneKind::Review, Some(3)),
            row(MilestoneKind::Delivery, Some(1)),
        ];
        assert_eq!(needed_days(&rows), 9);
        let (_, too_soon) = date_rows(&rows, d(2026, 12, 1), d(2026, 12, 3), &cal);
        assert!(too_soon);
        // Tue 1, Wed 2, Thu 3, (Fri 4 holiday), Mon 7 .. Fri 11 = 8, Mon 14 = 9.
        assert_eq!(
            earliest_delivery(9, d(2026, 12, 1), &cal),
            Some(d(2026, 12, 14))
        );
        // Unknown lengths: one day per milestone.
        let rows = vec![
            row(MilestoneKind::Internal, None),
            row(MilestoneKind::Delivery, None),
        ];
        assert_eq!(needed_days(&rows), 2);
    }

    #[test]
    fn a_delivery_on_a_holiday_moves_to_the_working_day_before() {
        let holidays = [d(2026, 12, 4)];
        let cal = Calendar {
            weekdays: &WEEK,
            holidays: &holidays,
        };
        assert_eq!(
            nearest_working_day(d(2026, 12, 4), d(2026, 12, 1), &cal),
            Some(d(2026, 12, 3))
        );
        // Nothing before it from today: the next one.
        assert_eq!(
            nearest_working_day(d(2026, 12, 5), d(2026, 12, 5), &cal),
            Some(d(2026, 12, 7))
        );
        assert_eq!(working_days(d(2026, 12, 1), d(2026, 12, 7), &cal), 4);
    }

    #[test]
    fn busy_days_count_working_days_with_a_booking() {
        let holidays = [];
        let cal = Calendar {
            weekdays: &WEEK,
            holidays: &holidays,
        };
        let bookings = [(d(2026, 12, 3), d(2026, 12, 8))];
        // Thu 3, Fri 4, Mon 7, Tue 8 inside Tue 1..Wed 9.
        assert_eq!(
            busy_days(&bookings, d(2026, 12, 1), d(2026, 12, 9), &cal),
            4
        );
        assert_eq!(
            busy_days(&bookings, d(2026, 12, 9), d(2026, 12, 10), &cal),
            0
        );
        // A milestone over a century walks only the booked days.
        assert_eq!(
            busy_days(&bookings, d(2000, 1, 1), d(2100, 12, 31), &cal),
            4
        );
        assert_eq!(busy_days(&[], d(2000, 1, 1), d(2100, 12, 31), &cal), 0);
    }

    #[test]
    fn free_from_is_the_first_working_day_without_a_booking() {
        let holidays = [d(2026, 12, 9)];
        let cal = Calendar {
            weekdays: &WEEK,
            holidays: &holidays,
        };
        let bookings = [(d(2026, 12, 3), d(2026, 12, 8))];
        // Free on Tue 1 already.
        assert_eq!(
            free_from(&bookings, d(2026, 12, 1), d(2026, 12, 11), &cal),
            Some(d(2026, 12, 1))
        );
        // Booked Thu 3 to Tue 8, Wed 9 a holiday: free from Thu 10.
        assert_eq!(
            free_from(&bookings, d(2026, 12, 3), d(2026, 12, 11), &cal),
            Some(d(2026, 12, 10))
        );
        // Booked on every working day of it.
        assert_eq!(
            free_from(&bookings, d(2026, 12, 3), d(2026, 12, 9), &cal),
            None
        );
    }
}
