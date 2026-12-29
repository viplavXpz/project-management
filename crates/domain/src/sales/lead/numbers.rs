//! The Numbers page (design §9.5): what is counted, how it is cut, how it is shown.

use chrono::{Datelike, NaiveDate};
use serde::{Deserialize, Serialize};

use super::flags::rate;

/// The longest range a query may cover.
pub const MAX_DAYS: i64 = 400;

/// The ISO week (Monday start) a day belongs to, as (year, week). The year is the week's, not
/// the day's: 2026-12-31 is in week 53 of 2026 and 2027-01-01 too.
pub fn week_key(day: NaiveDate) -> (i32, u32) {
    let w = day.iso_week();
    (w.year(), w.week())
}

/// "2026-W53".
pub fn week_label(day: NaiveDate) -> String {
    let (y, w) = week_key(day);
    format!("{y}-W{w:02}")
}

/// What the numbers are cut by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum By {
    Rep,
    List,
    Segment,
    Country,
    #[default]
    Week,
}

impl By {
    pub fn as_str(self) -> &'static str {
        match self {
            By::Rep => "rep",
            By::List => "list",
            By::Segment => "segment",
            By::Country => "country",
            By::Week => "week",
        }
    }

    pub fn parse(s: &str) -> Option<By> {
        [By::Rep, By::List, By::Segment, By::Country, By::Week]
            .into_iter()
            .find(|b| b.as_str() == s)
    }
}

/// `invalid_range` when `to` is before `from`; `range_too_long` over [`MAX_DAYS`] days.
pub fn check_range(from: NaiveDate, to: NaiveDate) -> Result<(), &'static str> {
    if to < from {
        return Err("invalid_range");
    }
    if (to - from).num_days() + 1 > MAX_DAYS {
        return Err("range_too_long");
    }
    Ok(())
}

/// What one cut adds up (the meanings are fixed in the lane plan).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Counts {
    /// Outgoing calls.
    pub dials: i64,
    /// Different people called, per rep per day.
    pub people_called: i64,
    /// Calls answered.
    pub pickups: i64,
    /// Seconds of conversation.
    pub talk_s: i64,
    /// Status changes to MS.
    pub meetings: i64,
    /// Status changes to DC.
    pub discovery_done: i64,
    /// Companies onboarded.
    pub onboarded: i64,
    /// Status changes that carry a reason for not going ahead.
    pub not_going_ahead: i64,
    /// Emails sent (meeting reminders aside), per IST day.
    pub emails_sent: i64,
}

impl Counts {
    pub fn add(&mut self, o: &Counts) {
        self.dials += o.dials;
        self.people_called += o.people_called;
        self.pickups += o.pickups;
        self.talk_s += o.talk_s;
        self.meetings += o.meetings;
        self.discovery_done += o.discovery_done;
        self.onboarded += o.onboarded;
        self.not_going_ahead += o.not_going_ahead;
        self.emails_sent += o.emails_sent;
    }
}

/// Pick-ups and meetings per 100 people of an import list.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, utoipa::ToSchema)]
pub struct Per100 {
    pub pickups: f64,
    pub meetings: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, utoipa::ToSchema)]
pub struct NumbersRow {
    pub key: String,
    pub label: String,
    pub dials: i64,
    pub people_called: i64,
    pub pickups: i64,
    /// Answered over dials, 0 to 1.
    pub pickup_rate: f64,
    pub talk_minutes: i64,
    pub meetings: i64,
    pub discovery_done: i64,
    pub onboarded: i64,
    pub not_going_ahead: i64,
    pub emails_sent: i64,
    /// Only when cut by list, with the people in the list as the base.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub per_100_people: Option<Per100>,
}

