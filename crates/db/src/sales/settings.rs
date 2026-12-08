//! Typed sales settings (contract C4). Keys and defaults live with each lane
//! (`domain::sales::settings::SettingKey`).

use chrono::Utc;
use domain::ids::{StudioId, UserId};
use domain::sales::settings::SettingKey;
use serde_json::json;
use sqlx::PgConnection;

use crate::audit::{self, AuditEntry};

fn decode<K: SettingKey>(raw: Option<serde_json::Value>) -> K::Value {
    match raw {
        None => K::Value::default(),
        Some(v) => serde_json::from_value(v).unwrap_or_else(|e| {
            tracing::warn!(key = K::KEY, error = %e, "unreadable sales setting; using the default");
            K::Value::default()
        }),
    }
}

/// The studio setting, or its default when absent (or unreadable).
pub async fn get<K: SettingKey>(conn: &mut PgConnection, studio: StudioId) -> Result<K::Value, sqlx::Error> {
    let raw: Option<serde_json::Value> =
        sqlx::query_scalar("select value from app.sales_settings where studio_id = $1 and key = $2")
            .bind(studio.as_uuid())
            .bind(K::KEY)
            .fetch_optional(conn)
            .await?;
    Ok(decode::<K>(raw))
}

/// Write the studio setting (needs `sales.settings`, or the system context). Audited.
pub async fn put<K: SettingKey>(
    conn: &mut PgConnection,
    studio: StudioId,
    actor: UserId,
    v: &K::Value,
) -> Result<(), sqlx::Error> {
    let value = serde_json::to_value(v).map_err(|e| sqlx::Error::Protocol(e.to_string()))?;
    let now = Utc::now();
    sqlx::query(
        "insert into app.sales_settings (studio_id, key, value, updated_by, updated_at) \
         values ($1, $2, $3, $4, $5) \
         on conflict (studio_id, key) do update \
         set value = excluded.value, updated_by = excluded.updated_by, updated_at = excluded.updated_at",
    )
    .bind(studio.as_uuid())
    .bind(K::KEY)
    .bind(&value)
    .bind(actor.as_uuid())
    .bind(now)
    .execute(&mut *conn)
    .await?;
    audit::record(
        conn,
        AuditEntry {
            actor: Some(actor),
            preview_of: None,
            action: "sales.settings_changed",
            target_type: "sales_setting",
            target_id: None,
            data: json!({ "key": K::KEY }),
            at: now,
        },
    )
    .await
}

/// Write a studio setting from the system context (no person, not audited): a background
/// job's own state, such as the WhatsApp number's health.
pub async fn put_system<K: SettingKey>(
    conn: &mut PgConnection,
    studio: StudioId,
    v: &K::Value,
) -> Result<(), sqlx::Error> {
    let value = serde_json::to_value(v).map_err(|e| sqlx::Error::Protocol(e.to_string()))?;
    sqlx::query(
        "insert into app.sales_settings (studio_id, key, value, updated_at) values ($1, $2, $3, $4) \
         on conflict (studio_id, key) do update set value = excluded.value, updated_at = excluded.updated_at",
    )
    .bind(studio.as_uuid())
    .bind(K::KEY)
    .bind(&value)
    .bind(Utc::now())
    .execute(conn)
    .await?;
    Ok(())
}

/// The rep's setting, or its default.
pub async fn rep_get<K: SettingKey>(conn: &mut PgConnection, user: UserId) -> Result<K::Value, sqlx::Error> {
    let raw: Option<serde_json::Value> =
        sqlx::query_scalar("select value from app.sales_rep_settings where user_id = $1 and key = $2")
            .bind(user.as_uuid())
            .bind(K::KEY)
            .fetch_optional(conn)
            .await?;
    Ok(decode::<K>(raw))
}

/// Write the rep's setting.
pub async fn rep_put<K: SettingKey>(
    conn: &mut PgConnection,
    studio: StudioId,
    user: UserId,
    v: &K::Value,
) -> Result<(), sqlx::Error> {
    let value = serde_json::to_value(v).map_err(|e| sqlx::Error::Protocol(e.to_string()))?;
    sqlx::query(
        "insert into app.sales_rep_settings (studio_id, user_id, key, value, updated_at) \
         values ($1, $2, $3, $4, $5) \
         on conflict (user_id, key) do update set value = excluded.value, updated_at = excluded.updated_at",
    )
    .bind(studio.as_uuid())
    .bind(user.as_uuid())
    .bind(K::KEY)
    .bind(&value)
    .bind(Utc::now())
    .execute(conn)
    .await?;
    Ok(())
}
