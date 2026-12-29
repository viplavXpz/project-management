//! The sales tables' shared parts: reading `sort`, `f`, `q`, the old parameters, the cursor, the
//! filter choices endpoint and the CSV export. The lists themselves are in `people.rs` (People,
//! Companies) and `day.rs` (Today). Interface:
//! `docs/superpowers/plans/2026-12-13-sales-tables-contract.md`.

use axum::{
    Json, Router,
    extract::{RawQuery, State},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
    routing::get,
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use chrono::{DateTime, NaiveDate, Utc};
use db::sales::table::query::{self, TableCompany, TablePerson};
use db::sales::table::{Ctx, PageCursor, TableQuery};
use db::tx::{with_user, with_user_read_only};
use domain::capability::Cap;
use domain::sales::crm::{record, search};
use domain::sales::settings::RepDayKey;
use domain::sales::status::StatusNames;
use domain::sales::table::columns::{self, ColumnKind, Table};
use domain::sales::table::filter::{Choices, Condition, Filter, FilterError};
use domain::sales::table::{SortError, parse_filters, parse_sort};
use serde::Serialize;
use serde_json::json;
use uuid::Uuid;

use super::SalesUser;
use super::people::{Fail, coded_msg};
use crate::{AppState, error::ApiError};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/sales/people/choices", get(choices))
        .route("/api/sales/people/export", get(export_people))
        .route("/api/sales/companies/export", get(export_companies))
}

/// Most rows of an export.
pub const EXPORT_MAX: i64 = 50_000;

// ---------------------------------------------------------------------------------------------
// Reading the query string
// ---------------------------------------------------------------------------------------------

/// Every parameter the tables take, read from the raw query string (`f` repeats).
#[derive(Debug, Default)]
pub(super) struct Params {
    pub q: Option<String>,
    pub sort: Option<String>,
    pub f: Vec<String>,
    pub cursor: Option<String>,
    pub limit: Option<i64>,
    pub status: Option<String>,
    pub lane: Option<String>,
    pub list_id: Option<Uuid>,
    pub country: Option<String>,
    pub owner_id: Option<Uuid>,
    pub unassigned: Option<bool>,
    pub follow_up: Option<String>,
    pub parked: Option<bool>,
    pub columns: Option<String>,
    pub table: Option<String>,
    pub column: Option<String>,
    pub rep_id: Option<Uuid>,
    pub booked_by_me: Option<bool>,
}

fn bad_request() -> Fail {
    Fail::Api(ApiError::InvalidRequest)
}

fn flag(v: &str) -> Result<bool, Fail> {
    match v {
        "true" => Ok(true),
        "false" => Ok(false),
        _ => Err(bad_request()),
    }
}

pub(super) fn params(raw: Option<String>) -> Result<Params, Fail> {
    let mut p = Params::default();
    let Some(raw) = raw else { return Ok(p) };
    for (k, v) in url::form_urlencoded::parse(raw.as_bytes()) {
        let v = v.into_owned();
        match k.as_ref() {
            "q" => {
                if has_control(&v) {
                    return Err(control_fail("The search"));
                }
                p.q = Some(v)
            }
            "sort" => p.sort = Some(v),
            "f" => p.f.push(v),
            "cursor" => p.cursor = Some(v).filter(|s| !s.is_empty()),
            "limit" => p.limit = Some(v.parse().map_err(|_| bad_request())?),
            "status" => p.status = Some(v),
            "lane" => p.lane = Some(v),
            "list_id" => p.list_id = Some(v.parse().map_err(|_| bad_request())?),
            "country" => p.country = Some(v),
            "owner_id" => p.owner_id = Some(v.parse().map_err(|_| bad_request())?),
            "unassigned" => p.unassigned = Some(flag(&v)?),
            "follow_up" => p.follow_up = Some(v),
            "parked" => p.parked = Some(flag(&v)?),
            "columns" => p.columns = Some(v),
            "table" => p.table = Some(v),
            "column" => p.column = Some(v),
            "rep_id" => p.rep_id = Some(v.parse().map_err(|_| bad_request())?),
            "booked_by_me" => p.booked_by_me = Some(flag(&v)?),
            _ => {}
        }
    }
    Ok(p)
}

