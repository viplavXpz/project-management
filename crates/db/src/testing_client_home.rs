//! The Plan 6 client-home world (cargo feature `testing`): one builder for the db tests, the
//! API tests and the browser fixture (`POST /api/test/client-home-fixture`, api crate).
//!
//! **small** ([`small`]), in the studio of `s`, with dates relative to `now` (IST):
//! - Lena (Lead), the company "Kestrel Films" with client lead Riya and client reviewer Dev
//!   (existing users with those emails are reused, so it runs after the browser seed too);
//! - **Alpha** (any member sends): plan v1 sent and confirmed by Riya, a pending request to move
//!   Final delivery by a week, then the plan changed and sent again as v2 (an update waiting for
//!   the client); the review "Hero film" shared as Version 1, feedback due in 2 days, with 2 of
//!   Riya's drafts. Riya is lead, Dev reviewer.
//! - **Beta**: plan confirmed by Riya; "Look review" with the studio (a round on it), "Hero
//!   review" approved on a call (recorded), and Final 1 released then taken back with a reason.
//! - **Gamma**: no client login; plan sent.
//! - **Delta**: archived; plan sent; Riya is lead.
//! - **Epsilon** (client lead only): plan confirmed; "Layout review" shared and waiting; Riya is
//!   a **reviewer** there.
//!
//! Writes that set a state go through the owner pool; the plan sends, confirmations, requests
//! and every [`step`] go through the real db functions under `xp_app`.
//!
//! **big** ([`big`]): one client lead (Maya) on 20 projects, each with 8 milestones (3
//! reviews), 2 shared versions, a pending date change on every 4th and 60 history entries;
//! plus "Long run" with 40 milestones and 300 history entries.

use chrono::{DateTime, Duration, NaiveDate, Utc};
use domain::ids::{DateChangeId, MilestoneId, ProjectId, UserId, VersionId, VersionItemId};
use domain::on_behalf::{Agreement, Channel};
use domain::planning::{MilestoneKind, today_ist};
use domain::review::{AnchorInput, Mark};
use sqlx::PgPool;
use uuid::Uuid;

use crate::date_changes::{Asked, DecideOutcome, RequestInput, RequestOutcome};
use crate::milestones::{EditOutcome, MilestoneInput};
use crate::plans::{ConfirmOutcome, RecordConfirmOutcome, SeenDate, SendOutcome};
use crate::roles::{BuiltinRoles, seed_builtin_roles};
use crate::rounds::{ApproveOutcome, RecordInput};
use crate::testing::{
    MemberStatus, NewComment, NewFile, NewUser, NewVersion, Recorded, StudioFixture, UserStatus,
};
use crate::tx::with_user;
use crate::versions::Outcome;

/// A fixture failure: what went wrong, for the test or the browser spec to print.
pub type FixtureResult<T> = Result<T, String>;

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

/// The small world's ids.
#[derive(Debug, Clone)]
pub struct SmallWorld {
    pub today: NaiveDate,
    pub roles: BuiltinRoles,
    pub lena: UserId,
    pub riya: UserId,
    pub dev: UserId,
    pub alpha: ProjectId,
    pub beta: ProjectId,
    pub gamma: ProjectId,
    pub delta: ProjectId,
    pub epsilon: ProjectId,
    /// The plan version waiting on Alpha (2).
    pub alpha_plan_version: i32,
    pub alpha_change: DateChangeId,
    pub alpha_review: MilestoneId,
    pub alpha_version: VersionId,
    pub alpha_item: VersionItemId,
    pub beta_with_studio: VersionId,
    pub beta_approved: VersionId,
    pub beta_final: VersionId,
    pub epsilon_version: VersionId,
}

/// The big world's ids.
#[derive(Debug, Clone)]
pub struct BigWorld {
    pub maya: UserId,
    pub projects: Vec<ProjectId>,
    /// "Long run": 40 milestones and 300 history entries.
    pub long_run: ProjectId,
}

async fn user_by_email(s: &StudioFixture, email: &str) -> FixtureResult<Option<UserId>> {
    let id: Option<Uuid> =
        sqlx::query_scalar("select id from app.users where studio_id = $1 and email = $2")
            .bind(s.id.as_uuid())
            .bind(email)
            .fetch_optional(&s.admin)
            .await
            .map_err(err)?;
    Ok(id.map(UserId))
}

