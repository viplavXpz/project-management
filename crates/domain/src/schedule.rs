//! Schedule rules (Plan 5): date spans, the read window, working-day counts and the overbooking
//! sweep. Pure: callers pass the calendar and the bookings, nothing here reads a clock or a
//! database. Every date is an IST calendar date and every span is inclusive at both ends.

use std::collections::{BTreeMap, BTreeSet};

use chrono::{Duration, NaiveDate, Weekday};

use crate::ids::{MilestoneId, TaskId, UserId};
use crate::planning::{MilestoneKind, WorkStatus, is_working_day};

/// The widest window `GET /api/schedule` answers, in days (inclusive).
pub const MAX_WINDOW_DAYS: i64 = 400;
/// The most bars (milestones + tasks) one window answers.
pub const MAX_BARS: usize = 20_000;

/// An inclusive run of calendar days; `start <= end` always holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Span {
    pub start: NaiveDate,
    pub end: NaiveDate,
}

impl Span {
    /// `None` when `end` is before `start`.
    pub fn new(start: NaiveDate, end: NaiveDate) -> Option<Span> {
        (start <= end).then_some(Span { start, end })
    }

    /// Whether the two spans share at least one day (touching ends overlap).
    pub fn overlaps(&self, o: &Span) -> bool {
        self.start <= o.end && o.start <= self.end
    }

    /// Whether `o` lies wholly inside this span.
    pub fn contains(&self, o: &Span) -> bool {
        self.start <= o.start && o.end <= self.end
    }

    /// Calendar days, both ends included.
    pub fn days(&self) -> i64 {
        (self.end - self.start).num_days() + 1
    }

    /// Both ends moved by `days` calendar days (negative is earlier).
    pub fn shifted(&self, days: i64) -> Span {
        Span {
            start: self.start + Duration::days(days),
            end: self.end + Duration::days(days),
        }
    }

    /// The days of both spans, or `None` when they do not overlap.
    pub fn intersection(&self, o: &Span) -> Option<Span> {
        Span::new(self.start.max(o.start), self.end.min(o.end))
    }
}

/// The window the schedule reads: `from <= to` (`bad_window`), at most [`MAX_WINDOW_DAYS`]
/// days (`window_too_large`).
pub fn check_window(from: NaiveDate, to: NaiveDate) -> Result<Span, &'static str> {
    let span = Span::new(from, to).ok_or("bad_window")?;
    if span.days() > MAX_WINDOW_DAYS {
        return Err("window_too_large");
    }
    Ok(span)
}

/// The studio calendar: working weekdays and holidays.
#[derive(Debug, Clone, Copy)]
pub struct Calendar<'a> {
    pub weekdays: &'a [Weekday],
    pub holidays: &'a [NaiveDate],
}

impl Calendar<'_> {
    /// Whether `d` is a working day ([`crate::planning::is_working_day`]).
    pub fn is_working(&self, d: NaiveDate) -> bool {
        is_working_day(d, self.weekdays, self.holidays)
    }

    /// Working days inside `s`, both ends included.
    pub fn working_days(&self, s: Span) -> u32 {
        s.start
            .iter_days()
            .take_while(|d| *d <= s.end)
            .filter(|d| self.is_working(*d))
            .count() as u32
    }

    /// The first working day in `s`, if any.
    fn first_working(&self, s: Span) -> Option<NaiveDate> {
        s.start
            .iter_days()
            .take_while(|d| *d <= s.end)
            .find(|d| self.is_working(*d))
    }

    /// The last working day in `s`, if any.
    fn last_working(&self, s: Span) -> Option<NaiveDate> {
        let mut d = s.end;
        loop {
            if self.is_working(d) {
                return Some(d);
            }
            if d <= s.start {
                return None;
            }
            d = d.pred_opt()?;
        }
    }
}

/// A milestone or a task, the two things drawn as bars.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ItemRef {
    Milestone(MilestoneId),
    Task(TaskId),
}

