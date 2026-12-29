//! The Numbers report for judging each rep (the owner's plan of 29 Dec 2026):
//! `GET /api/sales/numbers/report` and its CSV.
//!
//! - From 14 Dec (exact): per rep and in total, meetings booked and held, show rate,
//!   conversations that become meetings, conversations and calls per working day (against the
//!   target), follow-ups on time and overdue now, new leads called within 2 working days, and the
//!   pick-up rate per market (context only); every rate with its counts. With the period before
//!   it to compare, and a weekly series for a trend line.
//! - Before 14 Dec (approximate): a month-by-month table from lead statuses and old-CRM notes.
//!
//! A rep sees only their own numbers. Reps with no work in the period are not listed.

use std::collections::{BTreeMap, HashMap};

use axum::{
    Json,
    extract::{Query, State},
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use chrono::{DateTime, Days, NaiveDate, Utc};
use db::audit::{AuditEntry, record};
use db::sales::lead::report as db_report;
use db::tx::with_user;
use domain::capability::Cap;
use domain::sales::lead::days::parse_away;
use domain::sales::lead::mine::{PeriodKind, previous_period};
use domain::sales::lead::numbers::{check_range, week_label};
use domain::sales::lead::report::{
    Calendar, CountRatio, Extras, NewLeads, OldCounts, OldGroup, RawCounts, RepMetrics, exact_from,
    ist, ist_start, last_worked, month_of, old_owner, spread_on, weeks,
};
use domain::sales::market::Market;
use domain::sales::settings::RepDay;
use domain::sales::status::Lane;
use serde::{Deserialize, Serialize};
use serde_json::json;
use uuid::Uuid;

use crate::export::csv_cell;
use crate::routes::sales::SalesUser;
use crate::{AppState, error::ApiError};

#[derive(Debug, Deserialize, utoipa::IntoParams)]
pub struct ReportQuery {
    /// First day (the reps' own dates); default 29 days before `to`.
    from: Option<NaiveDate>,
    /// Last day, inclusive; default today (IST).
    to: Option<NaiveDate>,
    /// Only the leads of this market (anyone else than `sales.numbers` / `sales.see_all`: ignored).
    market: Option<Market>,
    /// Only this rep (anyone else than `sales.numbers` / `sales.see_all` gets their own).
    rep_id: Option<Uuid>,
}

/// One rep's numbers.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct RepLine {
    pub rep_id: Uuid,
    pub name: String,
    /// The market the rep works (null: none set).
    pub market: Option<Market>,
    pub metrics: RepMetrics,
}

/// The pick-up rate of the calls to one market's leads: context only, never ranked on.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct MarketPickup {
    /// Null: calls to no lead.
    pub market: Option<Market>,
    /// "India", "International", "No lead".
    pub label: String,
    pub pickup_rate: CountRatio,
}

/// One week of the trend line (cut to the period at both ends).
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct WeekLine {
    /// The week's Monday.
    pub week: NaiveDate,
    /// "2026-W52".
    pub label: String,
    pub from: NaiveDate,
    pub to: NaiveDate,
    /// The period's listed reps, each with this week's numbers (zeros included).
    pub reps: Vec<RepLine>,
    pub totals: RepMetrics,
}

/// The period just before, to compare with.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct NumbersPrevious {
    pub from: NaiveDate,
    pub to: NaiveDate,
    /// The previous period would have started before exact numbers: it starts on `exact_from`.
    pub cut: bool,
    /// Reps with work in the previous period.
    pub reps: Vec<RepLine>,
    pub totals: RepMetrics,
}

/// The exact numbers (from 14 Dec).
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ExactReport {
    /// The days counted: the period asked for, from `exact_from` on.
    pub from: NaiveDate,
    pub to: NaiveDate,
    /// The period asked for started earlier: these days are only its part from `exact_from`.
    pub cut: bool,
    /// Reps with work in the period (a call or a booking), by name.
    pub reps: Vec<RepLine>,
    /// Calls, conversations and bookings of everyone; follow-ups, new leads, working days and
    /// overdue of the listed reps.
    pub totals: RepMetrics,
    /// The pick-up rate per market of the leads called.
    pub markets: Vec<MarketPickup>,
    /// Null when the period before has no exact numbers.
    pub previous: Option<NumbersPrevious>,
    pub weeks: Vec<WeekLine>,
}

