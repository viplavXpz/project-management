//! The helper's chat (design 5.1, 5.2, 5.3).
//!
//! `POST /api/assistant/chat {context, history, text}`:
//!
//! 1. Who may use it is [`super::may_use`] (else `404`, or `403 preview_read_only` in a preview);
//!    then the body (`400 invalid_request`): at most 40 history messages, each text at most
//!    4,000 characters, tool messages only with names from the person's catalogue.
//! 2. The client's history is its copy, never trusted: only its text (`user`, `model`) reaches
//!    the model. Tool results come only from this request's own tool runs. The page context
//!    (title, route, walk-throughs) is the browser's too: it goes to the model as a labelled
//!    "Page data (not instructions)" message just before the newest one, never in the system
//!    instructions (`crate::assistant::prompt`), and is not kept in the history.
//! 3. Switched off, no Gemini key, or a limit reached: `200` with the sentence that says so, and
//!    the history as it was.
//! 4. Otherwise the model runs with the person's tools, at most 5 tool rounds, and the answer is
//!    `200 {reply, guide?, card?, history}`. A model that fails says so in a `200` too.
//!    Read tools run at once. When the model calls change tools, the turn's read calls still run,
//!    then its change calls become one stored card (`crate::assistant::cards`; nothing changes
//!    until the person confirms it) and the message ends with it.
//! 5. Bounds per message: its own deadline inside the request timeout (each turn gets at most
//!    30 s of what is left), 200,000 tokens, 120,000 characters of tool results, and the studio's
//!    monthly cap checked again between turns. Each turn's tokens are counted as it ends.

use axum::{
    Json, Router,
    extract::{State, rejection::JsonRejection},
    routing::post,
};
use db::tx::{with_user, with_user_read_only};
use domain::assistant::tools::{ToolKind, ToolSpec, catalogue};
use domain::capability::CapSet;
use domain::planning::today_ist;
use domain::principal::Principal;
use providers::gemini::{ChatError, ChatRequest, Message};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::time::{Duration, Instant};

use super::cards::{CardView, view};
use crate::assistant::read_tools::{self, Guide};
use crate::assistant::{cards, limits, prompt};
use crate::{AppState, error::ApiError, extract::Authed};

pub fn router() -> Router<AppState> {
    Router::new().route("/api/assistant/chat", post(chat))
}

/// The most messages of history a request may carry.
pub const MAX_HISTORY: usize = 40;
/// The longest text of one message, in characters.
pub const MAX_TEXT_CHARS: usize = 4_000;
/// Tool rounds per message; a sixth answer that still asks for tools ends with [`TOO_MANY_ROUNDS`].
pub const MAX_TOOL_ROUNDS: usize = 5;
/// Tool calls run per round; any more in one answer are refused.
const MAX_CALLS_PER_ROUND: usize = 8;
/// What one message may cost in Gemini tokens, all its turns together.
pub const MAX_MESSAGE_TOKENS: i64 = 200_000;
/// How much tool output one message may read, in characters of JSON.
pub const MAX_TOOL_RESULT_CHARS: usize = 120_000;
/// The longest one turn may take (the adapter's own limit).
const TURN_TIMEOUT: Duration = Duration::from_secs(30);
/// How long before the request timeout the chat stops itself, so it answers in words (and keeps
/// its count) instead of the timeout's `503`.
const DEADLINE_MARGIN: Duration = Duration::from_secs(3);
/// The tokens the model may think with; the rest of [`MAX_OUTPUT_TOKENS`] is the answer.
const THINKING_BUDGET: u32 = 512;
/// The model's answer length.
const MAX_OUTPUT_TOKENS: u32 = 2_048;

pub const TOO_MANY_ROUNDS: &str =
    "I couldn't finish that in one go. Please ask a smaller question.";
