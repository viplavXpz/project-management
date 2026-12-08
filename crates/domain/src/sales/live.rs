//! Live-update topics of the sales area (stored in `app.live_events.topic`).

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SalesTopic {
    #[serde(rename = "sales_today")]
    Today,
    #[serde(rename = "sales_inbox")]
    Inbox,
    #[serde(rename = "sales_person")]
    Person,
    #[serde(rename = "sales_calls")]
    Calls,
    #[serde(rename = "sales_board")]
    Board,
}

impl SalesTopic {
    pub const ALL: [SalesTopic; 5] = [
        SalesTopic::Today,
        SalesTopic::Inbox,
        SalesTopic::Person,
        SalesTopic::Calls,
        SalesTopic::Board,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            SalesTopic::Today => "sales_today",
            SalesTopic::Inbox => "sales_inbox",
            SalesTopic::Person => "sales_person",
            SalesTopic::Calls => "sales_calls",
            SalesTopic::Board => "sales_board",
        }
    }

    pub fn parse(s: &str) -> Option<SalesTopic> {
        SalesTopic::ALL.into_iter().find(|t| t.as_str() == s)
    }
}
