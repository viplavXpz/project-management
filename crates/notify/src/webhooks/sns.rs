//! SES bounce, complaint and delivery events, delivered by SNS (D15).
//!
//! [`verify`] accepts a message only when it names our topic, is at most an hour old, and its
//! signature checks out against the certificate it points to (SignatureVersion 1 = SHA1, 2 =
//! SHA256). The certificate URL must be `https://sns.<region>.amazonaws.com[.cn]/….pem` with
//! the region of our topic's ARN (gate S-1: `sns.s3.amazonaws.com` is an S3 bucket). Certificates
//! are cached for 24 hours, failed fetches for 5 minutes, and at most [`FETCHES_PER_MINUTE`]
//! uncached fetches go out a minute (S-3). Anything else is [`WebhookError::Forged`] and
//! nothing is done.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use async_trait::async_trait;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use chrono::{DateTime, Utc};
use rsa::RsaPublicKey;
use rsa::pkcs1v15::{Signature, VerifyingKey};
use rsa::pkcs8::DecodePublicKey;
use rsa::signature::Verifier;
use serde_json::Value;
use sqlx::PgConnection;
use x509_cert::Certificate;
use x509_cert::der::{DecodePem, Encode};

use super::WebhookError;

/// What a verified SNS message is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SnsMessage {
    /// `SubscriptionConfirmation` for our topic: fetch `subscribe_url` to confirm.
    Confirm { subscribe_url: String },
    /// A published message (for us: an SES event as JSON text).
    Notification { message: String },
    /// `UnsubscribeConfirmation`: nothing to do.
    Unsubscribe,
}

/// Fetches signing certificates (PEM). Only ever asked for URLs that passed the host rule.
#[async_trait]
pub trait CertFetcher: Send + Sync {
    async fn pem(&self, url: &str) -> Result<String, WebhookError>;
}

/// How long a certificate is kept.
pub const CERT_CACHE: Duration = Duration::from_secs(24 * 3600);
/// How long a failed fetch is remembered (the same URL is not fetched again meanwhile).
pub const FAILED_CACHE: Duration = Duration::from_secs(5 * 60);
/// Uncached certificate fetches per minute, process-wide (unsigned requests trigger them).
pub const FETCHES_PER_MINUTE: usize = 10;
/// The oldest message accepted (S-2: a captured message is not replayed later).
pub const MAX_AGE: chrono::Duration = chrono::Duration::hours(1);

/// Which uncached fetches may go out: not a URL that failed in the last [`FAILED_CACHE`], and
/// at most [`FETCHES_PER_MINUTE`] in any minute.
#[derive(Debug, Default)]
pub struct FetchLimiter {
    recent: Vec<Instant>,
    failed: HashMap<String, Instant>,
}

impl FetchLimiter {
    /// Whether `url` may be fetched at `now`; counts the fetch when it may.
    pub fn allow(&mut self, url: &str, now: Instant) -> bool {
        self.failed
            .retain(|_, at| now.saturating_duration_since(*at) < FAILED_CACHE);
        if self.failed.contains_key(url) {
            return false;
        }
        self.recent
            .retain(|at| now.saturating_duration_since(*at) < Duration::from_secs(60));
        if self.recent.len() >= FETCHES_PER_MINUTE {
            return false;
        }
        self.recent.push(now);
        true
    }

    /// Remember that fetching `url` failed.
    pub fn failed(&mut self, url: &str, now: Instant) {
        self.failed.insert(url.to_string(), now);
    }
}

/// The real fetcher: HTTPS GET with a short timeout, no redirects, a size limit and a 24 h
/// cache.
pub struct HttpCertFetcher {
    client: reqwest::Client,
    cache: Mutex<HashMap<String, (Instant, String)>>,
    limiter: Mutex<FetchLimiter>,
}

impl Default for HttpCertFetcher {
    fn default() -> Self {
        Self::new()
    }
}

