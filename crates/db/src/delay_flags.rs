//! Client delay flags: "feedback was due Tue and arrived Thu". Studio only. Nothing shifts
//! automatically; the lead decides whether to raise a date-change request or absorb the delay.
//! Plan 4 creates the same record automatically (`source = 'auto'`, [`create_auto`]).

use chrono::{DateTime, NaiveDate, Utc};
use domain::ids::{DelayFlagId, MilestoneId, ProjectId, UserId, VersionId};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::audit::{AuditEntry, record};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DelayFlagRow {
    pub id: DelayFlagId,
    pub milestone_id: Option<MilestoneId>,
    pub milestone_name: Option<String>,
    pub expected_on: NaiveDate,
    pub arrived_on: NaiveDate,
    /// `arrived_on - expected_on`, in days.
    pub days_late: i64,
    pub note: String,
    /// `manual` or `auto`.
    pub source: String,
    pub flagged_by: Option<UserId>,
    pub created_at: DateTime<Utc>,
    /// Somebody decided the dates stay as they are.
    pub settled_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FlagOutcome {
    Created(DelayFlagId),
    NotFound,
    /// The thing arrived on time (`not_late`).
    Refused(&'static str),
}

#[derive(Debug, Clone)]
pub struct NewFlag<'a> {
    pub project: ProjectId,
    pub milestone: Option<MilestoneId>,
    pub expected_on: NaiveDate,
    pub arrived_on: NaiveDate,
    pub note: &'a str,
    pub by: UserId,
}

pub async fn create(
    conn: &mut PgConnection,
    flag: &NewFlag<'_>,
    now: DateTime<Utc>,
) -> Result<FlagOutcome, sqlx::Error> {
    let NewFlag {
        project,
        milestone,
        expected_on,
        arrived_on,
        note,
        by,
    } = *flag;
    let visible: bool =
        sqlx::query_scalar("select exists (select 1 from app.projects where id = $1)")
            .bind(project.as_uuid())
            .fetch_one(&mut *conn)
            .await?;
    if !visible {
        return Ok(FlagOutcome::NotFound);
    }
    if let Some(m) = milestone {
        let belongs: bool = sqlx::query_scalar(
            "select exists (select 1 from app.milestones where id = $1 and project_id = $2)",
        )
        .bind(m.as_uuid())
        .bind(project.as_uuid())
        .fetch_one(&mut *conn)
        .await?;
        if !belongs {
            return Ok(FlagOutcome::NotFound);
        }
    }
    if arrived_on <= expected_on {
        return Ok(FlagOutcome::Refused("not_late"));
    }
    let id = DelayFlagId::new();
    sqlx::query(
        "insert into app.client_delay_flags \
         (id, studio_id, project_id, milestone_id, expected_on, arrived_on, note, source, flagged_by, created_at) \
         values ($1, app.current_studio_id(), $2, $3, $4, $5, $6, 'manual', $7, $8)",
    )
    .bind(id.as_uuid())
    .bind(project.as_uuid())
    .bind(milestone.map(|m| m.as_uuid()))
    .bind(expected_on)
    .bind(arrived_on)
    .bind(note)
    .bind(by.as_uuid())
    .bind(now)
    .execute(&mut *conn)
    .await?;
    record(
        conn,
        AuditEntry {
            actor: Some(by),
            preview_of: None,
            action: "delay_flag.created",
            target_type: "project",
            target_id: Some(project.as_uuid()),
            data: serde_json::json!({ "expected_on": expected_on, "arrived_on": arrived_on }),
            at: now,
        },
    )
    .await?;
    Ok(FlagOutcome::Created(id))
}

/// D22: the automatic flag of a late send or approval ("Feedback was due Tue 2 Dec and arrived
/// Thu 4 Dec, 2 days late"; a recorded one adds "(recorded by the studio)" and `arrived` is the
/// day agreed). `None`, and nothing written, when it was not late. Written in the caller's
/// transaction, after its project lock: by a client inside the review window (policy
/// `app_insert_client_auto`), or by the studio. The id is generated here and nothing is read
/// back (a client cannot read flags, so no `RETURNING`). Studio only to read. One per version
/// (fix round A, C-11): a later late answer on a flagged version writes nothing (the id is then
/// returned but unused).
#[allow(clippy::too_many_arguments)]
pub async fn create_auto(
    conn: &mut PgConnection,
    project: ProjectId,
    milestone: MilestoneId,
    version: VersionId,
    due: NaiveDate,
    arrived: NaiveDate,
    recorded: bool,
    now: DateTime<Utc>,
) -> Result<Option<DelayFlagId>, sqlx::Error> {
    let Some(mut note) = domain::review::delay_note(due, arrived) else {
        return Ok(None);
    };
    if recorded {
        note.push_str(" (recorded by the studio)");
    }
    let id = DelayFlagId::new();
    sqlx::query(
        "insert into app.client_delay_flags \
         (id, studio_id, project_id, milestone_id, version_id, expected_on, arrived_on, note, source, \
          flagged_by, created_at) \
         values ($1, app.current_studio_id(), $2, $3, $8, $4, $5, $6, 'auto', null, $7) \
         on conflict do nothing",
    )
    .bind(id.as_uuid())
    .bind(project.as_uuid())
    .bind(milestone.as_uuid())
    .bind(due)
    .bind(arrived)
    .bind(&note)
    .bind(now)
    .bind(version.as_uuid())
    .execute(conn)
    .await?;
    Ok(Some(id))
}

/// The studio decided what a client delay does to the dates: nothing. The flag stays as evidence
/// and leaves the studio home. `false` when there is no such flag on the project for the caller.
/// Settling twice is the same as once. Audited.
pub async fn settle(
    conn: &mut PgConnection,
    project: ProjectId,
    flag: DelayFlagId,
    by: UserId,
    now: DateTime<Utc>,
) -> Result<bool, sqlx::Error> {
    let found: Option<Option<DateTime<Utc>>> = sqlx::query_scalar(
        "select settled_at from app.client_delay_flags where id = $1 and project_id = $2",
    )
    .bind(flag.as_uuid())
    .bind(project.as_uuid())
    .fetch_optional(&mut *conn)
    .await?;
    let Some(settled) = found else {
        return Ok(false);
    };
    if settled.is_some() {
        return Ok(true);
    }
    let changed = sqlx::query(
        "update app.client_delay_flags set settled_at = $2, settled_by = $3 \
         where id = $1 and settled_at is null",
    )
    .bind(flag.as_uuid())
    .bind(now)
    .bind(by.as_uuid())
    .execute(&mut *conn)
    .await?
    .rows_affected();
    if changed == 1 {
        record(
            conn,
            AuditEntry {
                actor: Some(by),
                preview_of: None,
                action: "delay_flag.settled",
                target_type: "project",
                target_id: Some(project.as_uuid()),
                data: serde_json::json!({ "flag": flag }),
                at: now,
            },
        )
        .await?;
    }
    Ok(true)
}

type Raw = (
    Uuid,
    Option<Uuid>,
    Option<String>,
    NaiveDate,
    NaiveDate,
    String,
    String,
    Option<Uuid>,
    DateTime<Utc>,
    Option<DateTime<Utc>>,
);

pub async fn list(
    conn: &mut PgConnection,
    project: ProjectId,
) -> Result<Vec<DelayFlagRow>, sqlx::Error> {
    let rows: Vec<Raw> = sqlx::query_as(
        "select f.id, f.milestone_id, m.name, f.expected_on, f.arrived_on, f.note, f.source, \
                f.flagged_by, f.created_at, f.settled_at \
         from app.client_delay_flags f left join app.milestones m on m.id = f.milestone_id \
         where f.project_id = $1 order by f.created_at desc, f.id desc",
    )
    .bind(project.as_uuid())
    .fetch_all(conn)
    .await?;
    Ok(rows
        .into_iter()
        .map(
            |(
                id,
                milestone,
                name,
                expected_on,
                arrived_on,
                note,
                source,
                by,
                created_at,
                settled_at,
            )| {
                DelayFlagRow {
                    id: DelayFlagId(id),
                    milestone_id: milestone.map(MilestoneId),
                    milestone_name: name,
                    expected_on,
                    arrived_on,
                    days_late: (arrived_on - expected_on).num_days(),
                    note,
                    source,
                    flagged_by: by.map(UserId),
                    created_at,
                    settled_at,
                }
            },
        )
        .collect())
}
