use std::sync::{Arc, OnceLock};

use auth::google::IdTokenVerifier;
use domain::clock::Clock;
use providers::gemini::{Chat, NotConfigured};
use providers::{EmailSender, WhatsAppSender};
use sqlx::PgPool;
use storage::ObjectStore;

use crate::Config;

#[derive(Clone)]
pub struct AppState {
    pub db: PgPool,
    pub config: Arc<Config>,
    pub clock: Arc<dyn Clock>,
    pub email: Arc<dyn EmailSender>,
    pub whatsapp: Arc<dyn WhatsAppSender>,
    /// Exchanges Google authorization codes for ID-token claims (a fake in tests).
    pub google: Arc<dyn IdTokenVerifier>,
    /// The object store (S3/B2, or a `MemoryStore` in tests). Mint a signed URL only after
    /// the capability and row checks.
    pub storage: Arc<dyn ObjectStore>,
    /// Plan 7 (S6): the live-updates hub (`GET /api/live`). Its reader starts with the first
    /// stream; stop it on shutdown so open streams end.
    pub live: Arc<crate::live::Hub>,
    /// Sales CRM provider adapters, one struct per lane (contract C5.5).
    pub sales: Arc<crate::sales_deps::SalesDeps>,
    /// The AI helper's model and the router a confirmed card runs through.
    pub assistant: Arc<AssistantDeps>,
}

/// What the AI helper needs beyond the rest of the state. Shared by every clone of the state.
pub struct AssistantDeps {
    /// The model (Gemini; a fake in tests; [`NotConfigured`] without a key).
    pub gemini: Arc<dyn Chat>,
    /// The app's own router, which a confirmed change card replays each line through, in-process,
    /// as the person (lane 3 sets it once `build_app` has built it). Empty until then.
    pub router: OnceLock<axum::Router>,
}

impl AssistantDeps {
    pub fn new(gemini: Arc<dyn Chat>) -> Arc<Self> {
        Arc::new(Self {
            gemini,
            router: OnceLock::new(),
        })
    }

    /// No model: every chat turn is refused.
    pub fn not_configured() -> Arc<Self> {
        Self::new(Arc::new(NotConfigured))
    }
}
