//! The media worker (`xp-worker`, Plan 3): claims jobs from the Postgres queue as the
//! least-privilege role `xp_worker`, verifies and processes uploaded files from a local scratch
//! copy, uploads renditions and commits the results under the job's fencing token.
//!
//! - [`runner`]: the claim / heartbeat / process / commit loop.
//! - [`scratch`]: per-job directories and disk admission.
//! - [`tools`]: running media tools with timeouts and process-group kills.
//! - [`fetch`]: streaming an original into scratch while hashing it.
//! - [`pipelines`]: verification and the per-kind processing.
//! - [`maintenance`]: upload expiry, object garbage collection and the scheduler.
//! - [`config`]: environment configuration.

pub mod config;
pub mod fetch;
pub mod maintenance;
pub mod pipelines;
pub mod runner;
pub mod scratch;
pub mod tools;
