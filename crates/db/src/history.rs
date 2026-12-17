//! The client-safe project history (Plan 3B D10): append-only rows written in the same
//! transaction as the event they describe (a plan confirmed, a date change decided, finals
//! released or withdrawn). Clients read their projects' rows; studio users read them too.
//! Nobody updates or deletes them (migration 0021).
//!
//! `facts` holds only client-safe values. For a client actor, [`append`] adds `actor_name` as
//! it is at the time, so the history keeps the name even if the person later leaves.
//! [`list`] returns every column the caller's row-level view allows; the API strips per
//! audience (a client never gets `actor`, `on_behalf.recorded_by` or ids of studio people).

use chrono::{DateTime, NaiveDate, Utc};
use domain::ids::{HistoryEntryId, OnBehalfId, ProjectId, UserId};
use domain::planning::today_ist;
use domain::principal::Side;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::{PgConnection, Row};
use uuid::Uuid;

use crate::on_behalf::{OnBehalfRow, from_raw};

/// What happened. The review kinds (Plan 4 D41, migration 0022) have these subjects:
/// `FeedbackSent`, `ItemsApproved`, `ExtraRoundRequested` the round; `VersionApproved` the
/// version; `ExtraRoundDecided` the request; `ReviewReopened` the milestone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HistoryKind {
    PlanConfirmed,
    DateChangeApproved,
    DateChangeDeclined,
    FinalsReleased,
    FinalsWithdrawn,
    FeedbackSent,
    ItemsApproved,
    VersionApproved,
    ExtraRoundRequested,
    ExtraRoundDecided,
    ReviewReopened,
    /// Fix round A (C-2, P-2): an answer of "looks good" checks only (no comments, no
    /// approvals), the client's own or recorded; the subject is the version.
    ChangesChecked,
    /// 0128: the studio moved the open dates after a late answer (the subject is the
    /// `date_shifts` row). The studio's, never recorded.
    DatesShifted,
    /// 0128: the project went on hold (the subject is the `project_pauses` row).
    ProjectPaused,
    /// 0128: it was picked up again (the same row), with the dates it moved.
    ProjectResumed,
}

impl HistoryKind {
    /// The text stored in the database and used in the API.
    pub fn as_str(self) -> &'static str {
        match self {
            HistoryKind::PlanConfirmed => "plan_confirmed",
            HistoryKind::DateChangeApproved => "date_change_approved",
            HistoryKind::DateChangeDeclined => "date_change_declined",
            HistoryKind::FinalsReleased => "finals_released",
            HistoryKind::FinalsWithdrawn => "finals_withdrawn",
            HistoryKind::FeedbackSent => "feedback_sent",
            HistoryKind::ItemsApproved => "items_approved",
            HistoryKind::VersionApproved => "version_approved",
            HistoryKind::ExtraRoundRequested => "extra_round_requested",
            HistoryKind::ExtraRoundDecided => "extra_round_decided",
            HistoryKind::ReviewReopened => "review_reopened",
            HistoryKind::ChangesChecked => "changes_checked",
            HistoryKind::DatesShifted => "dates_shifted",
            HistoryKind::ProjectPaused => "project_paused",
            HistoryKind::ProjectResumed => "project_resumed",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "plan_confirmed" => Some(HistoryKind::PlanConfirmed),
            "date_change_approved" => Some(HistoryKind::DateChangeApproved),
            "date_change_declined" => Some(HistoryKind::DateChangeDeclined),
            "finals_released" => Some(HistoryKind::FinalsReleased),
            "finals_withdrawn" => Some(HistoryKind::FinalsWithdrawn),
            "feedback_sent" => Some(HistoryKind::FeedbackSent),
            "items_approved" => Some(HistoryKind::ItemsApproved),
            "version_approved" => Some(HistoryKind::VersionApproved),
            "extra_round_requested" => Some(HistoryKind::ExtraRoundRequested),
            "extra_round_decided" => Some(HistoryKind::ExtraRoundDecided),
            "review_reopened" => Some(HistoryKind::ReviewReopened),
            "changes_checked" => Some(HistoryKind::ChangesChecked),
            "dates_shifted" => Some(HistoryKind::DatesShifted),
            "project_paused" => Some(HistoryKind::ProjectPaused),
            "project_resumed" => Some(HistoryKind::ProjectResumed),
            _ => None,
        }
    }
}

fn side_str(side: Side) -> &'static str {
    match side {
        Side::Studio => "studio",
        Side::Client => "client",
    }
}

fn parse_side(text: &str) -> Option<Side> {
    match text {
        "studio" => Some(Side::Studio),
        "client" => Some(Side::Client),
        _ => None,
    }
}

