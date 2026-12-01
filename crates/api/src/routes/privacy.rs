//! Personal data (Plan 8 H5, D11–D13), `users.manage` only (Admin-class; anything else is the
//! uniform `404`, a preview `403 preview_read_only` for the erasure).
//!
//! - `GET /api/admin/people/{id}/privacy`: who the person is and the agreement notes on their
//!   projects (those mentioning them first): the candidates the Admin may choose to redact.
//! - `GET /api/admin/people/{id}/data-export`: everything held about the person as one JSON
//!   attachment (`db::privacy::SECTIONS`). Logged in the privacy ledger and audited
//!   `privacy.exported` with section counts, never content.
//! - `POST /api/admin/people/{id}/erase {confirm_name, reason, redact_notes}`: erasure as
//!   anonymisation (`db::privacy::erase`): `204`; `422 cannot_erase_self | last_admin |
//!   confirm_mismatch | not_on_their_projects | already_erased | invalid_reason |
//!   reason_has_personal_data | role_exceeds_actor`.
//! - `POST /api/admin/people/{id}/notes/{note}/redact {reason}`: remove one agreement note on
//!   one of the person's projects on its own (gate C-12; for example a note found after their
//!   erasure): `204`; `422 invalid_reason | reason_has_personal_data | not_on_their_projects |
//!   already_redacted`. Logged in the privacy ledger (replayed after a restore) and audited.
//! - `POST /api/admin/people/{id}/clear-sign-in-lock`: forget the wrong sign-in codes on the
//!   person's email and phone (gate P-2), audited `user.sign_in_lock_cleared`:
//!   `200 {"cleared": n}` (the code challenges that had failures).
//!
//! Nothing here logs a value: no name, contact, note or reason reaches a log line (D14).

use axum::{
    Json, Router,
    extract::{Path, State, rejection::JsonRejection},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use chrono::NaiveDate;
use db::audit::{AuditEntry, record};
use db::privacy::{self, EraseInput, EraseOutcome, RedactOutcome};
use db::tx::with_user;
use domain::capability::Cap;
use domain::ids::{OnBehalfId, UserId};
use domain::principal::Side;
use serde::{Deserialize, Serialize};
use serde_json::json;
use uuid::Uuid;

use crate::{
    AppState,
    error::ApiError,
    extract::Authed,
    scope::{instant, parse_id, require},
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/admin/people/{id}/privacy", get(summary))
        .route("/api/admin/people/{id}/data-export", get(export))
        .route("/api/admin/people/{id}/erase", post(erase))
        .route(
            "/api/admin/people/{id}/notes/{note}/redact",
            post(redact_note),
        )
        .route(
            "/api/admin/people/{id}/clear-sign-in-lock",
            post(clear_sign_in_lock),
        )
}

/// An agreement note on one of the person's projects.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct PrivacyNoteView {
    pub id: Uuid,
    pub project_code: String,
    pub project_name: String,
    pub agreed_on: NaiveDate,
    pub recorded_at: String,
    pub note: String,
    /// The note contains the person's name, email or phone.
    pub mentions: bool,
    /// Already removed at someone's request.
    pub redacted: bool,
}

/// The person as the personal-data page shows them.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct PersonPrivacyView {
    pub id: Uuid,
    pub display_name: String,
    /// `studio | client`.
    pub side: &'static str,
    pub status: String,
    /// Set once the person has been erased.
    pub erased_at: Option<String>,
    /// Notes mentioning them first, then the other notes on their projects.
    pub notes: Vec<PrivacyNoteView>,
}

fn side_str(s: Side) -> &'static str {
    match s {
        Side::Studio => "studio",
        Side::Client => "client",
    }
}

