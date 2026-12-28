//! Today, worked out when it is opened (design §7.1): the rep's own people (and those they cover
//! for an away colleague) sorted into the four sections, in one query. The rules of each section
//! are those of `domain::sales::day::today`; "now" is the caller's.

use chrono::{DateTime, NaiveDate, NaiveTime, Utc};
use domain::ids::{StudioId, UserId};
use domain::sales::day::settings::{Hours, RetryRule};
use domain::sales::day::today::{CallsToday, SectionKey};
use domain::sales::day::{day_bounds, local_day, zone_or_default};
use domain::sales::settings::{RepDay, RepDayKey};
use sqlx::PgConnection;
use uuid::Uuid;

use super::retry;
use crate::sales::settings;

/// Rows a section returns at most (its `total` is the true count).
pub const SECTION_CAP: i64 = 100;

/// One person on Today, before the words are put on the row.
#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct TodayRow {
    pub section: String,
    pub total: i64,
    /// How many of Priority's people have no next step (the same on every row).
    pub no_step: i64,
    pub person_id: Uuid,
    pub name: String,
    pub company_name: Option<String>,
    pub status: String,
    pub follow_up_on: Option<NaiveDate>,
    pub follow_up_time: Option<NaiveTime>,
    pub next_try_at: Option<DateTime<Utc>>,
    pub tries: i32,
    pub time_zone: Option<String>,
    pub country: Option<String>,
    pub main_phone: Option<String>,
    pub last_try_at: Option<DateTime<Utc>>,
    /// The person belongs to a colleague this rep covers for.
    pub covered: bool,
    /// Whose lead it is (a covered lead's timed call-back was promised on its owner's clock).
    pub owner_id: Option<Uuid>,
    pub owner_name: Option<String>,
    /// The person's job title (a fresh lead's row says it).
    pub job_title: Option<String>,
    /// The next action with the follow-up and what we are waiting for (CRM feedback, 14 Dec).
    pub follow_up_action: Option<String>,
    pub waiting_for: Option<String>,
    /// A reply waiting for an answer (the `replied` section, D1): its newest moment, whether it
    /// came on WhatsApp (else by email), and its first words.
    pub replied_at: Option<DateTime<Utc>>,
    pub replied_whatsapp: Option<bool>,
    pub reply_preview: Option<String>,
}

/// One section of Today.
#[derive(Debug, Clone, PartialEq)]
pub struct Section {
    pub key: SectionKey,
    pub total: i64,
    pub rows: Vec<TodayRow>,
}

/// Today for one rep, with what the words on the rows need.
#[derive(Debug, Clone, PartialEq)]
pub struct TodayData {
    pub rep: UserId,
    pub rep_day: RepDay,
    /// The rep's calendar day.
    pub today: NaiveDate,
    /// The start of the rep's day.
    pub day_start: DateTime<Utc>,
    /// Different people the rep called today: words only, beside the calls meter.
    pub called_today: i64,
    /// Calls counted today ([`dials_between`]): what the meter and the target count (round 6,
    /// 2.2).
    pub dials_today: i64,
    pub sections: Vec<Section>,
    pub rule: RetryRule,
    pub hours: Hours,
    /// With filters: people in each section before them, by section key. `None` without.
    pub all_totals: Option<std::collections::HashMap<String, i64>>,
    /// Calling hours are kept (9:00 to 19:00 in the lead's time): always, but in the browser
    /// tests that switch them off ([`domain::sales::day::today::CallingHoursOffKey`]).
    pub calling_hours: bool,
    /// The rep's last touch of each listed person today: their last call (or its wrap-up), or the
    /// last try recorded, whichever is later. For [`TodayData::worked`].
    pub touched: std::collections::HashMap<Uuid, DateTime<Utc>>,
    /// The rep's answered and unanswered calls to each listed person today, for a timed
    /// call-back ([`domain::sales::day::today::timed_worked`], round 3).
    pub calls: std::collections::HashMap<Uuid, CallsToday>,
    /// The clock of each colleague this rep covers for: a covered lead's timed call-back was
    /// promised on its owner's clock, not the covering rep's (round 3, tc #8).
    pub owner_zones: std::collections::HashMap<Uuid, chrono_tz::Tz>,
}

impl TodayData {
    /// Everyone already on the list (due, timed, retry and fresh).
    pub fn listed(&self) -> i64 {
        self.sections.iter().map(|s| s.total).sum()
    }

    /// Of Priority's people, those with no next step (listed last so they are never lost, not
    /// as the day's work: the top-up leaves them out, audit 23 Dec).
    pub fn no_step(&self) -> i64 {
        self.sections
            .iter()
            .flat_map(|s| s.rows.first())
            .map(|r| r.no_step)
            .next()
            .unwrap_or(0)
    }

    /// The clock a row's timed call-back was promised on: the rep's own, or for a lead they cover
    /// for, its owner's (round 3, tc #8: a covering rep in another zone saw it hours off).
    pub fn promise_zone(&self, r: &TodayRow) -> chrono_tz::Tz {
        let own = zone_or_default(Some(&self.rep_day.time_zone), None);
        if !r.covered {
            return own;
        }
        r.owner_id
            .and_then(|o| self.owner_zones.get(&o).copied())
            .unwrap_or(own)
    }

