use std::sync::{Arc, Mutex};

use async_trait::async_trait;

use crate::{ProviderMessageId, Result};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmailMessage {
    pub to: String,
    pub subject: String,
    pub text: String,
    pub html: Option<String>,
    pub configuration_set: Option<String>,
}

#[async_trait]
pub trait EmailSender: Send + Sync {
    async fn send(&self, msg: EmailMessage) -> Result<ProviderMessageId>;
}

/// Test/dev sender that stores messages instead of sending them.
#[derive(Clone, Default)]
pub struct CaptureEmail {
    sent: Arc<Mutex<Vec<EmailMessage>>>,
}

impl CaptureEmail {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn sent(&self) -> Vec<EmailMessage> {
        self.sent.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

#[async_trait]
impl EmailSender for CaptureEmail {
    async fn send(&self, msg: EmailMessage) -> Result<ProviderMessageId> {
        let mut sent = self.sent.lock().unwrap_or_else(|e| e.into_inner());
        sent.push(msg);
        Ok(ProviderMessageId(format!("capture-{}", sent.len())))
    }
}
