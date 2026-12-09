//! The Inbox's views (design §8.6).

use serde::{Deserialize, Serialize};

/// Which rows the Inbox shows. A rep's usual view is their own rows plus unassigned ones; the
/// sales lead can ask for every row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum InboxFilter {
    /// Mine plus unassigned (what the count shows).
    Usual,
    Mine,
    Unassigned,
    /// Every rep's rows; needs `sales.see_all`.
    All,
}

impl InboxFilter {
    pub fn as_str(self) -> &'static str {
        match self {
            InboxFilter::Usual => "usual",
            InboxFilter::Mine => "mine",
            InboxFilter::Unassigned => "unassigned",
            InboxFilter::All => "all",
        }
    }

    /// The `filter` query value; an empty or missing one is the usual view.
    pub fn parse(s: Option<&str>) -> Option<InboxFilter> {
        match s.map(str::trim) {
            None | Some("") | Some("usual") => Some(InboxFilter::Usual),
            Some("mine") => Some(InboxFilter::Mine),
            Some("unassigned") => Some(InboxFilter::Unassigned),
            Some("all") => Some(InboxFilter::All),
            Some(_) => None,
        }
    }
}

/// How long Undo after Done stays possible, in seconds.
pub const UNDO_SECS: i64 = 8;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_filter_reads_its_names() {
        assert_eq!(InboxFilter::parse(None), Some(InboxFilter::Usual));
        assert_eq!(InboxFilter::parse(Some("")), Some(InboxFilter::Usual));
        assert_eq!(InboxFilter::parse(Some("mine")), Some(InboxFilter::Mine));
        assert_eq!(InboxFilter::parse(Some("all")), Some(InboxFilter::All));
        assert_eq!(InboxFilter::parse(Some("everyone")), None);
    }
}
