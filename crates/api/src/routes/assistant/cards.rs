//! Change cards (design 5.3). A card is made by the chat (`crate::assistant::cards`); here the
//! panel reads one back, confirms it, answers its questions or cancels it. Each card route is its
//! maker's alone: anyone else's card, or none, is the uniform `404` (row-level security).
//!
//! - `GET /api/assistant/cards/{id}`: the card. A card past its 30 minutes reads as `expired`.
//! - `POST …/{id}/confirm {lines}`: run the ticked lines through their real routes as the person
//!   (`crate::assistant::apply`), and answer what became of each line. The card moves to
//!   `applying` under a row lock first, so it runs once: a card already confirmed, cancelled or
//!   replaced by a newer one is `409 card_used` (with a plain `message`); one past its 30
//!   minutes `410 card_expired`. A line that asks first leaves the card `asked`.
//! - `POST …/{id}/answer {line, choice, reason?}`: the answer to the asked line, with the chosen
//!   option applied (the page's own consent or choice); the run goes on from that line. "Open
//!   the record form" ends the run. Only an `asked` card takes an answer (`409 card_used`).
//! - `POST …/{id}/cancel`: an open or asked card is cancelled (`204`); anything else
//!   `409 card_used`.
//!
//! Confirm and answer run only while the studio's helper is switched on: switched off (Admin,
//! System), they are `409 assistant_off` with the panel's sentence, and nothing runs. Reading and
//! cancelling a card still work.
//!
//! The lines run in a task of their own: a Confirm whose caller goes away (or times out) still
//! finishes and keeps what became of each line.

use axum::{
    Json, Router,
    extract::{Path, State, rejection::JsonRejection},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use chrono::{DateTime, SecondsFormat, Utc};
use db::tx::{with_user, with_user_read_only};
use domain::assistant::card::{CardLine, LineOutcome, Then};
use domain::principal::Principal;
use serde::{Deserialize, Serialize};
use serde_json::json;
use uuid::Uuid;

use crate::assistant::apply::{self, Progress, Replay};
use crate::{AppState, error::ApiError, extract::Authed};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/assistant/cards/{id}", get(read))
        .route("/api/assistant/cards/{id}/confirm", post(confirm))
        .route("/api/assistant/cards/{id}/answer", post(answer))
        .route("/api/assistant/cards/{id}/cancel", post(cancel))
}

/// The plain words of `409 card_used`.
pub const CARD_USED: &str = "This card can't be used again: it was already confirmed, cancelled or replaced by a newer one.";

/// One line of a card, as the person reads it.
#[derive(Debug, Clone, PartialEq, Serialize, utoipa::ToSchema)]
pub struct CardLineView {
    /// The line's number, from 1.
    pub n: u16,
    /// What the line does, in the server's words.
    pub text: String,
    /// What the person should know before confirming ("Emails Riya", "The client is notified").
    #[serde(skip_serializing_if = "Option::is_none")]
    pub warning: Option<String>,
    /// The server could prepare the line. A line that was not is never applied: the panel shows
    /// why it has no tick box.
    pub prepared: bool,
    /// The portal's own page for this line (a path, prefilled where the page takes it), so the
    /// person can make the change by hand. Left out when no page fits.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub edit_href: Option<String>,
}

/// Where a card stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum CardState {
    /// Waiting for Confirm or Cancel.
    Open,
    /// Being applied.
    Applying,
    /// A line asked first; waiting for the person's answer.
    Asked,
    Done,
    Cancelled,
    /// Not confirmed (or a question not answered) within 30 minutes: it can no longer be.
    Expired,
    /// Its run was cut off (a failed write, a restart): `outcomes` are what is known to have
    /// happened, the rest `unknown`. Nothing more of it runs; it cannot be cancelled.
    Interrupted,
}

/// A change card: what the helper will do once the person confirms it.
#[derive(Debug, Clone, PartialEq, Serialize, utoipa::ToSchema)]
pub struct CardView {
    pub id: Uuid,
    pub lines: Vec<CardLineView>,
    /// When it can no longer be confirmed.
    pub expires_at: String,
    pub state: CardState,
    /// What became of each line, once confirmed (empty before).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub outcomes: Vec<CardOutcomeView>,
}

