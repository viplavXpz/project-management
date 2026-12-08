//! Google mail and calendar settings (lane E). The lane adds its fields, reads its own environment variables in
//! [`GoogleDeps::from_env`] (never `config.rs`) and gives a fake in [`GoogleDeps::fake`] for tests. It lists
//! its variables in its report; the coordinator adds them to `deploy/.env.example`.

/// Laid empty by the foundation (contract C5.5).
#[derive(Clone, Default)]
pub struct GoogleDeps {}

impl GoogleDeps {
    pub fn from_env() -> Self {
        Self::default()
    }

    pub fn fake() -> Self {
        Self::default()
    }
}