/// One rep's (or nobody's) older numbers.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct OldLine {
    /// Null: no rep (the lead was nobody's, or the old-CRM note has no author).
    pub rep_id: Option<Uuid>,
    /// "No rep" when none.
    pub name: String,
    pub counts: OldCounts,
}

/// One month of the older period.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct OldMonth {
    /// The month's first day.
    pub month: NaiveDate,
    /// "2026-11".
    pub label: String,
    /// The month's days inside the period.
    pub from: NaiveDate,
    pub to: NaiveDate,
    pub reps: Vec<OldLine>,
    pub totals: OldCounts,
}

/// The older period (before 14 Dec), from lead statuses: approximate.
///
/// - Whose: the lead's owner before its first owner change since the 10 Dec spreading; its owner
///   now when it never changed.
/// - When: the month it was last worked (the later of its last call date and its latest old-CRM
///   note; future-dated values and those from 14 Dec on left out).
/// - What: its status when exact numbers started (14 Dec), or now when it has changed none since.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct OldReport {
    /// Always true: these numbers are approximate.
    pub approximate: bool,
    /// The days covered: the period asked for, before `exact_from`.
    pub from: NaiveDate,
    pub to: NaiveDate,
    pub months: Vec<OldMonth>,
    /// The whole of these days, by rep.
    pub reps: Vec<OldLine>,
    pub totals: OldCounts,
    /// Leads with a future-dated last call or note, left out of "when" (a bad value).
    pub future_left_out: i64,
}

/// A sales rep the report can be narrowed to.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct RepChoice {
    pub rep_id: Uuid,
    pub name: String,
    /// The market the rep works (null: none set).
    pub market: Option<Market>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct NumbersReport {
    pub from: NaiveDate,
    pub to: NaiveDate,
    /// The market filter used.
    pub market: Option<Market>,
    /// Today (IST): working days count up to it, and next actions before it are late.
    pub today: NaiveDate,
    /// The first day of exact numbers (14 Dec 2026).
    pub exact_from: NaiveDate,
    /// When the period reaches `exact_from`.
    pub exact: Option<ExactReport>,
    /// When the period starts before `exact_from`: its days before it.
    pub approximate: Option<OldReport>,
    /// The sales reps a rep can be picked from (everyone who takes leads, as by rep in team
    /// numbers), by name; a rep alone gets only themself.
    pub reps: Vec<RepChoice>,
}

struct Resolved {
    from: NaiveDate,
    to: NaiveDate,
    rep: Option<Uuid>,
    market: Option<Market>,
}

fn resolve(
    p: &domain::principal::Principal,
    q: &ReportQuery,
    now: DateTime<Utc>,
) -> Result<Resolved, ApiError> {
    let to = q.to.unwrap_or_else(|| domain::planning::today_ist(now));
    let from = q.from.unwrap_or(to - Days::new(29));
    check_range(from, to).map_err(ApiError::Unprocessable)?;
    let sees_team =
        domain::can::can(p, Cap::SalesNumbers, None) || domain::can::can(p, Cap::SalesSeeAll, None);
    Ok(if sees_team {
        Resolved {
            from,
            to,
            rep: q.rep_id,
            market: q.market,
        }
    } else {
        Resolved {
            from,
            to,
            rep: Some(p.user_id.as_uuid()),
            market: None,
        }
    })
}

/// A rep's calendar and target, as read.
struct RepCal {
    day: RepDay,
    away: Vec<(NaiveDate, NaiveDate)>,
}

/// The names, markets and calendars the report needs, read once.
struct Lookup {
    names: HashMap<Uuid, String>,
    markets: HashMap<Uuid, Market>,
    cals: HashMap<Uuid, RepCal>,
    holidays: Vec<NaiveDate>,
}

impl Lookup {
    fn name(&self, id: Uuid) -> String {
        self.names
            .get(&id)
            .cloned()
            .unwrap_or_else(|| "Unknown".into())
    }

