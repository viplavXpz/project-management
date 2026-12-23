//! Calling (lane C, design §8.1, §8.3, §8.7): calls, the calling setup and the provider's
//! callbacks. Path prefixes: `/api/sales/calls`, `/api/sales/calling`, `/api/hooks/calls`,
//! `/api/sales/settings/calling`, and the person's Calls tab `/api/sales/people/{id}/calls`.
//!
//! - The server starts every call (`POST /api/sales/calls`); the browser only registers the
//!   softphone, answers its own leg and hangs up.
//! - A call's result comes from the provider's own record, read by background jobs
//!   (`calling.sync_result`): after the start, after the browser saw the hang-up, and after each
//!   provider callback. It never depends on the rep's tab staying open.
//! - Exotel's callbacks are not signed: the `key` in the address is compared in constant time,
//!   and nothing in a callback is trusted; it only makes us read the call again.
//! - Provider callbacks have no session: they run in the sales system context, which only this
//!   module and the WhatsApp module may open.

use axum::{
    Json, Router,
    body::Bytes,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use chrono::{DateTime, Utc};
use db::audit::{self, AuditEntry};
use db::sales::calling::{self as calling_db, CallState, softphones};
use db::sales::calls::{self as calls_db, CallResult, CallRow, Direction, NewCall};
use db::sales::{access, inbox, people, settings as settings_db, with_system};
use db::tx::with_user;
use domain::capability::Cap;
use domain::ids::{StudioId, UserId};
use domain::sales::calling::settings::{
    CallingCountries, CallingCountriesKey, RetentionMonths, RetentionMonthsKey, RingSettings,
    RingSettingsKey,
};
use domain::sales::calling::{CallPerson, CallPhone, WhyNot, may_call};
use domain::sales::ids::{SalesCallId, SalesPersonId};
use domain::sales::inbox::Channel;
use domain::sales::wrapup::CallSource;
use providers::calls::{CallError, StartCall};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use subtle::ConstantTimeEq;
use uuid::Uuid;

use super::SalesUser;
use crate::sales_jobs::calls as call_jobs;
use crate::{AppState, error::ApiError};

pub fn router() -> Router<AppState> {
    let r = Router::new()
        .route("/api/sales/calls", post(start_call))
        .route("/api/sales/calls/pending-wrap-up", get(pending_wrap_up))
        .route("/api/sales/calls/{id}", get(get_call))
        .route("/api/sales/calls/{id}/ended", post(ended))
        .route("/api/sales/calls/{id}/caller", get(caller))
        .route("/api/sales/calls/{id}/recording", get(recording))
        .route("/api/sales/people/{id}/calls", get(person_calls))
        .route("/api/sales/calling/config", get(config))
        .route("/api/sales/calling/ready", post(ready))
        .route("/api/sales/calling/users", get(users))
        .route(
            "/api/sales/calling/users/{user_id}",
            axum::routing::put(set_user),
        )
        .route(
            "/api/sales/calling/users/{user_id}/provision",
            post(provision),
        )
        .route(
            "/api/sales/settings/calling",
            get(get_settings).put(put_settings),
        )
        .route("/api/hooks/calls/exotel", post(hook))
        .route("/api/hooks/calls/exotel/route", get(route));
    #[cfg(feature = "test-endpoints")]
    let r = r.merge(dev::router());
    r
}

// ---------------------------------------------------------------------------------------------
// Shapes
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct StartCallBody {
    pub person_id: Uuid,
    pub phone_id: Uuid,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct StartedCall {
    pub call_id: Uuid,
    /// The provider's id of the call (the browser matches its own leg with it).
    pub provider_call_id: Option<String>,
}

/// Why a call did not start, in plain words: `409` for a rule (`do_not_contact`,
/// `invalid_number`, `country_not_enabled`, `calling_off`, `call_in_progress`,
/// `wrap_up_pending`), `502` when the provider refused (`provider_refused`) or could not be
/// reached (`provider_unavailable`).
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct CallRefusal {
    pub code: String,
    pub message: String,
}

fn refusal(status: StatusCode, code: &str, message: &str) -> Response {
    (
        status,
        Json(CallRefusal {
            code: code.into(),
            message: message.into(),
        }),
    )
        .into_response()
}

fn why_not(w: WhyNot) -> Response {
    refusal(StatusCode::CONFLICT, w.code(), w.message())
}

const UNAVAILABLE: &str = "Could not reach the calling service. Try again in a moment.";

fn provider_error(e: CallError) -> Response {
    match &e {
        CallError::Refused(m) => tracing::warn!(reason = %m, "calling provider refused"),
        CallError::Transient(m) => tracing::warn!(reason = %m, "calling provider unavailable"),
        CallError::NotConfigured => {}
        CallError::StaleUser => tracing::warn!("calling provider has a stale user mapping"),
    }
    match e {
        CallError::Refused(m) => refusal(StatusCode::BAD_GATEWAY, "provider_refused", &m),
        CallError::StaleUser => {
            refusal(StatusCode::BAD_GATEWAY, "provider_refused", &e.to_string())
        }
        CallError::Transient(_) => {
            refusal(StatusCode::BAD_GATEWAY, "provider_unavailable", UNAVAILABLE)
        }
        CallError::NotConfigured => refusal(
            StatusCode::CONFLICT,
            "calling_not_configured",
            "Calling is not set up for the studio yet.",
        ),
    }
}

/// A call as the rep's browser follows it.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct CallView {
    pub id: Uuid,
    pub person_id: Option<Uuid>,
    /// `out` or `in`.
    pub direction: String,
    pub number_e164: String,
    /// `starting` (the provider has not taken it yet), `ringing` (going on), `ended`.
    pub state: String,
    /// `answered`, `no_answer`, `busy`, `declined`, `failed`, `missed`; null until known.
    pub result: Option<String>,
    pub duration_s: Option<i32>,
    pub talk_s: Option<i32>,
    pub started_at: DateTime<Utc>,
    pub wrapped_up: bool,
}

impl From<&CallRow> for CallView {
    fn from(c: &CallRow) -> Self {
        let state = if c.result.is_some() {
            "ended"
        } else if c.provider_call_id.is_none() && c.direction == "out" {
            "starting"
        } else {
            "ringing"
        };
        CallView {
            id: c.id,
            person_id: c.person_id,
            direction: c.direction.clone(),
            number_e164: c.number_e164.clone(),
            state: state.into(),
            result: c.result.clone(),
            duration_s: c.duration_s,
            talk_s: c.talk_s,
            started_at: c.started_at,
            wrapped_up: c.wrapped_up_at.is_some(),
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Calls
// ---------------------------------------------------------------------------------------------

enum Begin {
    Same {
        call_id: Uuid,
        provider_call_id: Option<String>,
    },
    Start {
        id: SalesCallId,
        to: String,
        rep_user: String,
    },
    No(WhyNot),
}

#[utoipa::path(
    post, path = "/api/sales/calls", tag = "sales",
    security(("session" = [])),
    request_body = StartCallBody,
    responses(
        (status = 201, body = StartedCall),
        (status = 404, description = "not_found"),
        (status = 409, body = CallRefusal),
        (status = 502, body = CallRefusal)
    )
)]
async fn start_call(
    State(state): State<AppState>,
    SalesUser(p): SalesUser,
    body: Result<Json<StartCallBody>, axum::extract::rejection::JsonRejection>,
) -> Result<Response, ApiError> {
    if p.preview_of.is_some() {
        return Err(ApiError::PreviewReadOnly);
    }
    let Json(b) = body.map_err(ApiError::bad_json)?;
    let now = state.clock.now();
    let me = p.user_id;
    let studio = p.studio_id;
    let provider = state.sales.calls.provider.clone();
    let provider_name = provider.as_ref().map(|pr| pr.name().to_string());
    let begin = with_user(&state.db, me, async |c| {
        let person = people::person(c, SalesPersonId(b.person_id))
            .await?
            .ok_or(ApiError::NotFound)?;
        let phone = people::phones(c, person.person_id())
            .await?
            .into_iter()
            .find(|ph| ph.id == b.phone_id)
            .ok_or(ApiError::NotFound)?;
        calling_db::lock_rep(c, me).await?;
        if let Some(row) = calling_db::recent_start(c, me, &phone.e164, now).await? {
            return Ok::<_, ApiError>(Begin::Same {
                call_id: row.id,
                provider_call_id: row.provider_call_id,
            });
        }
        let countries = effective(c, studio).await?;
        let mut rep = softphones::rep_calling(c, me, now).await?;
        if provider.is_none() {
            rep.enabled = false;
        }
        let check = may_call(
            &CallPerson {
                id: person.id,
                do_not_contact: person.do_not_contact,
            },
            &CallPhone {
                e164: phone.e164.clone(),
                valid: phone.callable(),
            },
            &countries,
            &rep,
        );
        if let Err(w) = check {
            return Ok(Begin::No(w));
        }
        let id = calls_db::start(
            c,
            &NewCall {
                studio,
                person: Some(person.person_id()),
                rep: me,
                direction: Direction::Out,
                source: CallSource::Browser,
                number_e164: phone.e164.clone(),
                provider: provider_name.clone(),
                provider_call_id: None,
                started_at: now,
            },
        )
        .await?;
        // Calling back answers a missed call: it leaves the Inbox.
        inbox::clear(c, person.person_id(), Channel::Call, now).await?;
        // The safety check: the result is read even if nothing else ever asks.
        call_jobs::enqueue_sync(
            c,
            studio,
            id,
            0,
            "start",
            now + chrono::Duration::seconds(60),
        )
        .await?;
        Ok(Begin::Start {
            id,
            to: phone.e164,
            rep_user: rep.provider_user.unwrap_or_default(),
        })
    })
    .await?;
    let (id, to, rep_user) = match begin {
        Begin::No(w) => return Ok(why_not(w)),
        Begin::Same {
            call_id,
            provider_call_id,
        } => {
            return Ok((
                StatusCode::CREATED,
                Json(StartedCall {
                    call_id,
                    provider_call_id,
                }),
            )
                .into_response());
        }
        Begin::Start { id, to, rep_user } => (id, to, rep_user),
    };
    let Some(provider) = provider else {
        return Ok(why_not(WhyNot::CallingOff));
    };
    let asked = provider
        .start_call(&StartCall {
            rep_user,
            to_e164: to,
            our_call_id: id.as_uuid().to_string(),
        })
        .await;
    match asked {
        Ok(started) => {
            let sid = started.provider_call_id.clone();
            with_user(&state.db, me, async |c| {
                calling_db::set_provider_call(c, id, sid.as_deref(), &started.raw).await
            })
            .await?;
            Ok((
                StatusCode::CREATED,
                Json(StartedCall {
                    call_id: id.as_uuid(),
                    provider_call_id: sid,
                }),
            )
                .into_response())
        }
        Err(CallError::Transient(e)) => {
            // The provider may have placed it anyway: keep the call, as failed.
            tracing::warn!(call = %id.as_uuid(), "sales call start: provider unavailable: {e}");
            with_user(&state.db, me, async |c| {
                calls_db::finish(
                    c,
                    id,
                    &CallResult {
                        result: "failed".into(),
                        answered_at: None,
                        ended_at: Some(now),
                        duration_s: None,
                        talk_s: None,
                        provider_raw: Some(json!({ "start_error": "unavailable" })),
                    },
                )
                .await
            })
            .await?;
            Ok(provider_error(CallError::Transient(e)))
        }
        Err(e) => {
            // Refused: it never rang anyone, so it is not a call.
            with_user(&state.db, me, async |c| calling_db::discard(c, id).await).await?;
            Ok(provider_error(e))
        }
    }
}

/// The call when it is the caller's (Ruling C2, narrowed by review finding S2):
/// - their own call, while they still see its person under their own access (a person handed
///   over to another rep is gone from every route, this one too);
/// - an incoming call ringing their phone, only while it is not over (the ring card).
///
/// Anything else is 404.
async fn mine(
    state: &AppState,
    me: UserId,
    studio: StudioId,
    id: Uuid,
) -> Result<(CallRow, Option<CallState>), ApiError> {
    let found = with_system(&state.db, studio, async |c| {
        let Some(call) = calls_db::get(c, SalesCallId(id)).await? else {
            return Ok::<_, sqlx::Error>(None);
        };
        let st = calling_db::state(c, SalesCallId(id)).await?;
        Ok(Some((call, st)))
    })
    .await?;
    let Some((call, st)) = found else {
        return Err(ApiError::NotFound);
    };
    if call.rep_id == Some(me.as_uuid()) {
        if let Some(person) = call.person_id {
            let seen = with_user(&state.db, me, async |c| {
                people::person(c, SalesPersonId(person)).await
            })
            .await?;
            if seen.is_none() {
                return Err(ApiError::NotFound);
            }
        }
        return Ok((call, st));
    }
    let ringing_me = call.rep_id.is_none()
        && call.result.is_none()
        && st.as_ref().and_then(|s| s.rung_user_id) == Some(me.as_uuid());
    if ringing_me {
        Ok((call, st))
    } else {
        Err(ApiError::NotFound)
    }
}

#[utoipa::path(
    get, path = "/api/sales/calls/{id}", tag = "sales",
    security(("session" = [])),
    params(("id" = Uuid, Path)),
    responses((status = 200, body = CallView), (status = 404, description = "not_found"))
)]
async fn get_call(
    State(state): State<AppState>,
    SalesUser(p): SalesUser,
    Path(id): Path<Uuid>,
) -> Result<Json<CallView>, ApiError> {
    let (call, _) = mine(&state, p.user_id, p.studio_id, id).await?;
    Ok(Json(CallView::from(&call)))
}