/// One answer to a line that asked first.
#[derive(Debug, Clone, PartialEq, Serialize, utoipa::ToSchema)]
pub struct CardChoiceView {
    /// What to send back as `choice`.
    pub id: String,
    /// The page's button.
    pub label: String,
    /// Send the reason the client will read with it ("Ask the client").
    pub needs_reason: bool,
}

/// What became of one line.
#[derive(Debug, Clone, PartialEq, Serialize, utoipa::ToSchema)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum CardOutcomeView {
    /// Done, as a click in the page would have. `href`: the page of what it made (a new
    /// project's page), to go on from there.
    Applied {
        n: u16,
        #[serde(skip_serializing_if = "Option::is_none")]
        href: Option<String>,
    },
    /// The route refused it. The web words `code` (and a 429's `limit`) as the page does;
    /// `message` is a plain sentence for a code it does not know.
    Failed {
        n: u16,
        status: u16,
        code: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        limit: Option<String>,
        message: String,
    },
    /// The route asks first, in the page's words; answer with one of `choices` (none: the
    /// page offers nothing here, and the run ended).
    Asked {
        n: u16,
        question: String,
        choices: Vec<CardChoiceView>,
    },
    /// Recording the client's agreement is the page's own form: open it on this milestone. The
    /// run ended here.
    OpenRecordForm {
        n: u16,
        project_id: Uuid,
        milestone_id: Uuid,
    },
    /// Not run; `reason` says why.
    NotApplied { n: u16, reason: String },
    /// Runs after the answer to an earlier line (or is running now).
    Waiting { n: u16 },
    /// The run was interrupted with no record of this line: it may or may not have happened.
    Unknown { n: u16, reason: String },
}

/// The page of what an applied line made: a new project's.
fn made_href(line: &CardLine, result: Option<&serde_json::Value>) -> Option<String> {
    if line.tool != "create_project" {
        return None;
    }
    let id: Uuid = result?["project_id"].as_str()?.parse().ok()?;
    Some(format!("/projects/{id}"))
}

/// `interrupted`: a line without an outcome is unknown, not waiting.
fn outcome_view(line: &CardLine, o: Option<&LineOutcome>, interrupted: bool) -> CardOutcomeView {
    let n = line.n;
    match o {
        None if interrupted => CardOutcomeView::Unknown {
            n,
            reason: apply::UNKNOWN.to_string(),
        },
        None => CardOutcomeView::Waiting { n },
        Some(LineOutcome::Applied { result }) => CardOutcomeView::Applied {
            n,
            href: made_href(line, result.as_ref()),
        },
        Some(LineOutcome::Failed {
            status,
            code,
            limit,
            message,
        }) => CardOutcomeView::Failed {
            n,
            status: *status,
            code: code.clone(),
            limit: limit.clone(),
            message: message.clone(),
        },
        Some(LineOutcome::Asked { question, choices }) => CardOutcomeView::Asked {
            n,
            question: question.clone(),
            choices: choices
                .iter()
                .map(|c| CardChoiceView {
                    id: c.id.clone(),
                    label: c.label.clone(),
                    needs_reason: c.needs_reason,
                })
                .collect(),
        },
        Some(LineOutcome::OpenRecordForm {
            project_id,
            milestone_id,
        }) => CardOutcomeView::OpenRecordForm {
            n,
            project_id: *project_id,
            milestone_id: *milestone_id,
        },
        Some(LineOutcome::NotApplied { reason }) => CardOutcomeView::NotApplied {
            n,
            reason: reason.clone(),
        },
    }
}

fn outcome_views(lines: &[CardLine], progress: &Progress) -> Vec<CardOutcomeView> {
    views(lines, progress, false)
}

fn views(lines: &[CardLine], progress: &Progress, interrupted: bool) -> Vec<CardOutcomeView> {
    lines
        .iter()
        .zip(progress)
        .map(|(l, o)| outcome_view(l, o.as_ref(), interrupted))
        .collect()
}

