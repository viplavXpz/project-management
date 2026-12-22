//! `POST /api/test/ux-world` (Task V1 of the UI redesign): the stacked world the shell, walk and
//! dialog browser specs start from. Every person signs in through `/api/test/sign-in-as`, and
//! the pages the counts are read from have the rows the specs expect.
//!
//! `cargo test -p api --features test-endpoints --test it ux_world`

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{LazyLock, Mutex};
use std::time::Duration;

use api::sales_jobs::{BoxFuture, Handler, JobError, run_once};
use axum::http::{Method, StatusCode, header};
use db::sales::jobs::JobCtx;
use db::sales::with_system;
use domain::clock::Clock;
use domain::ids::StudioId;
use serde_json::{Value, json};
use sqlx::PgPool;
use tokio::sync::Notify;
use uuid::Uuid;

use crate::common::*;

async fn owner_url(pool: &PgPool) -> String {
    let name: String = sqlx::query_scalar("select current_database()::text")
        .fetch_one(pool)
        .await
        .unwrap();
    let _ = dotenvy::dotenv();
    let base = std::env::var("MIGRATOR_DATABASE_URL")
        .or_else(|_| std::env::var("DATABASE_URL"))
        .expect("DATABASE_URL for the test cluster");
    let mut url = url::Url::parse(&base).unwrap();
    url.set_path(&name);
    url.to_string()
}

/// A session for `email`, the way the browser specs get one.
async fn sign_in(h: &Harness, email: &str) -> String {
    let res = h
        .call(
            Method::POST,
            "/api/test/sign-in-as",
            None,
            Some(json!({ "email": email })),
        )
        .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT, "sign-in-as {email}");
    let cookie = res
        .headers()
        .get(header::SET_COOKIE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .to_string();
    cookie
        .split(';')
        .next()
        .and_then(|kv| kv.split_once('='))
        .map(|(_, v)| v.to_string())
        .expect("a session cookie")
}

