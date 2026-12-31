//! Team board, numbers, onboarding. Owner: lane H. Path prefixes: `/api/sales/board`,
//! `/api/sales/numbers`, `/api/sales/onboard`, `/api/sales/settings/lead`.
//!
//! The board and the numbers are read-only; the numbers go through a definer function that
//! checks `sales.numbers` / `sales.see_all` inside (a rep's row-level security hides their
//! colleagues' rows). Onboarding makes the portal client company and a draft project; it never
//! invites the client.

use axum::{
    Json, Router,
    extract::{Path, Query, State, rejection::JsonRejection},
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use chrono::{DateTime, Days, NaiveDate, Utc};
use db::audit::{AuditEntry, record};
use db::sales::lead::{
    board as db_board, mine as db_mine, numbers as db_numbers, onboard as db_onboard,
};
use db::tx::with_user;
use domain::capability::Cap;
use domain::sales::lead::days::{
    day_bounds, is_away, local_today, week_start, working_window_start, zone,
};
use domain::sales::lead::flags::{
    Alert, FreshPool, RepFlag, RepStats, TeamStats, UnansweredLead, alerts, rate, rep_flags,
};
use domain::sales::lead::mine::{
    CallTotals, DEFAULT_TARGET, DayCalls, PeriodKind, StatusCount, StatusName, by_day, by_status,
    call_totals, period_start, previous_period,
};
use domain::sales::lead::numbers::{
    By, Counts, NumbersRow, Per100, check_range, totals, week_label,
};
use domain::sales::lead::onboard::{OnboardRequest, check as check_request};
use domain::sales::lead::settings::{BoardKey, BoardRules, clean_reasons};
use domain::sales::settings::{
    LostReasons, LostReasonsKey, NumberHealthKey, WaitingFor, WaitingForKey,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use uuid::Uuid;

use super::SalesUser;
use crate::export::csv_cell;

pub mod report;
use crate::{AppState, error::ApiError};

pub fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/api/sales/settings/lead",
            get(get_settings).put(put_settings),
        )
        .route("/api/sales/board", get(board))
        .route("/api/sales/numbers", get(numbers))
        .route("/api/sales/numbers.csv", get(numbers_csv))
        .route("/api/sales/numbers/rep", get(rep_numbers))
        .route("/api/sales/numbers/report", get(report::numbers_report))
        .route(
            "/api/sales/numbers/report.csv",
            get(report::numbers_report_csv),
        )
        .route("/api/sales/onboard/{company_id}/check", get(onboard_check))
        .route("/api/sales/onboard", post(onboard))
}

// ---------------------------------------------------------------------------------------------
// Settings
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Serialize, Deserialize, utoipa::ToSchema)]
pub struct LeadSettings {
    pub board: BoardRules,
    /// Reasons for "not going ahead". Since D3 (15 Dec) a closed status is the reason and no
    /// screen edits this list: not sent (or empty) leaves it as it is.
    #[serde(default)]
    pub lost_reasons: Vec<String>,
    /// What a next action can be waiting for (CRM feedback, 14 Dec). Not sent: left as it is.
    #[serde(default)]
    pub waiting_for: Vec<String>,
}

#[utoipa::path(
    get, path = "/api/sales/settings/lead", tag = "sales",
    security(("session" = [])),
    responses((status = 200, body = LeadSettings), (status = 404))
)]
async fn get_settings(
    State(state): State<AppState>,
    user: SalesUser,
) -> Result<Json<LeadSettings>, ApiError> {
    user.require(Cap::SalesSettings)?;
    let p = user.0;
    let (board, reasons, waiting) = with_user(&state.db, p.user_id, async |c| {
        let board = db::sales::settings::get::<BoardKey>(c, p.studio_id).await?;
        let reasons = db::sales::settings::get::<LostReasonsKey>(c, p.studio_id).await?;
        let waiting = db::sales::settings::get::<WaitingForKey>(c, p.studio_id).await?;
        Ok::<_, ApiError>((board, reasons, waiting))
    })
    .await?;
    Ok(Json(LeadSettings {
        board,
        lost_reasons: reasons.0,
        waiting_for: waiting.0,
    }))
}

#[utoipa::path(
    put, path = "/api/sales/settings/lead", tag = "sales",
    security(("session" = [])),
    request_body = LeadSettings,
    responses((status = 200, body = LeadSettings), (status = 403, description = "preview_read_only"), (status = 404), (status = 422))
)]
async fn put_settings(
    State(state): State<AppState>,
    user: SalesUser,
    body: Result<Json<LeadSettings>, JsonRejection>,
) -> Result<Json<LeadSettings>, ApiError> {
    user.require(Cap::SalesSettings)?;
    let p = user.0;
    if p.preview_of.is_some() {
        return Err(ApiError::PreviewReadOnly);
    }
    let Json(body) = body.map_err(ApiError::bad_json)?;
    if let Some(problem) = body.board.problem() {
        return Err(ApiError::Unprocessable(problem));
    }
    let reasons = if body.lost_reasons.is_empty() {
        None
    } else {
        Some(clean_reasons(&body.lost_reasons).map_err(ApiError::Unprocessable)?)
    };
    // The same rules as the lost reasons; an empty list (an older screen) leaves it as it is.
    let waiting = if body.waiting_for.is_empty() {
        None
    } else {
        Some(
            clean_reasons(&body.waiting_for)
                .map_err(|_| ApiError::Unprocessable("invalid_waiting_for"))?,
        )
    };
    let waiting = with_user(&state.db, p.user_id, async |c| {
        db::sales::settings::put::<BoardKey>(c, p.studio_id, p.user_id, &body.board).await?;
        if let Some(r) = &reasons {
            db::sales::settings::put::<LostReasonsKey>(
                c,
                p.studio_id,
                p.user_id,
                &LostReasons(r.clone()),
            )
            .await?;
        }
        if let Some(w) = &waiting {
            db::sales::settings::put::<WaitingForKey>(
                c,
                p.studio_id,
                p.user_id,
                &WaitingFor(w.clone()),
            )
            .await?;
        }
        Ok::<_, ApiError>((
            db::sales::settings::get::<LostReasonsKey>(c, p.studio_id)
                .await?
                .0,
            db::sales::settings::get::<WaitingForKey>(c, p.studio_id)
                .await?
                .0,
        ))
    })
    .await?;
    let (reasons, waiting) = waiting;
    Ok(Json(LeadSettings {
        board: body.board,
        lost_reasons: reasons,
        waiting_for: waiting,
    }))
}

