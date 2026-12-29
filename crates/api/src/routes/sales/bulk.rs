//! Changing several people at once (contract section 7): `POST /api/sales/people/bulk` and
//! `POST /api/sales/people/bulk/{id}/undo`. Every row goes through the same function as the
//! single edit, in one transaction, in the caller's row rules: ids the caller cannot edit are
//! left out and counted, never changed, never named.

use axum::{
    Json, Router,
    extract::{Path, State, rejection::JsonRejection},
    http::StatusCode,
    routing::post,
};
use chrono::{DateTime, NaiveDate, NaiveTime, Utc};
use db::sales::table::bulk::{self, BulkActor, BulkFail, Change, MAX_ROWS, UndoFail};
use db::sales::table::{Ctx, TableQuery, query};
use db::tx::with_user;
use domain::can::can;
use domain::capability::Cap;
use domain::sales::status::SetStatus;
use domain::sales::table::Table;
use serde::{Deserialize, Serialize};
use serde_json::json;
use uuid::Uuid;

use super::SalesUser;
use super::people::{Fail, coded_msg, status_fail};
use super::tables;
use crate::AppState;
use crate::error::ApiError;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/sales/people/bulk", post(bulk_change))
        .route("/api/sales/people/bulk/{id}/undo", post(undo_bulk))
}

/// `Some(Some(x))` for a value, `Some(None)` for an explicit null, `None` when absent.
fn present<'de, D, T>(d: D) -> Result<Option<Option<T>>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(d).map(Some)
}

/// Which people: the same `f` and `q` as the list (the old parameters are not accepted).
#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct AllMatching {
    #[serde(default)]
    pub f: Vec<String>,
    pub q: Option<String>,
}

