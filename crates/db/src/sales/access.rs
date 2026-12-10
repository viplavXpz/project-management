//! Who works in the sales area.

use domain::ids::{StudioId, UserId};
use sqlx::PgConnection;
use uuid::Uuid;

/// A sales rep: an active user whose sales grant holds `sales.use`, or an active Admin who takes
/// leads (migration 0089; `is_lead` for them, like the sales lead: no fresh leads, no reshuffle).
/// An Admin who does not take leads holds every sales capability but is not a rep.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepRef {
    pub user_id: UserId,
    pub name: String,
    pub email: Option<String>,
    /// The grant also holds `sales.see_all` (the sales lead), or an Admin who takes leads.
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

/// Whether `user` owns open sales people (not closed) of the context's studio while their role
/// cannot hold leads (`app.sales_strands_leads`): a role change or "Takes leads" off that does
/// this is refused as `move_leads_first`. Ask after the change, in the same transaction.
pub async fn strands_leads(conn: &mut PgConnection, user: UserId) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar("select app.sales_strands_leads($1)")
        .bind(user.as_uuid())
        .fetch_one(conn)
        .await
}
