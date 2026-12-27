//! Delays (owner decision, 18 Dec 2026; docs/superpowers/specs/
//! 2026-12-18-rounds-and-delays-design.md): what the portal suggests when the client answered late
//! or the studio is late, what a person decides about it, and pausing a project.
//!
//! Dates never move by themselves. [`suggestions`] works the suggestions out when they are read
//! (nothing is stored until somebody decides); [`move_dates`], [`keep_dates`] and [`ask_client`]
//! are the decisions, one `date_shifts` row each (0127); [`pause`] and [`resume`] put a project on
//! hold and pick it up again (0126). Every write takes the project lock first
//! (`milestones::lock_project`), so a decision and an edit of the plan never cross.
//!
//! Rules:
//! - **The client is late** (a review's feedback day passed): the open steps from the late one on
//!   move by the working days it was late, agreed dates too (a new reason the agreed-date rule
//!   accepts: the delay is the client's), and the client reads it in their history and is
//!   emailed. Days already moved for the same review, and the paused days, do not count again.
//! - **The studio is late** (a client-facing step not done past its due day): the person picks
//!   the day it now comes. When nobody agreed a date in range, the steps move at once; else the
//!   agreed ones go to the client as one grouped request (owner answer 2), which they approve with
//!   one press (a Lead may record an answer given on a call instead), and every step moves then:
//!   until the client says yes, nothing moves.
//! - **Pause**: the client is always told (owner answer 3). On resume the open dates, agreed ones
//!   and open feedback days included, may move by the working days it was paused.
//! - What the client is told of a move is what they see move (`Ground::client_moves`): while a plan
//!   is being changed after it was sent they read the plan they were last sent (review P-14), so
//!   steps, names and dates they were never sent stay out of their history and email.
//! - Refusals: `plan_sent` (the client is confirming a snapshot), `date_change_pending` (a step in
//!   range waits for the client's answer already), `paused`, `not_late` / `too_many_days` /
//!   `not_suggested` (what was asked is not what the portal suggests), and `plan_shift`'s own.

use std::collections::HashMap;

use chrono::{DateTime, NaiveDate, Utc};
use domain::delays::{
    Cause, Outcome, PauseSpan, Scope, Step, StepMove, late_days, paused_days, plan_shift,
    shift_working, studio_late, working_days_after,
};
use domain::ids::{DateChangeId, MilestoneId, ProjectId, UserId};
use domain::on_behalf::Agreement;
use domain::planning::{PlanStatus, ProjectFacts, Stage, WorkStatus, stage, today_ist};
use domain::principal::Side;
use domain::review::ReviewState;
use domain::schedule::{Calendar as DayCalendar, Span};
use serde_json::{Value, json};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::audit::{AuditEntry, record};
use crate::history::{HistoryKind, NewHistory};
use crate::milestones::{
    MilestoneClientRow, MilestoneRow, allowing_agreed_change, list_client, list_studio,
    lock_project,
};

// ---------------------------------------------------------------------------------------------
// Reading
// ---------------------------------------------------------------------------------------------

/// The studio calendar as the day arithmetic takes it.
struct Days {
    weekdays: Vec<chrono::Weekday>,
    holidays: Vec<NaiveDate>,
}

impl Days {
    fn cal(&self) -> DayCalendar<'_> {
        DayCalendar {
            weekdays: &self.weekdays,
            holidays: &self.holidays,
        }
    }
}

async fn days_of(conn: &mut PgConnection) -> Result<Days, sqlx::Error> {
    let c = crate::calendar::get(conn).await?;
    Ok(Days {
        weekdays: c.weekdays,
        holidays: c.holidays.into_iter().map(|(d, _)| d).collect(),
    })
}

fn step_of(m: &MilestoneRow, work: &HashMap<Uuid, NaiveDate>) -> Step {
    Step {
        work_from: work.get(&m.id.as_uuid()).copied(),
        id: m.id.as_uuid(),
        position: m.position,
        kind: m.kind,
        status: m.status,
        start: m.planned_start,
        end: m.planned_end,
        agreed: m.agreed_date,
        dates_placeholder: m.dates_placeholder,
    }
}

/// A pause of a project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PauseRow {
    pub id: Uuid,
    pub paused_on: NaiveDate,
    pub paused_at: DateTime<Utc>,
    pub reason: Option<String>,
    pub resumed_on: Option<NaiveDate>,
    pub working_days: Option<i32>,
    pub dates_moved: Option<bool>,
}

type PauseTuple = (
    Uuid,
    NaiveDate,
    DateTime<Utc>,
    Option<String>,
    Option<NaiveDate>,
    Option<i32>,
    Option<bool>,
);

/// The project's pauses, oldest first (both sides read them).
pub async fn pauses(
    conn: &mut PgConnection,
    project: ProjectId,
) -> Result<Vec<PauseRow>, sqlx::Error> {
    let rows: Vec<PauseTuple> = sqlx::query_as(
        "select id, paused_on, paused_at, reason, resumed_on, working_days, dates_moved \
         from app.project_pauses where project_id = $1 order by paused_on, paused_at, id",
    )
    .bind(project.as_uuid())
    .fetch_all(conn)
    .await?;
    Ok(rows
        .into_iter()
        .map(
            |(id, paused_on, paused_at, reason, resumed_on, days, moved)| PauseRow {
                id,
                paused_on,
                paused_at,
                reason,
                resumed_on,
                working_days: days,
                dates_moved: moved,
            },
        )
        .collect())
}

/// The open pause of each project the caller sees (or of `only`): `(paused_on, reason)`.
pub async fn open_pauses(
    conn: &mut PgConnection,
    only: Option<&[Uuid]>,
) -> Result<HashMap<Uuid, (NaiveDate, Option<String>)>, sqlx::Error> {
    let rows: Vec<(Uuid, NaiveDate, Option<String>)> = sqlx::query_as(
        "select project_id, paused_on, reason from app.project_pauses \
         where resumed_at is null and ($1::uuid[] is null or project_id = any($1))",
    )
    .bind(only)
    .fetch_all(conn)
    .await?;
    Ok(rows.into_iter().map(|(p, on, r)| (p, (on, r))).collect())
}

/// Every pause of each project the caller sees (or of `only`), oldest first, with its reason.
pub async fn all_pauses(
    conn: &mut PgConnection,
    only: Option<&[Uuid]>,
) -> Result<Vec<(Uuid, PauseSpan, Option<String>)>, sqlx::Error> {
    let rows: Vec<(Uuid, NaiveDate, Option<NaiveDate>, Option<String>)> = sqlx::query_as(
        "select project_id, paused_on, resumed_on, reason from app.project_pauses \
         where $1::uuid[] is null or project_id = any($1) \
         order by project_id, paused_on, paused_at, id",
    )
    .bind(only)
    .fetch_all(conn)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(project, from, until, reason)| (project, PauseSpan { from, until }, reason))
        .collect())
}

/// The pauses of each project the caller sees (or of `only`), for what counts days.
pub async fn pause_spans(
    conn: &mut PgConnection,
    only: Option<&[Uuid]>,
) -> Result<HashMap<Uuid, Vec<PauseSpan>>, sqlx::Error> {
    let mut out: HashMap<Uuid, Vec<PauseSpan>> = HashMap::new();
    for (project, span, _) in all_pauses(conn, only).await? {
        out.entry(project).or_default().push(span);
    }
    Ok(out)
}

fn spans(pauses: &[PauseRow]) -> Vec<PauseSpan> {
    pauses
        .iter()
        .map(|p| PauseSpan {
            from: p.paused_on,
            until: p.resumed_on,
        })
        .collect()
}

