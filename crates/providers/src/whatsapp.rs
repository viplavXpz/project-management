use std::sync::{Arc, Mutex};

use async_trait::async_trait;

use crate::{ProviderMessageId, Result};

#[async_trait]
pub trait WhatsAppSender: Send + Sync {
    async fn send_template(
        &self,
        to_e164: &str,
        template: &str,
        params: Vec<String>,
    ) -> Result<ProviderMessageId>;
}

/// A recorded template send: (to, template, params).
pub type SentTemplate = (String, String, Vec<String>);

/// Test/dev sender that records template sends.
#[derive(Clone, Default)]
pub struct FakeWhatsApp {
    sent: Arc<Mutex<Vec<SentTemplate>>>,
}

impl FakeWhatsApp {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn sent(&self) -> Vec<SentTemplate> {
        self.sent.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

#[async_trait]
impl WhatsAppSender for FakeWhatsApp {
    async fn send_template(
        &self,
        to_e164: &str,
        template: &str,
        params: Vec<String>,
    ) -> Result<ProviderMessageId> {
        let mut sent = self.sent.lock().unwrap_or_else(|e| e.into_inner());
        sent.push((to_e164.to_string(), template.to_string(), params));
        Ok(ProviderMessageId(format!("fake-wa-{}", sent.len())))
    }
}
