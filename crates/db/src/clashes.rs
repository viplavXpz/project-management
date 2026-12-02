//! Open double-bookings: who is booked on two things at once, from today over the next
//! [`LOOK_AHEAD_DAYS`]. One loader for the studio home, the daily summary and the notifier's
//! announcement scan. Runs in the caller's RLS context, or as the notifier (which sees every
//! studio, so the studio is always given).

use std::collections::HashMap;

use chrono::{Duration, NaiveDate};
use domain::ids::{MilestoneId, ProjectId, StudioId, TaskId, UserId};
use domain::planning::{MilestoneKind, WorkStatus};
use domain::schedule::{
    Booking, BookingSource, Calendar, ItemRef, Span, counts_as_booking, overbookings_within,
};
use sqlx::PgConnection;
use uuid::Uuid;

/// How far ahead a clash is spoken about.
pub const LOOK_AHEAD_DAYS: i64 = 30;

/// One booked thing of a clash.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClashItem {
    pub project: ProjectId,
    pub project_code: String,
    pub project_name: String,
    pub milestone: MilestoneId,
    /// `None`: the whole milestone.
    pub task: Option<TaskId>,
    /// The task's name, or the milestone's.
    pub name: String,
}

/// One person booked on several things on the same working days.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Clash {
    pub person: UserId,
    pub person_name: String,
    pub span: Span,
    pub items: Vec<ClashItem>,
}

impl Clash {
    /// Stable for one person and interval (gate ruling P-4).
    pub fn key(&self) -> String {
        format!(
            "clash:{}:{}:{}",
            self.person, self.span.start, self.span.end
        )
    }
}

#[derive(sqlx::FromRow)]
struct TaskRow {
    id: Uuid,
    milestone_id: Uuid,
    name: String,
    status: String,
    planned_start: NaiveDate,
    planned_end: NaiveDate,
    assignee_user_id: Option<Uuid>,
    dates_placeholder: bool,
    project_id: Uuid,
    code: String,
    project_name: String,
}

#[derive(sqlx::FromRow)]
struct MilestoneRow {
    id: Uuid,
    name: String,
    kind: String,
    status: String,
    planned_start: NaiveDate,
    planned_end: NaiveDate,
    dates_placeholder: bool,
    people: Vec<Uuid>,
    project_id: Uuid,
    code: String,
    project_name: String,
}

