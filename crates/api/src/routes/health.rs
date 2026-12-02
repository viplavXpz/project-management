use std::time::Duration;

use axum::{Json, Router, extract::State, http::StatusCode, routing::get};
use serde_json::{Value, json};

use crate::{AppState, error::ApiError};

/// How long the readiness check waits for the database and for the object store.
const READY_PROBE_TIMEOUT: Duration = Duration::from_secs(2);
/// How long it waits for the object store (OPS-17): a remote bucket (Backblaze B2) regularly takes
/// longer than 2 s for one `HEAD`, which made readiness flap. It stays under the watchdog's own 5 s
/// probe limit, so a slow store is "ready" and a hung one is still reported.
const READY_STORAGE_TIMEOUT: Duration = Duration::from_secs(4);
/// The object the readiness check `HEAD`s. It need not exist: a "not there" answer proves
/// the store is reachable and the credentials work.
const READY_SENTINEL_KEY: &str = "health/ready-sentinel";

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/health", get(health))
        .route("/api/health/ready", get(ready))
}

/// Liveness: the API and its database. Deliberately storage-independent, so a storage outage
/// does not get the container restarted.
#[utoipa::path(
    get, path = "/api/health", tag = "ops",
    responses((status = 200, description = "The API and its database are up"))
)]
async fn health(State(state): State<AppState>) -> Result<Json<Value>, ApiError> {
    sqlx::query_scalar::<_, i32>("SELECT 1")
        .fetch_one(&state.db)
        .await?;
    Ok(Json(json!({ "status": "ok", "db": "ok" })))
}

/// Readiness: the database and the object store, each probed with a 2 s limit. A failure
/// says only which dependency is down; the cause goes to the log.
#[utoipa::path(
    get, path = "/api/health/ready", tag = "ops",
    responses(
        (status = 200, description = "The database and the object store answer"),
        (status = 503, description = "The database or the object store is unavailable")
    )
)]
async fn ready(State(state): State<AppState>) -> (StatusCode, Json<Value>) {
    let db = async {
        match tokio::time::timeout(
            READY_PROBE_TIMEOUT,
            sqlx::query_scalar::<_, i32>("SELECT 1").fetch_one(&state.db),
        )
        .await
        {
            Ok(Ok(_)) => true,
            Ok(Err(e)) => {
                tracing::warn!(error = %e, "readiness: database check failed");
                false
            }
            Err(_) => {
                tracing::warn!("readiness: database check timed out");
                false
            }
        }
    };
    let storage = async {
        match tokio::time::timeout(
            READY_STORAGE_TIMEOUT,
            state.storage.head(READY_SENTINEL_KEY),
        )
        .await
        {
            Ok(Ok(_)) => true,
            Ok(Err(e)) => {
                tracing::warn!(error = %e, "readiness: storage check failed");
                false
            }
            Err(_) => {
                tracing::warn!("readiness: storage check timed out");
                false
            }
        }
    };
    let (db_ok, storage_ok) = tokio::join!(db, storage);
    let word = |ok: bool| if ok { "ok" } else { "unavailable" };
    let all = db_ok && storage_ok;
    (
        if all {
            StatusCode::OK
        } else {
            StatusCode::SERVICE_UNAVAILABLE
        },
        Json(json!({ "status": word(all), "db": word(db_ok), "storage": word(storage_ok) })),
    )
}

/// This module's slice of the OpenAPI contract (merged in `crate::openapi`).
#[derive(utoipa::OpenApi)]
#[openapi(paths(health, ready))]
pub struct Doc;
