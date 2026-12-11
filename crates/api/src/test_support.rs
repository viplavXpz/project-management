//! Test-only endpoints for the browser tests (ruling R11). Compiled only with the
//! `test-endpoints` cargo feature: never in a default or release build.
//!
//! - `GET  /api/test/last-email?to=`   the newest captured email to an address (the sign-in code)
//! - `POST /api/test/seed`             wipe the database and create a small demo studio
//! - `POST /api/test/sign-in-as`       start a session for a seeded user (replaces Google sign-in,
//!   which a browser test cannot perform)
//! - `POST /api/test/end-access`       `{user_id, ends_on}`: set a freelancer's access end date to
//!   any day, past ones included (the admin route refuses a past date), so a test can have an
//!   "access ended" freelancer who is still assigned work
//! - `POST /api/test/media-fixture`    a `ready` file made from the committed rendition fixtures
//!   (so UI tests can play real proxies without running the worker); see [`media_fixture`]
//! - `POST /api/test/dead-job`         `{file_id}`: a `dead` processing job for that file (Admin →
//!   Jobs browser tests; a real one needs the worker to fail five times)
//! - `POST /api/test/decisions-fixture` `{project_id, state}`: a project in a state the
//!   recorded-decision browser tests start from (Plan 3B); see [`decisions_fixture`]
//! - `POST /api/test/run-shares`       carry out every waiting share now, as if its time were over:
//!   `{shared, refused: [code]}`
//! - `POST /api/test/share-hold`       `{seconds}`: how long a share waits from now on (until the next
//!   seed), whatever `SHARE_HOLD_SECONDS` says
//! - `POST /api/test/review-fixture`   a review in a given state (Plan 4); see
//!   `crate::review_fixture`
//! - `POST /api/test/ux-world`         every fixture above that the UI redesign's walk needs,
//!   stacked in one call; see `crate::test_support_ux_world`

use std::path::PathBuf;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{LazyLock, OnceLock};
use std::time::Duration;

use auth::session::{SESSION_MAX_AGE_SECS, SessionToken, session_ttl};
use axum::{
    Json, Router,
    extract::{Query, Request, State},
    http::{StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use chrono::NaiveDate;
use db::date_changes::{Asked, RequestInput, RequestOutcome};
use db::plans::{ConfirmOutcome, RecordConfirmOutcome, SeenDate, SendOutcome};
use db::project_people::PersonChange;
use db::roles::seed_builtin_roles;
use db::sessions::NewSession;
use db::testing::{MemberStatus, NewFile, StudioFixture};
use db::tx::with_user;
use db::versions::{FileRef, ItemInput};
use domain::ids::{FileId, ProjectId, RenditionId, StudioId, UserId};
use domain::media::{VersionKind, object_key_original, object_key_rendition};
use domain::on_behalf::{Agreement, Channel};
use domain::planning::{MilestoneKind, today_ist};
use providers::CaptureEmail;
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::postgres::PgPoolOptions;
use uuid::Uuid;

use crate::{AppState, cookies, error::ApiError};

static CAPTURE: OnceLock<CaptureEmail> = OnceLock::new();

/// The seed's `truncate … cascade` takes an exclusive lock on every table, one table after
/// another. A request still running from the previous browser test (a page's server-side load
/// the test did not wait for) holds shared locks on some of those tables and asks for more, so
/// the two deadlock and Postgres aborts one of them — often the seed. Every other request holds
/// this gate for reading while it runs ([`seed_gate`]); the seed takes it for writing, so it
/// starts once the requests in flight have finished, and requests that arrive meanwhile wait
/// for the new data. Background work that writes holds it for reading too: the share runner
/// and each sales job (a job writing while the wipe runs deadlocked with it, and the stacked
/// world answered 500).
static SEED_GATE: LazyLock<tokio::sync::RwLock<()>> =
    LazyLock::new(|| tokio::sync::RwLock::new(()));

/// How long the seed waits for the requests and message deliveries in flight to finish.
const SEED_QUIET_WAIT: Duration = Duration::from_secs(30);

/// Middleware (outside the session context, which reads the database too): every request but
/// the seed itself runs while holding [`SEED_GATE`] for reading. The stacked world
/// (`/api/test/ux-world`) runs the seed inside itself, so it may not hold the gate either.
pub async fn seed_gate(request: Request, next: Next) -> Response {
    if [SEED_PATH, crate::test_support_ux_world::UX_WORLD_PATH].contains(&request.uri().path()) {
        return next.run(request).await;
    }
    // A line the AI helper replays runs inside its Confirm, which already holds the gate (a
    // second read behind a waiting seed would wait for itself).
    if request
        .extensions()
        .get::<crate::assistant::apply::ViaAssistant>()
        .is_some()
    {
        return next.run(request).await;
    }
    let _running = SEED_GATE.read().await;
    next.run(request).await
}

/// Background work (the share runner, each sales job) while no seed runs: hold what it answers.
/// Never ask for it twice in one task: behind a waiting seed the second would wait for itself.
pub async fn while_no_seed() -> tokio::sync::RwLockReadGuard<'static, ()> {
    SEED_GATE.read().await
}

/// How long a share waits, when a test said so (`-1`: the configuration's).
static SHARE_HOLD: AtomicI64 = AtomicI64::new(-1);

pub fn share_hold() -> Option<i64> {
    Some(SHARE_HOLD.load(Ordering::Relaxed)).filter(|s| *s >= 0)
}

#[derive(Deserialize)]
struct ShareHoldBody {
    seconds: i64,
}

async fn set_share_hold(
    State(state): State<AppState>,
    Json(body): Json<ShareHoldBody>,
) -> Result<StatusCode, ApiError> {
    if !allowed_origin(&state.config.app_origin) {
        return Err(ApiError::NotFound);
    }
    if !(0..=3600).contains(&body.seconds) {
        return Err(ApiError::Unprocessable("invalid_seconds"));
    }
    SHARE_HOLD.store(body.seconds, Ordering::Relaxed);
    Ok(StatusCode::NO_CONTENT)
}

/// `POST /api/test/run-shares`: the waiting shares are made due, then the runner runs once.
async fn run_shares(State(state): State<AppState>) -> Result<Json<Value>, ApiError> {
    let admin = owner_pool(&state, 1).await?;
    sqlx::query("update app.pending_shares set due_at = asked_at")
        .execute(&admin)
        .await?;
    let (mut shared, mut refused) = (0, vec![]);
    for (_, ran) in crate::share_runner::run_once(&state).await {
        match ran {
            db::share_queue::Ran::Shared(_) => shared += 1,
            db::share_queue::Ran::Refused(code) => refused.push(code),
            db::share_queue::Ran::Nothing => {}
        }
    }
    Ok(Json(json!({ "shared": shared, "refused": refused })))
}

const SEED_PATH: &str = "/api/test/seed";

/// Called at startup with the capture mailbox the API sends through.
pub fn install(capture: &CaptureEmail) {
    let _ = CAPTURE.set(capture.clone());
}

/// Whether `origin` is a local development address. The destructive endpoints below (they wipe
/// the database and mint sessions) refuse to run anywhere else, even if this feature were ever
/// compiled into a deployed build by mistake.
pub fn allowed_origin(origin: &str) -> bool {
    ["http://localhost", "http://127.0.0.1"]
        .iter()
        .any(|local| {
            origin
                .strip_prefix(local)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with(':'))
        })
}