/// One person's assignment over a span: an open task assigned to them, or an open milestone
/// without tasks assigned to them whole.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Booking {
    pub person: UserId,
    pub item: ItemRef,
    pub span: Span,
}

/// What a bar is, for [`counts_as_booking`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BookingSource {
    /// A task (whatever its milestone's kind: a task is real working days).
    Task,
    /// A milestone without tasks, assigned whole.
    WholeMilestone(MilestoneKind),
}

/// Whether an assignment keeps its person busy (D8, owner answer 5): open work only; dates
/// from a template promise nothing (`dates_placeholder`, the milestone's flag for its tasks
/// too); and a client-review milestone assigned whole is mostly waiting on the client, so its
/// window never counts. A task inside a review milestone does count.
pub fn counts_as_booking(source: BookingSource, status: WorkStatus, dates_placeholder: bool) -> bool {
    status != WorkStatus::Done
        && !dates_placeholder
        && source != BookingSource::WholeMilestone(MilestoneKind::Review)
}

/// One person double-booked: two or more bookings on every working day of `span`. The span
/// starts and ends on working days and may include the non-working days between them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Overbooking {
    pub person: UserId,
    pub span: Span,
    /// The bookings on the double-booked days, sorted.
    pub items: Vec<ItemRef>,
}

/// Every double-booked interval (D8), sorted by person, then start. Consecutive double-booked
/// working days merge into one interval (non-working days between them do not split it).
/// A sweep per person: O(n log n) in the bookings plus the days they cover.
pub fn overbookings(bookings: &[Booking], cal: &Calendar) -> Vec<Overbooking> {
    let mut by_person: BTreeMap<UserId, Vec<&Booking>> = BTreeMap::new();
    for b in bookings {
        by_person.entry(b.person).or_default().push(b);
    }
    let mut out = Vec::new();
    for (person, list) in by_person {
        if list.len() < 2 {
            continue;
        }
        // Events: a booking starts on its start day and stops after its end day.
        let mut events: Vec<(NaiveDate, bool, ItemRef)> = Vec::with_capacity(list.len() * 2);
        for b in &list {
            events.push((b.span.start, true, b.item));
            events.push((b.span.end + Duration::days(1), false, b.item));
        }
        // On one day, stops before starts: a booking ending the day before another starts
        // never meets it.
        events.sort_by_key(|(day, starts, item)| (*day, *starts, *item));
        let mut active: BTreeMap<ItemRef, u32> = BTreeMap::new();
        let mut open: Option<(Span, BTreeSet<ItemRef>)> = None;
        let mut i = 0;
        while i < events.len() {
            let day = events[i].0;
            while i < events.len() && events[i].0 == day {
                let (_, starts, item) = events[i];
                if starts {
                    *active.entry(item).or_default() += 1;
                } else if let Some(n) = active.get_mut(&item) {
                    *n -= 1;
                    if *n == 0 {
                        active.remove(&item);
                    }
                }
                i += 1;
            }
            let count: u32 = active.values().sum();
            if count < 2 {
                continue;
            }
            // The segment [day, next event day) has the same bookings throughout.
            let Some(next) = events.get(i).map(|e| e.0) else {
                continue;
            };
            let segment = Span {
                start: day,
                end: next - Duration::days(1),
            };
            let (Some(first), Some(last)) = (cal.first_working(segment), cal.last_working(segment))
            else {
                continue;
            };
            let joins = match &open {
                // Joins the open interval when no working day lies between them.
                Some((span, _)) => cal
                    .first_working(Span {
                        start: span.end + Duration::days(1),
                        end: first,
                    })
                    .is_some_and(|d| d == first),
                None => false,
            };
            if joins {
                if let Some((span, items)) = open.as_mut() {
                    span.end = last;
                    items.extend(active.keys().copied());
                }
            } else {
                if let Some((span, items)) = open.take() {
                    out.push(Overbooking {
                        person,
                        span,
                        items: items.into_iter().collect(),
                    });
                }
                open = Some((
                    Span {
                        start: first,
                        end: last,
                    },
                    active.keys().copied().collect(),
                ));
            }
        }
        if let Some((span, items)) = open {
            out.push(Overbooking {
                person,
                span,
                items: items.into_iter().collect(),
            });
        }
    }
    out
}

