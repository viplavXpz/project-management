//! Small types the screens, the API and the database all use.

use serde::{Deserialize, Serialize};

/// What the sales lead decides for a row that waited in the review queue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = ImportDecision)]
pub enum Decision {
    /// Fill the matched person from the row (and take the row's status when that is the doubt).
    Merge,
    /// Make a new person from the row.
    Create,
    /// Leave the row out.
    Skip,
    /// The row fits two people who are the same person: mark the newer one as a repeat entry
    /// and merge into the older.
    MarkRepeat,
}

impl Decision {
    pub fn as_str(self) -> &'static str {
        match self {
            Decision::Merge => "merge",
            Decision::Create => "create",
            Decision::Skip => "skip",
            Decision::MarkRepeat => "mark_repeat",
        }
    }
}

/// What a preview counts: what an import of the staged rows would do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, utoipa::ToSchema)]
pub struct PreviewCounts {
    pub new: i64,
    pub repeats: i64,
    pub no_number: i64,
    pub review: i64,
    /// Rows with nothing in them.
    pub empty: i64,
}
