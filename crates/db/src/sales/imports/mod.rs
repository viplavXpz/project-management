//! Imports (lane F): staged rows, the import job's own tables, the batch writer, the review
//! queue and the lists. Every function takes a connection inside a transaction that carries a
//! sales context (a person's, or [`super::with_system`] for the background job).

pub mod apollo_fetch;
pub mod jobs;
pub mod lists;
pub mod review;
pub mod stage;
pub mod undo;
pub mod write;

/// Rows written per transaction (long transactions delay live updates for the whole portal).
pub const BATCH_SIZE: i64 = 200;

/// Rows staged per insert.
pub const STAGE_CHUNK: usize = 1000;
