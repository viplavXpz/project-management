//! Calling (lane C): call results from the provider's own record, who may call whom, the
//! incoming ring order and the calling settings. Pure rules; the provider adapter lives in
//! `providers::calls` and the database side in `db::sales::calling`.

pub mod checks;
pub mod inbound;
pub mod result;
pub mod settings;

pub use checks::{CallPerson, CallPhone, RepCalling, WhyNot, may_call};
pub use inbound::{RingStep, ring_plan};
pub use result::{CallOutcome, ProviderCall, result_from};
