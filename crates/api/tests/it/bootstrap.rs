//! Bootstrap (Task 13): the first studio, its built-in roles and the first Admin, created once
//! and safely repeatable. Runs as the schema owner (`xp_migrator`), like the real command.

use api::bootstrap::{BootstrapError, BootstrapOptions, Outcome, run};
use chrono::{DateTime, Duration, TimeZone, Utc};
use sqlx::PgPool;

/// (identifier, expires_at, accepted_at, revoked_at)
type InvitationRow = (
    String,
    DateTime<Utc>,
    Option<DateTime<Utc>>,
    Option<DateTime<Utc>>,
);

fn t0() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 1, 9, 0, 0).unwrap()
}

fn opts<'a>(email: &'a str) -> BootstrapOptions<'a> {
    BootstrapOptions {
        studio_name: "Xperienz",
        admin_email: email,
        admin_name: "Asha",
        workspace_domain: Some("xperie.nz"),
    }
}

async fn count(pool: &PgPool, sql: &str) -> i64 {
    sqlx::query_scalar(sql).fetch_one(pool).await.unwrap()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn bootstrap_is_idempotent(pool: PgPool) {
    let first = run(&pool, &opts("asha@xperie.nz"), t0()).await.unwrap();
    assert!(matches!(first, Outcome::Created { .. }), "{first:?}");
    let second = run(&pool, &opts("asha@xperie.nz"), t0()).await.unwrap();
    assert_eq!(second, Outcome::AlreadyBootstrapped);

    assert_eq!(count(&pool, "select count(*) from app.studios").await, 1);
    assert_eq!(
        count(&pool, "select count(*) from app.roles where is_builtin").await,
        8 // six studio built-ins + the two sales roles (sales CRM C1)
    );
    assert_eq!(count(&pool, "select count(*) from app.users").await, 1);
    assert_eq!(
        count(&pool, "select count(*) from app.invitations").await,
        1
    );
    assert_eq!(
        count(&pool, "select count(*) from app.studio_memberships").await,
        1
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_first_admin_is_an_invited_studio_user_holding_the_admin_role(pool: PgPool) {
    run(&pool, &opts("Asha@Xperie.NZ"), t0()).await.unwrap();
    let (side, status, email, google_sub, role): (String, String, String, Option<String>, String) =
        sqlx::query_as(
            "select u.side, u.status, u.email::text, u.google_sub, r.builtin_key \
             from app.users u \
             join app.studio_memberships m on m.user_id = u.id \
             join app.roles r on r.id = m.role_id",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(side, "studio");
    assert_eq!(
        status, "invited",
        "they become active when they sign in with Google"
    );
    assert_eq!(email, "asha@xperie.nz", "stored normalised");
    assert_eq!(google_sub, None, "Google sign-in binds it later");
    assert_eq!(role, "admin");

    let (identifier, expires, accepted, revoked): InvitationRow = sqlx::query_as(
        "select identifier, expires_at, accepted_at, revoked_at from app.invitations",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(identifier, "asha@xperie.nz");
    assert_eq!(expires, t0() + Duration::days(7));
    assert!(accepted.is_none() && revoked.is_none());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_different_email_never_creates_a_second_admin(pool: PgPool) {
    run(&pool, &opts("asha@xperie.nz"), t0()).await.unwrap();
    let again = run(&pool, &opts("someone.else@xperie.nz"), t0())
        .await
        .unwrap();
    assert_eq!(again, Outcome::AlreadyBootstrapped);
    assert_eq!(count(&pool, "select count(*) from app.users").await, 1);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_expired_first_admin_invitation_is_refreshed(pool: PgPool) {
    run(&pool, &opts("asha@xperie.nz"), t0()).await.unwrap();
    let later = t0() + Duration::days(8);
    let outcome = run(&pool, &opts("asha@xperie.nz"), later).await.unwrap();
    assert_eq!(outcome, Outcome::InvitationRefreshed);

    let live: i64 = sqlx::query_scalar(
        "select count(*) from app.invitations \
         where accepted_at is null and revoked_at is null and expires_at > $1",
    )
    .bind(later)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(live, 1, "exactly one live invitation");
    assert_eq!(count(&pool, "select count(*) from app.users").await, 1);

    // A live invitation is left alone.
    let again = run(&pool, &opts("asha@xperie.nz"), later + Duration::hours(1))
        .await
        .unwrap();
    assert_eq!(again, Outcome::AlreadyBootstrapped);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_email_outside_the_workspace_domain_is_refused(pool: PgPool) {
    let err = run(&pool, &opts("asha@gmail.com"), t0()).await.unwrap_err();
    assert!(
        matches!(err, BootstrapError::NotInWorkspaceDomain),
        "{err:?}"
    );
    assert_eq!(
        count(&pool, "select count(*) from app.studios").await,
        0,
        "a refused run changes nothing"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn any_of_several_workspace_domains_is_accepted(pool: PgPool) {
    // xperie.nz is a brand of xplorazzi.com: staff come from both.
    let mut o = opts("founder@xplorazzi.com");
    o.workspace_domain = Some("xperie.nz, xplorazzi.com");
    assert!(matches!(
        run(&pool, &o, t0()).await.unwrap(),
        Outcome::Created { .. }
    ));
    let mut other = opts("mole@gmail.com");
    other.workspace_domain = Some("xperie.nz, xplorazzi.com");
    // The studio exists now, so use a fresh database for the refusal.
    let err = run(&pool, &other, t0()).await;
    assert!(
        matches!(err, Err(BootstrapError::NotInWorkspaceDomain)),
        "{err:?}"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_malformed_email_is_refused(pool: PgPool) {
    for bad in ["", "not-an-email", "a b@xperie.nz", "98765 43210"] {
        let err = run(&pool, &opts(bad), t0()).await.unwrap_err();
        assert!(
            matches!(err, BootstrapError::InvalidEmail),
            "{bad:?}: {err:?}"
        );
    }
    assert_eq!(count(&pool, "select count(*) from app.studios").await, 0);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn running_without_a_workspace_domain_accepts_any_valid_email(pool: PgPool) {
    let mut o = opts("founder@example.com");
    o.workspace_domain = None;
    assert!(matches!(
        run(&pool, &o, t0()).await.unwrap(),
        Outcome::Created { .. }
    ));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn two_studios_are_refused_because_this_release_serves_exactly_one(pool: PgPool) {
    sqlx::query("insert into app.studios (name) values ('A'), ('B')")
        .execute(&pool)
        .await
        .unwrap();
    let err = run(&pool, &opts("asha@xperie.nz"), t0()).await.unwrap_err();
    assert!(matches!(err, BootstrapError::MultipleStudios), "{err:?}");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn concurrent_runs_create_exactly_one_studio_and_admin(pool: PgPool) {
    let o = opts("asha@xperie.nz");
    let (a, b) = tokio::join!(run(&pool, &o, t0()), run(&pool, &o, t0()));
    let outcomes = [a.unwrap(), b.unwrap()];
    assert_eq!(
        outcomes
            .iter()
            .filter(|o| matches!(o, Outcome::Created { .. }))
            .count(),
        1,
        "{outcomes:?}"
    );
    assert_eq!(count(&pool, "select count(*) from app.studios").await, 1);
    assert_eq!(count(&pool, "select count(*) from app.users").await, 1);
}
