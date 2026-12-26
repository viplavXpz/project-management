//! Calling provider adapter (sales CRM lane C, design §8.1 and §8.7): one [`CallProvider`]
//! trait, Exotel's IP-PSTN WebRTC behind it ([`ExotelCalls`]) and a scripted stand-in for tests
//! ([`FakeCalls`]). Ported from the old CRM (`icore.ts`, `voice-api.ts`, `sip.ts`, `checks.ts`,
//! `recording-copy.ts`).
//!
//! Exotel has two API families:
//! - the WebRTC integration API (`integrationscore`, an app token in `Authorization` exactly as
//!   returned): start a call, read and create the rep's user, switch their devices;
//! - the Voice API v1 (`api.in.exotel.com`, HTTP Basic with the API key and token): the call's
//!   own record (the authoritative answer on what happened) and its recording.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use base64::Engine as _;
use serde_json::{Value, json};

/// What `app.sales_calls.provider` holds for calls through this adapter.
pub const EXOTEL: &str = "exotel";

/// A recording larger than this is refused (about 1 MB per connected call is normal).
pub const RECORDING_MAX_BYTES: usize = 50 * 1024 * 1024;

/// Ask the provider to start a call: it rings the rep's browser, then the customer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartCall {
    /// The rep's user at the provider (their email).
    pub rep_user: String,
    pub to_e164: String,
    /// Our call id (kept in the request log; Exotel's start request has no field for it).
    pub our_call_id: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Started {
    /// The provider's call id, when its answer carried one.
    pub provider_call_id: Option<String>,
    pub raw: Value,
}

/// The provider's own record of a call. `status` is empty when it has no record (yet).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CallDetails {
    pub status: String,
    pub duration_s: Option<i32>,
    pub talk_s: Option<i32>,
    pub leg1_status: Option<String>,
    pub leg2_status: Option<String>,
    pub start: Option<String>,
    pub end: Option<String>,
    pub recording_url: Option<String>,
    pub from: Option<String>,
    pub to: Option<String>,
    pub direction: Option<String>,
    pub raw: Value,
}

#[derive(Clone, PartialEq, Eq)]
pub struct RecordingBytes {
    pub content_type: String,
    pub bytes: Vec<u8>,
}

impl std::fmt::Debug for RecordingBytes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RecordingBytes")
            .field("content_type", &self.content_type)
            .field("bytes", &self.bytes.len())
            .finish()
    }
}

/// What the browser SDK needs to register the rep's softphone. Read from the provider per
/// request and never stored or logged (old decision D-010): `Debug` leaves the secret out.
#[derive(Clone, PartialEq, Eq, serde::Serialize)]
pub struct SoftphoneLogin {
    pub user_name: String,
    pub auth_user: String,
    pub sip_domain: String,
    /// WebSocket host and port, e.g. `voip.in1.exotel.com:443`.
    pub wss_host: String,
    pub display_name: String,
    pub secret: String,
    pub port: String,
    pub security: String,
    /// `sip:<user>`, the device incoming calls are sent to.
    pub sip_id: String,
}

impl std::fmt::Debug for SoftphoneLogin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SoftphoneLogin")
            .field("user_name", &self.user_name)
            .field("sip_domain", &self.sip_domain)
            .field("wss_host", &self.wss_host)
            .field("secret", &"<redacted>")
            .finish()
    }
}

/// A rep set up at the provider (browser device on, phone device off: old decision D-013).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProvisionedUser {
    pub provider_user: String,
    pub sip_id: Option<String>,
    /// Only the browser rings; `None` when the provider's answer did not say.
    pub browser_only: Option<bool>,
    /// A plain note for the admin (the set-up worked, but something is off).
    pub warning: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CallError {
    #[error("calling is not configured")]
    NotConfigured,
    /// The provider said no; the text is shown to the rep in plain words.
    #[error("{0}")]
    Refused(String),
    /// Worth trying again (network trouble, a 5xx, a timeout).
    #[error("{0}")]
    Transient(String),
    /// The provider's mapping for this user id points at a user deleted from the account. It
    /// cannot be deleted or relinked through the API: set the rep up under another address.
    #[error(
        "This rep's Exotel user was deleted at Exotel, and a second address is tied to a deleted \
         user too. Ask Exotel support to delete or relink it."
    )]
    StaleUser,
}

#[async_trait]
pub trait CallProvider: Send + Sync {
    /// The provider's name in `app.sales_calls.provider`.
    fn name(&self) -> &'static str {
        EXOTEL
    }
    async fn start_call(&self, req: &StartCall) -> Result<Started, CallError>;
    async fn call_details(&self, provider_call_id: &str) -> Result<CallDetails, CallError>;
    /// Streamed, capped at [`RECORDING_MAX_BYTES`]; refused unless it is audio.
    async fn fetch_recording(&self, url: &str) -> Result<RecordingBytes, CallError>;
    async fn softphone_login(&self, rep_user: &str) -> Result<SoftphoneLogin, CallError>;
    async fn provision_user(&self, email: &str, name: &str) -> Result<ProvisionedUser, CallError>;
}

/// Exotel account details (read from the environment by the API, never logged).
#[derive(Clone, Default, PartialEq, Eq)]
pub struct ExotelConfig {
    pub account_sid: String,
    pub customer_id: String,
    pub customer_secret: String,
    pub api_key: String,
    pub api_token: String,
    pub app_id: String,
    pub app_secret: String,
    pub virtual_number: String,
    /// WebRTC integration API, default `https://integrationscore.mum1.exotel.com`.
    pub base_url: String,
    /// Softphone WebSocket host, default `voip.in1.exotel.com:443`.
    pub wss_host: String,
    /// Voice API v1, default `https://api.in.exotel.com`.
    pub voice_base_url: String,
    /// The account's users (v2), default `https://ccm-api.in.exotel.com`.
    pub ccm_base_url: String,
}

impl std::fmt::Debug for ExotelConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ExotelConfig")
            .field("account_sid", &self.account_sid)
            .field("base_url", &self.base_url)
            .finish_non_exhaustive()
    }
}

pub const DEFAULT_BASE_URL: &str = "https://integrationscore.mum1.exotel.com";
pub const DEFAULT_WSS_HOST: &str = "voip.in1.exotel.com:443";
pub const DEFAULT_VOICE_BASE_URL: &str = "https://api.in.exotel.com";
pub const DEFAULT_CCM_BASE_URL: &str = "https://ccm-api.in.exotel.com";
/// Exotel's largest page of users, and how many pages are read before giving up.
const USERS_PAGE: usize = 50;
const USERS_PAGES: usize = 200;

/// Turns the SIP secret Exotel returns into the one the SDK needs (Exotel's own SDK decrypts it
/// with a key published in its package; the API supplies the function).
pub type SecretDecoder = Arc<dyn Fn(&str) -> Result<String, String> + Send + Sync>;

/// Exotel behind [`CallProvider`].
pub struct ExotelCalls {
    cfg: ExotelConfig,
    http: reqwest::Client,
    decode_secret: SecretDecoder,
    /// Every request but the start; Exotel is slow to place a call, so the start waits longer.
    pub timeout: Duration,
    pub start_timeout: Duration,
    pub recording_timeout: Duration,
    pub max_recording_bytes: usize,
}

/// An answer from Exotel that was not a success.
struct Failed {
    status: u16,
    body: Value,
}

enum HttpError {
    /// No answer (network, timeout).
    Network(String),
    Status(Failed),
}

/// Percent-encode one path segment or query value (RFC 3986 unreserved characters kept).
fn enc(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 3);
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn trim_url(s: &str, default: &str) -> String {
    let s = s.trim();
    if s.is_empty() { default } else { s }
        .trim_end_matches('/')
        .to_string()
}

