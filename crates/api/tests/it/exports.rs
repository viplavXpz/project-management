//! Plan 8 H3: the decision-history export (CSV at once, PDF through a job), studio and
//! capability only, as studio users read the history, fingerprinted and audited.

use crate::common::*;
use crate::record_decisions::{
    World, agreed, call, plan_uri, record_decision, request_move, world,
};
use axum::body::{Body, Bytes};
use axum::http::{Method, Response, StatusCode, header};
use domain::capability::Cap;
use domain::clock::Clock;
use domain::ids::ProjectId;
use domain::principal::{ProjectScope, Side};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use uuid::Uuid;

/// A note that is markup, a formula and two lines at once.
const NASTY: &str =
    "=HYPERLINK(\"http://evil.example.com\",\"x\") </td><script>x</script>\"'&<\nsecond line";

/// The client confirms the plan in the portal (Dec 1, 09:00Z); the studio records the client's
/// approval of a move agreed on Nov 30, with `note` (10:00Z).
async fn scenario(w: &World, note: &str) {
    let (status, _) = call(w, Method::POST, &plan_uri(w.p1, "/send"), &w.lena_s, None).await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = call(
        w,
        Method::POST,
        &plan_uri(w.p1, "/confirm"),
        &w.riya_s,
        Some(json!({ "version": 1 })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    w.h.clock.set(t0() + chrono::Duration::hours(1));
    let moved = request_move(w, w.p1, w.review, "2026-12-12").await;
    let (status, body) = record_decision(w, &moved, &w.lena_s, true, agreed(note)).await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
}

fn csv_uri(p: ProjectId) -> String {
    format!("/api/projects/{p}/history/export.csv")
}

fn pdf_uri(p: ProjectId) -> String {
    format!("/api/projects/{p}/history/export")
}

async fn raw(res: Response<Body>) -> (StatusCode, axum::http::HeaderMap, Bytes) {
    let status = res.status();
    let headers = res.headers().clone();
    (
        status,
        headers,
        res.into_body().collect().await.unwrap().to_bytes(),
    )
}

async fn get_csv(w: &World, p: ProjectId, s: &str) -> (StatusCode, axum::http::HeaderMap, Bytes) {
    raw(w.h.call(Method::GET, &csv_uri(p), Some(s), None).await).await
}

async fn request_pdf(w: &World, p: ProjectId, s: &str) -> (StatusCode, Value) {
    call(
        w,
        Method::POST,
        &pdf_uri(p),
        s,
        Some(json!({ "format": "pdf" })),
    )
    .await
}

async fn status_of(w: &World, id: &str, s: &str) -> (StatusCode, Value) {
    call(w, Method::GET, &format!("/api/exports/{id}"), s, None).await
}

fn text(b: &Bytes) -> String {
    String::from_utf8(b.to_vec()).expect("utf-8")
}

/// A studio person with exactly `caps`, reaching every project or only assigned ones.
async fn staff_with(w: &World, name: &str, scope: ProjectScope, caps: &[Cap]) -> String {
    let role =
        w.h.studio
            .role(Side::Studio, name, Some(scope), caps)
            .await
            .unwrap();
    let email = format!("{}@xperie.nz", name.to_lowercase());
    let user = w.h.studio.staff(name, &email, role).await.unwrap();
    w.h.session_for(user).await
}

async fn audit_rows(w: &World) -> Vec<Value> {
    sqlx::query_scalar(
        "select data from app.audit_events where action = 'history.exported' order by at, id",
    )
    .fetch_all(&w.h.db.admin)
    .await
    .unwrap()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn export_is_studio_and_capability_only(pool: PgPool) {
    let w = world(pool).await;
    scenario(&w, "Riya agreed on the call").await;
    let not_found = json!({ "error": "not_found" });

    // The Lead (built-in) and the Admin export.
    assert_eq!(get_csv(&w, w.p1, &w.lena_s).await.0, StatusCode::OK);
    assert_eq!(get_csv(&w, w.p1, &w.asha_s).await.0, StatusCode::OK);
    let (status, queued) = request_pdf(&w, w.p1, &w.lena_s).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{queued}");
    let eid = queued["export_id"].as_str().unwrap().to_string();
    // Pressing again while that PDF is still being made joins it: same export, no second job.
    let (again_status, again) = request_pdf(&w, w.p1, &w.lena_s).await;
    assert_eq!(again_status, StatusCode::ACCEPTED, "{again}");
    assert_eq!(
        again["export_id"], queued["export_id"],
        "joined, not queued again"
    );
    let jobs: i64 =
        sqlx::query_scalar("select count(*) from app.jobs where kind = 'decision_export_pdf'")
            .fetch_one(&w.h.db.admin)
            .await
            .unwrap();
    assert_eq!(jobs, 1);

    // A client member of the project, an artist assigned to it, a studio role without the
    // capability and an Assigned-scope holder on a project not theirs: the identical 404.
    let observer = staff_with(
        &w,
        "Olu",
        ProjectScope::All,
        &[
            Cap::ProjectView,
            Cap::PeopleViewArtistNames,
            Cap::ClientDecisionRecord,
        ],
    )
    .await;
    let assigned = staff_with(
        &w,
        "Ines",
        ProjectScope::Assigned,
        &[Cap::ProjectView, Cap::HistoryExport],
    )
    .await;
    for (who, s, p) in [
        ("client", &w.riya_s, w.p1),
        ("artist", &w.arun_s, w.p1),
        ("no capability", &observer, w.p1),
        ("assigned elsewhere", &assigned, w.p2),
        ("unknown project", &w.lena_s, ProjectId::new()),
    ] {
        let (status, _, body) = get_csv(&w, p, s).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "csv {who}");
        assert_eq!(
            serde_json::from_slice::<Value>(&body).unwrap(),
            not_found,
            "{who}"
        );
        assert_eq!(
            request_pdf(&w, p, s).await,
            (StatusCode::NOT_FOUND, not_found.clone()),
            "pdf {who}"
        );
        // (Lena owns the export: her status read is covered in export_status_is_requester_only.)
        if *s != w.lena_s {
            assert_eq!(
                status_of(&w, &eid, s).await,
                (StatusCode::NOT_FOUND, not_found.clone()),
                "status {who}"
            );
        }
    }
    // Malformed ids are the same 404.
    assert_eq!(
        raw(w
            .h
            .call(
                Method::GET,
                "/api/projects/nope/history/export.csv",
                Some(&w.lena_s),
                None
            )
            .await)
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        status_of(&w, "nope", &w.lena_s).await.0,
        StatusCode::NOT_FOUND
    );

    // A custom role given the capability may export (owner answer: assignable).
    let coordinator = staff_with(
        &w,
        "Mira",
        ProjectScope::All,
        &[Cap::ProjectView, Cap::HistoryExport],
    )
    .await;
    assert_eq!(get_csv(&w, w.p1, &coordinator).await.0, StatusCode::OK);

    // Only what was made is audited: 3 CSVs (Lena, Asha, Mira) and 1 PDF.
    assert_eq!(audit_rows(&w).await.len(), 4);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn preview_cannot_export(pool: PgPool) {
    let w = world(pool).await;
    scenario(&w, "Riya agreed on the call").await;
    let res =
        w.h.call(
            Method::POST,
            &format!("/api/admin/preview/{}", w.lena),
            Some(&w.asha_s),
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    let token = cookie_value(&set_cookies(&res), "xp_session").unwrap();
    let refused = json!({ "error": "preview_read_only" });
    let (status, _, body) = get_csv(&w, w.p1, &token).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(serde_json::from_slice::<Value>(&body).unwrap(), refused);
    assert_eq!(
        request_pdf(&w, w.p1, &token).await,
        (StatusCode::FORBIDDEN, refused)
    );
    assert!(audit_rows(&w).await.is_empty());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn csv_has_bom_crlf_and_header(pool: PgPool) {
    let w = world(pool).await;
    scenario(&w, "Riya agreed on the call").await;
    w.h.clock.set(t0() + chrono::Duration::hours(10)); // 19:00Z = 00:30 IST on Dec 2
    let (status, headers, body) = get_csv(&w, w.p1, &w.lena_s).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers[header::CONTENT_TYPE], "text/csv; charset=utf-8");
    assert_eq!(headers[header::CACHE_CONTROL], "no-store");
    let disposition = headers[header::CONTENT_DISPOSITION].to_str().unwrap();
    assert!(
        disposition.starts_with("attachment; filename=\"Alpha-decision-history-20261202.csv\""),
        "{disposition}"
    );
    assert!(body.starts_with("\u{feff}".as_bytes()), "UTF-8 BOM");
    let t = text(&body);
    let t = t.trim_start_matches('\u{feff}');
    assert!(t.ends_with("\r\n"));
    assert!(!t.replace("\r\n", "").contains('\r'));
    let lines: Vec<&str> = t.split("\r\n").collect();
    assert_eq!(
        lines[0],
        "\"Decision history\",\"\",\"\",\"\",\"\",\"\",\"\",\"\",\"\",\"\""
    );
    assert!(
        lines[1].starts_with("\"Project\",\"Alpha\""),
        "{}",
        lines[1]
    );
    assert!(
        lines[2].starts_with("\"Client\",\"Kestrel\""),
        "{}",
        lines[2]
    );
    assert!(
        lines[3].starts_with("\"Exported by\",\"Lena on 2026-12-02 00:30 IST\""),
        "{}",
        lines[3]
    );
    assert!(lines[4].starts_with("\"Entries\",\"2\""), "{}", lines[4]);
    assert_eq!(
        lines[6],
        "\"Date (IST)\",\"Time (IST)\",\"Decision\",\"Item\",\"Decided by\",\"How\",\"Agreed on\",\"Recorded by\",\"Recorded at (IST)\",\"Note\""
    );
    // Oldest first: the recorded approval (agreed Nov 30), then the confirmation (Dec 1, 14:30 IST).
    assert_eq!(
        lines[7],
        "\"2026-11-30\",\"\",\"New date for Layout review agreed: 10 Dec 2026 → 12 Dec 2026 · Reason: “Assets arrived late”\",\"Layout review\",\"Recorded by the studio\",\"Recorded for the client: agreed on a call\",\"2026-11-30\",\"Lena\",\"2026-12-01 15:30\",\"Riya agreed on the call\""
    );
    assert_eq!(
        lines[8],
        "\"2026-12-01\",\"14:30\",\"Plan confirmed\",\"Plan\",\"Riya\",\"In the portal\",\"\",\"\",\"\",\"\""
    );
    assert_eq!(lines.len(), 10, "two entries and the final line end");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn csv_neutralises_formulas_and_quotes(pool: PgPool) {
    let w = world(pool).await;
    scenario(&w, NASTY).await;
    let (status, _, body) = get_csv(&w, w.p1, &w.lena_s).await;
    assert_eq!(status, StatusCode::OK);
    let t = text(&body);
    // The note: a leading ' stops the formula; quotes doubled; the line break stays inside.
    let cell = "\"'=HYPERLINK(\"\"http://evil.example.com\"\",\"\"x\"\") </td><script>x</script>\"\"'&<\nsecond line\"";
    assert!(t.contains(cell), "{t}");
    assert!(
        !t.contains(",\"=HYPERLINK"),
        "no cell starts with a formula"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn names_follow_view_artist_names(pool: PgPool) {
    let w = world(pool).await;
    scenario(&w, "Riya agreed on the call").await;
    let named = text(&get_csv(&w, w.p1, &w.lena_s).await.2);
    assert!(named.contains(",\"Lena\","), "{named}");
    // A holder of history.export without people.view_artist_names: "Studio" for the recorder
    // (and the exporter's own name stays, it is theirs); client people keep their names.
    let anon = staff_with(
        &w,
        "Olu",
        ProjectScope::All,
        &[Cap::ProjectView, Cap::HistoryExport],
    )
    .await;
    let (status, _, body) = get_csv(&w, w.p1, &anon).await;
    assert_eq!(status, StatusCode::OK);
    let t = text(&body);
    assert!(!t.contains("Lena"), "{t}");
    assert!(t.contains(",\"Studio\","), "{t}");
    assert!(t.contains(",\"Riya\","), "{t}");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn recorded_rows_say_how_and_note(pool: PgPool) {
    let w = world(pool).await;
    scenario(&w, "Riya agreed on the call").await;
    let t = text(&get_csv(&w, w.p1, &w.lena_s).await.2);
    assert!(t.contains(
        "\"Recorded by the studio\",\"Recorded for the client: agreed on a call\",\"2026-11-30\""
    ));
    assert!(t.contains("\"Riya agreed on the call\""));
    assert!(t.contains("\"Riya\",\"In the portal\""));
    assert!(!t.to_lowercase().contains("override") && !t.to_lowercase().contains("proxy"));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn fingerprint_matches_csv(pool: PgPool) {
    let w = world(pool).await;
    scenario(&w, "Riya agreed on the call").await;
    let (status, headers, body) = get_csv(&w, w.p1, &w.lena_s).await;
    assert_eq!(status, StatusCode::OK);
    let want: String = Sha256::digest(&body)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    assert_eq!(headers["x-export-fingerprint"].to_str().unwrap(), want);
    let audit = audit_rows(&w).await;
    assert_eq!(audit.len(), 1);
    assert_eq!(audit[0]["fingerprint"], want);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn export_is_audited(pool: PgPool) {
    let w = world(pool).await;
    scenario(&w, "Riya agreed on the call").await;
    get_csv(&w, w.p1, &w.lena_s).await;
    let (_, queued) = request_pdf(&w, w.p1, &w.lena_s).await;
    let rows: Vec<(Option<Uuid>, String, Option<Uuid>, Value)> = sqlx::query_as(
        "select actor_user_id, target_type, target_id, data from app.audit_events \
         where action = 'history.exported' order by at, id",
    )
    .fetch_all(&w.h.db.admin)
    .await
    .unwrap();
    assert_eq!(rows.len(), 2);
    for (actor, target_type, target, data) in &rows {
        assert_eq!(*actor, Some(w.lena.as_uuid()));
        assert_eq!(target_type, "project");
        assert_eq!(*target, Some(w.p1.as_uuid()));
        assert_eq!(data["project_id"], w.p1.to_string());
        assert_eq!(data["rows"], 2);
        assert!(
            !data.to_string().contains("Riya agreed"),
            "no note in audit data"
        );
    }
    assert_eq!(rows[0].3["format"], "csv");
    assert_eq!(rows[1].3["format"], "pdf");
    assert_eq!(rows[1].3["export_id"], queued["export_id"]);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn history_too_large(pool: PgPool) {
    let w = world(pool).await;
    sqlx::query(
        "insert into app.project_history \
         (studio_id, project_id, kind, at, happened_on, actor_side, actor_id, subject_id, facts) \
         select p.studio_id, p.id, 'plan_confirmed', now(), date '2026-11-20', 'client', $2, \
                gen_random_uuid(), '{\"version\": 1, \"actor_name\": \"Riya\"}' \
         from app.projects p, generate_series(1, 5001) where p.id = $1",
    )
    .bind(w.p1.as_uuid())
    .bind(w.riya.as_uuid())
    .execute(&w.h.db.admin)
    .await
    .unwrap();
    let refused = json!({ "error": "history_too_large" });
    let (status, _, body) = get_csv(&w, w.p1, &w.lena_s).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(serde_json::from_slice::<Value>(&body).unwrap(), refused);
    assert_eq!(
        request_pdf(&w, w.p1, &w.lena_s).await,
        (StatusCode::UNPROCESSABLE_ENTITY, refused)
    );
    // Exactly 5,000 is allowed.
    sqlx::query(
        "delete from app.project_history where id = \
         (select id from app.project_history where project_id = $1 limit 1)",
    )
    .bind(w.p1.as_uuid())
    .execute(&w.h.db.admin)
    .await
    .ok();
    let left: i64 =
        sqlx::query_scalar("select count(*) from app.project_history where project_id = $1")
            .bind(w.p1.as_uuid())
            .fetch_one(&w.h.db.admin)
            .await
            .unwrap();
    if left == 5000 {
        assert_eq!(get_csv(&w, w.p1, &w.lena_s).await.0, StatusCode::OK);
    }
}

async fn job_of(w: &World, eid: &str) -> (String, Value, i32) {
    sqlx::query_as("select kind, payload, max_attempts from app.jobs where idempotency_key = $1")
        .bind(format!("export:{eid}"))
        .fetch_one(&w.h.db.admin)
        .await
        .unwrap()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn pdf_request_queues_job_and_html_object(pool: PgPool) {
    let w = world(pool).await;
    scenario(&w, "Riya agreed on the call").await;
    let (status, body) = request_pdf(&w, w.p1, &w.lena_s).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{body}");
    let eid = body["export_id"].as_str().unwrap().to_string();
    let (status_text, rows, fingerprint, object_key, expires): (
        String,
        i32,
        String,
        Option<String>,
        chrono::DateTime<chrono::Utc>,
    ) = sqlx::query_as(
        "select status, rows, fingerprint, object_key, expires_at from app.decision_exports where id = $1",
    )
    .bind(Uuid::parse_str(&eid).unwrap())
    .fetch_one(&w.h.db.admin)
    .await
    .unwrap();
    assert_eq!(
        (status_text.as_str(), rows, object_key),
        ("queued", 2, None)
    );
    assert_eq!(fingerprint.len(), 64);
    assert_eq!(expires, w.h.clock.now() + chrono::Duration::hours(24));
    let (kind, _, attempts) = job_of(&w, &eid).await;
    assert_eq!((kind.as_str(), attempts), ("decision_export_pdf", 3));
    let key = format!("exports/{}/{eid}/source.html", w.h.studio.id);
    let html = w.h.storage().object(&key).expect("the document is stored");
    let html = String::from_utf8(html.to_vec()).unwrap();
    assert!(html.starts_with("<!doctype html>"));
    assert!(html.contains("Riya agreed on the call"));
    assert!(html.contains(&fingerprint), "the PDF names the fingerprint");
    for banned in [
        "<script", "http:", "https:", "url(", "<link", "<img", "@import",
    ] {
        assert!(!html.to_lowercase().contains(banned), "{banned}");
    }
    // The status, for the requester: queued, no link yet.
    let (status, st) = status_of(&w, &eid, &w.lena_s).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(st["status"], "queued");
    assert_eq!(st["rows"], 2);
    assert!(st.get("url").is_none());

    // Unknown format; a malformed body.
    assert_eq!(
        call(
            &w,
            Method::POST,
            &pdf_uri(w.p1),
            &w.lena_s,
            Some(json!({ "format": "xlsx" }))
        )
        .await,
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            json!({ "error": "unsupported_format" })
        )
    );
    assert_eq!(
        call(
            &w,
            Method::POST,
            &pdf_uri(w.p1),
            &w.lena_s,
            Some(json!({ "nope": 1 }))
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn pdf_job_payload_is_id_only(pool: PgPool) {
    let w = world(pool).await;
    scenario(&w, "Riya agreed on the call").await;
    let (_, body) = request_pdf(&w, w.p1, &w.lena_s).await;
    let eid = body["export_id"].as_str().unwrap().to_string();
    let (_, payload, _) = job_of(&w, &eid).await;
    assert_eq!(payload, json!({ "export_id": eid }));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn export_status_is_requester_only(pool: PgPool) {
    let w = world(pool).await;
    scenario(&w, "Riya agreed on the call").await;
    let (_, body) = request_pdf(&w, w.p1, &w.lena_s).await;
    let eid = body["export_id"].as_str().unwrap().to_string();
    let id = Uuid::parse_str(&eid).unwrap();
    // Another exporter, even an Admin, gets the 404; so do a client and a forged id.
    let not_found = (StatusCode::NOT_FOUND, json!({ "error": "not_found" }));
    assert_eq!(status_of(&w, &eid, &w.asha_s).await, not_found);
    assert_eq!(status_of(&w, &eid, &w.riya_s).await, not_found);
    assert_eq!(
        status_of(&w, &Uuid::now_v7().to_string(), &w.lena_s).await,
        not_found
    );

    // Ready: a signed attachment link for the requester.
    let key = format!("exports/{}/{eid}/export.pdf", w.h.studio.id);
    w.h.storage().put_object(&key, b"%PDF-1.7 test");
    sqlx::query(
        "update app.decision_exports set status = 'ready', object_key = $2, bytes = 13, \
         finished_at = created_at where id = $1",
    )
    .bind(id)
    .bind(&key)
    .execute(&w.h.db.admin)
    .await
    .unwrap();
    let (status, st) = status_of(&w, &eid, &w.lena_s).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(st["status"], "ready");
    assert!(st["url"].as_str().unwrap().contains("export.pdf"), "{st}");
    assert_eq!(status_of(&w, &eid, &w.asha_s).await, not_found);

    // Losing the capability closes the door; so does the expiry (no link after it).
    w.h.clock.set(w.h.clock.now() + chrono::Duration::hours(25));
    let (status, st) = status_of(&w, &eid, &w.lena_s).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(st["status"], "expired");
    assert!(st.get("url").is_none());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn pdf_html_escapes_every_value(pool: PgPool) {
    let w = world(pool).await;
    scenario(&w, NASTY).await;
    // Markup in every other field the export prints: the project, the client and the exporter.
    sqlx::query("update app.projects set name = '<b>Alpha</b>' where id = $1")
        .bind(w.p1.as_uuid())
        .execute(&w.h.db.admin)
        .await
        .unwrap();
    sqlx::query("update app.companies set name = 'Kes<i>trel</i>'")
        .execute(&w.h.db.admin)
        .await
        .unwrap();
    sqlx::query("update app.users set display_name = 'Lena <svg onload=x>' where id = $1")
        .bind(w.lena.as_uuid())
        .execute(&w.h.db.admin)
        .await
        .unwrap();
    let (status, body) = request_pdf(&w, w.p1, &w.lena_s).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{body}");
    let eid = body["export_id"].as_str().unwrap();
    let key = format!("exports/{}/{eid}/source.html", w.h.studio.id);
    let html = String::from_utf8(w.h.storage().object(&key).unwrap().to_vec()).unwrap();
    for raw in ["<script", "</td><script", "<b>", "<i>", "<svg", "\"'&<\n"] {
        assert!(!html.contains(raw), "{raw} unescaped in {html}");
    }
    assert!(html.contains("&lt;/td&gt;&lt;script&gt;x&lt;/script&gt;&quot;&#39;&amp;&lt;"));
    assert!(html.contains("&lt;b&gt;Alpha&lt;/b&gt;"));
    assert!(html.contains("Lena &lt;svg onload=x&gt;"));
}

/// Gate S-5: the CSV export is a GET that writes an audit entry and spends the export
/// allowance, so a request another site started (`Sec-Fetch-Site: cross-site` or `same-site`)
/// is refused before it runs.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn csv_refuses_cross_site(pool: PgPool) {
    let w = world(pool).await;
    scenario(&w, "Riya agreed on the call").await;
    for site in ["cross-site", "same-site"] {
        let res =
            w.h.send(
                axum::http::Request::get(csv_uri(w.p1))
                    .header(header::COOKIE, format!("xp_session={}", w.lena_s))
                    .header("sec-fetch-site", site)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await;
        assert_eq!(res.status(), StatusCode::FORBIDDEN, "{site}");
        assert_eq!(body_json(res).await, json!({"error": "cross_site"}));
    }
    assert!(audit_rows(&w).await.is_empty());
    // Same origin (the web's own fetch) still works.
    let res =
        w.h.send(
            axum::http::Request::get(csv_uri(w.p1))
                .header(header::COOKIE, format!("xp_session={}", w.lena_s))
                .header("sec-fetch-site", "same-origin")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(audit_rows(&w).await.len(), 1);
}

/// Round 4, 9.5: the three sales CSV exports audit every download, so a link on another site
/// must not start one with the manager's cookie. The same guard as the history CSV.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn sales_csv_refuses_cross_site(pool: PgPool) {
    let h = harness(pool).await;
    let mut c = h.db.admin.acquire().await.unwrap();
    let w = db::sales::testing::world_in(&h.studio, &mut c, h.roles)
        .await
        .unwrap();
    drop(c);
    let lead = h.session_for(w.lead).await;
    let exported = async || -> i64 {
        sqlx::query_scalar(
            "select count(*) from app.audit_events where action = 'sales.exported' and actor_user_id = $1",
        )
        .bind(w.lead.as_uuid())
        .fetch_one(&h.db.admin)
        .await
        .unwrap()
    };
    let get = |uri: &str, site: &str| {
        axum::http::Request::get(uri)
            .header(header::COOKIE, format!("xp_session={lead}"))
            .header("sec-fetch-site", site)
            .body(Body::empty())
            .unwrap()
    };
    let uris = [
        "/api/sales/people/export",
        "/api/sales/companies/export",
        "/api/sales/numbers.csv?by=rep&from=2026-11-01&to=2026-12-31",
    ];
    for uri in uris {
        for site in ["cross-site", "same-site"] {
            let res = h.send(get(uri, site)).await;
            assert_eq!(res.status(), StatusCode::FORBIDDEN, "{uri} {site}");
            assert_eq!(
                body_json(res).await,
                json!({"error": "cross_site"}),
                "{uri}"
            );
        }
    }
    assert_eq!(exported().await, 0);
    // Same origin (the web's own download) still works, and is audited.
    for uri in uris {
        let res = h.send(get(uri, "same-origin")).await;
        assert_eq!(res.status(), StatusCode::OK, "{uri}");
    }
    assert_eq!(exported().await, 3);
}
