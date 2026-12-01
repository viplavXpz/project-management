//! What waits on the client (D18): the one place the reminders (and the digest's "waiting on
//! the client" section) learn it from.
//!
//! **Plan 6 swap-in.** Plan 6's `domain::needs_you` / `db::client_progress::needs_facts_all` is
//! the frozen source for "what waits on the client" and is not merged into this branch. This
//! module reproduces its meaning behind one function, [`client_waiting`], and one table of
//! stable keys: `confirm_plan:{project}:{version}`, `decide_date_change:{request}`,
//! `review:{version}`. `feedback_due` is set on reviews only; a sent plan and a date-change
//! request have no due day of their own ([`due_for`]). When Plan 6 merges, replace the body of
//! [`raw_waiting`] with a mapping of `needs_facts_all` (the three item kinds map one to one,
//! keeping [`Waiting::key`] and the recipients by required capability), delete nothing else, and
//! add the test `needs_you_and_reminders_agree` (every needs-you item of a client has exactly one
//! [`Waiting`] with the same key, and the reverse) next to `reminders.rs`'s tests.

use chrono::{DateTime, NaiveDate, Utc, Weekday};
use db::review_core::is_complete;
use domain::capability::Cap;
use domain::ids::{MilestoneId, ProjectId, StudioId};
use domain::notify::remind::default_due;
use domain::planning::today_ist;
use domain::schedule::Calendar;
use sqlx::PgConnection;
use uuid::Uuid;

use crate::recipients::Who;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WaitingKind {
    Review,
    Plan,
    DateChange,
}

/// One thing the client has to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Waiting {
    pub kind: WaitingKind,
    pub project: ProjectId,
    /// The version (review), the plan snapshot, or the date-change request.
    pub subject: Uuid,
    /// The IST day it started waiting.
    pub since: NaiveDate,
    /// The day it is due: a review's feedback day, else two working days after `since`.
    pub due: NaiveDate,
    /// The review's own feedback due day (reviews only; the one explicit due day in the
    /// sources).
    pub feedback_due: Option<NaiveDate>,
    /// The milestone's name (reviews and date changes).
    pub milestone: Option<String>,
    /// The review milestone's position in its plan (reviews only).
    pub milestone_position: Option<i32>,
    /// A review a Lead reopened: the reopen time in epoch seconds. It starts a fresh cycle
    /// (new key, `since` = the reopen day, an older feedback day dropped). Only a reopen after
    /// the current version was put in front of the client counts (C-5, Plan 6's rule).
    pub reopen_epoch: Option<i64>,
    /// The client's version number (reviews) or the plan version (plans).
    pub version_number: Option<i32>,
}

impl Waiting {
    /// The stable key (the Plan 6 `needs_you` key of the same item).
    pub fn key(&self) -> String {
        match self.kind {
            WaitingKind::Review => match self.reopen_epoch {
                Some(epoch) => format!("review:{}:{epoch}", self.subject),
                None => format!("review:{}", self.subject),
            },
            WaitingKind::Plan => format!(
                "confirm_plan:{}:{}",
                self.project,
                self.version_number.unwrap_or(0)
            ),
            WaitingKind::DateChange => format!("decide_date_change:{}", self.subject),
        }
    }

    /// Who can finish it (by required capability, never role names); every active client
    /// member when none of them can.
    pub fn who(&self) -> Vec<Who> {
        vec![match self.kind {
            WaitingKind::Review => Who::ClientSenders,
            WaitingKind::Plan => Who::ClientHolders(Cap::PlanConfirm),
            WaitingKind::DateChange => Who::ClientHolders(Cap::DateChangeDecide),
        }]
    }
}

/// A studio's working calendar, owned (the notifier has no per-request context).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StudioCalendar {
    pub weekdays: Vec<Weekday>,
    pub holidays: Vec<NaiveDate>,
}

impl StudioCalendar {
    pub fn cal(&self) -> Calendar<'_> {
        Calendar {
            weekdays: &self.weekdays,
            holidays: &self.holidays,
        }
    }
}

fn weekday(n: i16) -> Option<Weekday> {
    Some(match n {
        1 => Weekday::Mon,
        2 => Weekday::Tue,
        3 => Weekday::Wed,
        4 => Weekday::Thu,
        5 => Weekday::Fri,
        6 => Weekday::Sat,
        7 => Weekday::Sun,
        _ => return None,
    })
}

