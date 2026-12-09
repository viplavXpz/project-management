pub mod email;
// AI helper: the model behind a trait.
pub mod gemini;
pub mod whatsapp;
// Sales CRM adapters, one per lane (laid empty by the foundation): calls C, Google E, Apollo F.
pub mod apollo;
pub mod calls;
pub mod gcal;
pub mod gmail;
pub mod google_oauth;

pub use email::{CaptureEmail, EmailMessage, EmailSender, SesEmail};
pub use whatsapp::{
    FakeWhatsApp, MetaCloudWhatsApp, MetaConfig, SentTemplate, TemplateMessage, WhatsAppSender,
};

/// How many messages the stand-in providers ([`CaptureEmail`], [`FakeWhatsApp`]) keep.
pub const CAPTURE_LIMIT: usize = 100;

/// Identifier a provider returns for an accepted outbound message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderMessageId(pub String);

#[derive(Debug, thiserror::Error)]
pub enum ProviderError {
    #[error("provider rejected the message: {0}")]
    Rejected(String),
    #[error("provider unavailable: {0}")]
    Unavailable(String),
}

impl ProviderError {
    /// Worth trying again later (network trouble, throttling, a 5xx); a rejection is final.
    pub fn is_transient(&self) -> bool {
        matches!(self, ProviderError::Unavailable(_))
    }
}

pub type Result<T> = std::result::Result<T, ProviderError>;