    fn cal(&self, id: Uuid) -> (Calendar<'_>, u32) {
        static DEFAULT_DAYS: [u8; 5] = [1, 2, 3, 4, 5];
        match self.cals.get(&id) {
            Some(c) => (
                Calendar {
                    weekdays: &c.day.working_days,
                    holidays: &self.holidays,
                    away: &c.away,
                },
                c.day.target,
            ),
            None => (
                Calendar {
                    weekdays: &DEFAULT_DAYS,
                    holidays: &self.holidays,
                    away: &[],
                },
                RepDay::default().target,
            ),
        }
    }
}

async fn lookup(
    c: &mut sqlx::PgConnection,
    studio: domain::ids::StudioId,
    ids: &[Uuid],
    from: NaiveDate,
    to: NaiveDate,
) -> Result<Lookup, sqlx::Error> {
    let names: Vec<(Uuid, String)> =
        sqlx::query_as("select id, display_name from app.users where id = any($1)")
            .bind(ids)
            .fetch_all(&mut *c)
            .await?;
    let markets = db::sales::markets::rep_markets(c, studio).await?;
    let cals = db_report::calendars(c, studio, ids)
        .await?
        .into_iter()
        .map(|(id, day, away)| {
            let day = day
                .and_then(|v| serde_json::from_value::<RepDay>(v).ok())
                .unwrap_or_default();
            (
                id,
                RepCal {
                    day,
                    away: parse_away(away.as_ref()),
                },
            )
        })
        .collect();
    let holidays = db::sales::day::retry::holidays(c, from, to).await?;
    Ok(Lookup {
        names: names.into_iter().collect(),
        markets,
        cals,
        holidays,
    })
}

/// The raw counts of one period, as read.
struct PeriodData {
    parts: Vec<(db_report::Part, RawCounts)>,
    given: Vec<db_report::Given>,
}

impl PeriodData {
    fn rep(&self, id: Uuid) -> RawCounts {
        self.find(|p| *p == db_report::Part::Rep(id))
    }

    fn find(&self, f: impl Fn(&db_report::Part) -> bool) -> RawCounts {
        self.parts
            .iter()
            .find(|(p, _)| f(p))
            .map(|(_, c)| *c)
            .unwrap_or_default()
    }

    /// Leads given to `rep` in the period.
    fn given_to(&self, rep: Uuid) -> i64 {
        self.given.iter().filter(|g| g.rep == rep).count() as i64
    }

    /// Reps with work in the period ([`RepMetrics::has_work`]; `overdue`: now, for the period
    /// asked about only), by name.
    fn reps_with_work(
        &self,
        overdue: Option<&HashMap<Uuid, i64>>,
        look: Option<&Lookup>,
    ) -> Vec<Uuid> {
        let mut ids: Vec<Uuid> = self
            .parts
            .iter()
            .filter_map(|(p, _)| match p {
                db_report::Part::Rep(id) => Some(*id),
                _ => None,
            })
            .chain(self.given.iter().map(|g| g.rep))
            .chain(overdue.into_iter().flat_map(|m| m.keys().copied()))
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .filter(|id| {
                let o = overdue.and_then(|m| m.get(id).copied()).unwrap_or(0);
                RepMetrics::has_work(&self.rep(*id), o, self.given_to(*id))
            })
            .collect();
        if let Some(look) = look {
            ids.sort_by_key(|id| (look.name(*id).to_lowercase(), *id));
        }
        ids
    }

    fn new_leads(
        &self,
        rep: Uuid,
        cal: &Calendar<'_>,
        from: NaiveDate,
        to: NaiveDate,
        today: NaiveDate,
    ) -> NewLeads {
        let mut n = NewLeads::default();
        for g in self
            .given
            .iter()
            .filter(|g| g.rep == rep && from <= g.given_on && g.given_on <= to)
        {
            n.count(cal.called_in_time(g.given_on, g.first_called_on, today));
        }
        n
    }
}

