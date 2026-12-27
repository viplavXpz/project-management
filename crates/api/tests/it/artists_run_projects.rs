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

/// Round 2 of the 23 Dec audit: Ari (built-in Artist) created "Aurora", so Ari leads it; Omar, a
/// colleague on it, and Gita, on it only as a guest (to QC a draft), do not.
struct Colleagues {
    h: Harness,
    ari: UserId,
    omar: UserId,
    gita: UserId,
    ari_s: String,
    omar_s: String,
    gita_s: String,
    id: String,
    project: domain::ids::ProjectId,
}

async fn colleagues(pool: PgPool) -> Colleagues {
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
    let gita = h
        .studio
        .staff("Gita", "gita@xperie.nz", artist)
        .await
        .unwrap();
    let (ari_s, omar_s, gita_s) = (
        h.session_for(ari).await,
        h.session_for(omar).await,
        h.session_for(gita).await,
    );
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
    let project = domain::ids::ProjectId(uuid::Uuid::parse_str(&id).unwrap());
    h.studio.assign(project, omar).await.unwrap();
    sqlx::query(
        "insert into app.project_members (project_id, user_id, studio_id, role_id, status, guest) \
         values ($1, $2, $3, null, 'active', true)",
    )
    .bind(project.as_uuid())
    .bind(gita.as_uuid())
    .bind(h.studio.id.as_uuid())
    .execute(&h.studio.admin)
    .await
    .unwrap();
    Colleagues {
        h,
        ari,
        omar,
        gita,
        ari_s,
        omar_s,
        gita_s,
        id,
        project,
    }
}