// ---------------------------------------------------------------------------------------------
// Board
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct BoardRep {
    pub rep_id: Uuid,
    pub name: String,
    /// Different people called today (words only: "12 people called").
    pub called_today: i64,
    pub target: u32,
    /// Calls made today (a miss logged by hand again in the same half-day is not counted, D11).
    /// The target is a number of calls, so the Called meter, "Behind on calls" and the expected
    /// count go by these, as Today and My numbers do (round 6, 2.2).
    pub dials_today: i64,
    /// Of `dials_today`: made through the portal's calling, and logged by hand (D11, the owner,
    /// 23 Dec). `called_today` is the different people called.
    pub dials_via_portal_today: i64,
    pub dials_by_hand_today: i64,
    /// Leads they closed as "No number found" this week by taking away the last number to call
    /// (D13).
    pub no_number_closes_week: i64,
    /// Their qualified leads whose last calls all went unanswered (the board's alert, sdr #5).
    pub qualified_unanswered: i64,
    /// Pick-up rate over the last working days, 0 to 1.
    pub pickup_rate_3d: f64,
    pub team_pickup_rate_3d: f64,
    pub meetings_week: i64,
    pub late_follow_ups: i64,
    pub flags: Vec<RepFlag>,
    pub away_today: bool,
    /// The rep's newest call (any day); null when none.
    pub last_call_at: Option<DateTime<Utc>>,
    /// How many calls they should have made by now: the target scaled by the share of their
    /// working hours gone. Null on a day off or away.
    pub expected_called_by_now: Option<u32>,
    /// People they own who are not closed.
    pub open_leads: i64,
    /// Everyone they own, closed included (what "Move their leads to…" moves), and the
    /// companies of those people.
    pub owned_people: i64,
    pub owned_companies: i64,
    /// The sales lead, or an Admin who takes leads (not one of the day's callers by role).
    pub is_lead: bool,
    /// The market they work (22 Dec 2026): the board is grouped by it. Null: no market (no
    /// hand-out; an SDR's is to be set in Settings > Sales team).
    pub market: Option<domain::sales::market::Market>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct BoardResponse {
    pub reps: Vec<BoardRep>,
    pub alerts: Vec<Alert>,
    /// The working days the pick-up rate is read over (the board's rule), for the column's name.
    pub pickup_days: u8,
    /// Fresh leads left in the whole pool, both markets.
    pub fresh_pool: u32,
    /// Each market's fresh pool and the people a day its SDRs are given (22 Dec 2026): "pool
    /// low" is told per market in `alerts`.
    pub fresh_pools: Vec<FreshPool>,
    /// SDRs whose saved Lead preferences reach outside their market (countries or lists of the
    /// other market, kept by the move to markets rather than widened to "any"), for the sales
    /// manager to decide: "2 SDRs have Lead preferences outside their market: Ravi, Rina".
    pub preferences_outside_market: Vec<BoardRepRef>,
}

/// An SDR, by name.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct BoardRepRef {
    pub rep_id: Uuid,
    pub name: String,
}

fn small(n: i64) -> u32 {
    u32::try_from(n.max(0)).unwrap_or(u32::MAX)
}