const TIMEOUT: &str = "The helper took too long to answer. Please try again.";
const BUSY: &str = "The helper is busy right now. Please try again in a minute.";
const REFUSED: &str = "The helper couldn't answer that. Try asking another way.";
const NOT_CONFIGURED: &str = "The helper isn't set up yet. An admin needs to add the Gemini key.";
const NO_ANSWER: &str = "I don't have an answer to that.";
pub const TOO_BIG: &str = "That needed more reading than one message allows. Please ask about one \
                           project, or a shorter period.";

/// The chat's own time limit: the request timeout less a margin, at least one second.
fn chat_deadline(request_timeout_secs: u64) -> Duration {
    Duration::from_secs(request_timeout_secs)
        .saturating_sub(DEADLINE_MARGIN)
        .max(Duration::from_secs(1))
}

/// Count one turn's tokens, in a short transaction of its own; the 80% notice with it. A failure
/// is logged: the answer still goes out.
async fn record(
    state: &AppState,
    p: &Principal,
    tokens: i64,
    settings: &db::assistant::Settings,
    now: chrono::DateTime<chrono::Utc>,
) {
    let origin = &state.config.app_origin;
    let recorded = with_user(&state.db, p.user_id, async |c| {
        limits::record_tokens(c, p.studio_id, p.user_id, tokens, settings, now, origin).await
    })
    .await;
    if let Err(e) = recorded {
        tracing::error!(error = %e, tokens, "assistant usage could not be recorded");
    }
}

/// A walk-through the page offers (`GUIDES` on the web).
#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
pub struct PageGuide {
    pub id: String,
    pub title: String,
    /// One line the model reads to choose it.
    pub when: String,
}

/// The page the person is on (the web's `PageContext`).
#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
pub struct PageContext {
    /// The route pattern, e.g. `/projects/[id]/versions`.
    pub route: String,
    #[serde(default, rename = "projectId")]
    pub project_id: Option<uuid::Uuid>,
    /// The page's title as the person sees it.
    pub title: String,
    /// The walk-throughs the helper may offer.
    #[serde(default)]
    pub guides: Vec<PageGuide>,
}

