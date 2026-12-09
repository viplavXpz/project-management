//! Sharing out fresh leads (design §9.2). Runs in the system context (the top-up job): it sees
//! the unassigned pool, which no rep does.
//!
//! Safe to run twice, and twice at once: each rep's `sales_topups` row for their day is locked
//! first (reps in id order, so two runs never wait on each other in a circle), their need is
//! worked out from Today and the day's calls after the lock, the pool is read `for update skip locked`, and a
//! company is given only while it still has no rep.

use chrono::{DateTime, NaiveTime, Utc};
use domain::ids::{StudioId, UserId};
use domain::sales::day::settings::{TakesKey, is_away};
use domain::sales::day::topup::{CompanyOrPerson, PoolLead, RepNeed, need, plan};
use domain::sales::day::{local_day, zone_or_default};
use domain::sales::ids::{SalesCompanyId, SalesPersonId};
use domain::sales::settings::RepDayKey;
use sqlx::PgConnection;
use uuid::Uuid;

use super::{retry, today};
use crate::sales::{people, settings};

/// The words on the Owner timeline entry of a shared-out lead.
pub const SHARED_OUT: &str = "Shared out for today";

/// When the morning top-up runs, in the rep's own time.
pub fn morning_time() -> NaiveTime {
    NaiveTime::from_hms_opt(6, 0, 0).unwrap_or(NaiveTime::MIN)
}

/// What one run gave one rep.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Given {
    pub rep: UserId,
    /// People counted against the rep's need.
    pub people: u32,
}

/// (person, company, company owner, country, segment, list)
type PoolRow = (
    Uuid,
    Option<Uuid>,
    Option<Uuid>,
    Option<String>,
    Option<String>,
    Option<Uuid>,
);

