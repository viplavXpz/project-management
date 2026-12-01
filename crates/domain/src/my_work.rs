//! My work (Plan 5 S4, D15): grouping a person's open work by its due day, in IST.
//! Pure: the caller passes "today" (the IST day from the server clock).

use chrono::{Datelike, Duration, NaiveDate};

/// Where an item sits in the list, most urgent first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum WorkGroup {
    Overdue,
    Today,
    ThisWeek,
    Later,
}

impl WorkGroup {
    pub const ALL: [WorkGroup; 4] = [
        WorkGroup::Overdue,
        WorkGroup::Today,
        WorkGroup::ThisWeek,
        WorkGroup::Later,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            WorkGroup::Overdue => "overdue",
            WorkGroup::Today => "today",
            WorkGroup::ThisWeek => "this_week",
            WorkGroup::Later => "later",
        }
    }
}

/// The Sunday of the Monday-to-Sunday week that contains `today` (the Sunday itself when
/// `today` is one).
pub fn week_end(today: NaiveDate) -> NaiveDate {
    today + Duration::days(6 - i64::from(today.weekday().num_days_from_monday()))
}

/// The group of an item due (planned end) on `end`: before today is Overdue, today is Today,
/// up to this week's Sunday is This week, anything after is Later.
pub fn group(end: NaiveDate, today: NaiveDate) -> WorkGroup {
    if end < today {
        WorkGroup::Overdue
    } else if end == today {
        WorkGroup::Today
    } else if end <= week_end(today) {
        WorkGroup::ThisWeek
    } else {
        WorkGroup::Later
    }
}

/// The group of an item, knowing whether its dates are a template's placeholder (gate C-6): such
/// dates promise nothing, so the work is never Overdue (nor Today or This week); it goes to
/// Later, where the web labels it "Dates not set yet". Real dates group by [`group`].
pub fn group_of(end: NaiveDate, today: NaiveDate, dates_placeholder: bool) -> WorkGroup {
    if dates_placeholder {
        WorkGroup::Later
    } else {
        group(end, today)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> NaiveDate {
        s.parse().unwrap()
    }

    #[test]
    fn week_end_is_sunday() {
        // Mon 8 Dec 2025 .. Sun 14 Dec 2025
        for day in 8..=14 {
            assert_eq!(week_end(d(&format!("2025-12-{day:02}"))), d("2025-12-14"));
        }
        assert_eq!(week_end(d("2025-12-15")), d("2025-12-21"));
        // across a year end
        assert_eq!(week_end(d("2025-12-31")), d("2026-01-04"));
    }

    #[test]
    fn group_table() {
        let today = d("2025-12-10"); // Wednesday
        let cases = [
            ("2025-11-01", WorkGroup::Overdue),
            ("2025-12-09", WorkGroup::Overdue),
            ("2025-12-10", WorkGroup::Today),
            ("2025-12-11", WorkGroup::ThisWeek),
            ("2025-12-14", WorkGroup::ThisWeek),
            ("2025-12-15", WorkGroup::Later),
            ("2026-03-01", WorkGroup::Later),
        ];
        for (end, want) in cases {
            assert_eq!(group(d(end), today), want, "end {end}");
        }
        // On a Sunday, tomorrow is already next week.
        assert_eq!(group(d("2025-12-15"), d("2025-12-14")), WorkGroup::Later);
        assert_eq!(group(d("2025-12-14"), d("2025-12-14")), WorkGroup::Today);
    }

    #[test]
    fn placeholder_dates_are_never_overdue() {
        let today = d("2025-12-10");
        for end in ["2025-11-01", "2025-12-10", "2025-12-12", "2026-03-01"] {
            assert_eq!(group_of(d(end), today, true), WorkGroup::Later, "end {end}");
        }
        assert_eq!(group_of(d("2025-11-01"), today, false), WorkGroup::Overdue);
        assert_eq!(group_of(d("2025-12-12"), today, false), WorkGroup::ThisWeek);
    }

    #[test]
    fn groups_flip_at_ist_midnight() {
        use crate::planning::today_ist;
        use chrono::{TimeZone, Utc};
        let end = d("2025-12-10");
        // 18:29 UTC on the 10th is 23:59 IST: still Today. 18:30 UTC is 00:00 IST on the 11th.
        let before = today_ist(Utc.with_ymd_and_hms(2025, 12, 10, 18, 29, 0).unwrap());
        let after = today_ist(Utc.with_ymd_and_hms(2025, 12, 10, 18, 30, 0).unwrap());
        assert_eq!(group(end, before), WorkGroup::Today);
        assert_eq!(group(end, after), WorkGroup::Overdue);
        // Sunday night IST flips This week to the next week.
        let sun = today_ist(Utc.with_ymd_and_hms(2025, 12, 14, 18, 29, 0).unwrap());
        let mon = today_ist(Utc.with_ymd_and_hms(2025, 12, 14, 18, 30, 0).unwrap());
        assert_eq!(group(d("2025-12-17"), sun), WorkGroup::Later);
        assert_eq!(group(d("2025-12-17"), mon), WorkGroup::ThisWeek);
    }
}
