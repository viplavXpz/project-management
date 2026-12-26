//! What an event says, to whom, and where it leads, loaded fresh at fan-out from what the
//! recipients already see (D2). Client-facing facts never come from audit `data` beyond ids.
//!
//! S1 loads the tracer events (`ReviewReady`, `FeedbackArrived`), the events its tests need
//! (`AssignedToYou` from `comment.assigned`, `PlanSent`, `DateChangeRequested`) and the
//! service's own (`AdminAlert`, `Test`). S2 adds the rest of the client and studio catalogue.
//! The scanners' events (`Reminder`, `DoubleBooked`, `Digest`) are S4's and the WhatsApp reply
//! is S3's (done): until their arms exist they announce nothing ([`load`] returns `None`).

use chrono::{DateTime, NaiveDate, Utc};
use domain::capability::Cap;
use domain::ids::{HistoryEntryId, MilestoneId, ProjectId, UserId};
use domain::notify::catalogue::EventKey;
use domain::notify::undo;
use domain::notify::wording::{
    EventFacts, ProjectLabel, QcEnd, RECORDABLE_KINDS, decision_phrase, group_decision_phrase,
    passed_on,
};
use domain::on_behalf::Channel as Via;
use domain::principal::Side;
use domain::review::ReviewState;
use serde_json::{Value, json};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::links;
use crate::outbox::OutboxRow;
use crate::recipients::{self, Who};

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
    /// A batched event's items: `{key, kind, id, item}`. `key` names the thing (`{kind}:{id}`), so
    /// the same task or comment twice in one batch counts once (C-12). One, but for a round that
    /// assigned itself: all the person got of it, said once.
    pub batch_items: Vec<Value>,
    /// People who hear it in the app only, whatever the event's channels: nothing to do for them.
    pub in_app_only: Vec<UserId>,
    /// S3, `WhatsAppReply` with no project contact: the in-app notice goes to `who`, and the
    /// one email goes to the studio inbox (`NOTIFY_REPLY_TO`), not to each person.
    pub inbox: bool,
}

/// The Lead who is a project's contact for the client (Plan 6's project contact), while they
/// may be one: the first recipient of a client's WhatsApp reply (the studio inbox when there is
/// none). `deliver` reads the same contact's email for the Reply-To (S1-R9).
pub async fn project_contact(
    conn: &mut PgConnection,
    project: ProjectId,
) -> Result<Option<UserId>, sqlx::Error> {
    Ok(db::notify_side::project_contact(conn, project)
        .await?
        .map(|(user, _)| user))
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
        "qc_request" => "qc_requests",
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

fn at<'a>(v: &'a Value, path: &[&str]) -> Option<&'a Value> {
    let mut cur = v;
    for p in path {
        cur = cur.get(*p)?;
    }
    Some(cur)
}

fn uuid_at(v: &Value, path: &[&str]) -> Option<Uuid> {
    at(v, path)?.as_str().and_then(|s| Uuid::parse_str(s).ok())
}

fn date_at(v: &Value, path: &[&str]) -> Option<NaiveDate> {
    at(v, path)?.as_str().and_then(|s| s.parse().ok())
}

fn str_at(v: &Value, path: &[&str]) -> Option<String> {
    at(v, path)?
        .as_str()
        .map(str::to_string)
        .filter(|s| !s.is_empty())
}

/// A history kind as the `'static` text `Who::ClientDeciders` carries; an unknown kind becomes
/// "" (no holders, so every active client member hears it).
fn static_kind(kind: &str) -> &'static str {
    RECORDABLE_KINDS
        .iter()
        .copied()
        .find(|k| *k == kind)
        .unwrap_or("")
}

/// A version's milestone and client number.
struct VersionInfo {
    milestone: MilestoneId,
    milestone_name: String,
    client_number: Option<i32>,
}

async fn version_info(
    conn: &mut PgConnection,
    version: Uuid,
) -> Result<Option<VersionInfo>, sqlx::Error> {
    let r: Option<(Uuid, String, Option<i32>)> = sqlx::query_as(
        "select m.id, m.name, v.client_number from app.versions v \
         join app.milestones m on m.id = v.milestone_id where v.id = $1",
    )
    .bind(version)
    .fetch_optional(conn)
    .await?;
    Ok(r.map(|(m, name, n)| VersionInfo {
        milestone: MilestoneId(m),
        milestone_name: name,
        client_number: n,
    }))
}

/// The people who can record client decisions. When the studio recorded a decision they hear
/// it as `RecordedByColleague`, so the audit-sourced studio event leaves them out: one notice
/// per recorded decision (F-R9).
async fn recorded_colleagues(
    conn: &mut PgConnection,
    row: &OutboxRow,
    project: Option<ProjectId>,
) -> Result<Vec<UserId>, sqlx::Error> {
    if row.on_behalf.is_none() || project.is_none() {
        return Ok(vec![]);
    }
    recipients::resolve(
        conn,
        row.studio,
        project,
        &[Who::StudioHolders(Cap::ClientDecisionRecord)],
        &[],
        row.at,
    )
    .await
}

/// The people on every milestone of `project` (`Who::MilestonePeople` each). A confirmed plan
/// starts their work, so they hear it whatever their role holds there (audit 23 Dec, round 6,
/// 6.5): since B16 an artist on a colleague's project no longer holds `plan.send`.
async fn every_milestones_people(
    conn: &mut PgConnection,
    project: ProjectId,
) -> Result<Vec<Who>, sqlx::Error> {
    let milestones: Vec<Uuid> = sqlx::query_scalar(
        "select id from app.milestones where project_id = $1 order by position, id",
    )
    .bind(project.as_uuid())
    .fetch_all(conn)
    .await?;
    Ok(milestones
        .into_iter()
        .map(|m| Who::MilestonePeople(MilestoneId(m)))
        .collect())
}

/// A recorded decision's agreement and its recorder's name.
struct Agreement {
    via: Via,
    agreed_on: NaiveDate,
    note: String,
    recorder: String,
}

async fn agreement(
    conn: &mut PgConnection,
    record: Uuid,
) -> Result<Option<Agreement>, sqlx::Error> {
    let r: Option<(String, NaiveDate, String, String)> = sqlx::query_as(
        "select r.via, r.agreed_on, r.note, u.display_name from app.on_behalf_records r \
         join app.users u on u.id = r.recorded_by where r.id = $1",
    )
    .bind(record)
    .fetch_optional(conn)
    .await?;
    Ok(r.and_then(|(via, agreed_on, note, recorder)| {
        Some(Agreement {
            via: Via::parse(&via)?,
            agreed_on,
            note,
            recorder,
        })
    }))
}

/// What an answer to a date request covers (0127).
enum Answered {
    /// One request, as it always was.
    One,
    /// The first step of an ask answered with one press: it speaks for all of them (name, before,
    /// asked), in plan order.
    All(Vec<(String, NaiveDate, NaiveDate)>),
    /// Another step of that ask: the first one has said it.
    SaidAlready,
}