/// A stored card as the person reads it at `now`. An `applying` card past its 30 minutes and
/// `settle` (`apply::settle`) is no longer running: it reads as `interrupted`.
pub fn view(
    card: &db::assistant::Card,
    now: DateTime<Utc>,
    settle: chrono::Duration,
) -> Result<CardView, ApiError> {
    let lines = lines_of(card)?;
    let state = match card.state.as_str() {
        "open" if now >= card.expires_at => CardState::Expired,
        "open" => CardState::Open,
        "applying" if now >= card.expires_at + settle => CardState::Interrupted,
        "applying" => CardState::Applying,
        "asked" if now >= card.expires_at => CardState::Expired,
        "asked" => CardState::Asked,
        "done" => CardState::Done,
        "cancelled" => CardState::Cancelled,
        _ => return Err(ApiError::Internal("assistant card state")),
    };
    let outcomes = match progress_of(card)? {
        Some(progress) => views(&lines, &progress, state == CardState::Interrupted),
        None => Vec::new(),
    };
    Ok(CardView {
        id: card.id,
        outcomes,
        lines: lines
            .into_iter()
            .map(|l| CardLineView {
                n: l.n,
                edit_href: edit_href(&l),
                text: l.text,
                warning: l.warning,
                prepared: l.prepared,
            })
            .collect(),
        expires_at: card.expires_at.to_rfc3339_opts(SecondsFormat::Millis, true),
        state,
    })
}

#[utoipa::path(
    get, path = "/api/assistant/cards/{id}", tag = "assistant",
    operation_id = "assistant_card",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Card id")),
    responses(
        (status = 200, body = CardView),
        (status = 401, description = "signed_out"),
        (status = 403, description = "preview_read_only"),
        (status = 404, description = "not_found: not the caller's card, or none")
    )
)]
async fn read(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw): Path<String>,
) -> Result<Json<CardView>, ApiError> {
    super::may_use(&state, &p).await?;
    let id: Uuid = raw.parse().map_err(|_| ApiError::NotFound)?;
    let card = with_user_read_only(&state.db, p.user_id, async |c| {
        db::assistant::card(c, id).await
    })
    .await?
    .ok_or(ApiError::NotFound)?;
    Ok(Json(view(
        &card,
        state.clock.now(),
        apply::settle(&state.config),
    )?))
}

/// The page of a line's change. Only the pages' own links are used: a project's page, its
/// milestone, plan or people, My work; the new-project form takes the name. The raw arguments
/// never leave the server, and a path id that is another line's result has no page yet.
fn edit_href(line: &CardLine) -> Option<String> {
    // Arguments the server could not check name no page.
    if !line.prepared {
        return None;
    }
    let arg = |k: &str| line.args.get(k).and_then(|v| v.as_str());
    let id = |k: &str| arg(k).and_then(|v| v.parse::<Uuid>().ok());
    match line.tool.as_str() {
        "create_project" => Some(match arg("name") {
            Some(name) => {
                let q: String = name
                    .bytes()
                    .map(|b| match b {
                        b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                            (b as char).to_string()
                        }
                        _ => format!("%{b:02X}"),
                    })
                    .collect();
                format!("/projects/new?name={q}")
            }
            _ => "/projects/new".to_string(),
        }),
        "set_my_status" => Some("/my-work".to_string()),
        "set_milestone_dates" | "assign_people" | "rename_milestone" => {
            let p = id("project_id")?;
            Some(match id("milestone_id") {
                Some(m) => format!("/projects/{p}#milestone-{m}"),
                None => format!("/projects/{p}"),
            })
        }
        "send_plan" | "move_dates" | "add_milestone" | "remove_milestone" | "apply_template" => {
            Some(format!("/projects/{}#plan", id("project_id")?))
        }
        "set_sharing" | "update_project" => Some(format!("/projects/{}", id("project_id")?)),
        "invite_client" => Some(format!("/projects/{}/people", id("project_id")?)),
        "assign_comments" => Some(format!("/projects/{}/versions", id("project_id")?)),
        _ => None,
    }
}

fn lines_of(card: &db::assistant::Card) -> Result<Vec<CardLine>, ApiError> {
    serde_json::from_value(card.lines.clone())
        .map_err(|_| ApiError::Internal("assistant card lines"))
}

fn progress_of(card: &db::assistant::Card) -> Result<Option<Progress>, ApiError> {
    card.outcomes
        .clone()
        .map(serde_json::from_value)
        .transpose()
        .map_err(|_| ApiError::Internal("assistant card outcomes"))
}

