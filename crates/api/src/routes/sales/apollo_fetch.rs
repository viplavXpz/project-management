//! "Find numbers and emails" (Apollo, 15 Dec 2026). Path prefix: `/api/sales/apollo`.
//!
//! - `POST /api/sales/apollo/fetch/preview`: what a press would take and cost (nothing spent).
//! - `POST /api/sales/apollo/fetch`: the press. A background job (`imports.apollo_fetch`,
//!   [`crate::sales_jobs::apollo`]) sends the leads to Apollo's `bulk_match` in batches of 10.
//! - `GET /api/sales/apollo/fetches/{id}` and `GET /api/sales/imports/{id}/apollo`: progress.
//! - `POST /api/sales/apollo/numbers/{token}`: Apollo's webhook with the phone numbers. No
//!   session: Apollo does not sign it, so the token in the address is the check. It works until
//!   it expires after 24 hours (Apollo may send a batch's numbers in several calls) and only
//!   ever adds numbers to the leads of its own request that a call names. An unknown or expired
//!   token is `404` with nothing more.
//!
//! Everything but the webhook needs `sales.import` (the sales lead, Admins); anyone else `404`.

use std::sync::{LazyLock, Mutex};
use std::time::Instant;

use axum::{
    Json, Router,
    body::Bytes,
    extract::{DefaultBodyLimit, Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use chrono::{DateTime, Utc};
use db::sales::imports::apollo_fetch::{self as fetch_db, FetchView as FetchRowView, Target};
use db::tx::{with_user, with_user_read_only};
use domain::capability::Cap;
use domain::sales::imports::fetch::{
    ApolloCredits, ApolloCreditsKey, MAX_PER_PRESS, cost_sentence, credits, webhook_numbers,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use utoipa::OpenApi;
use uuid::Uuid;

use super::SalesUser;
use crate::{AppState, error::ApiError};

/// The job's kind.
pub const JOB_KIND: &str = "imports.apollo_fetch";
/// The webhook's path, before the token.
pub const NUMBERS_PATH: &str = "/api/sales/apollo/numbers/";

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/sales/apollo/fetch/preview", post(preview))
        .route("/api/sales/apollo/fetch", post(start))
        .route("/api/sales/apollo/fetches/{id}", get(get_fetch))
        .route("/api/sales/imports/{id}/apollo", get(import_fetch))
        .route(
            "/api/sales/apollo/numbers/{token}",
            post(numbers).layer(DefaultBodyLimit::max(notify::webhooks::MAX_BODY)),
        )
}

// ---------------------------------------------------------------------------------------------
// Shapes
// ---------------------------------------------------------------------------------------------

/// Whose leads: an Apollo import's, or ticked ones (give one).
#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct FetchTargetBody {
    pub import_id: Option<Uuid>,
    /// 1 to 500 people.
    pub person_ids: Option<Vec<Uuid>>,
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct FetchBody {
    pub import_id: Option<Uuid>,
    pub person_ids: Option<Vec<Uuid>>,
    /// Find both (true) or emails only (false).
    pub phones: bool,
}

/// What a press would take and cost. Nothing is spent.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct FetchPreview {
    /// Leads of the import or selection the caller can see.
    pub leads: i64,
    /// Left out: no Apollo id (they came from a file), do-not-contact, or nothing Apollo can
    /// match them by surely (imported before Apollo's person id was kept, with no LinkedIn
    /// address: import their list again).
    pub skipped: i64,
    /// Taken by a press (at most `cap`).
    pub taken: i64,
    /// Leads needing something beyond the cap (an import: press again for them).
    pub more: i64,
    pub need_email: i64,
    pub need_phone: i64,
    pub email_credits: i64,
    pub phone_credits: i64,
    /// "12 leads have no email, 30 have no number. Up to … (Apollo charges only for what it finds)."
    pub sentence: String,
    pub cap: i64,
    /// A selection larger than `cap`: refused.
    pub too_many: bool,
    pub rates: ApolloCredits,
    /// Apollo can post numbers back to this copy (`APP_ORIGIN` is public https). False on a
    /// local or plain-http copy: numbers would be paid for and never arrive, so only "Emails
    /// only" is offered (a phones press is `409 apollo_webhook_unreachable`).
    pub phones_reachable: bool,
}

/// A press and its progress.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct FetchView {
    pub id: Uuid,
    pub import_id: Option<Uuid>,
    /// `running` | `done` | `stopped`.
    pub state: String,
    /// When stopped: `out_of_credits` | `key_refused` | `not_set_up` | `failed` (the job died;
    /// a press with no sign of life for an hour reads as stopped).
    pub stop_reason: Option<String>,
    pub want_phone: bool,
    pub total: i32,
    pub done: i32,
    pub emails_found: i32,
    pub numbers_asked: i32,
    pub numbers_found: i64,
    pub numbers_waiting: i64,
    pub numbers_none: i64,
    pub created_at: DateTime<Utc>,
    pub finished_at: Option<DateTime<Utc>>,
}