#[utoipa::path(
    get, path = "/api/sales/board", tag = "sales",
    security(("session" = [])),
    responses((status = 200, body = BoardResponse), (status = 404))
)]
async fn board(
    State(state): State<AppState>,
    user: SalesUser,
) -> Result<Json<BoardResponse>, ApiError> {
    user.require(Cap::SalesSeeAll)?;
    let p = user.0;
    let now = state.clock.now();
    let studio = p.studio_id;
    let out = with_user(&state.db, p.user_id, async |c| {
        let reps = db::sales::access::sales_reps(c, studio).await?;
        let rules = db::sales::settings::get::<BoardKey>(c, studio).await?;
        let health = db::sales::settings::get::<NumberHealthKey>(c, studio).await?;
        let mut windows = Vec::new();
        let mut meta = Vec::new();
        for r in &reps {
            let day = db_board::rep_day(c, r.user_id).await?;
            let away = db_board::away_ranges(c, r.user_id).await?;
            let tz = zone(&day.time_zone);
            let today = local_today(now, tz);
            let (today_from, today_to) = day_bounds(today, tz);
            let first = working_window_start(today, &day.working_days, rules.pickup_days);
            windows.push(db_board::RepWindow {
                rep: r.user_id,
                today,
                today_from,
                today_to,
                window_from: day_bounds(first, tz).0,
                week_from: day_bounds(week_start(today), tz).0,
            });
            meta.push((r.clone(), day.target, is_away(&away, today)));
        }
        let counts = db_board::rep_counts(c, studio, &windows).await?;
        let pool = db_board::fresh_pool(c, studio).await?;
        let pools = db_board::fresh_pools(c, studio).await?;
        let parked = db_board::parked(c, studio).await?;
        let (rule, hours) = db::sales::day::retry::rule_and_hours(c, studio).await?;
        let unanswered = (
            db_board::qualified_unanswered(c, studio, rule.max_tries).await?,
            rule.max_tries,
        );
        let last: Vec<(Uuid, DateTime<Utc>)> = sqlx::query_as(
            "select rep_id, max(started_at) from app.sales_calls \
             where studio_id = $1 and rep_id is not null group by rep_id",
        )
        .bind(studio.as_uuid())
        .fetch_all(&mut *c)
        .await?;
        // Per rep: the target scaled by the share of their working hours gone.
        let mut expected: std::collections::HashMap<Uuid, u32> = std::collections::HashMap::new();
        for (r, target, away) in &meta {
            let day = db_board::rep_day(c, r.user_id).await?;
            let tz = zone(&day.time_zone);
            let local = now.with_timezone(&tz);
            let working = day
                .working_days
                .contains(&(chrono::Datelike::weekday(&local).number_from_monday() as u8));
            if let Some(n) = domain::sales::lead::flags::expected_by_now(
                *target,
                working,
                *away,
                local.time(),
                hours.start,
                hours.end,
            ) {
                expected.insert(r.user_id.as_uuid(), n);
            }
        }
        let last: std::collections::HashMap<Uuid, DateTime<Utc>> = last.into_iter().collect();
        let markets = db::sales::markets::rep_markets(c, studio).await?;
        let outside = db::sales::markets::preferences_outside_market(c, studio).await?;
        Ok::<_, ApiError>((
            meta, counts, pool, pools, parked, unanswered, rules, health, last, expected, markets,
            outside,
        ))
    })
    .await?;
    let (
        meta,
        counts,
        pool,
        pools,
        parked,
        unanswered,
        rules,
        health,
        last,
        expected,
        markets,
        outside,
    ) = out;
    // SDRs whose Lead preferences reach outside their market, by name.
    let preferences_outside_market: Vec<BoardRepRef> = outside
        .iter()
        .filter_map(|id| {
            meta.iter()
                .find(|(r, _, _)| r.user_id.as_uuid() == *id)
                .map(|(r, _, _)| BoardRepRef {
                    rep_id: *id,
                    name: r.name.clone(),
                })
        })
        .collect();
    // Each market's pool against its own SDRs' targets (22 Dec 2026): the people a day the
    // hand-out gives those of that market who are not away (the sales manager or an Admin
    // only when given a market). No SDR with a market: the whole team's, as before.
    let market_target = |m: domain::sales::market::Market| -> u32 {
        meta.iter()
            .filter(|(r, _, away)| !away && markets.get(&r.user_id.as_uuid()) == Some(&m))
            .map(|(_, target, _)| *target)
            .sum()
    };
    let fresh_pools: Vec<FreshPool> = domain::sales::market::Market::ALL
        .into_iter()
        .map(|m| FreshPool {
            market: Some(m),
            left: small(
                pools
                    .iter()
                    .filter(|(pm, _)| domain::sales::market::Market::parse(pm) == Some(m))
                    .map(|(_, n)| *n)
                    .sum(),
            ),
            daily_target: market_target(m),
        })
        .collect();
    // Everyone who calls for the team is listed (owner's decision D2, 15 Dec): the reps, and the
    // sales lead or an Admin who takes leads when they own open leads (their Today list) or made
    // calls in the window, idle or not. The viewer's own row goes last.
    let me = p.user_id.as_uuid();
    // The qualified leads with every call unanswered, by name and rep (sdr #5).
    let unanswered_leads: Vec<UnansweredLead> = unanswered
        .0
        .iter()
        .map(|(id, name, owner)| UnansweredLead {
            person_id: *id,
            name: name.clone(),
            rep_id: *owner,
            rep_name: owner.and_then(|o| {
                meta.iter()
                    .find(|(r, _, _)| r.user_id.as_uuid() == o)
                    .map(|(r, _, _)| r.name.clone())
            }),
        })
        .collect();
    let unanswered_of = |rep: Uuid| -> i64 {
        unanswered
            .0
            .iter()
            .filter(|(_, _, o)| *o == Some(rep))
            .count() as i64
    };
    let rows: Vec<_> = meta
        .into_iter()
        .zip(counts)
        .filter(|((r, _, _), (_, n))| {
            !r.is_lead || n.open_leads > 0 || n.dials_window > 0 || n.dials_today > 0
        })
        .collect();
    let team = TeamStats {
        dials: small(rows.iter().map(|(_, (_, n))| n.dials_window).sum()),
        answered: small(rows.iter().map(|(_, (_, n))| n.answered_window).sum()),
    };
    let team_rate = rate(team.answered, team.dials);
    let team_daily_target: u32 = rows
        .iter()
        .filter(|((r, _, away), _)| !away && !r.is_lead)
        .map(|((_, target, _), _)| *target)
        .sum();
    let alert_pools: Vec<FreshPool> = if markets.is_empty() {
        vec![FreshPool {
            market: None,
            left: small(pool),
            daily_target: team_daily_target,
        }]
    } else {
        fresh_pools.clone()
    };
    let mut reps: Vec<BoardRep> = rows
        .into_iter()
        .map(|((r, target, away), (_, n))| {
            let expected_now = expected.get(&r.user_id.as_uuid()).copied();
            let stats = RepStats {
                dials: small(n.dials_window),
                answered: small(n.answered_window),
                late_follow_ups: small(n.late_follow_ups),
                away_today: away,
                // The flag's "called" is the calls made against the calls target (round 6, 2.2).
                called_today: small(n.dials_today),
                expected_by_now: expected_now,
            };
            BoardRep {
                rep_id: r.user_id.as_uuid(),
                name: r.name,
                called_today: n.called_today,
                target,
                dials_today: n.dials_today,
                dials_via_portal_today: n.dials_via_portal_today,
                dials_by_hand_today: n.dials_by_hand_today,
                no_number_closes_week: n.no_number_closes_week,
                qualified_unanswered: unanswered_of(r.user_id.as_uuid()),
                pickup_rate_3d: rate(stats.answered, stats.dials),
                team_pickup_rate_3d: team_rate,
                meetings_week: n.meetings_week,
                late_follow_ups: n.late_follow_ups,
                flags: rep_flags(&stats, &team, &rules),
                away_today: away,
                last_call_at: last.get(&r.user_id.as_uuid()).copied(),
                expected_called_by_now: expected_now,
                open_leads: n.open_leads,
                owned_people: n.owned_people,
                owned_companies: n.owned_companies,
                is_lead: r.is_lead,
                market: markets.get(&r.user_id.as_uuid()).copied(),
            }
        })
        .collect();
    // Worst first: the viewer's own row last, then the most flags, then the furthest behind on
    // calls (called against expected by now), then by name.
    let behind = |r: &BoardRep| -> f64 {
        match r.expected_called_by_now {
            Some(e) if e > 0 && !r.away_today => r.dials_today as f64 / f64::from(e),
            _ => f64::INFINITY,
        }
    };
    // Grouped by market (22 Dec 2026): India, International, then nobody's market.
    let group = |r: &BoardRep| match r.market {
        Some(domain::sales::market::Market::India) => 0,
        Some(domain::sales::market::Market::International) => 1,
        None => 2,
    };
    reps.sort_by(|a, b| {
        group(a)
            .cmp(&group(b))
            .then((a.rep_id == me).cmp(&(b.rep_id == me)))
            .then(a.away_today.cmp(&b.away_today))
            .then(b.flags.len().cmp(&a.flags.len()))
            .then(behind(a).total_cmp(&behind(b)))
            .then(a.name.cmp(&b.name))
    });
    Ok(Json(BoardResponse {
        reps,
        pickup_days: rules.pickup_days,
        alerts: alerts(
            &alert_pools,
            small(parked),
            (&unanswered_leads, unanswered.1),
            &health,
            &rules,
        ),
        fresh_pool: small(pool),
        fresh_pools,
        preferences_outside_market,
    }))
}

