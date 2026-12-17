//! `POST /api/test/review-fixture` (feature `test-endpoints`, Plan 4 D37): a review in the state
//! a browser test starts from, so UI tests do not click through set-up.
//!
//! `{project_id?, state, kind?: "video"|"image"|"model", items?: n, no_client_login?: bool,
//! round_limit?: n, round_mode?: "project"|"milestone", send_mode?: "any_member"|"client_lead_only",
//! uploaded_by_artist?: bool}`.
//!
//! Foundation F4 builds the base for every state: in the given project (else a new project of
//! a new client company in the first studio, the test seed's), a new Lead, two artists, a client lead and a client reviewer (none with `no_client_login`), a
//! review milestone and a review version with `items` ready fixture items of `kind` (Plan 3's
//! media fixtures), shared with the client through `db::versions::share`. That is the state
//! `shared`. Every other state is built on top of the base by the owning slice's file:
//!
//! | states | file (slice) |
//! |---|---|
//! | `drafts`, `logged` | `comments.rs` (A) |
//! | `sent`, `addressed`, `approved`, `extra_pending`, `recorded` | `rounds.rs` (B) |
//! | `model_pinned` | `models.rs` (C) |
//! | `overdue`, `final_released` | `status.rs` (D) |
//! | `assigned` | `board.rs` (E) |
//!
//! A slice writes its states through the db functions the API uses (never raw SQL), as the
//! people of the base in their own RLS context, and returns a JSON object whose keys are added
//! to the answer. Until a slice builds its states they answer `422 fixture_state_not_built`.
//! Local origins only, like the other destructive test endpoints.

pub mod board;
pub mod comments;
pub mod models;
pub mod rounds;
pub mod status;

use axum::{Json, extract::State};
use chrono::Duration;
use db::milestones::{EditOutcome, MilestoneInput};
use db::testing::{MemberStatus, StudioFixture};
use db::tx::with_user;
use domain::ids::{MilestoneId, ProjectId, RoleId, StudioId, UserId, VersionId};
use domain::media::VersionKind;
use domain::planning::{MilestoneKind, today_ist};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

use crate::test_support::{MediaFixtureBody, media_fixture, owner_pool};
use crate::{AppState, error::ApiError};

/// The request body.
#[derive(Debug, Clone, Deserialize)]
pub struct ReviewFixtureBody {
    pub project_id: Option<Uuid>,
    pub state: String,
    /// `video` (default) | `image` | `model`.
    pub kind: Option<String>,
    /// Items on the shared version (default 1, at most 100).
    pub items: Option<u32>,
    #[serde(default)]
    pub no_client_login: bool,
    pub round_limit: Option<i32>,
    /// `project` (default: as the project has it) or `milestone` (0125).
    pub round_mode: Option<String>,
    pub send_mode: Option<String>,
    /// The first artist uploaded the files (default: the Lead did), so a client's feedback goes
    /// to that artist by itself (the team runs itself, Task 3).
    #[serde(default)]
    pub uploaded_by_artist: bool,
}

/// A person of the base, with the email a browser test signs in with.
#[derive(Debug, Clone)]
pub struct Person {
    pub id: UserId,
    pub email: String,
}

/// One item of the shared version.
#[derive(Debug, Clone, Copy)]
pub struct Item {
    pub item: Uuid,
    pub slot: Uuid,
    pub file: Uuid,
}

/// What F4 built: every slice's state starts from it.
#[derive(Debug, Clone)]
pub struct Base {
    pub studio: StudioId,
    pub project: ProjectId,
    pub milestone: MilestoneId,
    pub version: VersionId,
    pub client_number: i32,
    pub items: Vec<Item>,
    pub lead: Person,
    pub artists: [Person; 2],
    pub client_lead: Option<Person>,
    pub reviewer: Option<Person>,
}

/// What a slice's `build` gets.
pub struct FixtureCtx<'a> {
    pub state: &'a AppState,
    /// The owner pool (people and settings only; review states go through the db functions).
    pub admin: &'a PgPool,
    pub body: &'a ReviewFixtureBody,
    pub base: &'a Base,
}

/// Which file builds a state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Owner {
    Base,
    Comments,
    Rounds,
    Models,
    Status,
    Board,
}

fn owner_of(state: &str) -> Option<Owner> {
    Some(match state {
        "shared" => Owner::Base,
        "drafts" | "logged" => Owner::Comments,
        "sent" | "addressed" | "approved" | "extra_pending" | "recorded" => Owner::Rounds,
        "model_pinned" => Owner::Models,
        "overdue" | "final_ready" | "final_released" => Owner::Status,
        "assigned" => Owner::Board,
        _ => return None,
    })
}

