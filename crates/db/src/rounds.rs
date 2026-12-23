//! Send, record feedback, approve, record approval, not counted and round reads (Plan 4 Slice B;
//! Concurrency rules 3 and 4).
//!
//! Every write takes the project lock first (`versions::lock_media_project`), then (studio
//! paths) the version row, then writes the round, the comments, the approvals, the extra-round
//! request, the delay flag, the history row and the audit entry in the one transaction; the
//! milestone status comes last (`review_core::apply_review_status`). A client's send and
//! approval run inside the review window (`review_core::allowing_review_write`), which is the
//! only way a client context moves comments out of the draft batch or inserts rounds and
//! approvals. A recorded decision (D38, D39) inserts its on-behalf record before the row it
//! links. Ids are generated here, never read back with `RETURNING` (a client cannot read every
//! row it writes).
//!
//! Rulings of this module (Slice B):
//! - A send without draft comments (verdicts and item approvals only) is not a round (D4: an
//!   approval-only answer is never a round and never blocked by the limit): no round row, the
//!   approvals carry no round, and the history row is `version_approved` (items_approved).
//! - A recorded round needs at least one logged comment (`nothing_to_record` otherwise): an
//!   approval recorded without comments goes through `record_approval`, which owns the one
//!   `approval` record of a version.
//! - Late comments (UX redesign S1, owner answer 1): a client's send of comments joins the
//!   version's latest counted round while the studio has not started on it
//!   ([`joinable_round`]), decided under the project lock. No new round, no extra-round request,
//!   no delay flag (the round arrived already): a `round_additions` row says who added what, the
//!   history row is `feedback_sent` with `added`, the audit action `round.added`. The round row
//!   itself never changes. A round recorded for the client is always a round of its own (its
//!   record belongs to it), and while an extra round waits for the studio nothing joins it
//!   (CLIENT-8 stands).
//! - A send that completes the review verifies every addressed comment still unchecked, like
//!   approving the whole version (D16).

use std::collections::BTreeSet;

use chrono::{DateTime, NaiveDate, Utc};
use domain::approval::ApprovalStatus;
use domain::ids::{
    ApprovalId, ApprovalRequestId, CommentId, FileId, MilestoneId, OnBehalfId, ProjectId, RoundId,
    SlotId, StudioId, UserId, VersionId, VersionItemId,
};
use domain::on_behalf::{Agreement, SubjectKind};
use domain::principal::Side;
use domain::review::{
    ClientPowers, ReviewEvent, ReviewState, RoundMode, SendKind, SendMode, client_may_comment,
    may_send, next_send, validate_note,
};
use serde_json::{Value, json};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::audit::record;
use crate::history::{self, HistoryKind, NewHistory};
use crate::on_behalf::{self, OnBehalfRow};
use crate::review_core::{
    all_items_approved, allowing_review_write, apply_review_status, review_facts, set_recording,
};
use crate::versions::{Outcome, audit_entry, lock_media_project};

// ---------------------------------------------------------------------------------------------
// Types
// ---------------------------------------------------------------------------------------------

/// What a client sends: the ids of the drafts and verdicts the dialog showed (D9) and the
/// items to approve with it.
#[derive(Debug, Clone, Default)]
pub struct SendInput {
    pub version: VersionId,
    pub expected_drafts: Vec<CommentId>,
    pub expected_verdicts: Vec<CommentId>,
    pub approve_items: Vec<VersionItemId>,
    /// The drafts to send, out of `expected_drafts`; `None`: all of them. The others stay unsent
    /// drafts (critique M4: any sender may leave comments out).
    pub chosen: Option<Vec<CommentId>>,
    /// The round the dialog said the comments would join. When the send would make a new round
    /// instead (the studio started meanwhile), nothing is written ([`SendOutcome::RoundChanged`]).
    pub expected_join: Option<i32>,
}