/// The studio's working weekdays and holidays.
pub async fn studio_calendar(
    conn: &mut PgConnection,
    studio: StudioId,
) -> Result<StudioCalendar, sqlx::Error> {
    let days: Option<Vec<i16>> = sqlx::query_scalar(
        "select working_weekdays from app.working_calendar where studio_id = $1",
    )
    .bind(studio.as_uuid())
    .fetch_optional(&mut *conn)
    .await?;
    let holidays: Vec<NaiveDate> =
        sqlx::query_scalar("select on_date from app.holidays where studio_id = $1")
            .bind(studio.as_uuid())
            .fetch_all(&mut *conn)
            .await?;
    Ok(StudioCalendar {
        weekdays: days
            .unwrap_or_else(|| vec![1, 2, 3, 4, 5, 6])
            .into_iter()
            .filter_map(weekday)
            .collect(),
        holidays,
    })
}

/// The due day: a review's feedback day when it has one; a sent plan or a date-change
/// request is due two working days after it was sent (owner answer Q1).
pub fn due_for(
    kind: WaitingKind,
    since: NaiveDate,
    feedback_due: Option<NaiveDate>,
    cal: &Calendar,
) -> NaiveDate {
    match (kind, feedback_due) {
        (WaitingKind::Review, Some(due)) => due,
        _ => default_due(since, cal),
    }
}

/// An item before its due day is worked out.
struct Raw {
    kind: WaitingKind,
    project: ProjectId,
    subject: Uuid,
    since: NaiveDate,
    feedback_due: Option<NaiveDate>,
    milestone: Option<String>,
    milestone_position: Option<i32>,
    reopen_epoch: Option<i64>,
    version_number: Option<i32>,
}

/// (project, version, milestone, milestone name, position, client number, opened at, due day,
/// reopened at).
type ReviewRow = (
    Uuid,
    Uuid,
    Uuid,
    String,
    i32,
    Option<i32>,
    Option<DateTime<Utc>>,
    Option<NaiveDate>,
    Option<DateTime<Utc>>,
);

