//! Changing work from the schedule (Plan 5 S2, D3-D4): the one write path for dragging,
//! resizing and reassigning a milestone or a task.
//!
//! [`change`] runs in the caller's transaction and, in this order (Concurrency rule 1):
//! 1. takes the project lock;
//! 2. reads the item (a milestone with its tasks, or a task with its milestone and siblings)
//!    and compares it with what the person saw (`expected`): [`ChangeOutcome::Changed`];
//! 3. plans the change with `domain::schedule` and returns [`ChangeOutcome::NeedsConsent`]
//!    **before any write** when a consent is missing or an agreed client date is in the way
//!    (the crossing itself is S3's);
//! 4. writes the milestone, then its tasks in id order (a shift), or the task, then its
//!    milestone (a task that grows it);
//! 5. applies what the edit does to the plan, and the assignee change, ending someone's project
//!    access with their last assignment ([`crate::project_people::release_if_unassigned`]);
//! 6. audits (`milestone.updated`, `task.updated`, `milestone.assigned`, each with
//!    `data.source = "schedule"`);
//! 7. reads the window again for the people touched and answers the warnings (double-booked,
//!    a non-working day, past a freelancer's access): they warn, never block.
//!
//! Nothing is written on any answer but `Applied`; an `Err` rolls the whole transaction back.

use chrono::{DateTime, NaiveDate, Utc};
use domain::ids::{DateChangeId, MilestoneId, ProjectId, TaskId, UserId};
use domain::on_behalf::Agreement;
use domain::planning::{EditEffect, MilestoneFacts};
use domain::planning::{PlanStatus, WorkStatus};
use domain::schedule::{
    Calendar, Consent, Crossing, DatePlan, ItemRef, MAX_WINDOW_DAYS, Span, as_agreed,
    double_booked_with, draggable, extension_after_approval, plan_milestone_dates, plan_task_dates,
};
use serde_json::json;
use sqlx::{Connection, PgConnection};
use uuid::Uuid;

use crate::audit::{AuditEntry, record};
use crate::date_changes::{Asked, RecordChangeOutcome, RequestInput, RequestOutcome, Wanted};
use crate::milestones::{
    MilestoneRow, allowing_agreed_change, apply_effect, ensure_member, lock_project,
    remove_milestone_assignees, strands_moves,
};
use crate::schedule::{WindowOutcome, bookings, calendar, window};
use crate::tasks::TaskRow;

/// What is being changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Item {
    Milestone(MilestoneId),
    Task(TaskId),
}

/// What the person saw: the item's dates and its assignees (sorted; a task has 0 or 1). When
/// the row under the project lock differs, nothing is written ([`ChangeOutcome::Changed`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Expected {
    pub span: Span,
    pub assignees: Vec<UserId>,
}

/// One assignee replaced, added or removed. `from: None` adds `to`; `to: None` removes `from`;
/// both set replaces `from` by `to` (the other assignees of a milestone stay).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AssigneeChange {
    pub from: Option<UserId>,
    pub to: Option<UserId>,
}

#[derive(Debug, Clone)]
pub struct ChangeInput {
    pub item: Item,
    /// The new dates (start and end, a whole-day span). `None` leaves them alone.
    pub dates: Option<Span>,
    pub assignee: Option<AssigneeChange>,
    pub expected: Expected,
    /// Consents the person has already given.
    pub accept: Vec<Consent>,
    /// Whether the caller holds `milestone.edit` on the project: a task that grows its
    /// milestone needs it too (D1). Without it that change is refused `needs_milestone_edit`
    /// (gate C-2), whether it is made, recorded or asked of the client.
    pub may_extend_milestone: bool,
    /// What to do when an agreed client date is in the way (S3, D5). `None` asks the question
    /// ([`ChangeOutcome::NeedsConsent`] with the crossing). Ignored when nothing crosses.
    pub crossing: Option<CrossingChoice>,
}

/// The person's choice when a change would pass a client date (D5). There is no third way.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CrossingChoice {
    /// "Ask the client": raise a move request to the wanted date. The dates stay; any assignee
    /// part of the change is applied. The caller holds `date_change.request`.
    Ask { reason: String },
    /// "They already agreed: record it": Plan 3B's one-step recorded change, then the dates,
    /// in this transaction. The caller holds `date_change.request` and
    /// `client_decision.record` and validated the agreement. `reason` is what the client reads
    /// in their history; without one, the agreement's note.
    Record {
        agreement: Agreement,
        reason: Option<String>,
    },
}

/// Something the person should know about a change that was made. Never a refusal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Warning {
    /// `person` is booked twice on the working days of `span`; `with` are the other bookings.
    DoubleBooked {
        person: UserId,
        span: Span,
        with: Vec<ItemRef>,
    },
    /// A date the item now starts or ends on is not a working day.
    NonWorkingDay {
        date: NaiveDate,
        holiday: Option<String>,
    },
    /// The item runs past the day a freelancer's access ends.
    PastAccessEnd { person: UserId, ends_on: NaiveDate },
}

/// An agreed client date in the way of a change (D5). S3 turns it into a choice.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrossingInfo {
    pub milestone: MilestoneId,
    pub milestone_name: String,
    pub agreed: NaiveDate,
    pub wanted: NaiveDate,
    /// The dragged task, when the change was a task's (its milestone is `milestone`).
    pub task: Option<(TaskId, String)>,
    /// The span the dragged item wanted: where it lands if the client agrees (gate C-1).
    pub wanted_span: Span,
    /// `plan_sent` (the plan waits for the client's confirmation) or `request_pending` (a
    /// change already waits for this milestone): nothing can be asked or recorded now.
    pub blocked: Option<&'static str>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChangeOutcome {
    Applied {
        plan_status: PlanStatus,
        shifted_tasks: u32,
        /// The milestone's new span, when a task stretched it.
        grown_milestone: Option<Span>,
        /// People whose project access ended with their last assignment.
        released: Vec<UserId>,
        /// "Ask the client": the move request raised (the dates did not change).
        requested: Option<DateChangeId>,
        /// "They already agreed": the request recorded as approved for the client.
        recorded: Option<DateChangeId>,
        warnings: Vec<Warning>,
    },
    /// Nothing was written: a consent is missing, or an agreed date is in the way. With a
    /// crossing, `needs` are the consents recording the client's agreement would also need.
    NeedsConsent {
        needs: Vec<Consent>,
        crossing: Option<CrossingInfo>,
        /// With [`Consent::RemovesAccess`]: whose access to the project would end.
        removes_access: Option<UserId>,
        warnings: Vec<Warning>,
    },
    /// What the person saw is not what is stored any more (`409 schedule_changed`).
    Changed,
    NotFound,
    /// A rule refused it; the text is the API error code. Nothing was written.
    Refused(&'static str),
}

