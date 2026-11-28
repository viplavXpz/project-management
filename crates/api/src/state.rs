use std::sync::Arc;

use domain::clock::Clock;
use providers::{EmailSender, WhatsAppSender};
use sqlx::PgPool;

use crate::Config;

#[derive(Clone)]
pub struct AppState {
    pub db: PgPool,
    pub config: Arc<Config>,
    pub clock: Arc<dyn Clock>,
    pub email: Arc<dyn EmailSender>,
    pub whatsapp: Arc<dyn WhatsAppSender>,
}
