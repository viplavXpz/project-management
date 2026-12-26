//! WhatsApp threads and templates. Owner: lane D. Path prefix: `/api/sales/whatsapp`.
//!
//! A rep chats with a person on the company number from the person's page. Sends go straight
//! to Meta through the sender in [`crate::sales_deps::whatsapp::WhatsAppDeps`]; they never touch
//! the notifier's outbox or its daily limit (owner's decision of 8 Dec). Free text only inside
//! the 24 hours after the person's last message, otherwise an approved template.
//!
//! Anything the caller may not see answers `404`. The one exception is an unassigned person
//! waiting in the Inbox, who answers `409 claim_first`: the rep may claim them.

use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Redirect, Response},
    routing::{get, post},
};
use chrono::{DateTime, Utc};
use db::sales::chat::messages::{self, MessageRow, NewOut};
use db::sales::chat::templates::{self, NewTemplate, TemplateRow};
use db::sales::google::connections;
use db::sales::{attachments, inbox as flags, live, people, settings, timeline};
use db::tx::with_user;
use domain::can::can;
use domain::capability::Cap;
use domain::ids::UserId;
use domain::sales::chat::refusal::{MAY_HAVE_GONE, UNREACHABLE, refusal_message};
use domain::sales::chat::templates::is_reminder_template;
use domain::sales::chat::{
    FillPerson, SendBlock, Window, check_send, fill, normalize_codes, render_preview,
    validate_template, window,
};
use domain::sales::followups::WhatsAppFollowUpKey;
use domain::sales::ids::SalesPersonId;
use domain::sales::inbox::Channel;
use domain::sales::live::SalesTopic;
use domain::sales::settings::{NumberHealth, NumberHealthKey, RepDayKey};
use domain::sales::timeline::{EntryKind, NewEntry};
use providers::{ProviderError, whatsapp::TemplateParam};
use serde::{Deserialize, Serialize};
use serde_json::json;
use uuid::Uuid;

use super::SalesUser;
use crate::{AppState, error::ApiError};

pub fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/api/sales/whatsapp/templates",
            get(templates_get).put(templates_put),
        )
        .route("/api/sales/whatsapp/media/{attachment_id}", get(media))
        .route("/api/sales/whatsapp/{person_id}", get(thread))
        .route("/api/sales/whatsapp/{person_id}/send", post(send))
        .route("/api/sales/whatsapp/{person_id}/follow-up", post(follow_up))
}

// ---------------------------------------------------------------------------------------------
// Shapes
// ---------------------------------------------------------------------------------------------

