//! The double-booking scan (catalogue `DoubleBooked`): once a day, at or after 09:15 IST on a
//! studio working day, over today and the next 30 days, tell the people who edit the schedule
//! about every interval where one person is booked on two things at once. Never the person
//! booked. Announced once per (person, interval): `clash:{person}:{start}:{end}` (gate ruling
//! P-4); a clash whose interval changes is a new one. The daily digest lists every clash that
//! is still open (`db::clashes`, the same source). Outbox rows are kept 30 days, so a clash still open after a
//! month is announced once more.

use chrono::{DateTime, NaiveDate, NaiveTime, Utc};
use domain::capability::Cap;
use domain::ids::{StudioId, UserId};
use domain::notify::wording::EventFacts;
use domain::planning::today_ist;
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

use crate::NotifyError;
use crate::facts::Loaded;
use crate::outbox::OutboxRow;
use crate::recipients::Who;
use crate::waiting::studio_calendar;

pub const SCAN_AT_IST: NaiveTime = NaiveTime::from_hms_opt(9, 15, 0).unwrap();

/// Whether the day's scan may run at `now`.
pub fn due_now(now: DateTime<Utc>) -> bool {
    now.with_timezone(&domain::clock::studio_tz()).time() >= SCAN_AT_IST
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
        let open = db::clashes::open(&mut conn, studio, &cal, today, |_| true).await?;
        // A clash that was fixed is over: its announcement stops counting, so the same
        // interval booked again later is told again (NOTIFY-12). Only the key is set aside;
        // the row and what hangs off it stay.
        let open_keys: Vec<String> = open.iter().map(db::clashes::Clash::key).collect();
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
                .map(|i| json!(format!("{}: {}", i.project_code, i.name)))
                .collect();
            let data = json!({
                "event": "double_booked",
                "person": o.person_name,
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
            .bind(o.key())
            .execute(&mut *conn)
            .await?
            .rows_affected();
            written += u32::try_from(n).unwrap_or(0);
        }
    }
    Ok(written)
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
        batch_items: vec![],
        in_app_only: vec![],
    })
}