/// A slice state that is not built yet.
// Every state is built once Slices A-E have merged; kept for states added later.
#[allow(dead_code)]
pub(crate) fn not_built() -> Result<Value, ApiError> {
    Err(ApiError::Unprocessable("fixture_state_not_built"))
}

fn person_json(p: &Person) -> Value {
    json!({ "user_id": p.id, "email": p.email })
}

pub async fn review_fixture(
    State(state): State<AppState>,
    Json(body): Json<ReviewFixtureBody>,
) -> Result<Json<Value>, ApiError> {
    let owner = owner_of(&body.state).ok_or(ApiError::Unprocessable("unknown_state"))?;
    let fixture = match body.kind.as_deref().unwrap_or("video") {
        k @ ("video" | "image" | "model") => k,
        _ => return Err(ApiError::Unprocessable("unknown_fixture")),
    };
    let mode = body.send_mode.as_deref().unwrap_or("any_member");
    if !matches!(mode, "any_member" | "client_lead_only") {
        return Err(ApiError::Unprocessable("bad_send_mode"));
    }
    if body
        .round_mode
        .as_deref()
        .is_some_and(|m| domain::review::RoundMode::parse(m).is_none())
    {
        return Err(ApiError::Unprocessable("bad_round_mode"));
    }
    let limit = body.round_limit.unwrap_or(3);
    if !(0..=20).contains(&limit) {
        return Err(ApiError::Unprocessable("bad_round_limit"));
    }
    let items = body.items.unwrap_or(1).clamp(1, 100);
    let admin = owner_pool(&state, 2).await?;
    let base = build_base(&state, &admin, &body, fixture, items, mode, limit).await?;

    let ctx = FixtureCtx {
        state: &state,
        admin: &admin,
        body: &body,
        base: &base,
    };
    let extra = match owner {
        Owner::Base => json!({}),
        Owner::Comments => comments::build(&ctx).await?,
        Owner::Rounds => rounds::build(&ctx).await?,
        Owner::Models => models::build(&ctx).await?,
        Owner::Status => status::build(&ctx).await?,
        Owner::Board => board::build(&ctx).await?,
    };

    let mut answer = json!({
        "state": body.state,
        "project_id": base.project,
        "milestone_id": base.milestone,
        "version_id": base.version,
        "client_number": base.client_number,
        "items": base.items.iter().map(|i| json!({
            "item_id": i.item, "slot_id": i.slot, "file_id": i.file,
        })).collect::<Vec<_>>(),
        "lead": person_json(&base.lead),
        "artists": base.artists.iter().map(person_json).collect::<Vec<_>>(),
        "client_lead": base.client_lead.as_ref().map(person_json),
        "reviewer": base.reviewer.as_ref().map(person_json),
        "round_limit": limit,
        "send_mode": mode,
    });
    if let (Some(a), Some(e)) = (answer.as_object_mut(), extra.as_object()) {
        for (k, v) in e {
            a.insert(k.clone(), v.clone());
        }
    }
    Ok(Json(answer))
}

async fn builtin_role(admin: &PgPool, studio: Uuid, key: &str) -> Result<RoleId, ApiError> {
    let id: Option<Uuid> =
        sqlx::query_scalar("select id from app.roles where studio_id = $1 and builtin_key = $2")
            .bind(studio)
            .bind(key)
            .fetch_optional(admin)
            .await?;
    id.map(RoleId)
        .ok_or(ApiError::Unprocessable("builtin_roles_missing"))
}

/// The outcome of a db write as the fixture's answer: a refusal is `422` with its code.
fn done<T>(o: db::versions::Outcome<T>) -> Result<T, ApiError> {
    match o {
        db::versions::Outcome::Done(v) => Ok(v),
        db::versions::Outcome::Refused(code) => Err(ApiError::Unprocessable(code)),
        db::versions::Outcome::NotFound => Err(ApiError::NotFound),
    }
}

