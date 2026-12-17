//! The project draft (AI helper plan, Phase 1): `POST /api/projects/draft/preview` judges a whole
//! new project as the person, writing nothing; `POST /api/projects/draft` writes it in one
//! transaction or refuses it with field-level reasons.

use crate::common::*;
use axum::http::{Method, StatusCode};
use chrono::NaiveDate;
use domain::capability::Cap;
use domain::ids::{ClientCompanyId, UserId};
use domain::planning::MilestoneKind;
use domain::principal::{ProjectScope, Side};
use serde_json::{Value, json};
use sqlx::PgPool;

const PREVIEW: &str = "/api/projects/draft/preview";
const CREATE: &str = "/api/projects/draft";

fn d(y: i32, m: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(y, m, day).unwrap()
}

async fn send(h: &Harness, uri: &str, s: &str, body: Value) -> (StatusCode, Value) {
    let res = h.call(Method::POST, uri, Some(s), Some(body)).await;
    (res.status(), body_json(res).await)
}

/// A studio with a Product film template (used last), a Short social one, a client, a prospect,
/// a holiday, Monday-to-Friday weeks, and people: Lena (Lead Artist), Omar (Admin), Ari and Asha
/// (artists), Dev (an artist booked on another project from 1 to 11 Dec), Fay (a freelancer whose
/// access ends on 15 Jan) and a client person. Today is Tue 1 Dec 2026.
struct World {
    h: Harness,
    lena: String,
    omar: String,
    ari: String,
    ari_id: UserId,
    asha: UserId,
    dev: UserId,
    fay: UserId,
    riya: UserId,
    kestrel: ClientCompanyId,
    bluefin: uuid::Uuid,
    product_film: uuid::Uuid,
}

async fn world(pool: PgPool) -> World {
    let h = harness(pool).await;
    let studio = h.studio.id.as_uuid();
    let admin = &h.studio.admin;
    sqlx::query(
        "update app.working_calendar set working_weekdays = '{1,2,3,4,5}' where studio_id = $1",
    )
    .bind(studio)
    .execute(admin)
    .await
    .unwrap();
    sqlx::query("insert into app.holidays (studio_id, on_date, name) values ($1, '2027-01-26', 'Republic Day')")
        .bind(studio)
        .execute(admin)
        .await
        .unwrap();
    let mut product_film = uuid::Uuid::nil();
    for (name, used, items) in [
        (
            "Product film",
            Some("2026-11-20T10:00:00Z"),
            vec![
                ("Modelling", "internal", 8),
                ("Layout review", "review", 4),
                ("Lighting", "internal", 8),
                ("Final review", "review", 4),
                ("Final delivery", "delivery", 1),
            ],
        ),
        (
            "Short social",
            None,
            vec![
                ("Animation", "internal", 4),
                ("Client review", "review", 2),
                ("Final delivery", "delivery", 1),
            ],
        ),
    ] {
        let used: Option<chrono::DateTime<chrono::Utc>> = used.map(|u| u.parse().unwrap());
        let id: uuid::Uuid = sqlx::query_scalar(
            "insert into app.milestone_templates (studio_id, name, last_used_at) values ($1, $2, $3) returning id",
        )
        .bind(studio)
        .bind(name)
        .bind(used)
        .fetch_one(admin)
        .await
        .unwrap();
        if name == "Product film" {
            product_film = id;
        }
        for (i, (n, k, l)) in items.into_iter().enumerate() {
            sqlx::query(
                "insert into app.template_milestones (template_id, studio_id, position, name, kind, length_days) \
                 values ($1, $2, $3, $4, $5, $6)",
            )
            .bind(id)
            .bind(studio)
            .bind(i as i32)
            .bind(n)
            .bind(k)
            .bind(l)
            .execute(admin)
            .await
            .unwrap();
        }
    }
    let artist = builtin_artist(&h).await;
    let lena = h
        .studio
        .staff("Lena Fernandes", "lena@xperie.nz", h.roles.lead)
        .await
        .unwrap();
    let omar = h
        .studio
        .staff("Omar Sheikh", "omar@xperie.nz", h.roles.admin)
        .await
        .unwrap();
    let ari_id = h
        .studio
        .staff("Ari Menon", "ari@xperie.nz", artist)
        .await
        .unwrap();
    let asha = h
        .studio
        .staff("Asha Rao", "asha@xperie.nz", artist)
        .await
        .unwrap();
    let dev = h
        .studio
        .staff("Dev Mehta", "dev@xperie.nz", artist)
        .await
        .unwrap();
    let fay = h
        .studio
        .freelancer(
            "Fay Lee",
            "fay@freelance.example",
            h.roles.freelancer,
            d(2027, 1, 15),
        )
        .await
        .unwrap();
    let kestrel = h.studio.client_company("Kestrel Foods").await.unwrap();
    let riya = h
        .studio
        .client(kestrel, "Riya Shah", "riya@kestrel.example")
        .await
        .unwrap();
    let bluefin: uuid::Uuid = sqlx::query_scalar(
        "insert into app.companies (studio_id, name) values ($1, 'Bluefin Apparel') returning id",
    )
    .bind(studio)
    .fetch_one(admin)
    .await
    .unwrap();
    // Dev is booked on another project from Tue 1 to Fri 11 Dec.
    let other = h
        .studio
        .project(kestrel, "KES-1", "Harbor teaser")
        .await
        .unwrap();
    let m = h
        .studio
        .milestone(
            other,
            0,
            "Animation",
            MilestoneKind::Internal,
            d(2026, 12, 1),
            d(2026, 12, 11),
        )
        .await
        .unwrap();
    h.studio.assign(other, dev).await.unwrap();
    sqlx::query(
        "insert into app.milestone_assignees (milestone_id, user_id, studio_id, project_id) values ($1, $2, $3, $4)",
    )
    .bind(m.as_uuid())
    .bind(dev.as_uuid())
    .bind(studio)
    .bind(other.as_uuid())
    .execute(admin)
    .await
    .unwrap();
    World {
        lena: h.session_for(lena).await,
        omar: h.session_for(omar).await,
        ari: h.session_for(ari_id).await,
        ari_id,
        asha,
        dev,
        fay,
        riya,
        kestrel,
        bluefin,
        product_film,
        h,
    }
}

