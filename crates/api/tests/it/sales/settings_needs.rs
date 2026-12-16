//! The sales redesign, Parts 4 and 5: what the settings, People and Team screens need from the
//! server (R2 section C).

use axum::http::{Method, StatusCode};
use serde_json::json;
use sqlx::PgPool;

use super::calls::softphone;
use super::people::{person_of, send, setup};

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn calling_settings_name_what_the_server_misses_and_me_says_when_calling_is_on(pool: PgPool) {
    let (mut h, w) = setup(pool).await;
    let mut c = h.db.admin.acquire().await.unwrap();
    softphone(&mut c, &w, w.rep_a, "ravi@xperie.nz", true).await;
    softphone(&mut c, &w, w.rep_b, "rina@xperie.nz", false).await;
    drop(c);

    // Calling set up on the server: nothing missing.
    let (st, b) = send(&h, w.lead, Method::GET, "/api/sales/settings/calling", None).await;
    assert_eq!(st, StatusCode::OK, "{b}");
    assert_eq!(b["missing_on_server"], json!([]));
    // `calling_on`: set up, switched on and provisioned for this person.
    for (who, on) in [
        (w.rep_a, true),
        (w.rep_b, false),
        (w.lead, false),
        (w.artist, false),
    ] {
        let (st, me) = send(&h, who, Method::GET, "/api/me", None).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(me["calling_on"], on, "{who}: {me}");
    }

    // Not set up: the names of what is missing (never a value), and calling off for everyone.
    let mut state = h.state.clone();
    let mut sales = (*state.sales).clone();
    sales.calls = api::sales_deps::calls::CallsDeps {
        missing: api::sales_deps::calls::missing_settings(|k| {
            (k == "EXOTEL_VOIP_ACCOUNT_SID" || k == "EXOTEL_VOIP_APP_ID").then(|| "x".to_string())
        }),
        ..Default::default()
    };
    state.sales = std::sync::Arc::new(sales);
    h.app = api::build_app(state.clone());
    h.state = state;
    let (_, b) = send(&h, w.lead, Method::GET, "/api/sales/settings/calling", None).await;
    assert_eq!(
        b["missing_on_server"],
        json!([
            "EXOTEL_VOIP_CUSTOMER_ID",
            "EXOTEL_VOIP_API_KEY",
            "EXOTEL_VOIP_API_TOKEN",
            "EXOTEL_VOIP_APP_SECRET",
            "EXOTEL_VOIP_WEBHOOK_KEY",
            "EXOTEL_VOIP_SIP_KEY"
        ])
    );
    let (_, me) = send(&h, w.rep_a, Method::GET, "/api/me", None).await;
    assert_eq!(me["calling_on"], false);
    // The config says so too, never a 404.
    let (st, c) = send(&h, w.rep_a, Method::GET, "/api/sales/calling/config", None).await;
    assert_eq!(
        (st, c["enabled"].as_bool()),
        (StatusCode::OK, Some(false)),
        "{c}"
    );
    // A rep without the calling admin's right never sees the settings.
    let (st, _) = send(
        &h,
        w.rep_a,
        Method::GET,
        "/api/sales/settings/calling",
        None,
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_countries_in_use_are_those_of_the_people_the_caller_sees(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let a1 = person_of(
        &h,
        &w,
        w.rep_a,
        "A1",
        "Anil One",
        "UNKNOWN",
        "+919876500001",
    )
    .await;
    let a2 = person_of(
        &h,
        &w,
        w.rep_a,
        "A2",
        "Anil Two",
        "UNKNOWN",
        "+971501234567",
    )
    .await;
    let a3 = person_of(
        &h,
        &w,
        w.rep_a,
        "A3",
        "Anil Three",
        "UNKNOWN",
        "+919876500003",
    )
    .await;
    let a4 = person_of(
        &h,
        &w,
        w.rep_a,
        "A4",
        "Anil Four",
        "UNKNOWN",
        "+919876500004",
    )
    .await;
    let b1 = person_of(&h, &w, w.rep_b, "B1", "Bina One", "UNKNOWN", "+12025550123").await;
    for (p, country) in [
        (a1, Some("IN")),
        (a2, Some("AE")),
        (a3, Some("IN")),
        (a4, None),
        (b1, Some("US")),
    ] {
        sqlx::query("update app.sales_people set country = $2 where id = $1")
            .bind(p.as_uuid())
            .bind(country)
            .execute(&h.db.admin)
            .await
            .unwrap();
    }
    let (st, b) = send(
        &h,
        w.rep_a,
        Method::GET,
        "/api/sales/people/countries",
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    assert_eq!(b, json!({ "countries": ["AE", "IN"] }));
    let (_, b) = send(&h, w.lead, Method::GET, "/api/sales/people/countries", None).await;
    assert_eq!(b, json!({ "countries": ["AE", "IN", "US"] }));
    let (st, _) = send(
        &h,
        w.artist,
        Method::GET,
        "/api/sales/people/countries",
        None,
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn move_their_leads_works_to_and_from_an_admin_who_takes_leads(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let p = person_of(
        &h,
        &w,
        w.rep_a,
        "Brightleaf",
        "Anita Rao",
        "CB",
        "+919876501234",
    )
    .await;
    sqlx::query("update app.sales_people set follow_up_on = '2026-01-01' where id = $1")
        .bind(p.as_uuid())
        .execute(&h.db.admin)
        .await
        .unwrap();
    let (st, b) = send(
        &h,
        w.lead,
        Method::PUT,
        &format!("/api/sales/team/{}/takes-leads", w.admin),
        Some(json!({ "on": true })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    // A plain rep's leads to the Admin.
    let (st, b) = send(
        &h,
        w.lead,
        Method::POST,
        &format!("/api/sales/reps/{}/hand-over", w.rep_a),
        Some(json!({ "to": [w.admin] })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    assert_eq!(b["moved"], json!([{ "rep_id": w.admin, "people": 1 }]));
    // "Behind on follow-ups" links to that person's late list.
    let (_, l) = send(
        &h,
        w.lead,
        Method::GET,
        &format!("/api/sales/people?owner_id={}&follow_up=late", w.admin),
        None,
    )
    .await;
    assert_eq!(l["items"].as_array().unwrap().len(), 1, "{l}");
    assert_eq!(l["items"][0]["name"], "Anita Rao");
    // And from the Admin to a rep.
    let (st, b) = send(
        &h,
        w.lead,
        Method::POST,
        &format!("/api/sales/reps/{}/hand-over", w.admin),
        Some(json!({ "to": [w.rep_b] })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    let owner: Option<uuid::Uuid> =
        sqlx::query_scalar("select owner_id from app.sales_people where id = $1")
            .bind(p.as_uuid())
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    assert_eq!(owner, Some(w.rep_b.as_uuid()));
}