/// A picture or document that came with a message.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct WaMedia {
    /// Open it at `/api/sales/whatsapp/media/{id}`.
    pub id: Uuid,
    pub content_type: String,
    pub file_name: String,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct WaMessage {
    pub id: Uuid,
    /// `in` | `out`.
    pub direction: String,
    pub body: String,
    /// The template sent, when it was one.
    pub template: Option<String>,
    /// `queued` | `sent` | `delivered` | `read` | `failed`.
    pub status: String,
    /// Why it failed, in plain words.
    pub error: Option<String>,
    /// A failed send Meta did not answer for (a timeout, a 5xx): it may have gone, so Retry asks
    /// before sending a second copy (round 6, 4.8).
    pub may_have_gone: bool,
    pub sent_by: Option<Uuid>,
    pub at: DateTime<Utc>,
    pub media: Option<WaMedia>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct WaTemplate {
    pub name: String,
    pub language: String,
    pub label: String,
    /// What it says, for the team's eyes, with codes such as `{{first_name}}` (the same codes as
    /// email templates).
    pub preview: String,
    /// What each body parameter is filled with, in order: `first_name` | `company` | `rep_name`
    /// | `lead_email` | `rep_email`, or, for a meeting reminder's template, `meeting_at` |
    /// `meeting_when` | `meet_link`.
    pub params: Vec<String>,
    pub param_names: Vec<String>,
    pub active: bool,
    /// What it says once filled in for this person and rep (a thread's templates only), so the
    /// rep reads the message before it goes (review 6.3).
    pub filled: Option<String>,
    /// Which leads it is for (22 Dec 2026): a lead's thread offers only its market's and both.
    pub market: domain::sales::market::TemplateMarket,
}

impl From<TemplateRow> for WaTemplate {
    fn from(t: TemplateRow) -> Self {
        WaTemplate {
            name: t.name,
            language: t.language,
            label: t.label,
            // Old `{first_name}` previews read as `{{first_name}}`, the one syntax (review 2.3).
            preview: normalize_codes(&t.preview),
            params: t.params,
            param_names: t.param_names,
            active: t.active,
            filled: None,
            market: domain::sales::market::TemplateMarket::parse(&t.market).unwrap_or_default(),
        }
    }
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct WaThread {
    /// Newest first; `before` the last one's id for the next page.
    pub messages: Vec<WaMessage>,
    pub window: Window,
    pub opted_out: bool,
    pub do_not_contact: bool,
    /// A message of some kind can be sent (not opted out, not do-not-contact, has a main number).
    pub can_send: bool,
    /// Why not, when `can_send` is false: `do_not_contact` | `opted_out` | `no_main_number`.
    pub send_block: Option<String>,
    pub templates: Vec<WaTemplate>,
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
pub struct WaThreadQuery {
    /// A message id of this thread: the page of messages before it.
    pub before: Option<Uuid>,
    /// 1 to 200 (default 50).
    pub limit: Option<i64>,
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct WaSendBody {
    /// Free text (inside the 24-hour window).
    pub text: Option<String>,
    /// The name of an approved template.
    pub template: Option<String>,
    /// The newest message the rep had on screen. Sending clears the Inbox flag only up to this
    /// moment, so a reply that arrived while typing keeps its row. Default: now.
    pub seen_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct WaSendResult {
    pub message: WaMessage,
    /// It did the lead's WhatsApp next action that was due, which now comes back in two working
    /// days waiting for the reply (audit 23 Dec): the page asks "What next?" (CRM feedback, 14
    /// Dec).
    pub next_action_cleared: bool,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct WaTemplates {
    pub templates: Vec<WaTemplate>,
    /// The sending number's quality rating, from the daily check.
    pub number_health: NumberHealth,
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct WaTemplateIn {
    pub name: String,
    pub language: String,
    pub label: String,
    #[serde(default)]
    pub preview: String,
    #[serde(default)]
    pub params: Vec<String>,
    #[serde(default)]
    pub param_names: Vec<String>,
    #[serde(default = "yes")]
    pub active: bool,
    /// India, International or both (the default).
    #[serde(default)]
    pub market: domain::sales::market::TemplateMarket,
}

fn yes() -> bool {
    true
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct WaTemplatesIn {
    pub templates: Vec<WaTemplateIn>,
}

/// Whether a stored failure says the send may have gone: the rep's words, or the meeting reminder
/// job's.
fn may_have_gone(error: Option<&str>) -> bool {
    matches!(error, Some(e) if e == MAY_HAVE_GONE || e == crate::sales_jobs::reminders::MAY_HAVE_GONE)
}

fn message_out(m: &MessageRow, media: Option<WaMedia>) -> WaMessage {
    WaMessage {
        id: m.id,
        direction: m.direction.clone(),
        body: m.body.clone(),
        template: m.template.clone(),
        status: m.status.clone(),
        error: m.error.clone(),
        may_have_gone: m.status == "failed" && may_have_gone(m.error.as_deref()),
        sent_by: m.sent_by,
        at: m.at,
        media,
    }
}

/// The reason a rep may not act on a person they cannot see.
pub(super) enum Gate {
    /// An unassigned row waiting in the Inbox: claim it first.
    ClaimFirst,
    NotFound,
}

impl Gate {
    pub(super) fn into_response(self) -> Result<Response, ApiError> {
        match self {
            Gate::ClaimFirst => Ok(refusal(StatusCode::CONFLICT, "claim_first", None)),
            Gate::NotFound => Err(ApiError::NotFound),
        }
    }
}

/// `{ "error": code, "code": code, "message"? }` with `status`.
pub(super) fn refusal(status: StatusCode, code: &str, message: Option<&str>) -> Response {
    let mut body = json!({ "error": code, "code": code });
    if let Some(m) = message {
        body["message"] = json!(m);
    }
    (status, Json(body)).into_response()
}

/// Why this person is not visible: claimable (an unassigned Inbox row) or simply not there.
pub(super) async fn gate(
    c: &mut sqlx::PgConnection,
    person: SalesPersonId,
) -> Result<Gate, sqlx::Error> {
    Ok(if db::sales::chat::inbox::claimable(c, person).await? {
        Gate::ClaimFirst
    } else {
        Gate::NotFound
    })
}

async fn media_of(
    c: &mut sqlx::PgConnection,
    m: &MessageRow,
) -> Result<Option<WaMedia>, sqlx::Error> {
    let Some(id) = m.attachment_id else {
        return Ok(None);
    };
    Ok(attachments::get(c, id).await?.map(|a| WaMedia {
        id: a.id,
        content_type: a.content_type,
        file_name: a.file_name,
    }))
}

// ---------------------------------------------------------------------------------------------
// The thread
// ---------------------------------------------------------------------------------------------

#[utoipa::path(
    get, path = "/api/sales/whatsapp/{person_id}", tag = "sales",
    security(("session" = [])),
    params(("person_id" = Uuid, Path), WaThreadQuery),
    responses(
        (status = 200, body = WaThread),
        (status = 404, description = "not_found"),
        (status = 409, description = "claim_first")
    )
)]
async fn thread(
    State(state): State<AppState>,
    SalesUser(p): SalesUser,
    Path(id): Path<Uuid>,
    Query(q): Query<WaThreadQuery>,
) -> Result<Response, ApiError> {
    let person = SalesPersonId(id);
    let now = state.clock.now();
    let out = with_user(&state.db, p.user_id, async |c| {
        let Some(row) = people::person(c, person).await? else {
            return Ok::<_, ApiError>(Err(gate(c, person).await?));
        };
        let rows = messages::page(c, person, q.before, q.limit.unwrap_or(50)).await?;
        let mut msgs = Vec::with_capacity(rows.len());
        for m in &rows {
            let media = media_of(c, m).await?;
            msgs.push(message_out(m, media));
        }
        let last_in = messages::last_inbound_at(c, person).await?;
        let has_main = people::phones(c, person)
            .await?
            .iter()
            .any(|ph| ph.is_main && ph.callable());
        let block = check_send(
            row.do_not_contact,
            row.whatsapp_opt_out,
            has_main,
            Window::TemplateRequired,
            true,
        )
        .err();
        // Each template as it will read for this person, signed by this rep (the same fill as a send).
        let rep_name: String =
            sqlx::query_scalar("select display_name from app.users where id = $1")
                .bind(p.user_id.as_uuid())
                .fetch_optional(&mut *c)
                .await?
                .unwrap_or_default();
        let company = match row.company_id {
            Some(cid) => people::company(c, domain::sales::ids::SalesCompanyId(cid))
                .await?
                .map(|co| co.name),
            None => None,
        };
        let rep_email = sender_email(c, p.user_id).await?;
        // Only the lead's market's templates and those for both (22 Dec 2026).
        let lead_market = domain::sales::market::Market::parse(&row.market)
            .unwrap_or(domain::sales::market::Market::India);
        let templates = templates::list(c, true)
            .await?
            .into_iter()
            .filter(|t| !is_reminder_template(&t.params))
            .filter(|t| {
                domain::sales::market::TemplateMarket::parse(&t.market)
                    .unwrap_or_default()
                    .offers(lead_market)
            })
            .map(|t| {
                let values = fill(
                    &t.params,
                    &FillPerson {
                        name: &row.name,
                        company: company.as_deref(),
                        email: row.email.as_deref(),
                        rep_email: Some(&rep_email),
                    },
                    &rep_name,
                );
                let filled = render_preview(&t.name, &t.preview, &t.params, &values);
                WaTemplate {
                    filled: Some(filled),
                    ..WaTemplate::from(t)
                }
            })
            .collect();
        Ok(Ok(WaThread {
            messages: msgs,
            window: window(last_in, now),
            opted_out: row.whatsapp_opt_out,
            do_not_contact: row.do_not_contact,
            can_send: block.is_none(),
            send_block: block.map(|b| b.code().to_string()),
            templates,
        }))
    })
    .await?;
    match out {
        Ok(t) => Ok(Json(t).into_response()),
        Err(g) => g.into_response(),
    }
}

// ---------------------------------------------------------------------------------------------
// Sending
// ---------------------------------------------------------------------------------------------

/// The longest text WhatsApp takes.
const MAX_TEXT: usize = 4096;

fn clean_text(t: &str) -> String {
    t.chars()
        .filter(|c| *c >= ' ' || matches!(c, '\t' | '\n'))
        .collect::<String>()
        .trim()
        .to_string()
}

/// The `Idempotency-Key` header, when sent: printable, at most 200 characters.
fn idempotency_key(headers: &HeaderMap) -> Result<Option<String>, ApiError> {
    match headers.get("idempotency-key") {
        None => Ok(None),
        Some(v) => {
            let v = v.to_str().map_err(|_| ApiError::InvalidRequest)?.trim();
            if v.is_empty() || v.len() > 200 || !v.is_ascii() {
                return Err(ApiError::InvalidRequest);
            }
            Ok(Some(v.to_string()))
        }
    }
}

enum Prep {
    Gate(Gate),
    Blocked(SendBlock),
    Replay(Box<MessageRow>),
    Go(Box<Go>),
}

struct Go {
    message: MessageRow,
    to: String,
    text: String,
    template: Option<(TemplateRow, Vec<String>)>,
    zone: String,
    owner: Option<Uuid>,
}

#[utoipa::path(
    post, path = "/api/sales/whatsapp/{person_id}/send", tag = "sales",
    security(("session" = [])),
    params(
        ("person_id" = Uuid, Path),
        ("Idempotency-Key" = Option<String>, Header, description = "The same key sends once")
    ),
    request_body = WaSendBody,
    responses(
        (status = 201, body = WaSendResult),
        (status = 404, description = "not_found"),
        (status = 409, description = "template_required | opted_out | do_not_contact | no_main_number | claim_first"),
        (status = 422, description = "invalid"),
        (status = 502, description = "provider_refused")
    )
)]
async fn send(
    State(state): State<AppState>,
    SalesUser(p): SalesUser,
    Path(id): Path<Uuid>,
    headers: HeaderMap,
    body: Result<Json<WaSendBody>, axum::extract::rejection::JsonRejection>,
) -> Result<Response, ApiError> {
    let person = SalesPersonId(id);
    let now = state.clock.now();
    let Json(body) = body.map_err(ApiError::bad_json)?;
    let idem = idempotency_key(&headers)?;
    let (text, template_name) = match (&body.text, &body.template) {
        (Some(t), None) => {
            let t = clean_text(t);
            if t.is_empty() || t.chars().count() > MAX_TEXT {
                return Err(ApiError::BadBody(Some("text".into())));
            }
            (Some(t), None)
        }
        (None, Some(n)) if !n.trim().is_empty() => (None, Some(n.trim().to_string())),
        _ => return Err(ApiError::BadBody(Some("text".into()))),
    };
    let seen_at = body.seen_at.map_or(now, |s| s.min(now));

    deliver(&state, &p, person, idem, text, template_name, seen_at, now).await
}

/// The address the rep sends from (`{{rep_email}}`): their connected Google one, else the
/// portal's.
async fn sender_email(c: &mut sqlx::PgConnection, rep: UserId) -> Result<String, sqlx::Error> {
    Ok(match connections::get(c, rep).await? {
        Some(g) => g.email,
        None => connections::me(c, rep).await?.0,
    })
}

/// Send `text` or the template `template_name` to `person` as `p` (the rules, the provider, the
/// record): the one send path of the sales area.
#[allow(clippy::too_many_arguments)]
async fn deliver(
    state: &AppState,
    p: &domain::principal::Principal,
    person: SalesPersonId,
    idem: Option<String>,
    text: Option<String>,
    template_name: Option<String>,
    seen_at: DateTime<Utc>,
    now: DateTime<Utc>,
) -> Result<Response, ApiError> {
    // 1. Check the rules and save the message as queued (so a repeat press finds it).
    let prep = with_user(&state.db, p.user_id, async |c| {
        let Some(row) = people::person(c, person).await? else {
            return Ok::<_, ApiError>(Prep::Gate(gate(c, person).await?));
        };
        // The same key again: the answer of the first press, nothing more is sent.
        if let Some(key) = &idem
            && let Some(existing) = sqlx::query_as::<_, MessageRow>(&format!(
                "select {} from app.sales_wa_messages where studio_id = $1 and sent_by = $2 and idem_key = $3",
                messages::MESSAGE_COLS
            ))
            .bind(p.studio_id.as_uuid())
            .bind(p.user_id.as_uuid())
            .bind(key)
            .fetch_optional(&mut *c)
            .await?
        {
            return Ok(Prep::Replay(Box::new(existing)));
        }
        let main = people::phones(c, person)
            .await?
            .into_iter()
            .find(|ph| ph.is_main && ph.callable());
        let last_in = messages::last_inbound_at(c, person).await?;
        if let Err(b) = check_send(
            row.do_not_contact,
            row.whatsapp_opt_out,
            main.is_some(),
            window(last_in, now),
            template_name.is_some(),
        ) {
            return Ok(Prep::Blocked(b));
        }
        let Some(main) = main else {
            return Ok(Prep::Blocked(SendBlock::NoMainNumber));
        };
        let rep_name: String =
            sqlx::query_scalar("select display_name from app.users where id = $1")
                .bind(p.user_id.as_uuid())
                .fetch_optional(&mut *c)
                .await?
                .unwrap_or_default();
        let (stored_body, template) = match &template_name {
            None => (text.clone().unwrap_or_default(), None),
            Some(name) => {
                let Some(t) = templates::active_by_name(c, name)
                    .await?
                    .filter(|t| !is_reminder_template(&t.params))
                else {
                    return Err(ApiError::Unprocessable("unknown_template"));
                };
                // A template of the other market is not this lead's to send (22 Dec 2026).
                let lead_market = domain::sales::market::Market::parse(&row.market)
                    .unwrap_or(domain::sales::market::Market::India);
                if !domain::sales::market::TemplateMarket::parse(&t.market)
                    .unwrap_or_default()
                    .offers(lead_market)
                {
                    return Err(ApiError::Unprocessable("template_not_for_market"));
                }
                let company = match row.company_id {
                    Some(cid) => {
                        people::company(c, domain::sales::ids::SalesCompanyId(cid))
                            .await?
                            .map(|co| co.name)
                    }
                    None => None,
                };
                let rep_email = sender_email(c, p.user_id).await?;
                let values = fill(
                    &t.params,
                    &FillPerson {
                        name: &row.name,
                        company: company.as_deref(),
                        email: row.email.as_deref(),
                        rep_email: Some(&rep_email),
                    },
                    &rep_name,
                );
                (render_preview(&t.name, &t.preview, &t.params, &values), Some((t, values)))
            }
        };
        let zone = settings::rep_get::<RepDayKey>(c, p.user_id).await?.time_zone;
        let begun = messages::begin_send(
            c,
            &NewOut {
                studio: p.studio_id,
                person,
                rep: p.user_id,
                idem_key: idem.as_deref(),
                template: template.as_ref().map(|(t, _)| t.name.as_str()),
                body: &stored_body,
                now,
            },
        )
        .await?;
        if begun.replay {
            return Ok(Prep::Replay(Box::new(begun.message)));
        }
        Ok(Prep::Go(Box::new(Go {
            message: begun.message,
            to: main.e164,
            text: text.clone().unwrap_or_default(),
            template,
            zone,
            owner: row.owner_id,
        })))
    })
    .await?;

    let go = match prep {
        Prep::Gate(g) => return g.into_response(),
        Prep::Blocked(b) => return Ok(refusal(StatusCode::CONFLICT, b.code(), None)),
        Prep::Replay(m) => {
            let media = None;
            return Ok((
                StatusCode::CREATED,
                Json(WaSendResult {
                    message: message_out(&m, media),
                    next_action_cleared: false,
                }),
            )
                .into_response());
        }
        Prep::Go(g) => g,
    };

    // 2. Straight to Meta, through the sender sales uses (never the notifier's outbox).
    let sender = state.sales.whatsapp.sender(state);
    let sent = match &go.template {
        None => sender.send_text(&go.to, &go.text).await,
        Some((t, values)) => {
            let params: Vec<TemplateParam> = values
                .iter()
                .enumerate()
                .map(|(i, v)| TemplateParam {
                    name: t.param_names.get(i).filter(|n| !n.is_empty()).cloned(),
                    value: v.clone(),
                })
                .collect();
            sender
                .send_named_template(&go.to, &t.name, &t.language, &params)
                .await
        }
    };

    // 3. Record what happened.
    match sent {
        Ok(wa_id) => {
            let message = with_user(&state.db, p.user_id, async |c| {
                let m = messages::complete_send(c, go.message.id, &wa_id.0).await?;
                if !messages::has_earlier_out_today(c, person, m.id, &go.zone, now).await? {
                    let summary = match &m.template {
                        Some(t) => format!("Sent the {t} WhatsApp template."),
                        None => "Sent a WhatsApp message.".to_string(),
                    };
                    timeline::add(
                        c,
                        p.studio_id,
                        &NewEntry {
                            person,
                            at: now,
                            actor: Some(p.user_id),
                            kind: EntryKind::WhatsApp,
                            summary,
                            data: json!({ "direction": "out" }),
                            ref_id: Some(m.id),
                        },
                    )
                    .await?;
                }
                // Replying handles the WhatsApp flag, up to what the rep had seen.
                flags::clear(c, person, Channel::WhatsApp, seen_at).await?;
                // A due WhatsApp next action is done (CRM feedback, 14 Dec): it comes back in two
                // working days, waiting for the reply (audit 23 Dec).
                let today = now
                    .with_timezone(
                        &go.zone
                            .parse::<chrono_tz::Tz>()
                            .unwrap_or(chrono_tz::Asia::Kolkata),
                    )
                    .date_naive();
                let cleared = db::sales::people::move_due_action(
                    c,
                    p.studio_id,
                    p.user_id,
                    person,
                    domain::sales::status::FollowUpAction::WhatsApp,
                    today,
                    now,
                )
                .await?;
                if let Some(owner) = go.owner {
                    live::hint_user(
                        c,
                        p.studio_id,
                        domain::ids::UserId(owner),
                        SalesTopic::Person,
                        Some(person.as_uuid()),
                    )
                    .await?;
                }
                Ok::<_, ApiError>((m, cleared))
            })
            .await?;
            let (message, cleared) = message;
            // A 131050 that came before the send was saved opted out only what the rep may change:
            // everyone else with the number is opted out here (B18; round 6, 4.2).
            if message.status == "failed"
                && domain::sales::chat::refusal::says_stopped_marketing(message.error.as_deref())
            {
                db::sales::with_system(&state.db, p.studio_id, async |c| {
                    db::sales::chat::inbound::opt_out_stopped_marketing(
                        c,
                        p.studio_id,
                        person,
                        message.id,
                        now,
                    )
                    .await
                })
                .await?;
            }
            Ok((
                StatusCode::CREATED,
                Json(WaSendResult {
                    message: message_out(&message, None),
                    next_action_cleared: cleared,
                }),
            )
                .into_response())
        }
        Err(e) => {
            let (detail, transient) = match &e {
                ProviderError::Rejected(d) => (d.as_str(), false),
                ProviderError::Unavailable(d) => (d.as_str(), true),
            };
            let code = providers::whatsapp::refusal_code(detail);
            // No answer after Meta may have taken it (a timeout, a 5xx): it may have gone. The
            // rep is told to look in the conversation before sending again (round 4, 6.4), and
            // the thread keeps the same rep-facing words, never the reminder job's (round 5, 4.3).
            let may_have_gone = !providers::whatsapp::surely_not_sent(&e);
            let (words, stored) = if may_have_gone {
                (MAY_HAVE_GONE, MAY_HAVE_GONE)
            } else if code.is_none() && transient {
                (UNREACHABLE, UNREACHABLE)
            } else {
                (refusal_message(code), refusal_message(code))
            };
            tracing::warn!(meta_error = ?code, transient, may_have_gone, "sales whatsapp send refused");
            with_user(&state.db, p.user_id, async |c| {
                messages::fail_send(c, go.message.id, stored).await?;
                Ok::<_, ApiError>(())
            })
            .await?;
            // Meta's 131050: they stopped marketing messages from us, so everyone with the
            // number is opted out, as B14's signal does (B18, the owner, 26 Dec).
            if domain::sales::chat::refusal::stopped_marketing(code) {
                db::sales::with_system(&state.db, p.studio_id, async |c| {
                    db::sales::chat::inbound::opt_out_stopped_marketing(
                        c,
                        p.studio_id,
                        person,
                        go.message.id,
                        now,
                    )
                    .await
                })
                .await?;
            }
            Ok(refusal(
                StatusCode::BAD_GATEWAY,
                "provider_refused",
                Some(words),
            ))
        }
    }
}

/// `POST /api/sales/whatsapp/{person_id}/follow-up`: the one-click WhatsApp after an email with
/// files (the "Brochure" template's PDF; Send brochure until 17 Dec).
/// Sends the template the sales lead chose (`chat.follow_up`, `cgi_call_followup` by default)
/// through the same path and rules as any send: opted out and do-not-contact refuse; a template
/// may go outside the 24-hour window.
#[utoipa::path(
    post, path = "/api/sales/whatsapp/{person_id}/follow-up", tag = "sales",
    security(("session" = [])),
    params(
        ("person_id" = Uuid, Path),
        ("Idempotency-Key" = Option<String>, Header, description = "The same key sends once")
    ),
    responses(
        (status = 201, body = WaSendResult),
        (status = 404, description = "not_found"),
        (status = 409, description = "opted_out | do_not_contact | no_main_number | claim_first"),
        (status = 422, description = "unknown_template: the chosen template is gone or off"),
        (status = 502, description = "provider_refused")
    )
)]
async fn follow_up(
    State(state): State<AppState>,
    SalesUser(p): SalesUser,
    Path(id): Path<Uuid>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let person = SalesPersonId(id);
    let now = state.clock.now();
    let idem = idempotency_key(&headers)?;
    let template = with_user(&state.db, p.user_id, async |c| {
        settings::get::<WhatsAppFollowUpKey>(c, p.studio_id).await
    })
    .await?
    .template;
    deliver(&state, &p, person, idem, None, Some(template), now, now).await
}

// ---------------------------------------------------------------------------------------------
// Media
// ---------------------------------------------------------------------------------------------

#[utoipa::path(
    get, path = "/api/sales/whatsapp/media/{attachment_id}", tag = "sales",
    security(("session" = [])),
    params(("attachment_id" = Uuid, Path)),
    responses((status = 302, description = "To the picture or document"), (status = 404))
)]
async fn media(
    State(state): State<AppState>,
    SalesUser(p): SalesUser,
    Path(id): Path<Uuid>,
) -> Result<Response, ApiError> {
    let row = with_user(&state.db, p.user_id, async |c| {
        attachments::get(c, id).await
    })
    .await?;
    let Some(a) = row.filter(|a| a.kind == "whatsapp_media") else {
        return Err(ApiError::NotFound);
    };
    // Only common pictures, PDF, sound and mp4 open in the browser, with their own type; anything
    // else a lead sends (HTML, SVG, ...) is a download, never a page of the CRM (round 2, 5.12).
    let (content_type, disposition) =
        crate::sales_jobs::whatsapp::served_as(&a.content_type, &a.file_name);
    let signed = state
        .storage
        .presign_get(
            &a.object_key,
            std::time::Duration::from_secs(300),
            state.clock.now(),
            &content_type,
            disposition,
        )
        .await?;
    Ok(Redirect::temporary(&signed.url).into_response())
}

