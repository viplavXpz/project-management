//! Plan 7: notifications. Pure rules only: the event catalogue, quiet hours, reminder steps,
//! WhatsApp parameter cleaning, the WhatsApp template drafts and the wording. Recipients are
//! `can()` over loaded principals (crate `notify`); nothing here touches the database.

pub mod catalogue;
pub mod invite;
pub mod params;
pub mod quiet;
pub mod remind;
pub mod templates;
pub mod undo;
pub mod wording;
