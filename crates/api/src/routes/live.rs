//! `GET /api/live`: the server-sent events stream (Plan 7 S6; D21–D25).
//!
//! ```text
//! retry: 3000
//! event: hello   data {"cursor":"h.<n>"}
//! id: h.<from>   event: change   data {"t":"<topic>","p":"<project>|null","s":"<subject>|null"}
//! id: h.<to>     event: sync     data {}
//! event: ping    data {}                         every 25 s
//! event: reset | access | signed_out             data {}
//! ```
//!
//! - **Resume:** `?after=h.<n>` or `Last-Event-ID`. The stream subscribes to the hub first,
//!   then catches up from the cursor (at most 5,000 hints, else `reset`), then follows the
//!   hub, skipping hints below its cursor, so nothing is missed and nothing is repeated
//!   within a stream. Each batch's changes carry the batch's start cursor and the closing
//!   `sync` its end, so a stream cut mid-batch resumes at the start of that batch.
//! - **Re-authorisation:** the subscription is rebuilt from the session and a fresh principal
//!   every 60 s and at once on an `access` hint for the person (`event: access`). A session
//!   that is gone or expired, or a person who can no longer get in: `event: signed_out`, and
//!   the stream ends.
//! - **Ping** is a named event, not an SSE comment: `EventSource` never surfaces comments, and
//!   the browser's 45 s watchdog has to see something.
//! - Mounted outside the request timeout (`crate::build_app`); 10 streams per person, 2,000
//!   per process (`503 live_busy`).

use std::convert::Infallible;

use auth::session::SessionToken;
use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::sse::{Event, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use db::tx::with_user;
use domain::ids::ProjectId;
use domain::principal::Principal;
use serde::Deserialize;
use serde_json::json;
use tokio::sync::{broadcast, mpsc};
use tokio_stream::wrappers::ReceiverStream;
use utoipa::IntoParams;

use crate::extract::{Authed, SessionPrincipal, principal_for_session};
use crate::live::filter::{self, Subscription};
use crate::live::{self, Hint, HubEvent, ReadOutcome, cursor_str, parse_cursor};
use crate::{AppState, cookies, error::ApiError};

pub fn router() -> Router<AppState> {
    Router::new().route("/api/live", get(live_stream))
}

#[derive(Debug, Deserialize, IntoParams)]
pub struct LiveQuery {
    /// Resume after this cursor (`h.<n>`, from the last `sync`); `Last-Event-ID` also works.
    pub after: Option<String>,
}

/// The live stream of hints for the signed-in person.
#[utoipa::path(
    get, path = "/api/live", tag = "live",
    params(LiveQuery),
    responses(
        (status = 200, description = "A text/event-stream of hints (hello, change, sync, reset, access, signed_out; a ping event every 25 s)", content_type = "text/event-stream", body = String),
        (status = 401, description = "No valid session (signed_out)"),
        (status = 503, description = "Too many open streams in this process (live_busy)")
    ),
    security(("session" = []))
)]
pub async fn live_stream(
    State(state): State<AppState>,
    Authed(principal): Authed,
    headers: HeaderMap,
    Query(q): Query<LiveQuery>,
) -> Result<Response, ApiError> {
    // Authed found an unexpired session for this cookie; re-authorisation re-reads it.
    let token_hash = cookies::get(&headers, &state.config.session_cookie_name)
        .and_then(|v| SessionToken::decode(&v))
        .map(|t| t.hash())
        .ok_or(ApiError::SignedOut)?;
    let hub = state.live.clone();
    // S-9: streams count against the person signed in: a preview against the Admin, never
    // against the client being previewed (whose own streams it must not close).
    let Ok(guard) = hub.register(principal.preview_of.unwrap_or(principal.user_id)) else {
        return Ok((
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({ "error": "live_busy" })),
        )
            .into_response());
    };
    let (rx, horizon) = hub.subscribe().await?;
    let subscription = subscription_for(&state, &principal).await?;
    let after = q.after.or_else(|| {
        headers
            .get("last-event-id")
            .and_then(|v| v.to_str().ok())
            .map(str::to_string)
    });

    let (out, body) = mpsc::channel::<Result<Event, Infallible>>(64);
    tokio::spawn(async move {
        let stream = Stream {
            state,
            token_hash,
            subscription,
            out,
            cursor: horizon,
        };
        stream.run(rx, after, guard).await;
    });
    let mut res = Sse::new(ReceiverStream::new(body)).into_response();
    // No proxy buffering (nginx-style; Caddy flushes event streams itself).
    res.headers_mut()
        .insert("x-accel-buffering", header::HeaderValue::from_static("no"));
    Ok(res)
}

