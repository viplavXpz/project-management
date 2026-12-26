//! Versions and their items (D7), and re-processing a file.
//!
//! - `GET /api/projects/{id}/versions[?milestone=]`: studio users with `version.view_internal`
//!   get every live version in the studio shape; with `version.view_shared` only, the shared and
//!   released ones (studio shape); clients (`version.view_shared`) the client shape
//!   ([`VersionClient`]: client numbers, slot names, no studio number, creator, file name,
//!   status, failure, flags or note). A client version names its milestone as the client was
//!   shown it: the name in the plan the client has (sent or confirmed), or, for a milestone
//!   that plan does not show (never sent, or added since), its name as it is now (Plan 3B D9,
//!   gate P-6); nothing else of a never-sent plan shows.
//! - `POST /api/projects/{id}/versions {milestone_id, kind, label?}` (review: `version.upload`,
//!   final: `final.upload`): `201` with the new version.
//! - `GET|PATCH|DELETE /api/projects/{id}/versions/{vid}`: view as for the list; edit with the
//!   kind's upload capability; delete with it as the creator, or with `version.share`
//!   (`422 version_shared` once ever shared or released).
//! - `PUT .../versions/{vid}/items {items:[{slot_id, file_id | carry_from_version_id}]}` (the
//!   kind's upload capability): replaces the items until the first share
//!   (`422 version_frozen | file_not_found | file_purpose_mismatch | file_not_attachable |
//!   slot_not_found | duplicate_slot | carry_source_missing`).
//! - `PUT .../versions/{vid}/items/{sid} {file_id | carry_from_version_id}` and `DELETE` of the
//!   same path: put or take out one slot's item, keeping the others (the uploader's attach step;
//!   the read-modify-write happens under the version lock, so concurrent uploads into different
//!   slots never overwrite each other). Same capability and refusals as the full list.
//! - `POST /api/projects/{id}/files/{fid}/reprocess {exr_view?}` (the upload capability of the
//!   file's purpose: `version.upload`, `final.upload`, `brief.upload`; studio only): `202
//!   {job_id}`; `409 file_processing` while a run of the file is queued or running; another view of an
//!   EXR is `422 version_share_pending` while a share of it waits, and ends what QC said of it.
//! - `GET /api/projects/{id}/files/unattached?purpose=review|final` (the purpose's upload
//!   capability, studio only): the caller's own finished uploads no live version holds, to add
//!   to a version with `PUT .../items/{sid} {file_id}`.
//! - `DELETE /api/projects/{id}/files/{fid}` (the purpose's upload capability, studio only;
//!   briefs have their own route): soft-deletes a file no live version holds, audited
//!   (`422 file_in_version | upload_in_progress | project_archived`).
//!
//! `POST .../versions` takes `copy_items_from` (a version of the same milestone and kind): the
//! new version starts with every item of it as a carry-over.
//!
//! A studio version carries `qc`, the request to a colleague that counts for it
//! ([`crate::routes::qc`]); a client's never does.
//!
//! The creator's name appears only with `people.view_artist_names`, otherwise `"Studio"`.
//! Anything the caller may not see (another project's version, an internal version for a
//! client or a shared-only viewer, a deleted one) is the uniform `404`.

use std::collections::HashMap;

use axum::{
    Json, Router,
    body::Bytes,
    extract::{Path, Query, State, rejection::JsonRejection, rejection::QueryRejection},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post, put},
};
use chrono::{DateTime, Utc};
use db::files::{FileClientSummary, FileSummary};
use db::tx::with_user;
use db::versions::{FileRef, ItemInput, VersionClientRow, VersionRow};
use domain::can::can;
use domain::capability::Cap;
use domain::ids::{FileId, MilestoneId, ProjectId, SlotId, UserId, VersionId};
use domain::media::{FilePurpose, Fps, MediaKind, VersionKind, WatermarkMode, can_edit_items};
use domain::planning::MilestoneKind;
use domain::principal::{Principal, Side};
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::{
    AppState,
    error::ApiError,
    extract::Authed,
    routes::milestones::present,
    routes::qc::{QcView, powers},
    routes::uploads::{optional_json, outcome_of},
    scope::{has_control, instant, parse_id, parse_project_id, require_in},
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/projects/{id}/versions", get(list).post(create))
        .route(
            "/api/projects/{id}/versions/{vid}",
            get(get_one).patch(update).delete(remove),
        )
        .route("/api/projects/{id}/versions/{vid}/items", put(set_items))
        .route(
            "/api/projects/{id}/versions/{vid}/items/{sid}",
            put(put_item).delete(remove_item),
        )
        .route("/api/projects/{id}/files/{fid}/reprocess", post(reprocess))
        .route("/api/projects/{id}/files/unattached", get(unattached))
        .route(
            "/api/projects/{id}/files/{fid}",
            axum::routing::delete(delete_file),
        )
}

/// Most items one version may hold in one request.
const MAX_ITEMS: usize = 500;

/// The capability that writes a version of this kind (and uploads its files).
pub fn write_cap(kind: VersionKind) -> Cap {
    match kind {
        VersionKind::Review => Cap::VersionUpload,
        VersionKind::Final => Cap::FinalUpload,
    }
}

// ---------------------------------------------------------------------------------------------
// Response shapes
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, Serialize, utoipa::ToSchema)]
pub struct FpsView {
    pub num: u32,
    pub den: u32,
}

