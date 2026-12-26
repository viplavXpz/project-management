//! One rep's own numbers (the "My numbers" dashboard): what is counted from their calls.
//!
//! A status line counts the day's outgoing calls whose saved outcome ended in that status, so
//! a person called twice counts twice. A status changed on a day with no call record to that
//! person is itself counted as one call (the rep dialled from their own phone, `app.
//! sales_rep_calls`); it has no talk time. A call with no outcome saved yet is dialled (and
//! connected when answered) but in no line.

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
    /// Answered calls with a recorded talk time: what the average talk is over.
    pub timed: i64,
    /// Different people called, answered or not (D11, the owner, 23 Dec).
    pub people_called: i64,
    /// Of `calls`, those started with the Call button ("With the Call button": through the
    /// portal's calling, or a "Call from my phone" press) and those logged by hand (Log outcome
    /// or a status set by hand, for a call made from the rep's phone; sdr #2, round 5). The two
    /// always add up to `calls` ([`CallTotals::with_portal`]). The field names stay as they were.
    pub via_portal: i64,
    pub by_hand: i64,
}

impl CallTotals {
    /// The totals with `via_portal` of their calls started with the Call button: the rest were
    /// logged by hand.
    pub fn with_portal(mut self, via_portal: i64) -> CallTotals {
        self.via_portal = via_portal.clamp(0, self.calls);
        self.by_hand = self.calls - self.via_portal;
        self
    }
}

pub fn call_totals<'a>(calls: impl IntoIterator<Item = &'a RepCall>) -> CallTotals {
    let mut t = CallTotals::default();
    let mut reached = HashSet::new();
    let mut called = HashSet::new();
    for c in calls {
        t.calls += 1;
        if let Some(p) = c.person {
            called.insert(p);
        }
        if c.outcome.as_deref() != Some(NOT_CONTACTABLE) {
            t.reachable += 1;
        }
        if c.answered {
            t.connected += 1;
            t.talk_s += c.talk_s;
            t.timed += i64::from(c.talk_s > 0);
            if let Some(p) = c.person {
                reached.insert(p);
            }
        }
    }
    t.people_reached = reached.len() as i64;
    t.people_called = called.len() as i64;
    t.by_hand = t.calls;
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

/// Which period of a rep's numbers is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PeriodKind {
    Today,
    Week,
    Month,
    /// The days the person chose.
    Custom,
}

impl PeriodKind {
    /// A named period: `today`, `week` (also when none is named) or `month`.
    pub fn named(name: Option<&str>) -> Option<Self> {
        match name {
            None | Some("") | Some("week") => Some(Self::Week),
            Some("today") => Some(Self::Today),
            Some("month") => Some(Self::Month),
            Some(_) => None,
        }
    }
}

/// The first day of the period that ends at `to`: today, the week's Monday or the 1st of the
/// month. `None` for chosen days, which bring their own start.
pub fn period_start(kind: PeriodKind, to: NaiveDate) -> Option<NaiveDate> {
    use chrono::{Datelike, Days};
    match kind {
        PeriodKind::Today => Some(to),
        PeriodKind::Week => Some(to - Days::new(u64::from(to.weekday().num_days_from_monday()))),
        PeriodKind::Month => to.with_day(1),
        PeriodKind::Custom => None,
    }
}