/// What a recorder sends on the client's behalf (D38): the logged comments it showed, the
/// checks the client gave (`true`: looks good; `false` is no verdict), the addressed comments
/// the dialog listed as checkable (`expected_verdicts`, D9), and the items to approve.
#[derive(Debug, Clone, Default)]
pub struct RecordInput {
    pub version: VersionId,
    pub expected_logged: Vec<CommentId>,
    pub verdicts: Vec<(CommentId, bool)>,
    pub expected_verdicts: Vec<CommentId>,
    pub approve_items: Vec<VersionItemId>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SendOutcome {
    /// Sent. `round` and `number` are `None` for a send without comments (not a round, D4).
    /// `joined`: the comments were added to that round, no new one was made.
    Sent {
        round: Option<RoundId>,
        number: Option<i32>,
        extra: bool,
        joined: bool,
        milestone_done: bool,
    },
    /// The comments no longer join the round the dialog named: the round they would join now,
    /// if any. Nothing written.
    RoundChanged {
        joins: Option<i32>,
    },
    /// The sendable set differs from what was shown (D9): the current lists; nothing written.
    /// For a recorded round, `drafts` holds the logged comments and `verdicts` the checkable
    /// addressed comments.
    BatchChanged {
        drafts: Vec<CommentId>,
        verdicts: Vec<CommentId>,
    },
    Refused(&'static str),
    NotFound,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApproveOutcome {
    Approved { milestone_done: bool },
    Refused(&'static str),
    NotFound,
}

/// A round as both audiences' views are built from it (the API strips per audience).
#[derive(Debug, Clone, PartialEq)]
pub struct RoundRow {
    pub id: RoundId,
    pub number: i32,
    pub milestone_id: MilestoneId,
    pub milestone_name: String,
    pub version_id: VersionId,
    pub version_number: i32,
    pub version_client_number: i32,
    pub extra: bool,
    /// The extra-round request's status (extra rounds only).
    pub extra_status: Option<ApprovalStatus>,
    pub extra_request_id: Option<ApprovalRequestId>,
    pub counted: bool,
    pub not_counted_reason: Option<String>,
    pub sent_by: UserId,
    /// The sender's display name as the caller may read it (empty when it cannot).
    pub sent_by_name: String,
    /// The sender's side: `client`, or `studio` for a round recorded on the client's behalf.
    pub sent_by_side: Side,
    pub on_behalf: Option<OnBehalfRow>,
    pub sent_at: DateTime<Utc>,
    pub feedback_due_on: Option<NaiveDate>,
    pub arrived_on: NaiveDate,
    pub comment_count: i32,
    pub approved_count: i32,
}

// ---------------------------------------------------------------------------------------------
// Shared pieces (also used by approval_requests, verdicts and addresses)
// ---------------------------------------------------------------------------------------------

/// The version of a review write, after the project lock.
#[derive(Debug, Clone)]
pub(crate) struct Target {
    pub studio: StudioId,
    pub milestone: MilestoneId,
    pub milestone_name: String,
    pub client_number: Option<i32>,
    pub feedback_due_on: Option<NaiveDate>,
}

/// Lock the project (rule 1), then, for a studio caller, the version row; `None` when the
/// caller cannot see the project or the version on it. A client cannot lock version rows
/// (they pass no update policy); every write to a version takes the project lock first, so
/// the project lock serialises a client's send against a share or unshare all the same.
pub(crate) async fn lock_target(
    conn: &mut PgConnection,
    project: ProjectId,
    version: VersionId,
    studio: bool,
) -> Result<Option<Target>, sqlx::Error> {
    let Some(locked) = lock_media_project(conn, project).await? else {
        return Ok(None);
    };
    let sql = format!(
        "select v.milestone_id, m.name, v.client_number, v.feedback_due_on \
         from app.versions v join app.milestones m on m.id = v.milestone_id \
         where v.id = $1 and v.project_id = $2 and v.deleted_at is null{}",
        if studio { " for update of v" } else { "" }
    );
    let row: Option<(Uuid, String, Option<i32>, Option<NaiveDate>)> = sqlx::query_as(&sql)
        .bind(version.as_uuid())
        .bind(project.as_uuid())
        .fetch_optional(&mut *conn)
        .await?;
    let Some((m, name, client_number, stamped)) = row else {
        return Ok(None);
    };
    // Late is late against the day the client was shown (SPEC-3), not the day stamped at the
    // share: a reopen or a day off moves it.
    let shown = if stamped.is_some() {
        crate::review_state::for_project(conn, project, Side::Client)
            .await?
            .into_iter()
            .find(|r| r.state == ReviewState::WithClient && r.current_version == Some(version))
            .and_then(|r| r.feedback_due_on)
    } else {
        None
    };
    // An answer on a project on hold is never late: the day had not passed when the clock stopped
    // (one that had was late already).
    let due = shown.or(stamped);
    let on_hold: bool = sqlx::query_scalar(
        "select exists (select 1 from app.project_pauses \
                        where project_id = $1 and resumed_at is null and paused_on <= $2)",
    )
    .bind(project.as_uuid())
    .bind(due)
    .fetch_one(&mut *conn)
    .await?;
    Ok(Some(Target {
        studio: locked.studio,
        milestone: MilestoneId(m),
        milestone_name: name,
        client_number,
        feedback_due_on: due.filter(|_| !on_hold),
    }))
}

/// Move an addressed client comment to `to` (`verified` or `reopened`) from a studio context.
/// A client's unsent check on the row (`pending_verdict`) is cleared in the same update: it no
/// longer applies once the comment leaves `addressed` (migration 0023 lets the studio clear it
/// on exactly this move, and never read or set it).
pub(crate) async fn studio_close_addressed(
    conn: &mut PgConnection,
    id: Uuid,
    to: &str,
    now: DateTime<Utc>,
) -> Result<bool, sqlx::Error> {
    let r = sqlx::query(
        "update app.comments set status = $2, pending_verdict = null, updated_at = $3 \
         where id = $1 and side = 'client' and status = 'addressed'",
    )
    .bind(id)
    .bind(to)
    .bind(now)
    .execute(&mut *conn)
    .await?;
    Ok(r.rows_affected() == 1)
}

/// The project's send mode (D2), if the caller can see the project.
pub async fn send_mode(
    conn: &mut PgConnection,
    project: ProjectId,
) -> Result<Option<SendMode>, sqlx::Error> {
    let mode: Option<String> =
        sqlx::query_scalar("select feedback_send_mode from app.projects where id = $1")
            .bind(project.as_uuid())
            .fetch_optional(conn)
            .await?;
    Ok(mode.map(|m| SendMode::parse(&m).unwrap_or_default()))
}

/// [`send_mode`] for several projects in one statement, by project id.
pub async fn send_modes(
    conn: &mut PgConnection,
    projects: &[ProjectId],
) -> Result<std::collections::HashMap<Uuid, SendMode>, sqlx::Error> {
    let ids: Vec<Uuid> = projects.iter().map(|p| p.as_uuid()).collect();
    let rows: Vec<(Uuid, String)> =
        sqlx::query_as("select id, feedback_send_mode from app.projects where id = any($1)")
            .bind(&ids)
            .fetch_all(conn)
            .await?;
    Ok(rows
        .into_iter()
        .map(|(id, m)| (id, SendMode::parse(&m).unwrap_or_default()))
        .collect())
}

/// `(rounds used, round limit)` that a send on `step` is measured against, as the caller sees
/// it: the project's counted rounds when they are shared across the project, the step's own when
/// each review step has its rounds (0125). `step: None` counts the whole project either way.
async fn used_and_limit(
    conn: &mut PgConnection,
    project: ProjectId,
    step: Option<MilestoneId>,
) -> Result<(u32, u32), sqlx::Error> {
    let (used, limit): (i64, i32) = sqlx::query_as(
        "select (select count(*) from app.rounds r where r.project_id = $1 and r.counted \
                   and (p.round_mode = 'project' or $2::uuid is null or r.milestone_id = $2)), \
                p.round_limit from app.projects p where p.id = $1",
    )
    .bind(project.as_uuid())
    .bind(step.map(|m| m.as_uuid()))
    .fetch_one(conn)
    .await?;
    Ok((
        u32::try_from(used).unwrap_or(u32::MAX),
        u32::try_from(limit).unwrap_or(0),
    ))
}

/// The project's rounds mode (0125); the shared mode for a project the caller cannot see.
pub async fn round_mode(
    conn: &mut PgConnection,
    project: ProjectId,
) -> Result<RoundMode, sqlx::Error> {
    let mode: Option<String> =
        sqlx::query_scalar("select round_mode from app.projects where id = $1")
            .bind(project.as_uuid())
            .fetch_optional(conn)
            .await?;
    Ok(mode.and_then(|m| RoundMode::parse(&m)).unwrap_or_default())
}

/// Whether the project has any round at all, counted or not (the rounds mode is then fixed,
/// `domain::review::may_change_round_mode`).
pub async fn any_round(conn: &mut PgConnection, project: ProjectId) -> Result<u64, sqlx::Error> {
    let n: i64 = sqlx::query_scalar("select count(*) from app.rounds where project_id = $1")
        .bind(project.as_uuid())
        .fetch_one(conn)
        .await?;
    Ok(u64::try_from(n).unwrap_or(0))
}

fn set(ids: &[CommentId]) -> BTreeSet<CommentId> {
    ids.iter().copied().collect()
}

fn uuids<T: Copy>(ids: &[T], f: impl Fn(T) -> Uuid) -> Vec<Uuid> {
    ids.iter().map(|i| f(*i)).collect()
}

/// The version's items as `(item, slot, file)`.
async fn items_of(
    conn: &mut PgConnection,
    version: VersionId,
) -> Result<Vec<(VersionItemId, SlotId, FileId)>, sqlx::Error> {
    let rows: Vec<(Uuid, Uuid, Uuid)> = sqlx::query_as(
        "select id, slot_id, file_id from app.version_items where version_id = $1 order by position, id",
    )
    .bind(version.as_uuid())
    .fetch_all(conn)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(i, s, f)| (VersionItemId(i), SlotId(s), FileId(f)))
        .collect())
}

/// The items to approve: each must be an item of the version (`item_not_in_version`);
/// duplicates and already approved (slot, file) pairs (D17: they stay approved) are dropped.
async fn approvals_to_write(
    conn: &mut PgConnection,
    milestone: MilestoneId,
    version: VersionId,
    wanted: &[VersionItemId],
) -> Result<Result<Vec<(VersionItemId, SlotId, FileId)>, &'static str>, sqlx::Error> {
    let items = items_of(conn, version).await?;
    let approved = crate::review_core::approved_pairs(conn, milestone).await?;
    let mut out = Vec::new();
    for id in wanted {
        let Some(&(item, slot, file)) = items.iter().find(|(i, _, _)| i == id) else {
            return Ok(Err("item_not_in_version"));
        };
        if !approved.contains(&(slot, file)) && !out.iter().any(|(i, _, _)| *i == item) {
            out.push((item, slot, file));
        }
    }
    Ok(Ok(out))
}

/// Whether approving `approvals` would leave every item of the version approved (the review
/// complete).
async fn would_complete(
    conn: &mut PgConnection,
    milestone: MilestoneId,
    version: VersionId,
    approvals: &[(VersionItemId, SlotId, FileId)],
) -> Result<bool, sqlx::Error> {
    let items = items_of(conn, version).await?;
    let mut approved = crate::review_core::approved_pairs(conn, milestone).await?;
    approved.extend(approvals.iter().map(|(_, s, f)| (*s, *f)));
    let pairs: Vec<(SlotId, FileId)> = items.iter().map(|(_, s, f)| (*s, *f)).collect();
    Ok(domain::review::review_complete(&pairs, &approved))
}

/// Who sends: a client person in the portal, or a studio recorder on the client's behalf.
#[derive(Clone, Copy)]
enum Who<'a> {
    Client,
    Record(&'a Agreement),
}

impl Who<'_> {
    fn side(self) -> Side {
        match self {
            Who::Client => Side::Client,
            Who::Record(_) => Side::Studio,
        }
    }
}