/// One press answers every request of an ask, and each request writes its own row (RACE-1). The
/// rows of one press share a transaction, so they share `created_at`: the step first in the plan
/// speaks for them all. A request of the ask answered on its own has no such company and speaks
/// for itself.
async fn answered_together(
    conn: &mut PgConnection,
    row: &OutboxRow,
    request: Uuid,
) -> Result<Answered, sqlx::Error> {
    let mut all: Vec<(Uuid, String, NaiveDate, NaiveDate)> = sqlx::query_as(
        "select d.id, coalesce(m.name, d.milestone_name), d.from_date, d.to_date \
         from app.notify_outbox me \
         join app.date_change_requests mine on mine.id = $2 and mine.group_id is not null \
         join app.notify_outbox o on o.created_at = me.created_at and o.studio_id = me.studio_id \
              and o.source = me.source and o.action = me.action \
         join app.date_change_requests d on d.id = o.subject_id and d.group_id = mine.group_id \
         left join app.milestones m on m.id = d.milestone_id \
         where me.id = $1 and d.to_date is not null \
         order by m.position, d.id",
    )
    .bind(row.id)
    .bind(request)
    .fetch_all(conn)
    .await?;
    all.dedup_by_key(|s| s.0);
    Ok(match all.first() {
        Some((first, ..)) if *first != request => Answered::SaidAlready,
        Some(_) if all.len() > 1 => {
            Answered::All(all.into_iter().map(|(_, n, f, t)| (n, f, t)).collect())
        }
        _ => Answered::One,
    })
}

/// "Feedback was due Tue 2 Dec and arrived Thu 4 Dec, 2 days late." (studio side), with the
/// flag's note when it has one.
fn late_sentence(expected: NaiveDate, arrived: NaiveDate, note: &str) -> (i64, String) {
    use domain::notify::wording::day;
    let days = (arrived - expected).num_days();
    let mut s = format!(
        "Feedback was due {} and arrived {}, {} late.",
        day(expected),
        day(arrived),
        if days == 1 {
            "1 day".to_string()
        } else {
            format!("{days} days")
        }
    );
    if !note.trim().is_empty() {
        s.push_str(&format!(" Note: \"{}\"", note.trim()));
    }
    (days, s)
}

/// Picked up again with the plan as the client reads it unmoved: whether the client was ever sent a plan, and the feedback
/// days that moved all the same. `db::delays::resume` moves a feedback day that had not passed when
/// the pause began; the day said is the one every screen shows.
async fn kept_dates(
    conn: &mut PgConnection,
    project: ProjectId,
    days: i64,
    paused_on: NaiveDate,
) -> Result<(bool, Vec<(String, NaiveDate)>), sqlx::Error> {
    let has_plan: bool = sqlx::query_scalar(
        "select exists (select 1 from app.plan_snapshots where project_id = $1)",
    )
    .bind(project.as_uuid())
    .fetch_one(&mut *conn)
    .await?;
    if days < 1 {
        return Ok((has_plan, vec![]));
    }
    let feedback = db::review_state::for_project(conn, project, Side::Client)
        .await?
        .into_iter()
        .filter(|r| r.state == ReviewState::WithClient)
        .filter_map(|r| Some((r.milestone_name.clone(), r.due_shown()?)))
        .filter(|(_, due)| *due >= paused_on)
        .collect();
    Ok((has_plan, feedback))
}

/// "change #4 on Lighting".
fn change_on(number: Option<i32>, milestone: &str) -> String {
    match number {
        Some(n) => format!("change #{n} on {milestone}"),
        None => format!("a change on {milestone}"),
    }
}

/// The batch entry of one assigned comment.
fn comment_item(comment: Uuid, item: &str) -> Value {
    json!({
        "key": format!("comment:{comment}"),
        "kind": "comment",
        "id": comment,
        "item": item,
    })
}

/// The comments an outbox row names (`data.comments`).
pub(crate) fn comments_of(row: &OutboxRow) -> Vec<Uuid> {
    let named = row.data.get("comments").and_then(Value::as_array);
    named
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str().and_then(|s| Uuid::parse_str(s).ok()))
        .collect()
}

/// Who got comments of the round by themselves in the send `row` tells of: they hear "yours", once,
/// and not also that the round arrived.
async fn assigned_by_itself(
    conn: &mut PgConnection,
    row: &OutboxRow,
    round: Uuid,
) -> Result<Vec<UserId>, sqlx::Error> {
    let ids: Vec<Uuid> = sqlx::query_scalar(
        "select distinct (data ->> 'assignee')::uuid from app.notify_outbox \
         where studio_id = $1 and source = 'scan' and action = 'round_assigned' \
           and subject_id = $2 and data -> 'comments' ?| $3",
    )
    .bind(row.studio.as_uuid())
    .bind(round)
    .bind(
        comments_of(row)
            .iter()
            .map(Uuid::to_string)
            .collect::<Vec<_>>(),
    )
    .fetch_all(conn)
    .await?;
    Ok(ids.into_iter().map(UserId).collect())
}

/// Who has the comments `row` names, when every one has a holder: then nobody has to give them
/// out. Empty otherwise.
async fn all_with(conn: &mut PgConnection, row: &OutboxRow) -> Result<Vec<String>, sqlx::Error> {
    let comments = comments_of(row);
    let mut names: Vec<String> = sqlx::query_scalar(
        "select u.display_name from app.comment_assignments a          join app.users u on u.id = a.assignee_id where a.comment_id = any($1)          order by lower(u.display_name), u.id",
    )
    .bind(&comments)
    .fetch_all(conn)
    .await?;
    if names.len() < comments.len() {
        return Ok(vec![]);
    }
    names.dedup();
    Ok(names)
}

/// A QC request as its messages name it.
struct QcInfo {
    version: Uuid,
    /// "Film, Draft 2".
    draft: String,
    state: String,
    asked_by: (UserId, String),
    checker: (UserId, String),
    look_at: Option<String>,
    asked_at: DateTime<Utc>,
}

