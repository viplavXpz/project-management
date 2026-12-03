//! Who hears about an event (D3): capability rules evaluated by `domain::can` over principals
//! loaded fresh from the database (`db::notify_side`), never role names.
//!
//! Always left out: the people in `exclude` (the actor of the change, the recorder of a
//! recorded decision), and everyone who is not an active candidate: inactive or deactivated
//! users, freelancers past their end date, invited-but-not-accepted and removed members.
//! Preview sessions are never recipients (principals are loaded without `preview_of`). A
//! project with no active client member produces no client recipients.

use std::collections::BTreeSet;

use chrono::{DateTime, Utc};
use db::notify_side::{load_principals, principals_for_project, reaches, studio_principals};
use domain::can::can;
use domain::capability::Cap;
use domain::ids::{MilestoneId, ProjectId, StudioId, UserId};
use domain::principal::{Principal, Side};
use domain::review::{SendMode, client_powers};
use sqlx::PgConnection;
use uuid::Uuid;

/// A recipient rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Who {
    /// Client members of the project holding the capability.
    ClientHolders(Cap),
    /// Client members who may send feedback (`client_powers().send`, the project's send mode).
    ClientSenders,
    /// Client members who may ask for an extra round (`client_powers().request_extra`).
    ClientExtraRequesters,
    /// The client people who could have made a decision of this history kind in the portal;
    /// when there are none, every active client member (30 Nov notes).
    ClientDeciders(&'static str),
    /// Every active client member of the project.
    ClientAll,
    /// Studio people reaching the project who hold the capability there.
    StudioHolders(Cap),
    /// The milestone's whole-milestone assignees and its tasks' assignees (studio, reaching
    /// the project).
    MilestonePeople(MilestoneId),
    /// One person, if active (and reaching the project when there is one).
    User(UserId),
    /// Studio people holding a studio-global capability (`can(p, cap, None)`).
    StudioGlobal(Cap),
}

/// Who could have made a client decision of a history kind (the `ClientDeciders` table of the
/// plan). `None` for a kind that is not a recordable client decision.
pub fn decider_rule(kind: &str) -> Option<Who> {
    Some(match kind {
        "plan_confirmed" => Who::ClientHolders(Cap::PlanConfirm),
        "date_change_approved" | "date_change_declined" => {
            Who::ClientHolders(Cap::DateChangeDecide)
        }
        "feedback_sent" | "changes_checked" => Who::ClientSenders,
        "items_approved" | "version_approved" => Who::ClientHolders(Cap::VersionApprove),
        "extra_round_requested" => Who::ClientExtraRequesters,
        _ => return None,
    })
}

async fn send_mode(conn: &mut PgConnection, project: ProjectId) -> Result<SendMode, sqlx::Error> {
    let mode: Option<String> =
        sqlx::query_scalar("select feedback_send_mode from app.projects where id = $1")
            .bind(project.as_uuid())
            .fetch_optional(conn)
            .await?;
    Ok(mode
        .as_deref()
        .and_then(SendMode::parse)
        .unwrap_or_default())
}

/// What the rules need, loaded once per call.
struct Ctx {
    project: Option<ProjectId>,
    candidates: Vec<Principal>,
    studio: Vec<Principal>,
    mode: SendMode,
}

impl Ctx {
    fn clients(&self) -> impl Iterator<Item = &Principal> {
        self.candidates.iter().filter(|p| p.side == Side::Client)
    }

    fn client_rule(&self, rule: Who) -> Vec<UserId> {
        let Some(project) = self.project else {
            return vec![];
        };
        self.clients()
            .filter(|p| match rule {
                Who::ClientHolders(cap) => can(p, cap, Some(project)),
                Who::ClientSenders => client_powers(p, project, self.mode).send,
                Who::ClientExtraRequesters => client_powers(p, project, self.mode).request_extra,
                Who::ClientAll => true,
                _ => false,
            })
            .map(|p| p.user_id)
            .collect()
    }
}

/// Whether all of `users` may see who of the studio does what on `project`
/// (`people.view_artist_names`), the rule of the screens: else a message says "Studio" too.
pub async fn see_names(
    conn: &mut PgConnection,
    users: &[UserId],
    project: ProjectId,
    now: DateTime<Utc>,
) -> Result<bool, sqlx::Error> {
    Ok(load_principals(conn, users, now)
        .await?
        .iter()
        .all(|p| can(p, Cap::PeopleViewArtistNames, Some(project))))
}

/// The recipients of `who` (a union of the rules) for an event in `studio` about `project`,
/// minus `exclude`. Sorted and unique.
pub async fn resolve(
    conn: &mut PgConnection,
    studio: StudioId,
    project: Option<ProjectId>,
    who: &[Who],
    exclude: &[UserId],
    now: DateTime<Utc>,
) -> Result<Vec<UserId>, sqlx::Error> {
    let candidates = match project {
        Some(p) => principals_for_project(conn, p, now).await?,
        None => vec![],
    };
    let studio_all = if who.iter().any(|w| matches!(w, Who::StudioGlobal(_))) {
        studio_principals(conn, studio, now).await?
    } else {
        vec![]
    };
    let mode = match project {
        Some(p)
            if who.iter().any(|w| {
                matches!(
                    w,
                    Who::ClientSenders | Who::ClientExtraRequesters | Who::ClientDeciders(_)
                )
            }) =>
        {
            send_mode(conn, p).await?
        }
        _ => SendMode::default(),
    };
    let ctx = Ctx {
        project,
        candidates,
        studio: studio_all,
        mode,
    };

    let mut out: BTreeSet<UserId> = BTreeSet::new();
    for rule in who {
        match *rule {
            Who::ClientHolders(_)
            | Who::ClientSenders
            | Who::ClientExtraRequesters
            | Who::ClientAll => {
                out.extend(ctx.client_rule(*rule));
            }
            Who::ClientDeciders(kind) => {
                let holders = decider_rule(kind).map_or_else(Vec::new, |r| ctx.client_rule(r));
                if holders.is_empty() {
                    out.extend(ctx.client_rule(Who::ClientAll));
                } else {
                    out.extend(holders);
                }
            }
            Who::StudioHolders(cap) => {
                if let Some(p) = project {
                    out.extend(
                        ctx.candidates
                            .iter()
                            .filter(|c| c.side == Side::Studio && can(c, cap, Some(p)))
                            .map(|c| c.user_id),
                    );
                }
            }
            Who::MilestonePeople(m) => {
                let ids: Vec<Uuid> = sqlx::query_scalar(
                    "select user_id from app.milestone_assignees where milestone_id = $1 \
                     union \
                     select assignee_user_id from app.tasks \
                     where milestone_id = $1 and assignee_user_id is not null",
                )
                .bind(m.as_uuid())
                .fetch_all(&mut *conn)
                .await?;
                out.extend(
                    ctx.candidates
                        .iter()
                        .filter(|c| c.side == Side::Studio && ids.contains(&c.user_id.as_uuid()))
                        .map(|c| c.user_id),
                );
            }
            Who::User(user) => {
                let found = load_principals(conn, &[user], now).await?;
                if let Some(p) = found.first()
                    && project.is_none_or(|proj| reaches(p, proj))
                {
                    out.insert(p.user_id);
                }
            }
            Who::StudioGlobal(cap) => {
                out.extend(
                    ctx.studio
                        .iter()
                        .filter(|p| can(p, cap, None))
                        .map(|p| p.user_id),
                );
            }
        }
    }
    for x in exclude {
        out.remove(x);
    }
    Ok(out.into_iter().collect())
}
