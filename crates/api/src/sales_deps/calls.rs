//! Calling provider settings (Exotel) (lane C). The lane adds its fields, reads its own environment variables in
//! [`CallsDeps::from_env`] (never `config.rs`) and gives a fake in [`CallsDeps::fake`] for tests. It lists
//! its variables in its report; the coordinator adds them to `deploy/.env.example`.

/// Laid empty by the foundation (contract C5.5).
#[derive(Clone, Default)]
pub struct CallsDeps {}

impl CallsDeps {
    pub fn from_env() -> Self {
        Self::default()
    }

    pub fn fake() -> Self {
        Self::default()
    }
}
