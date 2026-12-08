use std::sync::Arc;

use auth::google::IdTokenVerifier;
use domain::clock::Clock;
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
}