// ---------------------------------------------------------------------------------------------
// Numbers
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Deserialize, utoipa::IntoParams)]
pub struct NumbersQuery {
    /// First day (the reps' local dates); default 29 days before `to`.
    from: Option<NaiveDate>,
    /// Last day, inclusive; default today.
    to: Option<NaiveDate>,
    /// `rep`, `list`, `segment`, `country` or `week` (default).
    by: Option<String>,
    /// Only this rep.
    rep_id: Option<Uuid>,
    /// Only the SDRs of this market (the sales manager's Market filter, 22 Dec 2026).
    market: Option<domain::sales::market::Market>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ReasonCount {
    pub reason: String,
    pub count: i64,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct NumbersResponse {
    pub from: NaiveDate,
    pub to: NaiveDate,
    /// The cut used (a caller without `sales.numbers` always gets `week`).
    pub by: By,
    pub rows: Vec<NumbersRow>,
    pub totals: NumbersRow,
    pub reasons: Vec<ReasonCount>,
    /// The day of the first call the caller may count (IST; this rep's when `rep_id` is
    /// asked), so a page can say "No calls before 7 Dec". Null when there is none.
    pub first_call_on: Option<NaiveDate>,
    /// Any cut over the whole team (by rep, week, list, segment or country; not one SDR's): one
    /// section per market, each with the numbers of that market's leads by the same cut and its
    /// total; `totals` is the line for everyone (22 Dec 2026).
    pub sections: Vec<NumbersSection>,
    /// The market filter used.
    pub market: Option<domain::sales::market::Market>,
}

/// One market's part of a report that covers several SDRs: the numbers of that market's leads
/// (22 Dec 2026), by the report's cut. A rep (or week, list...) with leads of both markets is in
/// both sections, each with that market's part.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct NumbersSection {
    /// The market (always set now; kept optional for the release before).
    pub market: Option<domain::sales::market::Market>,
    /// "India" or "International".
    pub label: String,
    /// The `key`s of this section's rows (rep ids by rep, week starts by week...).
    pub keys: Vec<String>,
    /// This market's leads' numbers by the cut (by rep, the SDRs of the market with none at
    /// zero).
    pub rows: Vec<NumbersRow>,
    pub totals: NumbersRow,
}

struct Resolved {
    from: NaiveDate,
    to: NaiveDate,
    by: By,
    rep: Option<Uuid>,
    market: Option<domain::sales::market::Market>,
}

fn resolve(
    p: &domain::principal::Principal,
    q: &NumbersQuery,
    now: DateTime<Utc>,
) -> Result<Resolved, ApiError> {
    let to = q.to.unwrap_or_else(|| domain::planning::today_ist(now));
    let from = q.from.unwrap_or(to - Days::new(29));
    check_range(from, to).map_err(ApiError::Unprocessable)?;
    let by = match q.by.as_deref() {
        None | Some("") => By::Week,
        Some(s) => By::parse(s).ok_or(ApiError::Unprocessable("invalid_by"))?,
    };
    let sees_team =
        domain::can::can(p, Cap::SalesNumbers, None) || domain::can::can(p, Cap::SalesSeeAll, None);
    Ok(if sees_team {
        Resolved {
            from,
            to,
            by,
            rep: q.rep_id,
            market: q.market,
        }
    } else {
        // A rep sees their own numbers by week, whatever they ask for.
        Resolved {
            from,
            to,
            by: By::Week,
            rep: Some(p.user_id.as_uuid()),
            market: None,
        }
    })
}

/// Add the emails sent to their line, made when the line had no calls.
fn add_emails(cuts: &mut Vec<db_numbers::Cut>, key: &str, label: &str, n: i64) {
    match cuts.iter_mut().find(|x| x.key == key) {
        Some(x) => x.counts.emails_sent += n,
        None => cuts.push(db_numbers::Cut {
            key: key.to_string(),
            label: label.to_string(),
            counts: Counts {
                emails_sent: n,
                ..Counts::default()
            },
            people: None,
        }),
    }
}

async fn make_numbers(
    state: &AppState,
    p: &domain::principal::Principal,
    r: &Resolved,
) -> Result<NumbersResponse, ApiError> {
    let studio = p.studio_id;
    // A view over the whole team (not one SDR's) is also split by market (22 Dec 2026).
    let team = r.rep.is_none();
    let by_rep = r.by == By::Rep;
    let (cuts, reasons, first_call_on, parts) = with_user(&state.db, p.user_id, async |c| {
        let markets = db::sales::markets::rep_markets(c, studio).await?;
        // A market's numbers are those of its leads, whoever worked them and whatever market
        // the SDR works now (a lead keeps its market).
        let reasons = db_numbers::reasons(c, studio, r.from, r.to, r.rep, r.market).await?;
        let reps = db::sales::access::sales_reps(c, studio).await?;
        let first: Option<NaiveDate> = sqlx::query_scalar(
            "select (min(started_at) at time zone 'Asia/Kolkata')::date from app.sales_calls \
             where $1::uuid is null or rep_id = $1",
        )
        .bind(r.rep)
        .fetch_one(&mut *c)
        .await?;
        let zero = |key: String, label: String| db_numbers::Cut {
            key,
            label,
            counts: Counts::default(),
            people: None,
        };
        if !team {
            let mut cuts = db_numbers::cuts(c, studio, r.from, r.to, r.by, r.rep, r.market).await?;
            let mail =
                db_numbers::emails(c, studio, r.from, r.to, r.by, false, r.rep, r.market).await?;
            for (key, label, n) in mail {
                add_emails(&mut cuts, &key, &label, n);
            }
            if r.by == By::Week {
                cuts.sort_by(|a, b| a.key.cmp(&b.key));
            }
            return Ok::<_, ApiError>((cuts, reasons, first, Vec::new()));
        }
        // The whole team, in one pass split by the leads' market: each line (all of it), and a
        // part per market, each of its leads' numbers by the same cut (an SDR who changed
        // market can be in both), then the total line (`totals`).
        let mut split = db_numbers::cuts_by_market(c, studio, r.from, r.to, r.by, r.market).await?;
        // Emails sent join the same lines: a line with emails and no calls is listed too.
        let mail = db_numbers::emails(c, studio, r.from, r.to, r.by, true, None, r.market).await?;
        for (key, label, n) in mail {
            let (key, m) = key.rsplit_once('|').unwrap_or((key.as_str(), ""));
            let m = domain::sales::market::Market::parse(m);
            match split.iter_mut().find(|(x, xm)| x.key == key && *xm == m) {
                Some((x, _)) => x.counts.emails_sent += n,
                None => split.push((
                    db_numbers::Cut {
                        key: key.to_string(),
                        label,
                        counts: Counts {
                            emails_sent: n,
                            ..Counts::default()
                        },
                        people: None,
                    },
                    m,
                )),
            }
        }
        if r.by == By::Week {
            split.sort_by(|a, b| a.0.key.cmp(&b.0.key));
        }
        let mut cuts: Vec<db_numbers::Cut> = Vec::new();
        for (cut, _) in &split {
            match cuts.iter_mut().find(|x| x.key == cut.key) {
                Some(x) => x.counts.add(&cut.counts),
                None => cuts.push(cut.clone()),
            }
        }
        // By list, a line's people are the whole list's (of the market asked for, if one), not
        // only those of the markets that had calls; the sections keep their own market's.
        if r.by == By::List {
            let ids: Vec<Uuid> = cuts.iter().filter_map(|x| x.key.parse().ok()).collect();
            let counts: Vec<(Uuid, i64)> = sqlx::query_as(
                "select list_id, count(*) from app.sales_people \
                 where list_id = any($1) and ($2::text is null or market = $2) group by list_id",
            )
            .bind(&ids)
            .bind(r.market.map(domain::sales::market::Market::as_str))
            .fetch_all(&mut *c)
            .await?;
            for x in &mut cuts {
                if let Ok(id) = x.key.parse::<Uuid>() {
                    x.people = Some(counts.iter().find(|(l, _)| *l == id).map_or(0, |(_, n)| *n));
                }
            }
        }
        // By rep, everyone who takes leads is listed, with zeros when they made no calls (UX
        // review 7.2): a missing row would hide exactly the rep doing nothing. With a market,
        // its SDRs.
        if by_rep {
            for rep in &reps {
                if r.market
                    .is_some_and(|m| markets.get(&rep.user_id.as_uuid()) != Some(&m))
                {
                    continue;
                }
                let key = rep.user_id.as_uuid().to_string();
                if !cuts.iter().any(|cut| cut.key == key) {
                    cuts.push(zero(key, rep.name.clone()));
                }
            }
        }
        let mut parts = Vec::new();
        for m in domain::sales::market::Market::ALL {
            if r.market.is_some_and(|f| f != m) {
                continue;
            }
            let mut part: Vec<db_numbers::Cut> = split
                .iter()
                .filter(|(_, cm)| *cm == Some(m))
                .map(|(cut, _)| cut.clone())
                .collect();
            // By rep, an SDR of the market with nothing yet is listed in it, with zeros.
            if by_rep {
                for rep in &reps {
                    if markets.get(&rep.user_id.as_uuid()) != Some(&m) {
                        continue;
                    }
                    let key = rep.user_id.as_uuid().to_string();
                    if !part.iter().any(|cut| cut.key == key) {
                        part.push(zero(key, rep.name.clone()));
                    }
                }
            }
            if !part.is_empty() {
                parts.push((m, part));
            }
        }
        Ok::<_, ApiError>((cuts, reasons, first, parts))
    })
    .await?;
    let row_of = |cut: db_numbers::Cut| -> NumbersRow {
        let label = if r.by == By::Week {
            cut.key
                .parse::<NaiveDate>()
                .map_or_else(|_| cut.label.clone(), week_label)
        } else {
            cut.label
        };
        let people = if r.by == By::List { cut.people } else { None };
        NumbersRow::new(cut.key, label, &cut.counts, people)
    };
    let sections: Vec<NumbersSection> = parts
        .into_iter()
        .map(|(m, part)| {
            let counts: Vec<Counts> = part.iter().map(|cut| cut.counts).collect();
            let mut t = totals(&counts);
            t.label = format!("{} total", m.label());
            NumbersSection {
                market: Some(m),
                label: m.label().to_string(),
                keys: part.iter().map(|cut| cut.key.clone()).collect(),
                rows: part.into_iter().map(row_of).collect(),
                totals: t,
            }
        })
        .collect();
    let all: Vec<Counts> = cuts.iter().map(|c| c.counts).collect();
    let rows = cuts.into_iter().map(row_of).collect();
    Ok(NumbersResponse {
        from: r.from,
        to: r.to,
        by: r.by,
        rows,
        totals: totals(&all),
        reasons: reasons
            .into_iter()
            .map(|(reason, count)| ReasonCount { reason, count })
            .collect(),
        first_call_on,
        sections,
        market: r.market,
    })
}

#[utoipa::path(
    get, path = "/api/sales/numbers", tag = "sales",
    security(("session" = [])),
    params(NumbersQuery),
    responses((status = 200, body = NumbersResponse), (status = 404), (status = 422))
)]
async fn numbers(
    State(state): State<AppState>,
    user: SalesUser,
    Query(q): Query<NumbersQuery>,
) -> Result<Json<NumbersResponse>, ApiError> {
    let p = user.0;
    let r = resolve(&p, &q, state.clock.now())?;
    Ok(Json(make_numbers(&state, &p, &r).await?))
}