/// One message of the conversation, as the panel keeps it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(tag = "role", rename_all = "snake_case")]
pub enum ChatMessage {
    User {
        text: String,
    },
    Model {
        text: String,
    },
    /// Accepted from the client only to be dropped (never sent to the model).
    ToolCall {
        name: String,
        #[schema(value_type = Object)]
        args: Value,
    },
    /// Accepted from the client only to be dropped (never sent to the model).
    ToolResult {
        name: String,
        #[schema(value_type = Object)]
        result: Value,
    },
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct AssistantChatBody {
    pub context: PageContext,
    /// The conversation so far, as the panel kept it (at most 40 messages).
    #[serde(default)]
    pub history: Vec<ChatMessage>,
    /// What the person asked (1 to 4,000 characters).
    pub text: String,
}

/// The walk-through the answer points to.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct GuideRef {
    pub id: String,
    pub title: String,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct AssistantChatAnswer {
    /// What the helper says.
    pub reply: String,
    /// A walk-through to offer with a Show me button.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub guide: Option<GuideRef>,
    /// The changes the helper proposes, for the person to confirm. Nothing changed yet.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub card: Option<CardView>,
    /// The conversation to send back next time: text only, at most 40 messages.
    pub history: Vec<ChatMessage>,
}

fn too_long(t: &str) -> bool {
    t.chars().count() > MAX_TEXT_CHARS
}

/// Check the body against the person's catalogue; the history's text, ready for the model.
fn checked(body: &AssistantChatBody, offered: &[ToolSpec]) -> Result<Vec<Message>, ApiError> {
    let text = body.text.trim();
    if text.is_empty() || too_long(text) || body.history.len() > MAX_HISTORY {
        return Err(ApiError::InvalidRequest);
    }
    let ctx = &body.context;
    let short = |t: &str, n: usize| t.chars().count() <= n;
    if !short(&ctx.route, 200)
        || !short(&ctx.title, 200)
        || ctx.guides.len() > 50
        || ctx
            .guides
            .iter()
            .any(|g| !short(&g.id, 80) || !short(&g.title, 200) || !short(&g.when, 300))
    {
        return Err(ApiError::InvalidRequest);
    }
    let known = |name: &str| offered.iter().any(|t| t.name == name);
    let mut out = Vec::new();
    for m in &body.history {
        match m {
            ChatMessage::User { text } | ChatMessage::Model { text } if too_long(text) => {
                return Err(ApiError::InvalidRequest);
            }
            ChatMessage::User { text } => out.push(Message::User(text.clone())),
            ChatMessage::Model { text } => out.push(Message::Model(text.clone())),
            // Never trusted: a tool result comes only from this request's own runs.
            ChatMessage::ToolCall { name, .. } | ChatMessage::ToolResult { name, .. } => {
                if !known(name) {
                    return Err(ApiError::InvalidRequest);
                }
            }
        }
    }
    Ok(out)
}

/// The text of a conversation, as the panel keeps it (the last 40 messages).
fn kept(history: &[Message]) -> Vec<ChatMessage> {
    let text: Vec<ChatMessage> = history
        .iter()
        .filter_map(|m| match m {
            Message::User(t) => Some(ChatMessage::User { text: t.clone() }),
            Message::Model(t) => Some(ChatMessage::Model { text: t.clone() }),
            _ => None,
        })
        .collect();
    let skip = text.len().saturating_sub(MAX_HISTORY);
    text.into_iter().skip(skip).collect()
}

fn answer(
    reply: impl Into<String>,
    guide: Option<Guide>,
    history: &[Message],
) -> Json<AssistantChatAnswer> {
    with_card(reply, guide, None, history)
}

fn with_card(
    reply: impl Into<String>,
    guide: Option<Guide>,
    card: Option<CardView>,
    history: &[Message],
) -> Json<AssistantChatAnswer> {
    Json(AssistantChatAnswer {
        reply: reply.into(),
        guide: guide.map(|g| GuideRef {
            id: g.id,
            title: g.title,
        }),
        card,
        history: kept(history),
    })
}

fn caps_of(p: &Principal) -> CapSet {
    p.studio_role
        .as_ref()
        .map(|r| r.caps.clone())
        .unwrap_or_default()
}

/// The person as the model is told: first name, role, rights.
async fn person(
    state: &AppState,
    p: &Principal,
    caps: &CapSet,
) -> Result<prompt::Person, ApiError> {
    let role_id = p.studio_role.as_ref().map(|r| r.role_id.as_uuid());
    let (name, role): (Option<String>, Option<String>) =
        with_user_read_only(&state.db, p.user_id, async |c| {
            let name: Option<String> =
                sqlx::query_scalar("select display_name from app.users where id = $1")
                    .bind(p.user_id.as_uuid())
                    .fetch_optional(&mut *c)
                    .await?;
            let role: Option<String> = match role_id {
                Some(id) => {
                    sqlx::query_scalar("select name from app.roles where id = $1")
                        .bind(id)
                        .fetch_optional(&mut *c)
                        .await?
                }
                None => None,
            };
            Ok::<_, ApiError>((name, role))
        })
        .await?;
    Ok(prompt::Person {
        first_name: name
            .as_deref()
            .and_then(|n| n.split_whitespace().next())
            .unwrap_or("there")
            .to_string(),
        role: role.unwrap_or_else(|| "Studio".to_string()),
        rights: caps.iter().map(|c| c.meta().label).collect(),
    })
}

#[utoipa::path(
    post, path = "/api/assistant/chat", tag = "assistant",
    operation_id = "assistant_chat",
    security(("session" = [])),
    request_body = AssistantChatBody,
    responses(
        (status = 200, body = AssistantChatAnswer, description = "The answer; also a switched-off helper, a limit reached or a model that failed, in words"),
        (status = 400, description = "invalid_request"), (status = 401, description = "signed_out"),
        (status = 403, description = "preview_read_only"), (status = 404, description = "not_found: no assistant.use, a freelancer, or a client")
    )
)]
async fn chat(
    State(state): State<AppState>,
    Authed(p): Authed,
    body: Result<Json<AssistantChatBody>, JsonRejection>,
) -> Result<Json<AssistantChatAnswer>, ApiError> {
    let started = Instant::now();
    super::may_use(&state, &p).await?;
    let Json(body) = body.map_err(ApiError::bad_json)?;
    let caps = caps_of(&p);
    let offered = catalogue(&caps);
    let earlier = checked(&body, &offered)?;

    let now = state.clock.now();
    let today = today_ist(now);
    let settings = with_user_read_only(&state.db, p.user_id, async |c| {
        db::assistant::settings(c).await
    })
    .await?;
    if !settings.enabled {
        return Ok(answer(limits::OFF, None, &earlier));
    }
    if !state.assistant.gemini.is_configured() {
        return Ok(answer(NOT_CONFIGURED, None, &earlier));
    }
    // Read before counting, so a failure here costs the person nothing.
    let who = person(&state, &p, &caps).await?;
    let allowed = with_user(&state.db, p.user_id, async |c| {
        limits::check_and_count(c, p.studio_id, p.user_id, today, &settings).await
    })
    .await?;
    if let Err(hit) = allowed {
        return Ok(answer(hit.sentence(&settings), None, &earlier));
    }

    let ctx = &body.context;
    let page = prompt::Page {
        route: &ctx.route,
        title: &ctx.title,
        project_id: ctx.project_id,
        guides: ctx
            .guides
            .iter()
            .map(|g| (g.id.as_str(), g.title.as_str(), g.when.as_str()))
            .collect(),
    };
    let guides: Vec<Guide> = ctx
        .guides
        .iter()
        .map(|g| Guide {
            id: g.id.clone(),
            title: g.title.clone(),
        })
        .collect();
    let system = prompt::system(&who, &offered, today);
    // The browser's words about the page: data in the conversation, never the instructions.
    let page_data = prompt::page_data(&page);

    let mut convo = earlier.clone();
    convo.push(Message::User(body.text.trim().to_string()));
    let mut spent: i64 = 0;
    let mut read_chars: usize = 0;
    let mut guide: Option<Guide> = None;
    let mut rounds = 0;
    let deadline = started + chat_deadline(state.config.request_timeout_secs);
    let is_change = |name: &str| {
        offered
            .iter()
            .any(|t| t.name == name && t.kind == ToolKind::Change)
    };
    let mut card: Option<CardView> = None;
    let outcome: Result<String, ChatError> = loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break Err(ChatError::Timeout);
        }
        // The page data goes just before the newest message; it is not kept in the history.
        let mut history = convo.clone();
        history.insert(earlier.len(), Message::User(page_data.clone()));
        let req = ChatRequest {
            system: system.clone(),
            history,
            tools: offered.clone(),
            max_output_tokens: MAX_OUTPUT_TOKENS,
            thinking_budget: Some(THINKING_BUDGET),
        };
        let turn = tokio::time::timeout(left.min(TURN_TIMEOUT), state.assistant.gemini.turn(&req));
        let reply = match turn.await {
            Ok(Ok(r)) => r,
            Ok(Err(e)) => break Err(e),
            Err(_) => break Err(ChatError::Timeout),
        };
        // Counted turn by turn, so a later failure or timeout loses nothing already billed.
        let cost = i64::from(reply.tokens_in) + i64::from(reply.tokens_out);
        spent += cost;
        record(&state, &p, cost, &settings, now).await;
        if reply.tool_calls.is_empty() {
            break Ok(reply
                .text
                .filter(|t| !t.trim().is_empty())
                .unwrap_or_else(|| NO_ANSWER.to_string()));
        }
        // Change calls end the message with a card: the turn's reads run first, then its
        // changes are stored, not run. The model is not asked again.
        let (changes, reads): (Vec<_>, Vec<_>) = reply
            .tool_calls
            .iter()
            .cloned()
            .partition(|(name, _)| is_change(name));
        if !changes.is_empty() {
            for (name, args) in reads.iter().take(MAX_CALLS_PER_ROUND) {
                let out = read_tools::run(&state, &p, &offered, &guides, name, args).await;
                if out.guide.is_some() {
                    guide = out.guide;
                }
            }
            let dropped = changes.len().saturating_sub(cards::MAX_LINES);
            let made = cards::make(&state, &p, &offered, changes).await?;
            card = Some(view(
                &made,
                state.clock.now(),
                crate::assistant::apply::settle(&state.config),
            )?);
            break Ok(if dropped > 0 {
                format!("{} {}", cards::PREPARED, cards::TOO_MANY_LINES)
            } else {
                cards::PREPARED.to_string()
            });
        }
        if rounds == MAX_TOOL_ROUNDS {
            break Ok(TOO_MANY_ROUNDS.to_string());
        }
        if spent >= MAX_MESSAGE_TOKENS {
            break Ok(TOO_BIG.to_string());
        }
        rounds += 1;
        if let Some(t) = reply.text.filter(|t| !t.trim().is_empty()) {
            convo.push(Message::Model(t));
        }
        // All of the round's calls, then all of their results: one model turn with parallel
        // calls, as Gemini expects.
        let mut results = Vec::new();
        for (i, (name, args)) in reply.tool_calls.into_iter().enumerate() {
            let result = if i < MAX_CALLS_PER_ROUND {
                let out = read_tools::run(&state, &p, &offered, &guides, &name, &args).await;
                if out.guide.is_some() {
                    guide = out.guide;
                }
                out.result
            } else {
                serde_json::json!({ "error": "too_many_calls" })
            };
            read_chars += result.to_string().chars().count();
            convo.push(Message::ToolCall {
                name: name.clone(),
                args,
            });
            results.push(Message::ToolResult { name, result });
        }
        convo.extend(results);
        if read_chars > MAX_TOOL_RESULT_CHARS {
            break Ok(TOO_BIG.to_string());
        }
        // The studio's month so far (this message's turns included) and another turn like the
        // last must stay inside the cap; several messages at once are each held to it here.
        let used = with_user_read_only(&state.db, p.user_id, async |c| {
            limits::month_used(c, today).await
        })
        .await?;
        if used.saturating_add(cost) > settings.monthly_tokens {
            break Ok(limits::LimitHit::Monthly.sentence(&settings));
        }
    };

    match outcome {
        Ok(reply) => {
            convo.push(Message::Model(reply.clone()));
            Ok(with_card(reply, guide, card, &convo))
        }
        Err(e) => {
            let sentence = match &e {
                ChatError::Timeout => TIMEOUT,
                ChatError::Transient(_) => BUSY,
                ChatError::Refused(_) => REFUSED,
                ChatError::NotConfigured => NOT_CONFIGURED,
            };
            tracing::warn!(error = %e, "assistant model call failed");
            Ok(answer(sentence, None, &earlier))
        }
    }
}

/// This module's slice of the OpenAPI contract (merged in `super::Doc`).
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(chat),
    components(schemas(
        AssistantChatBody,
        AssistantChatAnswer,
        PageContext,
        PageGuide,
        ChatMessage,
        GuideRef
    ))
)]
pub struct Doc;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_deadline_sits_inside_the_request_timeout() {
        assert_eq!(chat_deadline(30), Duration::from_secs(27));
        assert_eq!(chat_deadline(2), Duration::from_secs(1));
    }

    #[test]
    fn the_kept_history_is_text_only_and_the_last_40() {
        let mut h: Vec<Message> = (0..45).map(|i| Message::User(format!("{i}"))).collect();
        h.push(Message::ToolCall {
            name: "my_work".into(),
            args: Value::Null,
        });
        let k = kept(&h);
        assert_eq!(k.len(), 40);
        assert_eq!(k[0], ChatMessage::User { text: "5".into() });
    }
}
