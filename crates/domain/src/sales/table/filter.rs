//! The `f` filter grammar (contract section 2.2): `<column>:<condition>[:<values>]`.

use chrono::NaiveDate;
use uuid::Uuid;

use super::columns::{self, ColumnKind, Table};

pub const MAX_FILTERS: usize = 12;
pub const MAX_CHOICE_VALUES: usize = 50;
pub const MAX_TEXT_CHARS: usize = 80;
pub const NUMBER_MAX: i64 = 1_000_000;
/// The token for "no value" in a choice list.
pub const NONE_TOKEN: &str = "_none";

/// The values of an `any_of` / `none_of`: ids, and whether "no value" was asked for.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Choices {
    pub ids: Vec<String>,
    pub none: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Condition {
    Contains(String),
    NotContains(String),
    /// Text: no value or only spaces.
    Empty,
    NotEmpty,
    AnyOf(Choices),
    NoneOf(Choices),
    Today,
    Late,
    Next7,
    Last7,
    Last30,
    Before(NaiveDate),
    After(NaiveDate),
    Between(NaiveDate, NaiveDate),
    /// Date: no date.
    DateEmpty,
    Eq(i64),
    Gte(i64),
    Lte(i64),
    NumBetween(i64, i64),
    Yes,
    No,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Filter {
    pub column: String,
    pub kind: ColumnKind,
    pub condition: Condition,
}

/// Why a filter was refused (the API's `422 invalid_filter`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilterError {
    /// 1-based position among the `f` parameters; 0 when it is about the whole list.
    pub index: usize,
    pub column: String,
    pub reason: Reason,
    pub message: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    UnknownColumn,
    NotAllowed,
    Invalid,
}

impl FilterError {
    pub fn code(&self) -> &'static str {
        "invalid_filter"
    }
}

impl std::fmt::Display for FilterError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for FilterError {}

fn err(index: usize, column: &str, reason: Reason, what: impl Into<String>) -> FilterError {
    let what = what.into();
    let message = if index == 0 {
        what
    } else if column.is_empty() {
        format!("Filter {index}: {what}")
    } else {
        format!("Filter {index} ({column}): {what}")
    };
    FilterError {
        index,
        column: column.to_string(),
        reason,
        message,
    }
}

/// Percent-decode once. A sequence that is not valid is kept as typed (a hand-written link).
pub fn pct_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2]))
        {
            out.push(h * 16 + l);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| s.to_string())
}