/// What the portal suggests, as the banner reads it. Studio only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Suggestion {
    pub cause: Cause,
    /// The review version (client late) or the milestone (studio late).
    pub subject: Uuid,
    /// The step that is late, and where the shift starts.
    pub milestone: MilestoneId,
    pub milestone_name: String,
    /// The version's client number (client late).
    pub client_number: Option<i32>,
    /// The day that was missed.
    pub due_on: NaiveDate,
    /// Client late: the day the late answer arrived; `None` while it is still awaited.
    pub arrived_on: Option<NaiveDate>,
    /// Working days to move by now: late days less what was already moved or kept.
    pub days: u32,
    /// Studio late: the day the step is now expected (the studio note's, else the next working
    /// day); `days` takes it there.
    pub expected_on: Option<NaiveDate>,
    /// The moves of "Move dates" (from here, delivery too).
    pub moves: Vec<StepMove>,
    /// The moves of "Move only steps before delivery", or why it is not offered.
    pub before_delivery: Result<Vec<StepMove>, &'static str>,
    /// Why nothing can be moved now (`plan_sent`, `date_change_pending`), when so.
    pub blocked: Option<&'static str>,
    /// Studio late on agreed dates: the client approves the move (owner answer 2).
    pub asks_client: bool,
    /// The client was sent a plan, so they are told when one of their dates moves.
    pub tells_client: bool,
}

/// Days decided for one subject so far: `(moved or kept, by due day)`.
async fn decided(
    conn: &mut PgConnection,
    project: ProjectId,
) -> Result<Vec<(String, Uuid, NaiveDate, i32)>, sqlx::Error> {
    sqlx::query_as(
        // An ask decides nothing by itself: while it waits the pending request holds the
        // suggestion back, and when the client says no the studio is still late.
        "select cause, subject_id, due_on, days from app.date_shifts \
         where project_id = $1 and outcome <> 'asked'",
    )
    .bind(project.as_uuid())
    .fetch_all(conn)
    .await
}

async fn pending_changes(
    conn: &mut PgConnection,
    project: ProjectId,
) -> Result<Vec<Uuid>, sqlx::Error> {
    sqlx::query_scalar(
        "select milestone_id from app.date_change_requests \
         where project_id = $1 and status = 'pending' and milestone_id is not null",
    )
    .bind(project.as_uuid())
    .fetch_all(conn)
    .await
}

/// A late answer that arrived and nobody settled.
#[derive(Debug, Clone, Copy, sqlx::FromRow)]
struct Arrival {
    version: Uuid,
    milestone: Uuid,
    client_number: Option<i32>,
    expected: NaiveDate,
    arrived: NaiveDate,
}

async fn late_arrivals(
    conn: &mut PgConnection,
    project: ProjectId,
) -> Result<Vec<Arrival>, sqlx::Error> {
    sqlx::query_as(
        "select f.version_id as version, v.milestone_id as milestone, v.client_number, \
                f.expected_on as expected, f.arrived_on as arrived \
         from app.client_delay_flags f join app.versions v on v.id = f.version_id \
         where f.project_id = $1 and f.source = 'auto' and f.settled_at is null \
           and not exists (select 1 from app.date_change_requests r \
                           where r.project_id = f.project_id and r.requested_at >= f.created_at) \
           and not exists (select 1 from app.plan_snapshots s \
                           where s.project_id = f.project_id and s.sent_at >= f.created_at) \
         order by f.arrived_on, f.id",
    )
    .bind(project.as_uuid())
    .fetch_all(conn)
    .await
}

/// Everything a suggestion is worked out from, read under the caller's RLS context.
struct Ground {
    plan: PlanStatus,
    ever_sent: bool,
    ever_confirmed: bool,
    milestones: Vec<MilestoneRow>,
    /// The steps as the client reads them now.
    client: Vec<MilestoneClientRow>,
    days: Days,
    pauses: Vec<PauseRow>,
    decided: Vec<(String, Uuid, NaiveDate, i32)>,
    pending: Vec<Uuid>,
    reviews: Vec<crate::review_state::MilestoneReview>,
    arrivals: Vec<Arrival>,
    expected: Option<NaiveDate>,
    /// The IST day the suggestion is for.
    today: NaiveDate,
    /// Per milestone, the earliest start of its tasks that have begun (T6).
    work_from: HashMap<Uuid, NaiveDate>,
}

/// Per milestone of `project`, the earliest start of its tasks that have begun (in progress or
/// done): no shift moves the milestone's start past it (T6).
async fn work_started(
    conn: &mut PgConnection,
    project: ProjectId,
) -> Result<HashMap<Uuid, NaiveDate>, sqlx::Error> {
    let rows: Vec<(Uuid, NaiveDate)> = sqlx::query_as(
        "select milestone_id, min(planned_start) from app.tasks \
         where project_id = $1 and status <> 'not_started' group by milestone_id",
    )
    .bind(project.as_uuid())
    .fetch_all(conn)
    .await?;
    Ok(rows.into_iter().collect())
}

async fn ground(
    conn: &mut PgConnection,
    project: ProjectId,
    today: NaiveDate,
) -> Result<Option<Ground>, sqlx::Error> {
    let row: Option<(String, bool, bool, bool)> = sqlx::query_as(
        "select p.plan_status, p.archived_at is not null, \
                p.plan_status <> 'draft' \
                    or exists (select 1 from app.plan_snapshots s where s.project_id = p.id), \
                p.plan_status = 'confirmed' \
                    or exists (select 1 from app.plan_snapshots s \
                               where s.project_id = p.id and s.confirmed_at is not null) \
         from app.projects p where p.id = $1",
    )
    .bind(project.as_uuid())
    .fetch_optional(&mut *conn)
    .await?;
    let Some((plan, archived, ever_sent, ever_confirmed)) = row else {
        return Ok(None);
    };
    if archived {
        return Ok(None);
    }
    let expected: Option<NaiveDate> = sqlx::query_scalar(
        "select expected_on from app.studio_notes where project_id = $1 \
         order by posted_at desc, id desc limit 1",
    )
    .bind(project.as_uuid())
    .fetch_optional(&mut *conn)
    .await?
    .flatten();
    Ok(Some(Ground {
        plan: PlanStatus::parse(&plan).unwrap_or(PlanStatus::Draft),
        ever_sent,
        ever_confirmed,
        milestones: list_studio(conn, project).await?,
        client: list_client(conn, project).await?,
        days: days_of(conn).await?,
        pauses: pauses(conn, project).await?,
        decided: decided(conn, project).await?,
        pending: pending_changes(conn, project).await?,
        reviews: crate::review_state::for_project(conn, project, Side::Studio).await?,
        arrivals: late_arrivals(conn, project).await?,
        expected,
        today,
        work_from: work_started(conn, project).await?,
    }))
}

impl Ground {
    fn steps(&self) -> Vec<Step> {
        self.milestones
            .iter()
            .map(|m| step_of(m, &self.work_from))
            .collect()
    }

    fn paused(&self) -> bool {
        self.pauses.iter().any(|p| p.resumed_on.is_none())
    }

    /// Working days already decided (moved or kept) for `subject` and `due`.
    fn covered(&self, cause: Cause, subject: Uuid, due: Option<NaiveDate>) -> u32 {
        self.decided
            .iter()
            .filter(|(c, s, d, _)| {
                c == cause.as_str() && *s == subject && due.is_none_or(|due| *d == due)
            })
            .map(|(.., days)| u32::try_from(*days).unwrap_or(0))
            .sum()
    }

    /// The step as the client reads it, when they were sent it.
    fn client_step(&self, id: Uuid) -> Option<&MilestoneClientRow> {
        self.client.iter().find(|r| r.id.as_uuid() == id)
    }