fn fps_view(fps: Option<Fps>) -> Option<FpsView> {
    fps.map(|f| FpsView {
        num: f.num(),
        den: f.den(),
    })
}

/// A file as studio users see it on an item.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct FileStudio {
    pub id: Uuid,
    pub purpose: FilePurpose,
    pub media_kind: MediaKind,
    /// `uploading | uploaded | processing | ready | failed | corrupt | rejected`.
    pub status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failure_code: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub width: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub height: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fps: Option<FpsView>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub frame_count: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub has_alpha: Option<bool>,
    pub original_name: String,
    pub size_bytes: i64,
    pub flags: Vec<String>,
    /// EXR files: the view transform the current renditions were made with
    /// (`standard | aces_sdr`); absent when never chosen (the default, `standard`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exr_view: Option<String>,
    /// While the file waits to be processed: how many jobs run or wait before it. Absent
    /// when it is not waiting.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub queue_ahead: Option<i64>,
    /// A ready file that is being processed again (the old preview still plays).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub reprocessing: bool,
}

impl From<FileSummary> for FileStudio {
    fn from(f: FileSummary) -> Self {
        FileStudio {
            id: f.id.as_uuid(),
            purpose: f.purpose,
            media_kind: f.media_kind,
            status: f.status,
            failure_code: f.failure_code,
            width: f.width,
            height: f.height,
            fps: fps_view(f.fps),
            frame_count: f.frame_count,
            duration_ms: f.duration_ms,
            has_alpha: f.has_alpha,
            original_name: f.original_name,
            size_bytes: f.size_bytes,
            flags: f.flags,
            exr_view: f.exr_view,
            queue_ahead: f.queue_ahead,
            reprocessing: f.reprocessing,
        }
    }
}

/// A file as clients see it: what a player needs and nothing else (D20).
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct FileClient {
    pub id: Uuid,
    pub media_kind: MediaKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub width: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub height: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fps: Option<FpsView>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub frame_count: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub has_alpha: Option<bool>,
}