// ---------------------------------------------------------------------------------------------
// Templates
// ---------------------------------------------------------------------------------------------

#[utoipa::path(
    get, path = "/api/sales/whatsapp/templates", tag = "sales",
    security(("session" = [])),
    responses((status = 200, body = WaTemplates), (status = 404))
)]
async fn templates_get(
    State(state): State<AppState>,
    user: SalesUser,
) -> Result<Json<WaTemplates>, ApiError> {
    let p = &user.0;
    let all = can(p, Cap::SalesSettings, None);
    let out = with_user(&state.db, p.user_id, async |c| {
        let mut list = templates::list(c, !all).await?;
        // The reminders' own templates are not the reps' to send.
        list.retain(|t| all || !is_reminder_template(&t.params));
        let health = settings::get::<NumberHealthKey>(c, p.studio_id).await?;
        Ok::<_, ApiError>(WaTemplates {
            templates: list.into_iter().map(WaTemplate::from).collect(),
            number_health: health,
        })
    })
    .await?;
    Ok(Json(out))
}

#[utoipa::path(
    put, path = "/api/sales/whatsapp/templates", tag = "sales",
    security(("session" = [])),
    request_body = WaTemplatesIn,
    responses(
        (status = 200, body = WaTemplates),
        (status = 404),
        (status = 422, description = "too_many_templates | duplicate_template | template_in_use (the follow-up or a meeting reminder template narrowed to one market; `setting` says which)")
    )
)]
async fn templates_put(
    State(state): State<AppState>,
    user: SalesUser,
    body: Result<Json<WaTemplatesIn>, axum::extract::rejection::JsonRejection>,
) -> Result<Json<WaTemplates>, super::people::Fail> {
    user.require(Cap::SalesSettings)?;
    let Json(body) = body.map_err(ApiError::bad_json)?;
    let p = &user.0;
    if body.templates.len() > 50 {
        return Err(ApiError::Unprocessable("too_many_templates").into());
    }
    let mut seen = std::collections::HashSet::new();
    let mut new = Vec::new();
    for t in body.templates {
        validate_template(&t.name, &t.language, &t.params, &t.param_names)
            .map_err(|_| ApiError::BadBody(Some("templates".into())))?;
        if t.label.trim().is_empty()
            || t.label.chars().count() > 80
            || t.preview.chars().count() > 1024
        {
            return Err(ApiError::BadBody(Some("templates".into())).into());
        }
        if !seen.insert(t.name.clone()) {
            return Err(ApiError::Unprocessable("duplicate_template").into());
        }
        new.push(NewTemplate {
            name: t.name,
            language: t.language,
            label: t.label.trim().to_string(),
            preview: normalize_codes(&t.preview),
            params: t.params,
            param_names: t.param_names,
            active: t.active,
            market: t.market.as_str().to_string(),
        });
    }
    let now = state.clock.now();
    let out = with_user(&state.db, p.user_id, async |c| {
        // A template a setting sends to every lead stays for both markets (22 Dec 2026).
        let current = templates::list(c, false).await?;
        // In use: the follow-up template (when one is chosen), and the reminders' own while a
        // reminder that is on goes on WhatsApp.
        let follow = settings::get::<WhatsAppFollowUpKey>(c, p.studio_id)
            .await?
            .template;
        let follow = follow.trim();
        let reminders_on = settings::get::<domain::sales::reminders::ScheduleKey>(c, p.studio_id)
            .await?
            .reminders
            .iter()
            .any(|r| r.on && r.whatsapp);
        for t in new.iter().filter(|t| t.market != "both") {
            let changed = current
                .iter()
                .find(|c| c.name == t.name)
                .is_none_or(|c| c.market != t.market);
            if !changed {
                continue;
            }
            if !follow.is_empty() && t.name == follow {
                return Err(super::markets::template_in_use("follow_up"));
            }
            if reminders_on
                && [
                    domain::sales::reminders::WA_TEMPLATE,
                    domain::sales::reminders::WA_TEMPLATE_NO_LINK,
                ]
                .contains(&t.name.as_str())
            {
                return Err(super::markets::template_in_use("meeting_reminders"));
            }
        }
        templates::replace_all(c, p.studio_id, p.user_id, &new, now).await?;
        let list = templates::list(c, false).await?;
        let health = settings::get::<NumberHealthKey>(c, p.studio_id).await?;
        Ok::<_, super::people::Fail>(WaTemplates {
            templates: list.into_iter().map(WaTemplate::from).collect(),
            number_health: health,
        })
    })
    .await?;
    Ok(Json(out))
}

/// This module's slice of the OpenAPI contract.
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(thread, send, follow_up, media, templates_get, templates_put),
    components(schemas(
        WaMessage,
        WaMedia,
        WaTemplate,
        WaThread,
        WaSendBody,
        WaSendResult,
        WaTemplates,
        WaTemplateIn,
        WaTemplatesIn,
        Window,
        NumberHealth
    ))
)]
pub struct Doc;
