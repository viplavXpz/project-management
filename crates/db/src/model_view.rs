//! The studio's 3D look for clients per file (D36): the lighting preset and the exposure every
//! viewer of a model gets, and that every pin records.
//!
//! Written by the studio (`version.upload`, checked by the caller) under the project lock, with
//! before and after values in the audit entry (`model_view.changed`). Read for the media
//! manifest of both audiences (the columns are readable wherever the file is).

use chrono::{DateTime, Utc};
use domain::ids::{FileId, ProjectId, UserId};
use domain::review::{Lighting, MAX_EXPOSURE, MIN_EXPOSURE};
use serde_json::json;
use sqlx::PgConnection;

use crate::audit::record;
use crate::versions::{Outcome, audit_entry, lock_media_project};

/// The look of one model file.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ModelLook {
    pub lighting: Lighting,
    pub exposure: f64,
}

impl Default for ModelLook {
    fn default() -> Self {
        ModelLook {
            lighting: Lighting::Studio,
            exposure: 1.0,
        }
    }
}

fn look_from(row: (String, f32)) -> Result<ModelLook, sqlx::Error> {
    let lighting = Lighting::parse(&row.0)
        .ok_or_else(|| sqlx::Error::Decode(format!("unknown lighting {:?}", row.0).into()))?;
    Ok(ModelLook {
        lighting,
        exposure: f64::from(row.1),
    })
}

/// The look of `file`, or `None` when the caller cannot see it.
pub async fn get(conn: &mut PgConnection, file: FileId) -> Result<Option<ModelLook>, sqlx::Error> {
    let row: Option<(String, f32)> =
        sqlx::query_as("select model_lighting, model_exposure from app.files where id = $1")
            .bind(file.as_uuid())
            .fetch_optional(&mut *conn)
            .await?;
    row.map(look_from).transpose()
}

/// Set the look clients get (Concurrency rule 1: the project lock first).
///
/// Refused: `bad_exposure` (outside 0.25-4), `not_a_model` (any other file kind),
/// `project_archived`. A file the caller cannot see is `NotFound`. Writing the look a file
/// already has changes nothing and writes no audit entry.
pub async fn set(
    conn: &mut PgConnection,
    project: ProjectId,
    file: FileId,
    look: ModelLook,
    by: UserId,
    preview_of: Option<UserId>,
    now: DateTime<Utc>,
) -> Result<Outcome<ModelLook>, sqlx::Error> {
    let Some(locked) = lock_media_project(conn, project).await? else {
        return Ok(Outcome::NotFound);
    };
    let now = crate::history::after_lock(conn, project, now).await?;
    let found: Option<(String, String, f32)> = sqlx::query_as(
        "select media_kind, model_lighting, model_exposure from app.files \
         where id = $1 and project_id = $2 and deleted_at is null and purpose = 'review'",
    )
    .bind(file.as_uuid())
    .bind(project.as_uuid())
    .fetch_optional(&mut *conn)
    .await?;
    let Some((kind, lighting, exposure)) = found else {
        return Ok(Outcome::NotFound);
    };
    if locked.archived {
        return Ok(Outcome::Refused("project_archived"));
    }
    if kind != "model" {
        return Ok(Outcome::Refused("not_a_model"));
    }
    if !look.exposure.is_finite() || !(MIN_EXPOSURE..=MAX_EXPOSURE).contains(&look.exposure) {
        return Ok(Outcome::Refused("bad_exposure"));
    }
    let before = look_from((lighting, exposure))?;
    // The column is a real: compare what it would store.
    let stored = f64::from(look.exposure as f32);
    if before.lighting == look.lighting && (before.exposure - stored).abs() < f64::EPSILON {
        return Ok(Outcome::Done(before));
    }
    sqlx::query("update app.files set model_lighting = $2, model_exposure = $3 where id = $1")
        .bind(file.as_uuid())
        .bind(look.lighting.as_str())
        .bind(look.exposure as f32)
        .execute(&mut *conn)
        .await?;
    let mut entry = audit_entry(
        by,
        "model_view.changed",
        "file",
        file.as_uuid(),
        json!({
            "project": project,
            "before": { "lighting": before.lighting.as_str(), "exposure": before.exposure },
            "after": { "lighting": look.lighting.as_str(), "exposure": look.exposure },
        }),
        now,
    );
    entry.preview_of = preview_of;
    record(conn, entry).await?;
    Ok(Outcome::Done(ModelLook {
        lighting: look.lighting,
        exposure: stored,
    }))
}
