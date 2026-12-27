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

/// How long a migration waits for a lock before it gives up (round 2, 6.5). A migration that
/// needs a table lock (`create policy`, `alter table`) queues behind a long reader, and every
/// later query on that table queues behind the migration: the site stalls mid-deploy. With the
/// limit the migration fails at once with `55P03` instead (its transaction is rolled back, so it
/// is not recorded), and `deploy/release.sh` runs it again (bin/migrate exits 75).
pub const MIGRATION_LOCK_TIMEOUT: &str = "3s";

/// Apply all pending migrations. The pool must be connected as the schema owner (`xp_migrator`).
pub async fn migrate(pool: &PgPool) -> Result<(), MigrateError> {
    migrate_with(pool, false).await
}

/// [`migrate`], with `lock_timeout` set for the migrator's session. `db_may_be_ahead`: the
/// database may hold migrations this release does not know (it was rolled back or restored over
/// a newer release: expand-contract lets this release run on that schema). They are then not
/// an error; every migration this release knows is still checked and applied (round 2, 6.4).
pub async fn migrate_with(pool: &PgPool, db_may_be_ahead: bool) -> Result<(), MigrateError> {
    let mut conn = pool.acquire().await?;
    sqlx::query(&format!("set lock_timeout = '{MIGRATION_LOCK_TIMEOUT}'"))
        .execute(&mut *conn)
        .await?;
    let result = if db_may_be_ahead {
        let lenient = Migrator {
            migrations: MIGRATOR.migrations.clone(),
            ignore_missing: true,
            locking: MIGRATOR.locking,
            no_tx: MIGRATOR.no_tx,
        };
        lenient.run(&mut *conn).await
    } else {
        MIGRATOR.run(&mut *conn).await
    };
    // Not left behind on a pooled connection (bootstrap goes on with the pool). After a failure
    // the session may still hold the migrator's advisory lock: it is closed instead.
    if result.is_err()
        || sqlx::query("reset lock_timeout")
            .execute(&mut *conn)
            .await
            .is_err()
    {
        conn.close_on_drop();
    }
    result
}

/// Whether a migration failed because a lock was not granted within
/// [`MIGRATION_LOCK_TIMEOUT`] (`55P03`, lock_not_available), or because Postgres broke a deadlock
/// by cancelling it (`40P01`, deadlock_detected; round 4, 9.4). Either way its transaction was
/// rolled back whole, so it is safe to run again.
pub fn is_lock_timeout(e: &MigrateError) -> bool {
    match e {
        MigrateError::Execute(err) | MigrateError::ExecuteMigration(err, _) => err
            .as_database_error()
            .and_then(|d| d.code())
            .is_some_and(|c| is_retryable_lock_code(&c)),
        _ => false,
    }
}

/// The SQLSTATEs of [`is_lock_timeout`].
fn is_retryable_lock_code(code: &str) -> bool {
    matches!(code, "55P03" | "40P01")
}

#[cfg(test)]
mod lock_retry_tests {
    use std::borrow::Cow;
    use std::error::Error as StdError;
    use std::fmt;

    use sqlx::error::{DatabaseError, ErrorKind};
    use sqlx::migrate::MigrateError;

    use super::is_lock_timeout;

    /// A database error with only a SQLSTATE, as Postgres would send it.
    #[derive(Debug)]
    struct Coded(&'static str);

    impl fmt::Display for Coded {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            write!(f, "error {}", self.0)
        }
    }

    impl StdError for Coded {}

    impl DatabaseError for Coded {
        fn message(&self) -> &str {
            "error"
        }
        fn code(&self) -> Option<Cow<'_, str>> {
            Some(Cow::Borrowed(self.0))
        }
        fn as_error(&self) -> &(dyn StdError + Send + Sync + 'static) {
            self
        }
        fn as_error_mut(&mut self) -> &mut (dyn StdError + Send + Sync + 'static) {
            self
        }
        fn into_error(self: Box<Self>) -> Box<dyn StdError + Send + Sync + 'static> {
            self
        }
        fn kind(&self) -> ErrorKind {
            ErrorKind::Other
        }
    }

    fn failed(code: &'static str) -> MigrateError {
        MigrateError::ExecuteMigration(sqlx::Error::Database(Box::new(Coded(code))), 147)
    }

    #[test]
    fn a_lock_wait_and_a_deadlock_are_run_again() {
        assert!(is_lock_timeout(&failed("55P03")));
        assert!(is_lock_timeout(&failed("40P01")));
        assert!(is_lock_timeout(&MigrateError::Execute(
            sqlx::Error::Database(Box::new(Coded("40P01")))
        )));
    }

    #[test]
    fn other_failures_are_not() {
        assert!(!is_lock_timeout(&failed("42P01")));
        assert!(!is_lock_timeout(&failed("23505")));
        assert!(!is_lock_timeout(&MigrateError::VersionMissing(147)));
    }
}
