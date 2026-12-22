//! Email templates (`app.sales_email_templates`) and their files
//! (`app.sales_email_template_files`): read by every sales user, written by holders of
//! `sales.settings`.
//!
//! Since 17 Dec 2026 there is one kind of template: an email, with files if it has any. The
//! brochure is the template named "Brochure" with its PDF (migration 0119). The old columns
//! `kind`, `attachment_id` and `link` are neither read nor changed (the release before still
//! reads them while a deploy rolls); new rows say `email`.

use chrono::{DateTime, Utc};
use domain::ids::StudioId;
use sqlx::PgConnection;
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct TemplateRow {
    pub id: Uuid,
    pub name: String,
    pub subject: String,
    pub body: String,
    pub active: bool,
    pub updated_at: DateTime<Utc>,
    /// The template an Email next action opens with (at most one; CRM feedback, 14 Dec).
    pub for_follow_ups: bool,
    /// Which leads it is for: `india`, `international` or `both` (22 Dec 2026).
    pub market: String,
}

const COLS: &str = "id, name, subject, body, active, updated_at, for_follow_ups, market";

/// The name of the brochure's template (migration 0119; the lead page's "Email the brochure").
pub const BROCHURE_NAME: &str = "Brochure";

/// Templates by name; only active ones when `active_only`.
pub async fn list(
    conn: &mut PgConnection,
    active_only: bool,
) -> Result<Vec<TemplateRow>, sqlx::Error> {
    sqlx::query_as(&format!(
        "select {COLS} from app.sales_email_templates where (not $1 or active) \
         order by lower(name), id limit 200"
    ))
    .bind(active_only)
    .fetch_all(conn)
    .await
}

pub async fn get(conn: &mut PgConnection, id: Uuid) -> Result<Option<TemplateRow>, sqlx::Error> {
    sqlx::query_as(&format!(
        "select {COLS} from app.sales_email_templates where id = $1"
    ))
    .bind(id)
    .fetch_optional(conn)
    .await
}

/// A template to create (no `id`) or change.
#[derive(Debug, Clone)]
pub struct TemplateInput<'a> {
    pub id: Option<Uuid>,
    pub name: &'a str,
    pub subject: &'a str,
    pub body: &'a str,
    pub active: bool,
    /// Ticking it unticks any other (one follow-up template per studio).
    pub for_follow_ups: bool,
    /// `india`, `international` or `both`.
    pub market: &'a str,
}

/// Create or change a template. `None` when `id` names no template of the context.
pub async fn save(
    conn: &mut PgConnection,
    studio: StudioId,
    t: &TemplateInput<'_>,
    now: DateTime<Utc>,
) -> Result<Option<TemplateRow>, sqlx::Error> {
    if t.for_follow_ups {
        sqlx::query(
            "update app.sales_email_templates set for_follow_ups = false \
             where studio_id = $1 and for_follow_ups and id is distinct from $2",
        )
        .bind(studio.as_uuid())
        .bind(t.id)
        .execute(&mut *conn)
        .await?;
    }
    match t.id {
        Some(id) => {
            sqlx::query_as(&format!(
                "update app.sales_email_templates set name = $2, subject = $3, \
                   body = $4, active = $5, updated_at = $6, for_follow_ups = $7, market = $8 \
             where id = $1 returning {COLS}"
            ))
            .bind(id)
            .bind(t.name)
            .bind(t.subject)
            .bind(t.body)
            .bind(t.active)
            .bind(now)
            .bind(t.for_follow_ups)
            .bind(t.market)
            .fetch_optional(conn)
            .await
        }
        None => {
            sqlx::query_as(&format!(
                "insert into app.sales_email_templates \
               (studio_id, kind, name, subject, body, active, created_at, updated_at, \
                for_follow_ups, market) \
             values ($1, 'email', $2, $3, $4, $5, $6, $6, $7, $8) returning {COLS}"
            ))
            .bind(studio.as_uuid())
            .bind(t.name)
            .bind(t.subject)
            .bind(t.body)
            .bind(t.active)
            .bind(now)
            .bind(t.for_follow_ups)
            .bind(t.market)
            .fetch_optional(conn)
            .await
        }
    }
}

