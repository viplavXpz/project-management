//! People, companies, statuses, assignment and the wrap-up. Owner: lane A. Path prefixes:
//! `/api/sales/people`, `/api/sales/companies`, `/api/sales/statuses`, `/api/sales/assign`.
//!
//! - A rep sees only what they own; anything else answers `404`, and the check comes before the
//!   body is read, so a body never tells a rep that a record exists.
//! - "Already exists": `409 { error: "duplicate", code: "duplicate", id }` for the caller's own
//!   record; `409 { error: "with_sales_team", code: "with_sales_team" }` for anyone else's, with
//!   no id and no name.
//! - Refusals carry the code under both `error` (the portal's style) and `code`.

use std::collections::HashMap;

use axum::{
    Json, Router,
    extract::{
        Path, Query, RawQuery, State,
        rejection::{JsonRejection, QueryRejection},
    },
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, patch, post},
};
use chrono::{DateTime, NaiveDate, NaiveTime, Utc};
use db::sales::booked::with_booked;
use db::sales::crm::list;
use db::sales::crm::status::StatusFail;
use db::sales::crm::wrapup::{self as db_wrapup, WrapUpFail};
use db::sales::crm::write::{
    self, Actor, CompanyChange, CompanyPatch, CompanyRef, CreateError, NewCompany, NewPerson,
    PatchError, PersonPatch, PhoneError,
};
use db::sales::people::{self, CompanyRow, PersonRow, PhoneRow};
use db::sales::table::{Ctx, TableQuery, query as table_query};
use db::sales::timeline;
use db::tx::with_user;
use domain::can::can;
use domain::capability::Cap;
use domain::ids::{StudioId, UserId};
use domain::principal::Principal;
use domain::sales::crm::record::{
    self, Invalid, MAX_PHONES, NOTE_MAX_CHARS, PhoneInput, TEXT_MAX_CHARS,
};
use domain::sales::ids::{SalesCompanyId, SalesPersonId};
use domain::sales::settings::{LostReasonsKey, WaitingForKey};
use domain::sales::status::{Lane, SetStatus, StatusError, StatusNames, messages};
use domain::sales::table::Table;
use domain::sales::timeline::{EntryKind, named_summary};
use domain::sales::wrapup::WrapUp;
use serde::{Deserialize, Serialize};
use serde_json::json;
use uuid::Uuid;

use super::SalesUser;
use crate::{AppState, error::ApiError};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/sales/people", get(list_people).post(create_person))
        .route("/api/sales/people/countries", get(countries))
        .route(
            "/api/sales/people/{id}",
            get(get_person).patch(patch_person),
        )
        .route("/api/sales/people/{id}/phones", post(add_phone))
        .route(
            "/api/sales/people/{id}/phones/{phone_id}",
            patch(update_phone).delete(delete_phone),
        )
        .route("/api/sales/people/{id}/status", post(set_status))
        .route("/api/sales/people/{id}/timeline", get(timeline_page))
        .route("/api/sales/people/{id}/notes", post(add_note))
        .route(
            "/api/sales/timeline/{entry_id}",
            patch(edit_entry).delete(delete_entry),
        )
        .route("/api/sales/people/{id}/wrap-up", post(wrap_up))
        .route(
            "/api/sales/companies",
            get(list_companies).post(create_company),
        )
        .route(
            "/api/sales/companies/{id}",
            get(get_company).patch(patch_company),
        )
        .route("/api/sales/assign", post(assign))
        .route("/api/sales/statuses", get(statuses))
}

// ---------------------------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------------------------

/// A refusal with a body of its own, or one of the portal's standard errors.
pub(super) enum Fail {
    Api(ApiError),
    Coded(StatusCode, serde_json::Value),
}

impl From<sqlx::Error> for Fail {
    fn from(e: sqlx::Error) -> Self {
        Fail::Api(ApiError::from(e))
    }
}

impl From<ApiError> for Fail {
    fn from(e: ApiError) -> Self {
        Fail::Api(e)
    }
}

impl IntoResponse for Fail {
    fn into_response(self) -> Response {
        match self {
            Fail::Api(e) => e.into_response(),
            Fail::Coded(status, body) => (status, Json(body)).into_response(),
        }
    }
}

pub(super) fn coded(status: StatusCode, code: &'static str) -> Fail {
    Fail::Coded(status, json!({ "error": code, "code": code }))
}

pub(super) fn unprocessable(code: &'static str) -> Fail {
    coded(StatusCode::UNPROCESSABLE_ENTITY, code)
}

/// A refusal with the plain-words sentence the web shows (`message`).
pub(super) fn coded_msg(status: StatusCode, code: &str, message: &str) -> Fail {
    Fail::Coded(
        status,
        json!({ "error": code, "code": code, "message": message }),
    )
}

pub(super) fn unprocessable_msg(code: &str, message: &str) -> Fail {
    coded_msg(StatusCode::UNPROCESSABLE_ENTITY, code, message)
}

pub(super) fn not_found() -> Fail {
    Fail::Api(ApiError::NotFound)
}

fn create_fail(e: CreateError) -> Fail {
    match e {
        CreateError::NotFound => not_found(),
        CreateError::Duplicate(id) => Fail::Coded(
            StatusCode::CONFLICT,
            json!({ "error": "duplicate", "code": "duplicate", "id": id }),
        ),
        CreateError::WithSalesTeam => coded(StatusCode::CONFLICT, "with_sales_team"),
        CreateError::Similar(id, name) => Fail::Coded(
            StatusCode::CONFLICT,
            json!({ "error": "similar", "code": "similar", "id": id, "name": name }),
        ),
        CreateError::Db(d) => d.into(),
    }
}

fn patch_fail(e: PatchError) -> Fail {
    match e {
        PatchError::NotFound => not_found(),
        PatchError::Stale => coded(StatusCode::CONFLICT, "stale"),
        PatchError::CompanyNotFound | PatchError::ListNotFound => not_found(),
        PatchError::WithSalesTeam => coded(StatusCode::CONFLICT, "with_sales_team"),
        PatchError::NameTaken => coded(StatusCode::CONFLICT, "name_taken"),
        PatchError::FollowUpRequired => unprocessable_msg(
            "follow_up_date_required",
            "This status needs a next action day.",
        ),
        PatchError::LeadClosed => unprocessable("lead_closed"),
        PatchError::LeadParked => unprocessable("lead_parked"),
        PatchError::Db(d) => d.into(),
    }
}

fn phone_fail(e: PhoneError) -> Fail {
    match e {
        PhoneError::NotFound => not_found(),
        PhoneError::Exists => coded(StatusCode::CONFLICT, "phone_exists"),
        PhoneError::Duplicate(id) => Fail::Coded(
            StatusCode::CONFLICT,
            json!({ "error": "duplicate", "code": "duplicate", "id": id }),
        ),
        PhoneError::WithSalesTeam => coded(StatusCode::CONFLICT, "with_sales_team"),
        PhoneError::NotMobile => unprocessable("not_a_mobile"),
        PhoneError::Db(d) => d.into(),
    }
}

pub(super) fn status_fail(e: StatusFail) -> Fail {
    match e {
        StatusFail::NotFound => not_found(),
        StatusFail::Status(StatusError::UnknownStatus) => status_gone(),
        StatusFail::Status(s) => unprocessable_msg(s.code(), status_sentence(s.code())),
        StatusFail::ReasonRequired => {
            unprocessable_msg("reason_required", "Choose why it is not going ahead.")
        }
        StatusFail::Db(d) => d.into(),
    }
}

fn wrap_up_fail(e: WrapUpFail) -> Fail {
    match e {
        WrapUpFail::NotFound => not_found(),
        WrapUpFail::AlreadyWrappedUp => coded(StatusCode::CONFLICT, "already_wrapped_up"),
        WrapUpFail::Plan(p) => unprocessable(p.code()),
        WrapUpFail::Status(s) => status_fail(s),
        WrapUpFail::CallRequired => unprocessable("call_required"),
        WrapUpFail::NumberRequired => unprocessable("number_required"),
        WrapUpFail::Db(d) => d.into(),
    }
}

fn status_sentence(code: &str) -> &'static str {
    match code {
        "follow_up_date_required" => "This status needs a next action day.",
        "meeting_time_required" => "A meeting needs a time.",
        "onboard_instead" => "Company onboarded is set by onboarding the company.",
        "email_required" => domain::sales::email::EMAIL_REQUIRED,
        "invalid_email" => domain::sales::email::INVALID_EMAIL,
        _ => "That change could not be made.",
    }
}

/// A save naming a status that was removed since the form was opened.
pub(super) fn status_gone() -> Fail {
    Fail::Coded(
        StatusCode::UNPROCESSABLE_ENTITY,
        json!({ "error": "status_gone", "code": "status_gone", "message": messages::STATUS_GONE }),
    )
}

pub(super) fn json_body<T>(body: Result<Json<T>, JsonRejection>) -> Result<T, Fail> {
    body.map(|Json(b)| b)
        .map_err(|e| Fail::Api(ApiError::bad_json(e)))
}

fn query_of<T>(q: Result<Query<T>, QueryRejection>) -> Result<T, Fail> {
    q.map(|Query(q)| q)
        .map_err(|e| Fail::Api(ApiError::from_serde_message(&e.body_text())))
}

pub(crate) fn actor_of(p: &Principal) -> Actor {
    Actor {
        user: p.user_id,
        studio: p.studio_id,
        sees_all: can(p, Cap::SalesSeeAll, None),
    }
}

// ---------------------------------------------------------------------------------------------
// Shapes
// ---------------------------------------------------------------------------------------------

