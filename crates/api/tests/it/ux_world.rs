//! `POST /api/test/ux-world` (Task V1 of the UI redesign): the stacked world the shell, walk and
//! dialog browser specs start from. Every person signs in through `/api/test/sign-in-as`, and
//! the pages the counts are read from have the rows the specs expect.
//!
//! `cargo test -p api --features test-endpoints --test it ux_world`

use axum::http::{Method, StatusCode, header};
use serde_json::{Value, json};
use sqlx::PgPool;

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
        ("sales_lead", "Sales lead"),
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
