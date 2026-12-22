//! "Booked by me": a rep reads the leads they booked that have gone to the closer.

use domain::ids::UserId;
use sqlx::{PgConnection, PgPool};

use crate::tx::with_user_read_only;

/// [`with_user_read_only`] that also shows the leads where the user is `sdr_id` (and their
/// companies). Nothing can be written: the policies (migration 0133) show these rows only in a
/// `READ ONLY` transaction, and Postgres refuses every write made in one.
pub async fn with_booked<T, E, F>(pool: &PgPool, user_id: UserId, f: F) -> Result<T, E>
where
    F: AsyncFnOnce(&mut PgConnection) -> Result<T, E>,
    E: From<sqlx::Error>,
{
    with_user_read_only(pool, user_id, async |c| {
        sqlx::query("select set_config('xp.sales_booked', 'on', true)")
            .execute(&mut *c)
            .await?;
        f(c).await
    })
    .await
}