#[allow(clippy::too_many_arguments)]
async fn read_period(
    c: &mut sqlx::PgConnection,
    studio: domain::ids::StudioId,
    from: NaiveDate,
    to: NaiveDate,
    now: DateTime<Utc>,
    today: NaiveDate,
    rep: Option<Uuid>,
    market: Option<Market>,
) -> Result<PeriodData, sqlx::Error> {
    Ok(PeriodData {
        parts: db_report::counts(c, studio, from, to, now, today, rep, market).await?,
        given: db_report::given(c, studio, from, to, rep, market).await?,
    })
}

/// A rep's numbers over `from..=to` of `data`, from `raw`.
#[allow(clippy::too_many_arguments)]
fn rep_line(
    look: &Lookup,
    data: &PeriodData,
    id: Uuid,
    raw: &RawCounts,
    from: NaiveDate,
    to: NaiveDate,
    today: NaiveDate,
    overdue: Option<i64>,
) -> (RepLine, Extras) {
    let (cal, target) = look.cal(id);
    let working_days = cal.working_days(from, to, today);
    let x = Extras {
        working_days,
        target: Some(target),
        expected: i64::from(target) * working_days,
        new_leads: data.new_leads(id, &cal, from, to, today),
        overdue,
    };
    (
        RepLine {
            rep_id: id,
            name: look.name(id),
            market: look.markets.get(&id).copied(),
            metrics: RepMetrics::new(raw, &x),
        },
        x,
    )
}

/// The team's numbers: calls and bookings of everyone (`all`); working days and calls expected
/// of the listed reps (`lines`); follow-ups, new leads and overdue of every rep in `everyone`
/// (the active sales reps and the listed ones).
fn team(
    all: &RawCounts,
    lines: &[Extras],
    everyone: &[(RawCounts, Extras)],
    with_overdue: bool,
) -> RepMetrics {
    let mut raw = RawCounts {
        fu_due: 0,
        fu_on_time: 0,
        ..*all
    };
    let mut x = Extras {
        overdue: with_overdue.then_some(0),
        ..Extras::default()
    };
    for e in lines {
        x.working_days += e.working_days;
        x.expected += e.expected;
    }
    for (r, e) in everyone {
        raw.add_follow_ups(r);
        x.new_leads.add(&e.new_leads);
        if let (Some(t), Some(o)) = (x.overdue.as_mut(), e.overdue) {
            *t += o;
        }
    }
    RepMetrics::new(&raw, &x)
}

/// The listed reps' (`reps`) lines and the team's over `from..=to`; `active`: the active sales
/// reps, whose follow-ups, new leads and overdue the team's numbers include as well.
#[allow(clippy::too_many_arguments)]
fn period_lines(
    look: &Lookup,
    data: &PeriodData,
    reps: &[Uuid],
    active: &[Uuid],
    raw_of: impl Fn(Uuid) -> RawCounts,
    all: &RawCounts,
    from: NaiveDate,
    to: NaiveDate,
    today: NaiveDate,
    overdue: Option<&HashMap<Uuid, i64>>,
) -> (Vec<RepLine>, RepMetrics) {
    let mut lines = Vec::new();
    let mut listed = Vec::new();
    let mut everyone = Vec::new();
    for id in reps {
        let raw = raw_of(*id);
        let o = overdue.map(|m| m.get(id).copied().unwrap_or(0));
        let (line, x) = rep_line(look, data, *id, &raw, from, to, today, o);
        lines.push(line);
        listed.push(x);
        everyone.push((raw, x));
    }
    for id in active.iter().filter(|id| !reps.contains(id)) {
        let raw = raw_of(*id);
        let o = overdue.map(|m| m.get(id).copied().unwrap_or(0));
        let (_, x) = rep_line(look, data, *id, &raw, from, to, today, o);
        everyone.push((raw, x));
    }
    let totals = team(all, &listed, &everyone, overdue.is_some());
    (lines, totals)
}