/// One row of the People list.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct PersonListItem {
    pub id: Uuid,
    pub name: String,
    pub job_title: Option<String>,
    pub company_id: Option<Uuid>,
    pub company_name: Option<String>,
    /// The status's key.
    pub status: String,
    /// The status's shown code.
    pub status_code: String,
    /// The status's name.
    pub status_label: String,
    pub lane: String,
    pub follow_up_on: Option<NaiveDate>,
    pub follow_up_time: Option<NaiveTime>,
    /// The next action (`call`, `email`, `whatsapp`; none is a call) and what we are waiting for
    /// (CRM feedback, 14 Dec).
    pub follow_up_action: Option<String>,
    pub waiting_for: Option<String>,
    pub main_phone: Option<String>,
    pub country: Option<String>,
    pub time_zone: Option<String>,
    pub tries: i32,
    pub parked: bool,
    pub last_activity_at: Option<DateTime<Utc>>,
    /// Only for callers who hold `sales.see_all`.
    pub owner_id: Option<Uuid>,
    /// Only for callers who hold `sales.see_all`.
    pub owner_name: Option<String>,
    /// The rep who booked the meeting, when the lead went to the closer. Only for callers who
    /// hold `sales.see_all`.
    pub sdr_id: Option<Uuid>,
    /// Only for callers who hold `sales.see_all`.
    pub sdr_name: Option<String>,
    // The table's columns (all optional: an older client ignores them).
    /// Send back with a save of the person.
    pub updated_at: Option<DateTime<Utc>>,
    /// The first line of the newest note or wrap-up remark.
    pub last_note: Option<String>,
    pub last_note_at: Option<DateTime<Utc>>,
    pub last_call_at: Option<DateTime<Utc>>,
    /// Emails sent to them, meeting reminders aside; the latest one's time, sender and subject.
    pub emails_sent: Option<i64>,
    pub last_email_at: Option<DateTime<Utc>>,
    pub last_email_from: Option<String>,
    pub last_email_subject: Option<String>,
    /// The person's own clock now, "11:20" (24-hour).
    pub local_time: Option<String>,
    pub inside_hours: Option<bool>,
    pub email: Option<String>,
    pub linkedin_url: Option<String>,
    pub location: Option<String>,
    pub list_id: Option<Uuid>,
    pub list_name: Option<String>,
    pub data_source: Option<String>,
    pub added_at: Option<DateTime<Utc>>,
    pub parked_at: Option<DateTime<Utc>>,
    pub do_not_contact: Option<bool>,
    pub whatsapp_opt_out: Option<bool>,
    pub email_opt_out: Option<bool>,
    /// India or International (22 Dec 2026).
    pub market: Option<domain::sales::market::Market>,
    /// False: the lead's country or number does not fit its market (flagged, never moved).
    pub market_fit: Option<bool>,
    /// The caller booked this lead and it is no longer theirs: it may be read, not changed.
    pub read_only: bool,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct PersonPage {
    pub items: Vec<PersonListItem>,
    pub next_cursor: Option<String>,
    /// Rows the caller may see, no search and no filter. Only on the first page (no cursor).
    pub total: Option<i64>,
    /// Rows after the search, `f` and the old parameters. Only on the first page.
    pub matching: Option<i64>,
    /// The studio's try limit, for "2 of 5".
    pub tries_max: Option<u8>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct PhoneView {
    pub id: Uuid,
    pub e164: String,
    pub is_main: bool,
    pub valid: bool,
    pub raw: Option<String>,
}

impl From<PhoneRow> for PhoneView {
    fn from(p: PhoneRow) -> Self {
        PhoneView {
            id: p.id,
            e164: p.e164,
            is_main: p.is_main,
            valid: p.valid,
            raw: p.raw,
        }
    }
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ColleagueView {
    pub id: Uuid,
    pub name: String,
    pub job_title: Option<String>,
    /// The status's key.
    pub status: String,
    /// The status's shown code.
    pub status_code: String,
    /// The status's name.
    pub status_label: String,
    pub main_phone: Option<String>,
    /// The person's next follow-up day (the company page shows it on each row).
    pub follow_up_on: Option<NaiveDate>,
    /// Their rep's name, on the lead page's company block (null: nobody yet, or not sent).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub owner_name: Option<String>,
}

fn colleague_of(c: list::Colleague, names: &StatusNames) -> ColleagueView {
    ColleagueView {
        id: c.id,
        name: c.name,
        job_title: c.job_title,
        status_code: names.code(&c.status),
        status_label: names.label(&c.status),
        status: c.status,
        main_phone: c.main_phone,
        follow_up_on: c.follow_up_on,
        owner_name: None,
    }
}

fn colleague_owned(c: list::CompanyPersonRow, names: &StatusNames) -> ColleagueView {
    ColleagueView {
        id: c.id,
        name: c.name,
        job_title: c.job_title,
        status_code: names.code(&c.status),
        status_label: names.label(&c.status),
        status: c.status,
        main_phone: c.main_phone,
        follow_up_on: c.follow_up_on,
        owner_name: c.owner_name,
    }
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct PersonCounts {
    pub calls: i64,
}

/// The newest note or wrap-up remark of a person.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct LastNoteView {
    pub text: String,
    pub at: DateTime<Utc>,
    /// Who wrote it; null for the tool's own (an import).
    pub by: Option<String>,
}

/// The lead's newest call, for the brief's "Last call": "No answer · yesterday 17:40".
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct LastCallView {
    pub at: DateTime<Utc>,
    /// The rep said it was answered (a wrap-up); null for a call with no wrap-up.
    pub connected: Option<bool>,
    /// The call's own result (`answered`, `no_answer`, `busy`, ...), when it rang through us.
    pub result: Option<String>,
    /// Seconds talked, when known.
    pub talk_s: Option<i32>,
    /// `in` or `out`, when it rang through us.
    pub direction: Option<String>,
    /// The status it left the lead in, by name.
    pub outcome: Option<String>,
}

/// One thing sent to the lead, for the brief's "Sent" line.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct SentView {
    pub at: DateTime<Utc>,
    /// `email` or `whatsapp`.
    pub channel: String,
    /// "Brochure (Studio reel)", "Email · Brochure.pdf", a template's name, "“Subject”",
    /// "Message".
    pub what: String,
    pub brochure: bool,
    /// The template's files an email carried (since 17 Dec).
    pub files: Vec<String>,
}

/// One of the studio's projects for the company, as sales sees it (name, stage, delivery).
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct LeadProjectView {
    pub name: String,
    /// `setting_up`, `in_production` or `delivered`.
    pub state: String,
    pub delivery_on: Option<NaiveDate>,
}

/// The lead's company on the brief: who they are, client or prospect, Apollo's free facts and
/// what the studio made for them.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct LeadCompanyView {
    pub id: Uuid,
    pub name: String,
    /// When it became a client (its first project); null: a prospect.
    pub client_since: Option<DateTime<Utc>>,
    pub website: Option<String>,
    pub location: Option<String>,
    pub country: Option<String>,
    /// The sales part's industry words, as typed (sales readers only).
    pub segment: Option<String>,
    pub sub_segment: Option<String>,
    /// The industry in a few words from Apollo's NAICS/SIC codes, when known.
    pub industry: Option<String>,
    pub linkedin_url: Option<String>,
    pub phone: Option<String>,
    pub founded_year: Option<i16>,
    /// The newest three of the studio's projects for it, as sales may see them.
    pub projects: Vec<LeadProjectView>,
    /// How many projects there are in all.
    pub project_count: i64,
    /// The other reps' people there: name, job title and rep only.
    pub also_here: Vec<AlsoHereView>,
}

/// The person page.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct PersonDetail {
    pub id: Uuid,
    pub name: String,
    pub job_title: Option<String>,
    pub company_id: Option<Uuid>,
    pub company_name: Option<String>,
    /// The status's key.
    pub status: String,
    /// The status's shown code.
    pub status_code: String,
    /// The status's name.
    pub status_label: String,
    /// The newest note or wrap-up remark.
    pub last_note: Option<LastNoteView>,
    /// The studio's try limit (the retry rule), for "2 of 5".
    pub tries_max: u8,
    /// The booked meeting (`/api/sales/meetings/{id}` moves or cancels it).
    pub meeting_id: Option<Uuid>,
    pub lane: String,
    pub follow_up_on: Option<NaiveDate>,
    pub follow_up_time: Option<NaiveTime>,
    /// The next action (`call`, `email`, `whatsapp`; none is a call) and what we are waiting for
    /// (CRM feedback, 14 Dec).
    pub follow_up_action: Option<String>,
    pub waiting_for: Option<String>,
    pub main_phone: Option<String>,
    pub country: Option<String>,
    pub time_zone: Option<String>,
    pub tries: i32,
    pub parked: bool,
    pub last_activity_at: Option<DateTime<Utc>>,
    pub owner_id: Option<Uuid>,
    pub owner_name: Option<String>,
    /// The rep who booked the meeting, when the lead went to the closer (shown to everyone who
    /// sees the person).
    pub sdr_id: Option<Uuid>,
    pub sdr_name: Option<String>,
    pub email: Option<String>,
    pub linkedin_url: Option<String>,
    pub location: Option<String>,
    pub meeting_at: Option<DateTime<Utc>>,
    pub meeting_remarks: Option<String>,
    pub lost_reason: Option<String>,
    pub do_not_contact: bool,
    pub whatsapp_opt_out: bool,
    pub email_opt_out: bool,
    pub email_bounced: bool,
    pub lead_date: Option<NaiveDate>,
    pub data_source: Option<String>,
    pub lead_category: Option<String>,
    pub list_id: Option<Uuid>,
    pub list_name: Option<String>,
    /// Send back with an edit: a changed person answers `409 stale`.
    pub updated_at: DateTime<Utc>,
    /// The numbers a rep may see: never a landline, toll-free or company number (kept, hidden:
    /// the owner, 23 Dec).
    pub phones: Vec<PhoneView>,
    /// How many such hidden numbers the lead has.
    pub hidden_phones: u32,
    pub colleagues: Vec<ColleagueView>,
    pub counts: PersonCounts,
    /// The switched-on email template named "Brochure", for "Email the brochure" (17 Dec: the
    /// brochure is an email template with its PDF); null when there is none.
    pub brochure_template_id: Option<Uuid>,
    /// "Find numbers and emails" (Apollo): `waiting` ("Number on its way from Apollo") or `none`
    /// ("Apollo found no number": nothing came within 24 hours and the lead still has no valid
    /// number); null otherwise.
    pub apollo_number: Option<String>,
    /// Someone who rang us, not yet a lead (waits in the Inbox): taking away their last number
    /// does not close them.
    pub unknown_caller: bool,
    /// Only in the answer to a status change: the lead has no mobile number, so the change closed
    /// it as No number found. False everywhere else.
    pub closed_no_mobile: bool,
    /// The person's own one-line summary (Apollo's headline).
    pub headline: Option<String>,
    /// When the lead was added here.
    pub added_at: DateTime<Utc>,
    /// The newest call, for the brief.
    pub last_call: Option<LastCallView>,
    /// The newest things sent to the lead (at most 3), for the brief.
    pub sent: Vec<SentView>,
    /// The company, for the brief; null without one (or one the caller may not see).
    pub company: Option<LeadCompanyView>,
    /// The caller booked this lead and it is no longer theirs: it may be read, not changed.
    pub read_only: bool,
    /// India or International (22 Dec 2026): set when the lead arrived, changed only by the
    /// sales manager or an Admin.
    pub market: domain::sales::market::Market,
    /// False: the lead's country or number does not fit its market (flagged, never moved).
    pub market_fit: bool,
    /// The lead's own time zone (IANA), by Today's rule: the zone stored on the lead, else the
    /// area code's in the US, Canada and Australia, else the country's (the lead's, else its
    /// main number's) main zone, else India.
    pub zone: String,
    /// Outside 9:00 to 19:00 in `zone`: when a call may go (Call asks first until then), as on
    /// Today. Null inside calling hours.
    pub calls_from: Option<DateTime<Utc>>,
    /// A reply waiting for an answer (WhatsApp or email, as Today's Replied lists it): the
    /// channel of the newest (`whatsapp` or `email`), when it came, and its first words. The lead
    /// page's banner says it; its Done is the Inbox's (`POST /api/sales/inbox/{id}/done` with
    /// `seen_at` = `replied_at`; audit 23 Dec). Null when nothing waits.
    pub replied_on: Option<String>,
    pub replied_at: Option<DateTime<Utc>>,
    pub reply_preview: Option<String>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct IdResponse {
    pub id: Uuid,
}

/// The names of owners, for callers who see every owner.
pub(super) async fn owner_names(
    c: &mut sqlx::PgConnection,
    p: &Principal,
) -> Result<HashMap<Uuid, String>, sqlx::Error> {
    if !can(p, Cap::SalesSeeAll, None) {
        return Ok(HashMap::new());
    }
    let reps = db::sales::access::sales_reps(c, p.studio_id).await?;
    Ok(reps
        .into_iter()
        .map(|r| (r.user_id.as_uuid(), r.name))
        .collect())
}

async fn person_detail(
    c: &mut sqlx::PgConnection,
    p: &Principal,
    id: SalesPersonId,
    now: DateTime<Utc>,
) -> Result<Option<PersonDetail>, sqlx::Error> {
    let Some(row) = people::person(c, id).await? else {
        return Ok(None);
    };
    let phones = people::phones(c, id).await?;
    let extras = list::person_extras(c, id).await?;
    let colleagues = match row.company_id {
        Some(co) => list::company_people_owned(c, SalesCompanyId(co))
            .await?
            .into_iter()
            .filter(|x| x.id != id.as_uuid())
            .collect(),
        None => Vec::new(),
    };
    let names = owner_names(c, p).await?;
    let sdr_name = match row.sdr_id {
        Some(s) => actor_names(c, &[s]).await?.remove(&s),
        None => None,
    };
    let mut detail = detail_of(&row, phones, extras, &names, can(p, Cap::SalesSeeAll, None));
    detail.sdr_name = sdr_name;
    let names = people::status_names(c).await?;
    detail.status_code = names.code(&row.status);
    detail.status_label = names.label(&row.status);
    detail.colleagues = colleagues
        .into_iter()
        .map(|x| colleague_owned(x, &names))
        .collect();
    detail.last_note = list::last_notes(c, &[row.id])
        .await?
        .remove(&row.id)
        .map(|n| LastNoteView {
            text: n.text,
            at: n.at,
            by: n.by,
        });
    let (rule, _) = db::sales::day::retry::rule_and_hours(c, StudioId(row.studio_id)).await?;
    detail.tries_max = rule.max_tries;
    detail.meeting_id = list::booked_meeting(c, id, now).await?;
    detail.brochure_template_id = db::sales::google::templates::brochure_template_id(c).await?;
    detail.apollo_number =
        db::sales::imports::apollo_fetch::number_wait(c, id.as_uuid(), now).await?;
    detail.unknown_caller =
        sqlx::query_scalar("select unknown_caller from app.sales_people where id = $1")
            .bind(id.as_uuid())
            .fetch_optional(&mut *c)
            .await?
            .unwrap_or(false);
    detail.last_call = list::last_call(c, id).await?.map(|k| LastCallView {
        at: k.at,
        connected: k.connected,
        result: k.result,
        talk_s: k.talk_s,
        direction: k.direction,
        outcome: k.outcome,
    });
    detail.sent = list::recent_sends(c, id, 3)
        .await?
        .into_iter()
        .map(|x| SentView {
            at: x.at,
            what: domain::sales::crm::brief::sent_what(&x.kind, &x.summary, x.brochure, &x.files),
            channel: x.kind,
            brochure: x.brochure,
            files: x.files,
        })
        .collect();
    if let Some(co) = row.company_id {
        detail.company = lead_company(c, SalesCompanyId(co)).await?;
    }
    // The flag by the Leads table's SQL: the company's country when the lead has none, and only
    // a valid main number.
    if let Some(fits) = db::sales::markets::person_fits(c, id).await? {
        detail.market_fit = fits;
    }
    let zone = domain::sales::day::lead_zone(
        row.time_zone.as_deref(),
        row.country.as_deref(),
        detail
            .phones
            .iter()
            .find(|ph| ph.is_main)
            .map(|ph| ph.e164.as_str()),
    );
    detail.zone = zone.name().to_string();
    detail.calls_from =
        if db::sales::day::today::calling_hours_kept(c, StudioId(row.studio_id)).await? {
            domain::sales::day::today::calls_from(now, zone)
        } else {
            None
        };
    Ok(Some(detail))
}

