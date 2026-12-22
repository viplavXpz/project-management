//! The stacked world for the UI redesign's browser tests (Task V1; cargo feature
//! `test-endpoints` only, never in a release build, and only for a local origin like every
//! destructive test endpoint).
//!
//! `POST /api/test/ux-world` wipes the database and builds, in one call, every person and row the
//! shell, walk and dialog specs read, by running the existing fixtures in this order:
//!
//! 1. `POST /api/test/seed`: Admin Asha, Lead Artist Lena, Arjun ("Artist (limited)"), Kestrel
//!    Films with the client Riya, KES-1 Alpha and KES-2 Beta.
//! 2. `POST /api/test/schedule-fixture {size: "small"}`: Meera, Ravi and Kavya (a Freelancer
//!    with assigned work), SCH-A/B/C. Its Ravi (`ravi@xperie.nz`, "Artist (limited)") would
//!    take the sales rep's address, so he becomes "Ravi Kumar", `ravi.kumar@xperie.nz`.
//! 3. `POST /api/test/my-work-fixture {fixes: true}`: Meera's My work in every group, and a
//!    shared review version with a client fix.
//! 4. `POST /api/test/client-home-fixture {size: "small"}`: Riya's own projects CH-1 to CH-5,
//!    among them a date change waiting for her answer.
//! 5. `POST /api/test/review-fixture {kind: "image", state: "sent"}`: a review room whose
//!    client sent comments.
//! 6. `POST /api/dev/sales/fixture`: the sales lead Lata, the reps Ravi Rep and Rina Rep, two
//!    lists, six companies and twenty people.
//!
//! Then what no fixture has: a staff Artist (built-in Artist role) on SCH-A, an Admin who takes
//! leads (Nisha, owning the company Tidal Watches and its people), two calls rep A made today,
//! two WhatsApp threads waiting for rep A, two parked leads, and a finished import.
//!
//! Answers each person (`id`, `email`, `name`, `role`), one detail page of each kind, the sales
//! rows the counts are made of, and every fixture's own answer under `fixtures`.

use axum::body::Bytes;
use axum::{Json, Router, extract::State, routing::post};
use chrono::Duration;
use db::sales::chat::inbound::{InboundMessage, sales_inbound};
use db::sales::testing as fx;
use db::testing::StudioFixture;
use domain::ids::{RoleId, StudioId, UserId};
use domain::planning::today_ist;
use domain::sales::ids::SalesPersonId;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::test_support::owner_pool;
use crate::{AppState, error::ApiError};

pub const UX_WORLD_PATH: &str = "/api/test/ux-world";

pub fn router() -> Router<AppState> {
    Router::new().route(UX_WORLD_PATH, post(ux_world))
}

fn uuid_at(v: &Value, pointer: &str) -> Result<Uuid, ApiError> {
    v.pointer(pointer)
        .and_then(Value::as_str)
        .and_then(|s| s.parse().ok())
        .ok_or(ApiError::Internal(
            "ux-world: a fixture's answer lacks an id",
        ))
}

fn person(id: impl serde::Serialize, email: &str, name: &str, role: &str) -> Value {
    json!({ "id": id, "email": email, "name": name, "role": role })
}

