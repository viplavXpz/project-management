//! The columns of each table (contract section 1): id, label, kind and who may sort, filter and
//! see them. Column ids are snake_case and stable.

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ColumnKind {
    Text,
    Choice,
    Date,
    Number,
    YesNo,
}

impl ColumnKind {
    pub fn as_str(self) -> &'static str {
        match self {
            ColumnKind::Text => "text",
            ColumnKind::Choice => "choice",
            ColumnKind::Date => "date",
            ColumnKind::Number => "number",
            ColumnKind::YesNo => "yes_no",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Table {
    People,
    Companies,
    Today,
}

impl Table {
    pub fn parse(s: &str) -> Option<Table> {
        match s {
            "people" => Some(Table::People),
            "companies" => Some(Table::Companies),
            "today" => Some(Table::Today),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Table::People => "people",
            Table::Companies => "companies",
            Table::Today => "today",
        }
    }
}

/// One column (or, for `is_column == false`, a filter-only id).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Column {
    pub id: &'static str,
    pub label: &'static str,
    pub kind: ColumnKind,
    pub sortable: bool,
    pub filterable: bool,
    /// Only for callers who hold `sales.see_all`.
    pub see_all_only: bool,
    /// May go into the CSV export.
    pub exportable: bool,
    /// False for `has_email` and `has_number`: filters only, never in a view's `columns`.
    pub is_column: bool,
}

const fn col(id: &'static str, label: &'static str, kind: ColumnKind) -> Column {
    Column {
        id,
        label,
        kind,
        sortable: true,
        filterable: true,
        see_all_only: false,
        exportable: true,
        is_column: true,
    }
}

const fn see_all(c: Column) -> Column {
    Column {
        see_all_only: true,
        ..c
    }
}

const fn no_sort_filter(c: Column) -> Column {
    Column {
        sortable: false,
        filterable: false,
        exportable: false,
        ..c
    }
}

use ColumnKind::{Choice, Date, Number, Text, YesNo};

/// The People table's 30 columns, in the contract's order.
pub const PEOPLE: [Column; 30] = [
    col("name", "Name", Text),
    col("company", "Company", Text),
    col("job_title", "Job title", Text),
    col("status", "Status", Choice),
    col("stage", "Stage", Choice),
    col("follow_up", "Next action", Date),
    col("last_note", "Last note", Text),
    col("tries", "Tries", Number),
    col("last_activity", "Last activity", Date),
    col("last_call", "Last call", Date),
    see_all(col("owner", "Rep", Choice)),
    see_all(col("booked_by", "Booked by", Choice)),
    col("country", "Country", Choice),
    no_sort_filter(col("their_time", "Their time now", Text)),
    col("main_number", "Main number", Text),
    col("email", "Email", Text),
    col("list", "List", Choice),
    col("source", "Source", Choice),
    col("added_on", "Added on", Date),
    col("parked", "Parked", YesNo),
    col("parked_on", "Parked on", Date),
    col("do_not_contact", "Do not contact", YesNo),
    col("no_whatsapp", "No WhatsApp", YesNo),
    col("no_email", "No email", YesNo),
    col("linkedin", "LinkedIn", Text),
    col("location", "Location", Text),
    col("time_zone", "Time zone", Text),
    // India or International (22 Dec 2026).
    col("market", "Market", Choice),
    // Emails sent to the lead, meeting reminders aside (29 Dec 2026). Not on Today.
    col("last_email", "Last email", Date),
    col("emails_sent", "Emails sent", Number),
];

/// The People columns Today does not have.
const NOT_ON_TODAY: [&str; 2] = ["last_email", "emails_sent"];

/// Filter-only ids of People and Today.
pub const FILTER_ONLY: [Column; 6] = [
    Column {
        is_column: false,
        sortable: false,
        exportable: false,
        ..col("never_emailed", "No email sent yet", YesNo)
    },
    Column {
        is_column: false,
        sortable: false,
        exportable: false,
        ..col("has_email", "Has email", YesNo)
    },
    Column {
        is_column: false,
        sortable: false,
        exportable: false,
        ..col("has_number", "Has number", YesNo)
    },
    // What a next action waits for (CRM feedback, 14 Dec); shown inside the Next action cell.
    Column {
        is_column: false,
        sortable: false,
        exportable: false,
        ..col("waiting_for", "Waiting for", Text)
    },
    // A number or country that does not fit the lead's market (22 Dec 2026): flagged, never
    // moved. "No" lists them, the report of leads to decide on.
    Column {
        is_column: false,
        sortable: false,
        exportable: false,
        ..col("market_fit", "Fits its market", YesNo)
    },
    // The client's email is missing (none, or bounced) on a lead at CB, MB, MS, DC or FP, not
    // marked "won't share" (the email rules, 23 Dec 2026): the reminder card's leads.
    Column {
        is_column: false,
        sortable: false,
        exportable: false,
        ..col("needs_email", "Needs email", YesNo)
    },
];

/// Filter-only ids of Companies: the companies with at least one lead in a market (a company
/// has no market of its own, 22 Dec 2026).
pub const COMPANY_FILTER_ONLY: [Column; 1] = [Column {
    is_column: false,
    sortable: false,
    exportable: false,
    ..col("market", "Market", Choice)
}];

pub const COMPANIES: [Column; 11] = [
    col("name", "Name", Text),
    // Prospect (no project yet) or client (one company record, 0097).
    col("stage", "Stage", Choice),
    col("people", "People", Number),
    col("open_leads", "Open leads", Number),
    // How many reps have people there (a company has no owner since 15 Dec).
    col("reps", "Reps", Number),
    col("country", "Country", Choice),
    col("segment", "Segment", Text),
    col("website", "Website", Text),
    col("location", "Location", Text),
    col("last_activity", "Last activity", Date),
    col("added_on", "Added on", Date),
];

/// A column id an older saved view may still name, and the column it means now: Today's "Why
/// now" became Status (the owner's rule C, 23 Dec 2026; the reason moved under the lead's name).
pub fn renamed(table: Table, id: &str) -> Option<&'static str> {
    match (table, id) {
        (Table::Today, "why_now") => Some("status"),
        _ => None,
    }
}