/// A pool as the schema owner, only for a local origin and only when the owner URL is set.
pub(crate) async fn owner_pool(
    state: &AppState,
    max_connections: u32,
) -> Result<sqlx::PgPool, ApiError> {
    if !allowed_origin(&state.config.app_origin) || state.config.migrator_database_url.is_empty() {
        return Err(ApiError::NotFound);
    }
    Ok(PgPoolOptions::new()
        .max_connections(max_connections)
        .connect(&state.config.migrator_database_url)
        .await?)
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/test/last-email", get(last_email))
        .route(SEED_PATH, post(seed))
        .route("/api/test/sign-in-as", post(sign_in_as))
        .route("/api/test/end-access", post(end_access))
        .route("/api/test/media-fixture", post(media_fixture))
        .route("/api/test/dead-job", post(dead_job))
        .route("/api/test/run-shares", post(run_shares))
        .route("/api/test/share-hold", post(set_share_hold))
        .route("/api/test/decisions-fixture", post(decisions_fixture))
        .route(
            "/api/test/review-fixture",
            post(crate::review_fixture::review_fixture),
        )
}

#[derive(Deserialize)]
struct DecisionsFixtureBody {
    project_id: Uuid,
    /// `draft_no_client | sent | request_pending | released_final`.
    state: String,
}

/// A db function's outcome as the fixture's answer: a refusal is `422` with its code.
fn done<T>(o: db::versions::Outcome<T>) -> Result<T, ApiError> {
    match o {
        db::versions::Outcome::Done(v) => Ok(v),
        db::versions::Outcome::Refused(code) => Err(ApiError::Unprocessable(code)),
        db::versions::Outcome::NotFound => Err(ApiError::NotFound),
    }
}

/// Send the plan as `lead`; answers the sent version.
async fn fixture_send(state: &AppState, project: ProjectId, lead: UserId) -> Result<i32, ApiError> {
    let now = state.clock.now();
    with_user(&state.db, lead, async |c| {
        match db::plans::send(c, project, lead, now).await? {
            SendOutcome::Sent { version, .. } => Ok(version),
            SendOutcome::Refused(code) => Err(ApiError::Unprocessable(code)),
            SendOutcome::NotFound => Err(ApiError::NotFound),
        }
    })
    .await
}

