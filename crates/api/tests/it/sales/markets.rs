//! Markets: Indian and international sales kept apart (owner's plan of 22 Dec 2026). Every place
//! a lead can change hands keeps it in its market: the 6 am hand-out and Today's top-up, the
//! reshuffle after five tries, cover and hand-over, a change of SDR by hand or in bulk (a
//! confirm), the hand-off at DC (one closer per market), an SDR's or a lead's or a list's market
//! changed by the sales manager. And: a lead's market on arrival, Lead preferences inside the
//! market, the calling-hours hold on Today.

use axum::http::{Method, StatusCode};
use chrono::{DateTime, TimeZone, Utc};
use db::sales::testing::{self as fx, SalesWorld};
use domain::ids::UserId;
use domain::sales::ids::{SalesListId, SalesPersonId};
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

use super::retry::{ist, send, world};
use super::topup::run_jobs;
use crate::common::*;

/// Monday 21 December 2026, 12:00 UTC: 17:30 in India, 12:00 in London (both past 06:00).
fn noon_utc() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 21, 12, 0, 0).unwrap()
}

/// A list of `market`.
async fn list_of(h: &Harness, w: &SalesWorld, name: &str, market: &str) -> SalesListId {
    let mut c = h.db.admin.acquire().await.unwrap();
    let l = fx::list(&mut c, w.studio, name, 50).await.unwrap();
    sqlx::query("update app.sales_lists set market = $2 where id = $1")
        .bind(l.as_uuid())
        .bind(market)
        .execute(&mut *c)
        .await
        .unwrap();
    l
}

/// A fresh lead (FU) arriving the way an import makes one: list, country and a main number in
/// one transaction, the market left to the database's arrival rule.
async fn lead(
    h: &Harness,
    w: &SalesWorld,
    name: &str,
    list: Option<SalesListId>,
    country: Option<&str>,
    phone: Option<&str>,
    owner: Option<UserId>,
) -> SalesPersonId {
    let mut c = h.db.admin.begin().await.unwrap();
    let id: Uuid = sqlx::query_scalar(
        "insert into app.sales_people (studio_id, owner_id, name, status, lane, country, list_id, lead_date) \
         values ($1, $2, $3, 'FU', 'working', $4::text::char(2), $5, date '2026-11-01') returning id",
    )
    .bind(w.studio.as_uuid())
    .bind(owner.map(|o| o.as_uuid()))
    .bind(name)
    .bind(country)
    .bind(list.map(|l| l.as_uuid()))
    .fetch_one(&mut *c)
    .await
    .unwrap();
    if let Some(p) = phone {
        fx::phone_for(&mut c, w.studio, SalesPersonId(id), p, true)
            .await
            .unwrap();
    }
    c.commit().await.unwrap();
    SalesPersonId(id)
}

async fn market_of(h: &Harness, p: SalesPersonId) -> String {
    sqlx::query_scalar("select market from app.sales_people where id = $1")
        .bind(p.as_uuid())
        .fetch_one(&h.db.admin)
        .await
        .unwrap()
}

async fn owner_of(h: &Harness, p: SalesPersonId) -> Option<Uuid> {
    sqlx::query_scalar("select owner_id from app.sales_people where id = $1")
        .bind(p.as_uuid())
        .fetch_one(&h.db.admin)
        .await
        .unwrap()
}

/// The names `rep` owns, sorted.
async fn owned_names(h: &Harness, rep: UserId) -> Vec<String> {
    sqlx::query_scalar("select name from app.sales_people where owner_id = $1 order by name")
        .bind(rep.as_uuid())
        .fetch_all(&h.db.admin)
        .await
        .unwrap()
}

/// Set a rep's day and market through Settings > Sales team, as the sales manager.
async fn set_rep(
    h: &Harness,
    w: &SalesWorld,
    rep: UserId,
    market: Value,
    target: u32,
    zone: &str,
) -> (StatusCode, Value) {
    send(
        h,
        Method::PUT,
        &format!("/api/sales/reps/{rep}/day"),
        w.lead,
        Some(json!({
            "day": { "target": target, "working_days": [1, 2, 3, 4, 5, 6, 7], "time_zone": zone },
            "takes": {},
            "away": [],
            "market": market,
        })),
    )
    .await
}

/// Ravi works India, Rina International (London), both with a target of 3.
async fn two_markets(h: &Harness, w: &SalesWorld) {
    let (st, b) = set_rep(h, w, w.rep_a, json!("india"), 3, "Asia/Kolkata").await;
    assert_eq!(st, StatusCode::OK, "{b}");
    let (st, b) = set_rep(h, w, w.rep_b, json!("international"), 3, "Europe/London").await;
    assert_eq!(st, StatusCode::OK, "{b}");
    assert_eq!(b["market"], "international");
}