/// The projects of the person's studio their database view shows (forced RLS), for
/// [`filter::subscription`].
async fn candidates(state: &AppState, p: &Principal) -> Result<Vec<ProjectId>, ApiError> {
    let studio = p.studio_id.as_uuid();
    let ids: Vec<uuid::Uuid> = with_user(&state.db, p.user_id, async |c| {
        sqlx::query_scalar("select id from app.projects where studio_id = $1")
            .bind(studio)
            .fetch_all(c)
            .await
    })
    .await?;
    Ok(ids.into_iter().map(ProjectId).collect())
}

async fn subscription_for(state: &AppState, p: &Principal) -> Result<Subscription, ApiError> {
    Ok(filter::subscription(p, &candidates(state, p).await?))
}

enum Reauth {
    Ok,
    SignedOut,
}

struct Stream {
    state: AppState,
    token_hash: [u8; 32],
    subscription: Subscription,
    out: mpsc::Sender<Result<Event, Infallible>>,
    cursor: u64,
}

/// The client went away.
struct Gone;

fn change(h: &Hint, id: u64) -> Event {
    let data = json!({
        "t": h.topic,
        "p": h.project.map(|p| p.as_uuid()),
        "s": h.subject,
    });
    Event::default()
        .id(cursor_str(id))
        .event("change")
        .data(data.to_string())
}

fn hello(cursor: u64) -> Event {
    Event::default()
        .event("hello")
        .data(json!({ "cursor": cursor_str(cursor) }).to_string())
}

fn named(name: &str) -> Event {
    Event::default().event(name).data("{}")
}

impl Stream {
    async fn send(&self, e: Event) -> Result<(), Gone> {
        self.out.send(Ok(e)).await.map_err(|_| Gone)
    }

    async fn reset(&mut self, cursor: u64) -> Result<(), Gone> {
        self.cursor = cursor;
        self.send(named("reset").id(cursor_str(cursor))).await
    }

    /// Rebuild the subscription from the session and a fresh principal.
    async fn reauth(&mut self) -> Reauth {
        let now = self.state.clock.now();
        let session = match db::sessions::find(&self.state.db, &self.token_hash, now).await {
            Ok(Some(s)) => s,
            Ok(None) => return Reauth::SignedOut,
            Err(e) => {
                // Keep the current subscription; the next check tries again.
                tracing::warn!(error = %e, "live: re-authorisation failed");
                return Reauth::Ok;
            }
        };
        let principal = match principal_for_session(&self.state, &session).await {
            Ok(SessionPrincipal::Ok(p)) => p,
            Ok(SessionPrincipal::Gone | SessionPrincipal::WrongStudio) => {
                return Reauth::SignedOut;
            }
            Err(e) => {
                tracing::warn!(error = %e, "live: re-authorisation failed");
                return Reauth::Ok;
            }
        };
        match subscription_for(&self.state, &principal).await {
            Ok(s) => self.subscription = s,
            Err(e) => tracing::warn!(error = %e, "live: re-authorisation failed"),
        }
        Reauth::Ok
    }

    /// Send a batch's visible hints (those at or above the cursor) and its `sync`. An `access`
    /// hint for this person re-authorises first (and is sent as `event: access`); a hint for a
    /// project the person may newly reach re-authorises once before deciding.
    async fn deliver(&mut self, from: u64, to: u64, hints: &[Hint]) -> Result<bool, Gone> {
        if to <= self.cursor {
            return Ok(true);
        }
        let start = from.max(self.cursor);
        let fresh: Vec<&Hint> = hints.iter().filter(|h| h.txid >= self.cursor).collect();
        let access = fresh
            .iter()
            .any(|h| filter::is_own_access(&self.subscription, h));
        let new_project = fresh
            .iter()
            .any(|h| filter::may_be_new_project(&self.subscription, h));
        if access || new_project {
            if let Reauth::SignedOut = self.reauth().await {
                self.send(named("signed_out")).await?;
                return Ok(false);
            }
            if access {
                self.send(named("access")).await?;
            }
        }
        for h in fresh {
            if h.topic == live::Topic::Access {
                continue;
            }
            if filter::visible(&self.subscription, h) {
                self.send(change(h, start)).await?;
            }
        }
        self.cursor = to;
        self.send(named("sync").id(cursor_str(to))).await?;
        Ok(true)
    }

