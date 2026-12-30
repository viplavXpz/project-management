//! Process-level operations: serving with graceful shutdown, background-task tracking, request
//! logging and the container health check.

use std::future::Future;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, Response, StatusCode};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Notify;
use tower_http::classify::{ServerErrorsAsFailures, SharedClassifier};
use tower_http::trace::TraceLayer;
use tracing::Span;

// ---------------------------------------------------------------------------------------------
// Background tasks
// ---------------------------------------------------------------------------------------------

/// Counts spawned tasks so shutdown can give them a bounded grace period.
#[derive(Clone, Default)]
pub struct TaskTracker {
    inner: Arc<TrackerInner>,
}

#[derive(Default)]
struct TrackerInner {
    running: AtomicUsize,
    idle: Notify,
}

struct Running(Arc<TrackerInner>);

impl Drop for Running {
    fn drop(&mut self) {
        if self.0.running.fetch_sub(1, Ordering::AcqRel) == 1 {
            self.0.idle.notify_waiters();
        }
    }
}

impl TaskTracker {
    pub fn new() -> Self {
        Self::default()
    }

    /// Spawn `fut` on the runtime and count it until it finishes (or panics).
    pub fn spawn<F>(&self, fut: F)
    where
        F: Future<Output = ()> + Send + 'static,
    {
        self.inner.running.fetch_add(1, Ordering::AcqRel);
        let running = Running(self.inner.clone());
        tokio::spawn(async move {
            let _running = running;
            fut.await;
        });
    }

    /// How many tracked tasks are still running.
    pub fn running(&self) -> usize {
        self.inner.running.load(Ordering::Acquire)
    }

    /// Wait until every tracked task has finished, or `grace` has passed. True when all
    /// finished.
    pub async fn drain(&self, grace: Duration) -> bool {
        let wait = async {
            loop {
                let idle = self.inner.idle.notified();
                tokio::pin!(idle);
                idle.as_mut().enable();
                if self.running() == 0 {
                    return;
                }
                idle.await;
            }
        };
        tokio::time::timeout(grace, wait).await.is_ok()
    }
}

/// The process-wide tracker for work that outlives its request (message deliveries).
pub fn background() -> &'static TaskTracker {
    static TRACKER: LazyLock<TaskTracker> = LazyLock::new(TaskTracker::new);
    &TRACKER
}

// ---------------------------------------------------------------------------------------------
// Serving
// ---------------------------------------------------------------------------------------------

/// Resolves on Ctrl-C or (on Unix) SIGTERM, which `docker stop` sends.
pub async fn shutdown_signal() {
    let ctrl_c = async {
        if tokio::signal::ctrl_c().await.is_err() {
            std::future::pending::<()>().await;
        }
    };
    #[cfg(unix)]
    let term = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut s) => {
                s.recv().await;
            }
            Err(_) => std::future::pending::<()>().await,
        }
    };
    #[cfg(not(unix))]
    let term = std::future::pending::<()>();
    tokio::select! {
        () = ctrl_c => tracing::info!("Ctrl-C received: shutting down"),
        () = term => tracing::info!("SIGTERM received: shutting down"),
    }
}

/// Serve `app` until `shutdown` resolves, then stop accepting connections and let the
/// requests in flight finish (each is bounded by the request timeout).
pub async fn serve(
    listener: TcpListener,
    app: Router,
    shutdown: impl Future<Output = ()> + Send + 'static,
) -> std::io::Result<()> {
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown)
    .await
}

// ---------------------------------------------------------------------------------------------
// Request logs
// ---------------------------------------------------------------------------------------------

/// The polled health check, logged at DEBUG only (it runs every few seconds).
const HEALTH_PATH: &str = "/api/health";

/// The path as it may be logged: a secret carried in the path itself (Apollo's numbers
/// webhook token, `/api/sales/apollo/numbers/{token}`) is replaced by its placeholder.
/// Audit of 23 Dec (A12, SEC-4).
pub fn loggable_path(path: &str) -> std::borrow::Cow<'_, str> {
    use crate::routes::sales::apollo_fetch::NUMBERS_PATH;
    match path.strip_prefix(NUMBERS_PATH) {
        Some(rest) if !rest.is_empty() => format!("{NUMBERS_PATH}{{token}}").into(),
        _ => path.into(),
    }
}

fn request_span(req: &Request<Body>) -> Span {
    // The path only: query strings may carry values that do not belong in a log, and a path
    // that is itself a secret is masked.
    let path = loggable_path(req.uri().path());
    if path == HEALTH_PATH {
        tracing::debug_span!("health", method = %req.method(), path = %path)
    } else {
        // The ids are filled in once known (`log_user`, `log_person`): ids only, never words,
        // numbers or addresses.
        tracing::info_span!(
            "request",
            method = %req.method(),
            path = %path,
            user_id = tracing::field::Empty,
            person_id = tracing::field::Empty,
            error_code = tracing::field::Empty,
        )
    }
}