    /// A timed call-back's moment ([`TodayData::promise_zone`]), for its reminder.
    pub fn due_at(&self, key: SectionKey, r: &TodayRow) -> Option<DateTime<Utc>> {
        match (key, r.follow_up_on, r.follow_up_time) {
            (SectionKey::Timed, Some(on), Some(at)) => Some(domain::sales::day::local_instant(
                self.promise_zone(r),
                on,
                at,
            )),
            _ => None,
        }
    }

    /// When a timed call-back comes up: 10 minutes before its time, or again after a miss just
    /// before it ([`domain::sales::day::today::timed_comes_up`]). `None` for any other row.
    pub fn comes_up(&self, key: SectionKey, r: &TodayRow) -> Option<DateTime<Utc>> {
        match (key, r.follow_up_on, r.follow_up_time) {
            (SectionKey::Timed, Some(on), Some(at)) => {
                Some(domain::sales::day::today::timed_comes_up(
                    on,
                    at,
                    self.promise_zone(r),
                    self.calls.get(&r.person_id).and_then(|c| c.missed),
                ))
            }
            _ => None,
        }
    }

    /// When a listed person came into their section (a timed call-back when it comes up, a reply
    /// when it came, else the start of the day): [`domain::sales::day::today::listed_since`].
    pub fn listed_since(&self, key: SectionKey, r: &TodayRow) -> DateTime<Utc> {
        domain::sales::day::today::listed_since(
            key,
            r.follow_up_on,
            r.follow_up_time,
            r.replied_at,
            self.day_start,
            self.promise_zone(r),
            self.calls.get(&r.person_id).and_then(|c| c.missed),
        )
    }

    /// Already worked for now: the rep's last call (or try) came after the person came into their
    /// section (audit 23 Dec: a call-back promised this morning for later today is still to make).
    /// A timed call-back only by a call that got through once it came up, or any call at or
    /// after its time (round 3, sdr #3: a miss in its early minutes ticked it for the day). Save
    /// and next, here and in the browser, passes such a person by.
    pub fn worked(&self, key: SectionKey, r: &TodayRow) -> bool {
        if let (SectionKey::Timed, Some(on), Some(at)) = (key, r.follow_up_on, r.follow_up_time) {
            return domain::sales::day::today::timed_worked(
                on,
                at,
                self.promise_zone(r),
                self.calls.get(&r.person_id).copied().unwrap_or_default(),
            );
        }
        domain::sales::day::today::worked_since(
            self.touched.get(&r.person_id).copied(),
            self.listed_since(key, r),
        )
    }

    /// Every listed person [`TodayData::worked`] says is worked for now.
    pub fn worked_ids(&self) -> std::collections::HashSet<Uuid> {
        self.sections
            .iter()
            .flat_map(|s| s.rows.iter().map(move |r| (s.key, r)))
            .filter(|(k, r)| self.worked(*k, r))
            .map(|(_, r)| r.person_id)
            .collect()
    }
}