/// The brief's company block. `None` when the caller may not see the company.
async fn lead_company(
    c: &mut sqlx::PgConnection,
    id: SalesCompanyId,
) -> Result<Option<LeadCompanyView>, sqlx::Error> {
    let Some(row) = people::company(c, id).await? else {
        return Ok(None);
    };
    let facts = list::company_facts(c, id).await?;
    let projects = db::companies::projects_for_sales(c, id.as_uuid()).await?;
    let also_here = db::companies::colleagues(c, id.as_uuid()).await?;
    let (linkedin_url, phone, founded_year, naics, sic) = facts
        .map(|f| {
            (
                f.linkedin_url,
                f.phone,
                f.founded_year,
                f.naics_code,
                f.sic_code,
            )
        })
        .unwrap_or_default();
    Ok(Some(LeadCompanyView {
        id: row.id,
        name: row.name,
        client_since: row.client_since,
        website: row.website,
        location: row.location,
        country: row.country,
        segment: row.segment,
        sub_segment: row.sub_segment,
        industry: domain::sales::crm::industry::industry_label(naics.as_deref(), sic.as_deref())
            .map(str::to_string),
        linkedin_url,
        phone,
        founded_year,
        project_count: projects.len() as i64,
        projects: projects
            .into_iter()
            .take(3)
            .map(|p| LeadProjectView {
                name: p.name,
                state: p.state,
                delivery_on: p.delivery_on,
            })
            .collect(),
        also_here: also_here
            .into_iter()
            .map(|x| AlsoHereView {
                name: x.name,
                job_title: x.job_title,
                rep_name: x.rep_name,
            })
            .collect(),
    }))
}

fn detail_of(
    row: &PersonRow,
    phones: Vec<PhoneRow>,
    extras: Option<list::PersonExtras>,
    names: &HashMap<Uuid, String>,
    see_all: bool,
) -> PersonDetail {
    let main_phone = phones.iter().find(|p| p.is_main).map(|p| p.e164.clone());
    let main_phone_of = phones
        .iter()
        .find(|p| p.is_main && p.callable())
        .map(|p| p.e164.clone());
    let hidden_phones = phones.iter().filter(|p| p.hidden()).count() as u32;
    let reply = reply_of(row);
    let (company_name, list_name, calls, headline, added_at) = extras
        .map(|e| {
            (
                e.company_name,
                e.list_name,
                e.calls,
                e.headline,
                e.created_at,
            )
        })
        .unwrap_or((None, None, 0, None, row.created_at));
    PersonDetail {
        id: row.id,
        name: row.name.clone(),
        job_title: row.job_title.clone(),
        company_id: row.company_id,
        company_name,
        status: row.status.clone(),
        status_code: row.status.clone(),
        status_label: String::new(),
        last_note: None,
        tries_max: 0,
        meeting_id: None,
        lane: row.lane.clone(),
        follow_up_on: row.follow_up_on,
        follow_up_time: row.follow_up_time,
        follow_up_action: row.follow_up_action.clone(),
        waiting_for: row.waiting_for.clone(),
        main_phone,
        country: row.country.clone(),
        time_zone: row.time_zone.clone(),
        tries: row.tries,
        parked: row.parked_at.is_some(),
        last_activity_at: row.last_activity_at,
        owner_id: see_all.then_some(row.owner_id).flatten(),
        owner_name: row.owner_id.and_then(|o| names.get(&o).cloned()),
        sdr_id: row.sdr_id,
        sdr_name: None,
        email: row.email.clone(),
        linkedin_url: row.linkedin_url.clone(),
        location: row.location.clone(),
        meeting_at: row.meeting_at,
        meeting_remarks: row.meeting_remarks.clone(),
        lost_reason: row.lost_reason.clone(),
        do_not_contact: row.do_not_contact,
        whatsapp_opt_out: row.whatsapp_opt_out,
        email_opt_out: row.email_opt_out,
        email_bounced: row.email_bounced,
        lead_date: row.lead_date,
        data_source: row.data_source.clone(),
        lead_category: row.lead_category.clone(),
        list_id: row.list_id,
        list_name,
        updated_at: row.updated_at,
        phones: phones
            .into_iter()
            .filter(|p| !p.hidden())
            .map(Into::into)
            .collect(),
        hidden_phones,
        colleagues: Vec::new(),
        counts: PersonCounts { calls },
        brochure_template_id: None,
        apollo_number: None,
        unknown_caller: false,
        closed_no_mobile: false,
        headline,
        added_at,
        last_call: None,
        sent: Vec::new(),
        company: None,
        read_only: false,
        market: domain::sales::market::Market::parse(&row.market)
            .unwrap_or(domain::sales::market::Market::India),
        market_fit: domain::sales::market::fits(
            domain::sales::market::Market::parse(&row.market)
                .unwrap_or(domain::sales::market::Market::India),
            row.country.as_deref(),
            main_phone_of.as_deref(),
        ),
        zone: String::new(),
        calls_from: None,
        replied_on: reply.map(|(wa, _)| if wa { "whatsapp" } else { "email" }.to_string()),
        replied_at: reply.map(|(_, at)| at),
        reply_preview: reply.and(row.needs_preview.clone()),
    }
}

/// The newest reply waiting on `row` (WhatsApp or email; a missed call is not a reply): whether it
/// came on WhatsApp, and when. As Today's Replied section reads it.
fn reply_of(row: &PersonRow) -> Option<(bool, DateTime<Utc>)> {
    let wa = row
        .needs_whatsapp_at
        .map(|first| row.needs_whatsapp_last_at.unwrap_or(first));
    let mail = row
        .needs_email_at
        .map(|first| row.needs_email_last_at.unwrap_or(first));
    match (wa, mail) {
        (Some(w), Some(m)) => Some(if w >= m { (true, w) } else { (false, m) }),
        (Some(w), None) => Some((true, w)),
        (None, Some(m)) => Some((false, m)),
        (None, None) => None,
    }
}

/// A lead seen only because the caller booked it: marked read only, without the other people
/// and projects of the company (those are not theirs to see).
fn booked_only(mut d: PersonDetail) -> PersonDetail {
    d.read_only = true;
    d.colleagues.clear();
    if let Some(co) = d.company.as_mut() {
        co.also_here.clear();
        co.projects.clear();
        co.project_count = 0;
    }
    d
}

/// `404` unless the person is visible to the caller: the check that comes before any body.
async fn require_visible(c: &mut sqlx::PgConnection, id: SalesPersonId) -> Result<(), Fail> {
    let seen: bool =
        sqlx::query_scalar("select exists (select 1 from app.sales_people where id = $1)")
            .bind(id.as_uuid())
            .fetch_one(c)
            .await?;
    if seen { Ok(()) } else { Err(not_found()) }
}

// ---------------------------------------------------------------------------------------------
// People
// ---------------------------------------------------------------------------------------------

/// The People list's query (read from the raw query string: `f` repeats).
#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[allow(dead_code)]
pub struct PeopleQuery {
    /// Search words: name, company, email or part of a number.
    pub q: Option<String>,
    /// `<column>:<asc|desc>` (default `name:asc`).
    pub sort: Option<String>,
    /// `<column>:<condition>[:<values>]`, repeated; ANDed.
    #[param(style = Form, explode = true)]
    pub f: Option<Vec<String>>,
    pub status: Option<String>,
    pub lane: Option<String>,
    pub list_id: Option<Uuid>,
    pub country: Option<String>,
    /// Needs `sales.see_all`; a rep sees only their own anyway.
    pub owner_id: Option<Uuid>,
    /// Only people nobody owns (the sales lead's pool).
    pub unassigned: Option<bool>,
    /// `late`, `today`, `future` or `none`.
    pub follow_up: Option<String>,
    pub parked: Option<bool>,
    /// Only the leads the caller booked (they may since have gone to the closer). Without
    /// `sales.see_all` those are read only.
    pub booked_by_me: Option<bool>,
    pub cursor: Option<String>,
    /// 1 to 100; default 50.
    pub limit: Option<i64>,
}

fn person_item(r: table_query::TablePerson, x: &PersonListCtx<'_>) -> PersonListItem {
    let zone = domain::sales::day::lead_zone(
        r.time_zone.as_deref(),
        r.country.as_deref(),
        r.main_phone.as_deref(),
    );
    let note = x.notes.get(&r.id);
    PersonListItem {
        id: r.id,
        name: r.name,
        job_title: r.job_title,
        company_id: r.company_id,
        company_name: r.company_name,
        status_code: x.statuses.code(&r.status),
        status_label: x.statuses.label(&r.status),
        status: r.status,
        lane: r.lane,
        follow_up_on: r.follow_up_on,
        follow_up_time: r.follow_up_time,
        follow_up_action: r.follow_up_action,
        waiting_for: r.waiting_for,
        main_phone: r.main_phone,
        country: r.country,
        time_zone: r.time_zone,
        tries: r.tries,
        parked: r.parked,
        last_activity_at: r.last_activity_at,
        owner_id: x.see_all.then_some(r.owner_id).flatten(),
        owner_name: r.owner_id.and_then(|o| x.owners.get(&o).cloned()),
        sdr_id: x.see_all.then_some(r.sdr_id).flatten(),
        sdr_name: x
            .see_all
            .then(|| r.sdr_id.and_then(|o| x.sdrs.get(&o).cloned()))
            .flatten(),
        updated_at: Some(r.updated_at),
        last_note: note
            .map(|n| super::tables::one_line(&n.text))
            .filter(|t| !t.is_empty()),
        last_note_at: note.map(|n| n.at),
        last_call_at: r.last_call_at,
        emails_sent: Some(x.mail.get(&r.id).map_or(0, |m| m.sent)),
        last_email_at: x.mail.get(&r.id).map(|m| m.last_at),
        last_email_from: x.mail.get(&r.id).map(|m| m.last_from.clone()),
        last_email_subject: x.mail.get(&r.id).map(|m| m.last_subject.clone()),
        local_time: Some(domain::sales::day::today::time_text(
            x.now.with_timezone(&zone).time(),
        )),
        inside_hours: Some(domain::sales::day::today::inside_hours(
            x.now, zone, x.hours,
        )),
        email: r.email,
        linkedin_url: r.linkedin_url,
        location: r.location,
        list_id: r.list_id,
        list_name: r.list_name,
        data_source: r.data_source,
        added_at: Some(r.added_at),
        parked_at: r.parked_at,
        do_not_contact: Some(r.do_not_contact),
        whatsapp_opt_out: Some(r.whatsapp_opt_out),
        email_opt_out: Some(r.email_opt_out),
        market: domain::sales::market::Market::parse(&r.market),
        market_fit: Some(r.market_fit),
        read_only: x.booked_view && !x.see_all && r.owner_id != Some(x.me),
    }
}

struct PersonListCtx<'a> {
    statuses: &'a StatusNames,
    owners: &'a HashMap<Uuid, String>,
    sdrs: &'a HashMap<Uuid, String>,
    notes: &'a HashMap<Uuid, list::LastNote>,
    mail: &'a HashMap<Uuid, db::sales::sent::LeadMail>,
    hours: &'a domain::sales::day::settings::Hours,
    now: DateTime<Utc>,
    see_all: bool,
    me: Uuid,
    /// The "Booked by me" list.
    booked_view: bool,
}

