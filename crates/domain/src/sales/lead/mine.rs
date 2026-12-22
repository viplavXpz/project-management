//! One rep's own numbers (the "My numbers" dashboard): what is counted from their calls.
//!
//! A status line counts the day's outgoing calls whose saved outcome ended in that status, so
//! a person called twice counts twice and a status changed without a call is not counted. A
//! call with no outcome saved yet is dialled (and connected when answered) but in no line.

use std::collections::{BTreeMap, HashMap, HashSet};

use chrono::NaiveDate;
use serde::Serialize;
use uuid::Uuid;

/// The calls-a-day target when the rep has none.
pub const DEFAULT_TARGET: u32 = 50;

/// The status that means the number does not connect.
const NOT_CONTACTABLE: &str = "NC";

/// One outgoing call, on its date in the rep's zone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepCall {
    pub day: NaiveDate,
    pub person: Option<Uuid>,
    pub answered: bool,
    pub talk_s: i64,
    /// The status key the saved outcome ended in.
    pub outcome: Option<String>,
}

/// One status of the studio, in the studio's order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusName {
    pub key: String,
    /// The code people read.
    pub code: String,
    pub label: String,
    pub hidden: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, utoipa::ToSchema)]
pub struct StatusCount {
    pub code: String,
    pub label: String,
    pub count: i64,
}

/// What a set of calls adds up to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, utoipa::ToSchema)]
pub struct CallTotals {
    pub calls: i64,
    /// Calls answered, whatever the outcome.
    pub connected: i64,
    /// Calls not ending in NC.
    pub reachable: i64,
    /// Different people who answered at least once.
    pub people_reached: i64,
    pub talk_s: i64,
}

pub fn call_totals<'a>(calls: impl IntoIterator<Item = &'a RepCall>) -> CallTotals {
    let mut t = CallTotals::default();
    let mut reached = HashSet::new();
    for c in calls {
        t.calls += 1;
        if c.outcome.as_deref() != Some(NOT_CONTACTABLE) {
            t.reachable += 1;
        }
        if c.answered {
            t.connected += 1;
            t.talk_s += c.talk_s;
            if let Some(p) = c.person {
                reached.insert(p);
            }
        }
    }
    t.people_reached = reached.len() as i64;
    t
}

/// Every status that is not hidden, in the studio's order, with how many calls ended in it
/// (0 included). A hidden or removed status is listed only when calls ended in it, so the
/// lines still add up to the calls with an outcome.
pub fn by_status<'a>(
    statuses: &[StatusName],
    calls: impl IntoIterator<Item = &'a RepCall>,
) -> Vec<StatusCount> {
    let mut n: HashMap<&str, i64> = HashMap::new();
    for c in calls {
        if let Some(o) = c.outcome.as_deref() {
            *n.entry(o).or_default() += 1;
        }
    }
    let mut out = Vec::new();
    for s in statuses {
        let count = n.remove(s.key.as_str()).unwrap_or(0);
        if !s.hidden || count > 0 {
            out.push(StatusCount {
                code: s.code.clone(),
                label: s.label.clone(),
                count,
            });
        }
    }
    let mut gone: Vec<(&str, i64)> = n.into_iter().collect();
    gone.sort_unstable();
    out.extend(gone.into_iter().map(|(key, count)| StatusCount {
        code: key.to_string(),
        label: key.to_string(),
        count,
    }));
    out
}

/// Calls and answered calls of one day.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, utoipa::ToSchema)]
pub struct DayCalls {
    pub day: NaiveDate,
    pub calls: i64,
    pub connected: i64,
}

/// Every day of `from..=to`, days without calls included.
pub fn by_day(calls: &[RepCall], from: NaiveDate, to: NaiveDate) -> Vec<DayCalls> {
    let mut days: BTreeMap<NaiveDate, (i64, i64)> = from
        .iter_days()
        .take_while(|d| *d <= to)
        .map(|d| (d, (0, 0)))
        .collect();
    for c in calls {
        if let Some(x) = days.get_mut(&c.day) {
            x.0 += 1;
            x.1 += i64::from(c.answered);
        }
    }
    days.into_iter()
        .map(|(day, (calls, connected))| DayCalls {
            day,
            calls,
            connected,
        })
        .collect()
}

/// The first day of the period that ends at `to`: `today`, `week` (its Monday, also when
/// none is named) or `month`.
pub fn period_start(name: Option<&str>, to: NaiveDate) -> Option<NaiveDate> {
    use chrono::{Datelike, Days};
    match name {
        None | Some("") | Some("week") => {
            Some(to - Days::new(u64::from(to.weekday().num_days_from_monday())))
        }
        Some("today") => Some(to),
        Some("month") => to.with_day(1),
        Some(_) => None,
    }
}

