//! SES bounce, complaint and delivery events, delivered by SNS (D15).
//!
//! [`verify`] accepts a message only when it names our topic and its signature checks out
//! against the certificate it points to (SignatureVersion 1 = SHA1, 2 = SHA256; the
//! certificate URL must be `https://sns.<region>.amazonaws.com/….pem`; certificates are cached
//! for 24 hours). Anything else is [`WebhookError::Forged`] and nothing is done.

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

/// The real fetcher: HTTPS GET with a short timeout, no redirects, a size limit and a 24 h
/// cache.
pub struct HttpCertFetcher {
    client: reqwest::Client,
    cache: Mutex<HashMap<String, (Instant, String)>>,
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
        }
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
        let pem = String::from_utf8(bytes.to_vec())
            .map_err(|_| WebhookError::Certificate("not text".into()))?;
        self.cache
            .lock()
            .expect("cache lock")
            .insert(url.to_string(), (Instant::now(), pem.clone()));
        Ok(pem)
    }
}

/// `https://sns.<region>.amazonaws.com[.cn]/…`: the only hosts SNS certificates and
/// subscription URLs may come from. No port, no user info, no other host.
pub fn sns_url_ok(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if host.is_empty() || host.contains(['@', ':', '\\']) {
        return false;
    }
    let Some(host) = host.strip_prefix("sns.") else {
        return false;
    };
    let region = host
        .strip_suffix(".amazonaws.com")
        .or_else(|| host.strip_suffix(".amazonaws.com.cn"));
    matches!(region, Some(r) if !r.is_empty()
        && r.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'))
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

/// Verify an SNS message body for `topic_arn`.
pub async fn verify(
    body: &[u8],
    topic_arn: &str,
    certs: &dyn CertFetcher,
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
    let cert_url = field(&v, "SigningCertURL")?;
    if !sns_url_ok(cert_url) || !cert_url.ends_with(".pem") || cert_url.contains(['?', '#']) {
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
            if !sns_url_ok(url) {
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
pub async fn confirm(subscribe_url: &str) -> Result<(), WebhookError> {
    if !sns_url_ok(subscribe_url) {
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
