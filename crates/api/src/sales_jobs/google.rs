//! Lane E's jobs: the mailbox check.

use super::{Handler, Periodic};

/// Reads connected reps' mailboxes for mail with known people. Payload `{}` (the periodic run:
/// every connected rep) or `{ "user_id": … }` (one rep, right after Connect Google).
pub const MAILBOX_CHECK: &str = "google.mailbox_check";

pub fn handlers() -> Vec<(&'static str, Handler)> {
    Vec::new()
}

pub fn periodic() -> Vec<Periodic> {
    Vec::new()
}