/// The client people of `project` who can confirm in the portal (active, holding
/// `plan.confirm`), oldest first: `(id, email)`.
async fn fixture_confirmers(
    admin: &sqlx::PgPool,
    project: ProjectId,
) -> Result<Vec<(Uuid, String)>, ApiError> {
    Ok(sqlx::query_as(
        "select u.id, coalesce(u.email::text, '') from app.project_members pm \
         join app.users u on u.id = pm.user_id \
         join app.role_capabilities rc on rc.role_id = pm.role_id and rc.cap_key = 'plan.confirm' \
         where pm.project_id = $1 and pm.status = 'active' and u.status = 'active' \
         order by u.created_at, u.id",
    )
    .bind(project.as_uuid())
    .fetch_all(admin)
    .await?)
}

/// `POST /api/test/decisions-fixture {project_id, state}` (Plan 3B Task 9): bring an existing
/// project to a state the recorded-decision browser tests start from. Every write goes through
/// the db functions the API uses, as the studio's Lead (a studio user holding
/// `client_decision.record`, the built-in Lead first) or the client, in their own RLS context:
///
/// - `draft_no_client`: every client person is taken off the project; the plan stays as it is
///   (a Draft for a new project).
/// - `sent`: the plan is sent to the client.
/// - `request_pending`: the plan is sent and confirmed (by the client in the portal when
///   someone can confirm, otherwise recorded on their behalf), then the last client-facing
///   milestone's agreed date is asked to move a week later.
/// - `released_final`: a final version with one ready master on the Delivery milestone,
///   released to the client.
///
/// `200 {project_id, state, lead_user_id, lead_email, client_emails, milestones, plan_version,
/// request_id, version_id, client_number}` (the last four `null` when the state has none).
/// Local origins only, like the other destructive test endpoints.
async fn decisions_fixture(
    State(state): State<AppState>,
    Json(body): Json<DecisionsFixtureBody>,
) -> Result<Json<Value>, ApiError> {
    if ![
        "draft_no_client",
        "sent",
        "request_pending",
        "released_final",
        "ready_to_release",
    ]
    .contains(&body.state.as_str())
    {
        return Err(ApiError::Unprocessable("unknown_state"));
    }
    let admin = owner_pool(&state, 2).await?;
    let project = ProjectId(body.project_id);
    let studio: Uuid = sqlx::query_scalar("select studio_id from app.projects where id = $1")
        .bind(project.as_uuid())
        .fetch_optional(&admin)
        .await?
        .ok_or(ApiError::NotFound)?;
    let (lead_id, lead_email): (Uuid, String) = sqlx::query_as(
        "select u.id, coalesce(u.email::text, '') from app.users u \
         join app.studio_memberships m on m.user_id = u.id \
         join app.roles r on r.id = m.role_id \
         join app.role_capabilities rc on rc.role_id = m.role_id \
              and rc.cap_key = 'client_decision.record' \
         where u.studio_id = $1 and u.side = 'studio' and u.status = 'active' \
         order by (r.builtin_key = 'lead') desc nulls last, u.created_at, u.id limit 1",
    )
    .bind(studio)
    .fetch_optional(&admin)
    .await?
    .ok_or(ApiError::Unprocessable("no_lead"))?;
    let lead = UserId(lead_id);
    let now = state.clock.now();

    let (mut plan_version, mut request_id, mut version_id, mut client_number) =
        (None::<i32>, None::<Uuid>, None::<Uuid>, None::<i32>);
    match body.state.as_str() {
        "draft_no_client" => {
            let clients: Vec<Uuid> = sqlx::query_scalar(
                "select user_id from app.project_members \
                 where project_id = $1 and role_id is not null and status <> 'removed'",
            )
            .bind(project.as_uuid())
            .fetch_all(&admin)
            .await?;
            for user in clients {
                with_user(&state.db, lead, async |c| match db::project_people::remove(
                    c,
                    project,
                    UserId(user),
                    lead,
                    now,
                )
                .await?
                {
                    PersonChange::Applied => Ok(()),
                    PersonChange::NotFound => Err(ApiError::NotFound),
                })
                .await?;
            }
        }
        // Plan 4 D23: what a release needs (a confirmed plan and the final review approved),
        // for specs that release a final on a seeded project.
        "ready_to_release" => {
            let fixture = StudioFixture {
                admin: admin.clone(),
                id: StudioId(studio),
            };
            fixture.ready_to_release(project, lead).await?;
        }
        "sent" => plan_version = Some(fixture_send(&state, project, lead).await?),
        "request_pending" => {
            let version = fixture_send(&state, project, lead).await?;
            plan_version = Some(version);
            match fixture_confirmers(&admin, project).await?.first() {
                Some((client, _)) => {
                    let client = UserId(*client);
                    with_user(&state.db, client, async |c| {
                        match db::plans::confirm(c, project, version, client, now).await? {
                            ConfirmOutcome::Confirmed { .. } => Ok(()),
                            ConfirmOutcome::NotFound => Err(ApiError::NotFound),
                            _ => Err(ApiError::Conflict("not_confirmable")),
                        }
                    })
                    .await?;
                }
                None => {
                    with_user(&state.db, lead, async |c| {
                        let seen: Vec<SeenDate> = db::milestones::list_studio(c, project)
                            .await?
                            .iter()
                            .filter(|m| m.kind.client_facing())
                            .map(|m| SeenDate {
                                milestone: m.id,
                                due: m.agreed_date.unwrap_or(m.planned_end),
                                name: Some(m.name.clone()),
                            })
                            .collect();
                        let agreed = Agreement {
                            via: Channel::Call,
                            agreed_on: today_ist(now),
                            note: "Agreed on the kickoff call.".to_string(),
                        };
                        match db::plans::record_confirmation(
                            c,
                            project,
                            Some(version),
                            &seen,
                            lead,
                            &agreed,
                            now,
                        )
                        .await?
                        {
                            RecordConfirmOutcome::Confirmed { .. } => Ok(()),
                            RecordConfirmOutcome::Refused(code) => {
                                Err(ApiError::Unprocessable(code))
                            }
                            RecordConfirmOutcome::NotFound => Err(ApiError::NotFound),
                            _ => Err(ApiError::Conflict("not_confirmable")),
                        }
                    })
                    .await?;
                }
            }
            let id = with_user(&state.db, lead, async |c| {
                let last = db::milestones::list_studio(c, project)
                    .await?
                    .into_iter()
                    .rfind(|m| m.kind.client_facing() && m.agreed_date.is_some())
                    .ok_or(ApiError::Unprocessable("not_agreed"))?;
                let to = last.agreed_date.unwrap_or(last.planned_end) + chrono::Duration::days(7);
                let input = RequestInput {
                    milestone: last.id,
                    asked: Asked::Move(to),
                    reason: "The client asked for another week of review.".to_string(),
                };
                match db::date_changes::request(c, project, &input, lead, now).await? {
                    RequestOutcome::Created(id) => Ok(id.as_uuid()),
                    RequestOutcome::Refused(code) => Err(ApiError::Unprocessable(code)),
                    RequestOutcome::NotFound => Err(ApiError::NotFound),
                }
            })
            .await?;
            request_id = Some(id);
        }
        _ => {
            // released_final
            let delivery = with_user(&state.db, lead, async |c| {
                db::milestones::list_studio(c, project)
                    .await?
                    .into_iter()
                    .find(|m| m.kind == MilestoneKind::Delivery)
                    .map(|m| m.id)
                    .ok_or(ApiError::Unprocessable("delivery_required"))
            })
            .await?;
            // A ready master, as the worker leaves one (no object is read by this state).
            let fixture = StudioFixture {
                admin: admin.clone(),
                id: StudioId(studio),
            };
            let file = fixture
                .file(NewFile::ready(project, "final", "master.mp4", lead))
                .await?;
            // Plan 4 D23: finals are released only after the final review's approval (and a
            // plan confirmed once, B2-7).
            fixture.ready_to_release(project, lead).await?;
            let version = with_user(&state.db, lead, async |c| {
                let slot =
                    done(db::slots::create(c, project, delivery, "Master film", lead, now).await?)?;
                let version = done(
                    db::versions::create(c, project, delivery, VersionKind::Final, None, lead, now)
                        .await?,
                )?;
                done(
                    db::versions::put_item(
                        c,
                        project,
                        version,
                        ItemInput {
                            slot,
                            file: FileRef::Uploaded(FileId(file)),
                        },
                        lead,
                        now,
                    )
                    .await?,
                )?;
                done(db::versions::release(c, project, version, lead, now).await?)?;
                Ok::<_, ApiError>(version)
            })
            .await?;
            client_number =
                sqlx::query_scalar("select client_number from app.versions where id = $1")
                    .bind(version.as_uuid())
                    .fetch_one(&admin)
                    .await?;
            version_id = Some(version.as_uuid());
        }
    }

    let client_emails: Vec<String> = fixture_confirmers(&admin, project)
        .await?
        .into_iter()
        .map(|(_, email)| email)
        .collect();
    let milestones: Vec<Value> = with_user(&state.db, lead, async |c| {
        Ok::<_, ApiError>(
            db::milestones::list_studio(c, project)
                .await?
                .iter()
                .map(|m| json!({ "id": m.id, "name": m.name, "kind": m.kind }))
                .collect(),
        )
    })
    .await?;
    Ok(Json(json!({
        "project_id": project,
        "state": body.state,
        "lead_user_id": lead,
        "lead_email": lead_email,
        "client_emails": client_emails,
        "milestones": milestones,
        "plan_version": plan_version,
        "request_id": request_id,
        "version_id": version_id,
        "client_number": client_number,
    })))
}