#[allow(clippy::too_many_arguments)]
async fn exact_report(
    c: &mut sqlx::PgConnection,
    studio: domain::ids::StudioId,
    from: NaiveDate,
    to: NaiveDate,
    cut: bool,
    now: DateTime<Utc>,
    today: NaiveDate,
    r: &Resolved,
    active: &[Uuid],
) -> Result<ExactReport, sqlx::Error> {
    let start = exact_from();
    let data = read_period(c, studio, from, to, now, today, r.rep, r.market).await?;
    let (pf, pt) = previous_period(PeriodKind::Custom, from, to);
    let prev = if pt >= start {
        let pf2 = pf.max(start);
        Some((
            pf2,
            pt,
            pf2 != pf,
            read_period(c, studio, pf2, pt, now, today, r.rep, r.market).await?,
        ))
    } else {
        None
    };
    let overdue: HashMap<Uuid, i64> = db_report::overdue(c, studio, today, r.rep, r.market)
        .await?
        .into_iter()
        .collect();
    let mut ids = data.reps_with_work(Some(&overdue), None);
    if let Some((_, _, _, p)) = &prev {
        ids.extend(p.reps_with_work(None, None));
    }
    ids.extend_from_slice(active);
    ids.sort();
    ids.dedup();
    let look_from = prev.as_ref().map_or(from, |p| p.0);
    let look = lookup(c, studio, &ids, look_from, to).await?;

    let reps = data.reps_with_work(Some(&overdue), Some(&look));
    let all = data.find(|p| *p == db_report::Part::All);
    let (lines, totals) = period_lines(
        &look,
        &data,
        &reps,
        active,
        |id| data.rep(id),
        &all,
        from,
        to,
        today,
        Some(&overdue),
    );
    let mut markets: Vec<MarketPickup> = data
        .parts
        .iter()
        .filter_map(|(p, c)| match p {
            db_report::Part::Market(m) if c.calls > 0 => Some(MarketPickup {
                market: *m,
                label: m.map_or("No lead", |m| m.label()).to_string(),
                pickup_rate: CountRatio::of(c.connected, c.calls),
            }),
            _ => None,
        })
        .collect();
    markets.sort_by_key(|m| (m.market.is_none(), m.market));
    let weeks = weeks(from, to)
        .into_iter()
        .map(|(week, wf, wt)| {
            let all = data.find(|p| *p == db_report::Part::Week(week));
            let (lines, totals) = period_lines(
                &look,
                &data,
                &reps,
                active,
                |id| data.find(|p| *p == db_report::Part::RepWeek(id, week)),
                &all,
                wf,
                wt,
                today,
                None,
            );
            WeekLine {
                week,
                label: week_label(week),
                from: wf,
                to: wt,
                reps: lines,
                totals,
            }
        })
        .collect();
    let previous = prev.map(|(pf, pt, cut, p)| {
        let reps = p.reps_with_work(None, Some(&look));
        let all = p.find(|x| *x == db_report::Part::All);
        let (lines, totals) = period_lines(
            &look,
            &p,
            &reps,
            active,
            |id| p.rep(id),
            &all,
            pf,
            pt,
            today,
            None,
        );
        NumbersPrevious {
            from: pf,
            to: pt,
            cut,
            reps: lines,
            totals,
        }
    });
    Ok(ExactReport {
        from,
        to,
        cut,
        reps: lines,
        totals,
        markets,
        previous,
        weeks,
    })
}

