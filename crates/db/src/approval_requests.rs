//! Extra-round requests and the open requests of both kinds (Plan 4 Slice B; D6, D7).
//!
//! An extra round (a send at or past the round limit) waits here for a Lead. The decision goes
//! through the one approval primitive (`domain::approval::{decider_ok, decide}`): approving
//! keeps the round counted and frees its comments for work; declining needs a reason, marks
//! the round not counted ("Extra round not accepted: {note}") and closes its open comments as
//! `not_changing` with the same reason, which the client reads.

use chrono::{DateTime, Utc};
use domain::approval::{ApprovalStatus, Decision, RequestKind, decide, decider_ok};
use domain::ids::{ApprovalRequestId, CommentId, ProjectId, RoundId, UserId};
use domain::principal::Side;
use domain::review::validate_note;
use serde_json::json;
use sqlx::PgConnection;
use uuid::Uuid;

use crate::audit::record;
use crate::history::{self, HistoryKind, NewHistory};
use crate::versions::{audit_entry, lock_media_project};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DecideOutcome {
    Approved,
    Declined,
    Refused(&'static str),
    NotFound,
}

/// The reason a declined extra round's round and comments carry.
pub fn decline_reason(note: &str) -> String {
    format!("Extra round not accepted: {note}")
}

/// Decide an extra-round request (D6) as the studio (the caller holds `extra_round.decide`).
/// Refusals: `already_decided`, `note_required` (decline without a reason), `note_too_long`.
/// Audited (`extra_round.approved|declined`, before/after) with a history row
/// `extra_round_decided`.
pub async fn decide_extra(
    conn: &mut PgConnection,
    project: ProjectId,
    request: ApprovalRequestId,
    d: Decision,
    note: Option<&str>,
    by: UserId,
    now: DateTime<Utc>,
) -> Result<DecideOutcome, sqlx::Error> {
    if lock_media_project(conn, project).await?.is_none() {
        return Ok(DecideOutcome::NotFound);
    }
    let now = crate::history::after_lock(conn, project, now).await?;
    type Row = (String, Uuid, i32, bool, String, Option<i32>);
    let row: Option<Row> = sqlx::query_as(
        "select q.status, r.id, r.number, r.counted, m.name, v.client_number \
         from app.approval_requests q \
         join app.rounds r on r.id = q.round_id \
         join app.milestones m on m.id = r.milestone_id \
         join app.versions v on v.id = r.version_id \
         where q.id = $1 and q.project_id = $2 and q.kind = 'extra_round' \
         for update of q",
    )
    .bind(request.as_uuid())
    .bind(project.as_uuid())
    .fetch_optional(&mut *conn)
    .await?;
    let Some((status, round, number, counted, milestone_name, client_number)) = row else {
        return Ok(DecideOutcome::NotFound);
    };
    if let Err(code) = decider_ok(RequestKind::ExtraRound, Side::Studio, false) {
        return Ok(DecideOutcome::Refused(code));
    }
    let status = ApprovalStatus::parse(&status).unwrap_or(ApprovalStatus::Withdrawn);
    let note = match note.map(str::trim).filter(|n| !n.is_empty()) {
        Some(n) => match validate_note(n) {
            Ok(n) => Some(n),
            Err(code) => return Ok(DecideOutcome::Refused(code)),
        },
        None => None,
    };
    let next = match decide(status, RequestKind::ExtraRound, d, note.as_deref()) {
        Ok(s) => s,
        Err(code) => return Ok(DecideOutcome::Refused(code)),
    };
    sqlx::query(
        "update app.approval_requests set status = $2, decided_by = $3, decided_at = $4, \
         decision_note = $5 where id = $1",
    )
    .bind(request.as_uuid())
    .bind(next.as_str())
    .bind(by.as_uuid())
    .bind(now)
    .bind(note.as_deref())
    .execute(&mut *conn)
    .await?;
    let mut closed: Vec<Uuid> = Vec::new();
    let mut unticked: u64 = 0;
    if next == ApprovalStatus::Declined {
        let reason = decline_reason(note.as_deref().unwrap_or_default());
        if counted {
            sqlx::query(
                "update app.rounds set counted = false, not_counted_reason = $2, \
                 not_counted_by = $3, not_counted_at = $4 where id = $1",
            )
            .bind(round)
            .bind(&reason)
            .bind(by.as_uuid())
            .bind(now)
            .execute(&mut *conn)
            .await?;
        }
        // Comments, ordered by id (lock order rule 1).
        closed = sqlx::query_scalar(
            "select id from app.comments where round_id = $1 and side = 'client' \
             and status in ('open', 'in_progress', 'reopened') order by id for update",
        )
        .bind(round)
        .fetch_all(&mut *conn)
        .await?;
        sqlx::query(
            "update app.comments set status = 'not_changing', not_changing_reason = $2, \
             updated_at = $3 where id = any($1)",
        )
        .bind(&closed)
        .bind(&reason)
        .bind(now)
        .execute(&mut *conn)
        .await?;
        // C-4 (fix round A): a declined round's comments are not changing, so no version
        // addresses them: their ticks go too.
        unticked = sqlx::query("delete from app.comment_addresses where comment_id = any($1)")
            .bind(&closed)
            .execute(&mut *conn)
            .await?
            .rows_affected();
    }
    if next == ApprovalStatus::Approved {
        crate::rounds::auto_assign(conn, domain::ids::RoundId(round), now).await?;
    }
    let decision = if next == ApprovalStatus::Approved {
        "approved"
    } else {
        "declined"
    };
    let mut facts = json!({
        "milestone_name": milestone_name,
        "version_client_number": client_number,
        "round": number,
        "decision": decision,
    });
    if let (Some(n), Some(o)) = (&note, facts.as_object_mut()) {
        o.insert("reason".into(), json!(n));
    }
    history::append(
        conn,
        project,
        &NewHistory {
            kind: HistoryKind::ExtraRoundDecided,
            actor_side: Side::Studio,
            actor: by,
            on_behalf: None,
            subject: request.as_uuid(),
            happened_on: domain::planning::today_ist(now),
            facts,
        },
        now,
    )
    .await?;
    record(
        conn,
        audit_entry(
            by,
            if next == ApprovalStatus::Approved {
                "extra_round.approved"
            } else {
                "extra_round.declined"
            },
            "approval_request",
            request.as_uuid(),
            json!({
                "project": project,
                "round": round,
                "number": number,
                "note": note,
                "comments_closed": closed,
                "ticks_removed": unticked,
                "before": { "status": "pending", "counted": counted },
                "after": {
                    "status": next.as_str(),
                    "counted": counted && next == ApprovalStatus::Approved,
                },
            }),
            now,
        ),
    )
    .await?;
    Ok(if next == ApprovalStatus::Approved {
        DecideOutcome::Approved
    } else {
        DecideOutcome::Declined
    })
}

/// One open request (D7), as `app.open_requests` shows it to the caller.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenRequest {
    pub id: Uuid,
    pub kind: RequestKind,
    pub decider: Side,
    pub requested_at: DateTime<Utc>,
    /// A client-safe line: "Extra round 4 · Layout review" / "Date change · Layout review".
    pub label: String,
    /// The round of an extra-round request.
    pub round_id: Option<RoundId>,
    pub round_number: Option<i32>,
}

