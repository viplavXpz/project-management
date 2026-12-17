//! Pass on (the team runs itself, slice 2): whoever has client comments to fix gives them to a
//! colleague, at once and without asking; a Lead may do the same with anybody's. Who can be
//! picked is D7 (`app.colleagues`, migration 0048), which is wider than a Lead's own assignment
//! (`assignments::assignable`). Someone from outside the project becomes a guest of it (D8) until
//! their last work there is closed.

use std::collections::{BTreeMap, BTreeSet};

use chrono::{DateTime, Duration, NaiveDate, Utc};
use domain::ids::{CommentId, ProjectId, UserId};
use domain::notify::undo;
use domain::planning::{MilestoneKind, WorkStatus};
use domain::schedule::{BookingSource, Calendar, Span, counts_as_booking};
use serde_json::json;
use sqlx::PgConnection;
use uuid::Uuid;

use crate::audit::record;
use crate::versions::{Outcome, audit_entry, lock_media_project};

/// The most comments passed on at once, and the longest reason.
pub const MAX_COMMENTS: usize = 50;
pub const MAX_REASON_CHARS: usize = 300;

/// How many working days ahead the picker looks.
pub const BUSY_DAYS: usize = 5;

/// A person work can be passed on to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Colleague {
    pub user_id: UserId,
    pub name: String,
    pub freelancer: bool,
    pub on_project: bool,
    /// The first of the next [`BUSY_DAYS`] working days from which nothing is booked.
    pub free_from: Option<NaiveDate>,
    /// On how many of those days something is booked, on any project.
    pub busy_days: u8,
    /// Free today or from the next working day, and not leaving within these days. UX 10.1: an
    /// Admin with no work on the project is never suggested (they do not do production).
    pub suggested: bool,
    /// UX 10.1: the name of their role ("Artist").
    pub role_name: Option<String>,
    /// A freelancer's last day.
    pub access_ends_on: Option<NaiveDate>,
}