#[derive(Deserialize)]
struct DeadJob {
    file_id: Uuid,
}

/// A `dead` `process_image` job for an existing file, as the worker leaves one after its last
/// attempt (Plan 3, Task 19's Admin → Jobs tests).
async fn dead_job(
    State(state): State<AppState>,
    Json(body): Json<DeadJob>,
) -> Result<Json<Value>, ApiError> {
    let admin = owner_pool(&state, 1).await?;
    let studio: Uuid = sqlx::query_scalar("select studio_id from app.files where id = $1")
        .bind(body.file_id)
        .fetch_optional(&admin)
        .await?
        .ok_or(ApiError::NotFound)?;
    let now = state.clock.now();
    let id: Uuid = sqlx::query_scalar(
        "insert into app.jobs (studio_id, kind, payload, idempotency_key, status, run_after,            attempts, max_attempts, last_error, created_at, updated_at, finished_at)          values ($1, 'process_image', $2, $3, 'dead', $4, 5, 5,            'tool_failed: vips exited with status 1', $4, $4, $4) returning id",
    )
    .bind(studio)
    .bind(json!({ "file_id": body.file_id }))
    .bind(format!("test-dead-{}", Uuid::now_v7()))
    .bind(now)
    .fetch_one(&admin)
    .await?;
    Ok(Json(json!({ "job_id": id })))
}