#[utoipa::path(
    get, path = "/api/sales/people", tag = "sales",
    security(("session" = [])),
    params(PeopleQuery),
    responses((status = 200, body = PersonPage), (status = 400),
              (status = 404), (status = 422, description = "invalid_filter or invalid_sort"))
)]
async fn list_people(
    State(state): State<AppState>,
    SalesUser(p): SalesUser,
    RawQuery(raw): RawQuery,
) -> Result<Json<PersonPage>, Fail> {
    use super::tables;
    let q = tables::params(raw)?;
    let limit = tables::limit_of(q.limit)?;
    let see_all = can(&p, Cap::SalesSeeAll, None);
    let (sort, f) = tables::sort_and_filters(Table::People, see_all, &q)?;
    let after = q
        .cursor
        .as_deref()
        .map(|c| tables::decode_cursor(c, &sort, Table::People))
        .transpose()?;
    let now = state.clock.now();
    let booked = q.booked_by_me == Some(true);
    let me = p.user_id.as_uuid();
    let read = async |c: &mut sqlx::PgConnection| {
        let (today, zone) = tables::caller_day(c, &p, now).await?;
        let statuses = people::status_names(c).await?;
        let ctx = Ctx {
            today,
            zone: &zone,
            statuses: &statuses,
        };
        let mut filters = tables::legacy_people(&q, today)?;
        filters.extend(f);
        if booked {
            filters.push(tables::booked_by(me));
        }
        let tq = TableQuery {
            terms: tables::terms_of(&q.q),
            filters,
            sort,
        };
        let (rows, next) = table_query::people_page(c, &tq, &ctx, after.as_ref(), limit)
            .await
            .map_err(|e| tables::cursor_fail(e, after.is_some()))?;
        let (total, matching) = if after.is_none() {
            let (t, m) = table_query::count_people(c, &tq, &ctx).await?;
            // "Booked by me" is its own list: its total is what it holds.
            (Some(if booked { m } else { t }), Some(m))
        } else {
            (None, None)
        };
        let owners = owner_names(c, &p).await?;
        let sdr_ids: Vec<Uuid> = if see_all {
            rows.iter().filter_map(|r| r.sdr_id).collect()
        } else {
            Vec::new()
        };
        let sdrs = actor_names(c, &sdr_ids).await?;
        let ids: Vec<Uuid> = rows.iter().map(|r| r.id).collect();
        let notes = list::last_notes(c, &ids).await?;
        let mail = db::sales::sent::mail_of(c, &ids).await?;
        let (rule, hours) = db::sales::day::retry::rule_and_hours(c, p.studio_id).await?;
        let x = PersonListCtx {
            statuses: &statuses,
            owners: &owners,
            sdrs: &sdrs,
            notes: &notes,
            mail: &mail,
            hours: &hours,
            now,
            see_all,
            me,
            booked_view: booked,
        };
        let items = rows.into_iter().map(|r| person_item(r, &x)).collect();
        Ok::<_, Fail>(PersonPage {
            items,
            next_cursor: next.as_ref().map(tables::encode_cursor),
            total,
            matching,
            tries_max: Some(rule.max_tries),
        })
    };
    let page = if booked {
        with_booked(&state.db, p.user_id, read).await?
    } else {
        with_user(&state.db, p.user_id, read).await?
    };
    Ok(Json(page))
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct PhoneBody {
    /// The number as typed ("98765 01234", "+44 7911 123456").
    pub raw: String,
    #[serde(default)]
    pub is_main: bool,
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CreatePerson {
    pub name: String,
    /// An existing company of the caller's.
    pub company_id: Option<Uuid>,
    /// Or a company by name: the caller's own of that name, else a new one.
    pub company_name: Option<String>,
    pub job_title: Option<String>,
    pub email: Option<String>,
    #[serde(default)]
    pub phones: Vec<PhoneBody>,
    pub linkedin_url: Option<String>,
    pub location: Option<String>,
    /// Start with a next action (CRM feedback, 14 Dec).
    #[serde(default)]
    pub next_action: Option<NextActionBody>,
    /// Refuse a number that is not a valid phone number (422 `phone_not_valid`) instead of
    /// keeping it as typed: Add person asks first, then "Add anyway" sends it without this
    /// (review 9.4).
    #[serde(default)]
    pub check_phones: bool,
    /// The rep who gets the lead (Add lead, 17 Dec): only with `sales.assign` (the sales lead,
    /// Admins; anyone else `404`), and only a sales rep (`422 not_a_rep`). Left out or `null`:
    /// the creator's own lead, or for the sales lead and Admins the unassigned pool, as before.
    pub owner_id: Option<Uuid>,
    /// A list for the lead (the pool's top-up reads lists in order): only with `sales.assign`
    /// (anyone else `404`); a list that does not exist `404`.
    pub list_id: Option<Uuid>,
    /// Where the lead came from ("Referral"), at most 500 characters; left out or empty:
    /// "Added by hand".
    pub data_source: Option<String>,
    /// The lead's first note (Activity, and the brief's "Last note"), at most 4,000 characters.
    pub note: Option<String>,
    /// What is known of the company named in `company_name` when it is new (a company that
    /// exists keeps its own facts).
    pub company: Option<NewLeadCompany>,
    /// Refuse a new company whose name is near one the caller sees (`409 similar` with its
    /// `id` and `name`, as Add company): Add lead asks "Looks like Nord Home. Use that?", then
    /// sends again without this to keep the new name.
    #[serde(default)]
    pub check_company: bool,
    /// Giving the new lead (`owner_id`) to an SDR of the other market, or one with no market
    /// yet, needs this (the confirm "This lead is International. Give it to Asha (India)?");
    /// without it the answer is `409 other_market` and nothing is added.
    #[serde(default)]
    pub other_market_ok: bool,
}

/// A new company's facts, given with its first lead.
#[derive(Debug, Default, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct NewLeadCompany {
    pub website: Option<String>,
    pub location: Option<String>,
    /// A two-letter country code ("IN"); left out, the location's country when it names one.
    pub country: Option<String>,
}

/// A next action given with a new lead.
#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
pub struct NextActionBody {
    #[schema(value_type = String, format = Date)]
    pub on: NaiveDate,
    #[serde(default)]
    #[schema(value_type = Option<String>)]
    pub time: Option<NaiveTime>,
    pub action: domain::sales::status::FollowUpAction,
    /// At most 200 characters.
    #[serde(default)]
    pub waiting_for: Option<String>,
}

/// The refusal of a number typed with no `+` country code for a lead whose country cannot be
/// assumed (an International lead with no country; sdr #41, the owner, 23 Dec).
fn country_code_needed() -> Fail {
    coded_msg(
        StatusCode::UNPROCESSABLE_ENTITY,
        "country_code_needed",
        "Type the number with its country code, like +44 7911 123456. This lead is \
         International and its country is not known.",
    )
}

fn unreachable_number() -> Fail {
    coded_msg(
        StatusCode::UNPROCESSABLE_ENTITY,
        "unreachable_number",
        "This is a landline or customer-care number. Nobody can call it, so it is not saved. \
         Add a mobile number.",
    )
}

/// The country numbers typed for a new lead without `+` are read in (sdr #41): the lead's
/// country as given (its new company's, or from its location), else its company's, else its
/// market's on arrival (its list's, else its rep's: India, or none for International).
async fn new_lead_country(
    state: &AppState,
    p: &Principal,
    company: &CompanyRef,
    known: Option<String>,
    list: Option<Uuid>,
    owner: Option<UserId>,
) -> Result<(Option<String>, domain::sales::market::Market), Fail> {
    with_user(&state.db, p.user_id, async |c| {
        let country = match (known, company) {
            (Some(k), _) => Some(k),
            (None, CompanyRef::Existing(id)) => sqlx::query_scalar::<_, Option<String>>(
                "select nullif(btrim(country), '')::text from app.companies where id = $1",
            )
            .bind(id.as_uuid())
            .fetch_optional(&mut *c)
            .await?
            .flatten(),
            (None, _) => None,
        };
        let market =
            db::sales::markets::arriving_market(c, list, owner.unwrap_or(p.user_id)).await?;
        Ok::<_, Fail>((
            domain::sales::phone::typed_country(country.as_deref(), market),
            market,
        ))
    })
    .await
}

fn text_field(raw: &Option<String>, code: &'static str) -> Result<Option<String>, Fail> {
    match raw {
        None => Ok(None),
        Some(s) => record::clean_text(s, TEXT_MAX_CHARS).map_err(|Invalid| unprocessable(code)),
    }
}

/// The country of a new person: the main number's country code, then the location text.
fn new_country(phones: &[record::ParsedPhone], location: Option<&str>) -> Option<String> {
    phones
        .iter()
        .find(|p| p.is_main && p.valid)
        .and_then(|p| p.country.clone())
        .or_else(|| {
            location
                .and_then(record::country_from_location)
                .map(str::to_string)
        })
}

#[utoipa::path(
    post, path = "/api/sales/people", tag = "sales",
    security(("session" = [])),
    request_body = CreatePerson,
    responses((status = 201, body = IdResponse),
              (status = 404, description = "the company or list is gone, or owner_id / list_id without sales.assign"),
              (status = 409, description = "duplicate (names the person), with_sales_team, similar (with check_company: names the near company), or other_market (with owner_id: `count`, `lead_market`, `rep_market`, `message`; send again with `other_market_ok`)"),
              (status = 422, description = "invalid_*, phone_not_valid, unreachable_number (an Indian landline or customer-care number), not_a_mobile (a landline, toll-free or other number of no use to sales), country_code_needed (a number typed without + for a lead that will be International and has no country), not_a_rep, waiting_for_too_long"))
)]
async fn create_person(
    State(state): State<AppState>,
    SalesUser(p): SalesUser,
    body: Result<Json<CreatePerson>, JsonRejection>,
) -> Result<Response, Fail> {
    let b = json_body(body)?;
    let name = record::clean_name(&b.name).ok_or_else(|| unprocessable("invalid_name"))?;
    if b.company_id.is_some() && b.company_name.is_some() {
        return Err(unprocessable("one_company"));
    }
    let company = match (&b.company_id, &b.company_name) {
        (Some(id), _) => CompanyRef::Existing(SalesCompanyId(*id)),
        (None, Some(n)) => CompanyRef::Named(
            record::clean_name(n).ok_or_else(|| unprocessable("invalid_company_name"))?,
        ),
        (None, None) => CompanyRef::None,
    };
    let email = match &b.email {
        None => None,
        Some(e) => record::clean_email(e).map_err(|Invalid| unprocessable("invalid_email"))?,
    };
    if b.phones.len() > MAX_PHONES {
        return Err(unprocessable("too_many_phones"));
    }
    let inputs: Vec<PhoneInput> = b
        .phones
        .iter()
        .map(|p| PhoneInput {
            raw: p.raw.clone(),
            is_main: p.is_main,
        })
        .collect();
    let location = text_field(&b.location, "invalid_location")?;
    // Giving the lead to a rep, or a list, is the sales lead's (as Move to… and the List cell).
    if (b.owner_id.is_some() || b.list_id.is_some()) && !can(&p, Cap::SalesAssign, None) {
        return Err(not_found());
    }
    let data_source = text_field(&b.data_source, "invalid_data_source")?;
    let note = match &b.note {
        None => None,
        Some(n) => record::clean_text(n, NOTE_MAX_CHARS)
            .map_err(|Invalid| unprocessable("invalid_note"))?,
    };
    let facts = match &b.company {
        None => write::CompanyFacts::default(),
        Some(f) => {
            let location = text_field(&f.location, "invalid_company_location")?;
            let country = opt_country(&f.country)?.flatten().or_else(|| {
                location
                    .as_deref()
                    .and_then(record::country_from_location)
                    .map(str::to_string)
            });
            write::CompanyFacts {
                website: text_field(&f.website, "invalid_website")?,
                location,
                country,
            }
        }
    };
    // A number typed without "+" is read in the lead's country, else its market's; never as
    // Indian for an International lead (sdr #41, 23 Dec).
    let known = facts.country.clone().or_else(|| {
        location
            .as_deref()
            .and_then(record::country_from_location)
            .map(str::to_string)
    });
    let (typed, market) = new_lead_country(
        &state,
        &p,
        &company,
        known,
        b.list_id,
        b.owner_id.map(UserId),
    )
    .await?;
    if inputs
        .iter()
        .any(|i| domain::sales::phone::needs_country_code(&i.raw, typed.as_deref()))
    {
        return Err(country_code_needed());
    }
    let phones = record::parse_phones_or(
        &inputs,
        typed.as_deref(),
        domain::sales::phone::typed_fallback(market),
    );
    if phones
        .iter()
        .any(|p| domain::sales::phone::indian_unreachable(&p.e164, market).is_some())
    {
        return Err(unreachable_number());
    }
    // A landline or toll-free number is no use to sales: never added by hand (the owner, 23 Dec).
    if phones.iter().any(|p| p.hidden()) {
        return Err(unprocessable("not_a_mobile"));
    }
    if b.check_phones && phones.iter().any(|p| !p.valid) {
        return Err(unprocessable("phone_not_valid"));
    }
    let new = NewPerson {
        name,
        company,
        job_title: text_field(&b.job_title, "invalid_job_title")?,
        email,
        country: new_country(&phones, location.as_deref()),
        phones,
        linkedin_url: text_field(&b.linkedin_url, "invalid_linkedin_url")?,
        location,
        next_action: match &b.next_action {
            None => None,
            Some(n) => Some(db::sales::crm::write::NextActionInput {
                on: n.on,
                time: n.time,
                action: n.action,
                waiting_for: domain::sales::status::clean_waiting_for(n.waiting_for.as_deref())
                    .map_err(|_| unprocessable("waiting_for_too_long"))?,
            }),
        },
        owner: b.owner_id.map(UserId),
        list: b.list_id,
        data_source,
        note,
        company_facts: facts,
        check_company: b.check_company,
    };
    let actor = actor_of(&p);
    let now = state.clock.now();
    let id = with_user(&state.db, p.user_id, async |c| {
        // Only a sales rep may receive a lead (as Move to…).
        if let Some(rep) = new.owner {
            let reps = db::sales::access::sales_reps(c, p.studio_id).await?;
            if !reps.iter().any(|r| r.user_id == rep) {
                return Err(unprocessable("not_a_rep"));
            }
        }
        let id = write::create_person(c, &actor, &new, now)
            .await
            .map_err(create_fail)?;
        // The new lead's market comes from what it arrived with: given to an SDR of the other
        // market, the manager confirms first, or nothing is added (the transaction rolls back).
        if let Some(rep) = new.owner
            && !b.other_market_ok
            && let Some(o) =
                super::markets::other_market(c, p.studio_id, rep.as_uuid(), &[id.as_uuid()]).await?
        {
            return Err(o.fail(1));
        }
        Ok(id)
    })
    .await?;
    Ok((StatusCode::CREATED, Json(IdResponse { id: id.as_uuid() })).into_response())
}