/// The one change.
#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum BulkChange {
    /// Each row through the single status change.
    Status {
        code: String,
        #[serde(default)]
        follow_up_on: Option<NaiveDate>,
        #[serde(default)]
        follow_up_time: Option<NaiveTime>,
        #[serde(default)]
        meeting_at: Option<DateTime<Utc>>,
        #[serde(default)]
        meeting_remarks: Option<String>,
        #[serde(default)]
        lost_reason: Option<String>,
        /// For a status that needs no follow-up: keep or clear each lead's next action, as on
        /// the single change. Left out: a close clears it, anything else keeps it (Call back or
        /// Mail brochure to No response or Find other KDM clears it).
        #[serde(default)]
        keep_next_action: Option<bool>,
    },
    /// Each row's follow-up date (and time); null clears.
    FollowUp {
        #[serde(default, deserialize_with = "present")]
        #[schema(value_type = Option<String>, format = Date)]
        follow_up_on: Option<Option<NaiveDate>>,
        #[serde(default)]
        follow_up_time: Option<NaiveTime>,
    },
    /// Each row to a sales rep (the company moves with the person); null: the pool.
    Owner {
        #[serde(default, deserialize_with = "present")]
        #[schema(value_type = Option<Uuid>)]
        user_id: Option<Option<Uuid>>,
        /// Leads of the other market than the SDR's go only with this (the confirm); without it
        /// the answer is `409 other_market`. A dry run says so in `other_market`.
        #[serde(default)]
        other_market_ok: bool,
    },
    /// Each row onto a list; null: off the list.
    List {
        #[serde(default, deserialize_with = "present")]
        #[schema(value_type = Option<Uuid>)]
        list_id: Option<Option<Uuid>>,
    },
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct BulkRequest {
    /// 1 to 1,000 ids. Give this or `all_matching`.
    pub ids: Option<Vec<Uuid>>,
    pub all_matching: Option<AllMatching>,
    pub change: BulkChange,
    /// Nothing is written: says what would change.
    #[serde(default)]
    pub dry_run: bool,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct LeftOutView {
    /// `not_yours`, `already_so`, `needs_date` or `needs_email`.
    pub reason: String,
    pub count: usize,
    /// The ending of "N people ...": "are not yours".
    pub message: String,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct CompanyMoveView {
    pub id: Uuid,
    pub name: String,
    /// People at it who would change owner.
    pub people: i64,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct BulkResponse {
    pub changed: usize,
    pub requested: usize,
    pub left_out: Vec<LeftOutView>,
    /// Null when nothing changed or `dry_run`.
    pub undo_id: Option<Uuid>,
    pub undo_until: Option<DateTime<Utc>>,
    /// Owner changes only.
    pub companies_moved: Option<usize>,
    /// Owner changes with `dry_run`: the first 20.
    pub companies: Option<Vec<CompanyMoveView>>,
    /// Owner changes: leads of the other market than the SDR's (the confirm's question).
    pub other_market: Option<OtherMarketView>,
}

/// Leads about to go to an SDR of the other market (22 Dec 2026).
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct OtherMarketView {
    pub count: usize,
    pub lead_market: domain::sales::market::Market,
    /// Null: an SDR with no market yet (they take no market's leads without the confirm).
    pub rep_market: Option<domain::sales::market::Market>,
    /// "These 3 leads are International. Give them to Asha (India)?"
    pub message: String,
}

fn invalid_change(message: &str) -> Fail {
    coded_msg(StatusCode::UNPROCESSABLE_ENTITY, "invalid_change", message)
}

fn left_out_message(reason: &str) -> &'static str {
    match reason {
        "not_yours" => "are not yours",
        "already_so" => "already have that",
        "needs_date" => "need a next action day",
        "needs_email" => "have no email (Mail brochure and Meeting scheduled need one)",
        _ => "were left as they are",
    }
}

#[utoipa::path(
    post, path = "/api/sales/people/bulk", tag = "sales",
    security(("session" = [])),
    request_body = BulkRequest,
    responses(
        (status = 200, body = BulkResponse),
        (status = 403, description = "forbidden (owner needs sales.assign)"),
        (status = 404, description = "not_found (a list that is not there)"),
        (status = 422, description = "too_many (limit, matching), nothing_selected, invalid_change, not_a_rep, invalid_filter, follow_up_date_required, meeting_time_required, reason_required, status_gone, onboard_instead, one_by_one (MS, DC and CO are set one lead at a time)")
    )
)]
async fn bulk_change(
    State(state): State<AppState>,
    SalesUser(p): SalesUser,
    body: Result<Json<serde_json::Value>, JsonRejection>,
) -> Result<Json<BulkResponse>, Fail> {
    let Json(raw) = body.map_err(|e| Fail::Api(ApiError::bad_json(e)))?;
    let req: BulkRequest = serde_json::from_value(raw).map_err(|_| {
        invalid_change("That change could not be made. Reload the page and try again.")
    })?;
    let see_all = can(&p, Cap::SalesSeeAll, None);
    let can_assign = can(&p, Cap::SalesAssign, None);
    let mut other_ok = false;

    // The change, its shape checked.
    let change = match req.change {
        BulkChange::Status {
            code,
            follow_up_on,
            follow_up_time,
            meeting_at,
            meeting_remarks,
            lost_reason,
            keep_next_action,
        } => {
            let bad = |t: &Option<String>, lines: bool| {
                t.as_deref().is_some_and(|t| {
                    t.chars()
                        .any(|c| c.is_control() && !(lines && matches!(c, '\n' | '\r' | '\t')))
                })
            };
            if bad(&lost_reason, false) || bad(&meeting_remarks, true) {
                return Err(invalid_change(
                    "A reason or a remark cannot hold control characters.",
                ));
            }
            Change::Status(SetStatus {
                code,
                follow_up_on,
                follow_up_time,
                meeting_at,
                meeting_remarks,
                lost_reason,
                keep_next_action,
                ..Default::default()
            })
        }
        BulkChange::FollowUp {
            follow_up_on,
            follow_up_time,
        } => {
            let on = follow_up_on
                .ok_or_else(|| invalid_change("A next action change names a date or null."))?;
            if on.is_none() && follow_up_time.is_some() {
                return Err(invalid_change("A time needs a date."));
            }
            Change::FollowUp {
                on,
                time: follow_up_time,
            }
        }
        BulkChange::Owner {
            user_id,
            other_market_ok,
        } => {
            other_ok = other_market_ok;
            // The shape first (a malformed request is malformed for everyone), then the right.
            let to =
                user_id.ok_or_else(|| invalid_change("An owner change names a person or null."))?;
            if !can_assign {
                return Err(coded_msg(
                    StatusCode::FORBIDDEN,
                    "forbidden",
                    "You do not have the right to do that.",
                ));
            }
            Change::Owner(to)
        }
        BulkChange::List { list_id } => Change::List(
            list_id.ok_or_else(|| invalid_change("A list change names a list or null."))?,
        ),
    };

    // Which rows: named, or everything the filter matches.
    let all_matching = match (&req.ids, &req.all_matching) {
        (Some(_), None) => None,
        (None, Some(a)) => Some(a),
        _ => {
            return Err(invalid_change(
                "Name the people with ids or with all_matching, not both.",
            ));
        }
    };
    let filters = match all_matching {
        None => Vec::new(),
        Some(a) => domain::sales::table::parse_filters(Table::People, see_all, &a.f)
            .map_err(tables::filter_fail)?,
    };
    if let Some(ids) = &req.ids {
        if ids.is_empty() {
            return Err(nothing_selected());
        }
        if ids.len() > MAX_ROWS {
            return Err(too_many(ids.len() as i64));
        }
    }
    let now = state.clock.now();
    let actor = BulkActor {
        user: p.user_id,
        studio: p.studio_id,
    };
    let dry_run = req.dry_run;
    let out = with_user(&state.db, p.user_id, async |c| {
        // Only a sales rep (or nobody) may receive them.
        if let Change::Owner(Some(to)) = &change {
            let reps = db::sales::access::sales_reps(c, p.studio_id).await?;
            if !reps.iter().any(|r| r.user_id.as_uuid() == *to) {
                return Err(coded_msg(
                    StatusCode::UNPROCESSABLE_ENTITY,
                    "not_a_rep",
                    "That person does not take leads.",
                ));
            }
        }
        let ids: Vec<Uuid> = match (&req.ids, all_matching) {
            (Some(ids), _) => ids.clone(),
            (None, Some(a)) => {
                let (today, zone) = tables::caller_day(c, &p, now).await?;
                let statuses = db::sales::people::status_names(c).await?;
                let ctx = Ctx {
                    today,
                    zone: &zone,
                    statuses: &statuses,
                };
                let tq = TableQuery {
                    terms: tables::terms_of(&a.q),
                    filters: filters.clone(),
                    sort: Default::default(),
                };
                let matching = query::count_matching_people(c, &tq, &ctx).await?;
                if matching == 0 {
                    return Err(nothing_selected());
                }
                if matching > MAX_ROWS as i64 {
                    return Err(too_many(matching));
                }
                query::matching_person_ids(c, &tq, &ctx, MAX_ROWS as i64).await?
            }
            (None, None) => Vec::new(),
        };
        // A lead stays in its market unless the manager confirms (22 Dec 2026).
        let mut other = None;
        if let Change::Owner(Some(to)) = &change {
            other = super::markets::other_market(c, p.studio_id, *to, &ids).await?;
            if let Some(o) = &other
                && !dry_run
                && !other_ok
            {
                return Err(o.fail(ids.len()));
            }
        }
        let total = ids.len();
        bulk::apply(c, actor, &ids, &change, dry_run, now)
            .await
            .map_err(bulk_fail)
            .map(|out| (out, other.map(|o| (o, total))))
    })
    .await?;
    let (out, other) = out;
    let owner = matches!(change, Change::Owner(_));
    Ok(Json(BulkResponse {
        changed: out.changed,
        requested: out.requested,
        left_out: out
            .left_out
            .into_iter()
            .map(|l| LeftOutView {
                message: left_out_message(l.reason).to_string(),
                reason: l.reason.to_string(),
                count: l.count,
            })
            .collect(),
        undo_id: out.undo_id,
        undo_until: out.undo_until,
        companies_moved: out.companies_moved.filter(|_| owner),
        companies: (owner && dry_run).then(|| {
            out.companies
                .into_iter()
                .map(|m| CompanyMoveView {
                    id: m.id,
                    name: m.name,
                    people: m.people,
                })
                .collect()
        }),
        other_market: other.map(|(o, total)| OtherMarketView {
            count: o.count,
            lead_market: o.lead_market,
            rep_market: o.rep_market,
            message: o.question(total),
        }),
    }))
}

