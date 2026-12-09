//! WhatsApp threads, templates and the Inbox (lane D). Sending and the thread are in
//! [`messages`], what arrives on the shared number in [`inbound`], the Inbox in [`inbox`].

pub mod inbound;
pub mod inbox;
pub mod messages;
pub mod templates;