/// Every open item of `studio` (of `project` when given), on live projects that have at least
/// one active client member with a login. A project nobody can answer on never waits.
async fn raw_waiting(
    conn: &mut PgConnection,
    studio: StudioId,
    project: Option<ProjectId>,
) -> Result<Vec<Raw>, sqlx::Error> {
    const CLIENT_LOGIN: &str = "exists (select 1 from app.project_members pm \
        join app.users u on u.id = pm.user_id \
        where pm.project_id = p.id and pm.status = 'active' and u.side = 'client' \
          and u.status = 'active')";
    let only = project.map(|p| p.as_uuid());
    let mut out = vec![];

    // Reviews the client holds (Plan 4 D21): the same rule as `review_state::client_reviews`.
    let reviews: Vec<ReviewRow> = sqlx::query_as(&format!(
        "with cur as ( \
             select distinct on (v.milestone_id) v.id, v.milestone_id, v.project_id, \
                    v.feedback_due_on, v.client_number, \
                    coalesce(v.review_opened_at, v.shared_at) as since \
             from app.versions v \
             where v.kind = 'review' and v.visibility = 'shared' and v.deleted_at is null \
               and v.studio_id = $1 and ($2::uuid is null or v.project_id = $2) \
             order by v.milestone_id, v.client_number desc) \
         select cur.project_id, cur.id, m.id, m.name, m.position, cur.client_number, cur.since, \
                coalesce(cur.feedback_due_on, m.agreed_date, m.planned_end), \
                case when m.kind = 'review' and m.review_reopened_at > cur.since \
                     then m.review_reopened_at end \
         from cur join app.milestones m on m.id = cur.milestone_id \
         join app.projects p on p.id = cur.project_id and p.archived_at is null \
         where m.kind in ('review', 'delivery') and m.status <> 'done' \
           and not exists (select 1 from app.rounds r where r.version_id = cur.id \
                           and (m.kind <> 'review' or m.review_reopened_at is null \
                                or m.review_reopened_at <= cur.since \
                                or r.sent_at > m.review_reopened_at)) \
           and {CLIENT_LOGIN} \
         order by cur.project_id, m.position"
    ))
    .bind(studio.as_uuid())
    .bind(only)
    .fetch_all(&mut *conn)
    .await?;
    for (project, version, milestone_id, milestone, position, number, since, due, reopened) in
        reviews
    {
        let Some(mut since) = since else { continue };
        let mut due = due;
        if let Some(at) = reopened {
            // A reopened review starts over: waiting since the reopen day, and a feedback day
            // older than that is dropped (the default due day applies).
            since = since.max(at);
            if due.is_some_and(|d| d < today_ist(at)) {
                due = None;
            }
        }
        // Not complete: an approved (or recorded) review no longer waits.
        if is_complete(conn, MilestoneId(milestone_id)).await? {
            continue;
        }
        out.push(Raw {
            kind: WaitingKind::Review,
            project: ProjectId(project),
            subject: version,
            since: today_ist(since),
            // A version shared before it was stamped falls back to the milestone's day (in SQL).
            feedback_due: due,
            milestone: Some(milestone),
            milestone_position: Some(position),
            reopen_epoch: reopened.map(|t| t.timestamp()),
            version_number: number,
        });
    }

    let plans: Vec<(Uuid, Uuid, i32, DateTime<Utc>)> = sqlx::query_as(&format!(
        "select s.project_id, s.id, s.version, s.sent_at from app.plan_snapshots s \
         join app.projects p on p.id = s.project_id and p.archived_at is null \
         where s.status = 'sent' and s.studio_id = $1 and ($2::uuid is null or s.project_id = $2) \
           and {CLIENT_LOGIN}"
    ))
    .bind(studio.as_uuid())
    .bind(only)
    .fetch_all(&mut *conn)
    .await?;
    for (project, id, version, sent_at) in plans {
        out.push(Raw {
            kind: WaitingKind::Plan,
            project: ProjectId(project),
            subject: id,
            since: today_ist(sent_at),
            feedback_due: None,
            milestone: None,
            milestone_position: None,
            reopen_epoch: None,
            version_number: Some(version),
        });
    }

    let changes: Vec<(Uuid, Uuid, String, DateTime<Utc>)> = sqlx::query_as(&format!(
        "select r.project_id, r.id, r.milestone_name, r.requested_at \
         from app.date_change_requests r \
         join app.projects p on p.id = r.project_id and p.archived_at is null \
         where r.status = 'pending' and r.studio_id = $1 and ($2::uuid is null or r.project_id = $2) \
           and {CLIENT_LOGIN}"
    ))
    .bind(studio.as_uuid())
    .bind(only)
    .fetch_all(&mut *conn)
    .await?;
    for (project, id, name, requested_at) in changes {
        out.push(Raw {
            kind: WaitingKind::DateChange,
            project: ProjectId(project),
            subject: id,
            since: today_ist(requested_at),
            feedback_due: None,
            milestone: Some(name),
            milestone_position: None,
            reopen_epoch: None,
            version_number: None,
        });
    }
    Ok(out)
}

/// What waits on the client in `studio`, with the due day of each. Sorted by project, then
/// due day.
pub async fn client_waiting(
    conn: &mut PgConnection,
    studio: StudioId,
    cal: &Calendar<'_>,
) -> Result<Vec<Waiting>, sqlx::Error> {
    let mut out: Vec<Waiting> = raw_waiting(conn, studio, None)
        .await?
        .into_iter()
        .map(|r| Waiting {
            kind: r.kind,
            project: r.project,
            subject: r.subject,
            since: r.since,
            due: due_for(r.kind, r.since, r.feedback_due, cal),
            feedback_due: r.feedback_due,
            milestone: r.milestone,
            milestone_position: r.milestone_position,
            reopen_epoch: r.reopen_epoch,
            version_number: r.version_number,
        })
        .collect();
    out.sort_by_key(|w| (w.project.as_uuid(), w.due, w.subject));
    Ok(out)
}

/// Whether the item with this stable key still waits on the client (send-time relevance, D11:
/// approved, confirmed, answered, recorded or withdrawn all end it).
pub async fn still_waiting(
    conn: &mut PgConnection,
    studio: StudioId,
    project: ProjectId,
    key: &str,
) -> Result<bool, sqlx::Error> {
    let items = raw_waiting(conn, studio, Some(project)).await?;
    Ok(items.iter().any(|r| {
        Waiting {
            kind: r.kind,
            project: r.project,
            subject: r.subject,
            since: r.since,
            due: r.since,
            feedback_due: r.feedback_due,
            milestone: None,
            milestone_position: None,
            reopen_epoch: r.reopen_epoch,
            version_number: r.version_number,
        }
        .key()
            == key
    }))
}