pub(super) fn filter_fail(e: FilterError) -> Fail {
    coded_msg(
        StatusCode::UNPROCESSABLE_ENTITY,
        "invalid_filter",
        &e.message,
    )
}

pub(super) fn sort_fail(e: SortError) -> Fail {
    coded_msg(StatusCode::UNPROCESSABLE_ENTITY, "invalid_sort", &e.message)
}

pub(super) fn limit_of(raw: Option<i64>) -> Result<i64, Fail> {
    match raw {
        None => Ok(50),
        Some(n) if (1..=query::MAX_LIMIT).contains(&n) => Ok(n),
        Some(_) => Err(Fail::Api(ApiError::OutOfRange(Some("limit".into())))),
    }
}

/// The sort of a request (default name, ascending) and its `f` filters, checked for the table
/// and for what the caller may see.
pub(super) fn sort_and_filters(
    table: Table,
    sees_all: bool,
    p: &Params,
) -> Result<(domain::sales::table::Sort, Vec<Filter>), Fail> {
    let sort = match p.sort.as_deref().filter(|s| !s.is_empty()) {
        None => domain::sales::table::Sort::default(),
        Some(s) => parse_sort(table, sees_all, s).map_err(sort_fail)?,
    };
    let filters = parse_filters(table, sees_all, &p.f).map_err(filter_fail)?;
    Ok((sort, filters))
}

fn choice(column: &str, condition: Condition) -> Filter {
    Filter {
        column: column.to_string(),
        kind: ColumnKind::Choice,
        condition,
    }
}

fn any_of(column: &str, id: String) -> Filter {
    choice(
        column,
        Condition::AnyOf(Choices {
            ids: vec![id],
            none: false,
        }),
    )
}

fn no_value(column: &str) -> Filter {
    choice(
        column,
        Condition::AnyOf(Choices {
            ids: Vec::new(),
            none: true,
        }),
    )
}

/// The old People parameters as filters (contract 2.4).
/// "Booked by me": the leads whose `sdr_id` is `me`.
pub(super) fn booked_by(me: Uuid) -> Filter {
    any_of("booked_by", me.to_string())
}

pub(super) fn legacy_people(p: &Params, today: NaiveDate) -> Result<Vec<Filter>, Fail> {
    let mut out = Vec::new();
    if let Some(s) = p.status.as_deref().filter(|s| !s.trim().is_empty()) {
        out.push(any_of("status", s.to_string()));
    }
    if let Some(l) = p.lane.as_deref().filter(|s| !s.is_empty()) {
        out.push(any_of("stage", l.to_string()));
    }
    if let Some(l) = p.list_id {
        out.push(any_of("list", l.to_string()));
    }
    if let Some(c) = p
        .country
        .as_deref()
        .and_then(|c| record::clean_country(c).ok().flatten())
    {
        out.push(any_of("country", c));
    }
    if p.unassigned == Some(true) {
        out.push(no_value("owner"));
    } else if let Some(o) = p.owner_id {
        out.push(any_of("owner", o.to_string()));
    }
    let date = |c: Condition| Filter {
        column: "follow_up".into(),
        kind: ColumnKind::Date,
        condition: c,
    };
    match p.follow_up.as_deref() {
        None | Some("") => {}
        Some("late") => out.push(date(Condition::Late)),
        Some("today") => out.push(date(Condition::Today)),
        Some("future") => out.push(date(Condition::After(today))),
        Some("none") => out.push(date(Condition::DateEmpty)),
        Some(_) => return Err(bad_request()),
    }
    if let Some(parked) = p.parked {
        out.push(Filter {
            column: "parked".into(),
            kind: ColumnKind::YesNo,
            condition: if parked {
                Condition::Yes
            } else {
                Condition::No
            },
        });
    }
    Ok(out)
}

/// The old Companies parameters as filters.
/// The Companies list's old `owner_id` and `unassigned` parameters: a company has no owner since
/// 15 Dec (one company record), so they no longer narrow anything.
pub(super) fn legacy_companies(_p: &Params) -> Vec<Filter> {
    Vec::new()
}

// ---------------------------------------------------------------------------------------------
// The cursor
// ---------------------------------------------------------------------------------------------

