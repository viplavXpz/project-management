//! The sales tables' data side: paged, filtered, sorted reads of People and Companies, Today's
//! filters, saved views, bulk changes with Undo, and the export's rows. Every function runs on a
//! connection inside `with_user`, so the caller's row rules apply to every filter, sort, count
//! and change: a rep reaches only their own leads.

use chrono::NaiveDate;
use domain::sales::status::StatusNames;
use domain::sales::table::{Filter, Sort};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub mod bulk;
pub mod query;
pub mod views;

/// What a filter needs to know about the caller and the studio.
#[derive(Debug, Clone)]
pub struct Ctx<'a> {
    /// The caller's own calendar day (their `day.rep` zone).
    pub today: NaiveDate,
    /// That zone's IANA name, for reading a moment as a day.
    pub zone: &'a str,
    pub statuses: &'a StatusNames,
}

/// A request to a table: search words, filters (the old parameters already turned into
/// filters) and a sort.
#[derive(Debug, Clone, Default)]
pub struct TableQuery {
    /// Escaped search words (`domain::sales::crm::search::terms`).
    pub terms: Vec<String>,
    pub filters: Vec<Filter>,
    pub sort: Sort,
}

/// Where the next page starts: the previous page's last (sort value, id), for one sort.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageCursor {
    pub column: String,
    pub desc: bool,
    /// The last row's sort value as text; null when it had none (empty values are last).
    pub value: Option<String>,
    pub id: Uuid,
}
