//! Meta's WhatsApp Cloud API webhook (D16): the signature, message statuses, and inbound
//! replies (STOP opt-out, everything else forwarded to the studio).

use chrono::{DateTime, Utc};
use hmac::{Hmac, Mac};
use serde_json::{Value, json};
use sha2::Sha256;
use sqlx::PgConnection;

use super::WebhookError;

/// `X-Hub-Signature-256: sha256=<hex HMAC-SHA256 of the raw body, key = app secret>`,
/// compared in constant time. A missing header, an empty secret or a malformed value fails.
pub fn verify_signature(body: &[u8], header: Option<&str>, app_secret: &[u8]) -> bool {
    if app_secret.is_empty() {
        return false;
    }
    let Some(hex) = header.and_then(|h| h.trim().strip_prefix("sha256=")) else {
        return false;
    };
    let Some(given) = unhex(hex) else {
        return false;
    };
    let Ok(mut mac) = Hmac::<Sha256>::new_from_slice(app_secret) else {
        return false;
    };
    mac.update(body);
    // `verify_slice` compares in constant time.
    mac.verify_slice(&given).is_ok()
}

fn unhex(s: &str) -> Option<Vec<u8>> {
    if !s.len().is_multiple_of(2) || !s.is_ascii() {
        return None;
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok())
        .collect()
}

/// What Meta reports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MetaEvent {
    /// A message of ours: `sent`, `delivered`, `read` or `failed` (with Meta's error code).
    Status {
        message_id: String,
        status: String,
        error_code: Option<i64>,
    },
    /// A person's reply. `from_e164` is `+<digits>`.
    Inbound {
        message_id: String,
        from_e164: String,
        text: String,
    },
}

/// The events in a webhook body. Unknown shapes and fields are ignored; a body that is not
/// JSON is an error.
pub fn parse(body: &[u8]) -> Result<Vec<MetaEvent>, WebhookError> {
    let v: Value = serde_json::from_slice(body).map_err(|_| WebhookError::Malformed("not json"))?;
    let mut out = vec![];
    let entries = v.get("entry").and_then(Value::as_array);
    for entry in entries.into_iter().flatten() {
        for change in entry
            .get("changes")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let Some(value) = change.get("value") else {
                continue;
            };
            for s in value
                .get("statuses")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                let (Some(id), Some(status)) = (
                    s.get("id").and_then(Value::as_str),
                    s.get("status").and_then(Value::as_str),
                ) else {
                    continue;
                };
                out.push(MetaEvent::Status {
                    message_id: id.to_string(),
                    status: status.to_ascii_lowercase(),
                    error_code: s
                        .get("errors")
                        .and_then(Value::as_array)
                        .and_then(|e| e.first())
                        .and_then(|e| e.get("code"))
                        .and_then(Value::as_i64),
                });
            }
            for m in value
                .get("messages")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                let (Some(id), Some(from)) = (
                    m.get("id").and_then(Value::as_str),
                    m.get("from").and_then(Value::as_str),
                ) else {
                    continue;
                };
                let digits: String = from.chars().filter(char::is_ascii_digit).collect();
                if digits.is_empty() {
                    continue;
                }
                // Buttons and quick replies carry their text elsewhere; pictures and the like
                // have none: the studio is told a message came and can look in WhatsApp.
                let text = m
                    .get("text")
                    .and_then(|t| t.get("body"))
                    .or_else(|| m.get("button").and_then(|b| b.get("text")))
                    .and_then(Value::as_str)
                    .map_or_else(
                        || {
                            format!(
                                "(a {} message)",
                                m.get("type").and_then(Value::as_str).unwrap_or("non-text")
                            )
                        },
                        // NUL and the other C0 controls (tab and line breaks kept) never
                        // reach the database: Postgres cannot store NUL in text (Plan 8 H6).
                        |t| {
                            t.chars()
                                .filter(|c| *c >= ' ' || matches!(c, '\t' | '\n' | '\r'))
                                .collect()
                        },
                    );
                out.push(MetaEvent::Inbound {
                    message_id: id.to_string(),
                    from_e164: format!("+{digits}"),
                    text,
                });
            }
        }
    }
    Ok(out)
}