pub(super) fn encode_cursor(c: &PageCursor) -> String {
    URL_SAFE_NO_PAD.encode(serde_json::to_vec(c).unwrap_or_default())
}

/// A cursor: the new form (JSON), or the old one (`<id>|<lower-cased name>`, valid only with
/// the default sort). One made for another sort is `400 invalid_request`.
pub(super) fn decode_cursor(
    raw: &str,
    sort: &domain::sales::table::Sort,
    table: Table,
) -> Result<PageCursor, Fail> {
    let bytes = URL_SAFE_NO_PAD.decode(raw).map_err(|_| bad_request())?;
    let text = String::from_utf8(bytes).map_err(|_| bad_request())?;
    let cur: PageCursor = if text.starts_with('{') {
        serde_json::from_str(&text).map_err(|_| bad_request())?
    } else {
        let (id, key) = text.split_once('|').ok_or_else(bad_request)?;
        PageCursor {
            column: "name".into(),
            desc: false,
            value: Some(key.to_string()),
            id: Uuid::parse_str(id).map_err(|_| bad_request())?,
        }
    };
    if cur.column != sort.column || cur.desc != sort.desc {
        return Err(bad_request());
    }
    let spec = match table {
        Table::Companies => db::sales::table::query::company_sort(&cur.column),
        _ => db::sales::table::query::person_sort(&cur.column),
    };
    if let (Some(spec), Some(v)) = (spec, cur.value.as_deref())
        && !db::sales::table::query::cursor_value_fits(&spec, v)
    {
        return Err(bad_request());
    }
    Ok(cur)
}

/// A page query that failed: with a cursor, a value that cannot be read as the sort's type (a
/// crafted cursor, SQLSTATE class 22) is `400 invalid_request`, not a server error.
pub(super) fn cursor_fail(e: sqlx::Error, had_cursor: bool) -> Fail {
    let data_exception = e
        .as_database_error()
        .and_then(|d| d.code())
        .is_some_and(|c| c.starts_with("22"));
    if had_cursor && data_exception {
        bad_request()
    } else {
        Fail::from(e)
    }
}

/// Text that cannot be a filter value, a search, a name or a reason: NUL and other control
/// characters (tab and newline are allowed in free text only where `allow_lines`).
pub(super) fn has_control(s: &str) -> bool {
    s.chars().any(|c| c.is_control())
}

pub(super) fn control_fail(what: &str) -> Fail {
    coded_msg(
        StatusCode::UNPROCESSABLE_ENTITY,
        "invalid_filter",
        &format!("{what} cannot hold control characters."),
    )
}

// ---------------------------------------------------------------------------------------------
// The caller's day
// ---------------------------------------------------------------------------------------------

/// The caller's today and their zone's name (their `day.rep` zone).
pub(super) async fn caller_day(
    c: &mut sqlx::PgConnection,
    p: &domain::principal::Principal,
    now: DateTime<Utc>,
) -> Result<(NaiveDate, String), sqlx::Error> {
    let rep_day = db::sales::settings::rep_get::<RepDayKey>(c, p.user_id).await?;
    let zone = domain::sales::day::zone_or_default(Some(&rep_day.time_zone), None);
    Ok((
        domain::sales::day::local_day(now, zone),
        zone.name().to_string(),
    ))
}

pub(super) fn terms_of(q: &Option<String>) -> Vec<String> {
    search::terms(q.as_deref().unwrap_or(""))
}

/// The first line of a note, for a one-line cell.
pub(super) fn one_line(text: &str) -> String {
    text.lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("")
        .chars()
        .take(200)
        .collect()
}

