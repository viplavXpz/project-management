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
    /// The address of whose calendar holds the event: listed first among the guests, as organizer,
    /// already accepted (29 Dec: the rep who booked could not be seen on the guest list).
    pub organizer: Option<String>,
    /// Ties a retried create to one Meet link.
    pub request_id: String,
    /// Our own id for the event (create only; lower-case hex fits Google's alphabet): a create
    /// tried again after an answer was lost gets `409` from Google, never a second event and
    /// invitation (round 2, 5.9).
    pub id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CreatedEvent {
    pub id: String,
    pub meet_url: Option<String>,
    /// The event's time and guests as Google has them (read by [`Calendar::get`]; `None` and empty
    /// when the answer did not carry them).
    pub start: Option<DateTime<Utc>>,
    pub end: Option<DateTime<Utc>>,
    pub attendees: Vec<String>,
    /// Google holds it as cancelled (`status: cancelled`): deleted in Google Calendar itself.
    pub cancelled: bool,
}

impl NewEvent {
    /// Every guest's address as Google holds them: the organizer first.
    pub fn guest_list(&self) -> Vec<String> {
        self.organizer
            .iter()
            .chain(self.attendees.iter())
            .cloned()
            .collect()
    }
}

impl CreatedEvent {
    /// Google's event already has `ev`'s time, length and guests (the addresses in any order and
    /// case): a change to it need not tell anyone (round 4, 5.3: a repeat press of Book sent the
    /// client an "Updated invitation" for nothing). Anything unknown counts as different.
    pub fn same_booking(&self, ev: &NewEvent) -> bool {
        let norm = |list: &[String]| {
            let mut v: Vec<String> = list.iter().map(|a| a.trim().to_lowercase()).collect();
            v.sort();
            v.dedup();
            v
        };
        self.start == Some(ev.start)
            && self.end == Some(ev.end)
            && norm(&self.attendees) == norm(&ev.guest_list())
    }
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
        matches!(self, CalError::Unavailable(r)
            if r == "connect" || r.starts_with("status 429") || r.starts_with(QUOTA)
                || r.starts_with(USER_LIMIT))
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
    /// Change the event. `notify`: Google mails everyone invited (`sendUpdates=all`); else it
    /// changes quietly (`sendUpdates=none`).
    async fn update(
        &self,
        token: &str,
        id: &str,
        ev: &NewEvent,
        notify: bool,
    ) -> Result<(), CalError>;
    /// The event as it is (its Meet link, time and guests). Sends nothing.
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
        "attendees": ev
            .organizer
            .iter()
            .map(|a| json!({ "email": a, "organizer": true, "responseStatus": "accepted" }))
            .chain(ev.attendees.iter().map(|a| json!({ "email": a })))
            .collect::<Vec<_>>(),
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
            _ => Err(error_for(status, &body)),
        }
    }
}

/// How [`CalError::Unavailable`] starts for the project's daily limit.
const QUOTA: &str = "quota";
/// How [`CalError::Unavailable`] starts for one account's own usage limits (round 6, 3.4).
const USER_LIMIT: &str = "user limit";

/// The error for one of Google's non-2xx answers. A `403` whose reason is a rate limit
/// (`rateLimitExceeded`, `userRateLimitExceeded`: [`crate::gmail::rate_limited`]) is "too many
/// requests", as a `429` is: Google did nothing, so try again in a few minutes (round 4, 5.5: it
/// read as "the Calendar API is off"). The project's daily limit (`dailyLimitExceeded`) is its
/// own: nothing was made, and a few minutes will not help (round 5, 3.8). So is one account's
/// usage limits (`quotaExceeded`, Google's "Calendar usage limits exceeded": often too many
/// invitations to outside guests), which lift by themselves and hold up no other rep (round 6,
/// 3.4).
pub fn error_for(status: u16, body: &[u8]) -> CalError {
    match status {
        401 => CalError::Unauthorized,
        404 | 410 => CalError::NotFound,
        403 | 429 if crate::gmail::quota_reached(body) => {
            CalError::Unavailable(format!("{QUOTA}: {}", google_reason(body)))
        }
        403 | 429 if crate::gmail::user_limit_reached(body) => {
            CalError::Unavailable(format!("{USER_LIMIT}: {}", google_reason(body)))
        }
        403 if crate::gmail::rate_limited(body) => {
            CalError::Unavailable(format!("status 429: {}", google_reason(body)))
        }
        429 | 500.. => CalError::Unavailable(format!("status {status}: {}", google_reason(body))),
        _ => CalError::Rejected {
            status,
            reason: google_reason(body),
        },
    }
}

