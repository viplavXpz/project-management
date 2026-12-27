//! Companies: one record from prospect to client (design "One company record", migration 0097).
//! Studio-side people only; what each person sees is the tables' row rules (a prospect only
//! through sales, the sales part for Admins and sales only).
//!
//! - `GET /api/companies?stage=prospect|client&q=&cursor=&limit=`: `{ items, next_cursor }`.
//! - `POST /api/companies {name, website?, location?, country?, as_client?}`: `201`;
//!   `409 name_taken`; `422 invalid_name`. `as_client` (the default) needs `project.create`; a
//!   prospect needs `sales.use`.
//! - `GET /api/companies/duplicates`: the sales lead and Admins.
//! - `GET /api/companies/{id}`, `PATCH /api/companies/{id}`, `PATCH /api/companies/{id}/sales`.
//! - `GET /api/companies/{id}/people` (sales readers), `GET /api/companies/{id}/projects`.
//! - `POST /api/companies/{id}/merge {remove_id}`: the sales lead and Admins.

use axum::{
    Json, Router,
    extract::{Path, Query, State, rejection::JsonRejection},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, patch, post},
};
use base64::Engine;
use chrono::{DateTime, NaiveDate, Utc};
use db::audit::{AuditEntry, record};
use db::companies::{self as co, Fail, Filter, Stage};
use db::tx::with_user;
use domain::can::can;
use domain::capability::Cap;
use domain::ids::ProjectId;
use domain::principal::{Principal, Side};
use domain::sales::crm::record::{self, Invalid, NOTE_MAX_CHARS};
use serde::{Deserialize, Serialize};
use serde_json::json;
use uuid::Uuid;

use crate::{AppState, error::ApiError, extract::Authed};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/companies", get(list).post(create))
        .route("/api/companies/duplicates", get(duplicates))
        .route("/api/companies/{id}", get(get_one).patch(patch_one))
        .route("/api/companies/{id}/sales", patch(patch_sales))
        .route("/api/companies/{id}/people", get(people))
        .route("/api/companies/{id}/projects", get(projects))
        .route("/api/companies/{id}/merge", post(merge))
}

const NAME_MAX_CHARS: usize = 120;
const TEXT_MAX_CHARS: usize = 300;

/// The trimmed company name (`invalid_name`).
pub(crate) fn clean_name(raw: &str) -> Result<&str, ApiError> {
    let name = raw.trim();
    if name.is_empty() || crate::scope::has_control(name) || name.chars().count() > NAME_MAX_CHARS {
        return Err(ApiError::Unprocessable("invalid_name"));
    }
    Ok(name)
}

fn studio_side(p: &Principal) -> Result<(), ApiError> {
    if p.side == Side::Studio {
        Ok(())
    } else {
        Err(ApiError::NotFound)
    }
}

/// Reads the sales part: Admins and sales.
fn sales_reader(p: &Principal) -> bool {
    can(p, Cap::SalesUse, None) || can(p, Cap::SalesSeeAll, None)
}

/// Holds a studio role that views projects (a Lead Artist, an Artist, an Admin): sees projects as
/// the studio does. Reps (a sales role only) see the three facts of `company_projects`.
fn studio_project_reader(p: &Principal) -> bool {
    p.studio_role
        .as_ref()
        .is_some_and(|r| r.caps.contains(Cap::ProjectView))
}

/// May use the Companies list at all: whoever makes projects (clients) or works in sales.
fn lists_companies(p: &Principal) -> bool {
    can(p, Cap::ProjectCreate, None) || sales_reader(p)
}

fn fail(e: Fail) -> ApiError {
    match e {
        Fail::NotFound => ApiError::NotFound,
        Fail::NameTaken => ApiError::Conflict("name_taken"),
        Fail::InvalidName => ApiError::Unprocessable("invalid_name"),
        Fail::Db(d) => d.into(),
    }
}

// ---------------------------------------------------------------------------------------------
// The list
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct CompanyItem {
    pub id: Uuid,
    pub name: String,
    /// When it became a client (its first project); `null`: a prospect.
    pub client_since: Option<DateTime<Utc>>,
    pub location: Option<String>,
    pub country: Option<String>,
    /// How many reps have people there: sales readers only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rep_count: Option<i64>,
    /// People there (as far as the caller sees people): sales readers only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub people_count: Option<i64>,
}

