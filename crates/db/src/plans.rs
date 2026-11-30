//! Sending a plan to the client and the client confirming it.
//!
//! A snapshot records exactly what the client was shown (client-facing view only). Confirming
//! locks the agreed dates, once, under a row lock on the project: two client leads confirming
//! at the same moment produce one confirmation.

use chrono::{DateTime, NaiveDate, Utc};
use domain::ids::{MilestoneId, PlanSnapshotId, ProjectId, UserId};
use domain::planning::{MilestoneKind, PlanStatus, WorkStatus, check_plan_ready};
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::audit::{AuditEntry, record};
use crate::milestones::{MilestoneRow, allowing_agreed_change, list_studio, lock_project};

/// One milestone as the client was shown it. Internal milestones carry no dates.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanContentMilestone {
    /// The milestone this was (absent in snapshots taken before ids were recorded). Lets the
    /// client's view of a plan being changed show live statuses next to the sent content.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Uuid>,
    pub name: String,
    pub kind: MilestoneKind,
    pub position: i32,
    pub status: WorkStatus,
    pub start: Option<NaiveDate>,
    pub due: Option<NaiveDate>,
}

/// A snapshot as studio users see it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnapshotRow {
    pub id: PlanSnapshotId,
    pub version: i32,
    /// `sent` or `confirmed`.
    pub status: String,
    pub milestones: Vec<PlanContentMilestone>,
    pub sent_by: UserId,
    pub sent_at: DateTime<Utc>,
    pub confirmed_by: Option<UserId>,
    pub confirmed_at: Option<DateTime<Utc>>,
}