#[allow(clippy::too_many_arguments)]
async fn build_base(
    state: &AppState,
    admin: &PgPool,
    body: &ReviewFixtureBody,
    fixture: &str,
    items: u32,
    mode: &str,
    limit: i32,
) -> Result<Base, ApiError> {
    // The studio: the project's, else the first one (the test seed's).
    let studio: Uuid = match body.project_id {
        Some(p) => sqlx::query_scalar("select studio_id from app.projects where id = $1")
            .bind(p)
            .fetch_optional(admin)
            .await?
            .ok_or(ApiError::NotFound)?,
        None => sqlx::query_scalar("select id from app.studios order by created_at, id limit 1")
            .fetch_optional(admin)
            .await?
            .ok_or(ApiError::NotFound)?,
    };
    let s = StudioFixture {
        admin: admin.clone(),
        id: StudioId(studio),
    };
    let tag = &Uuid::now_v7().simple().to_string()[24..];
    let email = |who: &str| format!("{who}-{tag}@review.test");

    let lead_role = builtin_role(admin, studio, "lead").await?;
    // "Artist (limited)": the fixture's artists have no Lead's rights (see `limited_artist`).
    let artist_role = s.limited_artist().await?;
    let lead = Person {
        id: s
            .staff(&format!("Lena {tag}"), &email("lead"), lead_role)
            .await?,
        email: email("lead"),
    };
    let mut artists = Vec::with_capacity(2);
    for n in 1..=2 {
        let e = email(&format!("artist{n}"));
        artists.push(Person {
            id: s
                .staff(&format!("Artist {n} {tag}"), &e, artist_role)
                .await?,
            email: e,
        });
    }

    let project = match body.project_id {
        Some(p) => ProjectId(p),
        None => {
            let company = s.client_company(&format!("Client {tag}")).await?;
            s.project(company, &format!("REV-{tag}"), "Review fixture")
                .await?
        }
    };
    sqlx::query(
        "update app.projects set round_limit = $2, feedback_send_mode = $3, \
                round_mode = coalesce($4, round_mode) where id = $1",
    )
    .bind(project.as_uuid())
    .bind(limit)
    .bind(mode)
    .bind(body.round_mode.as_deref())
    .execute(admin)
    .await?;
    s.assign(project, lead.id).await?;
    for a in &artists {
        s.assign(project, a.id).await?;
    }
    let (mut client_lead, mut reviewer) = (None, None);
    if !body.no_client_login {
        let company: Uuid =
            sqlx::query_scalar("select client_company_id from app.projects where id = $1")
                .bind(project.as_uuid())
                .fetch_one(admin)
                .await?;
        let company = domain::ids::ClientCompanyId(company);
        for (key, who, slot) in [
            ("client_lead", "client-lead", &mut client_lead),
            ("client_reviewer", "reviewer", &mut reviewer),
        ] {
            let role = builtin_role(admin, studio, key).await?;
            let e = email(who);
            let id = s.client(company, &format!("{who} {tag}"), &e).await?;
            s.member(project, id, Some(role), MemberStatus::Active)
                .await?;
            *slot = Some(Person { id, email: e });
        }
    }

    // The review milestone, its version, the items and the share, as the Lead.
    let now = state.clock.now();
    let today = today_ist(now);
    let milestone = MilestoneId::new();
    with_user(&state.db, lead.id, async |c| {
        let input = MilestoneInput {
            name: "Review fixture",
            kind: MilestoneKind::Review,
            planned_start: today,
            planned_end: today + Duration::days(7),
        };
        match db::milestones::create(c, project, milestone, &input, now).await? {
            EditOutcome::Applied { .. } => Ok(()),
            EditOutcome::Refused(code) => Err(ApiError::Unprocessable(code)),
            EditOutcome::NotFound => Err(ApiError::NotFound),
        }
    })
    .await?;
    let version = with_user(&state.db, lead.id, async |c| {
        done(
            db::versions::create(
                c,
                project,
                milestone,
                VersionKind::Review,
                Some("Fixture"),
                lead.id,
                now,
            )
            .await?,
        )
    })
    .await?;
    let mut list = Vec::with_capacity(items as usize);
    for n in 1..=items {
        let Json(answer) = media_fixture(
            State(state.clone()),
            Json(MediaFixtureBody {
                project_id: project.as_uuid(),
                version_id: Some(version.as_uuid()),
                kind: Some("review".to_string()),
                fixture: fixture.to_string(),
                slot_name: Some(format!("{fixture} {n}")),
                uploaded_by: Some(if body.uploaded_by_artist {
                    artists[0].id.as_uuid()
                } else {
                    lead.id.as_uuid()
                }),
            }),
        )
        .await?;
        let id = |k: &str| -> Result<Uuid, ApiError> {
            serde_json::from_value(answer[k].clone())
                .map_err(|_| ApiError::Internal("media fixture answer"))
        };
        list.push(Item {
            item: id("item_id")?,
            slot: id("slot_id")?,
            file: id("file_id")?,
        });
    }
    let client_number = with_user(&state.db, lead.id, async |c| {
        done(db::versions::share(c, project, version, lead.id, now).await?)
    })
    .await?;
    let [a1, a2]: [Person; 2] = artists
        .try_into()
        .map_err(|_| ApiError::Internal("two artists"))?;
    Ok(Base {
        studio: StudioId(studio),
        project,
        milestone,
        version,
        client_number,
        items: list,
        lead,
        artists: [a1, a2],
        client_lead,
        reviewer,
    })
}