impl NumbersRow {
    /// A row from its counts; `people` is the list's size when cut by list.
    pub fn new(key: String, label: String, c: &Counts, people: Option<i64>) -> NumbersRow {
        NumbersRow {
            key,
            label,
            dials: c.dials,
            people_called: c.people_called,
            pickups: c.pickups,
            pickup_rate: rate_i(c.pickups, c.dials),
            talk_minutes: (c.talk_s + 30) / 60,
            meetings: c.meetings,
            discovery_done: c.discovery_done,
            onboarded: c.onboarded,
            not_going_ahead: c.not_going_ahead,
            emails_sent: c.emails_sent,
            per_100_people: people.filter(|p| *p > 0).map(|p| Per100 {
                pickups: per_100(c.pickups, p),
                meetings: per_100(c.meetings, p),
            }),
        }
    }
}

fn rate_i(a: i64, b: i64) -> f64 {
    rate(
        a.clamp(0, i64::from(u32::MAX)) as u32,
        b.clamp(0, i64::from(u32::MAX)) as u32,
    )
}

fn per_100(count: i64, people: i64) -> f64 {
    if people <= 0 {
        0.0
    } else {
        ((count as f64) * 10_000.0 / (people as f64)).round() / 100.0
    }
}

/// The totals row: the sum of every cut's counts.
pub fn totals(counts: &[Counts]) -> NumbersRow {
    let mut all = Counts::default();
    for c in counts {
        all.add(c);
    }
    NumbersRow::new("total".into(), "Total".into(), &all, None)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    #[test]
    fn week_key_across_a_year_end() {
        assert_eq!(week_key(d(2026, 12, 31)), (2026, 53));
        assert_eq!(week_key(d(2027, 1, 1)), (2026, 53));
        assert_eq!(week_key(d(2027, 1, 4)), (2027, 1));
        assert_eq!(week_label(d(2027, 1, 4)), "2027-W01");
        // Monday starts the week.
        assert_eq!(week_key(d(2026, 12, 6)), (2026, 49));
        assert_eq!(week_key(d(2026, 12, 7)), (2026, 50));
    }

    #[test]
    fn rate_of_nothing_is_zero_not_nan() {
        assert_eq!(rate_i(0, 0), 0.0);
        let row = NumbersRow::new("k".into(), "K".into(), &Counts::default(), Some(0));
        assert_eq!(row.pickup_rate, 0.0);
        assert!(row.per_100_people.is_none());
    }

    #[test]
    fn per_100_people_reads_against_the_list_size() {
        let c = Counts {
            dials: 50,
            pickups: 10,
            meetings: 3,
            talk_s: 610,
            ..Default::default()
        };
        let row = NumbersRow::new("l".into(), "Hot".into(), &c, Some(200));
        assert_eq!(
            row.per_100_people,
            Some(Per100 {
                pickups: 5.0,
                meetings: 1.5
            })
        );
        assert_eq!(row.talk_minutes, 10);
        assert!((row.pickup_rate - 0.2).abs() < 1e-9);
    }

    #[test]
    fn totals_add_up() {
        let a = Counts {
            dials: 3,
            pickups: 1,
            ..Default::default()
        };
        let b = Counts {
            dials: 5,
            pickups: 1,
            meetings: 2,
            ..Default::default()
        };
        let t = totals(&[a, b]);
        assert_eq!((t.dials, t.pickups, t.meetings), (8, 2, 2));
        assert!((t.pickup_rate - 0.25).abs() < 1e-9);
    }

    #[test]
    fn the_range_is_checked() {
        assert_eq!(check_range(d(2026, 1, 1), d(2026, 12, 31)), Ok(()));
        assert_eq!(
            check_range(d(2026, 1, 1), d(2027, 2, 5)),
            Err("range_too_long")
        );
        assert_eq!(check_range(d(2026, 1, 1), d(2027, 2, 4)), Ok(())); // 400 days
        assert_eq!(
            check_range(d(2026, 2, 1), d(2026, 1, 1)),
            Err("invalid_range")
        );
    }

    #[test]
    fn by_parses_its_names() {
        for b in [By::Rep, By::List, By::Segment, By::Country, By::Week] {
            assert_eq!(By::parse(b.as_str()), Some(b));
        }
        assert_eq!(By::parse("month"), None);
    }
}
