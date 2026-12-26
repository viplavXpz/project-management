//! Apollo (sales CRM lane F). Three calls, and only these:
//!
//! - "list my lists" and "list the saved contacts of a list": what an import reads. They never
//!   reveal or enrich, and spend nothing.
//! - `bulk_match` (`POST /api/v1/people/bulk_match`, at most [`MATCH_BATCH`] people a request):
//!   "Find numbers and emails" (15 Dec 2026). It **spends Apollo credits**: an email about 1, a
//!   phone number about 8 (only when one is found). Only the sales job behind that button calls
//!   it, after the sales lead saw the cost and confirmed. Emails come back in the answer; numbers
//!   are asked for with `reveal_phone_number=true` and a `webhook_url`, and Apollo sends them
//!   there minutes later.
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

/// The most people one `bulk_match` request takes (Apollo's limit).
pub const MATCH_BATCH: usize = 10;

const BASE_URL: &str = "https://api.apollo.io";

/// The most one call waits in all on "too many requests" before it gives up as
/// [`ApolloError::RateLimited`] (round 2, 5.10): three waits of up to 120 s outlasted the sales
/// job's 5 minutes, and a batch taken then counted as sent. About 2 minutes, leaving room for the
/// call itself inside the job's time.
pub const MAX_TOTAL_WAIT: Duration = Duration::from_secs(100);

/// The most a call made inside a person's request ([`Apollo::lists_now`]) waits in all on "too
/// many requests" (round 5, 5.3): past it the call gives up as [`ApolloError::RateLimited`] at
/// once ("Apollo is busy"), instead of holding the request until the site's own timeout.
pub const REQUEST_MAX_WAIT: Duration = Duration::from_secs(5);

/// How long a call made inside a person's request waits for Apollo's answer.
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);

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

/// A person to match, by the Apollo person id an import kept, with what else we know (Apollo
/// matches on these when the id alone does not find the person).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MatchDetail {
    /// Apollo's *person* id (never a contact's own id). Empty: none known, no `id` is sent.
    pub apollo_id: String,
    pub first_name: Option<String>,
    pub last_name: Option<String>,
    pub organization_name: Option<String>,
    pub domain: Option<String>,
    pub linkedin_url: Option<String>,
}

