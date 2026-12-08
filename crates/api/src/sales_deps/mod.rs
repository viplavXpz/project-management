//! Sales provider dependencies (contract C5.5): one struct per lane, in the lane's own file, so
//! no lane edits `config.rs` or `state.rs`. Real values come from `from_env`; tests use `fake`.

pub mod apollo;
pub mod calls;
pub mod google;
pub mod whatsapp;

/// Only `Clone` is required of each lane's struct (it may hold `Arc<dyn …>` clients).
#[derive(Clone)]
pub struct SalesDeps {
    pub calls: calls::CallsDeps,
    pub whatsapp: whatsapp::WhatsAppDeps,
    pub google: google::GoogleDeps,
    pub apollo: apollo::ApolloDeps,
}

impl SalesDeps {
    pub fn from_env() -> Self {
        SalesDeps {
            calls: calls::CallsDeps::from_env(),
            whatsapp: whatsapp::WhatsAppDeps::from_env(),
            google: google::GoogleDeps::from_env(),
            apollo: apollo::ApolloDeps::from_env(),
        }
    }

    /// Fakes for every provider (tests, and the dev server without provider details).
    pub fn fake() -> Self {
        SalesDeps {
            calls: calls::CallsDeps::fake(),
            whatsapp: whatsapp::WhatsAppDeps::fake(),
            google: google::GoogleDeps::fake(),
            apollo: apollo::ApolloDeps::fake(),
        }
    }
}