/// Top `reps` up to their targets at `now`. A rep is skipped on a day that is not a working
/// day for them, on a day they are away, and (when `morning`) once the morning top-up of their
/// day has run. Call it in the system context.
pub async fn top_up(
    conn: &mut PgConnection,
    studio: StudioId,
    reps: &[UserId],
    now: DateTime<Utc>,
    morning: bool,
) -> Result<Vec<Given>, sqlx::Error> {
    let mut reps = reps.to_vec();
    reps.sort();
    reps.dedup();
    let mut needs = Vec::new();
    let mut days = Vec::new();
    for rep in reps {
        let rep_day = settings::rep_get::<RepDayKey>(conn, rep).await?;
        let zone = zone_or_default(Some(&rep_day.time_zone), None);
        let day = local_day(now, zone);
        let (working, _) = retry::working_days(conn, Some(rep), day).await?;
        let away = settings::rep_get::<domain::sales::day::settings::AwayKey>(conn, rep).await?;
        if !working.is_working(day) || is_away(&away, day) {
            continue;
        }
        sqlx::query(
            "insert into app.sales_topups (studio_id, rep_id, day) values ($1, $2, $3) \
             on conflict (rep_id, day) do nothing",
        )
        .bind(studio.as_uuid())
        .bind(rep.as_uuid())
        .bind(day)
        .execute(&mut *conn)
        .await?;
        let morning_at: Option<DateTime<Utc>> = sqlx::query_scalar(
            "select morning_at from app.sales_topups where rep_id = $1 and day = $2 for update",
        )
        .bind(rep.as_uuid())
        .bind(day)
        .fetch_one(&mut *conn)
        .await?;
        if morning && morning_at.is_some() {
            continue;
        }
        // People called today count toward the target as well as those still waiting on
        // Today, so a rep who works through the list is not given it again (design §7.1,
        // review finding C2).
        let data = today::build(conn, studio, rep, now, 1).await?;
        let waiting = today::listed_not_called(conn, studio, rep, &data).await?;
        let counted = waiting + data.called_today;
        let takes = settings::rep_get::<TakesKey>(conn, rep).await?;
        days.push((rep, day));
        needs.push(RepNeed {
            rep: rep.as_uuid(),
            need: need(rep_day.target, counted),
            takes,
        });
    }
    let wanted: i64 = needs.iter().map(|n| i64::from(n.need)).sum();
    let pool = if wanted > 0 {
        pool(conn, studio, (wanted * 4 + 50).min(5000)).await?
    } else {
        Vec::new()
    };
    let shares = plan(&needs, &pool);
    let mut given: Vec<Given> = needs
        .iter()
        .map(|n| Given {
            rep: UserId(n.rep),
            people: 0,
        })
        .collect();
    let mut moved: Vec<Uuid> = Vec::new();
    for share in &shares {
        let to = UserId(share.rep);
        let ok = match share.unit {
            CompanyOrPerson::Company(c) => {
                // Given meanwhile by another run? Then it stays where it is.
                let owner: Option<Option<Uuid>> = sqlx::query_scalar(
                    "select owner_id from app.sales_companies where id = $1 for update",
                )
                .bind(c)
                .fetch_optional(&mut *conn)
                .await?;
                match owner {
                    Some(None) => {
                        people::assign_company(conn, None, SalesCompanyId(c), Some(to), now)
                            .await?;
                        true
                    }
                    Some(Some(o)) if o == share.rep && !share.counted => {
                        // A pool person at a company the rep already owns.
                        people::assign_company(conn, None, SalesCompanyId(c), Some(to), now)
                            .await?;
                        true
                    }
                    _ => false,
                }
            }
            CompanyOrPerson::Person(p) => {
                people::assign_person(conn, None, SalesPersonId(p), Some(to), now).await?;
                true
            }
        };
        if !ok {
            continue;
        }
        moved.push(share.rep);
        if share.counted
            && let Some(g) = given.iter_mut().find(|g| g.rep == to)
        {
            g.people += share.people;
        }
    }
    if !moved.is_empty() {
        sqlx::query(
            "update app.sales_timeline t set summary = $3 \
             from app.sales_people p \
             where t.person_id = p.id and t.studio_id = $1 and t.kind = 'owner' and t.at = $2 \
               and t.actor_id is null and t.summary = '' and p.owner_id = any($4)",
        )
        .bind(studio.as_uuid())
        .bind(now)
        .bind(SHARED_OUT)
        .bind(&moved)
        .execute(&mut *conn)
        .await?;
    }
    for (rep, day) in days {
        let n = given.iter().find(|g| g.rep == rep).map_or(0, |g| g.people);
        sqlx::query(
            "update app.sales_topups set given = given + $3, ran_at = $4, \
               morning_at = case when $5 then $4 else morning_at end \
             where rep_id = $1 and day = $2",
        )
        .bind(rep.as_uuid())
        .bind(day)
        .bind(i32::try_from(n).unwrap_or(i32::MAX))
        .bind(now)
        .bind(morning)
        .execute(&mut *conn)
        .await?;
    }
    Ok(given)
}

/// The unassigned pool, in sharing order: list priority, then lead date, then id. People with
/// no rep, in the working lane, still UNKNOWN or FU, not do-not-contact, not parked, with a
/// valid main number. Never an unknown caller: they wait in the Inbox for a rep to claim them
/// (design §8.6, fix S3). Rows another run holds are skipped.
async fn pool(
    conn: &mut PgConnection,
    studio: StudioId,
    limit: i64,
) -> Result<Vec<PoolLead>, sqlx::Error> {
    let rows: Vec<PoolRow> = sqlx::query_as(
        "select p.id, p.company_id, c.owner_id, coalesce(p.country, c.country)::text, \
                c.segment, p.list_id \
         from app.sales_people p \
         left join app.sales_companies c on c.id = p.company_id \
         left join app.sales_lists l on l.id = p.list_id \
         where p.studio_id = $1 and p.owner_id is null and p.lane = 'working' \
           and p.status in ('UNKNOWN', 'FU') and not p.do_not_contact and p.parked_at is null \
           and not p.unknown_caller \
           and exists (select 1 from app.sales_phones ph \
                       where ph.person_id = p.id and ph.is_main and ph.valid) \
         order by coalesce(l.priority, 2147483647), p.lead_date nulls last, p.id \
         limit $2 \
         for update of p skip locked",
    )
    .bind(studio.as_uuid())
    .bind(limit)
    .fetch_all(conn)
    .await?;
    Ok(rows
        .into_iter()
        .map(
            |(person, company, company_owner, country, segment, list)| PoolLead {
                person,
                company,
                company_owner,
                country,
                segment,
                list,
            },
        )
        .collect())
}
