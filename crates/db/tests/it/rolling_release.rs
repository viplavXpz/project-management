//! FIN-B (0036, rolling release): migrations run before the new API replaces the old one, so for
//! a while the PREVIOUS release's queries run against the NEW schema. Its two session calls (the
//! shapes in `8f5f6a6:crates/db/src/sessions.rs`) must keep working after 0036 added a column and
//! a parameter: seven arguments to `auth_create_session`, six named columns from
//! `auth_find_session`.

use chrono::{DateTime, Duration, TimeZone, Utc};
use db::roles::seed_builtin_roles;
use db::testing::TestDb;
use sqlx::PgPool;
use uuid::Uuid;

type OldSessionTuple = (Uuid, Uuid, Uuid, Option<Uuid>, DateTime<Utc>, DateTime<Utc>);

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_previous_release_still_creates_and_finds_sessions(pool: PgPool) {
    let db = TestDb::new(pool).await.unwrap();
    let s = db.studio("Xperienz").await.unwrap();
    let mut conn = db.admin.acquire().await.unwrap();
    let roles = seed_builtin_roles(&mut conn, s.id).await.unwrap();
    drop(conn);
    let lead = s.staff("Lena", "lena@xperie.nz", roles.lead).await.unwrap();
    let now = Utc.with_ymd_and_hms(2026, 12, 2, 6, 0, 0).unwrap();
    let hash = vec![7u8; 32];

    // The old release's call, verbatim: seven arguments, as xp_app.
    let id: Uuid = sqlx::query_scalar("select app.auth_create_session($1, $2, $3, $4, $5, $6, $7)")
        .bind(s.id.as_uuid())
        .bind(lead.as_uuid())
        .bind(&hash)
        .bind(now)
        .bind(now + Duration::days(30))
        .bind(Some("old-release"))
        .bind(None::<Uuid>)
        .fetch_one(&db.app)
        .await
        .expect("seven-argument create");

    // And its lookup: six named columns, read into a six-field tuple.
    let row: Option<OldSessionTuple> = sqlx::query_as(
        "select session_id, studio_id, user_id, preview_target_id, expires_at, last_seen_at \
         from app.auth_find_session($1, $2)",
    )
    .bind(&hash)
    .bind(now)
    .fetch_optional(&db.app)
    .await
    .expect("six-column find");
    let row = row.expect("the session is found");
    assert_eq!(
        (row.0, row.1, row.2, row.3),
        (id, s.id.as_uuid(), lead.as_uuid(), None)
    );
}