/// What a reply carries beyond its text, for the sales side (lane D): its kind, the media a
/// picture or document came with, and when the person sent it. [`parse`] is unchanged: it gives
/// the studio the line it has always had.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InboundDetail {
    pub message_id: String,
    /// Meta's message type: `text`, `button`, `image`, `document`, `audio`, `video`, `sticker`, ...
    pub kind: String,
    /// The caption of a picture, video or document.
    pub caption: Option<String>,
    pub media_id: Option<String>,
    pub mime_type: Option<String>,
    pub file_name: Option<String>,
    /// Unix seconds, as Meta sends them.
    pub timestamp: Option<i64>,
}

/// The details of every incoming message in a webhook body, in order. A body that is not JSON
/// gives none ([`parse`] reports that error).
pub fn parse_details(body: &[u8]) -> Vec<InboundDetail> {
    let Ok(v) = serde_json::from_slice::<Value>(body) else {
        return vec![];
    };
    let clean = |t: &str| -> String {
        t.chars()
            .filter(|c| *c >= ' ' || matches!(*c, '\t' | '\n' | '\r'))
            .collect()
    };
    let mut out = vec![];
    for entry in v
        .get("entry")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        for change in entry
            .get("changes")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let messages = change
                .get("value")
                .and_then(|v| v.get("messages"))
                .and_then(Value::as_array);
            for m in messages.into_iter().flatten() {
                let Some(id) = m.get("id").and_then(Value::as_str) else {
                    continue;
                };
                let kind = m.get("type").and_then(Value::as_str).unwrap_or("text");
                let media = m.get(kind).filter(|_| {
                    matches!(kind, "image" | "document" | "audio" | "video" | "sticker")
                });
                out.push(InboundDetail {
                    message_id: id.to_string(),
                    kind: kind.to_string(),
                    caption: media
                        .and_then(|x| x.get("caption"))
                        .and_then(Value::as_str)
                        .map(clean),
                    media_id: media
                        .and_then(|x| x.get("id"))
                        .and_then(Value::as_str)
                        .map(str::to_string),
                    mime_type: media
                        .and_then(|x| x.get("mime_type"))
                        .and_then(Value::as_str)
                        .map(str::to_string),
                    file_name: media
                        .and_then(|x| x.get("filename"))
                        .and_then(Value::as_str)
                        .map(clean),
                    timestamp: m
                        .get("timestamp")
                        .and_then(|t| t.as_str().and_then(|s| s.parse().ok()).or(t.as_i64())),
                });
            }
        }
    }
    out
}

/// A STOP reply (D6, NOTIFY-6): the text, ignoring case and punctuation and extra spaces, is
/// one of "stop", "stop all", "unsubscribe", "opt out" or "optout", or plainly asks for no more
/// messages ("stop messaging me"), with or without polite words around it ("stop please",
/// "please stop, thank you"). Anything longer is an ordinary reply the studio reads, also when it
/// contains "stop". "Cancel", "end" and "quit" alone are ordinary replies a person reads (owner,
/// B7 of 24 Dec: a lead may say "Cancel" about a meeting).
pub fn is_stop(text: &str) -> bool {
    let normal: String = text
        .chars()
        .map(|c| {
            if c.is_alphanumeric() {
                c.to_lowercase().collect::<String>()
            } else {
                " ".to_string()
            }
        })
        .collect();
    let text = format!(
        " {} ",
        normal.split_whitespace().collect::<Vec<_>>().join(" ")
    )
    .replace(" thank you ", " ");
    let words: Vec<&str> = text
        .split_whitespace()
        .filter(|w| !matches!(*w, "please" | "pls" | "plz" | "kindly" | "thanks" | "thx"))
        .collect();
    matches!(
        words.join(" ").as_str(),
        "stop"
            | "stop all"
            | "stop it"
            | "stop messages"
            | "stop messaging"
            | "stop messaging me"
            | "stop sending messages"
            | "stop sending me messages"
            | "stop these messages"
            | "unsubscribe"
            | "unsubscribe me"
            | "opt out"
            | "opt me out"
            | "optout"
    )
}