#[utoipa::path(
    post, path = "/api/sales/calls/{id}/ended", tag = "sales",
    security(("session" = [])),
    params(("id" = Uuid, Path)),
    responses((status = 200, body = CallView), (status = 404, description = "not_found"))
)]
async fn ended(
    State(state): State<AppState>,
    SalesUser(p): SalesUser,
    Path(id): Path<Uuid>,
) -> Result<Json<CallView>, ApiError> {
    if p.preview_of.is_some() {
        return Err(ApiError::PreviewReadOnly);
    }
    let (call, _) = mine(&state, p.user_id, p.studio_id, id).await?;
    let now = state.clock.now();
    let studio = p.studio_id;
    if call.result.is_none() {
        with_system(&state.db, studio, async |c| {
            call_jobs::enqueue_sync(c, studio, SalesCallId(id), 0, "ended", now).await?;
            call_jobs::enqueue_sync(
                c,
                studio,
                SalesCallId(id),
                0,
                "ended",
                now + chrono::Duration::seconds(30),
            )
            .await
        })
        .await?;
    }
    Ok(Json(CallView::from(&call)))
}

#[utoipa::path(
    get, path = "/api/sales/calls/pending-wrap-up", tag = "sales",
    security(("session" = [])),
    responses((status = 200, body = Vec<CallView>))
)]
async fn pending_wrap_up(
    State(state): State<AppState>,
    SalesUser(p): SalesUser,
) -> Result<Json<Vec<CallView>>, ApiError> {
    let me = p.user_id;
    let rows = with_user(&state.db, me, async |c| {
        calling_db::pending_wrap_up(c, me).await
    })
    .await?;
    Ok(Json(rows.iter().map(CallView::from).collect()))
}

