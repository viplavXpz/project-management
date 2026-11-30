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

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let (status, code) = match &self {
            ApiError::Unprocessable(code) => (StatusCode::UNPROCESSABLE_ENTITY, *code),
            ApiError::RateLimited => (StatusCode::TOO_MANY_REQUESTS, "rate_limited"),
            ApiError::Conflict(code) => (StatusCode::CONFLICT, *code),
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
            ApiError::InvalidRequest => (StatusCode::BAD_REQUEST, "invalid_request"),
        };
        (status, Json(json!({ "error": code }))).into_response()
    }
}
