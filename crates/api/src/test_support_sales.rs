//! The sales fixture for API and browser tests (contract C5.6; cargo feature `test-endpoints`
//! only, never in a release build, and only for a local origin like every test endpoint).
//!
//! `POST /api/dev/sales/fixture` adds a sales world to the studio that exists (in the browser
//! tests: the one `POST /api/test/seed` made): a sales lead (Lata), two reps (Ravi, Rina), two
//! lists ("Hot list" priority 10, "Cold list" priority 100), six companies (two for each rep,
//! two unassigned) and twenty people at them, each with a valid Indian main number. Everyone
//! starts at status UNKNOWN. Answers the ids and the sign-in emails.
//!
//! With `{"unknown_caller": true}` it also adds the lead a missed call from an unknown number
//! makes (unassigned, flagged an unknown caller, no company: the one kind of unassigned person a
//! rep sees and claims in the Inbox), answered as `unknown_caller`; both reps' day target is
//! then 1, so the top-up leaves the caller to be claimed. The fake Gmail's mailboxes are emptied
//! on every call.
//!
//! Calling hours (9:00 to 19:00 in the lead's time) are switched off for the world it makes, so
//! a browser test reads the same Today at any hour: nothing held back, Call never asks. With
//! `{"calling_hours": true}`, or later `POST /api/dev/sales/calling-hours {"on": true}`, they
//! are kept, for the tests of the hold itself.
//!
//! `POST /api/dev/sales/tries {"person_id": …, "tries": n}` sets a lead's unanswered tries: a
//! browser test reaches the retry limit without five half-days of misses (the owner's rule of
//! 23 Dec counts at most one try per lead per half-day).

use axum::{Json, Router, body::Bytes, extract::State, routing::post};
use db::sales::testing as fx;
use db::testing::StudioFixture;
use domain::ids::{RoleId, StudioId, UserId};
use serde_json::{Value, json};
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use uuid::Uuid;

use crate::{AppState, error::ApiError};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/dev/sales/fixture", post(fixture))
        .route("/api/dev/sales/calling-hours", post(calling_hours))
        .route("/api/dev/sales/tries", post(tries))
}

/// A lead's unanswered tries (`{"person_id": uuid, "tries": n}`), with no last try, for tests of
/// the retry limit.
async fn tries(State(state): State<AppState>, body: Bytes) -> Result<Json<Value>, ApiError> {
    let options: Value =
        serde_json::from_slice(&body).map_err(|_| ApiError::Unprocessable("invalid_body"))?;
    let person: Uuid = options["person_id"]
        .as_str()
        .and_then(|s| s.parse().ok())
        .ok_or(ApiError::Unprocessable("invalid_body"))?;
    let tries = options["tries"]
        .as_i64()
        .and_then(|n| i32::try_from(n).ok())
        .filter(|n| (0..=50).contains(n))
        .ok_or(ApiError::Unprocessable("invalid_body"))?;
    let admin = owner_pool(&state).await?;
    // No last try either: the half-day rule would not count the next miss after a recent one.
    let done =
        sqlx::query("update app.sales_people set tries = $2, last_try_at = null where id = $1")
            .bind(person)
            .bind(tries)
            .execute(&admin)
            .await?;
    if done.rows_affected() == 0 {
        return Err(ApiError::Unprocessable("no_person"));
    }
    Ok(Json(json!({ "tries": tries })))
}

/// Calling hours on or off for the newest studio (`{"on": true}` keeps them).
async fn calling_hours(
    State(state): State<AppState>,
    body: Bytes,
) -> Result<Json<Value>, ApiError> {
    let options: Value =
        serde_json::from_slice(&body).map_err(|_| ApiError::Unprocessable("invalid_body"))?;
    let on = options["on"]
        .as_bool()
        .ok_or(ApiError::Unprocessable("invalid_body"))?;
    let admin = owner_pool(&state).await?;
    let studio: Uuid =
        sqlx::query_scalar("select id from app.studios order by created_at desc, id desc limit 1")
            .fetch_optional(&admin)
            .await?
            .ok_or(ApiError::Unprocessable("no_studio"))?;
    let mut c = admin.acquire().await?;
    set_calling_hours(&mut c, StudioId(studio), on).await?;
    Ok(Json(json!({ "on": on })))
}