fn item_of(r: co::CompanyItem, sales: bool) -> CompanyItem {
    CompanyItem {
        id: r.id,
        name: r.name,
        client_since: r.client_since,
        location: r.location,
        country: r.country,
        rep_count: sales.then_some(r.rep_count),
        people_count: sales.then_some(r.people_count),
    }
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct CompaniesPage {
    pub items: Vec<CompanyItem>,
    pub next_cursor: Option<String>,
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
pub struct ListQuery {
    /// `prospect` or `client`; both when absent.
    pub stage: Option<String>,
    /// Part of the name.
    pub q: Option<String>,
    pub cursor: Option<String>,
    /// 1 to 200 (default 100).
    pub limit: Option<i64>,
}

fn encode_cursor(c: &(String, Uuid)) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(format!("{}\n{}", c.1, c.0))
}

fn decode_cursor(s: &str) -> Option<(String, Uuid)> {
    let raw = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(s)
        .ok()?;
    let text = String::from_utf8(raw).ok()?;
    let (id, name) = text.split_once('\n')?;
    Some((name.to_string(), Uuid::parse_str(id).ok()?))
}

#[utoipa::path(
    get, path = "/api/companies", tag = "planning",
    security(("session" = [])),
    params(ListQuery),
    responses((status = 200, body = CompaniesPage), (status = 400), (status = 404))
)]
pub(crate) async fn list(
    State(state): State<AppState>,
    Authed(p): Authed,
    Query(q): Query<ListQuery>,
) -> Result<Json<CompaniesPage>, ApiError> {
    studio_side(&p)?;
    if !lists_companies(&p) {
        return Err(ApiError::NotFound);
    }
    let stage = match q.stage.as_deref() {
        None | Some("") => None,
        Some(s) => Some(Stage::parse(s).ok_or(ApiError::InvalidRequest)?),
    };
    let after = match q.cursor.as_deref() {
        None | Some("") => None,
        Some(c) => Some(decode_cursor(c).ok_or(ApiError::InvalidRequest)?),
    };
    let limit = q.limit.unwrap_or(100);
    if !(1..=200).contains(&limit) {
        return Err(ApiError::InvalidRequest);
    }
    let sales = sales_reader(&p);
    let (rows, next) = with_user(&state.db, p.user_id, async |c| {
        co::list(
            c,
            &Filter {
                stage,
                q: q.q.as_deref(),
                after,
                limit,
            },
        )
        .await
    })
    .await?;
    Ok(Json(CompaniesPage {
        items: rows.into_iter().map(|r| item_of(r, sales)).collect(),
        next_cursor: next.as_ref().map(encode_cursor),
    }))
}

// ---------------------------------------------------------------------------------------------
// One company
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct CompanySalesView {
    pub segment: Option<String>,
    pub sub_segment: Option<String>,
    pub notes: Option<String>,
}

/// What the caller may do with the company.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct CompanyCan {
    pub rename: bool,
    pub edit_details: bool,
    pub edit_sales: bool,
    pub merge: bool,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct CompanyView {
    pub id: Uuid,
    pub name: String,
    pub website: Option<String>,
    pub location: Option<String>,
    pub country: Option<String>,
    /// When it became a client (its first project); `null`: a prospect.
    pub client_since: Option<DateTime<Utc>>,
    /// Admins and sales only: `null` for anyone else.
    pub sales: Option<CompanySalesView>,
    /// The company's LinkedIn, switchboard and founded year (Apollo's free answer or a
    /// person's own; edited with `edit_details`).
    pub linkedin_url: Option<String>,
    pub phone: Option<String>,
    pub founded_year: Option<i16>,
    /// The industry read from Apollo's NAICS / SIC codes; a typed segment (the sales part) wins
    /// over it where both are shown.
    pub industry: Option<String>,
    /// Send back with a change (`409 stale` when it changed since).
    pub updated_at: DateTime<Utc>,
    pub can: CompanyCan,
}

