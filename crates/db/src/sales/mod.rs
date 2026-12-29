//! Sales CRM data access (contract C4 of the foundation plan).
//!
//! Every function takes a connection inside a transaction that carries a sales context, so
//! row-level security applies:
//! - a person: [`crate::tx::with_user`];
//! - the system (background jobs, provider callbacks, no user): [`with_system`], which sees the
//!   whole studio.
//!
//! The shared files here are frozen after Wave 0; each lane owns its own folder (`crm` A,
//! `day` B, `calling` C, `chat` D, `google` E, `imports` F, `lead` H).

pub mod access;
pub mod attachments;
pub mod booked;
pub mod calls;
pub mod email;
pub mod inbox;
pub mod jobs;
pub mod live;
pub mod markets;
pub mod people;
pub mod reminders;
pub mod sent;
pub mod settings;
#[cfg(feature = "testing")]
pub mod testing;
pub mod timeline;

pub mod calling;
pub mod chat;
pub mod crm;
pub mod day;
pub mod followups;
pub mod google;
pub mod imports;
pub mod lead;
pub mod table;

use domain::ids::StudioId;
use sqlx::{PgConnection, PgPool};

/// Run `f` in a transaction with the sales system context of `studio`: no user, and the sales
/// policies show the whole studio (`app.sales_system`, transaction-local). For background jobs
/// and provider callbacks only, never for a request made by a person.
pub async fn with_system<T, E, F>(pool: &PgPool, studio: StudioId, f: F) -> Result<T, E>
where
    F: AsyncFnOnce(&mut PgConnection) -> Result<T, E>,
    E: From<sqlx::Error>,
{
    let mut tx = pool.begin().await?;
    set_local_system(&mut tx, studio).await?;
    match f(&mut tx).await {
        Ok(value) => {
            tx.commit().await?;
            Ok(value)
        }
        Err(err) => {
            let _ = tx.rollback().await;
            Err(err)
        }
    }
}

/// Set the transaction-local sales system context on a connection already in a transaction.
pub async fn set_local_system(
    conn: &mut PgConnection,
    studio: StudioId,
) -> Result<(), sqlx::Error> {
    sqlx::query("select set_config('app.sales_system', $1, true)")
        .bind(studio.to_string())
        .execute(conn)
        .await?;
    Ok(())
}