/// Everyone on a rep's Today, by section (the first part of [`TODAY_SQL`]): `$1` studio, `$2`
/// rep, `$3` the rep's today, `$4` the end of the rep's day.
macro_rules! today_cte {
    () => {
        "
with base as (
    select p.id, p.name, p.company_id, p.owner_id, p.status, p.lane, p.follow_up_on,
           p.follow_up_time, p.next_try_at, p.tries, p.time_zone, p.country::text as country,
           p.list_id, p.lead_date, p.last_call_at, p.last_try_at, p.job_title, p.follow_up_action,
           p.waiting_for, p.needs_whatsapp_at, p.needs_email_at,
           coalesce(p.needs_whatsapp_last_at, p.needs_whatsapp_at) as wa_at,
           coalesce(p.needs_email_last_at, p.needs_email_at) as mail_at,
           p.needs_preview, false as covered
    from app.sales_people p
    -- A do-not-contact lead is on no one's Today (priv #2, round 4); its replies still reach the
    -- Inbox.
    where p.studio_id = $1 and p.owner_id = $2 and p.lane <> 'closed' and p.parked_at is null
      and not p.do_not_contact
    union all
    select p.id, p.name, p.company_id, p.owner_id, p.status, p.lane, p.follow_up_on,
           p.follow_up_time, p.next_try_at, p.tries, p.time_zone, p.country::text as country,
           p.list_id, p.lead_date, p.last_call_at, p.last_try_at, p.job_title, p.follow_up_action,
           p.waiting_for, p.needs_whatsapp_at, p.needs_email_at,
           coalesce(p.needs_whatsapp_last_at, p.needs_whatsapp_at) as wa_at,
           coalesce(p.needs_email_last_at, p.needs_email_at) as mail_at,
           p.needs_preview, true as covered
    from app.sales_people p
    where p.id in (select app.sales_cover_person_ids($2)) and p.owner_id is distinct from $2
      and not p.do_not_contact
),
sectioned as (
    select b.*, l.priority as list_priority,
           case
             when b.needs_whatsapp_at is not null or b.needs_email_at is not null
               then 'replied'
             when b.follow_up_on <= $3 and (b.follow_up_time is null or b.follow_up_on < $3)
               then 'due'
             when b.follow_up_on = $3 and b.follow_up_time is not null then 'timed'
             -- Try again only while retries are on (`day.retry`'s `enabled`, hotfix 28 Dec):
             -- off, these leads stay their rep's but are on no section, so they are neither
             -- listed nor counted toward the target, and fresh leads fill the day.
             when b.next_try_at < $4
                  and not exists (select 1 from app.sales_settings st
                                  where st.studio_id = $1 and st.key = 'day.retry'
                                    and st.value -> 'enabled' = 'false'::jsonb)
               then 'retry'
             when not b.covered and b.lane = 'working' and b.status in ('UNKNOWN', 'FU')
                  and b.tries = 0 and b.last_call_at is null and b.last_try_at is null
                  and b.follow_up_on is null and b.next_try_at is null
               then 'fresh'
             -- No next step (an open working lead with no next action, no retry, no reply and
             -- not fresh): on hold, owner 24 Dec. Such a lead is not on Today, as before, so
             -- `no_step` is 0 until the group comes back as its own section.
           end as section
    from base b
    left join app.sales_lists l on l.id = b.list_id
)"
    };
}

/// The order of the rows inside a section (the same for every section's own key). Priority
/// (`due`) goes by status first, MS, CB, MB, FP, then every other status (the owner's rule B,
/// 23 Dec 2026), and most overdue first inside each status; the leads with no next step last.
macro_rules! rank_order {
    () => {
        "case when s.section = 'replied' then least(s.needs_whatsapp_at, s.needs_email_at) end,
                        case when s.section = 'due' then s.follow_up_on is null end,
                        case when s.section = 'due' then case s.status when 'MS' then 0 when 'CB' then 1
                             when 'MB' then 2 when 'FP' then 3 else 4 end end,
                        case when s.section = 'due' then s.follow_up_on end,
                        case when s.section = 'timed' then s.follow_up_time end,
                        case when s.section = 'retry' then s.next_try_at end,
                        case when s.section = 'fresh' then coalesce(s.list_priority, 2147483647) end,
                        case when s.section = 'fresh' then s.lead_date end nulls last,
                        s.name, s.id"
    };
}

/// The rows of the page: the capped, ranked people with their words.
macro_rules! final_select {
    () => {
        "
select r.section, r.total, r.no_step, r.id as person_id, r.name, c.name as company_name, r.status,
       r.follow_up_on, r.follow_up_time, r.next_try_at, r.tries, r.time_zone, r.country,
       (select ph.e164 from app.sales_phones ph where ph.person_id = r.id and ph.is_main) as main_phone,
       r.last_try_at, r.covered, r.owner_id, u.display_name as owner_name, r.job_title,
       r.follow_up_action,
       r.waiting_for,
       case when r.section = 'replied' then greatest(r.wa_at, r.mail_at) end as replied_at,
       case when r.section = 'replied'
            then r.wa_at is not null and (r.mail_at is null or r.wa_at >= r.mail_at) end
         as replied_whatsapp,
       case when r.section = 'replied' then r.needs_preview end as reply_preview
from ranked r
left join app.companies c on c.id = r.company_id
left join app.users u on u.id = r.owner_id and r.covered
where r.rn <= $5
order by case r.section when 'replied' then 0 when 'due' then 1 when 'timed' then 2 when 'retry' then 3 else 4 end, r.rn
"
    };
}

/// The sectioned list. `$1` studio, `$2` rep, `$3` the rep's today, `$4` the end of the rep's
/// day, `$5` the cap per section.
pub const TODAY_SQL: &str = concat!(
    today_cte!(),
    ",
ranked as (
    select s.*,
           count(*) over (partition by s.section) as total,
           count(*) filter (where s.section = 'due' and s.follow_up_on is null) over () as no_step,
           row_number() over (
               partition by s.section
               order by ",
    rank_order!(),
    "
           ) as rn
    from sectioned s
    where s.section is not null
)",
    final_select!()
);

/// How many people each section holds before any filter: `$1`..`$4` as for [`TODAY_SQL`].
const SECTION_ALL_SQL: &str = concat!(
    today_cte!(),
    "
select s.section, count(*) from sectioned s where s.section is not null group by s.section
"
);

/// How many people on a rep's Today the rep has not worked on yet today (not called, and given
/// no outcome, note, next action, message or meeting: see [`worked_since`]), so that the two
/// counts add up without counting anyone twice: `$1`..`$4` as for [`TODAY_SQL`], `$5` the start
/// of the rep's day. The leads with no next step are left out: they are listed so they are not
/// lost, not as the day's work, and the morning hand-out stays as it was.
pub const LISTED_NOT_CALLED_SQL: &str = concat!(
    today_cte!(),
    "
select count(*) from sectioned s
where s.section is not null
  and not (s.section = 'due' and s.follow_up_on is null)
  and not exists (
      select 1 from app.sales_calls k
      where k.studio_id = $1 and k.rep_id = $2 and k.person_id = s.id
        and k.started_at >= $5 and k.started_at < $4)
  and not exists (
      select 1 from app.sales_timeline t
      where t.studio_id = $1 and t.actor_id = $2 and t.person_id = s.id and t.at >= $5
        and t.kind in ('note', 'status', 'meeting', 'whatsapp', 'email', 'call', 'next_action'))
"
);

/// How many follow-ups on a rep's Today are due now: the `due` section, and the timed call-backs
/// of today that have come up. `$1`..`$4` as for [`TODAY_SQL`], `$5` the latest time on the
/// rep's clock that has come up now (the clock now plus the 10 minutes a timed call-back comes up
/// early: the queue's own moment, round 3, sdr #8). A follow-up listed under Replied still counts
/// (the reply has its own count in the Inbox).
pub const DUE_NOW_SQL: &str = concat!(
    today_cte!(),
    "
select count(*) from sectioned s
where s.section is not null
  and ((s.follow_up_on <= $3 and (s.follow_up_time is null or s.follow_up_on < $3))
       or (s.follow_up_on = $3 and s.follow_up_time <= $5))
"
);

/// The sidebar's Today number (the owner's rule 9, 13 Dec 2026: a number in the menu means
/// "waiting for you"): follow-ups due now on `rep`'s Today ([`DUE_NOW_SQL`]).
pub async fn due_now(
    conn: &mut PgConnection,
    studio: StudioId,
    rep: UserId,
    progress: &Progress,
    now: DateTime<Utc>,
) -> Result<i64, sqlx::Error> {
    let zone = zone_or_default(Some(&progress.rep_day.time_zone), None);
    let clock = up_to(now, zone, progress.today);
    sqlx::query_scalar(DUE_NOW_SQL)
        .bind(studio.as_uuid())
        .bind(rep.as_uuid())
        .bind(progress.today)
        .bind(progress.day_end)
        .bind(clock)
        .fetch_one(conn)
        .await
}

/// The latest time of `today` (the rep's clock, `zone`) whose timed call-backs have come up at
/// `now` ([`domain::sales::day::today::timed_from`]): the clock now plus the 10 minutes, kept
/// inside the day.
fn up_to(now: DateTime<Utc>, zone: chrono_tz::Tz, today: NaiveDate) -> NaiveTime {
    use domain::sales::day::today::TIMED_EARLY_MINUTES;
    let ahead = (now + chrono::Duration::minutes(TIMED_EARLY_MINUTES)).with_timezone(&zone);
    if ahead.date_naive() > today {
        NaiveTime::from_hms_micro_opt(23, 59, 59, 999_999).unwrap_or(NaiveTime::MIN)
    } else {
        ahead.time()
    }
}

/// Where `rep` is in their day at `now`: their day settings (the target), their calendar day and
/// its bounds, how many calls they made in it and how many different people they called. Today's
/// "Goal: 50 calls · N called" and the sidebar's count (`GET /api/me/nav-counts`) are both read
/// from here.
#[derive(Debug, Clone)]
pub struct Progress {
    pub rep_day: RepDay,
    /// The rep's calendar day.
    pub today: NaiveDate,
    pub day_start: DateTime<Utc>,
    pub day_end: DateTime<Utc>,
    /// Different people called (words only).
    pub called_today: i64,
    /// Calls counted ([`dials_between`]): the target is a number of calls, so the meter, the
    /// team board and My numbers all count these (round 6, 2.2). Whether the rep is short of
    /// fresh leads counts people ([`counted_toward_target`], round 7, 2.4).
    pub dials_today: i64,
}

/// [`Progress`] of `rep` at `now`.
pub async fn progress(
    conn: &mut PgConnection,
    studio: StudioId,
    rep: UserId,
    now: DateTime<Utc>,
) -> Result<Progress, sqlx::Error> {
    let rep_day = settings::rep_get::<RepDayKey>(conn, rep).await?;
    let zone = zone_or_default(Some(&rep_day.time_zone), None);
    let today = local_day(now, zone);
    let (day_start, day_end) = day_bounds(today, zone);
    let called_today = called_since(conn, studio, rep, day_start, day_end).await?;
    let dials_today = dials_between(conn, studio, rep, day_start, day_end).await?;
    Ok(Progress {
        rep_day,
        today,
        day_start,
        day_end,
        called_today,
        dials_today,
    })
}

/// Work out `rep`'s Today at `now`, at most `cap` rows per section.
pub async fn build(
    conn: &mut PgConnection,
    studio: StudioId,
    rep: UserId,
    now: DateTime<Utc>,
    cap: i64,
) -> Result<TodayData, sqlx::Error> {
    build_with(conn, studio, rep, now, cap, &[]).await
}

/// [`build`] with the table filters (`f`) applied inside each section: the sections, their order
/// and the order inside each are unchanged; `total` is after the filters and `all_totals` before.
pub async fn build_with(
    conn: &mut PgConnection,
    studio: StudioId,
    rep: UserId,
    now: DateTime<Utc>,
    cap: i64,
    filters: &[domain::sales::table::Filter],
) -> Result<TodayData, sqlx::Error> {
    let Progress {
        rep_day,
        today,
        day_start,
        day_end,
        called_today,
        dials_today,
    } = progress(conn, studio, rep, now).await?;
    let zone = zone_or_default(Some(&rep_day.time_zone), None);
    let mut all_totals = None;
    let rows: Vec<TodayRow> = if filters.is_empty() {
        sqlx::query_as(TODAY_SQL)
            .bind(studio.as_uuid())
            .bind(rep.as_uuid())
            .bind(today)
            .bind(day_end)
            .bind(cap)
            .fetch_all(&mut *conn)
            .await?
    } else {
        let statuses = crate::sales::people::status_names(conn).await?;
        let ctx = crate::sales::table::Ctx {
            today,
            zone: zone.name(),
            statuses: &statuses,
        };
        let counts: Vec<(String, i64)> = sqlx::query_as(SECTION_ALL_SQL)
            .bind(studio.as_uuid())
            .bind(rep.as_uuid())
            .bind(today)
            .bind(day_end)
            .fetch_all(&mut *conn)
            .await?;
        all_totals = Some(counts.into_iter().collect());
        // The five numbers are bound in a comment so that the statement's own `$1`..`$5` read
        // them, and the filters' parameters follow as `$6` on.
        let mut q: sqlx::QueryBuilder<sqlx::Postgres> = sqlx::QueryBuilder::new("/* ");
        q.push_bind(studio.as_uuid())
            .push(" ")
            .push_bind(rep.as_uuid())
            .push(" ")
            .push_bind(today)
            .push(" ")
            .push_bind(day_end)
            .push(" ")
            .push_bind(cap)
            .push(" */ ");
        q.push(today_cte!());
        q.push(
            ",
ranked as (
    select s.*,
           count(*) over (partition by s.section) as total,
           count(*) filter (where s.section = 'due' and s.follow_up_on is null) over () as no_step,
           row_number() over (
               partition by s.section
               order by ",
        );
        q.push(rank_order!());
        q.push(
            "
           ) as rn
    from sectioned s
    where s.section is not null",
        );
        // `partition by` counts rows after the where, so the filter goes in the same where.
        crate::sales::table::query::push_exists_filters(&mut q, "s.id", filters, &ctx);
        q.push(")");
        q.push(final_select!());
        q.build_query_as().fetch_all(&mut *conn).await?
    };
    let (rule, hours) = retry::rule_and_hours(conn, studio).await?;
    let calling_hours = calling_hours_kept(conn, studio).await?;
    let today_calls = calls_today(conn, studio, rep, day_start).await?;
    let mut touched: std::collections::HashMap<Uuid, DateTime<Utc>> =
        today_calls.iter().map(|(id, c)| (*id, c.touched)).collect();
    let mut calls: std::collections::HashMap<Uuid, CallsToday> =
        today_calls.iter().map(|(id, c)| (*id, c.calls)).collect();
    // A try today with no call of the rep's behind it, on a lead a colleague called today (the
    // SDR before the hand-off, a covering rep): their try, not the rep's work. A lead is worked
    // only by the rep's own calls today, so "Open first lead" no longer skips the closer's one lead
    // that "1 lead ready" counts and "Next up" marks (round 6, 2.6).
    let others = called_by_others(conn, studio, rep, day_start, &rows).await?;
    for r in &rows {
        if !today_calls.contains_key(&r.person_id) && others.contains(&r.person_id) {
            continue;
        }
        if let Some(t) = r.last_try_at.filter(|t| *t >= day_start) {
            let e = touched.entry(r.person_id).or_insert(t);
            *e = (*e).max(t);
            // A try with no call of the rep's behind it (a status said unanswered after the
            // call, a changed outcome): an unanswered call, for a timed call-back.
            let explained = today_calls
                .get(&r.person_id)
                .is_some_and(|c| c.touched >= t);
            if !explained {
                let c = calls.entry(r.person_id).or_default();
                c.missed = c.missed.max(Some(t));
            }
        }
    }
    let owner_zones = owner_zones(conn, studio, &rows).await?;
    let mut sections: Vec<Section> = SectionKey::ALL
        .iter()
        .map(|k| Section {
            key: *k,
            total: 0,
            rows: Vec::new(),
        })
        .collect();
    for row in rows {
        if let Some(s) = sections.iter_mut().find(|s| s.key.as_str() == row.section) {
            s.total = row.total;
            s.rows.push(row);
        }
    }
    Ok(TodayData {
        rep,
        rep_day,
        today,
        day_start,
        called_today,
        dials_today,
        sections,
        rule,
        hours,
        all_totals,
        calling_hours,
        touched,
        calls,
        owner_zones,
    })
}

/// The rep's calls to one person since a moment: the last touch (a call's start, or its wrap-up
/// when later), and the starts of the last answered and unanswered calls.
#[derive(Debug, Clone, Copy)]
struct PersonCalls {
    touched: DateTime<Utc>,
    calls: CallsToday,
}

/// The rep's calls to each person since `from` ([`PersonCalls`]).
async fn calls_today(
    conn: &mut PgConnection,
    studio: StudioId,
    rep: UserId,
    from: DateTime<Utc>,
) -> Result<std::collections::HashMap<Uuid, PersonCalls>, sqlx::Error> {
    type Row = (
        Uuid,
        DateTime<Utc>,
        Option<DateTime<Utc>>,
        Option<DateTime<Utc>>,
    );
    let rows: Vec<Row> = sqlx::query_as(
        "select person_id, max(greatest(started_at, coalesce(wrapped_up_at, started_at))), \
                max(started_at) filter (where answered_at is not null), \
                max(started_at) filter (where answered_at is null) \
         from app.sales_calls \
         where studio_id = $1 and rep_id = $2 and started_at >= $3 and person_id is not null \
         group by person_id",
    )
    .bind(studio.as_uuid())
    .bind(rep.as_uuid())
    .bind(from)
    .fetch_all(conn)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(id, touched, connected, missed)| {
            (
                id,
                PersonCalls {
                    touched,
                    calls: CallsToday { connected, missed },
                },
            )
        })
        .collect())
}