async fn view_of(
    c: &mut sqlx::PgConnection,
    p: &Principal,
    id: Uuid,
) -> Result<Option<CompanyView>, ApiError> {
    let Some((company, sales_part)) = co::get(c, id).await? else {
        return Ok(None);
    };
    let reaches = sales_reader(p) && co::reaches_through_sales(c, id).await?;
    let lead = can(p, Cap::SalesSeeAll, None) || can(p, Cap::UsersManage, None);
    // A sales reader who reaches it reads the sales part, even before it has one.
    let sales = if reaches || can(p, Cap::SalesSeeAll, None) {
        Some(match &sales_part {
            Some(s) => CompanySalesView {
                segment: s.segment.clone(),
                sub_segment: s.sub_segment.clone(),
                notes: s.notes.clone(),
            },
            None => CompanySalesView {
                segment: None,
                sub_segment: None,
                notes: None,
            },
        })
    } else {
        None
    };
    let updated_at = sales_part
        .as_ref()
        .map_or(company.updated_at, |s| s.updated_at.max(company.updated_at));
    let writes = p.preview_of.is_none();
    Ok(Some(CompanyView {
        can: CompanyCan {
            rename: writes && (lead || (reaches && !company.is_client())),
            edit_details: writes && (lead || reaches),
            edit_sales: writes && (can(p, Cap::SalesSeeAll, None) || reaches),
            merge: writes && lead,
        },
        id: company.id,
        name: company.name,
        website: company.website,
        location: company.location,
        country: company.country,
        client_since: company.client_since,
        sales,
        industry: domain::sales::crm::industry::industry_label(
            company.naics_code.as_deref(),
            company.sic_code.as_deref(),
        )
        .map(str::to_string),
        linkedin_url: company.linkedin_url,
        phone: company.phone,
        founded_year: company.founded_year,
        updated_at,
    }))
}

