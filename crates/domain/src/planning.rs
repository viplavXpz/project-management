//! Planning rules: the pure decisions about milestones, plans, health and whose turn it is.
//!
//! Nothing here touches a database or the clock: callers pass facts and `today`, so every rule
//! is unit-tested. "Today" is always the IST calendar day ([`today_ist`]); a milestone is on
//! time through the last moment of its due day and late from the first moment of the next.

use chrono::{DateTime, NaiveDate, Utc, Weekday};

use crate::clock::studio_tz;

macro_rules! text_enum {
    ($(#[$m:meta])* $name:ident { $($variant:ident = $text:literal),+ $(,)? }) => {
        $(#[$m])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, ::serde::Serialize, ::serde::Deserialize, utoipa::ToSchema)]
        #[serde(rename_all = "snake_case")]
        pub enum $name { $($variant),+ }

        impl $name {
            /// The text stored in the database and used in the API.
            pub fn as_str(self) -> &'static str {
                match self { $($name::$variant => $text),+ }
            }

            pub fn parse(text: &str) -> Option<Self> {
                match text { $($text => Some($name::$variant),)+ _ => None }
            }
        }
    };
}
pub(crate) use text_enum;

text_enum!(
    /// What a milestone is for. Review and Delivery are what the client sees dates for.
    MilestoneKind { Review = "review", Internal = "internal", Delivery = "delivery" }
);
text_enum!(WorkStatus { NotStarted = "not_started", InProgress = "in_progress", Done = "done" });
text_enum!(PlanStatus { Draft = "draft", Sent = "sent", Confirmed = "confirmed" });
text_enum!(Health { OnTrack = "on_track", AtRisk = "at_risk", Late = "late" });
text_enum!(Stage {
    SettingUp = "setting_up",
    InProduction = "in_production",
    WithClient = "with_client",
    Delivered = "delivered",
});
text_enum!(Turn { Studio = "studio", Client = "client" });
text_enum!(
    /// A plan confirmed before is being changed: the update is not sent yet, or it waits for the
    /// client to confirm it. The project stays In production meanwhile.
    PlanUpdate { NotSent = "not_sent", WaitingForClient = "waiting_for_client" }
);

impl MilestoneKind {
    /// Whether the client sees (and agrees) dates for this kind.
    pub fn client_facing(self) -> bool {
        matches!(self, MilestoneKind::Review | MilestoneKind::Delivery)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MilestoneFacts {
    pub position: i32,
    pub kind: MilestoneKind,
    pub status: WorkStatus,
    pub planned_start: NaiveDate,
    pub planned_end: NaiveDate,
    pub agreed_date: Option<NaiveDate>,
    /// The dates came from a template and nobody has set them yet: they promise nothing, so
    /// they never make the project At risk or Late (review P3-8).
    pub dates_placeholder: bool,
}

/// A review milestone whose move it is for the client (Plan 4 D21): a shared review version
/// waits for the client's feedback.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClientReview {
    /// The milestone's position (identifies it among `ProjectFacts::milestones`).
    pub position: i32,
    /// When the client's feedback is due (`versions.feedback_due_on`, D20).
    pub feedback_due: NaiveDate,
}

#[derive(Debug, Clone, Copy)]
pub struct ProjectFacts<'a> {
    pub plan: PlanStatus,
    pub milestones: &'a [MilestoneFacts],
    /// A date-change request is waiting for the client.
    pub pending_date_change: bool,
    /// The review milestones the client currently holds (Plan 4 D21). A milestone listed here
    /// never makes the project Late or At risk, for either audience.
    pub client_reviews: &'a [ClientReview],
    /// A plan was sent to the client at least once (a Draft plan may have been sent before).
    pub ever_sent: bool,
    /// The client confirmed a plan at least once (the plan may be reopened since).
    pub ever_confirmed: bool,
    /// The project is paused (0126): nothing counts as late or at risk, for either audience,
    /// and the client's feedback is not overdue.
    pub on_hold: bool,
}

/// The studio's calendar day for an instant.
pub fn today_ist(now: DateTime<Utc>) -> NaiveDate {
    now.with_timezone(&studio_tz()).date_naive()
}

/// The day a milestone is due: the agreed date when there is one, otherwise its planned end.
pub fn due(m: &MilestoneFacts) -> NaiveDate {
    m.agreed_date.unwrap_or(m.planned_end)
}

/// Whether the client holds this milestone's review (its lateness is the client's, D21).
fn held_by_client(f: &ProjectFacts, m: &MilestoneFacts) -> bool {
    f.client_reviews.iter().any(|r| r.position == m.position)
}

/// How many days the client's feedback is overdue, at most over the reviews they hold
/// (studio-only, D21); `None` when nothing they hold is past its due day.
pub fn client_overdue_days(f: &ProjectFacts, today: NaiveDate) -> Option<i64> {
    if f.on_hold {
        return None;
    }
    f.client_reviews
        .iter()
        .map(|r| (today - r.feedback_due).num_days())
        .filter(|days| *days > 0)
        .max()
}

/// The day the client's move is due: the earliest feedback due date when it is the client's
/// turn and they hold a review.
pub fn turn_due(f: &ProjectFacts) -> Option<NaiveDate> {
    turn_due_with(f, &[])
}

/// [`turn_due`] counting everything that waits on the client (SPEC-3): the reviews' feedback
/// days and `waiting`, the due days of a sent plan and of pending date-change requests
/// (`domain::needs_you::client_due_on`, the one rule Needs-you and the reminders use). The
/// earliest, when it is the client's turn.
pub fn turn_due_with(f: &ProjectFacts, waiting: &[NaiveDate]) -> Option<NaiveDate> {
    // On hold nothing is due: no rush.
    if turn(f) != Turn::Client || f.on_hold {
        return None;
    }
    f.client_reviews
        .iter()
        .map(|r| r.feedback_due)
        .chain(waiting.iter().copied())
        .min()
}

/// Why a project is not on track, as data. Studio only: a client reads [`client_late`] instead.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HealthReason {
    /// A client-facing milestone (its position) passed its due day. Late.
    MilestoneLate {
        position: i32,
        due: NaiveDate,
        agreed: bool,
    },
    /// A date-change request waits for the client. At risk.
    DateChangeWaiting,
    /// The plan itself puts the next version of a client-facing milestone (its position) after the
    /// date agreed for it: the internal work before it ends on `expected`. At risk.
    VersionAfterAgreed {
        position: i32,
        agreed: NaiveDate,
        expected: NaiveDate,
    },
    /// A milestone (its position) passed its planned end, which nobody was promised. At risk.
    MilestoneOverrun {
        position: i32,
        planned_end: NaiveDate,
    },
}

