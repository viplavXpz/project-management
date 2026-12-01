//! Review state per milestone, client-held reviews for planning facts, release facts (D18-D23).
//!
//! Reads only: every function runs in the caller's RLS context (`with_user`), so a client sees
//! the review of shared versions and its own drafts, and a studio context never reads a draft
//! (drafts are counted for client callers only).

use std::collections::HashMap;

use chrono::{DateTime, NaiveDate, Utc};
use domain::ids::{MilestoneId, OnBehalfId, ProjectId, VersionId};
use domain::planning::{ClientReview, MilestoneKind, WorkStatus, today_ist};
use domain::principal::Side;
use domain::review::{FinalReview, ReleaseFacts, ReviewState, review_state};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::on_behalf::{self, OnBehalfRow};
use crate::review_core::{current_review_version, is_complete, review_facts};

/// The review of one client-facing milestone (a review milestone, or the Delivery milestone,
/// whose review is the final review when it has one, D23).
#[derive(Debug, Clone, PartialEq)]
pub struct MilestoneReview {
    pub milestone_id: MilestoneId,
    pub milestone_name: String,
    pub milestone_kind: MilestoneKind,
    pub milestone_status: WorkStatus,
    pub position: i32,
    /// The latest shared review version (D10).
    pub current_version: Option<VersionId>,
    /// Its client number ("Version 3").
    pub client_number: Option<i32>,
    pub state: ReviewState,
    /// The IST day the current version was first shared ("With client since").
    pub with_client_since: Option<NaiveDate>,
    pub feedback_due_on: Option<NaiveDate>,
    pub items_total: u32,
    pub items_approved: u32,
    /// Comments the current version addresses, and how many the client checked.
    pub addressed_total: u32,
    pub addressed_checked: u32,
    /// Client drafts on the current version: client callers only; always 0 for the studio.
    pub drafts: u32,
    /// The project-wide number of the last round sent on the current version.
    pub last_round: Option<i32>,
    /// The day the review became complete: the agreed day for a recorded approval.
    pub approved_on: Option<NaiveDate>,
    /// The record, when the completing approval was recorded for the client (the API strips
    /// `recorded_by` for clients).
    pub approved_on_behalf: Option<OnBehalfRow>,
    /// When a Lead last reopened the review, and why. The studio always reads them; a client
    /// reads them while the review is reopened (P-8, fix round A: the client reads the reason in
    /// the project history too).
    pub reopened_at: Option<DateTime<Utc>>,
    pub reopen_reason: Option<String>,
    /// Reopened and not approved again yet (C-6, fix round A): the review takes comments again
    /// and does not read Approved.
    pub reopened: bool,
}

type MilestoneRaw = (
    Uuid,
    String,
    String,
    String,
    i32,
    Option<DateTime<Utc>>,
    Option<String>,
);

fn count(n: i64) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