/// Of the listed people tried since `from`, those another rep called since then.
async fn called_by_others(
    conn: &mut PgConnection,
    studio: StudioId,
    rep: UserId,
    from: DateTime<Utc>,
    rows: &[TodayRow],
) -> Result<std::collections::HashSet<Uuid>, sqlx::Error> {
    let tried: Vec<Uuid> = rows
        .iter()
        .filter(|r| r.last_try_at.is_some_and(|t| t >= from))
        .map(|r| r.person_id)
        .collect();
    if tried.is_empty() {
        return Ok(std::collections::HashSet::new());
    }
    let ids: Vec<Uuid> = sqlx::query_scalar(
        "select distinct person_id from app.sales_calls \
         where studio_id = $1 and person_id = any($2) and started_at >= $3 \
           and rep_id is distinct from $4",
    )
    .bind(studio.as_uuid())
    .bind(&tried)
    .bind(from)
    .bind(rep.as_uuid())
    .fetch_all(conn)
    .await?;
    Ok(ids.into_iter().collect())
}

/// The day settings' zone of each owner of a covered row with a timed call-back. Read through
/// `app.sales_reps` (the covering rep cannot read a colleague's settings themself).
async fn owner_zones(
    conn: &mut PgConnection,
    studio: StudioId,
    rows: &[TodayRow],
) -> Result<std::collections::HashMap<Uuid, chrono_tz::Tz>, sqlx::Error> {
    let owners: Vec<Uuid> = rows
        .iter()
        .filter(|r| r.covered && r.follow_up_time.is_some())
        .filter_map(|r| r.owner_id)
        .collect();
    if owners.is_empty() {
        return Ok(std::collections::HashMap::new());
    }
    let zones: Vec<(Uuid, Option<String>)> =
        sqlx::query_as("select user_id, time_zone from app.sales_reps($1) where user_id = any($2)")
            .bind(studio.as_uuid())
            .bind(&owners)
            .fetch_all(conn)
            .await?;
    Ok(zones
        .into_iter()
        .map(|(id, zone)| (id, zone_or_default(zone.as_deref(), None)))
        .collect())
}

