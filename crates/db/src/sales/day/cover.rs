//! Leave and leavers (design §9.3). A cover lets one rep work an away colleague's due
//! follow-ups, call-backs and retries for some dates, without changing who owns them
//! (`app.sales_extra_person_ids()`); a hand-over gives a leaver's whole book away.

use chrono::{DateTime, NaiveDate, Utc};
use domain::ids::{StudioId, UserId};
use domain::sales::day::settings::{Away, AwayKey};
use domain::sales::day::{day_bounds, local_day, zone_or_default};
use domain::sales::ids::SalesPersonId;
use domain::sales::live::SalesTopic;
use domain::sales::market::Market;
use domain::sales::settings::RepDayKey;
use serde_json::json;
use sqlx::PgConnection;
use uuid::Uuid;

use crate::audit::{self, AuditEntry};
use crate::sales::{live, people, settings};

/// One cover, with the two reps' names.
#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct CoverRow {
    pub id: Uuid,
    pub covered_rep: Uuid,
    pub covered_name: String,
    pub covering_rep: Uuid,
    pub covering_name: String,
    pub from_on: NaiveDate,
    pub to_on: NaiveDate,
    pub active: bool,
    pub created_at: DateTime<Utc>,
}

const COVER_SELECT: &str = "select c.id, c.covered_rep, a.display_name as covered_name, \
       c.covering_rep, b.display_name as covering_name, c.from_on, c.to_on, c.active, c.created_at \
     from app.sales_cover c \
     join app.users a on a.id = c.covered_rep \
     join app.users b on b.id = c.covering_rep";

/// Covers that have not ended before `since`, soonest first.
pub async fn list(conn: &mut PgConnection, since: NaiveDate) -> Result<Vec<CoverRow>, sqlx::Error> {
    sqlx::query_as(&format!(
        "{COVER_SELECT} where c.studio_id = app.sales_studio_id() and c.to_on >= $1 \
         order by c.from_on, c.created_at, c.id limit 200"
    ))
    .bind(since)
    .fetch_all(conn)
    .await
}

/// One cover.
pub async fn get(conn: &mut PgConnection, id: Uuid) -> Result<Option<CoverRow>, sqlx::Error> {
    sqlx::query_as(&format!("{COVER_SELECT} where c.id = $1"))
        .bind(id)
        .fetch_optional(conn)
        .await
}

/// The covered rep's zone, the end of `to` in it, and whether the cover runs on `now`.
async fn timing(
    conn: &mut PgConnection,
    covered: UserId,
    from: NaiveDate,
    to: NaiveDate,
    now: DateTime<Utc>,
) -> Result<(DateTime<Utc>, bool), sqlx::Error> {
    let rep_day = settings::rep_get::<RepDayKey>(conn, covered).await?;
    let zone = zone_or_default(Some(&rep_day.time_zone), None);
    let today = local_day(now, zone);
    Ok((day_bounds(to, zone).1, from <= today && today <= to))
}

/// A cover to start: `covering` works `covered`'s due people from `from` to `to`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NewCover {
    pub covered: UserId,
    pub covering: UserId,
    pub from: NaiveDate,
    pub to: NaiveDate,
}

/// Start a cover. The same dates go into the covered rep's away dates (no fresh leads for
/// them). Audited.
pub async fn create(
    conn: &mut PgConnection,
    studio: StudioId,
    actor: UserId,
    new: NewCover,
    now: DateTime<Utc>,
) -> Result<Uuid, sqlx::Error> {
    let NewCover {
        covered,
        covering,
        from,
        to,
    } = new;
    let (until_at, active) = timing(conn, covered, from, to, now).await?;
    let id: Uuid = sqlx::query_scalar(
        "insert into app.sales_cover (studio_id, covered_rep, covering_rep, from_on, to_on, \
           until_at, active, created_by, created_at) \
         values ($1, $2, $3, $4, $5, $6, $7, $8, $9) returning id",
    )
    .bind(studio.as_uuid())
    .bind(covered.as_uuid())
    .bind(covering.as_uuid())
    .bind(from)
    .bind(to)
    .bind(until_at)
    .bind(active)
    .bind(actor.as_uuid())
    .bind(now)
    .fetch_one(&mut *conn)
    .await?;
    let mut away = settings::rep_get::<AwayKey>(conn, covered).await?;
    let range = Away { from, to };
    if !away.contains(&range) {
        away.push(range);
        away.sort_by_key(|a| (a.from, a.to));
        settings::rep_put::<AwayKey>(conn, studio, covered, &away).await?;
    }
    audit::record(
        conn,
        AuditEntry {
            actor: Some(actor),
            preview_of: None,
            action: "sales.cover_started",
            target_type: "sales_cover",
            target_id: Some(id),
            data: json!({ "covered": covered, "covering": covering, "from": from, "to": to }),
            at: now,
        },
    )
    .await?;
    hint_both(conn, studio, covered, covering).await?;
    Ok(id)
}

/// End (delete) a cover; its dates leave the covered rep's away dates. `false` when not found.
pub async fn end(
    conn: &mut PgConnection,
    studio: StudioId,
    actor: UserId,
    id: Uuid,
    now: DateTime<Utc>,
) -> Result<bool, sqlx::Error> {
    let row: Option<(Uuid, Uuid, NaiveDate, NaiveDate)> = sqlx::query_as(
        "delete from app.sales_cover where id = $1 \
         returning covered_rep, covering_rep, from_on, to_on",
    )
    .bind(id)
    .fetch_optional(&mut *conn)
    .await?;
    let Some((covered, covering, from, to)) = row else {
        return Ok(false);
    };
    let (covered, covering) = (UserId(covered), UserId(covering));
    let mut away = settings::rep_get::<AwayKey>(conn, covered).await?;
    let before = away.len();
    away.retain(|a| *a != Away { from, to });
    if away.len() != before {
        settings::rep_put::<AwayKey>(conn, studio, covered, &away).await?;
    }
    audit::record(
        conn,
        AuditEntry {
            actor: Some(actor),
            preview_of: None,
            action: "sales.cover_ended",
            target_type: "sales_cover",
            target_id: Some(id),
            data: json!({ "covered": covered, "covering": covering, "from": from, "to": to }),
            at: now,
        },
    )
    .await?;
    hint_both(conn, studio, covered, covering).await?;
    Ok(true)
}

