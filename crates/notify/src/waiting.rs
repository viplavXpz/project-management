//! What waits on the client (D18): the one place the reminders (and the digest's "waiting on
//! the client" section) learn it from.
//!
//! **Plan 6 source (swapped in at the final merge).** What waits is Plan 6's Needs-you:
//! `db::client_progress::needs_facts_all` per active client person, with that person's
//! principal, and `domain::needs_you::needs`. The keys are Plan 6's own:
//! `confirm_plan:{project}:{version}`, `decide_date_change:{request}`, `review:{version}` and,
//! for a review reopened after its version started waiting, `review:{version}:{reopen_epoch}`.
//! A reminder goes to the people whose item says `can_finish`; when nobody at the client can
//! (Plan 6 `client_lead_present` false), to everyone who sees it (D18). `feedback_due` is set
//! on reviews only; a sent plan and a date-change request have no due day of their own
//! ([`due_for`]). Test: `needs_you_and_reminders_agree` (reminders tests).

use std::collections::{BTreeMap, BTreeSet};

use chrono::{DateTime, NaiveDate, Utc, Weekday};
use db::client_progress::{needs_facts_all, needs_facts_many};
use domain::capability::Cap;
use domain::ids::{ProjectId, StudioId, UserId, VersionId};
use domain::needs_you::{
    Need, NeedDetail, NeedKind, NeedPowers, NeedsFacts, client_due_on, needs, powers_of,
};
use domain::principal::Side;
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
    /// Who is reminded: the client people who can finish it, else everyone who sees it. Empty
    /// when nobody at the client can sign in to the project.
    pub to: Vec<UserId>,
    /// Nobody at the client can finish it (no client lead on the project): `to` is everyone who
    /// sees it, and the reminder says a client lead or the studio has to act (owner answer).
    pub nobody_can_finish: bool,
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

/// The studio's working weekdays and holidays.
pub async fn studio_calendar(
    conn: &mut PgConnection,
    studio: StudioId,
) -> Result<StudioCalendar, sqlx::Error> {
    let (weekdays, holidays) = db::calendar::working_days(conn, studio.as_uuid()).await?;
    Ok(StudioCalendar { weekdays, holidays })
}

/// The due day, by the one rule every screen uses (`domain::needs_you::client_due_on`, SPEC-3).
pub fn due_for(
    kind: WaitingKind,
    since: NaiveDate,
    feedback_due: Option<NaiveDate>,
    cal: &Calendar,
) -> NaiveDate {
    let kind = match kind {
        WaitingKind::Review => NeedKind::Review,
        WaitingKind::Plan => NeedKind::ConfirmPlan,
        WaitingKind::DateChange => NeedKind::DecideDateChange,
    };
    client_due_on(kind, since, feedback_due, cal)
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
    /// People whose Needs-you says they can finish it.
    finishers: BTreeSet<UserId>,
    /// Everyone whose Needs-you lists it.
    seers: BTreeSet<UserId>,
}

impl Raw {
    fn key(&self) -> String {
        self.waiting(self.since).key()
    }

    fn waiting(&self, due: NaiveDate) -> Waiting {
        Waiting {
            kind: self.kind,
            project: self.project,
            subject: self.subject,
            since: self.since,
            due,
            feedback_due: self.feedback_due,
            milestone: self.milestone.clone(),
            milestone_position: self.milestone_position,
            reopen_epoch: self.reopen_epoch,
            version_number: self.version_number,
            nobody_can_finish: self.finishers.is_empty(),
            // Plan 6 (P-2): the people who can finish it; when nobody at the client can, every
            // active client member who sees it (D18).
            to: if self.finishers.is_empty() {
                self.seers.iter().copied().collect()
            } else {
                self.finishers.iter().copied().collect()
            },
        }
    }
}

/// The active client people with an active membership: of `project` when given, else of every
/// live project of `studio`.
async fn client_people(
    conn: &mut PgConnection,
    studio: StudioId,
    project: Option<ProjectId>,
) -> Result<Vec<UserId>, sqlx::Error> {
    let ids: Vec<Uuid> = sqlx::query_scalar(
        "select distinct u.id from app.users u \
         join app.project_members pm on pm.user_id = u.id and pm.studio_id = u.studio_id \
         join app.projects p on p.id = pm.project_id and p.archived_at is null \
         where u.studio_id = $1 and u.side = 'client' and u.status = 'active' \
           and pm.status = 'active' and ($2::uuid is null or pm.project_id = $2) \
         order by u.id",
    )
    .bind(studio.as_uuid())
    .bind(project.map(|p| p.as_uuid()))
    .fetch_all(&mut *conn)
    .await?;
    Ok(ids.into_iter().map(UserId).collect())
}