// ---------------------------------------------------------------------------------------------
// Arrival
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn me_says_which_markets_the_caller_takes(pool: PgPool) {
    let h = harness(pool).await;
    let w = world(&h).await;
    two_markets(&h, &w).await;
    for (who, markets) in [
        (w.rep_a, json!(["india"])),
        (w.rep_b, json!(["international"])),
        (w.lead, json!(["india", "international"])),
    ] {
        let (st, b) = send(&h, Method::GET, "/api/me", who, None).await;
        assert_eq!(st, StatusCode::OK, "{b}");
        assert_eq!(b["sales_markets"], markets, "{b}");
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_lead_gets_its_market_from_its_list_else_country_else_number_else_india(pool: PgPool) {
    let h = harness(pool).await;
    let w = world(&h).await;
    let uk = list_of(&h, &w, "Apollo UK", "international").await;
    // The list wins, even over an Indian number and country.
    let a = lead(
        &h,
        &w,
        "A",
        Some(uk),
        Some("IN"),
        Some("+919800000001"),
        None,
    )
    .await;
    // No list: the country.
    let b = lead(&h, &w, "B", None, Some("GB"), Some("+919800000002"), None).await;
    // No list, no country: the number.
    let c = lead(&h, &w, "C", None, None, Some("+447400123456"), None).await;
    // Nothing known: India.
    let d = lead(&h, &w, "D", None, None, None, None).await;
    // An India list keeps an international number in India: flagged, not moved.
    let e = lead(
        &h,
        &w,
        "E",
        Some(w.list_hot),
        None,
        Some("+447400123457"),
        None,
    )
    .await;
    assert_eq!(market_of(&h, a).await, "international");
    assert_eq!(market_of(&h, b).await, "international");
    assert_eq!(market_of(&h, c).await, "international");
    assert_eq!(market_of(&h, d).await, "india");
    assert_eq!(market_of(&h, e).await, "india");

    // It stays when the lead moves to another list.
    sqlx::query("update app.sales_people set list_id = $2 where id = $1")
        .bind(a.as_uuid())
        .bind(w.list_cold.as_uuid())
        .execute(&h.db.admin)
        .await
        .unwrap();
    assert_eq!(market_of(&h, a).await, "international");

    // Added by hand through the API with a UK number and nothing else: International.
    h.clock.set(noon_utc());
    let (st, b) = send(
        &h,
        Method::POST,
        "/api/sales/people",
        w.lead,
        Some(json!({ "name": "Hand Added", "phones": [{ "raw": "+44 7400 123458", "is_main": true }] })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{b}");
    let id = b["id"].as_str().unwrap().parse::<Uuid>().unwrap();
    assert_eq!(market_of(&h, SalesPersonId(id)).await, "international");

    // The lead page and the Leads table say so, and flag the one that does not fit.
    let (_, p) = send(
        &h,
        Method::GET,
        &format!("/api/sales/people/{e}"),
        w.lead,
        None,
    )
    .await;
    assert_eq!(
        (&p["market"], &p["market_fit"]),
        (&json!("india"), &json!(false)),
        "{p}"
    );
    let (st, page) = send(
        &h,
        Method::GET,
        "/api/sales/people?f=market_fit:no",
        w.lead,
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{page}");
    let names: Vec<&str> = page["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["name"].as_str().unwrap())
        .collect();
    // A (IN country in a UK list), B (+91 with GB) and E (+44 in an India list) do not fit.
    assert_eq!(
        {
            let mut n = names.clone();
            n.sort();
            n
        },
        ["A", "B", "E"],
        "{page}"
    );
    let (_, intl) = send(
        &h,
        Method::GET,
        "/api/sales/people?f=market:any_of:international",
        w.lead,
        None,
    )
    .await;
    assert_eq!(intl["items"].as_array().unwrap().len(), 4, "{intl}");
}

// ---------------------------------------------------------------------------------------------
// The hand-out
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_hand_out_gives_each_sdr_only_their_markets_fresh_leads(pool: PgPool) {
    let h = harness(pool).await;
    let w = world(&h).await;
    two_markets(&h, &w).await;
    let uk = list_of(&h, &w, "Apollo UK", "international").await;
    for i in 0..4 {
        lead(
            &h,
            &w,
            &format!("India {i}"),
            Some(w.list_hot),
            Some("IN"),
            Some(&format!("+91980000010{i}")),
            None,
        )
        .await;
        lead(
            &h,
            &w,
            &format!("UK {i}"),
            Some(uk),
            Some("GB"),
            Some(&format!("+44740012340{i}")),
            None,
        )
        .await;
    }
    h.clock.set(noon_utc());
    run_jobs(&h).await;
    assert_eq!(
        owned_names(&h, w.rep_a).await,
        ["India 0", "India 1", "India 2"]
    );
    assert_eq!(owned_names(&h, w.rep_b).await, ["UK 0", "UK 1", "UK 2"]);
    assert!(
        owned_names(&h, w.lead).await.is_empty(),
        "the sales manager gets none"
    );
    // Today holds only their market.
    let (_, today) = send(&h, Method::GET, "/api/sales/today", w.rep_b, None).await;
    assert_eq!(today["market"], "international", "{today}");
    assert_eq!(today["none_left"], Value::Null);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn no_market_no_hand_out_and_the_manager_gets_one_only_with_a_market(pool: PgPool) {
    let h = harness(pool).await;
    let w = world(&h).await;
    // Rina has no market (a new SDR before her market is set).
    sqlx::query("delete from app.sales_rep_markets where user_id = $1")
        .bind(w.rep_b.as_uuid())
        .execute(&h.db.admin)
        .await
        .unwrap();
    // An SDR's market is required.
    let (st, b) = set_rep(&h, &w, w.rep_b, Value::Null, 3, "Asia/Kolkata").await;
    assert_eq!(
        (st, &b["error"]),
        (StatusCode::UNPROCESSABLE_ENTITY, &json!("market_required"))
    );
    let (_, reps) = send(&h, Method::GET, "/api/sales/reps", w.lead, None).await;
    let rina = reps["reps"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["user_id"] == json!(w.rep_b))
        .unwrap();
    assert_eq!(rina["market"], Value::Null, "{reps}");

    // The sales manager is given a market and a target: she gets a hand-out too.
    let (st, b) = set_rep(&h, &w, w.lead, json!("india"), 2, "Asia/Kolkata").await;
    assert_eq!(st, StatusCode::OK, "{b}");
    let (st, _) = set_rep(&h, &w, w.rep_a, json!("india"), 2, "Asia/Kolkata").await;
    assert_eq!(st, StatusCode::OK);
    for i in 0..6 {
        lead(
            &h,
            &w,
            &format!("India {i}"),
            Some(w.list_hot),
            Some("IN"),
            Some(&format!("+91980000020{i}")),
            None,
        )
        .await;
    }
    h.clock.set(noon_utc());
    run_jobs(&h).await;
    assert!(
        owned_names(&h, w.rep_b).await.is_empty(),
        "no market, no hand-out"
    );
    assert_eq!(owned_names(&h, w.rep_a).await.len(), 2);
    assert_eq!(owned_names(&h, w.lead).await.len(), 2);
    // Asking for more without a market is a plain "not now".
    let (st, b) = send(&h, Method::POST, "/api/sales/today/top-up", w.rep_b, None).await;
    assert_eq!((st, &b["queued"]), (StatusCode::OK, &json!(false)), "{b}");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_market_that_runs_out_says_so_and_tells_the_manager_once(pool: PgPool) {
    let h = harness(pool).await;
    let w = world(&h).await;
    two_markets(&h, &w).await;
    // Plenty of India leads, no International ones: no borrowing.
    for i in 0..5 {
        lead(
            &h,
            &w,
            &format!("India {i}"),
            Some(w.list_hot),
            Some("IN"),
            Some(&format!("+91980000030{i}")),
            None,
        )
        .await;
    }
    h.clock.set(noon_utc());
    run_jobs(&h).await;
    assert!(owned_names(&h, w.rep_b).await.is_empty());
    let (_, today) = send(&h, Method::GET, "/api/sales/today", w.rep_b, None).await;
    assert_eq!(
        today["none_left"], "No fresh International leads left",
        "{today}"
    );
    let (_, today_a) = send(&h, Method::GET, "/api/sales/today", w.rep_a, None).await;
    assert_eq!(today_a["none_left"], Value::Null);
    let notices = || async {
        sqlx::query_as::<_, (Uuid, String)>(
            "select user_id, title from app.notifications where event = 'sales_market_empty'",
        )
        .fetch_all(&h.db.admin)
        .await
        .unwrap()
    };
    let n = notices().await;
    assert_eq!(n.len(), 1, "{n:?}");
    assert_eq!(n[0].0, w.lead.as_uuid());
    assert!(
        n[0].1.starts_with("No fresh International leads left"),
        "{n:?}"
    );
    // Asking again the same day tells nobody twice.
    h.clock.set(noon_utc() + chrono::Duration::minutes(30));
    let (st, _) = send(&h, Method::POST, "/api/sales/today/top-up", w.rep_b, None).await;
    assert_eq!(st, StatusCode::ACCEPTED);
    run_jobs(&h).await;
    assert_eq!(notices().await.len(), 1);
    // A UK list arrives: the next top-up fills Rina and the words go.
    let uk = list_of(&h, &w, "Apollo UK", "international").await;
    lead(
        &h,
        &w,
        "UK 0",
        Some(uk),
        Some("GB"),
        Some("+447400123500"),
        None,
    )
    .await;
    h.clock.set(noon_utc() + chrono::Duration::minutes(45));
    let (st, _) = send(&h, Method::POST, "/api/sales/today/top-up", w.rep_b, None).await;
    assert_eq!(st, StatusCode::ACCEPTED);
    run_jobs(&h).await;
    assert_eq!(owned_names(&h, w.rep_b).await, ["UK 0"]);
    let (_, today) = send(&h, Method::GET, "/api/sales/today", w.rep_b, None).await;
    assert_eq!(today["none_left"], Value::Null, "{today}");
}

// ---------------------------------------------------------------------------------------------
// Reshuffle
// ---------------------------------------------------------------------------------------------

async fn five_misses(h: &Harness, who: UserId, p: SalesPersonId) {
    for d in [7, 9, 11, 15, 17] {
        h.clock.set(ist((2026, 12, d), 10, 0));
        let (st, r) = send(
            h,
            Method::POST,
            &format!("/api/sales/people/{p}/wrap-up"),
            who,
            Some(json!({ "source": "phone", "connected": false })),
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{r}");
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn reshuffle_stays_in_the_market_and_goes_cold_when_nobody_is_left(pool: PgPool) {
    let h = harness(pool).await;
    let w = world(&h).await;
    // Ravi and Asha India, Rina International.
    let asha = fx::sales_user(
        &h.studio,
        "Asha SDR",
        "asha.sdr@xperie.nz",
        h.roles.sales_rep,
    )
    .await
    .unwrap();
    let (st, _) = set_rep(&h, &w, w.rep_b, json!("international"), 50, "Europe/London").await;
    assert_eq!(st, StatusCode::OK);
    let sana = lead(
        &h,
        &w,
        "Sana",
        Some(w.list_hot),
        Some("IN"),
        Some("+919800000401"),
        Some(w.rep_a),
    )
    .await;
    five_misses(&h, w.rep_a, sana).await;
    run_jobs(&h).await;
    assert_eq!(
        owner_of(&h, sana).await,
        Some(asha.as_uuid()),
        "the other India SDR"
    );

    // An International lead of Rina's with nobody else International: it stays, parked (COLD).
    let tom = lead(
        &h,
        &w,
        "Tom",
        None,
        Some("GB"),
        Some("+447400123600"),
        Some(w.rep_b),
    )
    .await;
    five_misses(&h, w.rep_b, tom).await;
    run_jobs(&h).await;
    let (owner, parked, reshuffled): (Option<Uuid>, bool, bool) = sqlx::query_as(
        "select owner_id, parked_at is not null, reshuffled_at is not null \
         from app.sales_people where id = $1",
    )
    .bind(tom.as_uuid())
    .fetch_one(&h.db.admin)
    .await
    .unwrap();
    assert_eq!(
        (owner, parked, reshuffled),
        (Some(w.rep_b.as_uuid()), true, false),
        "never to an India SDR"
    );
}

// ---------------------------------------------------------------------------------------------
// By hand: one lead, in bulk; cover and hand-over
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn giving_a_lead_to_the_other_markets_sdr_needs_a_confirm(pool: PgPool) {
    let h = harness(pool).await;
    let w = world(&h).await;
    two_markets(&h, &w).await;
    h.clock.set(noon_utc());
    let tom = lead(&h, &w, "Tom", None, Some("GB"), Some("+447400123700"), None).await;
    let (st, b) = send(
        &h,
        Method::POST,
        "/api/sales/assign",
        w.lead,
        Some(json!({ "person_ids": [tom], "to": w.rep_a })),
    )
    .await;
    assert_eq!(st, StatusCode::CONFLICT, "{b}");
    assert_eq!(b["code"], "other_market");
    assert_eq!(
        b["message"],
        "This lead is International. Give it to Ravi Rep (India)?"
    );
    assert_eq!(owner_of(&h, tom).await, None);
    let (st, b) = send(
        &h,
        Method::POST,
        "/api/sales/assign",
        w.lead,
        Some(json!({ "person_ids": [tom], "to": w.rep_a, "other_market_ok": true })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    assert_eq!(owner_of(&h, tom).await, Some(w.rep_a.as_uuid()));
    // To the SDR of its own market: no question.
    let (st, _) = send(
        &h,
        Method::POST,
        "/api/sales/assign",
        w.lead,
        Some(json!({ "person_ids": [tom], "to": w.rep_b })),
    )
    .await;
    assert_eq!(st, StatusCode::OK);

    // In bulk: the dry run says how many, and the change waits for the confirm.
    let uk2 = lead(&h, &w, "Uma", None, Some("GB"), Some("+447400123701"), None).await;
    let ind = lead(&h, &w, "Ira", None, Some("IN"), Some("+919800000701"), None).await;
    let body = |ok: bool, dry: bool| {
        json!({
            "ids": [tom, uk2, ind],
            "change": { "kind": "owner", "user_id": w.rep_a, "other_market_ok": ok },
            "dry_run": dry,
        })
    };
    let (st, b) = send(
        &h,
        Method::POST,
        "/api/sales/people/bulk",
        w.lead,
        Some(body(false, true)),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    assert_eq!(b["other_market"]["count"], 2, "{b}");
    assert_eq!(
        b["other_market"]["message"],
        "2 of these 3 leads are International. Give them to Ravi Rep (India)?"
    );
    let (st, b) = send(
        &h,
        Method::POST,
        "/api/sales/people/bulk",
        w.lead,
        Some(body(false, false)),
    )
    .await;
    assert_eq!(
        (st, &b["code"]),
        (StatusCode::CONFLICT, &json!("other_market")),
        "{b}"
    );
    assert_eq!(owner_of(&h, ind).await, None, "nothing changed");
    let (st, b) = send(
        &h,
        Method::POST,
        "/api/sales/people/bulk",
        w.lead,
        Some(body(true, false)),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    assert_eq!(owner_of(&h, uk2).await, Some(w.rep_a.as_uuid()));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn cover_and_hand_over_stay_in_the_market(pool: PgPool) {
    let h = harness(pool).await;
    let w = world(&h).await;
    two_markets(&h, &w).await;
    h.clock.set(noon_utc());
    let (st, b) = send(
        &h,
        Method::POST,
        "/api/sales/cover",
        w.lead,
        Some(json!({
            "covered_rep": w.rep_a, "covering_rep": w.rep_b,
            "from_on": "2026-12-22", "to_on": "2026-12-23"
        })),
    )
    .await;
    assert_eq!(
        (st, &b["error"]),
        (StatusCode::UNPROCESSABLE_ENTITY, &json!("other_market")),
        "{b}"
    );

    // Ravi leaves with an India lead and an International one (given by hand earlier).
    let ira = lead(
        &h,
        &w,
        "Ira",
        None,
        Some("IN"),
        Some("+919800000801"),
        Some(w.rep_a),
    )
    .await;
    let tom = lead(
        &h,
        &w,
        "Tom",
        None,
        Some("GB"),
        Some("+447400123801"),
        Some(w.rep_a),
    )
    .await;
    let asha = fx::sales_user(
        &h.studio,
        "Asha SDR",
        "asha.sdr@xperie.nz",
        h.roles.sales_rep,
    )
    .await
    .unwrap();
    let (st, b) = send(
        &h,
        Method::POST,
        &format!("/api/sales/reps/{}/hand-over", w.rep_a),
        w.lead,
        Some(json!({ "to": [asha] })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    assert_eq!(owner_of(&h, ira).await, Some(asha.as_uuid()));
    assert_eq!(
        owner_of(&h, tom).await,
        Some(w.rep_a.as_uuid()),
        "nobody International chosen"
    );
    assert_eq!(
        b["kept"],
        json!([{ "market": "international", "people": 1 }])
    );
}

// ---------------------------------------------------------------------------------------------
// The sales manager changes a market
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_sdr_who_changes_market_keeps_worked_leads_and_returns_fresh_ones(pool: PgPool) {
    let h = harness(pool).await;
    let w = world(&h).await;
    h.clock.set(noon_utc());
    let fresh = lead(
        &h,
        &w,
        "Fresh",
        Some(w.list_hot),
        Some("IN"),
        Some("+919800000901"),
        Some(w.rep_a),
    )
    .await;
    let worked = lead(
        &h,
        &w,
        "Worked",
        Some(w.list_hot),
        Some("IN"),
        Some("+919800000902"),
        Some(w.rep_a),
    )
    .await;
    sqlx::query(
        "update app.sales_people set status = 'CB', follow_up_on = '2026-12-22' where id = $1",
    )
    .bind(worked.as_uuid())
    .execute(&h.db.admin)
    .await
    .unwrap();
    let (st, b) = set_rep(&h, &w, w.rep_a, json!("international"), 50, "Europe/London").await;
    assert_eq!(st, StatusCode::OK, "{b}");
    assert_eq!(b["returned_to_pool"], 1);
    assert_eq!(owner_of(&h, fresh).await, None, "back to India's pool");
    assert_eq!(market_of(&h, fresh).await, "india");
    assert_eq!(owner_of(&h, worked).await, Some(w.rep_a.as_uuid()));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_leads_market_changed_by_the_manager(pool: PgPool) {
    let h = harness(pool).await;
    let w = world(&h).await;
    two_markets(&h, &w).await;
    h.clock.set(noon_utc());
    let fresh = lead(
        &h,
        &w,
        "Fresh",
        Some(w.list_hot),
        None,
        Some("+447400124001"),
        Some(w.rep_a),
    )
    .await;
    let worked = lead(
        &h,
        &w,
        "Worked",
        Some(w.list_hot),
        None,
        Some("+447400124002"),
        Some(w.rep_a),
    )
    .await;
    sqlx::query(
        "update app.sales_people set status = 'CB', follow_up_on = '2026-12-22' where id = $1",
    )
    .bind(worked.as_uuid())
    .execute(&h.db.admin)
    .await
    .unwrap();
    let path = |p: SalesPersonId| format!("/api/sales/people/{p}/market");
    // Only the sales manager or an Admin.
    let (st, _) = send(
        &h,
        Method::POST,
        &path(fresh),
        w.rep_a,
        Some(json!({ "market": "international" })),
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    // Never called: back to the new market's fresh pool.
    let (st, b) = send(
        &h,
        Method::POST,
        &path(fresh),
        w.lead,
        Some(json!({ "market": "international" })),
    )
    .await;
    assert_eq!(
        (st, &b["outcome"]),
        (StatusCode::OK, &json!("to_pool")),
        "{b}"
    );
    assert_eq!(
        (
            market_of(&h, fresh).await.as_str(),
            owner_of(&h, fresh).await
        ),
        ("international", None)
    );
    // Worked: the dry run asks who; without an answer it is refused; an India SDR is refused.
    let (_, b) = send(
        &h,
        Method::POST,
        &path(worked),
        w.lead,
        Some(json!({ "market": "international", "dry_run": true })),
    )
    .await;
    assert_eq!(b["outcome"], "ask_who", "{b}");
    let (st, b) = send(
        &h,
        Method::POST,
        &path(worked),
        w.lead,
        Some(json!({ "market": "international" })),
    )
    .await;
    assert_eq!(
        (st, &b["code"]),
        (StatusCode::UNPROCESSABLE_ENTITY, &json!("choose_sdr")),
        "{b}"
    );
    let (st, b) = send(
        &h,
        Method::POST,
        &path(worked),
        w.lead,
        Some(json!({ "market": "international", "to": w.rep_a })),
    )
    .await;
    assert_eq!(
        (st, &b["code"]),
        (StatusCode::UNPROCESSABLE_ENTITY, &json!("not_in_market")),
        "{b}"
    );
    let (st, b) = send(
        &h,
        Method::POST,
        &path(worked),
        w.lead,
        Some(json!({ "market": "international", "to": w.rep_b })),
    )
    .await;
    assert_eq!(
        (st, &b["outcome"]),
        (StatusCode::OK, &json!("given")),
        "{b}"
    );
    assert_eq!(owner_of(&h, worked).await, Some(w.rep_b.as_uuid()));
    // Its history stays.
    let entries: i64 = sqlx::query_scalar(
        "select count(*) from app.sales_timeline where person_id = $1 and kind = 'owner'",
    )
    .bind(worked.as_uuid())
    .fetch_one(&h.db.admin)
    .await
    .unwrap();
    assert_eq!(entries, 1);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_lists_market_changed_moves_its_leads_when_ticked(pool: PgPool) {
    let h = harness(pool).await;
    let w = world(&h).await;
    two_markets(&h, &w).await;
    h.clock.set(noon_utc());
    let uk = list_of(&h, &w, "Wrongly India", "india").await;
    let a = lead(&h, &w, "A", Some(uk), None, Some("+447400125001"), None).await;
    let b_ = lead(
        &h,
        &w,
        "B",
        Some(uk),
        None,
        Some("+447400125002"),
        Some(w.rep_a),
    )
    .await;
    let c = lead(
        &h,
        &w,
        "C",
        Some(uk),
        None,
        Some("+447400125003"),
        Some(w.rep_a),
    )
    .await;
    sqlx::query(
        "update app.sales_people set status = 'CB', follow_up_on = '2026-12-22' where id = $1",
    )
    .bind(c.as_uuid())
    .execute(&h.db.admin)
    .await
    .unwrap();
    let path = format!("/api/sales/lists/{uk}/market");
    let (st, b) = send(
        &h,
        Method::POST,
        &path,
        w.lead,
        Some(json!({ "market": "international", "dry_run": true })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    assert_eq!(
        (&b["leads"], &b["to_pool"], &b["ask_who"]),
        (&json!(3), &json!(1), &json!(1)),
        "{b}"
    );
    let (st, b) = send(
        &h,
        Method::POST,
        &path,
        w.lead,
        Some(json!({ "market": "international" })),
    )
    .await;
    assert_eq!(
        (st, &b["code"]),
        (StatusCode::UNPROCESSABLE_ENTITY, &json!("choose_sdr")),
        "{b}"
    );
    let (st, b) = send(
        &h,
        Method::POST,
        &path,
        w.lead,
        Some(json!({ "market": "international", "to": w.rep_b })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    assert_eq!(b["moved"], 3);
    for p in [a, b_, c] {
        assert_eq!(market_of(&h, p).await, "international");
    }
    assert_eq!(owner_of(&h, a).await, None);
    assert_eq!(owner_of(&h, b_).await, None, "never called: the fresh pool");
    assert_eq!(owner_of(&h, c).await, Some(w.rep_b.as_uuid()));
    // Unticked: only the list changes.
    let path = format!("/api/sales/lists/{}/market", w.list_cold);
    let d = lead(
        &h,
        &w,
        "D",
        Some(w.list_cold),
        Some("IN"),
        Some("+919800001001"),
        None,
    )
    .await;
    let (st, _) = send(
        &h,
        Method::POST,
        &path,
        w.lead,
        Some(json!({ "market": "international", "move_leads": false })),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(market_of(&h, d).await, "india");
    // A new lead on that list now arrives International.
    let e = lead(&h, &w, "E", Some(w.list_cold), Some("IN"), None, None).await;
    assert_eq!(market_of(&h, e).await, "international");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn lead_preferences_narrow_only_within_the_market(pool: PgPool) {
    let h = harness(pool).await;
    let w = world(&h).await;
    let uk = list_of(&h, &w, "Apollo UK", "international").await;
    let body = |takes: Value| {
        json!({
            "day": { "target": 50, "working_days": [1, 2, 3, 4, 5], "time_zone": "Asia/Kolkata" },
            "takes": takes, "away": [], "market": "india"
        })
    };
    let path = format!("/api/sales/reps/{}/day", w.rep_a);
    let put = |b: Value| send(&h, Method::PUT, &path, w.lead, Some(b));
    let (st, b) = put(body(json!({ "countries": ["GB"] }))).await;
    assert_eq!(
        (st, &b["error"]),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            &json!("country_not_in_market")
        )
    );
    let (st, b) = put(body(json!({ "list_ids": [uk] }))).await;
    assert_eq!(
        (st, &b["error"]),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            &json!("list_not_in_market")
        )
    );
    let (st, b) = put(body(
        json!({ "countries": ["IN"], "list_ids": [w.list_hot] }),
    ))
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
}

// ---------------------------------------------------------------------------------------------
// The hand-off at DC: one closer per market
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn dc_goes_to_the_closer_of_the_leads_market(pool: PgPool) {
    let h = harness(pool).await;
    let w = world(&h).await;
    two_markets(&h, &w).await;
    let closer_in = fx::sales_user(
        &h.studio,
        "India Closer",
        "closer.in@xperie.nz",
        h.roles.sales_lead,
    )
    .await
    .unwrap();
    let closer_intl = fx::sales_user(
        &h.studio,
        "Intl Closer",
        "closer.intl@xperie.nz",
        h.roles.sales_lead,
    )
    .await
    .unwrap();
    let (st, b) = send(
        &h,
        Method::PUT,
        "/api/sales/settings/follow-ups",
        w.lead,
        Some(json!({
            "later_today_hours": 3,
            "whatsapp_template": "cgi_call_followup",
            "closer_id": closer_in,
            "international_closer_id": closer_intl,
        })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    assert_eq!(b["international_closer_id"], json!(closer_intl));
    let tom = lead(
        &h,
        &w,
        "Tom",
        None,
        Some("GB"),
        Some("+447400126001"),
        Some(w.rep_b),
    )
    .await;
    let ira = lead(
        &h,
        &w,
        "Ira",
        None,
        Some("IN"),
        Some("+919800001101"),
        Some(w.rep_a),
    )
    .await;
    // Both had their discovery call booked.
    for p in [tom, ira] {
        sqlx::query(
            "update app.sales_people set status = 'MS', lane = 'meeting', \
               meeting_at = '2026-12-21T09:00:00Z' where id = $1",
        )
        .bind(p.as_uuid())
        .execute(&h.db.admin)
        .await
        .unwrap();
    }
    h.clock.set(ist((2026, 12, 21), 16, 0));
    for (p, who) in [(tom, w.rep_b), (ira, w.rep_a)] {
        let (st, b) = send(
            &h,
            Method::POST,
            &format!("/api/sales/people/{p}/status"),
            who,
            Some(json!({ "code": "DC" })),
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{b}");
    }
    run_jobs(&h).await;
    assert_eq!(owner_of(&h, tom).await, Some(closer_intl.as_uuid()));
    assert_eq!(owner_of(&h, ira).await, Some(closer_in.as_uuid()));
}

// ---------------------------------------------------------------------------------------------
// Calling hours
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn today_holds_back_a_call_outside_9_to_19_in_the_leads_time(pool: PgPool) {
    let h = harness(pool).await;
    let w = world(&h).await;
    // Two due leads of Ravi's: one in London, one in India. 10:00 in India is 04:30 in London.
    let tom = lead(
        &h,
        &w,
        "Tom London",
        None,
        Some("GB"),
        Some("+447400127001"),
        Some(w.rep_a),
    )
    .await;
    let ira = lead(
        &h,
        &w,
        "Ira Pune",
        None,
        Some("IN"),
        Some("+919800001201"),
        Some(w.rep_a),
    )
    .await;
    for p in [tom, ira] {
        sqlx::query(
            "update app.sales_people set status = 'CB', follow_up_on = '2026-12-21' where id = $1",
        )
        .bind(p.as_uuid())
        .execute(&h.db.admin)
        .await
        .unwrap();
    }
    // An LA number settles the zone by its area code.
    let la = lead(
        &h,
        &w,
        "Lee LA",
        None,
        Some("US"),
        Some("+14155550100"),
        Some(w.rep_a),
    )
    .await;
    sqlx::query("update app.sales_people set status = 'CB', follow_up_on = '2026-12-21', time_zone = 'America/New_York' where id = $1")
        .bind(la.as_uuid())
        .execute(&h.db.admin)
        .await
        .unwrap();
    h.clock.set(ist((2026, 12, 21), 10, 0));
    let (st, today) = send(&h, Method::GET, "/api/sales/today", w.rep_a, None).await;
    assert_eq!(st, StatusCode::OK, "{today}");
    let due: Vec<&Value> = today["sections"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["key"] == "due")
        .unwrap()["items"]
        .as_array()
        .unwrap()
        .iter()
        .collect();
    // India first; the held-back leads last.
    assert_eq!(due[0]["name"], "Ira Pune", "{today}");
    assert_eq!(due[0]["calls_from"], Value::Null);
    let tom_row = due.iter().find(|i| i["name"] == "Tom London").unwrap();
    assert_eq!(tom_row["calls_from"], "2026-12-21T09:00:00Z", "{tom_row}");
    assert!(
        tom_row["reason"]
            .as_str()
            .unwrap()
            .ends_with("calls from 14:30 your time"),
        "{tom_row}"
    );
    assert_eq!(tom_row["local_time"], "04:30");
    // 04:30 UTC is 20:30 the evening before in Los Angeles: tomorrow 09:00 LA is 22:30 India.
    let la_row = due.iter().find(|i| i["name"] == "Lee LA").unwrap();
    assert_eq!(la_row["local_time"], "20:30", "{la_row}");
    assert_eq!(la_row["calls_from"], "2026-12-21T17:00:00Z", "{la_row}");
}

// ---------------------------------------------------------------------------------------------
// Market on arrival: an import chooses, Apollo suggests
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_import_chooses_its_lists_market_and_apollo_suggests_one(pool: PgPool) {
    use super::imports::{apollo_contact, apollo_list, big_csv, setup};
    use api::sales_deps::apollo::ApolloDeps;
    use providers::apollo::FakeApollo;
    use std::sync::Arc;

    let mut uk = apollo_contact(
        900,
        "uk.buyer@apolloco.example",
        Some("+44 7400 123456".into()),
    );
    uk["country"] = json!("United Kingdom");
    let stray = apollo_contact(
        901,
        "in.buyer@apolloco.example",
        Some("+91 98760 29001".into()),
    );
    let fake = FakeApollo::new()
        .with_list("l1", "Pune furniture", apollo_list(3, "a"))
        .with_list("l2", "UK retail", vec![uk, stray]);
    let l = setup(pool)
        .await
        .with_apollo(ApolloDeps::with_client(Arc::new(fake)));
    // India only: India; anything else: International.
    let (st, p1) = l.preview_apollo(&l.lead, "l1").await;
    assert_eq!(st, StatusCode::OK, "{p1}");
    assert_eq!(p1["suggested_market"], "india");
    let (_, p2) = l.preview_apollo(&l.lead, "l2").await;
    assert_eq!(p2["suggested_market"], "international", "{p2}");
    // The market must be chosen.
    let token = p2["token"].as_str().unwrap();
    let (st, e) = l
        .call(
            Method::POST,
            "/api/sales/imports",
            &l.lead,
            Some(json!({ "token": token, "list_name": "UK retail" })),
        )
        .await;
    assert_eq!(
        (st, &e["error"]),
        (StatusCode::UNPROCESSABLE_ENTITY, &json!("market_required"))
    );
    let (st, e) = l
        .call(
            Method::POST,
            "/api/sales/imports",
            &l.lead,
            Some(json!({ "token": token, "list_name": "UK retail", "market": "international" })),
        )
        .await;
    assert_eq!(st, StatusCode::ACCEPTED, "{e}");
    l.run_jobs().await;
    let (_, v) = l.get(&format!("/api/sales/imports/{token}"), &l.lead).await;
    assert_eq!(v["state"], "done", "{v}");
    assert_eq!(v["market"], "international");
    // The +91 lead in the UK list is flagged on the import's page, not moved; the import names its
    // list, so "See them" opens only that list's misfits.
    assert_eq!(v["market_misfits"], 1, "{v}");
    let list_id = v["list_id"]
        .as_str()
        .expect("the import names its list")
        .to_string();
    assert_eq!(
        l.count(&format!(
            "select count(*) from app.sales_lists where id = '{list_id}' and name = 'UK retail'"
        ))
        .await,
        1
    );
    assert_eq!(
        l.count("select count(*) from app.sales_people where market = 'international'")
            .await,
        2
    );

    // A sheet has no suggestion; a list of that name in the other market is refused.
    let (st, p3) = l.upload(&l.lead, "sheet.csv", big_csv(2)).await;
    assert_eq!(st, StatusCode::OK, "{p3}");
    assert_eq!(p3["suggested_market"], Value::Null);
    let (st, e) = l
        .call(
            Method::POST,
            "/api/sales/imports",
            &l.lead,
            Some(json!({ "token": p3["token"], "list_name": "UK retail", "market": "india" })),
        )
        .await;
    assert_eq!(
        (st, &e["error"]),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            &json!("list_in_other_market")
        )
    );
}

// ---------------------------------------------------------------------------------------------
// Templates, the Inbox, the board and the numbers
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn templates_are_offered_to_their_market_only(pool: PgPool) {
    let h = harness(pool).await;
    let w = world(&h).await;
    h.clock.set(noon_utc());
    let (st, b) = send(
        &h,
        Method::PUT,
        "/api/sales/whatsapp/templates",
        w.lead,
        Some(json!({ "templates": [
            { "name": "hello_in", "language": "en", "label": "Hello India", "preview": "Hi", "market": "india" },
            { "name": "hello_intl", "language": "en", "label": "Hello abroad", "preview": "Hi", "market": "international" },
            { "name": "hello_all", "language": "en", "label": "Hello", "preview": "Hi" }
        ] })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    let tom = lead(
        &h,
        &w,
        "Tom",
        None,
        Some("GB"),
        Some("+447400128001"),
        Some(w.rep_a),
    )
    .await;
    let (st, t) = send(
        &h,
        Method::GET,
        &format!("/api/sales/whatsapp/{tom}"),
        w.rep_a,
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{t}");
    let mut names: Vec<&str> = t["templates"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    names.sort();
    assert_eq!(names, ["hello_all", "hello_intl"], "{t}");
    let (st, e) = send(
        &h,
        Method::POST,
        &format!("/api/sales/whatsapp/{tom}/send"),
        w.rep_a,
        Some(json!({ "template": "hello_in" })),
    )
    .await;
    assert_eq!(
        (st, &e["error"]),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            &json!("template_not_for_market")
        ),
        "{e}"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_unknown_caller_is_seen_by_their_markets_side(pool: PgPool) {
    let h = harness(pool).await;
    let w = world(&h).await;
    two_markets(&h, &w).await;
    h.clock.set(noon_utc());
    // A missed call from a UK number and one from an Indian number, nobody's.
    let mut c = h.db.admin.acquire().await.unwrap();
    let uk = db::sales::calling::inbound::unknown_caller(
        &mut c,
        w.studio,
        "+447400129001",
        Some("GB"),
        Some("Europe/London"),
        noon_utc(),
    )
    .await
    .unwrap();
    let ind = db::sales::calling::inbound::unknown_caller(
        &mut c,
        w.studio,
        "+919800001301",
        Some("IN"),
        Some("Asia/Kolkata"),
        noon_utc(),
    )
    .await
    .unwrap();
    sqlx::query("update app.sales_people set needs_call_at = $1, needs_call_last_at = $1 where id = any($2)")
        .bind(noon_utc())
        .bind(vec![uk.as_uuid(), ind.as_uuid()])
        .execute(&mut *c)
        .await
        .unwrap();
    drop(c);
    assert_eq!(market_of(&h, uk).await, "international");
    assert_eq!(market_of(&h, ind).await, "india");
    let names = |b: &Value| -> Vec<String> {
        b["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| i["person_id"].as_str().unwrap().to_string())
            .collect()
    };
    let (st, a) = send(&h, Method::GET, "/api/sales/inbox", w.rep_a, None).await;
    assert_eq!(st, StatusCode::OK, "{a}");
    assert_eq!(
        names(&a),
        [ind.to_string()],
        "Ravi (India) sees the Indian caller"
    );
    let (_, b) = send(&h, Method::GET, "/api/sales/inbox", w.rep_b, None).await;
    assert_eq!(
        names(&b),
        [uk.to_string()],
        "Rina (International) sees the UK caller"
    );
    // Nor can Ravi claim the UK one.
    let (st, _) = send(
        &h,
        Method::POST,
        &format!("/api/sales/inbox/{uk}/claim"),
        w.rep_a,
        Some(json!({})),
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    let (st, r) = send(
        &h,
        Method::POST,
        &format!("/api/sales/inbox/{uk}/claim"),
        w.rep_b,
        Some(json!({})),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{r}");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_board_and_the_numbers_are_split_by_market(pool: PgPool) {
    let h = harness(pool).await;
    let w = world(&h).await;
    two_markets(&h, &w).await;
    h.clock.set(noon_utc());
    let ira = lead(
        &h,
        &w,
        "Ira",
        None,
        Some("IN"),
        Some("+919800001401"),
        Some(w.rep_a),
    )
    .await;
    let tom = lead(
        &h,
        &w,
        "Tom",
        None,
        Some("GB"),
        Some("+447400130001"),
        Some(w.rep_b),
    )
    .await;
    let mut c = h.db.admin.acquire().await.unwrap();
    fx::call(
        &mut c,
        ira,
        w.rep_a,
        "answered",
        noon_utc() - chrono::Duration::hours(2),
    )
    .await
    .unwrap();
    for i in 0..2 {
        fx::call(
            &mut c,
            tom,
            w.rep_b,
            "no_answer",
            noon_utc() - chrono::Duration::hours(3 + i),
        )
        .await
        .unwrap();
    }
    drop(c);
    let (st, board) = send(&h, Method::GET, "/api/sales/board", w.lead, None).await;
    assert_eq!(st, StatusCode::OK, "{board}");
    let markets: Vec<&Value> = board["reps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| &r["market"])
        .collect();
    // India first, then International, then nobody's.
    assert_eq!(markets[0], "india", "{board}");
    assert_eq!(markets[1], "international", "{board}");

    let (st, n) = send(
        &h,
        Method::GET,
        "/api/sales/numbers?by=rep&from=2026-12-21&to=2026-12-21",
        w.lead,
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{n}");
    let sections = n["sections"].as_array().unwrap();
    let india = sections.iter().find(|s| s["market"] == "india").unwrap();
    let intl = sections
        .iter()
        .find(|s| s["market"] == "international")
        .unwrap();
    assert_eq!(india["totals"]["dials"], 1, "{n}");
    assert_eq!(intl["totals"]["dials"], 2, "{n}");
    assert_eq!(intl["keys"], json!([w.rep_b.to_string()]));
    assert_eq!(n["totals"]["dials"], 3);
    // One market at a time.
    let (_, only) = send(
        &h,
        Method::GET,
        "/api/sales/numbers?by=week&from=2026-12-21&to=2026-12-21&market=international",
        w.lead,
        None,
    )
    .await;
    assert_eq!(only["totals"]["dials"], 2, "{only}");
    assert_eq!(only["market"], "international");
}

// ---------------------------------------------------------------------------------------------
// Review round 1 (23 Dec 2026)
// ---------------------------------------------------------------------------------------------

/// A note, a WhatsApp or an email by `who` on `p`'s Activity (not a call).
async fn worked_by(h: &Harness, w: &SalesWorld, p: SalesPersonId, who: UserId, kind: &str) {
    sqlx::query(
        "insert into app.sales_timeline (studio_id, person_id, at, actor_id, kind, summary, data) \
         values ($1, $2, $3, $4, $5, 'Worked', '{}'::jsonb)",
    )
    .bind(w.studio.as_uuid())
    .bind(p.as_uuid())
    .bind(noon_utc() - chrono::Duration::hours(1))
    .bind(who.as_uuid())
    .bind(kind)
    .execute(&h.db.admin)
    .await
    .unwrap();
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn bringing_back_a_parked_lead_to_the_other_markets_sdr_asks_first(pool: PgPool) {
    let h = harness(pool).await;
    let w = world(&h).await;
    two_markets(&h, &w).await;
    h.clock.set(noon_utc());
    let ira = lead(
        &h,
        &w,
        "Ira",
        None,
        Some("IN"),
        Some("+919800001501"),
        Some(w.rep_a),
    )
    .await;
    sqlx::query("update app.sales_people set parked_at = $2, tries = 5 where id = $1")
        .bind(ira.as_uuid())
        .bind(noon_utc() - chrono::Duration::days(1))
        .execute(&h.db.admin)
        .await
        .unwrap();
    let body = |ok: bool| json!({ "person_ids": [ira], "to": w.rep_b, "other_market_ok": ok });
    let (st, b) = send(
        &h,
        Method::POST,
        "/api/sales/parked/bring-back",
        w.lead,
        Some(body(false)),
    )
    .await;
    assert_eq!(
        (st, &b["code"]),
        (StatusCode::CONFLICT, &json!("other_market")),
        "{b}"
    );
    assert_eq!(
        b["message"],
        "This lead is India. Give it to Rina Rep (International)?"
    );
    assert_eq!(
        owner_of(&h, ira).await,
        Some(w.rep_a.as_uuid()),
        "nothing moved"
    );
    let (st, b) = send(
        &h,
        Method::POST,
        "/api/sales/parked/bring-back",
        w.lead,
        Some(body(true)),
    )
    .await;
    assert_eq!((st, &b["count"]), (StatusCode::OK, &json!(1)), "{b}");
    assert_eq!(owner_of(&h, ira).await, Some(w.rep_b.as_uuid()));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_new_lead_for_the_other_markets_sdr_asks_first_and_adds_nothing(pool: PgPool) {
    let h = harness(pool).await;
    let w = world(&h).await;
    two_markets(&h, &w).await;
    h.clock.set(noon_utc());
    let body = |name: &str, phone: &str, to: UserId, ok: bool| {
        json!({
            "name": name,
            "phones": [{ "raw": phone, "is_main": true }],
            "owner_id": to,
            "other_market_ok": ok,
        })
    };
    let count = |name: &'static str| {
        let db = h.db.admin.clone();
        async move {
            sqlx::query_scalar::<_, i64>("select count(*) from app.sales_people where name = $1")
                .bind(name)
                .fetch_one(&db)
                .await
                .unwrap()
        }
    };
    let (st, b) = send(
        &h,
        Method::POST,
        "/api/sales/people",
        w.lead,
        Some(body("Tom Hand", "+44 7400 123900", w.rep_a, false)),
    )
    .await;
    assert_eq!(
        (st, &b["code"]),
        (StatusCode::CONFLICT, &json!("other_market")),
        "{b}"
    );
    assert_eq!(
        b["message"],
        "This lead is International. Give it to Ravi Rep (India)?"
    );
    assert_eq!(count("Tom Hand").await, 0, "no lead half made");
    let (st, b) = send(
        &h,
        Method::POST,
        "/api/sales/people",
        w.lead,
        Some(body("Tom Hand", "+44 7400 123900", w.rep_a, true)),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{b}");
    let id = SalesPersonId(b["id"].as_str().unwrap().parse().unwrap());
    assert_eq!(owner_of(&h, id).await, Some(w.rep_a.as_uuid()));
    // To the SDR of its own market: no question.
    let (st, b) = send(
        &h,
        Method::POST,
        "/api/sales/people",
        w.lead,
        Some(body("Tim Hand", "+44 7400 123910", w.rep_b, false)),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{b}");
    assert_eq!(count("Tim Hand").await, 1);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_sdr_who_changes_market_keeps_the_leads_they_messaged_or_noted(pool: PgPool) {
    let h = harness(pool).await;
    let w = world(&h).await;
    h.clock.set(noon_utc());
    let mut leads = Vec::new();
    for (i, name) in ["Fresh", "Noted", "Messaged", "Emailed", "Noted by another"]
        .iter()
        .enumerate()
    {
        leads.push(
            lead(
                &h,
                &w,
                name,
                Some(w.list_hot),
                Some("IN"),
                Some(&format!("+91980000160{i}")),
                Some(w.rep_a),
            )
            .await,
        );
    }
    worked_by(&h, &w, leads[1], w.rep_a, "note").await;
    worked_by(&h, &w, leads[2], w.rep_a, "whatsapp").await;
    worked_by(&h, &w, leads[3], w.rep_a, "email").await;
    worked_by(&h, &w, leads[4], w.lead, "note").await;
    let (st, b) = set_rep(&h, &w, w.rep_a, json!("international"), 50, "Europe/London").await;
    assert_eq!(st, StatusCode::OK, "{b}");
    assert_eq!(b["returned_to_pool"], 2, "{b}");
    assert_eq!(
        owned_names(&h, w.rep_a).await,
        ["Emailed", "Messaged", "Noted"]
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_change_of_market_and_a_running_hand_out_wait_for_each_other(pool: PgPool) {
    let h = harness(pool).await;
    let w = world(&h).await;
    let (st, _) = set_rep(&h, &w, w.rep_b, json!("india"), 3, "Asia/Kolkata").await;
    assert_eq!(st, StatusCode::OK);
    let uk = list_of(&h, &w, "Apollo UK", "international").await;
    for i in 0..3 {
        lead(
            &h,
            &w,
            &format!("India {i}"),
            Some(w.list_hot),
            Some("IN"),
            Some(&format!("+91980000170{i}")),
            None,
        )
        .await;
        lead(
            &h,
            &w,
            &format!("UK {i}"),
            Some(uk),
            Some("GB"),
            Some(&format!("+44740012370{i}")),
            None,
        )
        .await;
    }
    h.clock.set(noon_utc());
    // The sales manager makes Rina International; her change is not committed yet when a
    // hand-out for Rina starts.
    let (locked_tx, locked_rx) = tokio::sync::oneshot::channel::<()>();
    let (go_tx, go_rx) = tokio::sync::oneshot::channel::<()>();
    let db = h.state.db.clone();
    let (studio, lead_user, rina) = (w.studio, w.lead, w.rep_b);
    let change = tokio::spawn(async move {
        db::tx::with_user(&db, lead_user, async |c| {
            db::sales::markets::set_rep_market(
                c,
                studio,
                lead_user,
                rina,
                domain::sales::market::Market::International,
                noon_utc(),
            )
            .await?;
            let _ = locked_tx.send(());
            let _ = go_rx.await;
            Ok::<_, sqlx::Error>(())
        })
        .await
        .unwrap();
    });
    locked_rx.await.unwrap();
    let db = h.state.db.clone();
    let hand_out = tokio::spawn(async move {
        db::sales::with_system(&db, studio, async |c| {
            db::sales::day::topup::top_up(c, studio, &[rina], noon_utc(), false).await
        })
        .await
        .unwrap()
    });
    tokio::time::sleep(std::time::Duration::from_millis(400)).await;
    assert!(
        !hand_out.is_finished(),
        "the hand-out waits for the change of market"
    );
    go_tx.send(()).unwrap();
    change.await.unwrap();
    hand_out.await.unwrap();
    assert_eq!(
        owned_names(&h, w.rep_b).await,
        ["UK 0", "UK 1", "UK 2"],
        "the market she works now"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_sdr_made_sales_manager_loses_their_market(pool: PgPool) {
    let h = harness(pool).await;
    let w = world(&h).await;
    sqlx::query("update app.sales_grants set role_id = $2 where user_id = $1")
        .bind(w.rep_b.as_uuid())
        .bind(w.roles.sales_lead.as_uuid())
        .execute(&h.db.admin)
        .await
        .unwrap();
    let (_, reps) = send(&h, Method::GET, "/api/sales/reps", w.lead, None).await;
    let market = |id: UserId| {
        reps["reps"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["user_id"] == json!(id))
            .map(|r| r["market"].clone())
    };
    assert_eq!(market(w.rep_b), Some(Value::Null), "{reps}");
    assert_eq!(market(w.rep_a), Some(json!("india")), "{reps}");
    // No hand-out for her until she is given one again.
    for i in 0..3 {
        lead(
            &h,
            &w,
            &format!("India {i}"),
            Some(w.list_hot),
            Some("IN"),
            Some(&format!("+91980000180{i}")),
            None,
        )
        .await;
    }
    h.clock.set(noon_utc());
    run_jobs(&h).await;
    assert!(owned_names(&h, w.rep_b).await.is_empty());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_sdr_with_no_market_matches_no_market(pool: PgPool) {
    let h = harness(pool).await;
    let w = world(&h).await;
    h.clock.set(noon_utc());
    sqlx::query("delete from app.sales_rep_markets where user_id = $1")
        .bind(w.rep_b.as_uuid())
        .execute(&h.db.admin)
        .await
        .unwrap();
    let ira = lead(&h, &w, "Ira", None, Some("IN"), Some("+919800001901"), None).await;
    // Given by hand: the question.
    let (st, b) = send(
        &h,
        Method::POST,
        "/api/sales/assign",
        w.lead,
        Some(json!({ "person_ids": [ira], "to": w.rep_b })),
    )
    .await;
    assert_eq!(
        (st, &b["code"]),
        (StatusCode::CONFLICT, &json!("other_market")),
        "{b}"
    );
    assert_eq!(
        b["message"],
        "This lead is India. Give it to Rina Rep (no market yet)?"
    );
    assert_eq!(b["rep_market"], Value::Null);
    // The sales manager (no market) takes it without one.
    let (st, b) = send(
        &h,
        Method::POST,
        "/api/sales/assign",
        w.lead,
        Some(json!({ "person_ids": [ira], "to": w.lead })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    // Cover and hand-over: she takes nothing.
    let (st, b) = send(
        &h,
        Method::POST,
        "/api/sales/cover",
        w.lead,
        Some(json!({
            "covered_rep": w.rep_a, "covering_rep": w.rep_b,
            "from_on": "2026-12-22", "to_on": "2026-12-23"
        })),
    )
    .await;
    assert_eq!(
        (st, &b["error"]),
        (StatusCode::UNPROCESSABLE_ENTITY, &json!("other_market")),
        "{b}"
    );
    let kay = lead(
        &h,
        &w,
        "Kay",
        None,
        Some("IN"),
        Some("+919800001902"),
        Some(w.rep_a),
    )
    .await;
    let (st, b) = send(
        &h,
        Method::POST,
        &format!("/api/sales/reps/{}/hand-over", w.rep_a),
        w.lead,
        Some(json!({ "to": [w.rep_b] })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    assert_eq!(owner_of(&h, kay).await, Some(w.rep_a.as_uuid()));
    assert_eq!(
        b["kept"],
        json!([{ "market": "india", "people": 1 }]),
        "{b}"
    );
    // Nor is she who takes a worked lead whose market changes.
    sqlx::query(
        "update app.sales_people set status = 'CB', follow_up_on = '2026-12-22' where id = $1",
    )
    .bind(kay.as_uuid())
    .execute(&h.db.admin)
    .await
    .unwrap();
    let (st, b) = send(
        &h,
        Method::POST,
        &format!("/api/sales/people/{kay}/market"),
        w.lead,
        Some(json!({ "market": "international", "to": w.rep_b })),
    )
    .await;
    assert_eq!(
        (st, &b["code"]),
        (StatusCode::UNPROCESSABLE_ENTITY, &json!("not_in_market")),
        "{b}"
    );
    // Nor does she see or claim an unknown caller of any market.
    let mut c = h.db.admin.acquire().await.unwrap();
    let caller = db::sales::calling::inbound::unknown_caller(
        &mut c,
        w.studio,
        "+919800001903",
        Some("IN"),
        Some("Asia/Kolkata"),
        noon_utc(),
    )
    .await
    .unwrap();
    sqlx::query(
        "update app.sales_people set needs_call_at = $1, needs_call_last_at = $1 where id = $2",
    )
    .bind(noon_utc())
    .bind(caller.as_uuid())
    .execute(&mut *c)
    .await
    .unwrap();
    drop(c);
    let (st, _) = send(
        &h,
        Method::POST,
        &format!("/api/sales/inbox/{caller}/claim"),
        w.rep_b,
        Some(json!({})),
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    let (st, _) = send(
        &h,
        Method::POST,
        &format!("/api/sales/inbox/{caller}/claim"),
        w.rep_a,
        Some(json!({})),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_number_added_later_never_moves_the_lead(pool: PgPool) {
    let h = harness(pool).await;
    let w = world(&h).await;
    h.clock.set(noon_utc());
    // Arrived with nothing known: India, and a UK number added afterwards changes nothing.
    let later = lead(&h, &w, "Later", None, None, None, Some(w.rep_a)).await;
    assert_eq!(market_of(&h, later).await, "india");
    let mut c = h.db.admin.acquire().await.unwrap();
    fx::phone_for(&mut c, w.studio, later, "+447400124001", true)
        .await
        .unwrap();
    drop(c);
    assert_eq!(market_of(&h, later).await, "india");
    let (st, b) = send(
        &h,
        Method::POST,
        &format!("/api/sales/people/{later}/phones"),
        w.lead,
        Some(json!({ "raw": "+44 7400 124002", "is_main": true })),
    )
    .await;
    assert!(st.is_success(), "{st} {b}");
    assert_eq!(market_of(&h, later).await, "india");
    // Arriving with the number (one transaction): International.
    let tom = lead(&h, &w, "Tom", None, None, Some("+447400124003"), None).await;
    assert_eq!(market_of(&h, tom).await, "international");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_fit_counts_a_valid_main_number_and_the_companys_country(pool: PgPool) {
    let h = harness(pool).await;
    let w = world(&h).await;
    h.clock.set(noon_utc());
    // An India lead whose main number is a UK one that is not valid: it fits.
    let bad = lead(
        &h,
        &w,
        "Bad number",
        Some(w.list_hot),
        None,
        Some("+447400124101"),
        None,
    )
    .await;
    sqlx::query("update app.sales_phones set valid = false where person_id = $1")
        .bind(bad.as_uuid())
        .execute(&h.db.admin)
        .await
        .unwrap();
    // An India lead with no country of its own at a UK company: it does not.
    let mut c = h.db.admin.acquire().await.unwrap();
    let co = fx::company(&mut c, w.studio, None, "London Lamps")
        .await
        .unwrap();
    drop(c);
    sqlx::query("update app.companies set country = 'GB' where id = $1")
        .bind(co.as_uuid())
        .execute(&h.db.admin)
        .await
        .unwrap();
    let at_co = lead(
        &h,
        &w,
        "At a UK company",
        Some(w.list_hot),
        None,
        None,
        None,
    )
    .await;
    sqlx::query("update app.sales_people set company_id = $2 where id = $1")
        .bind(at_co.as_uuid())
        .bind(co.as_uuid())
        .execute(&h.db.admin)
        .await
        .unwrap();
    for (p, fits) in [(bad, true), (at_co, false)] {
        let (st, page) = send(
            &h,
            Method::GET,
            &format!("/api/sales/people/{p}"),
            w.lead,
            None,
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{page}");
        assert_eq!(page["market_fit"], json!(fits), "{page}");
    }
    let (_, table) = send(
        &h,
        Method::GET,
        "/api/sales/people?f=market_fit:no",
        w.lead,
        None,
    )
    .await;
    let names: Vec<&str> = table["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["At a UK company"], "{table}");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_markets_numbers_are_its_leads_whoever_works_them(pool: PgPool) {
    let h = harness(pool).await;
    let w = world(&h).await;
    two_markets(&h, &w).await;
    h.clock.set(noon_utc());
    let ira = lead(
        &h,
        &w,
        "Ira",
        None,
        Some("IN"),
        Some("+919800002001"),
        Some(w.rep_a),
    )
    .await;
    let tom = lead(
        &h,
        &w,
        "Tom",
        None,
        Some("GB"),
        Some("+447400124201"),
        Some(w.rep_a),
    )
    .await;
    let mut c = h.db.admin.acquire().await.unwrap();
    // Ravi called Ira while India, then moved to International and called Tom.
    fx::call(
        &mut c,
        ira,
        w.rep_a,
        "answered",
        noon_utc() - chrono::Duration::hours(3),
    )
    .await
    .unwrap();
    fx::call(
        &mut c,
        tom,
        w.rep_a,
        "no_answer",
        noon_utc() - chrono::Duration::hours(1),
    )
    .await
    .unwrap();
    drop(c);
    let (st, _) = set_rep(&h, &w, w.rep_a, json!("international"), 3, "Europe/London").await;
    assert_eq!(st, StatusCode::OK);
    let (st, n) = send(
        &h,
        Method::GET,
        "/api/sales/numbers?by=rep&from=2026-12-21&to=2026-12-21",
        w.lead,
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{n}");
    let section = |m: &str| {
        n["sections"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["market"] == m)
            .unwrap_or_else(|| panic!("{m}: {n}"))
            .clone()
    };
    let (india, intl) = (section("india"), section("international"));
    assert_eq!(india["totals"]["dials"], 1, "{n}");
    assert_eq!(india["keys"], json!([w.rep_a.to_string()]), "{n}");
    assert_eq!(intl["totals"]["dials"], 1, "{n}");
    let ravi_intl = intl["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["key"] == json!(w.rep_a.to_string()))
        .unwrap()
        .clone();
    assert_eq!(ravi_intl["dials"], 1, "{n}");
    // Rina works International and made no calls: listed there at zero.
    assert!(
        intl["keys"]
            .as_array()
            .unwrap()
            .contains(&json!(w.rep_b.to_string())),
        "{n}"
    );
    assert_eq!(n["totals"]["dials"], 2);
    let (_, only) = send(
        &h,
        Method::GET,
        "/api/sales/numbers?by=week&from=2026-12-21&to=2026-12-21&market=india",
        w.lead,
        None,
    )
    .await;
    assert_eq!(only["totals"]["dials"], 1, "{only}");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn leads_lead_preferences_leave_out_do_not_make_the_market_empty(pool: PgPool) {
    let h = harness(pool).await;
    let w = world(&h).await;
    two_markets(&h, &w).await;
    // Rina takes only the UK; the International pool holds a US lead only.
    let (st, b) = send(
        &h,
        Method::PUT,
        &format!("/api/sales/reps/{}/day", w.rep_b),
        w.lead,
        Some(json!({
            "day": { "target": 3, "working_days": [1, 2, 3, 4, 5, 6, 7], "time_zone": "Europe/London" },
            "takes": { "countries": ["GB"] },
            "away": [],
            "market": "international",
        })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    let us = list_of(&h, &w, "Apollo US", "international").await;
    lead(
        &h,
        &w,
        "Sam US",
        Some(us),
        Some("US"),
        Some("+12125550101"),
        None,
    )
    .await;
    h.clock.set(noon_utc());
    run_jobs(&h).await;
    assert!(owned_names(&h, w.rep_b).await.is_empty());
    // The market is not out of fresh leads: her preferences only leave them out (review round
    // 3: no "none left", no notice to the sales manager).
    let (_, today) = send(&h, Method::GET, "/api/sales/today", w.rep_b, None).await;
    assert_eq!(today["none_left"], Value::Null, "{today}");
    let notices: i64 = sqlx::query_scalar(
        "select count(*) from app.notifications where event = 'sales_market_empty' \
         and title like 'No fresh International%'",
    )
    .fetch_one(&h.db.admin)
    .await
    .unwrap();
    assert_eq!(notices, 0);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_lists_market_change_leaves_closed_and_meeting_leads_with_their_sdr(pool: PgPool) {
    let h = harness(pool).await;
    let w = world(&h).await;
    two_markets(&h, &w).await;
    h.clock.set(noon_utc());
    let list = list_of(&h, &w, "Wrongly India", "india").await;
    let mut ids = Vec::new();
    for (i, name) in ["Worked", "Meeting", "Closed", "Fresh"].iter().enumerate() {
        ids.push(
            lead(
                &h,
                &w,
                name,
                Some(list),
                None,
                Some(&format!("+44740012430{i}")),
                Some(w.rep_a),
            )
            .await,
        );
    }
    for (p, status, lane) in [
        (ids[0], "CB", "working"),
        (ids[1], "MS", "meeting"),
        (ids[2], "NI", "closed"),
    ] {
        sqlx::query("update app.sales_people set status = $2, lane = $3, tries = 1 where id = $1")
            .bind(p.as_uuid())
            .bind(status)
            .bind(lane)
            .execute(&h.db.admin)
            .await
            .unwrap();
    }
    // A dry run takes no locks: it answers while another transaction holds the leads.
    let mut holder = h.db.admin.begin().await.unwrap();
    sqlx::query("select id from app.sales_people where list_id = $1 for update")
        .bind(list.as_uuid())
        .fetch_all(&mut *holder)
        .await
        .unwrap();
    let path = format!("/api/sales/lists/{list}/market");
    let dry = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        send(
            &h,
            Method::POST,
            &path,
            w.lead,
            Some(json!({ "market": "international", "dry_run": true })),
        ),
    )
    .await
    .expect("the dry run does not wait for row locks");
    holder.rollback().await.unwrap();
    let (st, b) = dry;
    assert_eq!(st, StatusCode::OK, "{b}");
    assert_eq!(
        (&b["leads"], &b["to_pool"], &b["ask_who"], &b["kept"]),
        (&json!(4), &json!(1), &json!(1), &json!(2)),
        "{b}"
    );
    let (st, b) = send(
        &h,
        Method::POST,
        &path,
        w.lead,
        Some(json!({ "market": "international", "to": w.rep_b })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    assert_eq!((&b["moved"], &b["given"]), (&json!(4), &json!(1)), "{b}");
    assert_eq!(owner_of(&h, ids[0]).await, Some(w.rep_b.as_uuid()));
    assert_eq!(
        owner_of(&h, ids[1]).await,
        Some(w.rep_a.as_uuid()),
        "at the meeting stage"
    );
    assert_eq!(
        owner_of(&h, ids[2]).await,
        Some(w.rep_a.as_uuid()),
        "closed"
    );
    assert_eq!(owner_of(&h, ids[3]).await, None, "never called: the pool");
    for p in &ids {
        assert_eq!(market_of(&h, *p).await, "international");
    }
    // Each move is on the lead's Activity and in the audit, as a change by hand is.
    let owner_lines: i64 = sqlx::query_scalar(
        "select count(*) from app.sales_timeline where kind = 'owner' and person_id = any($1) \
         and actor_id = $2",
    )
    .bind(ids.iter().map(|p| p.as_uuid()).collect::<Vec<_>>())
    .bind(w.lead.as_uuid())
    .fetch_one(&h.db.admin)
    .await
    .unwrap();
    assert_eq!(owner_lines, 2);
    let audited: Vec<(String, i64)> = sqlx::query_as(
        "select action, count(*) from app.audit_events \
         where action in ('sales.market_changed', 'sales.owner_changed') group by action order by action",
    )
    .fetch_all(&h.db.admin)
    .await
    .unwrap();
    assert_eq!(
        audited,
        [
            ("sales.market_changed".to_string(), 4),
            ("sales.owner_changed".to_string(), 2)
        ]
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_board_tells_each_markets_pool_on_its_own(pool: PgPool) {
    let h = harness(pool).await;
    let w = world(&h).await;
    two_markets(&h, &w).await;
    h.clock.set(noon_utc());
    // Plenty of India leads for Ravi (target 3), one International lead for Rina (target 3).
    for i in 0..20 {
        lead(
            &h,
            &w,
            &format!("India {i}"),
            Some(w.list_hot),
            Some("IN"),
            Some(&format!("+9198000021{i:02}")),
            None,
        )
        .await;
    }
    let uk = list_of(&h, &w, "Apollo UK", "international").await;
    lead(
        &h,
        &w,
        "UK 0",
        Some(uk),
        Some("GB"),
        Some("+447400124401"),
        None,
    )
    .await;
    let (st, board) = send(&h, Method::GET, "/api/sales/board", w.lead, None).await;
    assert_eq!(st, StatusCode::OK, "{board}");
    assert_eq!(board["fresh_pool"], 21, "{board}");
    assert_eq!(
        board["fresh_pools"],
        json!([
            { "market": "india", "left": 20, "daily_target": 3 },
            { "market": "international", "left": 1, "daily_target": 3 }
        ]),
        "{board}"
    );
    let low: Vec<&Value> = board["alerts"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|a| a["kind"] == "fresh_leads_low")
        .collect();
    assert_eq!(
        low,
        [
            &json!({ "kind": "fresh_leads_low", "days_left": 0, "left": 1, "market": "international" })
        ],
        "{board}"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_hand_over_takes_one_sdr_per_market_and_a_dry_run_says_the_markets(pool: PgPool) {
    let h = harness(pool).await;
    let w = world(&h).await;
    two_markets(&h, &w).await;
    h.clock.set(noon_utc());
    let asha = fx::sales_user(
        &h.studio,
        "Asha SDR",
        "asha.sdr@xperie.nz",
        h.roles.sales_rep,
    )
    .await
    .unwrap();
    let ira = lead(
        &h,
        &w,
        "Ira",
        None,
        Some("IN"),
        Some("+919800002201"),
        Some(w.rep_a),
    )
    .await;
    let tom = lead(
        &h,
        &w,
        "Tom",
        None,
        Some("GB"),
        Some("+447400124501"),
        Some(w.rep_a),
    )
    .await;
    let path = format!("/api/sales/reps/{}/hand-over", w.rep_a);
    // Which markets does Ravi hold leads in? A dry run with nobody chosen.
    let (st, b) = send(
        &h,
        Method::POST,
        &path,
        w.lead,
        Some(json!({ "to": [], "dry_run": true })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    assert_eq!(
        b["kept"],
        json!([{ "market": "india", "people": 1 }, { "market": "international", "people": 1 }]),
        "{b}"
    );
    assert_eq!(
        owner_of(&h, ira).await,
        Some(w.rep_a.as_uuid()),
        "nothing moved"
    );
    // An India SDR and an International SDR: each takes their market's leads.
    let (st, b) = send(
        &h,
        Method::POST,
        &path,
        w.lead,
        Some(json!({ "to": [asha, w.rep_b] })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    assert_eq!(b["kept"], json!([]), "{b}");
    assert_eq!(owner_of(&h, ira).await, Some(asha.as_uuid()));
    assert_eq!(owner_of(&h, tom).await, Some(w.rep_b.as_uuid()));
    // Without a dry run, somebody must be chosen.
    let (st, b) = send(&h, Method::POST, &path, w.lead, Some(json!({ "to": [] }))).await;
    assert_eq!(
        (st, &b["error"]),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            &json!("no_one_to_take_it")
        ),
        "{b}"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn calling_hours_hold_only_calls_and_the_lead_page_says_the_zone(pool: PgPool) {
    let h = harness(pool).await;
    let w = world(&h).await;
    // Ravi's London leads, at 04:30 London: one to call, one to email, one who wrote back.
    let mut ids = Vec::new();
    for (i, name) in ["Call me", "Email me", "Wrote back"].iter().enumerate() {
        ids.push(
            lead(
                &h,
                &w,
                name,
                None,
                Some("GB"),
                Some(&format!("+44740012460{i}")),
                Some(w.rep_a),
            )
            .await,
        );
    }
    sqlx::query(
        "update app.sales_people set status = 'CB', follow_up_on = '2026-12-21' where id = $1",
    )
    .bind(ids[0].as_uuid())
    .execute(&h.db.admin)
    .await
    .unwrap();
    sqlx::query(
        "update app.sales_people set status = 'CB', follow_up_on = '2026-12-21', \
         follow_up_action = 'email' where id = $1",
    )
    .bind(ids[1].as_uuid())
    .execute(&h.db.admin)
    .await
    .unwrap();
    sqlx::query(
        "update app.sales_people set needs_whatsapp_at = $2, needs_whatsapp_last_at = $2, \
         needs_preview = 'Call me later' where id = $1",
    )
    .bind(ids[2].as_uuid())
    .bind(ist((2026, 12, 21), 9, 0))
    .execute(&h.db.admin)
    .await
    .unwrap();
    h.clock.set(ist((2026, 12, 21), 10, 0));
    let held = |today: &Value| -> Vec<(String, bool)> {
        let mut out: Vec<(String, bool)> = today["sections"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|s| s["items"].as_array().unwrap().iter())
            .map(|i| {
                (
                    i["name"].as_str().unwrap().to_string(),
                    !i["calls_from"].is_null(),
                )
            })
            .collect();
        out.sort();
        out
    };
    let (st, today) = send(&h, Method::GET, "/api/sales/today", w.rep_a, None).await;
    assert_eq!(st, StatusCode::OK, "{today}");
    assert_eq!(
        held(&today),
        [
            ("Call me".to_string(), true),
            ("Email me".to_string(), false),
            ("Wrote back".to_string(), false)
        ],
        "{today}"
    );
    // The lead page: the server's zone and the same hold.
    let (_, page) = send(
        &h,
        Method::GET,
        &format!("/api/sales/people/{}", ids[0]),
        w.rep_a,
        None,
    )
    .await;
    assert_eq!(page["zone"], "Europe/London", "{page}");
    assert_eq!(page["calls_from"], "2026-12-21T09:00:00Z", "{page}");
    // A lead with no country: its number's zone.
    let dubai = lead(
        &h,
        &w,
        "Dubai",
        None,
        None,
        Some("+971501234567"),
        Some(w.rep_a),
    )
    .await;
    let (_, page) = send(
        &h,
        Method::GET,
        &format!("/api/sales/people/{dubai}"),
        w.rep_a,
        None,
    )
    .await;
    assert_eq!(page["zone"], "Asia/Dubai", "{page}");
    // The browser tests' switch: nothing held.
    sqlx::query(
        "insert into app.sales_settings (studio_id, key, value) values ($1, 'test.calling_hours_off', 'true')",
    )
    .bind(w.studio.as_uuid())
    .execute(&h.db.admin)
    .await
    .unwrap();
    let (_, today) = send(&h, Method::GET, "/api/sales/today", w.rep_a, None).await;
    assert!(held(&today).iter().all(|(_, h)| !h), "{today}");
    let (_, page) = send(
        &h,
        Method::GET,
        &format!("/api/sales/people/{}", ids[0]),
        w.rep_a,
        None,
    )
    .await;
    assert_eq!(page["calls_from"], Value::Null, "{page}");
}

// ---------------------------------------------------------------------------------------------
// Review round 2 (23 Dec 2026)
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_sdr_moved_to_the_other_market_mid_day_is_filled_from_it_the_same_day(pool: PgPool) {
    let h = harness(pool).await;
    let w = world(&h).await;
    let (st, _) = set_rep(&h, &w, w.rep_a, json!("india"), 1, "Asia/Kolkata").await;
    assert_eq!(st, StatusCode::OK);
    let (st, _) = set_rep(&h, &w, w.rep_b, json!("india"), 3, "Asia/Kolkata").await;
    assert_eq!(st, StatusCode::OK);
    let uk = list_of(&h, &w, "Apollo UK", "international").await;
    for i in 0..6 {
        lead(
            &h,
            &w,
            &format!("India {i}"),
            Some(w.list_hot),
            Some("IN"),
            Some(&format!("+91980000230{i}")),
            None,
        )
        .await;
        lead(
            &h,
            &w,
            &format!("UK {i}"),
            Some(uk),
            Some("GB"),
            Some(&format!("+44740012470{i}")),
            None,
        )
        .await;
    }
    // The morning hand-out gives Rina three India leads.
    h.clock.set(noon_utc());
    run_jobs(&h).await;
    let rina = owned_names(&h, w.rep_b).await;
    assert_eq!(rina.len(), 3, "{rina:?}");
    assert!(rina.iter().all(|n| n.starts_with("India")), "{rina:?}");
    // At noon she moves to International: the three go back, and her day fills from it today.
    let (st, b) = set_rep(&h, &w, w.rep_b, json!("international"), 3, "Europe/London").await;
    assert_eq!(st, StatusCode::OK, "{b}");
    assert_eq!(b["returned_to_pool"], 3);
    h.clock.set(noon_utc() + chrono::Duration::minutes(1));
    run_jobs(&h).await;
    assert_eq!(owned_names(&h, w.rep_b).await, ["UK 0", "UK 1", "UK 2"]);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_hand_over_by_market_gives_each_market_only_to_its_takers(pool: PgPool) {
    let h = harness(pool).await;
    let w = world(&h).await;
    two_markets(&h, &w).await;
    h.clock.set(noon_utc());
    let mut india = Vec::new();
    let mut intl = Vec::new();
    for i in 0..2 {
        india.push(
            lead(
                &h,
                &w,
                &format!("Ira {i}"),
                None,
                Some("IN"),
                Some(&format!("+91980000240{i}")),
                Some(w.rep_a),
            )
            .await,
        );
        intl.push(
            lead(
                &h,
                &w,
                &format!("Tom {i}"),
                None,
                Some("GB"),
                Some(&format!("+44740012480{i}")),
                Some(w.rep_a),
            )
            .await,
        );
    }
    let path = format!("/api/sales/reps/{}/hand-over", w.rep_a);
    // An SDR in the other market's group: refused.
    let (st, b) = send(
        &h,
        Method::POST,
        &path,
        w.lead,
        Some(json!({ "by_market": { "india": [w.rep_b] } })),
    )
    .await;
    assert_eq!(
        (st, &b["error"]),
        (StatusCode::UNPROCESSABLE_ENTITY, &json!("not_in_market")),
        "{b}"
    );
    // The sales manager takes India only; Rina takes International.
    let (st, b) = send(
        &h,
        Method::POST,
        &path,
        w.lead,
        Some(json!({ "by_market": { "india": [w.lead], "international": [w.rep_b] } })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    for p in &india {
        assert_eq!(owner_of(&h, *p).await, Some(w.lead.as_uuid()));
    }
    for p in &intl {
        assert_eq!(
            owner_of(&h, *p).await,
            Some(w.rep_b.as_uuid()),
            "never the manager"
        );
    }
    assert_eq!(b["kept"], json!([]), "{b}");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn lead_preferences_saved_outside_the_market_stay_and_are_listed(pool: PgPool) {
    let h = harness(pool).await;
    let w = world(&h).await;
    // Ravi (India) was set to "UAE only" before markets: the move kept it.
    sqlx::query(
        "insert into app.sales_rep_settings (studio_id, user_id, key, value, updated_at) \
         values ($1, $2, 'day.takes', '{\"countries\": [\"AE\"]}', now())",
    )
    .bind(w.studio.as_uuid())
    .bind(w.rep_a.as_uuid())
    .execute(&h.db.admin)
    .await
    .unwrap();
    let day = |countries: Value| {
        json!({
            "day": { "target": 3, "working_days": [1, 2, 3, 4, 5], "time_zone": "Asia/Kolkata" },
            "takes": { "countries": countries },
            "away": [],
        })
    };
    let path = format!("/api/sales/reps/{}/day", w.rep_a);
    let (st, b) = send(&h, Method::PUT, &path, w.lead, Some(day(json!(["AE"])))).await;
    assert_eq!(st, StatusCode::OK, "saved unchanged: {b}");
    let (st, b) = send(
        &h,
        Method::PUT,
        &path,
        w.lead,
        Some(day(json!(["AE", "GB"]))),
    )
    .await;
    assert_eq!(
        (st, &b["error"]),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            &json!("country_not_in_market")
        ),
        "a new one outside India: {b}"
    );
    let (_, board) = send(&h, Method::GET, "/api/sales/board", w.lead, None).await;
    assert_eq!(
        board["preferences_outside_market"],
        json!([{ "rep_id": w.rep_a, "name": "Ravi Rep" }]),
        "{board}"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_template_in_use_stays_for_both_markets_and_saving_a_closer_never_fails_on_it(
    pool: PgPool,
) {
    let h = harness(pool).await;
    let w = world(&h).await;
    let (st, list) = send(
        &h,
        Method::GET,
        "/api/sales/whatsapp/templates",
        w.lead,
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{list}");
    let mut templates = list["templates"].as_array().unwrap().clone();
    let follow = templates
        .iter_mut()
        .find(|t| t["name"] == "cgi_call_followup")
        .expect("the follow-up template");
    follow["market"] = json!("india");
    let (st, b) = send(
        &h,
        Method::PUT,
        "/api/sales/whatsapp/templates",
        w.lead,
        Some(json!({ "templates": templates })),
    )
    .await;
    assert_eq!(
        (st, &b["error"], &b["setting"]),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            &json!("template_in_use"),
            &json!("follow_up")
        ),
        "{b}"
    );
    // A follow-up template already narrowed (before this rule): saving only a new closer is fine.
    sqlx::query(
        "update app.sales_wa_templates set market = 'india' where name = 'cgi_call_followup'",
    )
    .execute(&h.db.admin)
    .await
    .unwrap();
    let (st, b) = send(
        &h,
        Method::PUT,
        "/api/sales/settings/follow-ups",
        w.lead,
        Some(json!({
            "later_today_hours": 3,
            "whatsapp_template": "cgi_call_followup",
            "closer_id": null,
            "international_closer_id": w.rep_b,
        })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    assert_eq!(b["international_closer_id"], json!(w.rep_b));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_next_lead_after_a_wrap_up_is_never_one_held_back(pool: PgPool) {
    let h = harness(pool).await;
    let w = world(&h).await;
    // Ravi's two due leads at 10:00 India: Ira in Pune, Tom in London (04:30 there, held).
    let ira = lead(
        &h,
        &w,
        "Ira",
        None,
        Some("IN"),
        Some("+919800002501"),
        Some(w.rep_a),
    )
    .await;
    let tom = lead(
        &h,
        &w,
        "Tom",
        None,
        Some("GB"),
        Some("+447400124901"),
        Some(w.rep_a),
    )
    .await;
    for p in [ira, tom] {
        sqlx::query(
            "update app.sales_people set status = 'CB', follow_up_on = '2026-12-21' where id = $1",
        )
        .bind(p.as_uuid())
        .execute(&h.db.admin)
        .await
        .unwrap();
    }
    h.clock.set(ist((2026, 12, 21), 10, 0));
    let (st, b) = send(
        &h,
        Method::POST,
        &format!("/api/sales/people/{ira}/wrap-up"),
        w.rep_a,
        Some(json!({ "source": "phone", "connected": false })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    assert_eq!(b["next_person_id"], Value::Null, "{b}");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_meeting_warning_reads_the_leads_zone_by_todays_rule(pool: PgPool) {
    let h = harness(pool).await;
    let w = world(&h).await;
    let lee = lead(
        &h,
        &w,
        "Lee",
        None,
        Some("US"),
        Some("+14155550100"),
        Some(w.rep_a),
    )
    .await;
    sqlx::query("update app.sales_people set time_zone = 'America/New_York' where id = $1")
        .bind(lee.as_uuid())
        .execute(&h.db.admin)
        .await
        .unwrap();
    let (st, b) = send(
        &h,
        Method::GET,
        &format!("/api/sales/meetings?person_id={lee}"),
        w.rep_a,
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    assert_eq!(b["person_time_zone"], "America/Los_Angeles", "{b}");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn every_team_view_of_the_numbers_is_split_by_market(pool: PgPool) {
    let h = harness(pool).await;
    let w = world(&h).await;
    two_markets(&h, &w).await;
    h.clock.set(noon_utc());
    let ira = lead(
        &h,
        &w,
        "Ira",
        Some(w.list_hot),
        Some("IN"),
        Some("+919800002601"),
        Some(w.rep_a),
    )
    .await;
    let uk = list_of(&h, &w, "Apollo UK", "international").await;
    let tom = lead(
        &h,
        &w,
        "Tom",
        Some(uk),
        Some("GB"),
        Some("+447400125101"),
        Some(w.rep_b),
    )
    .await;
    let mut c = h.db.admin.acquire().await.unwrap();
    fx::call(
        &mut c,
        ira,
        w.rep_a,
        "answered",
        noon_utc() - chrono::Duration::hours(2),
    )
    .await
    .unwrap();
    for i in 0..2 {
        fx::call(
            &mut c,
            tom,
            w.rep_b,
            "no_answer",
            noon_utc() - chrono::Duration::hours(3 + i),
        )
        .await
        .unwrap();
    }
    drop(c);
    for by in ["week", "list", "country", "segment"] {
        let (st, n) = send(
            &h,
            Method::GET,
            &format!("/api/sales/numbers?by={by}&from=2026-12-21&to=2026-12-21"),
            w.lead,
            None,
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{n}");
        let sections = n["sections"].as_array().unwrap();
        let dials: Vec<(String, i64)> = sections
            .iter()
            .map(|s| {
                (
                    s["market"].as_str().unwrap().to_string(),
                    s["totals"]["dials"].as_i64().unwrap(),
                )
            })
            .collect();
        assert_eq!(
            dials,
            [("india".to_string(), 1), ("international".to_string(), 2)],
            "{by}: {n}"
        );
        assert_eq!(n["totals"]["dials"], 3, "{by}: {n}");
        assert_eq!(sections[0]["totals"]["label"], "India total", "{by}");
    }
    // By week, one week: the same key in both sections, with the week's words.
    let (_, n) = send(
        &h,
        Method::GET,
        "/api/sales/numbers?by=week&from=2026-12-21&to=2026-12-21",
        w.lead,
        None,
    )
    .await;
    assert_eq!(n["rows"].as_array().unwrap().len(), 1, "{n}");
    assert_eq!(n["sections"][0]["keys"], n["sections"][1]["keys"], "{n}");
    assert_eq!(
        n["sections"][0]["rows"][0]["label"], n["rows"][0]["label"],
        "{n}"
    );
    // By list: each list's people of that market.
    let (_, n) = send(
        &h,
        Method::GET,
        "/api/sales/numbers?by=list&from=2026-12-21&to=2026-12-21",
        w.lead,
        None,
    )
    .await;
    assert_eq!(n["sections"][1]["rows"][0]["label"], "Apollo UK", "{n}");
    // One SDR's own numbers: no sections.
    let (_, mine) = send(
        &h,
        Method::GET,
        &format!(
            "/api/sales/numbers?by=week&from=2026-12-21&to=2026-12-21&rep_id={}",
            w.rep_a
        ),
        w.lead,
        None,
    )
    .await;
    assert_eq!(mine["sections"], json!([]), "{mine}");
}

// ---------------------------------------------------------------------------------------------
// Review round 3 (23 Dec 2026)
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_change_of_market_takes_out_the_old_markets_lead_preferences(pool: PgPool) {
    let h = harness(pool).await;
    let w = world(&h).await;
    let day = |market: &str| {
        json!({
            "day": { "target": 3, "working_days": [1, 2, 3, 4, 5, 6, 7], "time_zone": "Europe/London" },
            "takes": { "countries": ["IN"] },
            "away": [],
            "market": market,
        })
    };
    let path = format!("/api/sales/reps/{}/day", w.rep_a);
    let (st, b) = send(&h, Method::PUT, &path, w.lead, Some(day("india"))).await;
    assert_eq!(st, StatusCode::OK, "{b}");
    let uk = list_of(&h, &w, "Apollo UK", "international").await;
    for i in 0..4 {
        lead(
            &h,
            &w,
            &format!("UK {i}"),
            Some(uk),
            Some("GB"),
            Some(&format!("+44740012520{i}")),
            None,
        )
        .await;
    }
    // Ravi moves to International, his "India only" sent back as it was: it is taken out.
    let (st, b) = send(&h, Method::PUT, &path, w.lead, Some(day("international"))).await;
    assert_eq!(st, StatusCode::OK, "{b}");
    assert_eq!(b["takes"]["countries"], json!([]), "{b}");
    assert_eq!(
        b["preferences_dropped"],
        json!({ "countries": ["IN"], "list_ids": [] }),
        "{b}"
    );
    h.clock.set(noon_utc());
    run_jobs(&h).await;
    assert_eq!(owned_names(&h, w.rep_a).await, ["UK 0", "UK 1", "UK 2"]);
    let empty: Option<Value> =
        sqlx::query_scalar("select value from app.sales_settings where key = 'day.market_empty'")
            .fetch_optional(&h.db.admin)
            .await
            .unwrap();
    assert!(
        empty.as_ref().is_none_or(|v| v["international"].is_null()),
        "{empty:?}"
    );
    let notices: i64 = sqlx::query_scalar(
        "select count(*) from app.notifications where event = 'sales_market_empty' \
         and title like 'No fresh International%'",
    )
    .fetch_one(&h.db.admin)
    .await
    .unwrap();
    assert_eq!(notices, 0);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_hand_over_takes_to_or_by_market_not_both(pool: PgPool) {
    let h = harness(pool).await;
    let w = world(&h).await;
    two_markets(&h, &w).await;
    let (st, b) = send(
        &h,
        Method::POST,
        &format!("/api/sales/reps/{}/hand-over", w.rep_a),
        w.lead,
        Some(json!({ "to": [w.lead], "by_market": { "international": [w.rep_b] } })),
    )
    .await;
    assert_eq!(
        (st, &b["error"]),
        (StatusCode::UNPROCESSABLE_ENTITY, &json!("invalid")),
        "{b}"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_lists_team_line_counts_all_its_people(pool: PgPool) {
    let h = harness(pool).await;
    let w = world(&h).await;
    two_markets(&h, &w).await;
    h.clock.set(noon_utc());
    // One list, an India lead (called) and an International one (never called).
    let ira = lead(
        &h,
        &w,
        "Ira",
        Some(w.list_hot),
        Some("IN"),
        Some("+919800002701"),
        Some(w.rep_a),
    )
    .await;
    let tom = lead(
        &h,
        &w,
        "Tom",
        Some(w.list_hot),
        Some("GB"),
        Some("+447400125301"),
        Some(w.rep_b),
    )
    .await;
    sqlx::query("update app.sales_people set market = 'international' where id = $1")
        .bind(tom.as_uuid())
        .execute(&h.db.admin)
        .await
        .unwrap();
    let mut c = h.db.admin.acquire().await.unwrap();
    fx::call(
        &mut c,
        ira,
        w.rep_a,
        "answered",
        noon_utc() - chrono::Duration::hours(1),
    )
    .await
    .unwrap();
    drop(c);
    let (st, n) = send(
        &h,
        Method::GET,
        "/api/sales/numbers?by=list&from=2026-12-21&to=2026-12-21",
        w.lead,
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{n}");
    let hot = n["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["key"] == json!(w.list_hot.to_string()))
        .unwrap_or_else(|| panic!("{n}"))
        .clone();
    // Per 100 people of the list: one pick-up over its two people (the whole list).
    assert_eq!(
        hot["per_100_people"]["pickups"], 50.0,
        "the whole list: {n}"
    );
    let india = &n["sections"][0];
    assert_eq!(india["market"], "india");
    // India's part: one pick-up over its one India person.
    assert_eq!(
        india["rows"][0]["per_100_people"]["pickups"], 100.0,
        "India's of the list: {n}"
    );
}

/// (owner, tries, parked, moved on by the rule, next try)
async fn fresh_start_of(
    h: &Harness,
    p: SalesPersonId,
) -> (Option<Uuid>, i32, bool, bool, Option<DateTime<Utc>>) {
    sqlx::query_as(
        "select owner_id, tries, parked_at is not null, reshuffled_at is not null, next_try_at \
         from app.sales_people where id = $1",
    )
    .bind(p.as_uuid())
    .fetch_one(&h.db.admin)
    .await
    .unwrap()
}

/// Round 5, 1.6 (sdr #5): a parked lead a market change gives to the new market's SDR (one lead,
/// or a list's) starts afresh with them, as after any move by the sales manager: no tries, not
/// parked, free to move on again, due from the start of their next working day.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_parked_lead_given_on_by_a_market_change_starts_afresh(pool: PgPool) {
    let h = harness(pool).await;
    let w = world(&h).await;
    two_markets(&h, &w).await;
    h.clock.set(noon_utc());
    let uk = list_of(&h, &w, "Wrongly India", "india").await;
    let one = lead(
        &h,
        &w,
        "Parked Alone",
        Some(w.list_hot),
        None,
        Some("+447400126001"),
        Some(w.rep_a),
    )
    .await;
    let listed = lead(
        &h,
        &w,
        "Parked In A List",
        Some(uk),
        None,
        Some("+447400126002"),
        Some(w.rep_a),
    )
    .await;
    for p in [one, listed] {
        sqlx::query(
            "update app.sales_people set status = 'NR', tries = 5, \
               parked_at = '2026-12-18 10:00+05:30', reshuffled_at = '2026-12-10 10:00+05:30', \
               last_try_at = '2026-12-18 10:00+05:30', last_call_at = '2026-12-18 10:00+05:30' \
             where id = $1",
        )
        .bind(p.as_uuid())
        .execute(&h.db.admin)
        .await
        .unwrap();
    }
    let (st, b) = send(
        &h,
        Method::POST,
        &format!("/api/sales/people/{one}/market"),
        w.lead,
        Some(json!({ "market": "international", "to": w.rep_b })),
    )
    .await;
    assert_eq!(
        (st, &b["outcome"]),
        (StatusCode::OK, &json!("given")),
        "{b}"
    );
    let (st, b) = send(
        &h,
        Method::POST,
        &format!("/api/sales/lists/{uk}/market"),
        w.lead,
        Some(json!({ "market": "international", "to": w.rep_b })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    // Monday noon in London: Rina's next working day starts Tuesday 00:00 London (UTC).
    let tuesday = Utc.with_ymd_and_hms(2026, 12, 22, 0, 0, 0).unwrap();
    for p in [one, listed] {
        assert_eq!(
            fresh_start_of(&h, p).await,
            (Some(w.rep_b.as_uuid()), 0, false, false, Some(tuesday)),
            "{p}"
        );
    }
}