/// Are calling hours kept in the studio? Always, but in the browser tests that switch them off.
pub async fn calling_hours_kept(
    conn: &mut PgConnection,
    studio: StudioId,
) -> Result<bool, sqlx::Error> {
    Ok(
        !settings::get::<domain::sales::day::today::CallingHoursOffKey>(conn, studio)
            .await?
            .0,
    )
}

/// How many people on `rep`'s Today (as `data` was built) the rep has neither called nor worked
/// on yet today (those are [`worked_since`]'s, so none is counted twice).
pub async fn listed_not_called(
    conn: &mut PgConnection,
    studio: StudioId,
    rep: UserId,
    data: &TodayData,
) -> Result<i64, sqlx::Error> {
    let zone = zone_or_default(Some(&data.rep_day.time_zone), None);
    let (_, day_end) = day_bounds(data.today, zone);
    sqlx::query_scalar(LISTED_NOT_CALLED_SQL)
        .bind(studio.as_uuid())
        .bind(rep.as_uuid())
        .bind(data.today)
        .bind(day_end)
        .bind(data.day_start)
        .fetch_one(conn)
        .await
}

/// Different people `rep` worked on since `from`: called, or gave an outcome, a note, a next
/// action, a message or a meeting without a call (22 Dec: reps who log outcomes without dialling
/// from the portal were topped up again and again).
pub async fn worked_since(
    conn: &mut PgConnection,
    studio: StudioId,
    rep: UserId,
    from: DateTime<Utc>,
) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar(
        "select count(*) from ( \
           select person_id from app.sales_calls \
            where studio_id = $1 and rep_id = $2 and started_at >= $3 and person_id is not null \
           union \
           select person_id from app.sales_timeline \
            where studio_id = $1 and actor_id = $2 and at >= $3 \
              and kind in ('note', 'status', 'meeting', 'whatsapp', 'email', 'call', 'next_action') \
         ) worked",
    )
    .bind(studio.as_uuid())
    .bind(rep.as_uuid())
    .bind(from)
    .fetch_one(conn)
    .await
}