async fn staff(
    s: &StudioFixture,
    name: &str,
    email: &str,
    role: domain::ids::RoleId,
) -> FixtureResult<UserId> {
    match user_by_email(s, email).await? {
        Some(u) => Ok(u),
        None => s.staff(name, email, role).await.map_err(err),
    }
}

/// A client user of `company`, reused when the email exists (the browser seed made Riya).
async fn client(
    s: &StudioFixture,
    company: domain::ids::ClientCompanyId,
    name: &str,
    email: &str,
) -> FixtureResult<UserId> {
    let u = match user_by_email(s, email).await? {
        Some(u) => u,
        None => s
            .user(NewUser {
                side: domain::principal::Side::Client,
                display_name: name,
                email: Some(email),
                phone: None,
                google_sub: None,
                status: UserStatus::Active,
            })
            .await
            .map_err(err)?,
    };
    let linked: bool =
        sqlx::query_scalar("select exists (select 1 from app.client_users where user_id = $1)")
            .bind(u.as_uuid())
            .fetch_one(&s.admin)
            .await
            .map_err(err)?;
    if !linked {
        s.link_client(u, company).await.map_err(err)?;
    }
    Ok(u)
}

async fn company(s: &StudioFixture, name: &str) -> FixtureResult<domain::ids::ClientCompanyId> {
    let id: Option<Uuid> =
        sqlx::query_scalar("select id from app.companies where studio_id = $1 and name = $2")
            .bind(s.id.as_uuid())
            .bind(name)
            .fetch_optional(&s.admin)
            .await
            .map_err(err)?;
    match id {
        Some(id) => Ok(domain::ids::ClientCompanyId(id)),
        None => s.client_company(name).await.map_err(err),
    }
}

/// Send the plan as `lead`; answers the version.
async fn send(
    app: &PgPool,
    project: ProjectId,
    lead: UserId,
    now: DateTime<Utc>,
) -> FixtureResult<i32> {
    let o = with_user(app, lead, async |c| {
        crate::plans::send(c, project, lead, now).await
    })
    .await
    .map_err(err)?;
    match o {
        SendOutcome::Sent { version, .. } => Ok(version),
        other => Err(format!("plan send: {other:?}")),
    }
}

async fn confirm(
    app: &PgPool,
    project: ProjectId,
    version: i32,
    by: UserId,
    now: DateTime<Utc>,
) -> FixtureResult<()> {
    let o = with_user(app, by, async |c| {
        crate::plans::confirm(c, project, version, by, now).await
    })
    .await
    .map_err(err)?;
    match o {
        ConfirmOutcome::Confirmed { .. } => Ok(()),
        other => Err(format!("plan confirm: {other:?}")),
    }
}

/// A review version of `milestone` with one image item, shared as client version `n` at `now`,
/// feedback due on `due`. Answers the version and its item.
async fn shared_version(
    s: &StudioFixture,
    project: ProjectId,
    milestone: MilestoneId,
    number: i32,
    by: UserId,
    now: DateTime<Utc>,
    due: NaiveDate,
) -> FixtureResult<(VersionId, VersionItemId)> {
    let slot = s
        .slot(milestone, number, &format!("Shot {number}"), by)
        .await
        .map_err(err)?;
    let file = s
        .file(NewFile {
            media_kind: "image",
            source_format: "png",
            content_type: "image/png",
            ..NewFile::ready(project, "review", "shot.png", by)
        })
        .await
        .map_err(err)?;
    let version = s
        .version(NewVersion {
            shared_as: Some(number),
            items: &[(slot, file)],
            ..NewVersion::internal(milestone, number, by)
        })
        .await
        .map_err(err)?;
    sqlx::query("update app.versions set shared_at = $2 where id = $1")
        .bind(version)
        .bind(now)
        .execute(&s.admin)
        .await
        .map_err(err)?;
    s.set_feedback_due(version, due).await.map_err(err)?;
    let item: Uuid = sqlx::query_scalar("select id from app.version_items where version_id = $1")
        .bind(version)
        .fetch_one(&s.admin)
        .await
        .map_err(err)?;
    Ok((VersionId(version), VersionItemId(item)))
}

fn agreement(today: NaiveDate) -> Agreement {
    Agreement {
        via: Channel::Call,
        agreed_on: today,
        note: "Agreed on the review call.".to_string(),
    }
}

