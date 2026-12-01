//! What an event says, to whom, and where it leads, loaded fresh at fan-out from what the
//! recipients already see (D2). Client-facing facts never come from audit `data` beyond ids.
//!
//! S1 loads the tracer events (`ReviewReady`, `FeedbackArrived`), the events its tests need
//! (`AssignedToYou` from `comment.assigned`, `PlanSent`, `DateChangeRequested`) and the
//! service's own (`AdminAlert`, `Test`). S2 adds the rest of the catalogue here; an event
//! without facts yet announces nothing ([`load`] returns `None`).

use domain::capability::Cap;
use domain::ids::{MilestoneId, ProjectId, UserId};
use domain::notify::catalogue::EventKey;
use domain::notify::wording::{EventFacts, ProjectLabel};
use serde_json::{Value, json};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::links;
use crate::outbox::OutboxRow;
use crate::recipients::Who;

/// One event of an outbox row, ready to fan out.
#[derive(Debug, Clone)]
pub struct Loaded {
    pub facts: EventFacts,
    pub project: Option<ProjectId>,
    pub who: Vec<Who>,
    /// The catalogue's "else all": when `who` finds nobody, every active client member.
    pub else_client_all: bool,
    /// Never told: the actor of the change and the recorder of a recorded decision.
    pub exclude: Vec<UserId>,
    /// The app path the notice opens.
    pub target: String,
    /// Announced once per (outbox action, subject), whatever the number of rows: a version
    /// shared again, a round's audit written twice.
    pub dedupe_by_subject: bool,
    /// A batched event's item (`batch_items`): `{key, kind, id, item}`.
    pub batch_item: Option<Value>,
}

/// The project of a row whose audit data names none (F-R8): from its subject.
pub async fn resolve_project(
    conn: &mut PgConnection,
    row: &OutboxRow,
) -> Result<Option<ProjectId>, sqlx::Error> {
    if let Some(p) = row.project {
        return Ok(Some(p));
    }
    let (Some(kind), Some(id)) = (row.subject_type.as_deref(), row.subject_id) else {
        return Ok(None);
    };
    let table = match kind {
        "version" => "versions",
        "round" => "rounds",
        "comment" => "comments",
        "milestone" => "milestones",
        "task" => "tasks",
        "date_change_request" | "date_change" => "date_change_requests",
        "delay_flag" => "client_delay_flags",
        "approval_request" => "approval_requests",
        "plan_snapshot" => "plan_snapshots",
        "project" => return Ok(Some(ProjectId(id))),
        _ => return Ok(None),
    };
    let p: Option<Uuid> =
        sqlx::query_scalar(&format!("select project_id from app.{table} where id = $1"))
            .bind(id)
            .fetch_optional(conn)
            .await?;
    Ok(p.map(ProjectId))
}

async fn project_label(
    conn: &mut PgConnection,
    project: ProjectId,
) -> Result<Option<ProjectLabel>, sqlx::Error> {
    let row: Option<(String, String)> =
        sqlx::query_as("select code, name from app.projects where id = $1")
            .bind(project.as_uuid())
            .fetch_optional(conn)
            .await?;
    Ok(row.map(|(code, name)| ProjectLabel { code, name }))
}

/// Who recorded a recorded decision (never told; never named to the client).
async fn recorder(
    conn: &mut PgConnection,
    on_behalf: Option<Uuid>,
) -> Result<Option<(UserId, String)>, sqlx::Error> {
    let Some(id) = on_behalf else { return Ok(None) };
    let row: Option<(Uuid, String)> = sqlx::query_as(
        "select u.id, u.display_name from app.on_behalf_records r \
         join app.users u on u.id = r.recorded_by where r.id = $1",
    )
    .bind(id)
    .fetch_optional(conn)
    .await?;
    Ok(row.map(|(u, n)| (UserId(u), n)))
}

fn uuid_at(v: &Value, path: &[&str]) -> Option<Uuid> {
    let mut cur = v;
    for p in path {
        cur = cur.get(*p)?;
    }
    cur.as_str().and_then(|s| Uuid::parse_str(s).ok())
}

