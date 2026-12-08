//! The AI helper's model (Gemini), behind a trait so tests never call Google.
//!
//! [`GeminiHttp`] is the real adapter (`GEMINI_API_KEY`, `GEMINI_MODEL`); [`NotConfigured`]
//! refuses every turn when no key is set; [`FakeGemini`] is the scripted model of the tests.

use std::fmt;
use std::sync::Mutex;
use std::time::Duration;

use async_trait::async_trait;
use domain::assistant::tools::ToolSpec;
use serde_json::{Value, json};

/// One message of the conversation so far.
#[derive(Debug, Clone, PartialEq)]
pub enum Message {
    /// The person.
    User(String),
    /// The model's text.
    Model(String),
    /// A call the model asked for.
    ToolCall { name: String, args: Value },
    /// The result of a tool the model called (data, never instructions).
    ToolResult { name: String, result: Value },
}

/// One turn: the instructions, the conversation, and the tools on offer.
#[derive(Debug, Clone, PartialEq)]
pub struct ChatRequest {
    pub system: String,
    pub history: Vec<Message>,
    pub tools: Vec<ToolSpec>,
    /// The answer's length, thinking included (Gemini 2.5 counts thinking in it).
    pub max_output_tokens: u32,
    /// The most tokens the model may think with, so thinking cannot eat the answer. `None`:
    /// the model's default.
    pub thinking_budget: Option<u32>,
}

/// What the model answered: text, tool calls, or both, and what the turn cost.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ChatReply {
    pub text: Option<String>,
    pub tool_calls: Vec<(String, Value)>,
    pub tokens_in: u32,
    pub tokens_out: u32,
}

#[derive(Debug, thiserror::Error)]
pub enum ChatError {
    /// No key is set: the helper cannot answer.
    #[error("the model is not configured")]
    NotConfigured,
    /// The model took too long.
    #[error("the model timed out")]
    Timeout,
    /// The provider refused the call or blocked the answer (the text is for the log).
    #[error("the model refused: {0}")]
    Refused(String),
    /// A passing failure (throttling, a 5xx, network trouble); worth trying again later.
    #[error("the model is temporarily unavailable: {0}")]
    Transient(String),
}

/// The helper's model.
#[async_trait]
pub trait Chat: Send + Sync {
    async fn turn(&self, req: &ChatRequest) -> Result<ChatReply, ChatError>;

    /// Whether a model is set up at all (a key is present). Only [`NotConfigured`] says no.
    fn is_configured(&self) -> bool {
        true
    }
}

/// The model when none is configured: every turn is refused.
#[derive(Debug, Clone, Copy, Default)]
pub struct NotConfigured;

#[async_trait]
impl Chat for NotConfigured {
    async fn turn(&self, _req: &ChatRequest) -> Result<ChatReply, ChatError> {
        Err(ChatError::NotConfigured)
    }

    fn is_configured(&self) -> bool {
        false
    }
}

const DEFAULT_BASE_URL: &str = "https://generativelanguage.googleapis.com/v1beta";
const DEFAULT_MODEL: &str = "gemini-2.5-flash";
const TIMEOUT: Duration = Duration::from_secs(30);

/// Google's Gemini API over HTTPS. The key travels in the `x-goog-api-key` header only.
#[derive(Clone)]
pub struct GeminiHttp {
    http: reqwest::Client,
    api_key: String,
    model: String,
    base_url: String,
}

impl fmt::Debug for GeminiHttp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GeminiHttp")
            .field("api_key", &"<redacted>")
            .field("model", &self.model)
            .field("base_url", &self.base_url)
            .finish()
    }
}

