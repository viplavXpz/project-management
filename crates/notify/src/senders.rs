//! The providers the notifier sends through: the same adapters as sign-in codes (`providers`),
//! chosen by `EMAIL_PROVIDER` / `WHATSAPP_PROVIDER`. Tests use [`Senders::fakes`].

use std::sync::Arc;
use std::time::Duration;

use providers::{
    CaptureEmail, EmailSender, FakeWhatsApp, MetaCloudWhatsApp, MetaConfig, SesEmail,
    WhatsAppSender,
};
use tokio::sync::Mutex;
use tokio::time::Instant;

use crate::config::{EmailProvider, NotifierConfig, WhatsAppProvider};

/// Spaces email provider calls to at most `per_second` (D12, under the SES account rate).
#[derive(Clone, Default)]
pub struct Pacer {
    last: Arc<Mutex<Option<Instant>>>,
}

impl Pacer {
    /// Wait until the next call may start.
    pub async fn wait(&self, per_second: u32) {
        let gap = Duration::from_secs(1) / per_second.max(1);
        let mut last = self.last.lock().await;
        if let Some(t) = *last {
            let next = t + gap;
            if next > Instant::now() {
                tokio::time::sleep_until(next).await;
            }
        }
        *last = Some(Instant::now());
    }
}

/// The two senders, whether each channel is switched on, and whether it is a stand-in on a
/// public origin (then sends fail with `stand_in_provider`).
#[derive(Clone)]
pub struct Senders {
    pub email: Arc<dyn EmailSender>,
    pub whatsapp: Arc<dyn WhatsAppSender>,
    pub email_live: bool,
    pub whatsapp_live: bool,
    pub stand_in_email: bool,
    pub stand_in_whatsapp: bool,
    pub pacer: Pacer,
}

impl Senders {
    /// The fake senders, both channels on (tests and the drain endpoint).
    pub fn fakes(email: &CaptureEmail, whatsapp: &FakeWhatsApp) -> Self {
        Senders {
            email: Arc::new(email.clone()),
            whatsapp: Arc::new(whatsapp.clone()),
            email_live: true,
            whatsapp_live: true,
            stand_in_email: false,
            stand_in_whatsapp: false,
            pacer: Pacer::default(),
        }
    }

    /// The senders `cfg` names. The real ones need their settings (checked by the config).
    pub async fn from_config(cfg: &NotifierConfig) -> Result<Self, String> {
        let email: Arc<dyn EmailSender> = match cfg.email_provider {
            EmailProvider::Capture => {
                tracing::warn!("EMAIL_PROVIDER=capture: notification emails are not delivered");
                Arc::new(CaptureEmail::new())
            }
            EmailProvider::Ses => {
                Arc::new(SesEmail::new(&cfg.ses_region, &cfg.ses_notify_from).await)
            }
        };
        let whatsapp: Arc<dyn WhatsAppSender> = match cfg.whatsapp_provider {
            WhatsAppProvider::Fake => {
                tracing::warn!("WHATSAPP_PROVIDER=fake: WhatsApp notifications are not delivered");
                Arc::new(FakeWhatsApp::new())
            }
            WhatsAppProvider::Meta => Arc::new(
                MetaCloudWhatsApp::new(MetaConfig {
                    base_url: "https://graph.facebook.com".into(),
                    api_version: cfg.whatsapp_api_version.clone(),
                    phone_number_id: cfg.whatsapp_phone_number_id.clone(),
                    token: cfg.whatsapp_token.clone(),
                    // Sign-in codes are not the notifier's: no OTP template.
                    otp_template: String::new(),
                    language: cfg.whatsapp_language.clone(),
                    invite_language: cfg.whatsapp_language.clone(),
                })
                .map_err(|e| format!("whatsapp: {e}"))?,
            ),
        };
        Ok(Senders {
            email,
            whatsapp,
            email_live: cfg.email_live,
            whatsapp_live: cfg.whatsapp_live,
            stand_in_email: cfg.stand_in(true),
            stand_in_whatsapp: cfg.stand_in(false),
            pacer: Pacer::default(),
        })
    }
}