    /// The client-safe lines of a move: the steps whose day moves in what the client reads, under
    /// the names they read. While a sent plan is being changed (Draft) only agreed dates are live
    /// for them: the others stay the snapshot's, and new steps are not there at all.
    fn client_moves(&self, moves: &[StepMove]) -> Vec<Value> {
        moves
            .iter()
            .filter_map(|m| {
                let r = self
                    .client_step(m.milestone_id)
                    .filter(|r| r.kind.client_facing())?;
                let live = m.agreed_from.is_some() || self.plan != PlanStatus::Draft;
                let (from, to) = (r.due_date.filter(|_| live)?, m.due_to());
                (from != to).then(|| {
                    json!({
                        "milestone_name": r.name, "kind": r.kind, "from": from, "to": to,
                    })
                })
            })
            .collect()
    }

    fn blocked(&self, moves: &[StepMove]) -> Option<&'static str> {
        if self.plan == PlanStatus::Sent {
            return Some("plan_sent");
        }
        if moves.iter().any(|m| self.pending.contains(&m.milestone_id)) {
            return Some("date_change_pending");
        }
        None
    }

    fn suggestion(
        &self,
        cause: Cause,
        subject: Uuid,
        m: &MilestoneRow,
        due_on: NaiveDate,
        days: u32,
    ) -> Option<Suggestion> {
        let steps = self.steps();
        let cal = self.days.cal();
        let moves = plan_shift(&steps, m.position, days, Scope::FromHere, &cal).ok()?;
        let before_delivery = plan_shift(&steps, m.position, days, Scope::BeforeDelivery, &cal);
        Some(Suggestion {
            cause,
            subject,
            milestone: m.id,
            milestone_name: m.name.clone(),
            client_number: None,
            due_on,
            arrived_on: None,
            days,
            expected_on: None,
            blocked: self.blocked(&moves),
            asks_client: cause == Cause::StudioLate
                && moves
                    .iter()
                    .any(|s| s.kind.client_facing() && s.agreed_from.is_some()),
            tells_client: !self.client_moves(&moves).is_empty(),
            moves,
            before_delivery,
        })
    }

    /// `client_today`: the client's own day ([`client_today`]); their review is late only once its
    /// feedback day is over on it (D15).
    fn all(&self, today: NaiveDate, client_today: NaiveDate) -> Vec<Suggestion> {
        if self.paused() {
            return Vec::new();
        }
        let cal = self.days.cal();
        let spans = spans(&self.pauses);
        let by_id: HashMap<Uuid, &MilestoneRow> = self
            .milestones
            .iter()
            .map(|m| (m.id.as_uuid(), m))
            .collect();
        let mut out = Vec::new();

        // The client is late: answers that arrived late, then reviews still awaited.
        let mut seen: Vec<Uuid> = Vec::new();
        for a in &self.arrivals {
            let Some(m) = by_id.get(&a.milestone) else {
                continue;
            };
            seen.push(a.version);
            let covered = self.covered(Cause::ClientLate, a.version, None);
            let days = late_days(a.expected, a.arrived, &spans, covered, &cal);
            if days == 0 {
                continue;
            }
            if let Some(mut s) = self.suggestion(Cause::ClientLate, a.version, m, a.expected, days)
            {
                s.arrived_on = Some(a.arrived);
                s.client_number = a.client_number;
                out.push(s);
            }
        }
        for r in &self.reviews {
            let (ReviewState::WithClient, Some(version), Some(due)) =
                (r.state, r.current_version, r.feedback_due_on)
            else {
                continue;
            };
            if seen.contains(&version.as_uuid()) || client_today <= due {
                continue;
            }
            let Some(m) = by_id.get(&r.milestone_id.as_uuid()) else {
                continue;
            };
            let covered = self.covered(Cause::ClientLate, version.as_uuid(), None);
            let days = late_days(due, client_today, &spans, covered, &cal);
            if days == 0 {
                continue;
            }
            if let Some(mut s) = self.suggestion(Cause::ClientLate, version.as_uuid(), m, due, days)
            {
                s.client_number = r.client_number;
                out.push(s);
            }
        }

        // The studio is late: the first late step only (moving it moves the later ones).
        let facts: Vec<_> = self.milestones.iter().map(MilestoneRow::facts).collect();
        let held: Vec<domain::planning::ClientReview> = self
            .reviews
            .iter()
            .filter(|r| r.state == ReviewState::WithClient)
            .filter_map(|r| {
                Some(domain::planning::ClientReview {
                    position: r.position,
                    feedback_due: r.feedback_due_on?,
                })
            })
            .collect();
        let pf = ProjectFacts {
            plan: self.plan,
            milestones: &facts,
            pending_date_change: !self.pending.is_empty(),
            client_reviews: &held,
            ever_sent: self.ever_sent,
            ever_confirmed: self.ever_confirmed,
            on_hold: false,
        };
        // One already decided about (kept) or asked about does not hide the next.
        let undecided = studio_late(&pf, today)
            .into_iter()
            .filter_map(|pos| self.milestones.iter().find(|m| m.position == pos))
            .find(|m| {
                let due = m.agreed_date.unwrap_or(m.planned_end);
                !self.pending.contains(&m.id.as_uuid())
                    && self.covered(Cause::StudioLate, m.id.as_uuid(), Some(due)) == 0
            });
        if let Some(m) = undecided {
            let due = m.agreed_date.unwrap_or(m.planned_end);
            let soonest = shift_working(today, 1, &cal);
            let expected = self
                .expected
                .filter(|e| *e > due && *e >= today)
                .unwrap_or(soonest);
            let days = working_days_after(due, expected, &cal);
            if let Some(mut s) = self.suggestion(Cause::StudioLate, m.id.as_uuid(), m, due, days) {
                s.expected_on = Some(expected);
                out.push(s);
            }
        }
        out
    }
}

/// Per project (of `projects`, else every one the caller reads), the stored time zones of its
/// active client members who may answer: send feedback or approve (with "anyone at the client"
/// sending, whoever may comment). `None` for a member with no zone stored (IST). The zones are
/// read through `app.client_time_zones` (round 3, 4.4), so a client reads their colleagues' as
/// the studio does.
pub async fn answerer_zones(
    conn: &mut PgConnection,
    projects: Option<&[Uuid]>,
) -> Result<HashMap<Uuid, Vec<Option<String>>>, sqlx::Error> {
    let rows: Vec<(Uuid, Option<String>)> = sqlx::query_as(
        "with m as ( \
             select pm.project_id, pm.user_id from app.project_members pm \
             join app.projects p on p.id = pm.project_id \
             join app.users u on u.id = pm.user_id and u.side = 'client' and u.status = 'active' \
             where ($1::uuid[] is null or pm.project_id = any($1)) \
               and pm.status = 'active' and pm.role_id is not null \
               and exists (select 1 from app.role_capabilities rc where rc.role_id = pm.role_id \
                           and (rc.cap_key in ('feedback.send', 'version.approve') \
                                or (rc.cap_key = 'comment.create' \
                                    and p.feedback_send_mode = 'any_member')))) \
         select m.project_id, z.time_zone from m \
         left join app.client_time_zones(array(select distinct user_id from m)) z \
           on z.user_id = m.user_id",
    )
    .bind(projects)
    .fetch_all(conn)
    .await?;
    let mut out: HashMap<Uuid, Vec<Option<String>>> = HashMap::new();
    for (project, zone) in rows {
        out.entry(project).or_default().push(zone);
    }
    Ok(out)
}

/// The client's own day at `now` (owner, 23 Dec 2026: audit D15; round 2, 4.1): the day of the
/// latest-placed of [`answerer_zones`], as `domain::notify::quiet::client_day`. A New York client
/// is not late at 09:20 IST on the day after their due day: it is still their due day. Read in the
/// caller's context; nobody who may answer is IST.
async fn client_today(
    conn: &mut PgConnection,
    project: ProjectId,
    now: DateTime<Utc>,
) -> Result<NaiveDate, sqlx::Error> {
    let zones = answerer_zones(conn, Some(&[project.as_uuid()])).await?;
    Ok(domain::notify::quiet::client_day(
        now,
        zones.values().flatten().map(Option::as_deref),
    ))
}