/// Every open request of the project the caller can see, oldest first.
pub async fn list_open(
    conn: &mut PgConnection,
    project: ProjectId,
) -> Result<Vec<OpenRequest>, sqlx::Error> {
    type Raw = (
        Uuid,
        String,
        String,
        DateTime<Utc>,
        Option<String>,
        Option<Uuid>,
        Option<i32>,
        Option<String>,
    );
    let rows: Vec<Raw> = sqlx::query_as(
        "select o.id, o.kind, o.decider_side, o.requested_at, d.milestone_name, r.id, r.number, \
                m.name \
         from app.open_requests o \
         left join app.date_change_requests d on d.id = o.id \
         left join app.approval_requests q on q.id = o.id \
         left join app.rounds r on r.id = q.round_id \
         left join app.milestones m on m.id = r.milestone_id \
         where o.project_id = $1 order by o.requested_at, o.id",
    )
    .bind(project.as_uuid())
    .fetch_all(conn)
    .await?;
    Ok(rows
        .into_iter()
        .filter_map(
            |(id, kind, side, at, date_name, round, number, round_milestone)| {
                let kind = RequestKind::parse(&kind)?;
                let label = match kind {
                    RequestKind::ExtraRound => format!(
                        "Extra round {} · {}",
                        number.unwrap_or_default(),
                        round_milestone.unwrap_or_default()
                    ),
                    _ => format!("Date change · {}", date_name.unwrap_or_default()),
                };
                Some(OpenRequest {
                    id,
                    kind,
                    decider: if side == "studio" {
                        Side::Studio
                    } else {
                        Side::Client
                    },
                    requested_at: at,
                    label,
                    round_id: round.map(RoundId),
                    round_number: number,
                })
            },
        )
        .collect())
}

/// Whether the comment belongs to a round whose extra-round request is pending (D6: work waits;
/// Slice E refuses `extra_round_pending`).
pub async fn pending_for_comment(
    conn: &mut PgConnection,
    comment: CommentId,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "select exists (select 1 from app.comments c \
                        join app.approval_requests q on q.round_id = c.round_id \
                        where c.id = $1 and q.status = 'pending')",
    )
    .bind(comment.as_uuid())
    .fetch_one(conn)
    .await
}

/// The project of a request the caller can see (route checks before the decision).
pub async fn project_of(
    conn: &mut PgConnection,
    request: ApprovalRequestId,
) -> Result<Option<ProjectId>, sqlx::Error> {
    let p: Option<Uuid> =
        sqlx::query_scalar("select project_id from app.approval_requests where id = $1")
            .bind(request.as_uuid())
            .fetch_optional(conn)
            .await?;
    Ok(p.map(ProjectId))
}