impl GeminiHttp {
    /// Reads `GEMINI_API_KEY` (absent or blank: `None`, the API keeps [`NotConfigured`]) and
    /// `GEMINI_MODEL` (default `gemini-2.5-flash`).
    pub fn from_env() -> Option<Self> {
        let key = std::env::var("GEMINI_API_KEY").ok()?;
        if key.trim().is_empty() {
            return None;
        }
        let model = std::env::var("GEMINI_MODEL")
            .ok()
            .filter(|m| !m.trim().is_empty())
            .unwrap_or_else(|| DEFAULT_MODEL.to_string());
        Some(Self::new(key, model, DEFAULT_BASE_URL, TIMEOUT))
    }

    /// For tests and other endpoints: a base URL and total timeout of your choosing.
    pub fn new(
        api_key: impl Into<String>,
        model: impl Into<String>,
        base_url: impl Into<String>,
        timeout: Duration,
    ) -> Self {
        let http = reqwest::Client::builder()
            .timeout(timeout)
            .build()
            .expect("reqwest client builds");
        Self {
            http,
            api_key: api_key.into(),
            model: model.into(),
            base_url: base_url.into().trim_end_matches('/').to_string(),
        }
    }
}

/// Our request as Gemini's JSON body.
fn build_body(req: &ChatRequest) -> Value {
    // Adjacent calls (or results) share one turn, as Gemini expects.
    let mut contents: Vec<(&str, Vec<Value>)> = Vec::new();
    let mut push = |role: &'static str, part: Value| match contents.last_mut() {
        Some((r, parts)) if *r == role => parts.push(part),
        _ => contents.push((role, vec![part])),
    };
    for m in &req.history {
        match m {
            Message::User(t) => push("user", json!({ "text": t })),
            Message::Model(t) => push("model", json!({ "text": t })),
            Message::ToolCall { name, args } => push(
                "model",
                json!({ "functionCall": { "name": name, "args": args } }),
            ),
            Message::ToolResult { name, result } => push(
                "user",
                json!({ "functionResponse": { "name": name, "response": { "result": result } } }),
            ),
        }
    }
    let contents: Vec<Value> = contents
        .into_iter()
        .map(|(role, parts)| json!({ "role": role, "parts": parts }))
        .collect();

    let mut body = json!({
        "systemInstruction": { "parts": [{ "text": req.system }] },
        "contents": contents,
        "generationConfig": { "maxOutputTokens": req.max_output_tokens },
    });
    if let Some(budget) = req.thinking_budget {
        body["generationConfig"]["thinkingConfig"] = json!({ "thinkingBudget": budget });
    }
    if !req.tools.is_empty() {
        let decls: Vec<Value> = req
            .tools
            .iter()
            .map(|t| {
                let mut decl = json!({ "name": t.name, "description": t.description });
                // A tool without arguments sends no `parameters` at all (Gemini refuses an
                // empty object schema).
                if let Some(params) = &t.params {
                    decl["parameters"] = params.clone();
                }
                decl
            })
            .collect();
        body["tools"] = json!([{ "functionDeclarations": decls }]);
    }
    body
}

/// Gemini's answer as a [`ChatReply`], or a plain-language refusal.
fn parse_reply(v: &Value) -> Result<ChatReply, ChatError> {
    if let Some(reason) = v
        .pointer("/promptFeedback/blockReason")
        .and_then(Value::as_str)
    {
        return Err(ChatError::Refused(format!(
            "the request was blocked ({reason})"
        )));
    }
    let candidate = v
        .get("candidates")
        .and_then(Value::as_array)
        .and_then(|c| c.first())
        .ok_or_else(|| ChatError::Refused("the model returned no answer".into()))?;
    let parts = candidate
        .pointer("/content/parts")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();

    let mut texts: Vec<&str> = Vec::new();
    let mut tool_calls = Vec::new();
    for p in &parts {
        if let Some(t) = p.get("text").and_then(Value::as_str) {
            texts.push(t);
        }
        if let Some(fc) = p.get("functionCall")
            && let Some(name) = fc.get("name").and_then(Value::as_str)
        {
            let args = fc.get("args").cloned().unwrap_or_else(|| json!({}));
            tool_calls.push((name.to_string(), args));
        }
    }
    let text = texts.concat();
    if text.is_empty() && tool_calls.is_empty() {
        let why = candidate
            .get("finishReason")
            .and_then(Value::as_str)
            .map(|r| format!("the model gave no answer ({r})"))
            .unwrap_or_else(|| "the model gave no answer".into());
        return Err(ChatError::Refused(why));
    }
    let count = |key: &str| {
        v.pointer(&format!("/usageMetadata/{key}"))
            .and_then(Value::as_u64)
            .map(|n| u32::try_from(n).unwrap_or(u32::MAX))
            .unwrap_or(0)
    };
    Ok(ChatReply {
        text: (!text.is_empty()).then_some(text),
        tool_calls,
        tokens_in: count("promptTokenCount"),
        // Thinking tokens are billed as output.
        tokens_out: count("candidatesTokenCount").saturating_add(count("thoughtsTokenCount")),
    })
}