/// Who is calling, for the incoming call's card.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct CallerView {
    pub person_id: Option<Uuid>,
    /// The person's name, or "Unknown caller".
    pub name: String,
    pub company_name: Option<String>,
    /// The status's key.
    pub status: Option<String>,
    /// The status's shown code.
    pub status_code: Option<String>,
    /// The status's name.
    pub status_label: Option<String>,
    pub last_note: Option<String>,
    pub number_e164: String,
    pub known: bool,
}

#[utoipa::path(
    get, path = "/api/sales/calls/{id}/caller", tag = "sales",
    security(("session" = [])),
    params(("id" = Uuid, Path)),
    responses((status = 200, body = CallerView), (status = 404, description = "not_found"))
)]
async fn caller(
    State(state): State<AppState>,
    SalesUser(p): SalesUser,
    Path(id): Path<Uuid>,
) -> Result<Json<CallerView>, ApiError> {
    let (call, _) = mine(&state, p.user_id, p.studio_id, id).await?;
    let info = match call.person_id {
        None => None,
        Some(person) => {
            with_system(&state.db, p.studio_id, async |c| {
                let names = db::sales::people::status_names(c).await?;
                Ok::<_, sqlx::Error>(
                    calling_db::inbound::caller(c, person)
                        .await?
                        .map(|i| (names.code(&i.status), names.label(&i.status), i)),
                )
            })
            .await?
        }
    };
    Ok(Json(match info {
        Some((status_code, status_label, i)) => CallerView {
            status_code: Some(status_code),
            status_label: Some(status_label),
            person_id: Some(i.person_id),
            known: !i.name.starts_with(calling_db::inbound::UNKNOWN_CALLER),
            name: i.name,
            company_name: i.company_name,
            status: Some(i.status),
            last_note: i.last_note,
            number_e164: call.number_e164,
        },
        None => CallerView {
            person_id: None,
            name: calling_db::inbound::UNKNOWN_CALLER.into(),
            company_name: None,
            status: None,
            status_code: None,
            status_label: None,
            last_note: None,
            number_e164: call.number_e164,
            known: false,
        },
    }))
}

// ---------------------------------------------------------------------------------------------
// Recordings and the Calls tab
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct RecordingUrl {
    /// A signed address, valid 5 minutes.
    pub url: String,
}