/// A refusal of a card route that is not an [`ApiError`].
enum Refused {
    /// `409 card_used`.
    Used,
    /// `410 card_expired`.
    Expired,
    /// `409 assistant_off`: the helper is switched off.
    Off,
}

impl IntoResponse for Refused {
    fn into_response(self) -> Response {
        match self {
            Refused::Used => (
                StatusCode::CONFLICT,
                Json(json!({ "error": "card_used", "message": CARD_USED })),
            )
                .into_response(),
            Refused::Expired => ApiError::Gone("card_expired").into_response(),
            Refused::Off => (
                StatusCode::CONFLICT,
                Json(json!({ "error": "assistant_off", "message": crate::assistant::limits::OFF })),
            )
                .into_response(),
        }
    }
}

/// The card's id from the path, and that the person may use the helper.
async fn card_id(state: &AppState, p: &Principal, raw: &str) -> Result<Uuid, ApiError> {
    super::may_use(state, p).await?;
    raw.parse().map_err(|_| ApiError::NotFound)
}

/// The card's id, for a route that runs lines (Confirm, an answer): as [`card_id`], and the
/// studio's helper switched on. Switched off, the refusal to answer instead.
async fn card_to_run(
    state: &AppState,
    p: &Principal,
    raw: &str,
) -> Result<Result<Uuid, Refused>, ApiError> {
    let id = card_id(state, p, raw).await?;
    let settings = with_user_read_only(&state.db, p.user_id, async |c| {
        db::assistant::settings(c).await
    })
    .await?;
    Ok(if settings.enabled {
        Ok(id)
    } else {
        Err(Refused::Off)
    })
}

/// What became of a card's lines.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct CardApplyResult {
    /// One per line, in order.
    pub outcomes: Vec<CardOutcomeView>,
    /// `asked` while a line waits for an answer, else `done`.
    pub state: CardState,
}

/// Run the card's lines still to run and keep what became of them: `asked` while a line waits
/// for an answer, else `done`. In a task of its own, so it finishes even when the caller goes.
/// Each line's outcome is stored as it runs (`apply::run`); when the last write fails the answer
/// is `500 apply_interrupted` with what each line did, and a sentence that says which lines were
/// done (never "nothing was changed" when one was).
async fn run_and_keep(
    state: &AppState,
    p: &Principal,
    headers: &HeaderMap,
    card: Uuid,
    lines: Vec<CardLine>,
    mut progress: Progress,
    patch: Option<(usize, serde_json::Value)>,
) -> Result<Response, ApiError> {
    let state = state.clone();
    let user = p.user_id;
    let cookie = headers.get(header::COOKIE).cloned();
    let task = async move {
        let replay = Replay {
            state: &state,
            user,
            card,
            cookie,
        };
        let waiting = apply::run(&replay, &lines, &mut progress, patch).await;
        let next = if waiting { "asked" } else { "done" };
        let kept = serde_json::to_value(&progress)
            .map_err(|_| ApiError::Internal("card outcomes"))
            .ok();
        let stored = match &kept {
            Some(kept) => with_user(&state.db, user, async |c| {
                db::assistant::set_card_state(c, card, next, Some(kept)).await
            })
            .await
            .map_err(ApiError::from),
            None => Err(ApiError::Internal("card outcomes")),
        };
        let outcomes = outcome_views(&lines, &progress);
        if let Err(e) = stored {
            tracing::error!(error = %e, card = %card, "could not finish a card's run");
            let body = json!({
                "error": "apply_interrupted",
                "message": apply::interrupted_sentence(&lines, &progress),
                "outcomes": outcomes,
            });
            return (StatusCode::INTERNAL_SERVER_ERROR, Json(body)).into_response();
        }
        let result = CardApplyResult {
            outcomes,
            state: if waiting {
                CardState::Asked
            } else {
                CardState::Done
            },
        };
        Json(result).into_response()
    };
    match tokio::spawn(tracing::Instrument::in_current_span(task)).await {
        Ok(res) => Ok(res),
        Err(e) if e.is_panic() => std::panic::resume_unwind(e.into_panic()),
        Err(_) => Err(ApiError::Internal("assistant card run")),
    }
}

/// The lines to run.
#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CardConfirmBody {
    /// The ticked lines' numbers (at least one).
    pub lines: Vec<u16>,
}

