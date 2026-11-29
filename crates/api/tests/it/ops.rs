//! Process operations (review O-2, O-3, O-4, O-16): graceful shutdown, background-send grace,
//! the health-check subcommand, request logs and the request timeout.

use std::io::Write;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use api::ops::{self, TaskTracker};
use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode},
    routing::get,
};
use sqlx::PgPool;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tower::ServiceExt;

use crate::common::*;

async fn raw_get(addr: std::net::SocketAddr, path: &str) -> String {
    let mut s = TcpStream::connect(addr).await.unwrap();
    s.write_all(format!("GET {path} HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n").as_bytes())
        .await
        .unwrap();
    let mut out = String::new();
    s.read_to_string(&mut out).await.unwrap();
    out
}

#[tokio::test]
async fn shutdown_lets_the_request_in_flight_finish() {
    let app = Router::new().route(
        "/slow",
        get(|| async {
            tokio::time::sleep(Duration::from_millis(300)).await;
            "done"
        }),
    );
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    let server = tokio::spawn(ops::serve(listener, app, async {
        let _ = stopped.await;
    }));
    let request = tokio::spawn(raw_get(addr, "/slow"));
    tokio::time::sleep(Duration::from_millis(100)).await;
    stop.send(()).unwrap();
    let response = request.await.unwrap();
    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    assert!(response.ends_with("done"), "{response}");
    tokio::time::timeout(Duration::from_secs(5), server)
        .await
        .expect("server stops after the last request")
        .unwrap()
        .unwrap();
    // And no longer accepts connections.
    assert!(TcpStream::connect(addr).await.is_err());
}

#[tokio::test]
async fn background_tasks_get_a_bounded_grace() {
    let t = TaskTracker::new();
    let finished = Arc::new(Mutex::new(false));
    let f = finished.clone();
    t.spawn(async move {
        tokio::time::sleep(Duration::from_millis(50)).await;
        *f.lock().unwrap() = true;
    });
    assert_eq!(t.running(), 1);
    assert!(t.drain(Duration::from_secs(5)).await);
    assert!(*finished.lock().unwrap());
    assert_eq!(t.running(), 0);

    t.spawn(async {
        tokio::time::sleep(Duration::from_secs(60)).await;
    });
    let started = std::time::Instant::now();
    assert!(
        !t.drain(Duration::from_millis(100)).await,
        "grace is bounded"
    );
    assert!(started.elapsed() < Duration::from_secs(2));
    // Nothing running: returns at once.
    assert!(TaskTracker::new().drain(Duration::ZERO).await);
}

#[tokio::test]
async fn healthcheck_needs_a_200_from_the_health_route() {
    async fn start(status: StatusCode) -> std::net::SocketAddr {
        let app = Router::new().route("/api/health", get(move || async move { status }));
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(ops::serve(listener, app, std::future::pending()));
        addr
    }
    let up = start(StatusCode::OK).await;
    assert_eq!(ops::healthcheck(&up.to_string()).await, Ok(()));
    let down = start(StatusCode::INTERNAL_SERVER_ERROR).await;
    assert!(ops::healthcheck(&down.to_string()).await.is_err());
    // Nothing listening.
    let closed = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = closed.local_addr().unwrap();
    drop(closed);
    assert!(ops::healthcheck(&addr.to_string()).await.is_err());

    assert_eq!(ops::local_addr_for("0.0.0.0:8080"), "127.0.0.1:8080");
    assert_eq!(ops::local_addr_for("127.0.0.1:9000"), "127.0.0.1:9000");
}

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
async fn every_request_is_logged_at_info_without_its_query(pool: PgPool) {
    let h = harness(pool).await;
    let out = Captured::default();
    let writer = out.clone();
    let subscriber = tracing_subscriber::fmt()
        .json()
        .flatten_event(true)
        .with_current_span(true)
        .with_max_level(tracing::Level::INFO)
        .with_writer(move || writer.clone())
        .finish();
    let _guard = tracing::subscriber::set_default(subscriber);

    let res = h
        .app
        .clone()
        .oneshot(
            Request::get("/api/projects?token=secret-value")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    // The polled health check stays out of the INFO log.
    h.app
        .clone()
        .oneshot(Request::get("/api/health").body(Body::empty()).unwrap())
        .await
        .unwrap();

    let text = String::from_utf8(out.0.lock().unwrap().clone()).unwrap();
    let lines: Vec<serde_json::Value> = text
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .filter(|v: &serde_json::Value| v["message"] == "response")
        .collect();
    assert_eq!(lines.len(), 1, "{text}");
    let line = &lines[0];
    assert_eq!(line["level"], "INFO");
    assert_eq!(line["status"], 401);
    assert!(line["latency_ms"].is_u64());
    assert_eq!(line["span"]["method"], "GET");
    assert_eq!(line["span"]["path"], "/api/projects");
    assert!(!text.contains("secret-value"), "{text}");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_request_running_past_the_timeout_is_cut_off(pool: PgPool) {
    let h = harness_with(pool, |c| c.request_timeout_secs = 1).await;
    let asha = h.admin_user().await;
    let s = h.session_for(asha).await;
    // Hold a lock the request will wait on, longer than the timeout.
    let mut blocker = h.db.admin.begin().await.unwrap();
    sqlx::query("lock table app.projects in access exclusive mode")
        .execute(&mut *blocker)
        .await
        .unwrap();
    let started = std::time::Instant::now();
    let res = h
        .get("/api/projects", Some(&format!("xp_session={s}")))
        .await;
    assert_eq!(res.status(), ops::TIMEOUT_STATUS);
    assert!(started.elapsed() < Duration::from_secs(5));
    blocker.rollback().await.unwrap();
}