#[utoipa::path(
    get, path = "/api/sales/calls/{id}/recording", tag = "sales",
    security(("session" = [])),
    params(("id" = Uuid, Path)),
    responses((status = 200, body = RecordingUrl), (status = 404, description = "not_found"))
)]
async fn recording(
    State(state): State<AppState>,
    SalesUser(p): SalesUser,
    Path(id): Path<Uuid>,
) -> Result<Json<RecordingUrl>, ApiError> {
    let me = p.user_id;
    let all = domain::can::can(&p, Cap::SalesRecordingsAll, None);
    let now = state.clock.now();
    let preview_of = p.preview_of;
    let found = with_user(&state.db, me, async |c| {
        let Some(call) = calls_db::get(c, SalesCallId(id)).await? else {
            return Ok::<_, ApiError>(None);
        };
        if call.rep_id != Some(me.as_uuid()) && !all {
            return Ok(None);
        }
        let Some(att) = calling_db::recordings::of_call(c, SalesCallId(id)).await? else {
            return Ok(None);
        };
        audit::record(
            c,
            AuditEntry {
                actor: Some(me),
                preview_of,
                action: "sales.recording.played",
                target_type: "sales_call",
                target_id: Some(id),
                data: json!({ "person": call.person_id }),
                at: now,
            },
        )
        .await?;
        Ok(Some(att))
    })
    .await?;
    let att = found.ok_or(ApiError::NotFound)?;
    let signed = state
        .storage
        .presign_get(
            &att.object_key,
            std::time::Duration::from_secs(5 * 60),
            now,
            &att.content_type,
            storage::Disposition::Inline,
        )
        .await
        .map_err(|e| {
            tracing::error!("recording: could not sign: {e}");
            ApiError::Internal("recording_url")
        })?;
    Ok(Json(RecordingUrl { url: signed.url }))
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
pub struct CallsPage {
    /// The `next_cursor` of the previous page.
    pub cursor: Option<String>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct PersonCall {
    pub id: Uuid,
    pub rep_id: Option<Uuid>,
    pub rep_name: Option<String>,
    pub direction: String,
    pub source: String,
    pub number_e164: String,
    pub result: Option<String>,
    pub started_at: DateTime<Utc>,
    pub duration_s: Option<i32>,
    pub talk_s: Option<i32>,
    /// `ready` (it can be played), `waiting` (on its way) or `none`.
    pub recording: String,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct PersonCalls {
    pub calls: Vec<PersonCall>,
    pub next_cursor: Option<String>,
}

const CALLS_PAGE: i64 = 25;

#[utoipa::path(
    get, path = "/api/sales/people/{id}/calls", tag = "sales",
    security(("session" = [])),
    params(("id" = Uuid, Path), CallsPage),
    responses((status = 200, body = PersonCalls), (status = 404, description = "not_found"))
)]
async fn person_calls(
    State(state): State<AppState>,
    SalesUser(p): SalesUser,
    Path(id): Path<Uuid>,
    Query(q): Query<CallsPage>,
) -> Result<Json<PersonCalls>, ApiError> {
    let before = match q.cursor.as_deref() {
        None | Some("") => None,
        Some(c) => Some(parse_cursor(c).ok_or(ApiError::InvalidRequest)?),
    };
    let me = p.user_id;
    let rows = with_user(&state.db, me, async |c| {
        if people::person(c, SalesPersonId(id)).await?.is_none() {
            return Err(ApiError::NotFound);
        }
        Ok(calling_db::person_calls(c, id, before, CALLS_PAGE + 1).await?)
    })
    .await?;
    let more = rows.len() as i64 > CALLS_PAGE;
    let calls: Vec<PersonCall> = rows
        .into_iter()
        .take(CALLS_PAGE as usize)
        .map(|r| PersonCall {
            id: r.id,
            rep_id: r.rep_id,
            rep_name: r.rep_name,
            direction: r.direction,
            source: r.source,
            number_e164: r.number_e164,
            result: r.result,
            started_at: r.started_at,
            duration_s: r.duration_s,
            talk_s: r.talk_s,
            recording: r.recording,
        })
        .collect();
    let next_cursor = more
        .then(|| {
            calls
                .last()
                .map(|c| format!("{}_{}", c.started_at.timestamp_micros(), c.id))
        })
        .flatten();
    Ok(Json(PersonCalls { calls, next_cursor }))
}

fn parse_cursor(s: &str) -> Option<(DateTime<Utc>, Uuid)> {
    let (at, id) = s.split_once('_')?;
    Some((
        DateTime::<Utc>::from_timestamp_micros(at.parse().ok()?)?,
        id.parse().ok()?,
    ))
}

// ---------------------------------------------------------------------------------------------
// The rep's phone
// ---------------------------------------------------------------------------------------------

/// What the browser softphone needs. Read from the provider for the signed-in rep only, per
/// request, never stored.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct SoftphoneLoginView {
    pub user_name: String,
    pub auth_user: String,
    pub sip_domain: String,
    pub wss_host: String,
    pub display_name: String,
    pub secret: String,
    pub port: String,
    pub security: String,
    pub sip_id: String,
}

/// Is browser calling on for `p`: the server is set up, and the calling admin switched it on
/// (and set it up) for them. The `/api/me` flag that spares the web a `/calling/config` 404.
pub async fn calling_on(
    state: &AppState,
    p: &domain::principal::Principal,
) -> Result<bool, ApiError> {
    if !state.sales.calls.on() || !domain::can::can(p, Cap::SalesUse, None) {
        return Ok(false);
    }
    let me = p.user_id;
    let row = with_user(&state.db, me, async |c| softphones::get(c, me).await).await?;
    Ok(row.is_some_and(|r| r.enabled && r.user_id == me.as_uuid() && r.provider_user.is_some()))
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct CallingConfig {
    /// Browser calling is on for the caller. `false` (with no `login`) when the server is not
    /// set up for calling or the caller's calling is not switched on.
    pub enabled: bool,
    pub login: Option<SoftphoneLoginView>,
    /// Country codes browser calling is on for (`+91`).
    pub countries: Vec<String>,
}

#[utoipa::path(
    get, path = "/api/sales/calling/config", tag = "sales",
    security(("session" = [])),
    responses(
        (status = 200, body = CallingConfig, description = "`enabled: false` when calling is off for the caller"),
        (status = 404, description = "not_found: the caller has no sales role"),
        (status = 502, body = CallRefusal)
    )
)]
async fn config(
    State(state): State<AppState>,
    SalesUser(p): SalesUser,
) -> Result<Response, ApiError> {
    let me = p.user_id;
    let studio = p.studio_id;
    let (row, countries) = with_user(&state.db, me, async |c| {
        let row = softphones::get(c, me).await?;
        let countries = CallingCountries(effective(c, studio).await?);
        Ok::<_, sqlx::Error>((row, countries))
    })
    .await?;
    let off = |countries: Vec<String>| {
        Json(CallingConfig {
            enabled: false,
            login: None,
            countries,
        })
        .into_response()
    };
    let Some(provider) = state.sales.calls.provider.clone() else {
        return Ok(off(countries.0));
    };
    let Some(user) = row
        .filter(|r| r.enabled && r.user_id == me.as_uuid())
        .and_then(|r| r.provider_user)
    else {
        return Ok(off(countries.0));
    };
    match provider.softphone_login(&user).await {
        Ok(l) => Ok(Json(CallingConfig {
            enabled: true,
            login: Some(SoftphoneLoginView {
                user_name: l.user_name,
                auth_user: l.auth_user,
                sip_domain: l.sip_domain,
                wss_host: l.wss_host,
                display_name: l.display_name,
                secret: l.secret,
                port: l.port,
                security: l.security,
                sip_id: l.sip_id,
            }),
            countries: countries.0,
        })
        .into_response()),
        Err(e) => Ok(provider_error(e)),
    }
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct ReadyBody {
    /// The phone tab registered (true) or went away (false).
    pub ready: bool,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ReadyView {
    pub ready_until: Option<DateTime<Utc>>,
}

#[utoipa::path(
    post, path = "/api/sales/calling/ready", tag = "sales",
    security(("session" = [])),
    request_body = ReadyBody,
    responses((status = 200, body = ReadyView), (status = 404, description = "calling is off"))
)]
async fn ready(
    State(state): State<AppState>,
    SalesUser(p): SalesUser,
    body: Result<Json<ReadyBody>, axum::extract::rejection::JsonRejection>,
) -> Result<Json<ReadyView>, ApiError> {
    if p.preview_of.is_some() {
        return Err(ApiError::PreviewReadOnly);
    }
    let Json(b) = body.map_err(ApiError::bad_json)?;
    let now = state.clock.now();
    let until = b
        .ready
        .then(|| now + chrono::Duration::minutes(softphones::READY_MINUTES));
    let changed = with_user(&state.db, p.user_id, async |c| {
        softphones::ready(c, until, now).await
    })
    .await?;
    if !changed {
        return Err(ApiError::NotFound);
    }
    Ok(Json(ReadyView { ready_until: until }))
}

