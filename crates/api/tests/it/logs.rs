//! Plan 8 H5 (D14): no agreement note, comment body or contact in any log line.
//!
//! - `no_note_or_body_in_logs`: a recorded decision with a sentinel note, refusals carrying the
//!   sentinel, an erasure, and a database failure on a row holding the sentinel (wrapped as the
//!   API's 500), all under a DEBUG-level capture of the API's tracing output.
//! - `postgres_logs_no_row_values`: a Postgres container started with the compose flags, a
//!   check-constraint failure on a row holding the sentinel, and `docker logs`. Needs Docker:
//!   ignored unless `XP_DOCKER_TESTS=1` (G1 runs it).

use std::io::Write;
use std::sync::{Arc, Mutex};

use crate::record_decisions::{agreed, call, p1_dates, plan_uri, record_confirmation, world};
use api::error::ApiError;
use axum::http::{Method, StatusCode};
use axum::response::IntoResponse;
use serde_json::json;
use sqlx::PgPool;

const SENTINEL: &str = "Zebra-7731 personal sentinel";

#[derive(Clone, Default)]
struct Captured(Arc<Mutex<Vec<u8>>>);

impl Write for Captured {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn no_note_or_body_in_logs(pool: PgPool) {
    let w = world(pool).await;
    let out = Captured::default();
    let writer = out.clone();
    let subscriber = tracing_subscriber::fmt()
        .json()
        .flatten_event(true)
        .with_current_span(true)
        .with_span_list(true)
        .with_max_level(tracing::Level::DEBUG)
        .with_writer(move || writer.clone())
        .finish();
    let _guard = tracing::subscriber::set_default(subscriber);

    // A recorded decision with the sentinel note.
    let (s, _) = call(&w, Method::POST, &plan_uri(w.p1, "/send"), &w.lena_s, None).await;
    assert_eq!(s, StatusCode::OK);
    let (s, b) = record_confirmation(
        &w,
        w.p1,
        &w.lena_s,
        json!({ "version": 1, "dates": p1_dates(&w), "agreed": agreed(SENTINEL) }),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{b}");
    // Refusals carrying it: a too-long note, a bad erasure reason, a malformed body.
    let long = format!("{SENTINEL} {}", "x".repeat(300));
    let (s, _) = record_confirmation(
        &w,
        w.p1,
        &w.lena_s,
        json!({ "version": 1, "dates": p1_dates(&w), "agreed": agreed(&long) }),
    )
    .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let (s, _) = call(
        &w,
        Method::POST,
        &format!("/api/admin/people/{}/erase", w.riya),
        &w.asha_s,
        Some(json!({ "confirm_name": SENTINEL, "reason": SENTINEL, "redact_notes": [] })),
    )
    .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let (s, _) = call(
        &w,
        Method::POST,
        &format!("/api/admin/people/{}/erase", w.riya),
        &w.asha_s,
        Some(json!({ "confirm_name": SENTINEL, "unknown": SENTINEL })),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    // An erasure with the note redacted.
    let (_, summary) = call(
        &w,
        Method::GET,
        &format!("/api/admin/people/{}/privacy", w.riya),
        &w.asha_s,
        None,
    )
    .await;
    let id = summary["notes"][0]["id"].as_str().unwrap().to_string();
    let (s, _) = call(
        &w,
        Method::POST,
        &format!("/api/admin/people/{}/erase", w.riya),
        &w.asha_s,
        Some(json!({ "confirm_name": "Riya", "reason": "Asked by email", "redact_notes": [id] })),
    )
    .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    // A 500 from the database on a row holding the sentinel (a check constraint: Postgres's
    // DETAIL would quote the row). The API logs the error and answers internal_error.
    let err = sqlx::query(
        "insert into app.on_behalf_records \
         (studio_id, project_id, subject_kind, subject_id, via, agreed_on, note, recorded_by, recorded_at) \
         select studio_id, id, 'plan_confirmation', gen_random_uuid(), 'call', current_date, $2, $3, now() \
         from app.projects where id = $1",
    )
    .bind(w.p1.as_uuid())
    .bind(format!("{SENTINEL}{}", "x".repeat(400)))
    .bind(w.lena.as_uuid())
    .execute(&w.h.db.admin)
    .await
    .expect_err("violates the note check");
    let res = ApiError::from(err).into_response();
    assert_eq!(res.status(), StatusCode::INTERNAL_SERVER_ERROR);

    let text = String::from_utf8(out.0.lock().unwrap().clone()).unwrap();
    assert!(
        text.contains("request failed"),
        "the 500 was not logged: {text}"
    );
    assert!(!text.contains("Zebra-7731"), "sentinel in the log: {text}");
    assert!(
        !text.contains("riya@kestrel.com"),
        "contact in the log: {text}"
    );
}

/// Postgres started with the logging settings of the image (the same three as flags) never
/// writes row values to its log.
#[tokio::test]
#[ignore = "needs Docker; run with XP_DOCKER_TESTS=1 (G1)"]
async fn postgres_logs_no_row_values() {
    use std::process::Command;
    if std::env::var("XP_DOCKER_TESTS").as_deref() != Ok("1") {
        return;
    }
    // Plan 8 H8: the settings live in the custom Postgres image's configuration
    // (deploy/postgres/conf.d/hardening.conf), and compose must build that image.
    let conf = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../deploy/postgres/conf.d/hardening.conf"
    ))
    .unwrap();
    for setting in [
        "log_error_verbosity = terse",
        "log_min_error_statement = panic",
        "log_statement = 'none'",
    ] {
        assert!(conf.contains(setting), "hardening.conf lacks {setting}");
    }
    let compose = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../deploy/docker-compose.yml"
    ))
    .unwrap();
    assert!(
        compose.contains("dockerfile: postgres.Dockerfile"),
        "compose postgres is not built from deploy/postgres.Dockerfile"
    );
    let name = format!("xp-logs-test-{}", std::process::id());
    let run = Command::new("docker")
        .args([
            "run",
            "-d",
            "--rm",
            "--name",
            &name,
            "-e",
            "POSTGRES_HOST_AUTH_METHOD=trust",
            "postgres:18.7",
            "-c",
            "log_error_verbosity=terse",
            "-c",
            "log_min_error_statement=panic",
            "-c",
            "log_statement=none",
        ])
        .status()
        .unwrap();
    assert!(run.success());
    let psql = |sql: &str| {
        Command::new("docker")
            .args(["exec", &name, "psql", "-U", "postgres", "-c", sql])
            .output()
            .unwrap()
    };
    let mut ready = false;
    for _ in 0..60 {
        if psql("select 1").status.success() {
            ready = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(500));
    }
    assert!(ready, "postgres did not start");
    psql("create table t (note text check (char_length(note) < 5))");
    let failed = psql(&format!("insert into t values ('{SENTINEL}')"));
    assert!(!failed.status.success());
    let logs = Command::new("docker")
        .args(["logs", &name])
        .output()
        .unwrap();
    let _ = Command::new("docker").args(["rm", "-f", &name]).status();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&logs.stdout),
        String::from_utf8_lossy(&logs.stderr)
    );
    assert!(
        text.contains("violates check constraint"),
        "the failure was not logged: {text}"
    );
    assert!(
        !text.contains("Zebra-7731"),
        "row value in the Postgres log: {text}"
    );
}

