//! Slots: the stable named items ("Hero 16:9", "Still 07") of a milestone's versions (D7).
//! A slot persists across versions so Plan 4 can compare it and keep approvals. A slot no live
//! version holds can be removed (soft delete, migration 0019: items of deleted drafts keep it);
//! names are unique per milestone among live slots, ignoring case. Writes take the project lock
//! first and are audited (`slot.created`, `slot.renamed`, `slot.deleted`).

use chrono::{DateTime, Utc};
use domain::ids::{MilestoneId, ProjectId, SlotId, UserId};
use serde_json::json;
use sqlx::PgConnection;
use uuid::Uuid;

use crate::audit::record;
use crate::versions::{Outcome, audit_entry, lock_media_project};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlotRow {
    pub id: SlotId,
    pub milestone_id: MilestoneId,
    pub name: String,
    pub position: i32,
}

/// The milestone's slots in order (studio users; a client sees only slots of visible items).
pub async fn list(
    conn: &mut PgConnection,
    milestone: MilestoneId,
) -> Result<Vec<SlotRow>, sqlx::Error> {
    let rows: Vec<(Uuid, Uuid, String, i32)> = sqlx::query_as(
        "select id, milestone_id, name, position from app.slots where milestone_id = $1 \
         order by position, id",
    )
    .bind(milestone.as_uuid())
    .fetch_all(conn)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(id, milestone, name, position)| SlotRow {
            id: SlotId(id),
            milestone_id: MilestoneId(milestone),
            name,
            position,
        })
        .collect())
}

fn clean_name(name: &str) -> Option<String> {
    let name = name.trim();
    (!name.is_empty() && name.chars().count() <= 80).then(|| name.to_string())
}

async fn name_taken(
    conn: &mut PgConnection,
    milestone: MilestoneId,
    name: &str,
    except: Option<SlotId>,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "select exists (select 1 from app.slots where milestone_id = $1 \
         and lower(name) = lower($2) and ($3::uuid is null or id <> $3))",
    )
    .bind(milestone.as_uuid())
    .bind(name)
    .bind(except.map(|s| s.as_uuid()))
    .fetch_one(conn)
    .await
}

/// Add a slot at the end of the milestone's list. Refused: `bad_slot_name` (blank or over 80
/// characters), `slot_name_taken`, `project_archived`.
pub async fn create(
    conn: &mut PgConnection,
    project: ProjectId,
    milestone: MilestoneId,
    name: &str,
    by: UserId,
    now: DateTime<Utc>,
) -> Result<Outcome<SlotId>, sqlx::Error> {
    let Some(locked) = lock_media_project(conn, project).await? else {
        return Ok(Outcome::NotFound);
    };
    let now = crate::history::after_lock(conn, project, now).await?;
    let exists: bool = sqlx::query_scalar(
        "select exists (select 1 from app.milestones where id = $1 and project_id = $2)",
    )
    .bind(milestone.as_uuid())
    .bind(project.as_uuid())
    .fetch_one(&mut *conn)
    .await?;
    if !exists {
        return Ok(Outcome::NotFound);
    }
    if locked.archived {
        return Ok(Outcome::Refused("project_archived"));
    }
    let Some(name) = clean_name(name) else {
        return Ok(Outcome::Refused("bad_slot_name"));
    };
    // The project lock serialises slot writes, so the check cannot race another create.
    if name_taken(conn, milestone, &name, None).await? {
        return Ok(Outcome::Refused("slot_name_taken"));
    }
    let id = SlotId::new();
    sqlx::query(
        "insert into app.slots (id, studio_id, project_id, milestone_id, name, position, created_by, created_at) \
         select $1, $2, $3, $4, $5, coalesce(max(position) + 1, 0), $6, $7 \
         from app.slots where milestone_id = $4",
    )
    .bind(id.as_uuid())
    .bind(locked.studio.as_uuid())
    .bind(project.as_uuid())
    .bind(milestone.as_uuid())
    .bind(&name)
    .bind(by.as_uuid())
    .bind(now)
    .execute(&mut *conn)
    .await?;
    record(
        conn,
        audit_entry(
            by,
            "slot.created",
            "slot",
            id.as_uuid(),
            json!({ "project": project, "milestone": milestone, "before": null, "after": { "name": name } }),
            now,
        ),
    )
    .await?;
    Ok(Outcome::Done(id))
}

/// The neutral name of the next new slot on `milestone`: `"{prefix} N"` with N one more than
/// the highest such number in use (P-1: never derived from a file name, which can carry artist
/// names or studio numbering to the client). Call it under the project lock.
pub async fn next_default_name(
    conn: &mut PgConnection,
    milestone: MilestoneId,
    prefix: &str,
) -> Result<String, sqlx::Error> {
    let pattern = format!("^{} [0-9]{{1,9}}$", prefix.to_lowercase());
    let highest: Option<i64> = sqlx::query_scalar(
        "select max(substring(lower(name) from '[0-9]+$')::bigint) from app.slots \
         where milestone_id = $1 and lower(name) ~ $2",
    )
    .bind(milestone.as_uuid())
    .bind(pattern)
    .fetch_one(conn)
    .await?;
    Ok(format!("{prefix} {}", highest.unwrap_or(0) + 1))
}

