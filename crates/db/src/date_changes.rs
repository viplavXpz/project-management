//! Change requests: the only way an agreed date moves, and the only way a milestone with an
//! agreed date is removed or made internal. The studio asks, the client approves or declines;
//! until approval nothing changes.
//!
//! Rules (plan D6, review fixes C-2 / P-1 / B2-2 / P-5):
//! - any change to an agreed date goes through a request, earlier or later; a request to move
//!   earlier is accepted only when the milestone is already planned to finish by then
//!   (`to_date >= planned_end`); approving a move changes only `agreed_date`;
//! - a move must keep the client-facing milestones in order of their due dates, when asked and
//!   again when approved (`dates_out_of_order`);
//! - removing (or making internal) a milestone with an agreed date is a request too; approval
//!   deletes the milestone (or makes it internal) and reopens the plan like any structural change;
//! - while a plan is Sent, nothing is asked or approved (`plan_sent`): the client is confirming a
//!   snapshot, and live rows must not move under it;
//! - a decided request outlives its milestone (it keeps the milestone's name).

//!
//! Plan 3B: a Lead may record the client's decision on their behalf (`record_decision`), or
//! record a change agreed before it was ever raised in the portal (`record_agreed_change`:
//! request and approval in one step). Both follow the client's rules exactly and link an
//! on-behalf record; every decision, the client's or a recorded one, appends a client-safe
//! history row in the same transaction.

use chrono::{DateTime, NaiveDate, Utc};
use domain::approval::{self, ApprovalStatus, Decision};
use domain::ids::{DateChangeId, MilestoneId, OnBehalfId, ProjectId, UserId};
use domain::on_behalf::{Agreement, SubjectKind};
use domain::planning::{
    ChangeKind, MilestoneKind, PlanStatus, due_fits_client_order, structure_edit_effect, today_ist,
};
use domain::principal::Side;
use sqlx::postgres::PgRow;
use sqlx::{Connection, PgConnection, Row};
use uuid::Uuid;

use crate::audit::{AuditEntry, record};
use crate::history::{HistoryKind, NewHistory};
use crate::milestones::{
    MilestoneRow, allowing_agreed_change, apply_effect, delete_unless_media, has_media,
    list_studio, lock_project, people_of, release_people, strands_moves,
};
use crate::plans::{OnBehalfClientView, OnBehalfView, client_view, studio_view};

/// What the studio asks the client to approve.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Asked {
    /// A new agreed date.
    Move(NaiveDate),
    /// Remove the milestone.
    Remove,
    /// Make the milestone internal (its agreed date goes).
    MakeInternal,
}

impl Asked {
    pub fn kind(self) -> ChangeKind {
        match self {
            Asked::Move(_) => ChangeKind::Move,
            Asked::Remove => ChangeKind::Remove,
            Asked::MakeInternal => ChangeKind::MakeInternal,
        }
    }

    fn to_date(self) -> Option<NaiveDate> {
        match self {
            Asked::Move(date) => Some(date),
            Asked::Remove | Asked::MakeInternal => None,
        }
    }
}

/// What a move asked from the schedule wanted (gate C-1, migration 0025): the span the dragged
/// item should have once the client agrees, and the task when a task was dragged. Approving
/// such a request puts the item exactly there
/// ([`crate::schedule_change::extend_after_approval`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Wanted {
    pub span: domain::schedule::Span,
    pub task: Option<domain::ids::TaskId>,
}

