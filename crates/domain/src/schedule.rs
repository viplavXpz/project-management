//! Schedule rules (Plan 5): date spans, the read window, working-day counts and the overbooking
//! sweep. Pure: callers pass the calendar and the bookings, nothing here reads a clock or a
//! database. Every date is an IST calendar date and every span is inclusive at both ends.

use std::collections::{BTreeMap, BTreeSet};

use chrono::{Duration, NaiveDate, Weekday};

use crate::ids::{MilestoneId, TaskId, UserId};
use crate::planning::{
    EditEffect, MilestoneFacts, MilestoneKind, PlanStatus, WorkStatus, is_working_day,
    milestone_edit_effect,
};

/// The widest window `GET /api/schedule` answers, in days (inclusive).
pub const MAX_WINDOW_DAYS: i64 = 400;
/// The most bars (milestones + tasks) one window answers.
pub const MAX_BARS: usize = 8_000;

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
pub fn counts_as_booking(
    source: BookingSource,
    status: WorkStatus,
    dates_placeholder: bool,
) -> bool {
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

/// What a change warns about for one booking it made (D8, gate C-7): `person`'s double-booked
/// days of `item` (booked over `span`), each interval cut to the item's own span and trimmed to
/// working days, with the other bookings active on a working day of it (sorted). Never the
/// whole merged interval, nor bookings that only meet it on days off.
pub fn double_booked_with(
    bookings: &[Booking],
    cal: &Calendar,
    person: UserId,
    item: ItemRef,
    span: Span,
) -> Vec<(Span, Vec<ItemRef>)> {
    overbookings_within(bookings, cal, span)
        .into_iter()
        .filter(|o| o.person == person && o.items.contains(&item))
        .filter_map(|o| {
            let with: BTreeSet<ItemRef> = bookings
                .iter()
                .filter(|b| b.person == person && b.item != item)
                .filter(|b| {
                    b.span
                        .intersection(&o.span)
                        .is_some_and(|s| cal.working_days(s) > 0)
                })
                .map(|b| b.item)
                .collect();
            (!with.is_empty()).then(|| (o.span, with.into_iter().collect()))
        })
        .collect()
}

// --- Changing the schedule (Plan 5 S2, D3-D5) -----------------------------------------------

/// What the person must accept before a change is written (D4). The web asks, then re-sends
/// the change with the consents in `accept`; nothing is written until then.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize, utoipa::ToSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Consent {
    /// A client-facing milestone of a Sent plan changes: the sent plan goes back to Draft and
    /// must be sent again.
    WithdrawsSentPlan,
    /// A task moved outside its milestone stretches the milestone to cover it.
    ExtendsMilestone,
    /// Taking the work off someone removes their last assignment on the project, which ends
    /// their access to it (gate QA-2): asked, naming the person, before anything is written.
    RemovesAccess,
}

/// A change that would take a milestone's end past its agreed client date (D5). Never written:
/// the studio asks the client, or records that the client agreed (S3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Crossing {
    pub milestone: MilestoneId,
    pub agreed: NaiveDate,
    /// The end the change wanted.
    pub wanted: NaiveDate,
}

/// What a dates change does, decided before anything is written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DatePlan {
    /// The milestone's new span, when it changes (directly, or grown by a task).
    pub milestone_span: Option<Span>,
    /// The task's new span (task changes).
    pub task_span: Option<Span>,
    /// A milestone shift moves its tasks by this many days (0 otherwise).
    pub shift_tasks_by: i64,
    /// What the milestone's change does to the plan (`Free` for internal milestones).
    pub effect: EditEffect,
    /// Consents to be given before the change is written.
    pub needs: Vec<Consent>,
    /// Set when the change would pass the milestone's agreed date; then nothing else is set.
    pub crossing: Option<Crossing>,
}

impl DatePlan {
    fn crossing(c: Crossing) -> DatePlan {
        DatePlan {
            milestone_span: None,
            task_span: None,
            shift_tasks_by: 0,
            effect: EditEffect::Free,
            needs: Vec::new(),
            crossing: Some(c),
        }
    }
}

/// Whether finished work may be dragged: it never is (D2, owner answer 4); it stays editable on
/// the project page.
pub fn draggable(status: WorkStatus) -> bool {
    status != WorkStatus::Done
}

