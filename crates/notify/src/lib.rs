//! Plan 7: the notification service (`xp-notifier`, role `xp_notifier`).
//!
//! - [`recipients`]: who hears about an event, decided by `domain::can` over freshly loaded
//!   principals (F).
//! - [`alerts`]: [`alerts::raise`], the one entry point for admin alerts (Plan 8 contract, F).
//!
//! S1 adds the engine (outbox claim, fan-out, delivery, relevance, runner), S2 the facts and
//! links of every event, S3 the webhooks, S4 the reminder, digest and double-booking scans.

pub mod alerts;
pub mod recipients;
