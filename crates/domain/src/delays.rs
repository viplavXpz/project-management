//! Delays: the client is late, the studio is late, a project is paused (owner decision, 18 Dec
//! 2026; docs/superpowers/specs/2026-12-18-rounds-and-delays-design.md).
//!
//! Dates never move by themselves. The portal works out a suggestion ("Brightleaf's feedback on
//! Look came 3 working days late: move Look and the steps after it by 3 working days?") and a
//! person who may move dates confirms it with one press. Everything here counts **working days**
//! on the studio calendar, and the days a project was paused never count as late.
//!
//! - [`shift_working`], [`working_days_after`] and [`paused_days`]: the day arithmetic.
//! - [`plan_shift`]: which steps move and to where, for a shift of `days` from one step on.
//! - [`late_days`]: how late something is, less the paused days and what was already moved.
//! - [`studio_late`]: the client-facing steps the studio is late on.

use chrono::{Days, NaiveDate};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::planning::{
    MilestoneFacts, MilestoneKind, ProjectFacts, Stage, WorkStatus, client_dates_in_order, due,
    stage, text_enum,
};
use crate::schedule::Calendar;

text_enum!(
    /// Why dates move: the client answered late, the studio is late, or the project was paused.
    Cause { ClientLate = "client_late", StudioLate = "studio_late", Pause = "pause" }
);

text_enum!(
    /// What moves: the step and every open step after it (`from_here`, delivery too), or only
    /// the steps before the final delivery, which keeps its date (`before_delivery`).
    Scope { FromHere = "from_here", BeforeDelivery = "before_delivery" }
);

text_enum!(
    /// What a person decided about a suggestion: the dates moved, they stay (the studio absorbs
    /// the delay), or the client was asked to approve new dates (the studio is late on dates the
    /// client agreed).
    Outcome { Moved = "moved", Kept = "kept", Asked = "asked" }
);

/// The most working days one shift may move dates by.
pub const MAX_SHIFT_DAYS: u32 = 120;

/// `d` moved forward by `n` working days: each step lands on the next working day after the
/// last. `n = 0` is `d` itself.
pub fn shift_working(d: NaiveDate, n: u32, cal: &Calendar<'_>) -> NaiveDate {
    let mut at = d;
    for _ in 0..n {
        let mut next = at;
        // A calendar always has a working day within a few weeks; stop after a year regardless.
        for _ in 0..366 {
            next = next.checked_add_days(Days::new(1)).unwrap_or(next);
            if cal.is_working(next) {
                break;
            }
        }
        at = next;
    }
    at
}

/// The working days after `from` up to and including `until` (0 when `until <= from`).
pub fn working_days_after(from: NaiveDate, until: NaiveDate, cal: &Calendar<'_>) -> u32 {
    if until <= from {
        return 0;
    }
    from.iter_days()
        .skip(1)
        .take_while(|d| *d <= until)
        .filter(|d| cal.is_working(*d))
        .count() as u32
}

/// One pause: from its first day to the day it was resumed (`None`: still paused). The resume
/// day itself is not paused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PauseSpan {
    pub from: NaiveDate,
    pub until: Option<NaiveDate>,
}

impl PauseSpan {
    fn covers(&self, d: NaiveDate) -> bool {
        d >= self.from && self.until.is_none_or(|u| d < u)
    }
}

/// The working days a pause from `paused_on` to `resumed_on` lasted: the paused days, not the
/// resume day ("Mon 11 Jan to Mon 25 Jan: 10 working days").
pub fn paused_days(paused_on: NaiveDate, resumed_on: NaiveDate, cal: &Calendar<'_>) -> u32 {
    let Some(before) = paused_on.pred_opt() else {
        return 0;
    };
    let Some(last) = resumed_on.pred_opt() else {
        return 0;
    };
    working_days_after(before, last, cal)
}

/// The day a wait that began on `since` counts from: the day the project was last picked up again,
/// when it was paused meanwhile ("reminders count again from the resume day"), else `since`.
pub fn clock_from(since: NaiveDate, pauses: &[PauseSpan]) -> NaiveDate {
    pauses
        .iter()
        .filter_map(|p| p.until)
        .filter(|u| *u > since)
        .max()
        .unwrap_or(since)
}