async fn ux_world(State(state): State<AppState>) -> Result<Json<Value>, ApiError> {
    let at = || State(state.clone());
    // Quiet for the whole world, not only its wipe: a sales job that started between two
    // fixtures (the morning top-up giving companies to the new reps) deadlocked with them.
    let _quiet = crate::test_support::quiet().await?;
    let Json(seed) = crate::test_support::seed_while_quiet(&state).await?;
    let Json(mut schedule) = crate::test_support_schedule::small(&state, false).await?;

    let admin = owner_pool(&state, 2).await?;
    let studio: Uuid =
        sqlx::query_scalar("select id from app.studios order by created_at desc, id desc limit 1")
            .fetch_one(&admin)
            .await?;
    // The schedule's Ravi gives up the address the sales rep signs in with.
    sqlx::query(
        "update app.users set email = 'ravi.kumar@xperie.nz', display_name = 'Ravi Kumar' \
         where studio_id = $1 and email = 'ravi@xperie.nz'",
    )
    .bind(studio)
    .execute(&admin)
    .await?;
    schedule["people"]["ravi"]["email"] = json!("ravi.kumar@xperie.nz");
    schedule["people"]["ravi"]["name"] = json!("Ravi Kumar");

    let Json(my_work) =
        crate::test_support_my_work::my_work_fixture(at(), Some(Json(json!({ "fixes": true }))))
            .await?;
    let client_body = serde_json::from_value(json!({ "size": "small" }))
        .map_err(|_| ApiError::Internal("ux-world: client-home body"))?;
    let Json(client_home) =
        crate::test_support_client_home::client_home_fixture(at(), Json(client_body)).await?;
    let review_body = serde_json::from_value(json!({ "kind": "image", "state": "sent" }))
        .map_err(|_| ApiError::Internal("ux-world: review body"))?;
    let Json(review) = crate::review_fixture::review_fixture(at(), Json(review_body)).await?;
    let Json(sales) = crate::test_support_sales::fixture(at(), Bytes::new()).await?;

    let s = StudioFixture {
        admin: admin.clone(),
        id: StudioId(studio),
    };
    let role = async |key: &str| -> Result<RoleId, ApiError> {
        let id: Uuid = sqlx::query_scalar(
            "select id from app.roles where studio_id = $1 and builtin_key = $2",
        )
        .bind(studio)
        .bind(key)
        .fetch_one(&admin)
        .await?;
        Ok(RoleId(id))
    };
    let now = state.clock.now();
    let today = today_ist(now);

    // A staff Artist (the built-in Artist role) on SCH-A, with its Modelling to do.
    let artist_role = role("artist").await?;
    let sameer = s.staff("Sameer", "sameer@xperie.nz", artist_role).await?;
    let sch_a = uuid_at(&schedule, "/projects/a")?;
    s.assign(domain::ids::ProjectId(sch_a), sameer).await?;
    sqlx::query(
        "insert into app.milestone_assignees (milestone_id, user_id, studio_id, project_id) \
         values ($1, $2, $3, $4)",
    )
    .bind(uuid_at(&schedule, "/milestones/a_modelling")?)
    .bind(sameer.as_uuid())
    .bind(studio)
    .bind(sch_a)
    .execute(&admin)
    .await?;

    // An Admin who takes leads, with a company of her own.
    let nisha = s
        .staff("Nisha", "nisha@xperie.nz", role("admin").await?)
        .await?;
    sqlx::query(
        "insert into app.sales_takes_leads (user_id, studio_id, created_at) values ($1, $2, $3)",
    )
    .bind(nisha.as_uuid())
    .bind(studio)
    .bind(now)
    .execute(&admin)
    .await?;
    let companies = sales["companies"].as_array().cloned().unwrap_or_default();
    let tidal = companies
        .iter()
        .find(|c| c["name"] == "Tidal Watches")
        .ok_or(ApiError::Internal("ux-world: no Tidal Watches"))?;
    let tidal_id = uuid_at(tidal, "/id")?;
    sqlx::query("update app.company_sales set added_by = $2 where company_id = $1")
        .bind(tidal_id)
        .bind(nisha.as_uuid())
        .execute(&admin)
        .await?;
    sqlx::query("update app.sales_people set owner_id = $2 where company_id = $1")
        .bind(tidal_id)
        .bind(nisha.as_uuid())
        .execute(&admin)
        .await?;

    // Rep A's people (the first eight of the fixture): two called today, two waiting in the
    // Inbox, one parked; and one of rep B's parked.
    let rep_a = uuid_at(&sales, "/rep_a/id")?;
    let lead = uuid_at(&sales, "/lead/id")?;
    let people = sales["people"].as_array().cloned().unwrap_or_default();
    let of_rep_a: Vec<&Value> = people
        .iter()
        .filter(|p| p["owner_id"].as_str() == Some(&rep_a.to_string()))
        .collect();
    let rep_b = sales["rep_b"]["id"]
        .as_str()
        .unwrap_or_default()
        .to_string();
    let of_rep_b: Vec<&Value> = people
        .iter()
        .filter(|p| p["owner_id"].as_str() == Some(rep_b.as_str()))
        .collect();
    if of_rep_a.len() < 8 || of_rep_b.is_empty() {
        return Err(ApiError::Internal("ux-world: the sales fixture changed"));
    }
    let brief = |p: &Value| json!({ "id": p["id"], "name": p["name"], "phone": p["phone"] });

    let mut c = admin.acquire().await?;
    let called: Vec<Value> = of_rep_a[0..2].iter().map(|p| brief(p)).collect();
    for p in &of_rep_a[0..2] {
        fx::call(
            &mut c,
            SalesPersonId(uuid_at(p, "/id")?),
            UserId(rep_a),
            "no_answer",
            now - Duration::minutes(1),
        )
        .await?;
    }
    // Their outcomes are saved, as a rep does after each call: a call left without one holds the
    // rep on that person's page (the browser opens its wrap-up), and the walk could not leave it.
    sqlx::query(
        "update app.sales_calls set wrapped_up_at = $2 where rep_id = $1 and wrapped_up_at is null",
    )
    .bind(rep_a)
    .bind(now)
    .execute(&mut *c)
    .await?;
    drop(c);

    let waiting: Vec<Value> = of_rep_a[2..4].iter().map(|p| brief(p)).collect();
    for (n, (p, text)) in of_rep_a[2..4]
        .iter()
        .zip([
            "Hello, can you send me the price list?",
            "Is Thursday good for a call?",
        ])
        .enumerate()
    {
        let msg = InboundMessage {
            wa_message_id: format!("wamid.ux-world.{n}.{}", Uuid::now_v7().simple()),
            from_e164: p["phone"].as_str().unwrap_or_default().to_string(),
            kind: "text".to_string(),
            text: text.to_string(),
            media_id: None,
            mime_type: None,
            file_name: None,
            sent_at: None,
        };
        let sid = StudioId(studio);
        db::sales::with_system(&state.db, sid, async |c| {
            sales_inbound(c, sid, &msg, false, now).await
        })
        .await?;
    }

    let parked: Vec<Value> = [of_rep_a[7], of_rep_b[of_rep_b.len() - 1]]
        .iter()
        .map(|p| brief(p))
        .collect();
    for p in &parked {
        sqlx::query("update app.sales_people set parked_at = $2, tries = 4 where id = $1")
            .bind(uuid_at(p, "/id")?)
            .bind(now - Duration::days(1))
            .execute(&admin)
            .await?;
    }

    // A finished import of the hot list, started by the sales lead.
    let import: Uuid = sqlx::query_scalar(
        "insert into app.sales_import_jobs (studio_id, source, list_id, list_name, file_name, \
           headers, state, started_by, created_at, started_at, finished_at) \
         values ($1, 'sheet', $2, 'Hot list', 'trade-fair-leads.csv', '[\"Name\", \"Phone\"]', \
           'done', $3, $4, $4, $4) returning id",
    )
    .bind(studio)
    .bind(uuid_at(&sales, "/lists/hot")?)
    .bind(lead)
    .bind(now - Duration::hours(2))
    .fetch_one(&admin)
    .await?;

    let email = |v: &Value, p: &str| {
        v.pointer(p)
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    };
    let people_json = json!({
        "admin": person(&seed["admin_user_id"], &email(&seed, "/admin_email"), "Asha", "Admin"),
        "admin_takes_leads": person(nisha, "nisha@xperie.nz", "Nisha", "Admin"),
        "lead_artist": person(&seed["lead_user_id"], &email(&seed, "/lead_email"), "Lena", "Lead Artist"),
        "artist": person(sameer, "sameer@xperie.nz", "Sameer", "Artist"),
        "limited_artist": person(&seed["artist_user_id"], &email(&seed, "/artist_email"), "Arjun", "Artist (limited)"),
        "freelancer": person(&schedule["people"]["kavya"]["id"], &email(&schedule, "/people/kavya/email"), "Kavya", "Freelancer"),
        "meera": person(&schedule["people"]["meera"]["id"], &email(&schedule, "/people/meera/email"), "Meera", "Artist (limited)"),
        "client": person(&seed["client_user_id"], &email(&seed, "/client_email"), "Riya", "Client lead"),
        "sales_lead": person(lead, &email(&sales, "/lead/email"), "Lata Lead", "Sales manager"),
        "rep": person(rep_a, &email(&sales, "/rep_a/email"), "Ravi Rep", "Sales rep"),
        "rep_b": person(&sales["rep_b"]["id"], &email(&sales, "/rep_b/email"), "Rina Rep", "Sales rep"),
    });
    let detail = json!({
        "project": sch_a,
        "review_room": { "project_id": review["project_id"], "version_id": review["version_id"] },
        "client_project": client_home["projects"]["alpha"],
        "client_review_room": {
            "project_id": client_home["projects"]["alpha"],
            "version_id": client_home["alpha"]["version"],
        },
        "client_date_answer": {
            "project_id": client_home["projects"]["alpha"],
            "change_id": client_home["alpha"]["change"],
        },
        "sales_person": of_rep_a[4]["id"],
        "sales_company": tidal["id"],
        "sales_import": import,
        "role": artist_role,
        "studio_person": schedule["people"]["meera"]["id"],
    });
    Ok(Json(json!({
        "today": today,
        "people": people_json,
        "detail": detail,
        "sales": {
            "called_today": called,
            "inbox_waiting": waiting,
            "parked": parked,
            "takes_leads_company": tidal_id,
        },
        "fixtures": {
            "seed": seed,
            "schedule": schedule,
            "my_work": my_work,
            "client_home": client_home,
            "review": review,
            "sales": sales,
        },
    })))
}