// ---------------------------------------------------------------------------------------------
// Choices
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ChoiceOption {
    pub id: String,
    pub label: String,
    pub count: i64,
    /// An owner who is no longer a rep (still shown, so a saved filter reads correctly).
    pub gone: bool,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ChoicesResponse {
    pub column: String,
    pub options: Vec<ChoiceOption>,
    pub has_empty: bool,
    pub empty_count: i64,
}

#[derive(Debug, serde::Deserialize, utoipa::IntoParams)]
#[allow(dead_code)]
pub struct ChoicesQuery {
    /// `people` (default) or `companies`.
    pub table: Option<String>,
    /// `owner`, `booked_by`, `list`, `source` or `country` (companies: `owner`, `country`).
    pub column: String,
}

fn invalid_filter(message: &str) -> Fail {
    coded_msg(StatusCode::UNPROCESSABLE_ENTITY, "invalid_filter", message)
}

#[utoipa::path(
    get, path = "/api/sales/people/choices", tag = "sales",
    security(("session" = [])),
    params(ChoicesQuery),
    responses((status = 200, body = ChoicesResponse), (status = 422, description = "invalid_filter"))
)]
async fn choices(
    State(state): State<AppState>,
    SalesUser(p): SalesUser,
    RawQuery(raw): RawQuery,
) -> Result<Json<ChoicesResponse>, Fail> {
    let q = params(raw)?;
    let companies = match q.table.as_deref() {
        None | Some("people") => false,
        Some("companies") => true,
        Some(_) => return Err(invalid_filter("That table has no such choices.")),
    };
    let column = q.column.clone().unwrap_or_default();
    let sees_all = domain::can::can(&p, Cap::SalesSeeAll, None);
    if matches!(column.as_str(), "owner" | "booked_by") && !sees_all {
        let what = if column == "owner" {
            "Rep"
        } else {
            "Booked by"
        };
        return Err(invalid_filter(&format!(
            "{what} is only for the sales manager."
        )));
    }
    let out = with_user_read_only(&state.db, p.user_id, async |c| {
        let Some((rows, empty)) = query::choice_counts(c, companies, &column).await? else {
            return Ok::<_, Fail>(None);
        };
        let mut options: Vec<ChoiceOption> = rows
            .into_iter()
            .map(|r| ChoiceOption {
                id: r.id,
                label: r.label,
                count: r.count,
                gone: false,
            })
            .collect();
        if matches!(column.as_str(), "owner" | "booked_by") {
            let reps = db::sales::access::sales_reps(c, p.studio_id).await?;
            let rep_ids: std::collections::HashSet<String> = reps
                .iter()
                .map(|r| r.user_id.as_uuid().to_string())
                .collect();
            for o in &mut options {
                o.gone = !rep_ids.contains(&o.id);
            }
            if column == "owner" {
                for r in reps {
                    let id = r.user_id.as_uuid().to_string();
                    if !options.iter().any(|o| o.id == id) {
                        options.push(ChoiceOption {
                            id,
                            label: r.name,
                            count: 0,
                            gone: false,
                        });
                    }
                }
                options.sort_by(|a, b| {
                    a.label
                        .to_lowercase()
                        .cmp(&b.label.to_lowercase())
                        .then(a.id.cmp(&b.id))
                });
            }
        }
        Ok(Some((options, empty)))
    })
    .await?;
    let Some((options, empty)) = out else {
        return Err(invalid_filter("That column has no choices."));
    };
    Ok(Json(ChoicesResponse {
        column,
        options,
        has_empty: empty > 0,
        empty_count: empty,
    }))
}

// ---------------------------------------------------------------------------------------------
// Export
// ---------------------------------------------------------------------------------------------

#[derive(Debug, serde::Deserialize, utoipa::IntoParams)]
#[allow(dead_code)]
pub struct ExportQuery {
    pub q: Option<String>,
    /// `<column>:<asc|desc>`.
    pub sort: Option<String>,
    /// `<column>:<condition>[:<values>]`, repeated.
    #[param(style = Form, explode = true)]
    pub f: Option<Vec<String>>,
    /// The shown columns in order, comma separated (default: the table's default columns).
    pub columns: Option<String>,
    pub status: Option<String>,
    pub lane: Option<String>,
    pub list_id: Option<Uuid>,
    pub country: Option<String>,
    pub owner_id: Option<Uuid>,
    pub unassigned: Option<bool>,
    pub follow_up: Option<String>,
    pub parked: Option<bool>,
}

fn moment(at: Option<DateTime<Utc>>, zone: chrono_tz::Tz) -> String {
    at.map(|a| a.with_timezone(&zone).format("%Y-%m-%d %H:%M").to_string())
        .unwrap_or_default()
}

fn yes_no(b: bool) -> String {
    if b { "Yes" } else { "No" }.to_string()
}

