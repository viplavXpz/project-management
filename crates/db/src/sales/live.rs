//! Live hints of the sales area (contract C4). Ids only, never content.

use domain::ids::{StudioId, UserId};
use domain::sales::live::SalesTopic;
use sqlx::PgConnection;
use uuid::Uuid;

/// A hint to one user. `studio` must be the context's studio (the database uses the context).
pub async fn hint_user(
    conn: &mut PgConnection,
    studio: StudioId,
    user: UserId,
    topic: SalesTopic,
    subject: Option<Uuid>,
) -> Result<(), sqlx::Error> {
    let _ = studio;
    sqlx::query("select app.sales_live_hint($1, $2, $3)")
        .bind(user.as_uuid())
        .bind(topic.as_str())
        .bind(subject)
        .execute(conn)
        .await?;
    Ok(())
}

/// A hint to the `sales_all` audience: holders of `sales.see_all`.
pub async fn hint_all(
    conn: &mut PgConnection,
    studio: StudioId,
    topic: SalesTopic,
    subject: Option<Uuid>,
) -> Result<(), sqlx::Error> {
    let _ = studio;
    sqlx::query("select app.sales_live_hint(null, $1, $2)")
        .bind(topic.as_str())
        .bind(subject)
        .execute(conn)
        .await?;
    Ok(())
}