/// What the portal suggests for the project at `now` (empty when paused, archived or not visible).
pub async fn suggestions(
    conn: &mut PgConnection,
    project: ProjectId,
    now: DateTime<Utc>,
) -> Result<Vec<Suggestion>, sqlx::Error> {
    suggestions_for(conn, project, now, None).await
}

/// [`suggestions`], with the studio's lateness worked out to `expected_on` (the day the person
/// picked in the banner) instead of the studio note's day.
pub async fn suggestions_for(
    conn: &mut PgConnection,
    project: ProjectId,
    now: DateTime<Utc>,
    expected_on: Option<NaiveDate>,
) -> Result<Vec<Suggestion>, sqlx::Error> {
    let today = today_ist(now);
    let Some(mut g) = ground(conn, project, today).await? else {
        return Ok(Vec::new());
    };
    if expected_on.is_some() {
        g.expected = expected_on;
    }
    let client = client_today(conn, project, now).await?;
    Ok(g.all(today, client))
}

// ---------------------------------------------------------------------------------------------
// Writing the moves
// ---------------------------------------------------------------------------------------------

fn move_json(m: &StepMove) -> Value {
    serde_json::to_value(m).unwrap_or(Value::Null)
}

/// Shift the tasks of `milestone` that are not done by `days` working days (a task that has
/// started keeps its start), auditing each as a schedule change would.
#[allow(clippy::too_many_arguments)]
async fn shift_tasks(
    conn: &mut PgConnection,
    project: ProjectId,
    milestone: Uuid,
    days: u32,
    cal: &DayCalendar<'_>,
    source: &'static str,
    by: UserId,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    let tasks: Vec<(Uuid, String, NaiveDate, NaiveDate, Option<Uuid>)> = sqlx::query_as(
        "select id, status, planned_start, planned_end, assignee_user_id from app.tasks \
         where milestone_id = $1 and status <> 'done' order by position",
    )
    .bind(milestone)
    .fetch_all(&mut *conn)
    .await?;
    for (id, status, start, end, assignee) in tasks {
        let new_start = if status == WorkStatus::InProgress.as_str() {
            start
        } else {
            shift_working(start, days, cal)
        };
        let new_end = shift_working(end, days, cal).max(new_start);
        sqlx::query("update app.tasks set planned_start = $2, planned_end = $3 where id = $1")
            .bind(id)
            .bind(new_start)
            .bind(new_end)
            .execute(&mut *conn)
            .await?;
        record(
            conn,
            AuditEntry {
                actor: Some(by),
                preview_of: None,
                action: "task.updated",
                target_type: "task",
                target_id: Some(id),
                data: json!({
                    "project": project,
                    "source": source,
                    "before": { "start": start, "end": end, "assignee": assignee },
                    "after": { "start": new_start, "end": new_end, "assignee": assignee },
                }),
                at: now,
            },
        )
        .await?;
    }
    Ok(())
}

/// Write `moves` (milestones with their tasks), agreed dates included when `agreed` (a reason the
/// agreed-date rule accepts: the client's own delay, or a pause they were told about), each
/// audited as `milestone.updated` with `source = "delay"` so the people on them hear of it.
#[allow(clippy::too_many_arguments)]
async fn apply_moves(
    conn: &mut PgConnection,
    project: ProjectId,
    moves: &[StepMove],
    rows: &[MilestoneRow],
    days: u32,
    cal: &DayCalendar<'_>,
    by: UserId,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    allowing_agreed_change(conn, async |c| {
        // Latest first: an agreed date never passes the one after it while others still wait.
        for m in moves.iter().rev() {
            if let Some(row) = rows.iter().find(|r| r.id.as_uuid() == m.milestone_id) {
                write_move(c, project, m, row, days, cal, ("delay", None), by, now).await?;
            }
        }
        Ok(())
    })
    .await
}

/// Write one step's move with its tasks, and audit it from `(source, request)`. Whether its dates
/// are a template's nobody set yet stays as it was: a shift sets no date. The change window is
/// open.
#[allow(clippy::too_many_arguments)]
async fn write_move(
    c: &mut PgConnection,
    project: ProjectId,
    m: &StepMove,
    row: &MilestoneRow,
    days: u32,
    cal: &DayCalendar<'_>,
    (source, request): (&'static str, Option<DateChangeId>),
    by: UserId,
    now: DateTime<Utc>,
) -> Result<NaiveDate, sqlx::Error> {
    // T6: never past the start of work that has begun on the step, whatever the plan said (an
    // ask is landed days after it was planned).
    let work: Option<NaiveDate> = sqlx::query_scalar(
        "select min(planned_start) from app.tasks \
         where milestone_id = $1 and status <> 'not_started'",
    )
    .bind(m.milestone_id)
    .fetch_one(&mut *c)
    .await?;
    let m = &StepMove {
        start_to: domain::delays::kept_start(m.start_to, work),
        ..*m
    };
    sqlx::query(
        "update app.milestones set planned_start = $2, planned_end = $3, agreed_date = $4 \
         where id = $1",
    )
    .bind(m.milestone_id)
    .bind(m.start_to)
    .bind(m.end_to)
    .bind(m.agreed_to)
    .execute(&mut *c)
    .await?;
    shift_tasks(c, project, m.milestone_id, days, cal, source, by, now).await?;
    let mut data = json!({
        "project": project,
        "source": source,
        "before": {
            "name": row.name, "kind": row.kind,
            "planned_start": m.start_from, "planned_end": m.end_from,
            "agreed_date": m.agreed_from,
        },
        "after": {
            "name": row.name, "kind": row.kind,
            "planned_start": m.start_to, "planned_end": m.end_to,
            "agreed_date": m.agreed_to,
        },
    });
    if let Some(request) = request {
        data["extended_by_approval"] = json!(request);
    }
    record(
        c,
        AuditEntry {
            actor: Some(by),
            preview_of: None,
            action: "milestone.updated",
            target_type: "milestone",
            target_id: Some(m.milestone_id),
            data,
            at: now,
        },
    )
    .await?;
    Ok(m.start_to)
}

/// What an ask planned: its working days and every step's move. The client's own decision reads
/// it too, inside the change window (0127).
async fn asked_moves(
    c: &mut PgConnection,
    project: ProjectId,
    group: Uuid,
) -> Result<(u32, Vec<StepMove>), sqlx::Error> {
    let row: Option<(i32, Value)> = sqlx::query_as(
        "select days, moves from app.date_shifts where project_id = $1 and group_id = $2",
    )
    .bind(project.as_uuid())
    .bind(group)
    .fetch_optional(c)
    .await?;
    Ok(row.map_or_else(
        || (0, Vec::new()),
        |(days, moves)| {
            (
                u32::try_from(days).unwrap_or(0),
                serde_json::from_value(moves).unwrap_or_default(),
            )
        },
    ))
}

/// Land one step where the ask planned it, when it still stands where the ask found it: its own
/// dates, and its tasks by the ask's working days. `None` (somebody changed it since, or finished
/// it) writes nothing. The change window is open.
#[allow(clippy::too_many_arguments)]
async fn land_step(
    c: &mut PgConnection,
    project: ProjectId,
    m: &StepMove,
    days: u32,
    request: Option<DateChangeId>,
    by: UserId,
    now: DateTime<Utc>,
) -> Result<Option<Span>, sqlx::Error> {
    let Some(row) = crate::milestones::get(c, MilestoneId(m.milestone_id))
        .await?
        .filter(|r| {
            r.project_id == project
                && r.status != WorkStatus::Done
                && (r.planned_start, r.planned_end) == (m.start_from, m.end_from)
        })
    else {
        return Ok(None);
    };
    let studio: Uuid = sqlx::query_scalar("select studio_id from app.projects where id = $1")
        .bind(project.as_uuid())
        .fetch_one(&mut *c)
        .await?;
    // Through the function a client may call: they are the one who approves.
    let (weekdays, holidays) = crate::calendar::working_days(c, studio).await?;
    let cal = DayCalendar {
        weekdays: &weekdays,
        holidays: &holidays,
    };
    let m = StepMove {
        // Work that began since the ask keeps its start.
        start_to: if row.status == WorkStatus::InProgress {
            row.planned_start
        } else {
            m.start_to
        },
        agreed_from: row.agreed_date,
        agreed_to: row.agreed_date,
        ..*m
    };
    let source = (crate::schedule_change::APPROVAL_SOURCE, request);
    let start = write_move(c, project, &m, &row, days, &cal, source, by, now).await?;
    Ok(Span::new(start, m.end_to))
}

/// The steps of an ask the client has no date on (internal ones, ones nobody agreed): they move
/// when the whole ask is approved, not before, so a "no" leaves every step where it was.
async fn land_rest(
    c: &mut PgConnection,
    project: ProjectId,
    group: Uuid,
    by: UserId,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    let (days, moves) = asked_moves(c, project, group).await?;
    let asked: Vec<Uuid> = sqlx::query_scalar(
        "select milestone_id from app.date_change_requests \
         where group_id = $1 and milestone_id is not null",
    )
    .bind(group)
    .fetch_all(&mut *c)
    .await?;
    for m in moves
        .iter()
        .rev()
        .filter(|m| !asked.contains(&m.milestone_id))
    {
        land_step(c, project, m, days, None, by, now).await?;
    }
    Ok(())
}

/// An approved request of an ask: its step lands where the ask planned it, tasks by the same
/// working days. The last approval of the ask moves the rest too (when its requests are answered
/// one by one; [`decide_group`] moved it already). `None`: the step changed since the ask. The
/// change window is open.
pub(crate) async fn land_asked(
    c: &mut PgConnection,
    project: ProjectId,
    group: Uuid,
    milestone: Uuid,
    request: DateChangeId,
    by: UserId,
    now: DateTime<Utc>,
) -> Result<Option<Span>, sqlx::Error> {
    let (days, moves) = asked_moves(c, project, group).await?;
    let landed = match moves.iter().find(|m| m.milestone_id == milestone) {
        Some(m) => land_step(c, project, m, days, Some(request), by, now).await?,
        None => None,
    };
    if group_is(c, group, &["approved"]).await? {
        land_rest(c, project, group, by, now).await?;
    }
    Ok(landed)
}

/// Whether every request of the ask has one of these statuses.
async fn group_is(
    c: &mut PgConnection,
    group: Uuid,
    statuses: &[&str],
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "select not exists (select 1 from app.date_change_requests \
                            where group_id = $1 and status <> all($2))",
    )
    .bind(group)
    .bind(statuses)
    .fetch_one(c)
    .await
}