/// Every open item of `studio` (of `project` when given), from Plan 6's Needs-you: for each
/// active client person, `db::client_progress::needs_facts_all` with that person's loaded
/// principal (gate S-1: only projects the person may view) and `domain::needs_you::needs` with
/// the person's powers. The items of all people are merged by key.
///
/// The items come from every live project, also one nobody at the client can sign in to (SPEC-4:
/// Projects home says it is the client's turn, so the digest does): nobody sees those, so `to` is
/// empty and no reminder goes.
///
/// The notifier has no RLS user context (its `notifier_select` policies show every row), so the
/// person's principal is the whole filter, exactly as `needs_facts_all` applies it for the API.
async fn raw_waiting(
    conn: &mut PgConnection,
    studio: StudioId,
    project: Option<ProjectId>,
    now: DateTime<Utc>,
) -> Result<Vec<Raw>, sqlx::Error> {
    let people = client_people(conn, studio, project).await?;
    let principals = db::notify_side::load_principals(conn, &people, now).await?;
    // A paused project waits on nobody (0126): its reminders stop until it is picked up again.
    let live: Vec<Uuid> = sqlx::query_scalar(
        "select id from app.projects p where studio_id = $1 and archived_at is null \
           and ($2::uuid is null or id = $2) \
           and not exists (select 1 from app.project_pauses pp \
                           where pp.project_id = p.id and pp.resumed_at is null) \
         order by id",
    )
    .bind(studio.as_uuid())
    .bind(project.map(|p| p.as_uuid()))
    .fetch_all(&mut *conn)
    .await?;
    let live: Vec<ProjectId> = live.into_iter().map(ProjectId).collect();
    let mut items: BTreeMap<String, Raw> = BTreeMap::new();
    for f in needs_facts_many(conn, &live).await? {
        for n in needs(&f, NeedPowers::default()) {
            items.insert(n.key.clone(), raw_of(&f, &n));
        }
    }
    for p in principals.iter().filter(|p| p.side == Side::Client) {
        for f in needs_facts_all(conn, p).await? {
            if project.is_some_and(|only| only != f.project) || !live.contains(&f.project) {
                continue;
            }
            let powers = powers_of(p, f.project, f.send_mode);
            for n in needs(&f, powers) {
                let raw = items.entry(n.key.clone()).or_insert_with(|| raw_of(&f, &n));
                raw.seers.insert(p.user_id);
                if n.can_finish {
                    raw.finishers.insert(p.user_id);
                }
            }
        }
    }
    Ok(items.into_values().collect())
}

/// The reminder's view of one Needs-you item (the keys are Plan 6's, unchanged).
fn raw_of(f: &NeedsFacts, n: &Need) -> Raw {
    let review = |v: VersionId| f.reviews.iter().find(|r| r.version == v);
    let (kind, milestone, position, reopen_epoch, version_number) = match &n.detail {
        NeedDetail::Plan { version, .. } => (WaitingKind::Plan, None, None, None, Some(*version)),
        NeedDetail::Change { milestone_name, .. } => (
            WaitingKind::DateChange,
            Some(milestone_name.clone()),
            None,
            None,
            None,
        ),
        NeedDetail::Review {
            milestone_name,
            version,
            client_number,
        } => {
            let r = review(*version);
            (
                WaitingKind::Review,
                Some(milestone_name.clone()),
                r.map(|r| r.position),
                r.and_then(|r| r.reopened_at).map(|at| at.timestamp()),
                *client_number,
            )
        }
    };
    Raw {
        kind,
        project: n.project,
        subject: n.subject,
        since: n.since_on,
        // Reviews only (a reopen drops an older feedback day, Plan 6 C-1). Needs-you also
        // carries the plan's and date change's due day (SPEC-3), by the same rule as `due_for`.
        feedback_due: if kind == WaitingKind::Review {
            n.due_on
        } else {
            None
        },
        milestone,
        milestone_position: position,
        reopen_epoch,
        version_number,
        finishers: BTreeSet::new(),
        seers: BTreeSet::new(),
    }
}

/// What waits on the client in `studio`, with the due day of each. Sorted by project, then
/// due day.
pub async fn client_waiting(
    conn: &mut PgConnection,
    studio: StudioId,
    cal: &Calendar<'_>,
    now: DateTime<Utc>,
) -> Result<Vec<Waiting>, sqlx::Error> {
    let mut out: Vec<Waiting> = raw_waiting(conn, studio, None, now)
        .await?
        .into_iter()
        .map(|r| r.waiting(due_for(r.kind, r.since, r.feedback_due, cal)))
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
    now: DateTime<Utc>,
) -> Result<bool, sqlx::Error> {
    let items = raw_waiting(conn, studio, Some(project), now).await?;
    Ok(items.iter().any(|r| r.key() == key))
}