// ---------------------------------------------------------------------------------------------
// Calling setup (sales.calling_admin)
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct CallingUser {
    pub user_id: Uuid,
    pub name: String,
    pub email: Option<String>,
    /// Set up at the provider.
    pub provisioned: bool,
    pub enabled: bool,
    pub ready: bool,
    pub mobile: Option<String>,
    /// A plain note from the last set-up.
    pub warning: Option<String>,
}

fn calling_user(
    rep: &access::RepRef,
    row: Option<&softphones::SoftphoneRow>,
    now: DateTime<Utc>,
) -> CallingUser {
    CallingUser {
        user_id: rep.user_id.as_uuid(),
        name: rep.name.clone(),
        email: rep.email.clone(),
        provisioned: row.is_some_and(|r| r.provider_user.is_some()),
        enabled: row.is_some_and(|r| r.enabled),
        ready: row.is_some_and(|r| r.enabled && r.ready_until.is_some_and(|t| t > now)),
        mobile: row.and_then(|r| r.mobile_e164.clone()),
        warning: row.and_then(|r| r.warning.clone()),
    }
}

#[utoipa::path(
    get, path = "/api/sales/calling/users", tag = "sales",
    security(("session" = [])),
    responses((status = 200, body = Vec<CallingUser>), (status = 404, description = "not_found"))
)]
async fn users(
    State(state): State<AppState>,
    user: SalesUser,
) -> Result<Json<Vec<CallingUser>>, ApiError> {
    user.require(Cap::SalesCallingAdmin)?;
    let p = user.0;
    let now = state.clock.now();
    let studio = p.studio_id;
    let (reps, rows) = with_user(&state.db, p.user_id, async |c| {
        Ok::<_, sqlx::Error>((
            access::sales_reps(c, studio).await?,
            softphones::list(c, studio).await?,
        ))
    })
    .await?;
    Ok(Json(
        reps.iter()
            .map(|r| {
                let row = rows.iter().find(|s| s.user_id == r.user_id.as_uuid());
                calling_user(r, row, now)
            })
            .collect(),
    ))
}

/// The rep (of this studio's sales reps) the setup is about.
async fn rep_of(
    state: &AppState,
    p: &domain::principal::Principal,
    user: Uuid,
) -> Result<access::RepRef, ApiError> {
    let studio = p.studio_id;
    let reps = with_user(&state.db, p.user_id, async |c| {
        access::sales_reps(c, studio).await
    })
    .await?;
    reps.into_iter()
        .find(|r| r.user_id.as_uuid() == user)
        .ok_or(ApiError::NotFound)
}

#[utoipa::path(
    post, path = "/api/sales/calling/users/{user_id}/provision", tag = "sales",
    security(("session" = [])),
    params(("user_id" = Uuid, Path)),
    responses(
        (status = 200, body = CallingUser),
        (status = 404, description = "not_found"),
        (status = 409, body = CallRefusal),
        (status = 502, body = CallRefusal)
    )
)]
async fn provision(
    State(state): State<AppState>,
    user: SalesUser,
    Path(user_id): Path<Uuid>,
) -> Result<Response, ApiError> {
    user.require(Cap::SalesCallingAdmin)?;
    let p = user.0;
    if p.preview_of.is_some() {
        return Err(ApiError::PreviewReadOnly);
    }
    let rep = rep_of(&state, &p, user_id).await?;
    let Some(provider) = state.sales.calls.provider.clone() else {
        return Ok(provider_error(CallError::NotConfigured));
    };
    let Some(email) = rep.email.clone() else {
        return Err(ApiError::Unprocessable("no_email"));
    };
    // A rep set up before keeps the user id at Exotel they were set up with: it may be an
    // alias (`name+calls@...`), not the rep's email, and setting up again must not undo that.
    let existing = with_user(&state.db, p.user_id, async |c| {
        softphones::get(c, rep.user_id).await
    })
    .await?
    .and_then(|r| r.provider_user);
    let exotel_user = existing.unwrap_or(email);
    let mut set_up = provider.provision_user(&exotel_user, &rep.name).await;
    // Exotel's mapping for the id points at a deleted user and cannot be removed (its DELETE
    // answers 410): set the rep up once more under their `+calls` address.
    if set_up == Err(CallError::StaleUser)
        && let Some(alias) = calls_alias(&exotel_user)
    {
        set_up = provider.provision_user(&alias, &rep.name).await;
    }
    let made = match set_up {
        Ok(m) => m,
        Err(e) => return Ok(provider_error(e)),
    };
    let now = state.clock.now();
    let studio = p.studio_id;
    let row = with_user(&state.db, p.user_id, async |c| {
        let row = softphones::provisioned(
            c,
            studio,
            rep.user_id,
            &made.provider_user,
            made.sip_id.as_deref(),
            made.warning.as_deref(),
            now,
        )
        .await?;
        audit::record(
            c,
            AuditEntry {
                actor: Some(p.user_id),
                preview_of: None,
                action: "sales.calling_user_provisioned",
                target_type: "sales_softphone",
                target_id: Some(rep.user_id.as_uuid()),
                data: json!({ "browser_only": made.browser_only }),
                at: now,
            },
        )
        .await?;
        Ok::<_, sqlx::Error>(row)
    })
    .await?;
    Ok(Json(calling_user(&rep, Some(&row), now)).into_response())
}