/// The facts of `m` with the planned dates `span` when it is `id` (CLIENT-13's check).
fn spanned(m: &MilestoneRow, id: MilestoneId, span: Span) -> MilestoneFacts {
    let mut facts = m.facts();
    if m.id == id {
        facts.planned_start = span.start;
        facts.planned_end = span.end;
    }
    facts
}

fn span_json(s: Span) -> serde_json::Value {
    json!({ "start": s.start, "end": s.end })
}

fn milestone_values(m: &MilestoneRow, span: Span, agreed: Option<NaiveDate>) -> serde_json::Value {
    json!({
        "name": m.name,
        "kind": m.kind,
        "planned_start": span.start,
        "planned_end": span.end,
        "agreed_date": agreed,
    })
}

fn row_span(m: &MilestoneRow) -> Result<Span, sqlx::Error> {
    Span::new(m.planned_start, m.planned_end).ok_or_else(|| sqlx::Error::ColumnDecode {
        index: "planned_end".to_string(),
        source: "planned_end before planned_start".into(),
    })
}

fn task_span(t: &TaskRow) -> Result<Span, sqlx::Error> {
    Span::new(t.planned_start, t.planned_end).ok_or_else(|| sqlx::Error::ColumnDecode {
        index: "planned_end".to_string(),
        source: "planned_end before planned_start".into(),
    })
}

/// Run one change. See the module documentation for the order of everything.
pub async fn change(
    conn: &mut PgConnection,
    project: ProjectId,
    input: &ChangeInput,
    by: UserId,
    today: NaiveDate,
    now: DateTime<Utc>,
) -> Result<ChangeOutcome, sqlx::Error> {
    let Some(plan) = lock_project(conn, project).await? else {
        return Ok(ChangeOutcome::NotFound);
    };
    let now = crate::history::after_lock(conn, project, now).await?;
    match input.item {
        Item::Milestone(id) => {
            change_milestone(conn, project, plan, id, input, by, today, now).await
        }
        Item::Task(id) => change_task(conn, project, plan, id, input, by, today, now).await,
    }
}

fn sorted(mut list: Vec<UserId>) -> Vec<UserId> {
    list.sort();
    list.dedup();
    list
}

/// Whether `to` can be given work today (active, not a freelancer whose access ended).
async fn assignable(
    conn: &mut PgConnection,
    to: UserId,
    today: NaiveDate,
) -> Result<bool, sqlx::Error> {
    crate::project_people::all_assignable(conn, &[to.as_uuid()], today).await
}

/// Whether a change already waits for the client on the milestone.
async fn request_pending(
    conn: &mut PgConnection,
    milestone: MilestoneId,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "select exists (select 1 from app.date_change_requests \
         where milestone_id = $1 and status = 'pending')",
    )
    .bind(milestone.as_uuid())
    .fetch_one(conn)
    .await
}

/// Whether taking `item` off `person` would end their access to the project (gate QA-2): they
/// hold it through assignments only (an active membership without a role, not the project's
/// creator or contact, no review work that keeps them as a guest) and `item` is the last of them.
/// The same rule [`crate::project_people::release_if_unassigned`] applies after the write
/// (`app.keeps_as_guest`, which leaves out a waiting share: audit 23 Dec, round 5, 6.2); this asks
/// it before, so the person can be told first.
async fn would_release(
    conn: &mut PgConnection,
    project: ProjectId,
    person: UserId,
    item: ItemRef,
) -> Result<bool, sqlx::Error> {
    let (milestone, task) = match item {
        ItemRef::Milestone(m) => (Some(m.as_uuid()), None),
        ItemRef::Task(t) => (None, Some(t.as_uuid())),
    };
    sqlx::query_scalar(&format!(
        "select exists (select 1 from app.project_members pm where pm.project_id = $1 \
         and pm.user_id = $2 and pm.role_id is null and pm.status = 'active' and not {} \
         and not {} and not app.keeps_as_guest($1, pm.user_id)) \
         and not exists (select 1 from app.milestone_assignees a where a.project_id = $1 \
         and a.user_id = $2 and a.milestone_id is distinct from $3) \
         and not exists (select 1 from app.tasks t where t.project_id = $1 \
         and t.assignee_user_id = $2 and t.id is distinct from $4)",
        crate::project_people::REACHES_ALL,
        crate::project_people::LEADS_IT
    ))
    .bind(project.as_uuid())
    .bind(person.as_uuid())
    .bind(milestone)
    .bind(task)
    .fetch_one(conn)
    .await
}

/// The person whose access the assignee part of a change by `by` would end, if any. Only the
/// project's Lead takes a colleague off it (B16; [`crate::project_people::release_if_unassigned`]
/// leaves the colleague on otherwise), so a non-Lead is asked only about their own access (round
/// 7, 5.3), as `set_assignees_consented` does.
async fn removes_access(
    conn: &mut PgConnection,
    project: ProjectId,
    assignee: Option<AssigneeChange>,
    item: ItemRef,
    by: UserId,
) -> Result<Option<UserId>, sqlx::Error> {
    let Some(from) = assignee.and_then(|a| a.from.filter(|f| a.to != Some(*f))) else {
        return Ok(None);
    };
    if from != by && !crate::project_people::caller_leads(conn, project).await? {
        return Ok(None);
    }
    Ok(would_release(conn, project, from, item)
        .await?
        .then_some(from))
}

/// The consents a change needs: its dates' (D4), then [`Consent::RemovesAccess`] when it ends
/// someone's access.
fn with_removal(mut needs: Vec<Consent>, removes: Option<UserId>) -> Vec<Consent> {
    if removes.is_some() && !needs.contains(&Consent::RemovesAccess) {
        needs.push(Consent::RemovesAccess);
    }
    needs
}

/// Whether a consent of `needs` has not been given.
fn lacks(needs: &[Consent], accept: &[Consent]) -> bool {
    needs.iter().any(|n| !accept.contains(n))
}

