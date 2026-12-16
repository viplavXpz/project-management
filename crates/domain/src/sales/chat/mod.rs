//! WhatsApp threads and the Inbox (lane D): the 24-hour window, template parameters, the rules
//! of who may be sent to, and the plain words for what Meta refuses.

pub mod inbox;
pub mod refusal;
pub mod templates;
pub mod window;

pub use inbox::InboxFilter;
pub use templates::{
    FillPerson, MergeVar, TemplateError, fill, normalize_codes, render_preview, validate_template,
};
pub use window::{SendBlock, Window, check_send, window};
