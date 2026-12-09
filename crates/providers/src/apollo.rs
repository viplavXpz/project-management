//! Apollo, read only (sales CRM lane F). An import reads what a saved Apollo list already holds
//! and never calls anything that reveals or enriches (those spend Apollo credits). The only two
//! calls this adapter can make are "list my lists" and "list the saved contacts of a list".
//!
//! Contacts are handed over as the JSON Apollo sent; the sales domain reads them
//! (`domain::sales::imports::apollo`).

use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use serde::Deserialize;
use serde_json::{Value, json};

/// Contacts asked for per page.
pub const PAGE_SIZE: u32 = 100;

const BASE_URL: &str = "https://api.apollo.io";

/// A saved list of contacts in Apollo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApolloList {
    pub id: String,
    pub name: String,
    pub count: u64,
}

/// One page of a list's contacts.
#[derive(Debug, Clone, PartialEq)]
pub struct ApolloPage {
    pub contacts: Vec<Value>,
    pub has_more: bool,
    /// How many contacts the list holds, when Apollo said.
    pub total: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ApolloError {
    #[error("Apollo is not set up yet")]
    NotSetUp,
    /// Apollo kept answering "too many requests" after the retries.
    #[error("Apollo is busy; try again in a few minutes")]
    RateLimited,
    /// The key may not read lists or contacts.
    #[error("{0}")]
    Forbidden(String),
    /// Apollo does not know the list.
    #[error("Apollo does not have that list")]
    UnknownList,
    #[error("Apollo said no: {0}")]
    Rejected(String),
    #[error("Apollo is not answering: {0}")]
    Unavailable(String),
}

impl ApolloError {
    /// Worth trying again later.
    pub fn is_transient(&self) -> bool {
        matches!(self, ApolloError::RateLimited | ApolloError::Unavailable(_))
    }
}

#[async_trait]
pub trait Apollo: Send + Sync {
    /// The saved contact lists of the account.
    async fn lists(&self) -> Result<Vec<ApolloList>, ApolloError>;
    /// One page (1-based) of the saved contacts of a list. Never reveals or enriches.
    async fn contacts(&self, list_id: &str, page: u32) -> Result<ApolloPage, ApolloError>;
}

/// The real client.
#[derive(Clone)]
pub struct ApolloHttp {
    key: String,
    base: String,
    http: reqwest::Client,
    /// How long to wait before trying again after "too many requests" (when Apollo names no time).
    retry_wait: Duration,
    retries: u32,
}

impl ApolloHttp {
    pub fn new(api_key: impl Into<String>) -> Self {
        Self::with_base_url(api_key, BASE_URL)
    }

    /// Another address (tests).
    pub fn with_base_url(api_key: impl Into<String>, base: impl Into<String>) -> Self {
        ApolloHttp {
            key: api_key.into(),
            base: base.into().trim_end_matches('/').to_string(),
            http: reqwest::Client::builder()
                .timeout(Duration::from_secs(30))
                .build()
                .unwrap_or_default(),
            retry_wait: Duration::from_secs(20),
            retries: 3,
        }
    }

    /// Wait this long (instead of 20 s) before a retry, and at most `retries` retries.
    pub fn with_retry(mut self, wait: Duration, retries: u32) -> Self {
        self.retry_wait = wait;
        self.retries = retries;
        self
    }

