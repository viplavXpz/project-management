//! The schedule's read window (Plan 5 S1, D12): every milestone and task whose planned dates
//! overlap the window, on projects the caller can see (row-level security) that are not
//! archived, with the people, the projects and the studio calendar of the window.
//!
//! Run it in a read-only transaction ([`crate::tx::with_user_read_only`]). It sets a 5 s
//! statement timeout for itself, counts the bars first (cheap with the 0024 GiST indexes) and
//! answers [`WindowOutcome::TooLarge`] above [`domain::schedule::MAX_BARS`] without loading
//! them. Then four queries: milestones (with their assignees, how their agreed date was agreed
//! and the change waiting for the client, through lateral joins), tasks, people, and the
//! calendar.

use chrono::{DateTime, NaiveDate, Utc, Weekday};
use domain::ids::{MilestoneId, ProjectId, TaskId, UserId};
use domain::on_behalf::Channel;
use domain::planning::{ChangeKind, MilestoneKind, PlanStatus, WorkStatus};
use domain::schedule::{Booking, BookingSource, ItemRef, MAX_BARS, Span, counts_as_booking};
use sqlx::PgConnection;
use uuid::Uuid;

/// How a milestone's agreed date was agreed (D7): by the client in the portal, or recorded by
/// the studio for the client (`recorded`, with the channel). `on` is the day agreed: the
/// record's `agreed_on`, otherwise the IST day of the decision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgreedHow {
    pub recorded: bool,
    pub via: Option<Channel>,
    pub on: NaiveDate,
}