async fn count(w: &World, sql: &str) -> i64 {
    sqlx::query_scalar(sql)
        .fetch_one(&w.h.studio.admin)
        .await
        .unwrap()
}

/// Projects, milestones, assignments, companies, invitations, audit entries.
async fn totals(w: &World) -> Vec<i64> {
    let mut out = Vec::new();
    for t in [
        "app.projects",
        "app.milestones",
        "app.milestone_assignees",
        "app.companies",
        "app.invitations",
        "app.audit_events",
    ] {
        out.push(count(w, &format!("select count(*) from {t}")).await);
    }
    out
}

fn codes(v: &Value, key: &str) -> Vec<String> {
    v[key]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["code"].as_str().unwrap().to_string())
        .collect()
}

fn issue<'a>(v: &'a Value, code: &str) -> &'a Value {
    v["issues"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["code"] == code)
        .unwrap_or_else(|| panic!("no {code} in {v}"))
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn preview_works_the_plan_back_from_the_delivery_and_writes_nothing(pool: PgPool) {
    let w = world(pool).await;
    let before = totals(&w).await;
    let (status, p) = send(
        &w.h,
        PREVIEW,
        &w.lena,
        json!({
            "company": { "id": w.kestrel.as_uuid() },
            "name": "Kestrel spring film",
            "delivery_date": "2027-02-26",
            "client_people": [{ "name": "Riya Shah", "contact": "Riya@Kestrel.example" }]
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{p}");
    assert_eq!(p["ready"], true, "{p}");
    assert_eq!(p["missing"], json!([]));
    assert_eq!(p["company"]["status"], "client");
    // No template named, no milestones given: the usual (last used) one, said to be assumed.
    assert_eq!(p["template"]["name"], "Product film");
    for a in [
        "template",
        "round_limit",
        "feedback_send_mode",
        "share_by",
        "qc_required",
    ] {
        assert!(
            p["assumed"].as_array().unwrap().contains(&json!(a)),
            "{a}: {p}"
        );
    }
    let plan = p["plan"].as_array().unwrap();
    let names: Vec<&str> = plan.iter().map(|r| r["name"].as_str().unwrap()).collect();
    assert_eq!(
        names,
        [
            "Modelling",
            "Layout review",
            "Lighting",
            "Final review",
            "Final delivery"
        ]
    );
    assert_eq!(plan[0]["start"], "2026-12-01");
    assert_eq!(plan[4]["end"], "2027-02-26");
    for pair in plan.windows(2) {
        assert!(pair[0]["end"].as_str() < pair[1]["start"].as_str(), "{p}");
    }
    assert!(plan.iter().all(|r| r["dates_worked_out"] == true));
    assert_eq!(p["client_people"][0]["contact"], "riya@kestrel.example");
    assert_eq!(p["client_people"][0]["role_name"], "Client lead");
    assert_eq!(p["settings"]["round_limit"], 3);
    // Nobody is on the work yet: said in place, with free staff suggested first (Dev is booked).
    assert!(codes(&p, "issues").contains(&"nobody_on_milestone".to_string()));
    let first: Vec<&Value> = p["suggestions"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|s| s["code"] == "assign" && s["field"] == "milestones[0].people")
        .collect();
    assert!(!first.is_empty(), "{p}");
    assert_eq!(first[0]["days"], 0);
    let suggested: Vec<&str> = first.iter().map(|s| s["name"].as_str().unwrap()).collect();
    assert!(
        !suggested.contains(&"Fay Lee"),
        "a freelancer nobody named: {suggested:?}"
    );
    assert!(
        !suggested.contains(&"Omar Sheikh"),
        "an Admin: {suggested:?}"
    );
    assert_eq!(totals(&w).await, before, "a preview writes nothing");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_people_picker_lists_staff_then_freelancers_and_how_busy_each_is(pool: PgPool) {
    let w = world(pool).await;
    let draft = json!({
        "company": { "id": w.kestrel.as_uuid() },
        "name": "Picker",
        "delivery_date": "2027-02-26"
    });
    let (status, p) = send(&w.h, PREVIEW, &w.lena, draft.clone()).await;
    assert_eq!(status, StatusCode::OK, "{p}");
    let people = p["people"].as_array().unwrap();
    let rows = p["plan"].as_array().unwrap().len();
    let names: Vec<&str> = people.iter().map(|x| x["name"].as_str().unwrap()).collect();
    // Staff by name first; the freelancer last, with her last day.
    assert_eq!(names.last(), Some(&"Fay Lee"), "{names:?}");
    let staff = &names[..names.len() - 1];
    let mut sorted = staff.to_vec();
    sorted.sort_by_key(|n| n.to_lowercase());
    assert_eq!(staff, sorted.as_slice());
    let fay = people.last().unwrap();
    assert_eq!(fay["freelancer"], true);
    assert_eq!(fay["access_ends_on"], "2027-01-15");
    let one = |id: UserId| {
        people
            .iter()
            .find(|x| x["user_id"] == json!(id.as_uuid()))
            .unwrap()
    };
    // One figure per milestone. Asha is free throughout; Dev is booked to Fri 11 Dec.
    let asha = one(w.asha);
    assert_eq!(asha["busy_days"].as_array().unwrap().len(), rows);
    assert_eq!(asha["free_from"].as_array().unwrap().len(), rows);
    assert_eq!(asha["busy_days"][0], 0);
    assert_eq!(asha["free_from"][0], p["plan"][0]["start"]);
    let dev = one(w.dev);
    assert!(dev["busy_days"][0].as_u64().unwrap() > 0, "{dev}");
    assert!(
        dev["free_from"][0].is_null() || dev["free_from"][0].as_str() > Some("2026-12-11"),
        "{dev}"
    );

    // Someone who may not give work gets no list.
    let bare =
        w.h.studio
            .role(
                Side::Studio,
                "Producer (bare)",
                Some(ProjectScope::All),
                &[Cap::ProjectView, Cap::ProjectCreate],
            )
            .await
            .unwrap();
    let pia =
        w.h.studio
            .staff("Pia", "pia@xperie.nz", bare)
            .await
            .unwrap();
    let pia_s = w.h.session_for(pia).await;
    let (status, p) = send(&w.h, PREVIEW, &pia_s, draft).await;
    assert_eq!(status, StatusCode::OK, "{p}");
    assert_eq!(p["people"], json!([]));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn preview_asks_only_for_the_essentials(pool: PgPool) {
    let w = world(pool).await;
    let (status, p) = send(&w.h, PREVIEW, &w.lena, json!({})).await;
    assert_eq!(status, StatusCode::OK, "{p}");
    assert_eq!(p["ready"], false);
    assert_eq!(p["missing"], json!(["name", "delivery_date", "company"]));
    let required: Vec<&str> = p["issues"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|i| i["code"] == "required")
        .map(|i| {
            assert_eq!(i["blocking"], true);
            i["field"].as_str().unwrap()
        })
        .collect();
    assert_eq!(required, ["name", "delivery_date", "company"]);
    // Everything else is assumed, not asked.
    assert!(
        p["assumed"]
            .as_array()
            .unwrap()
            .contains(&json!("round_limit"))
    );
    // An unknown field is a 400 naming it.
    let (status, e) = send(&w.h, PREVIEW, &w.lena, json!({ "colour": "red" })).await;
    assert_eq!(
        (status, e["field"].as_str()),
        (StatusCode::BAD_REQUEST, Some("colour"))
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn preview_flags_problems_in_place_with_suggestions(pool: PgPool) {
    let w = world(pool).await;
    // Delivery on a holiday, too soon for the template; Dev booked; Fay's access ending first;
    // a client person put on a milestone.
    let (_, p) = send(
        &w.h,
        PREVIEW,
        &w.lena,
        json!({
            "company": { "name": "kestrel foods" },
            "name": "Rush",
            "delivery_date": "2026-12-08",
            "template_id": w.product_film,
        }),
    )
    .await;
    assert!(
        codes(&p, "issues").contains(&"delivery_too_soon".to_string()),
        "{p}"
    );
    assert_eq!(issue(&p, "delivery_too_soon")["days"], 6);
    let later: Vec<&Value> = p["suggestions"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|s| s["code"] == "later_delivery")
        .collect();
    // 25 working days from Tue 1 Dec, Monday to Friday, Christmas not a holiday here: Mon 4 Jan.
    assert_eq!(later[0]["date"], "2027-01-04", "{p}");
    assert_eq!(p["ready"], true, "warnings do not block");

    let (_, p) = send(
        &w.h,
        PREVIEW,
        &w.lena,
        json!({
            "company": { "id": w.kestrel.as_uuid() },
            "name": "Holiday",
            "delivery_date": "2027-01-26",
            "milestones": [
                { "name": "Modelling", "kind": "internal", "start": "2026-12-02", "end": "2026-12-10",
                  "people": [w.dev.as_uuid()] },
                { "name": "Lighting", "kind": "internal", "start": "2027-01-04", "end": "2027-01-22",
                  "people": [w.fay.as_uuid(), w.riya.as_uuid()] },
                { "name": "Old", "kind": "internal", "start": "2026-11-20", "end": "2026-11-19" },
                { "name": "Final delivery", "kind": "delivery" }
            ]
        }),
    )
    .await;
    assert_eq!(p["ready"], false, "{p}");
    assert!(codes(&p, "issues").contains(&"delivery_not_working_day".to_string()));
    let working: Vec<&Value> = p["suggestions"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|s| s["code"] == "working_delivery")
        .collect();
    assert_eq!(working[0]["date"], "2027-01-25");
    let busy = issue(&p, "person_busy");
    assert_eq!(
        (busy["user_id"].as_str(), busy["days"].as_u64()),
        (Some(w.dev.as_uuid().to_string().as_str()), Some(7))
    );
    assert_eq!(issue(&p, "access_ends_first")["date"], "2027-01-15");
    let invalid = issue(&p, "invalid_assignee");
    assert_eq!(invalid["field"], "milestones[1].people[1]");
    assert_eq!(invalid["blocking"], true);
    assert_eq!(issue(&p, "bad_dates")["field"], "milestones[2].end");
    assert_eq!(issue(&p, "starts_in_past")["field"], "milestones[2].start");
    // The person's dates are kept; the delivery row is worked out.
    assert_eq!(p["plan"][0]["start"], "2026-12-02");
    assert_eq!(p["plan"][0]["dates_worked_out"], false);
    assert_eq!(p["plan"][3]["end"], "2027-01-26");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn people_go_on_the_templates_rows_and_the_delivery_is_one_date(pool: PgPool) {
    let w = world(pool).await;
    // People on the usual template's rows by their place: the template stays assumed.
    let (_, p) = send(
        &w.h,
        PREVIEW,
        &w.lena,
        json!({
            "company": { "id": w.kestrel.as_uuid() }, "name": "Rows", "delivery_date": "2027-02-26",
            "assignments": [{ "row": 2, "people": [w.asha.as_uuid()] }, { "row": 9, "people": [] }]
        }),
    )
    .await;
    assert!(
        p["assumed"]
            .as_array()
            .unwrap()
            .contains(&json!("template")),
        "{p}"
    );
    assert_eq!(p["plan"][2]["name"], "Lighting");
    assert_eq!(p["plan"][2]["people"][0]["name"], "Asha Rao");
    assert_eq!(issue(&p, "unknown_row")["field"], "assignments[1].row");

    // A delivery milestone on another day than the delivery date; dates out of every range are
    // refused and not worked over.
    let (status, p) = send(
        &w.h,
        PREVIEW,
        &w.lena,
        json!({
            "company": { "id": w.kestrel.as_uuid() }, "name": "Two dates", "delivery_date": "2027-02-26",
            "milestones": [
                { "name": "Forever", "kind": "internal", "start": "0001-01-01", "end": "9999-12-31",
                  "people": [w.dev.as_uuid()] },
                { "name": "Final delivery", "kind": "delivery", "start": "2027-02-01", "end": "2027-02-01" }
            ]
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{p}");
    assert_eq!(issue(&p, "delivery_mismatch")["field"], "milestones[1].end");
    let invalid: Vec<&str> = p["issues"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|i| i["code"] == "invalid_date")
        .map(|i| i["field"].as_str().unwrap())
        .collect();
    assert_eq!(invalid, ["milestones[0].start", "milestones[0].end"]);
    assert_eq!(p["ready"], false);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_company_name_matches_the_clients_and_prospects_the_person_sees(pool: PgPool) {
    let w = world(pool).await;
    let draft = |company: &str| json!({ "company": { "name": company }, "name": "X", "delivery_date": "2027-02-26" });
    // A client, any letter case: that one, no new company.
    let (_, p) = send(&w.h, PREVIEW, &w.lena, draft("KESTREL FOODS")).await;
    assert_eq!(p["company"]["id"], json!(w.kestrel.as_uuid()));
    assert_eq!(issue(&p, "company_exists")["blocking"], false);
    // Looks like it: a warning and the existing one suggested.
    let (_, p) = send(&w.h, PREVIEW, &w.lena, draft("Kestrel Foods Pvt. Ltd.")).await;
    assert_eq!(p["company"]["status"], "new");
    assert_eq!(
        issue(&p, "company_similar")["company_id"],
        json!(w.kestrel.as_uuid())
    );
    assert!(codes(&p, "suggestions").contains(&"use_company".to_string()));
    // A prospect, for someone who sees sales' companies: it becomes a client.
    let (_, p) = send(&w.h, PREVIEW, &w.omar, draft("Bluefin Apparel")).await;
    assert_eq!(p["company"]["status"], "prospect");
    assert_eq!(p["company"]["id"], json!(w.bluefin));
    assert!(codes(&p, "issues").contains(&"company_prospect".to_string()));
    // A Lead does not see sales' prospects: nothing of it reaches them, by name or by id.
    let (_, p) = send(&w.h, PREVIEW, &w.lena, draft("Bluefin Apparel")).await;
    assert_eq!(p["company"]["status"], "new", "{p}");
    assert!(p["company"].get("id").is_none());
    assert!(!p.to_string().contains(&w.bluefin.to_string()));
    let (_, p) = send(
        &w.h,
        PREVIEW,
        &w.lena,
        json!({ "company": { "id": w.bluefin }, "name": "X", "delivery_date": "2027-02-26" }),
    )
    .await;
    assert_eq!(issue(&p, "unknown_company")["field"], "company.id");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn create_writes_the_whole_draft_at_once(pool: PgPool) {
    let w = world(pool).await;
    let omar_id: uuid::Uuid =
        sqlx::query_scalar("select id from app.users where display_name = 'Omar Sheikh'")
            .fetch_one(&w.h.studio.admin)
            .await
            .unwrap();
    let draft = json!({
        "company": { "id": w.bluefin },
        "name": "Bluefin launch film",
        "delivery_date": "2027-02-26",
        "template_id": w.product_film,
        "milestones": [
            { "name": "Modelling", "kind": "internal", "length_days": 8, "people": [w.asha.as_uuid()] },
            { "name": "Layout review", "kind": "review", "length_days": 4 },
            { "name": "Lighting", "kind": "internal", "length_days": 8, "people": [w.dev.as_uuid(), w.asha.as_uuid()] },
            { "name": "Final delivery", "kind": "delivery", "start": "2027-02-26", "end": "2027-02-26" }
        ],
        "client_people": [
            { "name": "Mira Das", "contact": "mira@bluefin.example" },
            { "name": "Tom Roy", "contact": "+91 98765 43210" }
        ],
        "round_limit": 2,
        "share_by": "lead",
        "qc_required": true,
        "brief_note": "Launch film for the spring range."
    });
    let (_, preview) = send(&w.h, PREVIEW, &w.omar, draft.clone()).await;
    assert_eq!(preview["ready"], true, "{preview}");
    let (status, made) = send(&w.h, CREATE, &w.omar, draft).await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    assert_eq!(made["milestones"], 4);
    assert_eq!(made["invitations"], 2);
    assert_eq!(made["client_notified"], false);
    assert_eq!(made["company_id"], json!(w.bluefin));
    let id = made["id"].as_str().unwrap().to_string();

    // The project as the previewed draft said.
    let (status, p) = {
        let res =
            w.h.call(
                Method::GET,
                &format!("/api/projects/{id}"),
                Some(&w.omar),
                None,
            )
            .await;
        (res.status(), body_json(res).await)
    };
    assert_eq!(status, StatusCode::OK);
    assert_eq!(p["round_limit"], 2);
    assert_eq!(p["share_by"], "lead");
    assert_eq!(p["qc_required"], true);
    assert_eq!(p["brief_note"], "Launch film for the spring range.");
    assert_eq!(p["plan_status"], "draft");
    let res =
        w.h.call(
            Method::GET,
            &format!("/api/projects/{id}/milestones"),
            Some(&w.omar),
            None,
        )
        .await;
    let ms = body_json(res).await;
    for (i, m) in ms.as_array().unwrap().iter().enumerate() {
        assert_eq!(m["name"], preview["plan"][i]["name"]);
        assert_eq!(m["planned_start"], preview["plan"][i]["start"]);
        assert_eq!(m["planned_end"], preview["plan"][i]["end"]);
    }
    let lighting: Vec<&str> = ms[2]["assignees"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["name"].as_str().unwrap())
        .collect();
    assert_eq!(lighting, ["Asha Rao", "Dev Mehta"]);
    // The prospect became a client; nothing went to the client.
    let client: bool =
        sqlx::query_scalar("select client_since is not null from app.companies where id = $1")
            .bind(w.bluefin)
            .fetch_one(&w.h.studio.admin)
            .await
            .unwrap();
    assert!(client);
    assert_eq!(
        count(
            &w,
            "select count(*) from app.invitations where project_id is not null"
        )
        .await,
        2
    );
    assert!(w.h.email.sent().is_empty());
    // The same audit entries as today's routes, once.
    let actions: Vec<(String, Value)> = sqlx::query_as(
        "select action, data from app.audit_events where actor_user_id = $1 order by id",
    )
    .bind(omar_id)
    .fetch_all(&w.h.studio.admin)
    .await
    .unwrap();
    let names: Vec<&str> = actions.iter().map(|(a, _)| a.as_str()).collect();
    assert_eq!(names.iter().filter(|a| **a == "project.created").count(), 1);
    assert_eq!(
        names
            .iter()
            .filter(|a| **a == "company.became_client")
            .count(),
        1
    );
    assert_eq!(
        names
            .iter()
            .filter(|a| **a == "project.sharing_changed")
            .count(),
        1
    );
    assert_eq!(
        names.iter().filter(|a| **a == "milestone.assigned").count(),
        3,
        "{names:?}"
    );
    let created = &actions
        .iter()
        .find(|(a, _)| a == "project.created")
        .unwrap()
        .1;
    assert_eq!(created["source"], "draft");
    assert_eq!(created["template"], json!(w.product_film));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn create_refuses_a_draft_with_blocking_issues_naming_each_field(pool: PgPool) {
    let w = world(pool).await;
    let before = totals(&w).await;
    let (status, e) = send(
        &w.h,
        CREATE,
        &w.lena,
        json!({
            "company": { "name": "Marigold Spices" },
            "milestones": [{ "name": "Modelling", "kind": "internal", "people": [w.riya.as_uuid()] }],
            "client_people": [{ "name": "Mira", "contact": "not an address" }]
        }),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{e}");
    assert_eq!(e["error"], "draft_invalid");
    let fields: Vec<(&str, &str)> = e["issues"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| (i["code"].as_str().unwrap(), i["field"].as_str().unwrap()))
        .collect();
    for want in [
        ("required", "name"),
        ("required", "delivery_date"),
        ("invalid_assignee", "milestones[0].people[0]"),
        ("invalid_identifier", "client_people[0].contact"),
    ] {
        assert!(fields.contains(&want), "{want:?} not in {fields:?}");
    }
    assert!(
        e["issues"]
            .as_array()
            .unwrap()
            .iter()
            .all(|i| i["blocking"] == true)
    );
    assert_eq!(totals(&w).await, before, "nothing was written");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_refusal_at_the_last_step_rolls_the_whole_draft_back(pool: PgPool) {
    let w = world(pool).await;
    let before = totals(&w).await;
    // Everything checks out in the preview; the second client person is a studio person (Fay's
    // address), which only the invitation itself finds, after the company, the project, its plan
    // and its people were written.
    let draft = json!({
        "company": { "name": "Marigold Spices", "country": "IN" },
        "name": "Marigold festive film",
        "delivery_date": "2027-02-19",
        "milestones": [
            { "name": "Modelling", "kind": "internal", "people": [w.asha.as_uuid()] },
            { "name": "Final delivery", "kind": "delivery" }
        ],
        "client_people": [
            { "name": "Mira Das", "contact": "mira@marigold.example" },
            { "name": "Fay", "contact": "fay@freelance.example" }
        ],
        "share_by": "lead"
    });
    let (_, p) = send(&w.h, PREVIEW, &w.lena, draft.clone()).await;
    assert_eq!(p["ready"], true, "{p}");
    let (status, e) = send(&w.h, CREATE, &w.lena, draft).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{e}");
    assert_eq!(e["issues"][0]["code"], "is_staff");
    assert_eq!(e["issues"][0]["field"], "client_people[1]");
    // Nothing of it is left: no company, project, milestone, assignment, invitation or audit entry
    // (the invitation attempts are counted apart, as on the invitation route).
    assert_eq!(totals(&w).await, before);
    assert_eq!(
        count(
            &w,
            "select count(*) from app.companies where name = 'Marigold Spices'"
        )
        .await,
        0
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn each_part_of_the_draft_needs_its_own_right(pool: PgPool) {
    let w = world(pool).await;
    // A role that may create projects and nothing more.
    let bare =
        w.h.studio
            .role(
                Side::Studio,
                "Producer (bare)",
                Some(ProjectScope::All),
                &[Cap::ProjectView, Cap::ProjectCreate],
            )
            .await
            .unwrap();
    let pia =
        w.h.studio
            .staff("Pia", "pia@xperie.nz", bare)
            .await
            .unwrap();
    let pia_s = w.h.session_for(pia).await;
    let draft = json!({
        "company": { "id": w.kestrel.as_uuid() },
        "name": "Bare",
        "delivery_date": "2027-02-26",
        "milestones": [{ "name": "Modelling", "kind": "internal", "people": [w.asha.as_uuid()] }],
        "client_people": [{ "name": "Mira", "contact": "mira@kestrel.example" }],
        "qc_required": true
    });
    let (status, p) = send(&w.h, PREVIEW, &pia_s, draft.clone()).await;
    assert_eq!(status, StatusCode::OK, "{p}");
    let refused: Vec<&str> = p["issues"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|i| i["code"] == "not_allowed")
        .map(|i| i["field"].as_str().unwrap())
        .collect();
    assert_eq!(
        refused,
        [
            "qc_required",
            "milestones",
            "milestones[0].people",
            "client_people"
        ]
    );
    // Not theirs to choose: the people they named are neither looked up nor shown.
    assert_eq!(p["plan"][0]["people"], json!([]));
    assert!(!codes(&p, "issues").contains(&"invalid_assignee".to_string()));
    let (status, _) = send(&w.h, CREATE, &pia_s, draft).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    // Without project.create: neither route exists for them, nor for a client.
    let limited =
        w.h.studio
            .staff("Lim", "lim@xperie.nz", w.h.roles.artist)
            .await
            .unwrap();
    let lim_s = w.h.session_for(limited).await;
    let riya_s = w.h.session_for(w.riya).await;
    for s in [&lim_s, &riya_s] {
        for uri in [PREVIEW, CREATE] {
            let (status, _) = send(&w.h, uri, s, json!({})).await;
            assert_eq!(status, StatusCode::NOT_FOUND, "{uri}");
        }
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_artist_runs_the_project_they_draft(pool: PgPool) {
    let w = world(pool).await;
    let draft = json!({
        "company": { "id": w.kestrel.as_uuid() },
        "name": "Ari turntable",
        "delivery_date": "2027-01-22",
        "template_id": null,
        "milestones": [
            { "name": "Modelling", "kind": "internal", "people": [w.asha.as_uuid()] },
            { "name": "Final delivery", "kind": "delivery" }
        ]
    });
    let (_, p) = send(&w.h, PREVIEW, &w.ari, draft.clone()).await;
    assert_eq!(p["ready"], true, "{p}");
    assert!(
        p["assumed"]
            .as_array()
            .unwrap()
            .contains(&json!("creator_on_milestones"))
    );
    let modelling: Vec<&str> = p["plan"][0]["people"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x["name"].as_str().unwrap())
        .collect();
    assert_eq!(modelling, ["Asha Rao", "Ari Menon"]);
    let (status, made) = send(&w.h, CREATE, &w.ari, draft).await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    let id = made["id"].as_str().unwrap();
    // They are on it and on every milestone; Asha is on Modelling.
    let res =
        w.h.call(
            Method::GET,
            &format!("/api/projects/{id}/milestones"),
            Some(&w.ari),
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::OK);
    let ms = body_json(res).await;
    for m in ms.as_array().unwrap() {
        let people: Vec<&str> = m["assignees"]
            .as_array()
            .unwrap()
            .iter()
            .map(|a| a["name"].as_str().unwrap())
            .collect();
        assert!(people.contains(&"Ari Menon"), "{m}");
    }
    let _ = w.ari_id;
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn another_studios_person_is_never_reached(pool: PgPool) {
    let w = world(pool).await;
    let other = w.h.db.studio("Other studio").await.unwrap();
    let mut conn = w.h.db.admin.acquire().await.unwrap();
    let roles = db::roles::seed_builtin_roles(&mut conn, other.id)
        .await
        .unwrap();
    drop(conn);
    let zoe = other
        .staff("Zoe Other", "zoe@other.example", roles.lead)
        .await
        .unwrap();
    let (_, p) = send(
        &w.h,
        PREVIEW,
        &w.lena,
        json!({
            "company": { "id": w.kestrel.as_uuid() }, "name": "X", "delivery_date": "2027-02-26",
            "milestones": [{ "name": "Lighting", "kind": "internal", "people": [zoe.as_uuid()] }]
        }),
    )
    .await;
    assert_eq!(
        issue(&p, "invalid_assignee")["user_id"],
        json!(zoe.as_uuid())
    );
    assert!(!p.to_string().contains("Zoe"));
}