    async fn send(&self, req: reqwest::RequestBuilder) -> Result<Value, ApolloError> {
        let mut tries = 0;
        loop {
            let res = req
                .try_clone()
                .ok_or_else(|| ApolloError::Rejected("request could not be repeated".into()))?
                .header("x-api-key", &self.key)
                .header("Cache-Control", "no-cache")
                .send()
                .await
                .map_err(|e| ApolloError::Unavailable(e.without_url().to_string()))?;
            let status = res.status();
            if status.as_u16() == 429 {
                if tries >= self.retries {
                    return Err(ApolloError::RateLimited);
                }
                tries += 1;
                let wait = res
                    .headers()
                    .get("retry-after")
                    .and_then(|v| v.to_str().ok())
                    .and_then(|v| v.trim().parse::<u64>().ok())
                    .map(Duration::from_secs)
                    .map_or(self.retry_wait, |w| w.min(Duration::from_secs(120)));
                let wait = if self.retry_wait.is_zero() {
                    Duration::ZERO
                } else {
                    wait
                };
                pause(wait).await;
                continue;
            }
            let text = res
                .text()
                .await
                .map_err(|e| ApolloError::Unavailable(e.without_url().to_string()))?;
            let body: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
            if status.is_success() {
                return Ok(body);
            }
            let detail = body
                .get("error")
                .or_else(|| body.get("message"))
                .and_then(Value::as_str)
                .map(str::to_string)
                .unwrap_or_else(|| text.chars().take(200).collect());
            return Err(match status.as_u16() {
                401 => ApolloError::Forbidden("Apollo did not accept the key.".into()),
                403 => ApolloError::Forbidden(
                    "This Apollo key cannot read saved lists. Allow reading contacts on a list in \
                     Apollo, or export the list as a file and import that."
                        .into(),
                ),
                404 => ApolloError::UnknownList,
                422 if detail.to_lowercase().contains("not contacts lists") => {
                    ApolloError::Rejected("That is not a contacts list.".into())
                }
                500..=599 => ApolloError::Unavailable(format!("{status}")),
                _ => ApolloError::Rejected(format!("{status}: {detail}")),
            });
        }
    }
}

/// Wait without a runtime of our own (this crate does not depend on tokio): a thread sleeps and
/// wakes the task. Used only for the rare "too many requests" wait.
async fn pause(wait: Duration) {
    use std::future::poll_fn;
    use std::task::{Poll, Waker};
    if wait.is_zero() {
        return;
    }
    let shared: Arc<Mutex<(bool, Option<Waker>)>> = Arc::new(Mutex::new((false, None)));
    let theirs = shared.clone();
    std::thread::spawn(move || {
        std::thread::sleep(wait);
        let mut g = theirs.lock().unwrap_or_else(|e| e.into_inner());
        g.0 = true;
        if let Some(w) = g.1.take() {
            w.wake();
        }
    });
    poll_fn(|cx| {
        let mut g = shared.lock().unwrap_or_else(|e| e.into_inner());
        if g.0 {
            Poll::Ready(())
        } else {
            g.1 = Some(cx.waker().clone());
            Poll::Pending
        }
    })
    .await
}

#[derive(Deserialize)]
struct Label {
    id: Option<String>,
    name: Option<String>,
    cached_count: Option<u64>,
    modality: Option<String>,
}

#[async_trait]
impl Apollo for ApolloHttp {
    async fn lists(&self) -> Result<Vec<ApolloList>, ApolloError> {
        // Reads the account's labels (its saved lists). Nothing is spent.
        let body = self
            .send(self.http.get(format!("{}/api/v1/labels", self.base)))
            .await?;
        let labels: Vec<Label> = match body {
            Value::Array(_) => serde_json::from_value(body).unwrap_or_default(),
            other => other
                .get("labels")
                .cloned()
                .and_then(|v| serde_json::from_value(v).ok())
                .unwrap_or_default(),
        };
        Ok(labels
            .into_iter()
            .filter(|l| l.modality.as_deref().is_none_or(|m| m == "contacts"))
            .filter_map(|l| {
                Some(ApolloList {
                    id: l.id?,
                    name: l.name.unwrap_or_default(),
                    count: l.cached_count.unwrap_or(0),
                })
            })
            .collect())
    }

