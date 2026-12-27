//! Delays and pauses through the API (0126-0128; owner decision, 18 Dec 2026): the studio reads
//! the suggestions and pauses, the client never reads a suggestion but sees "On hold"; the rounds
//! mode is fixed once a round exists.

use axum::http::{Method, StatusCode};
use chrono::{DateTime, NaiveDate, TimeZone, Utc};
use db::testing::MemberStatus;
use db::testing::{NewFile, NewVersion};
use domain::ids::{ProjectId, UserId};
use domain::planning::MilestoneKind;
use serde_json::{Value, json};
use sqlx::PgPool;

use crate::common::*;

struct W {
    h: Harness,
    p: ProjectId,
    lead: String,
    client: String,
    lena: UserId,
    riya: UserId,
}

fn d(m: u32, day: u32) -> NaiveDate {
    let y = if m == 12 { 2026 } else { 2027 };
    NaiveDate::from_ymd_opt(y, m, day).unwrap()
}

async fn world(pool: PgPool) -> W {
    let h = harness(pool).await;
    let lead = h
        .studio
        .staff("Lena Lead", "lena@xperie.nz", h.roles.lead)
        .await
        .unwrap();
    let company = h.studio.client_company("Brightleaf").await.unwrap();
    let riya = h
        .studio
        .client(company, "Riya", "riya@brightleaf.com")
        .await
        .unwrap();
    let p = h
        .studio
        .project(company, "BRI-1", "Lumen film")
        .await
        .unwrap();
    h.studio.assign(p, lead).await.unwrap();
    h.studio
        .member(p, riya, Some(h.roles.client_lead), MemberStatus::Active)
        .await
        .unwrap();
    h.studio
        .milestone(
            p,
            1,
            "Look review",
            MilestoneKind::Review,
            d(12, 28),
            d(1, 4),
        )
        .await
        .unwrap();
    h.studio
        .milestone(
            p,
            2,
            "Delivery",
            MilestoneKind::Delivery,
            d(1, 18),
            d(1, 22),
        )
        .await
        .unwrap();
    sqlx::query(
        "update app.working_calendar set working_weekdays = '{1,2,3,4,5}' where studio_id = $1",
    )
    .bind(h.studio.id.as_uuid())
    .execute(&h.studio.admin)
    .await
    .unwrap();
    // Mon 11 Jan 2027, 14:30 IST.
    h.clock
        .set(Utc.with_ymd_and_hms(2027, 1, 11, 9, 0, 0).unwrap());
    let lena = lead;
    let lead = h.session_for(lena).await;
    let client = h.session_for(riya).await;
    W {
        h,
        p,
        lead,
        client,
        lena,
        riya,
    }
}