impl From<FetchRowView> for FetchView {
    fn from(v: FetchRowView) -> Self {
        let f = v.fetch;
        FetchView {
            id: f.id,
            import_id: f.import_job_id,
            state: f.state,
            stop_reason: f.stop_reason,
            want_phone: f.want_phone,
            total: f.total,
            done: f.done,
            emails_found: f.emails_found,
            numbers_asked: f.numbers_asked,
            numbers_found: v.numbers_found,
            numbers_waiting: v.numbers_waiting,
            numbers_none: v.numbers_none,
            created_at: f.created_at,
            finished_at: f.finished_at,
        }
    }
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ImportFetch {
    /// The newest press for this import's leads, if any.
    pub fetch: Option<FetchView>,
    /// `APOLLO_API_KEY` is set: false makes the button say "Apollo is not set up".
    pub set_up: bool,
}

// ---------------------------------------------------------------------------------------------
// Handlers
// ---------------------------------------------------------------------------------------------

fn target(import_id: Option<Uuid>, person_ids: Option<Vec<Uuid>>) -> Result<Target, ApiError> {
    match (import_id, person_ids) {
        (Some(id), None) => Ok(Target::Import(id)),
        (None, Some(mut ids)) if !ids.is_empty() => {
            ids.sort_unstable();
            ids.dedup();
            Ok(Target::People(ids))
        }
        _ => Err(ApiError::BadBody(Some("import_id".into()))),
    }
}

fn too_many(t: &Target) -> bool {
    matches!(t, Target::People(ids) if ids.len() > MAX_PER_PRESS)
}

/// `409 apollo_not_set_up` without the key.
fn require_apollo(state: &AppState) -> Result<(), ApiError> {
    state
        .sales
        .apollo
        .client
        .as_ref()
        .map(|_| ())
        .ok_or(ApiError::Conflict("apollo_not_set_up"))
}

/// What a press of these leads would take and cost. `409 apollo_not_set_up` without the key.
#[utoipa::path(
    post, path = "/api/sales/apollo/fetch/preview", tag = "sales_imports", security(("session" = [])),
    request_body = FetchTargetBody,
    responses(
        (status = 200, body = FetchPreview),
        (status = 404, description = "not_found"),
        (status = 409, description = "apollo_not_set_up")
    )
)]
async fn preview(
    State(state): State<AppState>,
    user: SalesUser,
    body: Result<Json<FetchTargetBody>, axum::extract::rejection::JsonRejection>,
) -> Result<Json<FetchPreview>, ApiError> {
    user.require(Cap::SalesImport)?;
    let Json(body) = body.map_err(ApiError::bad_json)?;
    require_apollo(&state)?;
    let t = target(body.import_id, body.person_ids)?;
    let now = state.clock.now();
    let studio = user.0.studio_id;
    let (e, rates) = with_user_read_only(&state.db, user.0.user_id, async |c| {
        if let Target::Import(id) = &t {
            require_import(c, *id).await?;
        }
        let e = if too_many(&t) {
            fetch_db::Eligible::default()
        } else {
            fetch_db::eligible(c, &t, true, now).await?
        };
        let rates = db::sales::settings::get::<ApolloCreditsKey>(c, studio).await?;
        Ok::<_, ApiError>((e, rates))
    })
    .await?;
    let (email_credits, phone_credits) = credits(e.need_email as u64, e.need_phone as u64, rates);
    Ok(Json(FetchPreview {
        leads: e.considered,
        skipped: e.skipped,
        taken: e.leads.len() as i64,
        more: e.more,
        need_email: e.need_email,
        need_phone: e.need_phone,
        email_credits: email_credits as i64,
        phone_credits: phone_credits as i64,
        sentence: cost_sentence(e.need_email as u64, e.need_phone as u64, rates),
        cap: MAX_PER_PRESS as i64,
        too_many: too_many(&t),
        rates,
        phones_reachable: state.config.public_origin(),
    }))
}

