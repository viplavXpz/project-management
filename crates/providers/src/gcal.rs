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
    /// The agenda. `None` leaves it out of the request: a change (PATCH) then keeps the one
    /// Google has, the agenda sent at booking (round 3, 5.4: a move mailed the lead's current
    /// internal remarks to the client).
    pub description: Option<String>,
    pub start: DateTime<Utc>,
    pub end: DateTime<Utc>,
    /// The rep's IANA zone (how the event shows on their calendar).
    pub time_zone: String,
    pub attendees: Vec<String>,
    /// Ties a retried create to one Meet link.
    pub request_id: String,
    /// Our own id for the event (create only; lower-case hex fits Google's alphabet): a create
    /// tried again after an answer was lost gets `409` from Google, never a second event and
    /// invitation (round 2, 5.9).
    pub id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreatedEvent {
    pub id: String,
    pub meet_url: Option<String>,
}

/// The status Google answers a create whose own id already has an event.
pub const DUPLICATE_ID: u16 = 409;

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

impl CalError {
    /// Google surely did nothing: the connection never opened, or "too many requests". Any other
    /// failure to answer may come after Google made the event.
    pub fn surely_not_done(&self) -> bool {
        matches!(self, CalError::Unavailable(r) if r == "connect" || r.starts_with("status 429"))
    }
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
    /// The event as it is (its Meet link). Sends nothing.
    async fn get(&self, token: &str, id: &str) -> Result<CreatedEvent, CalError>;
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
        "start": { "dateTime": rfc3339(ev.start), "timeZone": ev.time_zone },
        "end": { "dateTime": rfc3339(ev.end), "timeZone": ev.time_zone },
        "attendees": ev.attendees.iter().map(|a| json!({ "email": a })).collect::<Vec<_>>(),
    });
    if let Some(d) = &ev.description {
        v["description"] = json!(d);
    }
    if with_meet {
        if let Some(id) = &ev.id {
            v["id"] = json!(id);
        }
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
        // A connection that never opened reached nothing; anything else may have.
        let res = req.send().await.map_err(|e| {
            CalError::Unavailable(if e.is_connect() { "connect" } else { "network" }.into())
        })?;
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

fn created_of(v: &Value) -> CreatedEvent {
    CreatedEvent {
        id: v
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        meet_url: meet_url_of(v),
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
        Ok(created_of(&v))
    }

    async fn get(&self, token: &str, id: &str) -> Result<CreatedEvent, CalError> {
        let v = self
            .call(
                self.http
                    .get(format!("{EVENTS}/{}", safe_id(id)))
                    .bearer_auth(token),
            )
            .await?;
        Ok(created_of(&v))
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
    /// The next create makes the event but its answer is lost (`lose_next_answer`).
    lose_answer: bool,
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

    /// The next create makes the event (and sends its invitations), but Google's answer never
    /// arrives: a timeout after Google did it.
    pub fn lose_next_answer(&self) {
        self.state.lock().unwrap().lose_answer = true;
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
        // Our own id, taken already (also by a cancelled event): Google's 409.
        if let Some(own) = &ev.id
            && s.events
                .iter()
                .any(|e| &e.id == own && e.calendar == calendar)
        {
            return Err(CalError::Rejected {
                status: DUPLICATE_ID,
                reason: "duplicate: The requested identifier already exists.".into(),
            });
        }
        s.next += 1;
        let id = ev.id.clone().unwrap_or_else(|| format!("ev{}", s.next));
        let meet_url = format!("https://meet.google.com/fak-{:04}-xyz", s.next);
        s.events.push(FakeEvent {
            calendar,
            id: id.clone(),
            event: ev.clone(),
            meet_url: meet_url.clone(),
            cancelled: false,
            updates_sent: 1,
        });
        if std::mem::take(&mut s.lose_answer) {
            return Err(CalError::Unavailable("network".into()));
        }
        Ok(CreatedEvent {
            id,
            meet_url: Some(meet_url),
        })
    }

    async fn get(&self, token: &str, id: &str) -> Result<CreatedEvent, CalError> {
        let s = self.state.lock().unwrap();
        let calendar = Self::account(&s, token)?;
        s.events
            .iter()
            .find(|e| e.id == id && e.calendar == calendar && !e.cancelled)
            .map(|e| CreatedEvent {
                id: e.id.clone(),
                meet_url: Some(e.meet_url.clone()),
            })
            .ok_or(CalError::NotFound)
    }

    async fn update(&self, token: &str, id: &str, ev: &NewEvent) -> Result<(), CalError> {
        let mut s = self.state.lock().unwrap();
        let calendar = Self::account(&s, token)?;
        let e = s
            .events
            .iter_mut()
            .find(|e| e.id == id && e.calendar == calendar && !e.cancelled)
            .ok_or(CalError::NotFound)?;
        // A PATCH: a field left out keeps what Google has.
        let description = ev
            .description
            .clone()
            .or_else(|| e.event.description.take());
        e.event = NewEvent {
            description,
            ..ev.clone()
        };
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
            description: Some("Call".into()),
            start,
            end: start + chrono::Duration::minutes(30),
            time_zone: "Asia/Kolkata".into(),
            attendees: vec!["anita@brightleaf.example".into(), "ravi@xperie.nz".into()],
            request_id: "req-1".into(),
            id: None,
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
        assert!(event_body(&ev(), true).get("id").is_none());
        assert_eq!(event_body(&ev(), false)["description"], "Call");
    }

    /// Round 3 (5.4): a change without an agenda leaves it out of the PATCH, so Google keeps the
    /// one sent at booking (the fake does as Google does).
    #[tokio::test]
    async fn a_change_without_an_agenda_keeps_googles() {
        let moved = NewEvent {
            description: None,
            ..ev()
        };
        assert!(event_body(&moved, false).get("description").is_none());
        let c = FakeCalendar::new();
        let t = "fake-access.asha@xperie.nz.3";
        let made = c.create(t, &ev()).await.unwrap();
        c.update(t, &made.id, &moved).await.unwrap();
        assert_eq!(c.events()[0].event.description.as_deref(), Some("Call"));
    }

    /// Round 2 (5.9): our own id goes with a create (never a change), and a create tried again
    /// after its answer was lost gets Google's 409, not a second event.
    #[tokio::test]
    async fn our_own_id_makes_a_retried_create_a_conflict() {
        let mut e = ev();
        e.id = Some("0190abcdef0123456789abcdef012345".into());
        assert_eq!(
            event_body(&e, true)["id"],
            "0190abcdef0123456789abcdef012345"
        );
        assert!(event_body(&e, false).get("id").is_none());
        let c = FakeCalendar::new();
        let t = "fake-access.asha@xperie.nz.3";
        c.lose_next_answer();
        let lost = c.create(t, &e).await.unwrap_err();
        assert!(!lost.surely_not_done());
        assert_eq!(c.events().len(), 1);
        assert_eq!(
            c.create(t, &e).await.map(|_| ()),
            Err(CalError::Rejected {
                status: DUPLICATE_ID,
                reason: "duplicate: The requested identifier already exists.".into()
            })
        );
        assert_eq!(c.events().len(), 1);
        let got = c.get(t, "0190abcdef0123456789abcdef012345").await.unwrap();
        assert_eq!(
            got.meet_url.as_deref(),
            Some(c.events()[0].meet_url.as_str())
        );
        assert!(CalError::Unavailable("connect".into()).surely_not_done());
        assert!(CalError::Unavailable("status 429: rateLimitExceeded".into()).surely_not_done());
        assert!(!CalError::Unavailable("status 503: backendError".into()).surely_not_done());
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
