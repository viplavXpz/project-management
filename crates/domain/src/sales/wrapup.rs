//! The wrap-up after a call (request body of `POST /api/sales/people/{id}/wrap-up`, contract
//! C5.1). Validation lives with lane A.

use serde::{Deserialize, Serialize};

use super::ids::SalesCallId;
use super::status::SetStatus;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum CallSource {
    /// Through the calling provider in the browser.
    Browser,
    /// From the rep's own phone ("Call from my phone").
    Phone,
}

impl CallSource {
    pub fn as_str(self) -> &'static str {
        match self {
            CallSource::Browser => "browser",
            CallSource::Phone => "phone",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct WrapUp {
    pub call_id: Option<SalesCallId>,
    pub source: CallSource,
    pub connected: bool,
    pub number_e164: Option<String>,
    pub status: Option<SetStatus>,
    pub remark: Option<String>,
    /// "Later today" (connected calls only): a call-back (CB) a few hours on, by the studio's
    /// `day.later_today` setting, or the next working morning when that is past the rep's
    /// working hours. The server sets the follow-up; a status sent with it must be CB.
    #[serde(default)]
    pub later_today: bool,
    /// "Call from my phone": one key per press (CRM feedback, 14 Dec). The same key saved again
    /// answers the first save instead of a second call; a new press is a new call.
    #[serde(default)]
    pub client_key: Option<uuid::Uuid>,
}
