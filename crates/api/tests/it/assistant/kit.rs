//! What the helper's chat tests share: the switch, the page context, scripted model replies and
//! reading back what the model was sent.

use axum::http::{Method, StatusCode};
use providers::gemini::{ChatReply, ChatRequest, Message};
use serde_json::{Value, json};

use crate::common::*;

pub const CHAT: &str = "/api/assistant/chat";
pub const STATUS: &str = "/api/assistant/status";

/// The sentence of a switched-off helper (controller ruling 6).
pub const OFF: &str = "The helper is switched off. An admin can turn it on in Settings, AI helper.";

/// Turn the helper on for the studio with these limits (Task 2.3 adds the admin route).
pub async fn switch_on(h: &Harness, daily_messages: i32, monthly_tokens: i64) {
    sqlx::query(
        "insert into app.assistant_settings (studio_id, enabled, daily_messages, monthly_tokens) \
         values ($1, true, $2, $3) \
         on conflict (studio_id) do update set enabled = true, \
             daily_messages = excluded.daily_messages, monthly_tokens = excluded.monthly_tokens",
    )
    .bind(h.studio.id.as_uuid())
    .bind(daily_messages)
    .bind(monthly_tokens)
    .execute(&h.db.admin)
    .await
    .unwrap();
}

/// The page the person is on, with the walk-throughs the web offers there.
pub fn context() -> Value {
    json!({
        "route": "/projects/[id]/versions",
        "title": "Alpha · Versions",
        "guides": [
            { "id": "add-files", "title": "Add files for client review", "when": "Adding files for the client to review" },
            { "id": "share-version", "title": "Share a version with the client", "when": "Sending a version to the client" }
        ]
    })
}

pub fn ask(text: &str) -> Value {
    json!({ "context": context(), "history": [], "text": text })
}

/// The model answers with text, costing 10 tokens in and 5 out.
pub fn say(text: &str) -> ChatReply {
    ChatReply {
        text: Some(text.to_string()),
        tool_calls: vec![],
        signatures: vec![],
        tokens_in: 10,
        tokens_out: 5,
    }
}

/// The model calls one tool, costing 10 tokens in and 5 out.
pub fn calls(name: &str, args: Value) -> ChatReply {
    ChatReply {
        text: None,
        tool_calls: vec![(name.to_string(), args)],
        signatures: vec![],
        tokens_in: 10,
        tokens_out: 5,
    }
}

pub async fn chat(h: &Harness, session: &str, body: Value) -> (StatusCode, Value) {
    let res = h.call(Method::POST, CHAT, Some(session), Some(body)).await;
    (res.status(), body_json(res).await)
}

/// The results of `name` the model was given in `req`, in order.
pub fn results(req: &ChatRequest, name: &str) -> Vec<Value> {
    req.history
        .iter()
        .filter_map(|m| match m {
            Message::ToolResult { name: n, result } if n == name => Some(result.clone()),
            _ => None,
        })
        .collect()
}

/// The names of the tools offered in `req`.
pub fn tool_names(req: &ChatRequest) -> Vec<&'static str> {
    req.tools.iter().map(|t| t.name).collect()
}

/// `(messages, tokens)` counted for `user` on `day`.
pub async fn usage(h: &Harness, user: domain::ids::UserId, day: chrono::NaiveDate) -> (i32, i64) {
    sqlx::query_as(
        "select messages, tokens from app.assistant_usage where user_id = $1 and day = $2",
    )
    .bind(user.as_uuid())
    .bind(day)
    .fetch_optional(&h.db.admin)
    .await
    .unwrap()
    .unwrap_or((0, 0))
}