/// Name the signed-in caller on the request's log line.
pub fn log_user(user: uuid::Uuid) {
    Span::current().record("user_id", tracing::field::display(user));
}

/// Name the sales lead a request acts on, where its path does not say which.
pub fn log_person(person: uuid::Uuid) {
    Span::current().record("person_id", tracing::field::display(person));
}

/// The largest error body read for its code; a larger one is passed on unread.
const ERROR_BODY_MAX: u64 = 16 * 1024;

/// The code of a JSON error body (`{"error": "invalid_email", ...}`, else its `code`), as it may
/// be logged: a short word of lower-case letters, digits, `_` and `.` only, so nothing a person
/// typed (an address, a name, a number) can pass for one. The rest of the body never is.
pub fn error_code_of(body: &[u8]) -> Option<String> {
    let v: serde_json::Value = serde_json::from_slice(body).ok()?;
    let code = ["error", "code"]
        .iter()
        .find_map(|k| v.get(*k).and_then(serde_json::Value::as_str))?;
    let loggable = !code.is_empty()
        && code.len() <= 64
        && code
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '_' | '.'));
    loggable.then(|| code.to_string())
}

/// Every refused or failed request (`4xx`, `5xx`) names its error code on the request's log line
/// (`error_code`, 30 Dec: a rep's lead edit got `422` four times and the log could not say
/// why). Only the code is read from the body ([`error_code_of`]); the body goes on unchanged.
/// Inside the request log's span ([`trace_layer`]), outside every other layer, so every answer
/// is seen, whoever made it.
pub async fn log_error_code(
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    use axum::body::HttpBody;
    let res = next.run(req).await;
    let status = res.status();
    let json = res
        .headers()
        .get(axum::http::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.starts_with("application/json"));
    let small = res
        .body()
        .size_hint()
        .upper()
        .is_some_and(|n| n <= ERROR_BODY_MAX);
    if !(status.is_client_error() || status.is_server_error()) || !json || !small {
        return res;
    }
    let (parts, body) = res.into_parts();
    let Ok(bytes) = axum::body::to_bytes(body, ERROR_BODY_MAX as usize).await else {
        return Response::from_parts(parts, Body::empty());
    };
    if let Some(code) = error_code_of(&bytes) {
        Span::current().record("error_code", tracing::field::display(code));
    }
    Response::from_parts(parts, Body::from(bytes))
}

fn log_response(res: &Response<Body>, latency: Duration, span: &Span) {
    let status = res.status().as_u16();
    let latency_ms = u64::try_from(latency.as_millis()).unwrap_or(u64::MAX);
    let quiet = span.is_disabled() || span.metadata().is_some_and(|m| m.name() == "health");
    if quiet {
        tracing::debug!(status, latency_ms, "response");
    } else {
        tracing::info!(status, latency_ms, "response");
    }
}

/// Type of [`trace_layer`].
pub type AppTraceLayer = TraceLayer<
    SharedClassifier<ServerErrorsAsFailures>,
    fn(&Request<Body>) -> Span,
    (),
    fn(&Response<Body>, Duration, &Span),
>;

/// One INFO line per request: method, path (no query), status, latency in ms.
pub fn trace_layer() -> AppTraceLayer {
    TraceLayer::new_for_http()
        .make_span_with(request_span as fn(&Request<Body>) -> Span)
        .on_request(())
        .on_response(log_response as fn(&Response<Body>, Duration, &Span))
}

/// Status of a request cut off by the request timeout.
pub const TIMEOUT_STATUS: StatusCode = StatusCode::SERVICE_UNAVAILABLE;

// ---------------------------------------------------------------------------------------------
// Health check
// ---------------------------------------------------------------------------------------------

/// The address a local health check should call for the server bound at `bind_addr`
/// (`0.0.0.0:8080` is reached as `127.0.0.1:8080`).
pub fn local_addr_for(bind_addr: &str) -> String {
    match bind_addr.rsplit_once(':') {
        Some(("0.0.0.0", port)) => format!("127.0.0.1:{port}"),
        Some(("[::]", port)) => format!("[::1]:{port}"),
        _ => bind_addr.to_string(),
    }
}