#[utoipa::path(
    get, path = "/api/admin/people/{id}/privacy", tag = "admin",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "User id")),
    responses((status = 200, body = PersonPrivacyView), (status = 404))
)]
async fn summary(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw): Path<String>,
) -> Result<Json<PersonPrivacyView>, ApiError> {
    require(&p, Cap::UsersManage)?;
    let user: UserId = parse_id(&raw)?;
    let (person, notes) = with_user(&state.db, p.user_id, async |c| {
        let person = privacy::person(c, user).await?.ok_or(ApiError::NotFound)?;
        let notes = privacy::note_candidates(c, user).await?;
        Ok::<_, ApiError>((person, notes))
    })
    .await?;
    Ok(Json(PersonPrivacyView {
        id: person.id.as_uuid(),
        display_name: person.display_name,
        side: side_str(person.side),
        status: person.status,
        erased_at: person.erased_at.map(instant),
        notes: notes
            .into_iter()
            .map(|n| PrivacyNoteView {
                id: n.id.as_uuid(),
                project_code: n.project_code,
                project_name: n.project_name,
                agreed_on: n.agreed_on,
                recorded_at: instant(n.recorded_at),
                note: n.note,
                mentions: n.mentions,
                redacted: n.redacted,
            })
            .collect(),
    }))
}

#[utoipa::path(
    get, path = "/api/admin/people/{id}/data-export", tag = "admin",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "User id")),
    responses(
        (status = 200, description = "The person's data as a JSON attachment", content_type = "application/json", body = Object),
        (status = 404)
    )
)]
async fn export(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw): Path<String>,
) -> Result<Response, ApiError> {
    require(&p, Cap::UsersManage)?;
    let user: UserId = parse_id(&raw)?;
    if let Some(limited) = crate::abuse::privacy_limit(&state, p.user_id).await? {
        return Ok(limited);
    }
    let now = state.clock.now();
    let body = with_user(&state.db, p.user_id, async |c| {
        let sections = privacy::export_person(c, user)
            .await?
            .ok_or(ApiError::NotFound)?;
        privacy::log_export(c, user, now).await?;
        record(
            c,
            AuditEntry {
                actor: Some(p.user_id),
                preview_of: p.preview_of,
                action: "privacy.exported",
                target_type: "user",
                target_id: Some(user.as_uuid()),
                data: json!({ "sections": privacy::section_counts(&sections) }),
                at: now,
            },
        )
        .await?;
        Ok::<_, ApiError>(json!({
            "format": "xperienz-person-data/1",
            "person_id": user,
            "exported_at": instant(now),
            "sections": sections,
        }))
    })
    .await?;
    let name = format!(
        "attachment; filename=\"person-data-{}-{}.json\"",
        user.as_uuid(),
        now.format("%Y%m%d")
    );
    Ok((
        [
            (header::CONTENT_TYPE, "application/json".to_string()),
            (header::CONTENT_DISPOSITION, name),
            (header::CACHE_CONTROL, "no-store".to_string()),
        ],
        serde_json::to_vec_pretty(&body).map_err(|_| ApiError::Internal("export encoding"))?,
    )
        .into_response())
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct EraseBody {
    /// The person's name, typed by the Admin.
    pub confirm_name: String,
    /// Why (1–300 characters, without the person's name or contact details).
    pub reason: String,
    /// Agreement notes (on-behalf record ids) to replace; each on one of their projects.
    #[serde(default)]
    pub redact_notes: Vec<Uuid>,
}

#[utoipa::path(
    post, path = "/api/admin/people/{id}/erase", tag = "admin",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "User id")),
    request_body = EraseBody,
    responses(
        (status = 204), (status = 400), (status = 403), (status = 404),
        (status = 422, description = "cannot_erase_self, last_admin, confirm_mismatch, not_on_their_projects, already_erased, invalid_reason, reason_has_personal_data, role_exceeds_actor")
    )
)]
async fn erase(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw): Path<String>,
    body: Result<Json<EraseBody>, JsonRejection>,
) -> Result<Response, ApiError> {
    require(&p, Cap::UsersManage)?;
    let user: UserId = parse_id(&raw)?;
    if let Some(limited) = crate::abuse::privacy_limit(&state, p.user_id).await? {
        return Ok(limited);
    }
    let Ok(Json(body)) = body else {
        return Err(ApiError::InvalidRequest);
    };
    if body.redact_notes.len() > 500 {
        return Err(ApiError::InvalidRequest);
    }
    let now = state.clock.now();
    let input = EraseInput {
        user,
        confirm_name: body.confirm_name,
        reason: body.reason,
        redact: body.redact_notes.into_iter().map(OnBehalfId).collect(),
    };
    with_user(&state.db, p.user_id, async |c| {
        // Nobody erases someone whose role holds more than their own (review C-1).
        if let Some(person) = privacy::person(c, user).await?
            && let Some(role) = person.role_id
            && let Some(role) = db::roles::get_role(c, role).await?
            && user != p.user_id
            && !crate::scope::role_within_actor(&p, &role)
        {
            return Err(ApiError::Unprocessable("role_exceeds_actor"));
        }
        match privacy::erase(c, p.user_id, &input, now).await? {
            EraseOutcome::Erased { .. } => Ok(()),
            EraseOutcome::NotFound => Err(ApiError::NotFound),
            EraseOutcome::Refused(code) => Err(ApiError::Unprocessable(code)),
        }
    })
    .await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct RedactNoteBody {
    /// Why (1–300 characters, without the person's name or contact details).
    pub reason: String,
}

#[utoipa::path(
    post, path = "/api/admin/people/{id}/notes/{note}/redact", tag = "admin",
    security(("session" = [])),
    params(
        ("id" = uuid::Uuid, Path, description = "User id"),
        ("note" = uuid::Uuid, Path, description = "On-behalf record id (the agreement note)")
    ),
    request_body = RedactNoteBody,
    responses(
        (status = 204), (status = 400), (status = 403), (status = 404),
        (status = 422, description = "invalid_reason, reason_has_personal_data, not_on_their_projects, already_redacted")
    )
)]
async fn redact_note(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path((raw, raw_note)): Path<(String, String)>,
    body: Result<Json<RedactNoteBody>, JsonRejection>,
) -> Result<Response, ApiError> {
    require(&p, Cap::UsersManage)?;
    let user: UserId = parse_id(&raw)?;
    let note: OnBehalfId = parse_id(&raw_note)?;
    if let Some(limited) = crate::abuse::privacy_limit(&state, p.user_id).await? {
        return Ok(limited);
    }
    let Ok(Json(body)) = body else {
        return Err(ApiError::InvalidRequest);
    };
    let now = state.clock.now();
    with_user(&state.db, p.user_id, async |c| match privacy::redact_note(
        c,
        p.user_id,
        user,
        note,
        &body.reason,
        now,
    )
    .await?
    {
        RedactOutcome::Redacted => Ok(()),
        RedactOutcome::NotFound => Err(ApiError::NotFound),
        RedactOutcome::Refused(code) => Err(ApiError::Unprocessable(code)),
    })
    .await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// How many code challenges had wrong codes that were forgotten.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct SignInLockCleared {
    pub cleared: i32,
}