/// The people the caller may pass work of `project` on to (D7), the suggested ones first, then by
/// how busy they are, then by name. Days and counts only: no project and no work is named. Empty
/// for who does not see the project, and for a client.
pub async fn colleagues(
    conn: &mut PgConnection,
    project: ProjectId,
    today: NaiveDate,
) -> Result<Vec<Colleague>, sqlx::Error> {
    type Person = (Uuid, String, bool, bool, Option<NaiveDate>);
    let people: Vec<Person> = sqlx::query_as(
        "select user_id, name, freelancer, on_project, access_ends_on from app.colleagues($1, $2)",
    )
    .bind(project.as_uuid())
    .bind(today)
    .fetch_all(&mut *conn)
    .await?;
    if people.is_empty() {
        return Ok(vec![]);
    }
    // The next working days, today among them when it is one. A month holds them, or nobody works.
    let window = Span {
        start: today,
        end: today + Duration::days(31),
    };
    let (weekdays, holidays) = crate::schedule::calendar(conn, window).await?;
    let holidays: Vec<NaiveDate> = holidays.into_iter().map(|(d, _)| d).collect();
    let cal = Calendar {
        weekdays: &weekdays,
        holidays: &holidays,
    };
    let days: Vec<NaiveDate> = today
        .iter_days()
        .take_while(|d| *d <= window.end)
        .filter(|d| cal.is_working(*d))
        .take(BUSY_DAYS)
        .collect();
    let mut busy: BTreeMap<Uuid, BTreeSet<NaiveDate>> = BTreeMap::new();
    if let Some(last) = days.last() {
        type Row = (Uuid, Option<String>, String, bool, NaiveDate, NaiveDate);
        let rows: Vec<Row> = sqlx::query_as(
            "select user_id, whole_milestone, status, placeholder, from_day, to_day \
             from app.colleagues_busy($1, $2, $3)",
        )
        .bind(project.as_uuid())
        .bind(today)
        .bind(last)
        .fetch_all(&mut *conn)
        .await?;
        for (user, kind, status, placeholder, from, to) in rows {
            let source = match kind.as_deref().map(MilestoneKind::parse) {
                None => BookingSource::Task,
                Some(Some(k)) => BookingSource::WholeMilestone(k),
                Some(None) => continue,
            };
            // An unknown status is treated as open work.
            let status = WorkStatus::parse(&status).unwrap_or(WorkStatus::InProgress);
            if counts_as_booking(source, status, placeholder) {
                busy.entry(user)
                    .or_default()
                    .extend(days.iter().filter(|d| from <= **d && **d <= to));
            }
        }
    }
    // UX 10.1: each person's role, and whether they have work on this project (a role that reaches
    // every project is "on" it only then; an Admin without work here is not suggested).
    type RoleRow = (Uuid, String, bool, bool, bool);
    let ids: Vec<Uuid> = people.iter().map(|p| p.0).collect();
    let roles: Vec<RoleRow> = sqlx::query_as(
        "select m.user_id, r.name, r.project_scope = 'all', coalesce(r.builtin_key = 'admin', false), \
                exists (select 1 from app.milestone_assignees a \
                        where a.project_id = $1 and a.user_id = m.user_id) \
                or exists (select 1 from app.tasks t \
                           where t.project_id = $1 and t.assignee_user_id = m.user_id) \
         from app.studio_memberships m join app.roles r on r.id = m.role_id \
         where m.user_id = any($2)",
    )
    .bind(project.as_uuid())
    .bind(&ids)
    .fetch_all(&mut *conn)
    .await?;
    let role_of = |id: Uuid| roles.iter().find(|r| r.0 == id);
    let none = BTreeSet::new();
    let mut out: Vec<Colleague> = people
        .into_iter()
        .map(|(id, name, freelancer, on_project, ends)| {
            let role = role_of(id);
            let works_here = role.is_some_and(|r| r.4);
            let reaches_all = role.is_some_and(|r| r.2);
            let idle_admin = role.is_some_and(|r| r.3) && !works_here;
            let taken = busy.get(&id).unwrap_or(&none);
            let free = match taken.last() {
                None => 0,
                Some(last) => days.iter().filter(|d| *d <= last).count(),
            };
            // A freelancer whose access ends within these days, the last one too, is nobody to
            // suggest.
            let leaves = ends.is_some_and(|e| days.last().is_some_and(|d| e <= *d));
            Colleague {
                user_id: UserId(id),
                name,
                freelancer,
                on_project: on_project && (!reaches_all || works_here),
                role_name: role.map(|r| r.1.clone()),
                access_ends_on: ends,
                free_from: days
                    .get(free)
                    .copied()
                    .filter(|d| ends.is_none_or(|e| *d <= e)),
                busy_days: u8::try_from(taken.len()).unwrap_or(u8::MAX),
                suggested: !leaves && !idle_admin && free < 2 && free < days.len(),
            }
        })
        .collect();
    out.sort_by_key(|c| {
        (
            !c.suggested,
            c.busy_days,
            c.name.to_lowercase(),
            c.user_id.as_uuid(),
        )
    });
    Ok(out)
}

struct Held {
    id: Uuid,
    closed: bool,
    holder: Option<Uuid>,
    /// Passed on by the caller to who has it now, at most [`undo::HOLD_SECS`] ago, and not touched
    /// since: the person it came from.
    undo_to: Option<Uuid>,
    passed_from: Option<Uuid>,
    /// The caller gave it to `to` already: the same call again.
    again: bool,
}