/// The people counted toward `rep`'s target today, as the top-up counts them: everyone on Today
/// (as `data` was built; its filters change nothing here) not worked yet, plus the different
/// people worked today, or called when more. Whether a rep needs fresh leads is a question of
/// people, so Today's `short` and the top-up's need both read this (round 7, 2.4: 32 calls to 12
/// people with 20 listed is short by 18); the meter counts calls.
pub async fn counted_toward_target(
    conn: &mut PgConnection,
    studio: StudioId,
    rep: UserId,
    data: &TodayData,
) -> Result<i64, sqlx::Error> {
    let waiting = listed_not_called(conn, studio, rep, data).await?;
    let worked = worked_since(conn, studio, rep, data.day_start).await?;
    Ok(waiting + worked.max(data.called_today))
}

/// Is `rep` short of people for the day: is [`counted_toward_target`] below the target? Today's
/// `short`. When `data` was built without filters its own totals settle most days with no
/// second read of the day (Today must stay fast with thousands of leads listed): the count is at
/// least the people listed (a listed person worked today is among the worked), and at most the
/// people listed plus the worked or called.
pub async fn short_of_people(
    conn: &mut PgConnection,
    studio: StudioId,
    rep: UserId,
    data: &TodayData,
    unfiltered: bool,
) -> Result<bool, sqlx::Error> {
    let target = i64::from(data.rep_day.target);
    let listed = data.sections.iter().map(|s| s.total).sum::<i64>() - data.no_step();
    if unfiltered && listed >= target {
        return Ok(false);
    }
    let worked = worked_since(conn, studio, rep, data.day_start).await?;
    let done = worked.max(data.called_today);
    if unfiltered && listed + done < target {
        return Ok(true);
    }
    let waiting = listed_not_called(conn, studio, rep, data).await?;
    Ok(waiting + done < target)
}

