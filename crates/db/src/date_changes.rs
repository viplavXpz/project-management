//! Date-change requests: the only way an agreed date moves. The studio asks, the client
//! approves or declines; until approval the old date stands.
//!
//! Rules (plan D6): any change to an agreed date goes through a request, earlier or later; a
//! request to move earlier is accepted only when the milestone is already planned to finish by
//! then (`to_date >= planned_end`); approval changes only `agreed_date`.

use chrono::{DateTime, NaiveDate, Utc};
use domain::ids::{DateChangeId, MilestoneId, ProjectId, UserId};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::audit::{AuditEntry, record};
use crate::milestones::{allowing_agreed_change, lock_project};

#[derive(Debug, Clone)]
pub struct RequestInput {
    pub milestone: MilestoneId,
    pub to_date: NaiveDate,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RequestOutcome {
    Created(DateChangeId),
    NotFound,
    /// `not_agreed`, `same_date`, `earlier_than_planned_end` or `request_pending`.
    Refused(&'static str),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DecideOutcome {
    Approved,
    Declined,
    AlreadyDecided,
    NotFound,
    /// The milestone's planned end moved past the requested date meanwhile
    /// (`planned_end_after_new_date`), or the date asked about is no longer the agreed one
    /// (`request_stale`); nothing was changed.
    Refused(&'static str),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DateChangeRow {
    pub id: DateChangeId,
    pub milestone_id: MilestoneId,
    pub milestone_name: String,
    pub from_date: NaiveDate,
    pub to_date: NaiveDate,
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

pub async fn request(
    conn: &mut PgConnection,
    project: ProjectId,
    input: &RequestInput,
    by: UserId,
    now: DateTime<Utc>,
) -> Result<RequestOutcome, sqlx::Error> {
    if lock_project(conn, project).await?.is_none() {
        return Ok(RequestOutcome::NotFound);
    }
    let milestone: Option<(Option<NaiveDate>, NaiveDate)> = sqlx::query_as(
        "select agreed_date, planned_end from app.milestones where id = $1 and project_id = $2",
    )
    .bind(input.milestone.as_uuid())
    .bind(project.as_uuid())
    .fetch_optional(&mut *conn)
    .await?;
    let Some((agreed, planned_end)) = milestone else {
        return Ok(RequestOutcome::NotFound);
    };
    let Some(agreed) = agreed else {
        return Ok(RequestOutcome::Refused("not_agreed"));
    };
    if input.to_date == agreed {
        return Ok(RequestOutcome::Refused("same_date"));
    }
    if input.to_date < planned_end {
        return Ok(RequestOutcome::Refused("earlier_than_planned_end"));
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
    sqlx::query(
        "insert into app.date_change_requests \
         (id, studio_id, project_id, milestone_id, from_date, to_date, reason, requested_by, requested_at) \
         values ($1, app.current_studio_id(), $2, $3, $4, $5, $6, $7, $8)",
    )
    .bind(id.as_uuid())
    .bind(project.as_uuid())
    .bind(input.milestone.as_uuid())
    .bind(agreed)
    .bind(input.to_date)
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
            serde_json::json!({ "project": project, "milestone": input.milestone, "from": agreed, "to": input.to_date }),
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
    allowing_agreed_change(conn, async |c| decide_in_window(c, id, approve, note, by, now).await)
        .await
}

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
    if lock_project(conn, project).await?.is_none() {
        return Ok(DecideOutcome::NotFound);
    }
    let row: Option<(String, Uuid, NaiveDate, NaiveDate)> = sqlx::query_as(
        "select status, milestone_id, from_date, to_date from app.date_change_requests \
         where id = $1 for update",
    )
    .bind(id.as_uuid())
    .fetch_optional(&mut *conn)
    .await?;
    let Some((status, milestone, from_date, to_date)) = row else {
        return Ok(DecideOutcome::NotFound);
    };
    if status != "pending" {
        return Ok(DecideOutcome::AlreadyDecided);
    }
    if approve {
        let (kind, agreed, planned_end): (String, Option<NaiveDate>, NaiveDate) = sqlx::query_as(
            "select kind, agreed_date, planned_end from app.milestones where id = $1",
        )
        .bind(milestone)
        .fetch_one(&mut *conn)
        .await?;
        // The request was about a date that is still the agreed one on a client-facing
        // milestone; if that stopped being true, it cannot be approved.
        if kind == "internal" || agreed != Some(from_date) {
            return Ok(DecideOutcome::Refused("request_stale"));
        }
        if planned_end > to_date {
            return Ok(DecideOutcome::Refused("planned_end_after_new_date"));
        }
        allowing_agreed_change(conn, async |c| {
            sqlx::query("update app.milestones set agreed_date = $2 where id = $1")
                .bind(milestone)
                .bind(to_date)
                .execute(c)
                .await
                .map(|_| ())
        })
        .await?;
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
            if approve { "date_change.approved" } else { "date_change.declined" },
            id.as_uuid(),
            serde_json::json!({ "project": project, "milestone": milestone, "to": to_date }),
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
            audit(by, "date_change.withdrawn", id.as_uuid(), serde_json::json!({}), now),
        )
        .await?;
    }
    Ok(changed == 1)
}

type Raw = (
    Uuid,
    Uuid,
    String,
    NaiveDate,
    NaiveDate,
    String,
    String,
    Uuid,
    DateTime<Utc>,
    Option<DateTime<Utc>>,
    Option<Uuid>,
    Option<String>,
);

pub async fn list(
    conn: &mut PgConnection,
    project: ProjectId,
) -> Result<Vec<DateChangeRow>, sqlx::Error> {
    let rows: Vec<Raw> = sqlx::query_as(
        "select r.id, r.milestone_id, m.name, r.from_date, r.to_date, r.reason, r.status, \
                r.requested_by, r.requested_at, r.decided_at, r.decided_by, r.decision_note \
         from app.date_change_requests r join app.milestones m on m.id = r.milestone_id \
         where r.project_id = $1 order by r.requested_at desc, r.id desc",
    )
    .bind(project.as_uuid())
    .fetch_all(conn)
    .await?;
    Ok(rows
        .into_iter()
        .map(
            |(id, milestone, name, from_date, to_date, reason, status, by, at, decided_at, decided_by, note)| {
                DateChangeRow {
                    id: DateChangeId(id),
                    milestone_id: MilestoneId(milestone),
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
