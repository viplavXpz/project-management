//! Apollo import settings (lane F). The lane adds its fields, reads its own environment variables in
//! [`ApolloDeps::from_env`] (never `config.rs`) and gives a fake in [`ApolloDeps::fake`] for tests. It lists
//! its variables in its report; the coordinator adds them to `deploy/.env.example`.

/// Laid empty by the foundation (contract C5.5).
#[derive(Clone, Default)]
pub struct ApolloDeps {}

impl ApolloDeps {
    pub fn from_env() -> Self {
        Self::default()
    }

    pub fn fake() -> Self {
        Self::default()
    }
}