async fn set_calling_hours(
    c: &mut sqlx::PgConnection,
    studio: StudioId,
    on: bool,
) -> Result<(), sqlx::Error> {
    db::sales::settings::put_system::<domain::sales::day::today::CallingHoursOffKey>(
        c,
        studio,
        &domain::sales::day::today::CallingHoursOff(!on),
    )
    .await
}

async fn owner_pool(state: &AppState) -> Result<PgPool, ApiError> {
    if !crate::test_support::allowed_origin(&state.config.app_origin)
        || state.config.migrator_database_url.is_empty()
    {
        return Err(ApiError::NotFound);
    }
    Ok(PgPoolOptions::new()
        .max_connections(2)
        .connect(&state.config.migrator_database_url)
        .await?)
}

fn role(roles: &[(String, Uuid)], key: &str) -> Result<RoleId, ApiError> {
    roles
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, id)| RoleId(*id))
        .ok_or(ApiError::Unprocessable("no_builtin_roles"))
}

/// The six companies: (name, owner index: 0 rep A, 1 rep B, 2 unassigned).
const COMPANIES: [(&str, usize); 6] = [
    ("Brightleaf Appliances", 0),
    ("Lumen Audio", 0),
    ("Nord Home", 1),
    ("Kavi Skincare", 1),
    ("Tidal Watches", 2),
    ("Orbit Bikes", 2),
];

const PEOPLE: [&str; 20] = [
    "Anita Rao",
    "Rohan Shah",
    "Priya Nair",
    "Sana Iqbal",
    "Vikram Bose",
    "Meena Iyer",
    "Arjun Das",
    "Kiran Rao",
    "Leela Menon",
    "Farhan Ali",
    "Divya Pillai",
    "Ishaan Gupta",
    "Neha Kapoor",
    "Omar Sheikh",
    "Pooja Reddy",
    "Rahul Verma",
    "Tara Joshi",
    "Usha Patel",
    "Varun Mehta",
    "Zoya Khan",
];