/// SEC-9 and the audit of 23 Dec (A12): Caddy's access log keeps no query string at all (the
/// OAuth `code` and `state`, the unsubscribe links' `t` and `u`, Exotel's `key` and the caller's
/// number, Meta's `hub.verify_token`, lead searches), neither in the request URI nor in the
/// Referer or a redirect's Location, and cuts Apollo's webhook token off its path. The filter is
/// one Go regular expression per field; the expected lines are pinned here.
#[test]
fn caddy_access_log_drops_query_strings_and_the_apollo_token() {
    let caddy = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../deploy/Caddyfile"
    ))
    .unwrap();
    let start = caddy
        .find("format filter {")
        .expect("the access log is filtered");
    let block = &caddy[start..start + caddy[start..].find("\n\t}").unwrap()];
    let lines: Vec<&str> = block.lines().map(str::trim).collect();
    for want in [
        "request>headers>Cookie delete",
        "request>headers>Authorization delete",
        "resp_headers>Set-Cookie delete",
        r#"request>uri regexp "^(/api/sales/apollo/numbers/)[^?]*|[?].*$" "$1""#,
        r#"request>headers>Referer regexp "[?].*$""#,
        r#"resp_headers>Location regexp "[?].*$""#,
    ] {
        assert!(lines.contains(&want), "the access log filter lacks: {want}");
    }
    // One filter per field: a second filter on the URI would replace this one.
    assert_eq!(
        lines
            .iter()
            .filter(|l| l.starts_with("request>uri "))
            .count(),
        1
    );
    // The path the regexp keeps is the route's own prefix.
    assert_eq!(
        api::routes::sales::apollo_fetch::NUMBERS_PATH,
        "/api/sales/apollo/numbers/",
        "the Caddyfile's Apollo pattern must follow the route"
    );
}
