//! The view document (contract section 6): columns with widths, a sort and filter strings.
//! Checked on write (unknown parts are refused) and cleaned on read (unknown parts are dropped
//! and listed).

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use super::columns::{self, Table};
use super::filter::{self, Choices, Condition, Reason, parse_one, pct_encode, split};
use super::sort::{SortReason, parse_sort};

pub const MAX_COLUMNS: usize = 40;
pub const MIN_WIDTH: u32 = 48;
pub const MAX_WIDTH: u32 = 800;
pub const MAX_VIEWS: i64 = 30;
pub const NAME_MAX_CHARS: usize = 60;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct ViewColumn {
    pub id: String,
    /// Whole pixels, 48 to 800; absent: the column's default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, utoipa::ToSchema)]
pub struct ViewDoc {
    #[serde(default)]
    pub columns: Vec<ViewColumn>,
    /// The `sort` grammar, or null (Today: always null).
    #[serde(default)]
    pub sort: Option<String>,
    /// The `f` strings, verbatim (not URL-encoded). At most 12.
    #[serde(default)]
    pub filters: Vec<String>,
}

/// What a clean-up took out of a view on read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, utoipa::ToSchema)]
pub struct Dropped {
    /// `column`, `filter` or `sort`.
    pub kind: String,
    /// The column id or the filter string.
    pub what: String,
    /// `unknown_column`, `unknown_value`, `not_allowed` or `invalid`.
    pub reason: String,
}

fn dropped(kind: &str, what: &str, reason: &str) -> Dropped {
    Dropped {
        kind: kind.into(),
        what: what.into(),
        reason: reason.into(),
    }
}

/// A view that cannot be saved (`422 invalid_view`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ViewError {
    pub message: String,
}

impl ViewError {
    pub fn code(&self) -> &'static str {
        "invalid_view"
    }
}

impl std::fmt::Display for ViewError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ViewError {}

fn refuse(message: impl Into<String>) -> ViewError {
    ViewError {
        message: message.into(),
    }
}

/// The name of a view, trimmed; `None` when it is not 1 to 60 characters.
pub fn clean_name(raw: &str) -> Option<String> {
    let t = raw.trim();
    if t.chars().any(char::is_control) {
        return None;
    }
    (1..=NAME_MAX_CHARS)
        .contains(&t.chars().count())
        .then(|| t.to_string())
}

/// Put `name` first, once.
fn name_first(cols: &mut Vec<ViewColumn>) {
    let at = cols.iter().position(|c| c.id == "name");
    let name = match at {
        Some(i) => cols.remove(i),
        None => ViewColumn {
            id: "name".into(),
            width: None,
        },
    };
    cols.insert(0, name);
}

/// The columns with an old id under its new name (Today's `why_now` is `status` since 23 Dec
/// 2026). An old id whose new column is listed too is left out, so no column is listed twice.
fn renamed_columns(table: Table, cols: &[ViewColumn]) -> Vec<ViewColumn> {
    let named: HashSet<&str> = cols
        .iter()
        .filter(|c| columns::renamed(table, &c.id).is_none())
        .map(|c| c.id.as_str())
        .collect();
    let mut taken = HashSet::new();
    cols.iter()
        .filter_map(|c| match columns::renamed(table, &c.id) {
            None => Some(c.clone()),
            Some(new) if named.contains(new) || !taken.insert(new) => None,
            Some(new) => Some(ViewColumn {
                id: new.into(),
                width: c.width,
            }),
        })
        .collect()
}