impl W {
    async fn call(
        &self,
        method: Method,
        path: &str,
        s: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let res = self
            .h
            .call(
                method,
                &format!("/api/projects/{}{path}", self.p),
                Some(s),
                body,
            )
            .await;
        let status = res.status();
        (status, body_json(res).await)
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn suggestions_are_the_studios_and_a_pause_reaches_the_client(pool: PgPool) {
    let w = world(pool).await;
    // A client never reads what the studio is told about delays.
    let (status, _) = w.call(Method::GET, "/delays", &w.client, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, v) = w.call(Method::GET, "/delays", &w.lead, None).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(
        (v["can_move"].as_bool(), v["can_pause"].as_bool()),
        (Some(true), Some(true))
    );
    assert!(v.get("paused").is_none(), "{v}");

    // Pause: the client reads "On hold" with the reason; a second pause is refused.
    let (status, v) = w
        .call(
            Method::POST,
            "/pause",
            &w.lead,
            Some(json!({ "reason": "Waiting for the new packaging artwork." })),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{v}");
    let (status, v) = w
        .call(Method::POST, "/pause", &w.lead, Some(json!({})))
        .await;
    assert_eq!(
        (status, v["error"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("already_paused"))
    );
    let (_, project) = w.call(Method::GET, "", &w.client, None).await;
    assert_eq!(project["on_hold"]["since"], "2027-01-11");
    assert_eq!(
        project["on_hold"]["reason"],
        "Waiting for the new packaging artwork."
    );
    // The client cannot pause or resume.
    let (status, _) = w
        .call(
            Method::POST,
            "/resume",
            &w.client,
            Some(json!({ "move_dates": false, "days": 0 })),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Mon 25 Jan: 10 working days on hold. The dialog's days are checked.
    w.h.clock
        .set(Utc.with_ymd_and_hms(2027, 1, 25, 9, 0, 0).unwrap());
    let (_, v) = w.call(Method::GET, "/delays", &w.lead, None).await;
    assert_eq!(v["resume"]["days"], 10, "{v}");
    let (status, v) = w
        .call(
            Method::POST,
            "/resume",
            &w.lead,
            Some(json!({ "move_dates": true, "days": 9 })),
        )
        .await;
    assert_eq!(
        (status, v["error"].as_str(), v["days"].as_i64()),
        (StatusCode::CONFLICT, Some("days_changed"), Some(10))
    );
    let (status, v) = w
        .call(
            Method::POST,
            "/resume",
            &w.lead,
            Some(json!({ "move_dates": true, "days": 10 })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(
        (v["days"].as_i64(), v["moved"].as_bool()),
        (Some(10), Some(true))
    );
    let (_, project) = w.call(Method::GET, "", &w.client, None).await;
    assert!(project.get("on_hold").is_none(), "{project}");
    // The history the client reads names the pause and the move.
    let (_, history) = w.call(Method::GET, "/history", &w.client, None).await;
    let kinds: Vec<&str> = history
        .as_array()
        .or_else(|| history["entries"].as_array())
        .map(|a| a.iter().filter_map(|e| e["kind"].as_str()).collect())
        .unwrap_or_default();
    assert!(
        kinds.contains(&"project_paused") && kinds.contains(&"project_resumed"),
        "{history}"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_rounds_mode_changes_until_a_round_exists(pool: PgPool) {
    let w = world(pool).await;
    let (status, v) = w
        .call(
            Method::PATCH,
            "",
            &w.lead,
            Some(json!({ "round_mode": "milestone", "round_limit": 2 })),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{v}");
    let (_, project) = w.call(Method::GET, "", &w.client, None).await;
    assert_eq!(
        (
            project["round_mode"].as_str(),
            project["round_limit"].as_i64()
        ),
        (Some("milestone"), Some(2))
    );
    let (status, v) = w
        .call(
            Method::PATCH,
            "",
            &w.lead,
            Some(json!({ "round_mode": "per_stage" })),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_brief_note_is_the_studios_to_read_and_the_editors_to_change(pool: PgPool) {
    let w = world(pool).await;
    // A freelancer on the project, who may look but not edit it.
    let fay =
        w.h.studio
            .freelancer(
                "Fay Freelance",
                "fay@example.com",
                w.h.roles.freelancer,
                NaiveDate::from_ymd_opt(2027, 3, 31).unwrap(),
            )
            .await
            .unwrap();
    w.h.studio.assign(w.p, fay).await.unwrap();
    let fay = w.h.session_for(fay).await;

    let (status, v) = w
        .call(
            Method::PATCH,
            "",
            &w.lead,
            Some(json!({ "brief_note": "  Warm, slow, no voice-over.  " })),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{v}");
    let (_, overview) = w.call(Method::GET, "/overview", &w.lead, None).await;
    assert_eq!(
        overview["project"]["brief_note"].as_str(),
        Some("Warm, slow, no voice-over.")
    );

    // No client answer carries it: the project, the plan or the page's own data.
    for path in ["", "/plan", "/milestones", "/history", "/overview"] {
        let (_, v) = w.call(Method::GET, path, &w.client, None).await;
        assert!(
            !v.to_string().contains("voice-over") && !v.to_string().contains("brief_note"),
            "{path}: {v}"
        );
    }
    let res =
        w.h.call(Method::GET, "/api/projects", Some(&w.client), None)
            .await;
    let list = body_json(res).await;
    assert!(!list.to_string().contains("voice-over"), "{list}");

    // Only someone who may edit the project changes it.
    for who in [&w.client, &fay] {
        let (status, _) = w
            .call(
                Method::PATCH,
                "",
                who,
                Some(json!({ "brief_note": "Changed" })),
            )
            .await;
        assert_ne!(status, StatusCode::NO_CONTENT);
    }
    let (_, overview) = w.call(Method::GET, "/overview", &w.lead, None).await;
    assert_eq!(
        overview["project"]["brief_note"].as_str(),
        Some("Warm, slow, no voice-over.")
    );

    // Too long is refused; an empty one clears it.
    let (status, _) = w
        .call(
            Method::PATCH,
            "",
            &w.lead,
            Some(json!({ "brief_note": "x".repeat(2001) })),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let (status, _) = w
        .call(
            Method::PATCH,
            "",
            &w.lead,
            Some(json!({ "brief_note": " " })),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, overview) = w.call(Method::GET, "/overview", &w.lead, None).await;
    assert!(
        overview["project"].get("brief_note").is_none(),
        "{overview}"
    );
}

/// While a project is on hold nothing about it reads late, wherever the studio looks.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn on_hold_nothing_is_late_anywhere(pool: PgPool) {
    let w = world(pool).await;
    // Lena works on the step that was due Mon 4 Jan; a version of it waits with the client.
    let (look, lena): (uuid::Uuid, uuid::Uuid) = sqlx::query_as(
        "select m.id, u.id from app.milestones m, app.users u \
         where m.name = 'Look review' and u.display_name = 'Lena Lead'",
    )
    .fetch_one(&w.h.studio.admin)
    .await
    .unwrap();
    sqlx::query(
        "insert into app.milestone_assignees (studio_id, project_id, milestone_id, user_id) \
         values ($1, $2, $3, $4)",
    )
    .bind(w.h.studio.id.as_uuid())
    .bind(w.p.as_uuid())
    .bind(look)
    .bind(lena)
    .execute(&w.h.studio.admin)
    .await
    .unwrap();
    let get = async |path: &str| {
        let res =
            w.h.call(Method::GET, path, Some(w.lead.as_str()), None)
                .await;
        assert_eq!(res.status(), StatusCode::OK, "{path}");
        body_json(res).await
    };
    let overview = format!("/api/projects/{}/overview", w.p);
    let group_of = |work: &Value| {
        work["groups"]
            .as_array()
            .unwrap()
            .iter()
            .find(|g| !g["items"].as_array().unwrap().is_empty())
            .map(|g| (g["group"].clone(), g["items"][0]["on_hold"].clone()))
            .unwrap()
    };
    // Late first, so that the hold is what changes it.
    assert_eq!(get(&overview).await["milestones"][0]["overdue_days"], 7);
    assert_eq!(group_of(&get("/api/me/work").await).0, "overdue");

    let version =
        w.h.studio
            .version(db::testing::NewVersion {
                shared_as: Some(1),
                ..db::testing::NewVersion::internal(
                    domain::ids::MilestoneId(look),
                    1,
                    domain::ids::UserId(lena),
                )
            })
            .await
            .unwrap();
    w.h.studio.set_feedback_due(version, d(1, 6)).await.unwrap();
    let review = get(&overview).await["milestones"][0]["review"].clone();
    assert_eq!(review["client_overdue_days"], 5, "{review}");

    let (status, v) = w
        .call(Method::POST, "/pause", &w.lead, Some(json!({})))
        .await;
    assert_eq!(status, StatusCode::CREATED, "{v}");
    let m = get(&overview).await["milestones"][0].clone();
    assert!(m.get("overdue_days").is_none(), "{m}");
    assert!(m["review"].get("client_overdue_days").is_none(), "{m}");
    assert!(m["review"].get("feedback_due_on").is_none(), "{m}");
    assert_eq!(
        group_of(&get("/api/me/work").await),
        (json!("later"), json!(true))
    );
    let home = get("/api/home/studio").await;
    assert_eq!(home["running"][0]["on_hold"], true);
    assert_eq!(home["running"][0]["health"], "on_track");
    for list in ["needs_you", "waiting"] {
        for row in home[list].as_array().unwrap() {
            assert!(row.get("overdue_days").is_none(), "{row}");
            assert!(row.get("urgency").is_none(), "{row}");
        }
    }
    let list = get("/api/projects").await;
    assert_eq!(list[0]["health"], "on_track");
    assert!(list[0].get("client_overdue_days").is_none(), "{list}");
}

/// `day` January 2027 at `h:m` IST.
fn ist(day: u32, h: u32, m: u32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2027, 1, day, h, m, 0).unwrap() - chrono::Duration::minutes(330)
}

/// Round 3 (4.4, tc #9; audit D15): the days worked out from a New York client's zone are the
/// same whoever reads them. At 09:20 IST on Tue 5 Jan an artist on the project sees Riya still on
/// her due day (Mon 4 Jan), not late. Her approval at 03:00 IST on Tue 5 Jan (Mon 4 Jan in New
/// York) reads "Mon 4 Jan" for the Lead, for Riya and for Kai, her colleague, alike.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_new_york_clients_days_are_the_same_for_every_reader(pool: PgPool) {
    let w = world(pool).await;
    let (h, s) = (&w.h, &w.h.studio);
    let arjun = s
        .staff("Arjun", "arjun@xperie.nz", h.roles.artist)
        .await
        .unwrap();
    s.assign(w.p, arjun).await.unwrap();
    let arjun_s = h.session_for(arjun).await;
    let company: uuid::Uuid =
        sqlx::query_scalar("select client_company_id from app.projects where id = $1")
            .bind(w.p.as_uuid())
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    let kai = s
        .client(
            domain::ids::ClientCompanyId(company),
            "Kai",
            "kai@brightleaf.com",
        )
        .await
        .unwrap();
    s.member(
        w.p,
        kai,
        Some(h.roles.client_reviewer),
        MemberStatus::Active,
    )
    .await
    .unwrap();
    let kai_s = h.session_for(kai).await;
    sqlx::query(
        "insert into app.notify_profiles (user_id, studio_id, time_zone, time_zone_source) \
         values ($1, $2, 'America/New_York', 'browser')",
    )
    .bind(w.riya.as_uuid())
    .bind(s.id.as_uuid())
    .execute(&h.db.admin)
    .await
    .unwrap();

    // Look review with the client: Version 1, feedback due Mon 4 Jan.
    let look: uuid::Uuid = sqlx::query_scalar(
        "select id from app.milestones where project_id = $1 and name = 'Look review'",
    )
    .bind(w.p.as_uuid())
    .fetch_one(&h.db.admin)
    .await
    .unwrap();
    let look = domain::ids::MilestoneId(look);
    let slot = s.slot(look, 1, "Hero shot", w.lena).await.unwrap();
    let file = s
        .file(NewFile::ready(w.p, "review", "look.mp4", w.lena))
        .await
        .unwrap();
    let version = s
        .version(NewVersion {
            shared_as: Some(1),
            items: &[(slot, file)],
            ..NewVersion::internal(look, 1, w.lena)
        })
        .await
        .unwrap();
    s.set_feedback_due(version, d(1, 4)).await.unwrap();

    // 09:20 IST on Tue 5 Jan: still Riya's due day.
    h.clock.set(ist(5, 9, 20));
    let res = h
        .call(Method::GET, "/api/home/studio", Some(&arjun_s), None)
        .await;
    assert_eq!(res.status(), StatusCode::OK);
    let home = body_json(res).await;
    let row = home["waiting"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["kind"] == "review" && r["project_id"] == json!(w.p))
        .cloned()
        .unwrap_or_else(|| panic!("{home}"));
    assert!(row["overdue_days"].is_null(), "{row}");
    assert_ne!(row["urgency"]["state"], "late", "{row}");

    // Riya approves at 03:00 IST on Tue 5 Jan: Mon 4 Jan, 16:30, in New York.
    sqlx::query(
        "insert into app.approvals (studio_id, project_id, milestone_id, version_id, slot_id, \
         file_id, approved_by, approved_at) \
         select v.studio_id, v.project_id, v.milestone_id, v.id, $2, $3, $4, $5 \
         from app.versions v where v.id = $1",
    )
    .bind(version)
    .bind(slot)
    .bind(file)
    .bind(w.riya.as_uuid())
    .bind(ist(5, 3, 0))
    .execute(&h.db.admin)
    .await
    .unwrap();
    for (who, session) in [("Lena", &w.lead), ("Riya", &w.client), ("Kai", &kai_s)] {
        let (status, v) = w.call(Method::GET, "/review", session, None).await;
        assert_eq!(status, StatusCode::OK, "{who}: {v}");
        let m = v["milestones"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["milestone_id"] == json!(look))
            .cloned()
            .unwrap_or_else(|| panic!("{who}: {v}"));
        assert_eq!(m["approved_on"], "2027-01-04", "{who}: {m}");
    }
}

/// B19 (owner, 27 Dec 2026): moving the client's agreed dates and asking the client for new ones
/// are the project's Lead's; keeping the dates (the studio absorbs the delay, nothing reaches the
/// client) is the team's. Omar, an artist on the project who neither created it nor is its
/// contact, reads the same suggestions as the Lead, may keep them (`milestone.edit`), and is
/// refused moving them or asking the client, as if the project were not there.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_team_keeps_the_dates_and_only_the_lead_moves_them(pool: PgPool) {
    let w = world(pool).await;
    let omar =
        w.h.studio
            .staff("Omar", "omar@xperie.nz", builtin_artist(&w.h).await)
            .await
            .unwrap();
    w.h.studio.assign(w.p, omar).await.unwrap();
    let omar_s = w.h.session_for(omar).await;
    // The client's feedback on Look, due Mon 4 Jan, arrived Wed 6 Jan; the plan was confirmed.
    let look: uuid::Uuid =
        sqlx::query_scalar("select id from app.milestones where project_id = $1 and position = 1")
            .bind(w.p.as_uuid())
            .fetch_one(&w.h.studio.admin)
            .await
            .unwrap();
    let version =
        w.h.studio
            .version(NewVersion::internal(
                domain::ids::MilestoneId(look),
                1,
                w.lena,
            ))
            .await
            .unwrap();
    sqlx::query(
        "insert into app.client_delay_flags (studio_id, project_id, milestone_id, expected_on, \
             arrived_on, note, source, created_at, version_id) \
         values ($1, $2, $3, $4, $5, '', 'auto', $5::date + time '08:00', $6)",
    )
    .bind(w.h.studio.id.as_uuid())
    .bind(w.p.as_uuid())
    .bind(look)
    .bind(d(1, 4))
    .bind(d(1, 6))
    .bind(version)
    .execute(&w.h.studio.admin)
    .await
    .unwrap();
    let mut tx = w.h.studio.admin.begin().await.unwrap();
    sqlx::query("select set_config('app.allow_agreed_change', 'on', true)")
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::query(
        "update app.milestones set agreed_date = planned_end \
         where project_id = $1 and kind <> 'internal'",
    )
    .bind(w.p.as_uuid())
    .execute(&mut *tx)
    .await
    .unwrap();
    sqlx::query("update app.projects set plan_status = 'confirmed' where id = $1")
        .bind(w.p.as_uuid())
        .execute(&mut *tx)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    w.h.clock
        .set(Utc.with_ymd_and_hms(2027, 1, 6, 9, 0, 0).unwrap());

    let (status, lead_view) = w.call(Method::GET, "/delays", &w.lead, None).await;
    assert_eq!(status, StatusCode::OK, "{lead_view}");
    assert_eq!(
        (
            lead_view["can_move"].as_bool(),
            lead_view["can_keep"].as_bool()
        ),
        (Some(true), Some(true))
    );
    let (status, omar_view) = w.call(Method::GET, "/delays", &omar_s, None).await;
    assert_eq!(status, StatusCode::OK, "{omar_view}");
    assert_eq!(
        (
            omar_view["can_move"].as_bool(),
            omar_view["can_keep"].as_bool(),
            omar_view["can_pause"].as_bool()
        ),
        (Some(false), Some(true), Some(false)),
        "{omar_view}"
    );
    // Not vacuous: the late answer is suggested to the Lead, and so to Omar.
    assert!(
        !lead_view["suggestions"].as_array().unwrap().is_empty(),
        "{lead_view}"
    );
    assert_eq!(
        omar_view["suggestions"], lead_view["suggestions"],
        "the team reads what the Lead reads"
    );

    // Home says the same (round 7, 5.2): the Lead moves the dates or keeps them, Omar keeps them.
    let home_actions = async |session: &str| -> Value {
        let res =
            w.h.call(Method::GET, "/api/home/studio", Some(session), None)
                .await;
        let home = body_json(res).await;
        home["needs_you"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| {
                i["kind"] == "client_late" && i["project_id"].as_str() == Some(&w.p.to_string())
            })
            .map_or(Value::Null, |i| i["actions"].clone())
    };
    assert_eq!(
        home_actions(&w.lead).await,
        json!(["move_dates", "settle_delay"])
    );
    assert_eq!(home_actions(&omar_s).await, json!(["settle_delay"]));

    // Moving the dates and asking the client are the Lead's.
    let refused = (StatusCode::NOT_FOUND, json!({ "error": "not_found" }));
    for (path, body) in [
        (
            "/delays/move",
            json!({ "cause": "client_late", "subject": version, "days": 2, "shown": [] }),
        ),
        (
            "/delays/ask",
            json!({ "subject": look, "expected_on": d(1, 8), "shown": [], "reason": "More time" }),
        ),
    ] {
        assert_eq!(
            w.call(Method::POST, path, &omar_s, Some(body)).await,
            refused,
            "{path}"
        );
    }

    // Keeping them is the team's.
    let late = lead_view["suggestions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["cause"] == "client_late")
        .cloned()
        .expect("the client's late answer is suggested");
    let keep = json!({ "cause": "client_late", "subject": late["subject"] });
    let (status, body) = w
        .call(Method::POST, "/delays/keep", &omar_s, Some(keep))
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
    let (_, after) = w.call(Method::GET, "/delays", &w.lead, None).await;
    assert!(
        after["suggestions"]
            .as_array()
            .unwrap()
            .iter()
            .all(|s| s["cause"] != "client_late"),
        "{after}"
    );
}
