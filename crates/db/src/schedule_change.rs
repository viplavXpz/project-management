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
use domain::planning::{PlanStatus, WorkStatus};
use domain::schedule::{
    Calendar, Consent, Crossing, DatePlan, ItemRef, Span, as_agreed, draggable,
    extension_after_approval, overbookings_within, plan_milestone_dates, plan_task_dates,
};
use serde_json::json;
use sqlx::PgConnection;
use uuid::Uuid;

use crate::audit::{AuditEntry, record};
use crate::date_changes::{Asked, RecordChangeOutcome, RequestInput, RequestOutcome};
use crate::milestones::{
    MilestoneRow, allowing_agreed_change, apply_effect, ensure_member, lock_project,
    remove_milestone_assignees,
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
    /// milestone needs it too (D1). Without it that change is a `NotFound`.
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
        warnings: Vec<Warning>,
    },
    /// What the person saw is not what is stored any more (`409 schedule_changed`).
    Changed,
    NotFound,
    /// A rule refused it; the text is the API error code. Nothing was written.
    Refused(&'static str),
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
    match input.item {
        Item::Milestone(id) => change_milestone(conn, project, plan, id, input, by, today, now).await,
        Item::Task(id) => change_task(conn, project, plan, id, input, by, today, now).await,
    }
}

fn sorted(mut list: Vec<UserId>) -> Vec<UserId> {
    list.sort();
    list.dedup();
    list
}

/// Whether `to` can be given work today (active, not a freelancer whose access ended).
async fn assignable(conn: &mut PgConnection, to: UserId, today: NaiveDate) -> Result<bool, sqlx::Error> {
    crate::project_people::all_assignable(conn, &[to.as_uuid()], today).await
}

