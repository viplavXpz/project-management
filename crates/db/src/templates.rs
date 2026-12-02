//! Saved milestone lists ("3D product video", "Stills set") a project can start from.
//! A template holds names, kinds and (when known) lengths in working days, never dates or
//! people.

use chrono::{DateTime, NaiveDate, Utc};
use domain::ids::{ProjectId, TemplateId};
use domain::planning::MilestoneKind;
use sqlx::PgConnection;
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TemplateItem {
    pub name: String,
    pub kind: MilestoneKind,
    /// How many working days it usually takes (1 to [`domain::spread::LENGTH_MAX`]).
    pub length_days: Option<i32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Template {
    pub id: TemplateId,
    pub name: String,
    pub items: Vec<TemplateItem>,
    /// When a project was last started from it.
    pub last_used_at: Option<DateTime<Utc>>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum CreateOutcome {
    Created(TemplateId),
    DuplicateName,
    /// A template needs exactly one delivery milestone (`delivery_required`) and at least one item.
    Invalid(&'static str),
}

#[derive(Debug, PartialEq, Eq)]
pub enum ApplyOutcome {
    Applied(usize),
    NotFound,
    /// Templates only start an empty project.
    ProjectNotEmpty,
}

async fn items_of(conn: &mut PgConnection, id: Uuid) -> Result<Vec<TemplateItem>, sqlx::Error> {
    let rows: Vec<(String, String, Option<i32>)> = sqlx::query_as(
        "select name, kind, length_days from app.template_milestones \
         where template_id = $1 order by position",
    )
    .bind(id)
    .fetch_all(conn)
    .await?;
    Ok(rows
        .into_iter()
        .filter_map(|(name, kind, length_days)| {
            MilestoneKind::parse(&kind).map(|kind| TemplateItem {
                name,
                kind,
                length_days,
            })
        })
        .collect())
}

pub async fn list(conn: &mut PgConnection) -> Result<Vec<Template>, sqlx::Error> {
    let heads: Vec<(Uuid, String, Option<DateTime<Utc>>)> = sqlx::query_as(
        "select id, name, last_used_at from app.milestone_templates order by lower(name), id",
    )
    .fetch_all(&mut *conn)
    .await?;
    let mut out = Vec::with_capacity(heads.len());
    for (id, name, last_used_at) in heads {
        let items = items_of(conn, id).await?;
        out.push(Template {
            id: TemplateId(id),
            name,
            items,
            last_used_at,
        });
    }
    Ok(out)
}

pub async fn get(conn: &mut PgConnection, id: TemplateId) -> Result<Option<Template>, sqlx::Error> {
    let head: Option<(Uuid, String, Option<DateTime<Utc>>)> =
        sqlx::query_as("select id, name, last_used_at from app.milestone_templates where id = $1")
            .bind(id.as_uuid())
            .fetch_optional(&mut *conn)
            .await?;
    let Some((uuid, name, last_used_at)) = head else {
        return Ok(None);
    };
    let items = items_of(conn, uuid).await?;
    Ok(Some(Template {
        id,
        name,
        items,
        last_used_at,
    }))
}

pub async fn create(
    conn: &mut PgConnection,
    name: &str,
    items: &[TemplateItem],
    now: DateTime<Utc>,
) -> Result<CreateOutcome, sqlx::Error> {
    if items.is_empty() {
        return Ok(CreateOutcome::Invalid("empty_plan"));
    }
    if items
        .iter()
        .filter(|i| i.kind == MilestoneKind::Delivery)
        .count()
        != 1
    {
        return Ok(CreateOutcome::Invalid("delivery_required"));
    }
    let id = TemplateId::new();
    let inserted = sqlx::query(
        "insert into app.milestone_templates (id, studio_id, name, created_at) \
         values ($1, app.current_studio_id(), $2, $3) on conflict do nothing",
    )
    .bind(id.as_uuid())
    .bind(name)
    .bind(now)
    .execute(&mut *conn)
    .await?
    .rows_affected();
    if inserted == 0 {
        return Ok(CreateOutcome::DuplicateName);
    }
    for (position, item) in (0_i32..).zip(items) {
        sqlx::query(
            "insert into app.template_milestones (template_id, studio_id, position, name, kind, length_days) \
             values ($1, app.current_studio_id(), $2, $3, $4, $5)",
        )
        .bind(id.as_uuid())
        .bind(position)
        .bind(&item.name)
        .bind(item.kind.as_str())
        .bind(item.length_days)
        .execute(&mut *conn)
        .await?;
    }
    Ok(CreateOutcome::Created(id))
}

pub async fn delete(conn: &mut PgConnection, id: TemplateId) -> Result<bool, sqlx::Error> {
    Ok(
        sqlx::query("delete from app.milestone_templates where id = $1")
            .bind(id.as_uuid())
            .execute(conn)
            .await?
            .rows_affected()
            > 0,
    )
}

/// Remember that a project was started from the template ("last used template").
pub async fn mark_used(
    conn: &mut PgConnection,
    id: TemplateId,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    sqlx::query("update app.milestone_templates set last_used_at = $2 where id = $1")
        .bind(id.as_uuid())
        .bind(now)
        .execute(conn)
        .await?;
    Ok(())
}

/// Create the template's milestones on an empty project, in order, each dated `start..=start`
/// (placeholders: the lead sets real dates next, and the plan cannot be sent before).
pub async fn apply_to_project(
    conn: &mut PgConnection,
    template: TemplateId,
    project: ProjectId,
    start: NaiveDate,
) -> Result<ApplyOutcome, sqlx::Error> {
    // Under the project lock a double submit waits, then finds the project no longer empty.
    if crate::milestones::lock_project(conn, project)
        .await?
        .is_none()
    {
        return Ok(ApplyOutcome::NotFound);
    }
    // An unknown template is "not found" whatever the project holds (PERM-4).
    let template_exists: bool =
        sqlx::query_scalar("select exists (select 1 from app.milestone_templates where id = $1)")
            .bind(template.as_uuid())
            .fetch_one(&mut *conn)
            .await?;
    if !template_exists {
        return Ok(ApplyOutcome::NotFound);
    }
    let existing: i64 =
        sqlx::query_scalar("select count(*) from app.milestones where project_id = $1")
            .bind(project.as_uuid())
            .fetch_one(&mut *conn)
            .await?;
    if existing > 0 {
        return Ok(ApplyOutcome::ProjectNotEmpty);
    }
    let created = sqlx::query(
        "insert into app.milestones (studio_id, project_id, position, name, kind, planned_start, planned_end, \
                                     dates_placeholder) \
         select app.current_studio_id(), $2, tm.position, tm.name, tm.kind, $3, $3, true \
         from app.template_milestones tm where tm.template_id = $1",
    )
    .bind(template.as_uuid())
    .bind(project.as_uuid())
    .bind(start)
    .execute(conn)
    .await?
    .rows_affected();
    if created == 0 {
        return Ok(ApplyOutcome::NotFound);
    }
    Ok(ApplyOutcome::Applied(usize::try_from(created).unwrap_or(0)))
}