/// Everything a send writes, decided under the lock.
struct SendPlan<'a> {
    project: ProjectId,
    version: VersionId,
    by: UserId,
    who: Who<'a>,
    t: Target,
    /// The comments to send, in creation order, with the comment each reopens.
    comments: Vec<(CommentId, Option<CommentId>)>,
    verdicts: Vec<CommentId>,
    approvals: Vec<(VersionItemId, SlotId, FileId)>,
    round: RoundPlan,
    now: DateTime<Utc>,
    /// D7: the comments go as notes with the client's approval: a new round is not counted.
    notes: bool,
}

/// Why a round of notes sent with an approval is not counted (D7).
pub const NOTES_NOT_COUNTED: &str = "Notes sent with the approval: no feedback round used.";

/// What the comments of a send do (decided under the project lock).
#[derive(Clone, Copy, PartialEq, Eq)]
enum RoundPlan {
    /// No comments: not a round (D4).
    None,
    New {
        extra: bool,
    },
    Join(OpenRound),
}

/// A round that still takes comments.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OpenRound {
    pub id: RoundId,
    pub number: i32,
    pub extra: bool,
}

/// The round a send of comments on `version` joins now (`app.joinable_round`, migration 0043):
/// its latest counted round, while no comment of it was assigned by a person (what the portal gave
/// by itself does not count, D6), moved by the studio or marked done, no newer version of the milestone was started, it is no extra round still waiting and
/// the review was not reopened since. Decisive only under the project lock.
pub async fn joinable_round(
    conn: &mut PgConnection,
    version: VersionId,
) -> Result<Option<OpenRound>, sqlx::Error> {
    let row: Option<(Uuid, i32, bool)> =
        sqlx::query_as("select round_id, number, extra from app.joinable_round($1)")
            .bind(version.as_uuid())
            .fetch_optional(conn)
            .await?;
    Ok(row.map(|(id, number, extra)| OpenRound {
        id: RoundId(id),
        number,
        extra,
    }))
}

/// Give the round's comments that nobody has to their artists (`app.auto_assign_round`, migration
/// 0048: the uploader, else the milestone's only assignee, else nobody). The caller holds the
/// project lock and has decided that the round is work. Answers how many it gave.
pub(crate) async fn auto_assign(
    conn: &mut PgConnection,
    round: RoundId,
    now: DateTime<Utc>,
) -> Result<i32, sqlx::Error> {
    sqlx::query_scalar("select app.auto_assign_round($1, $2)")
        .bind(round.as_uuid())
        .bind(now)
        .fetch_one(conn)
        .await
}

/// The day the client's own answer arrives on (D15): their calendar day when they are behind IST,
/// so feedback sent on the due day in their own time is not late. Read as the client who sends.
async fn client_day(c: &mut PgConnection, now: DateTime<Utc>) -> Result<NaiveDate, sqlx::Error> {
    let tz: Option<String> = sqlx::query_scalar(
        "select time_zone from app.notify_profiles where user_id = app.current_user_id()",
    )
    .fetch_optional(&mut *c)
    .await?
    .flatten();
    Ok(domain::notify::quiet::arrival_day(now, tz.as_deref()))
}