#[utoipa::path(
    get, path = "/api/sales/people/{id}", tag = "sales",
    security(("session" = [])),
    params(("id" = Uuid, Path)),
    responses((status = 200, body = PersonDetail), (status = 404))
)]
async fn get_person(
    State(state): State<AppState>,
    SalesUser(p): SalesUser,
    Path(id): Path<Uuid>,
) -> Result<Json<PersonDetail>, Fail> {
    let now = state.clock.now();
    let mut detail = with_user(&state.db, p.user_id, async |c| {
        person_detail(c, &p, SalesPersonId(id), now).await
    })
    .await?;
    if detail.is_none() {
        detail = with_booked(&state.db, p.user_id, async |c| {
            person_detail(c, &p, SalesPersonId(id), now).await
        })
        .await?
        .map(booked_only);
    }
    detail.map(Json).ok_or_else(not_found)
}

/// The countries of the people the caller sees (the People filter's choices).
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct CountriesInUse {
    /// ISO codes (`IN`), in order, each once.
    pub countries: Vec<String>,
}

#[utoipa::path(
    get, path = "/api/sales/people/countries", tag = "sales",
    security(("session" = [])),
    responses((status = 200, body = CountriesInUse), (status = 404))
)]
async fn countries(
    State(state): State<AppState>,
    SalesUser(p): SalesUser,
) -> Result<Json<CountriesInUse>, Fail> {
    let countries = with_user(&state.db, p.user_id, async |c| {
        list::countries_in_use(c).await
    })
    .await?;
    Ok(Json(CountriesInUse { countries }))
}

/// Fields of a person a rep may edit. A missing field is left alone; an empty text clears it.
#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct PatchPerson {
    /// The person's `updated_at` as read; a person changed since answers `409 stale`.
    pub updated_at: DateTime<Utc>,
    pub name: Option<String>,
    pub job_title: Option<String>,
    pub email: Option<String>,
    pub linkedin_url: Option<String>,
    pub location: Option<String>,
    pub country: Option<String>,
    pub time_zone: Option<String>,
    pub lead_category: Option<String>,
    pub data_source: Option<String>,
    pub do_not_contact: Option<bool>,
    pub whatsapp_opt_out: Option<bool>,
    pub email_opt_out: Option<bool>,
    /// An existing company the caller sees; `null` removes the company. A company has no owner
    /// (15 Dec): the lead's rep stays the same.
    #[serde(default, deserialize_with = "crate::routes::milestones::present")]
    #[schema(value_type = Option<Uuid>)]
    pub company_id: Option<Option<Uuid>>,
    /// Or a company by name: the caller's own of that name, else a new one (not with
    /// `company_id`).
    pub company_name: Option<String>,
    /// A list; `null` takes the person off their list.
    #[serde(default, deserialize_with = "crate::routes::milestones::present")]
    #[schema(value_type = Option<Uuid>)]
    pub list_id: Option<Option<Uuid>>,
    /// `YYYY-MM-DD`; `null` clears it (refused for a status that needs one).
    #[serde(default, deserialize_with = "crate::routes::milestones::present")]
    #[schema(value_type = Option<String>, format = Date)]
    pub follow_up_on: Option<Option<NaiveDate>>,
    /// `HH:MM`; `null` clears it.
    #[serde(default, deserialize_with = "crate::routes::milestones::present")]
    #[schema(value_type = Option<String>)]
    pub follow_up_time: Option<Option<NaiveTime>>,
    /// "Set next action" (CRM feedback, 14 Dec): `call`, `email` or `whatsapp`; `null` clears.
    #[serde(default, deserialize_with = "crate::routes::milestones::present")]
    #[schema(value_type = Option<domain::sales::status::FollowUpAction>)]
    pub follow_up_action: Option<Option<domain::sales::status::FollowUpAction>>,
    /// What we are waiting for, at most 200 characters; `null` clears.
    #[serde(default, deserialize_with = "crate::routes::milestones::present")]
    #[schema(value_type = Option<String>)]
    pub waiting_for: Option<Option<String>>,
}

fn opt_text(raw: &Option<String>, code: &'static str) -> Result<Option<Option<String>>, Fail> {
    match raw {
        None => Ok(None),
        Some(s) => record::clean_text(s, TEXT_MAX_CHARS)
            .map(Some)
            .map_err(|Invalid| unprocessable(code)),
    }
}

fn opt_country(raw: &Option<String>) -> Result<Option<Option<String>>, Fail> {
    match raw {
        None => Ok(None),
        Some(v) => record::clean_country(v)
            .map(Some)
            .map_err(|Invalid| unprocessable("invalid_country")),
    }
}

#[utoipa::path(
    patch, path = "/api/sales/people/{id}", tag = "sales",
    security(("session" = [])),
    params(("id" = Uuid, Path)),
    request_body = PatchPerson,
    responses((status = 200, body = PersonDetail), (status = 404), (status = 409), (status = 422))
)]
async fn patch_person(
    State(state): State<AppState>,
    SalesUser(p): SalesUser,
    Path(id): Path<Uuid>,
    body: Result<Json<PatchPerson>, JsonRejection>,
) -> Result<Json<PersonDetail>, Fail> {
    let now = state.clock.now();
    let person = SalesPersonId(id);
    let detail = with_user(&state.db, p.user_id, async |c| {
        require_visible(c, person).await?;
        let b = json_body(body)?;
        let patch = PersonPatch {
            name: match &b.name {
                None => None,
                Some(n) => {
                    Some(record::clean_name(n).ok_or_else(|| unprocessable("invalid_name"))?)
                }
            },
            job_title: opt_text(&b.job_title, "invalid_job_title")?,
            email: match &b.email {
                None => None,
                Some(e) => {
                    Some(record::clean_email(e).map_err(|Invalid| unprocessable("invalid_email"))?)
                }
            },
            linkedin_url: opt_text(&b.linkedin_url, "invalid_linkedin_url")?,
            location: opt_text(&b.location, "invalid_location")?,
            country: opt_country(&b.country)?,
            time_zone: match &b.time_zone {
                None => None,
                Some(v) => Some(
                    record::clean_zone(v).map_err(|Invalid| unprocessable("invalid_time_zone"))?,
                ),
            },
            lead_category: opt_text(&b.lead_category, "invalid_lead_category")?,
            data_source: opt_text(&b.data_source, "invalid_data_source")?,
            do_not_contact: b.do_not_contact,
            whatsapp_opt_out: b.whatsapp_opt_out,
            email_opt_out: b.email_opt_out,
            company: match (&b.company_id, &b.company_name) {
                (Some(_), Some(_)) => return Err(unprocessable("one_company")),
                (Some(None), None) => Some(CompanyChange::Clear),
                (Some(Some(id)), None) => Some(CompanyChange::Existing(SalesCompanyId(*id))),
                (None, Some(n)) => Some(CompanyChange::Named(
                    record::clean_name(n).ok_or_else(|| unprocessable("invalid_company_name"))?,
                )),
                (None, None) => None,
            },
            list_id: b.list_id,
            follow_up_on: b.follow_up_on,
            follow_up_time: b.follow_up_time,
            follow_up_action: b.follow_up_action,
            waiting_for: match &b.waiting_for {
                None => None,
                Some(w) => Some(
                    domain::sales::status::clean_waiting_for(w.as_deref())
                        .map_err(|_| unprocessable("waiting_for_too_long"))?,
                ),
            },
        };
        write::patch_person(c, &actor_of(&p), person, b.updated_at, &patch, now)
            .await
            .map_err(patch_fail)?;
        person_detail(c, &p, person, now)
            .await?
            .ok_or_else(not_found)
    })
    .await?;
    Ok(Json(detail))
}

/// One number typed for a lead whose numbers are read in `country` without `+`
/// ([`db::sales::markets::typed_country_of`]).
fn one_phone(
    b: &PhoneBody,
    (country, market): &(Option<String>, domain::sales::market::Market),
) -> Result<record::ParsedPhone, Fail> {
    if domain::sales::phone::needs_country_code(&b.raw, country.as_deref()) {
        return Err(country_code_needed());
    }
    let mut parsed = record::parse_phones_or(
        &[PhoneInput {
            raw: b.raw.clone(),
            is_main: b.is_main,
        }],
        country.as_deref(),
        domain::sales::phone::typed_fallback(*market),
    );
    let mut one = parsed.pop().ok_or_else(|| unprocessable("invalid_phone"))?;
    if domain::sales::phone::indian_unreachable(&one.e164, *market).is_some() {
        return Err(unreachable_number());
    }
    if one.hidden() {
        return Err(unprocessable("not_a_mobile"));
    }
    one.is_main = b.is_main;
    Ok(one)
}

#[utoipa::path(
    post, path = "/api/sales/people/{id}/phones", tag = "sales",
    security(("session" = [])),
    params(("id" = Uuid, Path)),
    request_body = PhoneBody,
    responses(
        (status = 201, body = PhoneView), (status = 404),
        (status = 409, description = "phone_exists, duplicate (names the person) or with_sales_team"),
        (status = 422, description = "invalid_phone, unreachable_number (an Indian landline or customer-care number), not_a_mobile (a landline, toll-free or other number of no use to sales), country_code_needed (typed without + for an International lead with no country)")
    )
)]
async fn add_phone(
    State(state): State<AppState>,
    SalesUser(p): SalesUser,
    Path(id): Path<Uuid>,
    body: Result<Json<PhoneBody>, JsonRejection>,
) -> Result<Response, Fail> {
    let person = SalesPersonId(id);
    let row = with_user(&state.db, p.user_id, async |c| {
        require_visible(c, person).await?;
        let b = json_body(body)?;
        let country = db::sales::markets::typed_country_of(c, person)
            .await?
            .ok_or_else(not_found)?;
        let parsed = one_phone(&b, &country)?;
        write::add_phone(c, p.user_id, person, &parsed, state.clock.now())
            .await
            .map_err(phone_fail)
    })
    .await?;
    Ok((StatusCode::CREATED, Json(PhoneView::from(row))).into_response())
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct PatchPhone {
    /// A new number text.
    pub raw: Option<String>,
    /// Make this the main number (it cannot be switched off: make another one main instead).
    pub is_main: Option<bool>,
}

#[utoipa::path(
    patch, path = "/api/sales/people/{id}/phones/{phone_id}", tag = "sales",
    security(("session" = [])),
    params(("id" = Uuid, Path), ("phone_id" = Uuid, Path)),
    request_body = PatchPhone,
    responses(
        (status = 200, body = PhoneView), (status = 404),
        (status = 409, description = "phone_exists, duplicate (names the person) or with_sales_team"),
        (status = 422, description = "invalid_phone, unreachable_number (into an Indian landline or customer-care number), not_a_mobile (into such a number, or making one main), country_code_needed (typed without + for an International lead with no country)")
    )
)]
async fn update_phone(
    State(state): State<AppState>,
    SalesUser(p): SalesUser,
    Path((id, phone_id)): Path<(Uuid, Uuid)>,
    body: Result<Json<PatchPhone>, JsonRejection>,
) -> Result<Json<PhoneView>, Fail> {
    let person = SalesPersonId(id);
    let row = with_user(&state.db, p.user_id, async |c| {
        require_visible(c, person).await?;
        let b = json_body(body)?;
        let new = match &b.raw {
            None => None,
            Some(raw) => {
                let country = db::sales::markets::typed_country_of(c, person)
                    .await?
                    .ok_or_else(not_found)?;
                Some(one_phone(
                    &PhoneBody {
                        raw: raw.clone(),
                        is_main: false,
                    },
                    &country,
                )?)
            }
        };
        write::update_phone(
            c,
            p.user_id,
            person,
            phone_id,
            new.as_ref(),
            b.is_main == Some(true),
            state.clock.now(),
        )
        .await
        .map_err(phone_fail)
    })
    .await?;
    Ok(Json(row.into()))
}

