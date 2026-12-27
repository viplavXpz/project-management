//! Review state per milestone, client-held reviews for planning facts, release facts (D18-D23).
//!
//! Reads only: every function runs in the caller's RLS context (`with_user`), so a client sees
//! the review of shared versions and its own drafts, and a studio context never reads a draft
//! (drafts are counted for client callers only).

use std::collections::HashMap;

use chrono::{DateTime, NaiveDate, Utc};
use domain::ids::{MilestoneId, ProjectId, VersionId};
use domain::needs_you::{review_due_on, review_waits};
use domain::planning::{ClientReview, MilestoneKind, WorkStatus, today_ist};
use domain::principal::Side;
use domain::review::{FinalReview, ReleaseFacts, ReviewFacts, ReviewState, review_state};
use sqlx::{PgConnection, Row};
use uuid::Uuid;

use crate::on_behalf::{self, OnBehalfRow};
use crate::review_core::is_complete;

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
    /// The instant behind `with_client_since` (Plan 6 C-1: was a reopen after it?).
    pub opened_at: Option<DateTime<Utc>>,
    /// While the client holds the review: the day their feedback is due, by the one rule
    /// (`domain::needs_you::review_due_on`, SPEC-3). Otherwise the day stamped at the share.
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
    /// The project is on hold (0126): the client still holds the review, and no day counts.
    pub on_hold: bool,
    /// Working days of the client's lateness on this version somebody already moved or kept the
    /// dates for (0127). Studio only: 0 for a client.
    pub decided_days: u32,
}

impl MilestoneReview {
    /// The reopen that started this version's wait afresh (gate C-1): only one after the version
    /// was put in front of the client (a version shared after the reopen is new by itself).
    pub fn fresh_reopen(&self) -> Option<DateTime<Utc>> {
        self.reopened_at
            .filter(|at| self.reopened && self.opened_at.is_none_or(|o| *at > o))
    }
}

impl MilestoneReview {
    /// The feedback day as people read it: none while the project is on hold, when the client's
    /// clock stands still (it moves by the paused days on resume).
    pub fn due_shown(&self) -> Option<NaiveDate> {
        self.feedback_due_on.filter(|_| !self.on_hold)
    }

    /// How many days the client's feedback is overdue while they hold the review (studio only).
    pub fn client_overdue_days(&self, today: NaiveDate) -> Option<i64> {
        (self.state == ReviewState::WithClient)
            .then_some(self.due_shown())
            .flatten()
            .map(|due| (today - due).num_days())
            .filter(|d| *d > 0)
    }
}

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
    Ok(for_projects(conn, &[project], side)
        .await?
        .remove(&project.as_uuid())
        .unwrap_or_default())
}