#[derive(Debug, Clone)]
pub struct RequestInput {
    pub milestone: MilestoneId,
    pub asked: Asked,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RequestOutcome {
    Created(DateChangeId),
    NotFound,
    /// `plan_sent`, `not_agreed`, `same_date`, `earlier_than_planned_end`, `dates_out_of_order`,
    /// `delivery_required` or `request_pending`.
    Refused(&'static str),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DecideOutcome {
    Approved,
    Declined,
    AlreadyDecided,
    /// The studio withdrew the request before it was decided (CLIENT-4: its own wording).
    Withdrawn,
    NotFound,
    /// Nothing was changed: the plan is Sent (`plan_sent`), the milestone's planned end moved past
    /// the requested date meanwhile (`planned_end_after_new_date`), the move would now break the
    /// client-facing order (`dates_out_of_order`), or the date asked about is no longer the
    /// agreed one (`request_stale`).
    Refused(&'static str),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecordChangeOutcome {
    /// The request was raised and approved on the client's behalf in one step.
    Approved(DateChangeId),
    /// A request refusal (`plan_sent`, `not_agreed`, `same_date`, `earlier_than_planned_end`,
    /// `dates_out_of_order`, `delivery_required`, `has_versions`, `request_pending`) or a
    /// decision refusal. Nothing is written.
    Refused(&'static str),
    NotFound,
}

/// A request as studio users see it (`R = OnBehalfView`, with the recorder) or as client users
/// see it ([`ClientDateChangeRow`]: the record without the recorder).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DateChangeRow<R = OnBehalfView> {
    pub id: DateChangeId,
    pub kind: ChangeKind,
    /// `None` once the milestone is gone (an approved removal).
    pub milestone_id: Option<MilestoneId>,
    /// The milestone's current name, or the name it had when it was removed.
    pub milestone_name: String,
    pub from_date: NaiveDate,
    /// Set for moves only.
    pub to_date: Option<NaiveDate>,
    pub reason: String,
    /// `pending`, `approved`, `declined` or `withdrawn`.
    pub status: String,
    pub requested_by: UserId,
    pub requested_at: DateTime<Utc>,
    pub decided_at: Option<DateTime<Utc>>,
    pub decided_by: Option<UserId>,
    pub decision_note: Option<String>,
    /// Set when the studio recorded the decision on the client's behalf.
    pub on_behalf: Option<R>,
    /// The requests of one ask share it (0127): the client approves them with one press.
    pub group_id: Option<Uuid>,
}

/// A request as client users get it: the record's how, when and note, never who recorded it.
pub type ClientDateChangeRow = DateChangeRow<OnBehalfClientView>;

impl<R> DateChangeRow<R> {
    /// The same row without its record.
    pub fn without_record<S>(self) -> DateChangeRow<S> {
        DateChangeRow {
            id: self.id,
            kind: self.kind,
            milestone_id: self.milestone_id,
            milestone_name: self.milestone_name,
            from_date: self.from_date,
            to_date: self.to_date,
            reason: self.reason,
            status: self.status,
            requested_by: self.requested_by,
            requested_at: self.requested_at,
            decided_at: self.decided_at,
            decided_by: self.decided_by,
            decision_note: self.decision_note,
            on_behalf: None,
            group_id: self.group_id,
        }
    }
}

/// Who decides: the client in the portal, or the studio recording the client's decision (the
/// record is inserted after the rules pass, or was inserted already by the one-step path).
#[derive(Clone, Copy)]
enum Who<'a> {
    Client,
    Record(&'a Agreement),
    Recorded(OnBehalfId, &'a Agreement),
}

fn audit(
    by: UserId,
    action: &'static str,
    request: Uuid,
    data: serde_json::Value,
    at: DateTime<Utc>,
) -> AuditEntry {
    AuditEntry {
        actor: Some(by),
        preview_of: None,
        action,
        target_type: "date_change_request",
        target_id: Some(request),
        data,
        at,
    }
}

/// Whether moving the milestone at `position` to `new_due` keeps the client-facing order.
async fn fits_order(
    conn: &mut PgConnection,
    project: ProjectId,
    position: i32,
    new_due: NaiveDate,
) -> Result<bool, sqlx::Error> {
    let facts: Vec<_> = list_studio(conn, project)
        .await?
        .iter()
        .map(|m| m.facts())
        .collect();
    Ok(due_fits_client_order(&facts, position, new_due))
}

pub async fn request(
    conn: &mut PgConnection,
    project: ProjectId,
    input: &RequestInput,
    by: UserId,
    now: DateTime<Utc>,
) -> Result<RequestOutcome, sqlx::Error> {
    request_wanted(conn, project, input, None, by, now).await
}

/// [`request`], keeping what a schedule drag wanted (a move only) so that approving it lands
/// the item exactly there.
pub async fn request_wanted(
    conn: &mut PgConnection,
    project: ProjectId,
    input: &RequestInput,
    wanted: Option<Wanted>,
    by: UserId,
    now: DateTime<Utc>,
) -> Result<RequestOutcome, sqlx::Error> {
    let Some(plan) = lock_project(conn, project).await? else {
        return Ok(RequestOutcome::NotFound);
    };
    let now = crate::history::after_lock(conn, project, now).await?;
    let (name, agreed) = match check_request(conn, project, plan, input).await? {
        Ok(checked) => checked,
        Err(outcome) => return Ok(outcome),
    };
    let wanted = wanted.filter(|_| matches!(input.asked, Asked::Move(_)));
    let id = DateChangeId::new();
    insert_request(
        conn, project, id, input, wanted, &name, agreed, by, now, None,
    )
    .await?;
    Ok(RequestOutcome::Created(id))
}

/// The request rules, under the caller's project lock. `Ok` carries the milestone's name and
/// agreed date; `Err` the outcome to answer (`NotFound` or a refusal).
async fn check_request(
    conn: &mut PgConnection,
    project: ProjectId,
    plan: PlanStatus,
    input: &RequestInput,
) -> Result<Result<(String, NaiveDate), RequestOutcome>, sqlx::Error> {
    use RequestOutcome::{NotFound, Refused};
    let milestone: Option<(String, String, i32, Option<NaiveDate>, NaiveDate)> = sqlx::query_as(
        "select name, kind, position, agreed_date, planned_end from app.milestones \
         where id = $1 and project_id = $2",
    )
    .bind(input.milestone.as_uuid())
    .bind(project.as_uuid())
    .fetch_optional(&mut *conn)
    .await?;
    let Some((name, kind, position, agreed, planned_end)) = milestone else {
        return Ok(Err(NotFound));
    };
    if plan == PlanStatus::Sent {
        return Ok(Err(Refused("plan_sent")));
    }
    let Some(agreed) = agreed else {
        return Ok(Err(Refused("not_agreed")));
    };
    match input.asked {
        Asked::Move(to_date) => {
            if to_date == agreed {
                return Ok(Err(Refused("same_date")));
            }
            if to_date < planned_end {
                return Ok(Err(Refused("earlier_than_planned_end")));
            }
            if !fits_order(conn, project, position, to_date).await? {
                return Ok(Err(Refused("dates_out_of_order")));
            }
            // CLIENT-13: it must also fit with the dates other requests ask for, whichever the
            // client approves first: theirs with this one approved, and this one with theirs.
            let moved = |m: &MilestoneRow| {
                let mut facts = m.facts();
                if m.id == input.milestone {
                    facts.agreed_date = Some(to_date);
                }
                facts
            };
            if strands_moves(conn, project, moved, None).await? {
                return Ok(Err(Refused("strands_request")));
            }
        }
        Asked::Remove | Asked::MakeInternal => {
            // Every plan keeps exactly one final delivery.
            if kind == MilestoneKind::Delivery.as_str() {
                return Ok(Err(Refused("delivery_required")));
            }
            // A milestone with versions is history (D21): it is never removed.
            if input.asked == Asked::Remove && has_media(conn, input.milestone).await? {
                return Ok(Err(Refused("has_versions")));
            }
        }
    }
    let pending: bool = sqlx::query_scalar(
        "select exists (select 1 from app.date_change_requests where milestone_id = $1 and status = 'pending')",
    )
    .bind(input.milestone.as_uuid())
    .fetch_one(&mut *conn)
    .await?;
    if pending {
        return Ok(Err(Refused("request_pending")));
    }
    Ok(Ok((name, agreed)))
}

/// Insert a checked request and its audit entry (with the record when the studio records an
/// agreed change in one step).
#[allow(clippy::too_many_arguments)]
async fn insert_request(
    conn: &mut PgConnection,
    project: ProjectId,
    id: DateChangeId,
    input: &RequestInput,
    wanted: Option<Wanted>,
    name: &str,
    agreed: NaiveDate,
    by: UserId,
    now: DateTime<Utc>,
    on_behalf: Option<serde_json::Value>,
) -> Result<(), sqlx::Error> {
    let to_date = input.asked.to_date();
    sqlx::query(
        "insert into app.date_change_requests \
         (id, studio_id, project_id, milestone_id, milestone_name, kind, from_date, to_date, reason, \
          requested_by, requested_at, wanted_start, wanted_end, task_id) \
         values ($1, app.current_studio_id(), $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13)",
    )
    .bind(id.as_uuid())
    .bind(project.as_uuid())
    .bind(input.milestone.as_uuid())
    .bind(name)
    .bind(input.asked.kind().as_str())
    .bind(agreed)
    .bind(to_date)
    .bind(&input.reason)
    .bind(by.as_uuid())
    .bind(now)
    .bind(wanted.map(|w| w.span.start))
    .bind(wanted.map(|w| w.span.end))
    .bind(wanted.and_then(|w| w.task).map(|t| t.as_uuid()))
    .execute(&mut *conn)
    .await?;
    let mut data = serde_json::json!({
        "project": project,
        "milestone": input.milestone,
        "milestone_name": name,
        "kind": input.asked.kind(),
        "from": agreed,
        "to": to_date,
    });
    if let Some(w) = wanted {
        data["wanted"] =
            serde_json::json!({ "start": w.span.start, "end": w.span.end, "task": w.task });
    }
    if let Some(on_behalf) = on_behalf {
        data["on_behalf"] = on_behalf;
    }
    record(
        conn,
        audit(by, "date_change.requested", id.as_uuid(), data, now),
    )
    .await?;
    Ok(())
}

/// Record a change agreed with the client before it was ever raised in the portal (D7): the
/// request and its approval on the client's behalf, in one transaction under one project lock.
/// The request's rules apply first, then the decision's; any refusal writes nothing. Both audit
/// entries carry the one record. The caller holds `date_change.request` and
/// `client_decision.record` and validated the agreement.
pub async fn record_agreed_change(
    conn: &mut PgConnection,
    project: ProjectId,
    input: &RequestInput,
    recorder: UserId,
    a: &Agreement,
    now: DateTime<Utc>,
) -> Result<RecordChangeOutcome, sqlx::Error> {
    allowing_agreed_change(conn, async |c| {
        let Some(plan) = lock_project(c, project).await? else {
            return Ok(RecordChangeOutcome::NotFound);
        };
        let now = crate::history::after_lock(c, project, now).await?;
        let (name, agreed) = match check_request(c, project, plan, input).await? {
            Ok(checked) => checked,
            Err(RequestOutcome::Refused(code)) => return Ok(RecordChangeOutcome::Refused(code)),
            Err(_) => return Ok(RecordChangeOutcome::NotFound),
        };
        // A savepoint: should the decision refuse after the request was written, neither stays.
        let mut sp = c.begin().await?;
        let id = DateChangeId::new();
        // The request first: a record decides only a pending request (gate S-2). Its id is
        // chosen here so the request's audit entry carries the record too.
        let record_id = OnBehalfId::new();
        insert_request(
            &mut sp,
            project,
            id,
            input,
            None,
            &name,
            agreed,
            recorder,
            now,
            Some(crate::on_behalf::audit_value(record_id, a)),
        )
        .await?;
        crate::on_behalf::insert_with_id(
            &mut sp,
            record_id,
            project,
            SubjectKind::DateChangeDecision,
            id.as_uuid(),
            a,
            recorder,
            now,
        )
        .await?;
        let decided = decide_in_window(
            &mut sp,
            id,
            true,
            None,
            recorder,
            now,
            Who::Recorded(record_id, a),
        )
        .await?;
        let outcome = match decided {
            DecideOutcome::Approved => RecordChangeOutcome::Approved(id),
            DecideOutcome::Refused(code) => RecordChangeOutcome::Refused(code),
            DecideOutcome::NotFound => RecordChangeOutcome::NotFound,
            DecideOutcome::AlreadyDecided | DecideOutcome::Withdrawn | DecideOutcome::Declined => {
                RecordChangeOutcome::Refused("already_decided")
            }
        };
        if matches!(outcome, RecordChangeOutcome::Approved(_)) {
            sp.commit().await?;
        } else {
            sp.rollback().await?;
        }
        Ok(outcome)
    })
    .await
}

/// The project a request belongs to, for routes that only have the request id.
pub async fn project_of(
    conn: &mut PgConnection,
    id: DateChangeId,
) -> Result<Option<ProjectId>, sqlx::Error> {
    let project: Option<Uuid> =
        sqlx::query_scalar("select project_id from app.date_change_requests where id = $1")
            .bind(id.as_uuid())
            .fetch_optional(conn)
            .await?;
    Ok(project.map(ProjectId))
}

/// Approve or decline a request. Together with confirming a plan this is what a client writes, so
/// it runs inside the transaction-local change window the update policies require. The client's
/// history row is appended inside that window.
pub async fn decide(
    conn: &mut PgConnection,
    id: DateChangeId,
    approve: bool,
    note: Option<&str>,
    by: UserId,
    now: DateTime<Utc>,
) -> Result<DecideOutcome, sqlx::Error> {
    allowing_agreed_change(conn, async |c| {
        decide_in_window(c, id, approve, note, by, now, Who::Client).await
    })
    .await
}

/// Approve or decline a pending request on the client's behalf (D7): the client's rules
/// exactly (`plan_sent`, `request_stale`, `planned_end_after_new_date`, `dates_out_of_order`,
/// `already_decided`), then the record (`date_change_decision`) before the status update that
/// links it. No decision note; the record's note says how it was agreed. The caller holds
/// `client_decision.record` and validated the agreement.
pub async fn record_decision(
    conn: &mut PgConnection,
    id: DateChangeId,
    approve: bool,
    recorder: UserId,
    a: &Agreement,
    now: DateTime<Utc>,
) -> Result<DecideOutcome, sqlx::Error> {
    allowing_agreed_change(conn, async |c| {
        decide_in_window(c, id, approve, None, recorder, now, Who::Record(a)).await
    })
    .await
}

type Pending = (
    String,
    String,
    Option<Uuid>,
    String,
    NaiveDate,
    Option<NaiveDate>,
    String,
);

async fn decide_in_window(
    conn: &mut PgConnection,
    id: DateChangeId,
    approve: bool,
    note: Option<&str>,
    by: UserId,
    now: DateTime<Utc>,
    who: Who<'_>,
) -> Result<DecideOutcome, sqlx::Error> {
    let Some(project) = project_of(conn, id).await? else {
        return Ok(DecideOutcome::NotFound);
    };
    // The project lock serialises two simultaneous decisions on the same request.
    let Some(plan) = lock_project(conn, project).await? else {
        return Ok(DecideOutcome::NotFound);
    };
    let now = crate::history::after_lock(conn, project, now).await?;
    let row: Option<Pending> = sqlx::query_as(
        "select status, kind, milestone_id, milestone_name, from_date, to_date, reason \
         from app.date_change_requests where id = $1 for update",
    )
    .bind(id.as_uuid())
    .fetch_optional(&mut *conn)
    .await?;
    let Some((status, kind, milestone, name, from_date, to_date, reason)) = row else {
        return Ok(DecideOutcome::NotFound);
    };
    let kind = ChangeKind::parse(&kind).unwrap_or(ChangeKind::Move);
    // The one approval primitive (Plan 4 D7): the state machine and who may decide.
    let status = ApprovalStatus::parse(&status).unwrap_or(ApprovalStatus::Withdrawn);
    let decision = if approve {
        Decision::Approve
    } else {
        Decision::Decline
    };
    if approval::decide(status, kind.into(), decision, note).is_err() {
        return Ok(if status == ApprovalStatus::Withdrawn {
            DecideOutcome::Withdrawn
        } else {
            DecideOutcome::AlreadyDecided
        });
    }
    let (actor, recorded) = match who {
        Who::Client => (Side::Client, false),
        Who::Record(_) | Who::Recorded(..) => (Side::Studio, true),
    };
    if let Err(code) = approval::decider_ok(kind.into(), actor, recorded) {
        return Ok(DecideOutcome::Refused(code));
    }
    if approve {
        if plan == PlanStatus::Sent {
            return Ok(DecideOutcome::Refused("plan_sent"));
        }
        let Some(milestone) = milestone else {
            return Ok(DecideOutcome::Refused("request_stale"));
        };
        let (m_kind, agreed, planned_end, position): (String, Option<NaiveDate>, NaiveDate, i32) =
            sqlx::query_as(
                "select kind, agreed_date, planned_end, position from app.milestones where id = $1",
            )
            .bind(milestone)
            .fetch_one(&mut *conn)
            .await?;
        let m_kind = MilestoneKind::parse(&m_kind).unwrap_or(MilestoneKind::Internal);
        // The request was about a date that is still the agreed one on a client-facing
        // milestone; if that stopped being true, it cannot be approved.
        if !m_kind.client_facing() || agreed != Some(from_date) {
            return Ok(DecideOutcome::Refused("request_stale"));
        }
        match (kind, to_date) {
            (ChangeKind::Move, Some(to_date)) => {
                if planned_end > to_date {
                    return Ok(DecideOutcome::Refused("planned_end_after_new_date"));
                }
                if !fits_order(conn, project, position, to_date).await? {
                    return Ok(DecideOutcome::Refused("dates_out_of_order"));
                }
                sqlx::query("update app.milestones set agreed_date = $2 where id = $1")
                    .bind(milestone)
                    .bind(to_date)
                    .execute(&mut *conn)
                    .await?;
            }
            (ChangeKind::Remove, _) => {
                // The milestone's assignees go with it; whoever has no assignment left on the
                // project loses access, as when the studio deletes a milestone (review S3-1).
                let people = people_of(conn, MilestoneId(milestone)).await?;
                // Versions may have arrived since the request (even internal ones, which the
                // client cannot see): then it can no longer be approved.
                if !delete_unless_media(conn, MilestoneId(milestone)).await? {
                    return Ok(DecideOutcome::Refused("request_stale"));
                }
                release_people(conn, project, &people, Some(by), now).await?;
                apply_effect(
                    conn,
                    project,
                    plan,
                    structure_edit_effect(plan, m_kind),
                    now,
                )
                .await?;
            }
            (ChangeKind::MakeInternal, _) => {
                sqlx::query(
                    "update app.milestones set kind = 'internal', agreed_date = null where id = $1",
                )
                .bind(milestone)
                .execute(&mut *conn)
                .await?;
                apply_effect(
                    conn,
                    project,
                    plan,
                    structure_edit_effect(plan, m_kind),
                    now,
                )
                .await?;
            }
            (ChangeKind::Move, None) => return Ok(DecideOutcome::Refused("request_stale")),
        }
    }
    // Record before decision: the decision guard (D5) sees the record the status update links.
    let on_behalf = match who {
        Who::Client => None,
        Who::Record(a) => Some((
            crate::on_behalf::insert(
                conn,
                project,
                SubjectKind::DateChangeDecision,
                id.as_uuid(),
                a,
                by,
                now,
            )
            .await?,
            a,
        )),
        Who::Recorded(record_id, a) => Some((record_id, a)),
    };
    sqlx::query(
        "update app.date_change_requests \
         set status = $2, decided_by = $3, decided_at = $4, decision_note = $5, on_behalf_id = $6 \
         where id = $1",
    )
    .bind(id.as_uuid())
    .bind(if approve { "approved" } else { "declined" })
    .bind(by.as_uuid())
    .bind(now)
    .bind(note)
    .bind(on_behalf.map(|(r, _)| r.as_uuid()))
    .execute(&mut *conn)
    .await?;
    // What the client was told: the stored milestone name, the change, its dates and the
    // studio's reason (gate P-5; the client reads it on the request already).
    let facts = serde_json::json!({
        "change_kind": kind,
        "milestone_name": name,
        "from": from_date,
        "to": to_date,
        "reason": reason,
    });
    crate::history::append(
        conn,
        project,
        &NewHistory {
            kind: if approve {
                HistoryKind::DateChangeApproved
            } else {
                HistoryKind::DateChangeDeclined
            },
            actor_side: if on_behalf.is_some() {
                Side::Studio
            } else {
                Side::Client
            },
            actor: by,
            on_behalf: on_behalf.map(|(r, _)| r),
            subject: id.as_uuid(),
            happened_on: on_behalf.map_or_else(|| today_ist(now), |(_, a)| a.agreed_on),
            facts,
        },
        now,
    )
    .await?;
    let mut data = serde_json::json!({
        "project": project,
        "milestone": milestone,
        "milestone_name": name,
        "kind": kind,
        "from": from_date,
        "to": to_date,
    });
    if let Some((record_id, a)) = on_behalf {
        data["on_behalf"] = crate::on_behalf::audit_value(record_id, a);
    }
    record(
        conn,
        audit(
            by,
            if approve {
                "date_change.approved"
            } else {
                "date_change.declined"
            },
            id.as_uuid(),
            data,
            now,
        ),
    )
    .await?;
    Ok(if approve {
        DecideOutcome::Approved
    } else {
        DecideOutcome::Declined
    })
}

/// Withdraw a pending request. `false` when it is not pending (or not visible).
pub async fn withdraw(
    conn: &mut PgConnection,
    id: DateChangeId,
    by: UserId,
    now: DateTime<Utc>,
) -> Result<bool, sqlx::Error> {
    // Taking a request back is allowed on an archived project too.
    crate::review_core::allow_archived_writes(conn).await?;
    // The one approval primitive (Plan 4 D7): only a pending request is taken back.
    let status: Option<String> =
        sqlx::query_scalar("select status from app.date_change_requests where id = $1")
            .bind(id.as_uuid())
            .fetch_optional(&mut *conn)
            .await?;
    let pending = status
        .as_deref()
        .and_then(ApprovalStatus::parse)
        .is_some_and(|s| approval::withdraw(s).is_ok());
    if !pending {
        return Ok(false);
    }
    let changed = sqlx::query(
        "update app.date_change_requests set status = 'withdrawn', decided_by = $2, decided_at = $3 \
         where id = $1 and status = 'pending'",
    )
    .bind(id.as_uuid())
    .bind(by.as_uuid())
    .bind(now)
    .execute(&mut *conn)
    .await?
    .rows_affected();
    if changed == 1 {
        record(
            conn,
            audit(
                by,
                "date_change.withdrawn",
                id.as_uuid(),
                serde_json::json!({}),
                now,
            ),
        )
        .await?;
    }
    Ok(changed == 1)
}

/// Every request of the project, newest first, named as the studio sees the milestone now,
/// with the on-behalf record and its recorder when the studio recorded the decision.
pub async fn list(
    conn: &mut PgConnection,
    project: ProjectId,
) -> Result<Vec<DateChangeRow>, sqlx::Error> {
    let rows = sqlx::query(
        "select r.id, r.kind, r.milestone_id, coalesce(m.name, r.milestone_name) as milestone_name, \
                r.from_date, r.to_date, r.reason, r.status, r.requested_by, r.requested_at, \
                r.decided_at, r.decided_by, r.decision_note, r.group_id, \
                o.via, o.agreed_on, o.note, o.recorded_by, o.recorded_at \
         from app.date_change_requests r \
         left join app.milestones m on m.id = r.milestone_id \
         left join app.on_behalf_records o on o.id = r.on_behalf_id \
         where r.project_id = $1 order by r.requested_at desc, r.id desc",
    )
    .bind(project.as_uuid())
    .fetch_all(conn)
    .await?;
    rows.iter()
        .map(|row| {
            let on_behalf = studio_view(
                row.try_get("via")?,
                row.try_get("agreed_on")?,
                row.try_get("note")?,
                row.try_get("recorded_by")?,
                row.try_get("recorded_at")?,
            )?;
            from_row(row, on_behalf)
        })
        .collect()
}

/// The same for client users: each request keeps the milestone name it was asked about (a
/// rename the studio has not sent yet stays hidden, review S3-6), and the record comes without
/// its recorder: this query never selects `recorded_by`.
pub async fn list_client(
    conn: &mut PgConnection,
    project: ProjectId,
) -> Result<Vec<ClientDateChangeRow>, sqlx::Error> {
    Ok(list_client_many(conn, &[project])
        .await?
        .into_iter()
        .map(|(_, r)| r)
        .collect())
}

/// [`list_client`] for several projects in one statement: each row with its project id, newest
/// request first within a project.
pub async fn list_client_many(
    conn: &mut PgConnection,
    projects: &[ProjectId],
) -> Result<Vec<(Uuid, ClientDateChangeRow)>, sqlx::Error> {
    let ids: Vec<Uuid> = projects.iter().map(|p| p.as_uuid()).collect();
    let rows = sqlx::query(
        "select r.project_id, r.id, r.kind, r.milestone_id, r.milestone_name,                 r.from_date, r.to_date, r.reason, r.status, r.requested_by, r.requested_at,                 r.decided_at, r.decided_by, r.decision_note, r.group_id,                 o.via, o.agreed_on, o.note          from app.date_change_requests r          left join app.on_behalf_records o on o.id = r.on_behalf_id          where r.project_id = any($1)          order by r.project_id, r.requested_at desc, r.id desc",
    )
    .bind(&ids)
    .fetch_all(conn)
    .await?;
    rows.iter()
        .map(|row| {
            let on_behalf = client_view(
                row.try_get("via")?,
                row.try_get("agreed_on")?,
                row.try_get("note")?,
            )?;
            Ok((row.try_get("project_id")?, from_row(row, on_behalf)?))
        })
        .collect()
}

fn from_row<R>(row: &PgRow, on_behalf: Option<R>) -> Result<DateChangeRow<R>, sqlx::Error> {
    let kind: String = row.try_get("kind")?;
    Ok(DateChangeRow {
        id: DateChangeId(row.try_get("id")?),
        kind: ChangeKind::parse(&kind).unwrap_or(ChangeKind::Move),
        milestone_id: row
            .try_get::<Option<Uuid>, _>("milestone_id")?
            .map(MilestoneId),
        milestone_name: row.try_get("milestone_name")?,
        from_date: row.try_get("from_date")?,
        to_date: row.try_get("to_date")?,
        reason: row.try_get("reason")?,
        status: row.try_get("status")?,
        requested_by: UserId(row.try_get("requested_by")?),
        requested_at: row.try_get("requested_at")?,
        decided_at: row.try_get("decided_at")?,
        decided_by: row.try_get::<Option<Uuid>, _>("decided_by")?.map(UserId),
        decision_note: row.try_get("decision_note")?,
        group_id: row.try_get("group_id")?,
        on_behalf,
    })
}