// ---------------------------------------------------------------------------------------------
// One rep's numbers ("My numbers")
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Deserialize, utoipa::IntoParams)]
struct RepNumbersQuery {
    /// Whose numbers; only for `sales.numbers` / `sales.see_all` (anyone else gets their own).
    rep_id: Option<Uuid>,
    /// The day of the report card; default today in the rep's zone.
    day: Option<NaiveDate>,
    /// The period below it: `today`, `week` (from Monday, the default) or `month`, in the
    /// rep's zone. `from` / `to` choose the dates instead.
    period: Option<String>,
    from: Option<NaiveDate>,
    to: Option<NaiveDate>,
}

/// The end-of-day report: the day's calls and how many ended in each status.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct DayReport {
    pub day: NaiveDate,
    /// Every call logged that day: call records, and a status changed with no call record.
    pub dials: i64,
    /// Of those, the calls that count (call records, D11), as the calls target counts them
    /// (round 7, 3.2: "5 logged · 4 counted").
    pub counted: i64,
    pub connected: i64,
    /// Of `dials`: made through the portal's calling, and logged by hand; and the different
    /// people called (D11, the owner, 23 Dec).
    pub via_portal: i64,
    pub by_hand: i64,
    pub people_called: i64,
    /// Calls of the day with no outcome saved yet (in no status line).
    pub unsaved: i64,
    /// Emails sent that IST day, meeting reminders aside.
    pub emails_sent: i64,
    /// Every status that is not hidden, in the studio's order.
    pub statuses: Vec<StatusCount>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct RepResults {
    pub meetings_booked: i64,
    pub discovery_done: i64,
    pub onboarded: i64,
    pub no_shows: i64,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct RepPeriod {
    pub from: NaiveDate,
    pub to: NaiveDate,
    /// `totals.calls` is every call logged; `counted` the calls that count, as in
    /// [`DayReport::counted`].
    pub totals: CallTotals,
    pub counted: i64,
    pub results: RepResults,
    /// Emails sent on these IST days, meeting reminders aside.
    pub emails_sent: i64,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct RepNumbers {
    pub rep_id: Uuid,
    pub rep_name: String,
    /// Today in the rep's zone.
    pub today: NaiveDate,
    pub report: DayReport,
    pub period: RepPeriod,
    /// The same length of time just before the period.
    pub previous: RepPeriod,
    /// Statuses the period's calls ended in (none with 0).
    pub outcomes: Vec<StatusCount>,
    pub by_day: Vec<DayCalls>,
    /// Calls counted today (D11), against `target`: the team board's `dials_today` and Today's
    /// meter count the same (round 6, 2.2).
    pub today_calls: i64,
    /// Calls a day the rep aims for.
    pub target: u32,
    /// Next actions of the rep's leads: due today, and overdue.
    pub due_today: i64,
    pub overdue: i64,
}

async fn rep_emails(
    c: &mut sqlx::PgConnection,
    studio: domain::ids::StudioId,
    rep: Uuid,
    from: NaiveDate,
    to: NaiveDate,
) -> Result<i64, sqlx::Error> {
    let rows = db_numbers::emails(c, studio, from, to, By::Week, false, Some(rep), None).await?;
    Ok(rows.iter().map(|r| r.2).sum())
}

async fn rep_period(
    c: &mut sqlx::PgConnection,
    studio: domain::ids::StudioId,
    rep: Uuid,
    from: NaiveDate,
    to: NaiveDate,
) -> Result<(RepPeriod, Vec<domain::sales::lead::mine::RepCall>), sqlx::Error> {
    let calls = db_mine::calls(c, studio, rep, from, to).await?;
    let portal = db_mine::portal_calls(c, studio, rep, from, to).await?;
    let counted = db_mine::counted_calls(c, studio, rep, from, to).await?;
    let r = db_mine::results(c, studio, rep, from, to).await?;
    let emails_sent = rep_emails(c, studio, rep, from, to).await?;
    let period = RepPeriod {
        emails_sent,
        from,
        to,
        totals: call_totals(&calls).with_portal(portal),
        counted,
        results: RepResults {
            meetings_booked: r.meetings_booked,
            discovery_done: r.discovery_done,
            onboarded: r.onboarded,
            no_shows: r.no_shows,
        },
    };
    Ok((period, calls))
}

#[utoipa::path(
    get, path = "/api/sales/numbers/rep", tag = "sales",
    security(("session" = [])),
    params(RepNumbersQuery),
    responses((status = 200, body = RepNumbers), (status = 404), (status = 422))
)]
async fn rep_numbers(
    State(state): State<AppState>,
    SalesUser(p): SalesUser,
    Query(q): Query<RepNumbersQuery>,
) -> Result<Json<RepNumbers>, ApiError> {
    let sees_team = domain::can::can(&p, Cap::SalesNumbers, None)
        || domain::can::can(&p, Cap::SalesSeeAll, None);
    let me = p.user_id.as_uuid();
    let rep = if sees_team {
        q.rep_id.unwrap_or(me)
    } else {
        me
    };
    let now = state.clock.now();
    let studio = p.studio_id;
    let out = with_user(&state.db, p.user_id, async |c| {
        let name: Option<String> =
            sqlx::query_scalar("select display_name from app.users where id = $1")
                .bind(rep)
                .fetch_optional(&mut *c)
                .await?;
        let day = db_mine::rep_day(c, studio, rep).await?;
        let (Some(rep_name), Some((tz, target))) = (name, day) else {
            return Err(ApiError::NotFound);
        };
        let today = domain::sales::day::local_day(
            now,
            domain::sales::day::zone_or_default(Some(&tz), None),
        );
        let day = q.day.unwrap_or(today);
        let to = q.to.unwrap_or(today);
        let (kind, from) = match q.from {
            Some(from) => (PeriodKind::Custom, from),
            None => PeriodKind::named(q.period.as_deref())
                .and_then(|kind| Some((kind, period_start(kind, to)?)))
                .ok_or(ApiError::Unprocessable("invalid_period"))?,
        };
        check_range(from, to).map_err(ApiError::Unprocessable)?;

        let names = db::sales::people::status_names(c).await?;
        let statuses: Vec<StatusName> = db::sales::people::statuses(c)
            .await?
            .into_iter()
            .map(|s| StatusName {
                code: names.code(&s.code),
                label: s.label,
                hidden: s.hidden,
                key: s.code,
            })
            .collect();

        let day_calls = db_mine::calls(c, studio, rep, day, day).await?;
        let portal = db_mine::portal_calls(c, studio, rep, day, day).await?;
        let totals = call_totals(&day_calls).with_portal(portal);
        let report = DayReport {
            day,
            dials: totals.calls,
            counted: db_mine::counted_calls(c, studio, rep, day, day).await?,
            connected: totals.connected,
            via_portal: totals.via_portal,
            by_hand: totals.by_hand,
            people_called: totals.people_called,
            unsaved: day_calls.iter().filter(|x| x.outcome.is_none()).count() as i64,
            statuses: by_status(&statuses, &day_calls),
            emails_sent: rep_emails(c, studio, rep, day, day).await?,
        };
        let (period, calls) = rep_period(c, studio, rep, from, to).await?;
        let (before_from, before_to) = previous_period(kind, from, to);
        let (previous, _) = rep_period(c, studio, rep, before_from, before_to).await?;
        let today_calls = db::sales::lead::board::rep_dials(c, studio, rep, today).await?;
        let (due_today, overdue) = db_mine::due(c, studio, rep, today).await?;
        let mut outcomes = by_status(&statuses, &calls);
        outcomes.retain(|s| s.count > 0);
        Ok::<_, ApiError>(RepNumbers {
            rep_id: rep,
            rep_name,
            today,
            report,
            by_day: by_day(&calls, from, to),
            period,
            previous,
            outcomes,
            today_calls,
            target: target
                .and_then(|t| u32::try_from(t).ok())
                .unwrap_or(DEFAULT_TARGET),
            due_today,
            overdue,
        })
    })
    .await?;
    Ok(Json(out))
}

