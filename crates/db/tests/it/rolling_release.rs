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

/// A function that several unreleased migrations define (0048 to 0050) keeps every earlier line in
/// each later body: a later file written from an older version would silently take a change back.
/// A line that is meant to go goes from the earlier file too (they are not released).
#[test]
fn a_later_migration_keeps_the_lines_of_an_earlier_one() {
    let files = [
        include_str!("../../migrations/0048_hand_over.sql"),
        include_str!("../../migrations/0049_qc.sql"),
        include_str!("../../migrations/0050_sharing.sql"),
    ];
    let mut latest = std::collections::BTreeMap::<String, Vec<String>>::new();
    let mut compared = 0;
    for file in files {
        let file = file.replace('\r', "");
        for part in file.split("function app.").skip(1) {
            // A definition: its body follows the name before any `;`.
            let Some((head, rest)) = part.split_once("as $$\n") else {
                continue;
            };
            if head.contains(';') {
                continue;
            }
            let name = head.split('(').next().unwrap_or_default().to_string();
            let body = rest.split("\n$$;").next().unwrap_or_default();
            let lines: Vec<String> = body
                .lines()
                .map(|l| l.trim().to_string())
                .filter(|l| !l.is_empty() && !l.starts_with("--"))
                .collect();
            if let Some(before) = latest.get(&name) {
                compared += 1;
                // Counted, so a line that is there twice stays twice. The comma or bracket that
                // closes a list may move.
                let key = |l: &str| l.trim_end_matches([',', ')']).to_string();
                let mut now: Vec<String> = lines.iter().map(|l| key(l)).collect();
                for line in before {
                    let at = now.iter().position(|l| *l == key(line));
                    let at = at.unwrap_or_else(|| panic!("app.{name} lost: {line}"));
                    now.swap_remove(at);
                }
            }
            latest.insert(name, lines);
        }
    }
    // notify_audit_actions, notify_forget_core, guest_has_review_work (twice), live_query.
    assert!(compared >= 5, "{compared} compared");
}