/// Seconds as Exotel writes them (a number or a numeric string).
fn seconds(v: Option<&Value>) -> Option<i32> {
    let n = match v? {
        Value::Number(n) => n.as_f64()?,
        Value::String(s) if !s.trim().is_empty() => s.trim().parse::<f64>().ok()?,
        _ => return None,
    };
    (n.is_finite() && n >= 0.0).then(|| n.round() as i32)
}

fn text(v: Option<&Value>) -> Option<String> {
    match v? {
        Value::String(s) if !s.is_empty() => Some(s.clone()),
        _ => None,
    }
}

/// Plain words for the rep when Exotel refuses to start a call (codes seen live, guide §22).
fn start_refusal(status: u16) -> Option<&'static str> {
    Some(match status {
        402 => "Calling is unavailable: the Exotel plan or balance ran out.",
        403 => "Exotel refused the call: the account is not fully activated.",
        404 => "Your phone is not set up at Exotel. Ask an admin to set it up.",
        401 => "Exotel did not accept the calling details. Ask an admin to check them.",
        429 => "Too many calls right now. Try again in a moment.",
        400..=499 => "Exotel could not start the call.",
        _ => return None,
    })
}

/// Exotel's own reason in an error answer (its `Error` or message field), for the server log.
/// Only those fields are read, so no token or password can end up in the log.
fn exotel_reason(body: &Value) -> String {
    let found = ["Error", "error", "Message", "message", "Reason", "reason"]
        .iter()
        .find_map(|k| body.get(*k).filter(|v| !v.is_null()));
    let raw = match found {
        Some(Value::String(s)) => s.clone(),
        Some(v) => v.to_string(),
        None => "no reason given".to_string(),
    };
    raw.chars().take(300).collect()
}

/// The name Exotel gets for a rep. Exotel refuses a last name of one letter ("Eisha s" gives
/// 400 "last_name too short", 22 Dec), and a name with no last name. So words shorter than two
/// letters are dropped, and a lone first name is said twice ("Eisha Eisha"), as set up by hand.
/// With no such word, the email's first such part stands in, else "Rep".
fn exotel_name(name: &str, email: &str) -> String {
    let words: Vec<&str> = name
        .split_whitespace()
        .filter(|w| w.chars().filter(|c| c.is_alphanumeric()).count() >= 2)
        .collect();
    let first = words.first().copied().unwrap_or_else(|| {
        let local = email.split('@').next().unwrap_or_default();
        local
            .split(['+', '.'])
            .find(|s| s.chars().filter(|c| c.is_alphanumeric()).count() >= 2)
            .unwrap_or("Rep")
    });
    if words.len() >= 2 {
        words.join(" ")
    } else {
        format!("{first} {first}")
    }
}

/// Plain words for the admin when Exotel refuses to set a rep up (guide §4.1).
fn provision_refusal(status: u16, body: &Value) -> Option<String> {
    Some(match status {
        403 => "Exotel refused: the account is a trial or browser calling is not switched on \
                yet. Ask Exotel to switch it on."
            .into(),
        401 => "Exotel did not accept the app details. Check the calling set-up.".into(),
        404 => "Exotel does not know this app or user.".into(),
        400 if body.to_string().to_ascii_lowercase().contains("last_name") => {
            "Exotel needs a first and a last name for this rep.".into()
        }
        400..=499 => format!("Exotel refused to set up this rep ({status})."),
        _ => return None,
    })
}

impl ExotelCalls {
    pub fn new(cfg: ExotelConfig, decode_secret: SecretDecoder) -> Self {
        let cfg = ExotelConfig {
            base_url: trim_url(&cfg.base_url, DEFAULT_BASE_URL),
            voice_base_url: trim_url(&cfg.voice_base_url, DEFAULT_VOICE_BASE_URL),
            wss_host: trim_url(&cfg.wss_host, DEFAULT_WSS_HOST),
            ccm_base_url: trim_url(&cfg.ccm_base_url, DEFAULT_CCM_BASE_URL),
            ..cfg
        };
        ExotelCalls {
            cfg,
            http: reqwest::Client::new(),
            decode_secret,
            timeout: Duration::from_secs(4),
            start_timeout: Duration::from_secs(15),
            recording_timeout: Duration::from_secs(20),
            max_recording_bytes: RECORDING_MAX_BYTES,
        }
    }

    fn basic(&self) -> String {
        let pair = format!("{}:{}", self.cfg.api_key, self.cfg.api_token);
        format!(
            "Basic {}",
            base64::engine::general_purpose::STANDARD.encode(pair)
        )
    }

    /// One request to the integration API. The token goes in `Authorization` exactly as
    /// returned; a `401` is tried once more with `Bearer` (kept from the old CRM as a fallback).
    async fn icore(
        &self,
        method: reqwest::Method,
        path: &str,
        token: Option<&str>,
        body: Option<&Value>,
        timeout: Duration,
    ) -> Result<Value, HttpError> {
        let mut bearer = false;
        loop {
            let mut req = self
                .http
                .request(method.clone(), format!("{}{path}", self.cfg.base_url))
                .timeout(timeout)
                .header("Content-Type", "application/json");
            if let Some(t) = token {
                req = req.header(
                    "Authorization",
                    if bearer {
                        format!("Bearer {t}")
                    } else {
                        t.to_string()
                    },
                );
            }
            if let Some(b) = body {
                req = req.body(b.to_string());
            }
            let res = req
                .send()
                .await
                .map_err(|e| HttpError::Network(e.without_url().to_string()))?;
            let status = res.status().as_u16();
            if status == 401 && token.is_some() && !bearer {
                bearer = true;
                continue;
            }
            let body: Value = res.json().await.unwrap_or(Value::Null);
            if (200..300).contains(&status) {
                return Ok(body);
            }
            tracing::warn!(
                status,
                method = %method,
                path = %path.split('?').next().unwrap_or(path),
                reason = %exotel_reason(&body),
                "exotel answered with an error"
            );
            return Err(HttpError::Status(Failed { status, body }));
        }
    }

    async fn app_token(&self) -> Result<String, CallError> {
        let body = json!({ "Id": self.cfg.app_id, "Secret": self.cfg.app_secret, "Entity": "app" });
        match self
            .icore(
                reqwest::Method::POST,
                "/v2/integrations/token",
                None,
                Some(&body),
                self.timeout,
            )
            .await
        {
            Ok(v) => text(v.get("Data"))
                .ok_or_else(|| CallError::Transient("Exotel's token answer had no token".into())),
            Err(HttpError::Network(e)) => Err(CallError::Transient(e)),
            Err(HttpError::Status(f)) if f.status >= 500 || f.status == 429 => Err(
                CallError::Transient(format!("Exotel answered {}", f.status)),
            ),
            Err(HttpError::Status(_)) => Err(CallError::Refused(
                "Exotel did not accept the calling details. Ask an admin to check them.".into(),
            )),
        }
    }

    async fn user_mapping(&self, token: &str, user: &str) -> Result<Value, HttpError> {
        let v = self
            .icore(
                reqwest::Method::GET,
                &format!("/v2/integrations/usermapping?user_id={}", enc(user)),
                Some(token),
                None,
                self.timeout,
            )
            .await?;
        Ok(v.get("Data").cloned().unwrap_or(Value::Null))
    }

