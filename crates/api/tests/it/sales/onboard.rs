//! Lane H: onboarding a sales company into the portal (design §11).

use axum::http::{Method, StatusCode};
use db::sales::testing as fx;
use domain::ids::UserId;
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

use crate::common::*;

struct Setup {
    w: fx::SalesWorld,
    /// A studio Lead (holds `project.create`).
    studio_lead: UserId,
    company: Uuid,
    anu: Uuid,
    bela: Uuid,
    other: Uuid,
}

async fn setup(h: &Harness) -> Setup {
    let mut c = h.db.admin.acquire().await.unwrap();
    let w = fx::world_in(&h.studio, &mut c, h.roles).await.unwrap();
    let studio_lead = h
        .studio
        .staff("Lena Lead", "lena@xperie.nz", h.roles.lead)
        .await
        .unwrap();
    let co = fx::company(&mut c, w.studio, Some(w.rep_a), "Brightleaf")
        .await
        .unwrap();
    let anu = fx::person(&mut c, co, "Anu Rao", "DC", Some("+919800000001"))
        .await
        .unwrap();
    let bela = fx::person(&mut c, co, "Bela Nair", "MS", Some("+919800000002"))
        .await
        .unwrap();
    let other = fx::person(&mut c, co, "Chitra Das", "FU", Some("+919800000003"))
        .await
        .unwrap();
    sqlx::query("update app.sales_people set email = 'anu@brightleaf.example' where id = $1")
        .bind(anu.as_uuid())
        .execute(&mut *c)
        .await
        .unwrap();
    Setup {
        w,
        studio_lead,
        company: co.as_uuid(),
        anu: anu.as_uuid(),
        bela: bela.as_uuid(),
        other: other.as_uuid(),
    }
}

async fn post(h: &Harness, user: UserId, body: Value) -> (StatusCode, Value) {
    let s = h.session_for(user).await;
    let res = h
        .call(Method::POST, "/api/sales/onboard", Some(&s), Some(body))
        .await;
    (res.status(), body_json(res).await)
}

fn request(s: &Setup) -> Value {
    json!({
        "company_id": s.company,
        "project_name": "Launch film",
        "contact_person_ids": [s.anu, s.bela],
    })
}

