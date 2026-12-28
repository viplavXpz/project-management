//! Sales CRM API tests, owned by lane B: the retry rule, Parked and the day settings (task B1).

use axum::http::{Method, StatusCode};
use chrono::{DateTime, NaiveDate, NaiveTime, Utc};
use db::sales::day::{AttemptOutcome, record_attempt};
use db::sales::testing::{self as fx, SalesWorld};
use domain::ids::UserId;
use domain::sales::ids::SalesPersonId;
use serde_json::{Value, json};
use sqlx::PgPool;

use crate::common::*;

/// The instant of a date and time in `zone` (an IANA name).
pub fn at_in(zone: &str, d: (i32, u32, u32), h: u32, m: u32) -> DateTime<Utc> {
    domain::sales::day::local_instant(
        domain::sales::day::zone_or_default(Some(zone), None),
        NaiveDate::from_ymd_opt(d.0, d.1, d.2).unwrap(),
        NaiveTime::from_hms_opt(h, m, 0).unwrap(),
    )
}

pub fn ist(d: (i32, u32, u32), h: u32, m: u32) -> DateTime<Utc> {
    at_in("Asia/Kolkata", d, h, m)
}

pub async fn world(h: &Harness) -> SalesWorld {
    let mut c = h.db.admin.acquire().await.unwrap();
    fx::world_in(&h.studio, &mut c, h.roles).await.unwrap()
}

async fn person_of(h: &Harness, w: &SalesWorld, owner: UserId, name: &str) -> SalesPersonId {
    let mut c = h.db.admin.acquire().await.unwrap();
    let co = fx::company(&mut c, w.studio, Some(owner), &format!("{name} Co"))
        .await
        .unwrap();
    fx::person(&mut c, co, name, "NR", Some("+919876501234"))
        .await
        .unwrap()
}

pub async fn attempt(
    h: &Harness,
    w: &SalesWorld,
    rep: UserId,
    p: SalesPersonId,
    connected: bool,
    at: DateTime<Utc>,
) -> AttemptOutcome {
    let studio = w.studio;
    db::tx::with_user(&h.db.app, rep, async |c| {
        record_attempt(c, studio, p, connected, at).await
    })
    .await
    .unwrap()
}

type RetryState = (i32, Option<DateTime<Utc>>, Option<DateTime<Utc>>);

async fn retry_state(h: &Harness, p: SalesPersonId) -> RetryState {
    sqlx::query_as("select tries, next_try_at, parked_at from app.sales_people where id = $1")
        .bind(p.as_uuid())
        .fetch_one(&h.db.admin)
        .await
        .unwrap()
}

/// Call as `who` (a fresh session at the clock's time); the status and the JSON body.
pub async fn send(
    h: &Harness,
    m: Method,
    uri: &str,
    who: UserId,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let s = h.session_for(who).await;
    let res = h.call(m, uri, Some(&s), body).await;
    let status = res.status();
    let bytes = http_body_util::BodyExt::collect(res.into_body())
        .await
        .unwrap()
        .to_bytes();
    let body = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, body)
}

