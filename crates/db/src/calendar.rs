//! The studio's working calendar: working weekdays, hours and holidays (Admin-editable).
//! Changes apply going forward; they never move dates a client already agreed.

use chrono::{NaiveDate, NaiveTime, Weekday};
use sqlx::PgConnection;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Calendar {
    pub weekdays: Vec<Weekday>,
    pub day_start: NaiveTime,
    pub day_end: NaiveTime,
    pub holidays: Vec<(NaiveDate, String)>,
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

fn iso(day: Weekday) -> i16 {
    i16::try_from(day.number_from_monday()).unwrap_or(1)
}

pub async fn get(conn: &mut PgConnection) -> Result<Calendar, sqlx::Error> {
    let (days, day_start, day_end): (Vec<i16>, NaiveTime, NaiveTime) = sqlx::query_as(
        "select working_weekdays, day_start, day_end from app.working_calendar \
         where studio_id = app.current_studio_id()",
    )
    .fetch_one(&mut *conn)
    .await?;
    let holidays = sqlx::query_as("select on_date, name from app.holidays order by on_date")
        .fetch_all(&mut *conn)
        .await?;
    let mut weekdays: Vec<Weekday> = days.into_iter().filter_map(weekday_from_iso).collect();
    weekdays.sort_by_key(|d| d.number_from_monday());
    Ok(Calendar {
        weekdays,
        day_start,
        day_end,
        holidays,
    })
}

/// Replace the calendar (weekdays, hours and the whole holiday list).
pub async fn put(conn: &mut PgConnection, c: &Calendar) -> Result<(), sqlx::Error> {
    let days: Vec<i16> = c.weekdays.iter().map(|d| iso(*d)).collect();
    sqlx::query(
        "update app.working_calendar set working_weekdays = $1, day_start = $2, day_end = $3 \
         where studio_id = app.current_studio_id()",
    )
    .bind(days)
    .bind(c.day_start)
    .bind(c.day_end)
    .execute(&mut *conn)
    .await?;
    sqlx::query("delete from app.holidays where studio_id = app.current_studio_id()")
        .execute(&mut *conn)
        .await?;
    for (date, name) in &c.holidays {
        sqlx::query(
            "insert into app.holidays (studio_id, on_date, name) \
             values (app.current_studio_id(), $1, $2) on conflict do nothing",
        )
        .bind(date)
        .bind(name)
        .execute(&mut *conn)
        .await?;
    }
    Ok(())
}

/// The working weekdays and holiday dates of `studio`, for anyone of that studio, clients
/// included (`app.studio_working_days`): the one due-day rule
/// (`domain::needs_you::client_due_on`, SPEC-3) runs on the live calendar for every audience.
/// A studio without a calendar row works Monday to Saturday.
pub async fn working_days(
    conn: &mut PgConnection,
    studio: uuid::Uuid,
) -> Result<(Vec<Weekday>, Vec<NaiveDate>), sqlx::Error> {
    let row: Option<(Vec<i16>, Vec<NaiveDate>)> =
        sqlx::query_as("select weekdays, holidays from app.studio_working_days($1)")
            .bind(studio)
            .fetch_optional(conn)
            .await?;
    let (days, holidays) = row.unwrap_or_else(|| (vec![1, 2, 3, 4, 5, 6], Vec::new()));
    let mut weekdays: Vec<Weekday> = days.into_iter().filter_map(weekday_from_iso).collect();
    weekdays.sort_by_key(|d| d.number_from_monday());
    Ok((weekdays, holidays))
}