/// Write a decided send (inside the review window for a client).
async fn write_send(c: &mut PgConnection, p: &SendPlan<'_>) -> Result<SendOutcome, sqlx::Error> {
    let now = p.now;
    let agreement = match p.who {
        Who::Record(a) => Some(a),
        Who::Client => None,
    };
    let arrived = match agreement {
        Some(a) => a.agreed_on,
        None => client_day(c, now).await?,
    };
    let client = p.who.side() == Side::Client;

    // The round, after its record (D38: the record precedes the row it links).
    let mut record_id: Option<OnBehalfId> = None;
    let mut round: Option<(RoundId, i32)> = None;
    let joined = matches!(p.round, RoundPlan::Join(_));
    if let RoundPlan::Join(open) = p.round {
        sqlx::query(
            "insert into app.round_additions (id, studio_id, project_id, round_id, added_by, \
             added_at, comment_count, approved_count) values ($1, $2, $3, $4, $5, $6, $7, $8)",
        )
        .bind(Uuid::now_v7())
        .bind(p.t.studio.as_uuid())
        .bind(p.project.as_uuid())
        .bind(open.id.as_uuid())
        .bind(p.by.as_uuid())
        .bind(now)
        .bind(i32::try_from(p.comments.len()).unwrap_or(i32::MAX))
        .bind(i32::try_from(p.approvals.len()).unwrap_or(i32::MAX))
        .execute(&mut *c)
        .await?;
        round = Some((open.id, open.number));
    } else if let RoundPlan::New { extra } = p.round {
        let id = RoundId::new();
        if let Some(a) = agreement {
            record_id = Some(
                on_behalf::insert(c, p.project, SubjectKind::Round, id.as_uuid(), a, p.by, now)
                    .await?,
            );
        }
        let number: i32 = sqlx::query_scalar(
            "select coalesce(max(number), 0) + 1 from app.rounds where project_id = $1",
        )
        .bind(p.project.as_uuid())
        .fetch_one(&mut *c)
        .await?;
        sqlx::query(
            "insert into app.rounds (id, studio_id, project_id, milestone_id, version_id, number, \
             extra, sent_by, sent_at, feedback_due_on, arrived_on, comment_count, approved_count, \
             on_behalf_id, counted, not_counted_reason, not_counted_by, not_counted_at) \
             values ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, \
             $17, $18)",
        )
        .bind(id.as_uuid())
        .bind(p.t.studio.as_uuid())
        .bind(p.project.as_uuid())
        .bind(p.t.milestone.as_uuid())
        .bind(p.version.as_uuid())
        .bind(number)
        .bind(extra)
        .bind(p.by.as_uuid())
        .bind(now)
        .bind(p.t.feedback_due_on)
        .bind(arrived)
        .bind(i32::try_from(p.comments.len()).unwrap_or(i32::MAX))
        .bind(i32::try_from(p.approvals.len()).unwrap_or(i32::MAX))
        .bind(record_id.map(|r| r.as_uuid()))
        .bind(!p.notes)
        .bind(p.notes.then_some(NOTES_NOT_COUNTED))
        .bind(p.notes.then(|| p.by.as_uuid()))
        .bind(p.notes.then_some(now))
        .execute(&mut *c)
        .await?;
        round = Some((id, number));
    } else if let Some(a) = agreement {
        // P-2 (fix round A): a recorded answer without comments (checks or item approvals
        // only) is no round; it carries an `approval` record of the version, as the client's
        // own answer of that shape carries none.
        record_id = Some(
            on_behalf::insert(
                c,
                p.project,
                SubjectKind::Approval,
                p.version.as_uuid(),
                a,
                p.by,
                now,
            )
            .await?,
        );
    }
    // S-4: what follows is the recorded decision (the comment guard checks it).
    if record_id.is_some() {
        set_recording(c, record_id).await?;
    }

    // The comments: numbered per milestone in creation order (D13), out of the batch.
    if let Some((round_id, _)) = round {
        let mut next: i32 = sqlx::query_scalar(
            "select coalesce(max(number), 0) from app.comments where milestone_id = $1",
        )
        .bind(p.t.milestone.as_uuid())
        .fetch_one(&mut *c)
        .await?;
        let from = if client { "pending" } else { "logged" };
        for (id, reopens) in &p.comments {
            next += 1;
            sqlx::query(&format!(
                "update app.comments set status = 'open', number = $2, round_id = $3, \
                 sent_at = $4, updated_at = $4 \
                 where id = $1 and version_id = $5 and side = 'client' and status = '{from}' \
                   and deleted_at is null"
            ))
            .bind(id.as_uuid())
            .bind(next)
            .bind(round_id.as_uuid())
            .bind(now)
            .bind(p.version.as_uuid())
            .execute(&mut *c)
            .await?;
            if let Some(original) = reopens {
                reopen_original(c, client, original.as_uuid(), p.t.milestone, now).await?;
            }
            // D30: the studio's snapshot of the exact frame (studio-only).
            sqlx::query(
                "select app.job_enqueue($1, $2, 'comment_snapshot', $3, $4, $6, $5, 4, $5)",
            )
            .bind(Uuid::now_v7())
            .bind(p.t.studio.as_uuid())
            .bind(json!({ "comment_id": id }))
            .bind(format!("snapshot:{}", id.as_uuid()))
            .bind(now)
            .bind(domain::media::job_priority(
                domain::media::JobKind::CommentSnapshot,
                0,
            ))
            .execute(&mut *c)
            .await?;
        }
    }

    // Verdicts: "looks good" (D16).
    verify(c, client, p.version, &p.verdicts, now).await?;

    // Approvals (D17), linked to the round's record when recorded.
    for (_, slot, file) in &p.approvals {
        sqlx::query(
            "insert into app.approvals (id, studio_id, project_id, milestone_id, version_id, \
             slot_id, file_id, round_id, approved_by, approved_at, on_behalf_id) \
             values ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)",
        )
        .bind(ApprovalId::new().as_uuid())
        .bind(p.t.studio.as_uuid())
        .bind(p.project.as_uuid())
        .bind(p.t.milestone.as_uuid())
        .bind(p.version.as_uuid())
        .bind(slot.as_uuid())
        .bind(file.as_uuid())
        .bind(round.map(|(r, _)| r.as_uuid()))
        .bind(p.by.as_uuid())
        .bind(now)
        .bind(record_id.map(|r| r.as_uuid()))
        .execute(&mut *c)
        .await?;
    }

    // The extra-round request (D6), with the round's record when the client asked for it
    // outside the portal.
    let extra = p.round == RoundPlan::New { extra: true };
    let mut request: Option<ApprovalRequestId> = None;
    if let (true, Some((round_id, _))) = (extra, round) {
        let id = ApprovalRequestId::new();
        sqlx::query(
            "insert into app.approval_requests (id, studio_id, project_id, kind, round_id, \
             requested_by, requested_at, on_behalf_id) \
             values ($1, $2, $3, 'extra_round', $4, $5, $6, $7)",
        )
        .bind(id.as_uuid())
        .bind(p.t.studio.as_uuid())
        .bind(p.project.as_uuid())
        .bind(round_id.as_uuid())
        .bind(p.by.as_uuid())
        .bind(now)
        .bind(record_id.map(|r| r.as_uuid()))
        .execute(&mut *c)
        .await?;
        request = Some(id);
    }

    // The feedback reaches its artist by itself; a round that waits for the studio's yes does when
    // it is accepted.
    if let Some((round_id, _)) = round {
        auto_assign(c, round_id, now).await?;
    }

    // D22: a late answer flags the client delay once per version (the day agreed, for a
    // recorded one).
    // Comments added to a round are not an answer of their own: the round arrived already.
    if let Some(due) = p.t.feedback_due_on.filter(|_| !joined) {
        crate::delay_flags::create_auto(
            c,
            p.project,
            p.t.milestone,
            p.version,
            due,
            arrived,
            agreement.is_some(),
            now,
        )
        .await?;
    }

    // Completeness (D17, D18): the milestone is done in this transaction.
    let complete = !p.approvals.is_empty() && all_items_approved(c, p.t.milestone).await?;
    if complete {
        verify_all_addressed(c, client, p.version, now).await?;
    }

    // History (D41) and audit (D33).
    let happened_on = arrived;
    let base_facts = json!({
        "milestone_name": p.t.milestone_name,
        "version_client_number": p.t.client_number,
    });
    let with = |extra_facts: Value| {
        let mut f = base_facts.clone();
        if let (Some(o), Some(e)) = (f.as_object_mut(), extra_facts.as_object()) {
            for (k, v) in e {
                o.insert(k.clone(), v.clone());
            }
        }
        f
    };
    let approved_n = i32::try_from(p.approvals.len()).unwrap_or(i32::MAX);
    let comments_n = i32::try_from(p.comments.len()).unwrap_or(i32::MAX);
    let verdicts_n = i32::try_from(p.verdicts.len()).unwrap_or(i32::MAX);
    let append = async |c: &mut PgConnection, kind, subject: Uuid, facts| {
        history::append(
            c,
            p.project,
            &NewHistory {
                kind,
                actor_side: p.who.side(),
                actor: p.by,
                on_behalf: record_id,
                subject,
                happened_on,
                facts,
            },
            now,
        )
        .await
    };
    match round {
        Some((round_id, number)) => {
            append(
                c,
                HistoryKind::FeedbackSent,
                round_id.as_uuid(),
                if joined {
                    with(json!({
                        "round": number, "comments": comments_n,
                        "items_approved": approved_n, "added": true,
                    }))
                } else {
                    with(json!({
                        "round": number, "comments": comments_n,
                        "items_approved": approved_n, "extra": extra,
                    }))
                },
            )
            .await?;
            if approved_n > 0 {
                append(
                    c,
                    HistoryKind::ItemsApproved,
                    round_id.as_uuid(),
                    with(json!({ "round": number, "items_approved": approved_n })),
                )
                .await?;
            }
            if extra {
                append(
                    c,
                    HistoryKind::ExtraRoundRequested,
                    round_id.as_uuid(),
                    with(json!({ "round": number })),
                )
                .await?;
            }
        }
        None => {
            // CLIENT-1: a send that approves some items without completing the version is
            // "N items approved", never "Version approved".
            if approved_n > 0 && !complete {
                append(
                    c,
                    HistoryKind::ItemsApproved,
                    p.version.as_uuid(),
                    with(json!({ "items_approved": approved_n })),
                )
                .await?;
            }
            if approved_n > 0 && complete {
                append(
                    c,
                    HistoryKind::VersionApproved,
                    p.version.as_uuid(),
                    with(json!({ "items_approved": approved_n })),
                )
                .await?;
            }
            // C-2 (fix round A): checks without comments are an answer too.
            if verdicts_n > 0 {
                append(
                    c,
                    HistoryKind::ChangesChecked,
                    p.version.as_uuid(),
                    with(json!({ "checked": verdicts_n })),
                )
                .await?;
            }
        }
    }

    let on_behalf_audit = match (record_id, agreement) {
        (Some(r), Some(a)) => Some(on_behalf::audit_value(r, a)),
        _ => None,
    };
    let audit = async |c: &mut PgConnection,
                       action: &'static str,
                       target: &'static str,
                       id: Uuid,
                       mut data: Value| {
        if let (Some(ob), Some(o)) = (&on_behalf_audit, data.as_object_mut()) {
            o.insert("on_behalf".into(), ob.clone());
        }
        record(c, audit_entry(p.by, action, target, id, data, now)).await
    };
    let comment_ids: Vec<CommentId> = p.comments.iter().map(|(id, _)| *id).collect();
    let items: Vec<VersionItemId> = p.approvals.iter().map(|(i, _, _)| *i).collect();
    if let Some((round_id, number)) = round {
        audit(
            c,
            if joined { "round.added" } else { "round.sent" },
            "round",
            round_id.as_uuid(),
            json!({
                "project": p.project, "milestone": p.t.milestone, "version": p.version,
                "number": number, "extra": extra, "comments": comment_ids,
                "comment_count": comments_n, "verdicts": p.verdicts, "approved_items": items,
                "recorded": agreement.is_some(),
            }),
        )
        .await?;
        if let Some(rq) = request {
            audit(
                c,
                "extra_round.requested",
                "approval_request",
                rq.as_uuid(),
                json!({ "project": p.project, "round": round_id, "number": number }),
            )
            .await?;
        }
    }
    if round.is_none() && verdicts_n > 0 {
        // C-2 (fix round A): a send of checks only is audited like any answer.
        audit(
            c,
            "verdicts.sent",
            "version",
            p.version.as_uuid(),
            json!({
                "project": p.project, "milestone": p.t.milestone, "verdicts": p.verdicts,
                "recorded": agreement.is_some(),
            }),
        )
        .await?;
    }
    if approved_n > 0 {
        audit(
            c,
            "items.approved",
            "version",
            p.version.as_uuid(),
            json!({
                "project": p.project, "milestone": p.t.milestone,
                "round": round.map(|(r, _)| r), "items": items,
            }),
        )
        .await?;
    }
    if complete {
        apply_review_status(c, p.t.milestone, ReviewEvent::Completed, p.by, now).await?;
        close_extra_on_approval(c, p.project, p.t.milestone, p.by, now).await?;
    }
    if record_id.is_some() {
        set_recording(c, None).await?;
    }
    let milestone_done = complete;
    Ok(SendOutcome::Sent {
        round: round.map(|(r, _)| r),
        number: round.map(|(_, n)| n),
        extra,
        joined,
        milestone_done,
    })
}