/// Check a view for a write: unknown or not-visible columns, a bad width, a sort or filter the
/// parsers refuse are all refused. `name` is put first when it is missing or elsewhere.
pub fn check_view(table: Table, sees_all: bool, doc: &ViewDoc) -> Result<ViewDoc, ViewError> {
    if doc.columns.len() > MAX_COLUMNS {
        return Err(refuse(format!("At most {MAX_COLUMNS} columns.")));
    }
    let cols = renamed_columns(table, &doc.columns);
    let mut seen = HashSet::new();
    for c in &cols {
        let Some(col) = columns::find(table, &c.id).filter(|x| x.is_column) else {
            return Err(refuse(format!("'{}' is not a column of this table.", c.id)));
        };
        if !columns::visible(&col, sees_all) {
            return Err(refuse(format!("'{}' is not a column you can use.", c.id)));
        }
        if !seen.insert(c.id.clone()) {
            return Err(refuse(format!("'{}' is listed twice.", c.id)));
        }
        if let Some(w) = c.width
            && !(MIN_WIDTH..=MAX_WIDTH).contains(&w)
        {
            return Err(refuse(format!(
                "A width is {MIN_WIDTH} to {MAX_WIDTH} pixels."
            )));
        }
    }
    let sort = match doc.sort.as_deref().filter(|s| !s.is_empty()) {
        None => None,
        Some(s) => {
            parse_sort(table, sees_all, s).map_err(|e| refuse(e.message))?;
            Some(s.to_string())
        }
    };
    filter::parse_filters(table, sees_all, &doc.filters).map_err(|e| refuse(e.message))?;
    let mut columns = cols;
    name_first(&mut columns);
    Ok(ViewDoc {
        columns,
        sort,
        filters: doc.filters.clone(),
    })
}

/// The values that still exist, for the choices a view can name. `None`: not checked (country,
/// source and stage are never pruned).
#[derive(Debug, Clone, Default)]
pub struct Known {
    /// Status keys and shown codes, lower-cased.
    pub statuses: Option<HashSet<String>>,
    /// Rep user ids (owner and booked by), lower-case hyphenated.
    pub reps: Option<HashSet<String>>,
    /// List ids.
    pub lists: Option<HashSet<String>>,
}

impl Known {
    fn set_for(&self, column: &str) -> Option<&HashSet<String>> {
        match column {
            "status" => self.statuses.as_ref(),
            "owner" | "booked_by" => self.reps.as_ref(),
            "list" => self.lists.as_ref(),
            _ => None,
        }
    }
}

fn rebuild(column: &str, cond: &str, ch: &Choices) -> String {
    let mut parts: Vec<String> = ch.ids.iter().map(|i| pct_encode(i)).collect();
    if ch.none {
        parts.push(filter::NONE_TOKEN.to_string());
    }
    format!("{column}:{cond}:{}", parts.join(","))
}