/// Pass `comments` on to `to`, all or nothing; answers how many moved. The holder of all of them
/// may, whoever holds `comment.assign` (`may_assign`), and for [`undo::HOLD_SECS`] the person who
/// passed them on back to whom they came from (Undo), while nothing happened to them. Refusals:
/// `project_archived`, `not_yours_anymore`, `not_available` (`to`, D7), `comment_closed` (not open
/// work, or done already: a finished comment is never opened again by this) and
/// `extra_round_pending`. The same call again (also of an Undo) answers 0 before any of them.
/// `NotFound` for a comment the caller cannot see, a draft or an unrecorded
/// one. The caller checked that the person can have comments at all (`comment.resolve_own` or
/// `comment.assign`), and must roll back unless the answer is `Done`.
#[allow(clippy::too_many_arguments)]
pub async fn hand_over(
    conn: &mut PgConnection,
    project: ProjectId,
    comments: &[CommentId],
    to: UserId,
    reason: Option<&str>,
    by: UserId,
    may_assign: bool,
    now: DateTime<Utc>,
) -> Result<Outcome<u32>, sqlx::Error> {
    let Some(locked) = lock_media_project(conn, project).await? else {
        return Ok(Outcome::NotFound);
    };
    let now = crate::history::after_lock(conn, project, now).await?;
    let ids: BTreeSet<Uuid> = comments.iter().map(|c| c.as_uuid()).collect();
    let ids: Vec<Uuid> = ids.into_iter().collect();
    type Row = (Uuid, bool, Option<Uuid>, bool, Option<Uuid>, bool);
    let rows: Vec<Row> = sqlx::query_as(
        "select c.id, c.status not in ('open', 'in_progress', 'reopened') \
                      or exists (select 1 from app.comment_done d where d.comment_id = c.id), \
                a.assignee_id, \
                coalesce(a.assigned_by = $3 and a.assigned_at >= $4 \
                         and c.updated_at <= a.assigned_at, false), \
                a.passed_from, \
                coalesce(a.assignee_id = $5 and a.assigned_by = $3, false) \
         from app.comments c left join app.comment_assignments a on a.comment_id = c.id \
         where c.id = any($1) and c.project_id = $2 and c.deleted_at is null \
           and c.status not in ('pending', 'logged') order by c.id",
    )
    .bind(&ids)
    .bind(project.as_uuid())
    .bind(by.as_uuid())
    .bind(now - Duration::seconds(undo::HOLD_SECS))
    .bind(to.as_uuid())
    .fetch_all(&mut *conn)
    .await?;
    if rows.is_empty() || rows.len() != ids.len() {
        return Ok(Outcome::NotFound);
    }
    let rows: Vec<Held> = rows
        .into_iter()
        .map(|(id, closed, holder, fresh, passed_from, again)| Held {
            id,
            closed,
            holder,
            undo_to: passed_from.filter(|_| fresh),
            passed_from,
            again,
        })
        .collect();
    if rows.iter().all(|r| r.again) {
        return Ok(Outcome::Done(0));
    }
    let undoes = rows.iter().all(|r| r.undo_to == Some(to.as_uuid()));
    if !may_assign && !undoes && !rows.iter().all(|r| r.holder == Some(by.as_uuid())) {
        return Ok(Outcome::Refused("not_yours_anymore"));
    }
    if locked.archived {
        return Ok(Outcome::Refused("project_archived"));
    }
    if rows.iter().any(|r| r.closed) {
        return Ok(Outcome::Refused("comment_closed"));
    }
    for r in &rows {
        if crate::approval_requests::pending_for_comment(conn, CommentId(r.id)).await? {
            return Ok(Outcome::Refused("extra_round_pending"));
        }
    }
    // Only an Undo brings work back to the caller. Their row is locked like anybody's: they may be
    // deactivated at this moment.
    let available = (to != by || undoes) && ensure_guest(conn, project, to, now).await?.is_some();
    if !available {
        return Ok(Outcome::Refused("not_available"));
    }
    let moving: Vec<&Held> = rows
        .iter()
        .filter(|r| r.holder != Some(to.as_uuid()))
        .collect();
    if moving.is_empty() {
        return Ok(Outcome::Done(0));
    }
    for r in &moving {
        sqlx::query(
            "insert into app.comment_assignments \
             (comment_id, studio_id, project_id, assignee_id, assigned_by, assigned_at, auto, \
              passed_from, handed_over_at, reason) \
             values ($1, $2, $3, $4, $5, $6, false, $7, $8, $9) \
             on conflict (comment_id) do update set assignee_id = excluded.assignee_id, \
             assigned_by = excluded.assigned_by, assigned_at = excluded.assigned_at, \
             auto = false, passed_from = excluded.passed_from, \
             handed_over_at = excluded.handed_over_at, reason = excluded.reason",
        )
        .bind(r.id)
        .bind(locked.studio.as_uuid())
        .bind(project.as_uuid())
        .bind(to.as_uuid())
        .bind(by.as_uuid())
        .bind(now)
        // An Undo is the end of it: passing on again later is not "back".
        .bind(r.holder.filter(|_| !undoes))
        .bind((!undoes).then_some(now))
        .bind(reason.filter(|_| !undoes))
        .execute(&mut *conn)
        .await?;
        record(
            conn,
            audit_entry(
                by,
                "comment.assigned",
                "comment",
                r.id,
                json!({
                    "project": project,
                    "before": { "assignee": r.holder },
                    "after": { "assignee": to },
                    "passed_on": true,
                }),
                now,
            ),
        )
        .await?;
    }
    // The hand-over itself, however many comments: what is said of it, and the one place in the
    // history that keeps the reason.
    let moved: Vec<Uuid> = moving.iter().map(|r| r.id).collect();
    let mut from: Vec<Uuid> = moving.iter().filter_map(|r| r.holder).collect();
    from.sort_unstable();
    from.dedup();
    record(
        conn,
        audit_entry(
            by,
            "comments.handed_over",
            "comment",
            moved[0],
            json!({
                "project": project,
                "comments": moved,
                "before": { "assignees": from },
                "after": { "assignee": to },
                "reason": reason,
            }),
            now,
        ),
    )
    .await?;
    // Handed back: the access a guest got with it ends at once. (Someone who passes on their last
    // comment keeps theirs for the Undo; the runner ends it.)
    let back: BTreeSet<Uuid> = moving
        .iter()
        .filter(|r| r.passed_from == Some(to.as_uuid()))
        .filter_map(|r| r.holder)
        .collect();
    for gone in back {
        end_guest_if_spent(conn, project, UserId(gone), now).await?;
    }
    Ok(Outcome::Done(
        u32::try_from(moved.len()).unwrap_or(u32::MAX),
    ))
}