impl HealthReason {
    pub fn health(self) -> Health {
        match self {
            HealthReason::MilestoneLate { .. } => Health::Late,
            HealthReason::DateChangeWaiting
            | HealthReason::VersionAfterAgreed { .. }
            | HealthReason::MilestoneOverrun { .. } => Health::AtRisk,
        }
    }
}

/// Health as the studio sees it: the one its [`health_reason`] gives, so a project in trouble
/// always has a reason. Late is about client-facing dates only, and only once a plan was sent (a
/// never-sent draft promised nothing); any overrun, internal ones included, is At risk: the
/// studio's own early warning.
pub fn health(f: &ProjectFacts, today: NaiveDate) -> Health {
    health_reason(f, today).map_or(Health::OnTrack, HealthReason::health)
}

/// The most pressing reason a project is Late or At risk; the one that passed first when there
/// are several. `None` when it is on track. Used by the Projects list, the studio home, the
/// project page and the daily summary alike.
pub fn health_reason(f: &ProjectFacts, today: NaiveDate) -> Option<HealthReason> {
    // Delivered is the end: leftover open milestones no longer make the project late. On hold,
    // nothing is late either: the clock stopped.
    if stage(f) == Stage::Delivered || f.on_hold {
        return None;
    }
    let not_done = || {
        f.milestones.iter().filter(|m| {
            m.status != WorkStatus::Done && !m.dates_placeholder && !held_by_client(f, m)
        })
    };
    let late = not_done()
        .filter(|m| f.ever_sent && m.kind.client_facing() && today > due(m))
        .min_by_key(|m| (due(m), m.position))
        .map(|m| HealthReason::MilestoneLate {
            position: m.position,
            due: due(m),
            agreed: m.agreed_date.is_some(),
        });
    late.or_else(|| {
        f.pending_date_change
            .then_some(HealthReason::DateChangeWaiting)
    })
    .or_else(|| {
        f.milestones
            .iter()
            .filter(|m| m.status != WorkStatus::Done && !held_by_client(f, m))
            .filter_map(|m| {
                let expected = expected_version_on(f, m)?;
                let agreed = m.agreed_date.filter(|a| expected > *a)?;
                Some((agreed, m.position, expected))
            })
            .min()
            .map(
                |(agreed, position, expected)| HealthReason::VersionAfterAgreed {
                    position,
                    agreed,
                    expected,
                },
            )
    })
    .or_else(|| {
        not_done()
            .filter(|m| today > m.planned_end)
            .min_by_key(|m| (m.planned_end, m.position))
            .map(|m| HealthReason::MilestoneOverrun {
                position: m.position,
                planned_end: m.planned_end,
            })
    })
}

/// When the plan expects the next version of a client-facing milestone: the last planned end of
/// the open internal milestones that feed it (between the client-facing milestone before it and
/// itself). `None` without any. The milestone's own planned end never lies after its agreed date
/// (the database refuses it), and nobody enters an expected day for a version, so this is all the
/// plan knows. Template dates nobody set say nothing.
pub fn expected_version_on(f: &ProjectFacts, m: &MilestoneFacts) -> Option<NaiveDate> {
    if !m.kind.client_facing() {
        return None;
    }
    let before = f
        .milestones
        .iter()
        .filter(|o| o.kind.client_facing() && o.position < m.position)
        .map(|o| o.position)
        .max();
    f.milestones
        .iter()
        .filter(|o| !o.kind.client_facing() && o.status != WorkStatus::Done && !o.dates_placeholder)
        .filter(|o| o.position < m.position && before.is_none_or(|b| o.position > b))
        .map(|o| o.planned_end)
        .max()
}

/// The client-facing milestones whose **agreed** date has passed and that are the studio's to
/// finish: `(position, agreed date)`, the one missed first leading. Empty once delivered. A
/// review the client holds is not the studio's lateness (D21).
pub fn missed_agreed(f: &ProjectFacts, today: NaiveDate) -> Vec<(i32, NaiveDate)> {
    if stage(f) == Stage::Delivered || f.on_hold {
        return Vec::new();
    }
    let mut out: Vec<(i32, NaiveDate)> = f
        .milestones
        .iter()
        .filter(|m| m.kind.client_facing() && m.status != WorkStatus::Done && !held_by_client(f, m))
        .filter_map(|m| Some((m.position, m.agreed_date.filter(|a| today > *a)?)))
        .collect();
    out.sort_by_key(|(position, agreed)| (*agreed, *position));
    out
}

/// What a client reads about lateness (owner answer 5): the milestone (position) and the agreed
/// date that was missed, the earliest one. Only an **agreed** date counts: a planned end, an
/// internal overrun, a waiting date change and everything else behind "At risk" stay with the
/// studio. A review the client holds is never late for them (D21).
pub fn client_late(f: &ProjectFacts, today: NaiveDate) -> Option<(i32, NaiveDate)> {
    missed_agreed(f, today).into_iter().next()
}

/// The next date of a project: its first client-facing milestone that is not done, by due day
/// (template dates nobody set promise nothing).
pub fn next_milestone<'a>(f: &ProjectFacts<'a>) -> Option<&'a MilestoneFacts> {
    f.milestones
        .iter()
        .filter(|m| m.kind.client_facing() && m.status != WorkStatus::Done && !m.dates_placeholder)
        .min_by_key(|m| (due(m), m.position))
}

pub fn stage(f: &ProjectFacts) -> Stage {
    // Delivered needs a plan the client confirmed at least once (review B2-7).
    let delivered = f.ever_confirmed
        && f.milestones
            .iter()
            .any(|m| m.kind == MilestoneKind::Delivery && m.status == WorkStatus::Done);
    if delivered {
        Stage::Delivered
    } else if f.plan != PlanStatus::Confirmed && !f.ever_confirmed {
        // A plan confirmed once and reopened since stays In production (review P-2).
        Stage::SettingUp
    } else if f.pending_date_change || !f.client_reviews.is_empty() {
        Stage::WithClient
    } else {
        Stage::InProduction
    }
}

pub fn turn(f: &ProjectFacts) -> Turn {
    if f.plan == PlanStatus::Sent || f.pending_date_change || !f.client_reviews.is_empty() {
        Turn::Client
    } else {
        Turn::Studio
    }
}

/// Whether a plan confirmed before is being changed, and where that change stands.
pub fn plan_update(f: &ProjectFacts) -> Option<PlanUpdate> {
    if !f.ever_confirmed {
        return None;
    }
    match f.plan {
        PlanStatus::Draft => Some(PlanUpdate::NotSent),
        PlanStatus::Sent => Some(PlanUpdate::WaitingForClient),
        PlanStatus::Confirmed => None,
    }
}

/// The date the client is promised: the Delivery milestone's agreed date, else its planned end.
pub fn delivery_date(f: &ProjectFacts) -> Option<NaiveDate> {
    f.milestones
        .iter()
        .find(|m| m.kind == MilestoneKind::Delivery)
        .map(due)
}