/// `404` unless the import exists, is an Apollo import and the caller may see it.
async fn require_import(c: &mut sqlx::PgConnection, id: Uuid) -> Result<(), ApiError> {
    let source: Option<String> = sqlx::query_scalar(
        "select source from app.sales_import_jobs where id = $1 and state <> 'staged'",
    )
    .bind(id)
    .fetch_optional(c)
    .await?;
    match source.as_deref() {
        Some("apollo") => Ok(()),
        _ => Err(ApiError::NotFound),
    }
}

/// Press "Find numbers and emails": the leads go to Apollo in the background, in batches of 10.
/// Numbers come back to `{APP_ORIGIN}/api/sales/apollo/numbers/…`, so asking for them needs a
/// public https origin: elsewhere `409 apollo_webhook_unreachable` before anything is spent.
#[utoipa::path(
    post, path = "/api/sales/apollo/fetch", tag = "sales_imports", security(("session" = [])),
    request_body = FetchBody,
    responses(
        (status = 202, body = FetchView),
        (status = 404, description = "not_found"),
        (status = 409, description = "apollo_not_set_up | apollo_webhook_unreachable"),
        (status = 422, description = "too_many | nothing_to_find")
    )
)]
async fn start(
    State(state): State<AppState>,
    user: SalesUser,
    body: Result<Json<FetchBody>, axum::extract::rejection::JsonRejection>,
) -> Result<(StatusCode, Json<FetchView>), ApiError> {
    user.require(Cap::SalesImport)?;
    let Json(body) = body.map_err(ApiError::bad_json)?;
    require_apollo(&state)?;
    if body.phones && !state.config.public_origin() {
        // Apollo would reveal (and charge for) numbers it can never post back here.
        return Err(ApiError::Conflict("apollo_webhook_unreachable"));
    }
    let t = target(body.import_id, body.person_ids)?;
    if too_many(&t) {
        return Err(ApiError::Unprocessable("too_many"));
    }
    let uid = user.0.user_id;
    let studio = user.0.studio_id;
    let now = state.clock.now();
    let view = with_user(&state.db, uid, async |c| {
        let import = match &t {
            Target::Import(id) => {
                require_import(c, *id).await?;
                Some(*id)
            }
            Target::People(_) => None,
        };
        fetch_db::lock_presses(c, studio).await?;
        let e = fetch_db::eligible(c, &t, body.phones, now).await?;
        if e.leads.is_empty() {
            return Err(ApiError::Unprocessable("nothing_to_find"));
        }
        let id = fetch_db::create(c, studio, uid, import, body.phones, &e.leads, now).await?;
        db::audit::record(
            c,
            db::audit::AuditEntry {
                actor: Some(uid),
                preview_of: user.0.preview_of,
                action: "sales.apollo_fetch_started",
                target_type: "sales_apollo_fetch",
                target_id: Some(id),
                data: json!({
                    "leads": e.leads.len(),
                    "need_email": e.need_email,
                    "need_phone": e.need_phone,
                    "phones": body.phones,
                    "import_id": import,
                }),
                at: now,
            },
        )
        .await?;
        db::sales::jobs::enqueue(
            c,
            studio,
            JOB_KIND,
            &json!({ "fetch_id": id }),
            &format!("{JOB_KIND}:{id}:0"),
            now,
        )
        .await?;
        let v = fetch_db::view(c, id, now)
            .await?
            .ok_or(ApiError::NotFound)?;
        Ok::<_, ApiError>(v)
    })
    .await?;
    Ok((StatusCode::ACCEPTED, Json(view.into())))
}