fn hex(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Percent-encode a value for a comma-joined list (everything but unreserved characters).
pub fn pct_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Split `<column>:<condition>[:<values>]` on the first two colons.
pub fn split(raw: &str) -> (&str, &str, Option<&str>) {
    let mut it = raw.splitn(3, ':');
    let column = it.next().unwrap_or("");
    let condition = it.next().unwrap_or("");
    (column, condition, it.next())
}

fn date_of(index: usize, col: &str, v: &str) -> Result<NaiveDate, FilterError> {
    NaiveDate::parse_from_str(v.trim(), "%Y-%m-%d").map_err(|_| {
        err(
            index,
            col,
            Reason::Invalid,
            format!("'{v}' is not a date (use YYYY-MM-DD)."),
        )
    })
}

fn number_of(index: usize, col: &str, v: &str) -> Result<i64, FilterError> {
    let t = v.trim();
    let bad = || {
        err(
            index,
            col,
            Reason::Invalid,
            format!("'{v}' is not a number."),
        )
    };
    if t.is_empty() || !t.bytes().all(|b| b.is_ascii_digit()) || t.len() > 9 {
        return Err(bad());
    }
    let n: i64 = t.parse().map_err(|_| bad())?;
    if n > NUMBER_MAX {
        return Err(err(
            index,
            col,
            Reason::Invalid,
            format!("'{v}' is more than {NUMBER_MAX}."),
        ));
    }
    Ok(n)
}

/// One choice value, checked for the column's kind of id.
fn choice_value(index: usize, col: &str, v: &str) -> Result<String, FilterError> {
    match col {
        "owner" | "booked_by" | "list" => {
            Uuid::parse_str(v.trim())
                .map(|u| u.to_string())
                .map_err(|_| {
                    err(
                        index,
                        col,
                        Reason::Invalid,
                        format!("'{v}' is not a valid id."),
                    )
                })
        }
        "country" => {
            let t = v.trim();
            if t.len() == 2 && t.bytes().all(|b| b.is_ascii_alphabetic()) {
                Ok(t.to_ascii_uppercase())
            } else {
                Err(err(
                    index,
                    col,
                    Reason::Invalid,
                    format!("'{v}' is not a country code."),
                ))
            }
        }
        // A status, stage or source that names nothing is not an error: it matches nobody.
        _ => Ok(v.trim().to_string()),
    }
}

/// Parse one `f` string. `index` is its 1-based place (0: not part of a list).
pub fn parse_one(
    table: Table,
    sees_all: bool,
    index: usize,
    raw: &str,
) -> Result<Filter, FilterError> {
    let (column, condition, values) = split(raw);
    let Some(c) = columns::find(table, column) else {
        return Err(err(
            index,
            column,
            Reason::UnknownColumn,
            "that column does not exist.",
        ));
    };
    if !columns::visible(&c, sees_all) {
        let what = match column {
            "owner" => "Rep is only for the sales manager.".to_string(),
            "booked_by" => "Booked by is only for the sales manager.".to_string(),
            _ => "that column is not for you.".to_string(),
        };
        return Err(err(index, column, Reason::NotAllowed, what));
    }
    if !c.filterable {
        return Err(err(
            index,
            column,
            Reason::Invalid,
            "that column cannot be filtered.",
        ));
    }
    let none_expected = |cond: Condition| -> Result<Condition, FilterError> {
        if values.is_some_and(|v| !v.is_empty()) {
            Err(err(
                index,
                column,
                Reason::Invalid,
                format!("'{condition}' takes no value."),
            ))
        } else {
            Ok(cond)
        }
    };
    let one_value = || -> Result<&str, FilterError> {
        values.filter(|v| !v.is_empty()).ok_or_else(|| {
            err(
                index,
                column,
                Reason::Invalid,
                format!("'{condition}' needs a value."),
            )
        })
    };
    let two_values = || -> Result<(String, String), FilterError> {
        let v = one_value()?;
        let parts: Vec<String> = v.split(',').map(pct_decode).collect();
        if parts.len() != 2 {
            return Err(err(
                index,
                column,
                Reason::Invalid,
                format!("'{condition}' needs two values, separated by a comma."),
            ));
        }
        Ok((parts[0].clone(), parts[1].clone()))
    };
    let cond = match (c.kind, condition) {
        (ColumnKind::Text, "contains" | "not_contains") => {
            let text = pct_decode(one_value()?);
            if text.trim().is_empty() {
                return Err(err(index, column, Reason::Invalid, "the text is empty."));
            }
            if text.chars().any(char::is_control) {
                return Err(err(
                    index,
                    column,
                    Reason::Invalid,
                    "the text cannot hold control characters.",
                ));
            }
            if text.chars().count() > MAX_TEXT_CHARS {
                return Err(err(
                    index,
                    column,
                    Reason::Invalid,
                    format!("the text is longer than {MAX_TEXT_CHARS} characters."),
                ));
            }
            if condition == "contains" {
                Condition::Contains(text)
            } else {
                Condition::NotContains(text)
            }
        }
        (ColumnKind::Text, "empty") => none_expected(Condition::Empty)?,
        (ColumnKind::Text, "not_empty") => none_expected(Condition::NotEmpty)?,
        (ColumnKind::Choice, "any_of" | "none_of") => {
            let list = one_value()?;
            let parts: Vec<&str> = list.split(',').collect();
            if parts.len() > MAX_CHOICE_VALUES {
                return Err(err(
                    index,
                    column,
                    Reason::Invalid,
                    format!("at most {MAX_CHOICE_VALUES} values."),
                ));
            }
            let mut ch = Choices::default();
            for p in parts {
                let v = pct_decode(p);
                if v.trim().is_empty() {
                    return Err(err(index, column, Reason::Invalid, "a value is empty."));
                }
                if v.chars().any(char::is_control) {
                    return Err(err(
                        index,
                        column,
                        Reason::Invalid,
                        "a value cannot hold control characters.",
                    ));
                }
                if v == NONE_TOKEN {
                    ch.none = true;
                    continue;
                }
                let v = choice_value(index, column, &v)?;
                if !ch.ids.contains(&v) {
                    ch.ids.push(v);
                }
            }
            if condition == "any_of" {
                Condition::AnyOf(ch)
            } else {
                Condition::NoneOf(ch)
            }
        }
        (ColumnKind::Choice, "empty") => none_expected(Condition::AnyOf(Choices {
            ids: Vec::new(),
            none: true,
        }))?,
        (ColumnKind::Date, "today") => none_expected(Condition::Today)?,
        (ColumnKind::Date, "late") => none_expected(Condition::Late)?,
        (ColumnKind::Date, "next_7") => none_expected(Condition::Next7)?,
        (ColumnKind::Date, "last_7") => none_expected(Condition::Last7)?,
        (ColumnKind::Date, "last_30") => none_expected(Condition::Last30)?,
        (ColumnKind::Date, "empty") => none_expected(Condition::DateEmpty)?,
        (ColumnKind::Date, "before") => {
            Condition::Before(date_of(index, column, &pct_decode(one_value()?))?)
        }
        (ColumnKind::Date, "after") => {
            Condition::After(date_of(index, column, &pct_decode(one_value()?))?)
        }
        (ColumnKind::Date, "between") => {
            let (a, b) = two_values()?;
            let (from, to) = (date_of(index, column, &a)?, date_of(index, column, &b)?);
            if from > to {
                return Err(err(
                    index,
                    column,
                    Reason::Invalid,
                    "the first date is after the second.",
                ));
            }
            Condition::Between(from, to)
        }
        (ColumnKind::Number, "eq") => {
            Condition::Eq(number_of(index, column, &pct_decode(one_value()?))?)
        }
        (ColumnKind::Number, "gte") => {
            Condition::Gte(number_of(index, column, &pct_decode(one_value()?))?)
        }
        (ColumnKind::Number, "lte") => {
            Condition::Lte(number_of(index, column, &pct_decode(one_value()?))?)
        }
        (ColumnKind::Number, "between") => {
            let (a, b) = two_values()?;
            let (low, high) = (number_of(index, column, &a)?, number_of(index, column, &b)?);
            if low > high {
                return Err(err(
                    index,
                    column,
                    Reason::Invalid,
                    "the first number is more than the second.",
                ));
            }
            Condition::NumBetween(low, high)
        }
        (ColumnKind::YesNo, "yes") => none_expected(Condition::Yes)?,
        (ColumnKind::YesNo, "no") => none_expected(Condition::No)?,
        _ => {
            return Err(err(
                index,
                column,
                Reason::Invalid,
                format!("'{condition}' does not fit this column."),
            ));
        }
    };
    Ok(Filter {
        column: column.to_string(),
        kind: c.kind,
        condition: cond,
    })
}

/// Parse the `f` parameters. At most 12; each checked against its column's kind.
pub fn parse_filters(
    table: Table,
    sees_all: bool,
    raw: &[String],
) -> Result<Vec<Filter>, FilterError> {
    if raw.len() > MAX_FILTERS {
        return Err(err(
            0,
            "",
            Reason::Invalid,
            format!("At most {MAX_FILTERS} filters."),
        ));
    }
    raw.iter()
        .enumerate()
        .map(|(i, r)| parse_one(table, sees_all, i + 1, r))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(raw: &str) -> Result<Vec<Filter>, FilterError> {
        parse_filters(Table::People, true, &[raw.to_string()])
    }

    fn cond(raw: &str) -> Condition {
        p(raw).unwrap().remove(0).condition
    }

    fn bad(raw: &str) -> FilterError {
        p(raw).unwrap_err()
    }

    #[test]
    fn text_conditions() {
        assert_eq!(
            cond("name:contains:anita%20rao"),
            Condition::Contains("anita rao".into())
        );
        assert_eq!(
            cond("name:not_contains:x"),
            Condition::NotContains("x".into())
        );
        assert_eq!(cond("job_title:empty"), Condition::Empty);
        assert_eq!(cond("job_title:not_empty"), Condition::NotEmpty);
        // commas in text need no escaping
        assert_eq!(cond("name:contains:a,b"), Condition::Contains("a,b".into()));
        // a colon inside the text stays in the text
        assert_eq!(cond("name:contains:a:b"), Condition::Contains("a:b".into()));
    }

    #[test]
    fn text_refusals() {
        assert!(bad("name:contains").message.contains("needs a value"));
        assert!(bad("name:contains:").message.contains("needs a value"));
        assert!(bad("name:empty:x").message.contains("takes no value"));
        let long = "x".repeat(81);
        assert!(
            bad(&format!("name:contains:{long}"))
                .message
                .contains("longer than 80")
        );
        assert!(p(&format!("name:contains:{}", "x".repeat(80))).is_ok());
        // eighty characters, not bytes
        assert!(p(&format!("name:contains:{}", "é".repeat(80))).is_ok());
        assert!(bad("name:eq:3").message.contains("does not fit"));
        assert!(
            bad("name:contains:a%00b")
                .message
                .contains("control characters")
        );
        assert!(
            bad("name:contains:a%0Ab")
                .message
                .contains("control characters")
        );
    }

    #[test]
    fn choice_conditions() {
        assert_eq!(
            cond("country:any_of:IN,AE"),
            Condition::AnyOf(Choices {
                ids: vec!["IN".into(), "AE".into()],
                none: false
            })
        );
        assert_eq!(
            cond("country:any_of:in,_none"),
            Condition::AnyOf(Choices {
                ids: vec!["IN".into()],
                none: true
            })
        );
        assert_eq!(
            cond("country:none_of:IN,_none"),
            Condition::NoneOf(Choices {
                ids: vec!["IN".into()],
                none: true
            })
        );
        assert_eq!(
            cond("country:empty"),
            Condition::AnyOf(Choices {
                ids: vec![],
                none: true
            })
        );
        assert_eq!(
            cond("status:any_of:CB,NI"),
            Condition::AnyOf(Choices {
                ids: vec!["CB".into(), "NI".into()],
                none: false
            })
        );
        // a status that names nothing is not an error
        assert!(p("status:any_of:GONE").is_ok());
        assert!(p("stage:any_of:working,closed").is_ok());
        let u = Uuid::nil();
        assert!(p(&format!("owner:any_of:{u},_none")).is_ok());
        assert!(p(&format!("list:none_of:{u}")).is_ok());
    }

    #[test]
    fn choice_refusals() {
        assert!(
            bad("owner:any_of:nobody")
                .message
                .contains("not a valid id")
        );
        assert!(
            bad("country:any_of:India")
                .message
                .contains("not a country code")
        );
        assert!(bad("country:any_of").message.contains("needs a value"));
        let many: Vec<String> = (0..51).map(|i| format!("S{i}")).collect();
        assert!(
            bad(&format!("status:any_of:{}", many.join(",")))
                .message
                .contains("at most 50")
        );
        let fifty: Vec<String> = (0..50).map(|i| format!("S{i}")).collect();
        assert!(p(&format!("status:any_of:{}", fifty.join(","))).is_ok());
        assert!(bad("country:empty:IN").message.contains("takes no value"));
        assert!(bad("status:contains:x").message.contains("does not fit"));
    }

    #[test]
    fn encoded_comma_stays_in_a_value() {
        assert_eq!(
            cond("source:any_of:a%2Cb,c"),
            Condition::AnyOf(Choices {
                ids: vec!["a,b".into(), "c".into()],
                none: false
            })
        );
    }

    #[test]
    fn date_conditions() {
        for (raw, c) in [
            ("follow_up:today", Condition::Today),
            ("follow_up:late", Condition::Late),
            ("follow_up:next_7", Condition::Next7),
            ("follow_up:last_7", Condition::Last7),
            ("last_call:last_30", Condition::Last30),
            ("follow_up:empty", Condition::DateEmpty),
        ] {
            assert_eq!(cond(raw), c);
        }
        let d = |s: &str| NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap();
        assert_eq!(
            cond("last_call:before:2026-11-29"),
            Condition::Before(d("2026-11-29"))
        );
        assert_eq!(
            cond("added_on:after:2026-01-02"),
            Condition::After(d("2026-01-02"))
        );
        assert_eq!(
            cond("follow_up:between:2026-12-01,2026-12-14"),
            Condition::Between(d("2026-12-01"), d("2026-12-14"))
        );
        assert!(p("follow_up:between:2026-12-01,2026-12-01").is_ok());
    }

    #[test]
    fn date_refusals() {
        assert!(bad("follow_up:before:soon").message.contains("not a date"));
        assert!(
            bad("follow_up:before:2026-13-40")
                .message
                .contains("not a date")
        );
        assert!(
            bad("follow_up:between:2026-12-14,2026-12-01")
                .message
                .contains("after the second")
        );
        assert!(
            bad("follow_up:between:2026-12-01")
                .message
                .contains("two values")
        );
        assert!(bad("follow_up:late:x").message.contains("takes no value"));
        assert!(bad("follow_up:gte:1").message.contains("does not fit"));
    }

    #[test]
    fn number_conditions() {
        assert_eq!(cond("tries:eq:3"), Condition::Eq(3));
        assert_eq!(cond("tries:gte:3"), Condition::Gte(3));
        assert_eq!(cond("tries:lte:0"), Condition::Lte(0));
        assert_eq!(cond("tries:between:2,5"), Condition::NumBetween(2, 5));
        assert_eq!(cond("tries:eq:1000000"), Condition::Eq(1_000_000));
    }

    #[test]
    fn number_refusals() {
        assert!(
            bad("tries:gte:many")
                .message
                .contains("'many' is not a number")
        );
        assert!(bad("tries:gte:-1").message.contains("not a number"));
        assert!(bad("tries:gte:1.5").message.contains("not a number"));
        assert!(bad("tries:gte:1000001").message.contains("more than"));
        assert!(
            bad("tries:between:5,2")
                .message
                .contains("more than the second")
        );
        assert!(bad("tries:between:5").message.contains("two values"));
        assert!(bad("tries:empty").message.contains("does not fit"));
    }

    #[test]
    fn yes_no_conditions() {
        assert_eq!(cond("do_not_contact:yes"), Condition::Yes);
        assert_eq!(cond("do_not_contact:no"), Condition::No);
        assert_eq!(cond("has_email:yes"), Condition::Yes);
        assert_eq!(cond("has_number:no"), Condition::No);
        assert!(bad("parked:maybe").message.contains("does not fit"));
        assert!(bad("parked:yes:1").message.contains("takes no value"));
    }

    #[test]
    fn columns_and_rights() {
        assert!(bad("nothing:contains:x").message.contains("does not exist"));
        assert!(
            bad("their_time:contains:x")
                .message
                .contains("cannot be filtered")
        );
        assert!(bad("").message.contains("does not exist"));
        // a filter-only id on the wrong table
        assert!(parse_filters(Table::Companies, true, &["has_email:yes".into()]).is_err());
        // Owner and Booked by are for see-all
        let r = parse_filters(Table::People, false, &["owner:empty".into()]).unwrap_err();
        assert_eq!(
            r.message,
            "Filter 1 (owner): Rep is only for the sales manager."
        );
        assert!(parse_filters(Table::People, false, &["booked_by:empty".into()]).is_err());
        assert!(parse_filters(Table::People, true, &["booked_by:empty".into()]).is_ok());
        // Today: no filter on Why now, but Tries and Stage are fine
        assert!(parse_filters(Table::Today, false, &["why_now:contains:x".into()]).is_err());
        assert!(parse_filters(Table::Today, false, &["tries:gte:2".into()]).is_ok());
        // Companies
        assert!(
            parse_filters(
                Table::Companies,
                false,
                &["people:gte:2".into(), "open_leads:eq:0".into()]
            )
            .is_ok()
        );
        assert!(parse_filters(Table::Companies, false, &["tries:gte:2".into()]).is_err());
    }

    #[test]
    fn at_most_twelve_filters() {
        let twelve = vec!["parked:no".to_string(); 12];
        assert_eq!(
            parse_filters(Table::People, true, &twelve).unwrap().len(),
            12
        );
        let thirteen = vec!["parked:no".to_string(); 13];
        assert!(parse_filters(Table::People, true, &thirteen).is_err());
    }

    #[test]
    fn the_error_names_the_filter() {
        let e = parse_filters(
            Table::People,
            true,
            &[
                "parked:no".into(),
                "name:contains:x".into(),
                "tries:gte:many".into(),
            ],
        )
        .unwrap_err();
        assert_eq!(e.index, 3);
        assert_eq!(e.message, "Filter 3 (tries): 'many' is not a number.");
        assert_eq!(e.code(), "invalid_filter");
    }

    #[test]
    fn percent_round_trip() {
        for s in ["a,b", "100%", "x y:z", "é"] {
            assert_eq!(pct_decode(&pct_encode(s)), s);
        }
        assert_eq!(pct_decode("50%"), "50%");
    }
}