/// The Monday to Sunday week containing `today` (IST calendar days): "this week" on the
/// Projects home and in the daily digest alike (SPEC-11).
pub fn week_of(today: NaiveDate) -> (NaiveDate, NaiveDate) {
    use chrono::Datelike;
    let monday = today - chrono::Days::new(u64::from(today.weekday().num_days_from_monday()));
    (monday, monday + chrono::Days::new(6))
}

/// The delivery day of a project that is "due this week": not delivered yet, and its delivery
/// date falls in [`week_of`] `today`. One definition for the Projects home counter and the
/// digest's "Due this week" section (SPEC-11).
pub fn delivery_due_this_week(f: &ProjectFacts, today: NaiveDate) -> Option<NaiveDate> {
    // On hold (0126) nothing is due.
    if stage(f) == Stage::Delivered || f.on_hold {
        return None;
    }
    let (monday, sunday) = week_of(today);
    delivery_date(f).filter(|d| *d >= monday && *d <= sunday)
}

text_enum!(
    /// What a change request asks the client to approve: a new agreed date, removing an agreed
    /// milestone, or making it internal (which drops its agreed date).
    ChangeKind { Move = "move", Remove = "remove", MakeInternal = "make_internal" }
);

/// Whether giving the client-facing milestone at `position` the due date `new_due` keeps the
/// client-facing milestones in order: no earlier than the one before it and no later than the one
/// after it, each compared on its due date (agreed date when set, else planned end).
pub fn due_fits_client_order(ms: &[MilestoneFacts], position: i32, new_due: NaiveDate) -> bool {
    let mut facing: Vec<&MilestoneFacts> = ms.iter().filter(|m| m.kind.client_facing()).collect();
    facing.sort_by_key(|m| m.position);
    let before = facing.iter().rev().find(|m| m.position < position);
    let after = facing.iter().find(|m| m.position > position);
    before.is_none_or(|m| due(m) <= new_due) && after.is_none_or(|m| new_due <= due(m))
}

/// CLIENT-13: whether a change of the plan from `before` to `after` would leave a pending move
/// un-approvable: `moves` are `(position before, position after, date asked)` of the milestones
/// the client is asked to move. One that did not fit before is not made worse.
pub fn strands_pending_move(
    before: &[MilestoneFacts],
    after: &[MilestoneFacts],
    moves: &[(i32, i32, NaiveDate)],
) -> bool {
    moves.iter().any(|(was, is, to)| {
        due_fits_client_order(before, *was, *to) && !due_fits_client_order(after, *is, *to)
    })
}

/// What an edit does to the plan around it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditEffect {
    /// Nothing else changes.
    Free,
    /// The sent (unconfirmed) plan goes back to Draft; the client confirms only a fresh send.
    WithdrawsSentPlan,
    /// The confirmed plan goes back to Draft, keeping the dates already agreed.
    ReopensPlan,
    /// Not allowed; the text is the API error code.
    Refused(&'static str),
}

/// The effect of adding or removing a milestone of `kind`.
pub fn structure_edit_effect(plan: PlanStatus, kind: MilestoneKind) -> EditEffect {
    if !kind.client_facing() {
        return EditEffect::Free;
    }
    match plan {
        PlanStatus::Draft => EditEffect::Free,
        PlanStatus::Sent => EditEffect::WithdrawsSentPlan,
        PlanStatus::Confirmed => EditEffect::ReopensPlan,
    }
}

/// The effect of changing a milestone from `before` to `after`. Agreed dates are locked: they
/// change only through a client-approved date-change request, never through an edit.
pub fn milestone_edit_effect(
    plan: PlanStatus,
    before: &MilestoneFacts,
    after: &MilestoneFacts,
) -> EditEffect {
    if (before.kind == MilestoneKind::Delivery) != (after.kind == MilestoneKind::Delivery) {
        return EditEffect::Refused("delivery_required");
    }
    if after.planned_start > after.planned_end {
        return EditEffect::Refused("bad_dates");
    }
    if before.kind.client_facing() != after.kind.client_facing() {
        // Ceasing to be client-facing would drop an agreed date: that needs the client's
        // approval (a `make_internal` change request), never a direct edit.
        if before.agreed_date.is_some() {
            return EditEffect::Refused("date_locked");
        }
        // Becoming or ceasing to be client-facing is a structural change, not a date edit.
        let kind = if before.kind.client_facing() {
            before.kind
        } else {
            after.kind
        };
        return structure_edit_effect(plan, kind);
    }
    // An edit can never give a milestone an agreed date, nor change or clear one.
    if after.agreed_date != before.agreed_date {
        return EditEffect::Refused("date_locked");
    }
    if let Some(agreed) = before.agreed_date
        && after.planned_end > agreed
    {
        return EditEffect::Refused("beyond_agreed_date");
    }
    let client_visible_change = after.kind.client_facing()
        && (before.position != after.position
            || before.kind != after.kind
            || before.planned_start != after.planned_start
            || before.planned_end != after.planned_end);
    if plan == PlanStatus::Sent && client_visible_change {
        EditEffect::WithdrawsSentPlan
    } else {
        EditEffect::Free
    }
}

/// A task must be dated sensibly and lie inside its milestone's planned dates.
pub fn check_task_window(
    milestone: &MilestoneFacts,
    start: NaiveDate,
    end: NaiveDate,
) -> Result<(), &'static str> {
    if start > end {
        return Err("bad_dates");
    }
    if start < milestone.planned_start || end > milestone.planned_end {
        return Err("task_outside_milestone");
    }
    Ok(())
}

/// Whether a plan may be sent: one Delivery milestone and client-facing dates in order.
pub fn check_plan_ready(ms: &[MilestoneFacts]) -> Result<(), &'static str> {
    if ms.is_empty() {
        return Err("empty_plan");
    }
    if ms
        .iter()
        .filter(|m| m.kind == MilestoneKind::Delivery)
        .count()
        != 1
    {
        return Err("delivery_required");
    }
    if !client_dates_in_order(ms) {
        return Err("dates_out_of_order");
    }
    Ok(())
}

/// Whether the client-facing milestones, in plan order, are due on dates that never go
/// backwards (each due date is the agreed date when set, else the planned end).
pub fn client_dates_in_order(ms: &[MilestoneFacts]) -> bool {
    let mut ordered: Vec<&MilestoneFacts> = ms.iter().filter(|m| m.kind.client_facing()).collect();
    ordered.sort_by_key(|m| m.position);
    !ordered.windows(2).any(|w| due(w[1]) < due(w[0]))
}

