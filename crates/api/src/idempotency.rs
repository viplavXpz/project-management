//! `Idempotency-Key` on the create endpoints (RACE-6).
//!
//! A double click, a retry after a dropped connection or a flaky proxy used to create the same
//! comment, version, milestone, task or delay flag twice. A client that sends an
//! `Idempotency-Key` header with one of the creates below gets the first answer again for the
//! same key and the same request, instead of a second row.
//!
//! - The key is scoped to the signed-in person: `(user, key)`.
//! - Same key, same method, path and body: the first answer (status, `Location`, body) is
//!   replayed with `Idempotent-Replay: true`. Same key while the first request is still
//!   running: `409 request_in_progress`. Same key with a different request:
//!   `422 idempotency_key_reused`.
//! - Only a successful (2xx) answer is kept; a refusal frees the key so the person can fix the
//!   request and send it again.
//! - A request with a key runs to its end even when the caller goes away (XSEC-9): the work may
//!   already be committed, so the key must keep its answer for the retry.
//! - An answer too large to keep is not made again either: `409 already_saved`.
//! - A key is remembered for [`TTL`]. Each person has at most [`MAX_PER_USER`] and all of them
//!   together at most [`MAX_BYTES`] of answers; the oldest finished ones go first, the person's
//!   own before anyone else's, and never one still running. The store lives in the API process (one instance): a
//!   restart forgets keys, which only matters for a retry that straddles a deploy.
//! - Requests without the header behave exactly as before. A malformed key is
//!   `400 invalid_request` (`field: idempotency_key`).

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use axum::{
    Json,
    body::{Body, Bytes, to_bytes},
    extract::Request,
    http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
};
use serde_json::json;
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::preview_guard::SessionCtx;
use crate::security::JSON_BODY_LIMIT;

/// How long a key is remembered.
pub const TTL: Duration = Duration::from_secs(15 * 60);
/// Most keys held at once.
const MAX_ENTRIES: usize = 20_000;
/// Most keys held for one person.
const MAX_PER_USER: usize = 200;
/// Most bytes of answers held at once.
const MAX_BYTES: usize = 32 * 1024 * 1024;
/// Largest answer kept for replay.
const MAX_REPLAY_BODY: usize = 256 * 1024;
const HEADER: &str = "idempotency-key";

/// The create endpoints that honour the header: `POST` on these paths (with `{x}` as any one
/// segment).
const CREATE_PATHS: &[&str] = &[
    "/api/projects/{}/versions/{}/comments",
    "/api/projects/{}/versions/{}/logged-comments",
    "/api/projects/{}/versions/{}/logged-comments/bulk",
    "/api/projects/{}/record",
    "/api/projects/{}/versions",
    "/api/projects/{}/milestones",
    "/api/projects/{}/milestones/{}/tasks",
    "/api/projects/{}/delay-flags",
    // A hand-logged outcome (CRM feedback, 14 Dec): a retried save is the same outcome.
    "/api/sales/people/{}/status",
    "/api/sales/people/{}/notes",
];

/// Whether `path` is one of [`CREATE_PATHS`].
pub fn is_create_path(path: &str) -> bool {
    let segs: Vec<&str> = path.trim_end_matches('/').split('/').collect();
    CREATE_PATHS.iter().any(|pat| {
        let want: Vec<&str> = pat.split('/').collect();
        want.len() == segs.len()
            && want
                .iter()
                .zip(&segs)
                .all(|(w, s)| if *w == "{}" { !s.is_empty() } else { w == s })
    })
}

enum Entry {
    InFlight {
        fingerprint: [u8; 32],
        at: Instant,
    },
    Done {
        fingerprint: [u8; 32],
        at: Instant,
        status: StatusCode,
        content_type: Option<HeaderValue>,
        location: Option<HeaderValue>,
        /// `None`: too large to keep.
        body: Option<Bytes>,
    },
}

impl Entry {
    fn at(&self) -> Instant {
        match self {
            Entry::InFlight { at, .. } | Entry::Done { at, .. } => *at,
        }
    }

    fn done(&self) -> bool {
        matches!(self, Entry::Done { .. })
    }

    fn bytes(&self) -> usize {
        match self {
            Entry::Done { body: Some(b), .. } => b.len(),
            _ => 0,
        }
    }
}

