//! Google Calendar for the sales CRM (lane E): events on the rep's own primary calendar, with a
//! Google Meet link and invitations sent by Google. [`HttpCalendar`] talks to Google;
//! [`FakeCalendar`] stands in for it.

use std::sync::Mutex;
use std::time::Duration;

use async_trait::async_trait;
use chrono::{DateTime, SecondsFormat, Utc};
use serde_json::{Value, json};

use crate::google_oauth::fake_token_email;

pub const EVENTS: &str = "https://www.googleapis.com/calendar/v3/calendars/primary/events";
const HTTP_TIMEOUT: Duration = Duration::from_secs(20);

/// An event to create or change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewEvent {
    pub summary: String,
    pub description: String,
    pub start: DateTime<Utc>,
    pub end: DateTime<Utc>,
    /// The rep's IANA zone (how the event shows on their calendar).
    pub time_zone: String,
    pub attendees: Vec<String>,
    /// Ties a retried create to one Meet link.
    pub request_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreatedEvent {
    pub id: String,
    pub meet_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CalError {
    #[error("calendar refused the token")]
    Unauthorized,
    #[error("event not found")]
    NotFound,
    #[error("calendar unavailable: {0}")]
    Unavailable(String),
    /// Google said no (a 4xx other than 401 and 404). `reason` is Google's own short reason and
    /// message ([`google_reason`]), for the log.
    #[error("calendar rejected the request: status {status}: {reason}")]
    Rejected { status: u16, reason: String },
}

/// Google's short reason and message from an error body, for the log: "accessNotConfigured:
/// Calendar API has not been used…". Addresses become `[address]`; at most 300 characters; empty
/// when the body is not Google's JSON error.
pub fn google_reason(body: &[u8]) -> String {
    let Ok(v) = serde_json::from_slice::<Value>(body) else {
        return String::new();
    };
    let err = v.get("error");
    let reason = err
        .and_then(|e| e.pointer("/errors/0/reason"))
        .and_then(Value::as_str)
        .or_else(|| err.and_then(|e| e.get("status")).and_then(Value::as_str))
        .unwrap_or("");
    let message = err
        .and_then(|e| e.get("message"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let text = match (reason.is_empty(), message.is_empty()) {
        (true, true) => String::new(),
        (false, true) => reason.to_string(),
        (true, false) => message.to_string(),
        (false, false) => format!("{reason}: {message}"),
    };
    let text = text
        .split_whitespace()
        .map(|w| if w.contains('@') { "[address]" } else { w })
        .collect::<Vec<_>>()
        .join(" ");
    text.chars().take(300).collect()
}

#[async_trait]
pub trait Calendar: Send + Sync {
    /// Create with a Meet link (`conferenceDataVersion=1`), inviting everyone (`sendUpdates=all`).
    async fn create(&self, token: &str, ev: &NewEvent) -> Result<CreatedEvent, CalError>;
    async fn update(&self, token: &str, id: &str, ev: &NewEvent) -> Result<(), CalError>;
    /// Cancelling an event that is already gone is Ok.
    async fn cancel(&self, token: &str, id: &str) -> Result<(), CalError>;
}

fn rfc3339(t: DateTime<Utc>) -> String {
    t.to_rfc3339_opts(SecondsFormat::Secs, true)
}

/// The JSON body of an event (create adds the conference request).
pub fn event_body(ev: &NewEvent, with_meet: bool) -> Value {
    let mut v = json!({
        "summary": ev.summary,
        "description": ev.description,
        "start": { "dateTime": rfc3339(ev.start), "timeZone": ev.time_zone },
        "end": { "dateTime": rfc3339(ev.end), "timeZone": ev.time_zone },
        "attendees": ev.attendees.iter().map(|a| json!({ "email": a })).collect::<Vec<_>>(),
    });
    if with_meet {
        v["conferenceData"] = json!({
            "createRequest": {
                "requestId": ev.request_id,
                "conferenceSolutionKey": { "type": "hangoutsMeet" }
            }
        });
    }
    v
}

/// The Meet link of a created event.
pub fn meet_url_of(v: &Value) -> Option<String> {
    v.get("hangoutLink")
        .and_then(Value::as_str)
        .or_else(|| {
            v.pointer("/conferenceData/entryPoints")?
                .as_array()?
                .iter()
                .find(|e| e.get("entryPointType").and_then(Value::as_str) == Some("video"))?
                .get("uri")?
                .as_str()
        })
        .map(str::to_string)
}

pub struct HttpCalendar {
    http: reqwest::Client,
}

impl HttpCalendar {
    pub fn new() -> Result<Self, CalError> {
        let http = reqwest::Client::builder()
            .timeout(HTTP_TIMEOUT)
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|_| CalError::Unavailable("client".into()))?;
        Ok(Self { http })
    }

    async fn call(&self, req: reqwest::RequestBuilder) -> Result<Value, CalError> {
        let res = req
            .send()
            .await
            .map_err(|_| CalError::Unavailable("network".into()))?;
        let status = res.status().as_u16();
        let body = res
            .bytes()
            .await
            .map_err(|_| CalError::Unavailable("network".into()))?;
        match status {
            200..=299 => Ok(serde_json::from_slice(&body).unwrap_or(Value::Null)),
            401 => Err(CalError::Unauthorized),
            404 | 410 => Err(CalError::NotFound),
            429 | 500.. => Err(CalError::Unavailable(format!(
                "status {status}: {}",
                google_reason(&body)
            ))),
            _ => Err(CalError::Rejected {
                status,
                reason: google_reason(&body),
            }),
        }
    }
}

fn safe_id(id: &str) -> String {
    id.chars().filter(|c| c.is_ascii_alphanumeric()).collect()
}

#[async_trait]
impl Calendar for HttpCalendar {
    async fn create(&self, token: &str, ev: &NewEvent) -> Result<CreatedEvent, CalError> {
        let v = self
            .call(
                self.http
                    .post(EVENTS)
                    .bearer_auth(token)
                    .query(&[("conferenceDataVersion", "1"), ("sendUpdates", "all")])
                    .json(&event_body(ev, true)),
            )
            .await?;
        Ok(CreatedEvent {
            id: v
                .get("id")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            meet_url: meet_url_of(&v),
        })
    }

    async fn update(&self, token: &str, id: &str, ev: &NewEvent) -> Result<(), CalError> {
        self.call(
            self.http
                .patch(format!("{EVENTS}/{}", safe_id(id)))
                .bearer_auth(token)
                .query(&[("sendUpdates", "all")])
                .json(&event_body(ev, false)),
        )
        .await?;
        Ok(())
    }

    async fn cancel(&self, token: &str, id: &str) -> Result<(), CalError> {
        match self
            .call(
                self.http
                    .delete(format!("{EVENTS}/{}", safe_id(id)))
                    .bearer_auth(token)
                    .query(&[("sendUpdates", "all")]),
            )
            .await
        {
            Ok(_) | Err(CalError::NotFound) => Ok(()),
            Err(e) => Err(e),
        }
    }
}

/// One event in the fake calendar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FakeEvent {
    /// The calendar (mailbox address) it is on.
    pub calendar: String,
    pub id: String,
    pub event: NewEvent,
    pub meet_url: String,
    pub cancelled: bool,
    /// Invitations went out (`sendUpdates=all`) on create and on every change.
    pub updates_sent: u32,
}

#[derive(Default)]
struct FakeCalState {
    events: Vec<FakeEvent>,
    next: u64,
    unauthorized: Vec<String>,
    /// The next create is refused with this status and reason (`refuse_next`).
    refuse: Option<(u16, String)>,
}

/// In-memory calendars keyed by the token's account ([`fake_token_email`]).
#[derive(Default)]
pub struct FakeCalendar {
    state: Mutex<FakeCalState>,
}

impl FakeCalendar {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn events(&self) -> Vec<FakeEvent> {
        self.state.lock().unwrap().events.clone()
    }

    /// Google refuses this account's tokens.
    pub fn revoke_access(&self, account: &str) {
        self.state
            .lock()
            .unwrap()
            .unauthorized
            .push(account.to_lowercase());
    }

    /// Google refuses the next create with `status` (403: Rejected; 429 or 5xx: Unavailable).
    pub fn refuse_next(&self, status: u16, reason: &str) {
        self.state.lock().unwrap().refuse = Some((status, reason.to_string()));
    }

    fn account(s: &FakeCalState, token: &str) -> Result<String, CalError> {
        let a = fake_token_email(token)
            .map(str::to_lowercase)
            .ok_or(CalError::Unauthorized)?;
        if s.unauthorized.contains(&a) {
            return Err(CalError::Unauthorized);
        }
        Ok(a)
    }
}

#[async_trait]
impl Calendar for FakeCalendar {
    async fn create(&self, token: &str, ev: &NewEvent) -> Result<CreatedEvent, CalError> {
        let mut s = self.state.lock().unwrap();
        let calendar = Self::account(&s, token)?;
        if let Some((status, reason)) = s.refuse.take() {
            return Err(if status == 429 || status >= 500 {
                CalError::Unavailable(format!("status {status}: {reason}"))
            } else {
                CalError::Rejected { status, reason }
            });
        }
        s.next += 1;
        let id = format!("ev{}", s.next);
        let meet_url = format!("https://meet.google.com/fak-{:04}-xyz", s.next);
        s.events.push(FakeEvent {
            calendar,
            id: id.clone(),
            event: ev.clone(),
            meet_url: meet_url.clone(),
            cancelled: false,
            updates_sent: 1,
        });
        Ok(CreatedEvent {
            id,
            meet_url: Some(meet_url),
        })
    }

    async fn update(&self, token: &str, id: &str, ev: &NewEvent) -> Result<(), CalError> {
        let mut s = self.state.lock().unwrap();
        let calendar = Self::account(&s, token)?;
        let e = s
            .events
            .iter_mut()
            .find(|e| e.id == id && e.calendar == calendar && !e.cancelled)
            .ok_or(CalError::NotFound)?;
        e.event = ev.clone();
        e.updates_sent += 1;
        Ok(())
    }

    async fn cancel(&self, token: &str, id: &str) -> Result<(), CalError> {
        let mut s = self.state.lock().unwrap();
        let calendar = Self::account(&s, token)?;
        if let Some(e) = s
            .events
            .iter_mut()
            .find(|e| e.id == id && e.calendar == calendar)
        {
            e.cancelled = true;
            e.updates_sent += 1;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn google_reason_keeps_reason_and_message_and_drops_addresses() {
        let body = br#"{"error":{"code":403,"message":"Calendar API has not been used in project 123 by ravi@xperie.nz","errors":[{"reason":"accessNotConfigured"}]}}"#;
        assert_eq!(
            google_reason(body),
            "accessNotConfigured: Calendar API has not been used in project 123 by [address]"
        );
        let long = format!(r#"{{"error":{{"message":"{}"}}}}"#, "x".repeat(1000));
        assert!(google_reason(long.as_bytes()).chars().count() <= 300);
        assert_eq!(google_reason(b"<html>nope</html>"), "");
    }

    fn ev() -> NewEvent {
        let start = Utc.with_ymd_and_hms(2026, 12, 11, 10, 0, 0).unwrap();
        NewEvent {
            summary: "Xperienz and Brightleaf".into(),
            description: "Call".into(),
            start,
            end: start + chrono::Duration::minutes(30),
            time_zone: "Asia/Kolkata".into(),
            attendees: vec!["anita@brightleaf.example".into(), "ravi@xperie.nz".into()],
            request_id: "req-1".into(),
        }
    }

    #[test]
    fn an_event_asks_for_meet_and_lists_attendees() {
        let v = event_body(&ev(), true);
        assert_eq!(v["start"]["dateTime"], "2026-12-11T10:00:00Z");
        assert_eq!(v["end"]["dateTime"], "2026-12-11T10:30:00Z");
        assert_eq!(v["start"]["timeZone"], "Asia/Kolkata");
        assert_eq!(v["attendees"][1]["email"], "ravi@xperie.nz");
        assert_eq!(
            v["conferenceData"]["createRequest"]["conferenceSolutionKey"]["type"],
            "hangoutsMeet"
        );
        assert!(event_body(&ev(), false).get("conferenceData").is_none());
    }

    #[test]
    fn the_meet_link_is_read_from_either_place() {
        assert_eq!(
            meet_url_of(&json!({"hangoutLink": "https://meet.google.com/a"})).as_deref(),
            Some("https://meet.google.com/a")
        );
        let v = json!({"conferenceData": {"entryPoints": [
            {"entryPointType": "phone", "uri": "tel:1"},
            {"entryPointType": "video", "uri": "https://meet.google.com/b"}]}});
        assert_eq!(
            meet_url_of(&v).as_deref(),
            Some("https://meet.google.com/b")
        );
    }

    #[tokio::test]
    async fn the_fake_creates_moves_and_cancels() {
        let c = FakeCalendar::new();
        let t = "fake-access.asha@xperie.nz.3";
        let made = c.create(t, &ev()).await.unwrap();
        assert!(made.meet_url.is_some());
        let mut moved = ev();
        moved.start += chrono::Duration::hours(1);
        c.update(t, &made.id, &moved).await.unwrap();
        c.cancel(t, &made.id).await.unwrap();
        let e = &c.events()[0];
        assert!(e.cancelled);
        assert_eq!(e.updates_sent, 3);
        assert_eq!(e.event.start, moved.start);
    }
}
