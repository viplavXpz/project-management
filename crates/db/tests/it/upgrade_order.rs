//! FX8 (DATA): the schema a production database ends up with after upgrading through the
//! releases in MAIN'S REAL HISTORY ORDER equals the schema of a database made fresh from all
//! migrations. Main merged several migrations out of numeric order (0018 before 0016, 0024-25
//! before 0022-23, 0030 before 0028-29); a deploy applied each release's new files in version
//! order, so a migration that quietly depends on a higher-numbered one, or leaves a different
//! shape behind when run late, shows up here as a `pg_dump -s` difference.
//!
//! Needs `pg_dump` of the server's major version: from `PG_DUMP` or the PATH. Without it the
//! test is skipped locally and FAILS when `CI` is set (so CI cannot silently stop checking).

use sqlx::migrate::{Migration, Migrator};
use sqlx::{Connection, PgConnection};
use std::borrow::Cow;
use std::process::Command;

/// The releases of main (`git log --first-parent --diff-filter=A -- crates/db/migrations` up
/// to 8f5f6a6), as the migrations each one added. Everything newer is applied one file at a
/// time in numeric order (a release adds its files above the previous maximum).
const MAIN_RELEASES: &[&[i64]] = &[
    &[1, 2],
    &[3],
    &[4],
    &[5],
    &[6],
    &[7],
    &[8],
    &[9],
    &[10],
    &[11, 12, 13, 14, 15, 18],
    &[16, 17, 19, 20],
    &[21],
    &[24, 25],
    &[22, 23],
    &[26, 27],
    &[30],
    &[28, 29],
    &[31],
    &[
        32, 33, 34, 35, 36, 37, 38, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49, 50,
    ],
    // The AI helper reached main before the sales CRM: production runs 0080-0085 first, then the
    // sales migrations 0051-0066, below them in number.
    &[80, 81, 82, 83, 84, 85],
    &[
        51, 52, 53, 54, 55, 56, 57, 58, 59, 60, 61, 62, 63, 64, 65, 66, 67,
    ],
    // Artists see who is busy elsewhere; feedback still reaches the uploading artist (released
    // 10 Dec 2026, before the sales follow-ups).
    &[86, 87],
    // The sales follow-ups (retry and reshuffle, a closer after the meeting): written as 0086 on
    // their branch, renumbered when main took 0086 and 0087 first.
    &[88],
    // One role per person, Takes leads, Lead Artist (sales redesign, 10 Dec 2026).
    &[89],
    // Statuses: an editable shown code beside the key, removing a status (sales redesign Part 2).
    &[90],
    // The UI redesign: Find's search indexes, "New lead" for the first status (11 Dec 2026).
    &[91],
    // The sales tables: saved views, the last view used, bulk edits for Undo (13 Dec 2026).
    &[92],
    // The CRM feedback of 14 Dec (call keys, next action, follow-up template, entry edits),
    // released together on 15 Dec 2026.
    &[93, 94, 95, 96],
    // One company record (expand), the UI/UX review fixes, the 15 Dec requests and the lead page,
    // released together on 17 Dec 2026 (df97f8d).
    &[
        97, 98, 99, 100, 101, 102, 103, 104, 105, 106, 107, 108, 109, 110, 111, 112,
    ],
    // Not released yet (0113, the one-company clean-up: a contract release): the test applies
    // every migration newer than the last release above in number order, as the next deploy will.
];

fn url_with_db(base: &str, db: &str) -> String {
    let (head, _) = base.rsplit_once('/').expect("a database URL");
    format!("{head}/{db}")
}

fn pg_dump() -> Option<String> {
    let exe = std::env::var("PG_DUMP").unwrap_or_else(|_| "pg_dump".into());
    Command::new(&exe)
        .arg("--version")
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|_| exe)
}

fn dump(exe: &str, url: &str) -> String {
    let out = Command::new(exe)
        .args(["-s", "--no-comments", url])
        .output()
        .expect("pg_dump runs");
    assert!(
        out.status.success(),
        "pg_dump failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        // pg_dump 17.6+ writes a random `\restrict` token per run.
        .filter(|l| !l.starts_with("\\restrict") && !l.starts_with("\\unrestrict"))
        .collect::<Vec<_>>()
        .join("\n")
}

async fn migrate_subset(url: &str, versions: &[i64]) {
    let all = db::MIGRATOR.iter().collect::<Vec<_>>();
    let subset: Vec<Migration> = all
        .into_iter()
        .filter(|m| versions.contains(&m.version))
        .cloned()
        .collect();
    assert_eq!(
        subset.len(),
        versions.len(),
        "unknown migration in {versions:?}"
    );
    let migrator = Migrator {
        migrations: Cow::Owned(subset),
        ignore_missing: true,
        locking: true,
        no_tx: false,
    };
    let mut conn = PgConnection::connect(url).await.unwrap();
    migrator.run(&mut conn).await.unwrap();
}

#[tokio::test]
async fn main_history_order_upgrade_equals_fresh_schema() {
    let Some(exe) = pg_dump() else {
        assert!(
            std::env::var_os("CI").is_none(),
            "pg_dump is required in CI (set PG_DUMP to the server's major version)"
        );
        eprintln!("skipped: no pg_dump on the PATH (set PG_DUMP)");
        return;
    };
    let _ = dotenvy::dotenv();
    let base = std::env::var("MIGRATOR_DATABASE_URL")
        .or_else(|_| std::env::var("DATABASE_URL"))
        .expect("MIGRATOR_DATABASE_URL");
    let tag = uuid::Uuid::now_v7().simple().to_string();
    let fresh_db = format!("xp_order_fresh_{tag}");
    let upgraded_db = format!("xp_order_up_{tag}");
    let mut admin = PgConnection::connect(&base).await.unwrap();
    for name in [&fresh_db, &upgraded_db] {
        // From template0: the test cluster's template1 is migrated already (scripts/test-db.ps1),
        // and a copy of it would leave both databases fully migrated before the test begins.
        sqlx::query(&format!("create database \"{name}\" template template0"))
            .execute(&mut admin)
            .await
            .unwrap();
    }
    let fresh_url = url_with_db(&base, &fresh_db);
    let up_url = url_with_db(&base, &upgraded_db);

    let run = async {
        let mut conn = PgConnection::connect(&fresh_url).await.unwrap();
        db::MIGRATOR.run(&mut conn).await.unwrap();
        drop(conn);

        let mut applied: Vec<i64> = Vec::new();
        for release in MAIN_RELEASES {
            migrate_subset(&up_url, release).await;
            applied.extend_from_slice(release);
        }
        let newest = applied.iter().copied().max().unwrap();
        for m in db::MIGRATOR.iter().filter(|m| m.version > newest) {
            migrate_subset(&up_url, &[m.version]).await;
        }
        (dump(&exe, &fresh_url), dump(&exe, &up_url))
    };
    let (fresh, upgraded) = run.await;

    for name in [&fresh_db, &upgraded_db] {
        let _ = sqlx::query(&format!("drop database \"{name}\" with (force)"))
            .execute(&mut admin)
            .await;
    }
    if fresh != upgraded {
        let a: Vec<&str> = fresh.lines().collect();
        let b: Vec<&str> = upgraded.lines().collect();
        let first = a
            .iter()
            .zip(&b)
            .position(|(x, y)| x != y)
            .unwrap_or(a.len().min(b.len()));
        panic!(
            "schema after the main-history upgrade differs from a fresh database; first difference at line {first}:\n fresh:    {:?}\n upgraded: {:?}",
            a.get(first),
            b.get(first)
        );
    }
}