/// Whether `date` is a working day under the studio calendar.
pub fn is_working_day(
    date: NaiveDate,
    working_weekdays: &[Weekday],
    holidays: &[NaiveDate],
) -> bool {
    use chrono::Datelike;
    working_weekdays.contains(&date.weekday()) && !holidays.contains(&date)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{FixedOffset, TimeZone};

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).expect("valid date")
    }

    fn ms(
        position: i32,
        kind: MilestoneKind,
        status: WorkStatus,
        start: NaiveDate,
        end: NaiveDate,
        agreed: Option<NaiveDate>,
    ) -> MilestoneFacts {
        MilestoneFacts {
            position,
            kind,
            status,
            planned_start: start,
            planned_end: end,
            agreed_date: agreed,
            dates_placeholder: false,
        }
    }

    fn facts(plan: PlanStatus, milestones: &[MilestoneFacts]) -> ProjectFacts<'_> {
        ProjectFacts {
            plan,
            milestones,
            pending_date_change: false,
            client_reviews: &[],
            ever_sent: plan != PlanStatus::Draft,
            ever_confirmed: plan == PlanStatus::Confirmed,
            on_hold: false,
        }
    }

    use MilestoneKind::{Delivery, Internal, Review};
    use WorkStatus::{Done, InProgress, NotStarted};

    #[test]
    fn late_flips_at_ist_midnight() {
        let m = [ms(
            1,
            Delivery,
            NotStarted,
            d(2026, 12, 1),
            d(2026, 12, 15),
            Some(d(2026, 12, 15)),
        )];
        let f = facts(PlanStatus::Confirmed, &m);
        // 23:59:59 IST on the 15th is 18:29:59 UTC.
        let last_second = Utc
            .with_ymd_and_hms(2026, 12, 15, 18, 29, 59)
            .single()
            .expect("valid");
        let first_second_next_day = Utc
            .with_ymd_and_hms(2026, 12, 15, 18, 30, 0)
            .single()
            .expect("valid");
        assert_eq!(health(&f, today_ist(last_second)), Health::OnTrack);
        assert_eq!(health(&f, today_ist(first_second_next_day)), Health::Late);
        // The same instants seen from other zones' wall clocks give the same answer.
        for hours in [-8, 0, 1, 9, 14] {
            let zone = FixedOffset::east_opt(hours * 3600).expect("valid offset");
            let a = last_second.with_timezone(&zone).with_timezone(&Utc);
            let b = first_second_next_day
                .with_timezone(&zone)
                .with_timezone(&Utc);
            assert_eq!(health(&f, today_ist(a)), Health::OnTrack);
            assert_eq!(health(&f, today_ist(b)), Health::Late);
        }
    }

    #[test]
    fn internal_overrun_is_at_risk_not_late() {
        let m = [
            ms(
                1,
                Internal,
                InProgress,
                d(2026, 12, 1),
                d(2026, 12, 5),
                None,
            ),
            ms(
                2,
                Delivery,
                NotStarted,
                d(2026, 12, 6),
                d(2026, 12, 20),
                Some(d(2026, 12, 20)),
            ),
        ];
        assert_eq!(
            health(&facts(PlanStatus::Confirmed, &m), d(2026, 12, 8)),
            Health::AtRisk
        );
    }

    #[test]
    fn the_reason_names_what_made_the_health() {
        let today = d(2026, 12, 10);
        let m = [
            ms(
                1,
                Internal,
                InProgress,
                d(2026, 12, 1),
                d(2026, 12, 4),
                None,
            ),
            ms(2, Review, NotStarted, d(2026, 12, 4), d(2026, 12, 8), None),
            ms(
                3,
                Delivery,
                NotStarted,
                d(2026, 12, 5),
                d(2026, 12, 7),
                Some(d(2026, 12, 7)),
            ),
        ];
        let mut f = facts(PlanStatus::Confirmed, &m);
        f.pending_date_change = true;
        // The date missed first leads; Late before At risk.
        assert_eq!(
            health_reason(&f, today),
            Some(HealthReason::MilestoneLate {
                position: 3,
                due: d(2026, 12, 7),
                agreed: true
            })
        );
        // An un-agreed planned end is late for the studio and nothing for the client.
        f.milestones = &m[..2];
        assert_eq!(health(&f, today), Health::Late);
        assert_eq!(client_late(&f, today), None);
        f.milestones = &m[..1];
        assert_eq!(
            health_reason(&f, today),
            Some(HealthReason::DateChangeWaiting)
        );
        f.pending_date_change = false;
        assert_eq!(
            health_reason(&f, today),
            Some(HealthReason::MilestoneOverrun {
                position: 1,
                planned_end: d(2026, 12, 4)
            })
        );
        assert_eq!(health_reason(&f, d(2026, 12, 4)), None);
        f.milestones = &m;
        assert_eq!(next_milestone(&f).map(|m| m.position), Some(3));
    }

    #[test]
    fn a_version_the_plan_expects_after_its_agreed_date_is_at_risk() {
        let today = d(2026, 12, 2);
        let work = |position, end| {
            ms(
                position,
                Internal,
                InProgress,
                d(2026, 12, 1),
                d(2026, 12, end),
                None,
            )
        };
        let hero = ms(
            2,
            Review,
            NotStarted,
            d(2026, 12, 3),
            d(2026, 12, 4),
            Some(d(2026, 12, 4)),
        );
        let m = [work(1, 7), hero, work(3, 20)];
        let f = facts(PlanStatus::Confirmed, &m);
        assert_eq!(
            health_reason(&f, today),
            Some(HealthReason::VersionAfterAgreed {
                position: 2,
                agreed: d(2026, 12, 4),
                expected: d(2026, 12, 7),
            })
        );
        assert_eq!(health(&f, today), Health::AtRisk);
        assert_eq!(client_late(&f, today), None);
        // In time, or the work is done: nothing to say. Work after the review is not for it.
        let m = [work(1, 4), hero, work(3, 20)];
        assert_eq!(
            health(&facts(PlanStatus::Confirmed, &m), today),
            Health::OnTrack
        );
        let mut done = work(1, 7);
        done.status = Done;
        let m = [done, hero];
        assert_eq!(
            health(&facts(PlanStatus::Confirmed, &m), today),
            Health::OnTrack
        );
        // Work that fed an earlier review is not for this one.
        let first = ms(2, Review, NotStarted, d(2026, 12, 3), d(2026, 12, 30), None);
        let m = [
            work(1, 7),
            first,
            MilestoneFacts {
                position: 4,
                ..hero
            },
        ];
        assert_eq!(
            health(&facts(PlanStatus::Confirmed, &m), today),
            Health::OnTrack
        );
    }

    #[test]
    fn pending_date_change_is_at_risk() {
        let m = [ms(
            1,
            Delivery,
            NotStarted,
            d(2026, 12, 1),
            d(2026, 12, 20),
            Some(d(2026, 12, 20)),
        )];
        let mut f = facts(PlanStatus::Confirmed, &m);
        assert_eq!(health(&f, d(2026, 12, 2)), Health::OnTrack);
        f.pending_date_change = true;
        assert_eq!(health(&f, d(2026, 12, 2)), Health::AtRisk);
    }

    #[test]
    fn done_milestones_never_make_a_project_late() {
        let m = [
            ms(
                1,
                Review,
                Done,
                d(2026, 12, 1),
                d(2026, 12, 5),
                Some(d(2026, 12, 5)),
            ),
            ms(2, Internal, Done, d(2026, 12, 1), d(2026, 12, 3), None),
            ms(
                3,
                Delivery,
                NotStarted,
                d(2026, 12, 6),
                d(2026, 12, 30),
                Some(d(2026, 12, 30)),
            ),
        ];
        assert_eq!(
            health(&facts(PlanStatus::Confirmed, &m), d(2026, 12, 20)),
            Health::OnTrack
        );
    }

    #[test]
    fn a_delivered_project_is_never_late_or_at_risk() {
        // QA B-13: once the final delivery is done, leftover open milestones do not keep it "Late".
        let m = [
            ms(
                1,
                Review,
                InProgress,
                d(2026, 12, 1),
                d(2026, 12, 5),
                Some(d(2026, 12, 5)),
            ),
            ms(
                2,
                Delivery,
                Done,
                d(2026, 12, 6),
                d(2026, 12, 10),
                Some(d(2026, 12, 10)),
            ),
        ];
        let mut f = facts(PlanStatus::Confirmed, &m);
        f.pending_date_change = true;
        assert_eq!(health(&f, d(2027, 1, 1)), Health::OnTrack);
    }

    #[test]
    fn unconfirmed_client_facing_milestones_are_due_on_their_planned_end() {
        let m = [ms(
            1,
            Review,
            NotStarted,
            d(2026, 12, 1),
            d(2026, 12, 5),
            None,
        )];
        let mut f = facts(PlanStatus::Draft, &m);
        f.ever_sent = true;
        assert_eq!(health(&f, d(2026, 12, 6)), Health::Late);
        f.plan = PlanStatus::Sent;
        assert_eq!(health(&f, d(2026, 12, 6)), Health::Late);
    }

    #[test]
    fn a_never_sent_draft_is_never_late() {
        // Review P-3: nothing was promised yet; an overrun is the studio's own signal (At risk).
        let m = [
            ms(1, Review, NotStarted, d(2026, 12, 1), d(2026, 12, 5), None),
            ms(
                2,
                Delivery,
                NotStarted,
                d(2026, 12, 6),
                d(2026, 12, 8),
                None,
            ),
        ];
        let f = facts(PlanStatus::Draft, &m);
        assert_eq!(health(&f, d(2026, 12, 20)), Health::AtRisk);
        assert_eq!(client_late(&f, d(2026, 12, 20)), None);
    }

    #[test]
    fn client_late_is_about_missed_agreed_dates_only() {
        // Review P-3: an internal overrun is a studio-only signal.
        let m = [
            ms(
                1,
                Internal,
                InProgress,
                d(2026, 12, 1),
                d(2026, 12, 5),
                None,
            ),
            ms(
                2,
                Review,
                NotStarted,
                d(2026, 12, 6),
                d(2026, 12, 10),
                Some(d(2026, 12, 12)),
            ),
            ms(
                3,
                Delivery,
                NotStarted,
                d(2026, 12, 11),
                d(2026, 12, 20),
                Some(d(2026, 12, 20)),
            ),
        ];
        let mut f = facts(PlanStatus::Confirmed, &m);
        assert_eq!(
            health(&f, d(2026, 12, 8)),
            Health::AtRisk,
            "studio sees the internal overrun"
        );
        assert_eq!(client_late(&f, d(2026, 12, 8)), None, "the client does not");
        // A planned end past but before the agreed date is not the client's concern either.
        assert_eq!(client_late(&f, d(2026, 12, 11)), None);
        assert_eq!(client_late(&f, d(2026, 12, 13)), Some((2, d(2026, 12, 12))));
        f.pending_date_change = true;
        assert_eq!(health(&f, d(2026, 12, 8)), Health::AtRisk);
        assert_eq!(
            client_late(&f, d(2026, 12, 8)),
            None,
            "a waiting date change is At risk, which clients never read (owner answer 5)"
        );
    }

    #[test]
    fn client_late_of_a_reopened_plan_counts_agreed_dates_only() {
        // A review added after confirmation is not shown to the client until the plan is sent.
        let m = [
            ms(1, Review, NotStarted, d(2026, 12, 1), d(2026, 12, 3), None),
            ms(
                2,
                Delivery,
                NotStarted,
                d(2026, 12, 6),
                d(2026, 12, 20),
                Some(d(2026, 12, 20)),
            ),
        ];
        let mut f = facts(PlanStatus::Draft, &m);
        f.ever_sent = true;
        f.ever_confirmed = true;
        assert_eq!(client_late(&f, d(2026, 12, 8)), None);
        assert_eq!(client_late(&f, d(2026, 12, 21)), Some((2, d(2026, 12, 20))));
    }

    #[test]
    fn a_reopened_plan_stays_in_production_with_a_plan_update() {
        // Review P-2: re-opening a confirmed plan does not throw the project back to Setting up.
        let m = [ms(
            1,
            Delivery,
            NotStarted,
            d(2026, 12, 1),
            d(2026, 12, 20),
            Some(d(2026, 12, 20)),
        )];
        let mut f = facts(PlanStatus::Draft, &m);
        f.ever_sent = true;
        f.ever_confirmed = true;
        assert_eq!(
            (stage(&f), turn(&f), plan_update(&f)),
            (Stage::InProduction, Turn::Studio, Some(PlanUpdate::NotSent))
        );
        f.plan = PlanStatus::Sent;
        assert_eq!(
            (stage(&f), turn(&f), plan_update(&f)),
            (
                Stage::InProduction,
                Turn::Client,
                Some(PlanUpdate::WaitingForClient)
            )
        );
        f.plan = PlanStatus::Confirmed;
        assert_eq!(plan_update(&f), None);
        // Never confirmed: still setting up, and no "update".
        let mut g = facts(PlanStatus::Draft, &m);
        g.ever_sent = true;
        assert_eq!((stage(&g), plan_update(&g)), (Stage::SettingUp, None));
    }

    #[test]
    fn delivered_needs_a_plan_confirmed_at_least_once() {
        // Review B2-7: a Done delivery on a never-confirmed plan is not "Delivered".
        let m = [ms(1, Delivery, Done, d(2026, 12, 1), d(2026, 12, 20), None)];
        let f = facts(PlanStatus::Sent, &m);
        assert_eq!(stage(&f), Stage::SettingUp);
        let mut g = facts(PlanStatus::Draft, &m);
        g.ever_sent = true;
        g.ever_confirmed = true;
        assert_eq!(stage(&g), Stage::Delivered);
    }

    #[test]
    fn stage_and_turn_table() {
        let open = [ms(
            1,
            Delivery,
            NotStarted,
            d(2026, 12, 1),
            d(2026, 12, 20),
            None,
        )];
        let done = [ms(
            1,
            Delivery,
            Done,
            d(2026, 12, 1),
            d(2026, 12, 20),
            Some(d(2026, 12, 20)),
        )];

        let mut f = facts(PlanStatus::Draft, &open);
        assert_eq!((stage(&f), turn(&f)), (Stage::SettingUp, Turn::Studio));
        f.plan = PlanStatus::Sent;
        assert_eq!((stage(&f), turn(&f)), (Stage::SettingUp, Turn::Client));
        f.plan = PlanStatus::Confirmed;
        assert_eq!((stage(&f), turn(&f)), (Stage::InProduction, Turn::Studio));
        f.pending_date_change = true;
        assert_eq!((stage(&f), turn(&f)), (Stage::WithClient, Turn::Client));
        f.pending_date_change = false;
        let held = [ClientReview {
            position: 1,
            feedback_due: d(2026, 12, 20),
        }];
        f.client_reviews = &held;
        assert_eq!((stage(&f), turn(&f)), (Stage::WithClient, Turn::Client));

        let mut g = facts(PlanStatus::Confirmed, &done);
        g.client_reviews = &held;
        assert_eq!(stage(&g), Stage::Delivered);
        assert_eq!(delivery_date(&g), Some(d(2026, 12, 20)));
        assert_eq!(
            delivery_date(&facts(PlanStatus::Draft, &open)),
            Some(d(2026, 12, 20))
        );
    }

    #[test]
    fn client_held_review_is_never_late() {
        // P-3/B-8 (Plan 4 D21): a review milestone 5 days past due, held by the client.
        let m = [
            ms(
                1,
                Review,
                InProgress,
                d(2026, 12, 1),
                d(2026, 12, 5),
                Some(d(2026, 12, 5)),
            ),
            ms(
                2,
                Delivery,
                NotStarted,
                d(2026, 12, 6),
                d(2026, 12, 30),
                Some(d(2026, 12, 30)),
            ),
        ];
        let held = [ClientReview {
            position: 1,
            feedback_due: d(2026, 12, 5),
        }];
        let mut f = facts(PlanStatus::Confirmed, &m);
        f.client_reviews = &held;
        let today = d(2026, 12, 10);
        assert_eq!(health(&f, today), Health::OnTrack);
        assert_eq!(client_late(&f, today), None);
        assert_eq!(turn(&f), Turn::Client);
        assert_eq!(stage(&f), Stage::WithClient);
        assert_eq!(client_overdue_days(&f, today), Some(5));
        assert_eq!(
            client_overdue_days(&f, d(2026, 12, 5)),
            None,
            "due today is not overdue"
        );
    }

    #[test]
    fn studio_late_when_not_yet_shared() {
        let m = [
            ms(
                1,
                Review,
                InProgress,
                d(2026, 12, 1),
                d(2026, 12, 5),
                Some(d(2026, 12, 5)),
            ),
            ms(
                2,
                Delivery,
                NotStarted,
                d(2026, 12, 6),
                d(2026, 12, 30),
                Some(d(2026, 12, 30)),
            ),
        ];
        let f = facts(PlanStatus::Confirmed, &m);
        let today = d(2026, 12, 10);
        assert_eq!(health(&f, today), Health::Late);
        assert!(client_late(&f, today).is_some());
        assert_eq!(turn(&f), Turn::Studio);
        assert_eq!(client_overdue_days(&f, today), None);
        assert_eq!(turn_due(&f), None);
        // Another milestone held by the client does not excuse this one.
        let held = [ClientReview {
            position: 7,
            feedback_due: d(2026, 12, 5),
        }];
        let mut g = facts(PlanStatus::Confirmed, &m);
        g.client_reviews = &held;
        assert_eq!(health(&g, today), Health::Late);
    }

    #[test]
    fn turn_due_is_earliest_feedback_due() {
        let m = [
            ms(1, Review, InProgress, d(2026, 12, 1), d(2026, 12, 5), None),
            ms(2, Review, InProgress, d(2026, 12, 1), d(2026, 12, 8), None),
            ms(
                3,
                Delivery,
                NotStarted,
                d(2026, 12, 9),
                d(2026, 12, 30),
                None,
            ),
        ];
        let held = [
            ClientReview {
                position: 2,
                feedback_due: d(2026, 12, 9),
            },
            ClientReview {
                position: 1,
                feedback_due: d(2026, 12, 6),
            },
        ];
        let mut f = facts(PlanStatus::Confirmed, &m);
        f.client_reviews = &held;
        assert_eq!(turn_due(&f), Some(d(2026, 12, 6)));
        assert_eq!(client_overdue_days(&f, d(2026, 12, 10)), Some(4));
        // A plan waiting for the client is the client's turn with no review due date.
        let mut g = facts(PlanStatus::Sent, &m);
        g.client_reviews = &[];
        assert_eq!(turn_due(&g), None);
        // SPEC-3: with the plan's own due day (the one rule), the turn has a due day.
        assert_eq!(turn_due_with(&g, &[d(2026, 12, 3)]), Some(d(2026, 12, 3)));
        assert_eq!(
            turn_due_with(&f, &[d(2026, 12, 4), d(2026, 12, 8)]),
            Some(d(2026, 12, 4))
        );
        // The studio's turn has no due day, whatever waits.
        let h = facts(PlanStatus::Confirmed, &m);
        assert_eq!(turn_due_with(&h, &[d(2026, 12, 3)]), None);
    }

    fn base(kind: MilestoneKind, agreed: Option<NaiveDate>) -> MilestoneFacts {
        ms(2, kind, NotStarted, d(2026, 12, 1), d(2026, 12, 10), agreed)
    }

    #[test]
    fn edit_effect_table() {
        use EditEffect::*;
        use PlanStatus::*;
        let internal = base(Internal, None);
        let review = base(Review, None);
        let locked = base(Review, Some(d(2026, 12, 12)));

        // Internal edits are always free.
        for plan in [Draft, Sent, Confirmed] {
            let mut after = internal;
            after.planned_end = d(2026, 12, 30);
            after.position = 5;
            assert_eq!(milestone_edit_effect(plan, &internal, &after), Free);
        }

        // Client-facing changes withdraw a sent plan, and only a sent plan.
        let mut moved = review;
        moved.planned_end = d(2026, 12, 11);
        assert_eq!(milestone_edit_effect(Draft, &review, &moved), Free);
        assert_eq!(
            milestone_edit_effect(Sent, &review, &moved),
            WithdrawsSentPlan
        );
        let mut earlier_start = review;
        earlier_start.planned_start = d(2026, 11, 28);
        assert_eq!(
            milestone_edit_effect(Sent, &review, &earlier_start),
            WithdrawsSentPlan
        );
        let mut reordered = review;
        reordered.position = 1;
        assert_eq!(
            milestone_edit_effect(Sent, &review, &reordered),
            WithdrawsSentPlan
        );

        // Agreed dates are locked in both directions.
        for target in [d(2026, 12, 5), d(2026, 12, 20)] {
            let mut after = locked;
            after.agreed_date = Some(target);
            assert_eq!(
                milestone_edit_effect(Confirmed, &locked, &after),
                Refused("date_locked")
            );
        }
        let mut cleared = locked;
        cleared.agreed_date = None;
        assert_eq!(
            milestone_edit_effect(Confirmed, &locked, &cleared),
            Refused("date_locked")
        );

        // Finishing earlier is free; one day past the agreed date is not.
        let mut earlier = locked;
        earlier.planned_end = d(2026, 12, 8);
        assert_eq!(milestone_edit_effect(Confirmed, &locked, &earlier), Free);
        let mut to_agreed = locked;
        to_agreed.planned_end = d(2026, 12, 12);
        assert_eq!(milestone_edit_effect(Confirmed, &locked, &to_agreed), Free);
        let mut beyond = locked;
        beyond.planned_end = d(2026, 12, 13);
        assert_eq!(
            milestone_edit_effect(Confirmed, &locked, &beyond),
            Refused("beyond_agreed_date")
        );

        // Dates must be ordered.
        let mut backwards = review;
        backwards.planned_start = d(2026, 12, 11);
        assert_eq!(
            milestone_edit_effect(Draft, &review, &backwards),
            Refused("bad_dates")
        );

        // Kind changes are structural; Delivery cannot be added or taken away by an edit.
        let mut to_internal = review;
        to_internal.kind = Internal;
        assert_eq!(
            milestone_edit_effect(Confirmed, &review, &to_internal),
            ReopensPlan
        );
        assert_eq!(
            milestone_edit_effect(Sent, &review, &to_internal),
            WithdrawsSentPlan
        );
        assert_eq!(milestone_edit_effect(Draft, &review, &to_internal), Free);
        let mut to_review = internal;
        to_review.kind = Review;
        assert_eq!(
            milestone_edit_effect(Confirmed, &internal, &to_review),
            ReopensPlan
        );
        let delivery = base(Delivery, None);
        let mut not_delivery = delivery;
        not_delivery.kind = Review;
        assert_eq!(
            milestone_edit_effect(Draft, &delivery, &not_delivery),
            Refused("delivery_required")
        );
        let mut new_delivery = review;
        new_delivery.kind = Delivery;
        assert_eq!(
            milestone_edit_effect(Draft, &review, &new_delivery),
            Refused("delivery_required")
        );

        // Adding or removing milestones.
        assert_eq!(structure_edit_effect(Confirmed, Internal), Free);
        assert_eq!(structure_edit_effect(Draft, Review), Free);
        assert_eq!(structure_edit_effect(Sent, Review), WithdrawsSentPlan);
        assert_eq!(structure_edit_effect(Confirmed, Review), ReopensPlan);
        assert_eq!(structure_edit_effect(Confirmed, Delivery), ReopensPlan);
    }

    #[test]
    fn an_edit_can_never_give_a_milestone_an_agreed_date() {
        // Found by the final review: this used to fall through to the database trigger (a 500).
        let review = base(Review, None);
        let mut set = review;
        set.agreed_date = Some(d(2026, 12, 12));
        for plan in [PlanStatus::Draft, PlanStatus::Sent, PlanStatus::Confirmed] {
            assert_eq!(
                milestone_edit_effect(plan, &review, &set),
                EditEffect::Refused("date_locked")
            );
        }
    }

    #[test]
    fn an_agreed_milestone_cannot_be_made_internal_by_an_edit() {
        // Review C-2: this used to erase the agreed date silently; it is a client-approved request now.
        let locked = base(Review, Some(d(2026, 12, 12)));
        let mut to_internal = locked;
        to_internal.kind = Internal;
        for plan in [PlanStatus::Draft, PlanStatus::Sent, PlanStatus::Confirmed] {
            assert_eq!(
                milestone_edit_effect(plan, &locked, &to_internal),
                EditEffect::Refused("date_locked")
            );
        }
    }

    #[test]
    fn a_new_due_date_must_keep_client_facing_order() {
        // Review P-5 / B2-4: ordered on the due date (the agreed date when there is one).
        let r1 = ms(
            1,
            Review,
            NotStarted,
            d(2026, 12, 1),
            d(2026, 12, 5),
            Some(d(2026, 12, 6)),
        );
        let internal = ms(
            2,
            Internal,
            NotStarted,
            d(2026, 12, 1),
            d(2026, 12, 30),
            None,
        );
        let r2 = ms(
            3,
            Review,
            NotStarted,
            d(2026, 12, 6),
            d(2026, 12, 10),
            Some(d(2026, 12, 10)),
        );
        let del = ms(
            4,
            Delivery,
            NotStarted,
            d(2026, 12, 11),
            d(2026, 12, 15),
            Some(d(2026, 12, 15)),
        );
        let all = [r1, internal, r2, del];
        assert!(due_fits_client_order(&all, 3, d(2026, 12, 12)));
        assert!(
            due_fits_client_order(&all, 3, d(2026, 12, 15)),
            "the same day as the next is fine"
        );
        assert!(
            !due_fits_client_order(&all, 3, d(2026, 12, 16)),
            "after the final delivery"
        );
        assert!(due_fits_client_order(&all, 3, d(2026, 12, 6)));
        assert!(
            !due_fits_client_order(&all, 3, d(2026, 12, 5)),
            "before the agreed date of the review before it"
        );
        assert!(
            due_fits_client_order(&all, 4, d(2027, 1, 30)),
            "nothing after the delivery"
        );
        // The internal milestone between the reviews (due Dec 30) is not a neighbour.
        assert!(due_fits_client_order(&all, 3, d(2026, 12, 7)));
    }

    #[test]
    fn placeholder_dates_never_make_the_studio_health_worse() {
        // Review P3-8: a template's dates are not a plan yet.
        let mut internal = ms(
            0,
            Internal,
            NotStarted,
            d(2026, 12, 1),
            d(2026, 12, 3),
            None,
        );
        let mut review = ms(1, Review, NotStarted, d(2026, 12, 1), d(2026, 12, 4), None);
        internal.dates_placeholder = true;
        review.dates_placeholder = true;
        let m = [internal, review];
        let mut f = facts(PlanStatus::Draft, &m);
        f.ever_sent = true;
        assert_eq!(health(&f, d(2026, 12, 10)), Health::OnTrack);
        // Once someone sets the dates they count.
        let (mut internal_set, mut review_set) = (internal, review);
        internal_set.dates_placeholder = false;
        assert_eq!(
            health(
                &facts(PlanStatus::Draft, &[internal_set, review]),
                d(2026, 12, 10)
            ),
            Health::AtRisk
        );
        review_set.dates_placeholder = false;
        let set = [internal, review_set];
        let mut f = facts(PlanStatus::Draft, &set);
        f.ever_sent = true;
        assert_eq!(health(&f, d(2026, 12, 10)), Health::Late);
    }

    #[test]
    fn client_dates_in_order_follows_positions_and_ignores_internal_ones() {
        // Review P3-5: what a reorder of a confirmed plan must keep.
        let r1 = ms(
            0,
            Review,
            NotStarted,
            d(2026, 12, 1),
            d(2026, 12, 5),
            Some(d(2026, 12, 5)),
        );
        let internal = ms(
            1,
            Internal,
            NotStarted,
            d(2026, 12, 1),
            d(2026, 12, 30),
            None,
        );
        let del = ms(
            2,
            Delivery,
            NotStarted,
            d(2026, 12, 6),
            d(2026, 12, 15),
            Some(d(2026, 12, 15)),
        );
        assert!(client_dates_in_order(&[r1, internal, del]));
        let (mut r1_last, mut del_first) = (r1, del);
        r1_last.position = 2;
        del_first.position = 0;
        assert!(!client_dates_in_order(&[r1_last, internal, del_first]));
        let mut internal_first = internal;
        internal_first.position = -1;
        assert!(client_dates_in_order(&[r1, internal_first, del]));
    }

    #[test]
    fn change_kinds_round_trip() {
        for k in [
            ChangeKind::Move,
            ChangeKind::Remove,
            ChangeKind::MakeInternal,
        ] {
            assert_eq!(ChangeKind::parse(k.as_str()), Some(k));
        }
    }

    #[test]
    fn plan_ready_rules() {
        let r1 = ms(1, Review, NotStarted, d(2026, 12, 1), d(2026, 12, 5), None);
        let r2 = ms(2, Review, NotStarted, d(2026, 12, 6), d(2026, 12, 10), None);
        let del = ms(
            3,
            Delivery,
            NotStarted,
            d(2026, 12, 11),
            d(2026, 12, 15),
            None,
        );
        assert_eq!(check_plan_ready(&[]), Err("empty_plan"));
        assert_eq!(check_plan_ready(&[r1, r2]), Err("delivery_required"));
        let mut del2 = del;
        del2.position = 4;
        assert_eq!(check_plan_ready(&[r1, del, del2]), Err("delivery_required"));
        assert_eq!(check_plan_ready(&[r1, r2, del]), Ok(()));
        // Client-facing dates must not go backwards; internal ones are free.
        let mut late_r1 = r1;
        late_r1.planned_end = d(2026, 12, 12);
        assert_eq!(
            check_plan_ready(&[late_r1, r2, del]),
            Err("dates_out_of_order")
        );
        let mut internal = ms(
            0,
            Internal,
            NotStarted,
            d(2026, 12, 1),
            d(2026, 12, 30),
            None,
        );
        internal.position = 1;
        let mut r1b = r1;
        r1b.position = 2;
        let mut r2b = r2;
        r2b.position = 3;
        let mut delb = del;
        delb.position = 4;
        assert_eq!(check_plan_ready(&[internal, r1b, r2b, delb]), Ok(()));
    }

    #[test]
    fn plan_ready_orders_by_due_date() {
        // Review P-5 / B2-4: a milestone's due date is its agreed date when it has one.
        let r1 = ms(
            1,
            Review,
            NotStarted,
            d(2026, 12, 1),
            d(2026, 12, 5),
            Some(d(2026, 12, 12)),
        );
        let r2 = ms(2, Review, NotStarted, d(2026, 12, 6), d(2026, 12, 10), None);
        let del = ms(
            3,
            Delivery,
            NotStarted,
            d(2026, 12, 11),
            d(2026, 12, 15),
            None,
        );
        assert_eq!(check_plan_ready(&[r1, r2, del]), Err("dates_out_of_order"));
        let mut r2_agreed = r2;
        r2_agreed.agreed_date = Some(d(2026, 12, 12));
        assert_eq!(check_plan_ready(&[r1, r2_agreed, del]), Ok(()));
        // An agreed date can also put a planned-end disorder right.
        let early = ms(1, Review, NotStarted, d(2026, 12, 1), d(2026, 12, 11), None);
        let agreed_later = ms(
            2,
            Review,
            NotStarted,
            d(2026, 12, 6),
            d(2026, 12, 9),
            Some(d(2026, 12, 11)),
        );
        assert_eq!(check_plan_ready(&[early, agreed_later, del]), Ok(()));
    }

    #[test]
    fn task_window_rules() {
        let m = ms(
            1,
            Internal,
            NotStarted,
            d(2026, 12, 1),
            d(2026, 12, 10),
            None,
        );
        assert_eq!(
            check_task_window(&m, d(2026, 12, 1), d(2026, 12, 10)),
            Ok(())
        );
        assert_eq!(
            check_task_window(&m, d(2026, 12, 5), d(2026, 12, 4)),
            Err("bad_dates")
        );
        assert_eq!(
            check_task_window(&m, d(2026, 11, 30), d(2026, 12, 4)),
            Err("task_outside_milestone")
        );
        assert_eq!(
            check_task_window(&m, d(2026, 12, 5), d(2026, 12, 11)),
            Err("task_outside_milestone")
        );
    }

    #[test]
    fn working_day_respects_weekdays_and_holidays() {
        let mon_sat = [
            Weekday::Mon,
            Weekday::Tue,
            Weekday::Wed,
            Weekday::Thu,
            Weekday::Fri,
            Weekday::Sat,
        ];
        let holiday = d(2026, 12, 25); // a Friday
        assert!(is_working_day(d(2026, 12, 14), &mon_sat, &[holiday])); // Monday
        assert!(is_working_day(d(2026, 12, 19), &mon_sat, &[holiday])); // Saturday
        assert!(!is_working_day(d(2026, 12, 20), &mon_sat, &[holiday])); // Sunday
        assert!(!is_working_day(holiday, &mon_sat, &[holiday]));
    }

    #[test]
    fn text_round_trips() {
        for k in [Review, Internal, Delivery] {
            assert_eq!(MilestoneKind::parse(k.as_str()), Some(k));
        }
        assert_eq!(PlanStatus::parse("nonsense"), None);
        assert_eq!(WorkStatus::parse("in_progress"), Some(InProgress));
    }
}