fn cut_name(by: By) -> &'static str {
    match by {
        By::Rep => "Rep",
        By::List => "List",
        By::Segment => "Segment",
        By::Country => "Country",
        By::Week => "Week",
    }
}

fn percent(x: f64) -> String {
    format!("{:.1}", x * 100.0)
}

fn csv_body(res: &NumbersResponse) -> Vec<u8> {
    let mut out = Vec::with_capacity(256 + res.rows.len() * 120);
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
    line(
        [
            cut_name(res.by),
            "Dials",
            "People called",
            "Pick-ups",
            "Pick-up rate (%)",
            "Talk minutes",
            "Meetings booked",
            "Discovery calls done",
            "Onboarded",
            "Not going ahead",
            "Pick-ups per 100 people",
            "Meetings per 100 people",
            "Emails sent",
        ]
        .into_iter()
        .map(String::from)
        .collect(),
    );
    for r in &res.rows {
        let per = r
            .per_100_people
            .as_ref()
            .map(|p: &Per100| (p.pickups.to_string(), p.meetings.to_string()));
        line(vec![
            r.label.clone(),
            r.dials.to_string(),
            r.people_called.to_string(),
            r.pickups.to_string(),
            percent(r.pickup_rate),
            r.talk_minutes.to_string(),
            r.meetings.to_string(),
            r.discovery_done.to_string(),
            r.onboarded.to_string(),
            r.not_going_ahead.to_string(),
            per.as_ref().map(|p| p.0.clone()).unwrap_or_default(),
            per.map(|p| p.1).unwrap_or_default(),
            r.emails_sent.to_string(),
        ]);
    }
    out
}