/// A move as the person confirmed it.
#[derive(Debug, Clone)]
pub struct MoveInput {
    pub cause: Cause,
    pub subject: Uuid,
    pub days: u32,
    pub scope: Scope,
    /// Studio late: the day the step now comes (the days follow from it).
    pub expected_on: Option<NaiveDate>,
    /// The new due day of each step the dialog showed, to compare under the lock.
    pub shown: Vec<(Uuid, NaiveDate)>,
    pub note: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MoveOutcome {
    /// The `date_shifts` row and the moves.
    Moved {
        shift: Uuid,
        moves: Vec<StepMove>,
    },
    /// The client was asked to approve the agreed dates (studio late); `moves` happen when they do.
    Asked {
        shift: Uuid,
        group: Uuid,
        requests: usize,
        moves: Vec<StepMove>,
    },
    Kept {
        shift: Uuid,
    },
    /// What the dialog showed is not what would move now: the suggestion as it stands.
    Changed,
    Refused(&'static str),
    NotFound,
}

/// The suggestion `input` answers, re-read under the lock; and the moves it makes.
fn matching<'a>(all: &'a [Suggestion], input: &MoveInput) -> Result<&'a Suggestion, &'static str> {
    all.iter()
        .find(|s| s.cause == input.cause && s.subject == input.subject)
        .ok_or("not_suggested")
}

/// Move the dates as a suggestion offers (client late; studio late on steps nobody agreed with
/// the client). Studio late on agreed dates goes through [`ask_client`].
pub async fn move_dates(
    conn: &mut PgConnection,
    project: ProjectId,
    input: &MoveInput,
    by: UserId,
    now: DateTime<Utc>,
) -> Result<MoveOutcome, sqlx::Error> {
    let Some(plan) = lock_project(conn, project).await? else {
        return Ok(MoveOutcome::NotFound);
    };
    let now = crate::history::after_lock(conn, project, now).await?;
    let today = today_ist(now);
    let Some(g) = ground(conn, project, today).await? else {
        return Ok(MoveOutcome::NotFound);
    };
    if g.paused() {
        return Ok(MoveOutcome::Refused("paused"));
    }
    if plan == PlanStatus::Sent {
        return Ok(MoveOutcome::Refused("plan_sent"));
    }
    let all = suggestions(conn, project, now).await?;
    let s = match matching(&all, input) {
        Ok(s) => s,
        Err(code) => return Ok(MoveOutcome::Refused(code)),
    };
    let days = match plan_days(&g, s, input) {
        Ok(d) => d,
        Err(code) => return Ok(MoveOutcome::Refused(code)),
    };
    let row = g
        .milestones
        .iter()
        .find(|m| m.id == s.milestone)
        .map(|m| m.position);
    let Some(position) = row else {
        return Ok(MoveOutcome::NotFound);
    };
    let cal = g.days.cal();
    let moves = match plan_shift(&g.steps(), position, days, input.scope, &cal) {
        Ok(m) => m,
        Err(code) => return Ok(MoveOutcome::Refused(code)),
    };
    if !shown_matches(&moves, &input.shown) {
        return Ok(MoveOutcome::Changed);
    }
    if let Some(code) = g.blocked(&moves) {
        return Ok(MoveOutcome::Refused(code));
    }
    if input.cause == Cause::StudioLate
        && moves
            .iter()
            .any(|m| m.kind.client_facing() && m.agreed_from.is_some())
    {
        return Ok(MoveOutcome::Refused("needs_client"));
    }
    apply_moves(conn, project, &moves, &g.milestones, days, &cal, by, now).await?;
    let shift = insert_shift(
        conn,
        project,
        &ShiftRow {
            cause: input.cause,
            subject_kind: subject_kind(input.cause),
            subject: input.subject,
            due_on: s.due_on,
            days,
            scope: Some(input.scope),
            outcome: Outcome::Moved,
            moves: &moves,
            group: None,
            note: input.note.as_deref(),
        },
        by,
        now,
    )
    .await?;
    // Fewer days than suggested leave the rest to decide.
    if input.cause == Cause::ClientLate && days == s.days {
        settle_flag(conn, input.subject, by, now).await?;
    }
    // The client hears of it when a day they read moved, under the names they read.
    let lines = g.client_moves(&moves);
    if !lines.is_empty() {
        let name = g
            .client_step(s.milestone.as_uuid())
            .map_or(&s.milestone_name, |r| &r.name);
        crate::history::append(
            conn,
            project,
            &NewHistory {
                kind: HistoryKind::DatesShifted,
                actor_side: Side::Studio,
                actor: by,
                on_behalf: None,
                subject: shift,
                happened_on: today,
                facts: json!({
                    "cause": input.cause,
                    "days": days,
                    "milestone_name": name,
                    "due_on": s.due_on,
                    "arrived_on": s.arrived_on,
                    "moves": lines,
                }),
            },
            now,
        )
        .await?;
    }
    record(
        conn,
        AuditEntry {
            actor: Some(by),
            preview_of: None,
            action: "dates.shifted",
            target_type: "project",
            target_id: Some(project.as_uuid()),
            data: json!({
                "shift": shift,
                "cause": input.cause,
                "subject": input.subject,
                "days": days,
                "scope": input.scope,
                "moves": moves.iter().map(move_json).collect::<Vec<_>>(),
            }),
            at: now,
        },
    )
    .await?;
    Ok(MoveOutcome::Moved { shift, moves })
}

/// The working days a confirmed suggestion moves by: the client's late days (no more than
/// suggested), or for the studio the days to the day the person picked.
fn plan_days(g: &Ground, s: &Suggestion, input: &MoveInput) -> Result<u32, &'static str> {
    match input.cause {
        Cause::ClientLate => {
            if input.days == 0 || input.days > s.days {
                Err("not_late")
            } else {
                Ok(input.days)
            }
        }
        Cause::StudioLate => {
            let Some(on) = input.expected_on else {
                return Err("expected_on_required");
            };
            if on < g.today {
                return Err("expected_on_past");
            }
            let days = working_days_after(s.due_on, on, &g.days.cal());
            if days == 0 { Err("not_late") } else { Ok(days) }
        }
        Cause::Pause => Err("not_suggested"),
    }
}