async fn hint_both(
    conn: &mut PgConnection,
    studio: StudioId,
    covered: UserId,
    covering: UserId,
) -> Result<(), sqlx::Error> {
    live::hint_user(conn, studio, covering, SalesTopic::Today, None).await?;
    live::hint_user(conn, studio, covered, SalesTopic::Today, None).await?;
    live::hint_all(conn, studio, SalesTopic::Board, None).await
}

/// Start and end covers by `now`'s date in each covered rep's zone (the system context's daily
/// tick). Returns how many changed.
pub async fn tick(
    conn: &mut PgConnection,
    studio: StudioId,
    now: DateTime<Utc>,
) -> Result<usize, sqlx::Error> {
    let covers: Vec<(Uuid, Uuid, Uuid, NaiveDate, NaiveDate, bool)> = sqlx::query_as(
        "select id, covered_rep, covering_rep, from_on, to_on, active from app.sales_cover \
         where studio_id = $1 and (active or to_on >= $2::date - 2) for update",
    )
    .bind(studio.as_uuid())
    .bind(now.date_naive())
    .fetch_all(&mut *conn)
    .await?;
    let mut changed = 0;
    for (id, covered, covering, from, to, active) in covers {
        let (_, runs) = timing(conn, UserId(covered), from, to, now).await?;
        if runs == active {
            continue;
        }
        sqlx::query("update app.sales_cover set active = $2 where id = $1")
            .bind(id)
            .bind(runs)
            .execute(&mut *conn)
            .await?;
        hint_both(conn, studio, UserId(covered), UserId(covering)).await?;
        changed += 1;
    }
    Ok(changed)
}

/// What a hand-over did: each taker's count, and the leads that stayed because nobody chosen
/// works their market (22 Dec 2026: same market only).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HandedOver {
    pub got: Vec<(UserId, u32)>,
    /// Leads left with the leaver, by market: nobody chosen works it.
    pub kept: Vec<(Market, u32)>,
}

/// Give `from`'s whole book to `to`, evenly, each lead only to a taker of its market: the sales
/// manager or an Admin takes any lead, an SDR their market's, an SDR with no market yet none.
/// A parked lead starts afresh with its new rep, as after any move by the sales manager
/// ([`people::unpark_moved`], round 5, 1.6). Audited. `dry_run`: nothing is written, the answer says what would happen (with nobody in
/// `to`, every market `from` holds leads in, as kept).
pub async fn hand_over(
    conn: &mut PgConnection,
    actor: UserId,
    from: UserId,
    to: &[(UserId, crate::sales::markets::Taker)],
    dry_run: bool,
    now: DateTime<Utc>,
) -> Result<HandedOver, sqlx::Error> {
    let rows: Vec<(Uuid, String)> = sqlx::query_as(
        "select p.id, p.market from app.sales_people p where p.owner_id = $1 \
         order by p.company_id nulls last, p.id",
    )
    .bind(from.as_uuid())
    .fetch_all(&mut *conn)
    .await?;
    let mut got: Vec<(UserId, u32)> = to.iter().map(|(t, _)| (*t, 0)).collect();
    let mut kept: Vec<(Market, u32)> = Vec::new();
    let mut moved: Vec<Uuid> = Vec::new();
    for m in Market::ALL {
        let people: Vec<Uuid> = rows
            .iter()
            .filter(|(_, pm)| Market::parse(pm).unwrap_or(Market::India) == m)
            .map(|(id, _)| *id)
            .collect();
        if people.is_empty() {
            continue;
        }
        let takers: Vec<usize> = (0..to.len()).filter(|i| to[*i].1.takes(m)).collect();
        if takers.is_empty() {
            kept.push((m, u32::try_from(people.len()).unwrap_or(u32::MAX)));
            continue;
        }
        let sizes: Vec<u32> = vec![1; people.len()];
        let picks = domain::sales::day::cover::split_evenly(&sizes, takers.len());
        for (person, pick) in people.iter().zip(picks.iter()) {
            let i = takers[*pick];
            got[i].1 += 1;
            if dry_run {
                continue;
            }
            people::assign_person(
                conn,
                Some(actor),
                SalesPersonId(*person),
                Some(to[i].0),
                now,
            )
            .await?;
            if to[i].0 != from {
                moved.push(*person);
            }
        }
    }
    if dry_run {
        return Ok(HandedOver { got, kept });
    }
    people::unpark_moved(conn, &moved, now).await?;
    audit::record(
        conn,
        AuditEntry {
            actor: Some(actor),
            preview_of: None,
            action: "sales.handed_over",
            target_type: "user",
            target_id: Some(from.as_uuid()),
            data: json!({
                "to": got.iter().map(|(r, n)| json!({ "rep": r, "people": n })).collect::<Vec<_>>(),
                "kept": kept.iter().map(|(m, n)| json!({ "market": m.as_str(), "people": n })).collect::<Vec<_>>(),
            }),
            at: now,
        },
    )
    .await?;
    Ok(HandedOver { got, kept })
}