#[utoipa::path(
    get, path = "/api/sales/numbers.csv", tag = "sales",
    security(("session" = [])),
    params(NumbersQuery),
    responses(
        (status = 200, content_type = "text/csv", description = "One line per row"),
        (status = 403, description = "preview_read_only"),
        (status = 404),
        (status = 422)
    )
)]
async fn numbers_csv(
    State(state): State<AppState>,
    user: SalesUser,
    Query(q): Query<NumbersQuery>,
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
    let res = make_numbers(&state, &p, &r).await?;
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
                    "by": r.by.as_str(),
                    "rows": res.rows.len(),
                    "rep": r.rep,
                }),
                at: now,
            },
        )
        .await?;
        Ok::<_, ApiError>(())
    })
    .await?;
    let name = format!("sales-numbers-{}.csv", now.format("%Y%m%d"));
    let mut resp = (StatusCode::OK, csv_body(&res)).into_response();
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

// ---------------------------------------------------------------------------------------------
// Onboarding
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ClientRef {
    pub id: Uuid,
    pub name: String,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct SalesContactView {
    pub id: Uuid,
    pub name: String,
    pub email: Option<String>,
    pub phone: Option<String>,
    /// The status's key, for example `DC`.
    pub status: String,
    /// The status's shown code.
    pub status_code: String,
    /// The status's name.
    pub status_label: String,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct SalesOnboardCheck {
    pub company_name: String,
    pub already_onboarded: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project_id: Option<Uuid>,
    /// Other clients with the same name, any letter case (offered: "This is the same company").
    pub existing_clients: Vec<ClientRef>,
    /// The company is a client already (it has a project).
    pub is_client: bool,
    pub people: Vec<SalesContactView>,
}

#[utoipa::path(
    get, path = "/api/sales/onboard/{company_id}/check", tag = "sales",
    security(("session" = [])),
    params(("company_id" = Uuid, Path)),
    responses((status = 200, body = SalesOnboardCheck), (status = 404))
)]
async fn onboard_check(
    State(state): State<AppState>,
    SalesUser(p): SalesUser,
    Path(company_id): Path<Uuid>,
) -> Result<Json<SalesOnboardCheck>, ApiError> {
    let (info, names) = with_user(&state.db, p.user_id, async |c| {
        Ok::<_, sqlx::Error>((
            db_onboard::check(c, company_id).await?,
            db::sales::people::status_names(c).await?,
        ))
    })
    .await?;
    let info = info.ok_or(ApiError::NotFound)?;
    Ok(Json(SalesOnboardCheck {
        company_name: info.company_name,
        already_onboarded: info.already_onboarded,
        project_id: info.project_id,
        existing_clients: info
            .existing_clients
            .into_iter()
            .map(|(id, name)| ClientRef { id, name })
            .collect(),
        is_client: info.is_client,
        people: info
            .people
            .into_iter()
            .map(|c| SalesContactView {
                id: c.id,
                name: c.name,
                email: c.email,
                phone: c.phone,
                status_code: names.code(&c.status),
                status_label: names.label(&c.status),
                status: c.status,
            })
            .collect(),
    }))
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct SalesOnboarded {
    /// The company, now a client: the same id, or the client it was merged into.
    pub client_company_id: Uuid,
    pub project_id: Uuid,
    pub project_code: String,
    /// The prospect was merged into the client of the same name (`use_client_company_id`).
    pub merged: bool,
}

#[utoipa::path(
    post, path = "/api/sales/onboard", tag = "sales",
    security(("session" = [])),
    request_body = OnboardRequest,
    responses(
        (status = 201, body = SalesOnboarded),
        (status = 403, description = "preview_read_only"),
        (status = 404),
        (status = 409, description = "already_onboarded (with project_id) or client_exists (with client_company_id)"),
        (status = 422)
    )
)]
async fn onboard(
    State(state): State<AppState>,
    SalesUser(p): SalesUser,
    body: Result<Json<OnboardRequest>, JsonRejection>,
) -> Result<Response, ApiError> {
    if p.preview_of.is_some() {
        return Err(ApiError::PreviewReadOnly);
    }
    let Json(body) = body.map_err(ApiError::bad_json)?;
    let req = check_request(&body).map_err(|e| ApiError::Unprocessable(e.code()))?;
    let now = state.clock.now();
    let outcome = with_user(&state.db, p.user_id, async |c| {
        db_onboard::onboard(c, p.studio_id, p.user_id, p.preview_of, &req, now).await
    })
    .await?;
    use db_onboard::Outcome as O;
    Ok(match outcome {
        O::Done(d) => (
            StatusCode::CREATED,
            Json(SalesOnboarded {
                client_company_id: d.client_company_id,
                project_id: d.project_id,
                project_code: d.project_code,
                merged: d.merged,
            }),
        )
            .into_response(),
        O::AlreadyOnboarded { project_id } => (
            StatusCode::CONFLICT,
            Json(json!({
                "error": "already_onboarded",
                "code": "already_onboarded",
                "project_id": project_id,
            })),
        )
            .into_response(),
        O::ClientExists { id } => (
            StatusCode::CONFLICT,
            Json(json!({
                "error": "client_exists",
                "code": "client_exists",
                "client_company_id": id,
            })),
        )
            .into_response(),
        O::NotFound => return Err(ApiError::NotFound),
        O::UnknownClient => return Err(ApiError::Unprocessable("unknown_company")),
        O::ContactNotAtCompany => return Err(ApiError::Unprocessable("contact_not_at_company")),
    })
}