/// The column or filter-only id `id` of `table`.
pub fn find(table: Table, id: &str) -> Option<Column> {
    match table {
        Table::People => PEOPLE
            .iter()
            .chain(FILTER_ONLY.iter())
            .find(|c| c.id == id)
            .copied(),
        Table::Companies => COMPANIES
            .iter()
            .chain(COMPANY_FILTER_ONLY.iter())
            .find(|c| c.id == id)
            .copied(),
        Table::Today => PEOPLE
            .iter()
            .chain(FILTER_ONLY.iter())
            .find(|c| c.id == id && !NOT_ON_TODAY.contains(&c.id))
            .copied()
            .map(|c| Column {
                // Today has no sort and no export.
                sortable: false,
                exportable: false,
                ..c
            }),
    }
}

/// The shown columns of `table` (not the filter-only ids), in the contract's order.
pub fn all(table: Table) -> Vec<Column> {
    match table {
        Table::People => PEOPLE.to_vec(),
        Table::Companies => COMPANIES.to_vec(),
        Table::Today => PEOPLE
            .iter()
            .filter(|c| !NOT_ON_TODAY.contains(&c.id))
            .map(|c| find(Table::Today, c.id).unwrap_or(*c))
            .collect(),
    }
}

/// The default columns, in order (`owner` only for see-all).
pub fn default_columns(table: Table, sees_all: bool) -> Vec<&'static str> {
    match table {
        Table::People => {
            let mut v = vec![
                "name",
                "company",
                "job_title",
                "status",
                "follow_up",
                "last_note",
            ];
            if sees_all {
                v.push("owner");
            }
            v
        }
        Table::Companies => {
            let mut v = vec!["name", "stage", "people", "open_leads"];
            if sees_all {
                v.push("reps");
            }
            v.push("country");
            v
        }
        Table::Today => vec![
            "name",
            "company",
            "job_title",
            "status",
            "last_note",
            "their_time",
        ],
    }
}

/// May this caller use the column at all?
pub fn visible(c: &Column, sees_all: bool) -> bool {
    !c.see_all_only || sees_all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_match_the_contract() {
        assert_eq!(all(Table::People).len(), 30);
        assert_eq!(all(Table::Companies).len(), 11);
        assert_eq!(all(Table::Today).len(), 28);
    }

    #[test]
    fn filter_only_ids_are_not_columns() {
        assert!(!find(Table::People, "has_email").unwrap().is_column);
        assert!(find(Table::Companies, "has_email").is_none());
        assert!(!all(Table::People).iter().any(|c| c.id == "has_number"));
        assert!(!find(Table::People, "needs_email").unwrap().is_column);
        assert!(find(Table::Today, "needs_email").unwrap().filterable);
        assert!(!find(Table::People, "never_emailed").unwrap().is_column);
        assert!(find(Table::Today, "emails_sent").is_none());
        assert!(find(Table::Today, "last_email").is_none());
    }

    #[test]
    fn today_never_sorts_and_why_now_is_status_now() {
        assert!(all(Table::Today).iter().all(|c| !c.sortable));
        assert!(find(Table::Today, "why_now").is_none());
        assert_eq!(renamed(Table::Today, "why_now"), Some("status"));
        assert_eq!(renamed(Table::People, "why_now"), None);
        assert!(default_columns(Table::Today, false).contains(&"status"));
        assert!(find(Table::Today, "tries").unwrap().filterable);
    }

    #[test]
    fn their_time_is_neither_sorted_nor_filtered() {
        let c = find(Table::People, "their_time").unwrap();
        assert!(!c.sortable && !c.filterable && !c.exportable);
    }

    #[test]
    fn owner_and_booked_by_are_for_see_all() {
        assert!(find(Table::People, "owner").unwrap().see_all_only);
        assert!(find(Table::People, "booked_by").unwrap().see_all_only);
        assert!(find(Table::Companies, "owner").is_none());
        assert!(!find(Table::Companies, "reps").unwrap().see_all_only);
        assert!(
            default_columns(Table::People, false)
                .iter()
                .all(|c| *c != "owner")
        );
        assert!(default_columns(Table::People, true).contains(&"owner"));
    }
}
