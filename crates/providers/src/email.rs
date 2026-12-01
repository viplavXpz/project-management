use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;

use crate::{ProviderError, ProviderMessageId, Result};

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct EmailMessage {
    pub to: String,
    pub subject: String,
    pub text: String,
    pub html: Option<String>,
    pub configuration_set: Option<String>,
    /// Overrides the sender's default `From` address (Plan 7: notifications use
    /// `SES_NOTIFY_FROM`, sign-in codes keep `SES_FROM`).
    pub from: Option<String>,
    /// `Reply-To` (Plan 7: the project contact, else the studio inbox).
    pub reply_to: Option<String>,
    /// Extra message headers, e.g. `List-Unsubscribe` and `List-Unsubscribe-Post` (RFC 8058).
    pub headers: Vec<(String, String)>,
}

#[async_trait]
pub trait EmailSender: Send + Sync {
    async fn send(&self, msg: EmailMessage) -> Result<ProviderMessageId>;
}

/// Test/dev sender that stores messages instead of sending them. Keeps only the newest
/// [`CAPTURE_LIMIT`](crate::CAPTURE_LIMIT) messages, so sign-in codes do not pile up in memory.
#[derive(Clone, Default)]
pub struct CaptureEmail {
    sent: Arc<Mutex<VecDeque<EmailMessage>>>,
    count: Arc<AtomicUsize>,
}

impl CaptureEmail {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn sent(&self) -> Vec<EmailMessage> {
        self.sent
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .cloned()
            .collect()
    }

    /// Forget every stored message.
    pub fn clear(&self) {
        self.sent.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }
}

#[async_trait]
impl EmailSender for CaptureEmail {
    async fn send(&self, msg: EmailMessage) -> Result<ProviderMessageId> {
        let mut sent = self.sent.lock().unwrap_or_else(|e| e.into_inner());
        if sent.len() >= crate::CAPTURE_LIMIT {
            sent.pop_front();
        }
        sent.push_back(msg);
        let n = self.count.fetch_add(1, Ordering::Relaxed) + 1;
        Ok(ProviderMessageId(format!("capture-{n}")))
    }
}

/// Amazon SES (v2 API) sender. Credentials come from the standard AWS provider chain
/// (environment, shared config, container or instance role).
pub struct SesEmail {
    client: aws_sdk_sesv2::Client,
    from: String,
}

impl std::fmt::Debug for SesEmail {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SesEmail")
            .field("from", &self.from)
            .finish_non_exhaustive()
    }
}

/// Time limits for SES calls: a hung connection must never hold a delivery (or shutdown) open.
pub fn ses_timeouts() -> aws_config::timeout::TimeoutConfig {
    aws_config::timeout::TimeoutConfig::builder()
        .connect_timeout(Duration::from_secs(5))
        .operation_attempt_timeout(Duration::from_secs(10))
        .operation_timeout(Duration::from_secs(25))
        .build()
}

impl SesEmail {
    /// Build a sender for `region`, sending from `from`.
    pub async fn new(region: &str, from: &str) -> SesEmail {
        let conf = aws_config::defaults(aws_config::BehaviorVersion::latest())
            .region(aws_config::Region::new(region.to_string()))
            .timeout_config(ses_timeouts())
            .load()
            .await;
        SesEmail::with_client(aws_sdk_sesv2::Client::new(&conf), from)
    }

    /// A sender over an existing SES client.
    pub fn with_client(client: aws_sdk_sesv2::Client, from: &str) -> SesEmail {
        SesEmail {
            client,
            from: from.to_string(),
        }
    }

    /// The `SendEmail` request for `msg`, ready to send (exposed so the request can be
    /// inspected without calling AWS).
    pub fn request(
        &self,
        msg: &EmailMessage,
    ) -> Result<aws_sdk_sesv2::operation::send_email::builders::SendEmailFluentBuilder> {
        use aws_sdk_sesv2::types::Destination;
        let reply_to = msg.reply_to.clone().map(|r| vec![r]);
        Ok(self
            .client
            .send_email()
            .from_email_address(msg.from.as_deref().unwrap_or(&self.from))
            .destination(Destination::builder().to_addresses(&msg.to).build())
            .set_reply_to_addresses(reply_to)
            .content(ses_email_content(msg)?)
            .set_configuration_set_name(msg.configuration_set.clone()))
    }
}

/// The SES `EmailContent` (a simple UTF-8 message) for `msg`.
pub fn ses_email_content(msg: &EmailMessage) -> Result<aws_sdk_sesv2::types::EmailContent> {
    use aws_sdk_sesv2::types::{Body, Content, EmailContent, Message, MessageHeader};
    let content = |data: &str| {
        Content::builder()
            .data(data)
            .charset("UTF-8")
            .build()
            .map_err(|_| ProviderError::Rejected("invalid email content".into()))
    };
    let body = Body::builder()
        .text(content(&msg.text)?)
        .set_html(msg.html.as_deref().map(content).transpose()?)
        .build();
    let headers = msg
        .headers
        .iter()
        .map(|(name, value)| {
            MessageHeader::builder()
                .name(name)
                .value(value)
                .build()
                .map_err(|_| ProviderError::Rejected("invalid email header".into()))
        })
        .collect::<Result<Vec<_>>>()?;
    let message = Message::builder()
        .subject(content(&msg.subject)?)
        .body(body)
        .set_headers((!headers.is_empty()).then_some(headers))
        .build();
    Ok(EmailContent::builder().simple(message).build())
}

/// Whether an SES service error is worth retrying (review O3-4): throttling and the service's
/// own failures (any 5xx, a 429) are; everything else (a rejected message, an unverified
/// sender, a paused account) is final.
pub fn ses_error_is_transient(code: &str, http_status: Option<u16>) -> bool {
    matches!(
        code,
        "Throttling"
            | "ThrottlingException"
            | "TooManyRequestsException"
            | "InternalFailure"
            | "InternalServiceError"
            | "InternalServerError"
            | "ServiceUnavailable"
            | "ServiceUnavailableException"
            | "RequestTimeout"
            | "RequestTimeoutException"
    ) || http_status.is_some_and(|s| s == 429 || s >= 500)
}

#[async_trait]
impl EmailSender for SesEmail {
    async fn send(&self, msg: EmailMessage) -> Result<ProviderMessageId> {
        use aws_sdk_sesv2::error::ProvideErrorMetadata;
        let out = self
            .request(&msg)?
            .send()
            .await
            // Keep only the error code: never the request, which contains the message body.
            .map_err(|e| {
                let code = e.code().unwrap_or("unknown").to_string();
                let http = e.raw_response().map(|r| r.status().as_u16());
                if e.as_service_error().is_some() && !ses_error_is_transient(&code, http) {
                    ProviderError::Rejected(format!("ses error {code}"))
                } else {
                    ProviderError::Unavailable(format!("ses request failed ({code})"))
                }
            })?;
        Ok(ProviderMessageId(
            out.message_id().unwrap_or_default().to_string(),
        ))
    }
}