    /// Catch up from the requested cursor. `Ok(false)`: the stream ended.
    async fn catch_up(&mut self, after: Option<String>) -> Result<bool, Gone> {
        let Some(raw) = after else {
            self.send(hello(self.cursor)).await?;
            return Ok(true);
        };
        let subscribed_at = self.cursor;
        let Some(from) = parse_cursor(&raw) else {
            self.send(hello(subscribed_at)).await?;
            self.reset(subscribed_at).await?;
            return Ok(true);
        };
        let limit = usize::try_from(self.state.live.timing().catch_up).unwrap_or(usize::MAX);
        // Read until the hub's horizon at subscription is reached: from there on every hint
        // is on the receiver. `live_read` stops early at its limit, so this may take several
        // reads.
        let mut hints = Vec::new();
        let mut to = from;
        let caught_up = loop {
            match live::read(&self.state.db, to, limit as i64 + 1).await {
                // A cursor from the future (another database) cannot be trusted.
                Ok(ReadOutcome::Batch(b)) if b.to < to => break false,
                Ok(ReadOutcome::Batch(b)) => {
                    hints.extend(b.hints);
                    if hints.len() > limit {
                        break false;
                    }
                    let moved = b.to > to;
                    to = b.to;
                    if !moved || to >= subscribed_at {
                        break true;
                    }
                }
                // Pruned: the browser refetches everything.
                Ok(ReadOutcome::TooOld { .. }) => break false,
                Err(e) => {
                    tracing::warn!(error = %e, "live: catch-up failed");
                    break false;
                }
            }
        };
        if !caught_up {
            self.send(hello(subscribed_at)).await?;
            self.reset(subscribed_at).await?;
            return Ok(true);
        }
        self.send(hello(from)).await?;
        self.cursor = from;
        self.deliver(from, to, &hints).await
    }

    async fn run(
        mut self,
        mut rx: broadcast::Receiver<HubEvent>,
        after: Option<String>,
        guard: crate::live::hub::StreamGuard,
    ) {
        let _ = self.serve(&mut rx, after, &guard).await;
    }

    async fn serve(
        &mut self,
        rx: &mut broadcast::Receiver<HubEvent>,
        after: Option<String>,
        guard: &crate::live::hub::StreamGuard,
    ) -> Result<(), Gone> {
        let hub = self.state.live.clone();
        let timing = hub.timing().clone();
        let mut stop = hub.stopped();
        self.send(Event::default().retry(std::time::Duration::from_millis(3000)))
            .await?;
        if !self.catch_up(after).await? {
            return Ok(());
        }
        let start = tokio::time::Instant::now();
        let mut ping = tokio::time::interval_at(start + timing.ping, timing.ping);
        let mut reauth = tokio::time::interval_at(start + timing.reauth, timing.reauth);
        ping.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        reauth.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            if *stop.borrow() {
                return Ok(());
            }
            tokio::select! {
                biased;
                _ = stop.changed() => return Ok(()),
                () = guard.closed.notified() => {
                    // RACE-5: tell the tab why, so it waits until it is looked at again
                    // instead of reconnecting at once and evicting another tab in a loop.
                    let _ = self.send(named("replaced")).await;
                    return Ok(());
                }
                r = rx.recv() => match r {
                    Ok(HubEvent::Batch(b)) => {
                        if !self.deliver(b.from, b.to, &b.hints).await? {
                            return Ok(());
                        }
                    }
                    Ok(HubEvent::Reset) | Err(broadcast::error::RecvError::Lagged(_)) => {
                        let c = hub.horizon();
                        self.reset(c).await?;
                    }
                    Err(broadcast::error::RecvError::Closed) => return Ok(()),
                },
                _ = reauth.tick() => {
                    if let Reauth::SignedOut = self.reauth().await {
                        self.send(named("signed_out")).await?;
                        return Ok(());
                    }
                }
                _ = ping.tick() => self.send(named("ping")).await?,
            }
        }
    }
}

/// This module's slice of the OpenAPI contract (merged in `crate::openapi`).
#[derive(utoipa::OpenApi)]
#[openapi(paths(live_stream))]
pub struct Doc;
