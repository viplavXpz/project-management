//! Sales CRM domain (contract C3 of the foundation plan). The shared files here are frozen after
//! Wave 0; each lane owns its own folder (`crm` A, `day` B, `calling` C, `chat` D, `google` E,
//! `imports` F, `lead` H).

pub mod email;
pub mod ids;
pub mod inbox;
pub mod live;
pub mod market;
pub mod phone;
pub mod reminders;
pub mod settings;
pub mod status;
pub mod table;
pub mod timeline;
pub mod wrapup;

pub mod calling;
pub mod chat;
pub mod crm;
pub mod day;
pub mod followups;
pub mod google;
pub mod imports;
pub mod lead;

pub use ids::{SalesCallId, SalesCompanyId, SalesListId, SalesPersonId};
