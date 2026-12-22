//! The WhatsApp templates reps may send.

use chrono::{DateTime, Utc};
use domain::ids::{StudioId, UserId};
use serde_json::json;
use sqlx::PgConnection;
use uuid::Uuid;

use crate::audit::{self, AuditEntry};

/// One `app.sales_wa_templates` row.
#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct TemplateRow {
    pub id: Uuid,
    pub studio_id: Uuid,
    pub name: String,
    pub language: String,
    pub label: String,
    pub preview: String,
    pub params: Vec<String>,
    pub param_names: Vec<String>,
    pub active: bool,
    pub position: i32,
    /// Which leads it is for: `india`, `international` or `both` (22 Dec 2026).
    pub market: String,
}

const COLS: &str =
    "id, studio_id, name, language, label, preview, params, param_names, active, position, market";

/// What the sales lead saves for one template.
#[derive(Debug, Clone, PartialEq)]
pub struct NewTemplate {
    pub name: String,
    pub language: String,
    pub label: String,
    pub preview: String,
    pub params: Vec<String>,
    pub param_names: Vec<String>,
    pub active: bool,
    /// `india`, `international` or `both`.
    pub market: String,
}

/// The studio's templates in order; `only_active` leaves out the ones switched off.
pub async fn list(
    conn: &mut PgConnection,
    only_active: bool,
) -> Result<Vec<TemplateRow>, sqlx::Error> {
    sqlx::query_as(&format!(
        "select {COLS} from app.sales_wa_templates \
         where studio_id = app.sales_studio_id() and (not $1 or active) \
         order by position, name"
    ))
    .bind(only_active)
    .fetch_all(conn)
    .await
}

/// One active template by name.
pub async fn active_by_name(
    conn: &mut PgConnection,
    name: &str,
) -> Result<Option<TemplateRow>, sqlx::Error> {
    sqlx::query_as(&format!(
        "select {COLS} from app.sales_wa_templates \
         where studio_id = app.sales_studio_id() and name = $1 and active"
    ))
    .bind(name)
    .fetch_optional(conn)
    .await
}

/// Make the studio's list exactly `templates` (in this order): add, change and remove. Needs
/// `sales.settings`. Audited as a settings change.
pub async fn replace_all(
    conn: &mut PgConnection,
    studio: StudioId,
    actor: UserId,
    templates: &[NewTemplate],
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    let names: Vec<&str> = templates.iter().map(|t| t.name.as_str()).collect();
    sqlx::query("delete from app.sales_wa_templates where studio_id = $1 and not (name = any($2))")
        .bind(studio.as_uuid())
        .bind(&names)
        .execute(&mut *conn)
        .await?;
    for (i, t) in templates.iter().enumerate() {
        sqlx::query(
            "insert into app.sales_wa_templates \
               (studio_id, name, language, label, preview, params, param_names, active, position, \
                updated_at, market) \
             values ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11) \
             on conflict (studio_id, name) do update set language = excluded.language, \
               label = excluded.label, preview = excluded.preview, params = excluded.params, \
               param_names = excluded.param_names, active = excluded.active, \
               position = excluded.position, updated_at = excluded.updated_at, \
               market = excluded.market",
        )
        .bind(studio.as_uuid())
        .bind(&t.name)
        .bind(&t.language)
        .bind(&t.label)
        .bind(&t.preview)
        .bind(&t.params)
        .bind(&t.param_names)
        .bind(t.active)
        .bind((i as i32 + 1) * 10)
        .bind(now)
        .bind(&t.market)
        .execute(&mut *conn)
        .await?;
    }
    audit::record(
        conn,
        AuditEntry {
            actor: Some(actor),
            preview_of: None,
            action: "sales.settings_changed",
            target_type: "sales_setting",
            target_id: None,
            data: json!({ "key": "chat.templates" }),
            at: now,
        },
    )
    .await
}