impl From<FileClientSummary> for FileClient {
    fn from(f: FileClientSummary) -> Self {
        FileClient {
            id: f.id.as_uuid(),
            media_kind: f.media_kind,
            width: f.width,
            height: f.height,
            fps: fps_view(f.fps),
            frame_count: f.frame_count,
            duration_ms: f.duration_ms,
            has_alpha: f.has_alpha,
        }
    }
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ItemStudio {
    pub id: Uuid,
    pub slot_id: Uuid,
    pub slot_name: String,
    pub position: i32,
    pub file: FileStudio,
    /// The earlier version this item's file was carried over from.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub carried_from_version_id: Option<Uuid>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ItemClient {
    pub id: Uuid,
    pub slot_id: Uuid,
    /// The slot's name: clients never see original file names.
    pub slot_name: String,
    pub position: i32,
    pub file: FileClient,
}

/// A share that waits for its time.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct SharePending {
    pub due_at: String,
    /// The name with `people.view_artist_names`, otherwise `"Studio"`.
    pub asked_by: String,
    pub asked_by_me: bool,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct VersionStudio {
    pub id: Uuid,
    pub milestone_id: Uuid,
    pub kind: VersionKind,
    /// Per milestone, counting every version.
    pub number: i32,
    /// Assigned at the first share or the release.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub client_number: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// `internal | shared`.
    pub visibility: String,
    pub ever_shared: bool,
    pub watermark_mode: WatermarkMode,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shared_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub released_at: Option<String>,
    /// The creator's name with `people.view_artist_names`, otherwise `"Studio"`.
    pub created_by: String,
    /// Whether the caller created it (the creator may delete it with the upload capability).
    pub created_by_me: bool,
    pub created_at: String,
    /// Who still has a file on its way to this version (a name once; `"Studio"` without
    /// `people.view_artist_names`). Sharing is refused (`upload_unfinished`) until it is empty.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub uploading: Vec<String>,
    /// Shared, and not yet with the client: who pressed and when it goes. Until then it can be
    /// undone (`DELETE …/share`) and the version does not change.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub share_pending: Option<SharePending>,
    /// Whether the caller may share this review version with the client (D11, D12). What sharing
    /// needs besides (ready files, QC) is checked when they press.
    pub may_share: bool,
    /// Why sharing would be refused now, for whoever may share; absent when nothing is in the way
    /// and when the client has it: `project_archived | internal_milestone | empty_version |
    /// files_not_ready | upload_unfinished | review_approved`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub share_blocked: Option<String>,
    /// Whether the caller may send it for QC and withdraw a request now: their own work
    /// (`version.upload`) or any (`version.share`), while its files may still change. Never in a
    /// preview.
    pub may_ask_qc: bool,
    /// The QC request that counts for this version: the latest. `null` when nobody was asked.
    pub qc: Option<QcView>,
    pub items: Vec<ItemStudio>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct VersionClient {
    pub id: Uuid,
    pub milestone_id: Uuid,
    /// The version's milestone as it is now (shown even before the plan was ever sent).
    pub milestone_name: String,
    pub milestone_kind: MilestoneKind,
    pub kind: VersionKind,
    pub client_number: i32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shared_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub released_at: Option<String>,
    pub items: Vec<ItemClient>,
}

/// Documentation-only union: the studio shape for studio users, the client shape for clients.
#[derive(Serialize, utoipa::ToSchema)]
#[serde(untagged)]
#[allow(dead_code)]
enum VersionListDoc {
    Studio(Vec<VersionStudio>),
    Client(Vec<VersionClient>),
}

/// Documentation-only union of one version.
#[derive(Serialize, utoipa::ToSchema)]
#[serde(untagged)]
#[allow(dead_code, clippy::large_enum_variant)]
enum VersionDoc {
    Studio(VersionStudio),
    Client(VersionClient),
}

fn opt_instant(t: Option<DateTime<Utc>>) -> Option<String> {
    t.map(instant)
}

/// What a studio version shows beside its row.
struct Around {
    /// Names of the creators and uploaders, when the caller may see them.
    names: HashMap<Uuid, String>,
    /// The people with an unfinished upload, per version.
    uploading: HashMap<Uuid, Vec<Uuid>>,
    pending: HashMap<Uuid, db::share_queue::Pending>,
    /// The review versions the caller may share.
    may_share: Vec<Uuid>,
    /// Those that cannot be shared now, and why.
    blocked: HashMap<Uuid, &'static str>,
    /// The versions the caller may send for QC.
    may_ask: Vec<Uuid>,
    /// The QC request that counts, per version.
    qc: HashMap<Uuid, db::qc::QcRow>,
}

impl Around {
    fn name(&self, user: Uuid) -> String {
        self.names
            .get(&user)
            .cloned()
            .unwrap_or_else(|| "Studio".to_string())
    }
}

fn studio_view(v: VersionRow, around: &Around, me: UserId) -> VersionStudio {
    let mut uploading: Vec<String> = Vec::new();
    for user in around.uploading.get(&v.id.as_uuid()).into_iter().flatten() {
        let name = around.name(*user);
        if !uploading.contains(&name) {
            uploading.push(name);
        }
    }
    let id = v.id.as_uuid();
    let qc = around
        .qc
        .get(&v.id.as_uuid())
        .map(|q| QcView::of(q, &around.names, me));
    VersionStudio {
        uploading,
        qc,
        share_pending: around.pending.get(&id).map(|s| SharePending {
            due_at: instant(s.due_at),
            asked_by: around.name(s.asked_by),
            asked_by_me: s.asked_by == me.as_uuid(),
        }),
        may_share: around.may_share.contains(&id),
        share_blocked: around
            .blocked
            .get(&id)
            .filter(|_| around.may_share.contains(&id))
            .map(|c| (*c).to_string()),
        may_ask_qc: around.may_ask.contains(&id),
        created_by_me: v.created_by == me,
        id: v.id.as_uuid(),
        milestone_id: v.milestone_id.as_uuid(),
        kind: v.kind,
        number: v.number,
        client_number: v.client_number,
        label: v.label,
        note: v.note,
        visibility: v.visibility,
        ever_shared: v.ever_shared,
        watermark_mode: v.watermark_mode,
        shared_at: opt_instant(v.shared_at),
        released_at: opt_instant(v.released_at),
        created_by: around.name(v.created_by.as_uuid()),
        created_at: instant(v.created_at),
        items: v
            .items
            .into_iter()
            .map(|i| ItemStudio {
                id: i.id.as_uuid(),
                slot_id: i.slot_id.as_uuid(),
                slot_name: i.slot_name,
                position: i.position,
                file: i.file.into(),
                carried_from_version_id: i.carried_from.map(|v| v.as_uuid()),
            })
            .collect(),
    }
}

/// The name and kind of each milestone of the project, for the client shape (D9, gate P-6):
/// as the plan the client has shows it (the current sent or confirmed snapshot, the same source
/// as the client's plan page), and for a milestone that plan does not show, as it is now. Only
/// the milestones of versions the client can see are ever used.
async fn milestone_names(
    c: &mut PgConnection,
    project: ProjectId,
) -> Result<HashMap<Uuid, (String, MilestoneKind)>, sqlx::Error> {
    let rows: Vec<(Uuid, String, String)> =
        sqlx::query_as("select id, name, kind from app.milestones where project_id = $1")
            .bind(project.as_uuid())
            .fetch_all(&mut *c)
            .await?;
    let mut names: HashMap<Uuid, (String, MilestoneKind)> = rows
        .into_iter()
        .filter_map(|(id, name, kind)| MilestoneKind::parse(&kind).map(|k| (id, (name, k))))
        .collect();
    if let Some(shown) = db::plans::current_for_client(c, project).await? {
        for m in shown.milestones {
            if let Some(id) = m.id
                && names.contains_key(&id)
            {
                names.insert(id, (m.name, m.kind));
            }
        }
    }
    Ok(names)
}

fn client_view(
    v: VersionClientRow,
    milestones: &HashMap<Uuid, (String, MilestoneKind)>,
) -> Result<VersionClient, ApiError> {
    let (milestone_name, milestone_kind) = milestones
        .get(&v.milestone_id.as_uuid())
        .cloned()
        .ok_or(ApiError::Internal("a shared version without its milestone"))?;
    Ok(VersionClient {
        id: v.id.as_uuid(),
        milestone_id: v.milestone_id.as_uuid(),
        milestone_name,
        milestone_kind,
        kind: v.kind,
        client_number: v.client_number,
        label: v.label,
        shared_at: opt_instant(v.shared_at),
        released_at: opt_instant(v.released_at),
        items: v
            .items
            .into_iter()
            .map(|i| ItemClient {
                id: i.id.as_uuid(),
                slot_id: i.slot_id.as_uuid(),
                slot_name: i.slot_name,
                position: i.position,
                file: i.file.into(),
            })
            .collect(),
    })
}

/// The unfinished uploads of `rows`, and the names of creators and uploaders when the caller may
/// see them (without, each is `"Studio"`).
async fn around(
    c: &mut PgConnection,
    p: &Principal,
    project: ProjectId,
    rows: &[VersionRow],
    now: DateTime<Utc>,
) -> Result<Around, sqlx::Error> {
    // A version the client has, or had, takes no more files: nothing to ask for it.
    let open: Vec<Uuid> = rows
        .iter()
        .filter(|v| !v.ever_shared && !v.ever_released)
        .map(|v| v.id.as_uuid())
        .collect();
    let mut uploading: HashMap<Uuid, Vec<Uuid>> = HashMap::new();
    for u in db::uploads::unfinished_for(c, &open, now).await? {
        uploading.entry(u.version_id).or_default().push(u.user_id);
    }
    let pending = db::share_queue::pending_of(c, project).await?;
    let review: Vec<Uuid> = rows
        .iter()
        .filter(|v| v.kind == VersionKind::Review && p.preview_of.is_none())
        .map(|v| v.id.as_uuid())
        .collect();
    let may_share = db::share_queue::may_share_many(c, &review).await?;
    let standing = db::versions::standing(c, &review, p.user_id).await?;
    let blocked = standing
        .iter()
        .filter_map(|(id, s)| {
            Some((
                *id,
                db::versions::share_blocked(s, uploading.contains_key(id))?,
            ))
        })
        .collect();
    let may_ask = match powers(p, project) {
        Ok(powers) => standing
            .iter()
            .filter(|(_, s)| db::qc::may_ask(powers, s.theirs) && can_edit_items(&s.facts).is_ok())
            .map(|(id, _)| *id)
            .collect(),
        Err(_) => vec![],
    };
    let all: Vec<Uuid> = rows.iter().map(|v| v.id.as_uuid()).collect();
    let qc = db::qc::current(c, &all).await?;
    let names = if can(p, Cap::PeopleViewArtistNames, Some(project)) {
        let mut ids: Vec<Uuid> = rows
            .iter()
            .map(|v| v.created_by.as_uuid())
            .chain(uploading.values().flatten().copied())
            .chain(pending.values().map(|s| s.asked_by))
            .chain(
                qc.values()
                    .flat_map(|q| [q.asked_by.as_uuid(), q.checker.as_uuid()]),
            )
            .collect();
        ids.sort_unstable();
        ids.dedup();
        db::tasks::display_names(c, &ids).await?
    } else {
        HashMap::new()
    };
    Ok(Around {
        names,
        uploading,
        pending,
        may_share,
        blocked,
        may_ask,
        qc,
    })
}

/// Whether a studio caller may see this version: everything with `version.view_internal`,
/// client-visible ones with `version.view_shared` only (`get_studio` does not filter).
fn studio_may_view(p: &Principal, project: ProjectId, v: &VersionRow) -> bool {
    can(p, Cap::VersionViewInternal, Some(project))
        || (can(p, Cap::VersionViewShared, Some(project))
            && (v.visibility == "shared" || v.released_at.is_some()))
}

/// One version in the studio shape, for the caller (writes answer it after the change).
async fn studio_version(
    c: &mut PgConnection,
    p: &Principal,
    project: ProjectId,
    id: VersionId,
    now: DateTime<Utc>,
) -> Result<VersionStudio, ApiError> {
    let v = db::versions::get_studio(c, project, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    let around = around(c, p, project, std::slice::from_ref(&v), now).await?;
    Ok(studio_view(v, &around, p.user_id))
}

/// The version a write targets, with the write capability for its kind; otherwise `404`.
async fn writable(
    c: &mut PgConnection,
    p: &Principal,
    project: ProjectId,
    id: VersionId,
) -> Result<VersionRow, ApiError> {
    let v = db::versions::get_studio(c, project, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    require_in(p, write_cap(v.kind), project)?;
    own_job(c, project, v.milestone_id).await?;
    Ok(v)
}

/// UX review 12.1: whatever their role holds, a freelancer writes versions (and their items) only
/// on a milestone she works on: one of its people, holding one of its jobs, or holding a comment
/// on it. So does a staff artist on `project` only as a guest (audit D2, round 5, 6.1:
/// `app.current_user_limited_on`). Migrations 0100 and 0142 hold the same rule in the database;
/// this gives the clear answer `422 not_your_job` first. Other staff are not affected.
pub(crate) async fn own_job(
    c: &mut PgConnection,
    project: ProjectId,
    milestone: MilestoneId,
) -> Result<(), ApiError> {
    let ok: bool = sqlx::query_scalar(
        "select not app.current_user_limited_on($1) \
                or app.current_user_works_on_milestone($2)",
    )
    .bind(project.as_uuid())
    .bind(milestone.as_uuid())
    .fetch_one(c)
    .await?;
    if ok {
        Ok(())
    } else {
        Err(ApiError::Unprocessable("not_your_job"))
    }
}

/// UX review 12.1: brief files show to the client at once, so a freelancer does not upload them
/// (a staff member does), nor does a staff artist on `project` only as a guest (audit D2, round 5,
/// 6.1). Migrations 0100 and 0142 hold the same rule in the database.
pub(crate) async fn not_freelancer_brief(
    c: &mut PgConnection,
    project: ProjectId,
) -> Result<(), ApiError> {
    let freelancer: bool = sqlx::query_scalar("select app.current_user_limited_on($1)")
        .bind(project.as_uuid())
        .fetch_one(c)
        .await?;
    if freelancer {
        Err(ApiError::Unprocessable("freelancer_brief"))
    } else {
        Ok(())
    }
}

/// The cheap gate before any query: some capability that writes versions.
fn any_write(p: &Principal, project: ProjectId) -> Result<(), ApiError> {
    if can(p, Cap::VersionUpload, Some(project)) || can(p, Cap::FinalUpload, Some(project)) {
        Ok(())
    } else {
        Err(ApiError::NotFound)
    }
}

// ---------------------------------------------------------------------------------------------
// Reads
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
pub struct ListQuery {
    pub milestone: Option<String>,
}

#[utoipa::path(
    get, path = "/api/projects/{id}/versions", tag = "media",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id"),
           ("milestone" = Option<uuid::Uuid>, Query, description = "Only this milestone's versions")),
    responses((status = 200, body = VersionListDoc), (status = 400), (status = 404))
)]
pub(crate) async fn list(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw): Path<String>,
    query: Result<Query<ListQuery>, QueryRejection>,
) -> Result<Response, ApiError> {
    let project = parse_project_id(&raw)?;
    let internal = can(&p, Cap::VersionViewInternal, Some(project)) && p.side == Side::Studio;
    if !internal && !can(&p, Cap::VersionViewShared, Some(project)) {
        return Err(ApiError::NotFound);
    }
    let Ok(Query(query)) = query else {
        return Err(ApiError::InvalidRequest);
    };
    let milestone: Option<MilestoneId> = match query.milestone.as_deref() {
        Some(raw) => Some(parse_id(raw).map_err(|_| ApiError::InvalidRequest)?),
        None => None,
    };
    match p.side {
        Side::Client => {
            let (rows, names) = with_user(&state.db, p.user_id, async |c| {
                if !crate::scope::project_visible(c, project).await? {
                    return Err(ApiError::NotFound);
                }
                let rows = db::versions::list_client(c, project).await?;
                let names = milestone_names(c, project).await?;
                Ok::<_, ApiError>((rows, names))
            })
            .await?;
            let out: Vec<VersionClient> = rows
                .into_iter()
                .filter(|v| milestone.is_none_or(|m| v.milestone_id == m))
                .map(|v| client_view(v, &names))
                .collect::<Result<_, _>>()?;
            Ok(Json(out).into_response())
        }
        Side::Studio => {
            let now = state.clock.now();
            let (rows, around) = with_user(&state.db, p.user_id, async |c| {
                if !crate::scope::project_visible(c, project).await? {
                    return Err(ApiError::NotFound);
                }
                let rows = db::versions::list_studio(c, project, milestone, internal).await?;
                let around = around(c, &p, project, &rows, now).await?;
                Ok::<_, ApiError>((rows, around))
            })
            .await?;
            let out: Vec<VersionStudio> = rows
                .into_iter()
                .map(|v| studio_view(v, &around, p.user_id))
                .collect();
            Ok(Json(out).into_response())
        }
    }
}

