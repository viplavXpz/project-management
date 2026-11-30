//! Final delivery (Plan 3, Task 13; D8).
//!
//! `GET /api/projects/{id}/delivery` (`project.view`):
//! - clients: the released finals (client number, label, release time; per master the slot name,
//!   kind and size; never the original file name), and the finals the studio took back
//!   (`withdrawn`: client number, label, when and the studio's reason, Plan 3B D11), read from
//!   the client-safe history; never who withdrew them;
//! - studio: every final version with its masters (original names, statuses), whether it was
//!   ever released and its current withdrawal, plus the download log of final masters from the
//!   audit trail (who and when). Storage keeps no access log, so an entry means a download link
//!   was issued.
//!
//! Releasing and withdrawing are `POST …/versions/{vid}/{release,withdraw}` (`routes::sharing`);
//! downloading is `POST …/files/{fid}/download` (`routes::downloads`).

use axum::{
    Json, Router,
    extract::{Path, State},
    response::{IntoResponse, Response},
    routing::get,
};
use chrono::{DateTime, Utc};
use domain::can::can;
use domain::capability::Cap;
use domain::media::{MediaKind, VersionKind};
use domain::principal::Side;
use serde::Serialize;
use uuid::Uuid;

use crate::{
    AppState,
    error::ApiError,
    extract::Authed,
    scope::{instant, load_in_project, parse_project_id},
};

