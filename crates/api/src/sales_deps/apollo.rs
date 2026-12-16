//! Apollo import settings (lane F). Reads its own environment variable here, never in
//! `config.rs`; the coordinator lists it in `deploy/.env.example`.
//!
//! - `APOLLO_API_KEY`: the Apollo account's API key. Without it the Apollo choice says "Apollo
//!   is not set up yet", and "Find numbers and emails" says "Apollo is not set up". The key reads
//!   saved lists for imports, and spends credits only through "Find numbers and emails" (the
//!   sales lead's button; see `providers::apollo` and `crate::sales_jobs::apollo`). For phone
//!   numbers Apollo must reach `{APP_ORIGIN}/api/sales/apollo/numbers/{token}`.

use std::sync::Arc;
use std::time::Duration;

use providers::apollo::{Apollo, ApolloHttp, FakeApollo};
use serde_json::json;

/// Pause between two pages of a list (Apollo limits how fast a key may read).
const PAGE_PAUSE: Duration = Duration::from_millis(1200);

#[derive(Clone)]
pub struct ApolloDeps {
    /// `None`: Apollo is not set up.
    pub client: Option<Arc<dyn Apollo>>,
    pub page_pause: Duration,
}

impl Default for ApolloDeps {
    fn default() -> Self {
        Self::not_set_up()
    }
}

impl ApolloDeps {
    pub fn from_env() -> Self {
        match std::env::var("APOLLO_API_KEY") {
            Ok(key) if !key.trim().is_empty() => ApolloDeps {
                client: Some(Arc::new(ApolloHttp::new(key.trim()))),
                page_pause: PAGE_PAUSE,
            },
            _ => Self::not_set_up(),
        }
    }

    /// No key: the Apollo choice says so.
    pub fn not_set_up() -> Self {
        ApolloDeps {
            client: None,
            page_pause: Duration::ZERO,
        }
    }

    /// Any client, no pause between pages (tests).
    pub fn with_client(client: Arc<dyn Apollo>) -> Self {
        ApolloDeps {
            client: Some(client),
            page_pause: Duration::ZERO,
        }
    }

    /// A fake Apollo with one small made-up list, for tests and the dev server.
    pub fn fake() -> Self {
        let contacts = (1..=5)
            .map(|i| {
                json!({
                    "id": format!("sample-{i}"),
                    "first_name": format!("Sample{i}"),
                    "last_name": "Contact",
                    "title": "Head of Sales",
                    "email": format!("sample{i}@sample-co.example"),
                    "country": "India",
                    "mobile_phone": format!("+91 98765 0{i}000"),
                    "headline": "Head of Sales at Sample Co",
                    "time_zone": "Asia/Kolkata",
                    "organization": {
                        "name": "Sample Co Pvt Ltd", "website_url": "https://sample-co.example",
                        "linkedin_url": "https://www.linkedin.com/company/sample-co",
                        "primary_phone": {"number": "+91 20 4000 1234", "sanitized_number": "+912040001234"},
                        "founded_year": 2004, "city": "Pune", "state": "Maharashtra", "country": "India",
                        "naics_codes": ["33522"], "sic_codes": ["3634"]
                    }
                })
            })
            .collect();
        let fake = FakeApollo::new().with_list("sample-list", "Sample list", contacts);
        Self::with_client(Arc::new(fake))
    }
}
