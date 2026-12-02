//! The double-booking scan (catalogue `DoubleBooked`): once a day, at or after 09:15 IST on a
//! studio working day, over today and the next 30 days, tell the people who edit the schedule
//! about every interval where one person is booked on two things at once. Never the person
//! booked. Announced once per (person, interval): `clash:{person}:{start}:{end}` (gate ruling
//! P-4); a clash whose interval changes is a new one. The daily digest lists every clash that
//! is still open ([`open_lines`]). Outbox rows are kept 30 days, so a clash still open after a
//! month is announced once more.

use std::collections::HashMap;

use chrono::{DateTime, Duration, NaiveDate, NaiveTime, Utc};
use domain::capability::Cap;
use domain::ids::{MilestoneId, StudioId, TaskId, UserId};
use domain::notify::wording::EventFacts;
use domain::planning::{MilestoneKind, WorkStatus, today_ist};
use domain::schedule::{
    Booking, BookingSource, ItemRef, Span, counts_as_booking, overbookings_within,
};
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};
use uuid::Uuid;

use crate::NotifyError;
use crate::facts::Loaded;
use crate::outbox::OutboxRow;
use crate::recipients::Who;
use crate::waiting::studio_calendar;

pub const SCAN_AT_IST: NaiveTime = NaiveTime::from_hms_opt(9, 15, 0).unwrap();
/// How far ahead the scan looks.
pub const LOOK_AHEAD_DAYS: i64 = 30;

/// Whether the day's scan may run at `now`.
pub fn due_now(now: DateTime<Utc>) -> bool {
    now.with_timezone(&domain::clock::studio_tz()).time() >= SCAN_AT_IST
}

type TaskRow = (
    Uuid,
    String,
    String,
    NaiveDate,
    NaiveDate,
    Option<Uuid>,
    bool,
    String,
);
type MilestoneRow = (
    Uuid,
    String,
    String,
    String,
    NaiveDate,
    NaiveDate,
    bool,
    Vec<Uuid>,
    String,
);

