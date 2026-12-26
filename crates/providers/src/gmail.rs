//! Gmail for the sales CRM (lane E): a rep's own mailbox, through Google's REST API with that
//! rep's access token. [`HttpGmail`] talks to Google; [`FakeMailbox`] stands in for it.
//!
//! Only what the CRM needs: send, the changes since a history marker, a bounded search, one
//! message, and the mailbox's address. Errors never carry a token or a message body.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

use async_trait::async_trait;
use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE, URL_SAFE_NO_PAD};
use chrono::{DateTime, TimeZone, Utc};
use domain::sales::google::{links, mail as mail_rules};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::google_oauth::fake_token_email;

/// Gmail's API root for the token's own mailbox.
pub const API: &str = "https://gmail.googleapis.com/gmail/v1/users/me";
/// Gmail's upload root: a mail larger than [`PLAIN_SEND_MAX`] (a template's files: the brochure
/// PDF) is sent there, as an upload of up to 35 MB, not inside a JSON body.
pub const UPLOAD_API: &str = "https://gmail.googleapis.com/upload/gmail/v1/users/me";
/// The largest message sent through the plain endpoint (base64 in JSON).
const PLAIN_SEND_MAX: usize = 3 * 1024 * 1024;
const UPLOAD_BOUNDARY: &str = "=_xp_gmail_upload_boundary";
const HTTP_TIMEOUT: Duration = Duration::from_secs(30);
/// An upload of a few tens of megabytes from a small server.
const UPLOAD_TIMEOUT: Duration = Duration::from_secs(180);
const MAX_RESPONSE_BYTES: usize = 8 * 1024 * 1024;
/// History pages read in one check (500 changes each). More waiting: the next check reads on
/// from the last record read (round 2, 5.4).
pub const MAX_HISTORY_PAGES: usize = 10;

/// A file sent with a mail.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutAttachment {
    pub file_name: String,
    pub content_type: String,
    pub data: Vec<u8>,
}

/// A mail to send from the rep's own address.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutMail {
    pub from_name: String,
    pub from_addr: String,
    pub to: Vec<String>,
    pub subject: String,
    pub body_text: String,
    /// Gmail's thread id, to keep a reply in its conversation.
    pub thread_id: Option<String>,
    /// The RFC 5322 `Message-ID` of the message replied to.
    pub in_reply_to: Option<String>,
    pub attachments: Vec<OutAttachment>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SentMail {
    pub id: String,
    pub thread_id: String,
}

/// Messages added since a history marker, and the new marker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Changes {
    pub history_id: String,
    pub message_ids: Vec<String>,
    /// One per message: the history marker to read on from once that message and every one
    /// before it are handled (a check that stops part way saves it, and loses nothing).
    pub resume_marks: Vec<String>,
    /// The listing stopped at the caller's deadline before every page was read (round 6, 3.2):
    /// `history_id` is then the last record read, so the next check reads on from there.
    pub stopped_early: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MsgRef {
    pub id: String,
    pub thread_id: String,
}

/// One message as the CRM reads it. Addresses are lower case.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct InMail {
    pub id: String,
    pub thread_id: String,
    pub from_addr: String,
    pub from_name: Option<String>,
    pub to: Vec<String>,
    pub cc: Vec<String>,
    pub subject: String,
    pub at: DateTime<Utc>,
    pub snippet: String,
    pub body_text: String,
    pub has_attachments: bool,
    pub rfc_message_id: Option<String>,
    /// `X-Failed-Recipients` (bounces).
    pub failed_recipients: Vec<String>,
    /// `Content-Type: multipart/report` (delivery reports).
    pub is_report: bool,
    /// Gmail's `labelIds` (`INBOX`, `SENT`, `DRAFT`, ...).
    pub labels: Vec<String>,
    /// The Message-IDs it refers to: `In-Reply-To`, `References`, and a delivery report's copy
    /// of the original's `Message-ID` (round 4, 6.3: a bounce counts only for our own mail).
    pub references: Vec<String>,
    /// A delivery report's `message/delivery-status` text (`Action:`, `Status:`), else empty.
    pub delivery_status: String,
    /// An automatic reply (`Auto-Submitted` other than `no`, `X-Autoreply`, `X-Autorespond`):
    /// an out-of-office note is kept in the thread but raises no "Replied" (round 4, 6.6).
    pub auto_submitted: bool,
}

/// Labels a message is read again for when they come off it: a draft that was sent, mail moved
/// out of spam ("Not spam") or back from the trash. History lists those as a label change, not
/// as an added message (round 2, 5.1 and 5.2).
pub const UNSENT_LABELS: [&str; 3] = ["DRAFT", "TRASH", "SPAM"];

impl InMail {
    fn has_label(&self, label: &str) -> bool {
        self.labels.iter().any(|l| l.eq_ignore_ascii_case(label))
    }

    /// A draft (Gmail lists every saved draft as an added message, from the rep to the lead):
    /// never "Email sent", never a reply.
    pub fn is_draft(&self) -> bool {
        self.has_label("DRAFT")
    }

    /// In the spam folder.
    pub fn is_spam(&self) -> bool {
        self.has_label("SPAM")
    }

    /// In the trash.
    pub fn is_trash(&self) -> bool {
        self.has_label("TRASH")
    }