async fn get(h: &Harness, session: &str, uri: &str) -> Value {
    let res = h.call(Method::GET, uri, Some(session), None).await;
    let status = res.status();
    let body = body_json(res).await;
    assert_eq!(status, StatusCode::OK, "{uri}: {body}");
    body
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn ux_world_builds_every_person_and_the_rows_the_counts_read(pool: PgPool) {
    let url = owner_url(&pool).await;
    let h = harness_with(pool, |c| c.migrator_database_url = url).await;
    let res = h.call(Method::POST, "/api/test/ux-world", None, None).await;
    let status = res.status();
    let w = body_json(res).await;
    assert_eq!(status, StatusCode::OK, "{w}");

    // Every person, with the role the account button names, signs in.
    let roles = [
        ("admin", "Admin"),
        ("admin_takes_leads", "Admin"),
        ("lead_artist", "Lead Artist"),
        ("artist", "Artist"),
        ("freelancer", "Freelancer"),
        ("client", "Client lead"),
        ("sales_lead", "Sales manager"),
        ("rep", "Sales rep"),
    ];
    for (key, role) in roles {
        let p = &w["people"][key];
        assert!(p["id"].is_string(), "{key}: {p}");
        assert_eq!(p["role"], role, "{key}");
        let email = p["email"].as_str().unwrap();
        let session = sign_in(&h, email).await;
        let me = get(&h, &session, "/api/me").await;
        assert_eq!(me["user_id"], p["id"], "{key}");
        assert_eq!(me["display_name"], p["name"], "{key}");
    }

    // The staff Artist holds the built-in Artist role; the Admin who takes leads takes them.
    let artist_role: String = sqlx::query_scalar(
        "select r.builtin_key from app.studio_memberships m join app.roles r on r.id = m.role_id \
         where m.user_id = $1::text::uuid",
    )
    .bind(w["people"]["artist"]["id"].as_str().unwrap())
    .fetch_one(&h.db.admin)
    .await
    .unwrap();
    assert_eq!(artist_role, "artist");
    let takes: i64 = sqlx::query_scalar(
        "select count(*) from app.sales_takes_leads where user_id = $1::text::uuid",
    )
    .bind(w["people"]["admin_takes_leads"]["id"].as_str().unwrap())
    .fetch_one(&h.db.admin)
    .await
    .unwrap();
    assert_eq!(takes, 1);

    // Home has things that need the Admin; the Freelancer and the staff Artist have work.
    let admin = sign_in(&h, w["people"]["admin"]["email"].as_str().unwrap()).await;
    let home = get(&h, &admin, "/api/home/studio").await;
    assert!(!home["needs_you"].as_array().unwrap().is_empty(), "{home}");
    for key in ["freelancer", "artist"] {
        let s = sign_in(&h, w["people"][key]["email"].as_str().unwrap()).await;
        let work = get(&h, &s, "/api/me/work").await;
        let items: usize = work["groups"]
            .as_array()
            .unwrap()
            .iter()
            .map(|g| g["items"].as_array().map_or(0, Vec::len))
            .sum();
        assert!(items > 0, "{key}: {work}");
    }

    // Rep A: two called today, two threads waiting.
    let rep = sign_in(&h, w["people"]["rep"]["email"].as_str().unwrap()).await;
    let today = get(&h, &rep, "/api/sales/today").await;
    assert_eq!(today["called_today"], 2, "{}", today["called_today"]);
    assert!(today["target"].as_u64().unwrap() > 2);
    // Their outcomes are saved: no wrap-up holds the rep on a person's page.
    let waiting = get(&h, &rep, "/api/sales/calls/pending-wrap-up").await;
    assert_eq!(waiting.as_array().unwrap().len(), 0, "{waiting}");
    let inbox = get(&h, &rep, "/api/sales/inbox/count").await;
    assert_eq!(inbox["count"], 2, "{inbox}");
    assert_eq!(w["sales"]["inbox_waiting"].as_array().unwrap().len(), 2);

    // The sales lead: two parked leads, and the import opens.
    let lead = sign_in(&h, w["people"]["sales_lead"]["email"].as_str().unwrap()).await;
    let parked = get(&h, &lead, "/api/sales/parked").await;
    assert_eq!(parked["items"].as_array().unwrap().len(), 2, "{parked}");
    let import = w["detail"]["sales_import"].as_str().unwrap();
    get(&h, &lead, &format!("/api/sales/imports/{import}")).await;

    // The client has a date change to answer; the review room has the client's comments.
    assert!(
        w["detail"]["client_date_answer"]["change_id"].is_string(),
        "{w}"
    );
    let comments: i64 =
        sqlx::query_scalar("select count(*) from app.comments where version_id = $1::text::uuid")
            .bind(w["detail"]["review_room"]["version_id"].as_str().unwrap())
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    assert!(comments > 0);
    for key in [
        "project",
        "sales_person",
        "sales_company",
        "role",
        "studio_person",
    ] {
        assert!(w["detail"][key].is_string(), "{key}: {}", w["detail"]);
    }

    h.db.assert_invariants_always().await;
}

// The world and background work. In the browser suite `POST /api/test/ux-world` answered 500
// now and then: a sales job (the top-up giving companies to reps, writing their timeline) ran
// while the world's wipe or its fixtures did, and Postgres ended one side of the deadlock
// (SQLSTATE 40P01). Each sales job now runs while no seed does (test builds only), the world
// holds that gate through all its fixtures, and a wipe that still meets a deadlock runs once
// more.

/// The job below has taken its first lock and waits to be let go.
static PARKED: LazyLock<Notify> = LazyLock::new(Notify::new);
static GO_ON: LazyLock<Notify> = LazyLock::new(Notify::new);
/// How the job below ended.
static MID_WRITE: Mutex<Option<Result<(), String>>> = Mutex::new(None);
/// Whether the world was finished (its import, the last thing it makes) when the job started.
static WORLD_DONE_AT_START: Mutex<Option<i64>> = Mutex::new(None);

/// A job mid-write, the way the top-up holds its tables: `app.users` first, then (once let go)
/// `app.studios`, in one transaction. The wipe locks `app.studios` before `app.users`, so the
/// two would wait for each other.
fn mid_write(state: api::AppState, ctx: JobCtx) -> BoxFuture<Result<(), JobError>> {
    Box::pin(async move {
        let done = with_system(&state.db, ctx.studio, async |c| {
            sqlx::query("select 1 from app.users limit 1")
                .fetch_optional(&mut *c)
                .await?;
            PARKED.notify_one();
            GO_ON.notified().await;
            sqlx::query("select 1 from app.studios limit 1")
                .fetch_optional(&mut *c)
                .await?;
            Ok::<_, sqlx::Error>(())
        })
        .await
        .map_err(|e| e.to_string());
        *MID_WRITE.lock().unwrap() = Some(done.clone());
        done.map_err(JobError::Retry)
    })
}

fn looks_at_the_world(state: api::AppState, ctx: JobCtx) -> BoxFuture<Result<(), JobError>> {
    Box::pin(async move {
        let imports: i64 = with_system(&state.db, ctx.studio, async |c| {
            sqlx::query_scalar(
                "select count(*) from app.sales_import_jobs where file_name = 'trade-fair-leads.csv'",
            )
            .fetch_one(&mut *c)
            .await
        })
        .await
        .map_err(|e: sqlx::Error| JobError::Retry(e.to_string()))?;
        *WORLD_DONE_AT_START.lock().unwrap() = Some(imports);
        Ok(())
    })
}

async fn enqueue_job(h: &Harness, studio: StudioId, kind: &str) {
    with_system(&h.state.db, studio, async |c| {
        db::sales::jobs::enqueue(c, studio, kind, &json!({}), kind, h.clock.now()).await
    })
    .await
    .unwrap();
}

/// Backends of this database whose wipe waits for a lock in Postgres.
async fn wipes_waiting_in_postgres(h: &Harness) -> i64 {
    sqlx::query_scalar(
        "select count(*) from pg_stat_activity where datname = current_database() \
         and wait_event_type = 'Lock' and ltrim(query) like 'truncate app.studios%'",
    )
    .fetch_one(&h.db.admin)
    .await
    .unwrap()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_world_waits_for_a_sales_job_mid_write_instead_of_deadlocking_with_it(pool: PgPool) {
    let url = owner_url(&pool).await;
    let h = harness_with(pool, |c| c.migrator_database_url = url).await;
    enqueue_job(&h, h.studio.id, "test.uxw_mid_write").await;
    let state = h.state.clone();
    let ran = tokio::spawn(async move {
        let handlers = [("test.uxw_mid_write", mid_write as Handler)];
        run_once(&state, &handlers, 1).await
    });
    tokio::time::timeout(Duration::from_secs(60), PARKED.notified())
        .await
        .expect("the job started");

    let finished = AtomicBool::new(false);
    let (res, ()) = tokio::join!(
        async {
            let res = h.call(Method::POST, "/api/test/ux-world", None, None).await;
            finished.store(true, Ordering::SeqCst);
            res
        },
        async {
            // Time for the world's wipe to start (the tests beside this one build worlds too,
            // and the gate is the process's): a wipe waiting beside the job shows in Postgres;
            // one waiting for it in the API never does.
            let until = std::time::Instant::now() + Duration::from_secs(6);
            let mut beside = 0;
            while beside == 0 && std::time::Instant::now() < until {
                tokio::time::sleep(Duration::from_millis(50)).await;
                beside = wipes_waiting_in_postgres(&h).await;
            }
            let waited = !finished.load(Ordering::SeqCst);
            GO_ON.notify_one();
            assert_eq!(
                beside, 0,
                "the wipe waits in the API until the job ends, never in Postgres beside it"
            );
            assert!(waited, "the world waits for the job");
        }
    );
    assert_eq!(ran.await.unwrap(), 1);
    assert_eq!(
        MID_WRITE.lock().unwrap().take(),
        Some(Ok(())),
        "the job ends as it began"
    );
    let status = res.status();
    let w = body_json(res).await;
    assert_eq!(status, StatusCode::OK, "{w}");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn no_sales_job_starts_while_the_world_is_being_built(pool: PgPool) {
    let url = owner_url(&pool).await;
    let h = harness_with(pool, |c| c.migrator_database_url = url).await;
    let old = h.studio.id.as_uuid();
    let (res, ran) = tokio::join!(
        h.call(Method::POST, "/api/test/ux-world", None, None),
        async {
            // The wipe is done and the seed has made its studio: the world's fixtures follow.
            let studio = loop {
                let new: Option<Uuid> =
                    sqlx::query_scalar("select id from app.studios where id <> $1 limit 1")
                        .bind(old)
                        .fetch_optional(&h.db.admin)
                        .await
                        .unwrap();
                if let Some(id) = new {
                    break StudioId(id);
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            };
            enqueue_job(&h, studio, "test.uxw_looks").await;
            let imports: i64 = sqlx::query_scalar(
                "select count(*) from app.sales_import_jobs where file_name = 'trade-fair-leads.csv'",
            )
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
            assert_eq!(
                imports, 0,
                "the job waits while the world is still being built"
            );
            let handlers = [("test.uxw_looks", looks_at_the_world as Handler)];
            run_once(&h.state, &handlers, 1).await
        }
    );
    let status = res.status();
    let w = body_json(res).await;
    assert_eq!(status, StatusCode::OK, "{w}");
    assert_eq!(ran, 1);
    assert_eq!(
        WORLD_DONE_AT_START.lock().unwrap().take(),
        Some(1),
        "the job started once the world was whole"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_wipe_that_meets_a_deadlock_runs_once_more(pool: PgPool) {
    let url = owner_url(&pool).await;
    let h = harness_with(pool, |c| c.migrator_database_url = url).await;
    // Something the gate does not hold back (here a plain transaction) holds `app.users`.
    let mut tx = h.db.admin.begin().await.unwrap();
    sqlx::query("select 1 from app.users limit 1")
        .fetch_optional(&mut *tx)
        .await
        .unwrap();
    let (res, waited) = tokio::join!(
        h.call(Method::POST, "/api/test/ux-world", None, None),
        async {
            while wipes_waiting_in_postgres(&h).await == 0 {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            // Now it asks for `app.studios`, which the waiting wipe holds: Postgres ends the
            // wipe (it waited first), and this goes on.
            let start = std::time::Instant::now();
            sqlx::query("select 1 from app.studios limit 1")
                .fetch_optional(&mut *tx)
                .await
                .unwrap();
            let waited = start.elapsed();
            tx.commit().await.unwrap();
            waited
        }
    );
    assert!(
        waited >= Duration::from_millis(500),
        "the two waited for each other until Postgres ended the wipe ({waited:?})"
    );
    let status = res.status();
    let w = body_json(res).await;
    assert_eq!(status, StatusCode::OK, "the wipe ran once more: {w}");
}