pub fn router() -> Router<AppState> {
    Router::new().route("/api/projects/{id}/delivery", get(delivery))
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct FinalFileClient {
    pub file_id: Uuid,
    pub slot_id: Uuid,
    pub slot_name: String,
    pub media_kind: MediaKind,
    pub size_bytes: i64,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct FinalVersionClient {
    pub id: Uuid,
    pub client_number: i32,
    pub label: Option<String>,
    pub released_at: String,
    pub items: Vec<FinalFileClient>,
}

/// A final the studio took back after releasing it (Plan 3B D11). The client reads the reason.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct WithdrawnFinalClient {
    pub client_number: i32,
    pub label: Option<String>,
    pub withdrawn_at: String,
    pub reason: String,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct DeliveryClient {
    pub finals: Vec<FinalVersionClient>,
    /// Withdrawn finals not released again, oldest withdrawal first.
    pub withdrawn: Vec<WithdrawnFinalClient>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct FinalFileStudio {
    pub file_id: Uuid,
    pub slot_id: Uuid,
    pub slot_name: String,
    pub media_kind: MediaKind,
    pub size_bytes: i64,
    pub original_name: String,
    /// `uploading | uploaded | processing | ready | failed | corrupt | rejected`.
    pub status: String,
    pub failure_code: Option<String>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct FinalVersionStudio {
    pub id: Uuid,
    pub milestone_id: Uuid,
    pub number: i32,
    pub client_number: Option<i32>,
    pub label: Option<String>,
    pub released_at: Option<String>,
    /// Released at least once (stays true after a withdrawal: the version stays frozen).
    pub ever_released: bool,
    /// When the release was withdrawn (absent unless withdrawn and not released again).
    pub withdrawn_at: Option<String>,
    /// The reason the client reads for the withdrawal.
    pub withdraw_reason: Option<String>,
    pub created_at: String,
    pub items: Vec<FinalFileStudio>,
}

/// One issued download link of a final master.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct DownloadLogEntry {
    pub file_id: Uuid,
    /// The downloader's name (studio names need `people.view_artist_names`, otherwise "Studio").
    pub who: String,
    pub side: String,
    pub at: String,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct DeliveryStudio {
    pub finals: Vec<FinalVersionStudio>,
    pub downloads: Vec<DownloadLogEntry>,
}

/// Documentation-only union: the studio shape for studio users, the client shape for clients.
#[derive(Serialize, utoipa::ToSchema)]
#[serde(untagged)]
#[allow(dead_code)]
enum DeliveryDoc {
    Studio(DeliveryStudio),
    Client(DeliveryClient),
}

type LogRaw = (Option<Uuid>, Option<String>, Option<String>, DateTime<Utc>);

#[utoipa::path(
    get, path = "/api/projects/{id}/delivery", tag = "media",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id")),
    responses((status = 200, body = DeliveryDoc), (status = 404))
)]
async fn delivery(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw): Path<String>,
) -> Result<Response, ApiError> {
    let project = parse_project_id(&raw)?;
    match p.side {
        Side::Client => {
            let (rows, withdrawn) =
                load_in_project(&state, &p, project, Cap::ProjectView, async |c| {
                    if db::projects::get_client(c, project).await?.is_none() {
                        return Ok(None);
                    }
                    let rows = db::finals::list_client(c, project).await?;
                    let withdrawn = db::finals::list_client_withdrawn(c, project).await?;
                    Ok(Some((rows, withdrawn)))
                })
                .await?;
            let finals = rows
                .into_iter()
                .map(|v| FinalVersionClient {
                    id: v.id.as_uuid(),
                    client_number: v.client_number,
                    label: v.label,
                    released_at: instant(v.released_at),
                    items: v
                        .items
                        .into_iter()
                        .map(|i| FinalFileClient {
                            file_id: i.file_id.as_uuid(),
                            slot_id: i.slot_id.as_uuid(),
                            slot_name: i.slot_name,
                            media_kind: i.media_kind,
                            size_bytes: i.size_bytes,
                        })
                        .collect(),
                })
                .collect();
            let withdrawn = withdrawn
                .into_iter()
                .map(|w| WithdrawnFinalClient {
                    client_number: w.client_number,
                    label: w.label,
                    withdrawn_at: instant(w.withdrawn_at),
                    reason: w.reason,
                })
                .collect();
            Ok(Json(DeliveryClient { finals, withdrawn }).into_response())
        }
        Side::Studio => {
            let see_names = can(&p, Cap::PeopleViewArtistNames, Some(project));
            let (versions, log) =
                load_in_project(&state, &p, project, Cap::ProjectView, async |c| {
                    if db::projects::get_studio(c, project).await?.is_none() {
                        return Ok(None);
                    }
                    let versions = db::finals::list_studio(c, project).await?;
                    let log: Vec<LogRaw> = sqlx::query_as(
                        "select a.target_id, u.display_name, u.side, a.at \
                         from app.audit_events a \
                         left join app.users u on u.id = a.actor_user_id \
                         where a.action = 'file.downloaded' and a.data->>'purpose' = 'final' \
                           and a.data->>'project' = $1 \
                         order by a.at, a.id",
                    )
                    .bind(project.to_string())
                    .fetch_all(&mut *c)
                    .await?;
                    Ok(Some((versions, log)))
                })
                .await?;
            let finals = versions
                .into_iter()
                .filter(|v| v.kind == VersionKind::Final)
                .map(|v| FinalVersionStudio {
                    id: v.id.as_uuid(),
                    milestone_id: v.milestone_id.as_uuid(),
                    number: v.number,
                    client_number: v.client_number,
                    label: v.label,
                    released_at: v.released_at.map(instant),
                    ever_released: v.ever_released,
                    withdrawn_at: v.withdrawn_at.map(instant),
                    withdraw_reason: v.withdraw_reason,
                    created_at: instant(v.created_at),
                    items: v
                        .items
                        .into_iter()
                        .map(|i| FinalFileStudio {
                            file_id: i.file.id.as_uuid(),
                            slot_id: i.slot_id.as_uuid(),
                            slot_name: i.slot_name,
                            media_kind: i.file.media_kind,
                            size_bytes: i.file.size_bytes,
                            original_name: i.file.original_name,
                            status: i.file.status,
                            failure_code: i.file.failure_code,
                        })
                        .collect(),
                })
                .collect();
            let downloads = log
                .into_iter()
                .filter_map(|(file, name, side, at)| {
                    let side = side.unwrap_or_else(|| "studio".to_string());
                    let who = match name {
                        Some(n) if side == "client" || see_names => n,
                        _ => "Studio".to_string(),
                    };
                    Some(DownloadLogEntry {
                        file_id: file?,
                        who,
                        side,
                        at: instant(at),
                    })
                })
                .collect();
            Ok(Json(DeliveryStudio { finals, downloads }).into_response())
        }
    }
}

/// This module's slice of the OpenAPI contract (merged in `crate::openapi`).
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(delivery),
    components(schemas(
        DeliveryStudio,
        DeliveryClient,
        DeliveryDoc,
        WithdrawnFinalClient,
        FinalVersionStudio,
        FinalVersionClient,
        FinalFileStudio,
        FinalFileClient,
        DownloadLogEntry
    ))
)]
pub struct Doc;
