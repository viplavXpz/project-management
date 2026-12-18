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
    /// The person moved: fill them as a merge does, and put them at the row's company.
    MoveCompany,
}

impl Decision {
    pub fn as_str(self) -> &'static str {
        match self {
            Decision::Merge => "merge",
            Decision::Create => "create",
            Decision::Skip => "skip",
            Decision::MarkRepeat => "mark_repeat",
            Decision::MoveCompany => "move_company",
        }
    }

    pub fn parse(s: &str) -> Option<Decision> {
        [
            Decision::Merge,
            Decision::Create,
            Decision::Skip,
            Decision::MarkRepeat,
            Decision::MoveCompany,
        ]
        .into_iter()
        .find(|d| d.as_str() == s)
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
    /// Of `repeats`: rows that repeat an earlier row of this same file (counted once).
    pub in_file: i64,
    /// Of `repeats`: leads already here that the row adds nothing to.
    pub nothing_new: i64,
    /// Rows the sales lead decided in an earlier import, handled the same way again (not in
    /// `review`; in `repeats` when they go to a lead, else left out).
    pub remembered: i64,
}
