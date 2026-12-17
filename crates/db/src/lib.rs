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
//! - [`review_core`]: the review helpers every Plan 4 slice builds on; the review modules
//!   (`comments`, `conflicts`, `rounds`, `approvals`, `approval_requests`, `addresses`,
//!   `verdicts`, `model_view`, `review_state`, `assignments`, `comment_status`) belong to
//!   the Plan 4 slices.
//! - [`testing`] (cargo feature `testing`): test harness with a real `xp_app` pool and fixtures.

pub mod addresses;
pub mod approval_requests;
pub mod approvals;
pub mod assignments;
// AI helper: settings and usage.
pub mod assistant;
pub mod audit;
pub mod audit_read;
pub mod briefs;
pub mod calendar;
pub mod clashes;
pub mod client_progress;
pub mod comment_status;
pub mod comments;
pub mod companies;
pub mod conflicts;
pub mod contact;
pub mod date_changes;
pub mod delay_flags;
pub mod delays;
pub mod deliveries;
pub mod files;
pub mod finals;
// UI redesign: Find.
pub mod find;
pub mod hand_over;
pub mod history;
pub mod invitations;
pub mod jobs;
pub mod milestones;
pub mod model_view;
pub mod my_work;
pub mod notes;
// Plan 7
pub mod notices;
// Plan 7 x 8 (C7-3): notification data in the personal-data export and erasure.
pub mod notify;
pub mod notify_side;
pub mod on_behalf;
pub mod otp;
pub mod plan_questions;
pub mod plans;
pub mod pool;
pub mod principal_loader;
pub mod project_people;
pub mod projects;
pub mod qc;
pub mod ready;
pub mod renditions;
pub mod review_core;
pub mod review_state;
pub mod roles;
pub mod rounds;
// Sales CRM (contract C4).
pub mod sales;
pub mod schedule;
pub mod schedule_change;
pub mod sessions;
pub mod share_check;
pub mod share_queue;
pub mod slots;
pub mod studio_home;
pub mod tasks;
pub mod templates;
pub mod tx;
pub mod uploads;
pub mod users;
pub mod verdicts;
pub mod versions;
pub mod worker_side;
// Plan 8:
pub mod auth_hygiene;
pub mod exports;
pub mod privacy;
// Plan 8 H4 (H7 extends):
pub mod ops;

#[cfg(feature = "testing")]
pub mod testing;
#[cfg(feature = "testing")]
pub mod testing_client_home;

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
