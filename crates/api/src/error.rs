use axum::{
    Json,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde_json::json;

#[derive(Debug, thiserror::Error)]
pub enum ApiError {
    #[error("database error: {0}")]
    Db(sqlx::Error),
    /// No valid session: `401 {"error":"signed_out"}`.
    #[error("signed out")]
    SignedOut,
    /// Any failed code verification (wrong, expired, consumed, burned, unbound browser,
    /// ineligible user): `400 {"error":"invalid_code"}`.
    #[error("invalid code")]
    InvalidCode,
    /// The resource does not exist OR the caller may not access it: the same response either
    /// way, `404 {"error":"not_found"}`. The only public error for inaccessible resources;
    /// there is deliberately no `Forbidden`.
    #[error("not found")]
    NotFound,
    /// A well-formed request that breaks a rule: `422 {"error": <code>}`.
    #[error("unprocessable: {0}")]
    Unprocessable(&'static str),
    /// A duplicate the caller is allowed to know about: `409 {"error": <code>}`.
    #[error("conflict: {0}")]
    Conflict(&'static str),
    /// Something that can no longer be done (an AI helper card past its 30 minutes):
    /// `410 {"error": <code>}`.
    #[error("gone: {0}")]
    Gone(&'static str),
    /// `409 access_ends`: the change would end these people's access to the project and nobody
    /// agreed to it. Nothing was saved (STUDIO-2).
    #[error("access ends")]
    AccessEnds(Vec<crate::routes::milestones::PersonRef>),
    /// A row of the plan table that could not be saved (nothing was): `422` for a rule, `409`
    /// when the milestone changed meanwhile, naming the row (`routes::plan_table`).
    #[error("plan row {row:?}: {code}")]
    PlanRow {
        code: &'static str,
        row: Option<usize>,
        milestone: Option<uuid::Uuid>,
    },
    /// A project draft that cannot be created (nothing was): `422 {"error":"draft_invalid",
    /// "issues":[...]}`, each issue naming its part of the draft (`routes::project_draft`).
    #[error("draft invalid")]
    Draft(Vec<crate::draft::DraftIssue>),
    /// Too many invitation requests: `429 {"error":"rate_limited"}`.
    #[error("rate limited")]
    RateLimited,
    /// A write attempted in a preview session: `403 {"error":"preview_read_only"}`. The only
    /// 403 in the API; it reveals nothing about any resource.
    #[error("preview is read-only")]
    PreviewReadOnly,
    /// A malformed request body: `400 {"error":"invalid_request"}`.
    #[error("invalid request")]
    InvalidRequest,
    /// A malformed request body that names the field at fault:
    /// `400 {"error":"invalid_request","field":"<name>"}` (FUZZ-7).
    #[error("invalid request: {0:?}")]
    BadBody(Option<String>),
    /// A well-formed whole number outside what the field takes (negative where only zero and up
    /// make sense, or bigger than its type): `422 {"error":"out_of_range","field":"<name>"}`.
    /// A wrong kind of value (text, a fraction) stays `400 invalid_request` (FUZZ-7).
    #[error("number out of range: {0:?}")]
    OutOfRange(Option<String>),
    /// An internal failure that is not a database error. The text must never contain a
    /// secret, code or token.
    #[error("internal error: {0}")]
    Internal(&'static str),
    /// The object store failed or refused a call: `503 {"error":"storage_unavailable"}`
    /// (retryable in the UI). The cause is logged, never sent.
    #[error("storage unavailable: {0}")]
    StorageUnavailable(storage::StorageError),
}

/// A database failure is a `500`, except a second on-behalf record for one decision: the
/// decision is already recorded, `409 already_recorded` (gate S-2).
impl From<sqlx::Error> for ApiError {
    fn from(e: sqlx::Error) -> Self {
        if db::on_behalf::is_duplicate_record(&e) {
            ApiError::Conflict("already_recorded")
        } else if e
            .as_database_error()
            .is_some_and(|d| d.message() == "sales_not_found")
        {
            // Sales CRM: a record the caller may not use (0052's company-owner guard).
            ApiError::NotFound
        } else if e
            .as_database_error()
            .is_some_and(|d| d.message() == "project_archived")
        {
            // The database refuses every planning write on an archived project (FUZZ-1).
            ApiError::Unprocessable("project_archived")
        } else if e
            .as_database_error()
            .is_some_and(|d| d.message() == "round_mode_locked")
        {
            // A round arrived while the mode was being changed (0125's backstop).
            ApiError::Unprocessable("round_mode_locked")
        } else if e
            .as_database_error()
            .is_some_and(|d| d.message() == "version_share_pending")
        {
            // A version whose share waits does not change, whichever writer tries (0050).
            ApiError::Unprocessable("version_share_pending")
        } else {
            ApiError::Db(e)
        }
    }
}

/// A missing object is the uniform `404`; every other storage failure is a `503` whose
/// cause stays in the log.
impl From<storage::StorageError> for ApiError {
    fn from(e: storage::StorageError) -> Self {
        match e {
            storage::StorageError::NotFound => ApiError::NotFound,
            other => ApiError::StorageUnavailable(other),
        }
    }
}

impl ApiError {
    /// A rejected JSON body: `400 invalid_request`, naming the field when serde knows it.
    pub fn bad_json(e: axum::extract::rejection::JsonRejection) -> Self {
        Self::from_serde_message(&e.body_text())
    }

    /// What a serde failure message means: a whole number the field cannot hold is
    /// `OutOfRange` (422), anything else a `BadBody` (400); both name the field when known.
    pub(crate) fn from_serde_message(message: &str) -> Self {
        let field = field_of(message);
        if is_out_of_range(message) {
            ApiError::OutOfRange(field)
        } else {
            ApiError::BadBody(field)
        }
    }
}

/// serde's "invalid value: integer `-1`, expected u64" (and `i32`, `u8`...): the number is a
/// valid integer, just not one this field takes. "invalid type: floating point" or "string" is
/// a wrong kind of value instead.
pub(crate) fn is_out_of_range(message: &str) -> bool {
    message.contains("invalid value: integer `")
        && [
            "u8", "u16", "u32", "u64", "usize", "i8", "i16", "i32", "i64", "isize",
        ]
        .iter()
        .any(|t| message.contains(&format!(", expected {t}")))
}

/// The field a serde failure message names: "…target type: planned_end: invalid…" or
/// "missing field `name`" / "unknown field `x`". Never echoes a value.
pub(crate) fn field_of(message: &str) -> Option<String> {
    let tick = |after: &str| {
        let rest = message.split_once(after)?.1;
        let name = rest.strip_prefix('`')?.split('`').next()?;
        valid_field(name).then(|| name.to_string())
    };
    if let Some(f) = tick("missing field ").or_else(|| tick("unknown field ")) {
        return Some(f);
    }
    let rest = message
        .split_once("target type: ")
        .or_else(|| message.split_once("query string: "))?
        .1;
    let head = rest.split_once(": ")?.0;
    valid_field(head).then(|| head.to_string())
}

fn valid_field(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '[' | ']'))
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        if let ApiError::BadBody(field) = &self {
            let body = match field {
                Some(f) => json!({ "error": "invalid_request", "field": f }),
                None => json!({ "error": "invalid_request" }),
            };
            return (StatusCode::BAD_REQUEST, Json(body)).into_response();
        }
        if let ApiError::OutOfRange(field) = &self {
            let body = match field {
                Some(f) => json!({ "error": "out_of_range", "field": f }),
                None => json!({ "error": "out_of_range" }),
            };
            return (StatusCode::UNPROCESSABLE_ENTITY, Json(body)).into_response();
        }
        if let ApiError::AccessEnds(people) = self {
            let body = crate::routes::milestones::AccessEnds {
                error: "access_ends".into(),
                people,
            };
            return (StatusCode::CONFLICT, Json(body)).into_response();
        }
        if let ApiError::PlanRow {
            code,
            row,
            milestone,
        } = self
        {
            let status = if code == "milestone_changed" {
                StatusCode::CONFLICT
            } else {
                StatusCode::UNPROCESSABLE_ENTITY
            };
            let body = crate::routes::plan_table::PlanRowError {
                error: code.into(),
                row,
                milestone_id: milestone,
            };
            return (status, Json(body)).into_response();
        }
        if let ApiError::Draft(issues) = self {
            let body = crate::routes::project_draft::DraftRefused {
                error: "draft_invalid".into(),
                issues,
            };
            return (StatusCode::UNPROCESSABLE_ENTITY, Json(body)).into_response();
        }
        let (status, code) = match &self {
            ApiError::PlanRow { code, .. } => (StatusCode::UNPROCESSABLE_ENTITY, *code),
            ApiError::Draft(_) => (StatusCode::UNPROCESSABLE_ENTITY, "draft_invalid"),
            ApiError::Unprocessable(code) => (StatusCode::UNPROCESSABLE_ENTITY, *code),
            ApiError::RateLimited => (StatusCode::TOO_MANY_REQUESTS, "rate_limited"),
            ApiError::Conflict(code) => (StatusCode::CONFLICT, *code),
            ApiError::Gone(code) => (StatusCode::GONE, *code),
            ApiError::AccessEnds(_) => (StatusCode::CONFLICT, "access_ends"),
            ApiError::PreviewReadOnly => (StatusCode::FORBIDDEN, "preview_read_only"),
            ApiError::Db(_) | ApiError::Internal(_) => {
                tracing::error!(error = %self, "request failed");
                (StatusCode::INTERNAL_SERVER_ERROR, "internal_error")
            }
            ApiError::StorageUnavailable(cause) => {
                tracing::warn!(error = %cause, "storage call failed");
                (StatusCode::SERVICE_UNAVAILABLE, "storage_unavailable")
            }
            ApiError::SignedOut => (StatusCode::UNAUTHORIZED, "signed_out"),
            ApiError::NotFound => (StatusCode::NOT_FOUND, "not_found"),
            ApiError::InvalidCode => (StatusCode::BAD_REQUEST, "invalid_code"),
            ApiError::InvalidRequest | ApiError::BadBody(_) | ApiError::OutOfRange(_) => {
                (StatusCode::BAD_REQUEST, "invalid_request")
            }
        };
        (status, Json(json!({ "error": code }))).into_response()
    }
}