/// `name+calls@domain` for `name@domain`; none when `user` is that already, or no address.
fn calls_alias(user: &str) -> Option<String> {
    let (local, domain) = user.split_once('@')?;
    (!local.ends_with("+calls")).then(|| format!("{local}+calls@{domain}"))
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct SetCallingUser {
    pub enabled: bool,
    /// The rep's own mobile, the last step of an incoming call. Absent: unchanged; empty:
    /// removed.
    #[serde(default)]
    pub mobile: Option<String>,
}

#[utoipa::path(
    put, path = "/api/sales/calling/users/{user_id}", tag = "sales",
    security(("session" = [])),
    params(("user_id" = Uuid, Path)),
    request_body = SetCallingUser,
    responses(
        (status = 200, body = CallingUser),
        (status = 404, description = "not_found"),
        (status = 422, description = "invalid_mobile")
    )
)]
async fn set_user(
    State(state): State<AppState>,
    user: SalesUser,
    Path(user_id): Path<Uuid>,
    body: Result<Json<SetCallingUser>, axum::extract::rejection::JsonRejection>,
) -> Result<Json<CallingUser>, ApiError> {
    user.require(Cap::SalesCallingAdmin)?;
    let p = user.0;
    if p.preview_of.is_some() {
        return Err(ApiError::PreviewReadOnly);
    }
    let Json(b) = body.map_err(ApiError::bad_json)?;
    let rep = rep_of(&state, &p, user_id).await?;
    let mobile: Option<Option<String>> = match b.mobile.as_deref().map(str::trim) {
        None => None,
        Some("") => Some(None),
        Some(raw) => Some(Some(
            domain::sales::phone::parse_phone(raw, Some("IN"))
                .map_err(|_| ApiError::Unprocessable("invalid_mobile"))?
                .e164,
        )),
    };
    let now = state.clock.now();
    let studio = p.studio_id;
    let row = with_user(&state.db, p.user_id, async |c| {
        let row = softphones::set(
            c,
            studio,
            rep.user_id,
            b.enabled,
            mobile.as_ref().map(|m| m.as_deref()),
            now,
        )
        .await?;
        audit::record(
            c,
            AuditEntry {
                actor: Some(p.user_id),
                preview_of: None,
                action: "sales.calling_user_changed",
                target_type: "sales_softphone",
                target_id: Some(rep.user_id.as_uuid()),
                data: json!({ "enabled": b.enabled, "mobile_changed": mobile.is_some() }),
                at: now,
            },
        )
        .await?;
        Ok::<_, sqlx::Error>(row)
    })
    .await?;
    Ok(Json(calling_user(&rep, Some(&row), now)))
}

/// The country codes browser calling is on for now: the list, India only while calling abroad
/// is off (22 Dec 2026).
async fn effective(
    c: &mut sqlx::PgConnection,
    studio: domain::ids::StudioId,
) -> Result<Vec<String>, sqlx::Error> {
    let countries = settings_db::get::<CallingCountriesKey>(c, studio).await?;
    let abroad =
        settings_db::get::<domain::sales::calling::settings::CallingAbroadKey>(c, studio).await?;
    Ok(domain::sales::calling::settings::effective_countries(
        &countries.0,
        abroad.0,
    ))
}

/// The calling settings (studio).
#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct CallingSettingsView {
    /// Country codes browser calling is on for, each `+<digits>`.
    pub countries: Vec<String>,
    /// "Call abroad from the browser" (22 Dec 2026): off, a non-Indian number gets "Call with
    /// your phone" whatever `countries` says. Absent when sent: left as it is.
    #[serde(default)]
    pub abroad: Option<bool>,
    /// Recordings are deleted after this many months.
    pub retention_months: u32,
    pub ring: RingSettings,
    /// The server settings (environment variable names, never values) calling needs and does
    /// not have; empty when calling is set up. Ignored when sent.
    #[serde(default)]
    pub missing_on_server: Vec<String>,
}

fn missing_on_server(state: &AppState) -> Vec<String> {
    state
        .sales
        .calls
        .missing
        .iter()
        .map(|k| k.to_string())
        .collect()
}

#[utoipa::path(
    get, path = "/api/sales/settings/calling", tag = "sales",
    security(("session" = [])),
    responses((status = 200, body = CallingSettingsView), (status = 404, description = "not_found"))
)]
async fn get_settings(
    State(state): State<AppState>,
    user: SalesUser,
) -> Result<Json<CallingSettingsView>, ApiError> {
    user.require(Cap::SalesCallingAdmin)?;
    let studio = user.0.studio_id;
    let v = with_user(&state.db, user.0.user_id, async |c| {
        Ok::<_, sqlx::Error>(CallingSettingsView {
            countries: settings_db::get::<CallingCountriesKey>(c, studio).await?.0,
            abroad: Some(
                settings_db::get::<domain::sales::calling::settings::CallingAbroadKey>(c, studio)
                    .await?
                    .0,
            ),
            retention_months: settings_db::get::<RetentionMonthsKey>(c, studio).await?.0,
            ring: settings_db::get::<RingSettingsKey>(c, studio).await?,
            missing_on_server: missing_on_server(&state),
        })
    })
    .await?;
    Ok(Json(v))
}