#[utoipa::path(
    delete, path = "/api/sales/people/{id}/phones/{phone_id}", tag = "sales",
    security(("session" = [])),
    params(("id" = Uuid, Path), ("phone_id" = Uuid, Path)),
    responses((status = 204, description = "removed; an open lead left with no number to call is closed as NNF"), (status = 404))
)]
async fn delete_phone(
    State(state): State<AppState>,
    SalesUser(p): SalesUser,
    Path((id, phone_id)): Path<(Uuid, Uuid)>,
) -> Result<StatusCode, Fail> {
    let person = SalesPersonId(id);
    with_user(&state.db, p.user_id, async |c| {
        require_visible(c, person).await?;
        write::delete_phone(c, p.user_id, person, phone_id, state.clock.now())
            .await
            .map_err(phone_fail)
    })
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    post, path = "/api/sales/people/{id}/status", tag = "sales",
    security(("session" = [])),
    params(("id" = Uuid, Path)),
    request_body = SetStatusWithNote,
    responses((status = 200, body = PersonDetail), (status = 404),
              (status = 422, description = "follow_up_date_required, meeting_time_required, status_gone (the status was removed; with `message`), reason_required, onboard_instead (CO is set by onboarding), email_required (Mail brochure or Meeting scheduled on a lead with no email or a bounced one: send `email` with the change), invalid_email, invalid_note or later_today_is_a_call_back (`later_today` with a status other than CB)"))
)]
async fn set_status(
    State(state): State<AppState>,
    SalesUser(p): SalesUser,
    Path(id): Path<Uuid>,
    body: Result<Json<SetStatusWithNote>, JsonRejection>,
) -> Result<Json<PersonDetail>, Fail> {
    let now = state.clock.now();
    let person = SalesPersonId(id);
    let detail = with_user(&state.db, p.user_id, async |c| {
        require_visible(c, person).await?;
        let SetStatusWithNote { status: req, note } = json_body(body)?;
        let note = match note {
            None => None,
            Some(n) => record::clean_text(&n, NOTE_MAX_CHARS)
                .map_err(|Invalid| unprocessable("invalid_note"))?,
        };
        // Written first: the status change can hand the lead on, out of the rep's sight. A
        // refused status rolls it back with everything else. A microsecond later than the
        // outcome, so it reads above it.
        if let Some(text) = &note {
            let at = now + chrono::Duration::microseconds(1);
            write::add_note(c, p.user_id, person, text, at)
                .await
                .map_err(phone_fail)?;
        }
        let closed = db_wrapup::status_by_hand(c, p.studio_id, p.user_id, person, &req, now)
            .await
            .map_err(wrap_up_fail)?;
        let mut d = person_detail(c, &p, person, now)
            .await?
            .ok_or_else(not_found)?;
        d.closed_no_mobile = closed;
        Ok::<_, Fail>(d)
    })
    .await?;
    Ok(Json(detail))
}

/// A status set by hand, with the note typed beside it: both are saved, or neither.
#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct SetStatusWithNote {
    #[serde(flatten)]
    pub status: SetStatus,
    /// Added to the lead's history in the same transaction. Blank is none.
    #[serde(default)]
    pub note: Option<String>,
}

/// One line of a person's timeline.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct TimelineItem {
    pub id: Uuid,
    pub at: DateTime<Utc>,
    pub actor_id: Option<Uuid>,
    pub actor_name: Option<String>,
    /// `note`, `status`, `owner`, `import`, `meeting`, `whatsapp`, `email`, `call` or `onboarded`.
    pub kind: String,
    /// In words: a status change or a wrap-up names the statuses (never their keys).
    pub summary: String,
    /// The keys stay in `data` (`from`, `to`).
    pub data: serde_json::Value,
    pub ref_id: Option<Uuid>,
    /// A status change or wrap-up: the name of the status before ("a removed status" for one
    /// that no longer exists). The names the entry was written with, when it stored them.
    pub from_label: Option<String>,
    /// A status change or wrap-up: the name of the status after.
    pub to_label: Option<String>,
    /// The caller wrote it: they may edit it (CRM feedback, 14 Dec).
    pub mine: bool,
    /// Edited by its author: the page says "(edited)".
    pub edited: bool,
    /// The caller's latest outcome on the lead, which can still be changed or deleted (nothing
    /// changed the lead since).
    pub can_undo: bool,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct TimelinePage {
    pub items: Vec<TimelineItem>,
    /// Pass as `before` for the next older page; null at the end.
    pub next_before: Option<DateTime<Utc>>,
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
pub struct TimelineQuery {
    pub before: Option<DateTime<Utc>>,
    /// 1 to 100; default 30.
    pub limit: Option<i64>,
}

pub(super) async fn actor_names(
    c: &mut sqlx::PgConnection,
    ids: &[Uuid],
) -> Result<HashMap<Uuid, String>, sqlx::Error> {
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    let rows: Vec<(Uuid, String)> =
        sqlx::query_as("select id, display_name from app.users where id = any($1)")
            .bind(ids)
            .fetch_all(c)
            .await?;
    Ok(rows.into_iter().collect())
}

fn item_of(
    e: timeline::EntryRow,
    names: &HashMap<Uuid, String>,
    statuses: &domain::sales::status::StatusNames,
    me: UserId,
    can_undo: bool,
) -> TimelineItem {
    let mine = e.actor_id == Some(me.as_uuid());
    let edited = e.edited_at.is_some();
    let kind = EntryKind::parse(&e.kind);
    let keys = match (kind, e.data["from"].as_str(), e.data["to"].as_str()) {
        (Some(k @ (EntryKind::Status | EntryKind::Call)), Some(from), Some(to)) => {
            Some((k, from.to_string(), to.to_string()))
        }
        _ => None,
    };
    let (summary, from_label, to_label) = match keys {
        Some((k, from, to)) => {
            let stored = |field: &str, key: &str| {
                e.data[field]
                    .as_str()
                    .map_or_else(|| statuses.label(key), str::to_string)
            };
            let from_label = stored("from_label", &from);
            let to_label = stored("to_label", &to);
            let summary = named_summary(
                k,
                &e.summary,
                &from,
                &to,
                &from_label,
                &to_label,
                e.data["to_label"].is_string(),
            );
            (summary, Some(from_label), Some(to_label))
        }
        None => (e.summary, None, None),
    };
    TimelineItem {
        id: e.id,
        at: e.at,
        actor_name: e.actor_id.and_then(|a| names.get(&a).cloned()),
        actor_id: e.actor_id,
        kind: e.kind,
        summary,
        // The earlier texts and the snapshot are kept for audit and undo, not shown. The author
        // gets the few fields "Change" needs to say what saving does to the next action.
        data: match e.data {
            serde_json::Value::Object(mut m) => {
                m.remove("edits");
                if let Some(before) = m.remove("before")
                    && mine
                    && before.is_object()
                {
                    let next: serde_json::Map<_, _> = [
                        "status",
                        "lane",
                        "follow_up_on",
                        "follow_up_action",
                        "tries",
                        "last_try_at",
                    ]
                    .into_iter()
                    .map(|k| (k.to_string(), before[k].clone()))
                    .collect();
                    m.insert("before_next".into(), next.into());
                }
                serde_json::Value::Object(m)
            }
            other => other,
        },
        ref_id: e.ref_id,
        from_label,
        to_label,
        mine,
        edited,
        can_undo,
    }
}

#[utoipa::path(
    get, path = "/api/sales/people/{id}/timeline", tag = "sales",
    security(("session" = [])),
    params(("id" = Uuid, Path), TimelineQuery),
    responses((status = 200, body = TimelinePage), (status = 404))
)]
async fn timeline_page(
    State(state): State<AppState>,
    SalesUser(p): SalesUser,
    Path(id): Path<Uuid>,
    query: Result<Query<TimelineQuery>, QueryRejection>,
) -> Result<Json<TimelinePage>, Fail> {
    let person = SalesPersonId(id);
    let own = with_user(&state.db, p.user_id, async |c| {
        Ok::<_, Fail>(require_visible(c, person).await.is_ok())
    })
    .await?;
    let read = async |c: &mut sqlx::PgConnection| {
        require_visible(c, person).await?;
        let q = query_of(query)?;
        let limit = match q.limit {
            None => 30,
            Some(n) if (1..=100).contains(&n) => n,
            Some(_) => return Err(Fail::Api(ApiError::OutOfRange(Some("limit".into())))),
        };
        let rows = timeline::page(c, person, q.before, limit).await?;
        let next_before = (rows.len() as i64 == limit)
            .then(|| rows.last().map(|r| r.at))
            .flatten();
        let actors: Vec<Uuid> = rows.iter().filter_map(|r| r.actor_id).collect();
        let names = actor_names(c, &actors).await?;
        let statuses = people::status_names(c).await?;
        // Only the caller's newest outcome can be undone: ask for that one only.
        let mut undo_id = None;
        if own
            && let Some(e) = rows
                .iter()
                .find(|r| matches!(r.kind.as_str(), "call" | "status"))
            && e.actor_id == Some(p.user_id.as_uuid())
            && db::sales::crm::edits::undo_block(c, e, p.user_id)
                .await?
                .is_none()
        {
            undo_id = Some(e.id);
        }
        Ok::<_, Fail>(TimelinePage {
            items: rows
                .into_iter()
                .map(|r| {
                    let undo = undo_id == Some(r.id);
                    let mut item = item_of(r, &names, &statuses, p.user_id, undo);
                    // Read only: nothing of it is the caller's to edit.
                    item.mine &= own;
                    item
                })
                .collect(),
            next_before,
        })
    };
    let page = if own {
        with_user(&state.db, p.user_id, read).await?
    } else {
        with_booked(&state.db, p.user_id, read).await?
    };
    Ok(Json(page))
}

/// `PATCH /api/sales/timeline/{entry_id}`: edit your own entry (CRM feedback, 14 Dec). `text`
/// edits a note or an outcome's note; `connected` and `status` change your latest outcome.
#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct EntryEdit {
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub connected: Option<bool>,
    #[serde(default)]
    pub status: Option<SetStatus>,
}

fn edit_fail(e: db::sales::crm::edits::EditFail) -> Fail {
    use db::sales::crm::edits::EditFail as E;
    match e {
        E::NotFound => not_found(),
        E::NotYours => coded(StatusCode::FORBIDDEN, "not_your_entry"),
        E::CannotEdit => coded(StatusCode::CONFLICT, "cannot_edit"),
        E::RealCall => coded(StatusCode::CONFLICT, "real_call"),
        E::ClosedByRule => coded_msg(
            StatusCode::CONFLICT,
            "closed_by_rule",
            "This lead was closed because it has no mobile number, so it cannot be undone. \
             Add a mobile number and it comes back.",
        ),
        E::Status(s) => status_fail(s),
        E::Db(d) => d.into(),
    }
}

