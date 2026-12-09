//! Inbox channels: one `needs_*_at` column per channel on `app.sales_people`.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Channel {
    #[serde(rename = "whatsapp")]
    WhatsApp,
    Email,
    Call,
}

impl Channel {
    pub fn as_str(self) -> &'static str {
        match self {
            Channel::WhatsApp => "whatsapp",
            Channel::Email => "email",
            Channel::Call => "call",
        }
    }

    /// The `app.sales_people` column that flags this channel (a fixed identifier, never input).
    pub fn column(self) -> &'static str {
        match self {
            Channel::WhatsApp => "needs_whatsapp_at",
            Channel::Email => "needs_email_at",
            Channel::Call => "needs_call_at",
        }
    }

    /// The column holding the channel's newest wait (what Done compares with).
    pub fn last_column(self) -> &'static str {
        match self {
            Channel::WhatsApp => "needs_whatsapp_last_at",
            Channel::Email => "needs_email_last_at",
            Channel::Call => "needs_call_last_at",
        }
    }
}