#[utoipa::path(
    get, path = "/api/projects/{id}/versions/{vid}", tag = "media",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id"), ("vid" = uuid::Uuid, Path, description = "Version id")),
    responses((status = 200, body = VersionDoc), (status = 404))
)]
async fn get_one(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path((raw_project, raw_version)): Path<(String, String)>,
) -> Result<Response, ApiError> {
    let project = parse_project_id(&raw_project)?;
    if !can(&p, Cap::VersionViewInternal, Some(project))
        && !can(&p, Cap::VersionViewShared, Some(project))
    {
        return Err(ApiError::NotFound);
    }
    let id: VersionId = parse_id(&raw_version)?;
    match p.side {
        Side::Client => {
            let (v, names) = with_user(&state.db, p.user_id, async |c| {
                let v = db::versions::get_client(c, project, id)
                    .await?
                    .ok_or(ApiError::NotFound)?;
                let names = milestone_names(c, project).await?;
                Ok::<_, ApiError>((v, names))
            })
            .await?;
            Ok(Json(client_view(v, &names)?).into_response())
        }
        Side::Studio => {
            let now = state.clock.now();
            let v = with_user(&state.db, p.user_id, async |c| {
                let v = db::versions::get_studio(c, project, id)
                    .await?
                    .filter(|v| studio_may_view(&p, project, v))
                    .ok_or(ApiError::NotFound)?;
                let around = around(c, &p, project, std::slice::from_ref(&v), now).await?;
                Ok::<_, ApiError>(studio_view(v, &around, p.user_id))
            })
            .await?;
            Ok(Json(v).into_response())
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Writes
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CreateVersion {
    pub milestone_id: Uuid,
    pub kind: VersionKind,
    /// Up to 80 characters, one line.
    pub label: Option<String>,
    /// Start with every item of this version (same milestone and kind) as carry-overs: the
    /// same slots and files (`422 carry_source_missing` otherwise).
    pub copy_items_from: Option<Uuid>,
}

fn check_label(label: Option<&str>) -> Result<(), ApiError> {
    if label.is_some_and(has_control) {
        Err(ApiError::Unprocessable("invalid_label"))
    } else {
        Ok(())
    }
}

#[utoipa::path(
    post, path = "/api/projects/{id}/versions", tag = "media",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id")),
    request_body = CreateVersion,
    responses((status = 201, body = VersionStudio), (status = 400), (status = 404), (status = 422))
)]
async fn create(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw): Path<String>,
    body: Result<Json<CreateVersion>, JsonRejection>,
) -> Result<Response, ApiError> {
    let project = parse_project_id(&raw)?;
    any_write(&p, project)?;
    let Json(body) = body.map_err(ApiError::bad_json)?;
    require_in(&p, write_cap(body.kind), project)?;
    check_label(body.label.as_deref())?;
    let now = state.clock.now();
    let view = with_user(&state.db, p.user_id, async |c| {
        own_job(c, project, MilestoneId(body.milestone_id)).await?;
        let id = outcome_of(
            db::versions::create_from(
                c,
                project,
                MilestoneId(body.milestone_id),
                body.kind,
                body.label.as_deref(),
                body.copy_items_from.map(VersionId),
                p.user_id,
                now,
            )
            .await?,
        )?;
        studio_version(c, &p, project, id, now).await
    })
    .await?;
    Ok((StatusCode::CREATED, Json(view)).into_response())
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateVersion {
    /// Absent: unchanged; `null` or blank: cleared.
    #[serde(default, deserialize_with = "present")]
    #[schema(value_type = Option<String>)]
    pub label: Option<Option<String>>,
    /// Absent: unchanged; `null` or blank: cleared. Up to 500 characters.
    #[serde(default, deserialize_with = "present")]
    #[schema(value_type = Option<String>)]
    pub note: Option<Option<String>>,
}

#[utoipa::path(
    patch, path = "/api/projects/{id}/versions/{vid}", tag = "media",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id"), ("vid" = uuid::Uuid, Path, description = "Version id")),
    request_body = UpdateVersion,
    responses((status = 200, body = VersionStudio), (status = 400), (status = 404), (status = 422))
)]
async fn update(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path((raw_project, raw_version)): Path<(String, String)>,
    body: Result<Json<UpdateVersion>, JsonRejection>,
) -> Result<Json<VersionStudio>, ApiError> {
    let project = parse_project_id(&raw_project)?;
    any_write(&p, project)?;
    let id: VersionId = parse_id(&raw_version)?;
    let Json(body) = body.map_err(ApiError::bad_json)?;
    check_label(body.label.as_ref().and_then(|l| l.as_deref()))?;
    if body
        .note
        .as_ref()
        .and_then(|n| n.as_deref())
        .is_some_and(crate::scope::bad_multiline)
    {
        return Err(ApiError::Unprocessable("invalid_note"));
    }
    let now = state.clock.now();
    let view = with_user(&state.db, p.user_id, async |c| {
        writable(c, &p, project, id).await?;
        outcome_of(
            db::versions::update(
                c,
                project,
                id,
                body.label.as_ref().map(|l| l.as_deref()),
                body.note.as_ref().map(|n| n.as_deref()),
                p.user_id,
                now,
            )
            .await?,
        )?;
        studio_version(c, &p, project, id, now).await
    })
    .await?;
    Ok(Json(view))
}

