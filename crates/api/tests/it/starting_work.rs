//! Starting work (UX redesign S3): a project, its plan and its first client person in one call;
//! the company while nothing reached a client; the plan table saved at once; invitations that name
//! the project and what is wanted; sign-in by what was typed; the freelancer's last day. Runs
//! under a real `xp_app` login with a `FixedClock` at Tue 2026-12-01 14:30 IST (Mon to Sat work).

use std::time::Duration;

use crate::common::*;
use axum::http::{Method, StatusCode};
use chrono::NaiveDate;
use db::testing::{MemberStatus, NewVersion};
use domain::capability::Cap;
use domain::ids::{ClientCompanyId, MilestoneId, ProjectId, RoleId, UserId};
use domain::planning::MilestoneKind;
use domain::principal::{ProjectScope, Side};
use providers::EmailMessage;
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

fn d(month: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, month, day).expect("valid date")
}

struct World {
    h: Harness,
    company: ClientCompanyId,
    lena: UserId,
    arun: UserId,
    meera: UserId,
    lena_s: String,
    arun_s: String,
}

/// Lead Lena, Artists Arun and Meera, the company Kestrel Films.
async fn world_with(pool: PgPool, tweak: impl FnOnce(&mut api::Config)) -> World {
    let h = harness_with(pool, tweak).await;
    let s = &h.studio;
    let lena = s
        .staff("Lena", "lena@xperie.nz", h.roles.lead)
        .await
        .unwrap();
    let arun = s
        .staff("Arun", "arun@xperie.nz", h.roles.artist)
        .await
        .unwrap();
    let meera = s
        .staff("Meera", "meera@xperie.nz", h.roles.artist)
        .await
        .unwrap();
    let company = s.client_company("Kestrel Films").await.unwrap();
    World {
        lena_s: h.session_for(lena).await,
        arun_s: h.session_for(arun).await,
        lena,
        arun,
        meera,
        company,
        h,
    }
}

async fn world(pool: PgPool) -> World {
    world_with(pool, |_| {}).await
}

async fn call(w: &World, m: Method, uri: &str, s: &str, body: Value) -> (StatusCode, Value) {
    let body = (!body.is_null()).then_some(body);
    let res = w.h.call(m, uri, Some(s), body).await;
    let status = res.status();
    if status == StatusCode::NO_CONTENT {
        return (status, Value::Null);
    }
    (status, body_json(res).await)
}

async fn post(w: &World, uri: &str, body: Value) -> (StatusCode, Value) {
    call(w, Method::POST, uri, &w.lena_s, body).await
}

async fn staff_with(w: &World, name: &str, caps: &[Cap]) -> String {
    let role: RoleId =
        w.h.studio
            .role(Side::Studio, name, Some(ProjectScope::All), caps)
            .await
            .unwrap();
    let email = format!("{}@xperie.nz", name.to_lowercase());
    let user = w.h.studio.staff(name, &email, role).await.unwrap();
    w.h.session_for(user).await
}