/// The person Apollo matched: its own id (the webhook names people by it) and their email.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MatchedPerson {
    pub id: String,
    pub email: Option<String>,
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
    /// The account has no credits left.
    #[error("Apollo is out of credits")]
    OutOfCredits,
    /// Apollo refused the key for this call.
    #[error("Check the Apollo key")]
    KeyRefused,
    /// The request went out but no answer came back (a timeout, a dropped connection, or a
    /// server error to a call that spends credits): Apollo may have done it. Never sent again
    /// (it would be paid twice).
    #[error("Apollo did not answer: {0}")]
    Unanswered(String),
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
    /// [`Apollo::lists`] inside a person's request (round 5, 5.3): at most [`REQUEST_MAX_WAIT`]
    /// of waiting on "too many requests", then [`ApolloError::RateLimited`].
    async fn lists_now(&self) -> Result<Vec<ApolloList>, ApolloError> {
        self.lists().await
    }
    /// One page (1-based) of the saved contacts of a list. Never reveals or enriches.
    async fn contacts(&self, list_id: &str, page: u32) -> Result<ApolloPage, ApolloError>;
    /// Match at most [`MATCH_BATCH`] people; one answer per person, in order (`None`: not
    /// matched). Spends credits. With `webhook_url`, numbers are asked for too and arrive there
    /// later.
    async fn bulk_match(
        &self,
        people: &[MatchDetail],
        webhook_url: Option<&str>,
    ) -> Result<Vec<Option<MatchedPerson>>, ApolloError>;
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
    /// The most one call waits in all on "too many requests" ([`MAX_TOTAL_WAIT`] by default).
    max_wait: Duration,
    /// A shorter time to wait for each answer than the client's 30 s (a call inside a request).
    call_timeout: Option<Duration>,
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
            max_wait: MAX_TOTAL_WAIT,
            call_timeout: None,
        }
    }

    /// The same client for a call inside a person's request (round 5, 5.3): it waits at most
    /// [`REQUEST_MAX_WAIT`] in all on "too many requests" (one retry), and [`REQUEST_TIMEOUT`]
    /// for each answer.
    pub fn in_request(&self) -> Self {
        ApolloHttp {
            retries: self.retries.min(1),
            max_wait: REQUEST_MAX_WAIT,
            call_timeout: Some(REQUEST_TIMEOUT),
            ..self.clone()
        }
    }

    /// Wait this long (instead of 20 s) before a retry, and at most `retries` retries.
    pub fn with_retry(mut self, wait: Duration, retries: u32) -> Self {
        self.retry_wait = wait;
        self.retries = retries;
        self
    }

    /// A free read: a server error is worth trying again later ([`ApolloError::Unavailable`]).
    async fn send(&self, req: reqwest::RequestBuilder) -> Result<Value, ApolloError> {
        self.send_as(req, false).await
    }

    /// `paid`: the call spends credits (`bulk_match`). Then a server error (5xx) may come after
    /// Apollo matched and charged (its edge gave up, not its backend), so it is
    /// [`ApolloError::Unanswered`]: never repeated. Only "too many requests" (retried here) and
    /// a connection that never opened mean Apollo surely did nothing.
    async fn send_as(
        &self,
        req: reqwest::RequestBuilder,
        paid: bool,
    ) -> Result<Value, ApolloError> {
        let mut tries = 0;
        let mut waited = Duration::ZERO;
        loop {
            let mut attempt = req
                .try_clone()
                .ok_or_else(|| ApolloError::Rejected("request could not be repeated".into()))?;
            if let Some(t) = self.call_timeout {
                attempt = attempt.timeout(t);
            }
            let res = attempt
                .header("x-api-key", &self.key)
                .header("Cache-Control", "no-cache")
                .send()
                .await
                .map_err(|e| {
                    // Not connected: nothing reached Apollo. Anything else may have.
                    if e.is_connect() {
                        ApolloError::Unavailable(e.without_url().to_string())
                    } else {
                        ApolloError::Unanswered(e.without_url().to_string())
                    }
                })?;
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
                // Never longer in all than MAX_TOTAL_WAIT (REQUEST_MAX_WAIT in a request): the
                // batch is given back, or the person told Apollo is busy, instead.
                if waited + wait > self.max_wait {
                    return Err(ApolloError::RateLimited);
                }
                waited += wait;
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
                .map_err(|e| ApolloError::Unanswered(e.without_url().to_string()))?;
            let body: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
            if status.is_success() {
                return Ok(body);
            }
            // Apollo's words are read here to sort the refusal, never kept: they can echo what
            // was sent (names, LinkedIn addresses), and the error reaches logs and job errors
            // (review of the lead page, minor 4). Only the status and Apollo's error code stay.
            let detail = body
                .get("error")
                .or_else(|| body.get("message"))
                .and_then(Value::as_str)
                .unwrap_or(&text)
                .to_lowercase();
            let rejected = match error_code(&body) {
                Some(code) => format!("{} {code}", status.as_u16()),
                None => status.as_u16().to_string(),
            };
            return Err(match status.as_u16() {
                401 => ApolloError::Forbidden("Apollo did not accept the key.".into()),
                402 => ApolloError::OutOfCredits,
                403 => ApolloError::Forbidden(
                    "This Apollo key cannot read saved lists. Allow reading contacts on a list in \
                     Apollo, or export the list as a file and import that."
                        .into(),
                ),
                404 => ApolloError::UnknownList,
                422 if detail.contains("not contacts lists") => {
                    ApolloError::Rejected("That is not a contacts list.".into())
                }
                500..=599 if paid => ApolloError::Unanswered(format!("{status}")),
                500..=599 => ApolloError::Unavailable(format!("{status}")),
                // A paid call refused for want of credits, in words rather than a 402.
                _ if paid && detail.contains("credit") => ApolloError::OutOfCredits,
                _ => ApolloError::Rejected(rejected),
            });
        }
    }
}

