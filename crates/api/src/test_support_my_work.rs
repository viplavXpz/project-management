//! The My work fixture for the browser tests (Plan 5 S4; cargo feature `test-endpoints` only).
//!
//! `POST /api/test/my-work-fixture` adds to what `POST /api/test/seed` and then
//! `POST /api/test/schedule-fixture {size: "small"}` made (call both first). Dates are relative
//! to the server's "today" (IST). It gives Meera, besides her schedule work, one item in each
//! group on SCH-A "Lumen film":
//!
//! - "Concept boards": an internal milestone that ended yesterday (Overdue);
//! - "Colour pass": an internal milestone due today (Today);
//! - "Master export": a task of the Final delivery milestone (Delivery link, "Upload masters";
//!   never set Done from My work, gate S-1);
//! - "Clean plates": a task of the internal milestone "Retouch" (Later): the task an artist
//!   finishes from My work;
//! - plus her existing Layout review (a review milestone: Versions link, no status buttons).
//!
//! Answers the ids and Meera's email.

use axum::{Json, Router, extract::State, routing::post};
use chrono::Duration;
use db::testing::StudioFixture;
use domain::ids::{MilestoneId, ProjectId, StudioId, UserId};
use domain::planning::{MilestoneKind, today_ist};
use serde_json::{Value, json};
use sqlx::postgres::PgPoolOptions;
use uuid::Uuid;

use crate::{AppState, error::ApiError};

pub fn router() -> Router<AppState> {
    Router::new().route("/api/test/my-work-fixture", post(my_work_fixture))
}

async fn my_work_fixture(State(state): State<AppState>) -> Result<Json<Value>, ApiError> {
    if !crate::test_support::allowed_origin(&state.config.app_origin)
        || state.config.migrator_database_url.is_empty()
    {
        return Err(ApiError::NotFound);
    }
    let admin = PgPoolOptions::new()
        .max_connections(2)
        .connect(&state.config.migrator_database_url)
        .await?;
    let studio: Uuid =
        sqlx::query_scalar("select id from app.studios order by created_at desc, id desc limit 1")
            .fetch_optional(&admin)
            .await?
            .ok_or(ApiError::Unprocessable("no_studio"))?;
    let s = StudioFixture {
        admin: admin.clone(),
        id: StudioId(studio),
    };
    let today = today_ist(state.clock.now());
    let day = |n: i64| today + Duration::days(n);

    let meera: Uuid = sqlx::query_scalar(
        "select id from app.users where studio_id = $1 and email = 'meera@xperie.nz'",
    )
    .bind(studio)
    .fetch_optional(&admin)
    .await?
    .ok_or(ApiError::Unprocessable("no_schedule_fixture"))?;
    let project: Uuid = sqlx::query_scalar(
        "select id from app.projects where studio_id = $1 and code = 'SCH-A'",
    )
    .bind(studio)
    .fetch_optional(&admin)
    .await?
    .ok_or(ApiError::Unprocessable("no_schedule_fixture"))?;
    let delivery: Uuid = sqlx::query_scalar(
        "select id from app.milestones where project_id = $1 and kind = 'delivery'",
    )
    .bind(project)
    .fetch_one(&admin)
    .await?;
    let (project, meera) = (ProjectId(project), UserId(meera));

    let position: i32 = sqlx::query_scalar(
        "select coalesce(max(position), -1) + 1 from app.milestones where project_id = $1",
    )
    .bind(project.as_uuid())
    .fetch_one(&admin)
    .await?;
    let mut ids: Vec<MilestoneId> = Vec::new();
    for (i, (name, from, to)) in [("Concept boards", -8, -1), ("Colour pass", -1, 0)]
        .into_iter()
        .enumerate()
    {
        let m = s
            .milestone(
                project,
                position + i32::try_from(i).unwrap_or(0),
                name,
                MilestoneKind::Internal,
                day(from),
                day(to),
            )
            .await?;
        sqlx::query(
            "insert into app.milestone_assignees (milestone_id, user_id, studio_id, project_id) \
             values ($1, $2, $3, $4)",
        )
        .bind(m.as_uuid())
        .bind(meera.as_uuid())
        .bind(studio)
        .bind(project.as_uuid())
        .execute(&admin)
        .await?;
        ids.push(m);
    }
    let task = s
        .task(
            MilestoneId(delivery),
            9,
            "Master export",
            day(11),
            day(14),
            Some(meera),
        )
        .await?;

    // An internal milestone split into one task of Meera's: finished from My work (gate S-1).
    let retouch = s
        .milestone(
            project,
            position + 2,
            "Retouch",
            MilestoneKind::Internal,
            day(12),
            day(20),
        )
        .await?;
    let clean = s
        .task(retouch, 0, "Clean plates", day(12), day(15), Some(meera))
        .await?;

    Ok(Json(json!({
        "today": today,
        "artist_email": "meera@xperie.nz",
        "project": project,
        "milestones": { "concept_boards": ids[0], "colour_pass": ids[1], "delivery": delivery },
        "tasks": { "master_export": task, "clean_plates": clean },
    })))
}