/// The most of a reply the studio is shown.
pub const MAX_REPLY_CHARS: usize = 1000;

/// Apply a delivery status of a portal send. Answers whether the status belonged to one of the
/// notifier's sends (the sales side asks, to tell its own messages apart).
pub async fn apply_status(
    conn: &mut PgConnection,
    message_id: &str,
    status: &str,
    error_code: Option<i64>,
    now: DateTime<Utc>,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar::<_, bool>("select app.notify_apply_provider_event('meta', $1, $2, $3, $4)")
        .bind(message_id)
        .bind(status)
        .bind(error_code.map(|c| c.to_string()))
        .bind(now)
        .fetch_one(conn)
        .await
}

/// Apply an event on an `xp_app` connection (the definer functions of 0028):
/// - status `sent`/`delivered`/`read` update the send; `failed` ends it as failed (the
///   notifier then creates the email fallback, [`super::fallback_failed_whatsapp`]); error
///   131026 (undeliverable) also marks the number unreachable for 30 days;
/// - a STOP reply opts the person out and appends `stop_received` to their consent history;
///   no reply is sent;
/// - any other reply becomes an outbox row (`whatsapp.inbound`) the notifier forwards.
pub async fn apply_meta(
    conn: &mut PgConnection,
    e: &MetaEvent,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    match e {
        MetaEvent::Status {
            message_id,
            status,
            error_code,
        } => {
            if !matches!(status.as_str(), "sent" | "delivered" | "read" | "failed") {
                return Ok(());
            }
            apply_status(conn, message_id, status, *error_code, now).await?;
        }
        MetaEvent::Inbound {
            message_id,
            from_e164,
            text,
        } => {
            if is_stop(text) {
                sqlx::query_scalar::<_, i32>("select app.notify_whatsapp_event($1, 'stop', $2)")
                    .bind(from_e164)
                    .bind(now)
                    .fetch_one(conn)
                    .await?;
            } else {
                let text: String = text.chars().take(MAX_REPLY_CHARS).collect();
                sqlx::query_scalar::<_, bool>(
                    "select app.notify_apply_provider_event('meta', $1, 'inbound', null, $2, $3)",
                )
                .bind(message_id)
                .bind(now)
                .bind(json!({"from": from_e164, "text": text}))
                .fetch_one(conn)
                .await?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn details_read_media_and_time() {
        let body = json!({"entry": [{"changes": [{"value": {"messages": [
            {"from": "919800000010", "id": "wamid.P", "type": "image", "timestamp": "1700000000",
             "image": {"id": "MEDIA1", "mime_type": "image/jpeg", "caption": "the set"}},
            {"from": "919800000010", "id": "wamid.D", "type": "document",
             "document": {"id": "MEDIA2", "mime_type": "application/pdf", "filename": "brief.pdf"}},
            {"from": "919800000010", "id": "wamid.T", "type": "text", "text": {"body": "hi"}}
        ]}}]}]})
        .to_string();
        let d = parse_details(body.as_bytes());
        assert_eq!(d.len(), 3);
        assert_eq!(d[0].media_id.as_deref(), Some("MEDIA1"));
        assert_eq!(d[0].caption.as_deref(), Some("the set"));
        assert_eq!(d[0].timestamp, Some(1_700_000_000));
        assert_eq!(d[1].file_name.as_deref(), Some("brief.pdf"));
        assert_eq!(d[2].kind, "text");
        assert!(d[2].media_id.is_none());
        assert!(parse_details(b"not json").is_empty());
    }

    #[test]
    fn stop_words_opt_out_and_ordinary_replies_do_not() {
        for yes in [
            "STOP",
            "stop.",
            "Please stop",
            "unsubscribe",
            "Stop messaging me",
        ] {
            assert!(is_stop(yes), "{yes}");
        }
        // Owner, B7 (24 Dec): only STOP and UNSUBSCRIBE act alone; these reach a person.
        for no in [
            "please stop calling me about the brochure",
            "hello",
            "Stop by tomorrow?",
            "Cancel",
            "cancel.",
            "END",
            "quit",
            "please cancel",
        ] {
            assert!(!is_stop(no), "{no}");
        }
    }
}