fn shown_matches(moves: &[StepMove], shown: &[(Uuid, NaiveDate)]) -> bool {
    let mut a: Vec<(Uuid, NaiveDate)> =
        moves.iter().map(|m| (m.milestone_id, m.due_to())).collect();
    let mut b = shown.to_vec();
    a.sort();
    b.sort();
    a == b
}

fn subject_kind(cause: Cause) -> &'static str {
    match cause {
        Cause::ClientLate => "version",
        Cause::StudioLate => "milestone",
        Cause::Pause => "pause",
    }
}

struct ShiftRow<'a> {
    cause: Cause,
    subject_kind: &'static str,
    subject: Uuid,
    due_on: NaiveDate,
    days: u32,
    scope: Option<Scope>,
    outcome: Outcome,
    moves: &'a [StepMove],
    group: Option<Uuid>,
    note: Option<&'a str>,
}

async fn insert_shift(
    conn: &mut PgConnection,
    project: ProjectId,
    r: &ShiftRow<'_>,
    by: UserId,
    now: DateTime<Utc>,
) -> Result<Uuid, sqlx::Error> {
    let id = Uuid::now_v7();
    sqlx::query(
        "insert into app.date_shifts (id, studio_id, project_id, cause, subject_kind, subject_id, \
             due_on, days, scope, outcome, moves, group_id, note, decided_by, decided_at) \
         values ($1, app.current_studio_id(), $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14)",
    )
    .bind(id)
    .bind(project.as_uuid())
    .bind(r.cause.as_str())
    .bind(r.subject_kind)
    .bind(r.subject)
    .bind(r.due_on)
    .bind(i32::try_from(r.days).unwrap_or(i32::MAX))
    .bind(r.scope.map(Scope::as_str))
    .bind(r.outcome.as_str())
    .bind(Value::Array(r.moves.iter().map(move_json).collect()))
    .bind(r.group)
    .bind(r.note)
    .bind(by.as_uuid())
    .bind(now)
    .execute(conn)
    .await?;
    Ok(id)
}

/// The automatic flag of a late answer on `version`, settled: somebody decided about it.
async fn settle_flag(
    conn: &mut PgConnection,
    version: Uuid,
    by: UserId,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "update app.client_delay_flags set settled_at = $2, settled_by = $3 \
         where version_id = $1 and source = 'auto' and settled_at is null",
    )
    .bind(version)
    .bind(now)
    .bind(by.as_uuid())
    .execute(conn)
    .await?;
    Ok(())
}

/// The dates stay: the studio absorbs the delay. Nothing reaches the client.
pub async fn keep_dates(
    conn: &mut PgConnection,
    project: ProjectId,
    input: &MoveInput,
    by: UserId,
    now: DateTime<Utc>,
) -> Result<MoveOutcome, sqlx::Error> {
    if lock_project(conn, project).await?.is_none() {
        return Ok(MoveOutcome::NotFound);
    }
    let now = crate::history::after_lock(conn, project, now).await?;
    let all = suggestions(conn, project, now).await?;
    let s = match matching(&all, input) {
        Ok(s) => s.clone(),
        Err(code) => return Ok(MoveOutcome::Refused(code)),
    };
    let shift = insert_shift(
        conn,
        project,
        &ShiftRow {
            cause: input.cause,
            subject_kind: subject_kind(input.cause),
            subject: input.subject,
            due_on: s.due_on,
            // Studio late is settled for that due day whatever the count; the client's days are
            // the ones suggested now.
            days: s.days.max(1),
            scope: None,
            outcome: Outcome::Kept,
            moves: &[],
            group: None,
            note: input.note.as_deref(),
        },
        by,
        now,
    )
    .await?;
    if input.cause == Cause::ClientLate {
        settle_flag(conn, input.subject, by, now).await?;
    }
    record(
        conn,
        AuditEntry {
            actor: Some(by),
            preview_of: None,
            action: "dates.kept",
            target_type: "project",
            target_id: Some(project.as_uuid()),
            data: json!({
                "shift": shift,
                "cause": input.cause,
                "subject": input.subject,
                "days": s.days,
                "note": input.note,
            }),
            at: now,
        },
    )
    .await?;
    Ok(MoveOutcome::Kept { shift })
}

