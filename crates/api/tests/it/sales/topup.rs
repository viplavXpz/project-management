//! Sales CRM API tests, owned by lane B: sharing out fresh leads (task B3).

use axum::http::{Method, StatusCode};
use db::sales::day::topup::{SHARED_OUT, top_up};
use db::sales::testing::{self as fx, SalesWorld};
use domain::clock::Clock;
use domain::ids::UserId;
use serde_json::json;
use sqlx::PgPool;

use super::retry::{ist, send, set_retries, world};
use super::today::{names, person_with};
use crate::common::*;

/// Set a rep's `day.rep` setting directly.
pub async fn set_day(h: &Harness, w: &SalesWorld, rep: UserId, day: serde_json::Value) {
    sqlx::query(
        "insert into app.sales_rep_settings (studio_id, user_id, key, value) values ($1, $2, 'day.rep', $3) \
         on conflict (user_id, key) do update set value = excluded.value",
    )
    .bind(w.studio.as_uuid())
    .bind(rep.as_uuid())
    .bind(day)
    .execute(&h.db.admin)
    .await
    .unwrap();
}

/// `n` unassigned fresh people with a main phone, on `list`, lead dates in order.
async fn pool(
    h: &Harness,
    w: &SalesWorld,
    n: usize,
    prefix: &str,
    list: domain::sales::ids::SalesListId,
) {
    let mut c = h.db.admin.acquire().await.unwrap();
    for i in 0..n {
        let p = fx::person_alone(
            &mut c,
            w.studio,
            None,
            &format!("{prefix} {i:02}"),
            "UNKNOWN",
            Some(&format!("+9198765{:05}", i)),
        )
        .await
        .unwrap();
        sqlx::query("update app.sales_people set list_id = $2, lead_date = date '2026-11-01' + $3 where id = $1")
            .bind(p.as_uuid())
            .bind(list.as_uuid())
            .bind(i32::try_from(i).unwrap())
            .execute(&mut *c)
            .await
            .unwrap();
    }
}

async fn owned(h: &Harness, rep: UserId) -> i64 {
    sqlx::query_scalar("select count(*) from app.sales_people where owner_id = $1")
        .bind(rep.as_uuid())
        .fetch_one(&h.db.admin)
        .await
        .unwrap()
}

/// Run every due sales job (recurring ones ensured first) until none is left.
pub async fn run_jobs(h: &Harness) {
    api::sales_jobs::ensure_periodic(&h.state, &api::sales_jobs::periodic(), h.clock.now())
        .await
        .unwrap();
    while api::sales_jobs::run_once(&h.state, &api::sales_jobs::handlers(), 4).await > 0 {}
}

const TUE: (i32, u32, u32) = (2026, 12, 8);

