//! Plan 6 S2: the project's client contact (`GET|PUT /api/projects/{id}/contact`) and "Also send
//! to the client" on the studio note (`PUT /api/projects/{id}/note`). Real `xp_app` login.
//!
//! Owner override (1 Dec 2026): no WhatsApp number anywhere. These tests therefore also check
//! that no response mentions one.

use crate::common::*;
use axum::http::{Method, StatusCode};
use db::testing::{MemberStatus, UserStatus};
use domain::capability::{Cap, studio_offerable_caps};
use domain::ids::{ProjectId, UserId};
use domain::principal::{ProjectScope, Side};
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

struct World {
    h: Harness,
    asha: UserId,
    lena: UserId,
    artist: UserId,
    freelancer: UserId,
    riya: UserId,
    asha_s: String,
    lena_s: String,
    artist_s: String,
    riya_s: String,
    project: ProjectId,
}

async fn world(pool: PgPool, notifications: bool) -> World {
    let h = harness_with(pool, |c| c.client_notifications = notifications).await;
    let asha = h.admin_user().await;
    let lena = h
        .studio
        .staff("Lena Lead", "lena@xperie.nz", h.roles.lead)
        .await
        .unwrap();
    let artist = h
        .studio
        .staff("Ari Artist", "ari@xperie.nz", h.roles.artist)
        .await
        .unwrap();
    let freelancer = h
        .studio
        .freelancer(
            "Fay Freelance",
            "fay@example.com",
            h.roles.lead,
            chrono::NaiveDate::from_ymd_opt(2027, 1, 31).unwrap(),
        )
        .await
        .unwrap();
    let company = h.studio.client_company("Kestrel").await.unwrap();
    let riya = h
        .studio
        .client(company, "Riya", "riya@kestrel.com")
        .await
        .unwrap();
    let project = h.studio.project(company, "KES-1", "Alpha").await.unwrap();
    h.studio
        .member(
            project,
            riya,
            Some(h.roles.client_lead),
            MemberStatus::Active,
        )
        .await
        .unwrap();
    h.studio.assign(project, artist).await.unwrap();
    let asha_s = h.session_for(asha).await;
    let lena_s = h.session_for(lena).await;
    let artist_s = h.session_for(artist).await;
    let riya_s = h.session_for(riya).await;
    World {
        h,
        asha,
        lena,
        artist,
        freelancer,
        riya,
        asha_s,
        lena_s,
        artist_s,
        riya_s,
        project,
    }
}

impl World {
    async fn call(
        &self,
        m: Method,
        uri: &str,
        who: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let res = self.h.call(m, uri, Some(who), body).await;
        let status = res.status();
        let bytes = http_body_util::BodyExt::collect(res.into_body())
            .await
            .unwrap()
            .to_bytes();
        let json = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        (status, json)
    }

    fn contact_uri(&self) -> String {
        format!("/api/projects/{}/contact", self.project)
    }

    fn note_uri(&self) -> String {
        format!("/api/projects/{}/note", self.project)
    }

    async fn put_contact(&self, who: &str, to: Option<Uuid>) -> (StatusCode, Value) {
        self.call(
            Method::PUT,
            &self.contact_uri(),
            who,
            Some(json!({ "user_id": to })),
        )
        .await
    }

    async fn put_note(&self, who: &str, body: &str, send: Option<bool>) -> (StatusCode, Value) {
        let mut b = json!({ "body": body });
        if let Some(s) = send {
            b["send_to_client"] = json!(s);
        }
        self.call(Method::PUT, &self.note_uri(), who, Some(b)).await
    }

