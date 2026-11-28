use axum::{
    Json,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde_json::json;

#[derive(Debug, thiserror::Error)]
pub enum ApiError {
    #[error("database error: {0}")]
    Db(#[from] sqlx::Error),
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
    /// A malformed request body: `400 {"error":"invalid_request"}`.
    #[error("invalid request")]
    InvalidRequest,
    /// An internal failure that is not a database error. The text must never contain a
    /// secret, code or token.
    #[error("internal error: {0}")]
    Internal(&'static str),
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let (status, code) = match &self {
            ApiError::Db(_) | ApiError::Internal(_) => {
                tracing::error!(error = %self, "request failed");
                (StatusCode::INTERNAL_SERVER_ERROR, "internal_error")
            }
            ApiError::SignedOut => (StatusCode::UNAUTHORIZED, "signed_out"),
            ApiError::NotFound => (StatusCode::NOT_FOUND, "not_found"),
            ApiError::InvalidCode => (StatusCode::BAD_REQUEST, "invalid_code"),
            ApiError::InvalidRequest => (StatusCode::BAD_REQUEST, "invalid_request"),
        };
        (status, Json(json!({ "error": code }))).into_response()
    }
}