/// The warnings that need no write: a date the item would start or end on that is not a
/// working day.
async fn non_working_warnings(
    conn: &mut PgConnection,
    before: Span,
    after: Span,
) -> Result<Vec<Warning>, sqlx::Error> {
    let (weekdays, holidays) = calendar(conn, after).await?;
    let days: Vec<NaiveDate> = holidays.iter().map(|(d, _)| *d).collect();
    let cal = Calendar {
        weekdays: &weekdays,
        holidays: &days,
    };
    Ok(non_working(&cal, &holidays, before, after))
}

fn non_working(
    cal: &Calendar,
    holidays: &[(NaiveDate, String)],
    before: Span,
    after: Span,
) -> Vec<Warning> {
    let mut out = Vec::new();
    let mut dates = Vec::new();
    if after.start != before.start {
        dates.push(after.start);
    }
    if after.end != before.end && !dates.contains(&after.end) {
        dates.push(after.end);
    }
    for date in dates {
        if !cal.is_working(date) {
            out.push(Warning::NonWorkingDay {
                date,
                holiday: holidays
                    .iter()
                    .find(|(d, _)| *d == date)
                    .map(|(_, n)| n.clone()),
            });
        }
    }
    out
}

/// What the warnings after a write are about: one booking whose dates changed or whose person
/// is new.
struct Touched {
    person: UserId,
    item: ItemRef,
    span: Span,
}

/// The warnings of a change that was made (D8): read again inside the transaction, so they
/// describe what is stored now. `moved` is the item's span before and after (when its dates
/// changed). The read is cut to [`MAX_WINDOW_DAYS`] from the first day the change touches and
/// runs in a savepoint that is always rolled back (it only reads), so its own statement
/// timeout ends with it and the caller's comes back (gates S-4, C-3). Any failure there (too
/// many bars, a timeout) gives no warnings: never an error, never the change undone.
async fn warnings_after(
    conn: &mut PgConnection,
    moved: Option<(Span, Span)>,
    touched: &[Touched],
) -> Result<Vec<Warning>, sqlx::Error> {
    let mut hull: Option<Span> = moved.map(|(_, after)| after);
    for t in touched {
        hull = Some(match hull {
            Some(h) => Span {
                start: h.start.min(t.span.start),
                end: h.end.max(t.span.end),
            },
            None => t.span,
        });
    }
    let Some(hull) = hull else {
        return Ok(Vec::new());
    };
    let last = hull.start + chrono::Duration::days(MAX_WINDOW_DAYS - 1);
    let hull = Span {
        start: hull.start,
        end: hull.end.min(last),
    };
    let mut sp = conn.begin().await?;
    let read = window(&mut sp, hull).await;
    sp.rollback().await?;
    let w = match read {
        Ok(WindowOutcome::Rows(w)) => w,
        Ok(WindowOutcome::TooLarge) => return Ok(Vec::new()),
        // A timeout or any other failure of this read: no warnings (the change stands).
        Err(_) => return Ok(Vec::new()),
    };
    let holiday_days: Vec<NaiveDate> = w.holidays.iter().map(|(d, _)| *d).collect();
    let cal = Calendar {
        weekdays: &w.weekdays,
        holidays: &holiday_days,
    };
    let mut out = Vec::new();
    if let Some((before, after)) = moved {
        out.extend(non_working(&cal, &w.holidays, before, after));
    }
    let booked = bookings(&w);
    for t in touched {
        // Only the moved item's own double-booked days, with who is on them (gate C-7).
        for (span, with) in double_booked_with(&booked, &cal, t.person, t.item, t.span) {
            let warning = Warning::DoubleBooked {
                person: t.person,
                span,
                with,
            };
            if !out.contains(&warning) {
                out.push(warning);
            }
        }
        if let Some(ends_on) = w
            .people
            .iter()
            .find(|p| p.id == t.person)
            .and_then(|p| p.access_ends_on)
            && w.people.iter().any(|p| p.id == t.person && p.is_freelancer)
            && t.span.end > ends_on
        {
            let warning = Warning::PastAccessEnd {
                person: t.person,
                ends_on,
            };
            if !out.contains(&warning) {
                out.push(warning);
            }
        }
    }
    Ok(out)
}

/// What became of a crossing (D5): an answer to give now (nothing written), a request raised
/// ("Ask the client"; the dates stay), or the client's agreement recorded ("They already
/// agreed"), with the change planned again as if agreed, to be written next.
enum Crossed {
    Answer(ChangeOutcome),
    Asked(DateChangeId),
    Recorded(DateChangeId, DatePlan),
}

/// Why nothing can be asked or recorded now: the plan waits for the client's confirmation, or
/// a change already waits for this milestone.
async fn blocked(
    conn: &mut PgConnection,
    plan: PlanStatus,
    milestone: MilestoneId,
) -> Result<Option<&'static str>, sqlx::Error> {
    Ok(if plan == PlanStatus::Sent {
        Some("plan_sent")
    } else if request_pending(conn, milestone).await? {
        Some("request_pending")
    } else {
        None
    })
}

/// What was dragged into a crossing: its span before and after, and the task when it was one.
struct Dragged {
    moved: (Span, Span),
    task: Option<(TaskId, String)>,
}