/// The review of every review and Delivery milestone of `project` the caller can see, in plan
/// order. `side` is the caller's audience (drafts are counted for clients only).
pub async fn for_project(
    conn: &mut PgConnection,
    project: ProjectId,
    side: Side,
) -> Result<Vec<MilestoneReview>, sqlx::Error> {
    let rows: Vec<MilestoneRaw> = sqlx::query_as(
        "select id, name, kind, status, position, review_reopened_at, review_reopen_reason \
         from app.milestones where project_id = $1 and kind in ('review', 'delivery') \
         order by position, id",
    )
    .bind(project.as_uuid())
    .fetch_all(&mut *conn)
    .await?;
    let mut out = Vec::with_capacity(rows.len());
    for (id, name, kind, status, position, reopened_at, reopen_reason) in rows {
        let (Some(kind), Some(status)) = (MilestoneKind::parse(&kind), WorkStatus::parse(&status))
        else {
            continue;
        };
        let milestone = MilestoneId(id);
        let reopened =
            kind == MilestoneKind::Review && status != WorkStatus::Done && reopened_at.is_some();
        let mut r = MilestoneReview {
            milestone_id: milestone,
            milestone_name: name,
            milestone_kind: kind,
            milestone_status: status,
            position,
            current_version: None,
            client_number: None,
            state: ReviewState::NotShared,
            with_client_since: None,
            feedback_due_on: None,
            items_total: 0,
            items_approved: 0,
            addressed_total: 0,
            addressed_checked: 0,
            drafts: 0,
            last_round: None,
            approved_on: None,
            approved_on_behalf: None,
            reopened_at: if side == Side::Studio || reopened {
                reopened_at
            } else {
                None
            },
            reopen_reason: if side == Side::Studio || reopened {
                reopen_reason
            } else {
                None
            },
            reopened,
        };
        let Some(current) = current_review_version(conn, milestone).await? else {
            out.push(r);
            continue;
        };
        r.current_version = Some(current);
        if let Some(facts) = review_facts(conn, current).await? {
            r.state = review_state(&facts);
        }
        let (client_number, opened, due): (Option<i32>, Option<DateTime<Utc>>, Option<NaiveDate>) =
            sqlx::query_as(
                "select client_number, coalesce(review_opened_at, shared_at), feedback_due_on \
                 from app.versions where id = $1",
            )
            .bind(current.as_uuid())
            .fetch_one(&mut *conn)
            .await?;
        r.client_number = client_number;
        r.with_client_since = opened.map(today_ist);
        r.feedback_due_on = due;
        let (total, approved, addressed, checked, drafts, last_round): (
            i64,
            i64,
            i64,
            i64,
            i64,
            Option<i32>,
        ) = sqlx::query_as(
            "select (select count(*) from app.version_items where version_id = $1), \
                    (select count(*) from app.version_items vi where vi.version_id = $1 \
                       and exists (select 1 from app.approvals a where a.milestone_id = $2 \
                                   and a.slot_id = vi.slot_id and a.file_id = vi.file_id)), \
                    (select count(*) from app.comments where addressed_in_version_id = $1 \
                       and side = 'client'), \
                    (select count(*) from app.comments where addressed_in_version_id = $1 \
                       and side = 'client' and status in ('verified', 'reopened')), \
                    (select count(*) from app.comments where version_id = $1 \
                       and side = 'client' and status = 'pending' and deleted_at is null), \
                    (select max(number) from app.rounds where version_id = $1)",
        )
        .bind(current.as_uuid())
        .bind(milestone.as_uuid())
        .fetch_one(&mut *conn)
        .await?;
        r.items_total = count(total);
        r.items_approved = count(approved);
        r.addressed_total = count(addressed);
        r.addressed_checked = count(checked);
        r.drafts = if side == Side::Client {
            count(drafts)
        } else {
            0
        };
        r.last_round = last_round;
        if r.state == ReviewState::Approved {
            // The approval that completed it: the latest of the version's items.
            let last: Option<(DateTime<Utc>, Option<Uuid>)> = sqlx::query_as(
                "select a.approved_at, a.on_behalf_id from app.approvals a \
                 join app.version_items vi on vi.slot_id = a.slot_id and vi.file_id = a.file_id \
                 where vi.version_id = $1 and a.milestone_id = $2 \
                 order by a.approved_at desc, a.id desc limit 1",
            )
            .bind(current.as_uuid())
            .bind(milestone.as_uuid())
            .fetch_optional(&mut *conn)
            .await?;
            if let Some((at, record)) = last {
                let record = match record {
                    Some(id) => on_behalf::get(conn, OnBehalfId(id)).await?,
                    None => None,
                };
                r.approved_on = Some(record.as_ref().map_or(today_ist(at), |o| o.agreed_on));
                r.approved_on_behalf = record;
            }
        }
        out.push(r);
    }
    Ok(out)
}

