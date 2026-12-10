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
//! With `{"fixes": true}` it also adds the review state S5 needs: a review milestone "Hero
//! review" on SCH-A (ends in 3 days) with one shared version, and a client fix that the studio
//! logged and recorded on a call yesterday (comment #4, "Make the cap darker"), assigned to
//! Meera. Answers its ids under `fix`, and `emails` (name to email of the studio's people). With `"second_fix": true` too, a second comment (#5, "Hold
//! the last frame a little longer") of the same round for Meera, its id under `second`.
//!
//! Answers the ids and Meera's email.

use axum::{Json, Router, extract::State, routing::post};
use chrono::Duration;
use db::testing::StudioFixture;
use db::testing::{NewComment, NewFile, NewVersion, Recorded};
use domain::ids::{MilestoneId, ProjectId, StudioId, UserId};
use domain::planning::{MilestoneKind, today_ist};
use serde_json::{Value, json};
use sqlx::postgres::PgPoolOptions;
use uuid::Uuid;

use crate::{AppState, error::ApiError};

pub fn router() -> Router<AppState> {
    Router::new().route("/api/test/my-work-fixture", post(my_work_fixture))
}

pub(crate) async fn my_work_fixture(
    State(state): State<AppState>,
    body: Option<Json<Value>>,
) -> Result<Json<Value>, ApiError> {
    let with_fixes = body
        .as_ref()
        .is_some_and(|Json(b)| b["fixes"] == json!(true));
    // `{"fixes": true, "second_fix": true}`: a second comment of the same round for Meera too.
    let with_second = body.is_some_and(|Json(b)| b["second_fix"] == json!(true));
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
    let project: Uuid =
        sqlx::query_scalar("select id from app.projects where studio_id = $1 and code = 'SCH-A'")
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

    let fix = if with_fixes {
        let lena: Uuid = sqlx::query_scalar(
            "select id from app.users where studio_id = $1 and email = 'lena@xperie.nz'",
        )
        .bind(studio)
        .fetch_one(&admin)
        .await?;
        let lena = UserId(lena);
        let review = s
            .milestone(
                project,
                position + 3,
                "Hero review",
                MilestoneKind::Review,
                day(-3),
                day(3),
            )
            .await?;
        let slot = s.slot(review, 0, "Hero 16:9", lena).await?;
        let file = s
            .file(NewFile {
                media_kind: "image",
                source_format: "png",
                content_type: "image/png",
                ..NewFile::ready(project, "review", "hero.png", lena)
            })
            .await?;
        let version = s
            .version(NewVersion {
                shared_as: Some(1),
                items: &[(slot, file)],
                ..NewVersion::internal(review, 1, lena)
            })
            .await?;
        let item: Uuid =
            sqlx::query_scalar("select id from app.version_items where version_id = $1")
                .bind(version)
                .fetch_one(&admin)
                .await?;
        let round = s
            .round(version, 1, lena, false, Some(Recorded::call(day(-1), lena)))
            .await?;
        let comment = s
            .comment(NewComment {
                status: "open",
                round: Some(round),
                number: Some(4),
                logged_by: Some(lena),
                body: "Make the cap darker",
                ..NewComment::draft(item, lena)
            })
            .await?;
        // A second comment of the same round, so "Pass all on" has two to give.
        let comment2 = if with_second {
            Some(
                s.comment(NewComment {
                    status: "open",
                    round: Some(round),
                    number: Some(5),
                    logged_by: Some(lena),
                    body: "Hold the last frame a little longer",
                    ..NewComment::draft(item, lena)
                })
                .await?,
            )
        } else {
            None
        };
        let given: Vec<Uuid> = std::iter::once(comment).chain(comment2).collect();
        for c in given {
            sqlx::query(
                "insert into app.comment_assignments              (comment_id, studio_id, project_id, assignee_id, assigned_by, assigned_at)              select id, studio_id, project_id, $2, $3, now() from app.comments where id = $1",
            )
            .bind(c)
            .bind(meera.as_uuid())
            .bind(lena.as_uuid())
            .execute(&admin)
            .await?;
        }
        json!({ "comment": comment, "second": comment2, "version": version, "file": file, "milestone": review })
    } else {
        Value::Null
    };

    // Who signs in as what: display name to email, for tests that pass work on.
    let people: Vec<(String, String)> = sqlx::query_as(
        "select display_name, email from app.users where studio_id = $1 and side = 'studio'",
    )
    .bind(studio)
    .fetch_all(&admin)
    .await?;
    let emails: serde_json::Map<String, Value> = people
        .into_iter()
        .map(|(name, email)| (name, json!(email)))
        .collect();

    Ok(Json(json!({
        "emails": emails,
        "fix": fix,
        "today": today,
        "artist_email": "meera@xperie.nz",
        "project": project,
        "milestones": { "concept_boards": ids[0], "colour_pass": ids[1], "delivery": delivery },
        "tasks": { "master_export": task, "clean_plates": clean },
    })))
}