/// Apollo's error code from a refusal's body (`error_code`, else `code`), when it reads as one: a
/// short word of letters, digits, `_`, `-` or `.`. Never free text.
fn error_code(body: &Value) -> Option<&str> {
    ["error_code", "code"]
        .iter()
        .filter_map(|k| body.get(*k).and_then(Value::as_str))
        .map(str::trim)
        .find(|c| {
            !c.is_empty()
                && c.len() <= 64
                && c.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
        })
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

    async fn lists_now(&self) -> Result<Vec<ApolloList>, ApolloError> {
        self.in_request().lists().await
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

    async fn bulk_match(
        &self,
        people: &[MatchDetail],
        webhook_url: Option<&str>,
    ) -> Result<Vec<Option<MatchedPerson>>, ApolloError> {
        self.bulk_match_call(people, webhook_url).await
    }
}

/// An email Apollo has but has not unlocked comes back as a placeholder address.
fn real_email(v: Option<&Value>) -> Option<String> {
    v.and_then(Value::as_str)
        .map(str::trim)
        .filter(|e| !e.is_empty() && e.contains('@') && !e.contains("not_unlocked"))
        .map(str::to_string)
}

impl ApolloHttp {
    async fn bulk_match_call(
        &self,
        people: &[MatchDetail],
        webhook_url: Option<&str>,
    ) -> Result<Vec<Option<MatchedPerson>>, ApolloError> {
        if people.len() > MATCH_BATCH {
            return Err(ApolloError::Rejected(format!(
                "at most {MATCH_BATCH} people a request"
            )));
        }
        if people.is_empty() {
            return Ok(Vec::new());
        }
        let details: Vec<Value> = people
            .iter()
            .map(|p| {
                let mut d = serde_json::Map::new();
                if !p.apollo_id.trim().is_empty() {
                    d.insert("id".into(), json!(p.apollo_id.trim()));
                }
                for (k, v) in [
                    ("first_name", &p.first_name),
                    ("last_name", &p.last_name),
                    ("organization_name", &p.organization_name),
                    ("domain", &p.domain),
                    ("linkedin_url", &p.linkedin_url),
                ] {
                    if let Some(v) = v {
                        d.insert(k.into(), json!(v));
                    }
                }
                Value::Object(d)
            })
            .collect();
        let mut req = self
            .http
            .post(format!("{}/api/v1/people/bulk_match", self.base))
            .json(&json!({ "details": details }));
        if let Some(url) = webhook_url {
            req = req.query(&[("reveal_phone_number", "true"), ("webhook_url", url)]);
        }
        let body = self.send_as(req, true).await.map_err(|e| match e {
            ApolloError::Forbidden(_) => ApolloError::KeyRefused,
            ApolloError::UnknownList => ApolloError::Rejected("404".into()),
            other => other,
        })?;
        let matches = body
            .get("matches")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        Ok((0..people.len())
            .map(|i| {
                let m = matches.get(i).filter(|m| m.is_object())?;
                Some(MatchedPerson {
                    id: m.get("id").and_then(Value::as_str)?.to_string(),
                    email: real_email(m.get("email")),
                })
            })
            .collect())
    }
}

/// A fake list with its contacts.
type FakeList = (ApolloList, Vec<Value>);

/// A fake person `bulk_match` finds: Apollo id, email, numbers.
type FakePerson = (String, Option<String>, Vec<String>);
/// A `bulk_match` the fake was asked: whether it asked for numbers, and the Apollo ids.
pub type MatchRequest = (bool, Vec<String>);
/// The same, with everything it told Apollo about each person.
pub type MatchCall = (bool, Vec<MatchDetail>);

/// A stand-in for tests and the dev server: lists, contacts and matchable people given up
/// front, a log of every call made (to prove an import only ever reads), and the webhooks a
/// real Apollo would send (a test delivers them; see [`FakeApollo::take_webhooks`]).
#[derive(Clone, Default)]
pub struct FakeApollo {
    lists: Arc<Mutex<Vec<FakeList>>>,
    people: Arc<Mutex<Vec<FakePerson>>>,
    webhooks: Arc<Mutex<Vec<(String, Value)>>>,
    match_requests: Arc<Mutex<Vec<MatchRequest>>>,
    match_details: Arc<Mutex<Vec<MatchCall>>>,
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

    /// A person `bulk_match` finds by this Apollo id (Apollo's own id for them is
    /// `person-<apollo_id>`), with their email and the numbers the webhook will carry.
    pub fn with_person(self, apollo_id: &str, email: Option<&str>, phones: &[&str]) -> Self {
        self.people.lock().unwrap_or_else(|e| e.into_inner()).push((
            apollo_id.into(),
            email.map(str::to_string),
            phones.iter().map(|p| p.to_string()).collect(),
        ));
        self
    }

    /// The webhooks Apollo would have sent since the last call, as (address, body): deliver
    /// them to the app to play Apollo's part.
    pub fn take_webhooks(&self) -> Vec<(String, Value)> {
        std::mem::take(&mut *self.webhooks.lock().unwrap_or_else(|e| e.into_inner()))
    }

    /// Every `bulk_match`: whether it asked for numbers, and the Apollo ids it named.
    pub fn match_requests(&self) -> Vec<MatchRequest> {
        self.match_requests
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Every `bulk_match` with everything it told Apollo about each person.
    pub fn match_details(&self) -> Vec<MatchCall> {
        self.match_details
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Every call, as `lists`, `contacts:<list>:<page>` or `bulk_match:<n>[:phones]`.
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

    async fn bulk_match(
        &self,
        people: &[MatchDetail],
        webhook_url: Option<&str>,
    ) -> Result<Vec<Option<MatchedPerson>>, ApolloError> {
        let phones = if webhook_url.is_some() { ":phones" } else { "" };
        self.log(format!("bulk_match:{}{phones}", people.len()));
        self.match_requests
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push((
                webhook_url.is_some(),
                people.iter().map(|p| p.apollo_id.clone()).collect(),
            ));
        self.match_details
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push((webhook_url.is_some(), people.to_vec()));
        if let Some(e) = self.failure() {
            return Err(e);
        }
        if people.len() > MATCH_BATCH {
            return Err(ApolloError::Rejected("too many people".into()));
        }
        let known = self
            .people
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let found: Vec<Option<&FakePerson>> = people
            .iter()
            .map(|d| {
                known
                    .iter()
                    .find(|(id, _, _)| !d.apollo_id.is_empty() && *id == d.apollo_id)
            })
            .collect();
        if let Some(url) = webhook_url {
            let body = json!({
                "status": "success",
                "people": found.iter().flatten().map(|(id, _, numbers)| json!({
                    "id": format!("person-{id}"),
                    "phone_numbers": numbers.iter().map(|n| json!({
                        "raw_number": n,
                        "sanitized_number": n.chars().filter(|c| c.is_ascii_digit() || *c == '+').collect::<String>(),
                        "type_cd": "mobile"
                    })).collect::<Vec<_>>()
                })).collect::<Vec<_>>()
            });
            self.webhooks
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push((url.to_string(), body));
        }
        Ok(found
            .into_iter()
            .map(|p| {
                p.map(|(id, email, _)| MatchedPerson {
                    id: format!("person-{id}"),
                    email: email.clone(),
                })
            })
            .collect())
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
        /// The `Retry-After` of each "too many requests".
        retry_after: Option<u64>,
        queries: Arc<Mutex<Vec<String>>>,
        bodies: Arc<Mutex<Vec<Value>>>,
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
            let mut res = (StatusCode::TOO_MANY_REQUESTS, "slow down").into_response();
            if let Some(secs) = s.retry_after {
                res.headers_mut()
                    .insert("retry-after", secs.to_string().parse().unwrap());
            }
            return res;
        }
        match uri.path() {
            "/api/v1/labels" => Json(json!([
                {"id": "l1", "name": "Dev Furniture", "cached_count": 3, "modality": "contacts"},
                {"id": "l2", "name": "Accounts", "cached_count": 9, "modality": "accounts"}
            ]))
            .into_response(),
            "/api/v1/contacts/search" => {
                let v: Value = serde_json::from_str(&body).unwrap();
                if v["contact_label_ids"] == json!(["down"]) {
                    return (StatusCode::SERVICE_UNAVAILABLE, "down").into_response();
                }
                assert_eq!(v["contact_label_ids"], json!(["l1"]));
                assert_eq!(v["per_page"], json!(100));
                Json(json!({
                    "contacts": [{"id": "c1", "first_name": "Anita"}],
                    "pagination": {"page": v["page"], "total_pages": 2, "total_entries": 150}
                }))
                .into_response()
            }
            "/api/v1/people/bulk_match" => {
                let v: Value = serde_json::from_str(&body).unwrap();
                let details = v["details"].as_array().unwrap();
                let query = uri.query().unwrap_or("");
                s.queries.lock().unwrap().push(query.to_string());
                if details.iter().any(|d| d["id"] == "broke") {
                    return (
                        StatusCode::PAYMENT_REQUIRED,
                        "{\"error\":\"insufficient credits\"}",
                    )
                        .into_response();
                }
                // Apollo's refusal may echo what it was sent (names, LinkedIn addresses).
                if details.iter().any(|d| d["id"] == "echo") {
                    return (
                        StatusCode::UNPROCESSABLE_ENTITY,
                        "{\"error\":\"Could not match Anita Rao (linkedin.com/in/anita-rao)\",\
                         \"error_code\":\"invalid_details\"}",
                    )
                        .into_response();
                }
                if details.iter().any(|d| d["id"] == "echo-plain") {
                    return (StatusCode::BAD_REQUEST, "Anita Rao anita@kestrel.example")
                        .into_response();
                }
                if details.iter().any(|d| d["id"] == "no-credits") {
                    return (
                        StatusCode::UNPROCESSABLE_ENTITY,
                        "{\"error\":\"You have insufficient credits\"}",
                    )
                        .into_response();
                }
                if details.iter().any(|d| d["id"] == "locked") {
                    return (StatusCode::UNAUTHORIZED, "{}").into_response();
                }
                // Apollo's edge gives up after its backend may have matched (and charged).
                if details.iter().any(|d| d["id"] == "edge") {
                    return (StatusCode::BAD_GATEWAY, "bad gateway").into_response();
                }
                s.bodies.lock().unwrap().push(v.clone());
                let matches: Vec<Value> = details
                    .iter()
                    .map(|d| {
                        if d["id"] == "unknown" || d.get("id").is_none() {
                            Value::Null
                        } else {
                            json!({"id": format!("person-{}", d["id"].as_str().unwrap()),
                                   "email": format!("{}@found.example", d["id"].as_str().unwrap())})
                        }
                    })
                    .collect();
                Json(json!({"status": "success", "matches": matches})).into_response()
            }
            _ => StatusCode::NOT_FOUND.into_response(),
        }
    }

    async fn serve(limit_first: usize) -> (String, Seen) {
        serve_with(Seen {
            limit_first,
            ..Default::default()
        })
        .await
    }

    async fn serve_with(seen: Seen) -> (String, Seen) {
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

    /// Round 2 (5.10): long Retry-After answers are waited out only up to MAX_TOTAL_WAIT in all;
    /// past that the call gives up as busy (its batch is given back), never outlasting the job.
    #[tokio::test]
    async fn the_waits_on_too_many_requests_stop_at_about_two_minutes() {
        let (url, seen) = serve_with(Seen {
            limit_first: 100,
            retry_after: Some(60),
            ..Default::default()
        })
        .await;
        // The waits themselves are skipped here (zero), but counted as Apollo asked.
        let a = ApolloHttp::with_base_url("k", url).with_retry(Duration::ZERO, 3);
        assert_eq!(
            a.contacts("l1", 1).await.unwrap_err(),
            ApolloError::RateLimited
        );
        assert_eq!(
            seen.requests.lock().unwrap().len(),
            2,
            "60 s waited once; a second 60 s is past the limit"
        );
        let (url, seen) = serve_with(Seen {
            limit_first: 100,
            retry_after: Some(120),
            ..Default::default()
        })
        .await;
        let a = ApolloHttp::with_base_url("k", url).with_retry(Duration::ZERO, 3);
        assert_eq!(
            a.contacts("l1", 1).await.unwrap_err(),
            ApolloError::RateLimited
        );
        assert_eq!(seen.requests.lock().unwrap().len(), 1);
        assert!(MAX_TOTAL_WAIT <= Duration::from_secs(120));
    }

    /// Round 5, 5.3: inside a request the lists are asked with at most REQUEST_MAX_WAIT of
    /// waiting on "too many requests": a longer Retry-After (or none named, 20 s) is "busy" at
    /// once, never 100 s of waiting behind the person's request.
    #[tokio::test]
    async fn in_a_request_too_many_requests_is_busy_at_once() {
        let (url, seen) = serve_with(Seen {
            limit_first: 100,
            retry_after: Some(10),
            ..Default::default()
        })
        .await;
        let a = ApolloHttp::with_base_url("k", url).with_retry(Duration::ZERO, 3);
        assert_eq!(a.lists_now().await.unwrap_err(), ApolloError::RateLimited);
        assert_eq!(seen.requests.lock().unwrap().len(), 1, "no wait of 10 s");
        // The job's own calls still wait it out (up to MAX_TOTAL_WAIT).
        assert_eq!(a.lists().await.unwrap_err(), ApolloError::RateLimited);
        assert_eq!(seen.requests.lock().unwrap().len(), 1 + 4);
        // No Retry-After: the 20 s default is past the request's limit too.
        let (url, seen) = serve(100).await;
        let a = ApolloHttp::with_base_url("k", url);
        assert_eq!(a.lists_now().await.unwrap_err(), ApolloError::RateLimited);
        assert_eq!(seen.requests.lock().unwrap().len(), 1);
        // A short Retry-After is waited once, and the lists come back.
        let (url, seen) = serve_with(Seen {
            limit_first: 1,
            retry_after: Some(1),
            ..Default::default()
        })
        .await;
        let a = ApolloHttp::with_base_url("k", url).with_retry(Duration::ZERO, 3);
        assert_eq!(a.lists_now().await.unwrap().len(), 1);
        assert_eq!(seen.requests.lock().unwrap().len(), 2);
        assert!(REQUEST_MAX_WAIT <= Duration::from_secs(5));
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

    fn detail(id: &str) -> MatchDetail {
        MatchDetail {
            apollo_id: id.into(),
            first_name: Some("Anita".into()),
            last_name: Some("Rao".into()),
            organization_name: Some("Dev Co".into()),
            domain: Some("dev.example".into()),
            linkedin_url: None,
        }
    }

    #[tokio::test]
    async fn bulk_match_posts_ten_and_asks_for_phones_only_with_a_webhook() {
        let (url, seen) = serve(0).await;
        let a = ApolloHttp::with_base_url("k", url).with_retry(Duration::ZERO, 0);
        let mut people: Vec<MatchDetail> = (0..9).map(|i| detail(&format!("a{i}"))).collect();
        people.push(detail("unknown"));
        let got = a
            .bulk_match(
                &people,
                Some("https://portal.example/api/sales/apollo/numbers/tok"),
            )
            .await
            .unwrap();
        assert_eq!(got.len(), 10);
        assert_eq!(
            got[0],
            Some(MatchedPerson {
                id: "person-a0".into(),
                email: Some("a0@found.example".into())
            })
        );
        assert_eq!(got[9], None, "a null match is no match");
        let emails_only = a.bulk_match(&people[..2], None).await.unwrap();
        assert_eq!(emails_only.len(), 2);
        let queries = seen.queries.lock().unwrap().clone();
        assert!(
            queries[0].contains("reveal_phone_number=true"),
            "{}",
            queries[0]
        );
        assert!(queries[0].contains("webhook_url=https"), "{}", queries[0]);
        assert!(
            !queries[1].contains("reveal_phone_number=true"),
            "{}",
            queries[1]
        );
        assert!(!queries[1].contains("webhook_url"), "{}", queries[1]);
        // More than ten is never sent.
        let eleven: Vec<MatchDetail> = (0..11).map(|i| detail(&format!("b{i}"))).collect();
        assert!(matches!(
            a.bulk_match(&eleven, None).await,
            Err(ApolloError::Rejected(_))
        ));
        assert_eq!(seen.queries.lock().unwrap().len(), 2);
    }

    /// Without a person id no `id` goes to Apollo (a contact's own id would be read as a person's).
    #[tokio::test]
    async fn bulk_match_sends_no_id_when_no_person_id_is_known() {
        let (url, seen) = serve(0).await;
        let a = ApolloHttp::with_base_url("k", url).with_retry(Duration::ZERO, 0);
        let by_linkedin = MatchDetail {
            linkedin_url: Some("https://www.linkedin.com/in/anita".into()),
            ..MatchDetail::default()
        };
        let got = a
            .bulk_match(&[detail("p1"), by_linkedin], None)
            .await
            .unwrap();
        assert_eq!(got.len(), 2);
        let body = seen.bodies.lock().unwrap()[0].clone();
        assert_eq!(body["details"][0]["id"], "p1");
        assert_eq!(
            body["details"][1],
            json!({ "linkedin_url": "https://www.linkedin.com/in/anita" })
        );
    }

    #[tokio::test]
    async fn bulk_match_maps_402_and_401() {
        let (url, _) = serve(0).await;
        let a = ApolloHttp::with_base_url("k", url).with_retry(Duration::ZERO, 0);
        assert_eq!(
            a.bulk_match(&[detail("broke")], None).await.unwrap_err(),
            ApolloError::OutOfCredits
        );
        assert_eq!(
            a.bulk_match(&[detail("locked")], None).await.unwrap_err(),
            ApolloError::KeyRefused
        );
        assert_eq!(
            ApolloError::OutOfCredits.to_string(),
            "Apollo is out of credits"
        );
        assert_eq!(ApolloError::KeyRefused.to_string(), "Check the Apollo key");
    }

    /// Review of the lead page (minor 4): Apollo's refusal can echo the request's details (names,
    /// LinkedIn addresses); only the status and Apollo's error code are kept, so none of it
    /// reaches the logs or the job's errors. A refusal for want of credits still reads as such.
    #[tokio::test]
    async fn a_refusal_keeps_the_status_and_code_never_apollos_text() {
        let (url, _) = serve(0).await;
        let a = ApolloHttp::with_base_url("k", url).with_retry(Duration::ZERO, 0);
        let err = a.bulk_match(&[detail("echo")], None).await.unwrap_err();
        assert_eq!(err, ApolloError::Rejected("422 invalid_details".into()));
        let err = a
            .bulk_match(&[detail("echo-plain")], None)
            .await
            .unwrap_err();
        assert_eq!(err, ApolloError::Rejected("400".into()));
        for e in [
            &err,
            &a.bulk_match(&[detail("echo")], None).await.unwrap_err(),
        ] {
            let shown = format!("{e} {e:?}");
            assert!(
                !shown.contains("Anita") && !shown.contains("linkedin"),
                "{shown}"
            );
        }
        assert_eq!(
            a.bulk_match(&[detail("no-credits")], None)
                .await
                .unwrap_err(),
            ApolloError::OutOfCredits
        );
    }

    /// A 5xx to a `bulk_match` may come after Apollo matched and charged: it is "no answer",
    /// never retried and never sent again by the job (review I-2). A free read is still worth
    /// trying again later.
    #[tokio::test]
    async fn a_server_error_on_bulk_match_is_no_answer_and_is_not_sent_again() {
        let (url, seen) = serve(0).await;
        let a = ApolloHttp::with_base_url("k", url).with_retry(Duration::ZERO, 3);
        let err = a
            .bulk_match(&[detail("edge")], Some("https://portal.example/n/t"))
            .await
            .unwrap_err();
        assert!(matches!(err, ApolloError::Unanswered(_)), "{err:?}");
        assert!(!err.is_transient(), "the job must not send it again");
        assert_eq!(seen.queries.lock().unwrap().len(), 1, "sent once");
        let read = a.contacts("down", 1).await.unwrap_err();
        assert!(matches!(read, ApolloError::Unavailable(_)), "{read:?}");
        assert!(read.is_transient());
    }

    #[tokio::test]
    async fn the_fake_matches_known_people_and_queues_a_webhook() {
        let f = FakeApollo::new()
            .with_person("a1", Some("anita@dev.example"), &["+91 98765 00001"])
            .with_person("a2", None, &[]);
        let got = f
            .bulk_match(
                &[detail("a1"), detail("nobody"), detail("a2")],
                Some("http://x/api/sales/apollo/numbers/t1"),
            )
            .await
            .unwrap();
        assert_eq!(
            got,
            vec![
                Some(MatchedPerson {
                    id: "person-a1".into(),
                    email: Some("anita@dev.example".into())
                }),
                None,
                Some(MatchedPerson {
                    id: "person-a2".into(),
                    email: None
                }),
            ]
        );
        let hooks = f.take_webhooks();
        assert_eq!(hooks.len(), 1);
        assert_eq!(hooks[0].0, "http://x/api/sales/apollo/numbers/t1");
        assert_eq!(hooks[0].1["people"][0]["id"], "person-a1");
        assert_eq!(
            hooks[0].1["people"][0]["phone_numbers"][0]["raw_number"],
            "+91 98765 00001"
        );
        assert_eq!(hooks[0].1["people"][1]["phone_numbers"], json!([]));
        assert!(f.take_webhooks().is_empty(), "taken once");
        // Emails only: no webhook.
        f.bulk_match(&[detail("a1")], None).await.unwrap();
        assert!(f.take_webhooks().is_empty());
        assert_eq!(f.calls(), vec!["bulk_match:3:phones", "bulk_match:1"]);
    }

    #[tokio::test]
    async fn the_fake_keeps_who_was_asked_and_how() {
        let f = FakeApollo::new().with_person("a1", None, &[]);
        f.bulk_match(&[detail("a1"), detail("a2")], Some("http://x/n/t"))
            .await
            .unwrap();
        f.bulk_match(&[detail("a3")], None).await.unwrap();
        assert_eq!(
            f.match_requests(),
            vec![
                (true, vec!["a1".to_string(), "a2".to_string()]),
                (false, vec!["a3".to_string()])
            ]
        );
        assert!(!ApolloError::Unanswered("timed out".into()).is_transient());
    }
}
