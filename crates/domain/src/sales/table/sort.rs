//! The `sort` grammar (contract section 2.1): `<column>:<asc|desc>`, one column.

use super::columns::{self, Table};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sort {
    pub column: String,
    pub desc: bool,
}

impl Default for Sort {
    fn default() -> Self {
        Sort {
            column: "name".into(),
            desc: false,
        }
    }
}

impl Sort {
    /// `name:asc`
    pub fn text(&self) -> String {
        format!("{}:{}", self.column, if self.desc { "desc" } else { "asc" })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SortError {
    pub message: String,
    pub reason: SortReason,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortReason {
    UnknownColumn,
    NotAllowed,
    Invalid,
}

impl SortError {
    pub fn code(&self) -> &'static str {
        "invalid_sort"
    }
}

impl std::fmt::Display for SortError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for SortError {}

fn bad(reason: SortReason, message: &str) -> SortError {
    SortError {
        message: message.to_string(),
        reason,
    }
}

/// Parse `sort`. `name` alone means ascending. Today never sorts. A column the caller may not
/// see, or one that cannot be sorted, is refused.
pub fn parse_sort(table: Table, sees_all: bool, raw: &str) -> Result<Sort, SortError> {
    if table == Table::Today {
        return Err(bad(SortReason::Invalid, "Today keeps its own order."));
    }
    let (column, dir) = match raw.split_once(':') {
        Some((c, d)) => (c, d),
        None => (raw, "asc"),
    };
    let desc = match dir {
        "asc" => false,
        "desc" => true,
        _ => {
            return Err(bad(
                SortReason::Invalid,
                "A sort goes up (asc) or down (desc).",
            ));
        }
    };
    let Some(c) = columns::find(table, column).filter(|c| c.is_column) else {
        return Err(bad(
            SortReason::UnknownColumn,
            "That column cannot be sorted.",
        ));
    };
    if !columns::visible(&c, sees_all) {
        return Err(bad(SortReason::NotAllowed, "That column cannot be sorted."));
    }
    if !c.sortable {
        return Err(bad(SortReason::Invalid, "That column cannot be sorted."));
    }
    Ok(Sort {
        column: column.to_string(),
        desc,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_sortable_column_both_ways() {
        for table in [Table::People, Table::Companies] {
            for c in columns::all(table).iter().filter(|c| c.sortable) {
                for dir in ["asc", "desc"] {
                    let s = parse_sort(table, true, &format!("{}:{dir}", c.id)).unwrap();
                    assert_eq!(s.column, c.id);
                    assert_eq!(s.desc, dir == "desc");
                }
            }
        }
    }

    #[test]
    fn a_bare_column_is_ascending() {
        assert_eq!(
            parse_sort(Table::People, false, "name").unwrap(),
            Sort::default()
        );
        assert_eq!(Sort::default().text(), "name:asc");
    }

    #[test]
    fn refusals() {
        assert!(parse_sort(Table::People, true, "their_time:asc").is_err());
        assert!(parse_sort(Table::People, true, "nothing:asc").is_err());
        assert!(parse_sort(Table::People, true, "name:up").is_err());
        assert!(parse_sort(Table::People, true, "has_email:asc").is_err());
        assert!(parse_sort(Table::People, true, "").is_err());
        assert!(parse_sort(Table::Companies, true, "tries:asc").is_err());
        assert_eq!(
            parse_sort(Table::Today, true, "name:asc")
                .unwrap_err()
                .message,
            "Today keeps its own order."
        );
        assert_eq!(
            parse_sort(Table::People, true, "x:asc").unwrap_err().code(),
            "invalid_sort"
        );
    }

    #[test]
    fn owner_and_booked_by_need_see_all() {
        assert!(parse_sort(Table::People, false, "owner:asc").is_err());
        assert!(parse_sort(Table::People, false, "booked_by:desc").is_err());
        assert!(parse_sort(Table::Companies, false, "owner:asc").is_err());
        assert!(parse_sort(Table::People, true, "owner:asc").is_ok());
    }
}