/// The decision note of an extra round closed by the version's approval (CLIENT-9), as the
/// database writes it (`app.extra_round_approved_note`).
pub const APPROVED_NOTE: &str = "the version was approved";

/// CLIENT-9 (coordinator ruling): once the review is complete, a pending extra-round request of
/// the milestone is closed: declined with [`APPROVED_NOTE`], its round no longer counted
/// (`app.close_extra_on_approval`), each audited `extra_round.declined` with `by: approval`.
async fn close_extra_on_approval(
    c: &mut PgConnection,
    project: ProjectId,
    milestone: MilestoneId,
    by: UserId,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    let closed: Vec<(Uuid, Uuid, i32, Vec<Uuid>)> =
        sqlx::query_as("select * from app.close_extra_on_approval($1, $2)")
            .bind(milestone.as_uuid())
            .bind(now)
            .fetch_all(&mut *c)
            .await?;
    for (request, round, number, comments) in closed {
        record(
            c,
            audit_entry(
                by,
                "extra_round.declined",
                "approval_request",
                request,
                json!({
                    "project": project, "round": round, "number": number,
                    "note": APPROVED_NOTE, "by": "approval", "comments_closed": comments,
                    "before": { "status": "pending" },
                    "after": { "status": "declined", "counted": false },
                }),
                now,
            ),
        )
        .await?;
    }
    Ok(())
}

/// The comment a "still needs work" reopens becomes `reopened` at send (D16).
async fn reopen_original(
    c: &mut PgConnection,
    client: bool,
    original: Uuid,
    milestone: MilestoneId,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    if client {
        sqlx::query(
            "update app.comments set status = 'reopened', pending_verdict = null, updated_at = $2 \
             where id = $1 and milestone_id = $3 and side = 'client' and status = 'addressed'",
        )
        .bind(original)
        .bind(now)
        .bind(milestone.as_uuid())
        .execute(c)
        .await?;
    } else {
        studio_close_addressed(c, original, "reopened", now).await?;
    }
    Ok(())
}

/// Verdicts "looks good": addressed comments of this version become `verified` (D16).
async fn verify(
    c: &mut PgConnection,
    client: bool,
    version: VersionId,
    ids: &[CommentId],
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    if ids.is_empty() {
        return Ok(());
    }
    if client {
        sqlx::query(
            "update app.comments set status = 'verified', pending_verdict = null, updated_at = $3 \
             where id = any($1) and addressed_in_version_id = $2 and side = 'client' \
               and status = 'addressed'",
        )
        .bind(uuids(ids, |i| i.as_uuid()))
        .bind(version.as_uuid())
        .bind(now)
        .execute(c)
        .await?;
    } else {
        for id in ids {
            studio_close_addressed(c, id.as_uuid(), "verified", now).await?;
        }
    }
    Ok(())
}

/// Approving the whole version verifies every addressed comment still unchecked (D16).
async fn verify_all_addressed(
    c: &mut PgConnection,
    client: bool,
    version: VersionId,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    let ids: Vec<Uuid> = sqlx::query_scalar(
        "select id from app.comments where addressed_in_version_id = $1 and side = 'client' \
         and status = 'addressed' order by id",
    )
    .bind(version.as_uuid())
    .fetch_all(&mut *c)
    .await?;
    let ids: Vec<CommentId> = ids.into_iter().map(CommentId).collect();
    verify(c, client, version, &ids, now).await
}

/// The client's draft batch of a version: the sendable drafts (not held back) in creation
/// order with the comment each reopens, and the comments carrying a "looks good" verdict.
/// Client context only (the marks come from `app.client_draft_marks`).
pub async fn client_batch(
    conn: &mut PgConnection,
    version: VersionId,
) -> Result<(Vec<(CommentId, Option<CommentId>)>, Vec<CommentId>), sqlx::Error> {
    let drafts: Vec<(Uuid, Option<Uuid>)> = sqlx::query_as(
        "select id, reopens_comment_id from app.comments \
         where version_id = $1 and side = 'client' and status = 'pending' and deleted_at is null \
         order by created_at, id",
    )
    .bind(version.as_uuid())
    .fetch_all(&mut *conn)
    .await?;
    // Held-back marks of this version's drafts.
    let held: BTreeSet<Uuid> = sqlx::query_scalar::<_, Uuid>(
        "select comment_id from app.client_draft_marks($1) where held_back_by is not null",
    )
    .bind(version.as_uuid())
    .fetch_all(&mut *conn)
    .await?
    .into_iter()
    .collect();
    // "Looks good" marks sit on the addressed comments, which were made on earlier versions:
    // read the marks of each of those versions, kept for the comments addressed here.
    let checkable: Vec<(Uuid, Uuid)> = sqlx::query_as(
        "select id, version_id from app.comments where addressed_in_version_id = $1 \
         and side = 'client' and status = 'addressed'",
    )
    .bind(version.as_uuid())
    .fetch_all(&mut *conn)
    .await?;
    let mut origins: Vec<Uuid> = checkable.iter().map(|(_, v)| *v).collect();
    origins.sort_unstable();
    origins.dedup();
    let ids: BTreeSet<Uuid> = checkable.iter().map(|(id, _)| *id).collect();
    let mut verdicts: Vec<CommentId> = Vec::new();
    for origin in origins {
        let marked: Vec<Uuid> = sqlx::query_scalar(
            "select comment_id from app.client_draft_marks($1) where pending_verdict = 'verified'",
        )
        .bind(origin)
        .fetch_all(&mut *conn)
        .await?;
        verdicts.extend(
            marked
                .into_iter()
                .filter(|id| ids.contains(id))
                .map(CommentId),
        );
    }
    verdicts.sort();
    Ok((
        drafts
            .into_iter()
            .filter(|(id, _)| !held.contains(id))
            .map(|(id, r)| (CommentId(id), r.map(CommentId)))
            .collect(),
        verdicts,
    ))
}

/// The studio's logged worksheet of a version (D38), in creation order, with the comment each
/// reopens, and the addressed comments of the version still unchecked.
pub async fn logged_batch(
    conn: &mut PgConnection,
    version: VersionId,
) -> Result<(Vec<(CommentId, Option<CommentId>)>, Vec<CommentId>), sqlx::Error> {
    let logged: Vec<(Uuid, Option<Uuid>)> = sqlx::query_as(
        "select id, reopens_comment_id from app.comments \
         where version_id = $1 and side = 'client' and status = 'logged' and deleted_at is null \
         order by created_at, id",
    )
    .bind(version.as_uuid())
    .fetch_all(&mut *conn)
    .await?;
    let checkable: Vec<Uuid> = sqlx::query_scalar(
        "select id from app.comments where addressed_in_version_id = $1 and side = 'client' \
         and status = 'addressed' order by id",
    )
    .bind(version.as_uuid())
    .fetch_all(&mut *conn)
    .await?;
    Ok((
        logged
            .into_iter()
            .map(|(id, r)| (CommentId(id), r.map(CommentId)))
            .collect(),
        checkable.into_iter().map(CommentId).collect(),
    ))
}

// ---------------------------------------------------------------------------------------------
// Send (Concurrency rule 3)
// ---------------------------------------------------------------------------------------------

