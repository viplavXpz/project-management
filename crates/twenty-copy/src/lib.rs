//! Copy from Twenty into the sales CRM (lane G, design §10.1).
//!
//! A command-line program, never part of the API. It reads a restored Twenty database over a
//! read-only connection and writes through the foundation's tables. Every copied row keeps its
//! `twenty_id`, so a second run updates instead of inserting. The mapping is in
//! `docs/ops/twenty-copy.md`.

pub mod config;
pub mod engine;
pub mod plan;
pub mod report;
pub mod run;
pub mod sink;
pub mod source;
pub mod steps;
pub mod verify;

pub use config::{Command, Options};
pub use report::{Report, StepReport};
pub use run::run;

/// Everything that can stop a run.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("database: {0}")]
    Db(#[from] sqlx::Error),
    #[error("{0}")]
    Other(String),
}

pub type Result<T> = std::result::Result<T, Error>;