fn follow_up_cell(on: Option<NaiveDate>, time: Option<chrono::NaiveTime>) -> String {
    match (on, time) {
        (Some(d), Some(t)) => format!("{} {}", d.format("%Y-%m-%d"), t.format("%H:%M")),
        (Some(d), None) => d.format("%Y-%m-%d").to_string(),
        _ => String::new(),
    }
}

fn stage_label(lane: &str) -> &'static str {
    match lane {
        "working" => "Working",
        "meeting" => "Meeting",
        _ => "Closed",
    }
}

struct PersonCtx<'a> {
    statuses: &'a StatusNames,
    owners: &'a std::collections::HashMap<Uuid, String>,
    sdrs: &'a std::collections::HashMap<Uuid, String>,
    notes: &'a std::collections::HashMap<Uuid, db::sales::crm::list::LastNote>,
    mail: &'a std::collections::HashMap<Uuid, db::sales::sent::LeadMail>,
    zone: chrono_tz::Tz,
}

fn person_cell(col: &str, r: &TablePerson, x: &PersonCtx<'_>) -> String {
    match col {
        "name" => r.name.clone(),
        "company" => r.company_name.clone().unwrap_or_default(),
        "job_title" => r.job_title.clone().unwrap_or_default(),
        "status" => x.statuses.label(&r.status),
        "stage" => stage_label(&r.lane).to_string(),
        "follow_up" => follow_up_cell(r.follow_up_on, r.follow_up_time),
        "last_note" => x
            .notes
            .get(&r.id)
            .map(|n| one_line(&n.text))
            .unwrap_or_default(),
        "tries" => r.tries.to_string(),
        "last_activity" => moment(r.last_activity_at, x.zone),
        "last_call" => moment(r.last_call_at, x.zone),
        "last_email" => moment(x.mail.get(&r.id).map(|m| m.last_at), x.zone),
        "emails_sent" => x.mail.get(&r.id).map_or(0, |m| m.sent).to_string(),
        "owner" => r
            .owner_id
            .and_then(|o| x.owners.get(&o).cloned())
            .unwrap_or_default(),
        "booked_by" => r
            .sdr_id
            .and_then(|o| x.sdrs.get(&o).cloned())
            .unwrap_or_default(),
        "country" => r.country.clone().unwrap_or_default(),
        "main_number" => r.main_phone.clone().unwrap_or_default(),
        "email" => r.email.clone().unwrap_or_default(),
        "list" => r.list_name.clone().unwrap_or_default(),
        "source" => r.data_source.clone().unwrap_or_default(),
        "added_on" => moment(Some(r.added_at), x.zone),
        "parked" => yes_no(r.parked),
        "parked_on" => moment(r.parked_at, x.zone),
        "do_not_contact" => yes_no(r.do_not_contact),
        "no_whatsapp" => yes_no(r.whatsapp_opt_out),
        "no_email" => yes_no(r.email_opt_out),
        "linkedin" => r.linkedin_url.clone().unwrap_or_default(),
        "location" => r.location.clone().unwrap_or_default(),
        "time_zone" => r.time_zone.clone().unwrap_or_default(),
        "market" => domain::sales::market::Market::parse(&r.market)
            .map(|m| m.label().to_string())
            .unwrap_or_default(),
        _ => String::new(),
    }
}

fn company_cell(
    col: &str,
    r: &TableCompany,
    _owners: &std::collections::HashMap<Uuid, String>,
    zone: chrono_tz::Tz,
) -> String {
    match col {
        "name" => r.name.clone(),
        "people" => r.people_count.to_string(),
        "open_leads" => r.open_leads.to_string(),
        "stage" => if r.client_since.is_some() {
            "Client"
        } else {
            "Prospect"
        }
        .to_string(),
        "reps" => r.rep_count.to_string(),
        "country" => r.country.clone().unwrap_or_default(),
        "segment" => r.segment.clone().unwrap_or_default(),
        "website" => r.website.clone().unwrap_or_default(),
        "location" => r.location.clone().unwrap_or_default(),
        "last_activity" => moment(r.last_activity_at, zone),
        "added_on" => moment(Some(r.added_at), zone),
        _ => String::new(),
    }
}