/// A history event to append.
#[derive(Debug, Clone, PartialEq)]
pub struct NewHistory {
    pub kind: HistoryKind,
    pub actor_side: Side,
    pub actor: UserId,
    /// The record, when the studio recorded the decision on the client's behalf.
    pub on_behalf: Option<OnBehalfId>,
    /// The snapshot, request or version the event is about.
    pub subject: Uuid,
    /// The IST day it happened (`agreed_on` for a recorded decision).
    pub happened_on: NaiveDate,
    /// Client-safe values only (a JSON object).
    pub facts: Value,
}

/// Append one event, in the caller's transaction. For a client actor `facts.actor_name` is set
/// to their name as it is now. Row-level security admits studio events from the studio, and a
/// client's own decision only inside the change window its decision path opens.
pub async fn append(
    conn: &mut PgConnection,
    project: ProjectId,
    e: &NewHistory,
    now: DateTime<Utc>,
) -> Result<HistoryEntryId, sqlx::Error> {
    // RACE-1: every history writer holds the project lock here, so the time never goes back
    // behind the event committed before it.
    let at = after_lock(conn, project, now).await?;
    // Queued over IST midnight: the event happened on the day it was committed. A recorded
    // decision keeps the day agreed.
    let happened_on = if e.on_behalf.is_none() && e.happened_on == today_ist(now) {
        today_ist(at)
    } else {
        e.happened_on
    };
    let now = at;
    let id: Uuid = sqlx::query_scalar(
        "insert into app.project_history \
         (studio_id, project_id, kind, at, happened_on, actor_side, actor_id, on_behalf_id, subject_id, facts) \
         select p.studio_id, p.id, $2, $3, $4, $5, $6, $7, $8, \
                case when $5 = 'client' \
                     then $9::jsonb || jsonb_build_object('actor_name', \
                          (select u.display_name from app.users u where u.id = $6)) \
                     else $9::jsonb end \
         from app.projects p where p.id = $1 \
         returning id",
    )
    .bind(project.as_uuid())
    .bind(e.kind.as_str())
    .bind(now)
    .bind(happened_on)
    .bind(side_str(e.actor_side))
    .bind(e.actor.as_uuid())
    .bind(e.on_behalf.map(|r| r.as_uuid()))
    .bind(e.subject)
    .bind(&e.facts)
    .fetch_one(conn)
    .await?;
    Ok(HistoryEntryId(id))
}

/// The time a write uses once it holds the project lock (RACE-1): `now`, but never earlier than
/// the project's latest history or audit entry (`app.project_clock`). A request reads the clock before it waits for the lock,
/// so a write queued behind another would otherwise carry an earlier time than the one it
/// follows; history, audit and the client's delivery then read out of commit order. The triggers of
/// the same transaction read it as `app.write_time()` (migration 0049).
pub async fn after_lock(
    conn: &mut PgConnection,
    project: ProjectId,
    now: DateTime<Utc>,
) -> Result<DateTime<Utc>, sqlx::Error> {
    let (at, _): (DateTime<Utc>, String) = sqlx::query_as(
        "select t.at, set_config('app.write_at', t.at::text, true) \
         from (select app.project_clock($1, $2) as at offset 0) t",
    )
    .bind(project.as_uuid())
    .bind(now)
    .fetch_one(conn)
    .await?;
    // Postgres keeps microseconds: never give back a time a hair before the one passed in.
    Ok(at.max(now))
}

/// Tell the triggers of this transaction its time (`app.write_time()`), for a writer that locks
/// several projects and takes no [`after_lock`] of one.
pub(crate) async fn set_write_time(
    conn: &mut PgConnection,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    sqlx::query("select set_config('app.write_at', $1::timestamptz::text, true)")
        .bind(now)
        .execute(conn)
        .await?;
    Ok(())
}

/// One history row with its on-behalf record, if any.
#[derive(Debug, Clone, PartialEq)]
pub struct HistoryRow {
    pub id: HistoryEntryId,
    pub kind: HistoryKind,
    pub at: DateTime<Utc>,
    pub happened_on: NaiveDate,
    pub actor_side: Side,
    pub actor: Option<UserId>,
    pub facts: Value,
    pub on_behalf: Option<OnBehalfRow>,
}

/// The newest `limit` events of a project (newest day first, then the last committed
/// first, RACE-1), as far as the caller may see them. The API decides what each audience gets.
pub async fn list(
    conn: &mut PgConnection,
    project: ProjectId,
    limit: i64,
) -> Result<Vec<HistoryRow>, sqlx::Error> {
    Ok(page(conn, project, limit, None).await?.unwrap_or_default())
}

