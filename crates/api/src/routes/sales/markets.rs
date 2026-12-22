//! Markets (22 Dec 2026): the sales manager changes a lead's or a list's market, and the confirm
//! when a lead is given to an SDR of the other market. Paths: `/api/sales/people/{id}/market`,
//! `/api/sales/lists/{id}/market`.
//!
//! Only the sales manager and Admins (`sales.see_all` with `sales.assign`) change a lead's
//! market; a list's market needs `sales.see_all` with `sales.import`.

use axum::{
    Json, Router,
    extract::{Path, State, rejection::JsonRejection},
    http::StatusCode,
    routing::post,
};
use db::sales::markets::{self as dbm, LeadMoved, MarketFail};
use db::tx::with_user;
use domain::capability::Cap;
use domain::ids::{StudioId, UserId};
use domain::sales::ids::SalesPersonId;
use domain::sales::market::Market;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::PgConnection;
use uuid::Uuid;

use super::SalesUser;
use super::people::{Fail, coded_msg, json_body};
use crate::AppState;
use crate::error::ApiError;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/sales/people/{id}/market", post(person_market))
        .route("/api/sales/lists/{id}/market", post(list_market))
}

fn market_fail(e: MarketFail) -> Fail {
    match e {
        MarketFail::NotFound => Fail::Api(ApiError::NotFound),
        MarketFail::ChooseSdr => coded_msg(
            StatusCode::UNPROCESSABLE_ENTITY,
            "choose_sdr",
            "This lead has been worked by an SDR of the other market. Choose who takes it.",
        ),
        MarketFail::NotInMarket => coded_msg(
            StatusCode::UNPROCESSABLE_ENTITY,
            "not_in_market",
            "That person does not work this market.",
        ),
        MarketFail::Db(d) => d.into(),
    }
}

// ---------------------------------------------------------------------------------------------
// The confirm: a lead to an SDR of the other market
// ---------------------------------------------------------------------------------------------

/// Leads about to go to an SDR of the other market.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OtherMarket {
    /// How many of the leads are of the other market.
    pub count: usize,
    /// Their market (the first one's, when they differ).
    pub lead_market: Market,
    /// `None`: an SDR with no market yet, who takes no market's leads without the confirm.
    pub rep_market: Option<Market>,
    pub rep_name: String,
}

impl OtherMarket {
    /// "This lead is International. Give it to Simran (India)?"; "(no market yet)" for an SDR
    /// with none.
    pub fn question(&self, total: usize) -> String {
        let rep = format!(
            "{} ({})",
            self.rep_name,
            self.rep_market.map_or("no market yet", Market::label)
        );
        if total <= 1 {
            format!(
                "This lead is {}. Give it to {rep}?",
                self.lead_market.label()
            )
        } else if self.count == total {
            format!(
                "These {} leads are {}. Give them to {rep}?",
                self.count,
                self.lead_market.label()
            )
        } else {
            format!(
                "{} of these {total} leads are {}. Give them to {rep}?",
                self.count,
                self.lead_market.label()
            )
        }
    }

    pub(super) fn fail(&self, total: usize) -> Fail {
        Fail::Coded(
            StatusCode::CONFLICT,
            json!({
                "error": "other_market",
                "code": "other_market",
                "count": self.count,
                "lead_market": self.lead_market,
                "rep_market": self.rep_market,
                "message": self.question(total),
            }),
        )
    }
}

/// Are any of `people` (ids the context sees) of another market than `to`'s? The sales manager
/// or an Admin takes any lead without a question; an SDR with no market yet matches no market,
/// so every lead given to them asks.
pub async fn other_market(
    c: &mut PgConnection,
    studio: StudioId,
    to: Uuid,
    people: &[Uuid],
) -> Result<Option<OtherMarket>, sqlx::Error> {
    let reps = db::sales::access::sales_reps(c, studio).await?;
    let Some(rep) = reps.iter().find(|r| r.user_id.as_uuid() == to) else {
        return Ok(None);
    };
    if rep.is_lead {
        return Ok(None);
    }
    let rep_market = dbm::rep_market(c, UserId(to)).await?;
    let markets = dbm::people_markets(c, people).await?;
    let mut others: Vec<Market> = people
        .iter()
        .filter_map(|p| markets.get(p).copied())
        .filter(|m| Some(*m) != rep_market)
        .collect();
    if others.is_empty() {
        return Ok(None);
    }
    others.sort();
    Ok(Some(OtherMarket {
        count: others.len(),
        lead_market: others[0],
        rep_market,
        rep_name: rep.name.clone(),
    }))
}

/// `422 template_in_use`: a template a setting sends to every lead may not be narrowed to one
/// market. `setting`: `follow_up` (the WhatsApp after an email with files) or
/// `meeting_reminders`.
pub(super) fn template_in_use(setting: &str) -> Fail {
    let words = match setting {
        "follow_up" => "the WhatsApp sent after an email with files (Settings › Follow-ups)",
        _ => "the meeting reminders (Settings › Meeting reminders)",
    };
    Fail::Coded(
        StatusCode::UNPROCESSABLE_ENTITY,
        json!({
            "error": "template_in_use",
            "code": "template_in_use",
            "setting": setting,
            "message": format!(
                "This template is used by {words}, which go to leads of both markets. Choose \
                 another template there first, or keep this one for both."
            ),
        }),
    )
}