type Key = (Uuid, String);

fn store() -> &'static Mutex<HashMap<Key, Entry>> {
    static STORE: OnceLock<Mutex<HashMap<Key, Entry>>> = OnceLock::new();
    STORE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn lock() -> std::sync::MutexGuard<'static, HashMap<Key, Entry>> {
    store().lock().unwrap_or_else(|e| e.into_inner())
}

/// Drop the oldest finished entry that `pick` accepts; `false` when there is none.
fn evict(map: &mut HashMap<Key, Entry>, pick: impl Fn(&Key) -> bool) -> bool {
    let oldest = map
        .iter()
        .filter(|(k, e)| e.done() && pick(k))
        .min_by_key(|(_, e)| e.at())
        .map(|(k, _)| k.clone());
    oldest.is_some_and(|k| map.remove(&k).is_some())
}

/// Make room for one more entry of `user` with an answer of `bytes`.
fn make_room(map: &mut HashMap<Key, Entry>, user: Uuid, bytes: usize) {
    while map.keys().filter(|k| k.0 == user).count() >= MAX_PER_USER && evict(map, |k| k.0 == user)
    {
    }
    while map.len() >= MAX_ENTRIES && evict(map, |_| true) {}
    while map.values().map(Entry::bytes).sum::<usize>() + bytes > MAX_BYTES
        && (evict(map, |k| k.0 == user) || evict(map, |_| true))
    {}
}

enum Begin {
    Fresh,
    Replay(Response),
    InProgress,
    Reused,
}

fn begin(key: &Key, fingerprint: [u8; 32]) -> Begin {
    let now = Instant::now();
    let mut map = lock();
    map.retain(|_, e| !e.done() || now.duration_since(e.at()) < TTL);
    match map.get(key) {
        None => {
            make_room(&mut map, key.0, 0);
            map.insert(
                key.clone(),
                Entry::InFlight {
                    fingerprint,
                    at: now,
                },
            );
            Begin::Fresh
        }
        Some(Entry::InFlight { fingerprint: f, .. }) => {
            if *f == fingerprint {
                Begin::InProgress
            } else {
                Begin::Reused
            }
        }
        Some(Entry::Done {
            fingerprint: f,
            status,
            content_type,
            location,
            body,
            ..
        }) => {
            if *f != fingerprint {
                return Begin::Reused;
            }
            let Some(body) = body else {
                return Begin::Replay(refuse(StatusCode::CONFLICT, "already_saved"));
            };
            let mut res = Response::new(Body::from(body.clone()));
            *res.status_mut() = *status;
            if let Some(ct) = content_type {
                res.headers_mut().insert(header::CONTENT_TYPE, ct.clone());
            }
            if let Some(l) = location {
                res.headers_mut().insert(header::LOCATION, l.clone());
            }
            res.headers_mut().insert(
                HeaderName::from_static("idempotent-replay"),
                HeaderValue::from_static("true"),
            );
            Begin::Replay(res)
        }
    }
}

fn forget(key: &Key) {
    lock().remove(key);
}

/// Frees the key when the request ends without an answer worth keeping (a refusal, a panic).
struct Release {
    key: Key,
    keep: bool,
}

impl Drop for Release {
    fn drop(&mut self) {
        if !self.keep {
            forget(&self.key);
        }
    }
}

fn valid_key(headers: &HeaderMap) -> Option<Result<String, ()>> {
    let raw = headers.get(HEADER)?;
    let Ok(text) = raw.to_str() else {
        return Some(Err(()));
    };
    let ok = (8..=100).contains(&text.len())
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b':'));
    Some(if ok { Ok(text.to_string()) } else { Err(()) })
}

fn refuse(status: StatusCode, code: &str) -> Response {
    (status, Json(json!({ "error": code }))).into_response()
}