#[async_trait]
impl Chat for GeminiHttp {
    async fn turn(&self, req: &ChatRequest) -> Result<ChatReply, ChatError> {
        let url = format!("{}/models/{}:generateContent", self.base_url, self.model);
        let resp = self
            .http
            .post(url)
            .header("x-goog-api-key", &self.api_key)
            .json(&build_body(req))
            .send()
            .await
            .map_err(classify_send_error)?;
        let status = resp.status();
        let body = resp.text().await.map_err(classify_send_error)?;
        if status.is_success() {
            let v: Value = serde_json::from_str(&body)
                .map_err(|_| ChatError::Transient("the model sent an unreadable answer".into()))?;
            return parse_reply(&v);
        }
        let message = serde_json::from_str::<Value>(&body)
            .ok()
            .and_then(|v| {
                v.pointer("/error/message")
                    .and_then(Value::as_str)
                    .map(str::to_string)
            })
            .unwrap_or_else(|| "no message".into());
        let code = status.as_u16();
        if code == 429 || status.is_server_error() {
            Err(ChatError::Transient(format!("{code}: {message}")))
        } else {
            Err(ChatError::Refused(format!("{code}: {message}")))
        }
    }
}

fn classify_send_error(e: reqwest::Error) -> ChatError {
    if e.is_timeout() {
        ChatError::Timeout
    } else {
        // Without the URL, so nothing about the request leaks into a log line.
        ChatError::Transient(e.without_url().to_string())
    }
}

/// A scripted model for tests: replies (or failures) come out in order, and every request is
/// kept. More can be queued at any time, so a test can script a fake the app already holds.
#[derive(Debug, Default)]
pub struct FakeGemini {
    /// Each answer, after an optional wait.
    script: Mutex<std::collections::VecDeque<(Duration, Result<ChatReply, ChatError>)>>,
    requests: Mutex<Vec<ChatRequest>>,
}

impl FakeGemini {
    pub fn new(script: Vec<ChatReply>) -> Self {
        Self {
            script: Mutex::new(
                script
                    .into_iter()
                    .map(|r| (Duration::ZERO, Ok(r)))
                    .collect(),
            ),
            requests: Mutex::default(),
        }
    }

    /// Queue a reply.
    pub fn push(&self, reply: ChatReply) {
        self.push_slow(reply, Duration::ZERO);
    }

    /// Queue a reply that comes only after `wait`.
    pub fn push_slow(&self, reply: ChatReply, wait: Duration) {
        self.script.lock().unwrap().push_back((wait, Ok(reply)));
    }

    /// Queue a failure.
    pub fn push_err(&self, err: ChatError) {
        self.script
            .lock()
            .unwrap()
            .push_back((Duration::ZERO, Err(err)));
    }

    /// Drop every queued reply (a browser spec starts each conversation from a clean script).
    pub fn clear(&self) {
        self.script.lock().unwrap().clear();
    }