#[derive(Deserialize)]
struct ToQuery {
    to: String,
}

async fn last_email(Query(q): Query<ToQuery>) -> Result<Json<Value>, ApiError> {
    let capture = CAPTURE.get().ok_or(ApiError::NotFound)?;
    let wanted = q.to.trim().to_lowercase();
    capture
        .sent()
        .into_iter()
        .rev()
        .find(|m| m.to.to_lowercase() == wanted)
        .map(|m| Json(json!({ "to": m.to, "subject": m.subject, "text": m.text })))
        .ok_or(ApiError::NotFound)
}

/// Empty every table. The send logs are not tied to a studio by a foreign key: they are cleared
/// too, or repeated test runs exhaust the per-address sign-in limits.
///
/// The `truncate … cascade` takes an exclusive lock on each table in turn. Whatever the gate
/// does not hold back (a live stream reading, a tool on the database) may still hold one table
/// while it asks for another the truncate already holds; Postgres then aborts one of the two
/// (SQLSTATE 40P01). When that is the wipe, it runs once more: the other side has its locks by
/// then and soon lets them go.
async fn wipe(admin: &sqlx::PgPool) -> Result<(), sqlx::Error> {
    const WIPE: &str = "truncate app.studios, app.otp_send_log, app.otp_challenges, \
                        app.invite_throttle_log cascade";
    match sqlx::query(WIPE).execute(admin).await {
        Err(e) if is_deadlock(&e) => {
            tracing::warn!("the seed's wipe met a deadlock; running it once more");
            sqlx::query(WIPE).execute(admin).await.map(|_| ())
        }
        done => done.map(|_| ()),
    }
}

/// SQLSTATE 40P01, deadlock detected.
fn is_deadlock(e: &sqlx::Error) -> bool {
    e.as_database_error()
        .and_then(|d| d.code())
        .is_some_and(|c| c == "40P01")
}

/// A fresh studio "Xperienz": Admin Asha (asha@xperie.nz), a client company with client lead
/// Riya (riya@kestrel.com) who is on project KES-1 only, and project KES-2 she cannot see.
pub(crate) async fn seed(State(state): State<AppState>) -> Result<Json<Value>, ApiError> {
    let _quiet = quiet().await?;
    seed_while_quiet(&state).await
}

/// [`SEED_GATE`] held for writing: no request of the previous test is still reading or writing,
/// no sales job is running (`crate::sales_jobs` holds the gate for reading around each job, its
/// claim and its bookkeeping), the share runner is between runs, and no message delivery is
/// still recording its attempts. Until it is dropped, none of them starts.
pub(crate) async fn quiet() -> Result<tokio::sync::RwLockWriteGuard<'static, ()>, ApiError> {
    let quiet = tokio::time::timeout(SEED_QUIET_WAIT, SEED_GATE.write())
        .await
        .map_err(|_| {
            ApiError::Internal(
                "requests or sales jobs still running after 30 s; the seed did not start",
            )
        })?;
    if !crate::ops::background().drain(SEED_QUIET_WAIT).await {
        return Err(ApiError::Internal(
            "message deliveries still running after 30 s; the seed did not start",
        ));
    }
    Ok(quiet)
}