    async fn contacts(&self, list_id: &str, page: u32) -> Result<ApolloPage, ApolloError> {
        // The saved contacts carrying this label: a read, although it is a POST.
        let body = self
            .send(
                self.http
                    .post(format!("{}/api/v1/contacts/search", self.base))
                    .json(&json!({
                        "contact_label_ids": [list_id],
                        "page": page,
                        "per_page": PAGE_SIZE,
                    })),
            )
            .await?;
        let contacts = body
            .get("contacts")
            .or_else(|| body.get("people"))
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let pagination = body.get("pagination");
        let total_pages = pagination
            .and_then(|p| p.get("total_pages"))
            .and_then(Value::as_u64);
        let total = pagination
            .and_then(|p| p.get("total_entries"))
            .and_then(Value::as_u64);
        let has_more = !contacts.is_empty() && total_pages.is_some_and(|t| u64::from(page) < t);
        Ok(ApolloPage {
            contacts,
            has_more,
            total,
        })
    }
}

/// A fake list with its contacts.
type FakeList = (ApolloList, Vec<Value>);

/// A stand-in for tests and the dev server: lists and contacts given up front, and a log of
/// every call made (to prove an import only ever reads).
#[derive(Clone, Default)]
pub struct FakeApollo {
    lists: Arc<Mutex<Vec<FakeList>>>,
    calls: Arc<Mutex<Vec<String>>>,
    fail: Arc<Mutex<Option<ApolloError>>>,
}

impl FakeApollo {
    pub fn new() -> Self {
        Self::default()
    }

    /// Add a list with its contacts (as Apollo's JSON).
    pub fn with_list(self, id: &str, name: &str, contacts: Vec<Value>) -> Self {
        self.lists.lock().unwrap_or_else(|e| e.into_inner()).push((
            ApolloList {
                id: id.into(),
                name: name.into(),
                count: contacts.len() as u64,
            },
            contacts,
        ));
        self
    }

    /// Every call, as `lists` or `contacts:<list>:<page>`.
    pub fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Make every later call fail with `error`.
    pub fn fail_with(&self, error: ApolloError) {
        *self.fail.lock().unwrap_or_else(|e| e.into_inner()) = Some(error);
    }

    fn log(&self, what: String) {
        self.calls
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(what);
    }