/// The columns asked for (default: the table's), each one the caller may export.
fn export_columns(
    table: Table,
    sees_all: bool,
    raw: Option<&str>,
) -> Result<Vec<columns::Column>, Fail> {
    let ids: Vec<String> = match raw.filter(|s| !s.trim().is_empty()) {
        Some(s) => s.split(',').map(|c| c.trim().to_string()).collect(),
        None => columns::default_columns(table, sees_all)
            .into_iter()
            .map(String::from)
            .collect(),
    };
    let mut out = Vec::new();
    for id in ids {
        let bad = |why: &str| {
            coded_msg(
                StatusCode::UNPROCESSABLE_ENTITY,
                "invalid_columns",
                &format!("The column '{id}' {why}."),
            )
        };
        let Some(c) = columns::find(table, &id).filter(|c| c.is_column) else {
            return Err(bad("does not exist"));
        };
        if !columns::visible(&c, sees_all) {
            return Err(bad("is not one you can download"));
        }
        if !c.exportable {
            return Err(bad("cannot be downloaded"));
        }
        if out.iter().any(|x: &columns::Column| x.id == c.id) {
            return Err(bad("is listed twice"));
        }
        out.push(c);
    }
    Ok(out)
}

fn csv_response(file: &str, header: Vec<&str>, rows: Vec<Vec<String>>) -> Response {
    use crate::export::csv_cell;
    let mut out = String::from("\u{feff}");
    let line = |cells: Vec<String>| {
        cells
            .iter()
            .map(|c| csv_cell(c))
            .collect::<Vec<_>>()
            .join(",")
            + "\r\n"
    };
    out.push_str(&line(header.into_iter().map(String::from).collect()));
    for r in rows {
        out.push_str(&line(r));
    }
    (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, "text/csv; charset=utf-8".to_string()),
            (
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{file}\""),
            ),
            (header::CACHE_CONTROL, "no-store".to_string()),
        ],
        out,
    )
        .into_response()
}

fn too_many_export(matching: i64) -> Fail {
    Fail::Coded(
        StatusCode::UNPROCESSABLE_ENTITY,
        json!({ "error": "too_many", "code": "too_many", "limit": EXPORT_MAX, "matching": matching,
                "message": "That is more than 50,000 rows. Narrow the filter first, then try again." }),
    )
}

#[utoipa::path(
    get, path = "/api/sales/people/export", tag = "sales",
    security(("session" = [])),
    params(ExportQuery),
    responses((status = 200, description = "text/csv", content_type = "text/csv"),
              (status = 404, description = "not_found (needs sales.see_all)"),
              (status = 422, description = "too_many, invalid_columns, invalid_filter or invalid_sort"))
)]
async fn export_people(
    State(state): State<AppState>,
    user: SalesUser,
    RawQuery(raw): RawQuery,
) -> Result<Response, Fail> {
    user.require(Cap::SalesSeeAll)?;
    let SalesUser(p) = user;
    let q = params(raw)?;
    let (sort, f) = sort_and_filters(Table::People, true, &q)?;
    let cols = export_columns(Table::People, true, q.columns.as_deref())?;
    let now = state.clock.now();
    let (file, header, rows) = with_user(&state.db, p.user_id, async |c| {
        let (today, zone_name) = caller_day(c, &p, now).await?;
        let statuses = db::sales::people::status_names(c).await?;
        let ctx = Ctx {
            today,
            zone: &zone_name,
            statuses: &statuses,
        };
        let mut filters = legacy_people(&q, today)?;
        filters.extend(f);
        let tq = TableQuery {
            terms: terms_of(&q.q),
            filters,
            sort,
        };
        let matching = query::count_matching_people(c, &tq, &ctx).await?;
        if matching > EXPORT_MAX {
            return Err(too_many_export(matching));
        }
        let people = query::people_export_rows(c, &tq, &ctx, EXPORT_MAX).await?;
        let ids: Vec<Uuid> = people.iter().map(|r| r.id).collect();
        let notes = if cols.iter().any(|x| x.id == "last_note") {
            db::sales::crm::list::last_notes(c, &ids).await?
        } else {
            Default::default()
        };
        let mail = if cols
            .iter()
            .any(|x| matches!(x.id, "last_email" | "emails_sent"))
        {
            db::sales::sent::mail_of(c, &ids).await?
        } else {
            Default::default()
        };
        let owners = super::people::owner_names(c, &p).await?;
        let sdr_ids: Vec<Uuid> = people.iter().filter_map(|r| r.sdr_id).collect();
        let sdrs = super::people::actor_names(c, &sdr_ids).await?;
        let zone = domain::sales::day::zone_or_default(Some(&zone_name), None);
        let x = PersonCtx {
            statuses: &statuses,
            owners: &owners,
            sdrs: &sdrs,
            notes: &notes,
            mail: &mail,
            zone,
        };
        let rows: Vec<Vec<String>> = people
            .iter()
            .map(|r| cols.iter().map(|col| person_cell(col.id, r, &x)).collect())
            .collect();
        db::audit::record(
            c,
            db::audit::AuditEntry {
                actor: Some(p.user_id),
                preview_of: None,
                action: "sales.exported",
                target_type: "sales_people",
                target_id: None,
                data: json!({ "table": "people", "rows": rows.len(),
                              "columns": cols.iter().map(|c| c.id).collect::<Vec<_>>(),
                              "filters": q.f, "q": q.q, "sort": q.sort }),
                at: now,
            },
        )
        .await?;
        let file = format!("sales-people-{}.csv", today.format("%Y%m%d"));
        let header: Vec<&'static str> = cols.iter().map(|c| c.label).collect();
        Ok::<_, Fail>((file, header, rows))
    })
    .await?;
    Ok(csv_response(&file, header, rows))
}