#[utoipa::path(
    get, path = "/api/companies/{id}", tag = "planning",
    security(("session" = [])),
    params(("id" = Uuid, Path)),
    responses((status = 200, body = CompanyView), (status = 404))
)]
async fn get_one(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(id): Path<Uuid>,
) -> Result<Json<CompanyView>, ApiError> {
    studio_side(&p)?;
    // D14 (23 Dec 2026): a company's details (website, phone, LinkedIn) are for whoever may use
    // the Companies list, as the list is; a freelancer reads only their project's company name.
    if !lists_companies(&p) {
        return Err(ApiError::NotFound);
    }
    let v = with_user(&state.db, p.user_id, async |c| view_of(c, &p, id).await).await?;
    v.map(Json).ok_or(ApiError::NotFound)
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CreateCompany {
    pub name: String,
    pub website: Option<String>,
    pub location: Option<String>,
    pub country: Option<String>,
    /// A client from the start (for a project; the default), or a prospect (sales).
    pub as_client: Option<bool>,
}

/// A short optional text: trimmed, empty is none.
pub(crate) fn short_text(
    v: &Option<String>,
    code: &'static str,
) -> Result<Option<String>, ApiError> {
    match v.as_deref().map(str::trim) {
        None | Some("") => Ok(None),
        Some(t) if t.chars().count() > TEXT_MAX_CHARS || crate::scope::has_control(t) => {
            Err(ApiError::Unprocessable(code))
        }
        Some(t) => Ok(Some(t.to_string())),
    }
}

pub(crate) fn country_of(v: &Option<String>) -> Result<Option<String>, ApiError> {
    match v.as_deref().map(str::trim) {
        None | Some("") => Ok(None),
        Some(t) if t.len() == 2 && t.bytes().all(|b| b.is_ascii_alphabetic()) => {
            Ok(Some(t.to_ascii_uppercase()))
        }
        Some(_) => Err(ApiError::Unprocessable("invalid_country")),
    }
}

#[utoipa::path(
    post, path = "/api/companies", tag = "planning",
    security(("session" = [])),
    request_body = CreateCompany,
    responses((status = 201, body = CompanyView), (status = 404), (status = 409), (status = 422))
)]
async fn create(
    State(state): State<AppState>,
    Authed(p): Authed,
    body: Result<Json<CreateCompany>, JsonRejection>,
) -> Result<Response, ApiError> {
    studio_side(&p)?;
    // Nobody who may make no company learns anything from the body's shape.
    if !(can(&p, Cap::ProjectCreate, None) || can(&p, Cap::SalesUse, None)) {
        return Err(ApiError::NotFound);
    }
    let Json(body) = body.map_err(ApiError::bad_json)?;
    let as_client = body.as_client.unwrap_or(true);
    let allowed = if as_client {
        can(&p, Cap::ProjectCreate, None)
    } else {
        can(&p, Cap::SalesUse, None) && p.preview_of.is_none()
    };
    if !allowed {
        return Err(ApiError::NotFound);
    }
    let new = co::NewCompany {
        name: clean_name(&body.name)?.to_string(),
        website: short_text(&body.website, "invalid_website")?,
        location: short_text(&body.location, "invalid_location")?,
        country: country_of(&body.country)?,
        as_client,
    };
    let now = state.clock.now();
    let view = with_user(&state.db, p.user_id, async |c| {
        let id = co::create(c, &new, now).await.map_err(fail)?;
        record(
            c,
            AuditEntry {
                actor: Some(p.user_id),
                preview_of: p.preview_of,
                action: "company.created",
                target_type: "company",
                target_id: Some(id),
                data: json!({ "name": new.name, "client": as_client }),
                at: now,
            },
        )
        .await?;
        view_of(c, &p, id).await?.ok_or(ApiError::NotFound)
    })
    .await?;
    Ok((StatusCode::CREATED, Json(view)).into_response())
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct PatchCompanyBody {
    /// The company's `updated_at` as read; changed since answers `409 stale`.
    pub updated_at: DateTime<Utc>,
    pub name: Option<String>,
    /// An empty text clears it.
    pub website: Option<String>,
    pub location: Option<String>,
    pub country: Option<String>,
    /// The company's LinkedIn address; an empty text clears it.
    pub linkedin_url: Option<String>,
    /// The switchboard, as typed (`+91 20 4000 1234`); kept in international form. An empty
    /// text clears it; `422 invalid_phone` when it is not a number.
    pub phone: Option<String>,
    /// 1600 to 2100; `null` clears it.
    #[serde(default, deserialize_with = "crate::routes::milestones::present")]
    #[schema(value_type = Option<i16>)]
    pub founded_year: Option<Option<i16>>,
}

/// A switchboard as typed, in international form (`None`: cleared). Read in the company's
/// country, else India.
fn phone_of(raw: &str, country: Option<&str>) -> Result<Option<String>, ApiError> {
    let t = raw.trim();
    if t.is_empty() {
        return Ok(None);
    }
    domain::sales::phone::parse_phone(t, Some(country.unwrap_or("IN")))
        .map(|p| Some(p.e164))
        .map_err(|_| ApiError::Unprocessable("invalid_phone"))
}

#[utoipa::path(
    patch, path = "/api/companies/{id}", tag = "planning",
    security(("session" = [])),
    params(("id" = Uuid, Path)),
    request_body = PatchCompanyBody,
    responses((status = 200, body = CompanyView), (status = 404), (status = 409, description = "stale or name_taken"), (status = 422))
)]
async fn patch_one(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(id): Path<Uuid>,
    body: Result<Json<PatchCompanyBody>, JsonRejection>,
) -> Result<Json<CompanyView>, ApiError> {
    studio_side(&p)?;
    if p.preview_of.is_some() {
        return Err(ApiError::PreviewReadOnly);
    }
    let Json(b) = body.map_err(ApiError::bad_json)?;
    let name = b
        .name
        .as_deref()
        .map(clean_name)
        .transpose()?
        .map(str::to_string);
    let website = b
        .website
        .as_ref()
        .map(|_| short_text(&b.website, "invalid_website"))
        .transpose()?;
    let location = b
        .location
        .as_ref()
        .map(|_| short_text(&b.location, "invalid_location"))
        .transpose()?;
    let country = b
        .country
        .as_ref()
        .map(|_| country_of(&b.country))
        .transpose()?;
    let linkedin_url = b
        .linkedin_url
        .as_ref()
        .map(|_| short_text(&b.linkedin_url, "invalid_linkedin_url"))
        .transpose()?;
    if let Some(Some(y)) = b.founded_year
        && !(1600..=2100).contains(&y)
    {
        return Err(ApiError::Unprocessable("invalid_founded_year"));
    }
    let now = state.clock.now();
    let v = with_user(&state.db, p.user_id, async |c| {
        co::lock(c, id).await?;
        let before = view_of(c, &p, id).await?.ok_or(ApiError::NotFound)?;
        if before.updated_at != b.updated_at {
            return Err(ApiError::Conflict("stale"));
        }
        if let Some(n) = &name
            && *n != before.name
        {
            co::rename(c, id, n, now).await.map_err(fail)?;
        }
        if website.is_some() || location.is_some() || country.is_some() {
            co::set_details(
                c,
                id,
                website.clone().unwrap_or(before.website.clone()).as_deref(),
                location
                    .clone()
                    .unwrap_or(before.location.clone())
                    .as_deref(),
                country.clone().unwrap_or(before.country.clone()).as_deref(),
                now,
            )
            .await
            .map_err(fail)?;
        }
        if linkedin_url.is_some() || b.phone.is_some() || b.founded_year.is_some() {
            let phone = match &b.phone {
                Some(raw) => phone_of(
                    raw,
                    country.clone().unwrap_or(before.country.clone()).as_deref(),
                )?,
                None => before.phone.clone(),
            };
            co::set_facts(
                c,
                id,
                linkedin_url
                    .clone()
                    .unwrap_or(before.linkedin_url.clone())
                    .as_deref(),
                phone.as_deref(),
                b.founded_year.unwrap_or(before.founded_year),
                now,
            )
            .await
            .map_err(fail)?;
        }
        let after = view_of(c, &p, id).await?.ok_or(ApiError::NotFound)?;
        // Audited as create and merge are (review of the lead page, minor 8): the names of the
        // fields that changed, never their values.
        let fields = changed_fields(&before, &after);
        if !fields.is_empty() {
            record(
                c,
                AuditEntry {
                    actor: Some(p.user_id),
                    preview_of: p.preview_of,
                    action: "company.updated",
                    target_type: "company",
                    target_id: Some(id),
                    data: json!({ "fields": fields }),
                    at: now,
                },
            )
            .await?;
        }
        Ok(after)
    })
    .await?;
    Ok(Json(v))
}