/// Different people `rep` called between `from` and `to`: outgoing calls only, as the team board
/// counts them (round 7, 2.5: a lead who rang the rep is not one they called).
pub async fn called_since(
    conn: &mut PgConnection,
    studio: StudioId,
    rep: UserId,
    from: DateTime<Utc>,
    to: DateTime<Utc>,
) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar(
        "select count(distinct person_id) from app.sales_calls \
         where studio_id = $1 and rep_id = $2 and started_at >= $3 and started_at < $4 \
           and person_id is not null and direction = 'out'",
    )
    .bind(studio.as_uuid())
    .bind(rep.as_uuid())
    .bind(from)
    .bind(to)
    .fetch_one(conn)
    .await
}

/// The calls `rep` made between `from` and `to` that count (D11: outgoing, and not a miss logged
/// by hand again in the same half-day): the team board's `dials_today` and My numbers' calls
/// today count the same (round 6, 2.2).
pub async fn dials_between(
    conn: &mut PgConnection,
    studio: StudioId,
    rep: UserId,
    from: DateTime<Utc>,
    to: DateTime<Utc>,
) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar(
        "select count(*) from app.sales_calls \
         where studio_id = $1 and rep_id = $2 and direction = 'out' and counted \
           and started_at >= $3 and started_at < $4",
    )
    .bind(studio.as_uuid())
    .bind(rep.as_uuid())
    .bind(from)
    .bind(to)
    .fetch_one(conn)
    .await
}

/// People `rep` called (or wrapped up) since `from`.
pub async fn called_people(
    conn: &mut PgConnection,
    studio: StudioId,
    rep: UserId,
    from: DateTime<Utc>,
) -> Result<Vec<Uuid>, sqlx::Error> {
    sqlx::query_scalar(
        "select distinct person_id from app.sales_calls \
         where studio_id = $1 and rep_id = $2 and started_at >= $3 and person_id is not null",
    )
    .bind(studio.as_uuid())
    .bind(rep.as_uuid())
    .bind(from)
    .fetch_all(conn)
    .await
}

impl TodayData {
    /// The sections in walking order: inside working hours first (in the person's zone), and
    /// people outside calling hours (9:00 to 19:00 their time, 22 Dec 2026) held back to the end
    /// of their section; the order otherwise kept.
    pub fn ordered(&self, now: DateTime<Utc>) -> Vec<(SectionKey, i64, Vec<&TodayRow>)> {
        use domain::sales::day::today::inside_first;
        self.sections
            .iter()
            .map(|s| {
                let rows = inside_first(s.rows.iter().collect(), |r| {
                    row_inside_hours(r, now, &self.hours)
                });
                let rows = inside_first(rows, |r| self.calls_from(s.key, r, now).is_none());
                (s.key, s.total, rows)
            })
            .collect()
    }