/// Add a slot with the next neutral name (`"{prefix} N"`, see [`next_default_name`]). The name is
/// chosen after the project lock is taken, so two uploads begun at once each get their own number
/// instead of one being refused `slot_name_taken`. Refused as [`create`] does.
pub async fn create_neutral(
    conn: &mut PgConnection,
    project: ProjectId,
    milestone: MilestoneId,
    prefix: &str,
    by: UserId,
    now: DateTime<Utc>,
) -> Result<Outcome<SlotId>, sqlx::Error> {
    if lock_media_project(conn, project).await?.is_none() {
        return Ok(Outcome::NotFound);
    }
    let now = crate::history::after_lock(conn, project, now).await?;
    let name = next_default_name(conn, milestone, prefix).await?;
    create(conn, project, milestone, &name, by, now).await
}

/// Remove a slot no live version holds (soft delete: the items of deleted draft versions keep
/// it, and its name becomes free). Refused: `slot_in_use`, `project_archived`.
pub async fn delete(
    conn: &mut PgConnection,
    project: ProjectId,
    slot: SlotId,
    by: UserId,
    now: DateTime<Utc>,
) -> Result<Outcome<()>, sqlx::Error> {
    let Some(locked) = lock_media_project(conn, project).await? else {
        return Ok(Outcome::NotFound);
    };
    let now = crate::history::after_lock(conn, project, now).await?;
    let found: Option<(Uuid, String)> = sqlx::query_as(
        "select milestone_id, name from app.slots where id = $1 and project_id = $2 for update",
    )
    .bind(slot.as_uuid())
    .bind(project.as_uuid())
    .fetch_optional(&mut *conn)
    .await?;
    let Some((milestone, name)) = found else {
        return Ok(Outcome::NotFound);
    };
    if locked.archived {
        return Ok(Outcome::Refused("project_archived"));
    }
    // Live versions (row-level security hides deleted ones; ever-shared and released versions
    // are never deleted). app.soft_delete_slot applies the same rule.
    let in_use: bool = sqlx::query_scalar(
        "select exists (select 1 from app.version_items vi \
         join app.versions v on v.id = vi.version_id where vi.slot_id = $1)",
    )
    .bind(slot.as_uuid())
    .fetch_one(&mut *conn)
    .await?;
    if in_use {
        return Ok(Outcome::Refused("slot_in_use"));
    }
    let deleted: bool = sqlx::query_scalar("select app.soft_delete_slot($1, $2)")
        .bind(slot.as_uuid())
        .bind(now)
        .fetch_one(&mut *conn)
        .await?;
    if !deleted {
        return Ok(Outcome::Refused("slot_in_use"));
    }
    record(
        conn,
        audit_entry(
            by,
            "slot.deleted",
            "slot",
            slot.as_uuid(),
            json!({
                "project": project,
                "milestone": milestone,
                "before": { "name": name, "deleted": false },
                "after": { "deleted": true },
            }),
            now,
        ),
    )
    .await?;
    Ok(Outcome::Done(()))
}

/// Rename a slot (a change of case alone is fine).
pub async fn rename(
    conn: &mut PgConnection,
    project: ProjectId,
    slot: SlotId,
    name: &str,
    by: UserId,
    now: DateTime<Utc>,
) -> Result<Outcome<()>, sqlx::Error> {
    let Some(locked) = lock_media_project(conn, project).await? else {
        return Ok(Outcome::NotFound);
    };
    let now = crate::history::after_lock(conn, project, now).await?;
    let found: Option<(Uuid, String)> = sqlx::query_as(
        "select milestone_id, name from app.slots where id = $1 and project_id = $2 for update",
    )
    .bind(slot.as_uuid())
    .bind(project.as_uuid())
    .fetch_optional(&mut *conn)
    .await?;
    let Some((milestone, before)) = found else {
        return Ok(Outcome::NotFound);
    };
    if locked.archived {
        return Ok(Outcome::Refused("project_archived"));
    }
    let Some(name) = clean_name(name) else {
        return Ok(Outcome::Refused("bad_slot_name"));
    };
    if name_taken(conn, MilestoneId(milestone), &name, Some(slot)).await? {
        return Ok(Outcome::Refused("slot_name_taken"));
    }
    if name == before {
        return Ok(Outcome::Done(()));
    }
    sqlx::query("update app.slots set name = $2 where id = $1")
        .bind(slot.as_uuid())
        .bind(&name)
        .execute(&mut *conn)
        .await?;
    record(
        conn,
        audit_entry(
            by,
            "slot.renamed",
            "slot",
            slot.as_uuid(),
            json!({
                "project": project,
                "milestone": milestone,
                "before": { "name": before },
                "after": { "name": name },
            }),
            now,
        ),
    )
    .await?;
    Ok(Outcome::Done(()))
}