/// The facts, recipients and target of `event` for `row` (about `project`), or `None` when
/// there is nothing to say: the subject is gone or no longer what the event announces, or
/// the event's facts are not loaded yet (S2).
pub async fn load(
    conn: &mut PgConnection,
    event: EventKey,
    row: &OutboxRow,
    project: Option<ProjectId>,
) -> Result<Option<Loaded>, sqlx::Error> {
    let mut exclude: Vec<UserId> = row.actor.into_iter().collect();
    let recorded = recorder(conn, row.on_behalf).await?;
    if let Some((who, _)) = &recorded {
        exclude.push(*who);
    }
    let base = |facts: EventFacts, who: Vec<Who>, target: String| Loaded {
        facts,
        project,
        who,
        else_client_all: false,
        exclude: exclude.clone(),
        target,
        dedupe_by_subject: false,
        batch_item: None,
    };
    let label = match project {
        Some(p) => project_label(conn, p).await?,
        None => None,
    };

    Ok(match event {
        EventKey::ReviewReady => {
            let (Some(p), Some(label), Some(version)) = (project, label, row.subject_id) else {
                return Ok(None);
            };
            let v: Option<(String, Option<i32>, Option<chrono::NaiveDate>)> = sqlx::query_as(
                "select m.name, v.client_number, v.feedback_due_on from app.versions v \
                 join app.milestones m on m.id = v.milestone_id \
                 where v.id = $1 and v.deleted_at is null and v.visibility = 'shared'",
            )
            .bind(version)
            .fetch_optional(&mut *conn)
            .await?;
            let Some((milestone, Some(number), due_on)) = v else {
                return Ok(None);
            };
            Some(Loaded {
                else_client_all: true,
                dedupe_by_subject: true,
                ..base(
                    EventFacts::ReviewReady {
                        project: label,
                        milestone,
                        version: number,
                        due_on,
                    },
                    vec![Who::ClientSenders, Who::ClientHolders(Cap::VersionApprove)],
                    links::version_page(p, version),
                )
            })
        }
        EventKey::FeedbackArrived => {
            let (Some(p), Some(label), Some(round)) = (project, label, row.subject_id) else {
                return Ok(None);
            };
            type R = (i32, bool, i32, Uuid, Uuid, String, Option<i32>, String);
            let r: Option<R> = sqlx::query_as(
                "select r.number, r.extra, r.comment_count, r.milestone_id, r.version_id, \
                        m.name, v.client_number, u.display_name \
                 from app.rounds r join app.milestones m on m.id = r.milestone_id \
                 join app.versions v on v.id = r.version_id \
                 join app.users u on u.id = r.sent_by where r.id = $1",
            )
            .bind(round)
            .fetch_optional(&mut *conn)
            .await?;
            let Some((
                number,
                extra,
                stored_count,
                milestone_id,
                version,
                milestone,
                client_number,
                sender,
            )) = r
            else {
                return Ok(None);
            };
            let changes = row
                .data
                .get("comment_count")
                .and_then(Value::as_u64)
                .and_then(|n| u32::try_from(n).ok())
                .unwrap_or_else(|| u32::try_from(stored_count).unwrap_or(0));
            let recorded_by = recorded.as_ref().map(|(_, n)| n.clone());
            Some(Loaded {
                dedupe_by_subject: true,
                ..base(
                    EventFacts::FeedbackArrived {
                        project: label,
                        milestone,
                        version: client_number.unwrap_or(0),
                        round: number,
                        changes,
                        client_name: if recorded_by.is_some() {
                            "the client".into()
                        } else {
                            sender
                        },
                        recorded_by,
                        over_limit: extra,
                    },
                    vec![
                        Who::StudioHolders(Cap::CommentAssign),
                        Who::MilestonePeople(MilestoneId(milestone_id)),
                    ],
                    links::version_page(p, version),
                )
            })
        }
        EventKey::AssignedToYou if row.action == "comment.assigned" => {
            let (Some(label), Some(comment)) = (label, row.subject_id) else {
                return Ok(None);
            };
            let Some(assignee) = uuid_at(&row.data, &["after", "assignee"]) else {
                return Ok(None);
            };
            let c: Option<(Option<i32>, String)> = sqlx::query_as(
                "select c.number, m.name from app.comments c \
                 join app.milestones m on m.id = c.milestone_id where c.id = $1",
            )
            .bind(comment)
            .fetch_optional(&mut *conn)
            .await?;
            let Some((number, milestone)) = c else {
                return Ok(None);
            };
            let item = match number {
                Some(n) => format!("change #{n} on {milestone}"),
                None => format!("a change on {milestone}"),
            };
            Some(Loaded {
                batch_item: Some(json!({
                    "key": format!("{}:{}", row.id, event.as_str()),
                    "kind": "comment",
                    "id": comment,
                    "item": item,
                })),
                ..base(
                    EventFacts::AssignedToYou {
                        project: label,
                        item,
                    },
                    vec![Who::User(UserId(assignee))],
                    "/my-work".into(),
                )
            })
        }
        EventKey::PlanSent => {
            let (Some(p), Some(label)) = (project, label) else {
                return Ok(None);
            };
            let version = row.data.get("version").and_then(Value::as_i64).unwrap_or(1);
            Some(Loaded {
                else_client_all: true,
                ..base(
                    EventFacts::PlanSent {
                        project: label,
                        updated: version > 1,
                    },
                    vec![Who::ClientHolders(Cap::PlanConfirm)],
                    links::project_page(p),
                )
            })
        }
        EventKey::DateChangeRequested => {
            let (Some(p), Some(label), Some(request)) = (project, label, row.subject_id) else {
                return Ok(None);
            };
            type R = (String, chrono::NaiveDate, chrono::NaiveDate, String);
            let r: Option<R> = sqlx::query_as(
                "select m.name, d.from_date, d.to_date, d.reason from app.date_change_requests d \
                 join app.milestones m on m.id = d.milestone_id \
                 where d.id = $1 and d.status = 'pending'",
            )
            .bind(request)
            .fetch_optional(&mut *conn)
            .await?;
            // Decided in the same transaction (recorded on the client's behalf): the client
            // hears about the recorded decision instead (D11).
            let Some((milestone, from, to, reason)) = r else {
                return Ok(None);
            };
            Some(Loaded {
                else_client_all: true,
                ..base(
                    EventFacts::DateChangeRequested {
                        project: label,
                        milestone,
                        from,
                        to,
                        reason,
                    },
                    vec![Who::ClientHolders(Cap::DateChangeDecide)],
                    links::project_page(p),
                )
            })
        }
        EventKey::AdminAlert => {
            let text = |k: &str| {
                row.data
                    .get(k)
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string()
            };
            let facts = EventFacts::AdminAlert {
                title: text("title"),
                detail: text("detail"),
            };
            Some(Loaded {
                project: None,
                ..base(
                    facts,
                    vec![Who::StudioGlobal(Cap::AlertsReceive)],
                    "/admin/notifications".into(),
                )
            })
        }
        EventKey::Test => {
            let Some(user) = uuid_at(&row.data, &["user"]) else {
                return Ok(None);
            };
            Some(Loaded {
                project: None,
                exclude: vec![],
                ..base(
                    EventFacts::Test,
                    vec![Who::User(UserId(user))],
                    "/settings/notifications".into(),
                )
            })
        }
        // S2: the rest of the catalogue.
        _ => None,
    })
}