/// The reviews the client currently holds, per project (D21): the current review version of a
/// review or Delivery milestone that is not done, not complete and has no round on it yet.
/// `feedback_due` is the version's `feedback_due_on` (D20), or the milestone's due date for a
/// version shared before it was stamped.
pub async fn client_reviews(
    conn: &mut PgConnection,
    project: Option<ProjectId>,
) -> Result<HashMap<Uuid, Vec<ClientReview>>, sqlx::Error> {
    let rows: Vec<(Uuid, i32, NaiveDate)> = sqlx::query_as(
        "with cur as ( \
             select distinct on (v.milestone_id) v.id, v.milestone_id, v.project_id, \
                    v.feedback_due_on \
             from app.versions v \
             where v.kind = 'review' and v.visibility = 'shared' and v.deleted_at is null \
               and ($1::uuid is null or v.project_id = $1) \
             order by v.milestone_id, v.client_number desc) \
         select cur.project_id, m.position, \
                coalesce(cur.feedback_due_on, m.agreed_date, m.planned_end) \
         from cur join app.milestones m on m.id = cur.milestone_id \
         where m.kind in ('review', 'delivery') and m.status <> 'done' \
           and not exists (select 1 from app.rounds r where r.version_id = cur.id) \
           and not app.review_complete(m.id) \
         order by cur.project_id, m.position",
    )
    .bind(project.map(|p| p.as_uuid()))
    .fetch_all(conn)
    .await?;
    let mut out: HashMap<Uuid, Vec<ClientReview>> = HashMap::new();
    for (project, position, feedback_due) in rows {
        out.entry(project).or_default().push(ClientReview {
            position,
            feedback_due,
        });
    }
    Ok(out)
}

/// `(rounds used, approved extra rounds)` per project (D4), for every project the caller sees
/// or only `project`.
pub async fn round_counts(
    conn: &mut PgConnection,
    project: Option<ProjectId>,
) -> Result<HashMap<Uuid, (u32, u32)>, sqlx::Error> {
    let rows: Vec<(Uuid, i64, i64)> = sqlx::query_as(
        "select r.project_id, count(*) filter (where r.counted), \
                count(*) filter (where r.counted and r.extra and q.status = 'approved') \
         from app.rounds r left join app.approval_requests q on q.round_id = r.id \
         where ($1::uuid is null or r.project_id = $1) group by r.project_id",
    )
    .bind(project.map(|p| p.as_uuid()))
    .fetch_all(conn)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(p, used, extra)| (p, (count(used), count(extra))))
        .collect())
}

/// What the release dialog and the refusal name: the final review's milestone and version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FinalReviewNames {
    pub milestone: MilestoneId,
    pub milestone_name: String,
    pub version: VersionId,
    pub version_client_number: i32,
}

/// D23: the final review of a release on the Delivery milestone `delivery`: that milestone's
/// review when it has an ever-shared review version, else the review of the last review
/// milestone (by position) that has one. Its version is the current review version (the latest
/// shared one), else the latest ever-shared one (then it is not complete). `None` when the
/// project has no review in the tool at all.
pub async fn release_facts(
    conn: &mut PgConnection,
    project: ProjectId,
    delivery: MilestoneId,
) -> Result<(ReleaseFacts, Option<FinalReviewNames>), sqlx::Error> {
    let chosen: Option<(Uuid, String)> = sqlx::query_as(
        "select m.id, m.name from app.milestones m \
         where m.project_id = $1 \
           and (m.id = $2 or m.kind = 'review') \
           and exists (select 1 from app.versions v where v.milestone_id = m.id \
                       and v.kind = 'review' and v.ever_shared and v.deleted_at is null) \
         order by (m.id = $2) desc, m.position desc, m.id desc limit 1",
    )
    .bind(project.as_uuid())
    .bind(delivery.as_uuid())
    .fetch_optional(&mut *conn)
    .await?;
    let Some((milestone, milestone_name)) = chosen else {
        return Ok((ReleaseFacts { final_review: None }, None));
    };
    let milestone = MilestoneId(milestone);
    let (version, client_number, current): (Uuid, Option<i32>, bool) = sqlx::query_as(
        "select id, client_number, visibility = 'shared' from app.versions \
         where milestone_id = $1 and kind = 'review' and ever_shared and deleted_at is null \
         order by (visibility = 'shared') desc, client_number desc limit 1",
    )
    .bind(milestone.as_uuid())
    .fetch_one(&mut *conn)
    .await?;
    let version = VersionId(version);
    let complete = current && is_complete(conn, milestone).await?;
    Ok((
        ReleaseFacts {
            final_review: Some(FinalReview {
                milestone,
                version,
                complete,
            }),
        },
        Some(FinalReviewNames {
            milestone,
            milestone_name,
            version,
            version_client_number: client_number.unwrap_or(0),
        }),
    ))
}