/// The seed, for a caller that holds [`quiet`] (the stacked world holds it through all its
/// fixtures, so no sales job writes between them either).
pub(crate) async fn seed_while_quiet(state: &AppState) -> Result<Json<Value>, ApiError> {
    let admin = owner_pool(state, 2).await?;
    wipe(&admin).await?;
    // The next test starts with the configured wait.
    SHARE_HOLD.store(-1, Ordering::Relaxed);
    let studio_id: Uuid =
        sqlx::query_scalar("insert into app.studios (name) values ('Xperienz') returning id")
            .fetch_one(&admin)
            .await?;
    let studio = StudioFixture {
        admin: admin.clone(),
        id: StudioId(studio_id),
    };
    let mut conn = admin.acquire().await?;
    let roles = seed_builtin_roles(&mut conn, studio.id).await?;
    drop(conn);

    let asha = studio.staff("Asha", "asha@xperie.nz", roles.admin).await?;
    let lena = studio.staff("Lena", "lena@xperie.nz", roles.lead).await?;
    let arjun = studio
        // "Artist (limited)": the browser specs' artist has no Lead's rights (the built-in
        // Artist runs their own projects since 9 Dec 2026).
        .staff("Arjun", "arjun@xperie.nz", studio.limited_artist().await?)
        .await?;
    let company = studio.client_company("Kestrel Films").await?;
    let riya = studio.client(company, "Riya", "riya@kestrel.com").await?;
    let p1 = studio.project(company, "KES-1", "Alpha").await?;
    let p2 = studio.project(company, "KES-2", "Beta").await?;
    studio
        .member(p1, riya, Some(roles.client_lead), MemberStatus::Active)
        .await?;
    // Alpha has a plan to send (dates far in the future, so health never depends on today).
    let date = |m: u32, d: u32| NaiveDate::from_ymd_opt(2030, m, d).unwrap_or_default();
    studio
        .milestone(
            p1,
            0,
            "Modelling",
            MilestoneKind::Internal,
            date(3, 1),
            date(3, 8),
        )
        .await?;
    studio
        .milestone(
            p1,
            1,
            "Layout review",
            MilestoneKind::Review,
            date(3, 9),
            date(3, 14),
        )
        .await?;
    studio
        .milestone(
            p1,
            2,
            "Final delivery",
            MilestoneKind::Delivery,
            date(3, 15),
            date(3, 20),
        )
        .await?;
    studio.assign(p1, arjun).await?;
    // A template to start new projects from.
    let template: Uuid = sqlx::query_scalar(
        "insert into app.milestone_templates (studio_id, name) values ($1, '3D product video') returning id",
    )
    .bind(studio.id.as_uuid())
    .fetch_one(&admin)
    .await?;
    for (position, name, kind) in [
        (0_i32, "Layout review", "review"),
        (1, "Lighting", "internal"),
        (2, "Final delivery", "delivery"),
    ] {
        sqlx::query(
            "insert into app.template_milestones (template_id, studio_id, position, name, kind) \
             values ($1, $2, $3, $4, $5)",
        )
        .bind(template)
        .bind(studio.id.as_uuid())
        .bind(position)
        .bind(name)
        .bind(kind)
        .execute(&admin)
        .await?;
    }
    Ok(Json(json!({
        "admin_user_id": asha,
        "admin_email": "asha@xperie.nz",
        "lead_user_id": lena,
        "lead_email": "lena@xperie.nz",
        "artist_user_id": arjun,
        "artist_email": "arjun@xperie.nz",
        "client_user_id": riya,
        "client_email": "riya@kestrel.com",
        "project_visible": p1,
        "project_hidden": p2,
    })))
}

#[derive(Deserialize)]
struct SignInAs {
    email: String,
}

async fn sign_in_as(
    State(state): State<AppState>,
    Json(body): Json<SignInAs>,
) -> Result<Response, ApiError> {
    let admin = owner_pool(&state, 1).await?;
    let row: Option<(Uuid, Uuid)> = sqlx::query_as(
        "select id, studio_id from app.users where email = $1::citext and status = 'active'",
    )
    .bind(body.email.trim())
    .fetch_optional(&admin)
    .await?;
    let (user, studio) = row.ok_or(ApiError::NotFound)?;
    let token = SessionToken::generate().map_err(|_| ApiError::Internal("random"))?;
    let now = state.clock.now();
    db::sessions::create(
        &state.db,
        NewSession {
            studio_id: StudioId(studio),
            user_id: UserId(user),
            token_hash: &token.hash(),
            now,
            expires_at: now + session_ttl(),
            user_agent: None,
            preview_target: None,
        },
    )
    .await?;
    let cookie = cookies::set(
        &state.config.session_cookie_name,
        &token.encode(),
        "/",
        SESSION_MAX_AGE_SECS,
        state.config.cookie_secure(),
    )?;
    Ok((StatusCode::NO_CONTENT, [(header::SET_COOKIE, cookie)]).into_response())
}

#[derive(Deserialize)]
struct EndAccess {
    user_id: Uuid,
    ends_on: NaiveDate,
}

async fn end_access(
    State(state): State<AppState>,
    Json(body): Json<EndAccess>,
) -> Result<Response, ApiError> {
    let admin = owner_pool(&state, 1).await?;
    let changed = sqlx::query(
        "update app.studio_memberships set access_ends_on = $2 where user_id = $1 and is_freelancer",
    )
    .bind(body.user_id)
    .bind(body.ends_on)
    .execute(&admin)
    .await?
    .rows_affected();
    if changed == 0 {
        return Err(ApiError::NotFound);
    }
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// Where the committed fixtures live: `MEDIA_FIXTURES_DIR`, or the repository's
/// `web/tests/fixtures/media` (the renditions are under `renditions/{fixture}/`).
fn fixtures_dir() -> PathBuf {
    std::env::var_os("MEDIA_FIXTURES_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../web/tests/fixtures/media"
            ))
        })
}

