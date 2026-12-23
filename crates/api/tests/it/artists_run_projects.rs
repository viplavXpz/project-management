//! Artists run their own projects (owner decision, 9 Dec 2026; migrations 0085 and 0086): an
//! artist holding the built-in Artist role creates a project and is on it, plans it and reaches
//! only their own projects; freelancers keep the old list whatever they are given; on the
//! schedule an artist sees when colleagues are busy elsewhere, with no project data.
//!
//! The other test worlds give their "artist" a limited custom role (`StudioFixture::limited_artist`); here
//! it is the real built-in one.

use crate::common::*;
use axum::http::{Method, StatusCode};
use chrono::NaiveDate;
use db::testing::MemberStatus;
use domain::ids::UserId;
use domain::planning::MilestoneKind;
use serde_json::{Value, json};
use sqlx::PgPool;

fn d(month: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, month, day).expect("valid date")
}

async fn send(
    h: &Harness,
    method: Method,
    uri: &str,
    s: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let res = h.call(method, uri, Some(s), body).await;
    (res.status(), body_json(res).await)
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_artist_creates_a_project_is_on_it_and_plans_it(pool: PgPool) {
    let h = harness(pool).await;
    let artist = builtin_artist(&h).await;
    let ari = h
        .studio
        .staff("Ari", "ari@xperie.nz", artist)
        .await
        .unwrap();
    let ari_s = h.session_for(ari).await;
    let company = h.studio.client_company("Kestrel").await.unwrap();
    // Someone else's project, which the artist is not on.
    let other = h.studio.project(company, "KES-1", "Other").await.unwrap();

    let (status, made) = send(
        &h,
        Method::POST,
        "/api/projects",
        &ari_s,
        Some(json!({ "company_id": company.as_uuid(), "name": "Aurora", "delivery_date": d(12, 20) })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    let id = made["id"].as_str().unwrap().to_string();

    // They are on it: it opens, it is in their list, and its plan is theirs to change.
    let (status, _) = send(
        &h,
        Method::GET,
        &format!("/api/projects/{id}"),
        &ari_s,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (_, list) = send(&h, Method::GET, "/api/projects", &ari_s, None).await;
    let ids: Vec<&str> = list
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|p| p["id"].as_str())
        .collect();
    assert!(ids.contains(&id.as_str()), "{list}");
    assert!(
        !ids.contains(&other.as_uuid().to_string().as_str()),
        "{list}"
    );
    let (status, ms) = send(
        &h,
        Method::POST,
        &format!("/api/projects/{id}/milestones"),
        &ari_s,
        Some(json!({ "name": "Look dev", "kind": "review", "planned_start": d(12, 2), "planned_end": d(12, 5) })),
    )
    .await;
    assert!(status.is_success(), "{status} {ms}");

    // Still only their own projects: someone else's is the plain not-found.
    let (status, _) = send(
        &h,
        Method::GET,
        &format!("/api/projects/{}", other.as_uuid()),
        &ari_s,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_lead_who_creates_a_project_is_not_made_a_member(pool: PgPool) {
    let h = harness(pool).await;
    let lena = h
        .studio
        .staff("Lena", "lena@xperie.nz", h.roles.lead)
        .await
        .unwrap();
    let lena_s = h.session_for(lena).await;
    let company = h.studio.client_company("Kestrel").await.unwrap();
    let (status, made) = send(
        &h,
        Method::POST,
        "/api/projects",
        &lena_s,
        Some(json!({ "company_id": company.as_uuid(), "name": "Beta" })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    let members: i64 =
        sqlx::query_scalar("select count(*) from app.project_members where user_id = $1")
            .bind(lena.as_uuid())
            .fetch_one(&h.studio.admin)
            .await
            .unwrap();
    assert_eq!(
        members, 0,
        "a role reaching every project needs no membership"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_freelancer_is_never_given_more_than_the_freelancer_list(pool: PgPool) {
    let h = harness(pool).await;
    let asha = h.admin_user().await;
    let asha_s = h.session_for(asha).await;
    let artist = builtin_artist(&h).await;
    let freelancer = h.roles.freelancer;
    let fay = h
        .studio
        .freelancer("Fay", "fay@example.com", freelancer, d(12, 31))
        .await
        .unwrap();

    // Moving a freelancer onto the Artist role (which now runs projects) is refused.
    let (status, body) = send(
        &h,
        Method::PATCH,
        &format!("/api/admin/users/{}", fay.as_uuid()),
        &asha_s,
        Some(json!({ "role_id": artist.0 })),
    )
    .await;
    assert_eq!(
        (status, body["error"].as_str()),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            Some("role_not_allowed_for_freelancer")
        )
    );

    // Nor can the Freelancer role a freelancer holds be given a right beyond its list.
    let (_, before) = send(&h, Method::GET, "/api/admin/roles", &asha_s, None).await;
    let role = before
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"].as_str() == Some(freelancer.0.to_string().as_str()))
        .expect("the Freelancer role is listed")
        .clone();
    let mut caps: Vec<Value> = role["caps"].as_array().unwrap().clone();
    caps.push(json!("project.create"));
    let (status, body) = send(
        &h,
        Method::PATCH,
        &format!("/api/admin/roles/{}", freelancer.0),
        &asha_s,
        Some(json!({ "caps": caps })),
    )
    .await;
    assert_eq!(
        (status, body["error"].as_str()),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            Some("role_not_allowed_for_freelancer")
        )
    );

    // And creating a project as a freelancer stays refused.
    let fay_s = h.session_for(fay).await;
    let company = h.studio.client_company("Kestrel").await.unwrap();
    let (status, _) = send(
        &h,
        Method::POST,
        "/api/projects",
        &fay_s,
        Some(json!({ "company_id": company.as_uuid(), "name": "Nope" })),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_artist_sees_colleagues_busy_elsewhere_without_the_project(pool: PgPool) {
    let h = harness(pool).await;
    let artist = builtin_artist(&h).await;
    let ari = h
        .studio
        .staff("Ari", "ari@xperie.nz", artist)
        .await
        .unwrap();
    let bea = h
        .studio
        .staff("Bea", "bea@xperie.nz", artist)
        .await
        .unwrap();
    let lena = h
        .studio
        .staff("Lena", "lena@xperie.nz", h.roles.lead)
        .await
        .unwrap();
    let company = h.studio.client_company("Kestrel").await.unwrap();
    let mine = h.studio.project(company, "KES-1", "Mine").await.unwrap();
    let secret = h
        .studio
        .project(company, "KES-2", "Secret launch")
        .await
        .unwrap();
    h.studio
        .member(mine, ari, None, MemberStatus::Active)
        .await
        .unwrap();
    h.studio
        .member(secret, bea, None, MemberStatus::Active)
        .await
        .unwrap();
    let m = h
        .studio
        .milestone(
            secret,
            0,
            "Hidden work",
            MilestoneKind::Internal,
            d(12, 3),
            d(12, 8),
        )
        .await
        .unwrap();
    h.studio
        .task(m, 0, "Hidden task", d(12, 4), d(12, 6), Some(bea))
        .await
        .unwrap();

    let uri = "/api/schedule?from=2026-12-01&to=2026-12-14";
    let ari_s = h.session_for(ari).await;
    let (status, view) = send(&h, Method::GET, uri, &ari_s, None).await;
    assert_eq!(status, StatusCode::OK, "{view}");
    assert_eq!(
        view["busy"],
        json!([{ "person": bea.as_uuid(), "start": "2026-12-04", "end": "2026-12-06" }])
    );
    let text = view.to_string();
    assert!(
        !text.contains("Secret launch") && !text.contains("Hidden"),
        "{text}"
    );

    // A Lead reaches every project: they see it in full, and nothing as "busy elsewhere".
    let lena_s = h.session_for(lena).await;
    let (_, view) = send(&h, Method::GET, uri, &lena_s, None).await;
    assert_eq!(view["busy"], json!([]));
    assert!(view.to_string().contains("Secret launch"));
    let _: UserId = bea;
}

/// D1 (owner, 23 Dec 2026): the sharing switches bite. On the project an artist created they keep
/// full control (settings, take back, finals, sharing without QC); a colleague they put on it does
/// not get the Lead's share there, so "the Lead shares" and "QC required" hold for them.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn only_the_projects_lead_changes_its_sharing(pool: PgPool) {
    let h = harness(pool).await;
    let artist = builtin_artist(&h).await;
    let ari = h
        .studio
        .staff("Ari", "ari@xperie.nz", artist)
        .await
        .unwrap();
    let omar = h
        .studio
        .staff("Omar", "omar@xperie.nz", artist)
        .await
        .unwrap();
    let (ari_s, omar_s) = (h.session_for(ari).await, h.session_for(omar).await);
    let company = h.studio.client_company("Kestrel").await.unwrap();
    let (status, made) = send(
        &h,
        Method::POST,
        "/api/projects",
        &ari_s,
        Some(json!({ "company_id": company.as_uuid(), "name": "Aurora", "delivery_date": d(12, 20) })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    let id = made["id"].as_str().unwrap().to_string();
    h.studio
        .assign(
            domain::ids::ProjectId(uuid::Uuid::parse_str(&id).unwrap()),
            omar,
        )
        .await
        .unwrap();
    let sharing = format!("/api/projects/{id}/sharing");
    let lead_only = json!({ "share_by": "lead", "qc_required": true });
    let (status, body) = send(&h, Method::PUT, &sharing, &omar_s, Some(lead_only.clone())).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    let (status, body) = send(&h, Method::PUT, &sharing, &ari_s, Some(lead_only)).await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
    // What the pages are told: the share is the creator's, not the colleague's.
    let caps = |me: &Value| -> Vec<String> {
        me["project_caps"][&id]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|c| c.as_str().map(str::to_string))
            .collect()
    };
    let (_, me) = send(&h, Method::GET, "/api/me", &omar_s, None).await;
    assert!(!caps(&me).contains(&"version.share".to_string()), "{me}");
    assert!(caps(&me).contains(&"version.upload".to_string()), "{me}");
    let (_, me) = send(&h, Method::GET, "/api/me", &ari_s, None).await;
    assert!(caps(&me).contains(&"version.share".to_string()), "{me}");
}