/// The company's own fields an edit changed, in the form's order.
fn changed_fields(before: &CompanyView, after: &CompanyView) -> Vec<&'static str> {
    [
        ("name", before.name != after.name),
        ("website", before.website != after.website),
        ("location", before.location != after.location),
        ("country", before.country != after.country),
        ("linkedin_url", before.linkedin_url != after.linkedin_url),
        ("phone", before.phone != after.phone),
        ("founded_year", before.founded_year != after.founded_year),
    ]
    .into_iter()
    .filter_map(|(f, changed)| changed.then_some(f))
    .collect()
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct PatchSalesBody {
    pub updated_at: DateTime<Utc>,
    /// An empty text clears it.
    pub segment: Option<String>,
    pub sub_segment: Option<String>,
    pub notes: Option<String>,
}

#[utoipa::path(
    patch, path = "/api/companies/{id}/sales", tag = "planning",
    security(("session" = [])),
    params(("id" = Uuid, Path)),
    request_body = PatchSalesBody,
    responses((status = 200, body = CompanyView), (status = 404), (status = 409, description = "stale"), (status = 422))
)]
async fn patch_sales(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(id): Path<Uuid>,
    body: Result<Json<PatchSalesBody>, JsonRejection>,
) -> Result<Json<CompanyView>, ApiError> {
    studio_side(&p)?;
    if !sales_reader(&p) {
        return Err(ApiError::NotFound);
    }
    if p.preview_of.is_some() {
        return Err(ApiError::PreviewReadOnly);
    }
    let Json(b) = body.map_err(ApiError::bad_json)?;
    let segment = b
        .segment
        .as_ref()
        .map(|_| short_text(&b.segment, "invalid_segment"))
        .transpose()?;
    let sub_segment = b
        .sub_segment
        .as_ref()
        .map(|_| short_text(&b.sub_segment, "invalid_sub_segment"))
        .transpose()?;
    let notes = match &b.notes {
        None => None,
        Some(n) => Some(
            record::clean_text(n, NOTE_MAX_CHARS)
                .map_err(|Invalid| ApiError::Unprocessable("invalid_notes"))?,
        ),
    };
    let now = state.clock.now();
    let v = with_user(&state.db, p.user_id, async |c| {
        co::lock(c, id).await?;
        let before = view_of(c, &p, id).await?.ok_or(ApiError::NotFound)?;
        if before.updated_at != b.updated_at {
            return Err(ApiError::Conflict("stale"));
        }
        let was = before.sales.ok_or(ApiError::NotFound)?;
        co::set_sales(
            c,
            id,
            segment.clone().unwrap_or(was.segment).as_deref(),
            sub_segment.clone().unwrap_or(was.sub_segment).as_deref(),
            notes.clone().unwrap_or(was.notes).as_deref(),
            now,
        )
        .await
        .map_err(fail)?;
        view_of(c, &p, id).await?.ok_or(ApiError::NotFound)
    })
    .await?;
    Ok(Json(v))
}

