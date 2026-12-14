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
    /// A company, list or follow-up date changed in a table cell.
    Change,
    /// "Set next action" on its own (CRM feedback, 14 Dec): planning, not contact.
    NextAction,
}

impl EntryKind {
    pub const ALL: [EntryKind; 11] = [
        EntryKind::Note,
        EntryKind::Status,
        EntryKind::Owner,
        EntryKind::Import,
        EntryKind::Meeting,
        EntryKind::WhatsApp,
        EntryKind::Email,
        EntryKind::Call,
        EntryKind::Onboarded,
        EntryKind::Change,
        EntryKind::NextAction,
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
            EntryKind::Change => "change",
            EntryKind::NextAction => "next_action",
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

/// The words of a status change or a wrap-up as people read them (names, never keys).
/// `from`/`to` are the keys in the entry's data, `from_label`/`to_label` the names to show (the
/// stored ones, or today's for an entry that stored none). An entry that stored its names
/// (`stored`) keeps the words it was written with; an older one, written with keys, has its
/// keys replaced by the names: `"UNKNOWN → CB"` reads `"Unknown → Call back"`, a wrap-up's
/// `"NR. No answer, attempt 1."` reads `"No response. No answer, attempt 1."`.
pub fn named_summary(
    kind: EntryKind,
    summary: &str,
    from: &str,
    to: &str,
    from_label: &str,
    to_label: &str,
    stored: bool,
) -> String {
    if stored {
        return summary.to_string();
    }
    match kind {
        EntryKind::Status if summary == format!("{from} → {to}") => {
            format!("{from_label} → {to_label}")
        }
        EntryKind::Call => match summary.strip_prefix(&format!("{to}.")) {
            Some(rest) => format!("{to_label}.{rest}"),
            None => summary.to_string(),
        },
        _ => summary.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_entries_read_by_name_and_new_ones_keep_their_words() {
        let s = |kind, summary, stored| {
            named_summary(
                kind,
                summary,
                "UNKNOWN",
                "CB",
                "Unknown",
                "Call back",
                stored,
            )
        };
        assert_eq!(
            s(EntryKind::Status, "UNKNOWN → CB", false),
            "Unknown → Call back"
        );
        assert_eq!(
            s(EntryKind::Call, "CB. Liked it.", false),
            "Call back. Liked it."
        );
        assert_eq!(
            s(EntryKind::Call, "CB. No answer, attempt 2.", false),
            "Call back. No answer, attempt 2."
        );
        // Words already written with names stay.
        assert_eq!(
            s(EntryKind::Status, "Unknown → Ring back", true),
            "Unknown → Ring back"
        );
        // Anything else is left alone.
        assert_eq!(
            s(EntryKind::Status, "Moved by hand", false),
            "Moved by hand"
        );
        assert_eq!(s(EntryKind::Note, "UNKNOWN → CB", false), "UNKNOWN → CB");
    }
}
