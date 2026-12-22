//! One role per person (owner decision, 10 Dec 2026; migration 0089): the sales roles are ordinary
//! roles changed in Admin > People, and an Admin can take leads (Sales settings > Team).

use axum::http::{Method, StatusCode};
use chrono::NaiveDate;
use db::sales::testing as fx;
use domain::ids::UserId;
use serde_json::{Value, json};
use sqlx::PgPool;

use super::retry::{send, world};
use crate::common::*;

async fn patch_role(
    h: &Harness,
    who: UserId,
    user: UserId,
    role: impl ToString,
) -> (StatusCode, Value) {
    send(
        h,
        Method::PATCH,
        &format!("/api/admin/users/{user}"),
        who,
        Some(json!({ "role_id": role.to_string() })),
    )
    .await
}

async fn takes_leads(h: &Harness, who: UserId, user: UserId, on: bool) -> (StatusCode, Value) {
    send(
        h,
        Method::PUT,
        &format!("/api/sales/team/{user}/takes-leads"),
        who,
        Some(json!({ "on": on })),
    )
    .await
}

/// (studio role key, sales role key) as stored.
async fn roles_of(h: &Harness, user: UserId) -> (Option<String>, Option<String>) {
    sqlx::query_as(
        "select (select r.builtin_key from app.studio_memberships m join app.roles r on r.id = m.role_id \
                 where m.user_id = $1), \
                (select r.builtin_key from app.sales_grants g join app.roles r on r.id = g.role_id \
                 where g.user_id = $1)",
    )
    .bind(user.as_uuid())
    .fetch_one(&h.db.admin)
    .await
    .unwrap()
}

async fn sessions(h: &Harness, user: UserId) -> i64 {
    sqlx::query_scalar("select count(*) from app.sessions where user_id = $1")
        .bind(user.as_uuid())
        .fetch_one(&h.db.admin)
        .await
        .unwrap()
}

