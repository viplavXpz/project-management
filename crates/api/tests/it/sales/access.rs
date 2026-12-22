//! Sales CRM Wave 0 Task 1 (contract C1): sales access, now one role per person (a studio role
//! or a sales role, migration 0089).

use crate::common::*;
use axum::http::{Method, StatusCode};
use db::testing::{NewUser, UserStatus};
use domain::ids::UserId;
use domain::principal::Side;
use serde_json::Value;
use sqlx::PgPool;

const ALL_SALES: [&str; 8] = [
    "sales.assign",
    "sales.calling_admin",
    "sales.import",
    "sales.numbers",
    "sales.recordings_all",
    "sales.see_all",
    "sales.settings",
    "sales.use",
];

async fn me_json(h: &Harness, user: UserId) -> Value {
    let s = h.session_for(user).await;
    let res = h.me(&s).await;
    assert_eq!(res.status(), StatusCode::OK);
    body_json(res).await
}

fn strings(v: &Value) -> Vec<String> {
    v.as_array()
        .unwrap()
        .iter()
        .map(|s| s.as_str().unwrap().to_string())
        .collect()
}

/// An active, Google-bound studio-side user with only a sales grant.
async fn sales_only(h: &Harness, name: &str, email: &str, sub: &str, lead: bool) -> UserId {
    let user = h
        .studio
        .user(NewUser {
            side: Side::Studio,
            display_name: name,
            email: Some(email),
            phone: None,
            google_sub: Some(sub),
            status: UserStatus::Active,
        })
        .await
        .unwrap();
    let role = if lead {
        h.roles.sales_lead
    } else {
        h.roles.sales_rep
    };
    h.studio.sales_grant(user, role).await.unwrap();
    user
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn me_lists_sales_caps(pool: PgPool) {
    let h = harness(pool).await;
    let rep = sales_only(&h, "Rhea", "rhea@xperie.nz", "sub-rhea", false).await;
    let me = me_json(&h, rep).await;
    assert_eq!(strings(&me["sales_caps"]), ["sales.use"]);
    assert_eq!(strings(&me["studio_caps"]), Vec::<String>::new());

    let lead = h
        .studio
        .staff("Lena", "lena@xperie.nz", h.roles.lead)
        .await
        .unwrap();
    let me = me_json(&h, lead).await;
    assert_eq!(strings(&me["sales_caps"]), Vec::<String>::new());
    assert!(
        strings(&me["studio_caps"])
            .iter()
            .all(|k| !k.starts_with("sales.")),
        "the studio Lead role holds no sales capability"
    );

    let admin = h.admin_user().await;
    let me = me_json(&h, admin).await;
    assert_eq!(strings(&me["sales_caps"]), ALL_SALES);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_sales_only_user_signs_in_and_sees_no_studio(pool: PgPool) {
    let h = harness(pool).await;
    let rep = sales_only(&h, "Rhea", "rhea@xperie.nz", "sub-rhea", false).await;

    // Google sign-in.
    let res = h.get("/api/auth/google/start", None).await;
    assert_eq!(res.status(), StatusCode::FOUND);
    let loc = url::Url::parse(&location(&res)).unwrap();
    let q: std::collections::HashMap<String, String> = loc
        .query_pairs()
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    let state_cookie = cookie_value(&set_cookies(&res), "xp_google_oauth").unwrap();
    h.google.queue(Ok(valid_claims(
        &q["nonce"],
        "sub-rhea",
        "rhea@xperie.nz",
        t0(),
    )));
    let state: String = url::form_urlencoded::byte_serialize(q["state"].as_bytes()).collect();
    let res = h
        .get(
            &format!("/api/auth/google/callback?code=c&state={state}"),
            Some(&format!("xp_google_oauth={state_cookie}")),
        )
        .await;
    assert_eq!(res.status(), StatusCode::FOUND);
    assert_eq!(location(&res), "/");
    let session = cookie_value(&set_cookies(&res), "xp_session").expect("signed in");
    let me = body_json(h.me(&session).await).await;
    assert_eq!(me["user_id"].as_str().unwrap(), rep.to_string());
    assert_eq!(strings(&me["sales_caps"]), ["sales.use"]);

    // Projects: exactly what an artist on no project gets.
    let artist = h
        .studio
        .staff("Arun", "arun@xperie.nz", h.roles.artist)
        .await
        .unwrap();
    let artist_session = h.session_for(artist).await;
    let a = h
        .call(Method::GET, "/api/projects", Some(&artist_session), None)
        .await;
    let r = h
        .call(Method::GET, "/api/projects", Some(&session), None)
        .await;
    assert_eq!(r.status(), a.status());
    assert_eq!(body_json(r).await, body_json(a).await);

    let r = h
        .call(
            Method::GET,
            "/api/schedule?from=2026-12-01&to=2026-12-14",
            Some(&session),
            None,
        )
        .await;
    assert_eq!(r.status(), StatusCode::NOT_FOUND);
}

/// One role per person (migration 0089): a sales grant never sits beside a studio role.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_studio_role_and_a_sales_role_never_sit_together(pool: PgPool) {
    let h = harness(pool).await;
    let lead = h
        .studio
        .staff("Lena", "lena@xperie.nz", h.roles.lead)
        .await
        .unwrap();
    let err = h
        .studio
        .sales_grant(lead, h.roles.sales_lead)
        .await
        .expect_err("one role per person");
    assert!(err.to_string().contains("one role"), "{err}");
    let me = me_json(&h, lead).await;
    assert_eq!(strings(&me["sales_caps"]), Vec::<String>::new());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_sales_role_cannot_be_a_studio_membership(pool: PgPool) {
    let h = harness(pool).await;
    let user = h
        .studio
        .user(NewUser {
            side: Side::Studio,
            display_name: "Sam",
            email: Some("sam@xperie.nz"),
            phone: None,
            google_sub: Some("sub-sam"),
            status: UserStatus::Active,
        })
        .await
        .unwrap();
    let err = h
        .studio
        .membership(user, h.roles.sales_rep, false, None)
        .await
        .expect_err("a sales role is not a studio membership");
    assert!(err.to_string().contains("studio role"), "{err}");
    // And a studio role is not a sales grant.
    let err = h
        .studio
        .sales_grant(user, h.roles.lead)
        .await
        .expect_err("a studio role is not a sales grant");
    assert!(err.to_string().contains("sales role"), "{err}");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_roles_admin_lists_the_sales_roles_read_only(pool: PgPool) {
    let h = harness(pool).await;
    let admin = h.admin_user().await;
    let s = h.session_for(admin).await;
    let res = h
        .call(Method::GET, "/api/admin/roles", Some(&s), None)
        .await;
    assert_eq!(res.status(), StatusCode::OK);
    let body = body_json(res).await;
    let rows: Vec<(String, String, bool)> = body
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| r["side"] == "studio")
        .map(|r| {
            (
                r["name"].as_str().unwrap().to_string(),
                r["area"].as_str().unwrap().to_string(),
                r["caps_fixed"].as_bool().unwrap(),
            )
        })
        .collect();
    let tail: Vec<_> = rows.iter().rev().take(2).rev().cloned().collect();
    assert_eq!(
        tail,
        [
            ("Sales rep".to_string(), "sales".to_string(), true),
            ("Sales manager".to_string(), "sales".to_string(), true),
        ]
    );
    assert!(rows.contains(&("Lead Artist".to_string(), "studio".to_string(), false)));
    let res = h
        .call(
            Method::PATCH,
            &format!("/api/admin/roles/{}", h.roles.sales_rep),
            Some(&s),
            Some(serde_json::json!({ "name": "Renamed" })),
        )
        .await;
    assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        body_json(res).await,
        serde_json::json!({ "error": "sales_role_fixed" })
    );
}