#[utoipa::path(
    get, path = "/api/sales/companies/export", tag = "sales",
    security(("session" = [])),
    params(ExportQuery),
    responses((status = 200, description = "text/csv", content_type = "text/csv"),
              (status = 404, description = "not_found (needs sales.see_all)"),
              (status = 422, description = "too_many, invalid_columns, invalid_filter or invalid_sort"))
)]
async fn export_companies(
    State(state): State<AppState>,
    user: SalesUser,
    RawQuery(raw): RawQuery,
) -> Result<Response, Fail> {
    user.require(Cap::SalesSeeAll)?;
    let SalesUser(p) = user;
    let q = params(raw)?;
    let (sort, f) = sort_and_filters(Table::Companies, true, &q)?;
    let cols = export_columns(Table::Companies, true, q.columns.as_deref())?;
    let now = state.clock.now();
    let (file, header, rows) = with_user(&state.db, p.user_id, async |c| {
        let (today, zone_name) = caller_day(c, &p, now).await?;
        let statuses = db::sales::people::status_names(c).await?;
        let ctx = Ctx {
            today,
            zone: &zone_name,
            statuses: &statuses,
        };
        let mut filters = legacy_companies(&q);
        filters.extend(f);
        let tq = TableQuery {
            terms: terms_of(&q.q),
            filters,
            sort,
        };
        let matching = query::count_matching_companies(c, &tq, &ctx).await?;
        if matching > EXPORT_MAX {
            return Err(too_many_export(matching));
        }
        let companies = query::companies_export_rows(c, &tq, &ctx, EXPORT_MAX).await?;
        let owners = super::people::owner_names(c, &p).await?;
        let zone = domain::sales::day::zone_or_default(Some(&zone_name), None);
        let rows: Vec<Vec<String>> = companies
            .iter()
            .map(|r| {
                cols.iter()
                    .map(|col| company_cell(col.id, r, &owners, zone))
                    .collect()
            })
            .collect();
        db::audit::record(
            c,
            db::audit::AuditEntry {
                actor: Some(p.user_id),
                preview_of: None,
                action: "sales.exported",
                target_type: "companies",
                target_id: None,
                data: json!({ "table": "companies", "rows": rows.len(),
                              "columns": cols.iter().map(|c| c.id).collect::<Vec<_>>(),
                              "filters": q.f, "q": q.q, "sort": q.sort }),
                at: now,
            },
        )
        .await?;
        let file = format!("sales-companies-{}.csv", today.format("%Y%m%d"));
        let header: Vec<&'static str> = cols.iter().map(|c| c.label).collect();
        Ok::<_, Fail>((file, header, rows))
    })
    .await?;
    Ok(csv_response(&file, header, rows))
}

/// This module's slice of the OpenAPI contract.
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(choices, export_people, export_companies),
    components(schemas(ChoiceOption, ChoicesResponse))
)]
pub struct Doc;