/// One press and its progress.
#[utoipa::path(
    get, path = "/api/sales/apollo/fetches/{id}", tag = "sales_imports", security(("session" = [])),
    params(("id" = Uuid, Path, description = "The press")),
    responses((status = 200, body = FetchView), (status = 404, description = "not_found"))
)]
async fn get_fetch(
    State(state): State<AppState>,
    user: SalesUser,
    Path(id): Path<Uuid>,
) -> Result<Json<FetchView>, ApiError> {
    user.require(Cap::SalesImport)?;
    let now = state.clock.now();
    let v = with_user_read_only(&state.db, user.0.user_id, async |c| {
        fetch_db::view(c, id, now).await
    })
    .await?
    .ok_or(ApiError::NotFound)?;
    Ok(Json(v.into()))
}

/// The newest press for an Apollo import's leads (null when none yet).
#[utoipa::path(
    get, path = "/api/sales/imports/{id}/apollo", tag = "sales_imports", security(("session" = [])),
    params(("id" = Uuid, Path, description = "Import id")),
    responses((status = 200, body = ImportFetch), (status = 404, description = "not_found"))
)]
async fn import_fetch(
    State(state): State<AppState>,
    user: SalesUser,
    Path(id): Path<Uuid>,
) -> Result<Json<ImportFetch>, ApiError> {
    user.require(Cap::SalesImport)?;
    let now = state.clock.now();
    let v = with_user_read_only(&state.db, user.0.user_id, async |c| {
        require_import(c, id).await?;
        Ok::<_, ApiError>(fetch_db::latest_for_import(c, id, now).await?)
    })
    .await?;
    Ok(Json(ImportFetch {
        fetch: v.map(Into::into),
        set_up: state.sales.apollo.client.is_some(),
    }))
}

// ---------------------------------------------------------------------------------------------
// The webhook
// ---------------------------------------------------------------------------------------------

/// The SHA-256 of a webhook token: all that is stored.
pub fn token_hash(token: &str) -> Vec<u8> {
    Sha256::digest(token.as_bytes()).to_vec()
}

/// The webhook address for a token: `{APP_ORIGIN}/api/sales/apollo/numbers/{token}`.
pub fn webhook_url(origin: &str, token: &str) -> String {
    format!("{}{NUMBERS_PATH}{token}", origin.trim_end_matches('/'))
}

/// Calls the webhook takes per second, and its burst (in memory, for the whole process).
const HOOK_PER_SECOND: f64 = 5.0;
const HOOK_BURST: f64 = 20.0;

/// One call of the webhook, or `false` when the bucket is empty.
fn hook_allowed(now: Instant) -> bool {
    static BUCKET: LazyLock<Mutex<(f64, Instant)>> =
        LazyLock::new(|| Mutex::new((HOOK_BURST, Instant::now())));
    let mut b = BUCKET.lock().unwrap_or_else(|e| e.into_inner());
    let elapsed = now.saturating_duration_since(b.1).as_secs_f64();
    b.0 = (b.0 + elapsed * HOOK_PER_SECOND).min(HOOK_BURST);
    if now > b.1 {
        b.1 = now;
    }
    if b.0 >= 1.0 {
        b.0 -= 1.0;
        true
    } else {
        false
    }
}