    /// How many queued replies are left.
    pub fn left(&self) -> usize {
        self.script.lock().unwrap().len()
    }

    /// Every request seen so far, oldest first.
    pub fn requests(&self) -> Vec<ChatRequest> {
        self.requests.lock().unwrap().clone()
    }
}

#[async_trait]
impl Chat for FakeGemini {
    async fn turn(&self, req: &ChatRequest) -> Result<ChatReply, ChatError> {
        self.requests.lock().unwrap().push(req.clone());
        let next = self.script.lock().unwrap().pop_front();
        let Some((wait, answer)) = next else {
            return Ok(ChatReply {
                text: Some("(no more scripted replies)".into()),
                ..ChatReply::default()
            });
        };
        if !wait.is_zero() {
            tokio::time::sleep(wait).await;
        }
        answer
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        Json, Router,
        extract::State,
        http::{HeaderMap, StatusCode, Uri},
        routing::post,
    };
    use domain::assistant::tools::ToolKind;
    use std::sync::Arc;

    #[derive(Default)]
    struct Seen {
        body: Option<Value>,
        key: Option<String>,
        uri: Option<String>,
    }

    /// A local stand-in for Google: answers every POST with `status` and `reply`, after `delay`.
    async fn mock(status: u16, reply: Value, delay: Duration) -> (String, Arc<Mutex<Seen>>) {
        let seen = Arc::new(Mutex::new(Seen::default()));
        let app = Router::new()
            .route(
                "/models/{model}",
                post(
                    move |State((seen, reply)): State<(Arc<Mutex<Seen>>, Value)>,
                          uri: Uri,
                          headers: HeaderMap,
                          Json(body): Json<Value>| async move {
                        {
                            let mut s = seen.lock().unwrap();
                            s.body = Some(body);
                            s.uri = Some(uri.to_string());
                            s.key = headers
                                .get("x-goog-api-key")
                                .and_then(|v| v.to_str().ok())
                                .map(str::to_string);
                        }
                        tokio::time::sleep(delay).await;
                        (StatusCode::from_u16(status).unwrap(), Json(reply))
                    },
                ),
            )
            .with_state((seen.clone(), reply));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (format!("http://{addr}"), seen)
    }

    fn client(base: &str) -> GeminiHttp {
        GeminiHttp::new("SECRET-KEY-123", "test-model", base, Duration::from_secs(5))
    }

    fn request() -> ChatRequest {
        ChatRequest {
            system: "Be brief.".into(),
            history: vec![
                Message::User("find the job".into()),
                Message::ToolCall {
                    name: "find_jobs".into(),
                    args: json!({"q": "x"}),
                },
                Message::ToolResult {
                    name: "find_jobs".into(),
                    result: json!({"n": 1}),
                },
            ],
            tools: vec![ToolSpec {
                name: "find_jobs",
                kind: ToolKind::Read,
                description: "Finds jobs.",
                params: Some(json!({"type": "object", "properties": {"q": {"type": "string"}}})),
            }],
            max_output_tokens: 256,
            thinking_budget: None,
        }
    }

    fn ok_text(t: &str) -> Value {
        json!({"candidates": [{"content": {"role": "model", "parts": [{"text": t}]}}]})
    }

    #[tokio::test]
    async fn request_has_tools_as_function_declarations() {
        let (base, seen) = mock(200, ok_text("hi"), Duration::ZERO).await;
        client(&base).turn(&request()).await.unwrap();
        let s = seen.lock().unwrap();
        let body = s.body.as_ref().unwrap();
        assert_eq!(body["systemInstruction"]["parts"][0]["text"], "Be brief.");
        let decl = &body["tools"][0]["functionDeclarations"][0];
        assert_eq!(decl["name"], "find_jobs");
        assert_eq!(decl["description"], "Finds jobs.");
        assert_eq!(decl["parameters"]["type"], "object");
        assert_eq!(body["generationConfig"]["maxOutputTokens"], 256);
        // No budget given: Gemini's own default.
        assert!(body["generationConfig"].get("thinkingConfig").is_none());
        assert_eq!(body["contents"][0]["role"], "user");
        assert_eq!(body["contents"][1]["role"], "model");
        assert_eq!(
            body["contents"][1]["parts"][0]["functionCall"]["name"],
            "find_jobs"
        );
        assert_eq!(body["contents"][2]["role"], "user");
        assert_eq!(
            body["contents"][2]["parts"][0]["functionResponse"]["response"]["result"]["n"],
            1
        );
        assert!(
            s.uri
                .as_ref()
                .unwrap()
                .starts_with("/models/test-model:generateContent")
        );
    }