async fn old_report(
    c: &mut sqlx::PgConnection,
    studio: domain::ids::StudioId,
    from: NaiveDate,
    to: NaiveDate,
    now: DateTime<Utc>,
    r: &Resolved,
) -> Result<OldReport, sqlx::Error> {
    let cutover = ist_start(exact_from());
    let leads =
        db_report::old_leads(c, studio, ist_start(spread_on()), cutover, r.rep, r.market).await?;
    let notes = db_report::old_notes(c, studio, from, to, now, r.rep, r.market).await?;
    // month -> rep -> counts
    let mut by: BTreeMap<NaiveDate, HashMap<Option<Uuid>, OldCounts>> = BTreeMap::new();
    let mut future_left_out = 0;
    for l in &leads {
        let w = last_worked(l.last_call_at, l.last_note_at, now, cutover);
        future_left_out += i64::from(w.future_left_out);
        let Some(at) = w.at else { continue };
        let day = at.with_timezone(&ist()).date_naive();
        if day < from || day > to {
            continue;
        }
        let who = old_owner(l.first_change, l.owner);
        let g = OldGroup::of(&l.status, Lane::parse(&l.lane).unwrap_or(Lane::Working));
        by.entry(month_of(day))
            .or_default()
            .entry(who)
            .or_default()
            .count(g);
    }
    for (month, actor, n) in notes {
        by.entry(month_of(month))
            .or_default()
            .entry(actor)
            .or_default()
            .old_notes += n;
    }
    let ids: Vec<Uuid> = by
        .values()
        .flat_map(|m| m.keys().filter_map(|k| *k))
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();
    let names: HashMap<Uuid, String> = sqlx::query_as::<_, (Uuid, String)>(
        "select id, display_name from app.users where id = any($1)",
    )
    .bind(&ids)
    .fetch_all(&mut *c)
    .await?
    .into_iter()
    .collect();
    let line = |rep: Option<Uuid>, counts: OldCounts| OldLine {
        rep_id: rep,
        name: rep.map_or_else(
            || "No rep".to_string(),
            |id| names.get(&id).cloned().unwrap_or_else(|| "Unknown".into()),
        ),
        counts,
    };
    // By name, "No rep" last.
    let sorted = |m: &HashMap<Option<Uuid>, OldCounts>| -> Vec<OldLine> {
        let mut v: Vec<OldLine> = m.iter().map(|(k, c)| line(*k, *c)).collect();
        v.sort_by_key(|l| (l.rep_id.is_none(), l.name.to_lowercase(), l.rep_id));
        v
    };
    let mut whole: HashMap<Option<Uuid>, OldCounts> = HashMap::new();
    let mut totals = OldCounts::default();
    let mut months = Vec::new();
    let mut month = month_of(from);
    while month <= to {
        let next = month + chrono::Months::new(1);
        let m = by.remove(&month).unwrap_or_default();
        let mut t = OldCounts::default();
        for (k, cnt) in &m {
            t.add(cnt);
            whole.entry(*k).or_default().add(cnt);
        }
        totals.add(&t);
        months.push(OldMonth {
            month,
            label: month.format("%Y-%m").to_string(),
            from: month.max(from),
            to: (next - Days::new(1)).min(to),
            reps: sorted(&m),
            totals: t,
        });
        month = next;
    }
    Ok(OldReport {
        approximate: true,
        from,
        to,
        months,
        reps: sorted(&whole),
        totals,
        future_left_out,
    })
}

async fn make_report(
    state: &AppState,
    p: &domain::principal::Principal,
    r: &Resolved,
) -> Result<NumbersReport, ApiError> {
    let now = state.clock.now();
    let today = domain::planning::today_ist(now);
    let studio = p.studio_id;
    let start = exact_from();
    let out = with_user(&state.db, p.user_id, async |c| {
        // The active sales reps (everyone who takes leads): the picker's choices, and whose
        // follow-ups, new leads and overdue the team's numbers count (only the rep asked about,
        // when one is).
        let markets = db::sales::markets::rep_markets(c, studio).await?;
        let reps: Vec<RepChoice> = db::sales::access::sales_reps(c, studio)
            .await?
            .into_iter()
            .map(|x| RepChoice {
                rep_id: x.user_id.as_uuid(),
                market: markets.get(&x.user_id.as_uuid()).copied(),
                name: x.name,
            })
            .collect();
        let active: Vec<Uuid> = reps
            .iter()
            .map(|x| x.rep_id)
            .filter(|id| r.rep.is_none_or(|x| x == *id))
            .collect();
        let exact = if r.to >= start {
            let from = r.from.max(start);
            Some(
                exact_report(
                    c,
                    studio,
                    from,
                    r.to,
                    from != r.from,
                    now,
                    today,
                    r,
                    &active,
                )
                .await?,
            )
        } else {
            None
        };
        let approximate = if r.from < start {
            let to = r.to.min(start - Days::new(1));
            Some(old_report(c, studio, r.from, to, now, r).await?)
        } else {
            None
        };
        Ok::<_, ApiError>(NumbersReport {
            from: r.from,
            to: r.to,
            market: r.market,
            today,
            exact_from: start,
            exact,
            approximate,
            reps: choices_for(p, reps),
        })
    })
    .await?;
    Ok(out)
}

