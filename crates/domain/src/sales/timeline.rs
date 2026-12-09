//! The person's timeline (`app.sales_timeline`).

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::ids::SalesPersonId;
use crate::ids::UserId;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum EntryKind {
    Note,
    Status,
    Owner,
    Import,
    Meeting,
    #[serde(rename = "whatsapp")]
    WhatsApp,
    Email,
    Call,
    Onboarded,
}

impl EntryKind {
    pub const ALL: [EntryKind; 9] = [
        EntryKind::Note,
        EntryKind::Status,
        EntryKind::Owner,
        EntryKind::Import,
        EntryKind::Meeting,
        EntryKind::WhatsApp,
        EntryKind::Email,
        EntryKind::Call,
        EntryKind::Onboarded,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            EntryKind::Note => "note",
            EntryKind::Status => "status",
            EntryKind::Owner => "owner",
            EntryKind::Import => "import",
            EntryKind::Meeting => "meeting",
            EntryKind::WhatsApp => "whatsapp",
            EntryKind::Email => "email",
            EntryKind::Call => "call",
            EntryKind::Onboarded => "onboarded",
        }
    }

    pub fn parse(s: &str) -> Option<EntryKind> {
        EntryKind::ALL.into_iter().find(|k| k.as_str() == s)
    }
}

/// A timeline entry to write (`db::sales::timeline::add`).
#[derive(Debug, Clone, PartialEq)]
pub struct NewEntry {
    pub person: SalesPersonId,
    pub at: DateTime<Utc>,
    pub actor: Option<UserId>,
    pub kind: EntryKind,
    pub summary: String,
    pub data: serde_json::Value,
    pub ref_id: Option<Uuid>,
}