pub(crate) async fn fixture(
    State(state): State<AppState>,
    body: Bytes,
) -> Result<Json<Value>, ApiError> {
    let options: Value = if body.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&body).map_err(|_| ApiError::Unprocessable("invalid_body"))?
    };
    let admin = owner_pool(&state).await?;
    // A fresh world: the fake Gmail forgets the mail of earlier tests (it lives in this process,
    // not in the database the seed emptied), or a mailbox check brings it back in.
    if let Some(fakes) = &state.sales.google.fakes {
        fakes.mail.forget_all();
    }
    let studio: Uuid =
        sqlx::query_scalar("select id from app.studios order by created_at desc, id desc limit 1")
            .fetch_optional(&admin)
            .await?
            .ok_or(ApiError::Unprocessable("no_studio"))?;
    let roles: Vec<(String, Uuid)> =
        sqlx::query_as("select builtin_key, id from app.roles where studio_id = $1 and is_builtin")
            .bind(studio)
            .fetch_all(&admin)
            .await?;
    let s = StudioFixture {
        admin: admin.clone(),
        id: StudioId(studio),
    };
    let lead = s
        .sales_staff("Lata Lead", "lata@xperie.nz", role(&roles, "sales_lead")?)
        .await?;
    let rep_a = s
        .sales_staff("Ravi Rep", "ravi@xperie.nz", role(&roles, "sales_rep")?)
        .await?;
    let rep_b = s
        .sales_staff("Rina Rep", "rina@xperie.nz", role(&roles, "sales_rep")?)
        .await?;
    let mut c = admin.acquire().await?;
    // The morning top-up is done for both reps (yesterday to tomorrow, so in any time zone): the
    // recurring job runs within seconds of a seed and, since leads are shared out one person at a
    // time (15 Dec), it would add the unassigned people to their days while a test reads them. A
    // top-up a rep asks for (opening Today) still runs.
    let today = state.clock.now().date_naive();
    for rep in [rep_a, rep_b] {
        for day in [today.pred_opt(), Some(today), today.succ_opt()]
            .into_iter()
            .flatten()
        {
            sqlx::query(
                "insert into app.sales_topups (studio_id, rep_id, day, morning_at) \
                 values ($1, $2, $3, $4) \
                 on conflict (rep_id, day) do update set morning_at = excluded.morning_at",
            )
            .bind(studio)
            .bind(rep.as_uuid())
            .bind(day)
            .bind(state.clock.now())
            .execute(&mut *c)
            .await?;
        }
    }
    // The same Today at any hour, unless the test is about calling hours.
    set_calling_hours(
        &mut c,
        s.id,
        options["calling_hours"].as_bool().unwrap_or(false),
    )
    .await?;
    let hot = fx::list(&mut c, s.id, "Hot list", 10).await?;
    let cold = fx::list(&mut c, s.id, "Cold list", 100).await?;
    let owners: [Option<UserId>; 3] = [Some(rep_a), Some(rep_b), None];
    let mut companies = Vec::new();
    let mut people = Vec::new();
    let mut n = 0usize;
    for (i, (name, owner)) in COMPANIES.iter().enumerate() {
        let co = fx::company(&mut c, s.id, owners[*owner], name).await?;
        companies.push(json!({ "id": co, "name": name, "owner_id": owners[*owner] }));
        let count = if i < 2 { 4 } else { 3 };
        for _ in 0..count {
            let phone = format!("+9198765{:05}", n + 1);
            let p = fx::person(&mut c, co, PEOPLE[n], "UNKNOWN", Some(&phone)).await?;
            let list = if n.is_multiple_of(2) { hot } else { cold };
            sqlx::query("update app.sales_people set list_id = $2 where id = $1")
                .bind(p.as_uuid())
                .bind(list.as_uuid())
                .execute(&mut *c)
                .await?;
            people.push(json!({
                "id": p, "name": PEOPLE[n], "company_id": co, "owner_id": owners[*owner],
                "phone": phone, "list_id": list,
            }));
            n += 1;
        }
    }
    let unknown_caller = if options["unknown_caller"].as_bool() == Some(true) {
        // Both reps' lists are already longer than their day (target 1), so the top-up (which
        // runs for a new studio within a minute) has no need to hand the caller to anyone: they
        // wait in the Inbox to be claimed.
        let full = domain::sales::settings::RepDay {
            target: 1,
            ..Default::default()
        };
        for rep in [rep_a, rep_b] {
            db::sales::settings::rep_put::<domain::sales::settings::RepDayKey>(
                &mut c, s.id, rep, &full,
            )
            .await?;
        }
        let phone = "+919812300001";
        let id = db::sales::calling::inbound::unknown_caller(
            &mut c,
            s.id,
            phone,
            Some("IN"),
            Some("Asia/Kolkata"),
            state.clock.now(),
        )
        .await?;
        let name = format!("{} {phone}", db::sales::calling::inbound::UNKNOWN_CALLER);
        json!({ "id": id, "name": name, "phone": phone })
    } else {
        Value::Null
    };
    Ok(Json(json!({
        "unknown_caller": unknown_caller,
        "studio_id": s.id,
        "lead": { "id": lead, "email": "lata@xperie.nz" },
        "rep_a": { "id": rep_a, "email": "ravi@xperie.nz" },
        "rep_b": { "id": rep_b, "email": "rina@xperie.nz" },
        "lists": { "hot": hot, "cold": cold },
        "companies": companies,
        "people": people,
    })))
}