/// A client's Send feedback (D2–D9). Refusals: `nothing_to_send`, `cannot_send`,
/// `extra_round_needs_lead`, `cannot_approve`, `item_not_in_version`, `not_current_review`,
/// `review_approved`, `project_archived`, `not_shown` (a chosen draft the dialog did not show),
/// `pending_comments` (the approvals would complete the review while drafts are left out),
/// `not_your_comments` (someone who may not approve chose a colleague's comment, UX review 12.2).
pub async fn send(
    conn: &mut PgConnection,
    project: ProjectId,
    by: UserId,
    powers: ClientPowers,
    input: &SendInput,
    now: DateTime<Utc>,
) -> Result<SendOutcome, sqlx::Error> {
    let version = input.version;
    let Some(t) = lock_target(conn, project, version, false).await? else {
        return Ok(SendOutcome::NotFound);
    };
    let now = crate::history::after_lock(conn, project, now).await?;
    let Some(facts) = review_facts(conn, version).await? else {
        return Ok(SendOutcome::NotFound);
    };
    if let Err(code) = client_may_comment(&facts) {
        return Ok(SendOutcome::Refused(code));
    }
    // The caller's power is checked before the batch (PERM-5): someone who may not send never
    // learns, or is told to retry against, what the senders hold.
    if (!input.expected_drafts.is_empty() || !input.expected_verdicts.is_empty()) && !powers.send {
        return Ok(SendOutcome::Refused("cannot_send"));
    }
    if !input.approve_items.is_empty() && !powers.approve {
        return Ok(SendOutcome::Refused("cannot_approve"));
    }
    let (drafts, verdicts) = if powers.send {
        client_batch(conn, version).await?
    } else {
        (Vec::new(), Vec::new())
    };
    let draft_ids: Vec<CommentId> = drafts.iter().map(|(id, _)| *id).collect();
    if set(&draft_ids) != set(&input.expected_drafts)
        || set(&verdicts) != set(&input.expected_verdicts)
    {
        return Ok(SendOutcome::BatchChanged {
            drafts: draft_ids,
            verdicts,
        });
    }
    // The chosen set (M4), checked against what was shown.
    let (drafts, left_out) = match &input.chosen {
        None => (drafts, false),
        Some(chosen) => {
            if chosen.iter().any(|c| !draft_ids.contains(c)) {
                return Ok(SendOutcome::Refused("not_shown"));
            }
            let kept: Vec<_> = drafts
                .into_iter()
                .filter(|(id, _)| chosen.contains(id))
                .collect();
            let left = kept.len() < draft_ids.len();
            (kept, left)
        }
    };
    // UX review 12.2: "Anyone at the client" lets every member send feedback, meaning their
    // own. Sending a colleague's comments, or the lead's checks, is the lead's to do: someone
    // who may not approve sends only the comments they wrote themselves.
    let verdicts = if powers.approve { verdicts } else { Vec::new() };
    if !powers.approve && !drafts.is_empty() {
        let ids: Vec<Uuid> = drafts.iter().map(|(id, _)| id.as_uuid()).collect();
        let others: i64 = sqlx::query_scalar(
            "select count(*) from app.comments where id = any($1) and author_id <> $2",
        )
        .bind(&ids)
        .bind(by.as_uuid())
        .fetch_one(&mut *conn)
        .await?;
        if others > 0 {
            return Ok(SendOutcome::Refused("not_your_comments"));
        }
    }
    if drafts.is_empty() && verdicts.is_empty() && input.approve_items.is_empty() {
        return Ok(SendOutcome::Refused("nothing_to_send"));
    }
    let approvals =
        match approvals_to_write(conn, t.milestone, version, &input.approve_items).await? {
            Ok(a) => a,
            Err(code) => return Ok(SendOutcome::Refused(code)),
        };
    let round = if drafts.is_empty() {
        RoundPlan::None
    } else {
        // Owner answer 1: decided here, under the project lock every assignment, status action,
        // done mark and new version takes too.
        let open = joinable_round(conn, version).await?;
        // Adding to an extra round needs what asking for one needed (D6).
        let kind = match open {
            Some(o) if o.extra => SendKind::Extra,
            Some(_) => SendKind::Included,
            None => {
                let (used, limit) = used_and_limit(conn, project, Some(t.milestone)).await?;
                next_send(used, limit)
            }
        };
        if let Err(code) = may_send(&powers, kind) {
            return Ok(SendOutcome::Refused(code));
        }
        // CLIENT-8 (coordinator ruling): while an extra round waits for the studio, no
        // further round can be sent on the version.
        if let Err(code) = domain::review::may_send_round(&facts) {
            return Ok(SendOutcome::Refused(code));
        }
        let joins = open.map(|o| o.number);
        if input.expected_join.is_some() && input.expected_join != joins {
            return Ok(SendOutcome::RoundChanged { joins });
        }
        match open {
            Some(o) => RoundPlan::Join(o),
            None => RoundPlan::New {
                extra: kind == SendKind::Extra,
            },
        }
    };
    // C-5 (coordinator ruling): one send may not both send comments and complete the review
    // (the comments would be left open on an approved review). The comments go first, or the
    // approval waits for the studio's answer.
    if (round != RoundPlan::None || left_out)
        && !approvals.is_empty()
        && would_complete(conn, t.milestone, version, &approvals).await?
    {
        return Ok(SendOutcome::Refused(if left_out {
            "pending_comments"
        } else {
            "send_comments_first"
        }));
    }
    let plan = SendPlan {
        project,
        version,
        by,
        who: Who::Client,
        t,
        comments: drafts,
        verdicts,
        approvals,
        round,
        now,
        notes: false,
    };
    allowing_review_write(conn, async |c| write_send(c, &plan).await).await
}

/// A round recorded on the client's behalf (D38): the logged comments become the round's
/// comments, `checks` (verified ones) are applied, items approved, all linked to one `round`
/// record inserted before the round. It counts like any round and becomes an extra round at
/// the limit with a recorded request (D6). The caller holds `client_decision.record` and
/// validated the agreement. Refusals: `nothing_to_record`, `not_addressed` (a check on a
/// comment that is not checkable), `item_not_in_version`, `not_current_review`,
/// `review_approved`, `project_archived`.
pub async fn record_feedback(
    conn: &mut PgConnection,
    project: ProjectId,
    recorder: UserId,
    agreement: &Agreement,
    input: &RecordInput,
    now: DateTime<Utc>,
) -> Result<SendOutcome, sqlx::Error> {
    let version = input.version;
    let Some(t) = lock_target(conn, project, version, true).await? else {
        return Ok(SendOutcome::NotFound);
    };
    let now = crate::history::after_lock(conn, project, now).await?;
    let Some(facts) = review_facts(conn, version).await? else {
        return Ok(SendOutcome::NotFound);
    };
    if let Err(code) = domain::review::studio_may_log(&facts) {
        return Ok(SendOutcome::Refused(code));
    }
    let (logged, checkable) = logged_batch(conn, version).await?;
    let logged_ids: Vec<CommentId> = logged.iter().map(|(id, _)| *id).collect();
    if set(&logged_ids) != set(&input.expected_logged)
        || set(&checkable) != set(&input.expected_verdicts)
    {
        return Ok(SendOutcome::BatchChanged {
            drafts: logged_ids,
            verdicts: checkable,
        });
    }
    let mut verdicts: Vec<CommentId> = Vec::new();
    for (id, verified) in &input.verdicts {
        if !checkable.contains(id) {
            return Ok(SendOutcome::Refused("not_addressed"));
        }
        if *verified && !verdicts.contains(id) {
            verdicts.push(*id);
        }
    }
    let approvals =
        match approvals_to_write(conn, t.milestone, version, &input.approve_items).await? {
            Ok(a) => a,
            Err(code) => return Ok(SendOutcome::Refused(code)),
        };
    // P-2 (fix round A): an answer without logged comments (checks or item approvals only) is
    // recorded as the client's own send of that shape would be: no round.
    if logged.is_empty() && verdicts.is_empty() && approvals.is_empty() {
        return Ok(SendOutcome::Refused("nothing_to_record"));
    }
    let round = if logged.is_empty() {
        RoundPlan::None
    } else {
        let (used, limit) = used_and_limit(conn, project, Some(t.milestone)).await?;
        RoundPlan::New {
            extra: next_send(used, limit) == SendKind::Extra,
        }
    };
    let plan = SendPlan {
        project,
        version,
        by: recorder,
        who: Who::Record(agreement),
        t,
        comments: logged,
        verdicts,
        approvals,
        round,
        now,
        notes: false,
    };
    write_send(conn, &plan).await
}

