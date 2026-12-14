//! The client-home fixture for the browser tests (Plan 6; cargo feature `test-endpoints` only).
//!
//! `POST /api/test/client-home-fixture {size: "small" | "big", state?: string}` adds to what
//! `POST /api/test/seed` made (call it first). The worlds are built by
//! `db::testing_client_home` (see there), shared with the Rust tests; dates are relative to the
//! server's "today" (IST).
//!
//! - `small` takes Riya off the seed's own projects, so her pages show the fixture only, and
//!   answers the ids and sign-in emails.
//! - `state` (small only) applies one step afterwards, through the real db functions as Lena:
//!   `record_plan`, `record_change`, `record_approval`, `log_and_record_feedback`,
//!   `withdraw_change`, `unshare`. Each call builds a fresh world: call the seed in between.

use axum::{Json, Router, extract::State, routing::post};
use db::testing::{MemberStatus, StudioFixture};
use db::testing_client_home::{STEPS, big, small, step};
use domain::ids::{ProjectId, StudioId, UserId};
use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::{AppState, error::ApiError, test_support::owner_pool};

pub fn router() -> Router<AppState> {
    Router::new().route("/api/test/client-home-fixture", post(client_home_fixture))
}

#[derive(Deserialize)]
pub(crate) struct Body {
    size: String,
    state: Option<String>,
}

fn failed(e: String) -> ApiError {
    tracing::warn!(error = %e, "client-home fixture failed");
    ApiError::Unprocessable("fixture_failed")
}

pub(crate) async fn client_home_fixture(
    State(state): State<AppState>,
    Json(body): Json<Body>,
) -> Result<Json<Value>, ApiError> {
    if let Some(s) = body.state.as_deref()
        && !STEPS.contains(&s)
    {
        return Err(ApiError::Unprocessable("unknown_state"));
    }
    let admin = owner_pool(&state, 2).await?;
    let studio: Uuid =
        sqlx::query_scalar("select id from app.studios order by created_at desc, id desc limit 1")
            .fetch_optional(&admin)
            .await?
            .ok_or(ApiError::Unprocessable("no_studio"))?;
    let s = StudioFixture {
        admin: admin.clone(),
        id: StudioId(studio),
    };
    let now = state.clock.now();
    match body.size.as_str() {
        "small" => {
            let w = small(&s, &state.db, now).await.map_err(failed)?;
            // The seed puts Riya on its own KES-1: keep her pages to the fixture.
            let others: Vec<Uuid> = sqlx::query_scalar(
                "select project_id from app.project_members where user_id = $1 \
                 and not (project_id = any($2))",
            )
            .bind(w.riya.as_uuid())
            .bind(vec![
                w.alpha.as_uuid(),
                w.beta.as_uuid(),
                w.gamma.as_uuid(),
                w.delta.as_uuid(),
                w.epsilon.as_uuid(),
            ])
            .fetch_all(&admin)
            .await?;
            for p in others {
                s.set_member_status(ProjectId(p), w.riya, MemberStatus::Removed)
                    .await?;
            }
            if let Some(name) = body.state.as_deref() {
                step(&state.db, &w, name, now).await.map_err(failed)?;
            }
            let studio_users: Vec<UserId> = sqlx::query_scalar::<_, Uuid>(
                "select id from app.users where studio_id = $1 and side = 'studio'",
            )
            .bind(studio)
            .fetch_all(&admin)
            .await?
            .into_iter()
            .map(UserId)
            .collect();
            Ok(Json(json!({
                "today": w.today,
                "lead_email": "lena@xperie.nz",
                "client_lead_email": "riya@kestrel.com",
                "client_reviewer_email": "dev@kestrel.com",
                "users": { "lena": w.lena, "riya": w.riya, "dev": w.dev },
                "studio_user_ids": studio_users,
                "projects": {
                    "alpha": w.alpha, "beta": w.beta, "gamma": w.gamma,
                    "delta": w.delta, "epsilon": w.epsilon,
                },
                "alpha": {
                    "plan_version": w.alpha_plan_version,
                    "change": w.alpha_change,
                    "review_milestone": w.alpha_review,
                    "version": w.alpha_version,
                },
                "beta": {
                    "with_studio": w.beta_with_studio,
                    "approved": w.beta_approved,
                    "final": w.beta_final,
                },
                "epsilon": { "version": w.epsilon_version },
            })))
        }
        "big" => {
            if body.state.is_some() {
                return Err(ApiError::Unprocessable("unknown_state"));
            }
            let w = big(&s, &state.db, now).await.map_err(failed)?;
            Ok(Json(json!({
                "client_lead_email": "maya@orbit.test",
                "maya": w.maya,
                "projects": w.projects,
                "long_run": w.long_run,
            })))
        }
        _ => Err(ApiError::Unprocessable("unknown_size")),
    }
}