#[utoipa::path(
    delete, path = "/api/projects/{id}/versions/{vid}", tag = "media",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id"), ("vid" = uuid::Uuid, Path, description = "Version id")),
    responses((status = 204), (status = 404), (status = 422, description = "version_shared | project_archived"))
)]
async fn remove(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path((raw_project, raw_version)): Path<(String, String)>,
) -> Result<Response, ApiError> {
    let project = parse_project_id(&raw_project)?;
    let sharer = can(&p, Cap::VersionShare, Some(project));
    if !sharer {
        any_write(&p, project)?;
    }
    let id: VersionId = parse_id(&raw_version)?;
    let now = state.clock.now();
    with_user(&state.db, p.user_id, async |c| {
        let v = db::versions::get_studio(c, project, id)
            .await?
            .ok_or(ApiError::NotFound)?;
        let creator = v.created_by == p.user_id && can(&p, write_cap(v.kind), Some(project));
        if !sharer && !creator {
            return Err(ApiError::NotFound);
        }
        outcome_of(db::versions::delete(c, project, id, p.user_id, now).await?)
    })
    .await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct ItemBody {
    pub slot_id: Uuid,
    /// A file uploaded for this project (exactly one of `file_id` and `carry_from_version_id`).
    pub file_id: Option<Uuid>,
    /// The same slot's file in an earlier version of the milestone, without re-uploading.
    pub carry_from_version_id: Option<Uuid>,
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct SetItems {
    /// The version's items, in order.
    pub items: Vec<ItemBody>,
}

#[utoipa::path(
    put, path = "/api/projects/{id}/versions/{vid}/items", tag = "media",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id"), ("vid" = uuid::Uuid, Path, description = "Version id")),
    request_body = SetItems,
    responses((status = 200, body = VersionStudio), (status = 400), (status = 404), (status = 422))
)]
async fn set_items(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path((raw_project, raw_version)): Path<(String, String)>,
    body: Result<Json<SetItems>, JsonRejection>,
) -> Result<Json<VersionStudio>, ApiError> {
    let project = parse_project_id(&raw_project)?;
    any_write(&p, project)?;
    let id: VersionId = parse_id(&raw_version)?;
    let Json(body) = body.map_err(ApiError::bad_json)?;
    if body.items.len() > MAX_ITEMS {
        return Err(ApiError::InvalidRequest);
    }
    let items = body
        .items
        .iter()
        .map(|i| {
            let file = match (i.file_id, i.carry_from_version_id) {
                (Some(f), None) => FileRef::Uploaded(FileId(f)),
                (None, Some(v)) => FileRef::CarryFrom(VersionId(v)),
                _ => return Err(ApiError::InvalidRequest),
            };
            Ok(ItemInput {
                slot: SlotId(i.slot_id),
                file,
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    let now = state.clock.now();
    let view = with_user(&state.db, p.user_id, async |c| {
        writable(c, &p, project, id).await?;
        outcome_of(db::versions::set_items(c, project, id, &items, p.user_id, now).await?)?;
        studio_version(c, &p, project, id, now).await
    })
    .await?;
    Ok(Json(view))
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct OneItem {
    /// A file uploaded for this project (exactly one of `file_id` and `carry_from_version_id`).
    pub file_id: Option<Uuid>,
    /// The same slot's file in an earlier version of the milestone, without re-uploading.
    pub carry_from_version_id: Option<Uuid>,
}

#[utoipa::path(
    put, path = "/api/projects/{id}/versions/{vid}/items/{sid}", tag = "media",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id"),
           ("vid" = uuid::Uuid, Path, description = "Version id"),
           ("sid" = uuid::Uuid, Path, description = "Slot id")),
    request_body = OneItem,
    responses((status = 200, body = VersionStudio), (status = 400), (status = 404), (status = 422))
)]
async fn put_item(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path((raw_project, raw_version, raw_slot)): Path<(String, String, String)>,
    body: Result<Json<OneItem>, JsonRejection>,
) -> Result<Json<VersionStudio>, ApiError> {
    let project = parse_project_id(&raw_project)?;
    any_write(&p, project)?;
    let id: VersionId = parse_id(&raw_version)?;
    let slot: SlotId = parse_id(&raw_slot)?;
    let Json(body) = body.map_err(ApiError::bad_json)?;
    let file = match (body.file_id, body.carry_from_version_id) {
        (Some(f), None) => FileRef::Uploaded(FileId(f)),
        (None, Some(v)) => FileRef::CarryFrom(VersionId(v)),
        _ => return Err(ApiError::InvalidRequest),
    };
    let now = state.clock.now();
    let view = with_user(&state.db, p.user_id, async |c| {
        writable(c, &p, project, id).await?;
        outcome_of(
            db::versions::put_item(c, project, id, ItemInput { slot, file }, p.user_id, now)
                .await?,
        )?;
        studio_version(c, &p, project, id, now).await
    })
    .await?;
    Ok(Json(view))
}

#[utoipa::path(
    delete, path = "/api/projects/{id}/versions/{vid}/items/{sid}", tag = "media",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id"),
           ("vid" = uuid::Uuid, Path, description = "Version id"),
           ("sid" = uuid::Uuid, Path, description = "Slot id")),
    responses((status = 200, body = VersionStudio), (status = 400), (status = 404), (status = 422))
)]
async fn remove_item(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path((raw_project, raw_version, raw_slot)): Path<(String, String, String)>,
) -> Result<Json<VersionStudio>, ApiError> {
    let project = parse_project_id(&raw_project)?;
    any_write(&p, project)?;
    let id: VersionId = parse_id(&raw_version)?;
    let slot: SlotId = parse_id(&raw_slot)?;
    let now = state.clock.now();
    let view = with_user(&state.db, p.user_id, async |c| {
        writable(c, &p, project, id).await?;
        outcome_of(db::versions::remove_item(c, project, id, slot, p.user_id, now).await?)?;
        studio_version(c, &p, project, id, now).await
    })
    .await?;
    Ok(Json(view))
}

