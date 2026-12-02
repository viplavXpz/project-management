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
//! - A key is remembered for [`TTL`]. The store lives in the API process (one instance): a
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
/// Most keys held at once (the oldest are dropped first).
const MAX_ENTRIES: usize = 20_000;
/// Largest answer kept for replay.
const MAX_REPLAY_BODY: usize = 256 * 1024;
const HEADER: &str = "idempotency-key";

/// The create endpoints that honour the header: `POST` on these paths (with `{x}` as any one
/// segment).
const CREATE_PATHS: &[&str] = &[
    "/api/projects/{}/versions/{}/comments",
    "/api/projects/{}/versions/{}/logged-comments",
    "/api/projects/{}/versions",
    "/api/projects/{}/milestones",
    "/api/projects/{}/milestones/{}/tasks",
    "/api/projects/{}/delay-flags",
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
        body: Bytes,
    },
}

impl Entry {
    fn at(&self) -> Instant {
        match self {
            Entry::InFlight { at, .. } | Entry::Done { at, .. } => *at,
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

enum Begin {
    Fresh,
    Replay(Response),
    InProgress,
    Reused,
}

fn begin(key: &Key, fingerprint: [u8; 32]) -> Begin {
    let now = Instant::now();
    let mut map = lock();
    map.retain(|_, e| now.duration_since(e.at()) < TTL);
    if map.len() >= MAX_ENTRIES
        && let Some(oldest) = map
            .iter()
            .min_by_key(|(_, e)| e.at())
            .map(|(k, _)| k.clone())
    {
        map.remove(&oldest);
    }
    match map.get(key) {
        None => {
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

/// Frees the key when the request ends without an answer worth keeping (a refusal, a panic, a
/// timeout that drops the future).
struct Release<'a> {
    key: &'a Key,
    keep: bool,
}

impl Drop for Release<'_> {
    fn drop(&mut self) {
        if !self.keep {
            forget(self.key);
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
    let mut release = Release {
        key: &key,
        keep: false,
    };
    let res = next
        .run(Request::from_parts(parts, Body::from(bytes)))
        .await;
    if !res.status().is_success() {
        return res;
    }
    let (rparts, rbody) = res.into_parts();
    let Ok(rbytes) = to_bytes(rbody, MAX_REPLAY_BODY).await else {
        return refuse(StatusCode::INTERNAL_SERVER_ERROR, "internal_error");
    };
    lock().insert(
        key.clone(),
        Entry::Done {
            fingerprint,
            at: Instant::now(),
            status: rparts.status,
            content_type: rparts.headers.get(header::CONTENT_TYPE).cloned(),
            location: rparts.headers.get(header::LOCATION).cloned(),
            body: rbytes.clone(),
        },
    );
    release.keep = true;
    Response::from_parts(rparts, Body::from(rbytes))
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
}