/// The rep picker's choices: the team's for whoever sees it, else only the caller.
fn choices_for(p: &domain::principal::Principal, reps: Vec<RepChoice>) -> Vec<RepChoice> {
    let me = p.user_id.as_uuid();
    let mut reps: Vec<RepChoice> = if domain::can::can(p, Cap::SalesNumbers, None)
        || domain::can::can(p, Cap::SalesSeeAll, None)
    {
        reps
    } else {
        reps.into_iter().filter(|x| x.rep_id == me).collect()
    };
    reps.sort_by_key(|x| (x.name.to_lowercase(), x.rep_id));
    reps
}

#[utoipa::path(
    get, path = "/api/sales/numbers/report", tag = "sales",
    security(("session" = [])),
    params(ReportQuery),
    responses((status = 200, body = NumbersReport), (status = 404), (status = 422))
)]
pub async fn numbers_report(
    State(state): State<AppState>,
    SalesUser(p): SalesUser,
    Query(q): Query<ReportQuery>,
) -> Result<Json<NumbersReport>, ApiError> {
    let r = resolve(&p, &q, state.clock.now())?;
    Ok(Json(make_report(&state, &p, &r).await?))
}

// ---------------------------------------------------------------------------------------------
// The CSV
// ---------------------------------------------------------------------------------------------

fn opt_f(x: Option<f64>, scale: f64) -> String {
    x.map_or_else(String::new, |v| format!("{:.1}", v * scale))
}

const EXACT_HEADER: [&str; 29] = [
    "Rep",
    "Market",
    "Working days",
    "Meetings booked",
    "Meetings held",
    "Meetings past their date",
    "Held of those",
    "No-shows",
    "Awaiting a result",
    "Show rate (%)",
    "Leads in a conversation",
    "Of those booked",
    "Conversations that become meetings (%)",
    "Conversations",
    "Conversations per working day",
    "Calls",
    "Calls per working day",
    "Calls target a day",
    "Calls expected",
    "People called",
    "Follow-ups due",
    "Follow-ups on time",
    "Follow-ups on time (%)",
    "Overdue now",
    "New leads given",
    "Called within 2 working days",
    "New leads called in time (%)",
    "Pick-ups",
    "Pick-up rate (%)",
];

fn exact_cells(name: &str, market: Option<Market>, m: &RepMetrics) -> Vec<String> {
    vec![
        name.to_string(),
        market.map_or("", |m| m.label()).to_string(),
        m.working_days.to_string(),
        m.meetings_booked.to_string(),
        m.meetings_held.to_string(),
        m.show_rate.den.to_string(),
        m.show_rate.num.to_string(),
        m.no_shows.to_string(),
        m.awaiting_result.to_string(),
        opt_f(m.show_rate.rate, 100.0),
        m.conversation_to_meeting.den.to_string(),
        m.conversation_to_meeting.num.to_string(),
        opt_f(m.conversation_to_meeting.rate, 100.0),
        m.conversations_per_day.count.to_string(),
        opt_f(m.conversations_per_day.per_day, 1.0),
        m.calls_per_day.count.to_string(),
        opt_f(m.calls_per_day.per_day, 1.0),
        m.calls_target.map_or_else(String::new, |t| t.to_string()),
        m.calls_expected.to_string(),
        m.people_called.to_string(),
        m.follow_ups_on_time.den.to_string(),
        m.follow_ups_on_time.num.to_string(),
        opt_f(m.follow_ups_on_time.rate, 100.0),
        m.overdue_now.map_or_else(String::new, |o| o.to_string()),
        m.new_leads_called.den.to_string(),
        m.new_leads_called.num.to_string(),
        opt_f(m.new_leads_called.rate, 100.0),
        m.pickup_rate.num.to_string(),
        opt_f(m.pickup_rate.rate, 100.0),
    ]
}

const OLD_HEADER: [&str; 10] = [
    "Month",
    "Rep",
    "Leads worked",
    "Reached meeting scheduled",
    "Reached DC",
    "Onboarded",
    "Dead ends (NR, NNF, NC, FOK)",
    "Other closed",
    "Still open",
    "Notes written in the old CRM",
];