#[utoipa::path(
    patch, path = "/api/sales/timeline/{entry_id}", tag = "sales",
    security(("session" = [])),
    params(("entry_id" = Uuid, Path)),
    request_body = EntryEdit,
    responses((status = 204), (status = 403, description = "not_your_entry"), (status = 404), (status = 409, description = "cannot_edit or closed_by_rule"), (status = 422))
)]
async fn edit_entry(
    State(state): State<AppState>,
    SalesUser(p): SalesUser,
    Path(entry_id): Path<Uuid>,
    body: Result<Json<EntryEdit>, JsonRejection>,
) -> Result<StatusCode, Fail> {
    use db::sales::crm::edits;
    let now = state.clock.now();
    with_user(&state.db, p.user_id, async |c| {
        let b = json_body(body)?;
        let e = edits::entry(c, entry_id).await?.ok_or_else(not_found)?;
        crate::ops::log_person(e.person_id);
        if let Some(t) = &b.text {
            let text = record::clean_text(t, NOTE_MAX_CHARS)
                .map_err(|Invalid| unprocessable("invalid_note"))?
                .ok_or_else(|| unprocessable("empty_note"))?;
            edits::edit_text(c, p.user_id, &e, &text, now)
                .await
                .map_err(edit_fail)?;
        }
        if b.connected.is_some() || b.status.is_some() {
            // The note above is already in the entry: read it again.
            let e = edits::entry(c, entry_id).await?.ok_or_else(not_found)?;
            edits::change_outcome(
                c,
                p.studio_id,
                p.user_id,
                &e,
                &edits::ChangeOutcome {
                    connected: b.connected,
                    status: b.status.clone(),
                },
                now,
            )
            .await
            .map_err(edit_fail)?;
        }
        Ok::<_, Fail>(())
    })
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    delete, path = "/api/sales/timeline/{entry_id}", tag = "sales",
    security(("session" = [])),
    params(("entry_id" = Uuid, Path)),
    responses((status = 204), (status = 403, description = "not_your_entry"), (status = 404), (status = 409, description = "cannot_edit, real_call or closed_by_rule"))
)]
async fn delete_entry(
    State(state): State<AppState>,
    SalesUser(p): SalesUser,
    Path(entry_id): Path<Uuid>,
) -> Result<StatusCode, Fail> {
    use db::sales::crm::edits;
    let now = state.clock.now();
    with_user(&state.db, p.user_id, async |c| {
        let e = edits::entry(c, entry_id).await?.ok_or_else(not_found)?;
        crate::ops::log_person(e.person_id);
        if e.kind == "note" {
            edits::delete_note(c, p.user_id, &e, now).await
        } else {
            edits::delete_outcome(c, p.studio_id, p.user_id, &e, now).await
        }
        .map_err(edit_fail)?;
        Ok::<_, Fail>(())
    })
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SalesNoteBody {
    pub text: String,
}

#[utoipa::path(
    post, path = "/api/sales/people/{id}/notes", tag = "sales",
    security(("session" = [])),
    params(("id" = Uuid, Path)),
    request_body = SalesNoteBody,
    responses((status = 201, body = TimelineItem), (status = 404), (status = 422))
)]
async fn add_note(
    State(state): State<AppState>,
    SalesUser(p): SalesUser,
    Path(id): Path<Uuid>,
    body: Result<Json<SalesNoteBody>, JsonRejection>,
) -> Result<Response, Fail> {
    let now = state.clock.now();
    let person = SalesPersonId(id);
    let item = with_user(&state.db, p.user_id, async |c| {
        require_visible(c, person).await?;
        let b = json_body(body)?;
        let text = record::clean_text(&b.text, NOTE_MAX_CHARS)
            .map_err(|Invalid| unprocessable("invalid_note"))?
            .ok_or_else(|| unprocessable("empty_note"))?;
        let entry = write::add_note(c, p.user_id, person, &text, now)
            .await
            .map_err(phone_fail)?;
        let me = actor_names(c, &[p.user_id.as_uuid()]).await?;
        Ok::<_, Fail>(TimelineItem {
            id: entry,
            at: now,
            actor_id: Some(p.user_id.as_uuid()),
            actor_name: me.get(&p.user_id.as_uuid()).cloned(),
            kind: "note".into(),
            summary: text,
            data: json!({}),
            ref_id: None,
            from_label: None,
            to_label: None,
            mine: true,
            edited: false,
            can_undo: false,
        })
    })
    .await?;
    Ok((StatusCode::CREATED, Json(item)).into_response())
}

// ---------------------------------------------------------------------------------------------
// Wrap-up (contract C5.1)
// ---------------------------------------------------------------------------------------------

/// What the wrap-up answers (contract C5.1).
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct WrapUpResponse {
    /// The next person in the rep's Today order, to open at once.
    pub next_person_id: Option<SalesPersonId>,
    pub tries: i32,
    pub next_try_at: Option<DateTime<Utc>>,
    pub parked: bool,
    /// The tries ran out for the first time: the person moves to another rep, or stays parked
    /// for the sales lead when no other rep fits.
    pub moving_on: bool,
    /// The follow-up after the call (with "Later today", the day and time it chose, on the rep's
    /// clock).
    pub follow_up_on: Option<NaiveDate>,
    pub follow_up_time: Option<NaiveTime>,
    /// The same "Call from my phone" press saved again: the first save stands, nothing new.
    pub replayed: bool,
    /// The lead has no mobile number, so this outcome closed it as No number found (New, Fresh
    /// or No response with only office lines).
    pub closed_no_mobile: bool,
}

#[utoipa::path(
    post, path = "/api/sales/people/{id}/wrap-up", tag = "sales",
    security(("session" = [])),
    params(("id" = Uuid, Path)),
    request_body = WrapUp,
    responses(
        (status = 200, body = WrapUpResponse),
        (status = 404, description = "not_found"),
        (status = 409, description = "already_wrapped_up"),
        (status = 422, description = "invalid, status_gone (the status was removed; with `message`), follow_up_date_required, meeting_time_required, reason_required, onboard_instead (CO is set by onboarding, except saving CO again for someone at CO), later_today_needs_a_connected_call or later_today_is_a_call_back")
    )
)]
async fn wrap_up(
    State(state): State<AppState>,
    SalesUser(p): SalesUser,
    Path(id): Path<Uuid>,
    body: Result<Json<WrapUp>, JsonRejection>,
) -> Result<Json<WrapUpResponse>, Fail> {
    let person = SalesPersonId(id);
    let now = state.clock.now();
    let done = with_user(&state.db, p.user_id, async |c| {
        require_visible(c, person).await?;
        let w = json_body(body)?;
        db_wrapup::wrap_up(c, p.studio_id, p.user_id, person, &w, now)
            .await
            .map_err(wrap_up_fail)
    })
    .await?;
    Ok(Json(WrapUpResponse {
        next_person_id: done.next_person,
        tries: done.tries,
        next_try_at: done.next_try_at,
        parked: done.parked,
        moving_on: done.moving_on,
        follow_up_on: done.follow_up_on,
        follow_up_time: done.follow_up_time,
        replayed: done.replayed,
        closed_no_mobile: done.closed_no_mobile,
    }))
}

// ---------------------------------------------------------------------------------------------
// Companies
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct CompanyListItem {
    pub id: Uuid,
    pub name: String,
    pub website: Option<String>,
    pub location: Option<String>,
    pub country: Option<String>,
    pub segment: Option<String>,
    pub sub_segment: Option<String>,
    /// When it became a client (its first project); `null`: a prospect.
    pub client_since: Option<DateTime<Utc>>,
    pub people_count: i64,
    /// How many reps have people there (a company has no owner since 15 Dec).
    pub rep_count: i64,
    /// People who are not parked and not in the closed stage.
    pub open_leads: Option<i64>,
    /// The newest activity of its people.
    pub last_activity_at: Option<DateTime<Utc>>,
    pub added_at: Option<DateTime<Utc>>,
    /// Send back with a save of the company.
    pub updated_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct CompanyPage {
    pub items: Vec<CompanyListItem>,
    pub next_cursor: Option<String>,
    /// Companies the caller sees, no search and no filter. Only on the first page.
    pub total: Option<i64>,
    /// After the search, `f` and the old parameters. Only on the first page.
    pub matching: Option<i64>,
}

/// The Companies list's query (read from the raw query string: `f` repeats).
#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[allow(dead_code)]
pub struct CompaniesQuery {
    pub q: Option<String>,
    /// `<column>:<asc|desc>` (default `name:asc`).
    pub sort: Option<String>,
    /// `<column>:<condition>[:<values>]`, repeated; ANDed.
    #[param(style = Form, explode = true)]
    pub f: Option<Vec<String>>,
    pub owner_id: Option<Uuid>,
    pub unassigned: Option<bool>,
    pub cursor: Option<String>,
    pub limit: Option<i64>,
}

#[utoipa::path(
    get, path = "/api/sales/companies", tag = "sales",
    security(("session" = [])),
    params(CompaniesQuery),
    responses((status = 200, body = CompanyPage), (status = 400), (status = 404),
              (status = 422, description = "invalid_filter or invalid_sort"))
)]
async fn list_companies(
    State(state): State<AppState>,
    SalesUser(p): SalesUser,
    RawQuery(raw): RawQuery,
) -> Result<Json<CompanyPage>, Fail> {
    use super::tables;
    let q = tables::params(raw)?;
    let limit = tables::limit_of(q.limit)?;
    let see_all = can(&p, Cap::SalesSeeAll, None);
    let (sort, f) = tables::sort_and_filters(Table::Companies, see_all, &q)?;
    let after = q
        .cursor
        .as_deref()
        .map(|c| tables::decode_cursor(c, &sort, Table::Companies))
        .transpose()?;
    let now = state.clock.now();
    let page = with_user(&state.db, p.user_id, async |c| {
        let (today, zone) = tables::caller_day(c, &p, now).await?;
        let statuses = people::status_names(c).await?;
        let ctx = Ctx {
            today,
            zone: &zone,
            statuses: &statuses,
        };
        let mut filters = tables::legacy_companies(&q);
        filters.extend(f);
        let tq = TableQuery {
            terms: tables::terms_of(&q.q),
            filters,
            sort,
        };
        let (rows, next) = table_query::companies_page(c, &tq, &ctx, after.as_ref(), limit)
            .await
            .map_err(|e| tables::cursor_fail(e, after.is_some()))?;
        let (total, matching) = if after.is_none() {
            let (t, m) = table_query::count_companies(c, &tq, &ctx).await?;
            (Some(t), Some(m))
        } else {
            (None, None)
        };
        let items = rows
            .into_iter()
            .map(|r| CompanyListItem {
                id: r.id,
                name: r.name,
                website: r.website,
                location: r.location,
                country: r.country,
                segment: r.segment,
                sub_segment: r.sub_segment,
                client_since: r.client_since,
                people_count: r.people_count,
                rep_count: r.rep_count,
                open_leads: Some(r.open_leads),
                last_activity_at: r.last_activity_at,
                added_at: Some(r.added_at),
                updated_at: Some(r.updated_at),
            })
            .collect();
        Ok::<_, Fail>(CompanyPage {
            items,
            next_cursor: next.as_ref().map(tables::encode_cursor),
            total,
            matching,
        })
    })
    .await?;
    Ok(Json(page))
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CreateSalesCompany {
    pub name: String,
    pub website: Option<String>,
    pub location: Option<String>,
    pub country: Option<String>,
    pub segment: Option<String>,
    pub sub_segment: Option<String>,
    pub notes: Option<String>,
    /// True after "Looks like <company>" was shown and the caller chose to add this one anyway.
    pub add_anyway: Option<bool>,
}

#[utoipa::path(
    post, path = "/api/sales/companies", tag = "sales",
    security(("session" = [])),
    request_body = CreateSalesCompany,
    responses((status = 201, body = IdResponse),
              (status = 409, description = "duplicate or similar (name the company) or with_sales_team"),
              (status = 422))
)]
async fn create_company(
    State(state): State<AppState>,
    SalesUser(p): SalesUser,
    body: Result<Json<CreateSalesCompany>, JsonRejection>,
) -> Result<Response, Fail> {
    let b = json_body(body)?;
    let new = NewCompany {
        name: record::clean_name(&b.name).ok_or_else(|| unprocessable("invalid_name"))?,
        website: text_field(&b.website, "invalid_website")?,
        location: text_field(&b.location, "invalid_location")?,
        country: opt_country(&b.country)?.flatten(),
        segment: text_field(&b.segment, "invalid_segment")?,
        sub_segment: text_field(&b.sub_segment, "invalid_sub_segment")?,
        notes: match &b.notes {
            None => None,
            Some(n) => record::clean_text(n, NOTE_MAX_CHARS)
                .map_err(|Invalid| unprocessable("invalid_notes"))?,
        },
        add_anyway: b.add_anyway.unwrap_or(false),
    };
    let actor = actor_of(&p);
    let now = state.clock.now();
    let id = with_user(&state.db, p.user_id, async |c| {
        write::create_company(c, &actor, &new, now)
            .await
            .map_err(create_fail)
    })
    .await?;
    Ok((StatusCode::CREATED, Json(IdResponse { id: id.as_uuid() })).into_response())
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct CompanyDetail {
    pub id: Uuid,
    pub name: String,
    pub website: Option<String>,
    pub location: Option<String>,
    pub country: Option<String>,
    pub segment: Option<String>,
    pub sub_segment: Option<String>,
    pub notes: Option<String>,
    /// When it became a client (its first project); `null`: a prospect.
    pub client_since: Option<DateTime<Utc>>,
    pub updated_at: DateTime<Utc>,
    /// The caller's own people there (everyone, for the sales lead), in full.
    pub people: Vec<ColleagueView>,
    /// The other reps' people there: name, job title and their rep only (15 Dec).
    pub also_here: Vec<AlsoHereView>,
    /// People still to work (not parked, stage not closed), as the Companies list counts them.
    pub open_leads: i64,
}

/// Someone at a company who works with another rep: no number, email, status or history.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct AlsoHereView {
    pub name: String,
    pub job_title: Option<String>,
    /// Their rep's name (`null`: nobody's yet).
    pub rep_name: Option<String>,
}

