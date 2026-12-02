//! Sending a plan to the client, the client confirming it, and the studio recording the
//! client's confirmation on their behalf (Plan 3B D6).
//!
//! A snapshot records exactly what the client was shown (client-facing view only). Confirming
//! locks the agreed dates, once, under a row lock on the project: two client leads confirming
//! at the same moment, or a client confirming while a Lead records, produce one confirmation.
//! Every confirmation appends a client-safe history row in the same transaction.

use chrono::{DateTime, NaiveDate, Utc};
use domain::ids::{MilestoneId, PlanSnapshotId, ProjectId, UserId};
use domain::on_behalf::{Agreement, Channel, SubjectKind};
use domain::planning::{MilestoneKind, PlanStatus, WorkStatus, check_plan_ready, today_ist};
use domain::principal::Side;
use serde::{Deserialize, Serialize};
use sqlx::{PgConnection, Row};
use uuid::Uuid;

use crate::audit::{AuditEntry, record};
use crate::history::{HistoryKind, NewHistory};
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
    /// Set when the studio recorded the confirmation on the client's behalf.
    pub on_behalf: Option<OnBehalfView>,
}

/// A snapshot as client users see it: who sent or confirmed is not included.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientSnapshotRow {
    pub version: i32,
    pub status: String,
    pub milestones: Vec<PlanContentMilestone>,
    pub sent_at: DateTime<Utc>,
    pub confirmed_at: Option<DateTime<Utc>>,
    /// How and when the client agreed, when the studio recorded it (never who recorded it).
    pub on_behalf: Option<OnBehalfClientView>,
}

/// An on-behalf record as studio users see it next to the decision it records.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OnBehalfView {
    pub via: Channel,
    pub agreed_on: NaiveDate,
    pub note: String,
    pub recorded_by: UserId,
    pub recorded_at: DateTime<Utc>,
}

/// The same record as client users see it: how, when and the note, never the recorder. The
/// client queries never select `recorded_by`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OnBehalfClientView {
    pub via: Channel,
    pub agreed_on: NaiveDate,
    pub note: String,
}

fn channel(via: &str) -> Result<Channel, sqlx::Error> {
    Channel::parse(via).ok_or_else(|| sqlx::Error::ColumnDecode {
        index: "via".to_string(),
        source: format!("unknown value {via:?}").into(),
    })
}

/// The studio view of a left-joined record (every column null when there is none).
pub(crate) fn studio_view(
    via: Option<String>,
    agreed_on: Option<NaiveDate>,
    note: Option<String>,
    recorded_by: Option<Uuid>,
    recorded_at: Option<DateTime<Utc>>,
) -> Result<Option<OnBehalfView>, sqlx::Error> {
    match (via, agreed_on, note, recorded_by, recorded_at) {
        (Some(via), Some(agreed_on), Some(note), Some(by), Some(at)) => Ok(Some(OnBehalfView {
            via: channel(&via)?,
            agreed_on,
            note,
            recorded_by: UserId(by),
            recorded_at: at,
        })),
        _ => Ok(None),
    }
}