fn nothing_selected() -> Fail {
    coded_msg(
        StatusCode::UNPROCESSABLE_ENTITY,
        "nothing_selected",
        "Nothing is selected.",
    )
}

fn too_many(matching: i64) -> Fail {
    Fail::Coded(
        StatusCode::UNPROCESSABLE_ENTITY,
        json!({ "error": "too_many", "code": "too_many", "limit": MAX_ROWS, "matching": matching,
                "message": "That is more than 1,000 people. Narrow the filter first, then try again." }),
    )
}

fn bulk_fail(e: BulkFail) -> Fail {
    match e {
        BulkFail::Status(s) => status_fail(s),
        BulkFail::ListNotFound => Fail::Api(ApiError::NotFound),
        BulkFail::OneByOne => coded_msg(
            StatusCode::UNPROCESSABLE_ENTITY,
            "one_by_one",
            "Meeting scheduled, Discovery call done and Company onboarded are set one lead at a \
             time. Open each lead to set it.",
        ),
        BulkFail::Db(d) => d.into(),
    }
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct UndoResponse {
    pub restored: usize,
}

#[utoipa::path(
    post, path = "/api/sales/people/bulk/{id}/undo", tag = "sales",
    security(("session" = [])),
    params(("id" = Uuid, Path)),
    responses(
        (status = 200, body = UndoResponse),
        (status = 404, description = "not the caller's bulk edit"),
        (status = 409, description = "changed_since (count) or already_undone"),
        (status = 410, description = "undo_expired")
    )
)]
async fn undo_bulk(
    State(state): State<AppState>,
    SalesUser(p): SalesUser,
    Path(id): Path<Uuid>,
) -> Result<Json<UndoResponse>, Fail> {
    let now = state.clock.now();
    let actor = BulkActor {
        user: p.user_id,
        studio: p.studio_id,
    };
    let restored = with_user(&state.db, p.user_id, async |c| {
        bulk::undo(c, actor, id, now).await.map_err(|e| match e {
            UndoFail::NotFound => Fail::Api(ApiError::NotFound),
            UndoFail::Expired => coded_msg(
                StatusCode::GONE,
                "undo_expired",
                "It is too late to undo that (a day has passed).",
            ),
            UndoFail::AlreadyUndone => coded_msg(
                StatusCode::CONFLICT,
                "already_undone",
                "That was already undone.",
            ),
            UndoFail::ChangedSince(n) => Fail::Coded(
                StatusCode::CONFLICT,
                json!({ "error": "changed_since", "code": "changed_since", "count": n,
                        "message": "Some of these people changed since, so nothing was put back." }),
            ),
            UndoFail::StatusGone => super::people::status_gone(),
            UndoFail::Db(d) => d.into(),
        })
    })
    .await?;
    Ok(Json(UndoResponse { restored }))
}

/// This module's slice of the OpenAPI contract.
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(bulk_change, undo_bulk),
    components(schemas(
        BulkRequest,
        BulkChange,
        AllMatching,
        BulkResponse,
        LeftOutView,
        CompanyMoveView,
        OtherMarketView,
        UndoResponse
    ))
)]
pub struct Doc;