fn not_found() -> Response {
    StatusCode::NOT_FOUND.into_response()
}

/// Apollo's numbers for one request, in one call or several. `200 {}` once read (a body with
/// nobody in it changes nothing); `404` (no body) for any token that is not a live one; `429`
/// when called too often.
#[utoipa::path(
    post, path = "/api/sales/apollo/numbers/{token}", tag = "sales_imports",
    params(("token" = String, Path, description = "The request's secret")),
    request_body(content = Object, description = "Apollo's webhook body, as it sends it"),
    responses(
        (status = 200, description = "received"),
        (status = 404, description = "unknown or expired"),
        (status = 413, description = "too large"),
        (status = 429, description = "too many calls")
    )
)]
async fn numbers(
    State(state): State<AppState>,
    Path(token): Path<String>,
    body: Bytes,
) -> Result<Response, ApiError> {
    if !hook_allowed(Instant::now()) {
        return Ok((StatusCode::TOO_MANY_REQUESTS, [("retry-after", "1")]).into_response());
    }
    // Our tokens are 43 characters of URL-safe base64.
    if token.len() != 43
        || !token
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Ok(not_found());
    }
    let Ok(studio) = db::users::single_studio_id(&state.db).await else {
        return Ok(not_found());
    };
    let hash = token_hash(&token);
    let now = state.clock.now();
    let parsed: Option<serde_json::Value> = serde_json::from_slice(&body).ok();
    let found = parsed.as_ref().map(webhook_numbers).unwrap_or_default();
    let applied = db::sales::with_system(&state.db, studio, async |c| {
        let Some(request) = fetch_db::find_request(c, &hash, now).await? else {
            return Ok::<_, sqlx::Error>(None);
        };
        if found.is_empty() {
            // Nobody in it (Apollo changed its shape?): nothing changes, the leads keep waiting.
            return Ok(Some(fetch_db::NumbersApplied::default()));
        }
        Ok(Some(
            fetch_db::apply_numbers(c, studio, request, &found, now).await?,
        ))
    })
    .await?;
    match applied {
        None => Ok(not_found()),
        Some(a) => {
            if found.is_empty() {
                tracing::warn!(
                    shape = %body_shape(parsed.as_ref()),
                    "apollo numbers: a call named nobody"
                );
            } else {
                tracing::info!(
                    found = a.found,
                    still_waiting = a.still_waiting,
                    "apollo numbers received"
                );
            }
            Ok(Json(json!({})).into_response())
        }
    }
}

/// A webhook body's shape for the log, without its values (names and numbers stay out): the
/// top-level keys, or what it is when it is not an object.
fn body_shape(body: Option<&serde_json::Value>) -> String {
    match body {
        None => "not JSON".into(),
        Some(serde_json::Value::Object(o)) => {
            let keys: Vec<&str> = o.keys().map(String::as_str).take(20).collect();
            format!("keys [{}]", keys.join(", "))
        }
        Some(serde_json::Value::Array(_)) => "an array".into(),
        Some(_) => "a single value".into(),
    }
}

#[derive(OpenApi)]
#[openapi(
    paths(preview, start, get_fetch, import_fetch, numbers),
    components(schemas(
        FetchTargetBody,
        FetchBody,
        FetchPreview,
        FetchView,
        ImportFetch,
        ApolloCredits
    ))
)]
pub struct Doc;

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::body_shape;

    #[test]
    fn the_log_names_a_bodys_keys_never_its_values() {
        let body = json!({ "contacts_v2": [{ "name": "Anita Rao" }], "status": "ok" });
        let shape = body_shape(Some(&body));
        assert_eq!(shape, "keys [contacts_v2, status]");
        assert!(!shape.contains("Anita"));
        assert_eq!(body_shape(None), "not JSON");
        assert_eq!(body_shape(Some(&json!([1, 2]))), "an array");
    }
}