    /// When a row may be worked, when it is held back now. A timed call-back of any action is
    /// held until it comes up ([`TodayData::comes_up`]: 10 minutes before its time, on the clock
    /// it was promised on; round 2, 24 Dec: Save and next offered it hours early; round 3, sdr #9:
    /// a timed Email or WhatsApp was offered from the morning). A call (not a reply to answer, an
    /// email or a WhatsApp) outside 9:00 to 19:00 in the lead's time is held until then
    /// ([`domain::sales::day::today::held_until`]).
    pub fn calls_from(
        &self,
        key: SectionKey,
        r: &TodayRow,
        now: DateTime<Utc>,
    ) -> Option<DateTime<Utc>> {
        use domain::sales::day::today::{held_until, is_call};
        let comes_up = self.comes_up(key, r);
        if !is_call(key, r.follow_up_action.as_deref()) {
            return comes_up.filter(|t| *t > now);
        }
        held_until(comes_up, now, row_zone(r), self.calling_hours)
    }

    /// Every listed person, in walking order.
    pub fn walk(&self, now: DateTime<Utc>) -> Vec<Uuid> {
        self.ordered(now)
            .into_iter()
            .flat_map(|(_, _, rows)| rows.into_iter().map(|r| r.person_id))
            .collect()
    }
}

/// A listed person's own zone: theirs, else their number's area code in the US, Canada and
/// Australia, else their country's.
pub fn row_zone(r: &TodayRow) -> chrono_tz::Tz {
    domain::sales::day::lead_zone(
        r.time_zone.as_deref(),
        r.country.as_deref(),
        r.main_phone.as_deref(),
    )
}

/// Is it inside working hours for this person now (in [`row_zone`])?
pub fn row_inside_hours(r: &TodayRow, now: DateTime<Utc>, hours: &Hours) -> bool {
    domain::sales::day::today::inside_hours(now, row_zone(r), hours)
}

/// Most people "Done today" lists.
pub const DONE_CAP: i64 = 100;

/// A person the rep called (or wrapped up) today, as they are now.
#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct DoneRow {
    pub person_id: Uuid,
    pub name: String,
    pub company_name: Option<String>,
    pub status: String,
    pub follow_up_on: Option<NaiveDate>,
    pub follow_up_time: Option<NaiveTime>,
    /// The rep's last call to them (or its wrap-up) in the window.
    pub at: DateTime<Utc>,
}

/// The people `rep` called or wrapped up between `from` and `to`, newest first, at most `cap`,
/// with the status and follow-up they have now. People the context no longer sees (moved to
/// another rep since) are left out.
pub async fn done_today(
    conn: &mut PgConnection,
    studio: StudioId,
    rep: UserId,
    from: DateTime<Utc>,
    to: DateTime<Utc>,
    cap: i64,
) -> Result<Vec<DoneRow>, sqlx::Error> {
    sqlx::query_as(
        "select p.id as person_id, p.name, c.name as company_name, p.status, p.follow_up_on, \
                p.follow_up_time, k.at \
         from (select person_id, max(greatest(started_at, coalesce(wrapped_up_at, started_at))) as at \
               from app.sales_calls \
               where studio_id = $1 and rep_id = $2 and started_at >= $3 and started_at < $4 \
                 and person_id is not null \
               group by person_id) k \
         join app.sales_people p on p.id = k.person_id \
         left join app.companies c on c.id = p.company_id \
         order by k.at desc, p.id \
         limit $5",
    )
    .bind(studio.as_uuid())
    .bind(rep.as_uuid())
    .bind(from)
    .bind(to)
    .bind(cap)
    .fetch_all(conn)
    .await
}

/// [`done_today`] with the table filters applied (the filtered view's "Done today").
#[allow(clippy::too_many_arguments)]
pub async fn done_today_filtered(
    conn: &mut PgConnection,
    studio: StudioId,
    rep: UserId,
    from: DateTime<Utc>,
    to: DateTime<Utc>,
    cap: i64,
    filters: &[domain::sales::table::Filter],
    ctx: &crate::sales::table::Ctx<'_>,
) -> Result<Vec<DoneRow>, sqlx::Error> {
    if filters.is_empty() {
        return done_today(conn, studio, rep, from, to, cap).await;
    }
    let mut q: sqlx::QueryBuilder<sqlx::Postgres> = sqlx::QueryBuilder::new(
        "select p.id as person_id, p.name, c.name as company_name, p.status, p.follow_up_on, \
                p.follow_up_time, k.at \
         from (select person_id, max(greatest(started_at, coalesce(wrapped_up_at, started_at))) as at \
               from app.sales_calls \
               where studio_id = ",
    );
    q.push_bind(studio.as_uuid())
        .push(" and rep_id = ")
        .push_bind(rep.as_uuid())
        .push(" and started_at >= ")
        .push_bind(from)
        .push(" and started_at < ")
        .push_bind(to)
        .push(
            " and person_id is not null group by person_id) k \
             join app.sales_people p on p.id = k.person_id \
             left join app.companies c on c.id = p.company_id \
             where true",
        );
    crate::sales::table::query::push_exists_filters(&mut q, "k.person_id", filters, ctx);
    q.push(" order by k.at desc, p.id limit ").push_bind(cap);
    q.build_query_as().fetch_all(conn).await
}