fn caps_on(me: &Value, project: &str) -> Vec<String> {
    me["project_caps"][project]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|c| c.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

/// 3.1: the contact leads the project (D1), so only its Lead changes it: a colleague (or a guest)
/// cannot set or clear it, even to someone who may be the contact; the creator can.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn only_the_lead_changes_the_projects_contact(pool: PgPool) {
    let w = colleagues(pool).await;
    let lena =
        w.h.studio
            .staff("Lena", "lena@xperie.nz", w.h.roles.lead)
            .await
            .unwrap();
    let uri = format!("/api/projects/{}/contact", w.id);
    let (status, view) = send(&w.h, Method::GET, &uri, &w.omar_s, None).await;
    assert_eq!(status, StatusCode::OK, "{view}");
    assert_eq!(view["can_set"], false, "{view}");
    assert!(view["candidates"].is_null(), "{view}");
    for s in [&w.omar_s, &w.gita_s] {
        for to in [json!(lena.as_uuid()), json!(w.omar.as_uuid()), json!(null)] {
            let (status, body) =
                send(&w.h, Method::PUT, &uri, s, Some(json!({ "user_id": to }))).await;
            assert_eq!(status, StatusCode::NOT_FOUND, "{to}: {body}");
        }
    }
    let (_, me) = send(&w.h, Method::GET, "/api/me", &w.omar_s, None).await;
    assert!(
        !caps_on(&me, &w.id).contains(&"version.share".to_string()),
        "{me}"
    );

    // The creator may hand the client over to a Lead Artist.
    let (_, view) = send(&w.h, Method::GET, &uri, &w.ari_s, None).await;
    assert_eq!(view["can_set"], true, "{view}");
    let (status, body) = send(
        &w.h,
        Method::PUT,
        &uri,
        &w.ari_s,
        Some(json!({ "user_id": lena.as_uuid() })),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
}

/// 3.2: under D1 the creator and the contact are the Lead; someone who only assigns work cannot
/// take them off the project. Anyone else can still be taken off.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_colleague_cannot_take_the_lead_off_the_project(pool: PgPool) {
    let w = colleagues(pool).await;
    let off = |who: UserId| format!("/api/projects/{}/studio-people/{}", w.id, who.as_uuid());
    let (status, body) = send(&w.h, Method::DELETE, &off(w.ari), &w.omar_s, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    let on: bool = sqlx::query_scalar(
        "select exists (select 1 from app.project_members \
                        where project_id = $1 and user_id = $2 and status = 'active')",
    )
    .bind(w.project.as_uuid())
    .bind(w.ari.as_uuid())
    .fetch_one(&w.h.studio.admin)
    .await
    .unwrap();
    assert!(on, "the creator stays on it");

    // A Lead Artist (every project) may, and the creator may take a colleague off.
    let lena =
        w.h.studio
            .staff("Lena", "lena@xperie.nz", w.h.roles.lead)
            .await
            .unwrap();
    let lena_s = w.h.session_for(lena).await;
    let (status, body) = send(&w.h, Method::DELETE, &off(w.omar), &w.ari_s, None).await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
    let (status, body) = send(&w.h, Method::DELETE, &off(w.ari), &lena_s, None).await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
}

/// 3.4: a guest (here to QC a draft) who is then given real work on the project becomes a full
/// member there, with their role's rights rather than a freelancer's.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_guest_given_work_on_the_project_is_no_longer_a_guest(pool: PgPool) {
    let w = colleagues(pool).await;
    let (_, me) = send(&w.h, Method::GET, "/api/me", &w.gita_s, None).await;
    assert!(
        !caps_on(&me, &w.id).contains(&"client_decision.record".to_string()),
        "a guest: {me}"
    );
    let m =
        w.h.studio
            .milestone(
                w.project,
                1,
                "Lighting",
                MilestoneKind::Internal,
                d(12, 2),
                d(12, 4),
            )
            .await
            .unwrap();
    let (status, body) = send(
        &w.h,
        Method::PUT,
        &format!(
            "/api/projects/{}/milestones/{}/assignees",
            w.id,
            m.as_uuid()
        ),
        &w.ari_s,
        Some(json!({ "user_ids": [w.gita.as_uuid()] })),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
    let guest: bool = sqlx::query_scalar(
        "select guest from app.project_members where project_id = $1 and user_id = $2",
    )
    .bind(w.project.as_uuid())
    .bind(w.gita.as_uuid())
    .fetch_one(&w.h.studio.admin)
    .await
    .unwrap();
    assert!(!guest);
    let (_, me) = send(&w.h, Method::GET, "/api/me", &w.gita_s, None).await;
    let caps = caps_on(&me, &w.id);
    assert!(caps.contains(&"task.edit".to_string()), "{me}");
    for lead in ["version.share", "client_decision.record"] {
        assert!(
            !caps.contains(&lead.to_string()),
            "still not the Lead: {me}"
        );
    }
}

/// B16 (owner, 26 Dec 2026): the Lead's powers on a project (`db::roles::LEAD_CAPS`) are its
/// creator's, its contact's, an Admin's and a Lead Artist's. Omar, an artist assigned to Ari's
/// project, keeps drafts, comments and tasks there, and is refused the rest: the project's
/// settings, archiving, sending the plan, recording the client's decisions, inviting client
/// people, extra rounds, rounds not counted, and taking a colleague off. The database decides the
/// same (`app.current_user_has_project_cap`).
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn only_the_lead_holds_the_leads_powers(pool: PgPool) {
    let w = colleagues(pool).await;
    let lena =
        w.h.studio
            .staff("Lena", "lena@xperie.nz", w.h.roles.lead)
            .await
            .unwrap();
    let asha = w.h.admin_user().await;
    let carla =
        w.h.studio
            .staff("Carla", "carla@xperie.nz", builtin_artist(&w.h).await)
            .await
            .unwrap();
    w.h.studio.assign(w.project, carla).await.unwrap();
    sqlx::query("update app.projects set contact_user_id = $2 where id = $1")
        .bind(w.project.as_uuid())
        .bind(carla.as_uuid())
        .execute(&w.h.studio.admin)
        .await
        .unwrap();
    let leads = [
        ("creator", w.ari),
        ("contact", carla),
        ("Admin", asha),
        ("Lead Artist", lena),
    ];
    let keys: Vec<&str> = db::roles::LEAD_CAPS.iter().map(|c| c.key()).collect();

    // What the pages are told.
    let (_, me) = send(&w.h, Method::GET, "/api/me", &w.omar_s, None).await;
    let omar_caps = caps_on(&me, &w.id);
    for key in &keys {
        assert!(!omar_caps.contains(&key.to_string()), "{key}: {me}");
    }
    for key in [
        "version.upload",
        "comment.create",
        "comment.assign",
        "task.edit",
        "task.assign",
    ] {
        assert!(omar_caps.contains(&key.to_string()), "keeps {key}: {me}");
    }
    let (_, me) = send(&w.h, Method::GET, "/api/me", &w.ari_s, None).await;
    for key in &keys {
        assert!(
            caps_on(&me, &w.id).contains(&key.to_string()),
            "{key}: {me}"
        );
    }

    // The database says the same, for each key and each kind of Lead.
    let has = async |user: UserId, cap: &str| -> bool {
        db::tx::with_user(&w.h.db.app, user, async |c| {
            sqlx::query_scalar("select app.current_user_has_project_cap($1, $2)")
                .bind(w.project.as_uuid())
                .bind(cap)
                .fetch_one(c)
                .await
        })
        .await
        .unwrap()
    };
    for key in &keys {
        assert!(!has(w.omar, key).await, "an assigned artist: {key}");
        assert!(!has(w.gita, key).await, "a guest: {key}");
        for (who, user) in leads {
            assert!(has(user, key).await, "{who}: {key}");
        }
    }
    for key in [
        "version.upload",
        "comment.create",
        "task.edit",
        "task.assign",
    ] {
        assert!(has(w.omar, key).await, "an assigned artist keeps {key}");
    }

    // The routes refuse him, as if the project were not there.
    let project = format!("/api/projects/{}", w.id);
    let refused = (StatusCode::NOT_FOUND, json!({ "error": "not_found" }));
    for (method, uri, body) in [
        (
            Method::PATCH,
            project.clone(),
            Some(json!({ "round_limit": 3 })),
        ),
        (Method::POST, format!("{project}/plan/send"), None),
        (
            Method::DELETE,
            format!("{project}/studio-people/{}", w.gita.as_uuid()),
            None,
        ),
        (Method::POST, format!("{project}/archive"), None),
    ] {
        assert_eq!(
            send(&w.h, method.clone(), &uri, &w.omar_s, body).await,
            refused,
            "{method} {uri}"
        );
    }
    let on: bool = sqlx::query_scalar(
        "select exists (select 1 from app.project_members \
                        where project_id = $1 and user_id = $2 and status = 'active')",
    )
    .bind(w.project.as_uuid())
    .bind(w.gita.as_uuid())
    .fetch_one(&w.h.studio.admin)
    .await
    .unwrap();
    assert!(on, "Gita is still on the project");

    // The creator may.
    let (status, body) = send(
        &w.h,
        Method::PATCH,
        &project,
        &w.ari_s,
        Some(json!({ "round_limit": 3 })),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
    let (status, body) = send(
        &w.h,
        Method::DELETE,
        &format!("{project}/studio-people/{}", w.gita.as_uuid()),
        &w.ari_s,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
    let (status, body) = send(
        &w.h,
        Method::POST,
        &format!("{project}/archive"),
        &w.ari_s,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
}

/// The review milestone "Look" of Aurora.
async fn look(w: &Colleagues) -> domain::ids::MilestoneId {
    w.h.studio
        .milestone(
            w.project,
            1,
            "Look",
            MilestoneKind::Review,
            d(12, 2),
            d(12, 4),
        )
        .await
        .unwrap()
}

/// A ready internal draft of `m`, made by `by` from a file `by` uploaded.
async fn draft(w: &Colleagues, m: domain::ids::MilestoneId, by: UserId, number: i32) -> uuid::Uuid {
    use db::testing::{NewFile, NewVersion};
    let s = &w.h.studio;
    let slot = s
        .slot(m, number, &format!("Shot {number}"), by)
        .await
        .unwrap();
    let file = s
        .file(NewFile::ready(w.project, "review", "shot.mp4", by))
        .await
        .unwrap();
    s.version(NewVersion {
        items: &[(slot, file)],
        ..NewVersion::internal(m, number, by)
    })
    .await
    .unwrap()
}

/// The drafts on the Home of whoever `s` is, ready to share.
async fn ready(w: &Colleagues, s: &str) -> Vec<String> {
    let (status, home) = send(&w.h, Method::GET, "/api/home/studio", s, None).await;
    assert_eq!(status, StatusCode::OK, "{home}");
    home["needs_you"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|i| i["kind"] == "version_ready_to_share")
        .filter_map(|i| i["version_id"].as_str().map(str::to_string))
        .collect()
}

/// 3.5 and B3: where the artists share, the colleague who made a ready draft gets its Home row and
/// the Lead does not; a guest's own draft is the Lead's (a guest never shares).
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_maker_not_the_lead_gets_the_ready_draft_where_artists_share(pool: PgPool) {
    let w = colleagues(pool).await;
    let m = look(&w).await;
    let omars = draft(&w, m, w.omar, 1).await.to_string();
    assert_eq!(
        ready(&w, &w.omar_s).await,
        std::slice::from_ref(&omars),
        "the maker's row"
    );
    assert!(ready(&w, &w.ari_s).await.is_empty(), "not the Lead's");

    // A guest's draft (the newest of the milestone): the guest never shares it (B3).
    let gitas = draft(&w, m, w.gita, 2).await.to_string();
    assert!(ready(&w, &w.gita_s).await.is_empty());
    assert_eq!(ready(&w, &w.ari_s).await, std::slice::from_ref(&gitas));
    let (status, body) = send(
        &w.h,
        Method::POST,
        &format!("/api/projects/{}/versions/{gitas}/share", w.id),
        &w.gita_s,
        None,
    )
    .await;
    assert!(
        status == StatusCode::NOT_FOUND || status == StatusCode::FORBIDDEN,
        "{status} {body}"
    );
}

/// Round 3 (4.1, stu #4): where the artists share, a draft only a freelancer made is the Lead's
/// Home row, not every staff artist's. An artist's Home has only the drafts they made or uploaded
/// to; any artist on the project may still share the freelancer's from the review room.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_freelancers_draft_is_the_leads_row_not_every_artists(pool: PgPool) {
    let w = colleagues(pool).await;
    let artist = builtin_artist(&w.h).await;
    let meera =
        w.h.studio
            .staff("Meera", "meera@xperie.nz", artist)
            .await
            .unwrap();
    w.h.studio.assign(w.project, meera).await.unwrap();
    let meera_s = w.h.session_for(meera).await;
    let ends = NaiveDate::from_ymd_opt(2027, 12, 1).unwrap();
    let zed =
        w.h.studio
            .freelancer("Zed", "zed@free.example", w.h.roles.freelancer, ends)
            .await
            .unwrap();
    w.h.studio.assign(w.project, zed).await.unwrap();
    let zed_s = w.h.session_for(zed).await;
    let m = look(&w).await;

    let zeds = draft(&w, m, zed, 1).await.to_string();
    assert_eq!(
        ready(&w, &w.ari_s).await,
        std::slice::from_ref(&zeds),
        "the Lead's: no artist made it"
    );
    for (who, s) in [("Omar", &w.omar_s), ("Meera", &meera_s), ("Zed", &zed_s)] {
        assert!(ready(&w, s).await.is_empty(), "not on {who}'s Home");
    }
    // Omar may still share it, from the review room.
    let uri = format!("/api/projects/{}/versions/{zeds}", w.id);
    let (status, seen) = send(&w.h, Method::GET, &uri, &w.omar_s, None).await;
    assert_eq!(status, StatusCode::OK, "{seen}");
    assert_eq!(seen["may_share"], true, "{seen}");

    // Meera's own draft is hers alone.
    let meeras = draft(&w, m, meera, 2).await.to_string();
    assert_eq!(ready(&w, &meera_s).await, std::slice::from_ref(&meeras));
    assert!(ready(&w, &w.omar_s).await.is_empty());
    assert!(ready(&w, &w.ari_s).await.is_empty());
}

/// 3.6: "Preview as Artist" shows an Assigned role as on a colleague's project: no share.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_role_preview_shows_an_artist_without_the_leads_share(pool: PgPool) {
    let w = colleagues(pool).await;
    let artist = builtin_artist(&w.h).await;
    let asha = w.h.admin_user().await;
    let asha_s = w.h.session_for(asha).await;
    let res =
        w.h.call(
            Method::POST,
            &format!("/api/admin/preview/role/{}", artist.0),
            Some(&asha_s),
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    let cookies = set_cookies(&res);
    let token = cookie_value(&cookies, "xp_session").unwrap();
    let admin = cookie_value(&cookies, "xp_session_admin").unwrap();
    let me = body_json(
        w.h.get(
            "/api/me",
            Some(&format!("xp_session={token}; xp_session_admin={admin}")),
        )
        .await,
    )
    .await;
    let caps = caps_on(&me, &w.id);
    assert!(caps.contains(&"version.upload".to_string()), "{me}");
    assert!(!caps.contains(&"version.share".to_string()), "{me}");
}

/// Round 6 (6.1, owner B16): an artist on a colleague's project may assign its tasks but may not
/// take a colleague off it, also not by reassigning or deleting the colleague's last task or
/// dropping them from their milestone: Carl, Dana and Erin stay on Ari's project. Omar's own last
/// assignment still ends his own access, and the creator's reassignment takes Carl off as before.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn only_the_lead_takes_a_colleague_off_by_moving_their_last_work(pool: PgPool) {
    let w = colleagues(pool).await;
    let artist = builtin_artist(&w.h).await;
    let mut team = Vec::new();
    for (name, email) in [
        ("Carl", "carl@xperie.nz"),
        ("Dana", "dana@xperie.nz"),
        ("Erin", "erin@xperie.nz"),
    ] {
        let u = w.h.studio.staff(name, email, artist).await.unwrap();
        w.h.studio.assign(w.project, u).await.unwrap();
        team.push(u);
    }
    let (carl, dana, erin) = (team[0], team[1], team[2]);
    let m =
        w.h.studio
            .milestone(
                w.project,
                10,
                "Rig",
                MilestoneKind::Internal,
                d(12, 7),
                d(12, 11),
            )
            .await
            .unwrap();
    let light =
        w.h.studio
            .milestone(
                w.project,
                11,
                "Light",
                MilestoneKind::Internal,
                d(12, 14),
                d(12, 16),
            )
            .await
            .unwrap();
    // Each one's only work: Carl's task, Dana's task, Erin's milestone.
    let rig =
        w.h.studio
            .task(m, 0, "Rig the car", d(12, 7), d(12, 9), Some(carl))
            .await
            .unwrap();
    let paint =
        w.h.studio
            .task(m, 1, "Paint", d(12, 9), d(12, 11), Some(dana))
            .await
            .unwrap();
    sqlx::query(
        "insert into app.milestone_assignees (milestone_id, user_id, studio_id, project_id) \
         select id, $2, studio_id, project_id from app.milestones where id = $1",
    )
    .bind(light.as_uuid())
    .bind(erin.as_uuid())
    .execute(&w.h.studio.admin)
    .await
    .unwrap();
    let active = async |user: UserId| -> bool {
        sqlx::query_scalar(
            "select exists (select 1 from app.project_members \
                            where project_id = $1 and user_id = $2 and status = 'active')",
        )
        .bind(w.project.as_uuid())
        .bind(user.as_uuid())
        .fetch_one(&w.h.studio.admin)
        .await
        .unwrap()
    };
    let task_uri = |t: domain::ids::TaskId| {
        format!(
            "/api/projects/{}/milestones/{}/tasks/{}",
            w.id,
            m.as_uuid(),
            t.as_uuid()
        )
    };

    // Omar reassigns Carl's task to himself, deletes Dana's and empties Erin's milestone.
    let (status, body) = send(
        &w.h,
        Method::PATCH,
        &task_uri(rig),
        &w.omar_s,
        Some(json!({ "assignee_user_id": w.omar.as_uuid(), "accept_access_ends": true })),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
    let (status, body) = send(
        &w.h,
        Method::DELETE,
        &format!("{}?accept_access_ends=true", task_uri(paint)),
        &w.omar_s,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
    let (status, body) = send(
        &w.h,
        Method::PUT,
        &format!(
            "/api/projects/{}/milestones/{}/assignees",
            w.id,
            light.as_uuid()
        ),
        &w.omar_s,
        // Not asked first: Erin keeps her access, so there is nobody to name in `409 access_ends`.
        Some(json!({ "user_ids": [] })),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
    for (who, user) in [("Carl", carl), ("Dana", dana), ("Erin", erin)] {
        assert!(active(user).await, "{who} stays on the project");
    }
    let released: i64 = sqlx::query_scalar(
        "select count(*) from app.audit_events where action = 'project_member.released'",
    )
    .fetch_one(&w.h.studio.admin)
    .await
    .unwrap();
    assert_eq!(released, 0);

    // Omar's own last assignment still ends his own access.
    let (status, body) = send(
        &w.h,
        Method::PATCH,
        &task_uri(rig),
        &w.omar_s,
        Some(json!({ "assignee_user_id": carl.as_uuid(), "accept_access_ends": true })),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
    assert!(!active(w.omar).await, "Omar's own access ended");

    // The creator leads it: moving Carl's last task takes him off.
    let (status, body) = send(
        &w.h,
        Method::PATCH,
        &task_uri(rig),
        &w.ari_s,
        Some(json!({ "assignee_user_id": w.ari.as_uuid(), "accept_access_ends": true })),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
    assert!(!active(carl).await, "the creator took Carl off");
}

/// Round 7 (5.8): Omar, on Ari's project, empties a step he shares with Erin, the only work of
/// each. Only the Lead takes a colleague off (B16), so the `409 access_ends` names Omar alone;
/// with his consent his own access ends and Erin stays.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_colleague_emptying_a_shared_step_is_asked_only_about_himself(pool: PgPool) {
    let w = colleagues(pool).await;
    let artist = builtin_artist(&w.h).await;
    let erin =
        w.h.studio
            .staff("Erin", "erin@xperie.nz", artist)
            .await
            .unwrap();
    w.h.studio.assign(w.project, erin).await.unwrap();
    let light =
        w.h.studio
            .milestone(
                w.project,
                10,
                "Light",
                MilestoneKind::Internal,
                d(12, 14),
                d(12, 16),
            )
            .await
            .unwrap();
    for u in [w.omar, erin] {
        sqlx::query(
            "insert into app.milestone_assignees (milestone_id, user_id, studio_id, project_id) \
             select id, $2, studio_id, project_id from app.milestones where id = $1",
        )
        .bind(light.as_uuid())
        .bind(u.as_uuid())
        .execute(&w.h.studio.admin)
        .await
        .unwrap();
    }
    let active = async |user: UserId| -> bool {
        sqlx::query_scalar(
            "select exists (select 1 from app.project_members \
                            where project_id = $1 and user_id = $2 and status = 'active')",
        )
        .bind(w.project.as_uuid())
        .bind(user.as_uuid())
        .fetch_one(&w.h.studio.admin)
        .await
        .unwrap()
    };
    let uri = format!(
        "/api/projects/{}/milestones/{}/assignees",
        w.id,
        light.as_uuid()
    );
    let (status, body) = send(
        &w.h,
        Method::PUT,
        &uri,
        &w.omar_s,
        Some(json!({ "user_ids": [] })),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["error"], "access_ends", "{body}");
    let named: Vec<&str> = body["people"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|p| p["name"].as_str())
        .collect();
    assert_eq!(named, ["Omar"], "{body}");
    assert!(active(w.omar).await && active(erin).await, "nothing saved");

    let (status, body) = send(
        &w.h,
        Method::PUT,
        &uri,
        &w.omar_s,
        Some(json!({ "user_ids": [], "accept_access_ends": true })),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
    assert!(!active(w.omar).await, "Omar's own access ended");
    assert!(active(erin).await, "Erin stays on the project");
}

/// Round 7 (5.4, owner B23): an edit that takes back the plan the client has, or reopens one they
/// confirmed, is the project's Lead's. Omar renames a client-facing step on a draft plan and an
/// internal step on a sent one; renaming the client-facing step on the sent plan, or adding one,
/// is `422 plan_sent_lead_only` with nothing written. Ari, who created the project, may.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn only_the_lead_changes_the_plan_the_client_has(pool: PgPool) {
    let w = colleagues(pool).await;
    let review =
        w.h.studio
            .milestone(
                w.project,
                10,
                "Look review",
                MilestoneKind::Review,
                d(12, 7),
                d(12, 9),
            )
            .await
            .unwrap();
    let grade =
        w.h.studio
            .milestone(
                w.project,
                11,
                "Grade",
                MilestoneKind::Internal,
                d(12, 10),
                d(12, 11),
            )
            .await
            .unwrap();
    let set_plan = async |status: &str| {
        sqlx::query("update app.projects set plan_status = $2 where id = $1")
            .bind(w.project.as_uuid())
            .bind(status)
            .execute(&w.h.studio.admin)
            .await
            .unwrap();
    };
    let plan = async || -> String {
        sqlx::query_scalar("select plan_status from app.projects where id = $1")
            .bind(w.project.as_uuid())
            .fetch_one(&w.h.studio.admin)
            .await
            .unwrap()
    };
    let name_of = async |m: domain::ids::MilestoneId| -> String {
        sqlx::query_scalar("select name from app.milestones where id = $1")
            .bind(m.as_uuid())
            .fetch_one(&w.h.studio.admin)
            .await
            .unwrap()
    };
    let ms =
        |m: domain::ids::MilestoneId| format!("/api/projects/{}/milestones/{}", w.id, m.as_uuid());
    let list = format!("/api/projects/{}/milestones", w.id);
    let hero = json!({ "name": "Hero review", "kind": "review",
                       "planned_start": d(12, 14), "planned_end": d(12, 15) });

    // A draft plan: the team edits what the client will see.
    let (status, body) = send(
        &w.h,
        Method::PATCH,
        &ms(review),
        &w.omar_s,
        Some(json!({ "name": "Look review 1" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");

    // Sent: renaming the client-facing step or adding one would take the plan back.
    set_plan("sent").await;
    for (method, uri, body) in [
        (Method::PATCH, ms(review), json!({ "name": "Look" })),
        (Method::POST, list.clone(), hero.clone()),
    ] {
        let (status, res) = send(&w.h, method.clone(), &uri, &w.omar_s, Some(body)).await;
        assert_eq!(
            (status, res["error"].clone()),
            (
                StatusCode::UNPROCESSABLE_ENTITY,
                json!("plan_sent_lead_only")
            ),
            "{method} {uri}: {res}"
        );
    }
    assert_eq!(plan().await, "sent");
    assert_eq!(name_of(review).await, "Look review 1");
    // An internal step leaves the client's plan alone.
    let (status, body) = send(
        &w.h,
        Method::PATCH,
        &ms(grade),
        &w.omar_s,
        Some(json!({ "name": "Grade and finish" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(plan().await, "sent");
    // The Lead may: the plan goes back to Draft.
    let (status, body) = send(
        &w.h,
        Method::PATCH,
        &ms(review),
        &w.ari_s,
        Some(json!({ "name": "Look" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["plan_status"], "draft", "{body}");

    // Confirmed: a client-facing step joining it reopens the plan.
    set_plan("confirmed").await;
    let (status, res) = send(&w.h, Method::POST, &list, &w.omar_s, Some(hero.clone())).await;
    assert_eq!(
        (status, res["error"].clone()),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            json!("plan_sent_lead_only")
        ),
        "{res}"
    );
    assert_eq!(plan().await, "confirmed");
    let (status, body) = send(&w.h, Method::POST, &list, &w.ari_s, Some(hero)).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(plan().await, "draft");
}

/// Round 6 (6.6): a guest is never offered brief files, which the server refuses anyone held to a
/// freelancer's limits; drafts and comments stay. B19: Omar, on Ari's project, is not offered the
/// agreed dates, the client-visible note or the watermark; Ari is.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn what_the_pages_offer_a_guest_and_a_colleague(pool: PgPool) {
    let w = colleagues(pool).await;
    let (_, me) = send(&w.h, Method::GET, "/api/me", &w.gita_s, None).await;
    let gita = caps_on(&me, &w.id);
    assert!(!gita.contains(&"brief.upload".to_string()), "{me}");
    for keep in ["version.upload", "comment.create"] {
        assert!(gita.contains(&keep.to_string()), "{keep}: {me}");
    }
    let (_, me) = send(&w.h, Method::GET, "/api/me", &w.omar_s, None).await;
    let omar = caps_on(&me, &w.id);
    let (_, me_ari) = send(&w.h, Method::GET, "/api/me", &w.ari_s, None).await;
    let ari = caps_on(&me_ari, &w.id);
    for b19 in [
        "date_change.request",
        "studio_note.post",
        "watermark.manage",
    ] {
        assert!(!omar.contains(&b19.to_string()), "{b19}: {me}");
        assert!(ari.contains(&b19.to_string()), "{b19}: {me_ari}");
    }
    assert!(omar.contains(&"milestone.edit".to_string()), "{me}");
}