#[utoipa::path(
    post, path = "/api/assistant/cards/{id}/confirm", tag = "assistant",
    operation_id = "assistant_card_confirm",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Card id")),
    request_body = CardConfirmBody,
    responses(
        (status = 200, body = CardApplyResult),
        (status = 500, description = "apply_interrupted: the run was cut off; `outcomes` say what each line did, `message` which lines were done"),
        (status = 400, description = "invalid_request: no line, or one the card does not have"),
        (status = 401, description = "signed_out"),
        (status = 403, description = "preview_read_only"),
        (status = 404, description = "not_found: not the caller's card, or none"),
        (status = 409, description = "card_used: already confirmed, cancelled or replaced; assistant_off: the helper is switched off (with a plain `message`)"),
        (status = 410, description = "card_expired")
    )
)]
async fn confirm(
    State(state): State<AppState>,
    Authed(p): Authed,
    headers: HeaderMap,
    Path(raw): Path<String>,
    body: Result<Json<CardConfirmBody>, JsonRejection>,
) -> Result<Response, ApiError> {
    let id = match card_to_run(&state, &p, &raw).await? {
        Ok(id) => id,
        Err(off) => return Ok(off.into_response()),
    };
    let Json(body) = body.map_err(ApiError::bad_json)?;
    let now = state.clock.now();
    let taken = with_user(&state.db, p.user_id, async |c| {
        let card = db::assistant::lock_card(c, id)
            .await?
            .ok_or(ApiError::NotFound)?;
        if card.state != "open" {
            return Ok(Err(Refused::Used));
        }
        if now >= card.expires_at {
            return Ok(Err(Refused::Expired));
        }
        let lines = lines_of(&card)?;
        let known = |n: &u16| lines.iter().any(|l| l.n == *n);
        if body.lines.is_empty() || !body.lines.iter().all(known) {
            return Err(ApiError::BadBody(Some("lines".into())));
        }
        db::assistant::set_card_state(c, id, "applying", None).await?;
        Ok(Ok(lines))
    })
    .await?;
    let lines = match taken {
        Ok(lines) => lines,
        Err(refused) => return Ok(refused.into_response()),
    };
    let progress = apply::start(&lines, &body.lines);
    run_and_keep(&state, &p, &headers, id, lines, progress, None).await
}

/// The answer to the line that asked first.
#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CardAnswerBody {
    /// The asked line's number.
    pub line: u16,
    /// One of its choices' `id`.
    pub choice: String,
    /// The reason the client reads, for a choice that `needs_reason` (1-500 characters).
    #[serde(default)]
    pub reason: Option<String>,
}

