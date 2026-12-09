//! Who works in the sales area.

use domain::ids::{StudioId, UserId};
use sqlx::PgConnection;
use uuid::Uuid;

/// A sales rep: an active user whose sales grant holds `sales.use`. (Admin holds every sales
/// capability through the studio role but is not a rep: fresh leads never go to Admin.)
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepRef {
    pub user_id: UserId,
    pub name: String,
    pub email: Option<String>,
    /// The grant also holds `sales.see_all` (the sales lead).
    pub is_lead: bool,
    /// The rep's time zone ("day.rep" setting), `Asia/Kolkata` by default.
    pub time_zone: String,
}

/// (user, name, email, is_lead, time zone)
type RepRow = (Uuid, String, Option<String>, bool, Option<String>);

/// Reps of `studio`, by name. Works for a user context and the system context alike.
pub async fn sales_reps(
    conn: &mut PgConnection,
    studio: StudioId,
) -> Result<Vec<RepRef>, sqlx::Error> {
    let rows: Vec<RepRow> =
        sqlx::query_as("select user_id, name, email, is_lead, time_zone from app.sales_reps($1)")
            .bind(studio.as_uuid())
            .fetch_all(conn)
            .await?;
    Ok(rows
        .into_iter()
        .map(|(id, name, email, is_lead, tz)| RepRef {
            user_id: UserId(id),
            name,
            email,
            is_lead,
            time_zone: tz.unwrap_or_else(|| "Asia/Kolkata".into()),
        })
        .collect())
}