impl HttpCertFetcher {
    pub fn new() -> Self {
        HttpCertFetcher {
            client: reqwest::Client::builder()
                .timeout(Duration::from_secs(5))
                .redirect(reqwest::redirect::Policy::none())
                .build()
                .expect("a plain client builds"),
            cache: Mutex::new(HashMap::new()),
            limiter: Mutex::new(FetchLimiter::default()),
        }
    }

    async fn fetch(&self, url: &str) -> Result<String, WebhookError> {
        let resp = self
            .client
            .get(url)
            .send()
            .await
            .map_err(|_| WebhookError::Certificate("unreachable".into()))?;
        if !resp.status().is_success() {
            return Err(WebhookError::Certificate("not found".into()));
        }
        let bytes = resp
            .bytes()
            .await
            .map_err(|_| WebhookError::Certificate("unreadable".into()))?;
        if bytes.len() > 32 * 1024 {
            return Err(WebhookError::Certificate("too large".into()));
        }
        String::from_utf8(bytes.to_vec()).map_err(|_| WebhookError::Certificate("not text".into()))
    }
}

#[async_trait]
impl CertFetcher for HttpCertFetcher {
    async fn pem(&self, url: &str) -> Result<String, WebhookError> {
        if let Some((at, pem)) = self.cache.lock().expect("cache lock").get(url)
            && at.elapsed() < CERT_CACHE
        {
            return Ok(pem.clone());
        }
        if !self
            .limiter
            .lock()
            .expect("limiter lock")
            .allow(url, Instant::now())
        {
            return Err(WebhookError::Certificate("fetch refused for now".into()));
        }
        let pem = match self.fetch(url).await {
            Ok(pem) => pem,
            Err(e) => {
                self.limiter
                    .lock()
                    .expect("limiter lock")
                    .failed(url, Instant::now());
                return Err(e);
            }
        };
        self.cache
            .lock()
            .expect("cache lock")
            .insert(url.to_string(), (Instant::now(), pem.clone()));
        Ok(pem)
    }
}

/// The region of an SNS topic ARN (`arn:aws:sns:<region>:<account>:<name>`), when it is one.
pub fn topic_region(topic_arn: &str) -> Option<&str> {
    let parts: Vec<&str> = topic_arn.split(':').collect();
    match parts.as_slice() {
        ["arn", partition, "sns", region, _, _]
            if partition.starts_with("aws")
                && !region.is_empty()
                && region
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-') =>
        {
            Some(region)
        }
        _ => None,
    }
}

/// `https://sns.<region>.amazonaws.com[.cn]/…` for exactly `region` (our topic's): the only
/// hosts SNS certificates and subscription URLs may come from. No port, no user info, no other
/// host, no other region (S-1).
pub fn sns_url_ok(url: &str, region: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if region.is_empty() || host.is_empty() || host.contains(['@', ':', '\\']) {
        return false;
    }
    host == format!("sns.{region}.amazonaws.com")
        || host == format!("sns.{region}.amazonaws.com.cn")
}

fn field<'a>(v: &'a Value, k: &'static str) -> Result<&'a str, WebhookError> {
    v.get(k)
        .and_then(Value::as_str)
        .ok_or(WebhookError::Malformed(k))
}

/// The string SNS signs: `Name\nValue\n` for the fields of the message type, in order.
fn canonical(v: &Value, kind: &str) -> Result<String, WebhookError> {
    let names: &[&'static str] = match kind {
        "Notification" => &[
            "Message",
            "MessageId",
            "Subject",
            "Timestamp",
            "TopicArn",
            "Type",
        ],
        _ => &[
            "Message",
            "MessageId",
            "SubscribeURL",
            "Timestamp",
            "Token",
            "TopicArn",
            "Type",
        ],
    };
    let mut out = String::new();
    for name in names {
        match v.get(*name).and_then(Value::as_str) {
            Some(val) => {
                out.push_str(name);
                out.push('\n');
                out.push_str(val);
                out.push('\n');
            }
            // Subject is the only optional field.
            None if *name == "Subject" && v.get("Subject").is_none() => {}
            None => return Err(WebhookError::Malformed(name)),
        }
    }
    Ok(out)
}

