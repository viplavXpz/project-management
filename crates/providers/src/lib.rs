pub mod email;
pub mod whatsapp;

pub use email::{CaptureEmail, EmailMessage, EmailSender, SesEmail};
pub use whatsapp::{FakeWhatsApp, MetaCloudWhatsApp, MetaConfig, SentTemplate, WhatsAppSender};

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

pub type Result<T> = std::result::Result<T, ProviderError>;
