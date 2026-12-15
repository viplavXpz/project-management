//! Email and brochure templates (`app.sales_email_templates`): read by every sales user, written
//! by holders of `sales.settings`.

use chrono::{DateTime, Utc};
use domain::ids::StudioId;
use sqlx::PgConnection;
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct TemplateRow {
    pub id: Uuid,
    pub kind: String,
    pub name: String,
    pub subject: String,
    pub body: String,
    pub attachment_id: Option<Uuid>,
    pub link: Option<String>,
    pub active: bool,
    pub updated_at: DateTime<Utc>,
    /// The template an Email next action opens with (at most one; CRM feedback, 14 Dec).
    pub for_follow_ups: bool,
}

const COLS: &str =
    "id, kind, name, subject, body, attachment_id, link, active, updated_at, for_follow_ups";

/// Templates by kind then name; only active ones when `active_only`.
pub async fn list(
    conn: &mut PgConnection,
    active_only: bool,
) -> Result<Vec<TemplateRow>, sqlx::Error> {
    sqlx::query_as(&format!(
        "select {COLS} from app.sales_email_templates where (not $1 or active) \
         order by kind desc, lower(name), id limit 200"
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
    pub kind: &'a str,
    pub name: &'a str,
    pub subject: &'a str,
    pub body: &'a str,
    pub link: Option<&'a str>,
    pub active: bool,
    /// Ticking it unticks any other (one follow-up template per studio).
    pub for_follow_ups: bool,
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
        Some(id) => sqlx::query_as(&format!(
            "update app.sales_email_templates set kind = $2, name = $3, subject = $4, body = $5, \
                   link = $6, active = $7, updated_at = $8, for_follow_ups = $9 \
             where id = $1 returning {COLS}"
        ))
        .bind(id)
        .bind(t.kind)
        .bind(t.name)
        .bind(t.subject)
        .bind(t.body)
        .bind(t.link)
        .bind(t.active)
        .bind(now)
        .bind(t.for_follow_ups)
        .fetch_optional(conn)
        .await,
        None => {
            sqlx::query_as(&format!(
                "insert into app.sales_email_templates \
               (studio_id, kind, name, subject, body, link, active, created_at, updated_at, \
                for_follow_ups) \
             values ($1, $2, $3, $4, $5, $6, $7, $8, $8, $9) returning {COLS}"
            ))
            .bind(studio.as_uuid())
            .bind(t.kind)
            .bind(t.name)
            .bind(t.subject)
            .bind(t.body)
            .bind(t.link)
            .bind(t.active)
            .bind(now)
            .bind(t.for_follow_ups)
            .fetch_optional(conn)
            .await
        }
    }
}

pub async fn set_attachment(
    conn: &mut PgConnection,
    id: Uuid,
    attachment: Uuid,
    now: DateTime<Utc>,
) -> Result<Option<TemplateRow>, sqlx::Error> {
    sqlx::query_as(&format!(
        "update app.sales_email_templates set attachment_id = $2, updated_at = $3 \
         where id = $1 returning {COLS}"
    ))
    .bind(id)
    .bind(attachment)
    .bind(now)
    .fetch_optional(conn)
    .await
}

/// Whether some switched-on brochure template has a file or a link (Send brochure has something to
/// send). Row security keeps it to the caller's studio.
pub async fn brochure_ready(conn: &mut PgConnection) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "select exists (select 1 from app.sales_email_templates \
         where kind = 'brochure' and active and (attachment_id is not null or link is not null))",
    )
    .fetch_one(conn)
    .await
}