/// Build the small world (see the module docs) in the studio of `s`. `app` is an `xp_app` pool
/// on the same database.
pub async fn small(
    s: &StudioFixture,
    app: &PgPool,
    now: DateTime<Utc>,
) -> FixtureResult<SmallWorld> {
    let today = today_ist(now);
    let day = |n: i64| today + Duration::days(n);
    let mut conn = s.admin.acquire().await.map_err(err)?;
    let roles = seed_builtin_roles(&mut conn, s.id).await.map_err(err)?;
    drop(conn);

    let lena = staff(s, "Lena", "lena@xperie.nz", roles.lead).await?;
    let kestrel = company(s, "Kestrel Films").await?;
    let riya = client(s, kestrel, "Riya", "riya@kestrel.com").await?;
    let dev = client(s, kestrel, "Dev", "dev@kestrel.com").await?;

    let project = async |code: &str, name: &str| s.project(kestrel, code, name).await.map_err(err);
    let alpha = project("CH-1", "Alpha").await?;
    let beta = project("CH-2", "Beta").await?;
    let gamma = project("CH-3", "Gamma").await?;
    let delta = project("CH-4", "Delta").await?;
    let epsilon = project("CH-5", "Epsilon").await?;
    sqlx::query("update app.projects set created_at = $2 where id = any($1)")
        .bind(vec![
            alpha.as_uuid(),
            beta.as_uuid(),
            gamma.as_uuid(),
            delta.as_uuid(),
            epsilon.as_uuid(),
        ])
        .bind(now - Duration::days(30))
        .execute(&s.admin)
        .await
        .map_err(err)?;
    sqlx::query("update app.projects set feedback_send_mode = 'client_lead_only' where id = $1")
        .bind(epsilon.as_uuid())
        .execute(&s.admin)
        .await
        .map_err(err)?;
    let member = async |p: ProjectId, u: UserId, role| {
        s.member(p, u, Some(role), MemberStatus::Active)
            .await
            .map_err(err)
    };
    member(alpha, riya, roles.client_lead).await?;
    member(alpha, dev, roles.client_reviewer).await?;
    member(beta, riya, roles.client_lead).await?;
    member(delta, riya, roles.client_lead).await?;
    member(epsilon, riya, roles.client_reviewer).await?;

    let ms = async |p: ProjectId, pos: i32, name: &str, kind: MilestoneKind, a: i64, b: i64| {
        s.milestone(p, pos, name, kind, day(a), day(b))
            .await
            .map_err(err)
    };

    // Alpha: v1 sent and confirmed, a move request, then the plan changed and sent again.
    ms(alpha, 0, "Modelling", MilestoneKind::Internal, -10, -3).await?;
    let alpha_review = ms(alpha, 1, "Hero film", MilestoneKind::Review, -2, 2).await?;
    let alpha_delivery = ms(alpha, 2, "Final delivery", MilestoneKind::Delivery, 10, 20).await?;
    let v1 = send(app, alpha, lena, now - Duration::days(6)).await?;
    confirm(app, alpha, v1, riya, now - Duration::days(5)).await?;
    let requested = with_user(app, lena, async |c| {
        crate::date_changes::request(
            c,
            alpha,
            &RequestInput {
                milestone: alpha_delivery,
                asked: Asked::Move(day(27)),
                reason: "The client asked for another week of review.".to_string(),
            },
            lena,
            now - Duration::days(2),
        )
        .await
    })
    .await
    .map_err(err)?;
    let RequestOutcome::Created(alpha_change) = requested else {
        return Err(format!("request: {requested:?}"));
    };
    let added = with_user(app, lena, async |c| {
        crate::milestones::create(
            c,
            alpha,
            MilestoneId::new(),
            &MilestoneInput {
                name: "Extra review",
                kind: MilestoneKind::Review,
                planned_start: day(15),
                planned_end: day(20),
            },
            now - Duration::days(1),
        )
        .await
    })
    .await
    .map_err(err)?;
    if !matches!(added, EditOutcome::Applied { .. }) {
        return Err(format!("extra review: {added:?}"));
    }
    let alpha_plan_version = send(app, alpha, lena, now - Duration::days(1)).await?;
    let (alpha_version, alpha_item) = shared_version(
        s,
        alpha,
        alpha_review,
        1,
        lena,
        now - Duration::days(1),
        day(2),
    )
    .await?;
    for body in ["Make the cap darker", "Less glare on the label"] {
        s.comment(NewComment {
            body,
            ..NewComment::draft(alpha_item.as_uuid(), riya)
        })
        .await
        .map_err(err)?;
    }

    // Beta: confirmed; one review with the studio, one approved on a call; a final taken back.
    let beta_look = ms(beta, 0, "Look review", MilestoneKind::Review, -12, -6).await?;
    let beta_hero = ms(beta, 1, "Hero review", MilestoneKind::Review, -5, -1).await?;
    let beta_delivery = ms(beta, 2, "Final delivery", MilestoneKind::Delivery, 5, 9).await?;
    let v = send(app, beta, lena, now - Duration::days(20)).await?;
    confirm(app, beta, v, riya, now - Duration::days(19)).await?;
    let (beta_with_studio, look_item) = shared_version(
        s,
        beta,
        beta_look,
        1,
        lena,
        now - Duration::days(8),
        day(-6),
    )
    .await?;
    let round = s
        .round(beta_with_studio.as_uuid(), 1, riya, false, None)
        .await
        .map_err(err)?;
    s.comment(NewComment::sent(look_item.as_uuid(), riya, round, 1))
        .await
        .map_err(err)?;
    let (beta_approved, hero_item) = shared_version(
        s,
        beta,
        beta_hero,
        1,
        lena,
        now - Duration::days(4),
        day(-1),
    )
    .await?;
    s.approval(
        hero_item.as_uuid(),
        lena,
        None,
        Some(Recorded::call(day(-2), lena)),
    )
    .await
    .map_err(err)?;
    s.finish_review_if_complete(beta_hero).await.map_err(err)?;
    let fin = s
        .released_final(beta_delivery, 1, 1, lena)
        .await
        .map_err(err)?;
    let withdrawn = with_user(app, lena, async |c| {
        crate::versions::withdraw(
            c,
            beta,
            VersionId(fin),
            "The colour grade was wrong; a corrected master follows.",
            lena,
            now - Duration::days(1),
        )
        .await
    })
    .await
    .map_err(err)?;
    if !matches!(withdrawn, Outcome::Done(())) {
        return Err(format!("withdraw final: {withdrawn:?}"));
    }

    // Gamma (no client login) and Delta (archived): a plan sent.
    for p in [gamma, delta] {
        ms(p, 0, "Layout review", MilestoneKind::Review, 3, 6).await?;
        ms(p, 1, "Final delivery", MilestoneKind::Delivery, 10, 14).await?;
        send(app, p, lena, now - Duration::days(1)).await?;
    }
    sqlx::query("update app.projects set archived_at = $2 where id = $1")
        .bind(delta.as_uuid())
        .bind(now)
        .execute(&s.admin)
        .await
        .map_err(err)?;

    // Epsilon (client lead only; Riya is a reviewer): confirmed, a review waiting.
    let eps_review = ms(epsilon, 0, "Layout review", MilestoneKind::Review, -3, 3).await?;
    ms(
        epsilon,
        1,
        "Final delivery",
        MilestoneKind::Delivery,
        10,
        14,
    )
    .await?;
    s.confirm_plan(epsilon, lena).await.map_err(err)?;
    let (epsilon_version, _) = shared_version(
        s,
        epsilon,
        eps_review,
        1,
        lena,
        now - Duration::days(2),
        day(3),
    )
    .await?;

    Ok(SmallWorld {
        today,
        roles,
        lena,
        riya,
        dev,
        alpha,
        beta,
        gamma,
        delta,
        epsilon,
        alpha_plan_version,
        alpha_change,
        alpha_review,
        alpha_version,
        alpha_item,
        beta_with_studio,
        beta_approved,
        beta_final: VersionId(fin),
        epsilon_version,
    })
}

