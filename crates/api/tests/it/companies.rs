//! One company record (B3, B6, Task C): the company endpoints, onboarding that keeps the record,
//! people (not companies) handed out, and the side doors that must not show the sales part.

use axum::http::{Method, StatusCode};
use db::sales::testing as fx;
use domain::ids::{ClientCompanyId, UserId};
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

use crate::common::*;

/// Prospect P ("Pine Labs", notes "budget 40k", a person of rep A at DC); client C ("Cedar
/// Films", notes "paid late", a project, a person of rep A); a Lead Artist.
struct World {
    w: fx::SalesWorld,
    lead_artist: UserId,
    p: Uuid,
    c: Uuid,
    p_person: Uuid,
    c_person: Uuid,
    project: Uuid,
}

async fn person(
    h: &Harness,
    company: Uuid,
    owner: Option<UserId>,
    name: &str,
    status: &str,
) -> Uuid {
    sqlx::query_scalar(
        "insert into app.sales_people (studio_id, company_id, owner_id, name, status, lane, job_title) \
         values ($1, $2, $3, $4, $5, (select lane from app.sales_statuses where studio_id = $1 and code = $5), 'Producer') \
         returning id",
    )
    .bind(h.studio.id.as_uuid())
    .bind(company)
    .bind(owner.map(|u| u.as_uuid()))
    .bind(name)
    .bind(status)
    .fetch_one(&h.db.admin)
    .await
    .unwrap()
}

async fn world(h: &Harness) -> World {
    let mut c = h.db.admin.acquire().await.unwrap();
    let w = fx::world_in(&h.studio, &mut c, h.roles).await.unwrap();
    drop(c);
    let lead_artist = h
        .studio
        .staff("Lila Lead", "lila@xperie.nz", h.roles.lead)
        .await
        .unwrap();
    let mut c = h.db.admin.acquire().await.unwrap();
    let p = fx::company(&mut c, w.studio, None, "Pine Labs")
        .await
        .unwrap()
        .as_uuid();
    drop(c);
    sqlx::query("update app.company_sales set notes = 'budget 40k' where company_id = $1")
        .bind(p)
        .execute(&h.db.admin)
        .await
        .unwrap();
    let cid = h.studio.client_company("Cedar Films").await.unwrap();
    sqlx::query(
        "insert into app.company_sales (company_id, studio_id, notes, segment) values ($1, $2, 'paid late', 'Film')",
    )
    .bind(cid.as_uuid())
    .bind(w.studio.as_uuid())
    .execute(&h.db.admin)
    .await
    .unwrap();
    let project = h
        .studio
        .project(cid, "CED-1", "Cedar launch")
        .await
        .unwrap();
    let p_person = person(h, p, Some(w.rep_a), "Priya Pine", "DC").await;
    let c_person = person(h, cid.as_uuid(), Some(w.rep_a), "Chandra Cedar", "FU").await;
    World {
        w,
        lead_artist,
        p,
        c: cid.as_uuid(),
        p_person,
        c_person,
        project: project.as_uuid(),
    }
}

async fn send(
    h: &Harness,
    by: UserId,
    method: Method,
    uri: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let s = h.session_for(by).await;
    let res = h.call(method, uri, Some(&s), body).await;
    (res.status(), body_json(res).await)
}