#[derive(Debug, Default, Deserialize, utoipa::ToSchema)]
pub struct Reprocess {
    /// EXR files only: `standard` (sRGB) or `aces_sdr`.
    pub exr_view: Option<String>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ReprocessQueued {
    pub job_id: Uuid,
}

#[utoipa::path(
    post, path = "/api/projects/{id}/files/{fid}/reprocess", tag = "media",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id"), ("fid" = uuid::Uuid, Path, description = "File id")),
    request_body(content = Reprocess, description = "Optional"),
    responses((status = 202, body = ReprocessQueued), (status = 400), (status = 404),
              (status = 409, description = "file_processing"), (status = 422))
)]
async fn reprocess(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path((raw_project, raw_file)): Path<(String, String)>,
    body: Bytes,
) -> Result<Response, ApiError> {
    let project = parse_project_id(&raw_project)?;
    any_file_write(&p, project)?;
    let file: FileId = parse_id(&raw_file)?;
    let body: Reprocess = optional_json(&body)?;
    let now = state.clock.now();
    let job = with_user(&state.db, p.user_id, async |c| {
        file_writable(c, &p, project, file).await?;
        match db::files::request_reprocess(
            c,
            project,
            file,
            body.exr_view.as_deref(),
            p.user_id,
            now,
        )
        .await?
        {
            db::versions::Outcome::Refused("file_processing") => {
                Err(ApiError::Conflict("file_processing"))
            }
            other => outcome_of(other),
        }
    })
    .await?;
    Ok((
        StatusCode::ACCEPTED,
        Json(ReprocessQueued {
            job_id: job.as_uuid(),
        }),
    )
        .into_response())
}