/// [`for_project`] for several projects at once, with a fixed number of statements (the milestones
/// with their current version and its counts in one, the completing approvals and their
/// on-behalf records in two more). The rules live here once: `for_project` is this with one id.
/// Projects the caller cannot see are absent from the map.
pub async fn for_projects(
    conn: &mut PgConnection,
    projects: &[ProjectId],
    side: Side,
) -> Result<HashMap<Uuid, Vec<MilestoneReview>>, sqlx::Error> {
    let ids: Vec<Uuid> = projects.iter().map(|p| p.as_uuid()).collect();
    let rows = sqlx::query(
        "select m.project_id, p.studio_id, m.id, m.name, m.kind, m.status, m.position, \
                m.review_reopened_at, m.review_reopen_reason, p.archived_at is not null as archived, \
                exists (select 1 from app.project_pauses pp where pp.project_id = p.id \
                          and pp.resumed_at is null) as on_hold, \
                (select coalesce(sum(ds.days), 0) from app.date_shifts ds \
                 where ds.project_id = p.id and ds.subject_id = v.id \
                   and ds.cause = 'client_late') as decided_days, \
                v.id as version_id, v.client_number, coalesce(v.review_opened_at, v.shared_at) as opened, \
                v.feedback_due_on, \
                (select count(*) from app.version_items where version_id = v.id) as items_total, \
                (select count(*) from app.version_items vi where vi.version_id = v.id \
                   and exists (select 1 from app.approvals a where a.milestone_id = m.id \
                               and a.slot_id = vi.slot_id and a.file_id = vi.file_id)) as items_approved, \
                (select count(*) from app.comments where addressed_in_version_id = v.id \
                   and side = 'client') as addressed_total, \
                (select count(*) from app.comments where addressed_in_version_id = v.id \
                   and side = 'client' and status in ('verified', 'reopened')) as addressed_checked, \
                (select count(*) from app.comments where version_id = v.id \
                   and side = 'client' and status = 'pending' and deleted_at is null) as drafts, \
                (select max(number) from app.rounds where version_id = v.id) as last_round, \
                (select count(*) from app.rounds r where r.version_id = v.id \
                   and (not (m.kind = 'review' and m.status <> 'done' and m.review_reopened_at is not null) \
                        or r.sent_at > m.review_reopened_at)) as sends, \
                exists (select 1 from app.approval_requests q join app.rounds r on r.id = q.round_id \
                        where r.version_id = v.id and q.status = 'pending') as extra_pending \
         from app.milestones m \
         join app.projects p on p.id = m.project_id \
         left join lateral ( \
             select id, client_number, review_opened_at, shared_at, feedback_due_on \
             from app.versions where milestone_id = m.id and kind = 'review' \
               and visibility = 'shared' and deleted_at is null \
             order by client_number desc limit 1) v on true \
         where m.project_id = any($1) and m.kind in ('review', 'delivery') \
         order by m.project_id, m.position, m.id",
    )
    .bind(&ids)
    .fetch_all(&mut *conn)
    .await?;

    // SPEC-3: due days run on the live calendar of each project's studio (one, except for the
    // notifier).
    let mut calendars: HashMap<Uuid, (Vec<chrono::Weekday>, Vec<NaiveDate>)> = HashMap::new();
    for row in &rows {
        if let std::collections::hash_map::Entry::Vacant(slot) =
            calendars.entry(row.try_get("studio_id")?)
        {
            let days = crate::calendar::working_days(&mut *conn, *slot.key()).await?;
            slot.insert(days);
        }
    }

    let mut out: HashMap<Uuid, Vec<MilestoneReview>> = HashMap::new();
    let mut approved_versions: Vec<Uuid> = Vec::new();
    for row in &rows {
        let kind: String = row.try_get("kind")?;
        let status: String = row.try_get("status")?;
        let (Some(kind), Some(status)) = (MilestoneKind::parse(&kind), WorkStatus::parse(&status))
        else {
            continue;
        };
        let reopened_at: Option<DateTime<Utc>> = row.try_get("review_reopened_at")?;
        let reopen_reason: Option<String> = row.try_get("review_reopen_reason")?;
        let reopened =
            kind == MilestoneKind::Review && status != WorkStatus::Done && reopened_at.is_some();
        let mut r = MilestoneReview {
            milestone_id: MilestoneId(row.try_get("id")?),
            milestone_name: row.try_get("name")?,
            milestone_kind: kind,
            milestone_status: status,
            position: row.try_get("position")?,
            current_version: None,
            client_number: None,
            state: ReviewState::NotShared,
            with_client_since: None,
            opened_at: None,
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
            on_hold: row.try_get("on_hold")?,
            decided_days: u32::try_from(row.try_get::<i64, _>("decided_days")?).unwrap_or(u32::MAX),
        };
        if let Some(version) = row.try_get::<Option<Uuid>, _>("version_id")? {
            r.current_version = Some(VersionId(version));
            let total: i64 = row.try_get("items_total")?;
            let approved: i64 = row.try_get("items_approved")?;
            let sends: i64 = row.try_get("sends")?;
            // Complete: every item has an approved pair and the review was not reopened since
            // (`review_core::is_complete`); an empty version is never complete.
            let complete = total > 0 && approved == total && !reopened;
            r.state = review_state(&ReviewFacts {
                version_shared: true,
                is_current: true,
                complete,
                sends_on_version: u32::try_from(sends).unwrap_or(u32::MAX),
                extra_pending: row.try_get("extra_pending")?,
                archived: row.try_get("archived")?,
            });
            r.client_number = row.try_get("client_number")?;
            r.opened_at = row.try_get::<Option<DateTime<Utc>>, _>("opened")?;
            r.with_client_since = r.opened_at.map(today_ist);
            r.feedback_due_on = row.try_get("feedback_due_on")?;
            if let (ReviewState::WithClient, Some(opened_on), Some((weekdays, holidays))) = (
                r.state,
                r.with_client_since,
                calendars.get(&row.try_get::<Uuid, _>("studio_id")?),
            ) {
                let cal = domain::schedule::Calendar { weekdays, holidays };
                r.feedback_due_on = Some(review_due_on(
                    opened_on,
                    r.feedback_due_on,
                    r.fresh_reopen(),
                    &cal,
                ));
            }
            r.items_total = count(total);
            r.items_approved = count(approved);
            r.addressed_total = count(row.try_get("addressed_total")?);
            r.addressed_checked = count(row.try_get("addressed_checked")?);
            r.drafts = if side == Side::Client {
                count(row.try_get("drafts")?)
            } else {
                0
            };
            r.last_round = row.try_get("last_round")?;
            if r.state == ReviewState::Approved {
                approved_versions.push(version);
            }
        }
        let project: Uuid = row.try_get("project_id")?;
        out.entry(project).or_default().push(r);
    }

    if !approved_versions.is_empty() {
        // The approval that completed each: the latest of the version's items, with the zone of
        // whoever approved. Read through `app.client_time_zones` (round 3, 4.4): the date is the
        // same for the studio, the approver and a client colleague.
        let last: Vec<Approval> = sqlx::query_as(
            "with l as ( \
                 select distinct on (vi.version_id) vi.version_id, a.approved_at, a.on_behalf_id, \
                        a.approved_by \
                 from app.approvals a \
                 join app.version_items vi on vi.slot_id = a.slot_id and vi.file_id = a.file_id \
                 join app.versions v on v.id = vi.version_id and v.milestone_id = a.milestone_id \
                 where vi.version_id = any($1) \
                 order by vi.version_id, a.approved_at desc, a.id desc) \
             select l.version_id, l.approved_at, l.on_behalf_id, z.time_zone from l \
             left join app.client_time_zones(array(select distinct approved_by from l)) z \
               on z.user_id = l.approved_by",
        )
        .bind(&approved_versions)
        .fetch_all(&mut *conn)
        .await?;
        let record_ids: Vec<Uuid> = last.iter().filter_map(|a| a.record).collect();
        let records = on_behalf::get_many(conn, &record_ids).await?;
        let last: HashMap<Uuid, Approval> = last.into_iter().map(|a| (a.version, a)).collect();
        for r in out.values_mut().flatten() {
            let Some(version) = r
                .current_version
                .filter(|_| r.state == ReviewState::Approved)
            else {
                continue;
            };
            if let Some(a) = last.get(&version.as_uuid()) {
                let record = a.record.and_then(|id| records.get(&id).cloned());
                // D15: a client behind IST approved on their own calendar day, the day their
                // approval counts as arriving on (`db::rounds`), not the IST one.
                let day = domain::notify::quiet::arrival_day(a.at, a.time_zone.as_deref());
                r.approved_on = Some(record.as_ref().map_or(day, |o| o.agreed_on));
                r.approved_on_behalf = record;
            }
        }
    }
    Ok(out)
}