/// `GET /api/health` on `addr` over plain HTTP/1.1; Ok only for a 200 within five seconds.
/// Used by the container health check (`api healthcheck`): the image has no curl.
pub async fn healthcheck(addr: &str) -> Result<(), String> {
    let check = async {
        let mut stream = TcpStream::connect(addr)
            .await
            .map_err(|e| format!("connect {addr}: {e}"))?;
        let req =
            format!("GET {HEALTH_PATH} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n");
        stream
            .write_all(req.as_bytes())
            .await
            .map_err(|e| format!("write: {e}"))?;
        let mut buf = Vec::with_capacity(512);
        stream
            .read_to_end(&mut buf)
            .await
            .map_err(|e| format!("read: {e}"))?;
        let head = String::from_utf8_lossy(&buf);
        let status_line = head.lines().next().unwrap_or_default();
        match status_line.split_whitespace().nth(1) {
            Some("200") => Ok(()),
            _ => Err(format!("unhealthy: {status_line:?}")),
        }
    };
    tokio::time::timeout(Duration::from_secs(5), check)
        .await
        .map_err(|_| "timed out".to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Default)]
    struct Captured(Arc<std::sync::Mutex<Vec<u8>>>);

    impl std::io::Write for Captured {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    /// The request's log line says who asked and which lead, once the handler knows.
    #[test]
    fn the_request_line_names_the_user_and_the_lead() {
        let out = Captured::default();
        let writer = out.clone();
        let subscriber = tracing_subscriber::fmt()
            .with_ansi(false)
            .with_writer(move || writer.clone())
            .finish();
        let (user, person) = (uuid::Uuid::from_u128(1), uuid::Uuid::from_u128(2));
        tracing::subscriber::with_default(subscriber, || {
            let req = Request::delete("/api/sales/timeline/0193")
                .body(Body::empty())
                .unwrap();
            let span = request_span(&req);
            span.in_scope(|| {
                log_user(user);
                log_person(person);
            });
            let res = Response::new(Body::empty());
            span.in_scope(|| log_response(&res, Duration::from_millis(3), &span));
        });
        let line = String::from_utf8(out.0.lock().unwrap().clone()).unwrap();
        assert!(line.contains(&format!("user_id={user}")), "{line}");
        assert!(line.contains(&format!("person_id={person}")), "{line}");
    }

    /// 30 Dec: a refusal's code reaches the request's log line; nothing else of its body does,
    /// and a value that is not a code (an address, a sentence) is never taken for one.
    #[test]
    fn a_refusals_code_and_only_its_code_is_logged() {
        assert_eq!(
            error_code_of(br#"{"error":"invalid_email","message":"anita@x.example is not valid"}"#)
                .as_deref(),
            Some("invalid_email")
        );
        assert_eq!(
            error_code_of(br#"{"code":"follow_up_date_required"}"#).as_deref(),
            Some("follow_up_date_required")
        );
        for not_a_code in [
            br#"{"error":"anita@x.example"}"#.as_slice(),
            br#"{"error":"Not valid"}"#,
            br#"{"error":"+919876501234"}"#,
            br#"{"error":""}"#,
            br#"{"message":"has_email"}"#,
            b"not json",
        ] {
            assert_eq!(error_code_of(not_a_code), None);
        }
    }

    /// The code shows on the request's own log line; the body reaches the caller unchanged.
    #[tokio::test]
    async fn the_request_line_names_the_error_code() {
        use axum::routing::patch;
        use tower::ServiceExt;
        let out = Captured::default();
        let writer = out.clone();
        let subscriber = tracing_subscriber::fmt()
            .with_ansi(false)
            .with_writer(move || writer.clone())
            .finish();
        let _guard = tracing::subscriber::set_default(subscriber);
        let app = Router::new()
            .route(
                "/api/sales/people/{id}",
                patch(|| async {
                    (
                        StatusCode::UNPROCESSABLE_ENTITY,
                        axum::Json(serde_json::json!({
                            "error": "invalid_email", "message": "anita@x.example"
                        })),
                    )
                }),
            )
            .layer(axum::middleware::from_fn(log_error_code))
            .layer(trace_layer());
        let res = app
            .oneshot(
                Request::patch("/api/sales/people/0193")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY);
        let body = axum::body::to_bytes(res.into_body(), 1024).await.unwrap();
        assert_eq!(error_code_of(&body).as_deref(), Some("invalid_email"));
        let line = String::from_utf8(out.0.lock().unwrap().clone()).unwrap();
        assert!(line.contains("error_code=invalid_email"), "{line}");
        assert!(line.contains("status=422"), "{line}");
        assert!(!line.contains("anita@"), "{line}");
    }

    /// A12: Apollo's webhook token never reaches the API's request log; other paths do as they are.
    #[test]
    fn the_apollo_token_is_masked_in_the_request_log() {
        assert_eq!(
            loggable_path("/api/sales/apollo/numbers/s3cr3t-T0ken_value"),
            "/api/sales/apollo/numbers/{token}"
        );
        assert_eq!(
            loggable_path("/api/sales/apollo/numbers/a/b"),
            "/api/sales/apollo/numbers/{token}"
        );
        for kept in [
            "/api/sales/apollo/numbers/",
            "/api/sales/people/0193",
            "/api/hooks/calls/exotel",
            "/api/health",
        ] {
            assert_eq!(loggable_path(kept), kept);
        }
    }
}