/// Handle a change that passes `milestone`'s agreed date (Concurrency rules 2 and 3), under
/// the caller's project lock and after its `expected` check. `replanned` is the whole change
/// planned again as if the client had agreed the wanted date; only a change that passes it can
/// be asked or recorded. `may_extend` says whether the caller may make the milestone edit it
/// implies (a task growing its milestone: without that right nothing can be asked or recorded,
/// `needs_milestone_edit`, gate C-2). `removes` is the person whose access the assignee part
/// would end: its consent comes first ("Ask the client" writes that part at once). Every answer
/// but `Asked`/`Recorded` writes nothing; a refusal of Plan 3B's primitive writes nothing
/// either (it rolls back its own savepoint).
#[allow(clippy::too_many_arguments)]
async fn cross(
    conn: &mut PgConnection,
    project: ProjectId,
    plan: PlanStatus,
    milestone: &MilestoneRow,
    c: Crossing,
    replanned: Result<DatePlan, &'static str>,
    may_extend: bool,
    input: &ChangeInput,
    dragged: Dragged,
    removes: Option<UserId>,
    by: UserId,
    now: DateTime<Utc>,
) -> Result<Crossed, sqlx::Error> {
    if !may_extend && matches!(&replanned, Ok(p) if p.milestone_span.is_some()) {
        return Ok(Crossed::Answer(ChangeOutcome::Refused(
            "needs_milestone_edit",
        )));
    }
    let blocked = blocked(conn, plan, milestone.id).await?;
    let (before, after) = dragged.moved;
    let task_id = dragged.task.as_ref().map(|(t, _)| *t);
    let info = CrossingInfo {
        milestone: c.milestone,
        milestone_name: milestone.name.clone(),
        agreed: c.agreed,
        wanted: c.wanted,
        task: dragged.task,
        wanted_span: after,
        blocked,
    };
    let question = async |conn: &mut PgConnection, needs: Vec<Consent>| {
        let warnings = non_working_warnings(conn, before, after).await?;
        Ok::<_, sqlx::Error>(Crossed::Answer(ChangeOutcome::NeedsConsent {
            needs,
            crossing: Some(info.clone()),
            removes_access: removes,
            warnings,
        }))
    };
    let date_needs = replanned
        .as_ref()
        .map(|p| p.needs.clone())
        .unwrap_or_default();
    let Some(choice) = &input.crossing else {
        return question(conn, with_removal(date_needs, removes)).await;
    };
    if let Some(code) = blocked {
        return Ok(Crossed::Answer(ChangeOutcome::Refused(code)));
    }
    // Only what can land is asked or recorded: the whole change, as if the client agreed.
    let p = match replanned {
        Ok(p) if p.crossing.is_none() => p,
        Ok(_) => {
            return Ok(Crossed::Answer(ChangeOutcome::Refused(
                "beyond_agreed_date",
            )));
        }
        Err(code) => return Ok(Crossed::Answer(ChangeOutcome::Refused(code))),
    };
    match choice {
        CrossingChoice::Ask { reason } => {
            // The assignee part is written now: ending someone's access needs its consent.
            if removes.is_some() && !input.accept.contains(&Consent::RemovesAccess) {
                return question(conn, with_removal(date_needs, removes)).await;
            }
            let asked = RequestInput {
                milestone: c.milestone,
                asked: Asked::Move(c.wanted),
                reason: reason.clone(),
            };
            // Kept so that the client's approval lands the item exactly where it was dropped.
            let wanted = Wanted {
                span: after,
                task: task_id,
            };
            Ok(
                match crate::date_changes::request_wanted(
                    conn,
                    project,
                    &asked,
                    Some(wanted),
                    by,
                    now,
                )
                .await?
                {
                    RequestOutcome::Created(id) => Crossed::Asked(id),
                    RequestOutcome::NotFound => Crossed::Answer(ChangeOutcome::NotFound),
                    RequestOutcome::Refused(code) => Crossed::Answer(ChangeOutcome::Refused(code)),
                },
            )
        }
        CrossingChoice::Record { agreement, reason } => {
            let needs = with_removal(p.needs.clone(), removes);
            if lacks(&needs, &input.accept) {
                return question(conn, needs).await;
            }
            let asked = RequestInput {
                milestone: c.milestone,
                asked: Asked::Move(c.wanted),
                reason: reason.clone().unwrap_or_else(|| agreement.note.clone()),
            };
            Ok(
                match crate::date_changes::record_agreed_change(
                    conn, project, &asked, by, agreement, now,
                )
                .await?
                {
                    RecordChangeOutcome::Approved(id) => Crossed::Recorded(id, p),
                    RecordChangeOutcome::NotFound => Crossed::Answer(ChangeOutcome::NotFound),
                    RecordChangeOutcome::Refused(code) => {
                        Crossed::Answer(ChangeOutcome::Refused(code))
                    }
                },
            )
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn change_milestone(
    conn: &mut PgConnection,
    project: ProjectId,
    plan: PlanStatus,
    id: MilestoneId,
    input: &ChangeInput,
    by: UserId,
    today: NaiveDate,
    now: DateTime<Utc>,
) -> Result<ChangeOutcome, sqlx::Error> {
    let Some(row) = crate::milestones::get(conn, id)
        .await?
        .filter(|m| m.project_id == project)
    else {
        return Ok(ChangeOutcome::NotFound);
    };
    let current = row_span(&row)?;
    let tasks = crate::tasks::list(conn, id).await?;
    let assignees: Vec<UserId> = sqlx::query_scalar::<_, Uuid>(
        "select user_id from app.milestone_assignees where milestone_id = $1 order by user_id",
    )
    .bind(id.as_uuid())
    .fetch_all(&mut *conn)
    .await?
    .into_iter()
    .map(UserId)
    .collect();
    if input.expected.span != current || sorted(input.expected.assignees.clone()) != assignees {
        return Ok(ChangeOutcome::Changed);
    }
    let mut dates = input.dates.filter(|s| *s != current);
    let assignee = input.assignee.filter(|a| a.from != a.to);
    if dates.is_none() && assignee.is_none() {
        return Ok(ChangeOutcome::Refused("nothing_to_change"));
    }
    if !draggable(row.status) {
        return Ok(ChangeOutcome::Refused("done_read_only"));
    }
    if let Some(a) = assignee {
        if !tasks.is_empty() {
            // A milestone split into tasks is given out task by task (gate C-4).
            return Ok(ChangeOutcome::Refused("assign_its_tasks"));
        }
        if a.from.is_some_and(|f| !assignees.contains(&f)) {
            return Ok(ChangeOutcome::Refused("not_an_assignee"));
        }
        if let Some(to) = a.to {
            if assignees.contains(&to) {
                return Ok(ChangeOutcome::Refused("already_assigned"));
            }
            if !assignable(conn, to, today).await? {
                return Ok(ChangeOutcome::Refused("invalid_assignee"));
            }
        }
    }
    let removes = removes_access(conn, project, assignee, ItemRef::Milestone(id), by).await?;
    let task_spans: Vec<Span> = tasks.iter().map(task_span).collect::<Result<_, _>>()?;
    let mut date_plan = match dates {
        Some(to) => match plan_milestone_dates(plan, &row.facts(), id, &task_spans, to) {
            Ok(p) => Some(p),
            Err(code) => return Ok(ChangeOutcome::Refused(code)),
        },
        None => None,
    };
    let (mut requested, mut recorded, mut agreed_now) = (None, None, row.agreed_date);
    if let (Some(c), Some(to)) = (date_plan.as_ref().and_then(|p| p.crossing), dates) {
        let replanned = plan_milestone_dates(
            plan,
            &as_agreed(&row.facts(), c.wanted),
            id,
            &task_spans,
            to,
        );
        let dragged = Dragged {
            moved: (current, to),
            task: None,
        };
        match cross(
            conn, project, plan, &row, c, replanned, true, input, dragged, removes, by, now,
        )
        .await?
        {
            Crossed::Answer(answer) => return Ok(answer),
            Crossed::Asked(request) => {
                // The dates wait for the client; the rest of the change goes ahead.
                requested = Some(request);
                date_plan = None;
                dates = None;
            }
            Crossed::Recorded(request, p) => {
                recorded = Some(request);
                agreed_now = Some(c.wanted);
                date_plan = Some(p);
            }
        }
    }
    // B23 (round 7, 5.4): a move that takes back or reopens the client's plan is the Lead's.
    if let Some(p) = &date_plan
        && let Some(code) = crate::milestones::lead_only(conn, project, p.effect).await?
    {
        return Ok(ChangeOutcome::Refused(code));
    }
    let needs = with_removal(
        date_plan
            .as_ref()
            .map(|p| p.needs.clone())
            .unwrap_or_default(),
        removes,
    );
    if lacks(&needs, &input.accept) {
        let warnings = match &date_plan {
            Some(p) => {
                non_working_warnings(conn, current, p.milestone_span.unwrap_or(current)).await?
            }
            None => Vec::new(),
        };
        return Ok(ChangeOutcome::NeedsConsent {
            needs,
            crossing: None,
            removes_access: removes,
            warnings,
        });
    }

    // CLIENT-13: a drag must not leave the pending request un-approvable either.
    if let (Some(_), Some(to)) = (&date_plan, dates)
        && crate::milestones::strands_request(conn, id, to.end).await?
    {
        return Ok(ChangeOutcome::Refused("request_pending"));
    }
    if let (Some(_), Some(to)) = (&date_plan, dates)
        && strands_moves(conn, project, |m| spanned(m, id, to), None).await?
    {
        return Ok(ChangeOutcome::Refused("strands_request"));
    }
    // Every check passed: write.
    let mut plan_status = plan;
    let mut shifted = 0u32;
    let mut shifted_audit = Vec::new();
    let mut moved = None;
    if let (Some(p), Some(to)) = (&date_plan, dates) {
        sqlx::query(
            "update app.milestones set planned_start = $2, planned_end = $3, \
             dates_placeholder = false where id = $1",
        )
        .bind(id.as_uuid())
        .bind(to.start)
        .bind(to.end)
        .execute(&mut *conn)
        .await?;
        let mut ordered: Vec<&TaskRow> = tasks.iter().collect();
        ordered.sort_by_key(|t| t.id);
        if p.shift_tasks_by != 0 {
            for t in ordered {
                let before = task_span(t)?;
                let after = before.shifted(p.shift_tasks_by);
                sqlx::query(
                    "update app.tasks set planned_start = $2, planned_end = $3 where id = $1",
                )
                .bind(t.id.as_uuid())
                .bind(after.start)
                .bind(after.end)
                .execute(&mut *conn)
                .await?;
                shifted += 1;
                shifted_audit.push(json!({
                    "task": t.id,
                    "before": span_json(before),
                    "after": span_json(after),
                }));
            }
        }
        plan_status = apply_effect(conn, project, plan, p.effect, now).await?;
        let mut data = json!({
            "project": project,
            "source": "schedule",
            "before": milestone_values(&row, current, row.agreed_date),
            "after": milestone_values(&row, to, agreed_now),
        });
        if !shifted_audit.is_empty() {
            data["tasks_shifted"] = serde_json::Value::Array(shifted_audit);
        }
        if let Some(request) = recorded {
            data["recorded"] = json!(request);
        }
        record(
            conn,
            AuditEntry {
                actor: Some(by),
                preview_of: None,
                action: "milestone.updated",
                target_type: "milestone",
                target_id: Some(id.as_uuid()),
                data,
                at: now,
            },
        )
        .await?;
        moved = Some((current, to));
    }
    let mut released = Vec::new();
    if let Some(a) = assignee {
        let keep: Vec<Uuid> = assignees
            .iter()
            .filter(|u| Some(**u) != a.from)
            .map(|u| u.as_uuid())
            .collect();
        remove_milestone_assignees(conn, id, &keep).await?;
        if let Some(to) = a.to {
            sqlx::query(
                "insert into app.milestone_assignees (milestone_id, user_id, studio_id, project_id) \
                 values ($1, $2, app.current_studio_id(), $3) on conflict do nothing",
            )
            .bind(id.as_uuid())
            .bind(to.as_uuid())
            .bind(project.as_uuid())
            .execute(&mut *conn)
            .await?;
            ensure_member(conn, project, to.as_uuid()).await?;
        }
        if let Some(from) = a.from
            && crate::project_people::release_if_unassigned(conn, project, from, by, now).await?
        {
            released.push(from);
        }
        record(
            conn,
            AuditEntry {
                actor: Some(by),
                preview_of: None,
                action: "milestone.assigned",
                target_type: "milestone",
                target_id: Some(id.as_uuid()),
                data: json!({
                    "project": project,
                    "source": "schedule",
                    "from": a.from,
                    "to": a.to,
                }),
                at: now,
            },
        )
        .await?;
    }

    // The warnings: the milestone's whole assignees (when it has no tasks) and its shifted
    // tasks' assignees, on the dates they have now.
    let now_span = dates.unwrap_or(current);
    let mut touched = Vec::new();
    if tasks.is_empty() {
        let who: Vec<UserId> = sqlx::query_scalar::<_, Uuid>(
            "select user_id from app.milestone_assignees where milestone_id = $1",
        )
        .bind(id.as_uuid())
        .fetch_all(&mut *conn)
        .await?
        .into_iter()
        .map(UserId)
        .collect();
        let changed_people: Vec<UserId> = if dates.is_some() {
            who
        } else {
            assignee.and_then(|a| a.to).into_iter().collect()
        };
        for person in changed_people {
            touched.push(Touched {
                person,
                item: ItemRef::Milestone(id),
                span: now_span,
            });
        }
    } else if let Some(p) = &date_plan {
        for t in tasks.iter().filter(|t| t.status != WorkStatus::Done) {
            if let Some(person) = t.assignee_user_id {
                touched.push(Touched {
                    person,
                    item: ItemRef::Task(t.id),
                    span: task_span(t)?.shifted(p.shift_tasks_by),
                });
            }
        }
    }
    let warnings = warnings_after(conn, moved, &touched).await?;
    Ok(ChangeOutcome::Applied {
        plan_status,
        shifted_tasks: shifted,
        grown_milestone: None,
        released,
        requested,
        recorded,
        warnings,
    })
}

#[allow(clippy::too_many_arguments)]
async fn change_task(
    conn: &mut PgConnection,
    project: ProjectId,
    plan: PlanStatus,
    id: TaskId,
    input: &ChangeInput,
    by: UserId,
    today: NaiveDate,
    now: DateTime<Utc>,
) -> Result<ChangeOutcome, sqlx::Error> {
    let Some(task) = crate::tasks::get(conn, id).await? else {
        return Ok(ChangeOutcome::NotFound);
    };
    let Some(parent) = crate::milestones::get(conn, task.milestone_id)
        .await?
        .filter(|m| m.project_id == project)
    else {
        return Ok(ChangeOutcome::NotFound);
    };
    let current = task_span(&task)?;
    let seen: Vec<UserId> = task.assignee_user_id.into_iter().collect();
    if input.expected.span != current || sorted(input.expected.assignees.clone()) != seen {
        return Ok(ChangeOutcome::Changed);
    }
    let mut dates = input.dates.filter(|s| *s != current);
    let assignee = input.assignee.filter(|a| a.from != a.to);
    if dates.is_none() && assignee.is_none() {
        return Ok(ChangeOutcome::Refused("nothing_to_change"));
    }
    if !draggable(task.status) {
        return Ok(ChangeOutcome::Refused("done_read_only"));
    }
    if let Some(a) = assignee {
        if a.from != task.assignee_user_id {
            return Ok(ChangeOutcome::Changed);
        }
        if let Some(to) = a.to
            && !assignable(conn, to, today).await?
        {
            return Ok(ChangeOutcome::Refused("invalid_assignee"));
        }
    }
    let removes = removes_access(conn, project, assignee, ItemRef::Task(id), by).await?;
    let siblings: Vec<Span> = crate::tasks::list(conn, parent.id)
        .await?
        .iter()
        .filter(|t| t.id != id)
        .map(task_span)
        .collect::<Result<_, _>>()?;
    let parent_span = row_span(&parent)?;
    let mut date_plan = match dates {
        Some(to) => {
            match plan_task_dates(plan, &parent.facts(), parent.id, &siblings, task.status, to) {
                Ok(p) => Some(p),
                Err(code) => return Ok(ChangeOutcome::Refused(code)),
            }
        }
        None => None,
    };
    let (mut requested, mut recorded, mut agreed_now) = (None, None, parent.agreed_date);
    if let (Some(c), Some(to)) = (date_plan.as_ref().and_then(|p| p.crossing), dates) {
        let replanned = plan_task_dates(
            plan,
            &as_agreed(&parent.facts(), c.wanted),
            parent.id,
            &siblings,
            task.status,
            to,
        );
        let dragged = Dragged {
            moved: (current, to),
            task: Some((id, task.name.clone())),
        };
        let may = input.may_extend_milestone;
        match cross(
            conn, project, plan, &parent, c, replanned, may, input, dragged, removes, by, now,
        )
        .await?
        {
            Crossed::Answer(answer) => return Ok(answer),
            Crossed::Asked(request) => {
                requested = Some(request);
                date_plan = None;
                dates = None;
            }
            Crossed::Recorded(request, p) => {
                recorded = Some(request);
                agreed_now = Some(c.wanted);
                date_plan = Some(p);
            }
        }
    }
    // Stretching the milestone is a milestone edit: the caller needs that right too, and is
    // told so (gate C-2) rather than given the uniform 404, which reads as a stale schedule.
    if date_plan
        .as_ref()
        .is_some_and(|p| p.milestone_span.is_some() && !input.may_extend_milestone)
    {
        return Ok(ChangeOutcome::Refused("needs_milestone_edit"));
    }
    // B23 (round 7, 5.4): a move that takes back or reopens the client's plan is the Lead's.
    if let Some(p) = &date_plan
        && let Some(code) = crate::milestones::lead_only(conn, project, p.effect).await?
    {
        return Ok(ChangeOutcome::Refused(code));
    }
    let needs = with_removal(
        date_plan
            .as_ref()
            .map(|p| p.needs.clone())
            .unwrap_or_default(),
        removes,
    );
    if lacks(&needs, &input.accept) {
        let warnings = match &date_plan {
            Some(_) => non_working_warnings(conn, current, dates.unwrap_or(current)).await?,
            None => Vec::new(),
        };
        return Ok(ChangeOutcome::NeedsConsent {
            needs,
            crossing: None,
            removes_access: removes,
            warnings,
        });
    }

    // Every check passed: write the task, then its milestone. After "Ask the client" with no
    // assignee part there is nothing left to write.
    let to = dates.unwrap_or(current);
    let new_assignee = match assignee {
        Some(a) => a.to,
        None => task.assignee_user_id,
    };
    if dates.is_none() && assignee.is_none() {
        return Ok(ChangeOutcome::Applied {
            plan_status: plan,
            shifted_tasks: 0,
            grown_milestone: None,
            released: Vec::new(),
            requested,
            recorded,
            warnings: Vec::new(),
        });
    }
    if let Some(span) = date_plan.as_ref().and_then(|p| p.milestone_span)
        && crate::milestones::strands_request(conn, parent.id, span.end).await?
    {
        return Ok(ChangeOutcome::Refused("request_pending"));
    }
    if let Some(span) = date_plan.as_ref().and_then(|p| p.milestone_span)
        && strands_moves(conn, project, |m| spanned(m, parent.id, span), None).await?
    {
        return Ok(ChangeOutcome::Refused("strands_request"));
    }
    sqlx::query(
        "update app.tasks set planned_start = $2, planned_end = $3, assignee_user_id = $4 where id = $1",
    )
    .bind(id.as_uuid())
    .bind(to.start)
    .bind(to.end)
    .bind(new_assignee.map(|u| u.as_uuid()))
    .execute(&mut *conn)
    .await?;
    let mut plan_status = plan;
    let mut grown = None;
    if let Some(p) = &date_plan
        && let Some(span) = p.milestone_span
    {
        sqlx::query(
            "update app.milestones set planned_start = $2, planned_end = $3, \
             dates_placeholder = false where id = $1",
        )
        .bind(parent.id.as_uuid())
        .bind(span.start)
        .bind(span.end)
        .execute(&mut *conn)
        .await?;
        plan_status = apply_effect(conn, project, plan, p.effect, now).await?;
        record(
            conn,
            AuditEntry {
                actor: Some(by),
                preview_of: None,
                action: "milestone.updated",
                target_type: "milestone",
                target_id: Some(parent.id.as_uuid()),
                data: json!({
                    "project": project,
                    "source": "schedule",
                    "before": milestone_values(&parent, parent_span, parent.agreed_date),
                    "after": milestone_values(&parent, span, agreed_now),
                    "grown_by_task": id,
                    "recorded": recorded,
                }),
                at: now,
            },
        )
        .await?;
        grown = Some(span);
    }
    let mut released = Vec::new();
    if let Some(a) = assignee {
        if let Some(to) = a.to {
            ensure_member(conn, project, to.as_uuid()).await?;
        }
        if let Some(from) = a.from
            && crate::project_people::release_if_unassigned(conn, project, from, by, now).await?
        {
            released.push(from);
        }
    }
    record(
        conn,
        AuditEntry {
            actor: Some(by),
            preview_of: None,
            action: "task.updated",
            target_type: "task",
            target_id: Some(id.as_uuid()),
            data: json!({
                "project": project,
                "source": "schedule",
                "before": { "start": current.start, "end": current.end, "assignee": task.assignee_user_id },
                "after": { "start": to.start, "end": to.end, "assignee": new_assignee },
            }),
            at: now,
        },
    )
    .await?;

    let touched: Vec<Touched> = new_assignee
        .filter(|_| dates.is_some() || assignee.is_some())
        .map(|person| Touched {
            person,
            item: ItemRef::Task(id),
            span: to,
        })
        .into_iter()
        .collect();
    let moved = dates.map(|d| (current, d));
    let warnings = warnings_after(conn, moved, &touched).await?;
    Ok(ChangeOutcome::Applied {
        plan_status,
        shifted_tasks: 0,
        grown_milestone: grown,
        released,
        requested,
        recorded,
        warnings,
    })
}

/// A decided request: status, kind, milestone, from and to dates, and what a schedule drag
/// wanted (migration 0025: its span and task), and the ask it belongs to (0127).
type ApprovedRow = (
    String,
    String,
    Option<Uuid>,
    NaiveDate,
    Option<NaiveDate>,
    Option<NaiveDate>,
    Option<NaiveDate>,
    Option<Uuid>,
    Option<Uuid>,
);

/// The audit source of a change the client's approval made (gates P-9, S-2).
pub(crate) const APPROVAL_SOURCE: &str = "client_approval";

/// When the client approves a move (in the portal, or recorded for them), the bar follows by
/// itself (owner answer 3), in the decide route's transaction, right after the `Approved`
/// decision. It opens the change window itself, since a client's decision writes the rows.
///
/// - A move asked from the **schedule** lands exactly where it was dropped (gate C-1): a
///   milestone gets the dragged span (a shift carries its tasks), a task gets its span and
///   stretches its milestone to cover it. The change is planned again against what is stored
///   now; when it no longer fits (the milestone was resized meanwhile, the task is gone or
///   finished), the milestone's end is extended instead, as below.
/// - A move asked because **the studio is late** (a request of a group, 0127) lands its step and
///   tasks where the ask planned them (`delays::land_asked`).
/// - A move asked on the **project page** extends the milestone's end out to the new client
///   date; its start and tasks stay (`domain::schedule::extension_after_approval`).
///
/// Audited as `milestone.updated` / `task.updated` with `source = "client_approval"` and the
/// request. Answers the milestone's new span, or `None` when nothing moved (not an approved
/// move, the milestone moved on since, nothing to extend).
pub async fn extend_after_approval(
    conn: &mut PgConnection,
    request: DateChangeId,
    by: UserId,
    now: DateTime<Utc>,
) -> Result<Option<Span>, sqlx::Error> {
    allowing_agreed_change(conn, async |c| {
        let Some(project) = crate::date_changes::project_of(c, request).await? else {
            return Ok(None);
        };
        let Some(plan) = lock_project(c, project).await? else {
            return Ok(None);
        };
        let now = crate::history::after_lock(c, project, now).await?;
        let row: Option<ApprovedRow> = sqlx::query_as(concat!(
            "select status, kind, milestone_id, from_date, to_date, wanted_start, wanted_end, ",
            "task_id, group_id from app.date_change_requests where id = $1",
        ))
        .bind(request.as_uuid())
        .fetch_optional(&mut *c)
        .await?;
        let Some((status, kind, Some(milestone), from, Some(to), w_start, w_end, task, group)) =
            row
        else {
            return Ok(None);
        };
        if status != "approved" || kind != "move" {
            return Ok(None);
        }
        let Some(m) = crate::milestones::get(c, MilestoneId(milestone))
            .await?
            .filter(|m| m.project_id == project && m.agreed_date == Some(to))
        else {
            return Ok(None);
        };
        // One of an ask (0127): the step and its tasks move by the ask's working days.
        if let Some(group) = group {
            let landed =
                crate::delays::land_asked(c, project, group, milestone, request, by, now).await?;
            if landed.is_some() {
                return Ok(landed);
            }
        }
        if let Some(wanted) = w_start.zip(w_end).and_then(|(a, b)| Span::new(a, b)) {
            let landed = match task {
                Some(t) => {
                    land_task(c, project, plan, &m, TaskId(t), wanted, request, by, now).await?
                }
                None => land_milestone(c, project, plan, &m, wanted, request, by, now).await?,
            };
            if landed.is_some() {
                return Ok(landed);
            }
        }
        let Some((span, effect)) = extension_after_approval(plan, &m.facts(), from) else {
            return Ok(None);
        };
        let before = row_span(&m)?;
        sqlx::query(
            "update app.milestones set planned_end = $2, dates_placeholder = false where id = $1",
        )
        .bind(milestone)
        .bind(span.end)
        .execute(&mut *c)
        .await?;
        apply_effect(c, project, plan, effect, now).await?;
        record(
            c,
            AuditEntry {
                actor: Some(by),
                preview_of: None,
                action: "milestone.updated",
                target_type: "milestone",
                target_id: Some(milestone),
                data: json!({
                    "project": project,
                    "source": APPROVAL_SOURCE,
                    "before": milestone_values(&m, before, m.agreed_date),
                    "after": milestone_values(&m, span, m.agreed_date),
                    "extended_by_approval": request,
                }),
                at: now,
            },
        )
        .await?;
        Ok(Some(span))
    })
    .await
}

/// A milestone's schedule move, approved: give it `wanted` (a shift carries its tasks), when
/// that still plans freely against what is stored. `None` writes nothing.
#[allow(clippy::too_many_arguments)]
async fn land_milestone(
    c: &mut PgConnection,
    project: ProjectId,
    plan: PlanStatus,
    m: &MilestoneRow,
    wanted: Span,
    request: DateChangeId,
    by: UserId,
    now: DateTime<Utc>,
) -> Result<Option<Span>, sqlx::Error> {
    let before = row_span(m)?;
    if !draggable(m.status) || wanted == before {
        return Ok(None);
    }
    let tasks = crate::tasks::list(c, m.id).await?;
    let spans: Vec<Span> = tasks.iter().map(task_span).collect::<Result<_, _>>()?;
    let Ok(p) = plan_milestone_dates(plan, &m.facts(), m.id, &spans, wanted) else {
        return Ok(None);
    };
    if p.crossing.is_some() || p.effect != EditEffect::Free {
        return Ok(None);
    }
    sqlx::query(
        "update app.milestones set planned_start = $2, planned_end = $3, dates_placeholder = false where id = $1",
    )
    .bind(m.id.as_uuid())
    .bind(wanted.start)
    .bind(wanted.end)
    .execute(&mut *c)
    .await?;
    let mut ordered: Vec<&TaskRow> = tasks.iter().collect();
    ordered.sort_by_key(|t| t.id);
    let mut shifted = Vec::new();
    if p.shift_tasks_by != 0 {
        for t in ordered {
            let was = task_span(t)?;
            let after = was.shifted(p.shift_tasks_by);
            sqlx::query("update app.tasks set planned_start = $2, planned_end = $3 where id = $1")
                .bind(t.id.as_uuid())
                .bind(after.start)
                .bind(after.end)
                .execute(&mut *c)
                .await?;
            shifted
                .push(json!({ "task": t.id, "before": span_json(was), "after": span_json(after) }));
        }
    }
    let mut data = json!({
        "project": project,
        "source": APPROVAL_SOURCE,
        "before": milestone_values(m, before, m.agreed_date),
        "after": milestone_values(m, wanted, m.agreed_date),
        "extended_by_approval": request,
    });
    if !shifted.is_empty() {
        data["tasks_shifted"] = serde_json::Value::Array(shifted);
    }
    record(
        c,
        AuditEntry {
            actor: Some(by),
            preview_of: None,
            action: "milestone.updated",
            target_type: "milestone",
            target_id: Some(m.id.as_uuid()),
            data,
            at: now,
        },
    )
    .await?;
    Ok(Some(wanted))
}

/// A task's schedule move, approved: give the task `wanted` and stretch its milestone to cover
/// it, when the task is still open in that milestone and that still plans freely. `None`
/// writes nothing.
#[allow(clippy::too_many_arguments)]
async fn land_task(
    c: &mut PgConnection,
    project: ProjectId,
    plan: PlanStatus,
    m: &MilestoneRow,
    task: TaskId,
    wanted: Span,
    request: DateChangeId,
    by: UserId,
    now: DateTime<Utc>,
) -> Result<Option<Span>, sqlx::Error> {
    let Some(t) = crate::tasks::get(c, task)
        .await?
        .filter(|t| t.milestone_id == m.id && draggable(t.status))
    else {
        return Ok(None);
    };
    let was = task_span(&t)?;
    let siblings: Vec<Span> = crate::tasks::list(c, m.id)
        .await?
        .iter()
        .filter(|s| s.id != task)
        .map(task_span)
        .collect::<Result<_, _>>()?;
    let Ok(p) = plan_task_dates(plan, &m.facts(), m.id, &siblings, t.status, wanted) else {
        return Ok(None);
    };
    if p.crossing.is_some() || p.effect != EditEffect::Free {
        return Ok(None);
    }
    let before = row_span(m)?;
    sqlx::query("update app.tasks set planned_start = $2, planned_end = $3 where id = $1")
        .bind(task.as_uuid())
        .bind(wanted.start)
        .bind(wanted.end)
        .execute(&mut *c)
        .await?;
    let span = p.milestone_span.unwrap_or(before);
    if span != before {
        sqlx::query(
            "update app.milestones set planned_start = $2, planned_end = $3, dates_placeholder = false where id = $1",
        )
        .bind(m.id.as_uuid())
        .bind(span.start)
        .bind(span.end)
        .execute(&mut *c)
        .await?;
        record(
            c,
            AuditEntry {
                actor: Some(by),
                preview_of: None,
                action: "milestone.updated",
                target_type: "milestone",
                target_id: Some(m.id.as_uuid()),
                data: json!({
                    "project": project,
                    "source": APPROVAL_SOURCE,
                    "before": milestone_values(m, before, m.agreed_date),
                    "after": milestone_values(m, span, m.agreed_date),
                    "grown_by_task": task,
                    "extended_by_approval": request,
                }),
                at: now,
            },
        )
        .await?;
    }
    record(
        c,
        AuditEntry {
            actor: Some(by),
            preview_of: None,
            action: "task.updated",
            target_type: "task",
            target_id: Some(task.as_uuid()),
            data: json!({
                "project": project,
                "source": APPROVAL_SOURCE,
                "before": { "start": was.start, "end": was.end, "assignee": t.assignee_user_id },
                "after": { "start": wanted.start, "end": wanted.end, "assignee": t.assignee_user_id },
                "extended_by_approval": request,
            }),
            at: now,
        },
    )
    .await?;
    Ok(Some(span))
}