/// Whether a change already waits for the client on the milestone.
async fn request_pending(conn: &mut PgConnection, milestone: MilestoneId) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "select exists (select 1 from app.date_change_requests \
         where milestone_id = $1 and status = 'pending')",
    )
    .bind(milestone.as_uuid())
    .fetch_one(conn)
    .await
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
                holiday: holidays.iter().find(|(d, _)| *d == date).map(|(_, n)| n.clone()),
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
/// changed). Failing to read (a window too large) gives no warnings rather than an error.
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
    let WindowOutcome::Rows(w) = window(conn, hull).await? else {
        return Ok(Vec::new());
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
    let overbooked = overbookings_within(&bookings(&w), &cal, hull);
    for t in touched {
        for o in overbooked
            .iter()
            .filter(|o| o.person == t.person && o.items.contains(&t.item) && o.span.overlaps(&t.span))
        {
            let warning = Warning::DoubleBooked {
                person: t.person,
                span: o.span,
                with: o.items.iter().copied().filter(|i| *i != t.item).collect(),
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

/// Answer `NeedsConsent` or carry on: the consents the plan needs against those given.
fn missing(plan: &DatePlan, accept: &[Consent]) -> bool {
    plan.needs.iter().any(|n| !accept.contains(n))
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

/// Handle a change that passes `milestone`'s agreed date (Concurrency rules 2 and 3), under
/// the caller's project lock and after its `expected` check. `replanned` is the whole change
/// planned again as if the client had agreed the wanted date; `may_extend` says whether the
/// caller may make the milestone edit it implies (a task growing its milestone). Every answer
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
    moved: Option<(Span, Span)>,
    by: UserId,
    now: DateTime<Utc>,
) -> Result<Crossed, sqlx::Error> {
    let blocked = blocked(conn, plan, milestone.id).await?;
    let question = async |conn: &mut PgConnection, needs: Vec<Consent>| {
        let warnings = match moved {
            Some((before, after)) => non_working_warnings(conn, before, after).await?,
            None => Vec::new(),
        };
        Ok::<_, sqlx::Error>(Crossed::Answer(ChangeOutcome::NeedsConsent {
            needs,
            crossing: Some(CrossingInfo {
                milestone: c.milestone,
                milestone_name: milestone.name.clone(),
                agreed: c.agreed,
                wanted: c.wanted,
                blocked,
            }),
            warnings,
        }))
    };
    let Some(choice) = &input.crossing else {
        let needs = replanned.map(|p| p.needs).unwrap_or_default();
        return question(conn, needs).await;
    };
    if let Some(code) = blocked {
        return Ok(Crossed::Answer(ChangeOutcome::Refused(code)));
    }
    match choice {
        CrossingChoice::Ask { reason } => {
            let asked = RequestInput {
                milestone: c.milestone,
                asked: Asked::Move(c.wanted),
                reason: reason.clone(),
            };
            Ok(match crate::date_changes::request(conn, project, &asked, by, now).await? {
                RequestOutcome::Created(id) => Crossed::Asked(id),
                RequestOutcome::NotFound => Crossed::Answer(ChangeOutcome::NotFound),
                RequestOutcome::Refused(code) => Crossed::Answer(ChangeOutcome::Refused(code)),
            })
        }
        CrossingChoice::Record { agreement, reason } => {
            // The full re-check: the change must pass as if the client had agreed.
            let p = match replanned {
                Ok(p) if p.crossing.is_none() => p,
                Ok(_) => return Ok(Crossed::Answer(ChangeOutcome::Refused("beyond_agreed_date"))),
                Err(code) => return Ok(Crossed::Answer(ChangeOutcome::Refused(code))),
            };
            if p.milestone_span.is_some() && !may_extend {
                return Ok(Crossed::Answer(ChangeOutcome::NotFound));
            }
            if missing(&p, &input.accept) {
                return question(conn, p.needs.clone()).await;
            }
            let asked = RequestInput {
                milestone: c.milestone,
                asked: Asked::Move(c.wanted),
                reason: reason.clone().unwrap_or_else(|| agreement.note.clone()),
            };
            Ok(
                match crate::date_changes::record_agreed_change(conn, project, &asked, by, agreement, now)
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
            return Ok(ChangeOutcome::Refused("has_tasks"));
        }
        if a.from.is_some_and(|f| !assignees.contains(&f)) {
            return Ok(ChangeOutcome::Refused("not_an_assignee"));
        }
        if let Some(to) = a.to
            && (assignees.contains(&to) || !assignable(conn, to, today).await?)
        {
            return Ok(ChangeOutcome::Refused("invalid_assignee"));
        }
    }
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
        let replanned = plan_milestone_dates(plan, &as_agreed(&row.facts(), c.wanted), id, &task_spans, to);
        let moved = Some((current, to));
        match cross(conn, project, plan, &row, c, replanned, true, input, moved, by, now).await? {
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
    if let Some(p) = &date_plan
        && missing(p, &input.accept)
    {
        let warnings = non_working_warnings(conn, current, p.milestone_span.unwrap_or(current)).await?;
        return Ok(ChangeOutcome::NeedsConsent {
            needs: p.needs.clone(),
            crossing: None,
            warnings,
        });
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
                sqlx::query("update app.tasks set planned_start = $2, planned_end = $3 where id = $1")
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
    let siblings: Vec<Span> = crate::tasks::list(conn, parent.id)
        .await?
        .iter()
        .filter(|t| t.id != id)
        .map(task_span)
        .collect::<Result<_, _>>()?;
    let parent_span = row_span(&parent)?;
    let mut date_plan = match dates {
        Some(to) => match plan_task_dates(plan, &parent.facts(), parent.id, &siblings, task.status, to) {
            Ok(p) => Some(p),
            Err(code) => return Ok(ChangeOutcome::Refused(code)),
        },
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
        let moved = Some((current, to));
        let may = input.may_extend_milestone;
        match cross(conn, project, plan, &parent, c, replanned, may, input, moved, by, now).await? {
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
    if let Some(p) = &date_plan {
        // Stretching the milestone is a milestone edit: the caller needs that right too.
        if p.milestone_span.is_some() && !input.may_extend_milestone {
            return Ok(ChangeOutcome::NotFound);
        }
        if missing(p, &input.accept) {
            let warnings = non_working_warnings(conn, current, dates.unwrap_or(current)).await?;
            return Ok(ChangeOutcome::NeedsConsent {
                needs: p.needs.clone(),
                crossing: None,
                warnings,
            });
        }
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

/// A decided request: status, kind, milestone, from and to dates.
type ApprovedRow = (String, String, Option<Uuid>, NaiveDate, Option<NaiveDate>);

/// Owner answer 3: when the client approves a move to a later date (in the portal, or recorded
/// for them), the bar extends by itself: the milestone's planned end moves out to the new
/// client date, its start and tasks stay. Called by the decide routes right after an
/// `Approved` decision, in the same transaction; it opens the change window itself, since a
/// client's decision writes the row. Answers the milestone's new span, or `None` when there is
/// nothing to extend (`domain::schedule::extension_after_approval`), the request is not an
/// approved move, or the milestone moved on since.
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
        let row: Option<ApprovedRow> =
            sqlx::query_as(
                "select status, kind, milestone_id, from_date, to_date \
                 from app.date_change_requests where id = $1",
            )
            .bind(request.as_uuid())
            .fetch_optional(&mut *c)
            .await?;
        let Some((status, kind, Some(milestone), from, Some(to))) = row else {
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
                    "source": "schedule",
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