/// [`overbookings`] seen through a window: each interval cut to `window` and trimmed to its
/// working days (every working day inside an interval is double-booked), dropped when none is
/// left. Bars crossing the window's edges must be in `bookings` whole, so the cut is exact.
pub fn overbookings_within(bookings: &[Booking], cal: &Calendar, window: Span) -> Vec<Overbooking> {
    overbookings(bookings, cal)
        .into_iter()
        .filter_map(|o| {
            let cut = o.span.intersection(&window)?;
            let span = Span::new(cal.first_working(cut)?, cal.last_working(cut)?)?;
            Some(Overbooking { span, ..o })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    fn d(month: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, month, day).expect("valid date")
    }

    fn span(a: NaiveDate, b: NaiveDate) -> Span {
        Span::new(a, b).expect("ordered")
    }

    const MON_FRI: [Weekday; 5] = [
        Weekday::Mon,
        Weekday::Tue,
        Weekday::Wed,
        Weekday::Thu,
        Weekday::Fri,
    ];

    fn cal<'a>(holidays: &'a [NaiveDate]) -> Calendar<'a> {
        Calendar {
            weekdays: &MON_FRI,
            holidays,
        }
    }

    fn task(n: u128) -> ItemRef {
        ItemRef::Task(TaskId(Uuid::from_u128(n)))
    }

    fn ms(n: u128) -> ItemRef {
        ItemRef::Milestone(MilestoneId(Uuid::from_u128(n)))
    }

    fn person(n: u128) -> UserId {
        UserId(Uuid::from_u128(1000 + n))
    }

    fn book(p: UserId, item: ItemRef, a: NaiveDate, b: NaiveDate) -> Booking {
        Booking {
            person: p,
            item,
            span: span(a, b),
        }
    }

    #[test]
    fn window_rules() {
        // One day (from == to) is the smallest window.
        assert_eq!(check_window(d(12, 1), d(12, 1)).map(|s| s.days()), Ok(1));
        // Reversed: zero days or fewer.
        assert_eq!(check_window(d(12, 2), d(12, 1)), Err("bad_window"));
        let from = d(1, 1);
        assert!(check_window(from, from + Duration::days(399)).is_ok(), "400 days");
        assert_eq!(
            check_window(from, from + Duration::days(400)),
            Err("window_too_large"),
            "401 days"
        );
    }

    #[test]
    fn span_shift_and_contains() {
        let s = span(d(12, 1), d(12, 5));
        assert_eq!(s.days(), 5);
        assert_eq!(s.shifted(3), span(d(12, 4), d(12, 8)));
        assert_eq!(s.shifted(-1), span(d(11, 30), d(12, 4)));
        assert!(s.contains(&span(d(12, 2), d(12, 5))));
        assert!(!s.contains(&span(d(12, 2), d(12, 6))));
        assert!(s.overlaps(&span(d(12, 5), d(12, 9))), "touching ends overlap");
        assert!(!s.overlaps(&span(d(12, 6), d(12, 9))));
        assert_eq!(Span::new(d(12, 2), d(12, 1)), None);
    }

    #[test]
    fn working_days_count_holidays_and_weekdays() {
        // Mon 30 Nov .. Sun 6 Dec 2026: five weekdays, one of them a holiday.
        let week = span(d(11, 30), d(12, 6));
        assert_eq!(cal(&[]).working_days(week), 5);
        let holidays = [d(12, 2)];
        assert_eq!(cal(&holidays).working_days(week), 4);
        assert!(!cal(&holidays).is_working(d(12, 2)));
        assert!(!cal(&[]).is_working(d(12, 5)), "Saturday");
        assert_eq!(cal(&[]).working_days(span(d(12, 5), d(12, 6))), 0);
    }

    #[test]
    fn counts_as_booking_rules() {
        use BookingSource::*;
        use MilestoneKind::*;
        use WorkStatus::*;
        assert!(counts_as_booking(Task, NotStarted, false));
        assert!(counts_as_booking(Task, InProgress, false));
        assert!(!counts_as_booking(Task, Done, false), "done work is not busy");
        assert!(!counts_as_booking(Task, NotStarted, true), "placeholder dates");
        assert!(counts_as_booking(WholeMilestone(Internal), InProgress, false));
        assert!(counts_as_booking(WholeMilestone(Delivery), NotStarted, false));
        assert!(
            !counts_as_booking(WholeMilestone(Review), InProgress, false),
            "a client-review window is not the artist being busy"
        );
        assert!(!counts_as_booking(WholeMilestone(Internal), Done, false));
        assert!(!counts_as_booking(WholeMilestone(Internal), NotStarted, true));
    }

    #[test]
    fn overbooking_table() {
        let c = cal(&[]);
        let a = person(1);
        let b = person(2);

        // Two bookings sharing only a Sunday: nothing (6 Dec 2026 is a Sunday).
        let only_sunday = [
            book(a, task(1), d(12, 2), d(12, 6)),
            book(a, task(2), d(12, 6), d(12, 9)),
        ];
        assert_eq!(overbookings(&only_sunday, &c), vec![]);

        // Fri 4 Dec .. Mon 7 Dec twice: one interval Fri-Mon across the weekend.
        let over_weekend = [
            book(a, task(1), d(12, 4), d(12, 7)),
            book(a, task(2), d(12, 4), d(12, 7)),
        ];
        assert_eq!(
            overbookings(&over_weekend, &c),
            vec![Overbooking {
                person: a,
                span: span(d(12, 4), d(12, 7)),
                items: vec![task(1), task(2)],
            }]
        );

        // Fri double-booked and Mon double-booked by other pairs still merge (no working day
        // between them that is free).
        let pairs = [
            book(a, task(1), d(12, 4), d(12, 4)),
            book(a, task(2), d(12, 4), d(12, 4)),
            book(a, task(3), d(12, 7), d(12, 7)),
            book(a, task(4), d(12, 7), d(12, 7)),
        ];
        let got = overbookings(&pairs, &c);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].span, span(d(12, 4), d(12, 7)));
        assert_eq!(got[0].items, vec![task(1), task(2), task(3), task(4)]);

        // A free working day between two double-booked days splits them.
        let split = [
            book(a, task(1), d(12, 1), d(12, 3)),
            book(a, task(2), d(12, 1), d(12, 1)),
            book(a, task(3), d(12, 3), d(12, 3)),
        ];
        let got = overbookings(&split, &c);
        assert_eq!(
            got.iter().map(|o| o.span).collect::<Vec<_>>(),
            vec![span(d(12, 1), d(12, 1)), span(d(12, 3), d(12, 3))]
        );
        assert_eq!(got[0].items, vec![task(1), task(2)]);
        assert_eq!(got[1].items, vec![task(1), task(3)]);

        // Three-way: one interval over the union of the double-booked days.
        let three = [
            book(a, task(1), d(12, 1), d(12, 4)),
            book(a, task(2), d(12, 2), d(12, 3)),
            book(a, task(3), d(12, 3), d(12, 8)),
        ];
        let got = overbookings(&three, &c);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].span, span(d(12, 2), d(12, 4)));
        assert_eq!(got[0].items, vec![task(1), task(2), task(3)]);

        // Touching: one ends the day the other starts.
        let touching = [
            book(a, task(1), d(12, 1), d(12, 3)),
            book(a, task(2), d(12, 3), d(12, 4)),
        ];
        assert_eq!(overbookings(&touching, &c)[0].span, span(d(12, 3), d(12, 3)));

        // Back to back (end, then start the next day): nothing.
        let back_to_back = [
            book(a, task(1), d(12, 1), d(12, 2)),
            book(a, task(2), d(12, 3), d(12, 4)),
        ];
        assert_eq!(overbookings(&back_to_back, &c), vec![]);

        // Done and placeholder work never becomes a booking (the caller filters with
        // counts_as_booking); what is left of the pair overlaps nothing.
        let candidates = [
            (task(1), WorkStatus::Done, false),
            (task(2), WorkStatus::NotStarted, true),
            (task(3), WorkStatus::InProgress, false),
        ];
        let bookings: Vec<Booking> = candidates
            .iter()
            .filter(|(_, st, ph)| counts_as_booking(BookingSource::Task, *st, *ph))
            .map(|(item, _, _)| book(a, *item, d(12, 1), d(12, 4)))
            .collect();
        assert_eq!(bookings.len(), 1);
        assert_eq!(overbookings(&bookings, &c), vec![]);

        // One milestone with two assignees (a booking each), each assignee's own task.
        let shared = [
            book(a, ms(10), d(12, 1), d(12, 4)),
            book(b, ms(10), d(12, 1), d(12, 4)),
            book(a, task(5), d(12, 4), d(12, 8)),
            book(b, task(6), d(12, 8), d(12, 9)),
        ];
        let got = overbookings(&shared, &c);
        assert_eq!(
            got,
            vec![Overbooking {
                person: a,
                span: span(d(12, 4), d(12, 4)),
                items: vec![ms(10), task(5)],
            }],
            "b's task starts after the milestone ends"
        );

        // A holiday inside an interval neither splits it nor starts or ends it.
        let holidays = [d(12, 1), d(12, 3)];
        let around_holidays = [
            book(a, task(1), d(12, 1), d(12, 3)),
            book(a, task(2), d(12, 1), d(12, 3)),
        ];
        assert_eq!(
            overbookings(&around_holidays, &cal(&holidays))[0].span,
            span(d(12, 2), d(12, 2))
        );
        let gap = [
            book(a, task(1), d(12, 2), d(12, 4)),
            book(a, task(2), d(12, 2), d(12, 4)),
        ];
        assert_eq!(
            overbookings(&gap, &cal(&[d(12, 3)]))[0].span,
            span(d(12, 2), d(12, 4)),
            "a holiday between two double-booked days is spanned"
        );

        // Sorted by person, then start.
        let mut mixed = vec![
            book(b, task(7), d(12, 1), d(12, 1)),
            book(b, task(8), d(12, 1), d(12, 1)),
        ];
        mixed.extend(split);
        let got = overbookings(&mixed, &c);
        assert_eq!(
            got.iter().map(|o| (o.person, o.span.start)).collect::<Vec<_>>(),
            vec![(a, d(12, 1)), (a, d(12, 3)), (b, d(12, 1))]
        );
    }

    #[test]
    fn overbooking_at_window_edges() {
        let c = cal(&[]);
        let a = person(1);
        // Both bars cross the window's start; the window is Thu 3 .. Tue 8 Dec.
        let window = span(d(12, 3), d(12, 8));
        let edges = [
            book(a, task(1), d(11, 23), d(12, 4)),
            book(a, task(2), d(11, 30), d(12, 10)),
        ];
        assert_eq!(
            overbookings(&edges, &c)[0].span,
            span(d(11, 30), d(12, 4)),
            "the whole bars"
        );
        let got = overbookings_within(&edges, &c, window);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].span, span(d(12, 3), d(12, 4)));
        assert_eq!(got[0].items, vec![task(1), task(2)]);

        // An interval cut to the window's weekend only is dropped: Sat 5 .. Sun 6 Dec.
        let weekend = span(d(12, 5), d(12, 6));
        assert_eq!(overbookings_within(&edges, &c, weekend), vec![]);

        // An interval crossing the window's end starts and ends on working days inside it.
        let late = [
            book(a, task(3), d(12, 7), d(12, 20)),
            book(a, task(4), d(12, 7), d(12, 20)),
        ];
        let got = overbookings_within(&late, &c, span(d(12, 1), d(12, 13)));
        assert_eq!(got[0].span, span(d(12, 7), d(12, 11)), "Sun 13 trimmed to Fri 11");
    }
}