/// The middleware: inside the session context, outside every handler.
pub async fn layer(req: Request, next: Next) -> Response {
    if req.method() != Method::POST || !is_create_path(req.uri().path()) {
        return next.run(req).await;
    }
    let key = match valid_key(req.headers()) {
        None => return next.run(req).await,
        Some(Err(())) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "error": "invalid_request", "field": "idempotency_key" })),
            )
                .into_response();
        }
        Some(Ok(k)) => k,
    };
    let Some(user) = req.extensions().get::<SessionCtx>().map(|s| s.0.user_id) else {
        // Not signed in: the handler answers `signed_out`; nothing to remember.
        return next.run(req).await;
    };
    let (parts, body) = req.into_parts();
    let Ok(bytes) = to_bytes(body, JSON_BODY_LIMIT).await else {
        return refuse(StatusCode::PAYLOAD_TOO_LARGE, "too_large");
    };
    let mut h = Sha256::new();
    h.update(parts.method.as_str().as_bytes());
    h.update([0]);
    h.update(parts.uri.path().as_bytes());
    h.update([0]);
    h.update(&bytes);
    let fingerprint: [u8; 32] = h.finalize().into();
    let key = (user.as_uuid(), key);
    match begin(&key, fingerprint) {
        Begin::Replay(res) => return res,
        Begin::InProgress => return refuse(StatusCode::CONFLICT, "request_in_progress"),
        Begin::Reused => return refuse(StatusCode::UNPROCESSABLE_ENTITY, "idempotency_key_reused"),
        Begin::Fresh => {}
    }
    let release = Release { key, keep: false };
    let run = run(
        Request::from_parts(parts, Body::from(bytes)),
        next,
        release,
        fingerprint,
    );
    // Its own task: the caller going away (or the request timeout) must not drop the handler
    // between its commit and the answer the retry needs.
    match tokio::spawn(tracing::Instrument::in_current_span(run)).await {
        Ok(res) => res,
        Err(e) if e.is_panic() => std::panic::resume_unwind(e.into_panic()),
        Err(_) => refuse(StatusCode::INTERNAL_SERVER_ERROR, "internal_error"),
    }
}

