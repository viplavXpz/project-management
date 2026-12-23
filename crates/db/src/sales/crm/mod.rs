//! Lane A: people, companies, statuses and the wrap-up (design §5, §6, §7.2, §8.2).
//!
//! Every function takes a connection inside a `with_user` transaction, so row-level security
//! applies: a rep never reads or writes what they do not own, and a record they cannot see is
//! simply absent (the API answers `404`).

pub mod edits;
pub mod list;
pub mod numbers;
pub mod status;
pub mod wrapup;
pub mod write;