/// Put `user` on `project` as a guest, for work given to them in the same transaction (a hand-over,
/// a request for QC): `Some(true)`. `Some(false)` when they are on it already, `None` when the
/// context user cannot pick them (`app.colleagues`, D7) or they were deactivated: refuse then.
/// Call it for everyone work is given to, on the project or not: it locks the person's row against
/// a deactivation. The caller holds the project lock, and takes no other project's lock after.
pub async fn ensure_guest(
    conn: &mut PgConnection,
    project: ProjectId,
    user: UserId,
    now: DateTime<Utc>,
) -> Result<Option<bool>, sqlx::Error> {
    sqlx::query_scalar("select app.ensure_guest($1, $2, $3)")
        .bind(project.as_uuid())
        .bind(user.as_uuid())
        .bind(now)
        .fetch_one(conn)
        .await
}

/// End `user`'s guest access to `project` if nothing keeps them there (`app.guest_is_spent`).
/// The caller holds the project lock. Does nothing for a normal member.
pub async fn end_guest_if_spent(
    conn: &mut PgConnection,
    project: ProjectId,
    user: UserId,
    now: DateTime<Utc>,
) -> Result<bool, sqlx::Error> {
    let n: i32 = sqlx::query_scalar("select app.release_spent_guests($1, $2, $3)")
        .bind(now)
        .bind(project.as_uuid())
        .bind(user.as_uuid())
        .fetch_one(conn)
        .await?;
    Ok(n > 0)
}

/// [`end_guest_if_spent`] for somebody who did not hand work back: the minute in which they can take
/// back a hand-over of their own is theirs, and [`release_spent_guests`] ends the access after it.
pub(crate) async fn end_guest_after_undo(
    conn: &mut PgConnection,
    project: ProjectId,
    user: UserId,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    let open: bool = sqlx::query_scalar("select app.hand_over_undo_open($1, $2, $3)")
        .bind(project.as_uuid())
        .bind(user.as_uuid())
        .bind(now)
        .fetch_one(&mut *conn)
        .await?;
    if !open {
        end_guest_if_spent(conn, project, user, now).await?;
    }
    Ok(())
}

/// End the access of every guest whose last work on a project is closed. For the periodic runner:
/// on a connection without a user (`app.user_id` not set), in a transaction of its own. One who
/// passed work on in the last minute keeps theirs for the Undo, and a project someone is writing
/// to waits for the next run. Answers how many ended.
pub async fn release_spent_guests(
    conn: &mut PgConnection,
    now: DateTime<Utc>,
) -> Result<u32, sqlx::Error> {
    let n: i32 = sqlx::query_scalar("select app.release_spent_guests($1)")
        .bind(now)
        .fetch_one(conn)
        .await?;
    Ok(u32::try_from(n).unwrap_or(0))
}