    fn failure(&self) -> Option<ApolloError> {
        self.fail.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

#[async_trait]
impl Apollo for FakeApollo {
    async fn lists(&self) -> Result<Vec<ApolloList>, ApolloError> {
        self.log("lists".into());
        if let Some(e) = self.failure() {
            return Err(e);
        }
        Ok(self
            .lists
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .map(|(l, _)| l.clone())
            .collect())
    }

    async fn contacts(&self, list_id: &str, page: u32) -> Result<ApolloPage, ApolloError> {
        self.log(format!("contacts:{list_id}:{page}"));
        if let Some(e) = self.failure() {
            return Err(e);
        }
        let lists = self.lists.lock().unwrap_or_else(|e| e.into_inner());
        let (_, all) = lists
            .iter()
            .find(|(l, _)| l.id == list_id)
            .ok_or(ApolloError::UnknownList)?;
        let size = PAGE_SIZE as usize;
        let start = (page.max(1) as usize - 1) * size;
        let contacts: Vec<Value> = all.iter().skip(start).take(size).cloned().collect();
        Ok(ApolloPage {
            has_more: start + contacts.len() < all.len(),
            contacts,
            total: Some(all.len() as u64),
        })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use axum::{
        Json, Router,
        extract::State,
        http::{HeaderMap, StatusCode, Uri},
        response::IntoResponse,
        routing::any,
    };

    use super::*;

    #[derive(Clone, Default)]
    struct Seen {
        requests: Arc<Mutex<Vec<(String, String)>>>,
        limited: Arc<AtomicUsize>,
        limit_first: usize,
    }

    async fn handle(
        State(s): State<Seen>,
        method: axum::http::Method,
        uri: Uri,
        headers: HeaderMap,
        body: String,
    ) -> axum::response::Response {
        s.requests
            .lock()
            .unwrap()
            .push((method.to_string(), uri.path().to_string()));
        assert!(
            headers.get("x-api-key").is_some(),
            "the key travels in a header"
        );
        if s.limited.load(Ordering::SeqCst) < s.limit_first {
            s.limited.fetch_add(1, Ordering::SeqCst);
            return (StatusCode::TOO_MANY_REQUESTS, "slow down").into_response();
        }
        match uri.path() {
            "/api/v1/labels" => Json(json!([
                {"id": "l1", "name": "Dev Furniture", "cached_count": 3, "modality": "contacts"},
                {"id": "l2", "name": "Accounts", "cached_count": 9, "modality": "accounts"}
            ]))
            .into_response(),
            "/api/v1/contacts/search" => {
                let v: Value = serde_json::from_str(&body).unwrap();
                assert_eq!(v["contact_label_ids"], json!(["l1"]));
                assert_eq!(v["per_page"], json!(100));
                Json(json!({
                    "contacts": [{"id": "c1", "first_name": "Anita"}],
                    "pagination": {"page": v["page"], "total_pages": 2, "total_entries": 150}
                }))
                .into_response()
            }
            _ => StatusCode::NOT_FOUND.into_response(),
        }
    }

    async fn serve(limit_first: usize) -> (String, Seen) {
        let seen = Seen {
            limit_first,
            ..Default::default()
        };
        let app = Router::new().fallback(any(handle)).with_state(seen.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (format!("http://{addr}"), seen)
    }

    #[tokio::test]
    async fn only_read_endpoints_are_called() {
        let (url, seen) = serve(0).await;
        let a = ApolloHttp::with_base_url("test-key", url).with_retry(Duration::ZERO, 3);
        let lists = a.lists().await.unwrap();
        assert_eq!(
            lists,
            vec![ApolloList {
                id: "l1".into(),
                name: "Dev Furniture".into(),
                count: 3
            }],
            "account lists are not contact lists"
        );
        let p1 = a.contacts("l1", 1).await.unwrap();
        assert!(p1.has_more && p1.total == Some(150));
        let p2 = a.contacts("l1", 2).await.unwrap();
        assert!(!p2.has_more);
        let calls = seen.requests.lock().unwrap().clone();
        for (method, path) in &calls {
            let allowed = (method == "GET" && path == "/api/v1/labels")
                || (method == "POST" && path == "/api/v1/contacts/search");
            assert!(allowed, "{method} {path} is not a read of a list");
        }
        assert_eq!(calls.len(), 3);
    }

    #[tokio::test]
    async fn a_rate_limit_answer_is_retried_then_reported() {
        let (url, seen) = serve(2).await;
        let a = ApolloHttp::with_base_url("k", url).with_retry(Duration::ZERO, 3);
        // Two limited answers, then success: the caller never notices.
        assert!(a.contacts("l1", 1).await.is_ok());
        assert_eq!(seen.requests.lock().unwrap().len(), 3);

        let (url, seen) = serve(100).await;
        let a = ApolloHttp::with_base_url("k", url).with_retry(Duration::ZERO, 3);
        assert_eq!(
            a.contacts("l1", 1).await.unwrap_err(),
            ApolloError::RateLimited
        );
        assert_eq!(
            seen.requests.lock().unwrap().len(),
            4,
            "one try and three retries"
        );
    }

    #[tokio::test]
    async fn the_fake_pages_and_logs() {
        let contacts: Vec<Value> = (0..150).map(|i| json!({"id": format!("c{i}")})).collect();
        let f = FakeApollo::new().with_list("l1", "Dev", contacts);
        assert_eq!(f.lists().await.unwrap().len(), 1);
        let p1 = f.contacts("l1", 1).await.unwrap();
        assert_eq!((p1.contacts.len(), p1.has_more), (100, true));
        let p2 = f.contacts("l1", 2).await.unwrap();
        assert_eq!((p2.contacts.len(), p2.has_more), (50, false));
        assert_eq!(
            f.contacts("nope", 1).await.unwrap_err(),
            ApolloError::UnknownList
        );
        assert_eq!(
            f.calls(),
            vec!["lists", "contacts:l1:1", "contacts:l1:2", "contacts:nope:1"]
        );
    }
}