async fn small_targets(h: &Harness, w: &SalesWorld) {
    for rep in [w.rep_a, w.rep_b] {
        set_day(h, w, rep, json!({ "target": 3 })).await;
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_morning_job_fills_each_rep_to_target(pool_: PgPool) {
    let h = harness(pool_).await;
    let w = world(&h).await;
    small_targets(&h, &w).await;
    pool(&h, &w, 10, "Lead", w.list_cold).await;
    pool(&h, &w, 2, "Hot", w.list_hot).await;
    person_with(
        &h,
        &w,
        Some(w.rep_a),
        "Due",
        "CB",
        "follow_up_on = '2026-12-07'",
    )
    .await;

    // Before 06:00 in India nothing happens.
    h.clock.set(ist(TUE, 5, 50));
    run_jobs(&h).await;
    assert_eq!((owned(&h, w.rep_a).await, owned(&h, w.rep_b).await), (1, 0));

    h.clock.set(ist(TUE, 6, 5));
    run_jobs(&h).await;
    assert_eq!(owned(&h, w.rep_a).await, 3, "1 due + 2 fresh");
    assert_eq!(owned(&h, w.rep_b).await, 3);
    assert_eq!(owned(&h, w.lead).await, 0, "the sales manager gets none");
    // The hot list went first.
    let hot_owned: i64 = sqlx::query_scalar(
        "select count(*) from app.sales_people where name like 'Hot%' and owner_id is not null",
    )
    .fetch_one(&h.db.admin)
    .await
    .unwrap();
    assert_eq!(hot_owned, 2);
    let summaries: Vec<String> = sqlx::query_scalar(
        "select summary from app.sales_timeline where kind = 'owner' order by at",
    )
    .fetch_all(&h.db.admin)
    .await
    .unwrap();
    assert_eq!(summaries.len(), 5);
    assert!(summaries.iter().all(|s| s == SHARED_OUT), "{summaries:?}");
    let (_, body) = send(&h, Method::GET, "/api/sales/today", w.rep_b, None).await;
    assert_eq!(super::today::totals(&body), [0, 0, 0, 0, 3]);
    let given: i32 = sqlx::query_scalar(
        "select given from app.sales_topups where rep_id = $1 and day = '2026-12-08'",
    )
    .bind(w.rep_a.as_uuid())
    .fetch_one(&h.db.admin)
    .await
    .unwrap();
    assert_eq!(given, 2);
}

/// Design §8.6, fix S3: the lead a missed call from an unknown number makes waits in the Inbox for
/// a rep to claim it; the top-up never hands it out (Wave 2 ruling P18).
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_unknown_caller_is_never_shared_out(pool_: PgPool) {
    let h = harness(pool_).await;
    let w = world(&h).await;
    small_targets(&h, &w).await;
    let mut c = h.db.admin.acquire().await.unwrap();
    let caller = db::sales::calling::inbound::unknown_caller(
        &mut c,
        w.studio,
        "+919812300001",
        Some("IN"),
        Some("Asia/Kolkata"),
        h.clock.now(),
    )
    .await
    .unwrap();
    drop(c);
    pool(&h, &w, 2, "Lead", w.list_cold).await;
    h.clock.set(ist(TUE, 6, 5));
    run_jobs(&h).await;
    // The reps want six and get the two ordinary leads; the caller stays unassigned.
    assert_eq!(owned(&h, w.rep_a).await + owned(&h, w.rep_b).await, 2);
    let owner: Option<uuid::Uuid> =
        sqlx::query_scalar("select owner_id from app.sales_people where id = $1")
            .bind(caller.as_uuid())
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    assert_eq!(owner, None);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn running_it_twice_gives_nothing_more(pool_: PgPool) {
    let h = harness(pool_).await;
    let w = world(&h).await;
    small_targets(&h, &w).await;
    pool(&h, &w, 10, "Lead", w.list_cold).await;
    h.clock.set(ist(TUE, 6, 5));
    run_jobs(&h).await;
    assert_eq!((owned(&h, w.rep_a).await, owned(&h, w.rep_b).await), (3, 3));
    // The next period: the morning top-up of the day has run.
    h.clock.set(ist(TUE, 6, 35));
    run_jobs(&h).await;
    assert_eq!((owned(&h, w.rep_a).await, owned(&h, w.rep_b).await), (3, 3));
    // Run directly too: the reps are full.
    let studio = w.studio;
    let now = h.clock.now();
    let given = db::sales::with_system(&h.db.app, studio, async |c| {
        top_up(c, studio, &[w.rep_a, w.rep_b], now, false).await
    })
    .await
    .unwrap();
    assert!(given.iter().all(|g| g.people == 0), "{given:?}");
    assert_eq!((owned(&h, w.rep_a).await, owned(&h, w.rep_b).await), (3, 3));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn two_runs_at_once_never_share_a_lead(pool_: PgPool) {
    let h = harness(pool_).await;
    let w = world(&h).await;
    for rep in [w.rep_a, w.rep_b] {
        set_day(&h, &w, rep, json!({ "target": 9 })).await;
    }
    pool(&h, &w, 12, "Lead", w.list_cold).await;
    // Two companies of three people each, unassigned.
    let mut c = h.db.admin.acquire().await.unwrap();
    for name in ["Alpha", "Beta"] {
        let co = fx::company(&mut c, w.studio, None, name).await.unwrap();
        for i in 0..3 {
            fx::person(
                &mut c,
                co,
                &format!("{name} {i}"),
                "UNKNOWN",
                Some(&format!("+9199000{i}{}", name.len())),
            )
            .await
            .unwrap();
        }
    }
    drop(c);
    let studio = w.studio;
    let now = ist(TUE, 9, 0);
    let reps = [w.rep_a, w.rep_b];
    let run = || async {
        db::sales::with_system(&h.db.app, studio, async |c| {
            top_up(c, studio, &reps, now, false).await
        })
        .await
    };
    let (one, two) = tokio::join!(run(), run());
    // One run may lose a deadlock race and roll back; the other must have worked.
    assert!(one.is_ok() || two.is_ok(), "{one:?} {two:?}");
    let a = owned(&h, w.rep_a).await;
    let b = owned(&h, w.rep_b).await;
    assert!(a <= 9 && b <= 9, "nobody past the target: {a} {b}");
    assert_eq!(a + b, 18, "both filled from 18 leads");
    // No lead changed hands twice.
    let twice: i64 = sqlx::query_scalar(
        "select count(*) from (select person_id from app.sales_timeline where kind = 'owner' \
         group by person_id having count(*) > 1) x",
    )
    .fetch_one(&h.db.admin)
    .await
    .unwrap();
    assert_eq!(twice, 0);
    // People, not companies, are handed out (15 Dec): a company's leads may be with both.
}

/// Hotfix 28 Dec (seen live): two reps' top-ups at the same moment. The first run holds the
/// pool while it chooses; the second used to skip every held row and give its rep nothing. Now it
/// waits for the first, then shares out what is left.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn two_reps_topped_up_at_once_both_get_leads(pool_: PgPool) {
    let h = harness(pool_).await;
    let w = world(&h).await;
    small_targets(&h, &w).await;
    pool(&h, &w, 10, "Lead", w.list_cold).await;
    let studio = w.studio;
    let now = ist(TUE, 9, 0);
    // Rep A's run, left open: it holds the pool.
    let mut first = h.db.app.begin().await.unwrap();
    db::sales::set_local_system(&mut first, studio)
        .await
        .unwrap();
    let given_a = top_up(&mut first, studio, &[w.rep_a], now, false)
        .await
        .unwrap();
    assert_eq!(given_a[0].people, 3, "{given_a:?}");
    // Rep B's run on another connection, meanwhile.
    let app = h.db.app.clone();
    let rep_b = w.rep_b;
    let second = tokio::spawn(async move {
        db::sales::with_system(&app, studio, async |c| {
            top_up(c, studio, &[rep_b], now, false).await
        })
        .await
    });
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert!(!second.is_finished(), "rep B's run waits for rep A's");
    first.commit().await.unwrap();
    let given_b = second.await.unwrap().unwrap();
    assert_eq!(given_b[0].people, 3, "{given_b:?}");
    assert_eq!((owned(&h, w.rep_a).await, owned(&h, w.rep_b).await), (3, 3));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_away_rep_gets_nothing(pool_: PgPool) {
    let h = harness(pool_).await;
    let w = world(&h).await;
    small_targets(&h, &w).await;
    sqlx::query(
        "insert into app.sales_rep_settings (studio_id, user_id, key, value) \
         values ($1, $2, 'day.away', '[{\"from\": \"2026-12-07\", \"to\": \"2026-12-09\"}]')",
    )
    .bind(w.studio.as_uuid())
    .bind(w.rep_a.as_uuid())
    .execute(&h.db.admin)
    .await
    .unwrap();
    pool(&h, &w, 10, "Lead", w.list_cold).await;
    h.clock.set(ist(TUE, 6, 5));
    run_jobs(&h).await;
    assert_eq!((owned(&h, w.rep_a).await, owned(&h, w.rep_b).await), (0, 3));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_non_working_day_gets_nothing(pool_: PgPool) {
    let h = harness(pool_).await;
    let w = world(&h).await;
    small_targets(&h, &w).await;
    set_day(
        &h,
        &w,
        w.rep_b,
        json!({ "target": 3, "working_days": [1, 2, 3, 4, 5, 6] }),
    )
    .await;
    pool(&h, &w, 10, "Lead", w.list_cold).await;
    // Saturday: only rep B works Saturdays.
    h.clock.set(ist((2026, 12, 12), 7, 0));
    run_jobs(&h).await;
    assert_eq!((owned(&h, w.rep_a).await, owned(&h, w.rep_b).await), (0, 3));
    // A holiday: nobody.
    sqlx::query(
        "insert into app.holidays (studio_id, on_date, name) values ($1, '2026-12-14', 'Holiday')",
    )
    .bind(w.studio.as_uuid())
    .execute(&h.db.admin)
    .await
    .unwrap();
    sqlx::query("update app.sales_people set owner_id = null, company_id = null")
        .execute(&h.db.admin)
        .await
        .unwrap();
    h.clock.set(ist((2026, 12, 14), 7, 0));
    run_jobs(&h).await;
    assert_eq!((owned(&h, w.rep_a).await, owned(&h, w.rep_b).await), (0, 0));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_rep_in_another_zone_is_topped_up_at_six_their_time(pool_: PgPool) {
    let h = harness(pool_).await;
    let w = world(&h).await;
    small_targets(&h, &w).await;
    set_day(
        &h,
        &w,
        w.rep_b,
        json!({ "target": 3, "time_zone": "Europe/London" }),
    )
    .await;
    pool(&h, &w, 10, "Lead", w.list_cold).await;
    // 06:05 in India is 00:35 in London.
    h.clock.set(ist(TUE, 6, 5));
    run_jobs(&h).await;
    assert_eq!((owned(&h, w.rep_a).await, owned(&h, w.rep_b).await), (3, 0));
    // 06:05 in London.
    h.clock.set(ist(TUE, 11, 35));
    run_jobs(&h).await;
    assert_eq!(owned(&h, w.rep_b).await, 3);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn on_demand_top_up_is_limited_to_once_in_ten_minutes(pool_: PgPool) {
    let h = harness(pool_).await;
    let w = world(&h).await;
    small_targets(&h, &w).await;
    pool(&h, &w, 10, "Lead", w.list_cold).await;
    // Before the morning top-up: the rep asks.
    h.clock.set(ist(TUE, 5, 0));
    let (status, body) = send(&h, Method::POST, "/api/sales/today/top-up", w.rep_a, None).await;
    assert_eq!(
        (status, body),
        (StatusCode::ACCEPTED, json!({ "queued": true }))
    );
    // Review 13.4: "not now" is a plain answer (200, queued false), not an error the browser logs.
    let not_now = (StatusCode::OK, json!({ "queued": false }));
    let again = send(&h, Method::POST, "/api/sales/today/top-up", w.rep_a, None).await;
    assert_eq!(again, not_now);
    while api::sales_jobs::run_once(&h.state, &api::sales_jobs::handlers(), 4).await > 0 {}
    assert_eq!((owned(&h, w.rep_a).await, owned(&h, w.rep_b).await), (3, 0));

    h.clock.set(ist(TUE, 5, 9));
    let again = send(&h, Method::POST, "/api/sales/today/top-up", w.rep_a, None).await;
    assert_eq!(again, not_now);
    h.clock.set(ist(TUE, 5, 10));
    let (status, _) = send(&h, Method::POST, "/api/sales/today/top-up", w.rep_a, None).await;
    assert_eq!(status, StatusCode::ACCEPTED);
    // Another rep's ask is their own.
    let (status, _) = send(&h, Method::POST, "/api/sales/today/top-up", w.rep_b, None).await;
    assert_eq!(status, StatusCode::ACCEPTED);
    // Not a rep: Admin and an artist; and the sales lead takes no fresh leads.
    for who in [w.admin, w.artist, w.lead] {
        let (status, _) = send(&h, Method::POST, "/api/sales/today/top-up", who, None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_preview_cannot_ask_for_fresh_leads(pool_: PgPool) {
    let h = harness(pool_).await;
    let w = world(&h).await;
    let token = auth::session::SessionToken::generate().unwrap();
    let now = h.clock.now();
    db::sessions::create(
        &h.db.app,
        db::sessions::NewSession {
            studio_id: h.studio.id,
            user_id: w.admin,
            token_hash: &token.hash(),
            now,
            expires_at: now + auth::session::session_ttl(),
            user_agent: None,
            preview_target: Some(w.rep_a),
        },
    )
    .await
    .unwrap();
    let s = token.encode();
    let res = h
        .call(Method::GET, "/api/sales/today", Some(&s), None)
        .await;
    assert_eq!(
        res.status(),
        StatusCode::OK,
        "a preview reads the rep's day"
    );
    let res = h
        .call(Method::POST, "/api/sales/today/top-up", Some(&s), None)
        .await;
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
    assert_eq!(
        body_json(res).await,
        json!({ "error": "preview_read_only" })
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn people_called_today_count_toward_the_target(pool_: PgPool) {
    let h = harness(pool_).await;
    let w = world(&h).await;
    set_day(&h, &w, w.rep_a, json!({ "target": 3 })).await;
    set_day(&h, &w, w.rep_b, json!({ "target": 0 })).await;
    pool(&h, &w, 10, "Lead", w.list_cold).await;
    h.clock.set(ist(TUE, 6, 5));
    run_jobs(&h).await;
    assert_eq!(owned(&h, w.rep_a).await, 3);
    // Rep A calls all three by late morning; none answers, so they leave Today for their retry.
    h.clock.set(ist(TUE, 11, 0));
    let mine: Vec<uuid::Uuid> =
        sqlx::query_scalar("select id from app.sales_people where owner_id = $1")
            .bind(w.rep_a.as_uuid())
            .fetch_all(&h.db.admin)
            .await
            .unwrap();
    for p in &mine {
        let (status, body) = send(
            &h,
            Method::POST,
            &format!("/api/sales/people/{p}/wrap-up"),
            w.rep_a,
            Some(json!({ "source": "phone", "connected": false })),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
    }
    let (_, today) = send(&h, Method::GET, "/api/sales/today", w.rep_a, None).await;
    assert_eq!(super::today::totals(&today), [0, 0, 0, 0, 0]);
    assert_eq!(today["called_today"], 3);
    // Opening Today with an empty list asks for more: three people were called today, so the
    // target is met and nobody more is given.
    let (status, _) = send(&h, Method::POST, "/api/sales/today/top-up", w.rep_a, None).await;
    assert_eq!(status, StatusCode::ACCEPTED);
    run_jobs(&h).await;
    assert_eq!(owned(&h, w.rep_a).await, 3);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn outcomes_logged_without_a_call_count_toward_the_target(pool_: PgPool) {
    let h = harness(pool_).await;
    let w = world(&h).await;
    set_day(&h, &w, w.rep_a, json!({ "target": 3 })).await;
    set_day(&h, &w, w.rep_b, json!({ "target": 0 })).await;
    pool(&h, &w, 10, "Lead", w.list_cold).await;
    h.clock.set(ist(TUE, 6, 5));
    run_jobs(&h).await;
    assert_eq!(owned(&h, w.rep_a).await, 3);
    // Rep A logs an outcome on each without dialling from the portal (called from their phone).
    h.clock.set(ist(TUE, 11, 0));
    let mine: Vec<uuid::Uuid> =
        sqlx::query_scalar("select id from app.sales_people where owner_id = $1")
            .bind(w.rep_a.as_uuid())
            .fetch_all(&h.db.admin)
            .await
            .unwrap();
    for p in &mine {
        let (status, body) = send(
            &h,
            Method::POST,
            &format!("/api/sales/people/{p}/status"),
            w.rep_a,
            Some(json!({ "code": "NC" })),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
    }
    // Opening Today asks for more, but three people were worked today: nobody more is given.
    let (status, _) = send(&h, Method::POST, "/api/sales/today/top-up", w.rep_a, None).await;
    assert_eq!(status, StatusCode::ACCEPTED);
    run_jobs(&h).await;
    assert_eq!(owned(&h, w.rep_a).await, 3);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_rep_never_gets_more_than_the_target_in_a_day(pool_: PgPool) {
    let h = harness(pool_).await;
    let w = world(&h).await;
    set_day(&h, &w, w.rep_a, json!({ "target": 3 })).await;
    set_day(&h, &w, w.rep_b, json!({ "target": 0 })).await;
    pool(&h, &w, 10, "Lead", w.list_cold).await;
    h.clock.set(ist(TUE, 6, 5));
    run_jobs(&h).await;
    assert_eq!(owned(&h, w.rep_a).await, 3);
    // Someone takes all three away again (as a manager unassigning): the day's three are used.
    sqlx::query("update app.sales_people set owner_id = null where owner_id = $1")
        .bind(w.rep_a.as_uuid())
        .execute(&h.db.admin)
        .await
        .unwrap();
    h.clock.set(ist(TUE, 11, 0));
    let (status, _) = send(&h, Method::POST, "/api/sales/today/top-up", w.rep_a, None).await;
    assert_eq!(status, StatusCode::ACCEPTED);
    run_jobs(&h).await;
    assert_eq!(owned(&h, w.rep_a).await, 0);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_lead_on_today_with_a_note_counts_once(pool_: PgPool) {
    let h = harness(pool_).await;
    let w = world(&h).await;
    set_day(&h, &w, w.rep_a, json!({ "target": 3 })).await;
    set_day(&h, &w, w.rep_b, json!({ "target": 0 })).await;
    pool(&h, &w, 10, "Lead", w.list_cold).await;
    let due = person_with(
        &h,
        &w,
        Some(w.rep_a),
        "Due",
        "CB",
        "follow_up_on = '2026-12-07'",
    )
    .await;
    // A note before the day's sharing: the lead is still waiting on Today, and is one of the 3.
    h.clock.set(ist(TUE, 5, 0));
    let (status, body) = send(
        &h,
        Method::POST,
        &format!("/api/sales/people/{due}/notes"),
        w.rep_a,
        Some(json!({ "text": "Ask about the mixer film" })),
    )
    .await;
    assert!(status.is_success(), "{body}");
    h.clock.set(ist(TUE, 6, 5));
    run_jobs(&h).await;
    assert_eq!(owned(&h, w.rep_a).await, 3, "1 due + 2 fresh");
}

/// Round-2 tc #7: leads with no next step (open, working, no next action, no retry, not fresh)
/// do not count as the day's work. A rep with 4 of them, 1 lead due and a target of 5 still gets
/// 4 fresh leads in the morning; if they counted, the hand-out would think the day full and give
/// none. A covering rep's Today never holds the covered rep's leads with no next step either.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn leads_with_no_next_step_do_not_fill_the_day(pool_: PgPool) {
    let h = harness(pool_).await;
    let w = world(&h).await;
    set_day(&h, &w, w.rep_a, json!({ "target": 5 })).await;
    set_day(&h, &w, w.rep_b, json!({ "target": 0 })).await;
    pool(&h, &w, 10, "Lead", w.list_cold).await;
    let a = Some(w.rep_a);
    for (name, status, set) in [
        ("Stuck 1", "FOK", "tries = 0"),
        ("Stuck 2", "FU", "tries = 1"),
        ("Stuck 3", "NR", "tries = 2"),
        ("Stuck 4", "FU", "tries = 2"),
    ] {
        person_with(&h, &w, a, name, status, set).await;
    }
    person_with(&h, &w, a, "Due", "CB", "follow_up_on = '2026-12-07'").await;
    h.clock.set(ist(TUE, 6, 5));
    run_jobs(&h).await;
    assert_eq!(
        owned(&h, w.rep_a).await,
        9,
        "4 with no next step + 1 due + 4 fresh"
    );
    let given: i32 = sqlx::query_scalar(
        "select given from app.sales_topups where rep_id = $1 and day = '2026-12-08'",
    )
    .bind(w.rep_a.as_uuid())
    .fetch_one(&h.db.admin)
    .await
    .unwrap();
    assert_eq!(given, 4, "target 5 less the one lead due");

    // Rep B covers rep A: the due lead is on the cover's Today, the leads with no next step
    // are not (they stay rep A's).
    h.clock.set(ist(TUE, 10, 0));
    let (status, body) = send(
        &h,
        Method::POST,
        "/api/sales/cover",
        w.lead,
        Some(json!({ "covered_rep": w.rep_a, "covering_rep": w.rep_b,
                     "from_on": "2026-12-08", "to_on": "2026-12-09" })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let (status, today) = send(&h, Method::GET, "/api/sales/today", w.rep_b, None).await;
    assert_eq!(status, StatusCode::OK, "{today}");
    let listed: Vec<String> = today["sections"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|s| s["items"].as_array().unwrap())
        .map(|i| i["name"].as_str().unwrap_or_default().to_string())
        .collect();
    assert_eq!(listed, ["Due"], "{today}");
    assert_eq!(today["no_next_step"], json!(0), "{today}");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_target_raised_in_the_day_gives_only_the_difference(pool_: PgPool) {
    let h = harness(pool_).await;
    let w = world(&h).await;
    set_day(&h, &w, w.rep_a, json!({ "target": 3 })).await;
    set_day(&h, &w, w.rep_b, json!({ "target": 0 })).await;
    pool(&h, &w, 10, "Lead", w.list_cold).await;
    h.clock.set(ist(TUE, 6, 5));
    run_jobs(&h).await;
    for (at, target, owned_after) in [(11, 5, 5), (12, 1, 5), (13, 6, 6)] {
        set_day(&h, &w, w.rep_a, json!({ "target": target })).await;
        h.clock.set(ist(TUE, at, 0));
        let (status, _) = send(&h, Method::POST, "/api/sales/today/top-up", w.rep_a, None).await;
        assert_eq!(status, StatusCode::ACCEPTED);
        run_jobs(&h).await;
        assert_eq!(owned(&h, w.rep_a).await, owned_after, "target {target}");
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn saving_a_reps_countries_keeps_their_segments_and_lists(pool_: PgPool) {
    let h = harness(pool_).await;
    let w = world(&h).await;
    let day = json!({ "target": 40, "working_days": [1, 2, 3, 4, 5], "time_zone": "Asia/Kolkata" });
    let path = format!("/api/sales/reps/{}/day", w.rep_a);
    // Lead preferences narrow only within the SDR's market (22 Dec 2026): India's countries and
    // lists for Ravi.
    let mut takes = json!({ "countries": ["IN"], "segments": ["Pharma"],
                            "list_ids": [w.list_hot] });
    for _ in 0..2 {
        let body = json!({ "day": day, "takes": takes, "away": [] });
        let (status, saved) = send(&h, Method::PUT, &path, w.lead, Some(body)).await;
        assert_eq!(status, StatusCode::OK, "{saved}");
        let (_, reps) = send(&h, Method::GET, "/api/sales/reps", w.lead, None).await;
        let mine = reps["reps"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["user_id"] == w.rep_a.to_string())
            .unwrap_or_else(|| panic!("{reps}"));
        assert_eq!(mine["takes"], takes);
        // What the page sends back after changing the countries only.
        takes["countries"] = json!([]);
    }
}

/// Round 7, 2.4 (sdr #5, reg #5): Today's `short` and the top-up count the same people. 20 leads
/// listed and 32 calls to 12 people today, against 50: the calls (52) would read as a full day,
/// but only 32 people are counted, so Today says short, and the top-up gives exactly 18. Then
/// Today is short no more.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn top_up_and_short_agree_on_32_calls_to_12_people(pool_: PgPool) {
    let h = harness(pool_).await;
    let w = world(&h).await;
    set_day(&h, &w, w.rep_a, json!({ "target": 50 })).await;
    set_day(&h, &w, w.rep_b, json!({ "target": 0 })).await;
    pool(&h, &w, 30, "Fresh", w.list_cold).await;
    let a = Some(w.rep_a);
    for i in 0..20 {
        person_with(
            &h,
            &w,
            a,
            &format!("Due {i:02}"),
            "CB",
            "follow_up_on = '2026-12-07'",
        )
        .await;
    }
    // Twelve people off Today (closed since), called 32 times this morning.
    let mut called = Vec::new();
    for i in 0..12 {
        called.push(person_with(&h, &w, a, &format!("Called {i:02}"), "NI", "").await);
    }
    let mut c = h.db.admin.acquire().await.unwrap();
    for n in 0..32 {
        fx::call(
            &mut c,
            called[n % 12],
            w.rep_a,
            "no_answer",
            ist(TUE, 9, 0) + chrono::Duration::minutes(i64::try_from(n).unwrap() * 5),
        )
        .await
        .unwrap();
    }
    drop(c);
    h.clock.set(ist(TUE, 15, 0));
    let (status, today) = send(&h, Method::GET, "/api/sales/today", w.rep_a, None).await;
    assert_eq!(status, StatusCode::OK, "{today}");
    assert_eq!(
        (
            &today["dials_today"],
            &today["called_today"],
            &today["short"]
        ),
        (&json!(32), &json!(12), &json!(true)),
        "{today}"
    );
    let before = owned(&h, w.rep_a).await;
    let (status, _) = send(&h, Method::POST, "/api/sales/today/top-up", w.rep_a, None).await;
    assert_eq!(status, StatusCode::ACCEPTED);
    run_jobs(&h).await;
    assert_eq!(
        owned(&h, w.rep_a).await - before,
        18,
        "50 less 20 listed and 12 called"
    );
    let (_, today) = send(&h, Method::GET, "/api/sales/today", w.rep_a, None).await;
    assert_eq!(today["short"], json!(false), "{today}");
}

/// Hotfix 28 Dec: a rep holding 70 leads to try again gets no fresh lead while retries are on
/// (they fill a target of 36); with retries off the morning hand-out gives 36 fresh leads and the
/// 70 stay with the rep, untouched.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn with_retries_off_fresh_leads_fill_the_day_past_70_retries(pool_: PgPool) {
    let h = harness(pool_).await;
    let w = world(&h).await;
    set_day(&h, &w, w.rep_a, json!({ "target": 36 })).await;
    set_day(&h, &w, w.rep_b, json!({ "target": 0 })).await;
    pool(&h, &w, 50, "Fresh", w.list_cold).await;
    let a = Some(w.rep_a);
    for i in 0..70 {
        person_with(
            &h,
            &w,
            a,
            &format!("Retry {i:02}"),
            "UNKNOWN",
            "tries = 1, last_try_at = '2026-12-07 10:00+05:30', \
             next_try_at = '2026-12-08 09:00+05:30'",
        )
        .await;
    }
    set_retries(&h, &w, false).await;
    h.clock.set(ist(TUE, 6, 5));
    run_jobs(&h).await;
    assert_eq!(owned(&h, w.rep_a).await, 70 + 36, "70 held + 36 fresh");
    let given: i32 = sqlx::query_scalar(
        "select given from app.sales_topups where rep_id = $1 and day = '2026-12-08'",
    )
    .bind(w.rep_a.as_uuid())
    .fetch_one(&h.db.admin)
    .await
    .unwrap();
    assert_eq!(given, 36);
    let held: i64 = sqlx::query_scalar(
        "select count(*) from app.sales_people where owner_id = $1 and name like 'Retry%' \
         and next_try_at is not null",
    )
    .bind(w.rep_a.as_uuid())
    .fetch_one(&h.db.admin)
    .await
    .unwrap();
    assert_eq!(held, 70);
    h.clock.set(ist(TUE, 10, 0));
    let (_, today) = send(&h, Method::GET, "/api/sales/today", w.rep_a, None).await;
    assert_eq!(names(&today, "fresh").len(), 36, "{today}");
    assert_eq!(names(&today, "retry").len(), 0, "{today}");
    assert_eq!(today["short"], json!(false), "{today}");
}