    /// Whether `id` is a user of the Exotel account. `None` when that cannot be told (the list
    /// is refused or reads as empty): a mapping is only called stale on a list that was read.
    async fn account_has_user(&self, id: &str) -> Result<Option<bool>, CallError> {
        let mut offset = 0;
        for _ in 0..USERS_PAGES {
            let res = self
                .http
                .get(format!(
                    "{}/v2/accounts/{}/users?fields=devices&limit={USERS_PAGE}&offset={offset}",
                    self.cfg.ccm_base_url,
                    enc(&self.cfg.account_sid)
                ))
                .timeout(self.timeout)
                .header("Authorization", self.basic())
                .send()
                .await
                .map_err(|e| CallError::Transient(e.without_url().to_string()))?;
            let status = res.status().as_u16();
            if status >= 500 || status == 429 {
                return Err(CallError::Transient(format!("Exotel answered {status}")));
            }
            if !(200..300).contains(&status) {
                tracing::warn!(status, "exotel would not list the account's users");
                return Ok(None);
            }
            // "Not in the list" is believed only of a list read to the total Exotel states: a
            // wrong "no" makes a second user, which can never be deleted.
            let body: Value = res.json().await.unwrap_or(Value::Null);
            let page = body.get("response").and_then(Value::as_array);
            let total = body
                .get("metadata")
                .and_then(|m| m.get("total"))
                .and_then(Value::as_u64);
            let (Some(page), Some(total)) = (page, total) else {
                return Ok(None);
            };
            if page
                .iter()
                .any(|u| text(u.get("data").and_then(|d| d.get("id"))).as_deref() == Some(id))
            {
                return Ok(Some(true));
            }
            let readable = page
                .iter()
                .all(|u| text(u.get("data").and_then(|d| d.get("id"))).is_some());
            if page.is_empty() || !readable {
                return Ok(None);
            }
            offset += page.len();
            if offset as u64 >= total {
                return Ok(Some(false));
            }
        }
        Ok(None)
    }

    fn transient(e: HttpError) -> CallError {
        match e {
            HttpError::Network(e) => CallError::Transient(e),
            HttpError::Status(f) => CallError::Transient(format!("Exotel answered {}", f.status)),
        }
    }
}

#[async_trait]
impl CallProvider for ExotelCalls {
    async fn start_call(&self, req: &StartCall) -> Result<Started, CallError> {
        let token = self.app_token().await?;
        let body = json!({
            "customer_id": self.cfg.customer_id,
            "app_id": self.cfg.app_id,
            "to": req.to_e164,
            "user_id": req.rep_user,
        });
        match self
            .icore(
                reqwest::Method::POST,
                "/v2/integrations/call/outbound_call",
                Some(&token),
                Some(&body),
                self.start_timeout,
            )
            .await
        {
            Ok(raw) => Ok(Started {
                provider_call_id: find_call_sid(&raw),
                raw,
            }),
            Err(HttpError::Network(e)) => Err(CallError::Transient(e)),
            Err(HttpError::Status(f)) => match start_refusal(f.status) {
                Some(m) => Err(CallError::Refused(m.into())),
                None => Err(CallError::Transient(format!(
                    "Exotel answered {}",
                    f.status
                ))),
            },
        }
    }

    async fn call_details(&self, provider_call_id: &str) -> Result<CallDetails, CallError> {
        let url = format!(
            "{}/v1/Accounts/{}/Calls/{}.json?details=true",
            self.cfg.voice_base_url,
            enc(&self.cfg.account_sid),
            enc(provider_call_id)
        );
        let res = self
            .http
            .get(url)
            .timeout(self.timeout)
            .header("Authorization", self.basic())
            .send()
            .await
            .map_err(|e| CallError::Transient(e.without_url().to_string()))?;
        let status = res.status().as_u16();
        // Exotel answers 404 "No matching results" for a call it has no record of (yet).
        if status == 404 {
            return Ok(CallDetails::default());
        }
        let body: Value = res.json().await.unwrap_or(Value::Null);
        if !(200..300).contains(&status) {
            return Err(if (400..500).contains(&status) && status != 429 {
                CallError::Refused(format!("Exotel's call record answered {status}"))
            } else {
                CallError::Transient(format!("Exotel's call record answered {status}"))
            });
        }
        let call = body.get("Call").cloned().unwrap_or(Value::Null);
        let details = call.get("Details");
        Ok(CallDetails {
            status: text(call.get("Status")).unwrap_or_default(),
            duration_s: seconds(call.get("Duration")),
            talk_s: seconds(
                details
                    .and_then(|d| d.get("ConversationDuration"))
                    .or_else(|| call.get("ConversationDuration")),
            ),
            leg1_status: text(details.and_then(|d| d.get("Leg1Status"))),
            leg2_status: text(details.and_then(|d| d.get("Leg2Status"))),
            start: text(call.get("StartTime")),
            end: text(call.get("EndTime")),
            recording_url: text(call.get("RecordingUrl")),
            from: text(call.get("From")),
            to: text(call.get("To")),
            direction: text(call.get("Direction")),
            raw: call,
        })
    }

