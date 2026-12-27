//! The retry rule's data: working days, the parked list, bringing leads back and closing them.

use chrono::{DateTime, Datelike, NaiveDate, Utc};
use domain::ids::{StudioId, UserId};
use domain::sales::day::settings::{AwayKey, Hours, HoursKey, RetryRule, RetryRuleKey};
use domain::sales::ids::SalesPersonId;
use domain::sales::settings::{RepDay, RepDayKey};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::sales::{people, settings};

/// A rep's working days: their weekdays (`RepDay.working_days`) minus the studio's holidays.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkingDays {
    pub weekdays: Vec<u8>,
    pub holidays: Vec<NaiveDate>,
}

impl WorkingDays {
    pub fn is_working(&self, d: NaiveDate) -> bool {
        let iso = u8::try_from(d.weekday().number_from_monday()).unwrap_or(1);
        self.weekdays.contains(&iso) && !self.holidays.contains(&d)
    }
}

/// The studio's holidays between `from` and `to` (any sales context, the system's included).
pub async fn holidays(
    conn: &mut PgConnection,
    from: NaiveDate,
    to: NaiveDate,
) -> Result<Vec<NaiveDate>, sqlx::Error> {
    sqlx::query_scalar("select d from app.sales_holidays($1, $2) as d")
        .bind(from)
        .bind(to)
        .fetch_all(conn)
        .await
}

/// `rep`'s working days around `day` (a year either way), and their day settings.
pub async fn working_days(
    conn: &mut PgConnection,
    rep: Option<UserId>,
    day: NaiveDate,
) -> Result<(WorkingDays, RepDay), sqlx::Error> {
    let rep_day = match rep {
        Some(r) => settings::rep_get::<RepDayKey>(conn, r).await?,
        None => RepDay::default(),
    };
    let year = chrono::Duration::days(400);
    let holidays = holidays(conn, day - year, day + year).await?;
    Ok((
        WorkingDays {
            weekdays: rep_day.working_days.clone(),
            holidays,
        },
        rep_day,
    ))
}

/// Is `rep` away on `day` (their `day.away` setting)?
pub async fn is_away(
    conn: &mut PgConnection,
    rep: UserId,
    day: NaiveDate,
) -> Result<bool, sqlx::Error> {
    let away = settings::rep_get::<AwayKey>(conn, rep).await?;
    Ok(domain::sales::day::settings::is_away(&away, day))
}

/// The studio's retry rule and working hours.
pub async fn rule_and_hours(
    conn: &mut PgConnection,
    studio: StudioId,
) -> Result<(RetryRule, Hours), sqlx::Error> {
    let rule = settings::get::<RetryRuleKey>(conn, studio).await?;
    let hours = settings::get::<HoursKey>(conn, studio).await?;
    Ok((rule, hours))
}

/// One lead waiting in Parked.
#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct ParkedRow {
    pub person_id: Uuid,
    pub name: String,
    pub company_name: Option<String>,
    pub status: String,
    pub owner_id: Option<Uuid>,
    pub owner_name: Option<String>,
    pub tries: i32,
    pub parked_at: DateTime<Utc>,
    pub last_try_at: Option<DateTime<Utc>>,
}

/// Which leads wait in Parked (`p` is `app.sales_people`): the one rule of [`parked`] and
/// [`parked_count`], so the list and the sidebar's count never differ.
macro_rules! parked_where {
    () => {
        "p.studio_id = app.sales_studio_id() and p.parked_at is not null and p.lane <> 'closed'"
    };
}

/// Parked leads the context sees, longest waiting first, after the keyset `after`.
pub async fn parked(
    conn: &mut PgConnection,
    after: Option<(DateTime<Utc>, Uuid)>,
    limit: i64,
) -> Result<Vec<ParkedRow>, sqlx::Error> {
    let (at, id) = after.unzip();
    sqlx::query_as(concat!(
        "select p.id as person_id, p.name, c.name as company_name, p.status, p.owner_id, \
                u.display_name as owner_name, p.tries, p.parked_at, p.last_try_at \
         from app.sales_people p \
         left join app.companies c on c.id = p.company_id \
         left join app.users u on u.id = p.owner_id \
         where ",
        parked_where!(),
        " and ($1::timestamptz is null or (p.parked_at, p.id) > ($1, $2)) \
         order by p.parked_at, p.id limit $3",
    ))
    .bind(at)
    .bind(id)
    .bind(limit)
    .fetch_all(conn)
    .await
}

/// How many leads the context sees in Parked: the length of the whole [`parked`] list.
pub async fn parked_count(conn: &mut PgConnection) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar(concat!(
        "select count(*) from app.sales_people p where ",
        parked_where!()
    ))
    .fetch_one(conn)
    .await
}

/// Bring parked leads back: when `to` is given they move to that rep first, then they start
/// afresh as after any move by the sales manager ([`people::start_afresh`], round 5, 1.6): tries
/// 0, not parked, due again from the start of the owner's next working day. A lead brought back
/// to its own rep, which the rule moved once, is not moved by it again; one brought back to
/// another rep is free to move on again, as after Assign (round 6, 1.4: sdr #8). Returns the
/// people brought back. People who are not parked, or not visible, are left alone, and so is a
/// lead with no rep brought back to nobody (it stays in Parked: round 6, 1.2).
pub async fn bring_back(
    conn: &mut PgConnection,
    studio: StudioId,
    actor: UserId,
    ids: &[Uuid],
    to: Option<UserId>,
    now: DateTime<Utc>,
) -> Result<Vec<Uuid>, sqlx::Error> {
    let found: Vec<(Uuid, Option<Uuid>)> = sqlx::query_as(
        "select id, owner_id from app.sales_people \
         where id = any($1) and parked_at is not null and lane <> 'closed' \
         order by id for update",
    )
    .bind(ids)
    .fetch_all(&mut *conn)
    .await?;
    let mut owners = Vec::with_capacity(found.len());
    let (mut moved, mut kept) = (Vec::new(), Vec::new());
    for (id, owner) in &found {
        let mut owner = owner.map(UserId);
        if let Some(to) = to
            && owner != Some(to)
        {
            people::assign_person(conn, Some(actor), SalesPersonId(*id), Some(to), now).await?;
            owner = Some(to);
            moved.push(*id);
        } else {
            kept.push(*id);
        }
        owners.push((*id, owner));
    }
    let mut back = people::start_afresh(conn, &moved, true, now).await?;
    back.extend(people::start_afresh(conn, &kept, false, now).await?);
    back.sort();
    for (id, owner) in owners {
        people::hint_person(conn, studio, owner, SalesPersonId(id)).await?;
    }
    Ok(back)
}

/// Parked people (of `ids`) the context sees, for closing.
pub async fn parked_ids(conn: &mut PgConnection, ids: &[Uuid]) -> Result<Vec<Uuid>, sqlx::Error> {
    sqlx::query_scalar(
        "select id from app.sales_people where id = any($1) and parked_at is not null \
         and lane <> 'closed' order by id",
    )
    .bind(ids)
    .fetch_all(conn)
    .await
}