    /// A draft, or in the trash or spam ([`UNSENT_LABELS`]).
    pub fn is_unsent(&self) -> bool {
        self.is_draft() || self.is_spam() || self.is_trash()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Profile {
    pub email: String,
    pub history_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MailError {
    /// The token is no good (revoked, expired): the rep must reconnect.
    #[error("gmail refused the token")]
    Unauthorized,
    /// The history marker is too old; read a bounded search instead.
    #[error("history marker expired")]
    HistoryExpired,
    #[error("not found")]
    NotFound,
    #[error("gmail unavailable: {0}")]
    Unavailable(String),
    #[error("gmail rejected the request: {0}")]
    Rejected(String),
    /// The message is larger than Gmail takes (`413`).
    #[error("gmail refused the message as too large")]
    TooLarge,
}

/// How [`MailError::Unavailable`] reads for Gmail's daily or sending limit (round 6, 3.5).
pub const MAIL_LIMIT: &str = "mail limit";

impl MailError {
    /// Gmail surely did nothing: the connection never opened, or it said "too many requests"
    /// (a 429, or a 403 whose reason is a rate limit: [`rate_limited`]). Any other failure to
    /// answer may come after Gmail did it (a send that went out), so a send is not tried again
    /// then (round 2, 5.8).
    pub fn surely_not_done(&self) -> bool {
        matches!(self, MailError::Unavailable(r)
            if r == "connect" || r == "status 429" || r == MAIL_LIMIT)
    }

    /// Gmail's daily or sending limit for the account is reached ([`sending_limited`]): nothing
    /// was sent, and trying again in a few minutes will not help; it resets within 24 hours
    /// (round 6, 3.5).
    pub fn limit_reached(&self) -> bool {
        matches!(self, MailError::Unavailable(r) if r == MAIL_LIMIT)
    }

    /// A `403` that is not a rate limit (a missing scope, a policy): for a message's headers, the
    /// same every time (round 6, 3.1).
    pub fn forbidden(&self) -> bool {
        matches!(self, MailError::Rejected(r) if r == "status 403")
    }

    /// This one message can never be read, however often it is asked for: larger than Gmail
    /// gives or than the portal reads, an answer that is not a message, or a `400` for its id.
    /// Anything else (a rate limit, a missing scope, an outage) is the mailbox's, not the
    /// message's: the check stops there and reads it again next time (round 3, 5.1).
    pub fn refused_for_good(&self) -> bool {
        match self {
            MailError::TooLarge => true,
            MailError::Rejected(r) => matches!(
                r.as_str(),
                "answer too large" | "unreadable message" | "unreadable answer" | "status 400"
            ),
            _ => false,
        }
    }
}

/// Google's reasons for a `403` that is a rate limit, not a refusal: try again later
/// (Gmail's error guide lists them under 403; round 3, 5.1).
const RATE_LIMIT_REASONS: [&str; 4] = [
    "rateLimitExceeded",
    "userRateLimitExceeded",
    "dailyLimitExceeded",
    "quotaExceeded",
];

/// Of [`RATE_LIMIT_REASONS`], the project's daily limit: no use trying again in a few minutes
/// (round 5, 3.8: Calendar said "busy, try again in a few minutes" for a day). Raising the
/// project's quota is the fix.
pub const QUOTA_REASONS: [&str; 1] = ["dailyLimitExceeded"];

/// Of [`RATE_LIMIT_REASONS`], one Google account's own usage limits (Calendar: "usage limits
/// exceeded", often too many invitations to outside guests): they lift by themselves within a
/// day, and other accounts are not held up; no project quota changes them (round 6, 3.4).
pub const USER_LIMIT_REASONS: [&str; 1] = ["quotaExceeded"];

/// Google's reasons in an error answer (`error.errors[].reason`, `error.details[0].reason`).
fn reasons_of(err: &Value) -> Vec<&str> {
    err.get("errors")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|e| e.get("reason").and_then(Value::as_str))
        .chain(err.pointer("/details/0/reason").and_then(Value::as_str))
        .collect()
}

/// Whether an error answer from Google says "too many requests" (`error.errors[].reason`, or
/// `error.status` `RESOURCE_EXHAUSTED`).
pub fn rate_limited(body: &[u8]) -> bool {
    let Ok(v) = serde_json::from_slice::<Value>(body) else {
        return false;
    };
    let Some(err) = v.get("error") else {
        return false;
    };
    reasons_of(err)
        .into_iter()
        .any(|r| RATE_LIMIT_REASONS.contains(&r))
        || err.get("status").and_then(Value::as_str) == Some("RESOURCE_EXHAUSTED")
}

/// Whether an error answer from Google gives one of `reasons`.
fn has_reason(body: &[u8], reasons: &[&str]) -> bool {
    let Ok(v) = serde_json::from_slice::<Value>(body) else {
        return false;
    };
    v.get("error")
        .is_some_and(|err| reasons_of(err).into_iter().any(|r| reasons.contains(&r)))
}

/// Whether an error answer from Google says the project's daily limit is reached
/// ([`QUOTA_REASONS`]), not a passing rate limit.
pub fn quota_reached(body: &[u8]) -> bool {
    has_reason(body, &QUOTA_REASONS)
}

/// Whether an error answer from Google says one account's own usage limits are reached
/// ([`USER_LIMIT_REASONS`]), not the project's (round 6, 3.4).
pub fn user_limit_reached(body: &[u8]) -> bool {
    has_reason(body, &USER_LIMIT_REASONS)
}

/// Whether a Gmail error answer says the account's daily or sending limit is reached: the
/// project's daily limit or the account's usage limit ([`QUOTA_REASONS`],
/// [`USER_LIMIT_REASONS`]), or a message about mail sending ("User-rate limit exceeded. Retry
/// after ... (Mail sending)", "Daily user sending limit exceeded"). Gmail's guide: per-user
/// limits cannot be raised, and a few minutes will not help (round 6, 3.5).
pub fn sending_limited(body: &[u8]) -> bool {
    if quota_reached(body) || user_limit_reached(body) {
        return true;
    }
    let Ok(v) = serde_json::from_slice::<Value>(body) else {
        return false;
    };
    let Some(err) = v.get("error") else {
        return false;
    };
    let messages = err
        .get("message")
        .and_then(Value::as_str)
        .into_iter()
        .chain(
            err.get("errors")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|e| e.get("message").and_then(Value::as_str)),
        );
    messages.map(str::to_lowercase).any(|m| {
        m.contains("mail sending") || m.contains("sending limit") || m.contains("sending quota")
    })
}

#[async_trait]
pub trait Mailbox: Send + Sync {
    async fn send(&self, token: &str, mail: &OutMail) -> Result<SentMail, MailError>;
    async fn changes_since(&self, token: &str, history_id: &str) -> Result<Changes, MailError>;
    /// [`Mailbox::changes_since`], reading no further page once `deadline` has passed (round 6,
    /// 3.2): what was read is given, with [`Changes::stopped_early`].
    async fn changes_since_by(
        &self,
        token: &str,
        history_id: &str,
        deadline: Option<std::time::Instant>,
    ) -> Result<Changes, MailError> {
        let _ = deadline;
        self.changes_since(token, history_id).await
    }
    async fn search(&self, token: &str, query: &str, max: u32) -> Result<Vec<MsgRef>, MailError>;
    async fn message(&self, token: &str, id: &str) -> Result<InMail, MailError>;
    /// One message's headers only (`format=metadata`): who, to whom, the subject, the labels.
    /// For a message whose full text cannot be read, so it is not lost without a trace.
    async fn message_headers(&self, token: &str, id: &str) -> Result<InMail, MailError>;
    async fn profile(&self, token: &str) -> Result<Profile, MailError>;
}

// ---------------------------------------------------------------------------------------------
// Building and reading messages
// ---------------------------------------------------------------------------------------------

/// Header text without line breaks (no header injection).
fn one_line(s: &str) -> String {
    s.chars()
        .map(|c| if c == '\r' || c == '\n' { ' ' } else { c })
        .collect::<String>()
        .trim()
        .to_string()
}

/// RFC 2047 encoded-word when the text is not plain ASCII.
fn encode_word(s: &str) -> String {
    let s = one_line(s);
    if s.chars().all(|c| c.is_ascii() && !c.is_ascii_control()) && !s.contains("=?") {
        s
    } else {
        format!("=?UTF-8?B?{}?=", STANDARD.encode(s.as_bytes()))
    }
}

fn wrap76(b64: &str) -> String {
    let mut out = String::with_capacity(b64.len() + b64.len() / 76 * 2 + 2);
    for chunk in b64.as_bytes().chunks(76) {
        out.push_str(std::str::from_utf8(chunk).expect("base64 is ascii"));
        out.push_str("\r\n");
    }
    out
}

/// A boundary that cannot occur in base64 content (`_` is not in its alphabet).
const BOUNDARY: &str = "=_xp_sales_part_boundary";
/// The same for the text and HTML forms of one body.
const ALT_BOUNDARY: &str = "=_xp_sales_alt_boundary";

/// One text part: its headers and its base64 content.
fn text_part(subtype: &str, text: &str) -> String {
    format!(
        "Content-Type: text/{subtype}; charset=UTF-8\r\nContent-Transfer-Encoding: base64\r\n\r\n{}",
        wrap76(&STANDARD.encode(text.as_bytes()))
    )
}

/// The body's headers and content. Without a link it is plain text as written; with one
/// (`[words](https://address)`, `domain::sales::google::links`) it is `multipart/alternative`:
/// the text with `words (address)`, then the HTML with the words linked.
fn body_entity(body: &str) -> String {
    if !links::has_links(body) {
        return text_part("plain", body);
    }
    format!(
        "Content-Type: multipart/alternative; boundary=\"{ALT_BOUNDARY}\"\r\n\r\n\
         --{ALT_BOUNDARY}\r\n{}--{ALT_BOUNDARY}\r\n{}--{ALT_BOUNDARY}--\r\n",
        text_part("plain", &links::plain_text(body)),
        text_part("html", &links::html(body))
    )
}

/// The RFC 5322 message for `mail` (bodies base64, UTF-8).
pub fn build_rfc822(mail: &OutMail) -> String {
    let mut h = String::new();
    let from_name = one_line(&mail.from_name);
    if from_name.is_empty() {
        h.push_str(&format!("From: <{}>\r\n", one_line(&mail.from_addr)));
    } else {
        h.push_str(&format!(
            "From: {} <{}>\r\n",
            encode_word(&from_name),
            one_line(&mail.from_addr)
        ));
    }
    let to: Vec<String> = mail
        .to
        .iter()
        .map(|a| format!("<{}>", one_line(a)))
        .collect();
    h.push_str(&format!("To: {}\r\n", to.join(", ")));
    h.push_str(&format!("Subject: {}\r\n", encode_word(&mail.subject)));
    if let Some(r) = &mail.in_reply_to {
        let r = one_line(r);
        h.push_str(&format!("In-Reply-To: {r}\r\nReferences: {r}\r\n"));
    }
    h.push_str("MIME-Version: 1.0\r\n");
    let body = body_entity(&mail.body_text);
    if mail.attachments.is_empty() {
        h.push_str(&body);
        return h;
    }
    h.push_str(&format!(
        "Content-Type: multipart/mixed; boundary=\"{BOUNDARY}\"\r\n\r\n"
    ));
    h.push_str(&format!("--{BOUNDARY}\r\n"));
    h.push_str(&body);
    for a in &mail.attachments {
        let name = encode_word(&a.file_name).replace('"', "'");
        h.push_str(&format!("--{BOUNDARY}\r\n"));
        h.push_str(&format!(
            "Content-Type: {}; name=\"{name}\"\r\n",
            one_line(&a.content_type)
        ));
        h.push_str(&format!(
            "Content-Disposition: attachment; filename=\"{name}\"\r\n"
        ));
        h.push_str("Content-Transfer-Encoding: base64\r\n\r\n");
        h.push_str(&wrap76(&STANDARD.encode(&a.data)));
    }
    h.push_str(&format!("--{BOUNDARY}--\r\n"));
    h
}

/// Gmail's multipart upload of one message (`uploadType=multipart`): the message's metadata (its
/// thread) as JSON, then the message itself. The request's content type and body.
pub fn upload_body(raw: &str, thread_id: Option<&str>) -> (String, Vec<u8>) {
    let meta = match thread_id {
        Some(t) => json!({ "threadId": t }),
        None => json!({}),
    };
    let mut body = String::with_capacity(raw.len() + 256);
    body.push_str(&format!("--{UPLOAD_BOUNDARY}\r\n"));
    body.push_str("Content-Type: application/json; charset=UTF-8\r\n\r\n");
    body.push_str(&meta.to_string());
    body.push_str(&format!("\r\n--{UPLOAD_BOUNDARY}\r\n"));
    body.push_str("Content-Type: message/rfc822\r\n\r\n");
    body.push_str(raw);
    body.push_str(&format!("\r\n--{UPLOAD_BOUNDARY}--\r\n"));
    (
        format!("multipart/related; boundary=\"{UPLOAD_BOUNDARY}\""),
        body.into_bytes(),
    )
}

/// The addresses of an address-list header (`"Name" <a@b>, c@d`), lower case.
pub fn parse_addresses(header: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let (mut cur, mut quoted, mut angle) = (String::new(), false, false);
    for c in header.chars() {
        match c {
            '"' => quoted = !quoted,
            '<' if !quoted => angle = true,
            '>' if !quoted => angle = false,
            ',' | ';' if !quoted && !angle => {
                parts.push(std::mem::take(&mut cur));
                continue;
            }
            _ => {}
        }
        cur.push(c);
    }
    parts.push(cur);
    parts
        .iter()
        .filter_map(|p| {
            let addr = match (p.rfind('<'), p.rfind('>')) {
                (Some(a), Some(b)) if a < b => &p[a + 1..b],
                _ => p.as_str(),
            };
            let addr = addr.trim().trim_matches('"').to_lowercase();
            (addr.contains('@') && !addr.contains(char::is_whitespace)).then_some(addr)
        })
        .collect()
}

/// The display name of a single-address header, if any.
fn display_name(header: &str) -> Option<String> {
    let i = header.find('<')?;
    let name = header[..i].trim().trim_matches('"').trim();
    (!name.is_empty()).then(|| name.to_string())
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Part {
    #[serde(rename = "mimeType")]
    mime_type: String,
    filename: String,
    headers: Vec<Header>,
    body: PartBody,
    parts: Vec<Part>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Header {
    name: String,
    value: String,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct PartBody {
    data: Option<String>,
    #[serde(rename = "attachmentId")]
    attachment_id: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct FullMessage {
    id: String,
    #[serde(rename = "threadId")]
    thread_id: String,
    snippet: String,
    #[serde(rename = "internalDate")]
    internal_date: Option<String>,
    #[serde(rename = "labelIds")]
    label_ids: Vec<String>,
    payload: Part,
}

fn decode_b64url(s: &str) -> Option<Vec<u8>> {
    URL_SAFE_NO_PAD
        .decode(s.trim_end_matches('='))
        .or_else(|_| URL_SAFE.decode(s))
        .ok()
}

fn find_text(part: &Part, mime: &str) -> Option<String> {
    if part.mime_type.eq_ignore_ascii_case(mime) && part.filename.is_empty() {
        let data = part.body.data.as_deref()?;
        return decode_b64url(data).map(|b| String::from_utf8_lossy(&b).into_owned());
    }
    part.parts.iter().find_map(|p| find_text(p, mime))
}

fn has_files(part: &Part) -> bool {
    (!part.filename.is_empty() && part.body.attachment_id.is_some())
        || part.parts.iter().any(has_files)
}

/// Text of an HTML body: tags removed, entities for the common few, blank runs collapsed.
fn html_to_text(html: &str) -> String {
    let mut out = String::new();
    let mut in_tag = false;
    for c in html.chars() {
        match c {
            '<' => in_tag = true,
            '>' => {
                in_tag = false;
                out.push(' ');
            }
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    let out = out
        .replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'");
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// One header's value in header text (`Name: value`, folded lines joined).
fn header_in_text(text: &str, name: &str) -> Option<String> {
    let mut lines = text.lines();
    while let Some(line) = lines.next() {
        let Some((k, v)) = line.split_once(':') else {
            continue;
        };
        if !k.trim().eq_ignore_ascii_case(name) || k.starts_with([' ', '\t']) {
            continue;
        }
        let mut value = v.trim().to_string();
        for more in lines.by_ref() {
            if !more.starts_with([' ', '\t']) {
                break;
            }
            value.push(' ');
            value.push_str(more.trim());
        }
        return Some(value.trim().to_string());
    }
    None
}

/// What a delivery report carries beyond its text: the `message/delivery-status` part's text,
/// and the original message's `Message-ID` (from a `text/rfc822-headers` or `message/rfc822`
/// part, whose headers Gmail gives as the part's data or as its own parts' headers).
fn report_parts(part: &Part, status: &mut String, ids: &mut Vec<String>, original: bool) {
    let mime = part.mime_type.to_ascii_lowercase();
    let data = || {
        part.body
            .data
            .as_deref()
            .and_then(decode_b64url)
            .map(|b| String::from_utf8_lossy(&b).into_owned())
    };
    match mime.as_str() {
        "message/delivery-status" => {
            if let Some(t) = data() {
                status.push_str(&no_nul(&t));
                status.push('\n');
            }
        }
        "text/rfc822-headers" | "message/rfc822" => {
            if let Some(id) = data().and_then(|t| header_in_text(&t, "Message-ID")) {
                ids.extend(mail_rules::message_ids(&id));
            }
        }
        _ => {}
    }
    if original {
        for h in &part.headers {
            if h.name.eq_ignore_ascii_case("Message-ID") {
                ids.extend(mail_rules::message_ids(&h.value));
            }
        }
    }
    let inside = original || mime == "message/rfc822";
    for p in &part.parts {
        report_parts(p, status, ids, inside);
    }
}

/// Text without NUL: Postgres cannot store it, and one such message stopped a rep's mail check
/// for good (round 2, 5.3).
fn no_nul(s: &str) -> String {
    s.replace('\0', "")
}

/// Read Gmail's `format=full` answer. NUL never survives into a field.
pub fn parse_message(body: &[u8]) -> Result<InMail, MailError> {
    let m: FullMessage = serde_json::from_slice(body)
        .map_err(|_| MailError::Rejected("unreadable message".into()))?;
    let headers: Vec<(String, String)> = m
        .payload
        .headers
        .iter()
        .map(|h| (h.name.clone(), no_nul(&h.value)))
        .collect();
    let header = |name: &str| {
        headers
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    };
    let from = header("From").unwrap_or_default();
    let at = m
        .internal_date
        .as_deref()
        .and_then(|d| d.parse::<i64>().ok())
        .and_then(|ms| Utc.timestamp_millis_opt(ms).single())
        .unwrap_or_else(|| Utc.timestamp_opt(0, 0).unwrap());
    let mut references: Vec<String> = Vec::new();
    for name in ["In-Reply-To", "References"] {
        references.extend(mail_rules::message_ids(header(name).unwrap_or_default()));
    }
    let mut delivery_status = String::new();
    for p in &m.payload.parts {
        report_parts(p, &mut delivery_status, &mut references, false);
    }
    let mut seen: Vec<String> = Vec::new();
    references.retain(|r| {
        let new = !seen.contains(r);
        seen.push(r.clone());
        new
    });
    let auto_submitted = header("Auto-Submitted")
        .is_some_and(|v| !v.trim().eq_ignore_ascii_case("no") && !v.trim().is_empty())
        || header("X-Autoreply").is_some()
        || header("X-Autorespond").is_some();
    let body_text = find_text(&m.payload, "text/plain")
        .or_else(|| find_text(&m.payload, "text/html").map(|h| html_to_text(&h)))
        .map(|t| no_nul(&t))
        .unwrap_or_default();
    Ok(InMail {
        id: m.id.clone(),
        thread_id: m.thread_id.clone(),
        from_addr: parse_addresses(from).into_iter().next().unwrap_or_default(),
        from_name: display_name(from),
        to: parse_addresses(header("To").unwrap_or_default()),
        cc: parse_addresses(header("Cc").unwrap_or_default()),
        subject: header("Subject").unwrap_or_default().to_string(),
        at,
        snippet: no_nul(&m.snippet),
        body_text,
        has_attachments: has_files(&m.payload),
        rfc_message_id: header("Message-ID")
            .or_else(|| header("Message-Id"))
            .map(str::to_string),
        failed_recipients: parse_addresses(header("X-Failed-Recipients").unwrap_or_default()),
        is_report: m.payload.mime_type.eq_ignore_ascii_case("multipart/report"),
        labels: m.label_ids.clone(),
        references,
        delivery_status,
        auto_submitted,
    })
}

// ---------------------------------------------------------------------------------------------
// The real client
// ---------------------------------------------------------------------------------------------

pub struct HttpGmail {
    http: reqwest::Client,
    api: String,
    upload_api: String,
}

impl HttpGmail {
    pub fn new() -> Result<Self, MailError> {
        Self::with_base(API, UPLOAD_API)
    }

    /// Other addresses for [`API`] and [`UPLOAD_API`] (a local stub in tests).
    pub fn with_base(api: &str, upload_api: &str) -> Result<Self, MailError> {
        let http = reqwest::Client::builder()
            .timeout(HTTP_TIMEOUT)
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|_| MailError::Unavailable("client".into()))?;
        Ok(Self {
            http,
            api: api.trim_end_matches('/').to_string(),
            upload_api: upload_api.trim_end_matches('/').to_string(),
        })
    }

    async fn call(&self, req: reqwest::RequestBuilder) -> Result<Vec<u8>, MailError> {
        // A connection that never opened reached nothing; anything else may have.
        let res = req.send().await.map_err(|e| {
            MailError::Unavailable(if e.is_connect() { "connect" } else { "network" }.into())
        })?;
        let status = res.status().as_u16();
        let body = res
            .bytes()
            .await
            .map_err(|_| MailError::Unavailable("network".into()))?;
        match status {
            200..=299 if body.len() <= MAX_RESPONSE_BYTES => Ok(body.to_vec()),
            200..=299 => Err(MailError::Rejected("answer too large".into())),
            401 => Err(MailError::Unauthorized),
            404 => Err(MailError::NotFound),
            413 => Err(MailError::TooLarge),
            // The account's daily or sending limit: nothing went, and a few minutes will not
            // help (round 6, 3.5). It read as "Gmail did not answer, try again".
            403 | 429 if sending_limited(&body) => Err(MailError::Unavailable(MAIL_LIMIT.into())),
            429 | 500.. => Err(MailError::Unavailable(format!("status {status}"))),
            // A rate limit Google answers with 403: "too many requests", tried again later. It
            // was "refused for good", and a lead's reply was skipped for ever (round 3, 5.1).
            403 if rate_limited(&body) => Err(MailError::Unavailable("status 429".into())),
            _ => Err(MailError::Rejected(format!("status {status}"))),
        }
    }
}

fn json_of(body: &[u8]) -> Result<Value, MailError> {
    serde_json::from_slice(body).map_err(|_| MailError::Rejected("unreadable answer".into()))
}

fn str_of(v: &Value, key: &str) -> String {
    v.get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

#[async_trait]
impl Mailbox for HttpGmail {
    async fn send(&self, token: &str, mail: &OutMail) -> Result<SentMail, MailError> {
        let message = build_rfc822(mail);
        let req = if message.len() <= PLAIN_SEND_MAX {
            let raw = URL_SAFE_NO_PAD.encode(message.as_bytes());
            let mut body = json!({ "raw": raw });
            if let Some(t) = &mail.thread_id {
                body["threadId"] = json!(t);
            }
            self.http
                .post(format!("{}/messages/send", self.api))
                .bearer_auth(token)
                .json(&body)
        } else {
            let (content_type, body) = upload_body(&message, mail.thread_id.as_deref());
            self.http
                .post(format!(
                    "{}/messages/send?uploadType=multipart",
                    self.upload_api
                ))
                .bearer_auth(token)
                .header(reqwest::header::CONTENT_TYPE, content_type)
                .timeout(UPLOAD_TIMEOUT)
                .body(body)
        };
        let v = json_of(&self.call(req).await?)?;
        Ok(SentMail {
            id: str_of(&v, "id"),
            thread_id: str_of(&v, "threadId"),
        })
    }

    async fn changes_since(&self, token: &str, history_id: &str) -> Result<Changes, MailError> {
        self.changes_since_by(token, history_id, None).await
    }

    async fn changes_since_by(
        &self,
        token: &str,
        history_id: &str,
        deadline: Option<std::time::Instant>,
    ) -> Result<Changes, MailError> {
        let mut ids = Vec::new();
        let mut marks: Vec<String> = Vec::new();
        let mut page: Option<String> = None;
        let mut latest = history_id.to_string();
        // The marker before the record being read: resuming from it reads that record again.
        let mut before = history_id.to_string();
        let mut stopped_early = false;
        for _ in 0..MAX_HISTORY_PAGES {
            // Out of time (round 6, 3.2): no further page; the next check reads on from the
            // last record read here.
            if deadline.is_some_and(|d| std::time::Instant::now() >= d) {
                stopped_early = true;
                break;
            }
            // Added messages, and label changes: a draft sent, mail out of spam or the trash.
            let mut q = vec![
                ("startHistoryId", history_id.to_string()),
                ("historyTypes", "messageAdded".to_string()),
                ("historyTypes", "labelRemoved".to_string()),
                ("maxResults", "500".to_string()),
            ];
            if let Some(p) = &page {
                q.push(("pageToken", p.clone()));
            }
            let res = self
                .call(
                    self.http
                        .get(format!("{}/history", self.api))
                        .bearer_auth(token)
                        .query(&q),
                )
                .await;
            let v = match res {
                Err(MailError::NotFound) => return Err(MailError::HistoryExpired),
                other => json_of(&other?)?,
            };
            latest = v
                .get("historyId")
                .and_then(Value::as_str)
                .map(str::to_string)
                .unwrap_or(latest);
            for h in v
                .get("history")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                let record = h
                    .get("id")
                    .and_then(Value::as_str)
                    .filter(|r| !r.is_empty())
                    .unwrap_or(&before)
                    .to_string();
                let mut added_here: Vec<String> = Vec::new();
                let added = h
                    .get("messagesAdded")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten();
                // A label taken off: only DRAFT, SPAM or TRASH make a message worth reading
                // again (UNREAD and the like come off all day).
                let relabelled = h
                    .get("labelsRemoved")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter(|r| {
                        r.get("labelIds")
                            .and_then(Value::as_array)
                            .into_iter()
                            .flatten()
                            .filter_map(Value::as_str)
                            .any(|l| UNSENT_LABELS.iter().any(|u| l.eq_ignore_ascii_case(u)))
                    });
                for change in added.chain(relabelled) {
                    let id = change
                        .pointer("/message/id")
                        .and_then(Value::as_str)
                        .unwrap_or_default();
                    if !id.is_empty()
                        && !ids.iter().any(|x| x == id)
                        && !added_here.iter().any(|x| x == id)
                    {
                        added_here.push(id.to_string());
                    }
                }
                let n = added_here.len();
                for (i, id) in added_here.into_iter().enumerate() {
                    ids.push(id);
                    // Past the record only once its last message is handled.
                    marks.push(if i + 1 == n {
                        record.clone()
                    } else {
                        before.clone()
                    });
                }
                before = record;
            }
            page = v
                .get("nextPageToken")
                .and_then(Value::as_str)
                .map(str::to_string);
            if page.is_none() {
                break;
            }
        }
        // Pages left unread: the next check reads on from the last record read here, never from
        // the mailbox's latest marker, which would skip everything between (round 2, 5.4).
        let history_id = if page.is_some() || stopped_early {
            before
        } else {
            latest
        };
        Ok(Changes {
            history_id,
            message_ids: ids,
            resume_marks: marks,
            stopped_early,
        })
    }

    async fn search(&self, token: &str, query: &str, max: u32) -> Result<Vec<MsgRef>, MailError> {
        let v = json_of(
            &self
                .call(
                    self.http
                        .get(format!("{}/messages", self.api))
                        .bearer_auth(token)
                        .query(&[("q", query), ("maxResults", &max.min(500).to_string())]),
                )
                .await?,
        )?;
        Ok(v.get("messages")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .map(|m| MsgRef {
                id: str_of(m, "id"),
                thread_id: str_of(m, "threadId"),
            })
            .collect())
    }

    async fn message(&self, token: &str, id: &str) -> Result<InMail, MailError> {
        let id: String = id.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
        let body = self
            .call(
                self.http
                    .get(format!("{}/messages/{id}", self.api))
                    .bearer_auth(token)
                    .query(&[("format", "full")]),
            )
            .await?;
        parse_message(&body)
    }

    async fn message_headers(&self, token: &str, id: &str) -> Result<InMail, MailError> {
        let id: String = id.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
        let body = self
            .call(
                self.http
                    .get(format!("{}/messages/{id}", self.api))
                    .bearer_auth(token)
                    .query(&[
                        ("format", "metadata"),
                        ("metadataHeaders", "From"),
                        ("metadataHeaders", "To"),
                        ("metadataHeaders", "Cc"),
                        ("metadataHeaders", "Subject"),
                        ("metadataHeaders", "Message-ID"),
                        ("metadataHeaders", "In-Reply-To"),
                        ("metadataHeaders", "References"),
                        ("metadataHeaders", "Auto-Submitted"),
                    ]),
            )
            .await?;
        parse_message(&body)
    }

    async fn profile(&self, token: &str) -> Result<Profile, MailError> {
        let v = json_of(
            &self
                .call(
                    self.http
                        .get(format!("{}/profile", self.api))
                        .bearer_auth(token),
                )
                .await?,
        )?;
        Ok(Profile {
            email: str_of(&v, "emailAddress").to_lowercase(),
            history_id: str_of(&v, "historyId"),
        })
    }
}

// ---------------------------------------------------------------------------------------------
// The fake
// ---------------------------------------------------------------------------------------------

#[derive(Default)]
struct FakeBox {
    /// (history id at which it arrived, message)
    messages: Vec<(u64, InMail)>,
    /// (history id, message id): DRAFT, SPAM or TRASH came off the message ([`FakeMailbox::relabel`]).
    relabelled: Vec<(u64, String)>,
    /// History markers below this have expired.
    floor: u64,
    unauthorized: bool,
}

#[derive(Default)]
struct FakeMailState {
    boxes: HashMap<String, FakeBox>,
    /// Access tokens used so far, and those that no longer work ([`FakeMailbox::expire_tokens_after`]).
    used_tokens: Vec<String>,
    expired_tokens: Vec<String>,
    expire_at_read: Option<usize>,
    history: u64,
    next_id: u64,
    sent: Vec<(String, OutMail)>,
    searches: Vec<String>,
    fail_sends: bool,
    /// Every send takes this long first (a large upload).
    send_delay: Option<Duration>,
    /// Gmail refuses every send as too large (`413`).
    refuse_large: bool,
    /// Every send goes out, but its answer is lost (a timeout after Gmail took it).
    lose_answers: bool,
    /// Every send goes out (and is in the mailbox) this long before Gmail answers.
    answer_delay: Option<Duration>,
    /// Every send goes out (and is in the mailbox), then waits for this gate before Gmail
    /// answers ([`FakeMailbox::hold_answers`]).
    answer_gate: Option<std::sync::Arc<tokio::sync::Notify>>,
    /// Reading these messages (full text) fails with the error, this many more times.
    failing_reads: HashMap<String, (MailError, u32)>,
    /// Every full read asked, by message id.
    reads: Vec<String>,
    /// The next send is refused with this error, before anything goes (`refuse_next_send`).
    refuse_next_send: Option<MailError>,
    /// Reading these messages' headers fails with the error, this many more times.
    failing_headers: HashMap<String, (MailError, u32)>,
    /// Every headers read asked, by message id.
    header_reads: Vec<String>,
}

/// In-memory mailboxes keyed by address. The token names its mailbox
/// ([`fake_token_email`]); an unknown token is `Unauthorized`.
#[derive(Default)]
pub struct FakeMailbox {
    state: Mutex<FakeMailState>,
}

impl FakeMailbox {
    pub fn new() -> Self {
        Self::default()
    }

    fn mailbox_of(token: &str) -> Result<String, MailError> {
        fake_token_email(token)
            .map(str::to_lowercase)
            .ok_or(MailError::Unauthorized)
    }

    fn open<'a>(s: &'a mut FakeMailState, token: &str) -> Result<&'a mut FakeBox, MailError> {
        let email = Self::mailbox_of(token)?;
        if s.expired_tokens.iter().any(|t| t == token) {
            return Err(MailError::Unauthorized);
        }
        if !s.used_tokens.iter().any(|t| t == token) {
            s.used_tokens.push(token.to_string());
        }
        let b = s.boxes.entry(email).or_default();
        if b.unauthorized {
            return Err(MailError::Unauthorized);
        }
        Ok(b)
    }

    /// Put `mail` into `mailbox` (as if it arrived). Empty `id`/`thread_id` are filled in.
    /// Returns `(id, thread_id)`.
    pub fn deliver(&self, mailbox: &str, mut mail: InMail) -> (String, String) {
        let mut s = self.state.lock().unwrap();
        s.next_id += 1;
        s.history += 1;
        if mail.id.is_empty() {
            mail.id = format!("m{}", s.next_id);
        }
        if mail.thread_id.is_empty() {
            mail.thread_id = format!("t{}", s.next_id);
        }
        if mail.rfc_message_id.is_none() {
            mail.rfc_message_id = Some(format!("<{}@fake.mail>", mail.id));
        }
        let h = s.history;
        let ids = (mail.id.clone(), mail.thread_id.clone());
        s.boxes
            .entry(mailbox.to_lowercase())
            .or_default()
            .messages
            .push((h, mail));
        ids
    }

    /// Every mail sent, with the mailbox it went from.
    pub fn sent(&self) -> Vec<(String, OutMail)> {
        self.state.lock().unwrap().sent.clone()
    }

    /// Every search query asked.
    pub fn searches(&self) -> Vec<String> {
        self.state.lock().unwrap().searches.clone()
    }

    /// The mailbox's history markers so far are no longer accepted.
    pub fn expire_history(&self, mailbox: &str) {
        let mut s = self.state.lock().unwrap();
        let h = s.history + 1;
        s.boxes.entry(mailbox.to_lowercase()).or_default().floor = h;
    }

    /// Google refuses every token of this mailbox.
    pub fn revoke_access(&self, mailbox: &str) {
        self.state
            .lock()
            .unwrap()
            .boxes
            .entry(mailbox.to_lowercase())
            .or_default()
            .unauthorized = true;
    }

    /// Sends fail as if Gmail were down (the connection never opens: nothing went).
    pub fn fail_sends(&self, on: bool) {
        self.state.lock().unwrap().fail_sends = on;
    }

    /// Every send is in the mailbox at once, but Gmail answers `d` later (a slow answer, while
    /// the mailbox check may already read it); `None` answers at once.
    pub fn delay_answers(&self, d: Option<Duration>) {
        self.state.lock().unwrap().answer_delay = d;
    }

    /// Every send goes out, but Gmail's answer is lost (`Unavailable("network")`).
    pub fn lose_send_answers(&self, on: bool) {
        self.state.lock().unwrap().lose_answers = on;
    }

    /// The message's labels become `labels`, as Gmail web does when a draft is sent or mail is
    /// marked "Not spam". History lists it again when DRAFT, SPAM or TRASH came off.
    pub fn relabel(&self, mailbox: &str, id: &str, labels: &[&str]) {
        let mut s = self.state.lock().unwrap();
        s.history += 1;
        let h = s.history;
        let b = s.boxes.entry(mailbox.to_lowercase()).or_default();
        let Some((_, m)) = b.messages.iter_mut().find(|(_, m)| m.id == id) else {
            return;
        };
        let now: Vec<String> = labels.iter().map(|l| l.to_string()).collect();
        let removed = m.labels.iter().any(|l| {
            UNSENT_LABELS.iter().any(|u| l.eq_ignore_ascii_case(u))
                && !now.iter().any(|n| n.eq_ignore_ascii_case(l))
        });
        m.labels = now;
        if removed {
            b.relabelled.push((h, id.to_string()));
        }
    }

    /// Every send is in the mailbox at once, but Gmail answers only once `gate` is notified (a
    /// slow answer the test releases when it wants); `None` answers at once.
    pub fn hold_answers(&self, gate: Option<std::sync::Arc<tokio::sync::Notify>>) {
        self.state.lock().unwrap().answer_gate = gate;
    }

    /// Reading message `id` (its full text) fails with `error` the next `times` times
    /// (`u32::MAX`: always). Its headers can still be read.
    pub fn fail_reads(&self, id: &str, error: MailError, times: u32) {
        self.state
            .lock()
            .unwrap()
            .failing_reads
            .insert(id.to_string(), (error, times));
    }

    /// Every full read asked so far, by message id.
    pub fn reads(&self) -> Vec<String> {
        self.state.lock().unwrap().reads.clone()
    }

    /// Reading message `id`'s headers fails with `error` the next `times` times (`u32::MAX`:
    /// always): a Gmail outage that takes the headers call too (round 5, 3.1).
    pub fn fail_header_reads(&self, id: &str, error: MailError, times: u32) {
        self.state
            .lock()
            .unwrap()
            .failing_headers
            .insert(id.to_string(), (error, times));
    }

    /// Every headers read asked so far, by message id.
    pub fn header_reads(&self) -> Vec<String> {
        self.state.lock().unwrap().header_reads.clone()
    }

    /// Every access token used so far stops working once `reads` more full reads have been
    /// answered (an hour's token running out part way through a check); a newly refreshed one
    /// works (round 4, 6.1).
    pub fn expire_tokens_after(&self, reads: usize) {
        let mut s = self.state.lock().unwrap();
        s.expire_at_read = Some(s.reads.len() + reads);
    }

    /// The next send is refused with `error` and nothing goes: a `401` for an access token Google
    /// dropped before its time, say (round 5, 3.7). Later sends go as usual.
    pub fn refuse_next_send(&self, error: MailError) {
        self.state.lock().unwrap().refuse_next_send = Some(error);
    }

    /// Every send waits `d` before Gmail answers (a large upload); `None` answers at once.
    pub fn delay_sends(&self, d: Option<Duration>) {
        self.state.lock().unwrap().send_delay = d;
    }

    /// Gmail refuses every send as too large, as its upload endpoint does past 35 MB.
    pub fn refuse_large(&self, on: bool) {
        self.state.lock().unwrap().refuse_large = on;
    }

    /// Empty every mailbox (a browser test's fresh world). The history and id counters keep
    /// counting, so nothing from before is ever named again.
    pub fn forget_all(&self) {
        let mut s = self.state.lock().unwrap();
        let (history, next_id) = (s.history, s.next_id);
        *s = FakeMailState {
            history,
            next_id,
            ..FakeMailState::default()
        };
    }
}

#[async_trait]
impl Mailbox for FakeMailbox {
    async fn send(&self, token: &str, mail: &OutMail) -> Result<SentMail, MailError> {
        let email = Self::mailbox_of(token)?;
        let delay = self.state.lock().unwrap().send_delay;
        if let Some(d) = delay {
            tokio::time::sleep(d).await;
        }
        {
            let mut s = self.state.lock().unwrap();
            Self::open(&mut s, token)?;
            if let Some(e) = s.refuse_next_send.take() {
                return Err(e);
            }
            if s.fail_sends {
                return Err(MailError::Unavailable("connect".into()));
            }
            if s.refuse_large {
                return Err(MailError::TooLarge);
            }
        }
        let lose = self.state.lock().unwrap().lose_answers;
        let (id, thread_id) = self.deliver(
            &email,
            InMail {
                thread_id: mail.thread_id.clone().unwrap_or_default(),
                from_addr: mail.from_addr.to_lowercase(),
                from_name: Some(mail.from_name.clone()),
                to: mail.to.iter().map(|a| a.to_lowercase()).collect(),
                subject: mail.subject.clone(),
                snippet: mail.body_text.chars().take(100).collect(),
                body_text: mail.body_text.clone(),
                has_attachments: !mail.attachments.is_empty(),
                labels: vec!["SENT".into()],
                ..InMail::default()
            },
        );
        // Listed as sent once it is in the mailbox, so a test that waits for it can read it there.
        self.state
            .lock()
            .unwrap()
            .sent
            .push((email.clone(), mail.clone()));
        if lose {
            return Err(MailError::Unavailable("network".into()));
        }
        let answer_delay = self.state.lock().unwrap().answer_delay;
        if let Some(d) = answer_delay {
            tokio::time::sleep(d).await;
        }
        let gate = self.state.lock().unwrap().answer_gate.clone();
        if let Some(g) = gate {
            g.notified().await;
        }
        Ok(SentMail { id, thread_id })
    }

    async fn changes_since(&self, token: &str, history_id: &str) -> Result<Changes, MailError> {
        let mut s = self.state.lock().unwrap();
        let current = s.history;
        let b = Self::open(&mut s, token)?;
        let from: u64 = history_id.parse().map_err(|_| MailError::HistoryExpired)?;
        if from < b.floor {
            return Err(MailError::HistoryExpired);
        }
        let mut added: Vec<(u64, String)> = b
            .messages
            .iter()
            .filter(|(h, _)| *h > from)
            .map(|(h, m)| (*h, m.id.clone()))
            .chain(
                b.relabelled
                    .iter()
                    .filter(|(h, _)| *h > from)
                    .map(|(h, id)| (*h, id.clone())),
            )
            .collect();
        added.sort();
        let mut seen: Vec<String> = Vec::new();
        added.retain(|(_, id)| {
            let new = !seen.contains(id);
            seen.push(id.clone());
            new
        });
        Ok(Changes {
            history_id: current.to_string(),
            resume_marks: added.iter().map(|(h, _)| h.to_string()).collect(),
            message_ids: added.into_iter().map(|(_, id)| id).collect(),
            stopped_early: false,
        })
    }

    /// The fake reads in one page, after saying whether the marker has expired: past the
    /// deadline it gives none of it, and says it stopped early.
    async fn changes_since_by(
        &self,
        token: &str,
        history_id: &str,
        deadline: Option<std::time::Instant>,
    ) -> Result<Changes, MailError> {
        let all = self.changes_since(token, history_id).await?;
        if deadline.is_some_and(|d| std::time::Instant::now() >= d) {
            return Ok(Changes {
                history_id: history_id.to_string(),
                message_ids: Vec::new(),
                resume_marks: Vec::new(),
                stopped_early: true,
            });
        }
        Ok(all)
    }

    async fn search(&self, token: &str, query: &str, max: u32) -> Result<Vec<MsgRef>, MailError> {
        let mut s = self.state.lock().unwrap();
        s.searches.push(query.to_string());
        let wanted: Vec<String> = query
            .split(|c: char| c.is_whitespace() || c == '(' || c == ')')
            .filter_map(|w| w.strip_prefix("from:").or_else(|| w.strip_prefix("to:")))
            .map(str::to_lowercase)
            .collect();
        let b = Self::open(&mut s, token)?;
        Ok(b.messages
            .iter()
            .rev()
            .map(|(_, m)| m)
            .filter(|m| {
                std::iter::once(&m.from_addr)
                    .chain(&m.to)
                    .chain(&m.cc)
                    .any(|a| wanted.contains(a))
            })
            .take(max as usize)
            .map(|m| MsgRef {
                id: m.id.clone(),
                thread_id: m.thread_id.clone(),
            })
            .collect())
    }

    async fn message(&self, token: &str, id: &str) -> Result<InMail, MailError> {
        let mut s = self.state.lock().unwrap();
        Self::open(&mut s, token)?;
        s.reads.push(id.to_string());
        if s.expire_at_read.is_some_and(|n| s.reads.len() >= n) {
            s.expire_at_read = None;
            let used = std::mem::take(&mut s.used_tokens);
            s.expired_tokens.extend(used);
        }
        if let Some((e, left)) = s.failing_reads.get_mut(id)
            && *left > 0
        {
            if *left != u32::MAX {
                *left -= 1;
            }
            return Err(e.clone());
        }
        let b = Self::open(&mut s, token)?;
        b.messages
            .iter()
            .find(|(_, m)| m.id == id)
            .map(|(_, m)| m.clone())
            .ok_or(MailError::NotFound)
    }

    async fn message_headers(&self, token: &str, id: &str) -> Result<InMail, MailError> {
        let mut s = self.state.lock().unwrap();
        Self::open(&mut s, token)?;
        s.header_reads.push(id.to_string());
        if let Some((e, left)) = s.failing_headers.get_mut(id)
            && *left > 0
        {
            if *left != u32::MAX {
                *left -= 1;
            }
            return Err(e.clone());
        }
        let b = Self::open(&mut s, token)?;
        b.messages
            .iter()
            .find(|(_, m)| m.id == id)
            .map(|(_, m)| InMail {
                snippet: String::new(),
                body_text: String::new(),
                has_attachments: false,
                ..m.clone()
            })
            .ok_or(MailError::NotFound)
    }

    async fn profile(&self, token: &str) -> Result<Profile, MailError> {
        let email = Self::mailbox_of(token)?;
        let mut s = self.state.lock().unwrap();
        let current = s.history;
        Self::open(&mut s, token)?;
        Ok(Profile {
            email,
            history_id: current.to_string(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mail() -> OutMail {
        OutMail {
            from_name: "Asha Rao".into(),
            from_addr: "asha@xperie.nz".into(),
            to: vec!["anita@brightleaf.example".into()],
            subject: "Hello\r\nBcc: evil@x".into(),
            body_text: "Hi Anita,\nThanks.".into(),
            thread_id: None,
            in_reply_to: Some("<abc@mail>".into()),
            attachments: vec![],
        }
    }

    #[test]
    fn a_message_has_its_headers_and_no_injected_ones() {
        let raw = build_rfc822(&mail());
        assert!(raw.contains("From: Asha Rao <asha@xperie.nz>\r\n"));
        assert!(raw.contains("To: <anita@brightleaf.example>\r\n"));
        assert!(raw.contains("Subject: Hello  Bcc: evil@x\r\n"));
        assert!(!raw.contains("\r\nBcc:"));
        assert!(raw.contains("In-Reply-To: <abc@mail>\r\n"));
        assert!(raw.contains(&STANDARD.encode("Hi Anita,\nThanks.")));
    }

    #[test]
    fn non_ascii_subjects_are_encoded_and_attachments_are_parts() {
        let mut m = mail();
        m.subject = "Brochure — Xperienz".into();
        m.attachments = vec![OutAttachment {
            file_name: "brochure.pdf".into(),
            content_type: "application/pdf".into(),
            data: b"%PDF-1.4".to_vec(),
        }];
        let raw = build_rfc822(&m);
        assert!(raw.contains("Subject: =?UTF-8?B?"));
        assert!(raw.contains("multipart/mixed"));
        assert!(raw.contains("filename=\"brochure.pdf\""));
        assert!(raw.contains(&STANDARD.encode(b"%PDF-1.4")));
        assert!(raw.trim_end().ends_with(&format!("--{BOUNDARY}--")));
    }

    /// The text of every part, decoded, in order.
    fn parts_of(raw: &str) -> String {
        raw.split("Content-Transfer-Encoding: base64\r\n\r\n")
            .skip(1)
            .map(|p| {
                let b64: String = p.lines().take_while(|l| !l.starts_with("--")).collect();
                String::from_utf8(STANDARD.decode(b64).unwrap()).unwrap()
            })
            .collect::<Vec<_>>()
            .join("\n=====\n")
    }

    #[test]
    fn a_body_without_links_stays_plain_text() {
        let raw = build_rfc822(&mail());
        assert!(raw.contains("Content-Type: text/plain; charset=UTF-8"));
        assert!(!raw.contains("multipart/"));
        assert!(!raw.contains("text/html"));
    }

    #[test]
    fn a_body_with_a_link_is_sent_as_text_and_html() {
        let mut m = mail();
        m.body_text = "Hi <Anita>,\nSee our [portfolio](https://xperie.nz/w?a=1&b=2).".into();
        let raw = build_rfc822(&m);
        assert!(raw.contains("In-Reply-To: <abc@mail>\r\n"));
        assert!(raw.contains(&format!(
            "Content-Type: multipart/alternative; boundary=\"{ALT_BOUNDARY}\""
        )));
        assert!(!raw.contains("multipart/mixed"));
        assert!(raw.find("text/plain").unwrap() < raw.find("text/html").unwrap());
        assert!(raw.trim_end().ends_with(&format!("--{ALT_BOUNDARY}--")));
        let parts = parts_of(&raw);
        assert!(parts.contains("See our portfolio (https://xperie.nz/w?a=1&b=2)."));
        assert!(parts.contains("white-space:pre-wrap\">Hi &lt;Anita&gt;,\r\n"));
        assert!(parts.contains("<a href=\"https://xperie.nz/w?a=1&amp;b=2\">portfolio</a>"));
    }

    #[test]
    fn links_and_files_are_an_alternative_inside_mixed() {
        let mut m = mail();
        m.body_text = "[Our work](https://xperie.nz)".into();
        m.attachments = vec![OutAttachment {
            file_name: "brochure.pdf".into(),
            content_type: "application/pdf".into(),
            data: b"%PDF-1.4".to_vec(),
        }];
        let raw = build_rfc822(&m);
        let mixed = raw.find("multipart/mixed").unwrap();
        let alt = raw.find("multipart/alternative").unwrap();
        let alt_end = raw.find(&format!("--{ALT_BOUNDARY}--")).unwrap();
        let file = raw.find("filename=\"brochure.pdf\"").unwrap();
        assert!(mixed < alt && alt < alt_end && alt_end < file);
        assert!(raw.contains(&STANDARD.encode(b"%PDF-1.4")));
        assert!(raw.trim_end().ends_with(&format!("--{BOUNDARY}--")));
    }

    #[test]
    fn unicode_long_lines_and_several_links_survive_both_parts() {
        let long = "é日✨".repeat(2000);
        let mut m = mail();
        m.body_text = format!(
            "Zoë,\n> [theirs](https://a.test)\n{long} [café](https://x.test/é) [b](http://b.test)"
        );
        let raw = build_rfc822(&m);
        assert!(
            raw.lines().all(|l| l.len() <= 998),
            "a line too long to send"
        );
        let parts = parts_of(&raw);
        assert!(parts.contains(&format!("{long} café (https://x.test/é) b (http://b.test)")));
        assert!(parts.contains("> theirs (https://a.test)"));
        assert!(parts.contains("<a href=\"https://x.test/é\">café</a>"));
        assert!(parts.contains("&gt; <a href=\"https://a.test\">theirs</a>"));
    }

    #[test]
    fn a_javascript_address_is_never_linked() {
        let mut m = mail();
        m.body_text = "[click](javascript:alert(1))".into();
        assert!(links::problem(&m.body_text).is_some());
        let raw = build_rfc822(&m);
        assert!(!raw.contains("text/html"));
        // Beside a good link it stays words, not a link.
        m.body_text.push_str(" [ok](https://xperie.nz)");
        let parts = parts_of(&build_rfc822(&m));
        assert!(!parts.contains("href=\"javascript"));
        assert!(parts.contains("[click](javascript:alert(1))"));
    }

    #[test]
    fn a_template_at_its_limit_fits_in_one_gmail_message() {
        // Review of 17 Dec (6): 18 MiB of files was about 25.8 MB once encoded; at 17 MiB the
        // whole message stays under Gmail's 25 MB.
        let mut m = mail();
        m.attachments = vec![OutAttachment {
            file_name: "brochure.pdf".into(),
            content_type: "application/pdf".into(),
            data: vec![b'x'; domain::sales::google::files::TEMPLATE_MAX_BYTES as usize],
        }];
        let size = build_rfc822(&m).len();
        assert!(
            size <= domain::sales::google::files::MESSAGE_MAX_BYTES,
            "{size}"
        );
    }

    #[test]
    fn a_large_mail_is_an_upload_with_its_thread() {
        let (content_type, body) = upload_body("From: <a@b>\r\n\r\nHi", Some("t-1"));
        assert_eq!(
            content_type,
            format!("multipart/related; boundary=\"{UPLOAD_BOUNDARY}\"")
        );
        let body = String::from_utf8(body).unwrap();
        assert!(body.starts_with(&format!(
            "--{UPLOAD_BOUNDARY}\r\nContent-Type: application/json"
        )));
        assert!(body.contains("{\"threadId\":\"t-1\"}"));
        assert!(body.contains("Content-Type: message/rfc822\r\n\r\nFrom: <a@b>\r\n\r\nHi\r\n"));
        assert!(body.ends_with(&format!("--{UPLOAD_BOUNDARY}--\r\n")));
        let (_, body) = upload_body("x", None);
        assert!(String::from_utf8(body).unwrap().contains("\r\n\r\n{}\r\n"));
    }

    #[test]
    fn address_lists_parse() {
        assert_eq!(
            parse_addresses(r#""Rao, Anita" <Anita@Brightleaf.example>, bob@x.io; <c@d.e>"#),
            vec!["anita@brightleaf.example", "bob@x.io", "c@d.e"]
        );
        assert!(parse_addresses("undisclosed-recipients:;").is_empty());
    }

    #[test]
    fn a_full_message_parses() {
        let body = json!({
            "id": "m1", "threadId": "t1", "snippet": "Sounds good",
            "internalDate": "1765530000000",
            "payload": {
                "mimeType": "multipart/alternative",
                "headers": [
                    {"name": "From", "value": "Anita Rao <anita@brightleaf.example>"},
                    {"name": "To", "value": "asha@xperie.nz"},
                    {"name": "Subject", "value": "Re: Hello"},
                    {"name": "Message-ID", "value": "<x1@mail>"}
                ],
                "parts": [
                    {"mimeType": "text/plain", "body": {"data": URL_SAFE_NO_PAD.encode("Sounds good.")}},
                    {"mimeType": "text/html", "body": {"data": URL_SAFE_NO_PAD.encode("<p>Sounds good.</p>")}},
                    {"mimeType": "application/pdf", "filename": "a.pdf", "body": {"attachmentId": "A1"}}
                ]
            }
        });
        let m = parse_message(body.to_string().as_bytes()).unwrap();
        assert_eq!(m.from_addr, "anita@brightleaf.example");
        assert_eq!(m.from_name.as_deref(), Some("Anita Rao"));
        assert_eq!(m.to, vec!["asha@xperie.nz"]);
        assert_eq!(m.body_text, "Sounds good.");
        assert!(m.has_attachments);
        assert_eq!(m.rfc_message_id.as_deref(), Some("<x1@mail>"));
        assert_eq!(m.at.timestamp_millis(), 1_765_530_000_000);
        assert!(!m.is_unsent());
    }

    /// Round 4 (6.3): a delivery report gives its status lines and the original's Message-ID,
    /// whether Gmail hands the original's headers over as data or as a part's own headers; the
    /// bounce's own `In-Reply-To` and `References` count too.
    #[test]
    fn a_delivery_report_gives_its_status_and_the_original_message() {
        let status = "Reporting-MTA: dns; googlemail.com\r\n\r\n\
                      Final-Recipient: rfc822; anita@brightleaf.example\r\n\
                      Action: failed\r\nStatus: 5.1.1\r\n";
        let original = "From: Asha <asha@xperie.nz>\r\nMessage-ID:\r\n <orig1@mail.gmail.com>\r\n\
                        Subject: Films\r\n";
        let body = json!({
            "id": "b1", "threadId": "t1",
            "payload": {
                "mimeType": "multipart/report",
                "headers": [
                    {"name": "From", "value": "Mail Delivery Subsystem <mailer-daemon@googlemail.com>"},
                    {"name": "Subject", "value": "Delivery Status Notification (Failure)"},
                    {"name": "In-Reply-To", "value": "<orig1@mail.gmail.com>"},
                    {"name": "References", "value": "<older@mail.gmail.com> <orig1@mail.gmail.com>"}
                ],
                "parts": [
                    {"mimeType": "text/plain", "body": {"data": URL_SAFE_NO_PAD.encode("Address not found")}},
                    {"mimeType": "message/delivery-status", "body": {"data": URL_SAFE_NO_PAD.encode(status)}},
                    {"mimeType": "text/rfc822-headers", "body": {"data": URL_SAFE_NO_PAD.encode(original)}},
                    {"mimeType": "message/rfc822", "parts": [
                        {"mimeType": "text/plain", "headers": [
                            {"name": "Message-ID", "value": "<inner@x.example>"}
                        ]}
                    ]}
                ]
            }
        });
        let m = parse_message(body.to_string().as_bytes()).unwrap();
        assert!(m.is_report);
        assert!(
            m.delivery_status.contains("Action: failed"),
            "{}",
            m.delivery_status
        );
        assert_eq!(
            m.references,
            vec![
                "<orig1@mail.gmail.com>",
                "<older@mail.gmail.com>",
                "<inner@x.example>"
            ]
        );
        assert!(!m.auto_submitted);
        assert_eq!(
            header_in_text(original, "message-id").as_deref(),
            Some("<orig1@mail.gmail.com>")
        );
    }

    /// Round 4 (6.6): an automatic reply says so in its headers.
    #[test]
    fn auto_replies_are_marked() {
        let parsed = |headers: Value| {
            let body = json!({"id": "a1", "threadId": "t1",
                "payload": {"mimeType": "text/plain", "headers": headers}});
            parse_message(body.to_string().as_bytes())
                .unwrap()
                .auto_submitted
        };
        assert!(parsed(
            json!([{"name": "Auto-Submitted", "value": "auto-replied"}])
        ));
        assert!(parsed(json!([{"name": "X-Autoreply", "value": "yes"}])));
        assert!(parsed(
            json!([{"name": "X-Autorespond", "value": "Out of office"}])
        ));
        assert!(!parsed(json!([{"name": "Auto-Submitted", "value": "no"}])));
        assert!(!parsed(
            json!([{"name": "Subject", "value": "Out of office"}])
        ));
    }

    /// Audit of 23 Dec (A6): Gmail lists a saved draft as an added message, from the rep to the
    /// lead. Its `labelIds` say what it is; drafts, the trash and spam are never mail sent.
    #[test]
    fn drafts_trash_and_spam_are_unsent() {
        let parsed = |labels: Value| {
            let body = json!({
                "id": "m2", "threadId": "t2", "labelIds": labels,
                "payload": {"mimeType": "text/plain", "headers": [
                    {"name": "From", "value": "asha@xperie.nz"},
                    {"name": "To", "value": "anita@brightleaf.example"}
                ]}
            });
            parse_message(body.to_string().as_bytes()).unwrap()
        };
        assert_eq!(parsed(json!(["DRAFT"])).labels, vec!["DRAFT"]);
        let list = [
            (json!(["DRAFT"]), true),
            (json!(["TRASH", "SENT"]), true),
            (json!(["SPAM", "INBOX", "UNREAD"]), true),
            (json!(["SENT"]), false),
            (json!(["INBOX", "IMPORTANT", "CATEGORY_PERSONAL"]), false),
            (json!([]), false),
        ];
        for (labels, unsent) in list {
            assert_eq!(parsed(labels.clone()).is_unsent(), unsent, "{labels}");
        }
        // A message with no labelIds at all (older answers) is read as before.
        let body = json!({"id": "m3", "threadId": "t3", "payload": {"mimeType": "text/plain"}});
        assert!(
            !parse_message(body.to_string().as_bytes())
                .unwrap()
                .is_unsent()
        );
    }

    /// Round 2 (5.3): a NUL in a message stopped the rep's mail check for good (Postgres cannot
    /// store it). It never leaves the parser.
    #[test]
    fn nul_never_survives_parsing() {
        let body = json!({
            "id": "m4", "threadId": "t4", "snippet": "Hi\0 there",
            "payload": {
                "mimeType": "text/plain",
                "headers": [
                    {"name": "From", "value": "An\0ita <anita@brightleaf.example>"},
                    {"name": "Subject", "value": "Re:\0 Films"}
                ],
                "body": {"data": URL_SAFE_NO_PAD.encode("Thanks\0 a lot")}
            }
        });
        let m = parse_message(body.to_string().as_bytes()).unwrap();
        assert_eq!(m.snippet, "Hi there");
        assert_eq!(m.subject, "Re: Films");
        assert_eq!(m.from_name.as_deref(), Some("Anita"));
        assert_eq!(m.body_text, "Thanks a lot");
        assert!(!format!("{m:?}").contains("\\0"));
    }

    /// Round 2 (5.8): only a connection that never opened, or "too many requests", surely sent
    /// nothing; any other failure to answer may come after the mail went.
    #[test]
    fn only_a_closed_connection_or_429_surely_sent_nothing() {
        assert!(MailError::Unavailable("connect".into()).surely_not_done());
        assert!(MailError::Unavailable("status 429".into()).surely_not_done());
        for maybe in ["network", "status 500", "status 503"] {
            assert!(
                !MailError::Unavailable(maybe.into()).surely_not_done(),
                "{maybe}"
            );
        }
        assert!(!MailError::TooLarge.surely_not_done());
    }

    /// Round 3 (5.1): a 403 that is Google's rate limit is "too many requests", not a refusal;
    /// only the message's own trouble is refused for good.
    #[test]
    fn a_rate_limit_403_is_not_a_refusal() {
        for body in [
            r#"{"error":{"code":403,"errors":[{"reason":"rateLimitExceeded"}]}}"#,
            r#"{"error":{"code":403,"errors":[{"domain":"usageLimits","reason":"userRateLimitExceeded"}]}}"#,
            r#"{"error":{"code":403,"status":"RESOURCE_EXHAUSTED"}}"#,
        ] {
            assert!(rate_limited(body.as_bytes()), "{body}");
        }
        for body in [
            r#"{"error":{"code":403,"errors":[{"reason":"insufficientPermissions"}],"status":"PERMISSION_DENIED"}}"#,
            "<html>Forbidden</html>",
            "",
        ] {
            assert!(!rate_limited(body.as_bytes()), "{body}");
        }
        for e in [
            MailError::TooLarge,
            MailError::Rejected("answer too large".into()),
            MailError::Rejected("unreadable message".into()),
            MailError::Rejected("status 400".into()),
        ] {
            assert!(e.refused_for_good(), "{e}");
        }
        for e in [
            MailError::Rejected("status 403".into()),
            MailError::Unavailable("status 429".into()),
            MailError::Unavailable("network".into()),
            MailError::NotFound,
            MailError::Unauthorized,
        ] {
            assert!(!e.refused_for_good(), "{e}");
        }
    }

    #[tokio::test]
    async fn the_fake_fails_reads_as_asked_and_still_gives_headers() {
        let f = FakeMailbox::new();
        let t = "fake-access.ravi@xperie.nz.1";
        let (id, _) = f.deliver(
            "ravi@xperie.nz",
            InMail {
                from_addr: "anita@brightleaf.example".into(),
                subject: "Re: Films".into(),
                body_text: "Yes".into(),
                ..InMail::default()
            },
        );
        f.fail_reads(&id, MailError::Rejected("status 403".into()), 1);
        assert_eq!(
            f.message(t, &id).await,
            Err(MailError::Rejected("status 403".into()))
        );
        assert_eq!(f.message(t, &id).await.unwrap().body_text, "Yes");
        f.fail_reads(
            &id,
            MailError::Rejected("unreadable message".into()),
            u32::MAX,
        );
        for _ in 0..3 {
            assert!(f.message(t, &id).await.is_err());
        }
        let h = f.message_headers(t, &id).await.unwrap();
        assert_eq!(
            (h.subject.as_str(), h.body_text.as_str()),
            ("Re: Films", "")
        );
        assert_eq!(f.reads().len(), 5);
    }

    /// Round 2 (5.1, 5.2): a draft sent from Gmail web, or a reply marked "Not spam", is a label
    /// change; the fake lists the message again then, once.
    #[tokio::test]
    async fn the_fake_lists_a_message_again_when_draft_or_spam_comes_off() {
        let f = FakeMailbox::new();
        let token = "fake-access.asha@xperie.nz.1";
        let start = f.profile(token).await.unwrap().history_id;
        let (draft, _) = f.deliver(
            "asha@xperie.nz",
            InMail {
                labels: vec!["DRAFT".into()],
                ..InMail::default()
            },
        );
        let c = f.changes_since(token, &start).await.unwrap();
        assert_eq!(c.message_ids, vec![draft.clone()]);
        // Only UNREAD came off: nothing new.
        f.relabel("asha@xperie.nz", &draft, &["DRAFT"]);
        let none = f.changes_since(token, &c.history_id).await.unwrap();
        assert!(none.message_ids.is_empty());
        f.relabel("asha@xperie.nz", &draft, &["SENT"]);
        let again = f.changes_since(token, &none.history_id).await.unwrap();
        assert_eq!(again.message_ids, vec![draft.clone()]);
        assert_eq!(again.resume_marks, vec![again.history_id.clone()]);
        assert_eq!(f.message(token, &draft).await.unwrap().labels, vec!["SENT"]);
        // From the start, the message is listed once.
        let all = f.changes_since(token, &start).await.unwrap();
        assert_eq!(all.message_ids, vec![draft]);
    }

    #[tokio::test]
    async fn a_lost_answer_still_sends() {
        let f = FakeMailbox::new();
        let token = "fake-access.asha@xperie.nz.1";
        f.lose_send_answers(true);
        let mut m = mail();
        m.from_addr = "asha@xperie.nz".into();
        let e = f.send(token, &m).await.unwrap_err();
        assert!(!e.surely_not_done());
        assert_eq!(f.sent().len(), 1);
        f.lose_send_answers(false);
        f.fail_sends(true);
        assert!(f.send(token, &m).await.unwrap_err().surely_not_done());
        assert_eq!(f.sent().len(), 1);
    }

    /// Round 6 (3.5): Gmail's daily or sending limit is its own answer (nothing went, a few
    /// minutes will not help), not "too many requests, try again"; a passing rate limit is not it.
    #[test]
    fn a_sending_limit_is_not_a_passing_rate_limit() {
        for body in [
            r#"{"error":{"code":429,"errors":[{"reason":"rateLimitExceeded","message":"User-rate limit exceeded.  Retry after 2026-12-27T10:00:00.000Z (Mail sending)"}],"message":"User-rate limit exceeded.  Retry after 2026-12-27T10:00:00.000Z (Mail sending)"}}"#,
            r#"{"error":{"code":403,"errors":[{"reason":"dailyLimitExceeded"}]}}"#,
            r#"{"error":{"code":429,"errors":[{"reason":"quotaExceeded"}]}}"#,
            r#"{"error":{"code":403,"message":"Daily user sending limit exceeded."}}"#,
        ] {
            assert!(sending_limited(body.as_bytes()), "{body}");
        }
        for body in [
            r#"{"error":{"code":429,"errors":[{"reason":"rateLimitExceeded","message":"Rate Limit Exceeded"}]}}"#,
            r#"{"error":{"code":403,"errors":[{"reason":"insufficientPermissions"}]}}"#,
            "",
        ] {
            assert!(!sending_limited(body.as_bytes()), "{body}");
        }
        let e = MailError::Unavailable(MAIL_LIMIT.into());
        assert!(e.limit_reached() && e.surely_not_done());
        assert!(!MailError::Unavailable("status 429".into()).limit_reached());
    }

    /// Round 6 (3.4): the project's daily limit and one account's usage limits are told apart.
    #[test]
    fn the_projects_limit_and_an_accounts_limits_are_told_apart() {
        let daily = br#"{"error":{"errors":[{"reason":"dailyLimitExceeded"}]}}"#;
        let user = br#"{"error":{"errors":[{"reason":"quotaExceeded"}]}}"#;
        assert!(quota_reached(daily) && !user_limit_reached(daily));
        assert!(user_limit_reached(user) && !quota_reached(user));
        assert!(rate_limited(daily) && rate_limited(user));
    }

    /// Round 6 (3.1): only a `403` that is no rate limit is "forbidden".
    #[test]
    fn a_plain_403_is_forbidden() {
        assert!(MailError::Rejected("status 403".into()).forbidden());
        assert!(!MailError::Unavailable("status 429".into()).forbidden());
        assert!(!MailError::Rejected("status 400".into()).forbidden());
    }

    /// Round 6 (3.2): past the deadline the listing reads nothing and says it stopped early,
    /// keeping the marker it was given.
    #[tokio::test]
    async fn the_listing_reads_nothing_past_its_deadline() {
        let f = FakeMailbox::new();
        let token = "fake-access.asha@xperie.nz.1";
        let start = f.profile(token).await.unwrap().history_id;
        f.deliver(
            "asha@xperie.nz",
            InMail {
                from_addr: "anita@brightleaf.example".into(),
                ..InMail::default()
            },
        );
        let late = f
            .changes_since_by(token, &start, Some(std::time::Instant::now()))
            .await
            .unwrap();
        assert!(late.stopped_early && late.message_ids.is_empty());
        assert_eq!(late.history_id, start);
        let soon = std::time::Instant::now() + Duration::from_secs(60);
        let c = f.changes_since_by(token, &start, Some(soon)).await.unwrap();
        assert!(!c.stopped_early);
        assert_eq!(c.message_ids.len(), 1);
    }

    #[tokio::test]
    async fn the_fake_reports_changes_and_expires_history() {
        let f = FakeMailbox::new();
        let token = "fake-access.asha@xperie.nz.1";
        let start = f.profile(token).await.unwrap().history_id;
        f.deliver(
            "asha@xperie.nz",
            InMail {
                from_addr: "anita@brightleaf.example".into(),
                ..InMail::default()
            },
        );
        let c = f.changes_since(token, &start).await.unwrap();
        assert_eq!(c.message_ids.len(), 1);
        assert_eq!(c.resume_marks, vec![c.history_id.clone()]);
        f.expire_history("asha@xperie.nz");
        assert_eq!(
            f.changes_since(token, &c.history_id).await,
            Err(MailError::HistoryExpired)
        );
        let found = f
            .search(token, "newer_than:14d (from:anita@brightleaf.example)", 50)
            .await
            .unwrap();
        assert_eq!(found.len(), 1);
        f.revoke_access("asha@xperie.nz");
        assert_eq!(f.profile(token).await, Err(MailError::Unauthorized));
    }
}