fn public_key(pem: &str) -> Result<RsaPublicKey, WebhookError> {
    let cert = Certificate::from_pem(pem.as_bytes())
        .map_err(|_| WebhookError::Certificate("unreadable certificate".into()))?;
    let spki = cert
        .tbs_certificate
        .subject_public_key_info
        .to_der()
        .map_err(|_| WebhookError::Certificate("unreadable key".into()))?;
    RsaPublicKey::from_public_key_der(&spki)
        .map_err(|_| WebhookError::Certificate("not an RSA key".into()))
}

/// Verify an SNS message body for `topic_arn`, received at `now`.
pub async fn verify(
    body: &[u8],
    topic_arn: &str,
    certs: &dyn CertFetcher,
    now: DateTime<Utc>,
) -> Result<SnsMessage, WebhookError> {
    let v: Value = serde_json::from_slice(body).map_err(|_| WebhookError::Malformed("not json"))?;
    let kind = field(&v, "Type")?;
    if !matches!(
        kind,
        "Notification" | "SubscriptionConfirmation" | "UnsubscribeConfirmation"
    ) {
        return Err(WebhookError::Forged);
    }
    // Our topic first: a message for any other topic is never even checked further.
    if topic_arn.is_empty() || field(&v, "TopicArn")? != topic_arn {
        return Err(WebhookError::Forged);
    }
    let Some(region) = topic_region(topic_arn) else {
        return Err(WebhookError::Forged);
    };
    // A message older than an hour (or from the future) is a replay: refused unchecked.
    let sent = DateTime::parse_from_rfc3339(field(&v, "Timestamp")?)
        .map_err(|_| WebhookError::Malformed("Timestamp"))?
        .with_timezone(&Utc);
    if sent < now - MAX_AGE || sent > now + MAX_AGE {
        return Err(WebhookError::Forged);
    }
    let cert_url = field(&v, "SigningCertURL")?;
    if !sns_url_ok(cert_url, region) || !cert_url.ends_with(".pem") || cert_url.contains(['?', '#'])
    {
        return Err(WebhookError::Forged);
    }
    let version = field(&v, "SignatureVersion")?;
    let signature = STANDARD
        .decode(field(&v, "Signature")?)
        .map_err(|_| WebhookError::Malformed("Signature"))?;
    let signed = canonical(
        &v,
        if kind == "Notification" {
            kind
        } else {
            "Confirmation"
        },
    )?;
    let key = public_key(&certs.pem(cert_url).await?)?;
    let signature = Signature::try_from(signature.as_slice())
        .map_err(|_| WebhookError::Malformed("Signature"))?;
    let ok = match version {
        "1" => VerifyingKey::<sha1::Sha1>::new(key)
            .verify(signed.as_bytes(), &signature)
            .is_ok(),
        "2" => VerifyingKey::<sha2::Sha256>::new(key)
            .verify(signed.as_bytes(), &signature)
            .is_ok(),
        _ => false,
    };
    if !ok {
        return Err(WebhookError::Forged);
    }
    Ok(match kind {
        "Notification" => SnsMessage::Notification {
            message: field(&v, "Message")?.to_string(),
        },
        "SubscriptionConfirmation" => {
            let url = field(&v, "SubscribeURL")?;
            if !sns_url_ok(url, region) {
                return Err(WebhookError::Forged);
            }
            SnsMessage::Confirm {
                subscribe_url: url.to_string(),
            }
        }
        _ => SnsMessage::Unsubscribe,
    })
}

/// Confirm a subscription by fetching its (host-checked) URL. No redirects.
pub async fn confirm(subscribe_url: &str, topic_arn: &str) -> Result<(), WebhookError> {
    if !topic_region(topic_arn).is_some_and(|r| sns_url_ok(subscribe_url, r)) {
        return Err(WebhookError::Forged);
    }
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(5))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|_| WebhookError::Certificate("client".into()))?;
    let resp = client
        .get(subscribe_url)
        .send()
        .await
        .map_err(|_| WebhookError::Certificate("unreachable".into()))?;
    if resp.status().is_success() {
        Ok(())
    } else {
        Err(WebhookError::Certificate("confirmation refused".into()))
    }
}