// ---------------------------------------------------------------------------------------------
// Approve (Concurrency rule 4)
// ---------------------------------------------------------------------------------------------

/// Approve every item of the current review version, the client's way (D17). The caller holds
/// `version.approve`. Refusals: `pending_comments` (sendable drafts exist), `review_approved`
/// (already complete: idempotent), `not_current_review`, `project_archived`.
pub async fn approve_version(
    conn: &mut PgConnection,
    project: ProjectId,
    by: UserId,
    version: VersionId,
    now: DateTime<Utc>,
) -> Result<ApproveOutcome, sqlx::Error> {
    approve_inner(conn, project, by, version, None, now).await
}

/// Approve the whole version for the client (D39): no `pending_comments` refusal (the client's
/// word outside the portal is the decision; their drafts stay drafts and can no longer be
/// sent). One `approval` record of the version, inserted first. Answers the outcome and whether
/// the client had started reviewing the version before this approval ([`client_started`], read
/// under the project lock before anything is written).
pub async fn record_approval(
    conn: &mut PgConnection,
    project: ProjectId,
    recorder: UserId,
    agreement: &Agreement,
    version: VersionId,
    now: DateTime<Utc>,
) -> Result<(ApproveOutcome, bool), sqlx::Error> {
    if lock_media_project(conn, project).await?.is_none() {
        return Ok((ApproveOutcome::NotFound, false));
    }
    let now = crate::history::after_lock(conn, project, now).await?;
    let before = client_started(conn, version).await?;
    let o = approve_inner(conn, project, recorder, version, Some(agreement), now).await?;
    let started = matches!(o, ApproveOutcome::Approved { .. }) && before;
    Ok((o, started))
}

/// The unsent client comments of `version` by author, for a person about to record an approval
/// (critique M1): names and counts, never text (`app.client_unsent`).
pub async fn client_unsent(
    conn: &mut PgConnection,
    version: VersionId,
) -> Result<Vec<(String, i64)>, sqlx::Error> {
    sqlx::query_as("select name, n from app.client_unsent($1)")
        .bind(version.as_uuid())
        .fetch_all(conn)
        .await
}

/// What the studio may know of the client having started on a version (D24 signal, one bit):
/// a client draft, an unsent check, a round or an approval on it, recorded ones included
/// (`app.client_review_started`, migration 0023; it reads drafts and checks for the studio
/// without exposing them).
pub async fn client_started(
    conn: &mut PgConnection,
    version: VersionId,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar("select app.client_review_started($1)")
        .bind(version.as_uuid())
        .fetch_one(conn)
        .await
}

/// D7 (owner decision, 16 Dec 2026): "Approve with these notes (no new round)". The team's
/// unsent comments (`expected`: every draft the dialog showed) go to the studio as notes, in the
/// open round when there is one, else in a new round that is not counted; then the version is
/// approved as [`approve_version`] does, in the same transaction. The caller holds
/// `version.approve` and `send` (its powers). Refusals: those of a send and of an approval, and
/// `batch_changed` when the drafts are not the ones shown.
pub async fn approve_with_notes(
    conn: &mut PgConnection,
    project: ProjectId,
    by: UserId,
    powers: ClientPowers,
    version: VersionId,
    expected: &[CommentId],
    now: DateTime<Utc>,
) -> Result<ApproveOutcome, sqlx::Error> {
    if !powers.send || !powers.approve {
        return Ok(ApproveOutcome::Refused("cannot_send"));
    }
    let Some(t) = lock_target(conn, project, version, false).await? else {
        return Ok(ApproveOutcome::NotFound);
    };
    let now = crate::history::after_lock(conn, project, now).await?;
    let Some(facts) = review_facts(conn, version).await? else {
        return Ok(ApproveOutcome::NotFound);
    };
    if let Err(code) = client_may_comment(&facts) {
        return Ok(ApproveOutcome::Refused(code));
    }
    let (drafts, verdicts) = client_batch(conn, version).await?;
    let ids: Vec<CommentId> = drafts.iter().map(|(id, _)| *id).collect();
    if set(&ids) != set(expected) {
        return Ok(ApproveOutcome::Refused("batch_changed"));
    }
    if !drafts.is_empty() {
        if let Err(code) = domain::review::may_send_round(&facts) {
            return Ok(ApproveOutcome::Refused(code));
        }
        let round = match joinable_round(conn, version).await? {
            Some(open) => RoundPlan::Join(open),
            None => RoundPlan::New { extra: false },
        };
        let plan = SendPlan {
            project,
            version,
            by,
            who: Who::Client,
            t,
            comments: drafts,
            verdicts,
            approvals: Vec::new(),
            round,
            now,
            notes: true,
        };
        if let SendOutcome::Refused(code) =
            allowing_review_write(conn, async |c| write_send(c, &plan).await).await?
        {
            return Ok(ApproveOutcome::Refused(code));
        }
    }
    approve_inner(conn, project, by, version, None, now).await
}

async fn approve_inner(
    conn: &mut PgConnection,
    project: ProjectId,
    by: UserId,
    version: VersionId,
    agreement: Option<&Agreement>,
    now: DateTime<Utc>,
) -> Result<ApproveOutcome, sqlx::Error> {
    let Some(t) = lock_target(conn, project, version, agreement.is_some()).await? else {
        return Ok(ApproveOutcome::NotFound);
    };
    let now = crate::history::after_lock(conn, project, now).await?;
    let Some(facts) = review_facts(conn, version).await? else {
        return Ok(ApproveOutcome::NotFound);
    };
    if let Err(code) = client_may_comment(&facts) {
        return Ok(ApproveOutcome::Refused(code));
    }
    if agreement.is_none() {
        let (drafts, _) = client_batch(conn, version).await?;
        if !drafts.is_empty() {
            return Ok(ApproveOutcome::Refused("pending_comments"));
        }
    }
    let items = items_of(conn, version).await?;
    let wanted: Vec<VersionItemId> = items.iter().map(|(i, _, _)| *i).collect();
    let approvals = match approvals_to_write(conn, t.milestone, version, &wanted).await? {
        Ok(a) => a,
        Err(code) => return Ok(ApproveOutcome::Refused(code)),
    };
    let client = agreement.is_none();
    let write = async |c: &mut PgConnection| -> Result<ApproveOutcome, sqlx::Error> {
        let record_id = match agreement {
            Some(a) => Some(
                on_behalf::insert(
                    c,
                    project,
                    SubjectKind::Approval,
                    version.as_uuid(),
                    a,
                    by,
                    now,
                )
                .await?,
            ),
            None => None,
        };
        if record_id.is_some() {
            set_recording(c, record_id).await?;
        }
        for (_, slot, file) in &approvals {
            sqlx::query(
                "insert into app.approvals (id, studio_id, project_id, milestone_id, version_id, \
                 slot_id, file_id, round_id, approved_by, approved_at, on_behalf_id) \
                 values ($1, $2, $3, $4, $5, $6, $7, null, $8, $9, $10)",
            )
            .bind(ApprovalId::new().as_uuid())
            .bind(t.studio.as_uuid())
            .bind(project.as_uuid())
            .bind(t.milestone.as_uuid())
            .bind(version.as_uuid())
            .bind(slot.as_uuid())
            .bind(file.as_uuid())
            .bind(by.as_uuid())
            .bind(now)
            .bind(record_id.map(|r| r.as_uuid()))
            .execute(&mut *c)
            .await?;
        }
        verify_all_addressed(c, client, version, now).await?;
        let arrived = match agreement {
            Some(a) => a.agreed_on,
            None => client_day(c, now).await?,
        };
        if let Some(due) = t.feedback_due_on {
            crate::delay_flags::create_auto(
                c,
                project,
                t.milestone,
                version,
                due,
                arrived,
                !client,
                now,
            )
            .await?;
        }
        let n = i32::try_from(approvals.len()).unwrap_or(i32::MAX);
        history::append(
            c,
            project,
            &NewHistory {
                kind: HistoryKind::VersionApproved,
                actor_side: if client { Side::Client } else { Side::Studio },
                actor: by,
                on_behalf: record_id,
                subject: version.as_uuid(),
                happened_on: arrived,
                facts: json!({
                    "milestone_name": t.milestone_name,
                    "version_client_number": t.client_number,
                    "items_approved": n,
                }),
            },
            now,
        )
        .await?;
        let mut data = json!({
            "project": project, "milestone": t.milestone, "items_approved": n,
            "items": approvals.iter().map(|(i, _, _)| *i).collect::<Vec<_>>(),
        });
        if let (Some(r), Some(a), Some(o)) = (record_id, agreement, data.as_object_mut()) {
            o.insert("on_behalf".into(), on_behalf::audit_value(r, a));
        }
        record(
            c,
            audit_entry(
                by,
                "version.approved",
                "version",
                version.as_uuid(),
                data,
                now,
            ),
        )
        .await?;
        let done = if all_items_approved(c, t.milestone).await? {
            apply_review_status(c, t.milestone, ReviewEvent::Completed, by, now).await?;
            close_extra_on_approval(c, project, t.milestone, by, now).await?;
            true
        } else {
            false
        };
        if record_id.is_some() {
            set_recording(c, None).await?;
        }
        Ok(ApproveOutcome::Approved {
            milestone_done: done,
        })
    };
    if client {
        allowing_review_write(conn, write).await
    } else {
        write(conn).await
    }
}