async fn qc_info(conn: &mut PgConnection, request: Uuid) -> Result<Option<QcInfo>, sqlx::Error> {
    type R = (
        Uuid,
        String,
        i32,
        String,
        Uuid,
        String,
        Uuid,
        String,
        Option<String>,
        DateTime<Utc>,
    );
    let r: Option<R> = sqlx::query_as(
        "select v.id, m.name, v.number, q.state, a.id, a.display_name, c.id, c.display_name, \
                q.look_at, q.asked_at \
         from app.qc_requests q join app.versions v on v.id = q.version_id \
         join app.milestones m on m.id = v.milestone_id \
         join app.users a on a.id = q.asked_by join app.users c on c.id = q.checker_id \
         where q.id = $1",
    )
    .bind(request)
    .fetch_optional(conn)
    .await?;
    Ok(r.map(
        |(version, milestone, number, state, a, a_name, c, c_name, look_at, asked_at)| QcInfo {
            version,
            draft: format!("{milestone}, Draft {number}"),
            state,
            asked_by: (UserId(a), a_name),
            checker: (UserId(c), c_name),
            look_at,
            asked_at,
        },
    ))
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
    // A recorded decision reaches the people who can record decisions as `RecordedByColleague`
    // alone, not twice (F-R9).
    if row.source == "audit"
        && matches!(
            event,
            EventKey::FeedbackArrived
                | EventKey::ClientApproved
                | EventKey::PlanConfirmed
                | EventKey::ExtraRoundRequested
                | EventKey::DateChangeAnswered
        )
    {
        exclude.extend(recorded_colleagues(conn, row, project).await?);
    }
    let base = |facts: EventFacts, who: Vec<Who>, target: String| Loaded {
        facts,
        project,
        who,
        else_client_all: false,
        exclude: exclude.clone(),
        target,
        dedupe_by_subject: false,
        batch_items: vec![],
        in_app_only: vec![],
        inbox: false,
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
            let v: Option<(String, Option<i32>)> = sqlx::query_as(
                "select m.name, v.client_number from app.versions v \
                 join app.milestones m on m.id = v.milestone_id \
                 where v.id = $1 and v.deleted_at is null and v.visibility = 'shared'",
            )
            .bind(version)
            .fetch_optional(&mut *conn)
            .await?;
            let Some((milestone, Some(number))) = v else {
                return Ok(None);
            };
            // The due day every screen and the reminders show (SPEC-3), when the client holds it.
            let due_on = db::review_state::for_project(conn, p, Side::Client)
                .await?
                .into_iter()
                .find(|r| {
                    r.state == ReviewState::WithClient
                        && r.current_version == Some(domain::ids::VersionId(version))
                })
                .and_then(|r| r.due_shown());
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
            // Comments that joined the round (owner answer 1): each addition is its own news.
            let added = row.action == "round.added";
            let sender_id: Option<Uuid> = row.actor.map(|a| a.as_uuid()).filter(|_| added);
            type R = (i32, bool, i32, Uuid, Uuid, String, Option<i32>, String);
            let r: Option<R> = sqlx::query_as(
                "select r.number, r.extra, r.comment_count, r.milestone_id, r.version_id, \
                        m.name, v.client_number, u.display_name \
                 from app.rounds r join app.milestones m on m.id = r.milestone_id \
                 join app.versions v on v.id = r.version_id \
                 join app.users u on u.id = coalesce($2, r.sent_by) where r.id = $1",
            )
            .bind(round)
            .bind(sender_id)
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
            // QA-8: an over-limit round also asks for an extra round; the people who decide
            // that hear it once, as the request (`ExtraRoundRequested`), not twice.
            let over_limit = extra && !added;
            let mut exclude = exclude.clone();
            if over_limit {
                exclude.extend(
                    recipients::resolve(
                        conn,
                        row.studio,
                        project,
                        &[Who::StudioHolders(Cap::ExtraRoundDecide)],
                        &[],
                        row.at,
                    )
                    .await?,
                );
            }
            // The team runs itself: whoever got the comments hears that; a Lead with nothing to
            // give out reads it in the app.
            exclude.extend(assigned_by_itself(conn, row, round).await?);
            let who = vec![
                Who::StudioHolders(Cap::CommentAssign),
                Who::MilestonePeople(MilestoneId(milestone_id)),
            ];
            let mut went_to = all_with(conn, row).await?;
            if !went_to.is_empty() {
                let told =
                    recipients::resolve(conn, row.studio, project, &who, &exclude, row.at).await?;
                if !recipients::see_names(conn, &told, p, row.at).await? {
                    let one = went_to.len() == 1;
                    went_to = vec![if one { "a colleague" } else { "colleagues" }.into()];
                }
            }
            let in_app_only = if !went_to.is_empty() {
                recipients::resolve(
                    conn,
                    row.studio,
                    project,
                    &[Who::StudioHolders(Cap::CommentAssign)],
                    &[],
                    row.at,
                )
                .await?
            } else {
                vec![]
            };
            let client_name = if recorded_by.is_some() {
                "the client".to_string()
            } else {
                sender
            };
            // D12 (owner, 23 Dec 2026): the comments added to an open round within 15 minutes
            // are one message and one notice per person (`fanout::batching`); each addition is
            // one item of it.
            let batch_items = if added {
                vec![json!({
                    "key": format!("round_added:{}", row.id),
                    "kind": "round_added",
                    "id": round,
                    "item": { "changes": changes, "by": client_name },
                })]
            } else {
                vec![]
            };
            Some(Loaded {
                dedupe_by_subject: !added,
                exclude,
                in_app_only,
                batch_items,
                ..base(
                    EventFacts::FeedbackArrived {
                        project: label,
                        milestone,
                        version: client_number.unwrap_or(0),
                        round: number,
                        changes,
                        client_name,
                        recorded_by,
                        over_limit,
                        added,
                        went_to,
                    },
                    who,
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
            let item = change_on(number, &milestone);
            Some(Loaded {
                batch_items: vec![comment_item(comment, &item)],
                ..base(
                    EventFacts::AssignedToYou {
                        project: label,
                        item,
                        span: None,
                        notes: vec![],
                    },
                    vec![Who::User(UserId(assignee))],
                    links::my_work_item(comment),
                )
            })
        }
        // Feedback that assigned itself (`app.auto_assign_round`): one message for all the person
        // got of the round.
        EventKey::AssignedToYou if row.action == "round_assigned" => {
            let (Some(label), Some(assignee)) = (label, uuid_at(&row.data, &["assignee"])) else {
                return Ok(None);
            };
            let mine: Vec<(Uuid, Option<i32>, String)> = sqlx::query_as(
                "select c.id, c.number, m.name from app.comments c \
                 join app.milestones m on m.id = c.milestone_id \
                 join app.comment_assignments a on a.comment_id = c.id and a.assignee_id = $2 \
                 where c.id = any($1) order by c.number, c.id",
            )
            .bind(comments_of(row))
            .bind(assignee)
            .fetch_all(&mut *conn)
            .await?;
            let Some((first, number, milestone)) = mine.first() else {
                return Ok(None);
            };
            let target = if mine.len() == 1 {
                links::my_work_item(*first)
            } else {
                "/my-work".into()
            };
            Some(Loaded {
                batch_items: mine
                    .iter()
                    .map(|(id, n, m)| comment_item(*id, &change_on(*n, m)))
                    .collect(),
                ..base(
                    EventFacts::AssignedToYou {
                        project: label,
                        item: change_on(*number, milestone),
                        span: None,
                        notes: vec![],
                    },
                    vec![Who::User(UserId(assignee))],
                    target,
                )
            })
        }
        // Comments passed on: one message for all that stand, with the reason.
        EventKey::AssignedToYou if row.action == "comments.handed_over" => {
            let (Some(label), Some(to), Some(by)) =
                (label, uuid_at(&row.data, &["after", "assignee"]), row.actor)
            else {
                return Ok(None);
            };
            let mine: Vec<(Uuid, Option<i32>, String)> = sqlx::query_as(
                "select c.id, c.number, m.name from app.comments c \
                 join app.milestones m on m.id = c.milestone_id \
                 join app.comment_assignments a on a.comment_id = c.id and a.assignee_id = $2 \
                 where c.id = any($1) order by c.number, c.id",
            )
            .bind(crate::outbox::standing_comments(conn, row).await?)
            .bind(to)
            .fetch_all(&mut *conn)
            .await?;
            let Some((first, number, milestone)) = mine.first() else {
                return Ok(None);
            };
            let names = match project {
                Some(p) => recipients::see_names(conn, &[UserId(to)], p, row.at).await?,
                None => false,
            };
            let by: String = if names {
                sqlx::query_scalar("select display_name from app.users where id = $1")
                    .bind(by.as_uuid())
                    .fetch_one(&mut *conn)
                    .await?
            } else {
                "Studio".into()
            };
            let note = passed_on(&by, str_at(&row.data, &["reason"]).as_deref());
            Some(Loaded {
                batch_items: mine
                    .iter()
                    .map(|(id, n, m)| {
                        let mut item = comment_item(*id, &change_on(*n, m));
                        // The audit entry's id: an erasure finds the reason by it.
                        item["hand_over"] = json!(row.source_id);
                        item["note"] = json!(note);
                        item
                    })
                    .collect(),
                ..base(
                    EventFacts::AssignedToYou {
                        project: label,
                        item: change_on(*number, milestone),
                        span: None,
                        notes: vec![note],
                    },
                    vec![Who::User(UserId(to))],
                    if mine.len() == 1 {
                        links::my_work_item(*first)
                    } else {
                        "/my-work".into()
                    },
                )
            })
        }
        // Work assigned or moved from the schedule or the Planning page: a whole milestone or a
        // task.
        EventKey::AssignedToYou | EventKey::DatesChanged
            if matches!(
                row.action.as_str(),
                "milestone.assigned" | "milestone.updated" | "task.updated" | "task.created"
            ) =>
        {
            let (Some(label), Some(subject)) = (label, row.subject_id) else {
                return Ok(None);
            };
            let task = matches!(row.action.as_str(), "task.updated" | "task.created");
            // The item: its name and dates now, and who it concerns.
            let (name, start, end, people): (String, NaiveDate, NaiveDate, Who) = if task {
                let t: Option<(String, NaiveDate, NaiveDate, Option<Uuid>)> = sqlx::query_as(
                    "select name, planned_start, planned_end, assignee_user_id \
                     from app.tasks where id = $1",
                )
                .bind(subject)
                .fetch_optional(&mut *conn)
                .await?;
                let Some((name, s, e, assignee)) = t else {
                    return Ok(None);
                };
                let start = date_at(&row.data, &["after", "start"]).unwrap_or(s);
                let end = date_at(&row.data, &["after", "end"]).unwrap_or(e);
                let Some(who) = uuid_at(&row.data, &["after", "assignee"]).or(assignee) else {
                    return Ok(None);
                };
                (name, start, end, Who::User(UserId(who)))
            } else {
                let m: Option<(String, NaiveDate, NaiveDate)> = sqlx::query_as(
                    "select name, planned_start, planned_end from app.milestones where id = $1",
                )
                .bind(subject)
                .fetch_optional(&mut *conn)
                .await?;
                let Some((name, s, e)) = m else {
                    return Ok(None);
                };
                let start = date_at(&row.data, &["after", "planned_start"]).unwrap_or(s);
                let end = date_at(&row.data, &["after", "planned_end"]).unwrap_or(e);
                let who = if row.action == "milestone.assigned" {
                    match uuid_at(&row.data, &["to"]) {
                        Some(u) => Who::User(UserId(u)),
                        None => return Ok(None),
                    }
                } else {
                    Who::MilestonePeople(MilestoneId(subject))
                };
                (name, start, end, who)
            };
            let kind = if task { "task" } else { "milestone" };
            let item = json!({
                "key": format!("{kind}:{subject}"),
                "kind": kind,
                "id": subject,
                "item": name,
                "span": [start, end],
            });
            let facts = if event == EventKey::AssignedToYou {
                EventFacts::AssignedToYou {
                    project: label,
                    item: name,
                    span: Some((start, end)),
                    notes: vec![],
                }
            } else {
                EventFacts::DatesChanged {
                    project: label,
                    name,
                    start,
                    end,
                    client_approval: str_at(&row.data, &["source"]).as_deref()
                        == Some("client_approval"),
                }
            };
            Some(Loaded {
                batch_items: vec![item],
                ..base(facts, vec![people], links::my_work_item(subject))
            })
        }
        // The previous assignee of a task or milestone, in the app only.
        EventKey::NoLongerYours => {
            let (Some(label), Some(subject)) = (label, row.subject_id) else {
                return Ok(None);
            };
            let task = row.action == "task.updated";
            let from = if task {
                uuid_at(&row.data, &["before", "assignee"])
            } else {
                uuid_at(&row.data, &["from"])
            };
            let Some(from) = from else {
                return Ok(None);
            };
            let table = if task { "tasks" } else { "milestones" };
            let name: Option<String> =
                sqlx::query_scalar(&format!("select name from app.{table} where id = $1"))
                    .bind(subject)
                    .fetch_optional(&mut *conn)
                    .await?;
            let Some(name) = name else {
                return Ok(None);
            };
            Some(base(
                EventFacts::NoLongerYours {
                    project: label,
                    item: name,
                },
                vec![Who::User(UserId(from))],
                "/my-work".into(),
            ))
        }
        // Comments passed on: one line for who gives out work, unless it was undone, or brought the
        // work back to who passed it on. The new holder hears by `AssignedToYou` of the same row.
        EventKey::HandedOver => {
            let (Some(p), Some(label)) = (project, label) else {
                return Ok(None);
            };
            let (Some(to), Some(by)) = (uuid_at(&row.data, &["after", "assignee"]), row.actor)
            else {
                return Ok(None);
            };
            if by == UserId(to) {
                return Ok(None);
            }
            let stand = crate::outbox::standing_comments(conn, row).await?;
            let Some(first) = stand.first().copied() else {
                return Ok(None);
            };
            let names: Option<(String, Uuid, String, String)> = sqlx::query_as(
                "select m.name, c.version_id, b.display_name, t.display_name \
                 from app.comments c join app.milestones m on m.id = c.milestone_id \
                 join app.users b on b.id = $2 join app.users t on t.id = $3 where c.id = $1",
            )
            .bind(first)
            .bind(by.as_uuid())
            .bind(to)
            .fetch_optional(&mut *conn)
            .await?;
            let Some((milestone, version, mut by, mut to_name)) = names else {
                return Ok(None);
            };
            let mut exclude = exclude.clone();
            exclude.push(UserId(to));
            // The old holder is told nothing, also when a Lead did it.
            let held = row
                .data
                .pointer("/before/assignees")
                .and_then(Value::as_array);
            exclude.extend(
                held.into_iter()
                    .flatten()
                    .filter_map(|v| v.as_str().and_then(|s| Uuid::parse_str(s).ok()))
                    .map(UserId),
            );
            let leads = [Who::StudioHolders(Cap::CommentAssign)];
            let told =
                recipients::resolve(conn, row.studio, project, &leads, &exclude, row.at).await?;
            if !recipients::see_names(conn, &told, p, row.at).await? {
                (by, to_name) = ("Studio".into(), "a colleague".into());
            }
            Some(Loaded {
                exclude,
                ..base(
                    EventFacts::HandedOver {
                        project: label,
                        milestone,
                        comments: u32::try_from(stand.len()).unwrap_or(u32::MAX),
                        by,
                        to: to_name,
                        reason: str_at(&row.data, &["reason"]),
                    },
                    leads.to_vec(),
                    links::version_page(p, version),
                )
            })
        }
        // For the people who hold `version.share`, when somebody who does not hold it shared.
        EventKey::ArtistShared => {
            let (Some(p), Some(label), Some(version), Some(by)) =
                (project, label, row.subject_id, row.actor)
            else {
                return Ok(None);
            };
            let leads = Who::StudioHolders(Cap::VersionShare);
            let holders =
                recipients::resolve(conn, row.studio, project, &[leads], &[], row.at).await?;
            if holders.contains(&by) {
                return Ok(None);
            }
            let names: Option<(String, i32, String, String)> = sqlx::query_as(
                "select m.name, v.client_number, c.name, u.display_name \
                 from app.versions v join app.milestones m on m.id = v.milestone_id \
                 join app.projects p on p.id = v.project_id \
                 join app.companies c on c.id = p.client_company_id \
                 join app.users u on u.id = $2 \
                 where v.id = $1 and v.visibility = 'shared' and v.client_number is not null",
            )
            .bind(version)
            .bind(by.as_uuid())
            .fetch_optional(&mut *conn)
            .await?;
            let Some((milestone, number, company, mut by)) = names else {
                return Ok(None);
            };
            let mut qc_by =
                db::share_queue::qc_passed_by(conn, domain::ids::VersionId(version)).await?;
            if !recipients::see_names(conn, &holders, p, row.at).await? {
                by = "Studio".into();
                qc_by = qc_by.map(|_| "a colleague".into());
            }
            Some(base(
                EventFacts::ArtistShared {
                    project: label,
                    milestone,
                    version: number,
                    company,
                    by,
                    qc_by,
                },
                vec![leads],
                links::version_page(p, version),
            ))
        }
        // Who pressed; when they can no longer be told, the people who hold `version.share`.
        EventKey::ShareFailed => {
            let (Some(p), Some(label), Some(version), Some(by)) = (
                project,
                label,
                row.subject_id,
                uuid_at(&row.data, &["asked_by"]),
            ) else {
                return Ok(None);
            };
            let names: Option<(String, i32, String, String)> = sqlx::query_as(
                "select m.name, v.number, c.name, u.display_name \
                 from app.versions v join app.milestones m on m.id = v.milestone_id \
                 join app.projects p on p.id = v.project_id \
                 join app.companies c on c.id = p.client_company_id \
                 join app.users u on u.id = $2 where v.id = $1",
            )
            .bind(version)
            .bind(by)
            .fetch_optional(&mut *conn)
            .await?;
            let Some((milestone, draft, company, mut name)) = names else {
                return Ok(None);
            };
            let sharer = Who::User(UserId(by));
            let reached =
                recipients::resolve(conn, row.studio, project, &[sharer], &[], row.at).await?;
            let told_lead = reached.is_empty();
            if told_lead {
                let leads = [Who::StudioHolders(Cap::VersionShare)];
                let told =
                    recipients::resolve(conn, row.studio, project, &leads, &[], row.at).await?;
                if !recipients::see_names(conn, &told, p, row.at).await? {
                    name = "Studio".into();
                }
            }
            Some(base(
                EventFacts::ShareFailed {
                    project: label,
                    milestone,
                    draft,
                    company,
                    code: str_at(&row.data, &["code"]).unwrap_or_default(),
                    by: told_lead.then_some(name),
                },
                vec![if told_lead {
                    Who::StudioHolders(Cap::VersionShare)
                } else {
                    sharer
                }],
                links::version_page(p, version),
            ))
        }
        // QC is between who asked and the checker; nobody else is told, and never a client.
        EventKey::QcRequested | EventKey::QcAnswered | EventKey::QcEnded => {
            let (Some(p), Some(label), Some(request)) = (project, label, row.subject_id) else {
                return Ok(None);
            };
            let Some(mut q) = qc_info(conn, request).await? else {
                return Ok(None);
            };
            for (reads, other) in [
                (q.checker.0, &mut q.asked_by.1),
                (q.asked_by.0, &mut q.checker.1),
            ] {
                if !recipients::see_names(conn, &[reads], p, row.at).await? {
                    *other = "Studio".into();
                }
            }
            let page = links::version_page(p, q.version);
            match event {
                // Taken back, or the files changed, within the 30 seconds: nothing was asked.
                EventKey::QcRequested if q.state == "asked" => Some(base(
                    EventFacts::QcRequested {
                        project: label,
                        draft: q.draft,
                        asked_by: q.asked_by.1,
                        look_at: q.look_at,
                    },
                    vec![Who::User(q.checker.0)],
                    page,
                )),
                EventKey::QcAnswered => Some(base(
                    EventFacts::QcAnswered {
                        project: label,
                        draft: q.draft,
                        checker: q.checker.1,
                        passed: str_at(&row.data, &["after", "state"]).as_deref() == Some("passed"),
                    },
                    vec![Who::User(q.asked_by.0)],
                    page,
                )),
                EventKey::QcEnded
                    if str_at(&row.data, &["reason"]).as_deref() == Some("checker_left") =>
                {
                    Some(Loaded {
                        // Also when who asked is the one who took the checker off the project.
                        exclude: vec![],
                        ..base(
                            EventFacts::QcEnded {
                                project: label,
                                draft: q.draft,
                                why: QcEnd::CheckerLeft {
                                    checker: q.checker.1,
                                },
                            },
                            vec![Who::User(q.asked_by.0)],
                            page,
                        )
                    })
                }
                // "Needs work" was answered, and the files are being worked on: no news.
                EventKey::QcEnded
                    if str_at(&row.data, &["before", "state"]).as_deref() == Some("needs_work") =>
                {
                    None
                }
                // The files changed, the version went out, or a person took the request back.
                EventKey::QcEnded => {
                    let passed =
                        str_at(&row.data, &["before", "state"]).as_deref() == Some("passed");
                    // Ended before the checker was told of it.
                    if !passed && row.at - q.asked_at < chrono::Duration::seconds(undo::HOLD_SECS) {
                        return Ok(None);
                    }
                    let why = match str_at(&row.data, &["reason"]).as_deref() {
                        Some("files_changed") if passed => QcEnd::ChangedAfterPass,
                        Some("files_changed") => QcEnd::Changed,
                        _ => QcEnd::Gone,
                    };
                    Some(Loaded {
                        // A guest's access ended with the request: the notice is theirs, not the
                        // project's. After a pass it is for who is still there.
                        project: project.filter(|_| passed),
                        ..base(
                            EventFacts::QcEnded {
                                project: label,
                                draft: q.draft,
                                why,
                            },
                            vec![Who::User(q.checker.0)],
                            "/my-work".into(),
                        )
                    })
                }
                _ => None,
            }
        }
        // The project's contact Lead; without one, the studio people who can change and send the
        // plan.
        EventKey::PlanQuestion => {
            let (Some(p), Some(label), Some(question)) = (project, label, row.subject_id) else {
                return Ok(None);
            };
            let q: Option<(String, String)> = sqlx::query_as(
                "select q.body, u.display_name from app.plan_questions q \
                 join app.users u on u.id = q.asked_by \
                 where q.id = $1 and app.plan_question_open(q)",
            )
            .bind(question)
            .fetch_optional(&mut *conn)
            .await?;
            let Some((text, client_name)) = q else {
                return Ok(None);
            };
            let who = match project_contact(conn, p).await? {
                Some(contact) => Who::User(contact),
                None => Who::StudioHolders(Cap::PlanSend),
            };
            Some(base(
                EventFacts::PlanQuestion {
                    project: label,
                    client_name,
                    text,
                },
                vec![who],
                links::plan_section(p),
            ))
        }
        EventKey::AccessEnding => {
            let (Some(user), Some(ends_on)) = (row.subject_id, date_at(&row.data, &["ends_on"]))
            else {
                return Ok(None);
            };
            Some(Loaded {
                project: None,
                ..base(
                    EventFacts::AccessEnding { ends_on },
                    vec![Who::User(UserId(user))],
                    "/my-work".into(),
                )
            })
        }
        EventKey::PlanSent => {
            let (Some(p), Some(label)) = (project, label) else {
                return Ok(None);
            };
            let version = row.data.get("version").and_then(Value::as_i64).unwrap_or(1);
            // The reminders' due day (owner answer Q1): two working days after sending.
            let calendar = crate::waiting::studio_calendar(conn, row.studio).await?;
            let plan_due = domain::needs_you::client_due_on(
                domain::needs_you::NeedKind::ConfirmPlan,
                domain::planning::today_ist(row.at),
                None,
                &calendar.cal(),
            );
            Some(Loaded {
                else_client_all: true,
                ..base(
                    EventFacts::PlanSent {
                        project: label,
                        updated: version > 1,
                        due_on: Some(plan_due),
                        dates: db::plans::client_dates(conn, p).await?,
                    },
                    vec![Who::ClientHolders(Cap::PlanConfirm)],
                    links::plan_section(p),
                )
            })
        }
        EventKey::DateChangeRequested => {
            let (Some(p), Some(label), Some(request)) = (project, label, row.subject_id) else {
                return Ok(None);
            };
            type R = (
                String,
                chrono::NaiveDate,
                chrono::NaiveDate,
                String,
                chrono::DateTime<chrono::Utc>,
            );
            let r: Option<R> = sqlx::query_as(
                "select m.name, d.from_date, d.to_date, d.reason, d.requested_at from app.date_change_requests d \
                 join app.milestones m on m.id = d.milestone_id \
                 where d.id = $1 and d.status = 'pending'",
            )
            .bind(request)
            .fetch_optional(&mut *conn)
            .await?;
            // Decided in the same transaction (recorded on the client's behalf): the client
            // hears about the recorded decision instead (D11).
            let Some((milestone, from, to, reason, asked)) = r else {
                return Ok(None);
            };
            // 0127: one ask moves several agreed dates. The first step's request speaks for
            // the whole ask; the others say nothing of their own.
            let group: Option<Uuid> =
                sqlx::query_scalar("select group_id from app.date_change_requests where id = $1")
                    .bind(request)
                    .fetch_one(&mut *conn)
                    .await?;
            let mut more: Vec<(String, chrono::NaiveDate, chrono::NaiveDate)> = Vec::new();
            if let Some(group) = group {
                let all: Vec<(Uuid, String, chrono::NaiveDate, chrono::NaiveDate)> =
                    sqlx::query_as(
                        "select d.id, m.name, d.from_date, d.to_date \
                         from app.date_change_requests d \
                         join app.milestones m on m.id = d.milestone_id \
                         where d.group_id = $1 and d.status = 'pending' and d.to_date is not null \
                         order by m.position",
                    )
                    .bind(group)
                    .fetch_all(&mut *conn)
                    .await?;
                if all.first().is_some_and(|(id, ..)| *id != request) {
                    return Ok(None);
                }
                more = all
                    .into_iter()
                    .skip(1)
                    .map(|(_, name, from, to)| (name, from, to))
                    .collect();
            }
            let calendar = crate::waiting::studio_calendar(conn, row.studio).await?;
            let due_on = domain::needs_you::client_due_on(
                domain::needs_you::NeedKind::DecideDateChange,
                domain::planning::today_ist(asked),
                None,
                &calendar.cal(),
            );
            Some(Loaded {
                else_client_all: true,
                ..base(
                    EventFacts::DateChangeRequested {
                        project: label,
                        milestone,
                        from,
                        to,
                        reason,
                        due_on: Some(due_on),
                        more,
                    },
                    vec![Who::ClientHolders(Cap::DateChangeDecide)],
                    links::date_change_section(p, request),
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
                    links::ADMIN_ALERT_PAGE.into(),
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
        EventKey::ExtraRoundDecided => {
            let (Some(p), Some(label)) = (project, label) else {
                return Ok(None);
            };
            let Some(milestone) = str_at(&row.data, &["milestone_name"]) else {
                return Ok(None);
            };
            // The review page of the round's version, else the project.
            let version: Option<Uuid> = match row.subject_id {
                Some(request) => {
                    sqlx::query_scalar(
                        "select r.version_id from app.approval_requests q \
                         join app.rounds r on r.id = q.round_id where q.id = $1",
                    )
                    .bind(request)
                    .fetch_optional(&mut *conn)
                    .await?
                }
                None => None,
            };
            Some(Loaded {
                else_client_all: true,
                ..base(
                    EventFacts::ExtraRoundDecided {
                        project: label,
                        milestone,
                        approved: str_at(&row.data, &["decision"]).as_deref() == Some("approved"),
                        reason: str_at(&row.data, &["reason"]),
                    },
                    vec![Who::ClientSenders],
                    version.map_or_else(|| links::project_page(p), |v| links::version_page(p, v)),
                )
            })
        }
        EventKey::RoundNotCounted => {
            let (Some(p), Some(label), Some(round)) = (project, label, row.subject_id) else {
                return Ok(None);
            };
            type R = (i32, Uuid, i32, Option<String>, bool, Option<String>);
            let r: Option<R> = sqlx::query_as(
                // 0125: on each review step, the step's own count goes with the step's limit, as
                // in `ExtraRoundRequested`.
                "select case when pr.round_mode = 'milestone' then \
                            (select count(*)::int from app.rounds r2 \
                             where r2.milestone_id = r.milestone_id and r2.number <= r.number) \
                        else r.number end, \
                        r.version_id, pr.round_limit, r.not_counted_reason, \
                        exists (select 1 from app.approval_requests q \
                                where q.round_id = r.id and q.status = 'declined'), \
                        case when pr.round_mode = 'milestone' then m.name end \
                 from app.rounds r join app.projects pr on pr.id = r.project_id \
                 join app.milestones m on m.id = r.milestone_id where r.id = $1",
            )
            .bind(round)
            .fetch_optional(&mut *conn)
            .await?;
            let Some((number, version, limit, reason, declined, step)) = r else {
                return Ok(None);
            };
            Some(Loaded {
                else_client_all: true,
                ..base(
                    EventFacts::RoundNotCounted {
                        project: label,
                        round: number,
                        limit,
                        step,
                        // The client's round history shows a reason only for a declined extra
                        // round; any other reason is the studio's own.
                        reason: reason.filter(|_| declined),
                    },
                    vec![Who::ClientSenders],
                    links::version_page(p, version),
                )
            })
        }
        EventKey::ClientReady => {
            let (Some(p), Some(label), Some(version), Some(actor)) =
                (project, label, row.subject_id, row.actor)
            else {
                return Ok(None);
            };
            let r: Option<(String, Option<i32>, String)> = sqlx::query_as(
                "select m.name, v.client_number, u.display_name from app.versions v \
                 join app.milestones m on m.id = v.milestone_id \
                 join app.users u on u.id = $2 \
                 where v.id = $1 and v.deleted_at is null and v.visibility = 'shared'",
            )
            .bind(version)
            .bind(actor.as_uuid())
            .fetch_optional(&mut *conn)
            .await?;
            let Some((milestone, Some(number), who)) = r else {
                return Ok(None);
            };
            Some(base(
                EventFacts::ClientReady {
                    project: label,
                    milestone,
                    version: number,
                    who,
                },
                // The client leads (`app.client_leads` names the same people to the sender).
                vec![
                    Who::ClientHolders(Cap::FeedbackSend),
                    Who::ClientHolders(Cap::VersionApprove),
                ],
                links::version_page(p, version),
            ))
        }
        EventKey::ReviewReopened => {
            let (Some(p), Some(label), Some(milestone)) = (project, label, row.subject_id) else {
                return Ok(None);
            };
            let name = str_at(&row.data, &["milestone_name"]).unwrap_or_default();
            let version: Option<Uuid> = sqlx::query_scalar(
                "select id from app.versions where milestone_id = $1 and visibility = 'shared' \
                 and deleted_at is null order by created_at desc, id desc limit 1",
            )
            .bind(milestone)
            .fetch_optional(&mut *conn)
            .await?;
            Some(Loaded {
                else_client_all: true,
                ..base(
                    EventFacts::ReviewReopened {
                        project: label,
                        milestone: name,
                    },
                    vec![Who::ClientSenders],
                    version.map_or_else(|| links::project_page(p), |v| links::version_page(p, v)),
                )
            })
        }
        EventKey::FinalsReleased | EventKey::FinalsWithdrawn => {
            let (Some(p), Some(label)) = (project, label) else {
                return Ok(None);
            };
            // A final without a file label is "Final files (set {number})", as the client sees it
            // (UX review 11.5).
            let Some(text) = str_at(&row.data, &["label"]).or_else(|| {
                at(&row.data, &["client_number"])
                    .and_then(Value::as_i64)
                    .map(|n| format!("Final files (set {n})"))
            }) else {
                return Ok(None);
            };
            let who = vec![Who::ClientHolders(Cap::FinalDownload)];
            Some(if event == EventKey::FinalsReleased {
                base(
                    EventFacts::FinalsReleased {
                        project: label,
                        label: text,
                    },
                    who,
                    links::delivery_page(p),
                )
            } else {
                base(
                    EventFacts::FinalsWithdrawn {
                        project: label,
                        label: text,
                        reason: str_at(&row.data, &["reason"]).unwrap_or_default(),
                    },
                    who,
                    links::finals_withdrawn_section(p),
                )
            })
        }
        EventKey::RecordedForYou | EventKey::RecordedByColleague => {
            let (Some(p), Some(label), Some(record)) = (project, label, row.on_behalf) else {
                return Ok(None);
            };
            let Some(entry) = row
                .source_id
                .as_deref()
                .and_then(|s| Uuid::parse_str(s).ok())
                .map(HistoryEntryId)
            else {
                return Ok(None);
            };
            let Some(a) = agreement(conn, record).await? else {
                return Ok(None);
            };
            let to_client = event == EventKey::RecordedForYou;
            // 0127: one answer to several dates is one message.
            let together = match (row.action.as_str(), row.subject_id) {
                ("date_change_approved" | "date_change_declined", Some(request)) => {
                    answered_together(conn, row, request).await?
                }
                _ => Answered::One,
            };
            let decision = match together {
                Answered::SaidAlready => return Ok(None),
                Answered::All(steps) => Some(group_decision_phrase(
                    row.action == "date_change_approved",
                    &label.name,
                    &steps,
                )),
                Answered::One => decision_phrase(&row.action, &label.name, &row.data, to_client),
            };
            let Some(decision) = decision else {
                return Ok(None);
            };
            let target = links::history_entry(p, entry);
            Some(if to_client {
                base(
                    EventFacts::RecordedForYou {
                        project: label,
                        entry,
                        kind: row.action.clone(),
                        decision,
                        via: a.via,
                        agreed_on: a.agreed_on,
                        note: a.note,
                    },
                    vec![Who::ClientDeciders(static_kind(&row.action))],
                    target,
                )
            } else {
                base(
                    EventFacts::RecordedByColleague {
                        project: label,
                        entry,
                        recorder: a.recorder,
                        decision,
                        via: a.via,
                        agreed_on: a.agreed_on,
                        note: a.note,
                    },
                    vec![Who::StudioHolders(Cap::ClientDecisionRecord)],
                    target,
                )
            })
        }
        EventKey::StudioNote => {
            let (Some(p), Some(label)) = (project, label) else {
                return Ok(None);
            };
            // The note the audit row names (Plan 6 contract); without an id, the project's
            // current note.
            let named = uuid_at(&row.data, &["note_id"]);
            let found: Option<(Uuid, String)> = sqlx::query_as(
                "select id, body from app.studio_notes where project_id = $1 \
                   and ($2::uuid is null or id = $2) \
                 order by posted_at desc, id desc limit 1",
            )
            .bind(p.as_uuid())
            .bind(named)
            .fetch_optional(&mut *conn)
            .await?;
            let Some((note_id, note)) = found.filter(|(_, b)| !b.trim().is_empty()) else {
                return Ok(None);
            };
            Some(base(
                EventFacts::StudioNote {
                    project: label,
                    note_id,
                    note,
                },
                vec![Who::ClientAll],
                links::project_page(p),
            ))
        }
        EventKey::ClientApproved => {
            let (Some(p), Some(label), Some(version)) = (project, label, row.subject_id) else {
                return Ok(None);
            };
            let Some(v) = version_info(conn, version).await? else {
                return Ok(None);
            };
            let items = if row.action == "items.approved" {
                let k = row
                    .data
                    .get("items")
                    .and_then(Value::as_array)
                    .map_or(0, Vec::len);
                let total: i64 = sqlx::query_scalar(
                    "select count(*) from app.version_items where version_id = $1",
                )
                .bind(version)
                .fetch_one(&mut *conn)
                .await?;
                Some((
                    u32::try_from(k).unwrap_or(u32::MAX),
                    u32::try_from(total).unwrap_or(u32::MAX),
                ))
            } else {
                None
            };
            Some(base(
                EventFacts::ClientApproved {
                    project: label,
                    milestone: v.milestone_name,
                    version: v.client_number.unwrap_or(0),
                    items,
                    recorded_by: recorded.as_ref().map(|(_, n)| n.clone()),
                },
                vec![
                    Who::StudioHolders(Cap::CommentAssign),
                    Who::MilestonePeople(v.milestone),
                ],
                links::version_page(p, version),
            ))
        }
        EventKey::ExtraRoundRequested => {
            let (Some(p), Some(label), Some(request)) = (project, label, row.subject_id) else {
                return Ok(None);
            };
            let r: Option<(String, i32, i32, Uuid)> = sqlx::query_as(
                // 0125: on each review step, "round 3 of 2" would read wrong: the step's own
                // ordinal goes with the step's limit.
                "select m.name, \
                        case when pr.round_mode = 'milestone' then \
                            (select count(*)::int from app.rounds r2 \
                             where r2.milestone_id = r.milestone_id and r2.number <= r.number) \
                        else r.number end, \
                        pr.round_limit, r.version_id \
                 from app.approval_requests q join app.rounds r on r.id = q.round_id \
                 join app.milestones m on m.id = r.milestone_id \
                 join app.projects pr on pr.id = r.project_id where q.id = $1",
            )
            .bind(request)
            .fetch_optional(&mut *conn)
            .await?;
            let Some((milestone, round, limit, version)) = r else {
                return Ok(None);
            };
            Some(base(
                EventFacts::ExtraRoundRequested {
                    project: label,
                    milestone,
                    round,
                    limit,
                },
                vec![Who::StudioHolders(Cap::ExtraRoundDecide)],
                links::version_page(p, version),
            ))
        }
        EventKey::PlanConfirmed => {
            let (Some(p), Some(label)) = (project, label) else {
                return Ok(None);
            };
            let client_name: Option<String> = match (row.actor, &recorded) {
                (Some(actor), None) => {
                    sqlx::query_scalar("select display_name from app.users where id = $1")
                        .bind(actor.as_uuid())
                        .fetch_optional(&mut *conn)
                        .await?
                }
                _ => None,
            };
            // The Lead who sent it, and the people whose work it starts (round 6, 6.5).
            let mut who = vec![Who::StudioHolders(Cap::PlanSend)];
            who.extend(every_milestones_people(conn, p).await?);
            Some(base(
                EventFacts::PlanConfirmed {
                    project: label,
                    client_name: client_name.unwrap_or_else(|| "the client".into()),
                    confirmed_on: domain::planning::today_ist(row.at),
                    recorded_by: recorded.as_ref().map(|(_, n)| n.clone()),
                },
                who,
                links::project_page(p),
            ))
        }
        EventKey::DateChangeAnswered => {
            let (Some(p), Some(label), Some(request)) = (project, label, row.subject_id) else {
                return Ok(None);
            };
            // (milestone name, new date, requester, decision note, milestone).
            type RequestRow = (String, NaiveDate, Uuid, Option<String>, Option<Uuid>);
            let r: Option<RequestRow> = sqlx::query_as(
                "select milestone_name, to_date, requested_by, decision_note, milestone_id \
                     from app.date_change_requests where id = $1",
            )
            .bind(request)
            .fetch_optional(&mut *conn)
            .await?;
            let Some((milestone, to, requester, note, milestone_id)) = r else {
                return Ok(None);
            };
            let steps = match answered_together(conn, row, request).await? {
                Answered::SaidAlready => return Ok(None),
                Answered::All(steps) => steps,
                Answered::One => vec![],
            };
            Some(base(
                EventFacts::DateChangeAnswered {
                    project: label,
                    milestone,
                    to: date_at(&row.data, &["to"]).unwrap_or(to),
                    approved: row.action == "date_change.approved",
                    note,
                    steps,
                },
                // The people on the step hear the client's answer about its date (round 6, 6.5):
                // since B19 asking is the Lead's, so they no longer hold `date_change.request`.
                [
                    Who::User(UserId(requester)),
                    Who::StudioHolders(Cap::DateChangeRequest),
                ]
                .into_iter()
                .chain(milestone_id.map(|m| Who::MilestonePeople(MilestoneId(m))))
                .collect(),
                links::project_page(p),
            ))
        }
        EventKey::ClientLate => {
            let (Some(p), Some(label)) = (project, label) else {
                return Ok(None);
            };
            let (Some(expected), Some(arrived)) = (
                date_at(&row.data, &["expected_on"]),
                date_at(&row.data, &["arrived_on"]),
            ) else {
                return Ok(None);
            };
            // The flag's own note (studio side): the newest flag with those dates.
            let note: Option<String> = sqlx::query_scalar(
                "select note from app.client_delay_flags where project_id = $1 \
                   and expected_on = $2 and arrived_on = $3 order by created_at desc limit 1",
            )
            .bind(p.as_uuid())
            .bind(expected)
            .bind(arrived)
            .fetch_optional(&mut *conn)
            .await?;
            let (days, evidence) = late_sentence(expected, arrived, &note.unwrap_or_default());
            Some(base(
                EventFacts::ClientLate {
                    project: label,
                    days,
                    evidence,
                },
                // The people who can see delay flags (the app gates them by `delay_flag.view`),
                // so the evidence goes to those who can read it (SPEC-10).
                vec![Who::StudioHolders(Cap::DelayFlagView)],
                links::project_page(p),
            ))
        }
        // 0128: the client's delay rows. Their facts ride in the history row (client-safe).
        EventKey::DatesMoved | EventKey::ProjectPaused | EventKey::ProjectResumed => {
            let (Some(p), Some(label)) = (project, label) else {
                return Ok(None);
            };
            let d = &row.data;
            let moves: Vec<(String, chrono::NaiveDate, chrono::NaiveDate)> = d
                .get("moves")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(|m| {
                            Some((
                                str_at(m, &["milestone_name"])?,
                                date_at(m, &["from"])?,
                                date_at(m, &["to"])?,
                            ))
                        })
                        .collect()
                })
                .unwrap_or_default();
            let days = at(d, &["days"]).and_then(Value::as_i64).unwrap_or(0);
            let (Some(due_on), Some(paused_on)) = (
                date_at(d, &["due_on"]).or(date_at(d, &["paused_on"])),
                date_at(d, &["paused_on"]).or(date_at(d, &["due_on"])),
            ) else {
                return Ok(None);
            };
            let facts = match event {
                EventKey::DatesMoved => EventFacts::DatesMoved {
                    project: label,
                    milestone: str_at(d, &["milestone_name"]).unwrap_or_default(),
                    due_on,
                    arrived_on: date_at(d, &["arrived_on"]),
                    studio: str_at(d, &["cause"]).as_deref() == Some("studio_late"),
                    days,
                    moves,
                },
                EventKey::ProjectPaused => EventFacts::ProjectPaused {
                    project: label,
                    paused_on,
                    reason: str_at(d, &["reason"]),
                },
                _ => {
                    let (has_plan, feedback) = if moves.is_empty() {
                        kept_dates(conn, p, days, paused_on).await?
                    } else {
                        (true, vec![])
                    };
                    EventFacts::ProjectResumed {
                        project: label,
                        days,
                        moves,
                        has_plan,
                        feedback,
                    }
                }
            };
            Some(Loaded {
                else_client_all: true,
                ..base(facts, vec![Who::ClientAll], links::project_page(p))
            })
        }
        EventKey::LateWarning => crate::late::load(row, project, label),
        // The scanners' events (S4): their facts ride in the outbox row's data.
        EventKey::Reminder => {
            let cal = crate::waiting::studio_calendar(conn, row.studio).await?;
            crate::reminders::load(row, project, label, &cal)
        }
        EventKey::DoubleBooked => crate::clashes::load(row),
        EventKey::Digest => crate::digest::load(row),
        // The WhatsApp reply (S3) brings its own facts.
        EventKey::WhatsAppReply => {
            let text = str_at(&row.data, &["text"]).unwrap_or_default();
            let from = str_at(&row.data, &["from"]).unwrap_or_default();
            let known: Vec<Uuid> = row
                .data
                .get("users")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(|u| u.as_str().and_then(|s| Uuid::parse_str(s).ok()))
                        .collect()
                })
                .unwrap_or_default();
            let names: Vec<String> = sqlx::query_scalar(
                "select display_name from app.users where id = any($1) and side = 'client'                  order by display_name",
            )
            .bind(&known)
            .fetch_all(&mut *conn)
            .await?;
            let projects: Vec<(Uuid, String)> = sqlx::query_as(
                "select distinct p.id, p.name from app.project_members m                  join app.projects p on p.id = m.project_id                  join app.users u on u.id = m.user_id                  where m.user_id = any($1) and m.status = 'active' and u.side = 'client'                  order by p.name, p.id",
            )
            .bind(&known)
            .fetch_all(&mut *conn)
            .await?;
            // The project's contact Lead hears it; with no contact on any of the projects (and
            // for an unknown number), Leads and Admins (`notify.digest`: `client_decision.record`
            // is project-scoped, so it cannot name a studio-wide audience) get the notice and
            // the studio inbox the email.
            let mut contacts: Vec<UserId> = vec![];
            let mut without_contact = false;
            for (id, _) in &projects {
                match project_contact(conn, ProjectId(*id)).await? {
                    Some(c) if !contacts.contains(&c) => contacts.push(c),
                    Some(_) => {}
                    None => without_contact = true,
                }
            }
            let single = match projects.as_slice() {
                [(id, _)] => Some(ProjectId(*id)),
                _ => None,
            };
            let inbox = contacts.is_empty();
            // A reply about several projects: when some of them have no contact Lead, the
            // people who run the studio hear it too, so no project's reply goes unread
            // (SPEC-12).
            let some_without = !inbox && without_contact;
            let who = if inbox {
                vec![Who::StudioGlobal(Cap::NotifyDigest)]
            } else {
                let mut who: Vec<Who> = contacts.into_iter().map(Who::User).collect();
                if some_without {
                    who.push(Who::StudioGlobal(Cap::NotifyDigest));
                }
                who
            };
            Some(Loaded {
                project: single,
                inbox,
                ..base(
                    EventFacts::WhatsAppReply {
                        client_name: if names.is_empty() {
                            format!("an unknown number ({from})")
                        } else {
                            names.join(" / ")
                        },
                        projects: projects.into_iter().map(|(_, n)| n).collect(),
                        text,
                    },
                    who,
                    single.map_or_else(|| "/projects".to_string(), links::project_page),
                )
            })
        }
        _ => None,
    })
}