/// This module's slice of the OpenAPI contract.
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(
        get_settings,
        put_settings,
        board,
        numbers,
        numbers_csv,
        rep_numbers,
        report::numbers_report,
        report::numbers_report_csv,
        onboard_check,
        onboard
    ),
    components(schemas(
        NumbersSection,
        LeadSettings,
        BoardRules,
        BoardRep,
        BoardResponse,
        RepFlag,
        Alert,
        FreshPool,
        BoardRepRef,
        NumbersResponse,
        NumbersRow,
        Per100,
        By,
        ReasonCount,
        RepNumbers,
        DayReport,
        RepPeriod,
        RepResults,
        CallTotals,
        StatusCount,
        DayCalls,
        ClientRef,
        SalesContactView,
        SalesOnboardCheck,
        OnboardRequest,
        SalesOnboarded,
        report::NumbersReport,
        report::RepChoice,
        report::ExactReport,
        report::NumbersPrevious,
        report::RepLine,
        report::WeekLine,
        report::MarketPickup,
        report::OldReport,
        report::OldMonth,
        report::OldLine,
        domain::sales::lead::report::RepMetrics,
        domain::sales::lead::report::CountRatio,
        domain::sales::lead::report::CountPerDay,
        domain::sales::lead::report::OldCounts
    ))
)]
pub struct Doc;