#[utoipa::path(
    post, path = "/api/admin/people/{id}/clear-sign-in-lock", tag = "admin",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "User id")),
    responses((status = 200, body = SignInLockCleared), (status = 403), (status = 404))
)]
async fn clear_sign_in_lock(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw): Path<String>,
) -> Result<Json<SignInLockCleared>, ApiError> {
    require(&p, Cap::UsersManage)?;
    let user: UserId = parse_id(&raw)?;
    let now = state.clock.now();
    let cleared = with_user(&state.db, p.user_id, async |c| {
        if privacy::person(c, user).await?.is_none() {
            return Err(ApiError::NotFound);
        }
        let cleared = db::auth_hygiene::clear_sign_in_lock(c, user).await?;
        record(
            c,
            AuditEntry {
                actor: Some(p.user_id),
                preview_of: p.preview_of,
                action: "user.sign_in_lock_cleared",
                target_type: "user",
                target_id: Some(user.as_uuid()),
                data: json!({ "challenges": cleared }),
                at: now,
            },
        )
        .await?;
        Ok::<_, ApiError>(cleared)
    })
    .await?;
    Ok(Json(SignInLockCleared { cleared }))
}

/// This module's slice of the OpenAPI contract (merged in `crate::openapi`).
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(summary, export, erase, redact_note, clear_sign_in_lock),
    components(schemas(
        PersonPrivacyView,
        PrivacyNoteView,
        EraseBody,
        RedactNoteBody,
        SignInLockCleared
    ))
)]
pub struct Doc;