/// Every booking of `studio` in `window` and a label for each item ("LUM: Lighting pass").
async fn bookings(
    conn: &mut PgConnection,
    studio: StudioId,
    window: Span,
) -> Result<(Vec<Booking>, HashMap<ItemRef, String>), sqlx::Error> {
    let mut out = vec![];
    let mut labels = HashMap::new();
    let tasks: Vec<TaskRow> = sqlx::query_as(
        "select t.id, t.name, t.status, t.planned_start, t.planned_end, t.assignee_user_id, \
                m.dates_placeholder, p.code \
         from app.tasks t join app.milestones m on m.id = t.milestone_id \
         join app.projects p on p.id = t.project_id and p.archived_at is null \
         where t.studio_id = $1 and t.planned_start <= $3 and t.planned_end >= $2",
    )
    .bind(studio.as_uuid())
    .bind(window.start)
    .bind(window.end)
    .fetch_all(&mut *conn)
    .await?;
    for (id, name, status, start, end, assignee, placeholder, code) in tasks {
        let (Some(person), Some(status), Some(span)) =
            (assignee, WorkStatus::parse(&status), Span::new(start, end))
        else {
            continue;
        };
        if counts_as_booking(BookingSource::Task, status, placeholder) {
            let item = ItemRef::Task(TaskId(id));
            out.push(Booking {
                person: UserId(person),
                item,
                span,
            });
            labels.insert(item, format!("{code}: {name}"));
        }
    }
    let milestones: Vec<MilestoneRow> = sqlx::query_as(
        "select m.id, m.name, m.kind, m.status, m.planned_start, m.planned_end, \
                m.dates_placeholder, \
                coalesce((select array_agg(ma.user_id) from app.milestone_assignees ma \
                          where ma.milestone_id = m.id), '{}'::uuid[]), p.code \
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
    for (id, name, kind, status, start, end, placeholder, people, code) in milestones {
        let (Some(kind), Some(status), Some(span)) = (
            MilestoneKind::parse(&kind),
            WorkStatus::parse(&status),
            Span::new(start, end),
        ) else {
            continue;
        };
        if !counts_as_booking(BookingSource::WholeMilestone(kind), status, placeholder) {
            continue;
        }
        let item = ItemRef::Milestone(MilestoneId(id));
        for person in people {
            out.push(Booking {
                person: UserId(person),
                item,
                span,
            });
        }
        labels.insert(item, format!("{code}: {name}"));
    }
    Ok((out, labels))
}

/// Write today's double-booking rows. Returns the number of new outbox rows.
pub async fn scan(db: &PgPool, now: DateTime<Utc>) -> Result<u32, NotifyError> {
    if !due_now(now) {
        return Ok(0);
    }
    let today = today_ist(now);
    let mut conn = db.acquire().await?;
    let studios: Vec<Uuid> = sqlx::query_scalar("select id from app.studios")
        .fetch_all(&mut *conn)
        .await?;
    let mut written = 0;
    for studio in studios {
        let studio = StudioId(studio);
        let calendar = studio_calendar(&mut conn, studio).await?;
        let cal = calendar.cal();
        if !cal.is_working(today) {
            continue;
        }
        let Some(window) = read_window(today) else {
            continue;
        };
        let (all, labels) = bookings(&mut conn, studio, window).await?;
        let open: Vec<_> = overbookings_within(&all, &cal, window)
            .into_iter()
            .filter(|o| concerns(&o.span, today))
            .collect();
        // A clash that was fixed is over: its announcement stops counting, so the same
        // interval booked again later is told again (NOTIFY-12). Only the key is set aside;
        // the row and what hangs off it stay.
        let open_keys: Vec<String> = open.iter().map(clash_key).collect();
        sqlx::query(
            "update app.notify_outbox set dedupe_key = dedupe_key || ':over:' || id::text              where studio_id = $1 and source = 'scan' and action = 'double_booked'                and dedupe_key like 'clash:%' and dedupe_key not like '%:over:%'                and not (dedupe_key = any($2))",
        )
        .bind(studio.as_uuid())
        .bind(&open_keys)
        .execute(&mut *conn)
        .await?;
        for o in &open {
            let names: Vec<Value> = o
                .items
                .iter()
                .filter_map(|i| labels.get(i))
                .map(|l| json!(l))
                .collect();
            let person: Option<String> =
                sqlx::query_scalar("select display_name from app.users where id = $1")
                    .bind(o.person.as_uuid())
                    .fetch_optional(&mut *conn)
                    .await?;
            let data = json!({
                "event": "double_booked",
                "person": person.unwrap_or_default(),
                "person_id": o.person,
                "from": o.span.start,
                "to": o.span.end,
                "items": names,
            });
            let n = sqlx::query(
                "insert into app.notify_outbox \
                   (studio_id, source, action, data, at, dedupe_key) \
                 values ($1, 'scan', 'double_booked', $2, $3, $4) \
                 on conflict (studio_id, dedupe_key) do nothing",
            )
            .bind(studio.as_uuid())
            .bind(data)
            .bind(now)
            .bind(clash_key(o))
            .execute(&mut *conn)
            .await?
            .rows_affected();
            written += u32::try_from(n).unwrap_or(0);
        }
    }
    Ok(written)
}

/// The dedupe key of a clash: one announcement per (person, interval) while it stays open.
fn clash_key(o: &domain::schedule::Overbooking) -> String {
    format!("clash:{}:{}:{}", o.person, o.span.start, o.span.end)
}

/// The days bookings are read over: wide on both sides, so a clash's interval is its own and
/// does not move with the day it is looked at (P-4: announced once per interval).
fn read_window(today: NaiveDate) -> Option<Span> {
    Span::new(today - Duration::days(366), today + Duration::days(366))
}

/// A clash the scan speaks about: not over yet, and starting within [`LOOK_AHEAD_DAYS`].
fn concerns(span: &Span, today: NaiveDate) -> bool {
    span.end >= today && span.start <= today + Duration::days(LOOK_AHEAD_DAYS)
}

/// Every clash of `studio` from `today` over the next [`LOOK_AHEAD_DAYS`], one line each
/// ("Arjun Artist is double-booked 8–10 Dec: KES: Lighting pass, KES: Look dev"), for the
/// digest (P-4).
pub async fn open_lines(
    conn: &mut PgConnection,
    studio: StudioId,
    today: NaiveDate,
) -> Result<Vec<String>, sqlx::Error> {
    let calendar = studio_calendar(conn, studio).await?;
    let cal = calendar.cal();
    let Some(window) = read_window(today) else {
        return Ok(vec![]);
    };
    let (all, labels) = bookings(conn, studio, window).await?;
    let mut out = vec![];
    for o in overbookings_within(&all, &cal, window) {
        if !concerns(&o.span, today) {
            continue;
        }
        let person: Option<String> =
            sqlx::query_scalar("select display_name from app.users where id = $1")
                .bind(o.person.as_uuid())
                .fetch_optional(&mut *conn)
                .await?;
        let items: Vec<&str> = o
            .items
            .iter()
            .filter_map(|i| labels.get(i))
            .map(String::as_str)
            .collect();
        out.push(format!(
            "{} is double-booked {}: {}",
            person.unwrap_or_default(),
            domain::notify::wording::range(o.span.start, o.span.end),
            items.join(", ")
        ));
    }
    Ok(out)
}

fn date(v: &Value, key: &str) -> Option<NaiveDate> {
    v.get(key)?.as_str()?.parse().ok()
}

/// The facts and recipients of a double-booking row: the people who edit the schedule, never
/// the person who is booked.
pub fn load(row: &OutboxRow) -> Option<Loaded> {
    let d = &row.data;
    let person = d.get("person")?.as_str()?.to_string();
    let booked = d
        .get("person_id")
        .and_then(Value::as_str)
        .and_then(|s| Uuid::parse_str(s).ok())
        .map(UserId);
    let items = d
        .get("items")?
        .as_array()?
        .iter()
        .filter_map(|i| i.as_str().map(str::to_string))
        .collect();
    Some(Loaded {
        facts: EventFacts::DoubleBooked {
            person,
            from: date(d, "from")?,
            to: date(d, "to")?,
            items,
        },
        project: None,
        who: vec![Who::StudioGlobal(Cap::ScheduleEdit)],
        else_client_all: false,
        exclude: booked.into_iter().collect(),
        target: "/schedule".to_string(),
        dedupe_by_subject: false,
        inbox: false,
        batch_item: None,
    })
}