// ---------------------------------------------------------------------------------------------
// People and projects
// ---------------------------------------------------------------------------------------------

/// One of the caller's own people at the company.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct CompanyPersonView {
    pub id: Uuid,
    pub name: String,
    pub job_title: Option<String>,
    /// The status's name (never its code).
    pub status_label: String,
    pub main_phone: Option<String>,
    pub follow_up_on: Option<NaiveDate>,
    /// The rep who owns the person; none: nobody yet.
    pub owner_name: Option<String>,
    /// The status's lane (`working`, `meeting`, `closed` ...); a late follow-up counts on `working`.
    pub lane: String,
    pub parked: bool,
}

/// Someone there who works with another rep: name, job title and their rep only.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct CompanyColleagueView {
    pub name: String,
    pub job_title: Option<String>,
    pub rep_name: Option<String>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct CompanyPeople {
    pub people: Vec<CompanyPersonView>,
    pub also_here: Vec<CompanyColleagueView>,
}

#[utoipa::path(
    get, path = "/api/companies/{id}/people", tag = "planning",
    security(("session" = [])),
    params(("id" = Uuid, Path)),
    responses((status = 200, body = CompanyPeople), (status = 404))
)]
async fn people(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(id): Path<Uuid>,
) -> Result<Json<CompanyPeople>, ApiError> {
    studio_side(&p)?;
    if !sales_reader(&p) {
        return Err(ApiError::NotFound);
    }
    let out = with_user(&state.db, p.user_id, async |c| {
        if co::get(c, id).await?.is_none() || !co::reaches_through_sales(c, id).await? {
            return Err(ApiError::NotFound);
        }
        let names = db::sales::people::status_names(c).await?;
        let mine =
            db::sales::crm::list::company_people_owned(c, domain::sales::ids::SalesCompanyId(id))
                .await?;
        let others = co::colleagues(c, id).await?;
        Ok::<_, ApiError>(CompanyPeople {
            people: mine
                .into_iter()
                .map(|x| CompanyPersonView {
                    id: x.id,
                    name: x.name,
                    job_title: x.job_title,
                    status_label: names.label(&x.status),
                    main_phone: x.main_phone,
                    follow_up_on: x.follow_up_on,
                    owner_name: x.owner_name,
                    lane: x.lane,
                    parked: x.parked,
                })
                .collect(),
            also_here: others
                .into_iter()
                .map(|x| CompanyColleagueView {
                    name: x.name,
                    job_title: x.job_title,
                    rep_name: x.rep_name,
                })
                .collect(),
        })
    })
    .await?;
    Ok(Json(out))
}

/// A project of the company. A studio reader gets its id and code (to open it); a sales reader
/// with no project rights gets the name, stage and delivery date only.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct CompanyProjectView {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<Uuid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    pub name: String,
    /// `setting_up`, `in_production` or `delivered`.
    pub state: String,
    pub delivery_on: Option<NaiveDate>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct CompanyProjects {
    pub projects: Vec<CompanyProjectView>,
}

#[utoipa::path(
    get, path = "/api/companies/{id}/projects", tag = "planning",
    security(("session" = [])),
    params(("id" = Uuid, Path)),
    responses((status = 200, body = CompanyProjects), (status = 404))
)]
async fn projects(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(id): Path<Uuid>,
) -> Result<Json<CompanyProjects>, ApiError> {
    studio_side(&p)?;
    let out = with_user(&state.db, p.user_id, async |c| {
        if co::get(c, id).await?.is_none() {
            return Err(ApiError::NotFound);
        }
        if studio_project_reader(&p) {
            let rows = db::companies::projects_for_studio(c, id).await?;
            return Ok(rows
                .into_iter()
                .filter(|r| can(&p, Cap::ProjectView, Some(ProjectId(r.project_id))))
                .map(|r| CompanyProjectView {
                    id: Some(r.project_id),
                    code: r.code,
                    name: r.name,
                    state: r.state,
                    delivery_on: r.delivery_on,
                })
                .collect::<Vec<_>>());
        }
        if !sales_reader(&p) {
            return Err(ApiError::NotFound);
        }
        Ok(co::projects_for_sales(c, id)
            .await?
            .into_iter()
            .map(|r| CompanyProjectView {
                id: None,
                code: None,
                name: r.name,
                state: r.state,
                delivery_on: r.delivery_on,
            })
            .collect())
    })
    .await?;
    Ok(Json(CompanyProjects { projects: out }))
}