async fn count(h: &Harness, sql: &str) -> i64 {
    sqlx::query_scalar(sql)
        .fetch_one(&h.db.admin)
        .await
        .unwrap()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn onboarding_creates_one_client_and_one_draft_project_and_links_them(pool: PgPool) {
    let h = harness(pool).await;
    let s = setup(&h).await;
    let (st, b) = post(&h, s.w.rep_a, request(&s)).await;
    assert_eq!(st, StatusCode::CREATED, "{b}");
    let client = b["client_company_id"].as_str().unwrap().to_string();
    let project = b["project_id"].as_str().unwrap().to_string();
    assert_eq!(b["project_code"], "BRIG-26-1");
    assert_eq!(
        count(
            &h,
            "select count(*) from app.companies where name = 'Brightleaf' and client_since is not null"
        )
        .await,
        1
    );
    let (name, plan, company, code): (String, String, Uuid, String) = sqlx::query_as(
        "select name, plan_status, client_company_id, code from app.projects where id = $1",
    )
    .bind(project.parse::<Uuid>().unwrap())
    .fetch_one(&h.db.admin)
    .await
    .unwrap();
    assert_eq!(
        (name.as_str(), plan.as_str(), code.as_str()),
        ("Launch film", "draft", "BRIG-26-1")
    );
    assert_eq!(company.to_string(), client);
    // One company record: the same company became the client (0097).
    assert_eq!(client, s.company.to_string());
    assert_eq!(count(&h, "select count(*) from app.companies").await, 1);
    assert_eq!(
        count(&h, "select count(*) from app.project_members").await,
        0
    );
    // The studio note is the project's line for the client (QA I5): onboarding leaves it empty.
    // The contacts go to the studio's notice instead (`admins_and_leads_are_notified`).
    assert_eq!(count(&h, "select count(*) from app.studio_notes").await, 0);
    assert_eq!(
        count(&h, "select count(*) from app.audit_events where action in ('sales.onboarded', 'project.created', 'company.became_client')")
            .await,
        3
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_contacts_become_co_with_a_timeline_entry(pool: PgPool) {
    let h = harness(pool).await;
    let s = setup(&h).await;
    let (st, _) = post(&h, s.w.rep_a, request(&s)).await;
    assert_eq!(st, StatusCode::CREATED);
    for p in [s.anu, s.bela] {
        let (status, lane): (String, String) =
            sqlx::query_as("select status, lane from app.sales_people where id = $1")
                .bind(p)
                .fetch_one(&h.db.admin)
                .await
                .unwrap();
        assert_eq!((status.as_str(), lane.as_str()), ("CO", "closed"));
        let summary: String = sqlx::query_scalar(
            "select summary from app.sales_timeline where person_id = $1 and kind = 'onboarded'",
        )
        .bind(p)
        .fetch_one(&h.db.admin)
        .await
        .unwrap();
        assert_eq!(summary, "Onboarded. Project: Launch film");
    }
    // The colleague who was not named is left as they were.
    let status: String = sqlx::query_scalar("select status from app.sales_people where id = $1")
        .bind(s.other)
        .fetch_one(&h.db.admin)
        .await
        .unwrap();
    assert_eq!(status, "FU");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn no_invitation_is_sent(pool: PgPool) {
    let h = harness(pool).await;
    let s = setup(&h).await;
    let (st, _) = post(&h, s.w.rep_a, request(&s)).await;
    assert_eq!(st, StatusCode::CREATED);
    assert!(h.email.sent().is_empty());
    assert!(h.wa.sent().is_empty());
    assert_eq!(count(&h, "select count(*) from app.invitations").await, 0);
    assert_eq!(count(&h, "select count(*) from app.notify_sends").await, 0);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn admins_and_leads_are_notified(pool: PgPool) {
    let h = harness(pool).await;
    let s = setup(&h).await;
    let (_, b) = post(&h, s.w.rep_a, request(&s)).await;
    let project = b["project_id"].as_str().unwrap();
    for who in [s.w.admin, s.studio_lead] {
        let session = h.session_for(who).await;
        let res = h
            .call(Method::GET, "/api/me/notices", Some(&session), None)
            .await;
        assert_eq!(res.status(), StatusCode::OK);
        let notices = body_json(res).await;
        let first = &notices["items"][0];
        assert_eq!(first["event"], "sales_onboarded", "{notices}");
        assert_eq!(
            first["title"],
            "Sales onboarded Brightleaf. Set up the project."
        );
        assert_eq!(first["read"], false);
        // The contacts, for the invitation later: only the studio sees this notice (QA I5).
        let body = first["body"].as_str().unwrap_or_default();
        assert!(
            body.starts_with(
                "Client contacts from sales: Anu Rao, anu@brightleaf.example, +919800000001"
            ),
            "{notices}"
        );
        assert!(body.contains("Bela Nair"), "{body}");
        assert!(!body.contains("Chitra"), "{body}");
    }
    let target: String = sqlx::query_scalar(
        "select target from app.notifications where user_id = $1 and event = 'sales_onboarded'",
    )
    .bind(s.w.admin.as_uuid())
    .fetch_one(&h.db.admin)
    .await
    .unwrap();
    assert_eq!(target, format!("/projects/{project}"));
    // Nobody else is told: not the rep who did it, not the sales lead, not the artist.
    assert_eq!(
        count(
            &h,
            "select count(*) from app.notifications where event = 'sales_onboarded'"
        )
        .await,
        2
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_second_press_answers_already_onboarded(pool: PgPool) {
    let h = harness(pool).await;
    let s = setup(&h).await;
    let (_, first) = post(&h, s.w.rep_a, request(&s)).await;
    let (st, b) = post(&h, s.w.rep_a, request(&s)).await;
    assert_eq!(st, StatusCode::CONFLICT);
    assert_eq!(b["code"], "already_onboarded");
    assert_eq!(b["project_id"], first["project_id"]);
    assert_eq!(count(&h, "select count(*) from app.projects").await, 1);
    assert_eq!(
        count(
            &h,
            "select count(*) from app.companies where client_since is not null"
        )
        .await,
        1
    );
    // The dialog is told the same before it opens.
    let session = h.session_for(s.w.rep_a).await;
    let res = h
        .call(
            Method::GET,
            &format!("/api/sales/onboard/{}/check", s.company),
            Some(&session),
            None,
        )
        .await;
    let check = body_json(res).await;
    assert_eq!(check["already_onboarded"], true);
    assert_eq!(check["project_id"], first["project_id"]);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn two_at_once_make_one_project(pool: PgPool) {
    let h = harness(pool).await;
    let s = setup(&h).await;
    let rep = h.session_for(s.w.rep_a).await;
    let lead = h.session_for(s.w.lead).await;
    let (a, b) = tokio::join!(
        h.call(
            Method::POST,
            "/api/sales/onboard",
            Some(&rep),
            Some(request(&s))
        ),
        h.call(
            Method::POST,
            "/api/sales/onboard",
            Some(&lead),
            Some(request(&s))
        ),
    );
    let mut got = [a.status().as_u16(), b.status().as_u16()];
    got.sort();
    assert_eq!(got, [201, 409]);
    assert_eq!(count(&h, "select count(*) from app.projects").await, 1);
    assert_eq!(
        count(
            &h,
            "select count(*) from app.companies where client_since is not null"
        )
        .await,
        1
    );
    assert_eq!(
        count(
            &h,
            "select count(*) from app.sales_timeline where kind = 'onboarded'"
        )
        .await,
        2
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_existing_client_can_be_reused(pool: PgPool) {
    let h = harness(pool).await;
    let s = setup(&h).await;
    let existing: Uuid = sqlx::query_scalar(
        "insert into app.companies (studio_id, name, client_since) values ($1, 'BRIGHTLEAF', now()) returning id",
    )
    .bind(h.studio.id.as_uuid())
    .fetch_one(&h.db.admin)
    .await
    .unwrap();
    let session = h.session_for(s.w.rep_a).await;
    let res = h
        .call(
            Method::GET,
            &format!("/api/sales/onboard/{}/check", s.company),
            Some(&session),
            None,
        )
        .await;
    let check = body_json(res).await;
    assert_eq!(
        check["existing_clients"],
        json!([{ "id": existing, "name": "BRIGHTLEAF" }])
    );
    assert_eq!(check["already_onboarded"], false);
    assert_eq!(check["people"].as_array().unwrap().len(), 3);
    // Without saying "use it", the server makes no second client.
    let (st, b) = post(&h, s.w.rep_a, request(&s)).await;
    assert_eq!(st, StatusCode::CONFLICT);
    assert_eq!(b["code"], "client_exists");
    assert_eq!(b["client_company_id"], json!(existing));
    assert_eq!(count(&h, "select count(*) from app.projects").await, 0);
    // A client that does not exist is refused.
    let mut body = request(&s);
    body["use_client_company_id"] = json!(Uuid::now_v7());
    let (st, b) = post(&h, s.w.rep_a, body).await;
    assert_eq!(
        (st, &b["error"]),
        (StatusCode::UNPROCESSABLE_ENTITY, &json!("unknown_company"))
    );
    let mut body = request(&s);
    body["use_client_company_id"] = json!(existing);
    let (st, b) = post(&h, s.w.rep_a, body).await;
    assert_eq!(st, StatusCode::CREATED, "{b}");
    assert_eq!(b["client_company_id"], json!(existing));
    assert_eq!(b["merged"], true);
    assert_eq!(
        count(
            &h,
            "select count(*) from app.companies where client_since is not null"
        )
        .await,
        1
    );
    // The prospect was merged into the client: gone, its people at the client.
    assert_eq!(count(&h, "select count(*) from app.companies").await, 1);
    assert_eq!(b["project_code"], "BRIG-26-1");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn another_reps_company_is_404(pool: PgPool) {
    let h = harness(pool).await;
    let s = setup(&h).await;
    let (st, _) = post(&h, s.w.rep_b, request(&s)).await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    let session = h.session_for(s.w.rep_b).await;
    let res = h
        .call(
            Method::GET,
            &format!("/api/sales/onboard/{}/check", s.company),
            Some(&session),
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
    assert_eq!(count(&h, "select count(*) from app.projects").await, 0);
    assert_eq!(
        count(
            &h,
            "select count(*) from app.companies where client_since is not null"
        )
        .await,
        0
    );
    // A studio artist never sees the sales area at all.
    let (st, _) = post(&h, s.w.artist, request(&s)).await;
    assert_eq!(st, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_sales_only_rep_can_onboard_without_any_studio_capability(pool: PgPool) {
    let h = harness(pool).await;
    let s = setup(&h).await;
    let session = h.session_for(s.w.rep_a).await;
    let me = body_json(h.me(&session).await).await;
    assert_eq!(me["studio_caps"], json!([]));
    assert_eq!(me["sales_caps"], json!(["sales.use"]));
    let (st, b) = post(&h, s.w.rep_a, request(&s)).await;
    assert_eq!(st, StatusCode::CREATED, "{b}");
    // The rep still has no way into the studio's projects.
    let res = h
        .call(
            Method::GET,
            &format!("/api/projects/{}", b["project_id"].as_str().unwrap()),
            Some(&session),
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
    // The studio Lead sees it and can open it.
    let lead = h.session_for(s.studio_lead).await;
    let res = h
        .call(
            Method::GET,
            &format!("/api/projects/{}", b["project_id"].as_str().unwrap()),
            Some(&lead),
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::OK);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_request_is_checked(pool: PgPool) {
    let h = harness(pool).await;
    let s = setup(&h).await;
    let mut body = request(&s);
    body["project_name"] = json!("   ");
    let (st, b) = post(&h, s.w.rep_a, body).await;
    assert_eq!(
        (st, &b["error"]),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            &json!("invalid_project_name")
        )
    );
    let mut body = request(&s);
    body["contact_person_ids"] = json!([]);
    let (st, b) = post(&h, s.w.rep_a, body).await;
    assert_eq!(
        (st, &b["error"]),
        (StatusCode::UNPROCESSABLE_ENTITY, &json!("contact_needed"))
    );
    let mut body = request(&s);
    body["contact_person_ids"] = json!([Uuid::now_v7()]);
    let (st, b) = post(&h, s.w.rep_a, body).await;
    assert_eq!(
        (st, &b["error"]),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            &json!("contact_not_at_company")
        )
    );
    assert_eq!(count(&h, "select count(*) from app.projects").await, 0);
}