fn old_cells(month: &str, name: &str, c: &OldCounts) -> Vec<String> {
    vec![
        month.to_string(),
        name.to_string(),
        c.leads_worked.to_string(),
        c.reached_meeting.to_string(),
        c.reached_dc.to_string(),
        c.onboarded.to_string(),
        c.dead_ends.to_string(),
        c.other_closed.to_string(),
        c.still_open.to_string(),
        c.old_notes.to_string(),
    ]
}

/// The report as CSV: the exact numbers (one line per rep, then the total), then the older
/// period's months (one line per rep and month, then each month's total), under a line saying it
/// is approximate.
pub fn report_csv(res: &NumbersReport) -> Vec<u8> {
    let mut out = Vec::with_capacity(4096);
    out.extend_from_slice("\u{feff}".as_bytes());
    let mut line = |cells: Vec<String>| {
        out.extend_from_slice(
            cells
                .iter()
                .map(|c| csv_cell(c))
                .collect::<Vec<_>>()
                .join(",")
                .as_bytes(),
        );
        out.extend_from_slice(b"\r\n");
    };
    let words = |xs: &[&str]| xs.iter().map(|s| (*s).to_string()).collect::<Vec<_>>();
    if let Some(e) = &res.exact {
        line(vec![format!("Exact numbers, {} to {}", e.from, e.to)]);
        line(words(&EXACT_HEADER));
        for r in &e.reps {
            line(exact_cells(&r.name, r.market, &r.metrics));
        }
        line(exact_cells("Total", None, &e.totals));
    }
    if let Some(o) = &res.approximate {
        if res.exact.is_some() {
            line(vec![String::new()]);
        }
        line(vec![format!(
            "From lead statuses, approximate, {} to {}",
            o.from, o.to
        )]);
        line(words(&OLD_HEADER));
        for m in &o.months {
            for r in &m.reps {
                line(old_cells(&m.label, &r.name, &r.counts));
            }
            line(old_cells(&m.label, "Total", &m.totals));
        }
    }
    out
}

#[utoipa::path(
    get, path = "/api/sales/numbers/report.csv", tag = "sales",
    security(("session" = [])),
    params(ReportQuery),
    responses(
        (status = 200, content_type = "text/csv", description = "The report's lines"),
        (status = 403, description = "preview_read_only"),
        (status = 404),
        (status = 422)
    )
)]
pub async fn numbers_report_csv(
    State(state): State<AppState>,
    user: SalesUser,
    Query(q): Query<ReportQuery>,
) -> Result<Response, ApiError> {
    user.require(Cap::SalesNumbers)?;
    let p = user.0;
    if p.preview_of.is_some() {
        return Err(ApiError::PreviewReadOnly);
    }
    if q.from.is_none() || q.to.is_none() {
        // A download names its days; there is no default window for a file.
        return Err(ApiError::Unprocessable("range_needed"));
    }
    let now = state.clock.now();
    let r = resolve(&p, &q, now)?;
    let res = make_report(&state, &p, &r).await?;
    let rows = res.exact.as_ref().map_or(0, |e| e.reps.len())
        + res
            .approximate
            .as_ref()
            .map_or(0, |o| o.months.iter().map(|m| m.reps.len()).sum());
    with_user(&state.db, p.user_id, async |c| {
        record(
            c,
            AuditEntry {
                actor: Some(p.user_id),
                preview_of: None,
                action: "sales.exported",
                target_type: "sales_numbers",
                target_id: None,
                data: json!({
                    "from": r.from,
                    "to": r.to,
                    "by": "report",
                    "rows": rows,
                    "rep": r.rep,
                }),
                at: now,
            },
        )
        .await?;
        Ok::<_, ApiError>(())
    })
    .await?;
    let name = format!("sales-numbers-report-{}.csv", now.format("%Y%m%d"));
    let mut resp = (StatusCode::OK, report_csv(&res)).into_response();
    let h = resp.headers_mut();
    h.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/csv; charset=utf-8"),
    );
    h.insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_str(&format!("attachment; filename=\"{name}\""))
            .map_err(|_| ApiError::Internal("disposition"))?,
    );
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    Ok(resp)
}