/// The state steps the tests and specs use, each through the real db function as Lena:
/// `record_plan` (Alpha's plan confirmed for the client), `record_change` (Alpha's request
/// declined for the client), `record_approval` (Alpha's review approved for the client),
/// `log_and_record_feedback` (feedback logged and recorded on Alpha's review),
/// `withdraw_change` (the studio takes Alpha's request back), `unshare` (Epsilon's version
/// taken back from the client).
pub const STEPS: [&str; 6] = [
    "record_plan",
    "record_change",
    "record_approval",
    "log_and_record_feedback",
    "withdraw_change",
    "unshare",
];

pub async fn step(
    app: &PgPool,
    w: &SmallWorld,
    name: &str,
    now: DateTime<Utc>,
) -> FixtureResult<()> {
    let lena = w.lena;
    let a = agreement(w.today);
    let r: Result<FixtureResult<()>, sqlx::Error> = match name {
        "record_plan" => {
            with_user(app, lena, async |c| {
                let seen: Vec<SeenDate> = crate::milestones::list_studio(c, w.alpha)
                    .await?
                    .iter()
                    .filter(|m| m.kind.client_facing())
                    .map(|m| SeenDate {
                        milestone: m.id,
                        due: m.agreed_date.unwrap_or(m.planned_end),
                        name: Some(m.name.clone()),
                    })
                    .collect();
                let o = crate::plans::record_confirmation(
                    c,
                    w.alpha,
                    Some(w.alpha_plan_version),
                    &seen,
                    lena,
                    &a,
                    now,
                )
                .await?;
                Ok(match o {
                    RecordConfirmOutcome::Confirmed { .. } => Ok(()),
                    other => Err(format!("record_plan: {other:?}")),
                })
            })
            .await
        }
        "record_change" => {
            with_user(app, lena, async |c| {
                let o =
                    crate::date_changes::record_decision(c, w.alpha_change, false, lena, &a, now)
                        .await?;
                Ok(match o {
                    DecideOutcome::Declined => Ok(()),
                    other => Err(format!("record_change: {other:?}")),
                })
            })
            .await
        }
        "record_approval" => {
            with_user(app, lena, async |c| {
                let (o, _) =
                    crate::rounds::record_approval(c, w.alpha, lena, &a, w.alpha_version, now)
                        .await?;
                Ok(match o {
                    ApproveOutcome::Approved { .. } => Ok(()),
                    other => Err(format!("record_approval: {other:?}")),
                })
            })
            .await
        }
        "log_and_record_feedback" => {
            with_user(app, lena, async |c| {
                let logged = crate::comments::create_logged(
                    c,
                    w.alpha,
                    lena,
                    &crate::comments::NewComment {
                        version: w.alpha_version,
                        item: w.alpha_item,
                        body: "The client wants a warmer key light.",
                        anchor: AnchorInput {
                            mark: Mark::Whole,
                            frame: None,
                            range: None,
                        },
                        reopens: None,
                        whole_version: false,
                    },
                    now,
                )
                .await?;
                let Outcome::Done(id) = logged else {
                    return Ok(Err(format!("log feedback: {logged:?}")));
                };
                let o = crate::rounds::record_feedback(
                    c,
                    w.alpha,
                    lena,
                    &a,
                    &RecordInput {
                        version: w.alpha_version,
                        expected_logged: vec![id],
                        verdicts: Vec::new(),
                        expected_verdicts: Vec::new(),
                        approve_items: Vec::new(),
                    },
                    now,
                )
                .await?;
                Ok(match o {
                    crate::rounds::SendOutcome::Sent { .. } => Ok(()),
                    other => Err(format!("record feedback: {other:?}")),
                })
            })
            .await
        }
        "withdraw_change" => {
            with_user(app, lena, async |c| {
                let done = crate::date_changes::withdraw(c, w.alpha_change, lena, now).await?;
                Ok(if done {
                    Ok(())
                } else {
                    Err("withdraw_change: not pending".to_string())
                })
            })
            .await
        }
        "unshare" => {
            with_user(app, lena, async |c| {
                let o =
                    crate::versions::unshare(c, w.epsilon, w.epsilon_version, lena, now).await?;
                Ok(match o {
                    Outcome::Done(()) => Ok(()),
                    other => Err(format!("unshare: {other:?}")),
                })
            })
            .await
        }
        other => return Err(format!("unknown_state {other}")),
    };
    r.map_err(err)?
}