    async fn fetch_recording(&self, url: &str) -> Result<RecordingBytes, CallError> {
        let mut res = self
            .http
            .get(url)
            .timeout(self.recording_timeout)
            .header("Authorization", self.basic())
            .send()
            .await
            .map_err(|e| CallError::Transient(e.without_url().to_string()))?;
        let status = res.status().as_u16();
        if !(200..300).contains(&status) {
            return Err(CallError::Transient(format!(
                "the recording download answered {status}"
            )));
        }
        let content_type = res
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_string();
        if !content_type.to_ascii_lowercase().starts_with("audio/") {
            return Err(CallError::Refused("The recording was not audio.".into()));
        }
        let too_large = || CallError::Refused("The recording is too large.".into());
        if res
            .content_length()
            .is_some_and(|n| n > self.max_recording_bytes as u64)
        {
            return Err(too_large());
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = res
            .chunk()
            .await
            .map_err(|e| CallError::Transient(e.without_url().to_string()))?
        {
            if bytes.len() + chunk.len() > self.max_recording_bytes {
                return Err(too_large());
            }
            bytes.extend_from_slice(&chunk);
        }
        if bytes.is_empty() {
            return Err(CallError::Transient("the recording was empty".into()));
        }
        Ok(RecordingBytes {
            content_type,
            bytes,
        })
    }

    async fn softphone_login(&self, rep_user: &str) -> Result<SoftphoneLogin, CallError> {
        let token = self.app_token().await?;
        let data = match self.user_mapping(&token, rep_user).await {
            Ok(d) => d,
            Err(HttpError::Status(f)) if f.status == 404 => {
                return Err(CallError::Refused(
                    "This rep is not set up at Exotel yet.".into(),
                ));
            }
            Err(e) => return Err(Self::transient(e)),
        };
        let sip_id = text(data.get("SipId")).unwrap_or_default();
        // Exotel's SDK reads the SIP user as the part after "sip:".
        let user = sip_id.split(':').nth(1).unwrap_or("").to_string();
        if user.is_empty() {
            return Err(CallError::Refused(
                "This rep is not set up at Exotel yet.".into(),
            ));
        }
        let raw_secret = text(data.get("SipSecret")).unwrap_or_default();
        let secret = (self.decode_secret)(&raw_secret).map_err(|_| {
            CallError::Refused("Exotel sent a phone login that could not be read.".into())
        })?;
        Ok(SoftphoneLogin {
            user_name: user.clone(),
            auth_user: user,
            sip_domain: format!("{}.voip.exotel.com", self.cfg.account_sid),
            wss_host: self.cfg.wss_host.clone(),
            display_name: text(data.get("ExotelUserName")).unwrap_or_default(),
            secret,
            port: "443".into(),
            security: "wss".into(),
            sip_id,
        })
    }

    async fn provision_user(&self, email: &str, name: &str) -> Result<ProvisionedUser, CallError> {
        let token = self.app_token().await?;
        let name = exotel_name(name, email);
        // No AgentNumber: it would add a phone device (old decision D-014).
        let body = json!([{
            "AppUserId": email,
            "AppUsername": name,
            "Email": email,
            "ExotelAccountSid": self.cfg.account_sid,
            "ExotelUserName": name,
            "VirtualNumber": self.cfg.virtual_number,
        }]);
        let created = self
            .icore(
                reqwest::Method::POST,
                "/v2/integrations/usermapping",
                Some(&token),
                Some(&body),
                self.timeout,
            )
            .await;
        // The mapping read back after a create, or after a 400/409 ("rep exists already").
        let mut mapping: Option<Value> = None;
        let mut unchecked = false;
        if let Err(e) = created {
            match e {
                HttpError::Network(e) => return Err(CallError::Transient(e)),
                HttpError::Status(f) if f.status >= 500 || f.status == 429 => {
                    return Err(CallError::Transient(format!(
                        "Exotel answered {}",
                        f.status
                    )));
                }
                // A 400 or 409 may mean the rep exists already (409: "user with same
                // appUserId or email already exist"): go on when the read-back finds them.
                HttpError::Status(f) if f.status == 400 || f.status == 409 => {
                    mapping = self
                        .user_mapping(&token, email)
                        .await
                        .ok()
                        .filter(|d| text(d.get("SipId")).is_some());
                    let Some(found) = &mapping else {
                        return Err(CallError::Refused(
                            provision_refusal(f.status, &f.body).unwrap_or_default(),
                        ));
                    };
                    // A mapping outlives its user: linking a deleted one gives a dead phone.
                    if let Some(id) = text(found.get("ExotelUserId")) {
                        match self.account_has_user(&id).await? {
                            Some(true) => {}
                            Some(false) => return Err(CallError::StaleUser),
                            None => unchecked = true,
                        }
                    }
                }
                HttpError::Status(f) => {
                    return Err(CallError::Refused(
                        provision_refusal(f.status, &f.body).unwrap_or_default(),
                    ));
                }
            }
        }
        if mapping.is_none() {
            mapping = self.user_mapping(&token, email).await.ok();
        }
        let sip_id = mapping.as_ref().and_then(|d| text(d.get("SipId")));
        let device = |k: &str| {
            mapping
                .as_ref()
                .and_then(|d| d.get(k))
                .filter(|v| !v.is_null())
                .map(|v| v.to_string())
        };
        // A fresh mapping already has the browser (SIP) device active: nothing to switch.
        let sip_active = matches!((device("SipDeviceID"), device("ActiveDeviceId")), (Some(s), Some(a)) if s == a);
        let (browser_only, warning) = if sip_active {
            (Some(true), None)
        } else {
            // Browser only: the phone device off, the browser on (D-013). Exotel answers 404
            // at this address on some accounts, so a failure is only a soft warning.
            let devices = self
                .icore(
                    reqwest::Method::PUT,
                    &format!(
                        "/v2/integrations/{}/apps/{}/users/{}/devices",
                        enc(&self.cfg.customer_id),
                        enc(&self.cfg.app_id),
                        enc(email)
                    ),
                    Some(&token),
                    Some(&json!({ "phone": false, "sip": true })),
                    self.timeout,
                )
                .await;
            let browser_only = devices.as_ref().ok().and_then(|b| {
                let d = b.get("data")?.get("devices")?;
                let sip = d.get("sip")?.get("enabled")?.as_bool()?;
                let phone = d
                    .get("phone")
                    .and_then(|p| p.get("enabled"))
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                Some(sip && !phone)
            });
            let warning = if devices.is_err() {
                Some(
                    "Could not confirm that this rep rings in the browser only. Check the \
                     rep's devices at Exotel."
                        .to_string(),
                )
            } else if browser_only == Some(false) {
                Some(
                    "Exotel may still ring this rep's mobile. Check the rep's devices at Exotel."
                        .to_string(),
                )
            } else if matches!((device("SipDeviceID"), device("ActiveDeviceId")), (Some(s), Some(a)) if s != a)
            {
                Some("Exotel's active device for this rep is not the browser.".to_string())
            } else {
                None
            };
            (browser_only, warning)
        };
        let warning = if unchecked {
            let first = "Could not check that this rep's Exotel user still exists.";
            Some(match warning {
                Some(more) => format!("{first} {more}"),
                None => first.to_string(),
            })
        } else {
            warning
        };
        Ok(ProvisionedUser {
            provider_user: email.to_string(),
            sip_id,
            browser_only,
            warning,
        })
    }
}

/// The call id in an answer whose exact shape Exotel does not document (`Data.CallSid` in the
/// guide; other spellings kept in case the live answer differs). Searches nested objects.
pub fn find_call_sid(body: &Value) -> Option<String> {
    fn search(node: &Value, depth: u8) -> Option<String> {
        let obj = node.as_object()?;
        if depth > 3 {
            return None;
        }
        for key in ["call_sid", "CallSid", "callSid", "Sid", "sid"] {
            if let Some(Value::String(s)) = obj.get(key)
                && !s.is_empty()
            {
                return Some(s.clone());
            }
        }
        obj.values().find_map(|v| search(v, depth + 1))
    }
    search(body, 0)
}

/// One request the fake received (the softphone secret never appears here).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FakeRequest {
    Start(StartCall),
    Details(String),
    Recording(String),
    Login(String),
    Provision { email: String, name: String },
}

#[derive(Default)]
struct FakeState {
    starts: VecDeque<Result<Started, CallError>>,
    details: HashMap<String, Result<CallDetails, CallError>>,
    recordings: HashMap<String, VecDeque<Result<RecordingBytes, CallError>>>,
    provision: VecDeque<Result<ProvisionedUser, CallError>>,
    requests: Vec<FakeRequest>,
    next: u64,
}

/// A scripted stand-in: answers what the test queued, records every request. Unscripted, a
/// start succeeds with a fresh id (`fake-1`, `fake-2`, …), a call has no record yet, a
/// recording is not ready, a login and a set-up succeed.
#[derive(Clone, Default)]
pub struct FakeCalls {
    inner: Arc<Mutex<FakeState>>,
}

impl FakeCalls {
    pub fn new() -> Self {
        Self::default()
    }

    fn state(&self) -> std::sync::MutexGuard<'_, FakeState> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The answer to the next start (then the default again).
    pub fn script_start(&self, r: Result<Started, CallError>) {
        self.state().starts.push_back(r);
    }

    /// The record of `provider_call_id` from now on.
    pub fn set_details(&self, provider_call_id: &str, r: Result<CallDetails, CallError>) {
        self.state().details.insert(provider_call_id.to_string(), r);
    }

    /// The next answer for `url` (several queue up; the last one stays).
    pub fn script_recording(&self, url: &str, r: Result<RecordingBytes, CallError>) {
        self.state()
            .recordings
            .entry(url.to_string())
            .or_default()
            .push_back(r);
    }

    pub fn script_provision(&self, r: Result<ProvisionedUser, CallError>) {
        self.state().provision.push_back(r);
    }

    pub fn requests(&self) -> Vec<FakeRequest> {
        self.state().requests.clone()
    }

    /// How many starts were asked for (how many times a customer was rung).
    pub fn starts(&self) -> usize {
        self.requests()
            .iter()
            .filter(|r| matches!(r, FakeRequest::Start(_)))
            .count()
    }
}

#[async_trait]
impl CallProvider for FakeCalls {
    async fn start_call(&self, req: &StartCall) -> Result<Started, CallError> {
        let mut s = self.state();
        s.requests.push(FakeRequest::Start(req.clone()));
        if let Some(r) = s.starts.pop_front() {
            return r;
        }
        s.next += 1;
        let id = format!("fake-{}", s.next);
        Ok(Started {
            provider_call_id: Some(id.clone()),
            raw: json!({ "Data": { "CallSid": id } }),
        })
    }

    async fn call_details(&self, provider_call_id: &str) -> Result<CallDetails, CallError> {
        let mut s = self.state();
        s.requests
            .push(FakeRequest::Details(provider_call_id.to_string()));
        s.details
            .get(provider_call_id)
            .cloned()
            .unwrap_or_else(|| Ok(CallDetails::default()))
    }