/// Every booking of `studio` in `window` on the projects `sees` accepts, and what each item is.
async fn bookings(
    conn: &mut PgConnection,
    studio: StudioId,
    window: Span,
    sees: impl Fn(ProjectId) -> bool,
) -> Result<(Vec<Booking>, HashMap<ItemRef, ClashItem>), sqlx::Error> {
    let mut out = vec![];
    let mut labels = HashMap::new();
    let tasks: Vec<TaskRow> = sqlx::query_as(
        "select t.id, t.milestone_id, t.name, t.status, t.planned_start, t.planned_end, \
                t.assignee_user_id, m.dates_placeholder, t.project_id, p.code, \
                p.name as project_name \
         from app.tasks t join app.milestones m on m.id = t.milestone_id \
         join app.projects p on p.id = t.project_id and p.archived_at is null \
         where t.studio_id = $1 and t.planned_start <= $3 and t.planned_end >= $2",
    )
    .bind(studio.as_uuid())
    .bind(window.start)
    .bind(window.end)
    .fetch_all(&mut *conn)
    .await?;
    for t in tasks {
        let (Some(person), Some(status), Some(span)) = (
            t.assignee_user_id,
            WorkStatus::parse(&t.status),
            Span::new(t.planned_start, t.planned_end),
        ) else {
            continue;
        };
        let project = ProjectId(t.project_id);
        if !sees(project) || !counts_as_booking(BookingSource::Task, status, t.dates_placeholder) {
            continue;
        }
        let item = ItemRef::Task(TaskId(t.id));
        out.push(Booking {
            person: UserId(person),
            item,
            span,
        });
        labels.insert(
            item,
            ClashItem {
                project,
                project_code: t.code,
                project_name: t.project_name,
                milestone: MilestoneId(t.milestone_id),
                task: Some(TaskId(t.id)),
                name: t.name,
            },
        );
    }
    let milestones: Vec<MilestoneRow> = sqlx::query_as(
        "select m.id, m.name, m.kind, m.status, m.planned_start, m.planned_end, \
                m.dates_placeholder, \
                coalesce((select array_agg(ma.user_id) from app.milestone_assignees ma \
                          where ma.milestone_id = m.id), '{}'::uuid[]) as people, \
                m.project_id, p.code, p.name as project_name \
         from app.milestones m \
         join app.projects p on p.id = m.project_id and p.archived_at is null \
         where m.studio_id = $1 and m.planned_start <= $3 and m.planned_end >= $2 \
           and not exists (select 1 from app.tasks t where t.milestone_id = m.id)",
    )
    .bind(studio.as_uuid())
    .bind(window.start)
    .bind(window.end)
    .fetch_all(&mut *conn)
    .await?;
    for m in milestones {
        let (Some(kind), Some(status), Some(span)) = (
            MilestoneKind::parse(&m.kind),
            WorkStatus::parse(&m.status),
            Span::new(m.planned_start, m.planned_end),
        ) else {
            continue;
        };
        let project = ProjectId(m.project_id);
        let source = BookingSource::WholeMilestone(kind);
        if !sees(project) || !counts_as_booking(source, status, m.dates_placeholder) {
            continue;
        }
        let item = ItemRef::Milestone(MilestoneId(m.id));
        for person in m.people {
            out.push(Booking {
                person: UserId(person),
                item,
                span,
            });
        }
        labels.insert(
            item,
            ClashItem {
                project,
                project_code: m.code,
                project_name: m.project_name,
                milestone: MilestoneId(m.id),
                task: None,
                name: m.name,
            },
        );
    }
    Ok((out, labels))
}

/// The days bookings are read over: wide on both sides, so a clash's interval is its own and
/// does not move with the day it is looked at (P-4: announced once per interval).
fn read_window(today: NaiveDate) -> Option<Span> {
    Span::new(today - Duration::days(366), today + Duration::days(366))
}

/// Every clash of `studio` that is not over on `today` and starts within [`LOOK_AHEAD_DAYS`],
/// on the projects `sees` accepts. Three statements whatever the number of clashes.
pub async fn open(
    conn: &mut PgConnection,
    studio: StudioId,
    cal: &Calendar<'_>,
    today: NaiveDate,
    sees: impl Fn(ProjectId) -> bool,
) -> Result<Vec<Clash>, sqlx::Error> {
    let Some(window) = read_window(today) else {
        return Ok(vec![]);
    };
    let (all, items) = bookings(conn, studio, window, sees).await?;
    let found: Vec<_> = overbookings_within(&all, cal, window)
        .into_iter()
        .filter(|o| o.span.end >= today && o.span.start <= today + Duration::days(LOOK_AHEAD_DAYS))
        .collect();
    let people: Vec<Uuid> = found.iter().map(|o| o.person.as_uuid()).collect();
    let names: Vec<(Uuid, String)> =
        sqlx::query_as("select id, display_name from app.users where id = any($1)")
            .bind(&people)
            .fetch_all(&mut *conn)
            .await?;
    let names: HashMap<Uuid, String> = names.into_iter().collect();
    Ok(found
        .into_iter()
        .map(|o| Clash {
            person: o.person,
            person_name: names.get(&o.person.as_uuid()).cloned().unwrap_or_default(),
            span: o.span,
            items: o
                .items
                .iter()
                .filter_map(|i| items.get(i).cloned())
                .collect(),
        })
        .collect())
}
