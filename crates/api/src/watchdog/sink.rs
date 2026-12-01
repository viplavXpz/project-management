//! The direct fallback (`ALERT_FALLBACK_EMAIL`): the only thing Plan 8 adds to Plan 7's alert
//! interface (cross-plan ruling 4). Normal alerts go through `notify::alerts::raise` to every
//! Admin by in-app notice, email and WhatsApp. When the database cannot take the alert, or the
//! notifier does not pick it up, the watchdog emails these addresses itself, straight through
//! SES, with the same title and detail.

use std::collections::HashMap;
use std::sync::Arc;

use chrono::{DateTime, Duration, Utc};
use providers::{EmailMessage, EmailSender};

use crate::abuse::AdminAlertDraft;

/// Why the fallback was used (the line at the end of the email).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    /// The database did not answer, or refused the alert.
    DatabaseDown,
    /// The notifier has not sent the alerts waiting for it.
    NotifierStalled,
}

impl Why {
    fn line(self) -> &'static str {
        match self {
            Why::DatabaseDown => {
                "This email was sent directly by the watchdog because the database could not take the alert."
            }
            Why::NotifierStalled => {
                "This email was sent directly by the watchdog because the notification service is not sending alerts."
            }
        }
    }
}

/// The subject of a fallback email.
pub fn subject(a: &AdminAlertDraft) -> String {
    format!("[Xperienz] {}", a.title)
}

/// The text of a fallback email: the alert and why it came this way. Never a note or a name:
/// the drafts carry none.
pub fn body(a: &AdminAlertDraft, why: Why) -> String {
    format!("{}\n\n{}\n\n{}\n", a.title, a.detail, why.line())
}

/// Sends fallback emails, at most once per dedupe key within [`Fallback::WINDOW`] (kept in
/// memory: the database may be what is down).
pub struct Fallback {
    to: Vec<String>,
    email: Arc<dyn EmailSender>,
    sent: HashMap<String, DateTime<Utc>>,
}

impl Fallback {
    /// How long a key is remembered.
    pub const WINDOW: Duration = Duration::hours(6);

    pub fn new(to: Vec<String>, email: Arc<dyn EmailSender>) -> Self {
        Fallback {
            to,
            email,
            sent: HashMap::new(),
        }
    }

    /// Whether any address is set.
    pub fn is_configured(&self) -> bool {
        !self.to.is_empty()
    }

    /// Send `alert` to every fallback address unless its key was sent within the window.
    /// Returns how many emails went out. A failed send is logged (counts only, never an
    /// address) and not remembered, so the next round tries again.
    pub async fn send(&mut self, alert: &AdminAlertDraft, why: Why, now: DateTime<Utc>) -> usize {
        self.sent.retain(|_, at| now - *at < Self::WINDOW);
        if self.to.is_empty() || self.sent.contains_key(&alert.dedupe_key) {
            return 0;
        }
        let mut sent = 0;
        for to in &self.to {
            let msg = EmailMessage {
                to: to.clone(),
                subject: subject(alert),
                text: body(alert, why),
                ..EmailMessage::default()
            };
            match self.email.send(msg).await {
                Ok(_) => sent += 1,
                Err(e) => tracing::error!(kind = alert.kind, error = %e, "fallback email failed"),
            }
        }
        if sent > 0 {
            self.sent.insert(alert.dedupe_key.clone(), now);
        }
        tracing::warn!(
            kind = alert.kind,
            recipients = sent,
            "alert sent by the fallback email"
        );
        sent
    }
}

/// Split `ALERT_FALLBACK_EMAIL` (comma or semicolon separated); anything without an `@` is
/// dropped.
pub fn parse_recipients(raw: &str) -> Vec<String> {
    notify::alerts::parse_fallback_recipients(raw)
}
