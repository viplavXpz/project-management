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

use chrono::{DateTime, NaiveDate, Utc};
use domain::ids::{DateChangeId, MilestoneId, ProjectId, UserId};
use domain::planning::{
    ChangeKind, MilestoneKind, PlanStatus, due_fits_client_order, structure_edit_effect,
};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::audit::{AuditEntry, record};
use crate::milestones::{
    allowing_agreed_change, apply_effect, delete_unless_media, has_media, list_studio,
    lock_project, people_of, release_people,
};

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
    NotFound,
    /// Nothing was changed: the plan is Sent (`plan_sent`), the milestone's planned end moved past
    /// the requested date meanwhile (`planned_end_after_new_date`), the move would now break the
    /// client-facing order (`dates_out_of_order`), or the date asked about is no longer the
    /// agreed one (`request_stale`).
    Refused(&'static str),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DateChangeRow {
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
    let Some(plan) = lock_project(conn, project).await? else {
        return Ok(RequestOutcome::NotFound);
    };
    let milestone: Option<(String, String, i32, Option<NaiveDate>, NaiveDate)> = sqlx::query_as(
        "select name, kind, position, agreed_date, planned_end from app.milestones \
         where id = $1 and project_id = $2",
    )
    .bind(input.milestone.as_uuid())
    .bind(project.as_uuid())
    .fetch_optional(&mut *conn)
    .await?;
    let Some((name, kind, position, agreed, planned_end)) = milestone else {
        return Ok(RequestOutcome::NotFound);
    };
    if plan == PlanStatus::Sent {
        return Ok(RequestOutcome::Refused("plan_sent"));
    }
    let Some(agreed) = agreed else {
        return Ok(RequestOutcome::Refused("not_agreed"));
    };
    match input.asked {
        Asked::Move(to_date) => {
            if to_date == agreed {
                return Ok(RequestOutcome::Refused("same_date"));
            }
            if to_date < planned_end {
                return Ok(RequestOutcome::Refused("earlier_than_planned_end"));
            }
            if !fits_order(conn, project, position, to_date).await? {
                return Ok(RequestOutcome::Refused("dates_out_of_order"));
            }
        }
        Asked::Remove | Asked::MakeInternal => {
            // Every plan keeps exactly one final delivery.
            if kind == MilestoneKind::Delivery.as_str() {
                return Ok(RequestOutcome::Refused("delivery_required"));
            }
            // A milestone with versions is history (D21): it is never removed.
            if input.asked == Asked::Remove && has_media(conn, input.milestone).await? {
                return Ok(RequestOutcome::Refused("has_versions"));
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
        return Ok(RequestOutcome::Refused("request_pending"));
    }
    let id = DateChangeId::new();
    let to_date = input.asked.to_date();
    sqlx::query(
        "insert into app.date_change_requests \
         (id, studio_id, project_id, milestone_id, milestone_name, kind, from_date, to_date, reason, \
          requested_by, requested_at) \
         values ($1, app.current_studio_id(), $2, $3, $4, $5, $6, $7, $8, $9, $10)",
    )
    .bind(id.as_uuid())
    .bind(project.as_uuid())
    .bind(input.milestone.as_uuid())
    .bind(&name)
    .bind(input.asked.kind().as_str())
    .bind(agreed)
    .bind(to_date)
    .bind(&input.reason)
    .bind(by.as_uuid())
    .bind(now)
    .execute(&mut *conn)
    .await?;
    record(
        conn,
        audit(
            by,
            "date_change.requested",
            id.as_uuid(),
            serde_json::json!({
                "project": project,
                "milestone": input.milestone,
                "milestone_name": name,
                "kind": input.asked.kind(),
                "from": agreed,
                "to": to_date,
            }),
            now,
        ),
    )
    .await?;
    Ok(RequestOutcome::Created(id))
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
/// it runs inside the transaction-local change window the update policies require.
pub async fn decide(
    conn: &mut PgConnection,
    id: DateChangeId,
    approve: bool,
    note: Option<&str>,
    by: UserId,
    now: DateTime<Utc>,
) -> Result<DecideOutcome, sqlx::Error> {
    allowing_agreed_change(conn, async |c| {
        decide_in_window(c, id, approve, note, by, now).await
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
);

async fn decide_in_window(
    conn: &mut PgConnection,
    id: DateChangeId,
    approve: bool,
    note: Option<&str>,
    by: UserId,
    now: DateTime<Utc>,
) -> Result<DecideOutcome, sqlx::Error> {
    let Some(project) = project_of(conn, id).await? else {
        return Ok(DecideOutcome::NotFound);
    };
    // The project lock serialises two simultaneous decisions on the same request.
    let Some(plan) = lock_project(conn, project).await? else {
        return Ok(DecideOutcome::NotFound);
    };
    let row: Option<Pending> = sqlx::query_as(
        "select status, kind, milestone_id, milestone_name, from_date, to_date \
         from app.date_change_requests where id = $1 for update",
    )
    .bind(id.as_uuid())
    .fetch_optional(&mut *conn)
    .await?;
    let Some((status, kind, milestone, name, from_date, to_date)) = row else {
        return Ok(DecideOutcome::NotFound);
    };
    if status != "pending" {
        return Ok(DecideOutcome::AlreadyDecided);
    }
    let kind = ChangeKind::parse(&kind).unwrap_or(ChangeKind::Move);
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
    sqlx::query(
        "update app.date_change_requests set status = $2, decided_by = $3, decided_at = $4, decision_note = $5 \
         where id = $1",
    )
    .bind(id.as_uuid())
    .bind(if approve { "approved" } else { "declined" })
    .bind(by.as_uuid())
    .bind(now)
    .bind(note)
    .execute(&mut *conn)
    .await?;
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
            serde_json::json!({
                "project": project,
                "milestone": milestone,
                "milestone_name": name,
                "kind": kind,
                "from": from_date,
                "to": to_date,
            }),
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

type Raw = (
    Uuid,
    String,
    Option<Uuid>,
    String,
    NaiveDate,
    Option<NaiveDate>,
    String,
    String,
    Uuid,
    DateTime<Utc>,
    Option<DateTime<Utc>>,
    Option<Uuid>,
    Option<String>,
);

/// Every request of the project, newest first, named as the studio sees the milestone now.
pub async fn list(
    conn: &mut PgConnection,
    project: ProjectId,
) -> Result<Vec<DateChangeRow>, sqlx::Error> {
    list_named(conn, project, false).await
}

/// The same for client users: each request keeps the milestone name it was asked about. A
/// rename the studio has not sent yet stays hidden from the client (review S3-6).
pub async fn list_client(
    conn: &mut PgConnection,
    project: ProjectId,
) -> Result<Vec<DateChangeRow>, sqlx::Error> {
    list_named(conn, project, true).await
}

async fn list_named(
    conn: &mut PgConnection,
    project: ProjectId,
    stored_name: bool,
) -> Result<Vec<DateChangeRow>, sqlx::Error> {
    let rows: Vec<Raw> = sqlx::query_as(
        "select r.id, r.kind, r.milestone_id, \
                case when $2 then r.milestone_name else coalesce(m.name, r.milestone_name) end, \
                r.from_date, r.to_date, r.reason, r.status, r.requested_by, r.requested_at, \
                r.decided_at, r.decided_by, r.decision_note \
         from app.date_change_requests r left join app.milestones m on m.id = r.milestone_id \
         where r.project_id = $1 order by r.requested_at desc, r.id desc",
    )
    .bind(project.as_uuid())
    .bind(stored_name)
    .fetch_all(conn)
    .await?;
    Ok(rows
        .into_iter()
        .map(
            |(
                id,
                kind,
                milestone,
                name,
                from_date,
                to_date,
                reason,
                status,
                by,
                at,
                decided_at,
                decided_by,
                note,
            )| {
                DateChangeRow {
                    id: DateChangeId(id),
                    kind: ChangeKind::parse(&kind).unwrap_or(ChangeKind::Move),
                    milestone_id: milestone.map(MilestoneId),
                    milestone_name: name,
                    from_date,
                    to_date,
                    reason,
                    status,
                    requested_by: UserId(by),
                    requested_at: at,
                    decided_at,
                    decided_by: decided_by.map(UserId),
                    decision_note: note,
                }
            },
        )
        .collect())
}