async fn company_detail(
    c: &mut sqlx::PgConnection,
    p: &Principal,
    row: CompanyRow,
) -> Result<CompanyDetail, sqlx::Error> {
    let people = list::company_people(c, SalesCompanyId(row.id), None).await?;
    let open_leads = list::company_open_leads(c, SalesCompanyId(row.id)).await?;
    let statuses = people::status_names(c).await?;
    let _ = p;
    Ok(CompanyDetail {
        id: row.id,
        name: row.name,
        website: row.website,
        location: row.location,
        country: row.country,
        segment: row.segment,
        sub_segment: row.sub_segment,
        notes: row.notes,
        client_since: row.client_since,
        updated_at: row.updated_at,
        people: people
            .into_iter()
            .map(|x| colleague_of(x, &statuses))
            .collect(),
        also_here: db::companies::colleagues(c, row.id)
            .await?
            .into_iter()
            .map(|x| AlsoHereView {
                name: x.name,
                job_title: x.job_title,
                rep_name: x.rep_name,
            })
            .collect(),
        open_leads,
    })
}

#[utoipa::path(
    get, path = "/api/sales/companies/{id}", tag = "sales",
    security(("session" = [])),
    params(("id" = Uuid, Path)),
    responses((status = 200, body = CompanyDetail), (status = 404))
)]
async fn get_company(
    State(state): State<AppState>,
    SalesUser(p): SalesUser,
    Path(id): Path<Uuid>,
) -> Result<Json<CompanyDetail>, Fail> {
    let d = with_user(&state.db, p.user_id, async |c| {
        let Some(row) = people::company(c, SalesCompanyId(id)).await? else {
            return Err(not_found());
        };
        Ok::<_, Fail>(company_detail(c, &p, row).await?)
    })
    .await?;
    Ok(Json(d))
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct PatchCompany {
    /// The company's `updated_at` as read; a company changed since answers `409 stale`.
    pub updated_at: DateTime<Utc>,
    pub name: Option<String>,
    pub website: Option<String>,
    pub location: Option<String>,
    pub country: Option<String>,
    pub segment: Option<String>,
    pub sub_segment: Option<String>,
    pub notes: Option<String>,
}

#[utoipa::path(
    patch, path = "/api/sales/companies/{id}", tag = "sales",
    security(("session" = [])),
    params(("id" = Uuid, Path)),
    request_body = PatchCompany,
    responses((status = 200, body = CompanyDetail), (status = 404), (status = 409), (status = 422))
)]
async fn patch_company(
    State(state): State<AppState>,
    SalesUser(p): SalesUser,
    Path(id): Path<Uuid>,
    body: Result<Json<PatchCompany>, JsonRejection>,
) -> Result<Json<CompanyDetail>, Fail> {
    let now = state.clock.now();
    let company = SalesCompanyId(id);
    let d = with_user(&state.db, p.user_id, async |c| {
        if people::company(c, company).await?.is_none() {
            return Err(not_found());
        }
        let b = json_body(body)?;
        let patch = CompanyPatch {
            name: match &b.name {
                None => None,
                Some(n) => {
                    Some(record::clean_name(n).ok_or_else(|| unprocessable("invalid_name"))?)
                }
            },
            website: opt_text(&b.website, "invalid_website")?,
            location: opt_text(&b.location, "invalid_location")?,
            country: opt_country(&b.country)?,
            segment: opt_text(&b.segment, "invalid_segment")?,
            sub_segment: opt_text(&b.sub_segment, "invalid_sub_segment")?,
            notes: match &b.notes {
                None => None,
                Some(n) => Some(
                    record::clean_text(n, NOTE_MAX_CHARS)
                        .map_err(|Invalid| unprocessable("invalid_notes"))?,
                ),
            },
        };
        let row = write::patch_company(c, company, b.updated_at, &patch, now)
            .await
            .map_err(patch_fail)?;
        Ok::<_, Fail>(company_detail(c, &p, row).await?)
    })
    .await?;
    Ok(Json(d))
}

// ---------------------------------------------------------------------------------------------
// Assign
// ---------------------------------------------------------------------------------------------

/// Most records one assignment moves.
const ASSIGN_MAX: usize = 500;

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct AssignBody {
    #[serde(default)]
    pub company_ids: Vec<Uuid>,
    #[serde(default)]
    pub person_ids: Vec<Uuid>,
    /// A sales rep, or null to return them to the unassigned pool.
    pub to: Option<Uuid>,
    /// Giving leads to an SDR of the other market needs this (the confirm "This lead is
    /// International. Give it to Asha (India)?"); without it the answer is `409 other_market`.
    #[serde(default)]
    pub other_market_ok: bool,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct AssignResult {
    pub companies: usize,
    pub people: usize,
}

#[utoipa::path(
    post, path = "/api/sales/assign", tag = "sales",
    security(("session" = [])),
    request_body = AssignBody,
    responses(
        (status = 200, body = AssignResult),
        (status = 404),
        (status = 409, description = "other_market: some leads are of the other market than the SDR (`count`, `lead_market`, `rep_market`, `message`); send again with `other_market_ok`"),
        (status = 422)
    )
)]
async fn assign(
    State(state): State<AppState>,
    user: SalesUser,
    body: Result<Json<AssignBody>, JsonRejection>,
) -> Result<Json<AssignResult>, Fail> {
    user.require(Cap::SalesAssign)?;
    let SalesUser(p) = user;
    let b = json_body(body)?;
    let mut companies = b.company_ids.clone();
    companies.sort();
    companies.dedup();
    let mut persons = b.person_ids.clone();
    persons.sort();
    persons.dedup();
    if companies.len() + persons.len() > ASSIGN_MAX {
        return Err(unprocessable("too_many"));
    }
    if companies.is_empty() && persons.is_empty() {
        return Err(unprocessable("nothing_to_assign"));
    }
    let now = state.clock.now();
    let result = with_user(&state.db, p.user_id, async |c| {
        // Only a sales rep (or nobody) may receive them.
        let to = match b.to {
            None => None,
            Some(user) => {
                let reps = db::sales::access::sales_reps(c, p.studio_id).await?;
                if !reps.iter().any(|r| r.user_id.as_uuid() == user) {
                    return Err(unprocessable("not_a_rep"));
                }
                Some(domain::ids::UserId(user))
            }
        };
        // A lead stays in its market unless the manager confirms (22 Dec 2026).
        if let Some(to) = to
            && !b.other_market_ok
        {
            let mut ids = persons.clone();
            if !companies.is_empty() {
                let at: Vec<Uuid> = sqlx::query_scalar(
                    "select id from app.sales_people where company_id = any($1)",
                )
                .bind(&companies)
                .fetch_all(&mut *c)
                .await?;
                ids.extend(at);
            }
            if let Some(o) =
                super::markets::other_market(c, p.studio_id, to.as_uuid(), &ids).await?
            {
                return Err(o.fail(ids.len()));
            }
        }
        let gone = |e: sqlx::Error| match e {
            sqlx::Error::RowNotFound => not_found(),
            other => Fail::from(other),
        };
        // A parked lead given to another rep starts again with them (sdr #4, round 4).
        let mut moving = persons.clone();
        if !companies.is_empty() {
            let at: Vec<Uuid> =
                sqlx::query_scalar("select id from app.sales_people where company_id = any($1)")
                    .bind(&companies)
                    .fetch_all(&mut *c)
                    .await?;
            moving.extend(at);
        }
        let parked = people::parked_moving(c, &moving, to).await?;
        for co in &companies {
            people::assign_company(c, Some(p.user_id), SalesCompanyId(*co), to, now)
                .await
                .map_err(gone)?;
        }
        for pe in &persons {
            people::assign_person(c, Some(p.user_id), SalesPersonId(*pe), to, now)
                .await
                .map_err(gone)?;
        }
        people::unpark_moved(c, &parked, now).await?;
        Ok::<_, Fail>(AssignResult {
            companies: companies.len(),
            people: persons.len(),
        })
    })
    .await?;
    Ok(Json(result))
}

// ---------------------------------------------------------------------------------------------
// Statuses
// ---------------------------------------------------------------------------------------------

/// One status of the studio's list.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct StatusView {
    /// The key: never changes; what people, the timeline and every write name.
    pub code: String,
    /// The shown code (1 to 12 of A-Z, 0-9 and _; unique in the studio; editable).
    pub short_code: String,
    /// The name, shown wherever the status is.
    pub label: String,
    pub lane: Lane,
    pub colour: String,
    pub needs_follow_up: bool,
    pub quick_button: bool,
    pub hidden: bool,
    pub position: i32,
    /// One of the nine the tool relies on (UNKNOWN, NR, RE, NNF, MS, CO, DC, FU, CB): renamed,
    /// re-coded and hidden, never removed; their lane stays.
    pub system: bool,
    /// May be removed (every status but the nine).
    pub deletable: bool,
    /// People on it: everyone's for holders of `sales.settings`, else those the caller sees.
    pub people: i64,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct StatusesResponse {
    pub statuses: Vec<StatusView>,
    pub lost_reasons: Vec<String>,
    /// What a next action can be waiting for (CRM feedback, 14 Dec).
    pub waiting_for: Vec<String>,
}

/// The studio's statuses as views, by position.
pub(super) async fn status_views(
    c: &mut sqlx::PgConnection,
) -> Result<Vec<StatusView>, sqlx::Error> {
    Ok(db::sales::crm::status::status_rows(c)
        .await?
        .into_iter()
        .filter_map(|r| {
            let system = r.system();
            Some(StatusView {
                lane: Lane::parse(&r.lane)?,
                code: r.code,
                short_code: r.short_code,
                label: r.label,
                colour: r.colour,
                needs_follow_up: r.needs_follow_up,
                quick_button: r.quick_button,
                hidden: r.hidden,
                position: r.position,
                system,
                deletable: !system,
                people: r.people,
            })
        })
        .collect())
}

/// The studio's statuses (hidden ones included, flagged) and the reasons for "not going ahead".
pub(super) async fn statuses_of(
    c: &mut sqlx::PgConnection,
    studio: domain::ids::StudioId,
) -> Result<StatusesResponse, sqlx::Error> {
    let statuses = status_views(c).await?;
    let reasons = db::sales::settings::get::<LostReasonsKey>(c, studio).await?;
    let waiting = db::sales::settings::get::<WaitingForKey>(c, studio).await?;
    Ok(StatusesResponse {
        statuses,
        lost_reasons: reasons.0,
        waiting_for: waiting.0,
    })
}

#[utoipa::path(
    get, path = "/api/sales/statuses", tag = "sales",
    security(("session" = [])),
    responses((status = 200, body = StatusesResponse), (status = 404))
)]
async fn statuses(
    State(state): State<AppState>,
    SalesUser(p): SalesUser,
) -> Result<Json<StatusesResponse>, Fail> {
    let r = with_user(&state.db, p.user_id, async |c| {
        statuses_of(c, p.studio_id).await
    })
    .await?;
    Ok(Json(r))
}

/// This module's slice of the OpenAPI contract.
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(
        list_people,
        countries,
        create_person,
        get_person,
        patch_person,
        add_phone,
        update_phone,
        delete_phone,
        set_status,
        timeline_page,
        add_note,
        edit_entry,
        delete_entry,
        wrap_up,
        list_companies,
        create_company,
        get_company,
        patch_company,
        assign,
        statuses
    ),
    components(schemas(
        PersonListItem,
        PersonPage,
        PhoneView,
        PhoneBody,
        ColleagueView,
        AlsoHereView,
        PersonCounts,
        PersonDetail,
        LastNoteView,
        LastCallView,
        SentView,
        LeadProjectView,
        LeadCompanyView,
        CountriesInUse,
        IdResponse,
        CreatePerson,
        NewLeadCompany,
        NextActionBody,
        domain::sales::status::FollowUpAction,
        PatchPerson,
        PatchPhone,
        TimelineItem,
        TimelinePage,
        EntryEdit,
        SalesNoteBody,
        WrapUpResponse,
        WrapUp,
        SetStatus,
        SetStatusWithNote,
        CompanyListItem,
        CompanyPage,
        CreateSalesCompany,
        CompanyDetail,
        PatchCompany,
        AssignBody,
        AssignResult,
        StatusesResponse,
        StatusView
    ))
)]
pub struct Doc;