/// The studio is late on dates the client agreed (owner answer 2): the agreed steps go to the
/// client as one grouped request with `reason`, and every step, internal ones too, moves once it is
/// approved ([`decide_group`]). With `agreed` (the client already said yes on a call), the requests
/// are recorded as approved at once.
pub async fn ask_client(
    conn: &mut PgConnection,
    project: ProjectId,
    input: &MoveInput,
    reason: &str,
    agreed: Option<&Agreement>,
    by: UserId,
    now: DateTime<Utc>,
) -> Result<MoveOutcome, sqlx::Error> {
    let Some(plan) = lock_project(conn, project).await? else {
        return Ok(MoveOutcome::NotFound);
    };
    let now = crate::history::after_lock(conn, project, now).await?;
    let today = today_ist(now);
    let Some(g) = ground(conn, project, today).await? else {
        return Ok(MoveOutcome::NotFound);
    };
    if input.cause != Cause::StudioLate {
        return Ok(MoveOutcome::Refused("not_suggested"));
    }
    if g.paused() {
        return Ok(MoveOutcome::Refused("paused"));
    }
    if plan == PlanStatus::Sent {
        return Ok(MoveOutcome::Refused("plan_sent"));
    }
    let all = suggestions(conn, project, now).await?;
    let s = match matching(&all, input) {
        Ok(s) => s.clone(),
        Err(code) => return Ok(MoveOutcome::Refused(code)),
    };
    let days = match plan_days(&g, &s, input) {
        Ok(d) => d,
        Err(code) => return Ok(MoveOutcome::Refused(code)),
    };
    let Some(position) = g
        .milestones
        .iter()
        .find(|m| m.id == s.milestone)
        .map(|m| m.position)
    else {
        return Ok(MoveOutcome::NotFound);
    };
    let cal = g.days.cal();
    let moves = match plan_shift(&g.steps(), position, days, input.scope, &cal) {
        Ok(m) => m,
        Err(code) => return Ok(MoveOutcome::Refused(code)),
    };
    if !shown_matches(&moves, &input.shown) {
        return Ok(MoveOutcome::Changed);
    }
    if let Some(code) = g.blocked(&moves) {
        return Ok(MoveOutcome::Refused(code));
    }
    let asked: Vec<&StepMove> = moves
        .iter()
        .filter(|m| m.kind.client_facing() && m.agreed_from.is_some())
        .collect();
    if asked.is_empty() {
        return Ok(MoveOutcome::Refused("nothing_to_ask"));
    }
    let reason = reason.trim();
    if reason.is_empty() || reason.chars().count() > 500 {
        return Ok(MoveOutcome::Refused("reason_required"));
    }
    let group = Uuid::now_v7();
    let mut ids = Vec::with_capacity(asked.len());
    for m in &asked {
        let Some(row) = g
            .milestones
            .iter()
            .find(|r| r.id.as_uuid() == m.milestone_id)
        else {
            continue;
        };
        let (Some(from), Some(to)) = (m.agreed_from, m.agreed_to) else {
            continue;
        };
        // The name the client reads: a rename they were not sent yet stays the studio's.
        let name = g.client_step(m.milestone_id).map_or(&row.name, |r| &r.name);
        let id = Uuid::now_v7();
        sqlx::query(
            "insert into app.date_change_requests \
             (id, studio_id, project_id, milestone_id, milestone_name, kind, from_date, to_date, \
              reason, requested_by, requested_at, wanted_start, wanted_end, group_id) \
             values ($1, app.current_studio_id(), $2, $3, $4, 'move', $5, $6, $7, $8, $9, $10, \
                     $11, $12)",
        )
        .bind(id)
        .bind(project.as_uuid())
        .bind(m.milestone_id)
        .bind(name)
        .bind(from)
        .bind(to)
        .bind(reason)
        .bind(by.as_uuid())
        .bind(now)
        .bind(m.start_to)
        .bind(m.end_to)
        .bind(group)
        .execute(&mut *conn)
        .await?;
        record(
            conn,
            AuditEntry {
                actor: Some(by),
                preview_of: None,
                action: "date_change.requested",
                target_type: "date_change_request",
                target_id: Some(id),
                data: json!({
                    "project": project,
                    "milestone": m.milestone_id,
                    "milestone_name": name,
                    "kind": "move",
                    "from": from,
                    "to": to,
                    "wanted": { "start": m.start_to, "end": m.end_to, "task": null },
                    "group": group,
                    "cause": "studio_late",
                }),
                at: now,
            },
        )
        .await?;
        ids.push(id);
    }
    let shift = insert_shift(
        conn,
        project,
        &ShiftRow {
            cause: Cause::StudioLate,
            subject_kind: "milestone",
            subject: input.subject,
            due_on: s.due_on,
            days,
            scope: Some(input.scope),
            outcome: Outcome::Asked,
            moves: &moves,
            group: Some(group),
            note: input.note.as_deref(),
        },
        by,
        now,
    )
    .await?;
    record(
        conn,
        AuditEntry {
            actor: Some(by),
            preview_of: None,
            action: "dates.asked",
            target_type: "project",
            target_id: Some(project.as_uuid()),
            data: json!({
                "shift": shift,
                "group": group,
                "subject": input.subject,
                "days": days,
                "requests": ids,
                "recorded": agreed.is_some(),
            }),
            at: now,
        },
    )
    .await?;
    if let Some(a) = agreed {
        match decide_group(conn, project, group, true, None, by, Some(a), now).await? {
            GroupOutcome::Decided { .. } => {}
            GroupOutcome::Refused(code) => return Ok(MoveOutcome::Refused(code)),
            GroupOutcome::NotFound => return Ok(MoveOutcome::NotFound),
        }
    }
    Ok(MoveOutcome::Asked {
        shift,
        group,
        requests: ids.len(),
        moves,
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GroupOutcome {
    Decided { requests: usize },
    Refused(&'static str),
    NotFound,
}

/// Approve or decline every pending request of one ask (the client's one press, or the studio
/// recording the client's answer with `agreed`). Approvals go latest step first, so each agreed
/// date stays in order while the others wait; each approved move then lands its step where the
/// ask planned it, and the steps nobody agreed move with them. Declined, nothing moves. Any refusal is answered before anything else is decided: the caller rolls the
/// transaction back on `Refused`.
#[allow(clippy::too_many_arguments)]
pub async fn decide_group(
    conn: &mut PgConnection,
    project: ProjectId,
    group: Uuid,
    approve: bool,
    note: Option<&str>,
    by: UserId,
    agreed: Option<&Agreement>,
    now: DateTime<Utc>,
) -> Result<GroupOutcome, sqlx::Error> {
    let requests: Vec<Uuid> = sqlx::query_scalar(
        "select d.id from app.date_change_requests d \
         join app.milestones m on m.id = d.milestone_id \
         where d.project_id = $1 and d.group_id = $2 and d.status = 'pending' \
         order by m.position desc",
    )
    .bind(project.as_uuid())
    .bind(group)
    .fetch_all(&mut *conn)
    .await?;
    if requests.is_empty() {
        return Ok(GroupOutcome::NotFound);
    }
    // The steps nobody agreed first, so that the agreed ones stay in order with them. A client may
    // lock the project and move its steps only while the change window is open.
    let locked = allowing_agreed_change(conn, async |c| {
        if lock_project(c, project).await?.is_none() {
            return Ok(false);
        }
        let now = crate::history::after_lock(c, project, now).await?;
        if approve && group_is(c, group, &["pending", "approved"]).await? {
            land_rest(c, project, group, by, now).await?;
        }
        Ok(true)
    })
    .await?;
    if !locked {
        return Ok(GroupOutcome::NotFound);
    }
    use crate::date_changes::DecideOutcome as D;
    for id in &requests {
        let id = domain::ids::DateChangeId(*id);
        let o = match agreed {
            None => crate::date_changes::decide(conn, id, approve, note, by, now).await?,
            Some(a) => crate::date_changes::record_decision(conn, id, approve, by, a, now).await?,
        };
        match o {
            D::Approved => {
                crate::schedule_change::extend_after_approval(conn, id, by, now).await?;
            }
            D::Declined => {}
            D::Refused(code) => return Ok(GroupOutcome::Refused(code)),
            D::NotFound => return Ok(GroupOutcome::NotFound),
            D::AlreadyDecided | D::Withdrawn => {
                return Ok(GroupOutcome::Refused("already_decided"));
            }
        }
    }
    Ok(GroupOutcome::Decided {
        requests: requests.len(),
    })
}

// ---------------------------------------------------------------------------------------------
// Pause
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PauseOutcome {
    Paused(Uuid),
    Refused(&'static str),
    NotFound,
}

/// Whether the project is delivered (nothing left to pause).
async fn delivered(conn: &mut PgConnection, project: ProjectId) -> Result<bool, sqlx::Error> {
    Ok(crate::projects::facts(conn, project)
        .await?
        .is_some_and(|f| stage(&f.planning()) == Stage::Delivered))
}

/// Put the project on hold from today. `reason` is for the client (up to 200 characters).
/// Refusals: `already_paused`, `project_archived`, `project_delivered`, `invalid_reason`.
pub async fn pause(
    conn: &mut PgConnection,
    project: ProjectId,
    reason: Option<&str>,
    by: UserId,
    now: DateTime<Utc>,
) -> Result<PauseOutcome, sqlx::Error> {
    if lock_project(conn, project).await?.is_none() {
        return Ok(PauseOutcome::NotFound);
    }
    let now = crate::history::after_lock(conn, project, now).await?;
    let reason = reason.map(str::trim).filter(|r| !r.is_empty());
    if reason.is_some_and(|r| r.chars().count() > 200 || r.chars().any(char::is_control)) {
        return Ok(PauseOutcome::Refused("invalid_reason"));
    }
    let archived: bool =
        sqlx::query_scalar("select archived_at is not null from app.projects where id = $1")
            .bind(project.as_uuid())
            .fetch_one(&mut *conn)
            .await?;
    if archived {
        return Ok(PauseOutcome::Refused("project_archived"));
    }
    if pauses(conn, project)
        .await?
        .iter()
        .any(|p| p.resumed_on.is_none())
    {
        return Ok(PauseOutcome::Refused("already_paused"));
    }
    if delivered(conn, project).await? {
        return Ok(PauseOutcome::Refused("project_delivered"));
    }
    let today = today_ist(now);
    let id = Uuid::now_v7();
    sqlx::query(
        "insert into app.project_pauses (id, studio_id, project_id, paused_on, paused_at, \
             paused_by, reason) \
         values ($1, app.current_studio_id(), $2, $3, $4, $5, $6)",
    )
    .bind(id)
    .bind(project.as_uuid())
    .bind(today)
    .bind(now)
    .bind(by.as_uuid())
    .bind(reason)
    .execute(&mut *conn)
    .await?;
    crate::history::append(
        conn,
        project,
        &NewHistory {
            kind: HistoryKind::ProjectPaused,
            actor_side: Side::Studio,
            actor: by,
            on_behalf: None,
            subject: id,
            happened_on: today,
            facts: json!({ "paused_on": today, "reason": reason }),
        },
        now,
    )
    .await?;
    record(
        conn,
        AuditEntry {
            actor: Some(by),
            preview_of: None,
            action: "project.paused",
            target_type: "project",
            target_id: Some(project.as_uuid()),
            data: json!({ "pause": id, "reason": reason, "told": true }),
            at: now,
        },
    )
    .await?;
    Ok(PauseOutcome::Paused(id))
}

/// What resuming would do today: the open pause, its working days and the moves.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResumePlan {
    pub pause: PauseRow,
    pub days: u32,
    pub moves: Vec<StepMove>,
    /// Why the dates cannot move now (`plan_sent`, `date_change_pending`, or `plan_shift`'s).
    pub blocked: Option<&'static str>,
}

/// The resume dialog's facts; `None` when the project is not paused (or not visible).
pub async fn resume_plan(
    conn: &mut PgConnection,
    project: ProjectId,
    today: NaiveDate,
) -> Result<Option<ResumePlan>, sqlx::Error> {
    let Some(g) = ground(conn, project, today).await? else {
        return Ok(None);
    };
    let Some(open) = g.pauses.iter().find(|p| p.resumed_on.is_none()).cloned() else {
        return Ok(None);
    };
    let cal = g.days.cal();
    let days = paused_days(open.paused_on, today, &cal);
    let first = g
        .milestones
        .iter()
        .filter(|m| m.status != WorkStatus::Done)
        .map(|m| m.position)
        .min();
    let (moves, mut blocked) = match first {
        Some(pos) if days > 0 => match plan_shift(&g.steps(), pos, days, Scope::FromHere, &cal) {
            Ok(m) => (m, None),
            Err(code) => (Vec::new(), Some(code)),
        },
        _ => (Vec::new(), None),
    };
    if blocked.is_none() && !moves.is_empty() {
        blocked = g.blocked(&moves);
    }
    Ok(Some(ResumePlan {
        pause: open,
        days,
        moves,
        blocked,
    }))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResumeOutcome {
    Resumed {
        days: u32,
        moved: bool,
        moves: Vec<StepMove>,
    },
    /// The paused days differ from what the dialog showed (midnight passed): the plan now.
    Changed {
        days: u32,
    },
    Refused(&'static str),
    NotFound,
}

/// Pick the project up again. With `move_dates`, every open step (agreed dates and open feedback
/// days included) moves by the working days it was paused; `shown_days` is what the dialog said.
pub async fn resume(
    conn: &mut PgConnection,
    project: ProjectId,
    move_dates: bool,
    shown_days: u32,
    by: UserId,
    now: DateTime<Utc>,
) -> Result<ResumeOutcome, sqlx::Error> {
    if lock_project(conn, project).await?.is_none() {
        return Ok(ResumeOutcome::NotFound);
    }
    let now = crate::history::after_lock(conn, project, now).await?;
    let today = today_ist(now);
    let Some(plan) = resume_plan(conn, project, today).await? else {
        return Ok(ResumeOutcome::Refused("not_paused"));
    };
    if plan.days != shown_days {
        return Ok(ResumeOutcome::Changed { days: plan.days });
    }
    // Never "resumed" without the move the person asked for.
    if move_dates && let Some(code) = plan.blocked {
        return Ok(ResumeOutcome::Refused(code));
    }
    let moved = move_dates && !plan.moves.is_empty();
    let Some(g) = ground(conn, project, today).await? else {
        return Ok(ResumeOutcome::NotFound);
    };
    let cal = g.days.cal();
    let mut shift = None;
    if moved {
        apply_moves(
            conn,
            project,
            &plan.moves,
            &g.milestones,
            plan.days,
            &cal,
            by,
            now,
        )
        .await?;
        shift = Some(
            insert_shift(
                conn,
                project,
                &ShiftRow {
                    cause: Cause::Pause,
                    subject_kind: "pause",
                    subject: plan.pause.id,
                    due_on: plan.pause.paused_on,
                    days: plan.days,
                    scope: Some(Scope::FromHere),
                    outcome: Outcome::Moved,
                    moves: &plan.moves,
                    group: None,
                    note: None,
                },
                by,
                now,
            )
            .await?,
        );
    }
    if plan.days > 0 {
        // The client's clock stood still: a feedback day that had not passed yet moves by the paused
        // days, whether or not the plan's dates do.
        let open: Vec<(Uuid, NaiveDate)> = sqlx::query_as(
            "select v.id, v.feedback_due_on from app.versions v \
             join app.milestones m on m.id = v.milestone_id \
             where v.project_id = $1 and v.feedback_due_on is not null and m.status <> 'done' \
               and v.deleted_at is null",
        )
        .bind(project.as_uuid())
        .fetch_all(&mut *conn)
        .await?;
        for (v, due) in open {
            if due < plan.pause.paused_on {
                continue;
            }
            sqlx::query("update app.versions set feedback_due_on = $2 where id = $1")
                .bind(v)
                .bind(shift_working(due, plan.days, &cal))
                .execute(&mut *conn)
                .await?;
        }
    }
    sqlx::query(
        "update app.project_pauses set resumed_on = $2, resumed_at = $3, resumed_by = $4, \
                working_days = $5, dates_moved = $6 where id = $1",
    )
    .bind(plan.pause.id)
    .bind(today)
    .bind(now)
    .bind(by.as_uuid())
    .bind(i32::try_from(plan.days).unwrap_or(i32::MAX))
    .bind(moved)
    .execute(&mut *conn)
    .await?;
    // Only what moves in what the client reads; none of it, and their line says no dates moved.
    let lines = if moved {
        g.client_moves(&plan.moves)
    } else {
        Vec::new()
    };
    crate::history::append(
        conn,
        project,
        &NewHistory {
            kind: HistoryKind::ProjectResumed,
            actor_side: Side::Studio,
            actor: by,
            on_behalf: None,
            subject: plan.pause.id,
            happened_on: today,
            facts: json!({
                "paused_on": plan.pause.paused_on,
                "days": plan.days,
                "moved": moved,
                "moves": lines,
            }),
        },
        now,
    )
    .await?;
    record(
        conn,
        AuditEntry {
            actor: Some(by),
            preview_of: None,
            action: "project.resumed",
            target_type: "project",
            target_id: Some(project.as_uuid()),
            data: json!({
                "pause": plan.pause.id,
                "days": plan.days,
                "moved": moved,
                "shift": shift,
                "moves": plan.moves.iter().map(move_json).collect::<Vec<_>>(),
            }),
            at: now,
        },
    )
    .await?;
    Ok(ResumeOutcome::Resumed {
        days: plan.days,
        moved,
        moves: if moved { plan.moves } else { Vec::new() },
    })
}