/// The period just before `from..=to`, as long as it. A period that starts on the first of a
/// month and stays in it is compared with the same days of the month before; one that starts
/// on a Monday and is at most a week, with the same days of the week before.
pub fn previous_period(from: NaiveDate, to: NaiveDate) -> (NaiveDate, NaiveDate) {
    use chrono::{Datelike, Days, Months, Weekday};
    let len = (to - from).num_days().max(0) as u64 + 1;
    if len > 1 && from.day() == 1 && from.month() == to.month() && from.year() == to.year() {
        let start = from - Months::new(1);
        let end = (start + Days::new(len - 1)).min(from - Days::new(1));
        return (start, end);
    }
    let back = if from.weekday() == Weekday::Mon && len <= 7 {
        7
    } else {
        len
    };
    (from - Days::new(back), to - Days::new(back))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, m, day).unwrap()
    }

    fn call(day: NaiveDate, person: u128, answered: bool, outcome: Option<&str>) -> RepCall {
        RepCall {
            day,
            person: Some(Uuid::from_u128(person)),
            answered,
            talk_s: if answered { 60 } else { 0 },
            outcome: outcome.map(String::from),
        }
    }

    fn status(key: &str, hidden: bool) -> StatusName {
        StatusName {
            key: key.into(),
            code: key.into(),
            label: format!("{key} label"),
            hidden,
        }
    }

    #[test]
    fn totals_count_people_once_and_calls_each_time() {
        let calls = [
            call(d(12, 21), 1, true, Some("CB")),
            call(d(12, 21), 1, true, Some("CB")),
            call(d(12, 21), 2, false, Some("NC")),
            call(d(12, 21), 3, false, None),
        ];
        let t = call_totals(&calls);
        assert_eq!(
            t,
            CallTotals {
                calls: 4,
                connected: 2,
                reachable: 3,
                people_reached: 1,
                talk_s: 120
            }
        );
    }

    #[test]
    fn every_shown_status_has_a_line_in_the_studios_order() {
        let statuses = [
            status("NC", false),
            status("CB", false),
            status("OLD", true),
            status("GONE", true),
            status("MB", false),
        ];
        let calls = [
            call(d(12, 21), 1, true, Some("CB")),
            call(d(12, 21), 1, true, Some("CB")),
            call(d(12, 21), 2, false, Some("OLD")),
            call(d(12, 21), 3, false, Some("ZZ")),
            call(d(12, 21), 4, false, None),
        ];
        let lines: Vec<(String, i64)> = by_status(&statuses, &calls)
            .into_iter()
            .map(|s| (s.code, s.count))
            .collect();
        let want = [("NC", 0), ("CB", 2), ("OLD", 1), ("MB", 0), ("ZZ", 1)];
        assert_eq!(lines, want.map(|(c, n)| (c.to_string(), n)));
    }

    #[test]
    fn days_without_calls_are_there() {
        let calls = [call(d(12, 22), 1, true, None)];
        let days = by_day(&calls, d(12, 21), d(12, 23));
        let got: Vec<i64> = days.iter().map(|x| x.calls).collect();
        assert_eq!(got, [0, 1, 0]);
    }

    #[test]
    fn a_named_period_ends_today() {
        let today = d(12, 23); // a Wednesday
        assert_eq!(period_start(Some("today"), today), Some(today));
        assert_eq!(period_start(None, today), Some(d(12, 21)));
        assert_eq!(period_start(Some("month"), today), Some(d(12, 1)));
        assert_eq!(period_start(Some("year"), today), None);
    }

    #[test]
    fn the_period_before() {
        // A day: the day before.
        assert_eq!(
            previous_period(d(12, 22), d(12, 22)),
            (d(12, 21), d(12, 21))
        );
        // This week (Monday to Tuesday): Monday to Tuesday of last week.
        assert_eq!(
            previous_period(d(12, 21), d(12, 22)),
            (d(12, 14), d(12, 15))
        );
        // This month so far: the same days of last month.
        assert_eq!(previous_period(d(12, 1), d(12, 22)), (d(11, 1), d(11, 22)));
        // A whole long month against a shorter one stops at its end.
        assert_eq!(previous_period(d(12, 1), d(12, 31)), (d(11, 1), d(11, 30)));
        // Chosen dates: as many days just before.
        assert_eq!(previous_period(d(12, 10), d(12, 12)), (d(12, 7), d(12, 9)));
    }
}