fn valid_code(c: &str) -> bool {
    let digits = c.strip_prefix('+').unwrap_or("");
    (1..=3).contains(&digits.len())
        && digits.bytes().all(|b| b.is_ascii_digit())
        && !digits.starts_with('0')
}

#[utoipa::path(
    put, path = "/api/sales/settings/calling", tag = "sales",
    security(("session" = [])),
    request_body = CallingSettingsView,
    responses(
        (status = 200, body = CallingSettingsView),
        (status = 404, description = "not_found"),
        (status = 422, description = "invalid_country, invalid_retention or invalid_ring")
    )
)]
async fn put_settings(
    State(state): State<AppState>,
    user: SalesUser,
    body: Result<Json<CallingSettingsView>, axum::extract::rejection::JsonRejection>,
) -> Result<Json<CallingSettingsView>, ApiError> {
    user.require(Cap::SalesCallingAdmin)?;
    let p = user.0;
    if p.preview_of.is_some() {
        return Err(ApiError::PreviewReadOnly);
    }
    let Json(mut b) = body.map_err(ApiError::bad_json)?;
    b.countries = b.countries.iter().map(|c| c.trim().to_string()).collect();
    b.countries.dedup();
    if !b.countries.iter().all(|c| valid_code(c)) {
        return Err(ApiError::Unprocessable("invalid_country"));
    }
    if !(1..=120).contains(&b.retention_months) {
        return Err(ApiError::Unprocessable("invalid_retention"));
    }
    let r = b.ring;
    if !(5..=120).contains(&r.owner_seconds)
        || !(5..=120).contains(&r.other_seconds)
        || r.others > 10
    {
        return Err(ApiError::Unprocessable("invalid_ring"));
    }
    let studio = p.studio_id;
    let me = p.user_id;
    with_user(&state.db, me, async |c| {
        settings_db::put::<CallingCountriesKey>(
            c,
            studio,
            me,
            &CallingCountries(b.countries.clone()),
        )
        .await?;
        settings_db::put::<RetentionMonthsKey>(c, studio, me, &RetentionMonths(b.retention_months))
            .await?;
        if let Some(on) = b.abroad {
            settings_db::put::<domain::sales::calling::settings::CallingAbroadKey>(
                c,
                studio,
                me,
                &domain::sales::calling::settings::CallingAbroad(on),
            )
            .await?;
        }
        settings_db::put::<RingSettingsKey>(c, studio, me, &b.ring).await?;
        settings_db::get::<domain::sales::calling::settings::CallingAbroadKey>(c, studio).await
    })
    .await
    .map(|a| b.abroad = Some(a.0))?;
    b.missing_on_server = missing_on_server(&state);
    Ok(Json(b))
}

// ---------------------------------------------------------------------------------------------
// Provider callbacks (no session; the system context)
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Deserialize, utoipa::IntoParams)]
pub struct HookKey {
    /// The shared secret of the callback address.
    pub key: Option<String>,
}

/// The callback's key matches ours (constant time), and calling is configured.
fn key_ok(state: &AppState, key: Option<&str>) -> bool {
    let ours = state.sales.calls.webhook_key.as_bytes();
    let theirs = key.unwrap_or("").as_bytes();
    state.sales.calls.on() && !ours.is_empty() && bool::from(ours.ct_eq(theirs))
}

/// The only studio (the portal serves one).
async fn hook_studio(state: &AppState) -> Result<StudioId, ApiError> {
    db::users::single_studio_id(&state.db)
        .await
        .map_err(|_| ApiError::NotFound)
}

/// A body as JSON, or a form (`a=1&b=2`) as a JSON object.
fn read_body(headers: &HeaderMap, body: &[u8]) -> Value {
    let form = headers
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|t| t.starts_with("application/x-www-form-urlencoded"));
    if !form && let Ok(v) = serde_json::from_slice::<Value>(body) {
        return v;
    }
    let map: serde_json::Map<String, Value> = url::form_urlencoded::parse(body)
        .map(|(k, v)| (k.into_owned(), Value::String(v.into_owned())))
        .collect();
    Value::Object(map)
}

#[utoipa::path(
    post, path = "/api/hooks/calls/exotel", tag = "sales",
    params(HookKey),
    request_body(content = Object, description = "Exotel's call notification, as it sends it"),
    responses((status = 200, description = "received"), (status = 404, description = "not_found"))
)]
async fn hook(
    State(state): State<AppState>,
    Query(q): Query<HookKey>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Json<Value>, ApiError> {
    if !key_ok(&state, q.key.as_deref()) {
        return Err(ApiError::NotFound);
    }
    let studio = hook_studio(&state).await?;
    let provider = state
        .sales
        .calls
        .provider
        .as_ref()
        .map(|p| p.name())
        .unwrap_or(providers::calls::EXOTEL);
    let event = read_body(&headers, &body);
    let sid = providers::calls::find_call_sid(&event);
    let now = state.clock.now();
    with_system(&state.db, studio, async |c| {
        let id = calling_db::store_event(c, studio, provider, sid.as_deref(), &event, now).await?;
        if let Some(sid) = sid.as_deref()
            && let Some(call) = calling_db::by_provider_id(c, studio, provider, sid).await?
            && call.result.is_none()
        {
            call_jobs::enqueue_sync_keyed(
                c,
                studio,
                SalesCallId(call.id),
                0,
                "hook",
                &format!("hook:{id}"),
                now,
            )
            .await?;
        }
        Ok::<_, sqlx::Error>(())
    })
    .await?;
    Ok(Json(json!({})))
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[allow(non_snake_case)]
pub struct RouteQuery {
    pub key: Option<String>,
    /// Exotel's id of the incoming call.
    pub CallSid: Option<String>,
    /// The caller's number.
    pub CallFrom: Option<String>,
    /// The caller's number (alternative name).
    pub from: Option<String>,
    /// The outcome of the previous attempt (`completed`, `no-answer`, `busy`, …).
    pub DialCallStatus: Option<String>,
    /// The previous attempt's own leg.
    pub DialCallSid: Option<String>,
    pub CurrentTime: Option<String>,
}

#[utoipa::path(
    get, path = "/api/hooks/calls/exotel/route", tag = "sales",
    params(RouteQuery),
    responses(
        (status = 200, description = "Exotel's dynamic Connect answer: destination, ring time"),
        (status = 404, description = "not_found")
    )
)]
async fn route(
    State(state): State<AppState>,
    Query(q): Query<RouteQuery>,
) -> Result<Json<Value>, ApiError> {
    if !key_ok(&state, q.key.as_deref()) {
        return Err(ApiError::NotFound);
    }
    let studio = hook_studio(&state).await?;
    // One request of Exotel's: its attempt's own leg, or the outcome and time.
    let marker = match q.DialCallSid.filter(|s| !s.is_empty()) {
        Some(leg) => leg,
        None => format!(
            "{}|{}",
            q.DialCallStatus.as_deref().unwrap_or(""),
            q.CurrentTime.as_deref().unwrap_or("")
        ),
    };
    let answer = crate::sales_jobs::calls::route_incoming(
        &state,
        studio,
        crate::sales_jobs::calls::RouteRequest {
            call_sid: q.CallSid.unwrap_or_default(),
            from: q.CallFrom.or(q.from).unwrap_or_default(),
            dial_status: q.DialCallStatus.unwrap_or_default(),
            marker,
        },
    )
    .await?;
    Ok(Json(answer))
}

