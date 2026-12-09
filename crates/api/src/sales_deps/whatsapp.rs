//! Sales WhatsApp settings (the shared Meta number), lane D.
//!
//! Sales sends from the portal's own number unless `SALES_WHATSAPP_PHONE_NUMBER_ID` names
//! another one (design §8.4: which number sales sends from is one setting). With that variable
//! set and `WHATSAPP_PROVIDER=meta`, a second sender is built on the same token and API version
//! but the other number; otherwise [`WhatsAppDeps::sender`] answers the portal's sender.

use std::sync::Arc;

use providers::{MetaCloudWhatsApp, MetaConfig, WhatsAppSender};

use crate::AppState;

#[derive(Clone, Default)]
pub struct WhatsAppDeps {
    /// A sender for a number of sales' own; `None` means the portal's number.
    own: Option<Arc<dyn WhatsAppSender>>,
}

impl WhatsAppDeps {
    /// Reads `SALES_WHATSAPP_PHONE_NUMBER_ID` (optional), and with it `WHATSAPP_PROVIDER`,
    /// `WHATSAPP_TOKEN` and `WHATSAPP_API_VERSION` (the portal's own variables).
    pub fn from_env() -> Self {
        let get = |k: &str| std::env::var(k).unwrap_or_default().trim().to_string();
        let number = get("SALES_WHATSAPP_PHONE_NUMBER_ID");
        if number.is_empty() || get("WHATSAPP_PROVIDER") != "meta" {
            return Self::default();
        }
        let version = match get("WHATSAPP_API_VERSION") {
            v if v.is_empty() => "v23.0".to_string(),
            v => v,
        };
        match MetaCloudWhatsApp::new(MetaConfig {
            base_url: "https://graph.facebook.com".into(),
            api_version: version,
            phone_number_id: number,
            token: get("WHATSAPP_TOKEN"),
            // Sales never sends the sign-in code template; these only fill the shared config.
            otp_template: String::new(),
            language: "en".into(),
            invite_language: "en".into(),
        }) {
            Ok(sender) => WhatsAppDeps {
                own: Some(Arc::new(sender)),
            },
            Err(e) => {
                tracing::error!("sales whatsapp number not set up: {e}");
                Self::default()
            }
        }
    }

    pub fn fake() -> Self {
        Self::default()
    }

    /// The sender sales uses: its own number's, or the portal's.
    pub fn sender(&self, state: &AppState) -> Arc<dyn WhatsAppSender> {
        self.own.clone().unwrap_or_else(|| state.whatsapp.clone())
    }
}