/// A snapshot as client users see it: who sent or confirmed is not included.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientSnapshotRow {
    pub version: i32,
    pub status: String,
    pub milestones: Vec<PlanContentMilestone>,
    pub sent_at: DateTime<Utc>,
    pub confirmed_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SendOutcome {
    /// Sent. When the client-facing content equals the version the client already has (still
    /// sent, or withdrawn by an edit that was undone since), that version is kept.
    Sent {
        snapshot: PlanSnapshotId,
        version: i32,
    },
    NotFound,
    /// `empty_plan`, `delivery_required`, `dates_out_of_order`, `dates_not_set`,
    /// `no_client_lead`, `already_confirmed`.
    Refused(&'static str),
}

/// What a plan shows the client, built from the live milestones.
pub fn content_of_rows(rows: &[MilestoneRow]) -> Vec<PlanContentMilestone> {
    rows.iter()
        .map(|m| PlanContentMilestone {
            id: Some(m.id.as_uuid()),
            name: m.name.clone(),
            kind: m.kind,
            position: m.position,
            status: m.status,
            start: m.kind.client_facing().then_some(m.planned_start),
            due: m
                .kind
                .client_facing()
                .then(|| m.agreed_date.unwrap_or(m.planned_end)),
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfirmOutcome {
    Confirmed {
        locked: Vec<MilestoneId>,
    },
    AlreadyConfirmed,
    /// The plan was edited (or sent again) since this version was sent.
    PlanChanged,
    /// No plan is waiting for confirmation.
    NotSent,
    NotFound,
}

fn audit(
    by: UserId,
    action: &'static str,
    project: ProjectId,
    data: serde_json::Value,
    at: DateTime<Utc>,
) -> AuditEntry {
    AuditEntry {
        actor: Some(by),
        preview_of: None,
        action,
        target_type: "project",
        target_id: Some(project.as_uuid()),
        data,
        at,
    }
}

/// Someone at the client can confirm: one rule for the send check and the People screen
/// (review P-4 v2: expired or withdrawn invitations do not count).
async fn has_client_lead(
    conn: &mut PgConnection,
    project: ProjectId,
    now: DateTime<Utc>,
) -> Result<bool, sqlx::Error> {
    crate::project_people::has_confirmer(conn, project, now).await
}

/// Send the plan to the client. An earlier sent (unconfirmed) snapshot is superseded.
pub async fn send(
    conn: &mut PgConnection,
    project: ProjectId,
    by: UserId,
    now: DateTime<Utc>,
) -> Result<SendOutcome, sqlx::Error> {
    let Some(plan) = lock_project(conn, project).await? else {
        return Ok(SendOutcome::NotFound);
    };
    if plan == PlanStatus::Confirmed {
        return Ok(SendOutcome::Refused("already_confirmed"));
    }
    let rows = list_studio(conn, project).await?;
    let facts: Vec<_> = rows.iter().map(|m| m.facts()).collect();
    if let Err(code) = check_plan_ready(&facts) {
        return Ok(SendOutcome::Refused(code));
    }
    if rows
        .iter()
        .any(|m| m.kind.client_facing() && m.dates_placeholder)
    {
        return Ok(SendOutcome::Refused("dates_not_set"));
    }
    if !has_client_lead(conn, project, now).await? {
        return Ok(SendOutcome::Refused("no_client_lead"));
    }
    let content = content_of_rows(&rows);
    // Sending what the client already has keeps that version: their open page still confirms.
    // "What the client has" is what confirming compares (review P3-6): the client-facing
    // milestones, their order, names and dates; internal milestones and statuses do not count.
    let latest: Option<(Uuid, i32, String, serde_json::Value)> = sqlx::query_as(
        "select id, version, status, content from app.plan_snapshots where project_id = $1 \
         order by version desc limit 1",
    )
    .bind(project.as_uuid())
    .fetch_optional(&mut *conn)
    .await?;
    if let Some((id, version, status, stored)) = latest
        && matches!(status.as_str(), "sent" | "withdrawn")
        && client_facing_view(&content_of(stored)) == client_facing_view(&content)
    {
        if status == "withdrawn" {
            sqlx::query("update app.plan_snapshots set status = 'sent' where id = $1")
                .bind(id)
                .execute(&mut *conn)
                .await?;
            sqlx::query(
                "update app.projects set plan_status = 'sent', updated_at = $2 where id = $1",
            )
            .bind(project.as_uuid())
            .bind(now)
            .execute(&mut *conn)
            .await?;
            record(
                conn,
                audit(
                    by,
                    "plan.sent",
                    project,
                    serde_json::json!({ "version": version, "unchanged": true }),
                    now,
                ),
            )
            .await?;
        }
        return Ok(SendOutcome::Sent {
            snapshot: PlanSnapshotId(id),
            version,
        });
    }
    let version: i32 = sqlx::query_scalar(
        "select coalesce(max(version), 0) + 1 from app.plan_snapshots where project_id = $1",
    )
    .bind(project.as_uuid())
    .fetch_one(&mut *conn)
    .await?;
    sqlx::query(
        "update app.plan_snapshots set status = 'superseded' where project_id = $1 and status = 'sent'",
    )
    .bind(project.as_uuid())
    .execute(&mut *conn)
    .await?;
    let id = PlanSnapshotId::new();
    sqlx::query(
        "insert into app.plan_snapshots (id, studio_id, project_id, version, status, content, sent_by, sent_at) \
         values ($1, app.current_studio_id(), $2, $3, 'sent', $4, $5, $6)",
    )
    .bind(id.as_uuid())
    .bind(project.as_uuid())
    .bind(version)
    .bind(serde_json::to_value(&content).unwrap_or(serde_json::Value::Null))
    .bind(by.as_uuid())
    .bind(now)
    .execute(&mut *conn)
    .await?;
    sqlx::query("update app.projects set plan_status = 'sent', updated_at = $2 where id = $1")
        .bind(project.as_uuid())
        .bind(now)
        .execute(&mut *conn)
        .await?;
    record(
        conn,
        audit(
            by,
            "plan.sent",
            project,
            serde_json::json!({ "version": version }),
            now,
        ),
    )
    .await?;
    Ok(SendOutcome::Sent {
        snapshot: id,
        version,
    })
}

/// Confirm the plan at `version`: every client-facing milestone without an agreed date gets its
/// planned end as the agreed date; dates agreed earlier stay as they are.
///
/// This is one of the two things a client writes (the other is deciding a date change), so it runs
/// inside the transaction-local change window that the update policies of the rows it touches
/// require of a client context.
pub async fn confirm(
    conn: &mut PgConnection,
    project: ProjectId,
    version: i32,
    by: UserId,
    now: DateTime<Utc>,
) -> Result<ConfirmOutcome, sqlx::Error> {
    allowing_agreed_change(conn, async |c| {
        confirm_in_window(c, project, version, by, now).await
    })
    .await
}

async fn confirm_in_window(
    conn: &mut PgConnection,
    project: ProjectId,
    version: i32,
    by: UserId,
    now: DateTime<Utc>,
) -> Result<ConfirmOutcome, sqlx::Error> {
    let Some(plan) = lock_project(conn, project).await? else {
        return Ok(ConfirmOutcome::NotFound);
    };
    match plan {
        PlanStatus::Confirmed => return Ok(ConfirmOutcome::AlreadyConfirmed),
        PlanStatus::Draft => {
            let known: Option<String> = sqlx::query_scalar(
                "select status from app.plan_snapshots where project_id = $1 and version = $2",
            )
            .bind(project.as_uuid())
            .bind(version)
            .fetch_optional(&mut *conn)
            .await?;
            return Ok(match known.as_deref() {
                Some("withdrawn" | "superseded") => ConfirmOutcome::PlanChanged,
                _ => ConfirmOutcome::NotSent,
            });
        }
        PlanStatus::Sent => {}
    }
    let sent: Option<(Uuid, i32, serde_json::Value)> = sqlx::query_as(
        "select id, version, content from app.plan_snapshots \
         where project_id = $1 and status = 'sent' for update",
    )
    .bind(project.as_uuid())
    .fetch_optional(&mut *conn)
    .await?;
    let Some((snapshot, sent_version, content)) = sent else {
        return Ok(ConfirmOutcome::NotSent);
    };
    if sent_version != version {
        return Ok(ConfirmOutcome::PlanChanged);
    }
    // Confirming locks the live dates, so they must still be the ones the client was shown
    // (review B2-2); anything else is a changed plan, and nothing is locked.
    let live = content_of_rows(&list_studio(conn, project).await?);
    if client_facing_view(&content_of(content)) != client_facing_view(&live) {
        return Ok(ConfirmOutcome::PlanChanged);
    }
    sqlx::query(
        "update app.plan_snapshots set status = 'superseded' where project_id = $1 and status = 'confirmed'",
    )
    .bind(project.as_uuid())
    .execute(&mut *conn)
    .await?;
    sqlx::query(
        "update app.plan_snapshots set status = 'confirmed', confirmed_by = $2, confirmed_at = $3 where id = $1",
    )
    .bind(snapshot)
    .bind(by.as_uuid())
    .bind(now)
    .execute(&mut *conn)
    .await?;
    let locked: Vec<Uuid> = allowing_agreed_change(conn, async |c| {
        sqlx::query_scalar(
            "update app.milestones set agreed_date = planned_end \
             where project_id = $1 and kind <> 'internal' and agreed_date is null returning id",
        )
        .bind(project.as_uuid())
        .fetch_all(c)
        .await
    })
    .await?;
    sqlx::query("update app.projects set plan_status = 'confirmed', updated_at = $2 where id = $1")
        .bind(project.as_uuid())
        .bind(now)
        .execute(&mut *conn)
        .await?;
    record(
        conn,
        audit(
            by,
            "plan.confirmed",
            project,
            serde_json::json!({ "version": version, "locked": locked.len() }),
            now,
        ),
    )
    .await?;
    Ok(ConfirmOutcome::Confirmed {
        locked: locked.into_iter().map(MilestoneId).collect(),
    })
}

/// What the client confirms: the client-facing milestones in plan order, with their names, kinds
/// and dates. Statuses and internal milestones change freely while a plan is sent.
fn client_facing_view(
    content: &[PlanContentMilestone],
) -> Vec<(&str, MilestoneKind, Option<NaiveDate>, Option<NaiveDate>)> {
    let mut facing: Vec<&PlanContentMilestone> =
        content.iter().filter(|m| m.kind.client_facing()).collect();
    facing.sort_by_key(|m| m.position);
    facing
        .into_iter()
        .map(|m| (m.name.as_str(), m.kind, m.start, m.due))
        .collect()
}

fn content_of(value: serde_json::Value) -> Vec<PlanContentMilestone> {
    serde_json::from_value(value).unwrap_or_default()
}

/// Whether a plan was ever sent for this project (a Draft plan that was sent before means "the
/// plan changed since it was sent: send it again"). Studio only.
pub async fn ever_sent(conn: &mut PgConnection, project: ProjectId) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar("select exists (select 1 from app.plan_snapshots where project_id = $1)")
        .bind(project.as_uuid())
        .fetch_one(conn)
        .await
}

/// Whether the client confirmed a plan for this project at least once (it may be reopened since).
pub async fn ever_confirmed(
    conn: &mut PgConnection,
    project: ProjectId,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "select exists (select 1 from app.plan_snapshots where project_id = $1 and confirmed_at is not null) \
             or exists (select 1 from app.projects where id = $1 and plan_status = 'confirmed')",
    )
    .bind(project.as_uuid())
    .fetch_one(conn)
    .await
}

/// [`last_sent_content`] and when it was sent.
pub async fn last_sent(
    conn: &mut PgConnection,
    project: ProjectId,
) -> Result<Option<(Vec<PlanContentMilestone>, DateTime<Utc>)>, sqlx::Error> {
    let row: Option<(serde_json::Value, DateTime<Utc>)> = sqlx::query_as(
        "select content, sent_at from app.plan_snapshots where project_id = $1 \
         order by version desc limit 1",
    )
    .bind(project.as_uuid())
    .fetch_optional(conn)
    .await?;
    Ok(row.map(|(content, at)| (content_of(content), at)))
}

/// The content of the newest snapshot the client was sent, whatever became of it since
/// (superseded, withdrawn or confirmed): what the client keeps seeing while the plan changes.
pub async fn last_sent_content(
    conn: &mut PgConnection,
    project: ProjectId,
) -> Result<Option<Vec<PlanContentMilestone>>, sqlx::Error> {
    let content: Option<serde_json::Value> = sqlx::query_scalar(
        "select content from app.plan_snapshots where project_id = $1 order by version desc limit 1",
    )
    .bind(project.as_uuid())
    .fetch_optional(conn)
    .await?;
    Ok(content.map(content_of))
}

type ClientRaw = (
    i32,
    String,
    serde_json::Value,
    DateTime<Utc>,
    Option<DateTime<Utc>>,
);

type StudioRaw = (
    Uuid,
    i32,
    String,
    serde_json::Value,
    Uuid,
    DateTime<Utc>,
    Option<Uuid>,
    Option<DateTime<Utc>>,
);

/// The newest snapshot that is sent or confirmed (what the client currently has), for studio users.
pub async fn current_for_studio(
    conn: &mut PgConnection,
    project: ProjectId,
) -> Result<Option<SnapshotRow>, sqlx::Error> {
    let row: Option<StudioRaw> = sqlx::query_as(
        "select id, version, status, content, sent_by, sent_at, confirmed_by, confirmed_at \
         from app.plan_snapshots where project_id = $1 and status in ('sent', 'confirmed') \
         order by version desc limit 1",
    )
    .bind(project.as_uuid())
    .fetch_optional(conn)
    .await?;
    Ok(row.map(
        |(id, version, status, content, sent_by, sent_at, confirmed_by, confirmed_at)| {
            SnapshotRow {
                id: PlanSnapshotId(id),
                version,
                status,
                milestones: content_of(content),
                sent_by: UserId(sent_by),
                sent_at,
                confirmed_by: confirmed_by.map(UserId),
                confirmed_at,
            }
        },
    ))
}

/// The same for client users: it never selects who sent or confirmed.
pub async fn current_for_client(
    conn: &mut PgConnection,
    project: ProjectId,
) -> Result<Option<ClientSnapshotRow>, sqlx::Error> {
    let row: Option<ClientRaw> = sqlx::query_as(
        "select version, status, content, sent_at, confirmed_at \
             from app.plan_snapshots where project_id = $1 and status in ('sent', 'confirmed') \
             order by version desc limit 1",
    )
    .bind(project.as_uuid())
    .fetch_optional(conn)
    .await?;
    Ok(row.map(
        |(version, status, content, sent_at, confirmed_at)| ClientSnapshotRow {
            version,
            status,
            milestones: content_of(content),
            sent_at,
            confirmed_at,
        },
    ))
}
