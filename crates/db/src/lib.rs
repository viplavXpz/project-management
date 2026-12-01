//! Postgres access for the Xperienz portal.
//!
//! - [`MIGRATOR`] / [`migrate`]: the embedded schema migrations (run as `xp_migrator`).
//! - [`tx::with_user`]: the only way request code should touch the database; it opens a
//!   transaction and sets the transaction-local RLS context `app.user_id`.
//! - [`audit`], [`invitations`]: the audit trail and the invite flow (Task 8).
//! - [`roles`], [`users`], [`otp`], [`sessions`], [`principal_loader`], [`pool`]: built-in role
//!   seed, pre-login definer-function wrappers, the per-request principal and the runtime pool.
//! - [`versions`], [`slots`], [`files`], [`uploads`], [`renditions`], [`briefs`], [`finals`]:
//!   request-side media data (Plan 3).
//! - [`testing`] (cargo feature `testing`): test harness with a real `xp_app` pool and fixtures.

pub mod audit;
pub mod briefs;
pub mod calendar;
pub mod companies;
pub mod date_changes;
pub mod delay_flags;
pub mod deliveries;
pub mod files;
pub mod finals;
pub mod history;
pub mod invitations;
pub mod jobs;
pub mod milestones;
pub mod my_work;
pub mod notes;
pub mod on_behalf;
pub mod otp;
pub mod plans;
pub mod pool;
pub mod principal_loader;
pub mod project_people;
pub mod projects;
pub mod renditions;
pub mod roles;
pub mod schedule;
pub mod schedule_change;
pub mod sessions;
pub mod slots;
pub mod tasks;
pub mod templates;
pub mod tx;
pub mod uploads;
pub mod users;
pub mod versions;
pub mod worker_side;

#[cfg(feature = "testing")]
pub mod testing;

use sqlx::PgPool;
use sqlx::migrate::{MigrateError, Migrator};

/// Embedded migrations from `crates/db/migrations`.
///
/// Use with `#[sqlx::test(migrator = "db::MIGRATOR")]` from other crates.
pub static MIGRATOR: Migrator = sqlx::migrate!("./migrations");

/// Apply all pending migrations. The pool must be connected as the schema owner (`xp_migrator`).
pub async fn migrate(pool: &PgPool) -> Result<(), MigrateError> {
    MIGRATOR.run(pool).await
}