/// This module's slice of the OpenAPI contract.
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(
        start_call,
        get_call,
        ended,
        pending_wrap_up,
        caller,
        recording,
        person_calls,
        config,
        ready,
        users,
        provision,
        set_user,
        get_settings,
        put_settings,
        hook,
        route
    ),
    components(schemas(
        StartCallBody,
        StartedCall,
        CallRefusal,
        CallView,
        CallerView,
        RecordingUrl,
        PersonCall,
        PersonCalls,
        SoftphoneLoginView,
        CallingConfig,
        ReadyBody,
        ReadyView,
        CallingUser,
        SetCallingUser,
        CallingSettingsView,
        RingSettings
    ))
)]
pub struct Doc;

// ---------------------------------------------------------------------------------------------
// Browser tests: script the fake provider (feature `test-endpoints` only)
// ---------------------------------------------------------------------------------------------

#[cfg(feature = "test-endpoints")]
mod dev {
    use super::*;
    use providers::calls::{CallDetails, RecordingBytes};

    pub fn router() -> Router<AppState> {
        Router::new().route("/api/dev/sales/calls/fake", post(script))
    }

    /// What the browser test wants the fake provider to do next.
    #[derive(Debug, Deserialize)]
    #[serde(tag = "action", rename_all = "snake_case")]
    enum Script {
        /// The record of a call (by our id): `status`, `talk_s`, `duration_s`, `recording_url`.
        Details {
            call_id: Uuid,
            status: String,
            #[serde(default)]
            talk_s: Option<i32>,
            #[serde(default)]
            duration_s: Option<i32>,
            #[serde(default)]
            recording_url: Option<String>,
        },
        /// The bytes behind a recording address.
        Recording { url: String },
        /// Someone calls in from `from`: ring as Exotel's flow would ask.
        Incoming { call_sid: String, from: String },
        /// Set a rep up for calling and switch it on.
        Enable { user_id: Uuid },
    }

    async fn script(
        State(state): State<AppState>,
        Json(s): Json<Script>,
    ) -> Result<Json<Value>, ApiError> {
        if !crate::test_support::allowed_origin(&state.config.app_origin) {
            return Err(ApiError::NotFound);
        }
        let fake = state.sales.calls.fake.clone().ok_or(ApiError::NotFound)?;
        let studio = hook_studio(&state).await?;
        match s {
            Script::Details {
                call_id,
                status,
                talk_s,
                duration_s,
                recording_url,
            } => {
                let call = with_system(&state.db, studio, async |c| {
                    calls_db::get(c, SalesCallId(call_id)).await
                })
                .await?
                .ok_or(ApiError::NotFound)?;
                let sid = call.provider_call_id.ok_or(ApiError::NotFound)?;
                fake.set_details(
                    &sid,
                    Ok(CallDetails {
                        status,
                        talk_s,
                        duration_s,
                        recording_url,
                        raw: json!({}),
                        ..Default::default()
                    }),
                );
                Ok(Json(json!({ "provider_call_id": sid })))
            }
            Script::Recording { url } => {
                fake.script_recording(
                    &url,
                    Ok(RecordingBytes {
                        content_type: "audio/mpeg".into(),
                        bytes: vec![0xFF, 0xFB, 0x90, 0x64, 0, 0, 0, 0],
                    }),
                );
                Ok(Json(json!({})))
            }
            Script::Incoming { call_sid, from } => {
                let answer = crate::sales_jobs::calls::route_incoming(
                    &state,
                    studio,
                    crate::sales_jobs::calls::RouteRequest {
                        call_sid,
                        from,
                        dial_status: String::new(),
                        marker: "dev|0".into(),
                    },
                )
                .await?;
                Ok(Json(answer))
            }
            Script::Enable { user_id } => {
                let now = state.clock.now();
                // The rep's address, read as the rep: the system context sees no studio user, so
                // it read nothing and every incoming call found no softphone to ring.
                let email: Option<String> = with_user(&state.db, UserId(user_id), async |c| {
                    sqlx::query_scalar::<_, Option<String>>(
                        "select email::text from app.users where id = $1",
                    )
                    .bind(user_id)
                    .fetch_optional(&mut *c)
                    .await
                })
                .await?
                .flatten();
                let email = email.unwrap_or_default();
                let user = match email.split('@').next() {
                    Some(u) if !u.is_empty() => u.to_string(),
                    _ => "rep".to_string(),
                };
                with_system(&state.db, studio, async |c| {
                    softphones::provisioned(
                        c,
                        studio,
                        UserId(user_id),
                        &email,
                        Some(&format!("sip:{user}")),
                        None,
                        now,
                    )
                    .await?;
                    softphones::set(c, studio, UserId(user_id), true, None, now).await?;
                    Ok::<_, sqlx::Error>(())
                })
                .await?;
                Ok(Json(json!({})))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::calls_alias;

    #[test]
    fn the_second_address_is_tried_once() {
        assert_eq!(
            calls_alias("ravi.k@x.nz").as_deref(),
            Some("ravi.k+calls@x.nz")
        );
        assert_eq!(calls_alias("ravi+calls@x.nz"), None);
        assert_eq!(calls_alias("not-an-address"), None);
    }
}
