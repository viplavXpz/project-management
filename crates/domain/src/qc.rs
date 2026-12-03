//! QC by a colleague (the team runs itself, slice 3): where a request stands.

use serde::{Deserialize, Serialize};
use strum::{EnumIter, IntoEnumIterator};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, EnumIter, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum QcState {
    Asked,
    Passed,
    NeedsWork,
    /// Taken back, or the checker left.
    Withdrawn,
    /// The version changed (or was shared, deleted or archived) since: not checked.
    Reset,
}

impl QcState {
    pub fn as_str(self) -> &'static str {
        match self {
            QcState::Asked => "asked",
            QcState::Passed => "passed",
            QcState::NeedsWork => "needs_work",
            QcState::Withdrawn => "withdrawn",
            QcState::Reset => "reset",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        QcState::iter().find(|q| q.as_str() == s)
    }
}