/// How many working days late something due on `due` is on `until` (the day it arrived, or today
/// while it is still awaited), leaving out the days the project was paused and the `moved` days
/// a person already moved the dates by for it.
pub fn late_days(
    due: NaiveDate,
    until: NaiveDate,
    pauses: &[PauseSpan],
    moved: u32,
    cal: &Calendar<'_>,
) -> u32 {
    if until <= due {
        return 0;
    }
    let late = due
        .iter_days()
        .skip(1)
        .take_while(|d| *d <= until)
        .filter(|d| cal.is_working(*d) && !pauses.iter().any(|p| p.covers(*d)))
        .count() as u32;
    late.saturating_sub(moved)
}

/// One step of the plan as a shift needs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub id: Uuid,
    pub position: i32,
    pub kind: MilestoneKind,
    pub status: WorkStatus,
    pub start: NaiveDate,
    pub end: NaiveDate,
    pub agreed: Option<NaiveDate>,
    pub dates_placeholder: bool,
    /// The earliest start of the step's tasks that have begun (in progress or done): a shift never
    /// moves the step's start past it (T6). A review step stays "not started" until its first share
    /// whatever its tasks do, so its own status cannot say this.
    pub work_from: Option<NaiveDate>,
}

impl Step {
    pub fn facts(&self) -> MilestoneFacts {
        MilestoneFacts {
            position: self.position,
            kind: self.kind,
            status: self.status,
            planned_start: self.start,
            planned_end: self.end,
            agreed_date: self.agreed,
            dates_placeholder: self.dates_placeholder,
        }
    }

    /// The day the step is due: agreed, else planned.
    pub fn due(&self) -> NaiveDate {
        self.agreed.unwrap_or(self.end)
    }
}

/// Where one step goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct StepMove {
    pub milestone_id: Uuid,
    pub kind: MilestoneKind,
    pub start_from: NaiveDate,
    pub start_to: NaiveDate,
    pub end_from: NaiveDate,
    pub end_to: NaiveDate,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agreed_from: Option<NaiveDate>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agreed_to: Option<NaiveDate>,
}

impl StepMove {
    /// The day the step is due after the move.
    pub fn due_to(&self) -> NaiveDate {
        self.agreed_to.unwrap_or(self.end_to)
    }

    /// The day the step was due before.
    pub fn due_from(&self) -> NaiveDate {
        self.agreed_from.unwrap_or(self.end_from)
    }
}

/// The moves of a shift by `days` working days from the step at `from_position` on: that step,
/// if it is still open, and every open step after it, internal ones included. A step that has
/// started keeps its start and moves its end; done steps never move. Agreed dates move by the same
/// days. With [`Scope::BeforeDelivery`] the final delivery stays, and a step that would then end
/// after it refuses the shift (`past_delivery`). Refusals: `nothing_to_move` (no days, or no open
/// step from there), `too_many_days`, `dates_out_of_order`.
pub fn plan_shift(
    steps: &[Step],
    from_position: i32,
    days: u32,
    scope: Scope,
    cal: &Calendar<'_>,
) -> Result<Vec<StepMove>, &'static str> {
    if days == 0 {
        return Err("nothing_to_move");
    }
    if days > MAX_SHIFT_DAYS {
        return Err("too_many_days");
    }
    let mut targets: Vec<&Step> = steps
        .iter()
        .filter(|s| s.position >= from_position && s.status != WorkStatus::Done)
        .filter(|s| scope == Scope::FromHere || s.kind != MilestoneKind::Delivery)
        .collect();
    targets.sort_by_key(|s| s.position);
    if targets.is_empty() {
        return Err("nothing_to_move");
    }
    let moves: Vec<StepMove> = targets
        .iter()
        .map(|s| StepMove {
            milestone_id: s.id,
            kind: s.kind,
            start_from: s.start,
            start_to: kept_start(
                if s.status == WorkStatus::InProgress {
                    s.start
                } else {
                    shift_working(s.start, days, cal)
                },
                s.work_from,
            ),
            end_from: s.end,
            end_to: shift_working(s.end, days, cal),
            agreed_from: s.agreed,
            agreed_to: s.agreed.map(|a| shift_working(a, days, cal)),
        })
        .collect();
    if scope == Scope::BeforeDelivery
        && let Some(delivery) = steps.iter().find(|s| s.kind == MilestoneKind::Delivery)
        && moves
            .iter()
            .any(|m| m.due_to() > delivery.due() || m.end_to > delivery.due())
    {
        return Err("past_delivery");
    }
    let after: Vec<MilestoneFacts> = steps
        .iter()
        .map(|s| {
            let mut f = s.facts();
            if let Some(m) = moves.iter().find(|m| m.milestone_id == s.id) {
                f.planned_start = m.start_to;
                f.planned_end = m.end_to;
                f.agreed_date = m.agreed_to;
            }
            f
        })
        .collect();
    if !client_dates_in_order(&after) {
        return Err("dates_out_of_order");
    }
    Ok(moves)
}

