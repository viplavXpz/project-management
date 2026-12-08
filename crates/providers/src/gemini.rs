//! The AI helper's model (Gemini), behind a trait so tests never call Google.
//!
//! Task 0 defines the trait and its types, and [`NotConfigured`], which refuses every turn; lane 2
//! adds the real adapter (`GEMINI_API_KEY`, `GEMINI_MODEL`) and a scripted fake. The request
//! types may grow there.

use async_trait::async_trait;

/// Who said a message of the conversation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// The person.
    User,
    /// The model.
    Model,
    /// The result of a tool the model called (data, never instructions).
    Tool,
}

/// One message of the conversation so far.
#[derive(Debug, Clone, PartialEq)]
pub struct ChatMessage {
    pub role: Role,
    pub text: String,
    /// For [`Role::Tool`]: the call this answers.
    pub tool_call: Option<ToolCall>,
}

/// A tool offered to the model.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolDecl {
    pub name: String,
    pub description: String,
    /// The arguments, as a JSON schema.
    pub params: serde_json::Value,
}

/// A call the model asked for.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolCall {
    pub name: String,
    pub args: serde_json::Value,
}

/// One turn: the instructions, the conversation, and the tools on offer.
#[derive(Debug, Clone, PartialEq)]
pub struct ChatRequest {
    pub system: String,
    pub messages: Vec<ChatMessage>,
    pub tools: Vec<ToolDecl>,
}

/// What the model answered: text, tool calls, or both, and what the turn cost.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ChatReply {
    pub text: Option<String>,
    pub tool_calls: Vec<ToolCall>,
    pub tokens_in: u64,
    pub tokens_out: u64,
}

#[derive(Debug, thiserror::Error)]
pub enum ChatError {
    /// No key is set: the helper cannot answer.
    #[error("the model is not configured")]
    NotConfigured,
    /// The model took too long.
    #[error("the model timed out")]
    Timeout,
    /// The provider failed or refused the call (the text is for the log, never the person).
    #[error("the model is unavailable: {0}")]
    Unavailable(String),
}

/// The helper's model.
#[async_trait]
pub trait Chat: Send + Sync {
    async fn turn(&self, req: &ChatRequest) -> Result<ChatReply, ChatError>;
}

/// The model when none is configured: every turn is refused.
#[derive(Debug, Clone, Copy, Default)]
pub struct NotConfigured;

#[async_trait]
impl Chat for NotConfigured {
    async fn turn(&self, _req: &ChatRequest) -> Result<ChatReply, ChatError> {
        Err(ChatError::NotConfigured)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn not_configured_refuses_every_turn() {
        let req = ChatRequest {
            system: String::new(),
            messages: vec![],
            tools: vec![],
        };
        assert!(matches!(
            NotConfigured.turn(&req).await,
            Err(ChatError::NotConfigured)
        ));
    }
}