// ---------------------------------------------------------------------------------------------
// Duplicates and merging
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct DuplicateGroup {
    /// The shared name, as the first company of the group writes it.
    pub name: String,
    pub companies: Vec<CompanyItem>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct Duplicates {
    pub groups: Vec<DuplicateGroup>,
}

#[utoipa::path(
    get, path = "/api/companies/duplicates", tag = "planning",
    security(("session" = [])),
    responses((status = 200, body = Duplicates), (status = 404))
)]
async fn duplicates(
    State(state): State<AppState>,
    Authed(p): Authed,
) -> Result<Json<Duplicates>, ApiError> {
    studio_side(&p)?;
    if !(can(&p, Cap::SalesSeeAll, None) || can(&p, Cap::UsersManage, None)) {
        return Err(ApiError::NotFound);
    }
    let groups = with_user(&state.db, p.user_id, async |c| {
        let mut out = Vec::new();
        for (_, ids) in co::duplicates(c).await? {
            let mut companies = Vec::new();
            for id in ids {
                if let Some((x, _)) = co::get(c, id).await? {
                    companies.push(CompanyItem {
                        id: x.id,
                        name: x.name,
                        client_since: x.client_since,
                        location: x.location,
                        country: x.country,
                        rep_count: None,
                        people_count: None,
                    });
                }
            }
            if companies.len() > 1 {
                out.push(DuplicateGroup {
                    name: companies[0].name.clone(),
                    companies,
                });
            }
        }
        Ok::<_, ApiError>(out)
    })
    .await?;
    Ok(Json(Duplicates { groups }))
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct MergeBody {
    /// The company that goes: its people, projects and sign-in people move to this one.
    pub remove_id: Uuid,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct Merged {
    pub moved_people: i32,
}

#[utoipa::path(
    post, path = "/api/companies/{id}/merge", tag = "planning",
    security(("session" = [])),
    params(("id" = Uuid, Path)),
    request_body = MergeBody,
    responses((status = 200, body = Merged), (status = 404), (status = 409, description = "name_taken"), (status = 422))
)]
async fn merge(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(id): Path<Uuid>,
    body: Result<Json<MergeBody>, JsonRejection>,
) -> Result<Json<Merged>, ApiError> {
    studio_side(&p)?;
    if !(can(&p, Cap::SalesSeeAll, None) || can(&p, Cap::UsersManage, None)) {
        return Err(ApiError::NotFound);
    }
    if p.preview_of.is_some() {
        return Err(ApiError::PreviewReadOnly);
    }
    let Json(b) = body.map_err(ApiError::bad_json)?;
    if b.remove_id == id {
        return Err(ApiError::Unprocessable("same_company"));
    }
    let now = state.clock.now();
    let moved = with_user(&state.db, p.user_id, async |c| {
        co::merge(c, id, b.remove_id, now).await.map_err(fail)
    })
    .await?;
    Ok(Json(Merged {
        moved_people: moved,
    }))
}

/// This module's slice of the OpenAPI contract (merged in `crate::openapi`).
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(
        list,
        create,
        get_one,
        patch_one,
        patch_sales,
        people,
        projects,
        duplicates,
        merge
    ),
    components(schemas(
        CompanyItem,
        CompaniesPage,
        CompanySalesView,
        CompanyCan,
        CompanyView,
        CreateCompany,
        PatchCompanyBody,
        PatchSalesBody,
        CompanyPersonView,
        CompanyColleagueView,
        CompanyPeople,
        CompanyProjectView,
        CompanyProjects,
        DuplicateGroup,
        Duplicates,
        MergeBody,
        Merged
    ))
)]
pub struct Doc;