/// The client view of a left-joined record (every column null when there is none).
pub(crate) fn client_view(
    via: Option<String>,
    agreed_on: Option<NaiveDate>,
    note: Option<String>,
) -> Result<Option<OnBehalfClientView>, sqlx::Error> {
    match (via, agreed_on, note) {
        (Some(via), Some(agreed_on), Some(note)) => Ok(Some(OnBehalfClientView {
            via: channel(&via)?,
            agreed_on,
            note,
        })),
        _ => Ok(None),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SendOutcome {
    /// Sent. When the client-facing content equals the version the client already has (still
    /// sent, or withdrawn by an edit that was undone since), that version is kept.
    /// `no_confirmer`: nobody at the client can confirm in the portal; the studio records their
    /// confirmation when they agree (D8). Information only, never a refusal.
    Sent {
        snapshot: PlanSnapshotId,
        version: i32,
        no_confirmer: bool,
    },
    NotFound,
    /// `empty_plan`, `delivery_required`, `dates_out_of_order`, `dates_not_set`,
    /// `already_confirmed`.
    Refused(&'static str),
}

/// A client-facing milestone as the Lead saw it when recording a confirmation (D6 exactness),
/// in plan order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeenDate {
    pub milestone: MilestoneId,
    pub due: NaiveDate,
    /// The name the Lead saw; checked when given (gate C-6).
    pub name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecordConfirmOutcome {
    Confirmed {
        version: i32,
        locked: Vec<MilestoneId>,
    },
    AlreadyConfirmed,
    /// The plan is not what the Lead saw: another version, another state, or other dates.
    /// Nothing is written.
    PlanChanged,
    /// From Draft, the send rules: `empty_plan`, `delivery_required`, `dates_out_of_order`,
    /// `dates_not_set`. Nothing is written.
    Refused(&'static str),
    NotFound,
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
    let now = crate::history::after_lock(conn, project, now).await?;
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
    let no_confirmer = !has_client_lead(conn, project, now).await?;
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
            no_confirmer,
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
        no_confirmer,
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
    let now = crate::history::after_lock(conn, project, now).await?;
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
    let locked = lock_agreed_dates(conn, project, now).await?;
    crate::history::append(
        conn,
        project,
        &NewHistory {
            kind: HistoryKind::PlanConfirmed,
            actor_side: Side::Client,
            actor: by,
            on_behalf: None,
            subject: snapshot,
            happened_on: today_ist(now),
            facts: serde_json::json!({ "version": version }),
        },
        now,
    )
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
    Ok(ConfirmOutcome::Confirmed { locked })
}

/// Confirmation's effect: every client-facing milestone without an agreed date gets its
/// planned end as the agreed date (dates agreed earlier stay), and the plan is confirmed.
async fn lock_agreed_dates(
    conn: &mut PgConnection,
    project: ProjectId,
    now: DateTime<Utc>,
) -> Result<Vec<MilestoneId>, sqlx::Error> {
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
    Ok(locked.into_iter().map(MilestoneId).collect())
}

/// Whether `seen` is exactly the live client-facing view the Lead was shown (gate C-6): the
/// same milestones in plan order, each due on the same day (the agreed date, otherwise the
/// planned end) and, when the Lead's list carried names, under the same name.
fn seen_matches(rows: &[MilestoneRow], seen: &[SeenDate]) -> bool {
    let mut live: Vec<&MilestoneRow> = rows.iter().filter(|m| m.kind.client_facing()).collect();
    live.sort_by_key(|m| (m.position, m.id.as_uuid()));
    live.len() == seen.len()
        && live.iter().zip(seen).all(|(m, s)| {
            m.id == s.milestone
                && m.agreed_date.unwrap_or(m.planned_end) == s.due
                && s.name.as_deref().is_none_or(|n| n == m.name)
        })
}

/// Record the client's confirmation on their behalf (D6). The caller validated the agreement
/// and holds `client_decision.record`.
///
/// - From **Sent** (`seen_version` is the sent version): the client's confirm rules (the
///   version, the snapshot against the live plan) plus the dates the Lead saw.
/// - From **Draft** (`seen_version` is `None`: never sent, changed since it was sent, or a
///   reopened update): the send rules and the dates the Lead saw, then a snapshot is inserted
///   directly as confirmed (`sent_by = confirmed_by = recorder`); earlier sent or confirmed
///   snapshots are superseded.
///
/// Any difference from what the Lead saw is `PlanChanged` and nothing is written. Under the
/// project lock: the record first, then the snapshot linking it, the locked dates, the history
/// row (`happened_on = agreed_on`) and the audit entry with the record.
pub async fn record_confirmation(
    conn: &mut PgConnection,
    project: ProjectId,
    seen_version: Option<i32>,
    seen: &[SeenDate],
    recorder: UserId,
    a: &Agreement,
    now: DateTime<Utc>,
) -> Result<RecordConfirmOutcome, sqlx::Error> {
    allowing_agreed_change(conn, async |c| {
        record_in_window(c, project, seen_version, seen, recorder, a, now).await
    })
    .await
}

async fn record_in_window(
    conn: &mut PgConnection,
    project: ProjectId,
    seen_version: Option<i32>,
    seen: &[SeenDate],
    recorder: UserId,
    a: &Agreement,
    now: DateTime<Utc>,
) -> Result<RecordConfirmOutcome, sqlx::Error> {
    let Some(plan) = lock_project(conn, project).await? else {
        return Ok(RecordConfirmOutcome::NotFound);
    };
    let now = crate::history::after_lock(conn, project, now).await?;
    // The snapshot to confirm: an existing sent one, or a new one built from the live plan.
    let (snapshot, version, new_content) = match (plan, seen_version) {
        (PlanStatus::Confirmed, _) => return Ok(RecordConfirmOutcome::AlreadyConfirmed),
        (PlanStatus::Sent, Some(seen_version)) => {
            let sent: Option<(Uuid, i32, serde_json::Value)> = sqlx::query_as(
                "select id, version, content from app.plan_snapshots \
                 where project_id = $1 and status = 'sent' for update",
            )
            .bind(project.as_uuid())
            .fetch_optional(&mut *conn)
            .await?;
            let Some((id, version, content)) = sent else {
                return Ok(RecordConfirmOutcome::PlanChanged);
            };
            let rows = list_studio(conn, project).await?;
            if version != seen_version
                || client_facing_view(&content_of(content))
                    != client_facing_view(&content_of_rows(&rows))
                || !seen_matches(&rows, seen)
            {
                return Ok(RecordConfirmOutcome::PlanChanged);
            }
            (PlanSnapshotId(id), version, None)
        }
        (PlanStatus::Draft, None) => {
            let rows = list_studio(conn, project).await?;
            let facts: Vec<_> = rows.iter().map(|m| m.facts()).collect();
            if let Err(code) = check_plan_ready(&facts) {
                return Ok(RecordConfirmOutcome::Refused(code));
            }
            if rows
                .iter()
                .any(|m| m.kind.client_facing() && m.dates_placeholder)
            {
                return Ok(RecordConfirmOutcome::Refused("dates_not_set"));
            }
            if !seen_matches(&rows, seen) {
                return Ok(RecordConfirmOutcome::PlanChanged);
            }
            let version: i32 = sqlx::query_scalar(
                "select coalesce(max(version), 0) + 1 from app.plan_snapshots where project_id = $1",
            )
            .bind(project.as_uuid())
            .fetch_one(&mut *conn)
            .await?;
            (PlanSnapshotId::new(), version, Some(content_of_rows(&rows)))
        }
        // The Lead saw another state of the plan (a draft that was sent since, or a sent
        // version that was changed since).
        (PlanStatus::Sent, None) | (PlanStatus::Draft, Some(_)) => {
            return Ok(RecordConfirmOutcome::PlanChanged);
        }
    };
    sqlx::query(
        "update app.plan_snapshots set status = 'superseded' \
         where project_id = $1 and status in ('sent', 'confirmed') and id <> $2",
    )
    .bind(project.as_uuid())
    .bind(snapshot.as_uuid())
    .execute(&mut *conn)
    .await?;
    // From Draft the snapshot is sent first (by the recorder, in this transaction): a record
    // decides only a sent snapshot (gate S-2), and a snapshot never starts confirmed (S-1).
    if let Some(content) = new_content {
        sqlx::query(
            "insert into app.plan_snapshots \
             (id, studio_id, project_id, version, status, content, sent_by, sent_at) \
             values ($1, app.current_studio_id(), $2, $3, 'sent', $4, $5, $6)",
        )
        .bind(snapshot.as_uuid())
        .bind(project.as_uuid())
        .bind(version)
        .bind(serde_json::to_value(&content).unwrap_or(serde_json::Value::Null))
        .bind(recorder.as_uuid())
        .bind(now)
        .execute(&mut *conn)
        .await?;
    }
    let record_id = crate::on_behalf::insert(
        conn,
        project,
        SubjectKind::PlanConfirmation,
        snapshot.as_uuid(),
        a,
        recorder,
        now,
    )
    .await?;
    sqlx::query(
        "update app.plan_snapshots \
         set status = 'confirmed', confirmed_by = $2, confirmed_at = $3, on_behalf_id = $4 \
         where id = $1",
    )
    .bind(snapshot.as_uuid())
    .bind(recorder.as_uuid())
    .bind(now)
    .bind(record_id.as_uuid())
    .execute(&mut *conn)
    .await?;
    let locked = lock_agreed_dates(conn, project, now).await?;
    crate::history::append(
        conn,
        project,
        &NewHistory {
            kind: HistoryKind::PlanConfirmed,
            actor_side: Side::Studio,
            actor: recorder,
            on_behalf: Some(record_id),
            subject: snapshot.as_uuid(),
            happened_on: a.agreed_on,
            facts: serde_json::json!({ "version": version }),
        },
        now,
    )
    .await?;
    record(
        conn,
        audit(
            recorder,
            "plan.confirmed",
            project,
            serde_json::json!({
                "version": version,
                "locked": locked.len(),
                "on_behalf": crate::on_behalf::audit_value(record_id, a),
            }),
            now,
        ),
    )
    .await?;
    Ok(RecordConfirmOutcome::Confirmed { version, locked })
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

/// [`ever_confirmed`] for several projects in one statement: the ids where it is true.
pub async fn ever_confirmed_many(
    conn: &mut PgConnection,
    projects: &[ProjectId],
) -> Result<std::collections::HashSet<Uuid>, sqlx::Error> {
    let ids: Vec<Uuid> = projects.iter().map(|p| p.as_uuid()).collect();
    let rows: Vec<Uuid> = sqlx::query_scalar(
        "select p.id from app.projects p where p.id = any($1)            and (p.plan_status = 'confirmed'                 or exists (select 1 from app.plan_snapshots s                            where s.project_id = p.id and s.confirmed_at is not null))",
    )
    .bind(&ids)
    .fetch_all(conn)
    .await?;
    Ok(rows.into_iter().collect())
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

/// The names and dates of the client-facing milestones in the newest plan the client was sent,
/// in plan order: what a message about the plan may say. Internal milestones are never in it.
pub async fn client_dates(
    conn: &mut PgConnection,
    project: ProjectId,
) -> Result<Vec<(String, NaiveDate)>, sqlx::Error> {
    Ok(last_sent_content(conn, project)
        .await?
        .unwrap_or_default()
        .into_iter()
        .filter(|m| m.kind.client_facing())
        .filter_map(|m| m.due.map(|d| (m.name, d)))
        .collect())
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

/// The newest snapshot that is sent or confirmed (what the client currently has), for studio
/// users, with its on-behalf record and recorder when the studio recorded the confirmation.
pub async fn current_for_studio(
    conn: &mut PgConnection,
    project: ProjectId,
) -> Result<Option<SnapshotRow>, sqlx::Error> {
    let row = sqlx::query(
        "select s.id, s.version, s.status, s.content, s.sent_by, s.sent_at, s.confirmed_by, \
                s.confirmed_at, r.via, r.agreed_on, r.note, r.recorded_by, r.recorded_at \
         from app.plan_snapshots s \
         left join app.on_behalf_records r on r.id = s.on_behalf_id \
         where s.project_id = $1 and s.status in ('sent', 'confirmed') \
         order by s.version desc limit 1",
    )
    .bind(project.as_uuid())
    .fetch_optional(conn)
    .await?;
    let Some(row) = row else {
        return Ok(None);
    };
    Ok(Some(SnapshotRow {
        id: PlanSnapshotId(row.try_get("id")?),
        version: row.try_get("version")?,
        status: row.try_get("status")?,
        milestones: content_of(row.try_get("content")?),
        sent_by: UserId(row.try_get("sent_by")?),
        sent_at: row.try_get("sent_at")?,
        confirmed_by: row.try_get::<Option<Uuid>, _>("confirmed_by")?.map(UserId),
        confirmed_at: row.try_get("confirmed_at")?,
        on_behalf: studio_view(
            row.try_get("via")?,
            row.try_get("agreed_on")?,
            row.try_get("note")?,
            row.try_get("recorded_by")?,
            row.try_get("recorded_at")?,
        )?,
    }))
}

/// The same for client users: it never selects who sent, confirmed or recorded.
pub async fn current_for_client(
    conn: &mut PgConnection,
    project: ProjectId,
) -> Result<Option<ClientSnapshotRow>, sqlx::Error> {
    Ok(current_for_client_many(conn, &[project])
        .await?
        .remove(&project.as_uuid()))
}

/// [`current_for_client`] for several projects in one statement, by project id.
pub async fn current_for_client_many(
    conn: &mut PgConnection,
    projects: &[ProjectId],
) -> Result<std::collections::HashMap<Uuid, ClientSnapshotRow>, sqlx::Error> {
    let ids: Vec<Uuid> = projects.iter().map(|p| p.as_uuid()).collect();
    let rows = sqlx::query(
        "select distinct on (s.project_id) s.project_id, s.version, s.status, s.content,                 s.sent_at, s.confirmed_at, r.via, r.agreed_on, r.note          from app.plan_snapshots s          left join app.on_behalf_records r on r.id = s.on_behalf_id          where s.project_id = any($1) and s.status in ('sent', 'confirmed')          order by s.project_id, s.version desc",
    )
    .bind(&ids)
    .fetch_all(conn)
    .await?;
    let mut out = std::collections::HashMap::new();
    for row in rows {
        out.insert(
            row.try_get("project_id")?,
            ClientSnapshotRow {
                version: row.try_get("version")?,
                status: row.try_get("status")?,
                milestones: content_of(row.try_get("content")?),
                sent_at: row.try_get("sent_at")?,
                confirmed_at: row.try_get("confirmed_at")?,
                on_behalf: client_view(
                    row.try_get("via")?,
                    row.try_get("agreed_on")?,
                    row.try_get("note")?,
                )?,
            },
        );
    }
    Ok(out)
}