/// The period just before `from..=to`, to compare with: the day before; the same days of the
/// week before; or the same days of the month before. Chosen days that start on the 1st and stay
/// in one month go by the month, ones that start on a Monday and are at most a week by the week,
/// and any others by as many days just before them.
pub fn previous_period(kind: PeriodKind, from: NaiveDate, to: NaiveDate) -> (NaiveDate, NaiveDate) {
    use chrono::{Datelike, Days, Months, Weekday};
    let len = (to - from).num_days().max(0) as u64 + 1;
    let by_month = match kind {
        PeriodKind::Month => true,
        PeriodKind::Custom => {
            len > 1 && from.day() == 1 && from.month() == to.month() && from.year() == to.year()
        }
        PeriodKind::Today | PeriodKind::Week => false,
    };
    if by_month {
        let start = from - Months::new(1);
        let end = (start + Days::new(len - 1)).min(from - Days::new(1));
        return (start, end);
    }
    let back = match kind {
        PeriodKind::Week => 7,
        PeriodKind::Custom if from.weekday() == Weekday::Mon && len <= 7 => 7,
        _ => len,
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
                talk_s: 120,
                timed: 2,
                people_called: 3,
                via_portal: 0,
                by_hand: 4,
            }
        );
    }

    #[test]
    fn calls_split_into_via_the_portal_and_logged_by_hand() {
        let calls = [
            call(d(12, 21), 1, true, Some("CB")),
            call(d(12, 21), 2, false, Some("NR")),
            call(d(12, 21), 2, false, Some("NR")),
        ];
        let t = call_totals(&calls).with_portal(1);
        assert_eq!(
            (t.calls, t.via_portal, t.by_hand, t.people_called),
            (3, 1, 2, 2)
        );
        // Never more through the portal than there were calls.
        assert_eq!(call_totals(&calls).with_portal(9).by_hand, 0);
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
        use PeriodKind::{Custom, Month, Today, Week};
        let today = d(12, 23); // a Wednesday
        assert_eq!(period_start(Today, today), Some(today));
        assert_eq!(period_start(Week, today), Some(d(12, 21)));
        assert_eq!(period_start(Month, today), Some(d(12, 1)));
        assert_eq!(period_start(Custom, today), None);
        assert_eq!(PeriodKind::named(None), Some(Week));
        assert_eq!(PeriodKind::named(Some("year")), None);
    }

    #[test]
    fn the_period_before() {
        use PeriodKind::{Custom, Month, Today, Week};
        // A day: the day before.
        assert_eq!(
            previous_period(Today, d(12, 22), d(12, 22)),
            (d(12, 21), d(12, 21))
        );
        // This week (Monday to Tuesday): Monday to Tuesday of last week.
        assert_eq!(
            previous_period(Week, d(12, 21), d(12, 22)),
            (d(12, 14), d(12, 15))
        );
        // This month so far: the same days of last month, also on the 1st.
        assert_eq!(
            previous_period(Month, d(12, 1), d(12, 22)),
            (d(11, 1), d(11, 22))
        );
        assert_eq!(
            previous_period(Month, d(12, 1), d(12, 1)),
            (d(11, 1), d(11, 1))
        );
        // A whole long month against a shorter one stops at its end.
        assert_eq!(
            previous_period(Month, d(12, 1), d(12, 31)),
            (d(11, 1), d(11, 30))
        );
        // Chosen dates: as many days just before, or the month before from the 1st.
        assert_eq!(
            previous_period(Custom, d(12, 10), d(12, 12)),
            (d(12, 7), d(12, 9))
        );
        assert_eq!(
            previous_period(Custom, d(12, 1), d(12, 22)),
            (d(11, 1), d(11, 22))
        );
    }

    #[test]
    fn a_week_that_starts_on_the_1st_is_compared_with_the_week_before() {
        // 1 Feb 2027 is a Monday.
        let day = |m: u32, n: u32| NaiveDate::from_ymd_opt(2027, m, n).unwrap();
        for last in 1..=3 {
            let to = day(2, last);
            let from = period_start(PeriodKind::Week, to).unwrap();
            assert_eq!(from, day(2, 1));
            assert_eq!(
                previous_period(PeriodKind::Week, from, to),
                (day(1, 25), day(1, 24 + last))
            );
        }
    }

    #[test]
    fn the_period_before_across_months_and_years() {
        use PeriodKind::{Custom, Month, Today, Week};
        let y = |y: i32, m: u32, n: u32| NaiveDate::from_ymd_opt(y, m, n).unwrap();
        let jan = |n| y(2027, 1, n);
        assert_eq!(
            previous_period(Month, jan(1), jan(5)),
            (y(2026, 12, 1), y(2026, 12, 5))
        );
        assert_eq!(
            previous_period(Today, jan(1), jan(1)),
            (y(2026, 12, 31), y(2026, 12, 31))
        );
        assert_eq!(
            previous_period(Week, y(2026, 12, 28), jan(3)),
            (y(2026, 12, 21), y(2026, 12, 27))
        );
        // March against a short February, in a leap year too.
        assert_eq!(
            previous_period(Month, y(2028, 3, 1), y(2028, 3, 31)),
            (y(2028, 2, 1), y(2028, 2, 29))
        );
        // Chosen days from a Monday: a week or less by the week, longer by its own length.
        assert_eq!(
            previous_period(Custom, d(12, 14), d(12, 20)),
            (d(12, 7), d(12, 13))
        );
        assert_eq!(
            previous_period(Custom, d(12, 14), d(12, 21)),
            (d(12, 6), d(12, 13))
        );
        // Chosen days from the 1st into the next month go by their length.
        assert_eq!(
            previous_period(Custom, d(11, 1), d(12, 2)),
            (d(9, 30), d(10, 31))
        );
        assert_eq!(
            previous_period(Custom, d(12, 1), d(12, 1)),
            (d(11, 30), d(11, 30))
        );
    }

    #[test]
    fn a_week_and_a_month_start_on_their_first_day() {
        let monday = d(12, 21);
        assert_eq!(period_start(PeriodKind::Week, monday), Some(monday));
        assert_eq!(period_start(PeriodKind::Week, d(12, 27)), Some(monday));
        assert_eq!(period_start(PeriodKind::Month, d(12, 1)), Some(d(12, 1)));
        assert_eq!(PeriodKind::named(Some("")), Some(PeriodKind::Week));
        assert_eq!(PeriodKind::named(Some("custom")), None);
    }
}