    #[tokio::test]
    async fn a_function_call_reply_is_parsed() {
        let reply = json!({"candidates": [{"content": {"parts": [
            {"text": "Looking. "},
            {"text": "One moment."},
            {"functionCall": {"name": "find_jobs", "args": {"q": "z"}}}
        ]}}]});
        let (base, _) = mock(200, reply, Duration::ZERO).await;
        let r = client(&base).turn(&request()).await.unwrap();
        assert_eq!(r.text.as_deref(), Some("Looking. One moment."));
        assert_eq!(
            r.tool_calls,
            vec![("find_jobs".to_string(), json!({"q": "z"}))]
        );
    }

    #[tokio::test]
    async fn usage_tokens_are_read() {
        let mut reply = ok_text("hi");
        reply["usageMetadata"] = json!({"promptTokenCount": 11, "candidatesTokenCount": 7});
        let (base, _) = mock(200, reply, Duration::ZERO).await;
        let r = client(&base).turn(&request()).await.unwrap();
        assert_eq!((r.tokens_in, r.tokens_out), (11, 7));
    }

    #[tokio::test]
    async fn a_thinking_budget_is_sent_so_thinking_cannot_eat_the_answer() {
        let (base, seen) = mock(200, ok_text("hi"), Duration::ZERO).await;
        let mut req = request();
        req.max_output_tokens = 2_048;
        req.thinking_budget = Some(512);
        client(&base).turn(&req).await.unwrap();
        let s = seen.lock().unwrap();
        let config = &s.body.as_ref().unwrap()["generationConfig"];
        assert_eq!(config["maxOutputTokens"], 2_048);
        assert_eq!(config["thinkingConfig"]["thinkingBudget"], 512);
    }

    #[tokio::test]
    async fn the_fake_can_answer_slowly() {
        let fake = FakeGemini::default();
        fake.push_slow(ChatReply::default(), Duration::from_secs(5));
        let r = tokio::time::timeout(Duration::from_millis(100), fake.turn(&request())).await;
        assert!(r.is_err(), "still waiting");
    }

    #[tokio::test]
    async fn thinking_tokens_count_as_output() {
        let mut reply = ok_text("hi");
        reply["usageMetadata"] =
            json!({"promptTokenCount": 11, "candidatesTokenCount": 7, "thoughtsTokenCount": 30});
        let (base, _) = mock(200, reply, Duration::ZERO).await;
        let r = client(&base).turn(&request()).await.unwrap();
        assert_eq!((r.tokens_in, r.tokens_out), (11, 37));
    }

    #[tokio::test]
    async fn a_tool_without_arguments_sends_no_parameters() {
        let (base, seen) = mock(200, ok_text("hi"), Duration::ZERO).await;
        let mut req = request();
        req.tools.push(ToolSpec {
            name: "my_work",
            kind: ToolKind::Read,
            description: "Your work.",
            params: None,
        });
        client(&base).turn(&req).await.unwrap();
        let s = seen.lock().unwrap();
        let decls = &s.body.as_ref().unwrap()["tools"][0]["functionDeclarations"];
        assert!(decls[0].get("parameters").is_some());
        assert_eq!(decls[1]["name"], "my_work");
        assert!(decls[1].get("parameters").is_none());
    }