/// An open lead owned by `owner`.
async fn lead_of(
    h: &Harness,
    studio: domain::ids::StudioId,
    owner: UserId,
    name: &str,
) -> uuid::Uuid {
    let mut c = h.db.admin.acquire().await.unwrap();
    let co = fx::company(&mut c, studio, Some(owner), &format!("{name} Co"))
        .await
        .unwrap();
    fx::person(&mut c, co, name, "UNKNOWN", None)
        .await
        .unwrap()
        .as_uuid()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_artist_becomes_a_sales_rep_and_back(pool: PgPool) {
    let h = harness(pool).await;
    let w = world(&h).await;
    // Arun works on a project.
    let company = h.studio.client_company("Acme").await.unwrap();
    let project = h
        .studio
        .project(company, "AC-1", "Acme film")
        .await
        .unwrap();
    h.studio.assign(project, w.artist).await.unwrap();
    h.session_for(w.artist).await;

    let (status, body) = patch_role(&h, w.admin, w.artist, w.roles.sales_rep).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["role_id"], w.roles.sales_rep.to_string());
    assert_eq!(body["role_name"], "Sales rep");
    assert_eq!(body["role_area"], "sales");
    assert!(body.get("sales_role_name").is_none(), "{body}");
    assert_eq!(
        roles_of(&h, w.artist).await,
        (None, Some("sales_rep".into()))
    );
    assert_eq!(sessions(&h, w.artist).await, 0, "signed out");
    let on_project: i64 = sqlx::query_scalar(
        "select count(*) from app.project_members where user_id = $1 and status = 'active'",
    )
    .bind(w.artist.as_uuid())
    .fetch_one(&h.db.admin)
    .await
    .unwrap();
    assert_eq!(on_project, 0, "no studio role, no place on the project");
    // He signs in to sales only, and is a rep.
    let me = body_json(h.me(&h.session_for(w.artist).await).await).await;
    assert_eq!(me["sales_caps"], json!(["sales.use"]));
    let (_, reps) = send(&h, Method::GET, "/api/sales/reps", w.lead, None).await;
    assert!(
        reps["reps"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["user_id"] == w.artist.to_string()),
        "{reps}"
    );

    // And back to the built-in Artist: the grant goes, his Google connection is forgotten.
    let artist = builtin_artist(&h).await;
    let (status, body) = patch_role(&h, w.admin, w.artist, artist).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["role_area"], "studio");
    assert_eq!(roles_of(&h, w.artist).await, (Some("artist".into()), None));
    let forget: i64 = sqlx::query_scalar(
        "select count(*) from app.sales_jobs where kind = 'google.forget' and payload ->> 'user_id' = $1",
    )
    .bind(w.artist.to_string())
    .fetch_one(&h.db.admin)
    .await
    .unwrap();
    assert_eq!(forget, 1);

    let audits: Vec<Value> = sqlx::query_scalar(
        "select data from app.audit_events where action = 'user.role_changed' and target_id = $1 \
         order by at, id",
    )
    .bind(w.artist.as_uuid())
    .fetch_all(&h.db.admin)
    .await
    .unwrap();
    assert_eq!(audits.len(), 2);
    assert_eq!(audits[0]["after"]["role_name"], "Sales rep");
    assert_eq!(audits[1]["before"]["role_name"], "Sales rep");
    assert_eq!(audits[1]["after"]["role_name"], "Artist");

    // The People list shows one role each.
    let (_, users) = send(&h, Method::GET, "/api/admin/users", w.admin, None).await;
    let row = |name: &str| {
        users
            .as_array()
            .unwrap()
            .iter()
            .find(|u| u["display_name"] == name)
            .cloned()
            .unwrap()
    };
    assert_eq!(row("Ravi Rep")["role_name"], "Sales rep");
    assert_eq!(row("Ravi Rep")["role_area"], "sales");
    assert_eq!(row("Lata Lead")["role_id"], w.roles.sales_lead.to_string());
    assert_eq!(row("Asha Admin")["role_area"], "studio");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_sales_role_is_refused_where_it_cannot_go(pool: PgPool) {
    let h = harness(pool).await;
    let w = world(&h).await;
    let fred = h
        .studio
        .freelancer(
            "Fred Freelancer",
            "fred@example.com",
            w.roles.artist,
            NaiveDate::from_ymd_opt(2027, 3, 31).unwrap(),
        )
        .await
        .unwrap();
    let (status, body) = patch_role(&h, w.admin, fred, w.roles.sales_rep).await;
    assert_eq!(
        (status, body),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            json!({ "error": "role_not_allowed_for_freelancer" })
        )
    );
    // The only Admin cannot sell instead.
    let (status, body) = patch_role(&h, w.admin, w.admin, w.roles.sales_lead).await;
    assert_eq!(
        (status, body),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            json!({ "error": "last_admin" })
        )
    );
    assert_eq!(roles_of(&h, w.admin).await, (Some("admin".into()), None));
    // With a second Admin, still not by themself: another Admin makes the change.
    let anil = h
        .studio
        .staff("Anil Admin", "anil@xperie.nz", w.roles.admin)
        .await
        .unwrap();
    let (status, body) = patch_role(&h, w.admin, w.admin, w.roles.sales_lead).await;
    assert_eq!(
        (status, body),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            json!({ "error": "own_role_to_sales" })
        )
    );
    let (status, body) = patch_role(&h, anil, w.admin, w.roles.sales_lead).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        roles_of(&h, w.admin).await,
        (None, Some("sales_lead".into()))
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn nobody_is_left_holding_leads_they_cannot_hold(pool: PgPool) {
    let h = harness(pool).await;
    let w = world(&h).await;
    lead_of(&h, w.studio, w.rep_a, "Sana Iqbal").await;
    let artist = builtin_artist(&h).await;
    let (status, body) = patch_role(&h, w.admin, w.rep_a, artist).await;
    assert_eq!(
        (status, body),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            json!({ "error": "move_leads_first" })
        )
    );
    assert_eq!(
        roles_of(&h, w.rep_a).await,
        (None, Some("sales_rep".into()))
    );
    // Another sales role still holds leads.
    let (status, _) = patch_role(&h, w.admin, w.rep_a, w.roles.sales_lead).await;
    assert_eq!(status, StatusCode::OK);

    // An Admin who takes leads and has some: not Lead Artist until they are moved.
    let (status, _) = takes_leads(&h, w.admin, w.admin, true).await;
    assert_eq!(status, StatusCode::OK);
    let second = h
        .studio
        .staff("Anil Admin", "anil@xperie.nz", w.roles.admin)
        .await
        .unwrap();
    let (status, _) = takes_leads(&h, w.admin, second, true).await;
    assert_eq!(status, StatusCode::OK);
    lead_of(&h, w.studio, second, "Vikram Bose").await;
    let (status, body) = patch_role(&h, w.admin, second, w.roles.lead).await;
    assert_eq!(
        (status, body),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            json!({ "error": "move_leads_first" })
        )
    );
    // Nor by themself: the change takes away their own right to manage people, never the check.
    let (status, body) = patch_role(&h, second, second, w.roles.lead).await;
    assert_eq!(
        (status, body),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            json!({ "error": "move_leads_first" })
        )
    );
    assert_eq!(roles_of(&h, second).await, (Some("admin".into()), None));
    // Someone with leads who becomes Admin takes leads with it, and keeps their Google
    // connection (no forget job: they still sell).
    let (status, _) = patch_role(&h, w.admin, w.rep_a, w.roles.admin).await;
    assert_eq!(status, StatusCode::OK);
    let forget: i64 = sqlx::query_scalar(
        "select count(*) from app.sales_jobs where kind = 'google.forget' and payload ->> 'user_id' = $1",
    )
    .bind(w.rep_a.to_string())
    .fetch_one(&h.db.admin)
    .await
    .unwrap();
    assert_eq!(forget, 0);
    let (_, team) = send(&h, Method::GET, "/api/sales/reps/team", w.admin, None).await;
    let ravi = team["people"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["name"] == "Ravi Rep")
        .cloned()
        .unwrap();
    assert_eq!(ravi["takes_leads"], true, "{ravi}");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_admin_takes_leads_from_sales_settings(pool: PgPool) {
    let h = harness(pool).await;
    let w = world(&h).await;
    // The team, as the sales lead sees it: one role each; Takes leads on Admins only.
    let (status, team) = send(&h, Method::GET, "/api/sales/reps/team", w.lead, None).await;
    assert_eq!(status, StatusCode::OK, "{team}");
    let rows: Vec<(String, Value, Value, Value)> = team["people"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| {
            (
                p["name"].as_str().unwrap().to_string(),
                p["role_name"].clone(),
                p["role_area"].clone(),
                p.get("takes_leads").cloned().unwrap_or(Value::Null),
            )
        })
        .collect();
    assert_eq!(
        rows,
        [
            (
                "Arun Artist".into(),
                json!("Artist (limited)"),
                json!("studio"),
                Value::Null
            ),
            (
                "Asha Admin".into(),
                json!("Admin"),
                json!("studio"),
                json!(false)
            ),
            (
                "Lata Lead".into(),
                json!("Sales manager"),
                json!("sales"),
                Value::Null
            ),
            (
                "Ravi Rep".into(),
                json!("Sales rep"),
                json!("sales"),
                Value::Null
            ),
            (
                "Rina Rep".into(),
                json!("Sales rep"),
                json!("sales"),
                Value::Null
            ),
        ]
    );
    // A rep sees nothing of it.
    let (status, _) = send(&h, Method::GET, "/api/sales/reps/team", w.rep_a, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    // Off when it already is: nothing changes, nothing is refused (even with old leads).
    let anil = h
        .studio
        .staff("Anil Admin", "anil@xperie.nz", w.roles.admin)
        .await
        .unwrap();
    lead_of(&h, w.studio, anil, "Old Lead").await;
    let (status, body) = takes_leads(&h, w.lead, anil, false).await;
    assert_eq!((status, body), (StatusCode::OK, json!({ "on": false })));

    // Not a rep: no leads for the Admin yet.
    let p = lead_of(&h, w.studio, w.rep_a, "Sana Iqbal").await;
    let give = json!({ "person_ids": [p], "to": w.admin });
    let (status, body) = send(
        &h,
        Method::POST,
        "/api/sales/assign",
        w.lead,
        Some(give.clone()),
    )
    .await;
    assert_eq!(
        (status, &body["error"]),
        (StatusCode::UNPROCESSABLE_ENTITY, &json!("not_a_rep"))
    );

    // On: among the reps (like the sales lead, no fresh leads), and can be given leads.
    let (status, body) = takes_leads(&h, w.lead, w.admin, true).await;
    assert_eq!((status, body), (StatusCode::OK, json!({ "on": true })));
    let (_, reps) = send(&h, Method::GET, "/api/sales/reps", w.lead, None).await;
    let asha = reps["reps"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["user_id"] == w.admin.to_string())
        .cloned()
        .expect("the Admin is among the reps");
    assert_eq!(asha["is_lead"], true);
    let (status, _) = send(&h, Method::POST, "/api/sales/assign", w.lead, Some(give)).await;
    assert_eq!(status, StatusCode::OK);
    let (status, today) = send(&h, Method::GET, "/api/sales/today", w.admin, None).await;
    assert_eq!(status, StatusCode::OK, "{today}");

    // Off with open leads: refused until they are moved.
    let (status, body) = takes_leads(&h, w.lead, w.admin, false).await;
    assert_eq!(
        (status, body),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            json!({ "error": "move_leads_first" })
        )
    );
    let back = json!({ "person_ids": [p], "to": w.rep_a });
    let (status, _) = send(&h, Method::POST, "/api/sales/assign", w.lead, Some(back)).await;
    assert_eq!(status, StatusCode::OK);
    let (status, body) = takes_leads(&h, w.admin, w.admin, false).await;
    assert_eq!((status, body), (StatusCode::OK, json!({ "on": false })));

    // Only for Admins, and only by someone who holds sales.settings.
    for target in [w.rep_a, w.artist, w.lead] {
        let (status, _) = takes_leads(&h, w.lead, target, true).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{target}");
    }
    let (status, _) = takes_leads(&h, w.rep_a, w.admin, true).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let audits: Vec<Value> = sqlx::query_scalar(
        "select data from app.audit_events where action = 'sales.takes_leads_changed' \
         and target_id = $1 order by at, id",
    )
    .bind(w.admin.as_uuid())
    .fetch_all(&h.db.admin)
    .await
    .unwrap();
    assert_eq!(audits, [json!({ "on": true }), json!({ "on": false })]);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_sales_team_page_no_longer_changes_roles(pool: PgPool) {
    let h = harness(pool).await;
    let w = world(&h).await;
    let (status, _) = send(
        &h,
        Method::PUT,
        &format!("/api/sales/reps/{}/role", w.artist),
        w.admin,
        Some(json!({ "role": "sales_rep" })),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(roles_of(&h, w.artist).await.1, None);
}