/// The cheap gate of the file writes: a studio user with some upload capability.
fn any_file_write(p: &Principal, project: ProjectId) -> Result<(), ApiError> {
    if p.side == Side::Studio
        && [Cap::VersionUpload, Cap::FinalUpload, Cap::BriefUpload]
            .into_iter()
            .any(|cap| can(p, cap, Some(project)))
    {
        Ok(())
    } else {
        Err(ApiError::NotFound)
    }
}

/// The file a write targets, with the upload capability of its purpose (B-9); otherwise `404`.
async fn file_writable(
    c: &mut PgConnection,
    p: &Principal,
    project: ProjectId,
    file: FileId,
) -> Result<FilePurpose, ApiError> {
    let purpose: Option<String> =
        sqlx::query_scalar("select purpose from app.files where id = $1 and project_id = $2")
            .bind(file.as_uuid())
            .bind(project.as_uuid())
            .fetch_optional(&mut *c)
            .await?;
    let purpose = purpose
        .as_deref()
        .and_then(FilePurpose::from_key)
        .ok_or(ApiError::NotFound)?;
    require_in(p, crate::routes::uploads::purpose_cap(purpose), project)?;
    own_job_of_file(c, project, file).await?;
    Ok(purpose)
}

/// UX review 12.1 for a file write (re-process, delete; review of the lead page, minor 5): a
/// freelancer writes a file only when every milestone it is known on is one of her own jobs: the
/// versions holding it and the version its upload was for (migration 0109,
/// `app.current_user_works_on_file`). A file known on none is left to the capability check. A
/// staff artist on `project` only as a guest is held to the same (round 5, 6.1); other staff are
/// not affected.
async fn own_job_of_file(
    c: &mut PgConnection,
    project: ProjectId,
    file: FileId,
) -> Result<(), ApiError> {
    let ok: bool = sqlx::query_scalar(
        "select not app.current_user_limited_on($1) or app.current_user_works_on_file($2)",
    )
    .bind(project.as_uuid())
    .bind(file.as_uuid())
    .fetch_one(c)
    .await?;
    if ok {
        Ok(())
    } else {
        Err(ApiError::Unprocessable("not_your_job"))
    }
}