/// The approval that completed a version: when, its record, and the approver's stored zone.
#[derive(Debug, Clone, sqlx::FromRow)]
struct Approval {
    #[sqlx(rename = "version_id")]
    version: Uuid,
    #[sqlx(rename = "approved_at")]
    at: DateTime<Utc>,
    #[sqlx(rename = "on_behalf_id")]
    record: Option<Uuid>,
    time_zone: Option<String>,
}

/// The reviews the client currently holds, per project (D21): exactly the ones Needs-you lists
/// ([`for_projects`], `domain::needs_you::review_waits`), each with the same due day. A reopened
/// review counts again, whatever was sent before the reopen.
pub async fn client_reviews(
    conn: &mut PgConnection,
    projects: &[ProjectId],
) -> Result<HashMap<Uuid, Vec<ClientReview>>, sqlx::Error> {
    Ok(held_by_client(
        &for_projects(conn, projects, Side::Studio).await?,
    ))
}

/// [`client_reviews`] from loaded review states.
pub fn held_by_client(
    states: &HashMap<Uuid, Vec<MilestoneReview>>,
) -> HashMap<Uuid, Vec<ClientReview>> {
    let mut out: HashMap<Uuid, Vec<ClientReview>> = HashMap::new();
    for (project, reviews) in states {
        for r in reviews {
            if let (Some(_), Some(feedback_due)) =
                (review_waits(r.state, r.current_version), r.feedback_due_on)
            {
                out.entry(*project).or_default().push(ClientReview {
                    position: r.position,
                    feedback_due,
                });
            }
        }
    }
    out
}

/// `(milestone, rounds used, approved extra rounds)` per project and step, for every project the
/// caller sees or only `projects` (D4; 0125: what each review step has used). Steps without a
/// round are absent; a project's own count is the sum of its steps.
pub async fn step_round_counts(
    conn: &mut PgConnection,
    projects: Option<&[Uuid]>,
) -> Result<HashMap<Uuid, Vec<(Uuid, u32, u32)>>, sqlx::Error> {
    let rows: Vec<(Uuid, Uuid, i64, i64)> = sqlx::query_as(
        "select r.project_id, r.milestone_id, count(*) filter (where r.counted), \
                count(*) filter (where r.counted and r.extra and q.status = 'approved') \
         from app.rounds r left join app.approval_requests q on q.round_id = r.id \
         where ($1::uuid[] is null or r.project_id = any($1)) \
         group by r.project_id, r.milestone_id order by r.project_id, r.milestone_id",
    )
    .bind(projects)
    .fetch_all(conn)
    .await?;
    let mut out: HashMap<Uuid, Vec<(Uuid, u32, u32)>> = HashMap::new();
    for (p, m, used, extra) in rows {
        out.entry(p)
            .or_default()
            .push((m, count(used), count(extra)));
    }
    Ok(out)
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