#[utoipa::path(
    post, path = "/api/assistant/cards/{id}/answer", tag = "assistant",
    operation_id = "assistant_card_answer",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Card id")),
    request_body = CardAnswerBody,
    responses(
        (status = 200, body = CardApplyResult),
        (status = 500, description = "apply_interrupted: the run was cut off; `outcomes` say what each line did, `message` which lines were done"),
        (status = 400, description = "invalid_request: not the line that asked"),
        (status = 401, description = "signed_out"),
        (status = 403, description = "preview_read_only"),
        (status = 404, description = "not_found: not the caller's card, or none"),
        (status = 409, description = "card_used: no line is waiting for an answer; assistant_off: the helper is switched off (with a plain `message`)"),
        (status = 410, description = "card_expired"),
        (status = 422, description = "invalid_choice, invalid_reason")
    )
)]
async fn answer(
    State(state): State<AppState>,
    Authed(p): Authed,
    headers: HeaderMap,
    Path(raw): Path<String>,
    body: Result<Json<CardAnswerBody>, JsonRejection>,
) -> Result<Response, ApiError> {
    let id = match card_to_run(&state, &p, &raw).await? {
        Ok(id) => id,
        Err(off) => return Ok(off.into_response()),
    };
    let Json(body) = body.map_err(ApiError::bad_json)?;
    let now = state.clock.now();
    let taken = with_user(&state.db, p.user_id, async |c| {
        let card = db::assistant::lock_card(c, id)
            .await?
            .ok_or(ApiError::NotFound)?;
        if card.state != "asked" {
            return Ok(Err(Refused::Used));
        }
        if now >= card.expires_at {
            return Ok(Err(Refused::Expired));
        }
        let lines = lines_of(&card)?;
        let mut progress = progress_of(&card)?.ok_or(ApiError::Internal("card outcomes"))?;
        let at = lines
            .iter()
            .position(|l| l.n == body.line)
            .filter(|i| matches!(progress[*i], Some(LineOutcome::Asked { .. })))
            .ok_or(ApiError::BadBody(Some("line".into())))?;
        let Some(LineOutcome::Asked { choices, .. }) = &progress[at] else {
            return Err(ApiError::Internal("card outcomes"));
        };
        let choice = choices
            .iter()
            .find(|ch| ch.id == body.choice)
            .cloned()
            .ok_or(ApiError::Unprocessable("invalid_choice"))?;
        let reason = body.reason.as_deref().map(str::trim).unwrap_or_default();
        if choice.needs_reason && (reason.is_empty() || reason.chars().count() > 500) {
            return Err(ApiError::Unprocessable("invalid_reason"));
        }
        let patch = match choice.then {
            Then::OpenRecordForm {
                project_id,
                milestone_id,
            } => {
                progress[at] = Some(LineOutcome::OpenRecordForm {
                    project_id,
                    milestone_id,
                });
                apply::end(&mut progress, apply::AFTER_STOP);
                let kept = serde_json::to_value(&progress)
                    .map_err(|_| ApiError::Internal("card outcomes"))?;
                db::assistant::set_card_state(c, id, "done", Some(&kept)).await?;
                return Ok(Ok((lines, progress, None)));
            }
            Then::Send { mut patch } => {
                if choice.needs_reason {
                    patch["crossing"]["reason"] = json!(reason);
                }
                patch
            }
        };
        progress[at] = None;
        db::assistant::set_card_state(c, id, "applying", None).await?;
        Ok(Ok((lines, progress, Some((at, patch)))))
    })
    .await?;
    let (lines, progress, patch) = match taken {
        Ok(t) => t,
        Err(refused) => return Ok(refused.into_response()),
    };
    if patch.is_none() {
        let result = CardApplyResult {
            outcomes: outcome_views(&lines, &progress),
            state: CardState::Done,
        };
        return Ok(Json(result).into_response());
    }
    run_and_keep(&state, &p, &headers, id, lines, progress, patch).await
}

#[utoipa::path(
    post, path = "/api/assistant/cards/{id}/cancel", tag = "assistant",
    operation_id = "assistant_card_cancel",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Card id")),
    responses(
        (status = 204, description = "Cancelled: nothing more of it runs"),
        (status = 401, description = "signed_out"),
        (status = 403, description = "preview_read_only"),
        (status = 404, description = "not_found: not the caller's card, or none"),
        (status = 409, description = "card_used: already applied or cancelled")
    )
)]
async fn cancel(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw): Path<String>,
) -> Result<Response, ApiError> {
    let id = card_id(&state, &p, &raw).await?;
    let refused = with_user(&state.db, p.user_id, async |c| {
        let card = db::assistant::lock_card(c, id)
            .await?
            .ok_or(ApiError::NotFound)?;
        let kept = match card.state.as_str() {
            "open" => None,
            "asked" => {
                let mut progress =
                    progress_of(&card)?.ok_or(ApiError::Internal("card outcomes"))?;
                apply::end(&mut progress, apply::CANCELLED);
                Some(
                    serde_json::to_value(&progress)
                        .map_err(|_| ApiError::Internal("card outcomes"))?,
                )
            }
            _ => return Ok(Some(Refused::Used)),
        };
        db::assistant::set_card_state(c, id, "cancelled", kept.as_ref()).await?;
        Ok::<_, ApiError>(None)
    })
    .await?;
    Ok(match refused {
        Some(r) => r.into_response(),
        None => StatusCode::NO_CONTENT.into_response(),
    })
}

/// This module's slice of the OpenAPI contract (merged in `super::Doc`).
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(read, confirm, answer, cancel),
    components(schemas(
        CardView,
        CardLineView,
        CardState,
        CardOutcomeView,
        CardChoiceView,
        CardApplyResult,
        CardConfirmBody,
        CardAnswerBody
    ))
)]
pub struct Doc;