    async fn fetch_recording(&self, url: &str) -> Result<RecordingBytes, CallError> {
        let mut s = self.state();
        s.requests.push(FakeRequest::Recording(url.to_string()));
        match s.recordings.get_mut(url) {
            Some(q) if q.len() > 1 => q.pop_front().expect("non-empty"),
            Some(q) if q.len() == 1 => q[0].clone(),
            _ => Err(CallError::Transient("the recording is not ready".into())),
        }
    }

    async fn softphone_login(&self, rep_user: &str) -> Result<SoftphoneLogin, CallError> {
        let mut s = self.state();
        s.requests.push(FakeRequest::Login(rep_user.to_string()));
        let user = rep_user.split('@').next().unwrap_or("rep").to_string();
        Ok(SoftphoneLogin {
            user_name: user.clone(),
            auth_user: user.clone(),
            // Points nowhere (`.invalid` never resolves): a browser given the fake login must
            // never reach the real Exotel.
            sip_domain: "fake-voip.invalid".into(),
            wss_host: "fake-voip.invalid:443".into(),
            display_name: rep_user.to_string(),
            secret: "fake-secret".into(),
            port: "443".into(),
            security: "wss".into(),
            sip_id: format!("sip:{user}"),
        })
    }

    async fn provision_user(&self, email: &str, name: &str) -> Result<ProvisionedUser, CallError> {
        let mut s = self.state();
        s.requests.push(FakeRequest::Provision {
            email: email.to_string(),
            name: name.to_string(),
        });
        if let Some(r) = s.provision.pop_front() {
            return r;
        }
        let user = email.split('@').next().unwrap_or("rep");
        Ok(ProvisionedUser {
            provider_user: email.to_string(),
            sip_id: Some(format!("sip:{user}")),
            browser_only: Some(true),
            warning: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exotel_name_never_sends_a_short_last_name() {
        assert_eq!(exotel_name("Riya Rep", "riya@x.nz"), "Riya Rep");
        assert_eq!(exotel_name("Eisha s", "eisha@x.nz"), "Eisha Eisha");
        assert_eq!(
            exotel_name("Imogen P.", "imogen@x.example"),
            "Imogen Imogen"
        );
        assert_eq!(exotel_name("Simran", "simran@x.nz"), "Simran Simran");
        assert_eq!(exotel_name("  ", "asha+calls@x.nz"), "asha asha");
        assert_eq!(exotel_name("S", "r.kumar@x.nz"), "kumar kumar");
        assert_eq!(exotel_name("S", "s@x.nz"), "Rep Rep");
    }

    #[test]
    fn exotel_name_at_its_edges() {
        assert_eq!(exotel_name("  Riya   Rep  ", "r@x.nz"), "Riya Rep");
        assert_eq!(exotel_name("Al B Khan", "al@x.nz"), "Al Khan");
        assert_eq!(exotel_name("Zoë Å.", "zoe@x.nz"), "Zoë Zoë");
        assert_eq!(exotel_name("प्रिया शर्मा", "p@x.nz"), "प्रिया शर्मा");
        assert_eq!(exotel_name("- .", "a.b.cd@x.nz"), "cd cd");
        assert_eq!(exotel_name("", ""), "Rep Rep");
    }
    use axum::{
        Router,
        body::Bytes,
        extract::{Request, State},
        http::{HeaderMap, StatusCode},
        response::{IntoResponse, Response},
        routing::any,
    };

    /// One request the mock Exotel saw.
    #[derive(Debug, Clone)]
    struct Seen {
        method: String,
        path_and_query: String,
        auth: Option<String>,
        body: Value,
    }

    type Reply = Option<(StatusCode, Vec<(&'static str, String)>, Vec<u8>)>;
    type Answer = fn(&str, &str) -> Reply;

    #[derive(Clone)]
    struct Mock {
        seen: Arc<Mutex<Vec<Seen>>>,
        answer: Answer,
    }

    async fn handle(State(m): State<Mock>, headers: HeaderMap, req: Request) -> Response {
        let method = req.method().to_string();
        let pq = req
            .uri()
            .path_and_query()
            .map(|p| p.to_string())
            .unwrap_or_default();
        let body: Bytes = axum::body::to_bytes(req.into_body(), usize::MAX)
            .await
            .unwrap_or_default();
        m.seen.lock().unwrap().push(Seen {
            method: method.clone(),
            path_and_query: pq.clone(),
            auth: headers
                .get("authorization")
                .and_then(|v| v.to_str().ok())
                .map(str::to_string),
            body: serde_json::from_slice(&body).unwrap_or(Value::Null),
        });
        match (m.answer)(&method, &pq) {
            Some((status, headers, body)) => {
                let mut res = (status, body).into_response();
                for (k, v) in headers {
                    res.headers_mut().insert(k, v.parse().unwrap());
                }
                res
            }
            None => (StatusCode::NOT_FOUND, "{}").into_response(),
        }
    }

    async fn mock(answer: Answer) -> (String, Arc<Mutex<Vec<Seen>>>) {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let app = Router::new().fallback(any(handle)).with_state(Mock {
            seen: seen.clone(),
            answer,
        });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (format!("http://{addr}"), seen)
    }

    fn json_body(v: Value) -> Vec<u8> {
        v.to_string().into_bytes()
    }

    fn ok(v: Value) -> Reply {
        Some((StatusCode::OK, vec![], json_body(v)))
    }

    fn start_req() -> StartCall {
        StartCall {
            rep_user: "ravi+crm@xperie.nz".into(),
            to_e164: "+919876501234".into(),
            our_call_id: "c1".into(),
        }
    }

    fn client(base: &str) -> ExotelCalls {
        let cfg = ExotelConfig {
            account_sid: "xplo1".into(),
            customer_id: "cust".into(),
            customer_secret: "csec".into(),
            api_key: "key".into(),
            api_token: "tok".into(),
            app_id: "app".into(),
            app_secret: "asec".into(),
            virtual_number: "08040000000".into(),
            base_url: base.into(),
            wss_host: String::new(),
            voice_base_url: base.into(),
            ccm_base_url: base.into(),
        };
        // The test decoder reverses the text, so the test sees it was called.
        ExotelCalls::new(cfg, Arc::new(|s: &str| Ok(s.chars().rev().collect())))
    }

    fn token_then(path: &str, rest: Reply) -> Reply {
        if path == "/v2/integrations/token" {
            ok(json!({ "Data": "app-token" }))
        } else {
            rest
        }
    }

    #[tokio::test]
    async fn start_call_posts_the_documented_body() {
        let (base, seen) = mock(|_, p| {
            token_then(
                p,
                ok(json!({ "Data": { "CallSid": "sid-123", "Status": "queued" } })),
            )
        })
        .await;
        let started = client(&base).start_call(&start_req()).await.unwrap();
        assert_eq!(started.provider_call_id.as_deref(), Some("sid-123"));
        let seen = seen.lock().unwrap().clone();
        assert_eq!(seen.len(), 2);
        assert_eq!(seen[0].method, "POST");
        assert_eq!(seen[0].path_and_query, "/v2/integrations/token");
        assert_eq!(
            seen[0].body,
            json!({ "Id": "app", "Secret": "asec", "Entity": "app" })
        );
        assert_eq!(seen[1].method, "POST");
        assert_eq!(
            seen[1].path_and_query,
            "/v2/integrations/call/outbound_call"
        );
        // The token goes in Authorization exactly as returned (no "Bearer").
        assert_eq!(seen[1].auth.as_deref(), Some("app-token"));
        assert_eq!(
            seen[1].body,
            json!({ "customer_id": "cust", "app_id": "app", "to": "+919876501234",
                    "user_id": "ravi+crm@xperie.nz" })
        );
    }

    #[tokio::test]
    async fn a_trial_account_403_is_refused_in_plain_words() {
        let (base, _) = mock(|_, p| {
            token_then(
                p,
                Some((
                    StatusCode::FORBIDDEN,
                    vec![],
                    json_body(
                        json!({ "Error": "This is a trial account. Operation not permitted" }),
                    ),
                )),
            )
        })
        .await;
        let err = client(&base).start_call(&start_req()).await.unwrap_err();
        assert_eq!(
            err,
            CallError::Refused(
                "Exotel refused the call: the account is not fully activated.".into()
            )
        );
    }

    #[tokio::test]
    async fn a_server_error_is_transient_and_balance_is_refused() {
        let (base, _) =
            mock(|_, p| token_then(p, Some((StatusCode::BAD_GATEWAY, vec![], b"{}".to_vec()))))
                .await;
        assert!(matches!(
            client(&base).start_call(&start_req()).await,
            Err(CallError::Transient(_))
        ));
        let (base, _) = mock(|_, p| {
            token_then(
                p,
                Some((StatusCode::PAYMENT_REQUIRED, vec![], b"{}".to_vec())),
            )
        })
        .await;
        assert!(matches!(
            client(&base).start_call(&start_req()).await,
            Err(CallError::Refused(m)) if m.contains("balance")
        ));
    }

    #[tokio::test]
    async fn a_refused_bare_token_retries_once_with_bearer() {
        let (base, seen) = mock(|_, p| {
            if p == "/v2/integrations/token" {
                return ok(json!({ "Data": "t" }));
            }
            None
        })
        .await;
        // 404 for everything but the token: no retry for a 404.
        let _ = client(&base).start_call(&start_req()).await;
        assert_eq!(seen.lock().unwrap().len(), 2);
        let (base, seen) = mock(|_, p| {
            if p == "/v2/integrations/token" {
                return ok(json!({ "Data": "t" }));
            }
            Some((StatusCode::UNAUTHORIZED, vec![], b"{}".to_vec()))
        })
        .await;
        let _ = client(&base).start_call(&start_req()).await;
        let seen = seen.lock().unwrap().clone();
        assert_eq!(seen.len(), 3);
        assert_eq!(seen[1].auth.as_deref(), Some("t"));
        assert_eq!(seen[2].auth.as_deref(), Some("Bearer t"));
    }

    #[tokio::test]
    async fn call_details_reads_the_voice_api_record() {
        let (base, seen) = mock(|_, p| {
            if p.starts_with("/v1/Accounts/xplo1/Calls/sid-9.json") {
                return ok(json!({ "Call": {
                    "Sid": "sid-9", "Status": "completed", "Duration": "29",
                    "StartTime": "2026-11-30 14:03:13", "EndTime": "2026-11-30 14:03:42",
                    "From": "sip:agent", "To": "09876501234", "Direction": "outbound-api",
                    "RecordingUrl": "https://recordings.exotel.com/x.mp3",
                    "Details": { "ConversationDuration": 14, "Leg1Status": "completed",
                                 "Leg2Status": "completed" }
                }}));
            }
            None
        })
        .await;
        let d = client(&base).call_details("sid-9").await.unwrap();
        assert_eq!(d.status, "completed");
        assert_eq!(d.duration_s, Some(29));
        assert_eq!(d.talk_s, Some(14));
        assert_eq!(d.leg2_status.as_deref(), Some("completed"));
        assert_eq!(d.end.as_deref(), Some("2026-11-30 14:03:42"));
        assert_eq!(
            d.recording_url.as_deref(),
            Some("https://recordings.exotel.com/x.mp3")
        );
        let seen = seen.lock().unwrap().clone();
        assert_eq!(
            seen[0].path_and_query,
            "/v1/Accounts/xplo1/Calls/sid-9.json?details=true"
        );
        let basic = base64::engine::general_purpose::STANDARD.encode("key:tok");
        assert_eq!(seen[0].auth, Some(format!("Basic {basic}")));
    }

    #[tokio::test]
    async fn a_call_exotel_does_not_know_yet_has_no_status() {
        let (base, _) = mock(|_, _| None).await;
        let d = client(&base).call_details("nope").await.unwrap();
        assert_eq!(d.status, "");
        assert_eq!(d.talk_s, None);
    }

    #[tokio::test]
    async fn softphone_login_mirrors_the_exotel_sdk() {
        let (base, seen) = mock(|_, p| {
            token_then(
                p,
                ok(
                    json!({ "Data": { "SipId": "sip:agent_001", "SipSecret": "terces",
                                     "ExotelUserName": "Riya Rep" } }),
                ),
            )
        })
        .await;
        let login = client(&base)
            .softphone_login("riya+1@xperie.nz")
            .await
            .unwrap();
        assert_eq!(login.user_name, "agent_001");
        assert_eq!(login.auth_user, "agent_001");
        assert_eq!(login.sip_domain, "xplo1.voip.exotel.com");
        assert_eq!(login.wss_host, "voip.in1.exotel.com:443");
        assert_eq!(login.port, "443");
        assert_eq!(login.security, "wss");
        assert_eq!(login.secret, "secret");
        assert_eq!(login.sip_id, "sip:agent_001");
        assert!(!format!("{login:?}").contains("\"secret\""));
        let seen = seen.lock().unwrap().clone();
        assert_eq!(
            seen[1].path_and_query,
            "/v2/integrations/usermapping?user_id=riya%2B1%40xperie.nz"
        );
    }

    #[tokio::test]
    async fn a_sip_id_with_no_user_part_is_refused() {
        let (base, _) = mock(|_, p| {
            token_then(
                p,
                ok(json!({ "Data": { "SipId": "nonsense", "SipSecret": "x" } })),
            )
        })
        .await;
        assert!(matches!(
            client(&base).softphone_login("r@x.nz").await,
            Err(CallError::Refused(_))
        ));
    }

    #[tokio::test]
    async fn provisioning_skips_the_device_call_when_the_browser_is_already_active() {
        let (base, seen) = mock(|m, p| {
            if p == "/v2/integrations/token" {
                return ok(json!({ "Data": "t" }));
            }
            if m == "GET" && p.starts_with("/v2/integrations/usermapping") {
                return ok(json!({ "Data": { "SipId": "sip:ravi1", "SipDeviceID": "d2",
                                            "ActiveDeviceId": "d2" } }));
            }
            ok(json!({ "Data": [] }))
        })
        .await;
        let user = client(&base)
            .provision_user("ravi@xperie.nz", "Ravi Rep")
            .await
            .unwrap();
        assert_eq!(user.provider_user, "ravi@xperie.nz");
        assert_eq!(user.sip_id.as_deref(), Some("sip:ravi1"));
        assert_eq!(user.browser_only, Some(true));
        assert_eq!(user.warning, None);
        let seen = seen.lock().unwrap().clone();
        let create = seen
            .iter()
            .find(|s| s.method == "POST" && s.path_and_query == "/v2/integrations/usermapping")
            .unwrap();
        assert_eq!(
            create.body,
            json!([{ "AppUserId": "ravi@xperie.nz", "AppUsername": "Ravi Rep",
                     "Email": "ravi@xperie.nz", "ExotelAccountSid": "xplo1",
                     "ExotelUserName": "Ravi Rep", "VirtualNumber": "08040000000" }])
        );
        assert!(
            !seen.iter().any(|s| s.method == "PUT"),
            "no device call when the browser is active"
        );
    }

    #[tokio::test]
    async fn provisioning_switches_the_phone_off_when_the_browser_is_not_active() {
        let (base, seen) = mock(|m, p| {
            if p == "/v2/integrations/token" {
                return ok(json!({ "Data": "t" }));
            }
            if m == "GET" && p.starts_with("/v2/integrations/usermapping") {
                return ok(json!({ "Data": { "SipId": "sip:ravi1", "SipDeviceID": "d2",
                                            "ActiveDeviceId": "d1" } }));
            }
            if p.ends_with("/devices") {
                return ok(
                    json!({ "data": { "devices": { "phone": { "enabled": false },
                                                         "sip": { "enabled": true } } } }),
                );
            }
            ok(json!({ "Data": [] }))
        })
        .await;
        let user = client(&base)
            .provision_user("rep+calls@studio.example", "Ravi Rep")
            .await
            .unwrap();
        assert_eq!(user.provider_user, "rep+calls@studio.example");
        assert_eq!(user.browser_only, Some(true));
        let seen = seen.lock().unwrap().clone();
        let devices = seen
            .iter()
            .find(|s| s.method == "PUT")
            .expect("devices switched");
        assert_eq!(
            devices.path_and_query,
            "/v2/integrations/cust/apps/app/users/rep%2Bcalls%40studio.example/devices"
        );
        assert_eq!(devices.body, json!({ "phone": false, "sip": true }));
    }

    #[tokio::test]
    async fn a_404_from_the_device_call_is_only_a_soft_warning() {
        let (base, _) = mock(|m, p| {
            if p == "/v2/integrations/token" {
                return ok(json!({ "Data": "t" }));
            }
            if m == "GET" && p.starts_with("/v2/integrations/usermapping") {
                return ok(json!({ "Data": { "SipId": "sip:ravi1" } }));
            }
            if p.ends_with("/devices") {
                return Some((StatusCode::NOT_FOUND, vec![], b"{}".to_vec()));
            }
            ok(json!({ "Data": [] }))
        })
        .await;
        let user = client(&base)
            .provision_user("ravi@xperie.nz", "Ravi Rep")
            .await
            .unwrap();
        assert_eq!(user.sip_id.as_deref(), Some("sip:ravi1"));
        assert_eq!(user.browser_only, None);
        assert!(user.warning.unwrap().contains("Could not confirm"));
    }

    #[tokio::test]
    async fn a_409_for_a_rep_exotel_already_has_is_accepted() {
        let (base, seen) = mock(|m, p| {
            if p == "/v2/integrations/token" {
                return ok(json!({ "Data": "t" }));
            }
            if m == "POST" && p == "/v2/integrations/usermapping" {
                return Some((
                    StatusCode::CONFLICT,
                    vec![],
                    json!({ "Error": "user with same appUserId: r@x.nz or email: r@x.nz already exist in this app: app" })
                        .to_string()
                        .into_bytes(),
                ));
            }
            if m == "GET" && p.starts_with("/v2/integrations/usermapping") {
                return ok(json!({ "Data": { "SipId": "sip:ravi1", "SipDeviceID": "d2",
                                            "ActiveDeviceId": "d2" } }));
            }
            ok(json!({}))
        })
        .await;
        let user = client(&base)
            .provision_user("r@x.nz", "Ravi Rep")
            .await
            .unwrap();
        assert_eq!(user.sip_id.as_deref(), Some("sip:ravi1"));
        assert_eq!(user.warning, None);
        let reads = seen
            .lock()
            .unwrap()
            .iter()
            .filter(|s| s.method == "GET")
            .count();
        assert_eq!(reads, 1);
    }

    /// A rep Exotel already has (409), mapped to `user`; the account lists `u1` then `u2`, one
    /// to a page.
    fn mapped_to(user: &'static str) -> impl Fn(&str, &str) -> Reply {
        move |m: &str, p: &str| {
            if p == "/v2/integrations/token" {
                return ok(json!({ "Data": "t" }));
            }
            if m == "POST" {
                return Some((StatusCode::CONFLICT, vec![], b"{}".to_vec()));
            }
            if p.starts_with("/v2/integrations/usermapping") {
                return ok(json!({ "Data": { "SipId": "sip:ravi1", "SipDeviceID": "d2",
                                            "ActiveDeviceId": "d2", "ExotelUserId": user } }));
            }
            let id = if p.ends_with("offset=0") { "u1" } else { "u2" };
            ok(json!({ "metadata": { "total": 2 },
                       "response": [{ "code": 200, "data": { "id": id } }] }))
        }
    }

    #[tokio::test]
    async fn a_mapping_to_a_user_on_a_later_page_is_live() {
        let (base, seen) = mock(|m, p| mapped_to("u2")(m, p)).await;
        let user = client(&base)
            .provision_user("r@x.nz", "Ravi Rep")
            .await
            .unwrap();
        assert_eq!(user.sip_id.as_deref(), Some("sip:ravi1"));
        assert_eq!(user.warning, None);
        let lists: Vec<String> = seen
            .lock()
            .unwrap()
            .iter()
            .filter(|s| s.path_and_query.starts_with("/v2/accounts/"))
            .map(|s| s.path_and_query.clone())
            .collect();
        assert_eq!(
            lists,
            [
                "/v2/accounts/xplo1/users?fields=devices&limit=50&offset=0",
                "/v2/accounts/xplo1/users?fields=devices&limit=50&offset=1"
            ]
        );
    }

    #[tokio::test]
    async fn a_mapping_to_a_deleted_user_is_stale() {
        let (base, seen) = mock(|m, p| mapped_to("gone")(m, p)).await;
        assert_eq!(
            client(&base).provision_user("r@x.nz", "Ravi Rep").await,
            Err(CallError::StaleUser)
        );
        assert!(!seen.lock().unwrap().iter().any(|s| s.method == "PUT"));
    }

    #[tokio::test]
    async fn a_user_list_that_cannot_be_read_is_only_a_warning() {
        let (base, _) = mock(|m, p| {
            if p.starts_with("/v2/accounts/") {
                return Some((StatusCode::FORBIDDEN, vec![], b"{}".to_vec()));
            }
            mapped_to("gone")(m, p)
        })
        .await;
        let user = client(&base)
            .provision_user("r@x.nz", "Ravi Rep")
            .await
            .unwrap();
        assert!(user.warning.unwrap().contains("Could not check"));
    }

    #[tokio::test]
    async fn a_list_cut_short_never_calls_a_user_stale_and_both_warnings_show() {
        let (base, _) = mock(|m, p| {
            // The second page comes back unreadable, and the device call fails too.
            if p.ends_with("offset=1") {
                return Some((StatusCode::OK, vec![], b"not json".to_vec()));
            }
            if p.ends_with("/devices") {
                return Some((StatusCode::NOT_FOUND, vec![], b"{}".to_vec()));
            }
            if m == "GET" && p.starts_with("/v2/integrations/usermapping") {
                return ok(json!({ "Data": { "SipId": "sip:ravi1", "ExotelUserId": "u2" } }));
            }
            mapped_to("u2")(m, p)
        })
        .await;
        let user = client(&base)
            .provision_user("r@x.nz", "Ravi Rep")
            .await
            .unwrap();
        let warning = user.warning.unwrap();
        assert!(warning.contains("still exists"), "{warning}");
        assert!(warning.contains("Could not confirm"), "{warning}");
    }

    /// `total` users listed two to a page: `u0`, `u1`, ...; the rep's mapping is to `user`.
    fn paged(user: &'static str, total: usize) -> impl Fn(&str, &str) -> Reply {
        move |m: &str, p: &str| {
            if !p.starts_with("/v2/accounts/") {
                return mapped_to(user)(m, p);
            }
            let offset: usize = p.rsplit('=').next().unwrap().parse().unwrap();
            let page: Vec<_> = (offset..total.min(offset + 2))
                .map(|n| json!({ "code": 200, "data": { "id": format!("u{n}") } }))
                .collect();
            ok(json!({ "metadata": { "total": total }, "response": page }))
        }
    }

    /// The offsets the users list was asked for.
    fn offsets(seen: &Mutex<Vec<Seen>>) -> Vec<String> {
        seen.lock()
            .unwrap()
            .iter()
            .filter(|s| s.path_and_query.starts_with("/v2/accounts/"))
            .map(|s| s.path_and_query.rsplit('=').next().unwrap().to_string())
            .collect()
    }

    #[tokio::test]
    async fn every_page_is_read_until_the_user_or_the_total() {
        let (base, seen) = mock(|m, p| paged("u4", 5)(m, p)).await;
        let user = client(&base)
            .provision_user("r@x.nz", "Ravi Rep")
            .await
            .unwrap();
        assert_eq!(user.warning, None);
        assert_eq!(offsets(&seen), ["0", "2", "4"]);

        let (base, seen) = mock(|m, p| paged("u9", 5)(m, p)).await;
        assert_eq!(
            client(&base).provision_user("r@x.nz", "Ravi Rep").await,
            Err(CallError::StaleUser)
        );
        assert_eq!(offsets(&seen), ["0", "2", "4"]);
    }

    /// The user list answers `body`; everything else as [`mapped_to`] a user not in any list.
    fn listing(body: Value) -> impl Fn(&str, &str) -> Reply {
        move |m: &str, p: &str| {
            if p.starts_with("/v2/accounts/") {
                return ok(body.clone());
            }
            mapped_to("gone")(m, p)
        }
    }

    #[tokio::test]
    async fn a_list_without_a_total_or_ending_early_proves_nothing() {
        let answers: [Answer; 3] = [
            |m, p| listing(json!({ "response": [{ "data": { "id": "u1" } }] }))(m, p),
            |m, p| listing(json!({ "metadata": { "total": 3 }, "response": [] }))(m, p),
            |m, p| {
                listing(json!({ "metadata": { "total": 1 }, "response": [{ "data": {} }] }))(m, p)
            },
        ];
        for answer in answers {
            let (base, _) = mock(answer).await;
            let user = client(&base)
                .provision_user("r@x.nz", "Ravi Rep")
                .await
                .unwrap();
            assert!(user.warning.unwrap().contains("Could not check"));
        }
    }

    #[tokio::test]
    async fn exotel_being_down_for_the_list_is_tried_again_not_guessed() {
        let answers: [Answer; 2] = [
            |m, p| {
                if p.starts_with("/v2/accounts/") {
                    return Some((StatusCode::BAD_GATEWAY, vec![], b"{}".to_vec()));
                }
                mapped_to("gone")(m, p)
            },
            |m, p| {
                if p.starts_with("/v2/accounts/") {
                    return Some((StatusCode::TOO_MANY_REQUESTS, vec![], b"{}".to_vec()));
                }
                mapped_to("gone")(m, p)
            },
        ];
        for answer in answers {
            let (base, _) = mock(answer).await;
            assert!(matches!(
                client(&base).provision_user("r@x.nz", "Ravi Rep").await,
                Err(CallError::Transient(_))
            ));
        }
    }

    #[tokio::test]
    async fn a_409_with_no_rep_to_read_back_is_still_refused() {
        let (base, _) = mock(|m, p| {
            if p == "/v2/integrations/token" {
                return ok(json!({ "Data": "t" }));
            }
            if m == "POST" {
                return Some((StatusCode::CONFLICT, vec![], b"{}".to_vec()));
            }
            Some((StatusCode::NOT_FOUND, vec![], b"{}".to_vec()))
        })
        .await;
        assert!(matches!(
            client(&base).provision_user("r@x.nz", "Ravi Rep").await,
            Err(CallError::Refused(m)) if m.contains("409")
        ));
    }

    #[test]
    fn exotel_reason_is_short_and_reads_only_the_error_field() {
        let long = "x".repeat(500);
        assert_eq!(
            exotel_reason(&json!({ "Error": "nope", "Data": "secret" })),
            "nope"
        );
        assert_eq!(exotel_reason(&json!({ "message": long })).len(), 300);
        assert_eq!(exotel_reason(&json!({})), "no reason given");
    }

    #[tokio::test]
    async fn provisioning_a_trial_account_is_refused_in_plain_words() {
        let (base, _) =
            mock(|_, p| token_then(p, Some((StatusCode::FORBIDDEN, vec![], b"{}".to_vec())))).await;
        assert!(matches!(
            client(&base).provision_user("r@x.nz", "Ravi Rep").await,
            Err(CallError::Refused(m)) if m.contains("trial")
        ));
    }

    #[tokio::test]
    async fn a_recording_is_fetched_with_basic_auth_and_must_be_audio() {
        let (base, seen) = mock(|_, p| match p {
            "/rec/a.mp3" => Some((
                StatusCode::OK,
                vec![("content-type", "audio/mpeg".into())],
                vec![1, 2, 3],
            )),
            "/rec/page" => Some((
                StatusCode::OK,
                vec![("content-type", "text/html".into())],
                b"<html>".to_vec(),
            )),
            "/rec/big.mp3" => Some((
                StatusCode::OK,
                vec![("content-type", "audio/mpeg".into())],
                vec![0; 64],
            )),
            _ => None,
        })
        .await;
        let mut c = client(&base);
        let rec = c
            .fetch_recording(&format!("{base}/rec/a.mp3"))
            .await
            .unwrap();
        assert_eq!(rec.bytes, vec![1, 2, 3]);
        assert_eq!(rec.content_type, "audio/mpeg");
        let basic = base64::engine::general_purpose::STANDARD.encode("key:tok");
        assert_eq!(seen.lock().unwrap()[0].auth, Some(format!("Basic {basic}")));
        assert!(matches!(
            c.fetch_recording(&format!("{base}/rec/page")).await,
            Err(CallError::Refused(_))
        ));
        // Not there yet: try again later.
        assert!(matches!(
            c.fetch_recording(&format!("{base}/rec/missing.mp3")).await,
            Err(CallError::Transient(_))
        ));
        c.max_recording_bytes = 10;
        assert!(matches!(
            c.fetch_recording(&format!("{base}/rec/big.mp3")).await,
            Err(CallError::Refused(m)) if m.contains("too large")
        ));
    }

    #[test]
    fn finds_a_call_sid_in_an_unknown_shape() {
        assert_eq!(
            find_call_sid(&json!({ "Data": { "call_sid": "abc" } })).as_deref(),
            Some("abc")
        );
        assert_eq!(
            find_call_sid(&json!({ "data": { "call": { "Sid": "xyz" } } })).as_deref(),
            Some("xyz")
        );
        assert_eq!(find_call_sid(&json!({ "ok": true })), None);
    }

    #[tokio::test]
    async fn the_fake_answers_what_was_scripted_and_records_requests() {
        let fake = FakeCalls::new();
        let first = fake.start_call(&start_req()).await.unwrap();
        assert_eq!(first.provider_call_id.as_deref(), Some("fake-1"));
        fake.script_start(Err(CallError::Refused("no".into())));
        assert!(fake.start_call(&start_req()).await.is_err());
        assert_eq!(fake.starts(), 2);
        assert_eq!(fake.call_details("fake-1").await.unwrap().status, "");
        fake.set_details(
            "fake-1",
            Ok(CallDetails {
                status: "busy".into(),
                ..Default::default()
            }),
        );
        assert_eq!(fake.call_details("fake-1").await.unwrap().status, "busy");
        assert!(matches!(
            fake.fetch_recording("u").await,
            Err(CallError::Transient(_))
        ));
        let login = fake.softphone_login("ravi@xperie.nz").await.unwrap();
        assert_eq!(login.sip_id, "sip:ravi");
    }

    #[tokio::test]
    async fn the_fakes_login_never_points_at_exotel() {
        let login = FakeCalls::new()
            .softphone_login("ravi@xperie.nz")
            .await
            .unwrap();
        for v in [&login.sip_domain, &login.wss_host, &login.sip_id] {
            assert!(!v.contains("exotel.com"), "{v}");
        }
        assert_eq!(login.wss_host, "fake-voip.invalid:443");
        assert_eq!(login.sip_domain, "fake-voip.invalid");
    }
}