impl CalError {
    /// Google said "too many requests" (a 429, or a 403 for a rate limit): nothing was made.
    pub fn rate_limited(&self) -> bool {
        matches!(self, CalError::Unavailable(r) if r.starts_with("status 429"))
    }

    /// Google said the project's daily or usage limit is reached: nothing was made, and trying
    /// again in a few minutes will not help (round 5, 3.8).
    pub fn quota_reached(&self) -> bool {
        matches!(self, CalError::Unavailable(r) if r.starts_with(QUOTA))
    }

    /// Google said this account's own Calendar usage limits are reached: nothing was made; they
    /// lift by themselves within a day, and other accounts can still book (round 6, 3.4).
    pub fn user_limit_reached(&self) -> bool {
        matches!(self, CalError::Unavailable(r) if r.starts_with(USER_LIMIT))
    }
}

fn created_of(v: &Value) -> CreatedEvent {
    let when = |key: &str| {
        v.pointer(&format!("/{key}/dateTime"))
            .and_then(Value::as_str)
            .and_then(|t| DateTime::parse_from_rfc3339(t).ok())
            .map(|t| t.with_timezone(&Utc))
    };
    CreatedEvent {
        id: v
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        meet_url: meet_url_of(v),
        start: when("start"),
        end: when("end"),
        attendees: v
            .get("attendees")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|a| a.get("email").and_then(Value::as_str))
            .map(str::to_string)
            .collect(),
        cancelled: v.get("status").and_then(Value::as_str) == Some("cancelled"),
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

    async fn update(
        &self,
        token: &str,
        id: &str,
        ev: &NewEvent,
        notify: bool,
    ) -> Result<(), CalError> {
        let send = if notify { "all" } else { "none" };
        self.call(
            self.http
                .patch(format!("{EVENTS}/{}", safe_id(id)))
                .bearer_auth(token)
                .query(&[("sendUpdates", send)])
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
    /// Invitations went out (`sendUpdates=all`): on create, on a cancel and on every change that
    /// told the guests.
    pub updates_sent: u32,
    /// Changes made without telling anyone (`sendUpdates=none`).
    pub quiet_changes: u32,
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
    /// Each create takes the first gate and waits for it before anything else (`hold_creates`).
    gates: std::collections::VecDeque<std::sync::Arc<tokio::sync::Notify>>,
    /// Creates waiting at their gate, or past it.
    held: u32,
    /// Every read ([`Calendar::get`]) fails as an outage (`fail_reads`).
    fail_reads: bool,
    /// How many reads were made.
    reads: u32,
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

    /// Google refuses the next create with `status` and this error reason, as Google answers it
    /// ([`error_for`]: 403 is Rejected, or Unavailable for a rate limit; 429 or 5xx Unavailable).
    pub fn refuse_next(&self, status: u16, reason: &str) {
        self.state.lock().unwrap().refuse = Some((status, reason.to_string()));
    }

    /// The next creates wait, one gate each in order, until the test opens it (`notify_one`):
    /// two presses held mid-call, so a test sets which answers first.
    pub fn hold_creates(&self, gates: Vec<std::sync::Arc<tokio::sync::Notify>>) {
        self.state.lock().unwrap().gates = gates.into();
    }

    /// How many creates have reached their gate.
    pub fn held_creates(&self) -> u32 {
        self.state.lock().unwrap().held
    }

    /// The next create makes the event (and sends its invitations), but Google's answer never
    /// arrives: a timeout after Google did it.
    pub fn lose_next_answer(&self) {
        self.state.lock().unwrap().lose_answer = true;
    }

    /// The event was changed in Google Calendar itself (not by the portal): a new time and
    /// length, nobody counted as told.
    pub fn change_in_google(&self, id: &str, start: DateTime<Utc>, end: DateTime<Utc>) {
        let mut s = self.state.lock().unwrap();
        if let Some(e) = s.events.iter_mut().find(|e| e.id == id) {
            e.event.start = start;
            e.event.end = end;
        }
    }

    /// The event was deleted in Google Calendar itself: a read then finds nothing.
    pub fn cancel_in_google(&self, id: &str) {
        let mut s = self.state.lock().unwrap();
        if let Some(e) = s.events.iter_mut().find(|e| e.id == id) {
            e.cancelled = true;
        }
    }

    /// Every read fails as an outage (`true`), or works again (`false`).
    pub fn fail_reads(&self, on: bool) {
        self.state.lock().unwrap().fail_reads = on;
    }

    /// How many reads ([`Calendar::get`]) were made.
    pub fn reads(&self) -> u32 {
        self.state.lock().unwrap().reads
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
        let gate = {
            let mut s = self.state.lock().unwrap();
            let g = s.gates.pop_front();
            if g.is_some() {
                s.held += 1;
            }
            g
        };
        if let Some(g) = gate {
            g.notified().await;
        }
        let mut s = self.state.lock().unwrap();
        let calendar = Self::account(&s, token)?;
        if let Some((status, reason)) = s.refuse.take() {
            let body = json!({ "error": { "code": status, "errors": [{ "reason": reason }] } });
            return Err(error_for(status, body.to_string().as_bytes()));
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
            quiet_changes: 0,
        });
        if std::mem::take(&mut s.lose_answer) {
            return Err(CalError::Unavailable("network".into()));
        }
        Ok(CreatedEvent {
            id,
            meet_url: Some(meet_url),
            start: Some(ev.start),
            end: Some(ev.end),
            attendees: ev.guest_list(),
            cancelled: false,
        })
    }

    async fn get(&self, token: &str, id: &str) -> Result<CreatedEvent, CalError> {
        let mut s = self.state.lock().unwrap();
        s.reads += 1;
        let calendar = Self::account(&s, token)?;
        if s.fail_reads {
            return Err(CalError::Unavailable("status 503: backendError".into()));
        }
        s.events
            .iter()
            .find(|e| e.id == id && e.calendar == calendar && !e.cancelled)
            .map(|e| CreatedEvent {
                id: e.id.clone(),
                meet_url: Some(e.meet_url.clone()),
                start: Some(e.event.start),
                end: Some(e.event.end),
                attendees: e.event.guest_list(),
                cancelled: false,
            })
            .ok_or(CalError::NotFound)
    }

    async fn update(
        &self,
        token: &str,
        id: &str,
        ev: &NewEvent,
        notify: bool,
    ) -> Result<(), CalError> {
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
        if notify {
            e.updates_sent += 1;
        } else {
            e.quiet_changes += 1;
        }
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
            organizer: None,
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
        c.update(t, &made.id, &moved, true).await.unwrap();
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

    /// Round 4 (5.5): a 403 for a rate limit is "too many requests" (Google made nothing, try
    /// again in a few minutes), never "the Calendar API is off"; any other 403 still says no.
    #[test]
    fn a_rate_limited_403_is_too_many_requests() {
        let limited = br#"{"error":{"code":403,"message":"Rate Limit Exceeded","errors":[{"reason":"rateLimitExceeded"}]}}"#;
        let e = error_for(403, limited);
        assert_eq!(
            e,
            CalError::Unavailable("status 429: rateLimitExceeded: Rate Limit Exceeded".into())
        );
        assert!(e.surely_not_done() && e.rate_limited());
        let user = br#"{"error":{"errors":[{"reason":"userRateLimitExceeded"}]}}"#;
        assert!(error_for(403, user).rate_limited());
        let off = br#"{"error":{"code":403,"errors":[{"reason":"accessNotConfigured"}]}}"#;
        assert_eq!(
            error_for(403, off),
            CalError::Rejected {
                status: 403,
                reason: "accessNotConfigured".into()
            }
        );
        assert!(error_for(429, b"").rate_limited());
        assert!(!error_for(503, b"").rate_limited());
        assert!(!e.quota_reached() && !error_for(403, user).quota_reached());
        assert_eq!(error_for(401, b""), CalError::Unauthorized);
        assert_eq!(error_for(410, b""), CalError::NotFound);
    }

    /// Round 4 (5.3): the event as Google has it, read back, tells whether a change would be news
    /// to the guests; the fake's quiet change sends nothing.
    #[tokio::test]
    async fn an_event_read_back_knows_whether_a_change_is_news() {
        let v = json!({
            "id": "abc",
            "hangoutLink": "https://meet.google.com/a",
            "start": { "dateTime": "2026-12-11T15:30:00+05:30", "timeZone": "Asia/Kolkata" },
            "end": { "dateTime": "2026-12-11T16:00:00+05:30" },
            "attendees": [{ "email": "Ravi@xperie.nz" }, { "email": "anita@brightleaf.example" }]
        });
        let got = created_of(&v);
        assert!(got.same_booking(&ev()), "{got:?}");
        let mut later = ev();
        later.start += chrono::Duration::hours(1);
        later.end += chrono::Duration::hours(1);
        assert!(!got.same_booking(&later));
        let mut longer = ev();
        longer.end += chrono::Duration::minutes(15);
        assert!(!got.same_booking(&longer));
        let mut more = ev();
        more.attendees.push("rina@xperie.nz".into());
        assert!(!got.same_booking(&more));
        assert!(!created_of(&json!({ "id": "abc" })).same_booking(&ev()));
        // An event deleted in Google Calendar is read back as cancelled.
        assert!(!got.cancelled);
        assert!(created_of(&json!({ "id": "abc", "status": "cancelled" })).cancelled);
        let c = FakeCalendar::new();
        let t = "fake-access.asha@xperie.nz.3";
        let made = c.create(t, &ev()).await.unwrap();
        assert!(c.get(t, &made.id).await.unwrap().same_booking(&ev()));
        c.update(t, &made.id, &ev(), false).await.unwrap();
        assert_eq!(
            (c.events()[0].updates_sent, c.events()[0].quiet_changes),
            (1, 1)
        );
        c.refuse_next(403, "rateLimitExceeded");
        assert!(c.create(t, &ev()).await.unwrap_err().rate_limited());
    }

    /// Round 5 (3.8): the project's daily or usage limit is not "busy": its own error, which
    /// Google made nothing for, and not a rate limit to try again in a few minutes.
    #[test]
    fn a_daily_limit_is_not_busy() {
        // Round 6 (3.4): the project's daily limit and one account's usage limits are apart.
        for (reason, project) in [("dailyLimitExceeded", true), ("quotaExceeded", false)] {
            for status in [403, 429] {
                let body = format!(
                    r#"{{"error":{{"code":{status},"errors":[{{"reason":"{reason}"}}]}}}}"#
                );
                let e = error_for(status, body.as_bytes());
                assert_eq!(e.quota_reached(), project, "{status} {reason}: {e:?}");
                assert_eq!(e.user_limit_reached(), !project, "{status} {reason}: {e:?}");
                assert!(!e.rate_limited(), "{status} {reason}");
                assert!(e.surely_not_done());
            }
        }
        let c = FakeCalendar::new();
        c.refuse_next(403, "dailyLimitExceeded");
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let e = rt
            .block_on(c.create("fake-access.asha@xperie.nz.3", &ev()))
            .unwrap_err();
        assert!(e.quota_reached());
        assert!(c.events().is_empty());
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
        c.update(t, &made.id, &moved, true).await.unwrap();
        c.cancel(t, &made.id).await.unwrap();
        let e = &c.events()[0];
        assert!(e.cancelled);
        assert_eq!(e.updates_sent, 3);
        assert_eq!(e.event.start, moved.start);
    }

    /// A change made in Google Calendar itself is what a read finds; a deletion there is gone;
    /// an outage fails every read.
    #[tokio::test]
    async fn the_fake_reads_back_changes_made_in_google() {
        let c = FakeCalendar::new();
        let t = "fake-access.asha@xperie.nz.3";
        let made = c.create(t, &ev()).await.unwrap();
        let later = ev().start + chrono::Duration::hours(12);
        c.change_in_google(&made.id, later, later + chrono::Duration::minutes(60));
        let got = c.get(t, &made.id).await.unwrap();
        assert_eq!(got.start, Some(later));
        assert_eq!(got.end, Some(later + chrono::Duration::minutes(60)));
        assert_eq!(c.events()[0].updates_sent, 1);
        c.fail_reads(true);
        assert!(matches!(
            c.get(t, &made.id).await,
            Err(CalError::Unavailable(_))
        ));
        c.fail_reads(false);
        c.cancel_in_google(&made.id);
        assert_eq!(c.get(t, &made.id).await, Err(CalError::NotFound));
        assert_eq!(c.reads(), 3);
    }
}