/// Build the big world (see the module docs) in the studio of `s`, for the budgets.
pub async fn big(s: &StudioFixture, app: &PgPool, now: DateTime<Utc>) -> FixtureResult<BigWorld> {
    let today = today_ist(now);
    let day = |n: i64| today + Duration::days(n);
    let mut conn = s.admin.acquire().await.map_err(err)?;
    let roles = seed_builtin_roles(&mut conn, s.id).await.map_err(err)?;
    drop(conn);
    let lena = staff(s, "Lena", "lena@xperie.nz", roles.lead).await?;
    let orbit = company(s, "Orbit Studios").await?;
    let maya = client(s, orbit, "Maya", "maya@orbit.test").await?;

    let mut projects = Vec::new();
    for n in 0..21_i64 {
        let long = n == 20;
        let (code, name) = if long {
            ("BIG-LONG".to_string(), "Long run".to_string())
        } else {
            (format!("BIG-{:02}", n + 1), format!("Big {:02}", n + 1))
        };
        let p = s.project(orbit, &code, &name).await.map_err(err)?;
        s.member(p, maya, Some(roles.client_lead), MemberStatus::Active)
            .await
            .map_err(err)?;
        let count: i32 = if long { 40 } else { 8 };
        let mut reviews = Vec::new();
        let mut delivery = None;
        for pos in 0..count {
            let last = pos == count - 1;
            let kind = if last {
                MilestoneKind::Delivery
            } else if pos % (if long { 5 } else { 2 }) == 1
                && reviews.len() < if long { 8 } else { 3 }
            {
                MilestoneKind::Review
            } else {
                MilestoneKind::Internal
            };
            let start = i64::from(pos) * 3 - 6;
            let m = s
                .milestone(
                    p,
                    pos,
                    &format!("Step {}", pos + 1),
                    kind,
                    day(start),
                    day(start + 2),
                )
                .await
                .map_err(err)?;
            match kind {
                MilestoneKind::Review => reviews.push(m),
                MilestoneKind::Delivery => delivery = Some((m, day(start + 2))),
                MilestoneKind::Internal => {}
            }
        }
        // Confirmed, with the client-facing dates agreed.
        s.confirm_plan(p, lena).await.map_err(err)?;
        let agreed: Vec<(Uuid, NaiveDate)> = sqlx::query_as(
            "select id, planned_end from app.milestones where project_id = $1 and kind <> 'internal'",
        )
        .bind(p.as_uuid())
        .fetch_all(&s.admin)
        .await
        .map_err(err)?;
        for (m, end) in agreed {
            s.agree(MilestoneId(m), end).await.map_err(err)?;
        }
        // Two shared versions: the first with the studio (a round), the second waiting.
        let (first, _) =
            shared_version(s, p, reviews[0], 1, lena, now - Duration::days(6), day(-4)).await?;
        s.round(first.as_uuid(), 1, maya, false, None)
            .await
            .map_err(err)?;
        shared_version(s, p, reviews[1], 1, lena, now - Duration::days(1), day(2)).await?;
        if n % 4 == 0 && !long {
            let (m, end) = delivery.ok_or("no delivery")?;
            let o = with_user(app, lena, async |c| {
                crate::date_changes::request(
                    c,
                    p,
                    &RequestInput {
                        milestone: m,
                        asked: Asked::Move(end + Duration::days(7)),
                        reason: "Another week for the final grade.".to_string(),
                    },
                    lena,
                    now - Duration::days(1),
                )
                .await
            })
            .await
            .map_err(err)?;
            if !matches!(o, RequestOutcome::Created(_)) {
                return Err(format!("big request: {o:?}"));
            }
        }
        // Older plan confirmations to scroll through: each is a superseded plan snapshot the
        // client confirmed with its history row, so the row has the subject a real one has (H3).
        let entries: i64 = if long { 299 } else { 59 };
        sqlx::query(
            "with snaps as (                  insert into app.plan_snapshots (studio_id, project_id, version, status, content,                                                  sent_by, sent_at, confirmed_by, confirmed_at)                  select $1, $2, 1000 + g, 'superseded', '[]'::jsonb, $6, $4 - make_interval(hours => g),                         $3, $4 - make_interval(hours => g)                  from generate_series(1, $5::int) g                  returning id, version, confirmed_at)              insert into app.project_history              (studio_id, project_id, kind, at, happened_on, actor_side, actor_id, subject_id, facts)              select $1, $2, 'plan_confirmed', confirmed_at,                     (confirmed_at at time zone 'Asia/Kolkata')::date,                     'client', $3, id, jsonb_build_object('version', version - 1000)              from snaps",
        )
        .bind(s.id.as_uuid())
        .bind(p.as_uuid())
        .bind(maya.as_uuid())
        .bind(now)
        .bind(i32::try_from(entries).unwrap_or(59))
        .bind(lena.as_uuid())
        .execute(&s.admin)
        .await
        .map_err(err)?;
        projects.push(p);
    }
    let long_run = *projects.last().ok_or("no projects")?;
    Ok(BigWorld {
        maya,
        projects,
        long_run,
    })
}