async fn count(h: &Harness, sql: &str) -> i64 {
    sqlx::query_scalar(sql)
        .fetch_one(&h.db.admin)
        .await
        .unwrap()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_lead_artist_gets_a_client_without_its_sales_part(pool: PgPool) {
    let h = harness(pool).await;
    let t = world(&h).await;
    let (st, v) = send(
        &h,
        t.lead_artist,
        Method::GET,
        &format!("/api/companies/{}", t.c),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(v["name"], "Cedar Films");
    assert_eq!(v["sales"], Value::Null);
    assert!(!v.to_string().contains("paid late"));
    let (st, _) = send(
        &h,
        t.lead_artist,
        Method::GET,
        &format!("/api/companies/{}", t.p),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    let (st, _) = send(
        &h,
        t.lead_artist,
        Method::GET,
        &format!("/api/companies/{}/people", t.c),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    // A rep who works C reads its sales part.
    let (st, v) = send(
        &h,
        t.w.rep_a,
        Method::GET,
        &format!("/api/companies/{}", t.c),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(v["sales"]["notes"], "paid late");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_rep_gets_three_facts_about_a_project_and_cannot_open_it(pool: PgPool) {
    let h = harness(pool).await;
    let t = world(&h).await;
    let (st, rows) = send(
        &h,
        t.w.rep_a,
        Method::GET,
        &format!("/api/companies/{}/projects", t.c),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let mut keys: Vec<&String> = rows["projects"][0].as_object().unwrap().keys().collect();
    keys.sort();
    assert_eq!(keys, ["delivery_on", "name", "state"]);
    assert_eq!(rows["projects"][0]["name"], "Cedar launch");
    let (st, _) = send(
        &h,
        t.w.rep_a,
        Method::GET,
        &format!("/api/projects/{}", t.project),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    // Rep B does not work C: nothing of its projects.
    let (st, _) = send(
        &h,
        t.w.rep_b,
        Method::GET,
        &format!("/api/companies/{}/projects", t.c),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let (_, rows) = send(
        &h,
        t.w.rep_b,
        Method::GET,
        &format!("/api/companies/{}/projects", t.c),
        None,
    )
    .await;
    assert_eq!(rows["projects"], json!([]));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn onboarding_keeps_the_id_and_a_same_named_client_offers_the_merge(pool: PgPool) {
    let h = harness(pool).await;
    let t = world(&h).await;
    let before = count(&h, "select count(*) from app.companies").await;
    let (st, b) = send(
        &h,
        t.w.rep_a,
        Method::POST,
        "/api/sales/onboard",
        Some(json!({ "company_id": t.p, "project_name": "Pine film", "contact_person_ids": [t.p_person] })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{b}");
    assert_eq!(b["client_company_id"], json!(t.p));
    assert_eq!(b["merged"], false);
    assert_eq!(
        count(&h, "select count(*) from app.companies").await,
        before
    );
    let since: Option<chrono::DateTime<chrono::Utc>> =
        sqlx::query_scalar("select client_since from app.companies where id = $1")
            .bind(t.p)
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    assert!(since.is_some());

    // A prospect "Kestrel Films" while client "Kestrel Films" exists.
    let client = h.studio.client_company("Kestrel Films").await.unwrap();
    let mut c = h.db.admin.acquire().await.unwrap();
    let k = fx::company(&mut c, t.w.studio, None, "Kestrel Films")
        .await
        .unwrap()
        .as_uuid();
    drop(c);
    let k1 = person(&h, k, Some(t.w.rep_a), "Kiran", "DC").await;
    let _k2 = person(&h, k, Some(t.w.rep_a), "Kavya", "FU").await;
    let body =
        json!({ "company_id": k, "project_name": "Kestrel film", "contact_person_ids": [k1] });
    let (st, b) = send(
        &h,
        t.w.rep_a,
        Method::POST,
        "/api/sales/onboard",
        Some(body.clone()),
    )
    .await;
    assert_eq!(st, StatusCode::CONFLICT);
    assert_eq!(b["error"], "client_exists");
    assert_eq!(b["client_company_id"], json!(client.as_uuid()));
    let mut body = body;
    body["use_client_company_id"] = json!(client.as_uuid());
    let (st, b) = send(
        &h,
        t.w.rep_a,
        Method::POST,
        "/api/sales/onboard",
        Some(body),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{b}");
    assert_eq!(b["merged"], true);
    assert_eq!(b["client_company_id"], json!(client.as_uuid()));
    let gone: i64 = sqlx::query_scalar("select count(*) from app.companies where id = $1")
        .bind(k)
        .fetch_one(&h.db.admin)
        .await
        .unwrap();
    assert_eq!(gone, 0);
    let at_client: i64 =
        sqlx::query_scalar("select count(*) from app.sales_people where company_id = $1")
            .bind(client.as_uuid())
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    assert_eq!(at_client, 2);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn onboarding_and_a_merge_of_the_same_company_at_once_leave_one_client_and_one_project(
    pool: PgPool,
) {
    let h = harness(pool).await;
    let t = world(&h).await;
    let projects_before = count(&h, "select count(*) from app.projects").await;
    let onboard = send(
        &h,
        t.w.rep_a,
        Method::POST,
        "/api/sales/onboard",
        Some(
            json!({ "company_id": t.p, "project_name": "Pine film", "contact_person_ids": [t.p_person] }),
        ),
    );
    let merge_uri = format!("/api/companies/{}/merge", t.c);
    let merge = send(
        &h,
        t.w.lead,
        Method::POST,
        &merge_uri,
        Some(json!({ "remove_id": t.p })),
    );
    let (_a, _b) = tokio::join!(onboard, merge);
    // Exactly one of P / C holds the person, and at most one project was made.
    let homes: i64 = sqlx::query_scalar(
        "select count(*) from app.companies c where c.id in ($1, $2) \
         and exists (select 1 from app.sales_people p where p.id = $3 and p.company_id = c.id)",
    )
    .bind(t.p)
    .bind(t.c)
    .bind(t.p_person)
    .fetch_one(&h.db.admin)
    .await
    .unwrap();
    assert_eq!(homes, 1);
    assert!(count(&h, "select count(*) from app.projects").await - projects_before <= 1);
    assert_eq!(
        count(&h, "select count(*) from app.sales_people where company_id is not null and company_id not in (select id from app.companies)").await,
        0
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_rep_adds_a_person_at_a_company_another_rep_works(pool: PgPool) {
    let h = harness(pool).await;
    let t = world(&h).await;
    let (st, v) = send(
        &h,
        t.w.rep_b,
        Method::POST,
        "/api/sales/people",
        Some(json!({ "name": "Bharat Pine", "company_name": "pine labs", "phones": [{ "raw": "98765 44444" }] })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{v}");
    let at_p: Uuid =
        sqlx::query_scalar("select company_id from app.sales_people where name = 'Bharat Pine'")
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    assert_eq!(at_p, t.p, "the same company, not a new one");
    // The company and its shared facts are visible to rep B now; rep A's person stays hidden.
    let (st, v) = send(
        &h,
        t.w.rep_b,
        Method::GET,
        &format!("/api/companies/{}", t.p),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(v["sales"]["notes"], "budget 40k");
    let (st, v) = send(
        &h,
        t.w.rep_b,
        Method::GET,
        &format!("/api/companies/{}/people", t.p),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(v["people"].as_array().unwrap().len(), 1);
    assert_eq!(
        v["also_here"],
        json!([{ "name": "Priya Pine", "job_title": "Producer", "rep_name": "Ravi Rep" }])
    );
    let (st, _) = send(
        &h,
        t.w.rep_b,
        Method::GET,
        &format!("/api/sales/people/{}", t.p_person),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn owner_in_a_cell_moves_only_that_person(pool: PgPool) {
    let h = harness(pool).await;
    let t = world(&h).await;
    let second = person(&h, t.p, Some(t.w.rep_a), "Pooja Pine", "FU").await;
    let (st, v) = send(
        &h,
        t.w.lead,
        Method::POST,
        "/api/sales/assign",
        Some(json!({ "person_ids": [second], "to": t.w.rep_b })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let owners: Vec<(Uuid, Option<Uuid>)> = sqlx::query_as(
        "select id, owner_id from app.sales_people where company_id = $1 order by name",
    )
    .bind(t.p)
    .fetch_all(&h.db.admin)
    .await
    .unwrap();
    assert_eq!(
        owners,
        [
            (second, Some(t.w.rep_b.as_uuid())),
            (t.p_person, Some(t.w.rep_a.as_uuid()))
        ]
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_new_project_for_a_prospect_makes_it_a_client(pool: PgPool) {
    let h = harness(pool).await;
    let t = world(&h).await;
    // The sales lead's list holds prospects and clients.
    let (st, v) = send(
        &h,
        t.w.lead,
        Method::GET,
        "/api/companies?stage=prospect",
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(v["items"].as_array().unwrap().len(), 1);
    // An Admin (project.create, sees all of sales) gives the prospect a project.
    let (st, v) = send(
        &h,
        t.w.admin,
        Method::POST,
        "/api/projects",
        Some(json!({ "name": "Pine one", "company_id": t.p })),
    )
    .await;
    assert!(
        st == StatusCode::CREATED || st == StatusCode::OK,
        "{st} {v}"
    );
    let since: Option<chrono::DateTime<chrono::Utc>> =
        sqlx::query_scalar("select client_since from app.companies where id = $1")
            .bind(t.p)
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    assert!(since.is_some());
    let _ = (t.c_person, ClientCompanyId(t.c));
}

// ---------------------------------------------------------------- side doors (B6)

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn side_doors_show_no_prospect_and_no_sales_part(pool: PgPool) {
    let h = harness(pool).await;
    let t = world(&h).await;
    for user in [t.lead_artist, t.w.artist] {
        // The Companies list, by the prospect's name.
        let (st, v) = send(&h, user, Method::GET, "/api/companies?q=Pine", None).await;
        if st == StatusCode::OK {
            assert_eq!(v["items"], json!([]));
        } else {
            assert_eq!(st, StatusCode::NOT_FOUND);
        }
        // Find.
        let (st, v) = send(&h, user, Method::GET, "/api/find?q=Pine", None).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(v["companies"], json!([]));
        // The AI helper's company lookups (the statements cards.rs runs, as this person).
        let (by_id, by_name, client) = db::tx::with_user(&h.db.app, user, async |c| {
            let by_id: Option<String> =
                sqlx::query_scalar("select name from app.companies where id = $1")
                    .bind(t.p)
                    .fetch_optional(&mut *c)
                    .await?;
            let by_name = db::companies::client_by_name(c, "Pine Labs").await?;
            let client: Option<String> =
                sqlx::query_scalar("select name from app.companies where id = $1")
                    .bind(t.c)
                    .fetch_optional(&mut *c)
                    .await?;
            Ok::<_, sqlx::Error>((by_id, by_name, client))
        })
        .await
        .unwrap();
        assert_eq!((by_id, by_name.map(|x| x.name)), (None, None));
        // D14: a client company for whoever may use the Companies list; the limited artist,
        // who makes no projects and is not on Cedar's, does not read it.
        let lists = user == t.lead_artist;
        assert_eq!(
            client.as_deref(),
            lists.then_some("Cedar Films"),
            "{user:?}"
        );
        // The client's page: name only.
        let (st, v) = send(
            &h,
            user,
            Method::GET,
            &format!("/api/companies/{}", t.c),
            None,
        )
        .await;
        if st == StatusCode::OK {
            assert!(!v.to_string().contains("paid late"));
            assert_eq!(v["sales"], Value::Null);
        }
    }
}

/// Review of the lead page (minor 8): a company's edits are audited like its creation and its
/// merge: `company.updated` with the names of the fields that changed (no values). An edit that
/// changes nothing writes nothing.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_company_edit_is_audited_with_the_fields_it_changed(pool: PgPool) {
    let h = harness(pool).await;
    let t = world(&h).await;
    let uri = format!("/api/companies/{}", t.c);
    let (st, before) = send(&h, t.w.rep_a, Method::GET, &uri, None).await;
    assert_eq!(st, StatusCode::OK, "{before}");
    let (st, after) = send(
        &h,
        t.w.rep_a,
        Method::PATCH,
        &uri,
        Some(json!({
            "updated_at": before["updated_at"],
            "name": "Cedar Films",
            "website": "https://cedar.example",
            "linkedin_url": "https://www.linkedin.com/company/cedar",
            "founded_year": 2001
        })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{after}");
    let rows: Vec<(Option<Uuid>, Value)> = sqlx::query_as(
        "select actor_user_id, data from app.audit_events \
         where action = 'company.updated' and target_type = 'company' and target_id = $1",
    )
    .bind(t.c)
    .fetch_all(&h.db.admin)
    .await
    .unwrap();
    assert_eq!(
        rows,
        vec![(
            Some(t.w.rep_a.as_uuid()),
            json!({ "fields": ["website", "linkedin_url", "founded_year"] })
        )]
    );
    // The same values again: nothing changed, nothing recorded.
    let (st, _) = send(
        &h,
        t.w.rep_a,
        Method::PATCH,
        &uri,
        Some(json!({ "updated_at": after["updated_at"], "website": "https://cedar.example" })),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(
        count(
            &h,
            "select count(*) from app.audit_events where action = 'company.updated'"
        )
        .await,
        1
    );
}

/// D14 (23 Dec 2026): a freelancer on the client's project reads its name with the project, but
/// not the company's details: they are for whoever may use the Companies list.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_freelancer_does_not_read_a_clients_company_details(pool: PgPool) {
    let h = harness(pool).await;
    let t = world(&h).await;
    let ends = chrono::NaiveDate::from_ymd_opt(2099, 1, 1).unwrap();
    let free = h
        .studio
        .freelancer("Fay Free", "fay@freelance.com", h.roles.freelancer, ends)
        .await
        .unwrap();
    h.studio
        .assign(domain::ids::ProjectId(t.project), free)
        .await
        .unwrap();
    let uri = format!("/api/companies/{}", t.c);
    let (st, v) = send(&h, free, Method::GET, &uri, None).await;
    assert_eq!(st, StatusCode::NOT_FOUND, "{v}");
    let (st, v) = send(&h, t.lead_artist, Method::GET, &uri, None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    // Their own project still reads, with its company's name.
    let (st, v) = send(
        &h,
        free,
        Method::GET,
        &format!("/api/projects/{}", t.project),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
}