#[derive(Debug, Deserialize)]
pub struct UnattachedQuery {
    pub purpose: Option<String>,
}

/// One of the caller's uploads no live version holds. No original name: like every list a
/// client could ever be shown, it is picked by kind, size and time (the studio item shows the
/// name once attached).
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct UnattachedFile {
    pub file_id: Uuid,
    pub uploaded_at: String,
    pub size_bytes: i64,
    pub media_kind: MediaKind,
    /// `uploaded | processing | ready`.
    pub status: String,
}

#[utoipa::path(
    get, path = "/api/projects/{id}/files/unattached", tag = "media",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id"),
           ("purpose" = String, Query, description = "`review` or `final`")),
    responses((status = 200, body = Vec<UnattachedFile>), (status = 400), (status = 404))
)]
async fn unattached(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw): Path<String>,
    query: Result<Query<UnattachedQuery>, QueryRejection>,
) -> Result<Json<Vec<UnattachedFile>>, ApiError> {
    let project = parse_project_id(&raw)?;
    any_write(&p, project)?;
    if p.side != Side::Studio {
        return Err(ApiError::NotFound);
    }
    let Ok(Query(query)) = query else {
        return Err(ApiError::InvalidRequest);
    };
    let purpose = match query.purpose.as_deref() {
        Some("review") => FilePurpose::Review,
        Some("final") => FilePurpose::Final,
        _ => return Err(ApiError::InvalidRequest),
    };
    require_in(&p, crate::routes::uploads::purpose_cap(purpose), project)?;
    let rows = with_user(&state.db, p.user_id, async |c| {
        if !crate::scope::project_visible(c, project).await? {
            return Err(ApiError::NotFound);
        }
        Ok(db::files::list_unattached(c, project, purpose).await?)
    })
    .await?;
    Ok(Json(
        rows.into_iter()
            .map(|r| UnattachedFile {
                file_id: r.id.as_uuid(),
                uploaded_at: instant(r.uploaded_at),
                size_bytes: r.size_bytes,
                media_kind: r.media_kind,
                status: r.status,
            })
            .collect(),
    ))
}

#[utoipa::path(
    delete, path = "/api/projects/{id}/files/{fid}", tag = "media",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id"), ("fid" = uuid::Uuid, Path, description = "File id")),
    responses((status = 204), (status = 404),
              (status = 422, description = "file_in_version | upload_in_progress | project_archived"))
)]
async fn delete_file(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path((raw_project, raw_file)): Path<(String, String)>,
) -> Result<Response, ApiError> {
    let project = parse_project_id(&raw_project)?;
    any_file_write(&p, project)?;
    let file: FileId = parse_id(&raw_file)?;
    let now = state.clock.now();
    with_user(&state.db, p.user_id, async |c| {
        // Briefs are deleted through their own route (uploader or project.edit).
        if file_writable(c, &p, project, file).await? == FilePurpose::Brief {
            return Err(ApiError::NotFound);
        }
        outcome_of(db::files::soft_delete(c, project, file, p.user_id, now).await?)
    })
    .await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// This module's slice of the OpenAPI contract (merged in `crate::openapi`).
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(
        list,
        get_one,
        create,
        update,
        remove,
        set_items,
        put_item,
        remove_item,
        reprocess,
        unattached,
        delete_file
    ),
    components(schemas(
        FpsView,
        FileStudio,
        FileClient,
        ItemStudio,
        ItemClient,
        VersionStudio,
        VersionClient,
        VersionListDoc,
        VersionDoc,
        CreateVersion,
        UpdateVersion,
        ItemBody,
        SetItems,
        OneItem,
        Reprocess,
        ReprocessQueued,
        UnattachedFile
    ))
)]
pub struct Doc;