/// One page of [`list`]: the newest `limit` events after the entry `before` in that order
/// (gate C-8), or from the start without one. `None` when `before` is not an entry of this
/// project the caller can see.
pub async fn page(
    conn: &mut PgConnection,
    project: ProjectId,
    limit: i64,
    before: Option<HistoryEntryId>,
) -> Result<Option<Vec<HistoryRow>>, sqlx::Error> {
    if let Some(cursor) = before {
        let known: bool = sqlx::query_scalar(
            "select exists (select 1 from app.project_history where id = $1 and project_id = $2)",
        )
        .bind(cursor.as_uuid())
        .bind(project.as_uuid())
        .fetch_one(&mut *conn)
        .await?;
        if !known {
            return Ok(None);
        }
    }
    let rows = sqlx::query(
        "select h.id, h.kind, h.at, h.happened_on, h.actor_side, h.actor_id, h.facts, \
                r.id as r_id, r.subject_kind, r.subject_id, r.via, r.agreed_on, r.note, \
                r.recorded_by, r.recorded_at \
         from app.project_history h \
         left join app.on_behalf_records r on r.id = h.on_behalf_id \
         where h.project_id = $1 \
           and ($3::uuid is null or (h.happened_on, h.seq) < \
                (select c.happened_on, c.seq from app.project_history c where c.id = $3)) \
         order by h.happened_on desc, h.seq desc \
         limit $2",
    )
    .bind(project.as_uuid())
    .bind(limit)
    .bind(before.map(|b| b.as_uuid()))
    .fetch_all(conn)
    .await?;
    rows.iter()
        .map(row_of)
        .collect::<Result<Vec<_>, sqlx::Error>>()
        .map(Some)
}

/// The newest `limit` entries of each of `projects` (the order of [`page`] without a cursor),
/// in one statement, by project id.
pub async fn recent_many(
    conn: &mut PgConnection,
    projects: &[ProjectId],
    limit: i64,
) -> Result<std::collections::HashMap<Uuid, Vec<HistoryRow>>, sqlx::Error> {
    let ids: Vec<Uuid> = projects.iter().map(|p| p.as_uuid()).collect();
    let rows = sqlx::query(
        "select * from (            select h.project_id, h.id, h.kind, h.at, h.happened_on, h.actor_side, h.actor_id, h.facts,                   r.id as r_id, r.subject_kind, r.subject_id, r.via, r.agreed_on, r.note,                   r.recorded_by, r.recorded_at,                   row_number() over (partition by h.project_id                       order by h.happened_on desc, h.seq desc) as rn            from app.project_history h            left join app.on_behalf_records r on r.id = h.on_behalf_id            where h.project_id = any($1)) x          where rn <= $2 order by project_id, rn",
    )
    .bind(&ids)
    .bind(limit)
    .fetch_all(conn)
    .await?;
    let mut out: std::collections::HashMap<Uuid, Vec<HistoryRow>> =
        std::collections::HashMap::new();
    for row in &rows {
        out.entry(row.try_get("project_id")?)
            .or_default()
            .push(row_of(row)?);
    }
    Ok(out)
}

fn row_of(row: &sqlx::postgres::PgRow) -> Result<HistoryRow, sqlx::Error> {
    let kind: String = row.try_get("kind")?;
    let side: String = row.try_get("actor_side")?;
    let record_id: Option<Uuid> = row.try_get("r_id")?;
    let on_behalf = match record_id {
        Some(id) => Some(from_raw((
            id,
            row.try_get("subject_kind")?,
            row.try_get("subject_id")?,
            row.try_get("via")?,
            row.try_get("agreed_on")?,
            row.try_get("note")?,
            row.try_get("recorded_by")?,
            row.try_get("recorded_at")?,
        ))?),
        None => None,
    };
    Ok(HistoryRow {
        id: HistoryEntryId(row.try_get("id")?),
        kind: HistoryKind::parse(&kind).ok_or_else(|| decode("kind", &kind))?,
        at: row.try_get("at")?,
        happened_on: row.try_get("happened_on")?,
        actor_side: parse_side(&side).ok_or_else(|| decode("actor_side", &side))?,
        actor: row.try_get::<Option<Uuid>, _>("actor_id")?.map(UserId),
        facts: row.try_get("facts")?,
        on_behalf,
    })
}

fn decode(column: &str, value: &str) -> sqlx::Error {
    sqlx::Error::ColumnDecode {
        index: column.to_string(),
        source: format!("unknown value {value:?}").into(),
    }
}