async fn run(req: Request, next: Next, mut release: Release, fingerprint: [u8; 32]) -> Response {
    let res = next.run(req).await;
    if !res.status().is_success() {
        return res;
    }
    let (rparts, rbody) = res.into_parts();
    // Created: from here on the key is never freed, whatever happens to the answer.
    release.keep = true;
    let rbytes = to_bytes(rbody, usize::MAX).await.ok();
    let keep = rbytes.clone().filter(|b| b.len() <= MAX_REPLAY_BODY);
    {
        let mut map = lock();
        map.remove(&release.key);
        make_room(&mut map, release.key.0, keep.as_ref().map_or(0, Bytes::len));
        map.insert(
            release.key.clone(),
            Entry::Done {
                fingerprint,
                at: Instant::now(),
                status: rparts.status,
                content_type: rparts.headers.get(header::CONTENT_TYPE).cloned(),
                location: rparts.headers.get(header::LOCATION).cloned(),
                body: keep,
            },
        );
    }
    match rbytes {
        Some(b) => Response::from_parts(rparts, Body::from(b)),
        None => refuse(StatusCode::CONFLICT, "already_saved"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn create_paths_match_by_shape() {
        for yes in [
            "/api/projects/p1/versions",
            "/api/projects/p1/versions/v1/comments",
            "/api/projects/p1/versions/v1/logged-comments",
            "/api/projects/p1/milestones",
            "/api/projects/p1/milestones/m1/tasks",
            "/api/projects/p1/delay-flags",
            "/api/sales/people/s1/status",
            "/api/sales/people/s1/notes",
        ] {
            assert!(is_create_path(yes), "{yes}");
        }
        for no in [
            "/api/projects",
            "/api/projects/p1/milestones/reorder/x",
            "/api/projects/p1/versions/v1",
            "/api/projects/p1/plan/send",
            "/api/projects//versions",
        ] {
            assert!(!is_create_path(no), "{no}");
        }
    }

    fn done(body: usize, at: Instant) -> Entry {
        Entry::Done {
            fingerprint: [0; 32],
            at,
            status: StatusCode::CREATED,
            content_type: None,
            location: None,
            body: Some(Bytes::from(vec![0; body])),
        }
    }

    /// XSEC-9: one person fills up their own share, never anyone else's, and nothing evicts a
    /// request that is still running.
    #[test]
    fn eviction_is_per_person_and_spares_running_requests() {
        let t = Instant::now();
        let (a, b) = (Uuid::now_v7(), Uuid::now_v7());
        let mut map = HashMap::new();
        map.insert((b, "theirs".to_string()), done(10, t));
        let fingerprint = [0; 32];
        map.insert(
            (a, "running".to_string()),
            Entry::InFlight { fingerprint, at: t },
        );
        for i in 0..(MAX_PER_USER * 2) {
            make_room(&mut map, a, 10);
            let at = t + Duration::from_millis(i as u64 + 1);
            map.insert((a, format!("k{i}")), done(10, at));
        }
        assert_eq!(map.keys().filter(|k| k.0 == a).count(), MAX_PER_USER);
        assert!(map.contains_key(&(a, "running".to_string())));
        assert!(map.contains_key(&(b, "theirs".to_string())));
        assert!(!map.contains_key(&(a, "k0".to_string())));
        // Bytes: the person's own answers go first.
        for i in 0..200 {
            make_room(&mut map, a, MAX_REPLAY_BODY);
            map.insert((a, format!("big{i}")), done(MAX_REPLAY_BODY, t));
        }
        assert!(map.values().map(Entry::bytes).sum::<usize>() <= MAX_BYTES);
        assert!(map.contains_key(&(b, "theirs".to_string())));
    }

    fn app(size: usize, runs: std::sync::Arc<std::sync::atomic::AtomicUsize>) -> axum::Router {
        use std::sync::atomic::Ordering;
        let create = move || {
            let runs = runs.clone();
            async move {
                tokio::time::sleep(Duration::from_millis(50)).await;
                runs.fetch_add(1, Ordering::SeqCst);
                tokio::time::sleep(Duration::from_millis(50)).await;
                (StatusCode::CREATED, "x".repeat(size))
            }
        };
        axum::Router::new()
            .route("/api/projects/{id}/milestones", axum::routing::post(create))
            .layer(axum::middleware::from_fn(layer))
    }

    fn request(user: Uuid) -> Request {
        let mut req = Request::post("/api/projects/p1/milestones")
            .header(HEADER, "click-0001")
            .body(Body::from("{}"))
            .unwrap();
        req.extensions_mut()
            .insert(SessionCtx(db::sessions::SessionRow {
                session_id: Uuid::now_v7(),
                studio_id: domain::ids::StudioId(Uuid::now_v7()),
                user_id: domain::ids::UserId(user),
                preview_target: None,
                preview_role: None,
                expires_at: chrono::Utc::now(),
                last_seen_at: chrono::Utc::now(),
            }));
        req
    }

    /// XSEC-9: the caller goes away while the handler works; the retry gets its answer.
    #[tokio::test]
    async fn a_dropped_request_still_finishes_once() {
        use tower::ServiceExt;
        let runs = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let app = app(5, runs.clone());
        let user = Uuid::now_v7();
        let cut = tokio::time::timeout(
            Duration::from_millis(75),
            app.clone().oneshot(request(user)),
        )
        .await;
        assert!(cut.is_err(), "the caller gave up first");
        let early = app.clone().oneshot(request(user)).await.unwrap();
        assert_eq!(early.status(), StatusCode::CONFLICT);
        tokio::time::sleep(Duration::from_millis(150)).await;
        let retry = app.clone().oneshot(request(user)).await.unwrap();
        assert_eq!(retry.status(), StatusCode::CREATED);
        assert_eq!(retry.headers()["idempotent-replay"], "true");
        assert_eq!(runs.load(std::sync::atomic::Ordering::SeqCst), 1);
    }

    /// XSEC-9: an answer too large to keep is delivered, and the retry does not create again.
    #[tokio::test]
    async fn an_oversized_answer_is_not_made_twice() {
        use tower::ServiceExt;
        let runs = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let app = app(MAX_REPLAY_BODY + 1, runs.clone());
        let user = Uuid::now_v7();
        let first = app.clone().oneshot(request(user)).await.unwrap();
        assert_eq!(first.status(), StatusCode::CREATED);
        let retry = app.clone().oneshot(request(user)).await.unwrap();
        assert_eq!(retry.status(), StatusCode::CONFLICT);
        assert_eq!(runs.load(std::sync::atomic::Ordering::SeqCst), 1);
    }
}