/// The change waiting for the client on a milestone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingChange {
    pub kind: ChangeKind,
    pub to_date: Option<NaiveDate>,
    pub requested_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowMilestone {
    pub id: MilestoneId,
    pub project_id: ProjectId,
    pub name: String,
    pub kind: MilestoneKind,
    pub status: WorkStatus,
    pub span: Span,
    pub agreed_date: Option<NaiveDate>,
    /// `None` without an agreed date; with one, `None` only for old data (no decision found).
    pub agreed_how: Option<AgreedHow>,
    pub dates_placeholder: bool,
    pub pending_change: Option<PendingChange>,
    /// Whole-milestone assignees, sorted.
    pub assignees: Vec<UserId>,
    pub task_count: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowTask {
    pub id: TaskId,
    pub milestone_id: MilestoneId,
    pub project_id: ProjectId,
    pub name: String,
    pub status: WorkStatus,
    pub span: Span,
    pub assignee: Option<UserId>,
    /// The milestone's placeholder flag: template dates promise nothing, its tasks' included.
    pub dates_placeholder: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowPerson {
    pub id: UserId,
    pub name: String,
    pub is_freelancer: bool,
    pub access_ends_on: Option<NaiveDate>,
    /// Their role gives out work (`task.assign`): an Admin or a Lead, not an artist.
    pub manages: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowProject {
    pub id: ProjectId,
    pub code: String,
    pub name: String,
    pub plan_status: PlanStatus,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Window {
    /// Studio people who can be given work in the window (not deactivated, not a freelancer
    /// whose access ended before it) and anyone booked in it; by name.
    pub people: Vec<WindowPerson>,
    /// The projects with bars in the window, by code.
    pub projects: Vec<WindowProject>,
    /// By project, then start, then position.
    pub milestones: Vec<WindowMilestone>,
    /// By milestone, then start, then position.
    pub tasks: Vec<WindowTask>,
    /// Working weekdays, Monday first.
    pub weekdays: Vec<Weekday>,
    /// Holidays inside the window, by date.
    pub holidays: Vec<(NaiveDate, String)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WindowOutcome {
    Rows(Window),
    /// More than [`MAX_BARS`] bars overlap the window; nothing was loaded.
    TooLarge,
}

fn decode<T>(what: &str, text: &str, parsed: Option<T>) -> Result<T, sqlx::Error> {
    parsed.ok_or_else(|| sqlx::Error::ColumnDecode {
        index: what.to_string(),
        source: format!("unknown value {text:?}").into(),
    })
}

fn span(start: NaiveDate, end: NaiveDate) -> Result<Span, sqlx::Error> {
    Span::new(start, end).ok_or_else(|| sqlx::Error::ColumnDecode {
        index: "planned_end".to_string(),
        source: "planned_end before planned_start".into(),
    })
}

/// The overlap test the 0024 GiST indexes serve, for the table alias `a`; binds `$1`, `$2`.
fn overlaps(a: &str) -> String {
    format!("daterange({a}.planned_start, {a}.planned_end, '[]') && daterange($1, $2, '[]')")
}

/// How many bars overlap the window (visible, non-archived projects).
pub async fn count(conn: &mut PgConnection, window: Span) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar(&format!(
        "select (select count(*) from app.milestones m \
                 join app.projects p on p.id = m.project_id and p.archived_at is null \
                 where {}) \
              + (select count(*) from app.tasks t \
                 join app.projects p on p.id = t.project_id and p.archived_at is null \
                 where {})",
        overlaps("m"),
        overlaps("t")
    ))
    .bind(window.start)
    .bind(window.end)
    .fetch_one(conn)
    .await
}

#[derive(sqlx::FromRow)]
struct MilestoneDbRow {
    id: Uuid,
    project_id: Uuid,
    name: String,
    kind: String,
    status: String,
    planned_start: NaiveDate,
    planned_end: NaiveDate,
    agreed_date: Option<NaiveDate>,
    dates_placeholder: bool,
    assignees: Vec<Uuid>,
    task_count: i32,
    pending_kind: Option<String>,
    pending_to: Option<NaiveDate>,
    pending_at: Option<DateTime<Utc>>,
    agreed_recorded: Option<bool>,
    agreed_via: Option<String>,
    agreed_on: Option<NaiveDate>,
}

/// The milestones overlapping the window. D7, how an agreed date was agreed: the newest
/// approved move of the milestone to exactly that date; otherwise the first confirmed plan
/// snapshot that showed the milestone due on that date. Either with its on-behalf record.
const MILESTONES: &str = "\
select m.id, m.project_id, m.name, m.kind, m.status, m.planned_start, m.planned_end, \
       m.agreed_date, m.dates_placeholder, \
       coalesce(a.ids, '{}'::uuid[]) as assignees, coalesce(tc.n, 0)::int as task_count, \
       pc.kind as pending_kind, pc.to_date as pending_to, pc.requested_at as pending_at, \
       ah.recorded as agreed_recorded, ah.via as agreed_via, ah.on_day as agreed_on \
from app.milestones m \
join app.projects p on p.id = m.project_id and p.archived_at is null \
left join lateral ( \
    select array_agg(ma.user_id order by ma.user_id) as ids \
    from app.milestone_assignees ma where ma.milestone_id = m.id) a on true \
left join lateral ( \
    select count(*) as n from app.tasks t where t.milestone_id = m.id) tc on true \
left join lateral ( \
    select r.kind, r.to_date, r.requested_at from app.date_change_requests r \
    where r.milestone_id = m.id and r.status = 'pending' limit 1) pc on true \
left join lateral ( \
    select x.recorded, x.via, x.on_day from ( \
        (select r.on_behalf_id is not null as recorded, ob.via, \
                coalesce(ob.agreed_on, (r.decided_at at time zone 'Asia/Kolkata')::date) as on_day, \
                0 as rank \
         from app.date_change_requests r \
         left join app.on_behalf_records ob on ob.id = r.on_behalf_id \
         where m.agreed_date is not null and r.project_id = m.project_id \
           and r.milestone_id = m.id and r.status = 'approved' and r.kind = 'move' \
           and r.to_date = m.agreed_date \
         order by r.decided_at desc, r.id desc limit 1) \
        union all \
        (select s.on_behalf_id is not null, ob.via, \
                coalesce(ob.agreed_on, (s.confirmed_at at time zone 'Asia/Kolkata')::date), \
                1 \
         from app.plan_snapshots s \
         left join app.on_behalf_records ob on ob.id = s.on_behalf_id \
         where m.agreed_date is not null and s.project_id = m.project_id \
           and s.confirmed_at is not null \
           and s.content @> jsonb_build_array(jsonb_build_object('id', m.id, 'due', m.agreed_date)) \
         order by s.confirmed_at, s.version limit 1) \
    ) x order by x.rank limit 1) ah on true \
where m.daterange_overlaps \
order by m.project_id, m.planned_start, m.position";

const TASKS: &str = "\
select t.id, t.milestone_id, t.project_id, t.name, t.status, t.planned_start, t.planned_end, \
       t.assignee_user_id, m.dates_placeholder \
from app.tasks t \
join app.projects p on p.id = t.project_id and p.archived_at is null \
join app.milestones m on m.id = t.milestone_id \
where t.daterange_overlaps \
order by t.milestone_id, t.planned_start, t.position";

type TaskTuple = (
    Uuid,
    Uuid,
    Uuid,
    String,
    String,
    NaiveDate,
    NaiveDate,
    Option<Uuid>,
    bool,
);

fn milestone(r: MilestoneDbRow) -> Result<WindowMilestone, sqlx::Error> {
    let pending_change = match (r.pending_kind, r.pending_at) {
        (Some(k), Some(requested_at)) => Some(PendingChange {
            kind: decode("change kind", &k, ChangeKind::parse(&k))?,
            to_date: r.pending_to,
            requested_at,
        }),
        _ => None,
    };
    let agreed_how = match (r.agreed_date, r.agreed_recorded, r.agreed_on) {
        (Some(_), Some(recorded), Some(on)) => Some(AgreedHow {
            recorded,
            via: match r.agreed_via {
                Some(v) => Some(decode("via", &v, Channel::parse(&v))?),
                None => None,
            },
            on,
        }),
        _ => None,
    };
    Ok(WindowMilestone {
        id: MilestoneId(r.id),
        project_id: ProjectId(r.project_id),
        kind: decode("milestone kind", &r.kind, MilestoneKind::parse(&r.kind))?,
        status: decode("status", &r.status, WorkStatus::parse(&r.status))?,
        name: r.name,
        span: span(r.planned_start, r.planned_end)?,
        agreed_date: r.agreed_date,
        agreed_how,
        dates_placeholder: r.dates_placeholder,
        pending_change,
        assignees: r.assignees.into_iter().map(UserId).collect(),
        task_count: r.task_count,
    })
}

fn task(row: TaskTuple) -> Result<WindowTask, sqlx::Error> {
    let (id, milestone, project, name, status, start, end, assignee, placeholder) = row;
    Ok(WindowTask {
        id: TaskId(id),
        milestone_id: MilestoneId(milestone),
        project_id: ProjectId(project),
        status: decode("status", &status, WorkStatus::parse(&status))?,
        name,
        span: span(start, end)?,
        assignee: assignee.map(UserId),
        dates_placeholder: placeholder,
    })
}

fn weekday_from_iso(n: i16) -> Option<Weekday> {
    match n {
        1 => Some(Weekday::Mon),
        2 => Some(Weekday::Tue),
        3 => Some(Weekday::Wed),
        4 => Some(Weekday::Thu),
        5 => Some(Weekday::Fri),
        6 => Some(Weekday::Sat),
        7 => Some(Weekday::Sun),
        _ => None,
    }
}

/// The studio's working weekdays (Monday first) and the holidays inside `span`, by date.
pub async fn calendar(
    conn: &mut PgConnection,
    span: Span,
) -> Result<(Vec<Weekday>, Vec<(NaiveDate, String)>), sqlx::Error> {
    let days: Option<Vec<i16>> = sqlx::query_scalar(
        "select working_weekdays from app.working_calendar          where studio_id = app.current_studio_id()",
    )
    .fetch_optional(&mut *conn)
    .await?;
    let mut weekdays: Vec<Weekday> = days
        .unwrap_or_default()
        .into_iter()
        .filter_map(weekday_from_iso)
        .collect();
    weekdays.sort_by_key(|d| d.number_from_monday());
    let holidays: Vec<(NaiveDate, String)> = sqlx::query_as(
        "select on_date, name from app.holidays where on_date between $1 and $2 order by on_date",
    )
    .bind(span.start)
    .bind(span.end)
    .fetch_all(&mut *conn)
    .await?;
    Ok((weekdays, holidays))
}

/// Every booking in the window (D8): open tasks with an assignee, and open milestones without
/// tasks for each whole assignee; template dates and client-review windows never count
/// ([`domain::schedule::counts_as_booking`]).
pub fn bookings(w: &Window) -> Vec<Booking> {
    let mut out = Vec::new();
    for t in &w.tasks {
        if let Some(person) = t.assignee
            && counts_as_booking(BookingSource::Task, t.status, t.dates_placeholder)
        {
            out.push(Booking {
                person,
                item: ItemRef::Task(t.id),
                span: t.span,
            });
        }
    }
    for m in &w.milestones {
        if m.task_count == 0
            && counts_as_booking(
                BookingSource::WholeMilestone(m.kind),
                m.status,
                m.dates_placeholder,
            )
        {
            for person in &m.assignees {
                out.push(Booking {
                    person: *person,
                    item: ItemRef::Milestone(m.id),
                    span: m.span,
                });
            }
        }
    }
    out
}

/// Read the window. The caller runs it read-only, in the caller's RLS context.
/// When studio people are busy on projects the caller cannot see (`app.studio_busy`): person and
/// days only. Empty for a role that reaches every project.
pub async fn busy_elsewhere(
    conn: &mut PgConnection,
    span: Span,
) -> Result<Vec<(UserId, NaiveDate, NaiveDate)>, sqlx::Error> {
    let rows: Vec<(Uuid, NaiveDate, NaiveDate)> = sqlx::query_as(
        "select user_id, from_day, to_day from app.studio_busy($1, $2)          order by user_id, from_day, to_day",
    )
    .bind(span.start)
    .bind(span.end)
    .fetch_all(conn)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(u, f, t)| (UserId(u), f, t))
        .collect())
}

pub async fn window(conn: &mut PgConnection, span: Span) -> Result<WindowOutcome, sqlx::Error> {
    sqlx::query("set local statement_timeout = '5s'")
        .execute(&mut *conn)
        .await?;
    let bars = count(conn, span).await?;
    if usize::try_from(bars).unwrap_or(usize::MAX) > MAX_BARS {
        return Ok(WindowOutcome::TooLarge);
    }

    let milestones: Vec<MilestoneDbRow> =
        sqlx::query_as(&MILESTONES.replace("m.daterange_overlaps", &overlaps("m")))
            .bind(span.start)
            .bind(span.end)
            .fetch_all(&mut *conn)
            .await?;
    let milestones = milestones
        .into_iter()
        .map(milestone)
        .collect::<Result<Vec<_>, _>>()?;

    let tasks: Vec<TaskTuple> =
        sqlx::query_as(&TASKS.replace("t.daterange_overlaps", &overlaps("t")))
            .bind(span.start)
            .bind(span.end)
            .fetch_all(&mut *conn)
            .await?;
    let tasks = tasks.into_iter().map(task).collect::<Result<Vec<_>, _>>()?;

    // Everyone booked in the window is listed, assignable or not (a deactivated person never
    // holds work: 0013 releases it).
    let mut booked: Vec<Uuid> = milestones
        .iter()
        .flat_map(|m| m.assignees.iter().map(|u| u.as_uuid()))
        .chain(tasks.iter().filter_map(|t| t.assignee.map(|u| u.as_uuid())))
        .collect();
    booked.sort_unstable();
    booked.dedup();
    type PersonTuple = (Uuid, String, Option<bool>, Option<NaiveDate>, bool);
    let people: Vec<PersonTuple> = sqlx::query_as(
        "select u.id, u.display_name, sm.is_freelancer, sm.access_ends_on, \
                exists (select 1 from app.role_capabilities rc \
                        where rc.role_id = sm.role_id and rc.cap_key = 'task.assign') \
         from app.users u \
         left join app.studio_memberships sm on sm.user_id = u.id \
         where u.side = 'studio' \
           and ((u.status <> 'deactivated' and sm.user_id is not null \
                 and not (sm.is_freelancer and sm.access_ends_on < $1)) \
                or u.id = any($2)) \
         order by lower(u.display_name), u.id",
    )
    .bind(span.start)
    .bind(&booked)
    .fetch_all(&mut *conn)
    .await?;
    let people = people
        .into_iter()
        .map(|(id, name, freelancer, ends, manages)| WindowPerson {
            id: UserId(id),
            name,
            is_freelancer: freelancer.unwrap_or(false),
            access_ends_on: ends,
            manages,
        })
        .collect();

    let mut project_ids: Vec<Uuid> = milestones
        .iter()
        .map(|m| m.project_id.as_uuid())
        .chain(tasks.iter().map(|t| t.project_id.as_uuid()))
        .collect();
    project_ids.sort_unstable();
    project_ids.dedup();
    let projects: Vec<(Uuid, String, String, String)> = sqlx::query_as(
        "select id, code, name, plan_status from app.projects where id = any($1) \
         order by lower(code), id",
    )
    .bind(&project_ids)
    .fetch_all(&mut *conn)
    .await?;
    let projects = projects
        .into_iter()
        .map(|(id, code, name, plan)| {
            Ok(WindowProject {
                id: ProjectId(id),
                code,
                name,
                plan_status: decode("plan status", &plan, PlanStatus::parse(&plan))?,
            })
        })
        .collect::<Result<Vec<_>, sqlx::Error>>()?;

    let (weekdays, holidays) = calendar(conn, span).await?;

    Ok(WindowOutcome::Rows(Window {
        people,
        projects,
        milestones,
        tasks,
        weekdays,
        holidays,
    }))
}