// ---------------------------------------------------------------------------------------------
// Not counted, reads
// ---------------------------------------------------------------------------------------------

/// Mark a round not counted with a reason (D4; any round, logged ones included, D38). One way:
/// `already_not_counted`; the reason: `note_required` | `note_too_long`. Audited before/after.
/// The caller holds `round.mark_not_counted`.
pub async fn mark_not_counted(
    conn: &mut PgConnection,
    project: ProjectId,
    round: RoundId,
    reason: &str,
    by: UserId,
    now: DateTime<Utc>,
) -> Result<Outcome<()>, sqlx::Error> {
    if lock_media_project(conn, project).await?.is_none() {
        return Ok(Outcome::NotFound);
    }
    let now = crate::history::after_lock(conn, project, now).await?;
    let row: Option<(bool, i32)> = sqlx::query_as(
        "select counted, number from app.rounds where id = $1 and project_id = $2 for update",
    )
    .bind(round.as_uuid())
    .bind(project.as_uuid())
    .fetch_optional(&mut *conn)
    .await?;
    let Some((counted, number)) = row else {
        return Ok(Outcome::NotFound);
    };
    let reason = match validate_note(reason) {
        Ok(r) => r,
        Err(code) => return Ok(Outcome::Refused(code)),
    };
    if !counted {
        return Ok(Outcome::Refused("already_not_counted"));
    }
    sqlx::query(
        "update app.rounds set counted = false, not_counted_reason = $2, not_counted_by = $3, \
         not_counted_at = $4 where id = $1",
    )
    .bind(round.as_uuid())
    .bind(&reason)
    .bind(by.as_uuid())
    .bind(now)
    .execute(&mut *conn)
    .await?;
    record(
        conn,
        audit_entry(
            by,
            "round.not_counted",
            "round",
            round.as_uuid(),
            json!({
                "project": project, "number": number,
                "before": { "counted": true },
                "after": { "counted": false, "reason": reason },
            }),
            now,
        ),
    )
    .await?;
    Ok(Outcome::Done(()))
}

/// Every round of the project the caller can see, oldest first.
pub async fn list(
    conn: &mut PgConnection,
    project: ProjectId,
) -> Result<Vec<RoundRow>, sqlx::Error> {
    use sqlx::Row;
    let rows = sqlx::query(
        "select r.id, r.number, r.milestone_id, m.name as milestone_name, r.version_id, \
         v.number as version_number, v.client_number, r.extra, q.status as q_status, \
         q.id as q_id, r.counted, r.not_counted_reason, r.sent_by, u.display_name, \
         r.sent_at, r.feedback_due_on, r.arrived_on, \
         r.comment_count + coalesce((select sum(x.comment_count) from app.round_additions x \
             where x.round_id = r.id), 0)::int as comment_count, \
         r.approved_count + coalesce((select sum(x.approved_count) from app.round_additions x \
             where x.round_id = r.id), 0)::int as approved_count, \
         r.on_behalf_id \
         from app.rounds r \
         join app.milestones m on m.id = r.milestone_id \
         join app.versions v on v.id = r.version_id \
         left join app.approval_requests q on q.round_id = r.id \
         left join app.users u on u.id = r.sent_by \
         where r.project_id = $1 order by r.number",
    )
    .bind(project.as_uuid())
    .fetch_all(&mut *conn)
    .await?;
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        let record_id: Option<Uuid> = row.try_get("on_behalf_id")?;
        let on_behalf = match record_id {
            Some(r) => on_behalf::get(conn, OnBehalfId(r)).await?,
            None => None,
        };
        let q_status: Option<String> = row.try_get("q_status")?;
        out.push(RoundRow {
            id: RoundId(row.try_get("id")?),
            number: row.try_get("number")?,
            milestone_id: MilestoneId(row.try_get("milestone_id")?),
            milestone_name: row.try_get("milestone_name")?,
            version_id: VersionId(row.try_get("version_id")?),
            version_number: row.try_get("version_number")?,
            version_client_number: row.try_get::<Option<i32>, _>("client_number")?.unwrap_or(0),
            extra: row.try_get("extra")?,
            extra_status: q_status.as_deref().and_then(ApprovalStatus::parse),
            extra_request_id: row
                .try_get::<Option<Uuid>, _>("q_id")?
                .map(ApprovalRequestId),
            counted: row.try_get("counted")?,
            not_counted_reason: row.try_get("not_counted_reason")?,
            sent_by: UserId(row.try_get("sent_by")?),
            sent_by_name: row
                .try_get::<Option<String>, _>("display_name")?
                .unwrap_or_default(),
            sent_by_side: if record_id.is_some() {
                Side::Studio
            } else {
                Side::Client
            },
            on_behalf,
            sent_at: row.try_get("sent_at")?,
            feedback_due_on: row.try_get("feedback_due_on")?,
            arrived_on: row.try_get("arrived_on")?,
            comment_count: row.try_get("comment_count")?,
            approved_count: row.try_get("approved_count")?,
        });
    }
    Ok(out)
}

/// `(rounds used, approved extra rounds)` of the project, or of the one `step` (D4: used =
/// counted rounds; extra = counted extra rounds whose request was approved).
pub async fn counts(
    conn: &mut PgConnection,
    project: ProjectId,
    step: Option<MilestoneId>,
) -> Result<(u32, u32), sqlx::Error> {
    let (used, extra): (i64, i64) = sqlx::query_as(
        "select count(*) filter (where r.counted), \
                count(*) filter (where r.counted and r.extra and q.status = 'approved') \
         from app.rounds r left join app.approval_requests q on q.round_id = r.id \
         where r.project_id = $1 and ($2::uuid is null or r.milestone_id = $2)",
    )
    .bind(project.as_uuid())
    .bind(step.map(|m| m.as_uuid()))
    .fetch_one(conn)
    .await?;
    Ok((
        u32::try_from(used).unwrap_or(u32::MAX),
        u32::try_from(extra).unwrap_or(u32::MAX),
    ))
}

/// The next round as the client reads it before sending: `(rounds used + 1, limit, kind)`, on
/// `step` when each review step has its own rounds (0125).
pub async fn next_round(
    conn: &mut PgConnection,
    project: ProjectId,
    step: Option<MilestoneId>,
) -> Result<(u32, u32, SendKind), sqlx::Error> {
    let (used, limit) = used_and_limit(conn, project, step).await?;
    Ok((used.saturating_add(1), limit, next_send(used, limit)))
}