/// An SES event, as the notifier needs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SesEvent {
    /// `permanent`: SES gave up on the address (Transient and Undetermined are not).
    Bounce {
        permanent: bool,
        recipients: Vec<String>,
        message_id: String,
    },
    Complaint {
        recipients: Vec<String>,
        message_id: String,
    },
    Delivery {
        message_id: String,
    },
    Other,
}

fn addresses(v: Option<&Value>, key: &str) -> Vec<String> {
    v.and_then(|b| b.get(key))
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|r| match r {
                    Value::String(s) => Some(s.as_str()),
                    other => other.get("emailAddress").and_then(Value::as_str),
                })
                .map(|e| e.trim().to_ascii_lowercase())
                .filter(|e| !e.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

/// Read the SES event in an SNS message (event publishing uses `eventType`, notifications
/// `notificationType`).
pub fn parse_ses(message: &str) -> Result<SesEvent, WebhookError> {
    let v: Value = serde_json::from_str(message).map_err(|_| WebhookError::Malformed("message"))?;
    let kind = v
        .get("eventType")
        .or_else(|| v.get("notificationType"))
        .and_then(Value::as_str)
        .ok_or(WebhookError::Malformed("eventType"))?;
    let message_id = v
        .get("mail")
        .and_then(|m| m.get("messageId"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    Ok(match kind {
        "Bounce" => {
            let b = v.get("bounce");
            SesEvent::Bounce {
                permanent: b.and_then(|b| b.get("bounceType")).and_then(Value::as_str)
                    == Some("Permanent"),
                recipients: addresses(b, "bouncedRecipients"),
                message_id,
            }
        }
        "Complaint" => SesEvent::Complaint {
            recipients: addresses(v.get("complaint"), "complainedRecipients"),
            message_id,
        },
        "Delivery" => SesEvent::Delivery { message_id },
        _ => SesEvent::Other,
    })
}

/// Apply an SES event on an `xp_app` connection (the definer functions of 0028): a permanent
/// bounce or a complaint suppresses the address and skips its unsent email; a bounce fails
/// the send that carried it; a delivery marks it delivered; a transient bounce is recorded
/// only.
pub async fn apply_ses(
    conn: &mut PgConnection,
    e: &SesEvent,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    match e {
        SesEvent::Bounce {
            permanent,
            recipients,
            message_id,
        } => {
            if *permanent {
                for r in recipients {
                    suppress(conn, r, "bounce", now).await?;
                }
            }
            event(
                conn,
                message_id,
                "bounce",
                Some(if *permanent { "permanent" } else { "transient" }),
                now,
            )
            .await?;
        }
        SesEvent::Complaint {
            recipients,
            message_id,
        } => {
            for r in recipients {
                suppress(conn, r, "complaint", now).await?;
            }
            event(conn, message_id, "complaint", None, now).await?;
        }
        SesEvent::Delivery { message_id } => {
            event(conn, message_id, "delivery", None, now).await?;
        }
        SesEvent::Other => {}
    }
    Ok(())
}

async fn suppress(
    conn: &mut PgConnection,
    email: &str,
    reason: &str,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    sqlx::query_scalar::<_, i32>("select app.notify_set_suppressed($1::citext, $2, $3)")
        .bind(email)
        .bind(reason)
        .bind(now)
        .fetch_one(conn)
        .await?;
    Ok(())
}

async fn event(
    conn: &mut PgConnection,
    message_id: &str,
    kind: &str,
    code: Option<&str>,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    sqlx::query_scalar::<_, bool>("select app.notify_apply_provider_event('ses', $1, $2, $3, $4)")
        .bind((!message_id.is_empty()).then_some(message_id))
        .bind(kind)
        .bind(code)
        .bind(now)
        .fetch_one(conn)
        .await?;
    Ok(())
}