/// The committed fixtures (made by `crates/worker/tests/web_fixtures.rs`).
pub const MEDIA_FIXTURES: &[&str] = &["video", "image", "image_alpha", "model"];

#[derive(Deserialize)]
pub(crate) struct MediaFixtureBody {
    pub(crate) project_id: Uuid,
    /// Adds the file to this version (of the project) as a new slot's item. The version must not
    /// be frozen yet (never shared or released).
    pub(crate) version_id: Option<Uuid>,
    /// The file's purpose: `review | final | brief`. Default: `final` on a final version,
    /// otherwise `review`.
    pub(crate) kind: Option<String>,
    /// `video | image | image_alpha | model`.
    pub(crate) fixture: String,
    /// The new slot's name (default: the fixture's name and a number).
    pub(crate) slot_name: Option<String>,
    /// The uploader (default: the version's creator, else the studio's first studio user).
    pub(crate) uploaded_by: Option<Uuid>,
}

#[derive(Deserialize)]
struct FixtureManifest {
    media_kind: String,
    source_format: String,
    content_type: String,
    original_name: String,
    /// Relative to the fixtures directory.
    original: String,
    width: Option<i32>,
    height: Option<i32>,
    fps: Option<FixtureFps>,
    frame_count: Option<i64>,
    duration_ms: Option<i64>,
    has_alpha: Option<bool>,
    flags: Vec<String>,
    renditions: Vec<FixtureRendition>,
}

#[derive(Deserialize)]
struct FixtureFps {
    num: i32,
    den: i32,
}

#[derive(Deserialize)]
struct FixtureRendition {
    kind: String,
    file: String,
    content_type: String,
    width: Option<i32>,
    height: Option<i32>,
    meta: Value,
}