/// Lock the template's row for the rest of the transaction (two uploads at once are checked
/// against its limits one after the other). Whether it exists for the caller.
pub async fn lock(conn: &mut PgConnection, id: Uuid) -> Result<bool, sqlx::Error> {
    Ok(sqlx::query_scalar::<_, Uuid>(
        "select id from app.sales_email_templates where id = $1 for update",
    )
    .bind(id)
    .fetch_optional(conn)
    .await?
    .is_some())
}

/// Mark a template changed (a file added or removed).
pub async fn touch(
    conn: &mut PgConnection,
    id: Uuid,
    now: DateTime<Utc>,
) -> Result<bool, sqlx::Error> {
    Ok(
        sqlx::query("update app.sales_email_templates set updated_at = $2 where id = $1")
            .bind(id)
            .bind(now)
            .execute(conn)
            .await?
            .rows_affected()
            == 1,
    )
}

/// One file of a template: the sales attachment it is.
#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct TemplateFileRow {
    pub template_id: Uuid,
    /// The attachment's id.
    pub id: Uuid,
    pub file_name: String,
    pub content_type: String,
    pub bytes: i64,
    pub object_key: String,
    pub created_at: DateTime<Utc>,
}

/// The files of these templates, each template's in the order they were added. A file the
/// caller cannot read is left out (row security).
pub async fn files_of(
    conn: &mut PgConnection,
    templates: &[Uuid],
) -> Result<Vec<TemplateFileRow>, sqlx::Error> {
    sqlx::query_as(
        "select f.template_id, a.id, a.file_name, a.content_type, a.bytes, a.object_key, \
                f.created_at \
         from app.sales_email_template_files f \
         join app.sales_attachments a on a.id = f.attachment_id \
         where f.template_id = any($1) \
         order by f.template_id, f.created_at, a.id",
    )
    .bind(templates)
    .fetch_all(conn)
    .await
}

/// Add a file (an attachment already stored) to a template.
pub async fn add_file(
    conn: &mut PgConnection,
    studio: StudioId,
    template: Uuid,
    attachment: Uuid,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "insert into app.sales_email_template_files \
           (template_id, attachment_id, studio_id, created_at) values ($1, $2, $3, $4)",
    )
    .bind(template)
    .bind(attachment)
    .bind(studio.as_uuid())
    .bind(now)
    .execute(conn)
    .await?;
    Ok(())
}

/// Take a file off a template. Whether it was on it.
pub async fn remove_file(
    conn: &mut PgConnection,
    template: Uuid,
    attachment: Uuid,
) -> Result<bool, sqlx::Error> {
    Ok(sqlx::query(
        "delete from app.sales_email_template_files where template_id = $1 and attachment_id = $2",
    )
    .bind(template)
    .bind(attachment)
    .execute(conn)
    .await?
    .rows_affected()
        == 1)
}

/// Whether some template still has this file (0119 may have put the brochure PDF on two).
pub async fn file_in_use(conn: &mut PgConnection, attachment: Uuid) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "select exists (select 1 from app.sales_email_template_files where attachment_id = $1)",
    )
    .bind(attachment)
    .fetch_one(conn)
    .await
}

/// The switched-on template named "Brochure" (any case or spacing) that has at least one file,
/// for the lead page's "Email the brochure"; none without a file, as there is nothing to send
/// (review of 17 Dec). Two such: the one changed last, then by id, the same on every read. Row
/// security keeps it to the caller's studio.
pub async fn brochure_template_id(conn: &mut PgConnection) -> Result<Option<Uuid>, sqlx::Error> {
    sqlx::query_scalar(
        "select t.id from app.sales_email_templates t \
         where t.active and lower(btrim(t.name)) = lower($1) \
           and exists (select 1 from app.sales_email_template_files f \
                       join app.sales_attachments a on a.id = f.attachment_id \
                       where f.template_id = t.id) \
         order by t.updated_at desc, t.id limit 1",
    )
    .bind(BROCHURE_NAME)
    .fetch_optional(conn)
    .await
}