// ---------------------------------------------------------------------------------------------
// A lead's market
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct PersonMarketBody {
    pub market: Market,
    /// Who in the new market takes a worked lead whose SDR is of the other market.
    pub to: Option<Uuid>,
    /// Nothing is written: says what would happen (`ask_who`: choose `to` first).
    #[serde(default)]
    pub dry_run: bool,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct PersonMarketResult {
    pub market: Market,
    /// `unchanged` (already so), `to_pool` (never called: back to the new market's fresh pool),
    /// `stays` (its SDR keeps it), `given` (to the SDR chosen) or, in a dry run, `ask_who`.
    pub outcome: String,
}

fn outcome_word(m: LeadMoved) -> &'static str {
    match m {
        LeadMoved::Unchanged => "unchanged",
        LeadMoved::ToPool => "to_pool",
        LeadMoved::Stays => "stays",
        LeadMoved::To(_) => "given",
        LeadMoved::AskWho => "ask_who",
    }
}

#[utoipa::path(
    post, path = "/api/sales/people/{id}/market", tag = "sales",
    security(("session" = [])),
    params(("id" = Uuid, Path)),
    request_body = PersonMarketBody,
    responses(
        (status = 200, body = PersonMarketResult),
        (status = 404, description = "not_found (or not the sales manager or an Admin)"),
        (status = 422, description = "choose_sdr | not_in_market")
    )
)]
async fn person_market(
    State(state): State<AppState>,
    user: SalesUser,
    Path(id): Path<Uuid>,
    body: Result<Json<PersonMarketBody>, JsonRejection>,
) -> Result<Json<PersonMarketResult>, Fail> {
    user.require(Cap::SalesSeeAll)?;
    user.require(Cap::SalesAssign)?;
    let p = user.0;
    let b = json_body(body)?;
    let now = state.clock.now();
    let moved = with_user(&state.db, p.user_id, async |c| {
        dbm::set_person_market(
            c,
            p.studio_id,
            p.user_id,
            SalesPersonId(id),
            b.market,
            b.to.map(UserId),
            b.dry_run,
            now,
        )
        .await
        .map_err(market_fail)
    })
    .await?;
    Ok(Json(PersonMarketResult {
        market: b.market,
        outcome: outcome_word(moved).into(),
    }))
}

// ---------------------------------------------------------------------------------------------
// A list's market
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ListMarketBody {
    pub market: Market,
    /// "Also move the leads in this list" (ticked by default).
    #[serde(default = "yes")]
    pub move_leads: bool,
    /// Who in the new market takes the worked leads whose SDR is of the other market.
    pub to: Option<Uuid>,
    /// Nothing is written: the counts for the confirm.
    #[serde(default)]
    pub dry_run: bool,
}

fn yes() -> bool {
    true
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ListMarketResult {
    pub market: Market,
    /// Leads in the list of the other market ("Also move the 240 leads in this list to
    /// International?").
    pub leads: usize,
    pub moved: usize,
    /// Never called: back to the new market's fresh pool.
    pub to_pool: usize,
    /// Worked by an SDR of the other market: who takes them is asked (`to`).
    pub ask_who: usize,
    /// Given to the SDR chosen.
    pub given: usize,
    /// Staying with whoever has them: closed, at the meeting stage (MS, DC), with an SDR who
    /// works the new market or the sales manager, or nobody's.
    pub kept: usize,
}

#[utoipa::path(
    post, path = "/api/sales/lists/{id}/market", tag = "sales_imports",
    security(("session" = [])),
    params(("id" = Uuid, Path)),
    request_body = ListMarketBody,
    responses(
        (status = 200, body = ListMarketResult),
        (status = 404, description = "not_found (or not the sales manager or an Admin)"),
        (status = 422, description = "choose_sdr | not_in_market")
    )
)]
async fn list_market(
    State(state): State<AppState>,
    user: SalesUser,
    Path(id): Path<Uuid>,
    body: Result<Json<ListMarketBody>, JsonRejection>,
) -> Result<Json<ListMarketResult>, Fail> {
    user.require(Cap::SalesSeeAll)?;
    user.require(Cap::SalesImport)?;
    let p = user.0;
    let b = json_body(body)?;
    let now = state.clock.now();
    let out = with_user(&state.db, p.user_id, async |c| {
        dbm::set_list_market(
            c,
            p.studio_id,
            p.user_id,
            id,
            b.market,
            b.move_leads,
            b.to.map(UserId),
            b.dry_run,
            now,
        )
        .await
        .map_err(market_fail)
    })
    .await?;
    Ok(Json(ListMarketResult {
        market: b.market,
        leads: out.leads,
        moved: out.moved,
        to_pool: out.to_pool,
        ask_who: out.ask_who,
        given: out.given,
        kept: out.kept,
    }))
}

/// This module's slice of the OpenAPI contract.
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(person_market, list_market),
    components(schemas(
        Market,
        PersonMarketBody,
        PersonMarketResult,
        ListMarketBody,
        ListMarketResult
    ))
)]
pub struct Doc;