/// The plan effect, or the crossing, of giving a milestone the span `to`. `Err` is the API code
/// of a refusal; `Ok(Err(crossing))` is a change that passes the agreed date.
fn milestone_effect(
    plan: PlanStatus,
    m: &MilestoneFacts,
    id: MilestoneId,
    to: Span,
) -> Result<Result<EditEffect, Crossing>, &'static str> {
    let after = MilestoneFacts {
        planned_start: to.start,
        planned_end: to.end,
        dates_placeholder: false,
        ..*m
    };
    match milestone_edit_effect(plan, m, &after) {
        EditEffect::Refused("beyond_agreed_date") => Ok(Err(Crossing {
            milestone: id,
            agreed: m.agreed_date.unwrap_or(to.end),
            wanted: to.end,
        })),
        EditEffect::Refused(code) => Err(code),
        effect => Ok(Ok(effect)),
    }
}

fn needs_of(effect: EditEffect, extends: bool) -> Vec<Consent> {
    let mut needs = Vec::new();
    if effect == EditEffect::WithdrawsSentPlan {
        needs.push(Consent::WithdrawsSentPlan);
    }
    if extends {
        needs.push(Consent::ExtendsMilestone);
    }
    needs
}

/// Plan giving a milestone the span `to` (D3). Keeping the length is a shift: its tasks move by
/// the same number of days, finished ones included. Any other change is a resize: no task may
/// end up outside (`tasks_outside_milestone`). Refusals: `done_read_only`, `bad_dates`,
/// `tasks_outside_milestone`, and whatever `planning::milestone_edit_effect` refuses.
pub fn plan_milestone_dates(
    plan: PlanStatus,
    m: &MilestoneFacts,
    id: MilestoneId,
    tasks: &[Span],
    to: Span,
) -> Result<DatePlan, &'static str> {
    if !draggable(m.status) {
        return Err("done_read_only");
    }
    let from = Span::new(m.planned_start, m.planned_end).ok_or("bad_dates")?;
    let shift = if to.days() == from.days() {
        (to.start - from.start).num_days()
    } else {
        0
    };
    if shift == 0 && !tasks.iter().all(|t| to.contains(t)) {
        return Err("tasks_outside_milestone");
    }
    let effect = match milestone_effect(plan, m, id, to)? {
        Ok(effect) => effect,
        Err(crossing) => return Ok(DatePlan::crossing(crossing)),
    };
    Ok(DatePlan {
        milestone_span: Some(to),
        task_span: None,
        shift_tasks_by: shift,
        effect,
        needs: needs_of(effect, false),
        crossing: None,
    })
}

/// Plan giving a task the span `to` inside (or beyond) its milestone `parent` (D3). A task
/// outside the milestone grows the milestone to cover it, with the consent
/// [`Consent::ExtendsMilestone`]; the growth follows the milestone's own rules (a sent plan,
/// the agreed date). Refusals: `done_read_only` and the planning refusals. `_siblings` are the
/// other tasks of the milestone: growing never strands them, so they are not consulted.
pub fn plan_task_dates(
    plan: PlanStatus,
    parent: &MilestoneFacts,
    parent_id: MilestoneId,
    _siblings: &[Span],
    task_status: WorkStatus,
    to: Span,
) -> Result<DatePlan, &'static str> {
    if !draggable(task_status) {
        return Err("done_read_only");
    }
    let from = Span::new(parent.planned_start, parent.planned_end).ok_or("bad_dates")?;
    if from.contains(&to) {
        return Ok(DatePlan {
            milestone_span: None,
            task_span: Some(to),
            shift_tasks_by: 0,
            effect: EditEffect::Free,
            needs: Vec::new(),
            crossing: None,
        });
    }
    if !draggable(parent.status) {
        return Err("done_read_only");
    }
    let grown = Span {
        start: from.start.min(to.start),
        end: from.end.max(to.end),
    };
    let effect = match milestone_effect(plan, parent, parent_id, grown)? {
        Ok(effect) => effect,
        Err(crossing) => return Ok(DatePlan::crossing(crossing)),
    };
    Ok(DatePlan {
        milestone_span: Some(grown),
        task_span: Some(to),
        shift_tasks_by: 0,
        effect,
        needs: needs_of(effect, true),
        crossing: None,
    })
}