/// A step's start after a shift to `wanted`: never past the start of work that has begun on it
/// (`work_from`), so its tasks stay inside it (T6).
pub fn kept_start(wanted: NaiveDate, work_from: Option<NaiveDate>) -> NaiveDate {
    work_from.map_or(wanted, |w| wanted.min(w))
}

/// The client-facing steps the studio is late on, earliest due first: not done past their due
/// day, not with the client (their lateness is the client's, D21), once a plan was sent (a draft
/// promised nothing), never after delivery, never on template dates nobody set.
pub fn studio_late(f: &ProjectFacts, today: NaiveDate) -> Vec<i32> {
    if !f.ever_sent || f.on_hold || stage(f) == Stage::Delivered {
        return Vec::new();
    }
    let mut late: Vec<&MilestoneFacts> = f
        .milestones
        .iter()
        .filter(|m| m.kind.client_facing() && m.status != WorkStatus::Done && !m.dates_placeholder)
        .filter(|m| !f.client_reviews.iter().any(|r| r.position == m.position))
        .filter(|m| today > due(m))
        .collect();
    late.sort_by_key(|m| (due(m), m.position));
    late.into_iter().map(|m| m.position).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::planning::{ClientReview, PlanStatus};
    use chrono::Weekday;

    const WEEK: &[Weekday] = &[
        Weekday::Mon,
        Weekday::Tue,
        Weekday::Wed,
        Weekday::Thu,
        Weekday::Fri,
    ];

    fn d(m: u32, day: u32) -> NaiveDate {
        let y = if m == 12 { 2026 } else { 2027 };
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    /// The doc's calendar: Monday to Friday, 26 Jan (Republic Day) a holiday.
    fn cal(holidays: &[NaiveDate]) -> Calendar<'_> {
        Calendar {
            weekdays: WEEK,
            holidays,
        }
    }

    fn step(
        position: i32,
        kind: MilestoneKind,
        status: WorkStatus,
        start: NaiveDate,
        end: NaiveDate,
        agreed: Option<NaiveDate>,
    ) -> Step {
        Step {
            id: Uuid::from_u128(position as u128 + 1),
            position,
            kind,
            status,
            start,
            end,
            agreed,
            dates_placeholder: false,
            work_from: None,
        }
    }

    /// Lumen film: Modelling (done), Look review (due Mon 4 Jan), Grade (internal, Tue 12 Jan),
    /// Hero film review (Fri 15 Jan), Delivery (Fri 22 Jan); all agreed but Grade.
    fn lumen() -> Vec<Step> {
        use MilestoneKind::*;
        use WorkStatus::*;
        vec![
            step(0, Review, Done, d(12, 14), d(12, 18), Some(d(12, 18))),
            step(1, Review, InProgress, d(12, 21), d(1, 4), Some(d(1, 4))),
            step(2, Internal, NotStarted, d(1, 5), d(1, 12), None),
            step(3, Review, NotStarted, d(1, 13), d(1, 15), Some(d(1, 15))),
            step(4, Delivery, NotStarted, d(1, 18), d(1, 22), Some(d(1, 22))),
        ]
    }

    #[test]
    fn working_days_skip_weekends_and_holidays() {
        let h = [d(1, 26)];
        let c = cal(&h);
        assert_eq!(shift_working(d(1, 4), 3, &c), d(1, 7));
        assert_eq!(shift_working(d(1, 15), 3, &c), d(1, 20));
        // Fri 22 Jan + 3: Mon 25, (Tue 26 holiday), Wed 27, Thu 28.
        assert_eq!(shift_working(d(1, 22), 3, &c), d(1, 28));
        assert_eq!(shift_working(d(1, 22), 0, &c), d(1, 22));
        // A Saturday moves to the working days after it.
        assert_eq!(shift_working(d(1, 9), 1, &c), d(1, 11));
        assert_eq!(working_days_after(d(1, 4), d(1, 7), &c), 3);
        assert_eq!(working_days_after(d(1, 7), d(1, 4), &c), 0);
        assert_eq!(working_days_after(d(1, 22), d(1, 28), &c), 3);
        // Paused Mon 11 Jan, resumed Mon 25 Jan: 10 working days.
        assert_eq!(paused_days(d(1, 11), d(1, 25), &c), 10);
        assert_eq!(paused_days(d(1, 11), d(1, 11), &c), 0);
    }

    #[test]
    fn late_days_leave_out_pauses_and_what_was_moved() {
        let c = cal(&[]);
        // Due Mon 4 Jan, arrived Thu 7 Jan: 3 working days.
        assert_eq!(late_days(d(1, 4), d(1, 7), &[], 0, &c), 3);
        assert_eq!(late_days(d(1, 4), d(1, 4), &[], 0, &c), 0);
        // 2 of them were already moved for.
        assert_eq!(late_days(d(1, 4), d(1, 7), &[], 2, &c), 1);
        assert_eq!(late_days(d(1, 4), d(1, 7), &[], 5, &c), 0);
        // Paused Tue 5 to Thu 7 (resumed Thu): Tue and Wed do not count.
        let pause = PauseSpan {
            from: d(1, 5),
            until: Some(d(1, 7)),
        };
        assert_eq!(late_days(d(1, 4), d(1, 7), &[pause], 0, &c), 1);
        // Still paused: nothing after Tue counts.
        let open = PauseSpan {
            from: d(1, 5),
            until: None,
        };
        assert_eq!(late_days(d(1, 4), d(1, 8), &[open], 0, &c), 0);
    }

    #[test]
    fn a_wait_counts_again_from_the_day_the_project_was_picked_up() {
        let pause = PauseSpan {
            from: d(1, 5),
            until: Some(d(1, 12)),
        };
        assert_eq!(clock_from(d(1, 4), &[pause]), d(1, 12));
        assert_eq!(clock_from(d(1, 13), &[pause]), d(1, 13), "asked after it");
        assert_eq!(clock_from(d(1, 4), &[]), d(1, 4));
        let open = PauseSpan {
            from: d(1, 5),
            until: None,
        };
        assert_eq!(clock_from(d(1, 4), &[open]), d(1, 4), "still on hold");
    }

    #[test]
    fn a_late_answer_moves_the_open_steps_from_the_late_one() {
        let h = [d(1, 26)];
        let c = cal(&h);
        let moves = plan_shift(&lumen(), 1, 3, Scope::FromHere, &c).unwrap();
        assert_eq!(moves.len(), 4, "the done step stays");
        // Look has started: its start stays, its end and agreed date move.
        assert_eq!(moves[0].start_to, d(12, 21));
        assert_eq!(moves[0].due_to(), d(1, 7));
        // Grade (internal) moves whole.
        assert_eq!((moves[1].start_to, moves[1].end_to), (d(1, 8), d(1, 15)));
        assert_eq!(moves[1].agreed_to, None);
        assert_eq!(moves[2].due_to(), d(1, 20));
        assert_eq!(moves[3].due_to(), d(1, 28));
        assert_eq!(moves[3].due_from(), d(1, 22));
    }

    /// A11 (T6): Hero film review is "not started" until its first share, but its lighting task
    /// began on Wed 13 Jan. A shift keeps the step's start there, so the task stays inside it.
    #[test]
    fn a_shift_never_moves_a_step_past_work_that_has_begun() {
        let c = cal(&[]);
        let mut steps = lumen();
        steps[3].work_from = Some(d(1, 13));
        let moves = plan_shift(&steps, 1, 3, Scope::FromHere, &c).unwrap();
        let hero = moves
            .iter()
            .find(|m| m.milestone_id == steps[3].id)
            .unwrap();
        assert_eq!(hero.start_to, d(1, 13), "kept at the begun task's start");
        assert_eq!(hero.due_to(), d(1, 20), "its end still moves");
        // A task that began later than the shifted start changes nothing.
        steps[3].work_from = Some(d(1, 19));
        let moves = plan_shift(&steps, 1, 3, Scope::FromHere, &c).unwrap();
        let hero = moves
            .iter()
            .find(|m| m.milestone_id == steps[3].id)
            .unwrap();
        assert_eq!(hero.start_to, d(1, 18));
        assert_eq!(kept_start(d(1, 18), None), d(1, 18));
    }

    #[test]
    fn keeping_delivery_works_only_when_everything_still_fits_before_it() {
        let c = cal(&[]);
        // Hero film would end Wed 20 Jan, before delivery on Fri 22 Jan: fine.
        let moves = plan_shift(&lumen(), 1, 3, Scope::BeforeDelivery, &c).unwrap();
        assert!(moves.iter().all(|m| m.kind != MilestoneKind::Delivery));
        // Six days would take Hero film past delivery.
        assert_eq!(
            plan_shift(&lumen(), 1, 6, Scope::BeforeDelivery, &c),
            Err("past_delivery")
        );
    }

    #[test]
    fn refusals() {
        let c = cal(&[]);
        assert_eq!(
            plan_shift(&lumen(), 1, 0, Scope::FromHere, &c),
            Err("nothing_to_move")
        );
        assert_eq!(
            plan_shift(&lumen(), 9, 2, Scope::FromHere, &c),
            Err("nothing_to_move")
        );
        assert_eq!(
            plan_shift(&lumen(), 1, MAX_SHIFT_DAYS + 1, Scope::FromHere, &c),
            Err("too_many_days")
        );
        // Moving Hero film alone past delivery breaks the client order.
        let mut steps = lumen();
        steps[4].status = WorkStatus::Done;
        assert_eq!(
            plan_shift(&steps, 3, 10, Scope::FromHere, &c),
            Err("dates_out_of_order")
        );
    }

    #[test]
    fn the_studio_is_late_on_client_facing_steps_it_holds() {
        let facts: Vec<MilestoneFacts> = lumen().iter().map(Step::facts).collect();
        let mut f = ProjectFacts {
            plan: PlanStatus::Confirmed,
            milestones: &facts,
            pending_date_change: false,
            client_reviews: &[],
            ever_sent: true,
            ever_confirmed: true,
            on_hold: false,
        };
        // Sat 16 Jan: Look (due Mon 4) and Hero film (due Fri 15) are late; Grade is internal.
        assert_eq!(studio_late(&f, d(1, 16)), vec![1, 3]);
        assert_eq!(studio_late(&f, d(1, 4)), Vec::<i32>::new());
        // Look is with the client: not the studio's lateness.
        let with_client = [ClientReview {
            position: 1,
            feedback_due: d(1, 4),
        }];
        f.client_reviews = &with_client;
        assert_eq!(studio_late(&f, d(1, 16)), vec![3]);
        // On hold: nothing is late.
        f.on_hold = true;
        assert!(studio_late(&f, d(1, 16)).is_empty());
        f.on_hold = false;
        // A draft never sent promised nothing.
        f.ever_sent = false;
        assert!(studio_late(&f, d(1, 16)).is_empty());
    }

    #[test]
    fn texts_round_trip() {
        for c in [Cause::ClientLate, Cause::StudioLate, Cause::Pause] {
            assert_eq!(Cause::parse(c.as_str()), Some(c));
        }
        assert_eq!(Scope::parse("before_delivery"), Some(Scope::BeforeDelivery));
        assert_eq!(Outcome::parse("asked"), Some(Outcome::Asked));
    }
}