    async fn audit(&self, action: &str) -> Vec<Value> {
        sqlx::query_scalar("select data from app.audit_events where action = $1 order by id")
            .bind(action)
            .fetch_all(&self.h.db.admin)
            .await
            .unwrap()
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn contact_must_be_eligible(pool: PgPool) {
    let w = world(pool, false).await;
    // Deactivated lead.
    let gone =
        w.h.studio
            .staff("Gus Gone", "gus@xperie.nz", w.h.roles.lead)
            .await
            .unwrap();
    w.h.studio
        .set_user_status(gone, UserStatus::Deactivated)
        .await
        .unwrap();
    for (label, who) in [
        ("artist", w.artist.as_uuid()),
        ("freelancer", w.freelancer.as_uuid()),
        ("client user", w.riya.as_uuid()),
        ("deactivated", gone.as_uuid()),
        ("unknown id", Uuid::now_v7()),
    ] {
        let (status, body) = w.put_contact(&w.asha_s, Some(who)).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{label}");
        assert_eq!(body["error"], "contact_not_eligible", "{label}: {body}");
    }
    let (status, _) = w.put_contact(&w.asha_s, Some(w.lena.as_uuid())).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, view) = w.call(Method::GET, &w.contact_uri(), &w.asha_s, None).await;
    assert_eq!(view["contact"]["name"], "Lena Lead");
    assert_eq!(view["contact"]["user_id"], w.lena.as_uuid().to_string());
    assert_eq!(view["contact"]["eligible"], true);
    assert!(
        !view.to_string().to_lowercase().contains("whatsapp"),
        "no WhatsApp anywhere: {view}"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn set_contact_needs_project_edit_and_is_audited(pool: PgPool) {
    let w = world(pool, false).await;
    // An artist may read it (project.view) but neither set it nor see the candidates.
    let (status, view) = w
        .call(Method::GET, &w.contact_uri(), &w.artist_s, None)
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(view["can_set"], false);
    assert!(view["candidates"].is_null());
    let (status, _) = w.put_contact(&w.artist_s, Some(w.lena.as_uuid())).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    // A client cannot either (and the studio's view is not theirs to read).
    let (status, _) = w.put_contact(&w.riya_s, Some(w.lena.as_uuid())).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = w.call(Method::GET, &w.contact_uri(), &w.riya_s, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = w.put_contact(&w.lena_s, Some(w.lena.as_uuid())).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = w.put_contact(&w.asha_s, None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let audit = w.audit("project.contact_set").await;
    assert_eq!(audit.len(), 2, "only successful changes are audited");
    assert_eq!(audit[0]["to"], w.lena.as_uuid().to_string());
    assert!(audit[0]["from"].is_null());
    assert_eq!(audit[1]["from"], w.lena.as_uuid().to_string());
    assert!(audit[1]["to"].is_null());
    // An unknown project is the uniform 404.
    let (status, _) = w
        .call(
            Method::PUT,
            &format!("/api/projects/{}/contact", Uuid::now_v7()),
            &w.asha_s,
            Some(json!({ "user_id": null })),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn studio_contact_view_hides_names_without_capability(pool: PgPool) {
    let w = world(pool, false).await;
    let (status, _) = w.put_contact(&w.asha_s, Some(w.lena.as_uuid())).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    // A Lead who may edit projects but may not see studio names.
    let caps: Vec<Cap> = studio_offerable_caps()
        .into_iter()
        .filter(|c| *c != Cap::PeopleViewArtistNames)
        .collect();
    let role =
        w.h.studio
            .role(Side::Studio, "Quiet lead", Some(ProjectScope::All), &caps)
            .await
            .unwrap();
    let quiet =
        w.h.studio
            .staff("Quin Quiet", "quin@xperie.nz", role)
            .await
            .unwrap();
    let quiet_s = w.h.session_for(quiet).await;
    let (status, view) = w.call(Method::GET, &w.contact_uri(), &quiet_s, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(view["contact"]["name"], "Studio");
    assert!(view["contact"].get("user_id").is_none_or(Value::is_null));
    assert!(view["candidates"].is_null());
    assert_eq!(view["can_set"], true);
    assert!(!view.to_string().contains("Lena"), "{view}");
    // Choosing a person needs the names; clearing does not.
    let (status, _) = w.put_contact(&quiet_s, Some(w.lena.as_uuid())).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = w.put_contact(&quiet_s, None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    // The Admin sees names and the candidates (Admin, Leads; no artist, no freelancer).
    let (_, view) = w.call(Method::GET, &w.contact_uri(), &w.asha_s, None).await;
    let names: Vec<&str> = view["candidates"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["name"].as_str().unwrap())
        .collect();
    assert!(names.contains(&"Lena Lead") && names.contains(&"Asha"));
    assert!(!names.contains(&"Ari Artist") && !names.contains(&"Fay Freelance"));
    assert_eq!(view["client_logins"], 1);
    assert_eq!(view["note_sending"], false);
}

/// Start a preview of `target` from the Admin's session; returns the cookie header to use.
async fn preview_cookie(w: &World, target: UserId) -> String {
    let res =
        w.h.call(
            Method::POST,
            &format!("/api/admin/preview/{target}"),
            Some(&w.asha_s),
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    let cookies = set_cookies(&res);
    format!(
        "xp_session={}; xp_session_admin={}",
        cookie_value(&cookies, "xp_session").unwrap(),
        cookie_value(&cookies, "xp_session_admin").unwrap()
    )
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn preview_cannot_set_contact_or_note(pool: PgPool) {
    let w = world(pool, true).await;
    let cookie = preview_cookie(&w, w.lena).await;
    for (uri, body) in [
        (w.contact_uri(), json!({ "user_id": w.lena.as_uuid() })),
        (
            w.note_uri(),
            json!({ "body": "Hello", "send_to_client": true }),
        ),
    ] {
        let req = axum::http::Request::builder()
            .method(Method::PUT)
            .uri(&uri)
            .header(axum::http::header::COOKIE, &cookie)
            .header(axum::http::header::CONTENT_TYPE, "application/json")
            .body(axum::body::Body::from(body.to_string()))
            .unwrap();
        let res = w.h.send(req).await;
        assert_eq!(res.status(), StatusCode::FORBIDDEN, "{uri}");
        let body = body_json(res).await;
        assert_eq!(body["error"], "preview_read_only");
    }
    assert!(w.audit("project.contact_set").await.is_empty());
    assert!(w.audit("studio_note.posted").await.is_empty());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn send_to_client_refusals(pool: PgPool) {
    // Flag off by configuration.
    let w = world(pool, false).await;
    let (status, body) = w.put_note(&w.lena_s, "Cut 2 is up", Some(true)).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body["error"], "note_sending_off");
    // Without the flag, or with it false, the note posts as before.
    for send in [None, Some(false)] {
        let (status, _) = w.put_note(&w.lena_s, "Cut 2 is up", send).await;
        assert_eq!(status, StatusCode::NO_CONTENT);
    }
    // An artist may not post notes at all.
    let (status, _) = w.put_note(&w.artist_s, "Hi", Some(false)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let flagged: i64 =
        sqlx::query_scalar("select count(*) from app.studio_notes where send_to_client")
            .fetch_one(&w.h.db.admin)
            .await
            .unwrap();
    assert_eq!(flagged, 0);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn send_to_client_refusals_when_on(pool: PgPool) {
    let w = world(pool, true).await;
    // An empty body cannot be sent.
    let (status, body) = w.put_note(&w.lena_s, "   ", Some(true)).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body["error"], "nothing_to_send");
    // 201 characters is the existing invalid_note.
    let (status, body) = w.put_note(&w.lena_s, &"x".repeat(201), Some(true)).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body["error"], "invalid_note");
    // A project with no active client login.
    let company = w.h.studio.client_company("Falcon").await.unwrap();
    let lonely = w.h.studio.project(company, "FAL-1", "Beta").await.unwrap();
    let (status, body) = w
        .call(
            Method::PUT,
            &format!("/api/projects/{lonely}/note"),
            &w.lena_s,
            Some(json!({ "body": "Hello", "send_to_client": true })),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body["error"], "no_client_login");
    // Nothing was written by any refusal.
    let rows: i64 = sqlx::query_scalar("select count(*) from app.studio_notes")
        .fetch_one(&w.h.db.admin)
        .await
        .unwrap();
    assert_eq!(rows, 0);
    assert!(w.audit("studio_note.posted").await.is_empty());
    // Clearing a note never needs a login, with the flag absent.
    let (status, _) = w.put_note(&w.lena_s, "", None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn send_to_client_is_stored_and_audited(pool: PgPool) {
    let w = world(pool, true).await;
    let (status, _) = w.put_note(&w.lena_s, "Cut 2 is up", Some(true)).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (id, flag, body): (Uuid, bool, String) =
        sqlx::query_as("select id, send_to_client, body from app.studio_notes")
            .fetch_one(&w.h.db.admin)
            .await
            .unwrap();
    assert!(flag);
    assert_eq!(body, "Cut 2 is up");
    // The contract with Plan 7: `studio_note.posted {send_to_client, note_id}` in the same
    // transaction, and never the note text.
    let audit = w.audit("studio_note.posted").await;
    assert_eq!(audit.len(), 1);
    assert_eq!(audit[0]["send_to_client"], true);
    assert_eq!(audit[0]["cleared"], false);
    assert_eq!(audit[0]["note_id"], id.to_string());
    assert!(!audit[0].to_string().contains("Cut 2"), "{}", audit[0]);
    // A later post without the flag is a different note, flag false.
    let (status, _) = w.put_note(&w.lena_s, "Cut 3 soon", None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let audit = w.audit("studio_note.posted").await;
    assert_eq!(audit[1]["send_to_client"], false);
    assert_ne!(audit[1]["note_id"], audit[0]["note_id"]);
    let _ = (w.asha, w.riya_s.len());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn progress_carries_the_contact_only(pool: PgPool) {
    let w = world(pool, false).await;
    let uri = format!("/api/projects/{}/progress", w.project);
    let (status, none) = w.call(Method::GET, &uri, &w.riya_s, None).await;
    assert_eq!(status, StatusCode::OK);
    // UX review 11.1: with no contact named, the client still sees a studio person (the
    // project's starter, else an Admin: here Asha), by name and email only.
    assert_eq!(
        none["contact"],
        json!({ "name": "Asha", "email": "asha@xperie.nz" }),
        "{none}"
    );
    let (status, _) = w.put_contact(&w.asha_s, Some(w.lena.as_uuid())).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, got) = w.call(Method::GET, &uri, &w.riya_s, None).await;
    let mut keys: Vec<&str> = got["contact"]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort();
    assert_eq!(keys, vec!["email", "name"]);
    assert_eq!(got["contact"]["name"], "Lena Lead");
    assert!(!got.to_string().contains(&w.lena.as_uuid().to_string()));
    // A deactivated contact disappears from the client's page: the fallback shows instead.
    w.h.studio
        .set_user_status(w.lena, UserStatus::Deactivated)
        .await
        .unwrap();
    let (_, gone) = w.call(Method::GET, &uri, &w.riya_s, None).await;
    assert_eq!(gone["contact"]["name"], "Asha", "{gone}");
    assert!(!gone.to_string().contains("Lena"));
}

/// Gate C-4: the refusal order (R-S2-3). `invalid_note` comes first; then a switched-off feature
/// wins over every project-state refusal, so it never hints at the project's state.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn refusal_order_flag_off_wins(pool: PgPool) {
    let w = world(pool, false).await;
    // Too long and the feature off: the text is checked first.
    let (status, body) = w.put_note(&w.lena_s, &"x".repeat(201), Some(true)).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body["error"], "invalid_note");
    // Empty (nothing_to_send when on) and the feature off: off wins.
    let (status, body) = w.put_note(&w.lena_s, "   ", Some(true)).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body["error"], "note_sending_off");
    // No client login (no_client_login when on) and the feature off: off wins.
    let company = w.h.studio.client_company("Falcon").await.unwrap();
    let lonely = w.h.studio.project(company, "FAL-1", "Beta").await.unwrap();
    for text in ["Hello", "   "] {
        let (status, body) = w
            .call(
                Method::PUT,
                &format!("/api/projects/{lonely}/note"),
                &w.lena_s,
                Some(json!({ "body": text, "send_to_client": true })),
            )
            .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{text:?}");
        assert_eq!(body["error"], "note_sending_off", "{text:?}");
    }
    let rows: i64 = sqlx::query_scalar("select count(*) from app.studio_notes")
        .fetch_one(&w.h.db.admin)
        .await
        .unwrap();
    assert_eq!(rows, 0);
}

/// Gate C-4, the feature on: an empty body on a project without a client login is
/// `nothing_to_send` (checked before the login), and a too-long one is still `invalid_note`.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn refusal_order_when_on(pool: PgPool) {
    let w = world(pool, true).await;
    let company = w.h.studio.client_company("Falcon").await.unwrap();
    let lonely = w.h.studio.project(company, "FAL-1", "Beta").await.unwrap();
    let uri = format!("/api/projects/{lonely}/note");
    for (text, code) in [
        ("   ".to_string(), "nothing_to_send"),
        ("x".repeat(201), "invalid_note"),
        ("Hello".to_string(), "no_client_login"),
    ] {
        let (status, body) = w
            .call(
                Method::PUT,
                &uri,
                &w.lena_s,
                Some(json!({ "body": text, "send_to_client": true })),
            )
            .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{code}");
        assert_eq!(body["error"], code);
    }
}

/// Plan 6 x 7 contract (ruling 1): the note's `studio_note.posted` audit row is what Plan 7
/// turns into the client's message: through the real route, the producer trigger and the
/// fan-out, the client hears the note's text (read fresh by `note_id`); a note without the
/// flag says nothing.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn studio_note_reaches_the_client_through_plan_7(pool: PgPool) {
    let w = world(pool, true).await;
    let (status, _) = w.put_note(&w.lena_s, "Quiet line", None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = w.put_note(&w.lena_s, "Cut 2 is up", Some(true)).await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let notifier = w.h.db.notifier_pool().await.unwrap();
    let cfg = notify::config::NotifierConfig::for_tests("http://localhost:5173");
    notify::fanout::fanout_once(&notifier, &cfg, chrono::Utc::now(), 50)
        .await
        .unwrap();
    let rows: Vec<(Uuid, String, String, String)> = sqlx::query_as(
        "select user_id, event, title, body from app.notifications order by created_at, id",
    )
    .fetch_all(&w.h.db.admin)
    .await
    .unwrap();
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0].0, w.riya.as_uuid());
    assert_eq!(rows[0].1, "studio_note");
    assert!(rows[0].3.contains("Cut 2 is up"), "{rows:?}");
}