// --- Crossing agreed dates (Plan 5 S3, D5, owner answer 3) ----------------------------------

/// The milestone as it stands once the client agreed `wanted` as its date. Recording the
/// client's agreement from the schedule plans the **whole** change again against it (the
/// shift, the tasks, the consents, the plan effect): it must pass fully, or nothing is written.
pub fn as_agreed(m: &MilestoneFacts, wanted: NaiveDate) -> MilestoneFacts {
    MilestoneFacts {
        agreed_date: Some(wanted),
        ..*m
    }
}

/// After the client approves moving a milestone's date from `from` to a later date (owner
/// answer 3): the bar extends by itself, its planned end moving out to the new client date
/// (`m` is the milestone with that date already agreed). The start stays, so its tasks stay
/// inside. `None` when there is nothing to extend: an earlier date, an end already there,
/// finished work, no agreed date, or an edit the plan would not take freely (a plan waiting on
/// the client is never changed under it).
pub fn extension_after_approval(
    plan: PlanStatus,
    m: &MilestoneFacts,
    from: NaiveDate,
) -> Option<(Span, EditEffect)> {
    let agreed = m.agreed_date?;
    if !draggable(m.status) || agreed <= from || m.planned_end >= agreed {
        return None;
    }
    let to = Span::new(m.planned_start, agreed)?;
    let after = MilestoneFacts {
        planned_end: agreed,
        dates_placeholder: false,
        ..*m
    };
    match milestone_edit_effect(plan, m, &after) {
        EditEffect::Free => Some((to, EditEffect::Free)),
        _ => None,
    }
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
        assert_eq!(MAX_BARS, 8_000, "gate S-5: about 2 MB of JSON at most");
        // One day (from == to) is the smallest window.
        assert_eq!(check_window(d(12, 1), d(12, 1)).map(|s| s.days()), Ok(1));
        // Reversed: zero days or fewer.
        assert_eq!(check_window(d(12, 2), d(12, 1)), Err("bad_window"));
        let from = d(1, 1);
        assert!(
            check_window(from, from + Duration::days(399)).is_ok(),
            "400 days"
        );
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
        assert!(
            s.overlaps(&span(d(12, 5), d(12, 9))),
            "touching ends overlap"
        );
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
        assert!(
            !counts_as_booking(Task, Done, false),
            "done work is not busy"
        );
        assert!(
            !counts_as_booking(Task, NotStarted, true),
            "placeholder dates"
        );
        assert!(counts_as_booking(
            WholeMilestone(Internal),
            InProgress,
            false
        ));
        assert!(counts_as_booking(
            WholeMilestone(Delivery),
            NotStarted,
            false
        ));
        assert!(
            !counts_as_booking(WholeMilestone(Review), InProgress, false),
            "a client-review window is not the artist being busy"
        );
        assert!(!counts_as_booking(WholeMilestone(Internal), Done, false));
        assert!(!counts_as_booking(
            WholeMilestone(Internal),
            NotStarted,
            true
        ));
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
        assert_eq!(
            overbookings(&touching, &c)[0].span,
            span(d(12, 3), d(12, 3))
        );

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
            got.iter()
                .map(|o| (o.person, o.span.start))
                .collect::<Vec<_>>(),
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
        assert_eq!(
            got[0].span,
            span(d(12, 7), d(12, 11)),
            "Sun 13 trimmed to Fri 11"
        );
    }

    #[test]
    fn double_booked_cut_to_the_moved_item() {
        let c = cal(&[]);
        let a = person(1);
        // A long booking Tue 1 .. Fri 11 Dec; an early one 1-2 Dec; the moved item 9-10 Dec,
        // and a weekend-only booking Sat 5 .. Sun 6 Dec that never meets the moved item.
        let bookings = [
            book(a, task(1), d(12, 1), d(12, 11)),
            book(a, task(2), d(12, 1), d(12, 2)),
            book(a, task(3), d(12, 9), d(12, 10)),
            book(a, task(4), d(12, 5), d(12, 6)),
            book(person(2), task(5), d(12, 9), d(12, 10)),
        ];
        let got = double_booked_with(&bookings, &c, a, task(3), span(d(12, 9), d(12, 10)));
        assert_eq!(got, vec![(span(d(12, 9), d(12, 10)), vec![task(1)])]);
        // The long one sees its double-booked days inside its own span only, with whoever is
        // active on them; the weekend-only booking is never named.
        let got = double_booked_with(&bookings, &c, a, task(1), span(d(12, 1), d(12, 11)));
        assert_eq!(
            got,
            vec![
                (span(d(12, 1), d(12, 2)), vec![task(2)]),
                (span(d(12, 9), d(12, 10)), vec![task(3)]),
            ]
        );
        // Nobody else on those days: nothing.
        assert_eq!(
            double_booked_with(&bookings, &c, person(2), task(5), span(d(12, 9), d(12, 10))),
            vec![]
        );
    }

    // --- S2: the change rules --------------------------------------------------------------

    fn facts(
        kind: MilestoneKind,
        a: NaiveDate,
        b: NaiveDate,
        agreed: Option<NaiveDate>,
    ) -> MilestoneFacts {
        MilestoneFacts {
            position: 0,
            kind,
            status: WorkStatus::NotStarted,
            planned_start: a,
            planned_end: b,
            agreed_date: agreed,
            dates_placeholder: false,
        }
    }

    fn mid() -> MilestoneId {
        MilestoneId(Uuid::from_u128(77))
    }

    #[test]
    fn shift_moves_tasks_with_the_milestone() {
        let m = facts(MilestoneKind::Internal, d(12, 1), d(12, 5), None);
        let tasks = [span(d(12, 1), d(12, 2)), span(d(12, 4), d(12, 5))];
        let plan = plan_milestone_dates(
            PlanStatus::Draft,
            &m,
            mid(),
            &tasks,
            span(d(12, 8), d(12, 12)),
        )
        .unwrap();
        assert_eq!(plan.milestone_span, Some(span(d(12, 8), d(12, 12))));
        assert_eq!(plan.shift_tasks_by, 7);
        assert_eq!(plan.task_span, None);
        assert_eq!(plan.needs, vec![]);
        assert_eq!(plan.crossing, None);
        // Earlier is a shift too.
        let plan = plan_milestone_dates(
            PlanStatus::Draft,
            &m,
            mid(),
            &tasks,
            span(d(11, 24), d(11, 28)),
        )
        .unwrap();
        assert_eq!(plan.shift_tasks_by, -7);
        // A milestone without tasks shifts all the same.
        let plan =
            plan_milestone_dates(PlanStatus::Draft, &m, mid(), &[], span(d(12, 2), d(12, 6)))
                .unwrap();
        assert_eq!(plan.shift_tasks_by, 1);
    }

    #[test]
    fn resize_cannot_strand_tasks() {
        let m = facts(MilestoneKind::Internal, d(12, 1), d(12, 5), None);
        let tasks = [span(d(12, 1), d(12, 2)), span(d(12, 4), d(12, 5))];
        // The start pulled over the first task, the end over the second.
        for to in [span(d(12, 2), d(12, 5)), span(d(12, 1), d(12, 4))] {
            assert_eq!(
                plan_milestone_dates(PlanStatus::Draft, &m, mid(), &tasks, to),
                Err("tasks_outside_milestone"),
                "{to:?}"
            );
        }
        // Stretching, or tightening to exactly the tasks, is fine and moves no task.
        let wider = plan_milestone_dates(
            PlanStatus::Draft,
            &m,
            mid(),
            &tasks,
            span(d(11, 28), d(12, 9)),
        )
        .unwrap();
        assert_eq!(wider.shift_tasks_by, 0);
        assert_eq!(wider.milestone_span, Some(span(d(11, 28), d(12, 9))));
        assert!(
            plan_milestone_dates(
                PlanStatus::Draft,
                &m,
                mid(),
                &tasks,
                span(d(12, 1), d(12, 5))
            )
            .is_ok()
        );
    }

    #[test]
    fn task_outside_grows_the_milestone_with_consent() {
        let m = facts(MilestoneKind::Internal, d(12, 1), d(12, 10), None);
        let siblings = [span(d(12, 1), d(12, 3))];
        let st = WorkStatus::NotStarted;
        let inside = plan_task_dates(
            PlanStatus::Draft,
            &m,
            mid(),
            &siblings,
            st,
            span(d(12, 4), d(12, 9)),
        )
        .unwrap();
        assert_eq!(inside.task_span, Some(span(d(12, 4), d(12, 9))));
        assert_eq!(inside.milestone_span, None);
        assert_eq!(inside.needs, vec![]);
        // Past the end: the milestone's end follows, with the consent.
        let past = plan_task_dates(
            PlanStatus::Draft,
            &m,
            mid(),
            &siblings,
            st,
            span(d(12, 8), d(12, 14)),
        )
        .unwrap();
        assert_eq!(past.task_span, Some(span(d(12, 8), d(12, 14))));
        assert_eq!(past.milestone_span, Some(span(d(12, 1), d(12, 14))));
        assert_eq!(past.needs, vec![Consent::ExtendsMilestone]);
        assert_eq!(past.crossing, None);
        // Before the start grows the start.
        let before = plan_task_dates(
            PlanStatus::Draft,
            &m,
            mid(),
            &siblings,
            st,
            span(d(11, 27), d(12, 2)),
        )
        .unwrap();
        assert_eq!(before.milestone_span, Some(span(d(11, 27), d(12, 10))));
        assert_eq!(before.needs, vec![Consent::ExtendsMilestone]);
    }

    #[test]
    fn grow_that_crosses_is_a_crossing() {
        let m = facts(MilestoneKind::Review, d(12, 1), d(12, 8), Some(d(12, 10)));
        let st = WorkStatus::NotStarted;
        let plan = plan_task_dates(
            PlanStatus::Confirmed,
            &m,
            mid(),
            &[],
            st,
            span(d(12, 5), d(12, 12)),
        )
        .unwrap();
        assert_eq!(
            plan.crossing,
            Some(Crossing {
                milestone: mid(),
                agreed: d(12, 10),
                wanted: d(12, 12)
            })
        );
        assert_eq!(
            (plan.task_span, plan.milestone_span, plan.shift_tasks_by),
            (None, None, 0)
        );
        assert_eq!(
            plan.needs,
            vec![],
            "nothing to consent to until the crossing is settled"
        );
        // Growing up to the agreed date itself is not a crossing.
        let ok = plan_task_dates(
            PlanStatus::Confirmed,
            &m,
            mid(),
            &[],
            st,
            span(d(12, 5), d(12, 10)),
        )
        .unwrap();
        assert_eq!(ok.crossing, None);
        assert_eq!(ok.milestone_span, Some(span(d(12, 1), d(12, 10))));
    }

    #[test]
    fn client_facing_on_sent_plan_needs_consent() {
        let st = WorkStatus::NotStarted;
        let review = facts(MilestoneKind::Review, d(12, 1), d(12, 5), None);
        let plan = plan_milestone_dates(
            PlanStatus::Sent,
            &review,
            mid(),
            &[],
            span(d(12, 2), d(12, 6)),
        )
        .unwrap();
        assert_eq!(plan.needs, vec![Consent::WithdrawsSentPlan]);
        assert_eq!(plan.effect, EditEffect::WithdrawsSentPlan);
        let internal = facts(MilestoneKind::Internal, d(12, 1), d(12, 5), None);
        let free = plan_milestone_dates(
            PlanStatus::Sent,
            &internal,
            mid(),
            &[],
            span(d(12, 2), d(12, 6)),
        )
        .unwrap();
        assert_eq!(free.needs, vec![]);
        assert_eq!(free.effect, EditEffect::Free);
        // A task grown out of a client-facing milestone on a sent plan needs both.
        let grown = plan_task_dates(
            PlanStatus::Sent,
            &review,
            mid(),
            &[],
            st,
            span(d(12, 3), d(12, 9)),
        )
        .unwrap();
        assert_eq!(
            grown.needs,
            vec![Consent::WithdrawsSentPlan, Consent::ExtendsMilestone]
        );
        // A task inside its milestone never touches the plan.
        let inside = plan_task_dates(
            PlanStatus::Sent,
            &review,
            mid(),
            &[],
            st,
            span(d(12, 2), d(12, 4)),
        )
        .unwrap();
        assert_eq!((inside.needs, inside.effect), (vec![], EditEffect::Free));
    }

    #[test]
    fn confirmed_plan_inside_agreed_is_free() {
        let m = facts(MilestoneKind::Review, d(12, 1), d(12, 8), Some(d(12, 12)));
        let plan = plan_milestone_dates(
            PlanStatus::Confirmed,
            &m,
            mid(),
            &[],
            span(d(12, 4), d(12, 12)),
        )
        .unwrap();
        assert_eq!(plan.needs, vec![]);
        assert_eq!(plan.effect, EditEffect::Free);
        assert_eq!(plan.crossing, None);
    }

    #[test]
    fn earlier_is_always_free() {
        let m = facts(
            MilestoneKind::Delivery,
            d(12, 5),
            d(12, 12),
            Some(d(12, 12)),
        );
        for to in [
            span(d(12, 1), d(12, 8)),
            span(d(12, 5), d(12, 9)),
            span(d(12, 2), d(12, 12)),
        ] {
            let plan = plan_milestone_dates(PlanStatus::Confirmed, &m, mid(), &[], to).unwrap();
            assert_eq!(
                (plan.needs.is_empty(), plan.crossing),
                (true, None),
                "{to:?}"
            );
            assert_eq!(plan.effect, EditEffect::Free);
        }
    }

    #[test]
    fn done_is_read_only() {
        assert!(draggable(WorkStatus::NotStarted));
        assert!(draggable(WorkStatus::InProgress));
        assert!(!draggable(WorkStatus::Done));
        let mut m = facts(MilestoneKind::Internal, d(12, 1), d(12, 5), None);
        m.status = WorkStatus::Done;
        assert_eq!(
            plan_milestone_dates(PlanStatus::Draft, &m, mid(), &[], span(d(12, 2), d(12, 6))),
            Err("done_read_only")
        );
        let open = facts(MilestoneKind::Internal, d(12, 1), d(12, 5), None);
        assert_eq!(
            plan_task_dates(
                PlanStatus::Draft,
                &open,
                mid(),
                &[],
                WorkStatus::Done,
                span(d(12, 2), d(12, 3))
            ),
            Err("done_read_only")
        );
    }

    #[test]
    fn cannot_cross_agreed_date_by_any_change() {
        let m = facts(MilestoneKind::Review, d(12, 1), d(12, 8), Some(d(12, 10)));
        let tasks = [span(d(12, 2), d(12, 4))];
        let wanted = |n: u32| Crossing {
            milestone: mid(),
            agreed: d(12, 10),
            wanted: d(12, n),
        };
        let ip = WorkStatus::InProgress;
        let ns = WorkStatus::NotStarted;
        // (what is done, the plan it gets, the end it wanted)
        let table: Vec<(&str, Result<DatePlan, &'static str>, u32)> = vec![
            (
                "shift later",
                plan_milestone_dates(
                    PlanStatus::Confirmed,
                    &m,
                    mid(),
                    &tasks,
                    span(d(12, 5), d(12, 12)),
                ),
                12,
            ),
            (
                "resize end later",
                plan_milestone_dates(
                    PlanStatus::Confirmed,
                    &m,
                    mid(),
                    &tasks,
                    span(d(12, 1), d(12, 11)),
                ),
                11,
            ),
            (
                "shift later, no tasks",
                plan_milestone_dates(PlanStatus::Draft, &m, mid(), &[], span(d(12, 4), d(12, 11))),
                11,
            ),
            (
                "task grown past",
                plan_task_dates(
                    PlanStatus::Confirmed,
                    &m,
                    mid(),
                    &tasks,
                    ns,
                    span(d(12, 3), d(12, 13)),
                ),
                13,
            ),
            (
                "task shifted past",
                plan_task_dates(
                    PlanStatus::Sent,
                    &m,
                    mid(),
                    &tasks,
                    ip,
                    span(d(12, 9), d(12, 11)),
                ),
                11,
            ),
        ];
        for (what, plan, end) in table {
            let plan = plan.unwrap_or_else(|e| panic!("{what}: {e}"));
            assert_eq!(plan.crossing, Some(wanted(end)), "{what}");
            assert_eq!(
                (
                    plan.milestone_span,
                    plan.task_span,
                    plan.shift_tasks_by,
                    plan.needs
                ),
                (None, None, 0, vec![]),
                "{what}: a crossing writes nothing"
            );
        }
        // One day short of the agreed date is not a crossing.
        let plan = plan_milestone_dates(
            PlanStatus::Confirmed,
            &m,
            mid(),
            &[],
            span(d(12, 2), d(12, 9)),
        )
        .unwrap();
        assert_eq!(plan.crossing, None);
    }

    // --- S3: crossing agreed dates ---------------------------------------------------------

    #[test]
    fn record_replans_the_whole_change_as_if_agreed() {
        let m = facts(MilestoneKind::Review, d(12, 1), d(12, 8), Some(d(12, 10)));
        let tasks = [span(d(12, 2), d(12, 4))];
        // A shift past the agreed date passes once the client agreed the end it wants.
        let agreed = as_agreed(&m, d(12, 12));
        assert_eq!(agreed.agreed_date, Some(d(12, 12)));
        assert_eq!(
            (agreed.planned_start, agreed.planned_end),
            (m.planned_start, m.planned_end)
        );
        let plan = plan_milestone_dates(
            PlanStatus::Confirmed,
            &agreed,
            mid(),
            &tasks,
            span(d(12, 5), d(12, 12)),
        )
        .unwrap();
        assert_eq!(plan.crossing, None);
        assert_eq!(plan.milestone_span, Some(span(d(12, 5), d(12, 12))));
        assert_eq!(plan.shift_tasks_by, 4);
        assert_eq!(plan.effect, EditEffect::Free);
        // A task grown past it grows the milestone, still with the consent.
        let plan = plan_task_dates(
            PlanStatus::Confirmed,
            &as_agreed(&m, d(12, 13)),
            mid(),
            &tasks,
            WorkStatus::NotStarted,
            span(d(12, 3), d(12, 13)),
        )
        .unwrap();
        assert_eq!(plan.crossing, None);
        assert_eq!(plan.milestone_span, Some(span(d(12, 1), d(12, 13))));
        assert_eq!(plan.needs, vec![Consent::ExtendsMilestone]);
        // The other rules still hold: a resize may not strand a task, even when agreed.
        assert_eq!(
            plan_milestone_dates(
                PlanStatus::Confirmed,
                &as_agreed(&m, d(12, 12)),
                mid(),
                &tasks,
                span(d(12, 3), d(12, 12))
            ),
            Err("tasks_outside_milestone")
        );
    }

    #[test]
    fn approval_extends_the_bar_to_the_new_client_date() {
        let m = facts(MilestoneKind::Review, d(12, 1), d(12, 8), Some(d(12, 10)));
        // The client approved 12 Dec instead of 10 Dec: the bar now ends on 12 Dec.
        let after = as_agreed(&m, d(12, 12));
        assert_eq!(
            extension_after_approval(PlanStatus::Confirmed, &after, d(12, 10)),
            Some((span(d(12, 1), d(12, 12)), EditEffect::Free))
        );
        assert_eq!(
            extension_after_approval(PlanStatus::Draft, &after, d(12, 10)),
            Some((span(d(12, 1), d(12, 12)), EditEffect::Free))
        );
        // An earlier client date never stretches anything.
        let earlier = facts(MilestoneKind::Review, d(12, 1), d(12, 8), Some(d(12, 9)));
        assert_eq!(
            extension_after_approval(PlanStatus::Confirmed, &earlier, d(12, 10)),
            None
        );
        // Already ending on (or after) the new date: nothing to do.
        let at = facts(MilestoneKind::Review, d(12, 1), d(12, 12), Some(d(12, 12)));
        assert_eq!(
            extension_after_approval(PlanStatus::Confirmed, &at, d(12, 10)),
            None
        );
        // Finished work is never moved; nor is a milestone without an agreed date.
        let done = MilestoneFacts {
            status: WorkStatus::Done,
            ..after
        };
        assert_eq!(
            extension_after_approval(PlanStatus::Confirmed, &done, d(12, 10)),
            None
        );
        let none = MilestoneFacts {
            agreed_date: None,
            ..after
        };
        assert_eq!(
            extension_after_approval(PlanStatus::Confirmed, &none, d(12, 10)),
            None
        );
        // A plan that waits on the client is never changed under it.
        assert_eq!(
            extension_after_approval(PlanStatus::Sent, &after, d(12, 10)),
            None
        );
    }
}