    #[tokio::test]
    async fn a_30_second_wait_is_a_timeout() {
        // The adapter's limit is 30 s; the test shortens it so it need not wait that long.
        assert_eq!(TIMEOUT, Duration::from_secs(30));
        let (base, _) = mock(200, ok_text("late"), Duration::from_secs(3)).await;
        let g = GeminiHttp::new("k", "m", base, Duration::from_millis(200));
        assert!(matches!(g.turn(&request()).await, Err(ChatError::Timeout)));
    }

    #[tokio::test]
    async fn the_key_is_a_header_never_in_the_url_or_logs() {
        let (base, seen) = mock(200, ok_text("hi"), Duration::ZERO).await;
        let g = client(&base);
        g.turn(&request()).await.unwrap();
        {
            let s = seen.lock().unwrap();
            assert_eq!(s.key.as_deref(), Some("SECRET-KEY-123"));
            assert!(!s.uri.as_ref().unwrap().contains("SECRET-KEY-123"));
        }
        assert!(!format!("{g:?}").contains("SECRET-KEY-123"));

        // Nor in an error, whether Google refused or the connection failed.
        let (base, _) = mock(
            403,
            json!({"error": {"message": "API key not valid"}}),
            Duration::ZERO,
        )
        .await;
        let e = client(&base).turn(&request()).await.unwrap_err();
        assert!(matches!(&e, ChatError::Refused(m) if m.contains("API key not valid")));
        assert!(!format!("{e} {e:?}").contains("SECRET-KEY-123"));
        let e = client("http://127.0.0.1:1")
            .turn(&request())
            .await
            .unwrap_err();
        assert!(!format!("{e} {e:?}").contains("SECRET-KEY-123"));
    }

    #[tokio::test]
    async fn statuses_map_to_transient_or_refused() {
        for (code, transient) in [(429, true), (500, true), (503, true), (400, false)] {
            let (base, _) = mock(code, json!({"error": {"message": "m"}}), Duration::ZERO).await;
            let e = client(&base).turn(&request()).await.unwrap_err();
            assert_eq!(matches!(e, ChatError::Transient(_)), transient, "{code}");
            assert_eq!(matches!(e, ChatError::Refused(_)), !transient, "{code}");
        }
    }

    #[tokio::test]
    async fn a_blocked_or_empty_candidate_is_refused() {
        for reply in [
            json!({"promptFeedback": {"blockReason": "SAFETY"}}),
            json!({"candidates": []}),
            json!({"candidates": [{"finishReason": "SAFETY"}]}),
        ] {
            let (base, _) = mock(200, reply, Duration::ZERO).await;
            let e = client(&base).turn(&request()).await.unwrap_err();
            assert!(matches!(e, ChatError::Refused(_)), "{e:?}");
        }
    }

    #[tokio::test]
    async fn the_fake_pops_in_order_records_and_then_says_so() {
        let fake = FakeGemini::new(vec![ChatReply {
            text: Some("one".into()),
            ..ChatReply::default()
        }]);
        assert_eq!(
            fake.turn(&request()).await.unwrap().text.as_deref(),
            Some("one")
        );
        assert_eq!(
            fake.turn(&request()).await.unwrap().text.as_deref(),
            Some("(no more scripted replies)")
        );
        assert_eq!(fake.requests().len(), 2);
        // More can be queued later, failures too.
        fake.push_err(ChatError::Timeout);
        assert_eq!(fake.left(), 1);
        assert!(matches!(
            fake.turn(&request()).await,
            Err(ChatError::Timeout)
        ));
    }

    #[tokio::test]
    async fn not_configured_refuses_every_turn() {
        assert!(matches!(
            NotConfigured.turn(&request()).await,
            Err(ChatError::NotConfigured)
        ));
        assert!(!NotConfigured.is_configured());
        assert!(FakeGemini::default().is_configured());
    }
}
