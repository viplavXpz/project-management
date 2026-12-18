//! Plan 7: the notification service (`xp-notifier`, role `xp_notifier`).
//!
//! - [`recipients`]: who hears about an event, decided by `domain::can` over freshly loaded
//!   principals (F).
//! - [`alerts`]: [`alerts::raise`], the one entry point for admin alerts (Plan 8 contract, F).
//! - The engine (S1): [`outbox`] claims what happened, [`fanout`] turns it into in-app notices
//!   and sends (preferences, quiet hours, batching), [`deliver`] sends them through the
//!   providers ([`senders`]) after [`relevance`] re-checks them, with retries and the
//!   WhatsApp-to-email fallback; [`maintenance`] keeps the tables small; [`runner`] loops it
//!   all for the `xp-notifier` binary.
//! - [`facts`] and [`links`]: what each event says and where it leads (S1: the tracer events;
//!   S2: the rest).
//!
//! S2 completes the catalogue, S3 the webhooks, S4 the reminder, digest and double-booking
//! scans.

pub mod access;
pub mod alerts;
pub mod clashes;
pub mod config;
pub mod deliver;
pub mod digest;
pub mod facts;
pub mod fanout;
pub mod late;
pub mod links;
pub mod maintenance;
pub mod outbox;
pub mod recipients;
pub mod relevance;
pub mod reminders;
pub mod runner;
pub mod senders;
pub mod waiting;
pub mod webhooks;

/// What can stop a pass of the engine (a single row's trouble never does: it is recorded on
/// the row and retried).
#[derive(Debug, thiserror::Error)]
pub enum NotifyError {
    #[error("database: {0}")]
    Db(#[from] sqlx::Error),
}