/// Clean a stored view for a read: drop what no longer exists or is not for this caller, and
/// say what was dropped. Never fails; the stored row is not rewritten.
pub fn clean_view(
    table: Table,
    sees_all: bool,
    doc: &ViewDoc,
    known: &Known,
) -> (ViewDoc, Vec<Dropped>) {
    let mut out = Vec::new();
    let mut cols: Vec<ViewColumn> = Vec::new();
    let mut seen = HashSet::new();
    for c in renamed_columns(table, &doc.columns)
        .iter()
        .take(MAX_COLUMNS)
    {
        match columns::find(table, &c.id).filter(|x| x.is_column) {
            None => out.push(dropped("column", &c.id, "unknown_column")),
            Some(col) if !columns::visible(&col, sees_all) => {
                out.push(dropped("column", &c.id, "not_allowed"));
            }
            Some(_) if !seen.insert(c.id.clone()) => out.push(dropped("column", &c.id, "invalid")),
            Some(_) => cols.push(ViewColumn {
                id: c.id.clone(),
                width: c.width.filter(|w| (MIN_WIDTH..=MAX_WIDTH).contains(w)),
            }),
        }
    }
    for extra in doc.columns.iter().skip(MAX_COLUMNS) {
        out.push(dropped("column", &extra.id, "invalid"));
    }
    name_first(&mut cols);

    let sort = match doc.sort.as_deref().filter(|s| !s.is_empty()) {
        None => None,
        Some(s) => match parse_sort(table, sees_all, s) {
            Ok(_) => Some(s.to_string()),
            Err(e) => {
                let reason = match e.reason {
                    SortReason::UnknownColumn => "unknown_column",
                    SortReason::NotAllowed => "not_allowed",
                    SortReason::Invalid => "invalid",
                };
                out.push(dropped("sort", s, reason));
                None
            }
        },
    };

    let mut filters = Vec::new();
    for (i, raw) in doc.filters.iter().enumerate() {
        if i >= filter::MAX_FILTERS {
            out.push(dropped("filter", raw, "invalid"));
            continue;
        }
        match parse_one(table, sees_all, i + 1, raw) {
            Err(e) => {
                let reason = match e.reason {
                    Reason::UnknownColumn => "unknown_column",
                    Reason::NotAllowed => "not_allowed",
                    Reason::Invalid => "invalid",
                };
                out.push(dropped("filter", raw, reason));
            }
            Ok(f) => {
                let (column, cond_name, _) = split(raw);
                let (cond_name, ch) = match &f.condition {
                    Condition::AnyOf(ch) if cond_name == "any_of" => ("any_of", Some(ch)),
                    Condition::NoneOf(ch) => ("none_of", Some(ch)),
                    _ => ("", None),
                };
                let known_set = known.set_for(column);
                match (ch, known_set) {
                    (Some(ch), Some(set)) if !cond_name.is_empty() => {
                        let kept: Vec<String> = ch
                            .ids
                            .iter()
                            .filter(|id| set.contains(&id.to_lowercase()))
                            .cloned()
                            .collect();
                        if kept.len() == ch.ids.len() {
                            filters.push(raw.clone());
                        } else if kept.is_empty() && !ch.none {
                            out.push(dropped("filter", raw, "unknown_value"));
                        } else {
                            out.push(dropped("filter", raw, "unknown_value"));
                            filters.push(rebuild(
                                column,
                                cond_name,
                                &Choices {
                                    ids: kept,
                                    none: ch.none,
                                },
                            ));
                        }
                    }
                    _ => filters.push(raw.clone()),
                }
            }
        }
    }
    (
        ViewDoc {
            columns: cols,
            sort,
            filters,
        },
        out,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(cols: &[&str], sort: Option<&str>, filters: &[&str]) -> ViewDoc {
        ViewDoc {
            columns: cols
                .iter()
                .map(|c| ViewColumn {
                    id: (*c).into(),
                    width: None,
                })
                .collect(),
            sort: sort.map(Into::into),
            filters: filters.iter().map(|s| (*s).into()).collect(),
        }
    }

    #[test]
    fn name_is_put_first() {
        let d = check_view(
            Table::People,
            false,
            &doc(&["status", "name", "company"], None, &[]),
        )
        .unwrap();
        let ids: Vec<&str> = d.columns.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, ["name", "status", "company"]);
        let d = check_view(Table::People, false, &doc(&["status"], None, &[])).unwrap();
        assert_eq!(d.columns[0].id, "name");
    }

    #[test]
    fn a_write_refuses_what_a_read_drops() {
        let t = Table::People;
        assert!(check_view(t, true, &doc(&["name", "nope"], None, &[])).is_err());
        assert!(check_view(t, false, &doc(&["name", "owner"], None, &[])).is_err());
        assert!(check_view(t, true, &doc(&["name", "name"], None, &[])).is_err());
        assert!(check_view(t, true, &doc(&["has_email"], None, &[])).is_err());
        assert!(check_view(t, true, &doc(&["name"], Some("their_time:asc"), &[])).is_err());
        assert!(check_view(t, true, &doc(&["name"], None, &["tries:gte:many"])).is_err());
        let many: Vec<String> = (0..13).map(|_| "parked:no".to_string()).collect();
        let d = ViewDoc {
            filters: many,
            ..Default::default()
        };
        assert!(check_view(t, true, &d).is_err());
        assert!(check_view(Table::Today, true, &doc(&["name"], Some("name:asc"), &[])).is_err());
        // Why now is Status now (23 Dec 2026): an older view still saves, under the new id.
        let saved = check_view(
            Table::Today,
            true,
            &doc(&["name", "why_now"], None, &["tries:gte:1"]),
        )
        .unwrap();
        assert_eq!(ids(&saved), ["name", "status"]);
        let both = check_view(Table::Today, true, &doc(&["why_now", "status"], None, &[])).unwrap();
        assert_eq!(ids(&both), ["name", "status"]);
        assert!(check_view(Table::People, true, &doc(&["name", "why_now"], None, &[])).is_err());
    }

    fn ids(d: &ViewDoc) -> Vec<&str> {
        d.columns.iter().map(|c| c.id.as_str()).collect()
    }

    #[test]
    fn a_read_shows_why_now_as_status() {
        let mut d = doc(&["name", "why_now", "last_note"], None, &[]);
        d.columns[1].width = Some(240);
        let (clean, dropped) = clean_view(Table::Today, false, &d, &Known::default());
        assert!(dropped.is_empty(), "{dropped:?}");
        assert_eq!(ids(&clean), ["name", "status", "last_note"]);
        assert_eq!(clean.columns[1].width, Some(240));
        let (clean, dropped) = clean_view(
            Table::Today,
            false,
            &doc(&["name", "status", "why_now"], None, &[]),
            &Known::default(),
        );
        assert!(dropped.is_empty());
        assert_eq!(ids(&clean), ["name", "status"]);
    }

    #[test]
    fn widths_are_48_to_800() {
        let mut d = doc(&["name"], None, &[]);
        d.columns[0].width = Some(47);
        assert!(check_view(Table::People, true, &d).is_err());
        d.columns[0].width = Some(801);
        assert!(check_view(Table::People, true, &d).is_err());
        d.columns[0].width = Some(48);
        assert!(check_view(Table::People, true, &d).is_ok());
        d.columns[0].width = Some(800);
        assert!(check_view(Table::People, true, &d).is_ok());
    }

    #[test]
    fn at_most_forty_columns() {
        let d = doc(&["name"; 41], None, &[]);
        assert!(check_view(Table::People, true, &d).is_err());
    }

    #[test]
    fn a_read_drops_unknown_columns_sorts_and_filters_and_says_so() {
        let d = doc(
            &["name", "gone_column", "owner", "status"],
            Some("gone_column:asc"),
            &[
                "gone_column:contains:x",
                "owner:any_of:00000000-0000-0000-0000-000000000000",
                "country:any_of:IN",
                "tries:gte:many",
            ],
        );
        let (clean, dropped) = clean_view(Table::People, false, &d, &Known::default());
        let ids: Vec<&str> = clean.columns.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, ["name", "status"]);
        assert_eq!(clean.sort, None);
        assert_eq!(clean.filters, vec!["country:any_of:IN".to_string()]);
        let reasons: Vec<(&str, &str)> = dropped
            .iter()
            .map(|d| (d.kind.as_str(), d.reason.as_str()))
            .collect();
        assert!(reasons.contains(&("column", "unknown_column")));
        assert!(reasons.contains(&("column", "not_allowed")));
        assert!(reasons.contains(&("sort", "unknown_column")));
        assert!(reasons.contains(&("filter", "unknown_column")));
        assert!(reasons.contains(&("filter", "not_allowed")));
        assert!(reasons.contains(&("filter", "invalid")));
        assert_eq!(dropped.len(), 6);
    }

    #[test]
    fn a_gone_status_or_rep_is_pruned_and_the_filter_goes_when_nothing_is_left() {
        let known = Known {
            statuses: Some(["cb".to_string(), "ni".to_string()].into_iter().collect()),
            reps: Some(HashSet::new()),
            lists: None,
        };
        let d = doc(
            &["name"],
            None,
            &[
                "status:any_of:CB,GONE",
                "status:any_of:GONE",
                "owner:any_of:00000000-0000-0000-0000-000000000001,_none",
                "status:none_of:NI",
            ],
        );
        let (clean, dropped) = clean_view(Table::People, true, &d, &known);
        assert_eq!(
            clean.filters,
            vec![
                "status:any_of:CB".to_string(),
                "owner:any_of:_none".to_string(),
                "status:none_of:NI".to_string(),
            ]
        );
        assert_eq!(dropped.len(), 3);
        assert!(
            dropped
                .iter()
                .all(|d| d.kind == "filter" && d.reason == "unknown_value")
        );
    }

    #[test]
    fn a_clean_view_reads_back_unchanged() {
        let d = doc(
            &["name", "status"],
            Some("name:desc"),
            &["country:any_of:IN,_none"],
        );
        let (clean, dropped) = clean_view(Table::People, true, &d, &Known::default());
        assert_eq!(clean, d);
        assert!(dropped.is_empty());
    }

    #[test]
    fn names_are_one_to_sixty_characters() {
        assert_eq!(clean_name("  Dubai  ").as_deref(), Some("Dubai"));
        assert!(clean_name("   ").is_none());
        assert!(clean_name(&"x".repeat(61)).is_none());
        assert!(clean_name("a\u{0}b").is_none());
        assert!(clean_name("a\nb").is_none());
        assert!(clean_name(&"é".repeat(60)).is_some());
    }
}