/// Switch retries on or off as the sales manager, with the Sales settings page's own `PUT`
/// (the rest of the rule and the hours as they are).
pub async fn set_retries(h: &Harness, w: &SalesWorld, on: bool) {
    let (status, mut body) = send(h, Method::GET, "/api/sales/settings/day", w.lead, None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body["retry"]["enabled"] = json!(on);
    let (status, saved) = send(
        h,
        Method::PUT,
        "/api/sales/settings/day",
        w.lead,
        Some(body),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{saved}");
    assert_eq!(saved["retry"]["enabled"], json!(on), "{saved}");
}

const MON: (i32, u32, u32) = (2026, 12, 7);

/// Five misses in five half-days up to Monday 10:00 (one counted try per lead per half-day, D11).
fn five_half_days() -> [DateTime<Utc>; 5] {
    [
        ist((2026, 12, 5), 10, 0),
        ist((2026, 12, 5), 15, 0),
        ist((2026, 12, 6), 10, 0),
        ist((2026, 12, 6), 15, 0),
        ist(MON, 10, 0),
    ]
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_miss_sets_the_next_try_and_a_fifth_miss_parks(pool: PgPool) {
    let h = harness(pool).await;
    let w = world(&h).await;
    let p = person_of(&h, &w, w.rep_a, "Sana Iqbal").await;

    let o = attempt(&h, &w, w.rep_a, p, false, ist(MON, 10, 0)).await;
    assert_eq!(
        o,
        AttemptOutcome {
            tries: 1,
            next_try_at: Some(ist((2026, 12, 9), 14, 30)),
            parked: false,
            moving_on: false
        }
    );
    let o = attempt(&h, &w, w.rep_a, p, false, ist((2026, 12, 9), 14, 30)).await;
    assert_eq!(o.next_try_at, Some(ist((2026, 12, 11), 10, 30)));
    let o = attempt(&h, &w, w.rep_a, p, false, ist((2026, 12, 11), 10, 30)).await;
    assert_eq!(
        (o.tries, o.next_try_at),
        (3, Some(ist((2026, 12, 15), 14, 30)))
    );
    let o = attempt(&h, &w, w.rep_a, p, false, ist((2026, 12, 15), 14, 30)).await;
    assert_eq!(
        (o.tries, o.next_try_at),
        (4, Some(ist((2026, 12, 17), 10, 30)))
    );
    // Five tries by default; the first time they run out, a move to another rep is asked for.
    let o = attempt(&h, &w, w.rep_a, p, false, ist((2026, 12, 17), 10, 30)).await;
    assert_eq!(
        o,
        AttemptOutcome {
            tries: 5,
            next_try_at: None,
            parked: true,
            moving_on: true
        }
    );
    let (tries, next, parked) = retry_state(&h, p).await;
    assert_eq!((tries, next), (5, None));
    assert_eq!(parked, Some(ist((2026, 12, 17), 10, 30)));

    // Another rep cannot record an attempt on someone they do not see.
    let studio = w.studio;
    let other = db::tx::with_user(&h.db.app, w.rep_b, async |c| {
        record_attempt(c, studio, p, false, ist(MON, 10, 0)).await
    })
    .await;
    assert!(matches!(other, Err(sqlx::Error::RowNotFound)));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_holiday_is_skipped_by_the_retry_date(pool: PgPool) {
    let h = harness(pool).await;
    let w = world(&h).await;
    sqlx::query(
        "insert into app.holidays (studio_id, on_date, name) values ($1, '2026-12-09', 'Holiday')",
    )
    .bind(w.studio.as_uuid())
    .execute(&h.db.admin)
    .await
    .unwrap();
    let p = person_of(&h, &w, w.rep_a, "Sana Iqbal").await;
    let o = attempt(&h, &w, w.rep_a, p, false, ist(MON, 10, 0)).await;
    assert_eq!(o.next_try_at, Some(ist((2026, 12, 10), 14, 30)));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_answered_call_resets_tries_and_unparks(pool: PgPool) {
    let h = harness(pool).await;
    let w = world(&h).await;
    let p = person_of(&h, &w, w.rep_a, "Sana Iqbal").await;
    for at in five_half_days() {
        attempt(&h, &w, w.rep_a, p, false, at).await;
    }
    let (status, body) = send(&h, Method::GET, "/api/sales/parked", w.lead, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["items"].as_array().unwrap().len(), 1);
    assert_eq!(body["items"][0]["person_id"], json!(p));
    assert_eq!(body["items"][0]["owner_name"], json!("Ravi Rep"));

    // Called from the person page, and answered.
    let o = attempt(&h, &w, w.rep_a, p, true, ist(MON, 12, 0)).await;
    assert_eq!(
        o,
        AttemptOutcome {
            tries: 0,
            next_try_at: None,
            parked: false,
            moving_on: false
        }
    );
    let (_, body) = send(&h, Method::GET, "/api/sales/parked", w.lead, None).await;
    assert_eq!(body["items"], json!([]));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn changing_the_rule_applies_to_the_next_miss_only(pool: PgPool) {
    let h = harness(pool).await;
    let w = world(&h).await;
    let p = person_of(&h, &w, w.rep_a, "Sana Iqbal").await;
    let o = attempt(&h, &w, w.rep_a, p, false, ist(MON, 10, 0)).await;
    assert_eq!(o.next_try_at, Some(ist((2026, 12, 9), 14, 30)));

    let body = json!({
        "retry": { "enabled": true, "max_tries": 4, "gap_working_days": 3,
                   "alternate_half_day": true },
        "hours": { "start": "09:00:00", "end": "18:00:00" }
    });
    let (status, saved) = send(
        &h,
        Method::PUT,
        "/api/sales/settings/day",
        w.lead,
        Some(body.clone()),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{saved}");
    assert_eq!(saved, body);
    let (_, next, _) = retry_state(&h, p).await;
    assert_eq!(
        next,
        Some(ist((2026, 12, 9), 14, 30)),
        "the date already set stays"
    );

    let o = attempt(&h, &w, w.rep_a, p, false, ist((2026, 12, 9), 14, 30)).await;
    assert_eq!(o.next_try_at, Some(ist((2026, 12, 14), 10, 30)));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn day_settings_round_trip_and_refuse_nonsense(pool: PgPool) {
    let h = harness(pool).await;
    let w = world(&h).await;
    let (status, body) = send(&h, Method::GET, "/api/sales/settings/day", w.lead, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body,
        json!({
            "retry": { "enabled": true, "max_tries": 5, "gap_working_days": 2,
                       "alternate_half_day": true },
            "hours": { "start": "09:00:00", "end": "18:00:00" }
        })
    );
    let bad = json!({
        "retry": { "max_tries": 0, "gap_working_days": 2, "alternate_half_day": true },
        "hours": { "start": "09:00:00", "end": "18:00:00" }
    });
    let (status, body) = send(
        &h,
        Method::PUT,
        "/api/sales/settings/day",
        w.lead,
        Some(bad),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body, json!({ "error": "max_tries_out_of_range" }));
    let bad = json!({
        "retry": { "max_tries": 4, "gap_working_days": 2, "alternate_half_day": true },
        "hours": { "start": "18:00:00", "end": "09:00:00" }
    });
    let (status, _) = send(
        &h,
        Method::PUT,
        "/api/sales/settings/day",
        w.lead,
        Some(bad),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    for who in [w.rep_a, w.artist] {
        let (status, _) = send(&h, Method::GET, "/api/sales/settings/day", who, None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn reps_list_their_day_and_the_lead_sets_it(pool: PgPool) {
    let h = harness(pool).await;
    let w = world(&h).await;
    let (status, body) = send(&h, Method::GET, "/api/sales/reps", w.lead, None).await;
    assert_eq!(status, StatusCode::OK);
    let names: Vec<&str> = body["reps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["Lata Lead", "Ravi Rep", "Rina Rep"]);
    assert_eq!(body["reps"][1]["day"]["target"], json!(50));
    assert_eq!(
        body["reps"][1]["takes"],
        json!({ "countries": [], "segments": [], "list_ids": [] })
    );
    assert_eq!(body["reps"][1]["away"], json!([]));

    let uri = format!("/api/sales/reps/{}/day", w.rep_a);
    let set = json!({
        "day": { "target": 40, "working_days": [1, 2, 3, 4, 5, 6], "time_zone": "Asia/Dubai" },
        "takes": { "countries": ["AE"], "segments": [], "list_ids": [] },
        "away": [{ "from": "2026-12-24", "to": "2026-12-31" }],
        // Lead preferences narrow within the market (22 Dec 2026): AE is International's.
        "market": "international"
    });
    let (status, saved) = send(&h, Method::PUT, &uri, w.lead, Some(set.clone())).await;
    assert_eq!(status, StatusCode::OK, "{saved}");
    let (_, body) = send(&h, Method::GET, "/api/sales/reps", w.lead, None).await;
    let rep = &body["reps"][1];
    assert_eq!(rep["day"], set["day"]);
    assert_eq!(rep["takes"], set["takes"]);
    assert_eq!(rep["away"], set["away"]);

    let mut bad = set.clone();
    bad["day"]["time_zone"] = json!("Mars/Base");
    let (status, body) = send(&h, Method::PUT, &uri, w.lead, Some(bad)).await;
    assert_eq!(
        (status, body),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            json!({ "error": "time_zone_invalid" })
        )
    );
    let (status, _) = send(
        &h,
        Method::PUT,
        &format!("/api/sales/reps/{}/day", w.artist),
        w.lead,
        Some(set.clone()),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "an artist is not a rep");
    for who in [w.rep_a, w.artist] {
        let (status, _) = send(&h, Method::GET, "/api/sales/reps", who, None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        let (status, _) = send(&h, Method::PUT, &uri, who, Some(set.clone())).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn bring_back_resets_and_can_move_to_another_rep(pool: PgPool) {
    let h = harness(pool).await;
    let w = world(&h).await;
    let p1 = person_of(&h, &w, w.rep_a, "Sana Iqbal").await;
    let p2 = person_of(&h, &w, w.rep_a, "Vikram Bose").await;
    for p in [p1, p2] {
        for at in five_half_days() {
            attempt(&h, &w, w.rep_a, p, false, at).await;
        }
    }
    h.clock.set(ist((2026, 12, 8), 11, 0));
    let (status, body) = send(&h, Method::GET, "/api/sales/parked?limit=1", w.lead, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["items"].as_array().unwrap().len(), 1);
    let cursor = body["next_cursor"].as_str().unwrap().to_string();
    let (_, page2) = send(
        &h,
        Method::GET,
        &format!("/api/sales/parked?limit=1&cursor={cursor}"),
        w.lead,
        None,
    )
    .await;
    assert_eq!(page2["items"].as_array().unwrap().len(), 1);
    assert_ne!(
        page2["items"][0]["person_id"],
        body["items"][0]["person_id"]
    );
    assert_eq!(page2["next_cursor"], Value::Null);

    let (status, body) = send(
        &h,
        Method::POST,
        "/api/sales/parked/bring-back",
        w.lead,
        Some(json!({ "person_ids": [p1], "to": w.rep_b })),
    )
    .await;
    assert_eq!((status, body), (StatusCode::OK, json!({ "count": 1 })));
    let (tries, next, parked) = retry_state(&h, p1).await;
    assert_eq!((tries, parked), (0, None));
    assert_eq!(next, Some(ist((2026, 12, 9), 0, 0)), "on tomorrow's list");
    let owner: Option<uuid::Uuid> =
        sqlx::query_scalar("select owner_id from app.sales_people where id = $1")
            .bind(p1.as_uuid())
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    assert_eq!(owner, Some(w.rep_b.as_uuid()));

    let (status, body) = send(
        &h,
        Method::POST,
        "/api/sales/parked/bring-back",
        w.lead,
        Some(json!({ "person_ids": [p2, uuid::Uuid::now_v7()] })),
    )
    .await;
    assert_eq!((status, body), (StatusCode::OK, json!({ "count": 1 })));
    let owner: Option<uuid::Uuid> =
        sqlx::query_scalar("select owner_id from app.sales_people where id = $1")
            .bind(p2.as_uuid())
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    assert_eq!(owner, Some(w.rep_a.as_uuid()));

    let (status, _) = send(
        &h,
        Method::POST,
        "/api/sales/parked/bring-back",
        w.lead,
        Some(json!({ "person_ids": [p1], "to": w.artist })),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "only to a rep");
}

/// (owner, moved on by the rule, parked)
async fn moved_state(h: &Harness, p: SalesPersonId) -> (Option<uuid::Uuid>, bool, bool) {
    sqlx::query_as(
        "select owner_id, reshuffled_at is not null, parked_at is not null \
         from app.sales_people where id = $1",
    )
    .bind(p.as_uuid())
    .fetch_one(&h.db.admin)
    .await
    .unwrap()
}

/// Round 6, 1.4 (sdr #8): "Bring back" to another rep frees the rule's one move, as Assign does;
/// to the lead's own rep it stays used. Round 6, 1.2 (sdr #2): a parked lead with no rep brought
/// back to nobody stays in Parked (no Today would take it).
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn bring_back_to_another_rep_frees_the_rules_move(pool: PgPool) {
    let h = harness(pool).await;
    let w = world(&h).await;
    let to_rina = person_of(&h, &w, w.rep_a, "Sana Iqbal").await;
    let to_ravi = person_of(&h, &w, w.rep_a, "Vikram Bose").await;
    let nobodys = person_of(&h, &w, w.rep_a, "Isha Menon").await;
    for p in [to_rina, to_ravi, nobodys] {
        sqlx::query(
            "update app.sales_people set tries = 5, parked_at = '2026-12-07 10:00+05:30', \
               reshuffled_at = '2026-12-01 10:00+05:30' where id = $1",
        )
        .bind(p.as_uuid())
        .execute(&h.db.admin)
        .await
        .unwrap();
    }
    sqlx::query("update app.sales_people set owner_id = null where id = $1")
        .bind(nobodys.as_uuid())
        .execute(&h.db.admin)
        .await
        .unwrap();
    h.clock.set(ist((2026, 12, 8), 11, 0));
    for (p, to, count) in [
        (to_rina, Some(w.rep_b), 1),
        (to_ravi, Some(w.rep_a), 1),
        (nobodys, None, 0),
    ] {
        let (status, body) = send(
            &h,
            Method::POST,
            "/api/sales/parked/bring-back",
            w.lead,
            Some(json!({ "person_ids": [p], "to": to })),
        )
        .await;
        assert_eq!((status, body), (StatusCode::OK, json!({ "count": count })));
    }
    assert_eq!(
        moved_state(&h, to_rina).await,
        (Some(w.rep_b.as_uuid()), false, false),
        "free to move on again"
    );
    assert_eq!(
        moved_state(&h, to_ravi).await,
        (Some(w.rep_a.as_uuid()), true, false),
        "the rule's move stays used"
    );
    assert_eq!(
        moved_state(&h, nobodys).await,
        (None, true, true),
        "still parked"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn close_parked_sets_a_closed_status(pool: PgPool) {
    let h = harness(pool).await;
    let w = world(&h).await;
    let p = person_of(&h, &w, w.rep_a, "Sana Iqbal").await;
    for at in five_half_days() {
        attempt(&h, &w, w.rep_a, p, false, at).await;
    }
    let (status, body) = send(
        &h,
        Method::POST,
        "/api/sales/parked/close",
        w.lead,
        Some(json!({ "person_ids": [p], "status": "CB" })),
    )
    .await;
    assert_eq!(
        (status, body),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            json!({ "error": "not_a_closed_status" })
        )
    );
    let (status, body) = send(
        &h,
        Method::POST,
        "/api/sales/parked/close",
        w.lead,
        Some(json!({ "person_ids": [p], "status": "NI" })),
    )
    .await;
    assert_eq!((status, body), (StatusCode::OK, json!({ "count": 1 })));
    let (status, lane): (String, String) =
        sqlx::query_as("select status, lane from app.sales_people where id = $1")
            .bind(p.as_uuid())
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    assert_eq!((status.as_str(), lane.as_str()), ("NI", "closed"));
    let (_, body) = send(&h, Method::GET, "/api/sales/parked", w.lead, None).await;
    assert_eq!(body["items"], json!([]));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_rep_cannot_open_parked(pool: PgPool) {
    let h = harness(pool).await;
    let w = world(&h).await;
    let p = person_of(&h, &w, w.rep_a, "Sana Iqbal").await;
    for who in [w.rep_a, w.artist] {
        let (status, _) = send(&h, Method::GET, "/api/sales/parked", who, None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        let (status, _) = send(
            &h,
            Method::POST,
            "/api/sales/parked/bring-back",
            who,
            Some(json!({ "person_ids": [p] })),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        let (status, _) = send(
            &h,
            Method::POST,
            "/api/sales/parked/close",
            who,
            Some(json!({ "person_ids": [p], "status": "NI" })),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }
}

/// Hotfix 28 Dec: with retries off a miss is still a try on record, but plans no next try and
/// never parks, even when the tries run out; switched back on, the rule plans again.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn with_retries_off_a_miss_plans_no_next_try_and_never_parks(pool: PgPool) {
    let h = harness(pool).await;
    let w = world(&h).await;
    let p = person_of(&h, &w, w.rep_a, "Sana Iqbal").await;
    set_retries(&h, &w, false).await;
    for (n, at) in five_half_days().into_iter().enumerate() {
        let o = attempt(&h, &w, w.rep_a, p, false, at).await;
        assert_eq!(
            o,
            AttemptOutcome {
                tries: i32::try_from(n + 1).unwrap(),
                next_try_at: None,
                parked: false,
                moving_on: false
            }
        );
    }
    assert_eq!(retry_state(&h, p).await, (5, None, None));
    let (last, owner): (Option<DateTime<Utc>>, Option<uuid::Uuid>) =
        sqlx::query_as("select last_try_at, owner_id from app.sales_people where id = $1")
            .bind(p.as_uuid())
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    assert_eq!(last, Some(ist(MON, 10, 0)), "the try is on record");
    assert_eq!(
        owner,
        Some(w.rep_a.as_uuid()),
        "the lead stays with its rep"
    );

    // Back on: the next miss of another lead plans its retry as before.
    set_retries(&h, &w, true).await;
    let q = person_of(&h, &w, w.rep_a, "Ravi Menon").await;
    let o = attempt(&h, &w, w.rep_a, q, false, ist(MON, 10, 0)).await;
    assert_eq!(o.next_try_at, Some(ist((2026, 12, 9), 14, 30)));
}