async fn emails(w: &World, expect: usize) -> Vec<EmailMessage> {
    for _ in 0..200 {
        if w.h.email.sent().len() >= expect {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    tokio::time::sleep(Duration::from_millis(50)).await;
    w.h.email.sent()
}

async fn count(w: &World, sql: &str) -> i64 {
    sqlx::query_scalar(sql)
        .fetch_one(&w.h.db.admin)
        .await
        .unwrap()
}

async fn exec(w: &World, sql: &str) {
    sqlx::query(sql).execute(&w.h.db.admin).await.unwrap();
}

async fn template(w: &World) -> Uuid {
    let (status, t) = post(
        w,
        "/api/templates",
        json!({ "name": "Film", "items": [
            { "name": "Modelling", "kind": "internal", "length_days": 2 },
            { "name": "Hero film", "kind": "review", "length_days": 6 },
            { "name": "Final delivery", "kind": "delivery", "length_days": 4 },
        ]}),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{t}");
    t["id"].as_str().unwrap().parse().unwrap()
}

async fn milestones(w: &World, project: impl std::fmt::Display) -> Vec<Value> {
    let uri = format!("/api/projects/{project}/milestones");
    let (status, list) = call(w, Method::GET, &uri, &w.lena_s, Value::Null).await;
    assert_eq!(status, StatusCode::OK);
    list.as_array().unwrap().clone()
}

fn dates(list: &[Value]) -> Vec<(String, String)> {
    let text = |m: &Value, k: &str| m[k].as_str().unwrap().to_string();
    list.iter()
        .map(|m| (text(m, "planned_start"), text(m, "planned_end")))
        .collect()
}

fn pair(a: &str, b: &str) -> (String, String) {
    (a.to_string(), b.to_string())
}

fn refused(code: &str) -> (StatusCode, Value) {
    (StatusCode::UNPROCESSABLE_ENTITY, json!({ "error": code }))
}

// ---------------------------------------------------------------------------------------------
// 1. New project in one call
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn one_call_makes_company_project_plan_and_invitation(pool: PgPool) {
    let w = world(pool).await;
    let tpl = template(&w).await;
    let (status, made) = post(
        &w,
        "/api/projects",
        json!({
            "company_name": " Acme Foods ", "name": "Bottle film", "template_id": tpl,
            "delivery_date": "2026-12-14",
            "client_person": { "name": "Maya Shah", "contact": "Maya@Acme.com" },
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    assert_eq!(made["code"], "ACME-26-1");
    assert_eq!(made["warnings"], json!([]));
    assert_eq!(made["invitation"]["sent"], false);
    assert_eq!(made["client_notified"], false);
    let id = made["id"].as_str().unwrap();

    // 12 working days (Mon to Sat) shared 2:6:4, ending on the delivery, real dates.
    let list = milestones(&w, id).await;
    assert_eq!(
        dates(&list),
        [
            pair("2026-12-01", "2026-12-02"),
            pair("2026-12-03", "2026-12-09"),
            pair("2026-12-10", "2026-12-14"),
        ]
    );
    assert!(list.iter().all(|m| m["dates_placeholder"] == false));

    // No message yet: it goes with the plan, which says the dates.
    assert_eq!(emails(&w, 0).await.len(), 0);
    let uri = format!("/api/projects/{id}/plan/send");
    let (status, sent) = post(&w, &uri, Value::Null).await;
    assert_eq!(status, StatusCode::OK, "{sent}");
    assert_eq!(
        sent["invited"],
        json!([{ "name": "Maya Shah", "sent": true }])
    );
    assert_eq!(sent["notices"], json!([]), "the invited lead can confirm");
    let mail = emails(&w, 1).await;
    assert_eq!(mail.len(), 1);
    let m = &mail[0];
    assert_eq!(m.to, "maya@acme.com");
    assert_eq!(m.subject, "Lena invited you to Bottle film");
    for says in [
        "check the plan and confirm it by Thu 3 Dec",
        "- Hero film: Wed 9 Dec",
        "- Final delivery: Mon 14 Dec",
        &format!("http://localhost:5173/projects/{id}#plan"),
    ] {
        assert!(m.text.contains(says), "{says}: {}", m.text);
    }
    // Never an internal milestone; no token and no query string.
    assert!(!m.text.contains("Modelling") && !m.html.as_deref().unwrap().contains("Modelling"));
    assert!(!m.text.contains('?'));
    w.h.db.assert_invariants().await;

    // The template is the last one used.
    let (_, templates) = call(&w, Method::GET, "/api/templates", &w.lena_s, Value::Null).await;
    assert!(templates[0]["last_used_at"].is_string());
    assert_eq!(templates[0]["items"][1]["length_days"], 6);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn codes_are_made_and_stay_unique(pool: PgPool) {
    let w = world(pool).await;
    let body = |name: &str| json!({ "company_id": w.company, "name": name });
    let uri = "/api/projects";
    let (a, b, c) = tokio::join!(
        post(&w, uri, body("A")),
        post(&w, uri, body("B")),
        post(&w, uri, body("C"))
    );
    let mut codes = vec![];
    for (status, made) in [a, b, c] {
        assert_eq!(status, StatusCode::CREATED, "{made}");
        codes.push(made["code"].as_str().unwrap().to_string());
    }
    codes.sort();
    assert_eq!(codes, ["KEST-26-1", "KEST-26-2", "KEST-26-3"]);
    // A typed code still works, and a taken one is still refused.
    let mut typed = body("D");
    typed["code"] = json!("kest-26-4");
    assert_eq!(post(&w, uri, typed.clone()).await.0, StatusCode::CREATED);
    assert_eq!(
        post(&w, uri, typed).await,
        (StatusCode::CONFLICT, json!({ "error": "code_taken" }))
    );
    let (_, next) = post(&w, uri, body("E")).await;
    assert_eq!(next["code"], "KEST-26-5");
    // A name without plain letters.
    let (_, other) = post(&w, uri, json!({ "company_name": "李小龙", "name": "F" })).await;
    assert_eq!(other["code"], "PRJ-26-1");
    // The same company typed again (any case) is that company.
    let again = json!({ "company_name": "kestrel FILMS", "name": "G" });
    assert_eq!(post(&w, uri, again).await.1["company_id"], json!(w.company));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_date_too_soon_is_accepted_with_a_warning(pool: PgPool) {
    let w = world(pool).await;
    let tpl = template(&w).await;
    let make = async |date: &str, template: Option<Uuid>| {
        let body = json!({
            "company_id": w.company, "name": "X", "template_id": template, "delivery_date": date,
        });
        let (status, made) = post(&w, "/api/projects", body).await;
        assert_eq!(status, StatusCode::CREATED, "{made}");
        (
            made["id"].as_str().unwrap().to_string(),
            made["warnings"].clone(),
        )
    };
    // Two working days for three milestones; a Sunday; the past.
    let (soon, warnings) = make("2026-12-02", Some(tpl)).await;
    assert_eq!(warnings, json!(["delivery_too_soon"]));
    assert_eq!(
        dates(&milestones(&w, &soon).await),
        [
            pair("2026-12-01", "2026-12-01"),
            pair("2026-12-01", "2026-12-01"),
            pair("2026-12-02", "2026-12-02"),
        ]
    );
    let (_, warnings) = make("2027-01-31", Some(tpl)).await;
    assert_eq!(warnings, json!(["delivery_not_working_day"]));
    let (_, warnings) = make("2026-11-30", Some(tpl)).await;
    assert_eq!(warnings, json!(["delivery_too_soon"]));
    // Without a template: the final delivery alone.
    let (bare, _) = make("2026-12-18", None).await;
    let list = milestones(&w, &bare).await;
    assert_eq!(list.len(), 1);
    assert_eq!(list[0]["kind"], "delivery");
    assert_eq!(dates(&list), [pair("2026-12-18", "2026-12-18")]);
    // A plan made this way can be sent at once.
    let uri = format!("/api/projects/{soon}/plan/send");
    assert_eq!(post(&w, &uri, Value::Null).await.0, StatusCode::OK);
    // Without a date the template's dates stay placeholders, as before.
    let body = json!({ "company_id": w.company, "name": "Y", "template_id": tpl });
    let (_, undated) = post(&w, "/api/projects", body).await;
    let list = milestones(&w, undated["id"].as_str().unwrap()).await;
    assert!(list.iter().all(|m| m["dates_placeholder"] == true));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_refused_part_leaves_nothing_behind(pool: PgPool) {
    let w = world(pool).await;
    let osprey = w.h.studio.client_company("Osprey").await.unwrap();
    w.h.studio
        .client(osprey, "Omar", "omar@osprey.com")
        .await
        .unwrap();
    let companies = "select count(*) from app.companies";
    let before = count(&w, companies).await;
    let wrong_role = w.h.roles.artist;
    for (person, want) in [
        (
            json!({ "name": "Omar", "contact": "omar@osprey.com" }),
            (
                StatusCode::CONFLICT,
                json!({ "error": "belongs_to_other_company" }),
            ),
        ),
        (
            json!({ "name": "Lena", "contact": "someone@xperie.nz" }),
            refused("workspace_address"),
        ),
        (
            json!({ "name": "Maya", "contact": "not an address" }),
            refused("invalid_identifier"),
        ),
        (
            json!({ "name": "evil.com", "contact": "m@new.co" }),
            refused("invalid_display_name"),
        ),
        (
            json!({ "name": "Maya", "contact": "m@new.co", "role_id": wrong_role }),
            refused("role_side_mismatch"),
        ),
    ] {
        let body = json!({ "company_name": "New Co", "name": "X",
                           "delivery_date": "2026-12-18", "client_person": person });
        assert_eq!(post(&w, "/api/projects", body).await, want);
    }
    for (body, code) in [
        (json!({ "name": "X" }), "company_needed"),
        (
            json!({ "name": "X", "company_id": w.company, "company_name": "Y" }),
            "company_needed",
        ),
        (
            json!({ "name": "X", "company_id": Uuid::now_v7() }),
            "unknown_company",
        ),
        (
            json!({ "name": "X", "company_name": "New Co", "template_id": Uuid::now_v7() }),
            "unknown_template",
        ),
        (
            json!({ "name": "X", "company_id": w.company, "delivery_date": "2206-12-01" }),
            "invalid_date",
        ),
    ] {
        assert_eq!(post(&w, "/api/projects", body).await, refused(code));
    }
    assert_eq!(count(&w, "select count(*) from app.projects").await, 0);
    assert_eq!(count(&w, "select count(*) from app.invitations").await, 0);
    assert_eq!(count(&w, companies).await, before);
    assert!(emails(&w, 0).await.is_empty());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_client_person_needs_the_right_to_invite_and_counts_as_an_attempt(pool: PgPool) {
    let w = world(pool).await;
    // May create projects, may not invite.
    let pia = staff_with(&w, "Pia", &[Cap::ProjectView, Cap::ProjectCreate]).await;
    let person = json!({ "name": "Maya", "contact": "m@kestrel.com" });
    let with = json!({ "company_id": w.company, "name": "X", "client_person": person });
    let without = json!({ "company_id": w.company, "name": "X" });
    let uri = "/api/projects";
    for (session, body, want) in [
        (&pia, &with, StatusCode::NOT_FOUND),
        (&pia, &without, StatusCode::CREATED),
        (&w.arun_s, &with, StatusCode::NOT_FOUND),
    ] {
        let (status, _) = call(&w, Method::POST, uri, session, body.clone()).await;
        assert_eq!(status, want);
    }

    // Refused attempts count toward the inviter's hourly limit like any invitation.
    w.h.studio
        .staff("Sam", "sam@elsewhere.com", w.h.roles.artist)
        .await
        .unwrap();
    let staff = json!({ "company_id": w.company, "name": "X",
        "client_person": { "name": "Sam", "contact": "sam@elsewhere.com" } });
    for _ in 0..30 {
        let (status, e) = post(&w, uri, staff.clone()).await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(e["error"], "is_staff");
    }
    assert_eq!(post(&w, uri, staff).await.0, StatusCode::TOO_MANY_REQUESTS);
}

// ---------------------------------------------------------------------------------------------
// 2. The company
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_company_changes_only_while_nothing_reached_a_client(pool: PgPool) {
    let w = world(pool).await;
    let osprey = w.h.studio.client_company("Osprey").await.unwrap();
    let make = async |code: &str| w.h.studio.project(w.company, code, code).await.unwrap();
    let change = async |p: ProjectId, to: ClientCompanyId| {
        let uri = format!("/api/projects/{p}");
        let body = json!({ "company_id": to });
        call(&w, Method::PATCH, &uri, &w.lena_s, body).await
    };
    let done = (StatusCode::NO_CONTENT, Value::Null);
    let fixed = refused("company_fixed");

    // Free: milestones and the studio's own people do not settle it.
    let free = make("FREE").await;
    let m =
        w.h.studio
            .milestone(
                free,
                0,
                "Hero film",
                MilestoneKind::Review,
                d(12, 1),
                d(12, 9),
            )
            .await
            .unwrap();
    w.h.studio.assign(free, w.arun).await.unwrap();
    assert_eq!(change(free, osprey).await, done);
    let uri = format!("/api/projects/{free}");
    let (_, p) = call(&w, Method::GET, &uri, &w.lena_s, Value::Null).await;
    assert_eq!(p["client_company_name"], "Osprey");
    assert_eq!(p["client_company_id"], json!(osprey));
    let audited: Value = sqlx::query_scalar(
        "select data -> 'company' from app.audit_events where action = 'project.updated'",
    )
    .fetch_one(&w.h.db.admin)
    .await
    .unwrap();
    assert_eq!(audited, json!({ "before": w.company, "after": osprey }));
    // An internal version does not settle it, a shared one does.
    let internal = NewVersion::internal(m, 1, w.arun);
    w.h.studio.version(internal).await.unwrap();
    assert_eq!(change(free, w.company).await, done);
    let shared = NewVersion {
        shared_as: Some(1),
        ..NewVersion::internal(m, 2, w.arun)
    };
    w.h.studio.version(shared).await.unwrap();
    assert_eq!(change(free, osprey).await, fixed);
    // The company it already has is no change.
    assert_eq!(change(free, w.company).await, done);

    // A person invited, also when the invitation was withdrawn since.
    let invited = make("INV").await;
    let reviewer = w.h.roles.client_reviewer;
    let body = json!({ "display_name": "Maya", "email": "m@k.com", "role_id": reviewer });
    let uri = format!("/api/projects/{invited}/invitations");
    assert_eq!(post(&w, &uri, body).await.0, StatusCode::CREATED);
    exec(&w, "update app.invitations set revoked_at = now()").await;
    assert_eq!(change(invited, osprey).await, fixed);

    // A plan sent, also when it was withdrawn since.
    let planned = make("PLAN").await;
    w.h.studio
        .milestone(
            planned,
            0,
            "Delivery",
            MilestoneKind::Delivery,
            d(12, 1),
            d(12, 9),
        )
        .await
        .unwrap();
    let uri = format!("/api/projects/{planned}/plan/send");
    assert_eq!(post(&w, &uri, Value::Null).await.0, StatusCode::OK);
    exec(&w, "update app.plan_snapshots set status = 'withdrawn'").await;
    exec(&w, "update app.projects set plan_status = 'draft'").await;
    assert_eq!(change(planned, osprey).await, fixed);

    // An unknown company; someone who may not edit the project.
    let other = make("OTHER").await;
    let nowhere = ClientCompanyId(Uuid::now_v7());
    assert_eq!(change(other, nowhere).await, refused("unknown_company"));
    let uri = format!("/api/projects/{other}");
    let body = json!({ "company_id": osprey });
    let (status, _) = call(&w, Method::PATCH, &uri, &w.arun_s, body).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // The database holds the line by itself.
    let direct = db::tx::with_user(&w.h.db.app, w.lena, async |c| {
        sqlx::query("update app.projects set client_company_id = $2 where id = $1")
            .bind(planned.as_uuid())
            .bind(osprey.as_uuid())
            .execute(c)
            .await
    })
    .await;
    assert!(direct.unwrap_err().to_string().contains("company_fixed"));
}

/// An invitation and a company change at the same moment: the invited person is always of the
/// project's company, whoever comes first.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_invitation_and_a_company_change_never_cross(pool: PgPool) {
    let w = world(pool).await;
    let osprey = w.h.studio.client_company("Osprey").await.unwrap();
    for i in 0..8 {
        let code = format!("R-{i}");
        let p = w.h.studio.project(w.company, &code, &code).await.unwrap();
        let body = json!({ "display_name": "Maya", "email": format!("m{i}@k.com"),
                           "role_id": w.h.roles.client_lead });
        let (a, b) = (
            format!("/api/projects/{p}/invitations"),
            format!("/api/projects/{p}"),
        );
        let (invited, moved) = tokio::join!(
            post(&w, &a, body),
            call(
                &w,
                Method::PATCH,
                &b,
                &w.lena_s,
                json!({ "company_id": osprey })
            )
        );
        assert_eq!(invited.0, StatusCode::CREATED);
        assert!(moved.0 == StatusCode::NO_CONTENT || moved == refused("company_fixed"));
    }
    let crossed = "select count(*) from app.invitations i \
         join app.projects p on p.id = i.project_id \
         join app.client_users cu on cu.user_id = i.user_id \
         where cu.client_company_id <> p.client_company_id";
    assert_eq!(count(&w, crossed).await, 0);
}

// ---------------------------------------------------------------------------------------------
// 3. The plan table
// ---------------------------------------------------------------------------------------------

struct Plan {
    project: ProjectId,
    modelling: MilestoneId,
    hero: MilestoneId,
    delivery: MilestoneId,
}

async fn plan(w: &World) -> Plan {
    let s = &w.h.studio;
    let project = s.project(w.company, "KES-1", "Alpha").await.unwrap();
    use MilestoneKind::{Delivery, Internal, Review};
    let modelling = s
        .milestone(project, 0, "Modelling", Internal, d(12, 1), d(12, 5))
        .await
        .unwrap();
    let hero = s
        .milestone(project, 1, "Hero film", Review, d(12, 7), d(12, 10))
        .await
        .unwrap();
    let delivery = s
        .milestone(project, 2, "Delivery", Delivery, d(12, 11), d(12, 15))
        .await
        .unwrap();
    Plan {
        project,
        modelling,
        hero,
        delivery,
    }
}

async fn table(w: &World, p: ProjectId, s: &str, body: Value) -> (StatusCode, Value) {
    let uri = format!("/api/projects/{p}/plan/table");
    call(w, Method::PUT, &uri, s, body).await
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_table_saves_everything_at_once(pool: PgPool) {
    let w = world(pool).await;
    let p = plan(&w).await;
    let body = json!({
        "rows": [
            { "name": "Storyboard", "kind": "review", "planned_start": "2026-12-01",
              "planned_end": "2026-12-03", "user_ids": [w.meera] },
            { "id": p.hero, "name": "Hero film cut", "planned_start": "2026-12-04",
              "planned_end": "2026-12-12", "user_ids": [w.arun, w.arun],
              "expected": { "planned_start": "2026-12-07", "planned_end": "2026-12-10" } },
            { "id": p.delivery, "planned_start": "2026-12-14", "planned_end": "2026-12-18" },
        ],
        "remove": [p.modelling],
    });
    let (status, out) = table(&w, p.project, &w.lena_s, body).await;
    assert_eq!(status, StatusCode::OK, "{out}");
    assert_eq!(out["plan_status"], "draft");
    assert_eq!(out["ids"].as_array().unwrap().len(), 3);
    let list = milestones(&w, p.project).await;
    let names: Vec<&str> = list.iter().map(|m| m["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["Storyboard", "Hero film cut", "Delivery"]);
    assert_eq!(list[0]["id"], out["ids"][0]);
    assert_eq!(dates(&list)[1], pair("2026-12-04", "2026-12-12"));
    assert_eq!(list[0]["assignees"][0]["name"], "Meera");
    assert_eq!(list[1]["assignees"].as_array().unwrap().len(), 1);
    // Each change has its own audit entry, in the shape the notifier reads.
    let actions: Vec<(String, i64)> = sqlx::query_as(
        "select action, count(*) from app.audit_events where action like 'milestone.%' \
         group by action order by action",
    )
    .fetch_all(&w.h.db.admin)
    .await
    .unwrap();
    let actions: Vec<(&str, i64)> = actions.iter().map(|(a, n)| (a.as_str(), *n)).collect();
    assert_eq!(
        actions,
        [
            ("milestone.assigned", 2),
            ("milestone.created", 1),
            ("milestone.deleted", 1),
            ("milestone.reordered", 1),
            ("milestone.updated", 2),
        ]
    );
    // The same table again changes nothing and writes nothing.
    let rows: Vec<Value> = list
        .iter()
        .map(|m| {
            json!({ "id": m["id"], "name": m["name"], "kind": m["kind"],
                    "planned_start": m["planned_start"], "planned_end": m["planned_end"] })
        })
        .collect();
    let entries = "select count(*) from app.audit_events";
    let before = count(&w, entries).await;
    let (status, _) = table(&w, p.project, &w.lena_s, json!({ "rows": rows })).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(count(&w, entries).await, before);
    w.h.db.assert_invariants().await;
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_refused_row_is_named_and_saves_nothing(pool: PgPool) {
    let w = world(pool).await;
    let p = plan(&w).await;
    let people = json!({ "id": p.delivery, "user_ids": [Uuid::now_v7()] });
    let keep = |id: MilestoneId| json!({ "id": id });
    let new = |kind: &str| {
        json!({ "name": "New", "kind": kind, "planned_start": "2026-12-11",
                "planned_end": "2026-12-15" })
    };
    let row = |status, code: &str, row: usize, id: MilestoneId| {
        (
            status,
            json!({ "error": code, "row": row, "milestone_id": id }),
        )
    };
    let rule = StatusCode::UNPROCESSABLE_ENTITY;
    w.h.studio.agree(p.hero, d(12, 10)).await.unwrap();
    let before = milestones(&w, p.project).await;
    for (second, third, remove, want) in [
        (
            json!({ "id": p.hero, "planned_end": "2026-12-11" }),
            keep(p.delivery),
            json!([]),
            row(rule, "beyond_agreed_date", 1, p.hero),
        ),
        (
            keep(p.hero),
            json!({ "id": p.delivery, "kind": "review" }),
            json!([]),
            row(rule, "delivery_required", 2, p.delivery),
        ),
        (
            keep(p.delivery),
            new("internal"),
            json!([p.hero]),
            (
                rule,
                json!({ "error": "date_locked", "milestone_id": p.hero }),
            ),
        ),
        (
            keep(p.hero),
            json!({ "id": p.delivery, "planned_end": "2026-12-20",
                    "expected": { "planned_start": "2026-12-11", "planned_end": "2026-12-14" } }),
            json!([]),
            row(StatusCode::CONFLICT, "milestone_changed", 2, p.delivery),
        ),
        (
            keep(p.hero),
            people,
            json!([]),
            row(rule, "invalid_assignee", 2, p.delivery),
        ),
        // Named twice; left out without being removed; a new row that is not complete.
        (keep(p.hero), keep(p.hero), json!([]), refused("bad_order")),
        (
            keep(p.hero),
            new("internal"),
            json!([]),
            (StatusCode::CONFLICT, json!({ "error": "plan_changed" })),
        ),
        (
            keep(p.hero),
            json!({ "name": "New", "kind": "internal" }),
            json!([p.delivery]),
            (rule, json!({ "error": "row_incomplete", "row": 2 })),
        ),
    ] {
        let first = json!({ "id": p.modelling, "name": "Changed" });
        let body = json!({ "rows": [first, second, third], "remove": remove });
        assert_eq!(table(&w, p.project, &w.lena_s, body).await, want);
        assert_eq!(milestones(&w, p.project).await, before);
    }
    // A second delivery is refused, and an artist cannot save a plan.
    let body =
        json!({ "rows": [keep(p.modelling), keep(p.hero), keep(p.delivery), new("delivery")] });
    let (_, e) = table(&w, p.project, &w.lena_s, body.clone()).await;
    assert_eq!(e, json!({ "error": "delivery_exists", "row": 3 }));
    let (status, _) = table(&w, p.project, &w.arun_s, body).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn moving_people_in_the_table_keeps_access_and_ending_it_asks(pool: PgPool) {
    let w = world(pool).await;
    let p = plan(&w).await;
    let rows = |modelling: Value, hero: Value| {
        json!({ "rows": [
            { "id": p.modelling, "user_ids": modelling },
            { "id": p.hero, "user_ids": hero },
            { "id": p.delivery },
        ]})
    };
    let save = async |body: Value| table(&w, p.project, &w.lena_s, body).await;
    let released = "select count(*) from app.audit_events where action = 'project_member.released'";
    assert_eq!(
        save(rows(json!([w.arun]), json!([]))).await.0,
        StatusCode::OK
    );
    // From one milestone to another: no question, no released membership.
    assert_eq!(
        save(rows(json!([]), json!([w.arun]))).await.0,
        StatusCode::OK
    );
    assert_eq!(count(&w, released).await, 0);
    // Off the last one: asked first, nothing saved.
    let (status, e) = save(rows(json!([]), json!([]))).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(e["error"], "access_ends");
    assert_eq!(e["people"][0]["name"], "Arun");
    // Removing the milestone they are on asks too.
    let gone = json!({ "rows": [{ "id": p.modelling }, { "id": p.delivery }], "remove": [p.hero] });
    assert_eq!(save(gone).await.1["error"], "access_ends");
    assert_eq!(count(&w, released).await, 0);
    let mut yes = rows(json!([]), json!([]));
    yes["accept_access_ends"] = json!(true);
    assert_eq!(save(yes).await.0, StatusCode::OK);
    assert_eq!(count(&w, released).await, 1);

    // People need task.assign as well as milestone.edit.
    let pia = staff_with(&w, "Pia", &[Cap::ProjectView, Cap::MilestoneEdit]).await;
    let body = rows(json!([]), json!([w.meera]));
    assert_eq!(
        table(&w, p.project, &pia, body).await.0,
        StatusCode::NOT_FOUND
    );
    let plain = json!({ "rows": [{ "id": p.modelling }, { "id": p.hero }, { "id": p.delivery }] });
    assert_eq!(table(&w, p.project, &pia, plain).await.0, StatusCode::OK);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_table_save_follows_the_plan_rules_as_a_whole(pool: PgPool) {
    let w = world(pool).await;
    let p = plan(&w).await;
    let uri = format!("/api/projects/{}/plan/send", p.project);
    assert_eq!(post(&w, &uri, Value::Null).await.0, StatusCode::OK);
    let body = json!({ "rows": [
        { "id": p.hero, "planned_start": "2026-12-01", "planned_end": "2026-12-04" },
        { "id": p.modelling, "planned_start": "2026-12-05", "planned_end": "2026-12-10" },
        { "id": p.delivery },
    ]});
    let (status, out) = table(&w, p.project, &w.lena_s, body).await;
    assert_eq!(status, StatusCode::OK, "{out}");
    assert_eq!(out["plan_status"], "draft", "the sent plan is withdrawn");
    let snapshot: String = sqlx::query_scalar("select status from app.plan_snapshots")
        .fetch_one(&w.h.db.admin)
        .await
        .unwrap();
    assert_eq!(snapshot, "withdrawn");
    // A pending move of Hero film to 12 Dec: dates that would leave it unanswerable are refused,
    // the same milestone later together with the delivery after it is fine.
    sqlx::query(
        "insert into app.date_change_requests (studio_id, project_id, milestone_id, \
           milestone_name, from_date, to_date, reason, requested_by, requested_at) \
         values ($1, $2, $3, 'Hero film', '2026-12-04', '2026-12-12', 'x', $4, $5)",
    )
    .bind(w.h.studio.id.as_uuid())
    .bind(p.project.as_uuid())
    .bind(p.hero.as_uuid())
    .bind(w.lena.as_uuid())
    .bind(t0())
    .execute(&w.h.db.admin)
    .await
    .unwrap();
    let past = json!({ "rows": [
        { "id": p.hero, "planned_end": "2026-12-14" }, { "id": p.modelling }, { "id": p.delivery },
    ]});
    let (_, e) = table(&w, p.project, &w.lena_s, past).await;
    assert_eq!(e["error"], "request_pending");
    // Archived: refused before anything else.
    exec(&w, "update app.projects set archived_at = now()").await;
    let (_, e) = table(&w, p.project, &w.lena_s, json!({ "rows": [] })).await;
    assert_eq!(e["error"], "project_archived");
}

// ---------------------------------------------------------------------------------------------
// 4. Invitations
// ---------------------------------------------------------------------------------------------

async fn invite(w: &World, p: ProjectId, body: Value) {
    let (status, e) = post(w, &format!("/api/projects/{p}/invitations"), body).await;
    assert_eq!(status, StatusCode::CREATED, "{e}");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_invitation_names_the_review_that_waits(pool: PgPool) {
    let w = world(pool).await;
    let p = plan(&w).await;
    let reviewer = w.h.roles.client_reviewer;
    // Nothing waits: the project itself.
    let maya = json!({ "display_name": "Maya Shah", "email": "maya@k.com", "role_id": reviewer });
    invite(&w, p.project, maya).await;
    let m = emails(&w, 1).await.remove(0);
    assert_eq!(m.subject, "Lena invited you to Alpha");
    let link = format!("http://localhost:5173/projects/{}", p.project);
    assert!(m.text.contains(&format!("{link}\n")), "{}", m.text);
    // A shared version waits: that version, by its day.
    let shared = NewVersion {
        shared_as: Some(1),
        ..NewVersion::internal(p.hero, 1, w.arun)
    };
    let v = w.h.studio.version(shared).await.unwrap();
    w.h.studio.set_feedback_due(v, d(12, 4)).await.unwrap();
    let ben = json!({ "display_name": "Ben", "email": "ben@k.com", "role_id": reviewer });
    invite(&w, p.project, ben).await;
    let mail = emails(&w, 2).await;
    let m = mail.iter().find(|m| m.to == "ben@k.com").unwrap();
    let first = "First: review Hero film, version 1, by Fri 4 Dec.";
    assert!(m.text.contains(first), "{}", m.text);
    assert!(m.text.contains(&format!("{link}/versions/{v}")));
    for hidden in ["Arun", "Modelling", "KES-1"] {
        assert!(!m.text.contains(hidden), "{hidden}");
    }
    // The link signs nobody in: the project answers nothing without a session.
    let uri = format!("/api/projects/{}", p.project);
    let res = w.h.get(&uri, None).await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    // Resent: as things are now.
    let id: Uuid = sqlx::query_scalar("select id from app.invitations where identifier = $1")
        .bind("maya@k.com")
        .fetch_one(&w.h.db.admin)
        .await
        .unwrap();
    let uri = format!("/api/admin/invitations/{id}/resend");
    assert_eq!(post(&w, &uri, Value::Null).await.0, StatusCode::OK);
    assert!(emails(&w, 3).await[2].text.contains(first));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn whatsapp_invitations_use_the_new_template_only_when_configured(pool: PgPool) {
    let w = world_with(pool, |c| {
        c.whatsapp_project_invite_template = "xp_project_invitation".into();
    })
    .await;
    let p = plan(&w).await;
    let lead = w.h.roles.client_lead;
    let body = json!({ "display_name": "Maya Shah", "email": "maya@k.com", "phone": "+919876543210", "role_id": lead });
    invite(&w, p.project, body).await;
    for _ in 0..200 {
        if !w.h.wa.messages().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let m = w.h.wa.messages().remove(0);
    assert_eq!(m.template, "xp_project_invitation");
    assert_eq!(m.url_suffix, Some(p.project.to_string()));
    assert_eq!(&m.body[..3], ["Maya", "Lena", "Alpha"]);
    assert_eq!(
        m.body.len(),
        domain::notify::templates::PROJECT_INVITATION.params
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn sending_the_plan_renews_invitations_within_the_limits(pool: PgPool) {
    let w = world(pool).await;
    let p = plan(&w).await;
    let (lead, reviewer) = (w.h.roles.client_lead, w.h.roles.client_reviewer);
    for (name, email, role) in [("Maya", "maya@k.com", lead), ("Ben", "ben@k.com", reviewer)] {
        let body = json!({ "display_name": name, "email": email, "role_id": role });
        invite(&w, p.project, body).await;
    }
    let s = &w.h.studio;
    let riya = s.client(w.company, "Riya", "riya@k.com").await.unwrap();
    s.member(p.project, riya, Some(lead), MemberStatus::Active)
        .await
        .unwrap();
    emails(&w, 2).await;
    // Expired invitations come back to life.
    exec(&w, "update app.invitations set expires_at = '2026-11-30'").await;
    let uri = format!("/api/projects/{}/plan/send", p.project);
    let (status, sent) = post(&w, &uri, Value::Null).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        sent["invited"],
        json!([{ "name": "Maya", "sent": true }, { "name": "Ben", "sent": true }])
    );
    let mail = emails(&w, 4).await;
    assert_eq!(mail.len(), 4, "Riya is active: she gets the notification");
    let of = |to: &str| mail.iter().rfind(|m| m.to == to).unwrap().text.clone();
    assert!(of("maya@k.com").contains("confirm it by Thu 3 Dec"));
    // Ben may not confirm: he is shown the plan, not asked.
    assert!(of("ben@k.com").contains("have a look at the plan"));
    assert!(!of("ben@k.com").contains("confirm it"));
    let alive = "select count(*) from app.invitations where expires_at > '2026-12-07'";
    assert_eq!(count(&w, alive).await, 2);
    // The third message of the day is the last one for an address.
    assert_eq!(
        post(&w, &uri, Value::Null).await.1["invited"][0]["sent"],
        true
    );
    assert_eq!(
        post(&w, &uri, Value::Null).await.1["invited"][0]["sent"],
        false
    );
    assert_eq!(emails(&w, 6).await.len(), 6);

    // Without client.invite the plan goes, the invitations do not.
    let sam = staff_with(&w, "Sam", &[Cap::ProjectView, Cap::PlanSend]).await;
    let (status, sent) = call(&w, Method::POST, &uri, &sam, Value::Null).await;
    assert_eq!((status, &sent["invited"]), (StatusCode::OK, &json!([])));
}

// ---------------------------------------------------------------------------------------------
// 5 and 7. Sign-in and the freelancer's last day
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_channel_follows_what_was_typed(pool: PgPool) {
    // WhatsApp codes need the sign-in template (without it, see `otp_sign_in.rs`).
    let w = world_with(pool, |c| c.whatsapp_otp_template = "xp_sign_in_code".into()).await;
    let p = plan(&w).await;
    let s = &w.h.studio;
    let riya = s.client(w.company, "Riya", "riya@k.com").await.unwrap();
    let lead = w.h.roles.client_lead;
    s.member(p.project, riya, Some(lead), MemberStatus::Active)
        .await
        .unwrap();
    exec(
        &w,
        "update app.users set phone = '+919876543210' where email = 'riya@k.com'",
    )
    .await;
    let uri = "/api/auth/code/request";
    let ask = async |body: Value| {
        let res = w.h.call(Method::POST, uri, None, Some(body)).await;
        let (status, cookies) = (res.status(), set_cookies(&res).len());
        let body = body_json(res).await;
        let keys: Vec<String> = body.as_object().unwrap().keys().cloned().collect();
        (status, cookies, keys)
    };
    let same = (StatusCode::ACCEPTED, 1, vec!["challenge_id".to_string()]);
    assert_eq!(ask(json!({ "identifier": " Riya@K.com " })).await, same);
    assert_eq!(emails(&w, 1).await.len(), 1);
    assert_eq!(ask(json!({ "identifier": "98765 43210" })).await, same);
    for _ in 0..200 {
        if !w.h.wa.sent().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(w.h.wa.sent().len(), 1);
    // Unknown, staff, nonsense and a channel that does not fit: the same answer, no message.
    for body in [
        json!({ "identifier": "nobody@k.com" }),
        json!({ "identifier": "lena@xperie.nz" }),
        json!({ "identifier": "hello" }),
        json!({ "identifier": "riya@k.com", "channel": "whatsapp" }),
    ] {
        assert_eq!(ask(body).await, same);
    }
    assert_eq!(emails(&w, 1).await.len(), 1);
    assert_eq!(w.h.wa.sent().len(), 1);
    // Every request left one challenge, and the limits still count them all.
    let stored = "select count(*) from app.otp_challenges";
    assert_eq!(count(&w, stored).await, 6);
    for _ in 0..30 {
        assert_eq!(ask(json!({ "identifier": "nobody@k.com" })).await, same);
    }
    assert!(count(&w, stored).await < 30, "rate-limited");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_freelancer_sees_their_last_day(pool: PgPool) {
    let w = world(pool).await;
    let role = w.h.roles.freelancer;
    let fay =
        w.h.studio
            .freelancer("Fay", "fay@mail.com", role, d(12, 20))
            .await
            .unwrap();
    let session = w.h.session_for(fay).await;
    let me = body_json(w.h.me(&session).await).await;
    assert_eq!(me["access_ends_on"], "2026-12-20");
    let lena = body_json(w.h.me(&w.lena_s).await).await;
    assert!(lena.get("access_ends_on").is_none());
}

// ---------------------------------------------------------------------------------------------
// A client's question about the plan
// ---------------------------------------------------------------------------------------------

async fn client(w: &World, p: ProjectId, name: &str, role: RoleId) -> (UserId, String) {
    let email = format!("{}@k.com", name.to_lowercase().replace(' ', "."));
    let s = &w.h.studio;
    let user = s.client(w.company, name, &email).await.unwrap();
    s.member(p, user, Some(role), MemberStatus::Active)
        .await
        .unwrap();
    (user, w.h.session_for(user).await)
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_client_asks_about_the_plan_and_it_stays_as_sent(pool: PgPool) {
    let w = world(pool).await;
    let p = plan(&w).await;
    let (_, ben) = client(&w, p.project, "Ben", w.h.roles.client_reviewer).await;
    let (_, riya) = client(&w, p.project, "Riya", w.h.roles.client_lead).await;
    let osprey =
        w.h.studio
            .project(w.company, "OTH-1", "Other")
            .await
            .unwrap();
    let (_, outsider) = client(&w, osprey, "Omar", w.h.roles.client_lead).await;
    let base = format!("/api/projects/{}/plan", p.project);
    let one = format!("{base}/question");
    let all = format!("{base}/questions");
    let ask =
        async |s: &str, text: &str| call(&w, Method::POST, &one, s, json!({ "text": text })).await;
    let open = async |s: &str| call(&w, Method::GET, &all, s, Value::Null).await;

    assert_eq!(
        ask(&ben, "x").await,
        (StatusCode::CONFLICT, json!({ "error": "not_sent" }))
    );
    let send = format!("{base}/send");
    assert_eq!(post(&w, &send, Value::Null).await.0, StatusCode::OK);
    for (text, code) in [
        ("  ", "text_required"),
        ("a\u{0007}b", "bad_characters"),
        ("a\u{202E}b", "bad_characters"),
        (&"x".repeat(501), "text_too_long"),
    ] {
        assert_eq!(ask(&ben, text).await, refused(code));
    }
    // Nobody but the project's client members asks.
    for s in [&outsider, &w.lena_s, &w.arun_s] {
        assert_eq!(ask(s, "x").await.0, StatusCode::NOT_FOUND);
    }
    let (status, asked) = ask(&ben, " Friday is a holiday here.\r\nCan it move? ").await;
    assert_eq!(
        (status, &asked["version"]),
        (StatusCode::CREATED, &json!(1))
    );
    // Three per person and version, also when two arrive at once.
    let (a, b, c) = tokio::join!(ask(&ben, "2"), ask(&ben, "3"), ask(&ben, "4"));
    let made = [&a, &b, &c]
        .iter()
        .filter(|r| r.0 == StatusCode::CREATED)
        .count();
    assert_eq!(made, 2);
    assert_eq!(ask(&ben, "5").await, refused("too_many_questions"));
    assert_eq!(ask(&riya, "Mine").await.0, StatusCode::CREATED);

    // The plan is untouched; the audit and the outbox hold no text.
    let status: String = sqlx::query_scalar("select plan_status from app.projects where id = $1")
        .bind(p.project.as_uuid())
        .fetch_one(&w.h.db.admin)
        .await
        .unwrap();
    assert_eq!(status, "sent");
    let leaks = "select (select count(*) from app.audit_events where data::text like '%holiday here%') \
                 + (select count(*) from app.notify_outbox where data::text like '%holiday here%')";
    assert_eq!(count(&w, leaks).await, 0);
    let audited = "select count(*) from app.audit_events where action = 'plan.question_asked'";
    assert_eq!(count(&w, audited).await, 4);

    // Both sides read it; an artist and an outsider do not.
    let (_, list) = open(&w.lena_s).await;
    assert_eq!(list.as_array().unwrap().len(), 4);
    assert_eq!(list[0]["text"], "Friday is a holiday here.\nCan it move?");
    assert_eq!(
        (&list[0]["asked_by"], &list[0]["mine"]),
        (&json!("Ben"), &json!(false))
    );
    assert_eq!(open(&ben).await.1[0]["mine"], true);
    assert_eq!(open(&w.arun_s).await.0, StatusCode::NOT_FOUND);
    assert_eq!(open(&outsider).await.0, StatusCode::NOT_FOUND);

    // Answered: by someone who may send the plan, once, idempotent.
    let answer = format!("{all}/{}/answered", asked["id"].as_str().unwrap());
    for s in [&ben, &w.arun_s] {
        let (status, _) = call(&w, Method::POST, &answer, s, Value::Null).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }
    for _ in 0..2 {
        assert_eq!(
            post(&w, &answer, Value::Null).await.0,
            StatusCode::NO_CONTENT
        );
    }
    let nowhere = format!("{all}/{}/answered", Uuid::now_v7());
    assert_eq!(
        post(&w, &nowhere, Value::Null).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(open(&w.lena_s).await.1.as_array().unwrap().len(), 3);

    // Taking the plan back to change it keeps them open; sending the new one closes them, and
    // the new version has its own three.
    let row = json!({ "rows": [{ "id": p.modelling }, { "id": p.hero, "planned_end": "2026-12-11" },
                               { "id": p.delivery }] });
    assert_eq!(table(&w, p.project, &w.lena_s, row).await.0, StatusCode::OK);
    assert_eq!(open(&w.lena_s).await.1.as_array().unwrap().len(), 3);
    assert_eq!(ask(&riya, "x").await.0, StatusCode::CONFLICT);
    assert_eq!(post(&w, &send, Value::Null).await.0, StatusCode::OK);
    assert_eq!(open(&w.lena_s).await.1, json!([]));
    assert_eq!(ask(&ben, "Again").await.1["version"], 2);
    // Confirmed: the question still waits for its answer (decisions.md 19), until it has one.
    let confirm = format!("{base}/confirm");
    let (status, _) = call(&w, Method::POST, &confirm, &riya, json!({ "version": 2 })).await;
    assert_eq!(status, StatusCode::OK);
    let (_, left) = open(&w.lena_s).await;
    assert_eq!(left.as_array().unwrap().len(), 1, "{left}");
    let (_, home) = call(&w, Method::GET, "/api/home/studio", &w.lena_s, Value::Null).await;
    assert!(home.to_string().contains("plan_question"), "{home}");
    let answer = format!("{all}/{}/answered", left[0]["id"].as_str().unwrap());
    assert_eq!(
        post(&w, &answer, Value::Null).await.0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(open(&w.lena_s).await.1, json!([]));

    // The table cannot be written around the function.
    let direct = db::tx::with_user(&w.h.db.app, w.lena, async |c| {
        sqlx::query("update app.plan_questions set body = 'x'")
            .execute(c)
            .await
    })
    .await;
    assert!(direct.is_err());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn erasing_a_person_erases_their_questions(pool: PgPool) {
    let w = world(pool).await;
    let p = plan(&w).await;
    let (ben, ben_s) = client(&w, p.project, "Benedict Moor", w.h.roles.client_reviewer).await;
    let (_, riya_s) = client(&w, p.project, "Riya", w.h.roles.client_lead).await;
    let base = format!("/api/projects/{}/plan", p.project);
    assert_eq!(
        post(&w, &format!("{base}/send"), Value::Null).await.0,
        StatusCode::OK
    );
    let ask = format!("{base}/question");
    for (s, text) in [
        (&ben_s, "My secret reason"),
        (&riya_s, "Benedict Moor is away on Friday"),
    ] {
        let (status, _) = call(&w, Method::POST, &ask, s, json!({ "text": text })).await;
        assert_eq!(status, StatusCode::CREATED);
    }
    sqlx::query("select app.notify_forget_core($1, $2)")
        .bind(ben.as_uuid())
        .bind(t0())
        .execute(&w.h.db.admin)
        .await
        .unwrap();
    let left: Vec<String> =
        sqlx::query_scalar("select body from app.plan_questions order by asked_at, id")
            .fetch_all(&w.h.db.admin)
            .await
            .unwrap();
    assert!(left.iter().any(|b| b.starts_with("[Removed at the person")));
    assert!(left.contains(&"Former client member is away on Friday".to_string()));
    assert!(!left.iter().any(|b| b.contains("secret")));
}