/// `POST /api/test/media-fixture {project_id, version_id?, kind?, fixture, slot_name?,
/// uploaded_by?}`: stores a committed fixture's original and renditions in the object store
/// and creates a `ready` file with its rendition rows, exactly as a worker commit leaves them
/// (D4 keys, the pipeline's metadata). With `version_id` the file also becomes the item of a new
/// slot on that version's milestone. `200 {file_id, slot_id, item_id}` (the last two `null`
/// without a version). Local origins only, like the other destructive test endpoints.
pub(crate) async fn media_fixture(
    State(state): State<AppState>,
    Json(body): Json<MediaFixtureBody>,
) -> Result<Json<Value>, ApiError> {
    let admin = owner_pool(&state, 2).await?;
    if !MEDIA_FIXTURES.contains(&body.fixture.as_str()) {
        return Err(ApiError::Unprocessable("unknown_fixture"));
    }
    let root = fixtures_dir();
    let dir = root.join("renditions").join(&body.fixture);
    let text = std::fs::read_to_string(dir.join("manifest.json"))
        .map_err(|_| ApiError::Internal("fixture manifest missing"))?;
    let m: FixtureManifest =
        serde_json::from_str(&text).map_err(|_| ApiError::Internal("fixture manifest invalid"))?;

    let studio: Uuid = sqlx::query_scalar("select studio_id from app.projects where id = $1")
        .bind(body.project_id)
        .fetch_optional(&admin)
        .await?
        .ok_or(ApiError::NotFound)?;
    // The version, its milestone, creator, kind and whether its items are frozen.
    let version: Option<(Uuid, Uuid, String, bool)> = match body.version_id {
        Some(v) => Some(
            sqlx::query_as(
                "select milestone_id, created_by, kind, ever_shared or ever_released \
                 from app.versions where id = $1 and project_id = $2 and deleted_at is null",
            )
            .bind(v)
            .bind(body.project_id)
            .fetch_optional(&admin)
            .await?
            .ok_or(ApiError::NotFound)?,
        ),
        None => None,
    };
    if version.as_ref().is_some_and(|v| v.3) {
        return Err(ApiError::Unprocessable("version_frozen"));
    }
    let purpose = match (body.kind.as_deref(), &version) {
        (Some(k @ ("review" | "final" | "brief")), _) => k.to_string(),
        (Some(_), _) => return Err(ApiError::Unprocessable("purpose_not_allowed")),
        (None, Some((_, _, kind, _))) if kind == "final" => "final".to_string(),
        (None, _) => "review".to_string(),
    };
    let uploaded_by: Uuid = match (body.uploaded_by, &version) {
        (Some(u), _) => u,
        (None, Some((_, created_by, _, _))) => *created_by,
        (None, None) => sqlx::query_scalar(
            "select id from app.users where studio_id = $1 and side = 'studio' \
             order by created_at, id limit 1",
        )
        .bind(studio)
        .fetch_optional(&admin)
        .await?
        .ok_or(ApiError::NotFound)?,
    };

    let ids = |id: Uuid| (StudioId(studio), ProjectId(body.project_id), FileId(id));
    let file = Uuid::now_v7();
    let (s, p, f) = ids(file);
    let original_key = object_key_original(s, p, f);
    let original = root.join(&m.original);
    let size = std::fs::metadata(&original)
        .map_err(|_| ApiError::Internal("fixture original missing"))?
        .len();
    state
        .storage
        .put_file(&original_key, &original, &m.content_type)
        .await?;
    let mut renditions = Vec::with_capacity(m.renditions.len());
    for r in &m.renditions {
        let id = RenditionId::new();
        let key = object_key_rendition(s, p, f, id, &r.file);
        let path = dir.join(&r.file);
        let bytes = std::fs::metadata(&path)
            .map_err(|_| ApiError::Internal("fixture rendition missing"))?
            .len();
        state.storage.put_file(&key, &path, &r.content_type).await?;
        renditions.push((id, key, r, bytes));
    }

    let now = state.clock.now();
    let mut tx = admin.begin().await?;
    sqlx::query(
        "insert into app.files (id, studio_id, project_id, purpose, media_kind, source_format, \
         original_name, content_type, size_bytes, object_key, status, flags, width, height, \
         fps_num, fps_den, frame_count, duration_ms, has_alpha, probe, uploaded_by, created_at, \
         ready_at) \
         values ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, 'ready', $11, $12, $13, $14, $15, $16, \
         $17, $18, $19, $20, $21, $21)",
    )
    .bind(file)
    .bind(studio)
    .bind(body.project_id)
    .bind(&purpose)
    .bind(&m.media_kind)
    .bind(&m.source_format)
    .bind(&m.original_name)
    .bind(&m.content_type)
    .bind(i64::try_from(size).unwrap_or(i64::MAX))
    .bind(&original_key)
    .bind(&m.flags)
    .bind(m.width)
    .bind(m.height)
    .bind(m.fps.as_ref().map(|f| f.num))
    .bind(m.fps.as_ref().map(|f| f.den))
    .bind(m.frame_count)
    .bind(m.duration_ms)
    .bind(m.has_alpha)
    .bind(json!({ "fixture": body.fixture }))
    .bind(uploaded_by)
    .bind(now)
    .execute(&mut *tx)
    .await?;
    for (id, key, r, bytes) in &renditions {
        sqlx::query(
            "insert into app.renditions (id, studio_id, project_id, file_id, kind, object_key, \
             content_type, size_bytes, width, height, meta, created_at) \
             values ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)",
        )
        .bind(id.as_uuid())
        .bind(studio)
        .bind(body.project_id)
        .bind(file)
        .bind(&r.kind)
        .bind(key)
        .bind(&r.content_type)
        .bind(i64::try_from(*bytes).unwrap_or(i64::MAX))
        .bind(r.width)
        .bind(r.height)
        .bind(&r.meta)
        .bind(now)
        .execute(&mut *tx)
        .await?;
    }
    let (mut slot, mut item) = (None::<Uuid>, None::<Uuid>);
    if let (Some(version_id), Some((milestone, created_by, _, _))) = (body.version_id, &version) {
        let position: i32 = sqlx::query_scalar(
            "select coalesce(max(position), -1) + 1 from app.slots where milestone_id = $1",
        )
        .bind(milestone)
        .fetch_one(&mut *tx)
        .await?;
        let name = body
            .slot_name
            .clone()
            .unwrap_or_else(|| format!("{} {}", body.fixture, position + 1));
        let slot_id: Uuid = sqlx::query_scalar(
            "insert into app.slots (studio_id, project_id, milestone_id, name, position, created_by) \
             values ($1, $2, $3, $4, $5, $6) returning id",
        )
        .bind(studio)
        .bind(body.project_id)
        .bind(milestone)
        .bind(&name)
        .bind(position)
        .bind(created_by)
        .fetch_one(&mut *tx)
        .await?;
        let item_id: Uuid = sqlx::query_scalar(
            "insert into app.version_items (studio_id, project_id, version_id, slot_id, file_id, position) \
             select $1, $2, $3, $4, $5, coalesce(max(position), 0) + 1 \
             from app.version_items where version_id = $3 returning id",
        )
        .bind(studio)
        .bind(body.project_id)
        .bind(version_id)
        .bind(slot_id)
        .bind(file)
        .fetch_one(&mut *tx)
        .await?;
        (slot, item) = (Some(slot_id), Some(item_id));
    }
    tx.commit().await?;
    Ok(Json(
        json!({ "file_id": file, "slot_id": slot, "item_id": item }),
    ))
}

#[cfg(test)]
mod tests {
    use super::allowed_origin;

    #[test]
    fn only_a_local_origin_may_use_the_destructive_endpoints() {
        for ok in [
            "http://localhost:5173",
            "http://127.0.0.1:3000",
            "http://localhost",
        ] {
            assert!(allowed_origin(ok), "{ok}");
        }
        for bad in [
            "https://portal.xperie.nz",
            "http://localhost.evil.example",
            "http://127.0.0.1.evil.example",
            "https://localhost:5173",
            "",
        ] {
            assert!(!allowed_origin(bad), "{bad}");
        }
    }
}
