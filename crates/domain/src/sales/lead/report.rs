//! The Numbers report for judging each rep (the owner's plan of 29 Dec 2026): what each metric
//! counts, a rep's working days, the weeks of the trend line, and the older period read from lead
//! statuses (approximate). Every rule here is a pure function; the counting itself is SQL
//! (migration 0155).
//!
//! - From [`exact_from`] (14 Dec 2026) real per-call outcomes are recorded, so the numbers are
//!   exact: calls, conversations, meetings booked and held, follow-ups and new leads.
//! - Before it there are only lead statuses, last call dates and old-CRM notes: a month-by-month
//!   table, clearly approximate ([`old_owner`], [`last_worked`], [`OldGroup`]).

use chrono::{DateTime, Datelike, Days, NaiveDate, Utc};
use serde::Serialize;
use uuid::Uuid;

use super::days::day_bounds;
use crate::sales::followups::working_days_on;
use crate::sales::status::Lane;

/// The first day the numbers are exact: per-call outcomes are recorded from 14 Dec 2026.
pub fn exact_from() -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 12, 14).expect("a date")
}

/// The day leads were spread across the reps (10 Dec 2026). An older lead is credited to the rep
/// who held it before its first owner change since.
pub fn spread_on() -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 12, 10).expect("a date")
}

/// The studio's clock (IST), used for the older period: its notes and dates carry no rep's zone.
pub fn ist() -> chrono_tz::Tz {
    chrono_tz::Asia::Kolkata
}

/// The instant an IST day starts.
pub fn ist_start(day: NaiveDate) -> DateTime<Utc> {
    day_bounds(day, ist()).0
}

/// Working days a new lead has to be called in: called on the day it was given or by the second
/// working day after it.
pub const NEW_LEAD_WORKING_DAYS: u32 = 2;

/// A rate with its counts: `rate` is `num / den`, null when `den` is 0.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, utoipa::ToSchema)]
pub struct CountRatio {
    pub num: i64,
    pub den: i64,
    pub rate: Option<f64>,
}

impl CountRatio {
    pub fn of(num: i64, den: i64) -> CountRatio {
        CountRatio {
            num,
            den,
            rate: (den > 0).then(|| num as f64 / den as f64),
        }
    }
}

/// A count over working days: `per_day` is `count / days`, null when `days` is 0.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, utoipa::ToSchema)]
pub struct CountPerDay {
    pub count: i64,
    pub days: i64,
    pub per_day: Option<f64>,
}

impl CountPerDay {
    pub fn of(count: i64, days: i64) -> CountPerDay {
        CountPerDay {
            count,
            days,
            per_day: (days > 0).then(|| count as f64 / days as f64),
        }
    }
}

/// What the database counts for a rep (or the team) over some days (`app.sales_numbers_report`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RawCounts {
    /// Calls: counted call records, and a status changed with no call record (My numbers' rule).
    pub calls: i64,
    /// Of those, answered (a status change with no call record: unless NR or NC).
    pub connected: i64,
    /// Different (day, lead) called.
    pub people_called: i64,
    /// Different leads with a connected call.
    pub leads_connected: i64,
    /// Moves to Meeting scheduled.
    pub booked: i64,
    /// Different leads booked with a connected call the same day.
    pub leads_booked: i64,
    /// Of the bookings, those whose lead later reached DC (or DC irrelevant, onboarded).
    pub held: i64,
    /// Bookings whose meeting time has passed (or that have a result).
    pub past_booked: i64,
    pub past_held: i64,
    pub past_no_shows: i64,
    /// Next actions dated in the period and due by now, and those done on or before their date.
    pub fu_due: i64,
    pub fu_on_time: i64,
}

impl RawCounts {
    /// Adds the counts that add up across reps (the follow-ups): the rest have different leads.
    pub fn add_follow_ups(&mut self, o: &RawCounts) {
        self.fu_due += o.fu_due;
        self.fu_on_time += o.fu_on_time;
    }
}

/// Leads given to a rep, and of those called within [`NEW_LEAD_WORKING_DAYS`] working days.
/// Leads still inside their window and not called yet are in neither.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct NewLeads {
    pub given: i64,
    pub called_in_time: i64,
}

impl NewLeads {
    pub fn add(&mut self, o: &NewLeads) {
        self.given += o.given;
        self.called_in_time += o.called_in_time;
    }

    /// Counts one lead by [`called_in_time`]'s answer.
    pub fn count(&mut self, answer: Option<bool>) {
        if let Some(yes) = answer {
            self.given += 1;
            self.called_in_time += i64::from(yes);
        }
    }
}

/// One rep's (or the team's) numbers over some days, every rate with its counts.
#[derive(Debug, Clone, PartialEq, Serialize, utoipa::ToSchema)]
pub struct RepMetrics {
    /// Days the rep was expected to work, up to today: their working weekdays, less the studio's
    /// holidays and their days away. The team's: every shown rep's added.
    pub working_days: i64,
    // Results
    /// Moves to Meeting scheduled (a booking after a no-show counts again).
    pub meetings_booked: i64,
    /// Of those bookings, the lead later reached DC (DC irrelevant and onboarded count too).
    pub meetings_held: i64,
    /// Held of the bookings whose meeting time has passed.
    pub show_rate: CountRatio,
    /// Of the bookings whose time has passed: set to NS, and with no result yet.
    pub no_shows: i64,
    pub awaiting_result: i64,
    // Skill
    /// Different leads booked, of different leads with a connected call.
    pub conversation_to_meeting: CountRatio,
    // Effort
    /// Connected calls per working day.
    pub conversations_per_day: CountPerDay,
    /// Calls per working day.
    pub calls_per_day: CountPerDay,
    /// The rep's calls a day target (null for the team).
    pub calls_target: Option<u32>,
    /// The target times the working days (the team's: every shown rep's added).
    pub calls_expected: i64,
    /// Different (day, lead) called.
    pub people_called: i64,
    // Discipline
    /// Next actions dated in the period and due by now, and of those done by their date.
    pub follow_ups_on_time: CountRatio,
    /// Next actions past their date now (only for the period asked about).
    pub overdue_now: Option<i64>,
    /// Leads given in the period, and of those called within 2 working days.
    pub new_leads_called: CountRatio,
    // Context only
    /// Connected of calls (shown beside, never ranked on: it mostly measures the list).
    pub pickup_rate: CountRatio,
}

/// What [`RepMetrics::new`] takes besides the database's counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Extras {
    pub working_days: i64,
    pub target: Option<u32>,
    pub expected: i64,
    pub new_leads: NewLeads,
    pub overdue: Option<i64>,
}

impl RepMetrics {
    pub fn new(raw: &RawCounts, x: &Extras) -> RepMetrics {
        RepMetrics {
            working_days: x.working_days,
            meetings_booked: raw.booked,
            meetings_held: raw.held,
            show_rate: CountRatio::of(raw.past_held, raw.past_booked),
            no_shows: raw.past_no_shows,
            awaiting_result: (raw.past_booked - raw.past_held - raw.past_no_shows).max(0),
            conversation_to_meeting: CountRatio::of(raw.leads_booked, raw.leads_connected),
            conversations_per_day: CountPerDay::of(raw.connected, x.working_days),
            calls_per_day: CountPerDay::of(raw.calls, x.working_days),
            calls_target: x.target,
            calls_expected: x.expected,
            people_called: raw.people_called,
            follow_ups_on_time: CountRatio::of(raw.fu_on_time, raw.fu_due),
            overdue_now: x.overdue,
            new_leads_called: CountRatio::of(x.new_leads.called_in_time, x.new_leads.given),
            pickup_rate: CountRatio::of(raw.connected, raw.calls),
        }
    }

    /// Whether the rep had any work in the period: a call, a booking, a next action falling
    /// due, a next action overdue now (`overdue`: 0 for a past period) or a lead given to them
    /// (`given`). Reps with none are not shown.
    pub fn has_work(raw: &RawCounts, overdue: i64, given: i64) -> bool {
        raw.calls > 0 || raw.booked > 0 || raw.fu_due > 0 || overdue > 0 || given > 0
    }
}

/// A rep's calendar: their working weekdays (ISO, 1 = Monday), the studio's holidays and their
/// days away (both ends included).
#[derive(Debug, Clone, Copy)]
pub struct Calendar<'a> {
    pub weekdays: &'a [u8],
    pub holidays: &'a [NaiveDate],
    pub away: &'a [(NaiveDate, NaiveDate)],
}

impl Calendar<'_> {
    /// A day the rep was expected to work.
    pub fn is_working(&self, day: NaiveDate) -> bool {
        let iso = u8::try_from(day.weekday().number_from_monday()).unwrap_or(1);
        self.weekdays.contains(&iso)
            && !self.holidays.contains(&day)
            && !self.away.iter().any(|(f, t)| *f <= day && day <= *t)
    }

    /// The rep's working days in `from..=to`, none after `today` (a week in progress counts the
    /// days so far, today included).
    pub fn working_days(&self, from: NaiveDate, to: NaiveDate, today: NaiveDate) -> i64 {
        let last = to.min(today);
        let mut n = 0;
        let mut day = from;
        while day <= last {
            n += i64::from(self.is_working(day));
            day = day + Days::new(1);
        }
        n
    }

    /// Was a lead given on `given_on` called in time? `Some(true)`: first called by the
    /// [`NEW_LEAD_WORKING_DAYS`]th working day after `given_on` (the day itself is not counted);
    /// `Some(false)`: called later, or not called and that day has passed (before `today`);
    /// `None`: not called yet and still in time (counted in neither).
    pub fn called_in_time(
        &self,
        given_on: NaiveDate,
        first_called_on: Option<NaiveDate>,
        today: NaiveDate,
    ) -> Option<bool> {
        let by = working_days_on(given_on, NEW_LEAD_WORKING_DAYS, |d| self.is_working(d));
        match first_called_on {
            Some(d) if d <= by => Some(true),
            _ if by < today => Some(false),
            _ => None,
        }
    }
}

/// The weeks of `from..=to` (Monday starts a week), each as (its Monday, its first and last day
/// inside the period).
pub fn weeks(from: NaiveDate, to: NaiveDate) -> Vec<(NaiveDate, NaiveDate, NaiveDate)> {
    let mut out = Vec::new();
    let mut start = super::days::week_start(from);
    while start <= to {
        let end = start + Days::new(6);
        out.push((start, start.max(from), end.min(to)));
        start = start + Days::new(7);
    }
    out
}

// ---------------------------------------------------------------------------------------------
// The older period (before 14 Dec), approximate
// ---------------------------------------------------------------------------------------------

/// Whose an older lead was: the owner before its first owner change since the spreading
/// (`first_change`: `Some(owner before)`, an owner entry keeps the old owner), else its owner now
/// (it never changed). `None`: nobody's ("no rep").
pub fn old_owner(first_change: Option<Option<Uuid>>, current: Option<Uuid>) -> Option<Uuid> {
    match first_change {
        Some(before) => before,
        None => current,
    }
}

/// When an older lead was last worked: the later of its last call date and its latest old-CRM
/// note. A value after `now` (future-dated: a bad value) or from `exact_start` on (exact numbers
/// count that work) is left out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LastWorked {
    pub at: Option<DateTime<Utc>>,
    /// A future-dated value was left out.
    pub future_left_out: bool,
}

pub fn last_worked(
    last_call: Option<DateTime<Utc>>,
    last_note: Option<DateTime<Utc>>,
    now: DateTime<Utc>,
    exact_start: DateTime<Utc>,
) -> LastWorked {
    let mut at = None;
    let mut future_left_out = false;
    for v in [last_call, last_note].into_iter().flatten() {
        if v > now {
            future_left_out = true;
        } else if v < exact_start {
            at = at.max(Some(v));
        }
    }
    LastWorked {
        at,
        future_left_out,
    }
}

/// The first day of the month of `day`.
pub fn month_of(day: NaiveDate) -> NaiveDate {
    day.with_day(1).expect("the 1st exists")
}

/// Where an older lead's status puts it. The codes are the status keys of
/// `app.sales_statuses`; a status the studio added is placed by its lane.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OldGroup {
    /// CO: reached Meeting scheduled, DC and onboarding.
    Onboarded,
    /// DC, DC irrelevant: reached Meeting scheduled and DC (the meeting was held).
    Held,
    /// MS, NS (a no-show): reached Meeting scheduled.
    Booked,
    /// NR, NNF, NC, FOK.
    DeadEnd,
    /// Any other closed status (NI, IN, IRRELEVANT, LO, UNFIT, RE, COLD...).
    OtherClosed,
    /// Anything else (NEW, CB, FU, FP, MB...).
    Open,
}

impl OldGroup {
    pub fn of(code: &str, lane: Lane) -> OldGroup {
        match code {
            "CO" => OldGroup::Onboarded,
            "DC" | "DC_IRRELEVANT" => OldGroup::Held,
            "MS" | "NS" => OldGroup::Booked,
            "NR" | "NNF" | "NC" | "FOK" => OldGroup::DeadEnd,
            _ if lane == Lane::Closed => OldGroup::OtherClosed,
            _ => OldGroup::Open,
        }
    }
}

/// One rep's (or nobody's) older numbers for a month, or for the whole period.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, utoipa::ToSchema)]
pub struct OldCounts {
    /// Leads last worked in the month.
    pub leads_worked: i64,
    /// Of those, at Meeting scheduled or past it (MS, NS, DC, DC irrelevant, CO).
    pub reached_meeting: i64,
    /// Of those, at DC or past it (DC, DC irrelevant, CO).
    pub reached_dc: i64,
    /// Of those, onboarded (CO).
    pub onboarded: i64,
    /// NR, NNF, NC, FOK.
    pub dead_ends: i64,
    /// Another closed status.
    pub other_closed: i64,
    /// Still open.
    pub still_open: i64,
    /// Notes written in the old CRM in the month (by the note's author).
    pub old_notes: i64,
}

impl OldCounts {
    pub fn count(&mut self, g: OldGroup) {
        self.leads_worked += 1;
        match g {
            OldGroup::Onboarded => {
                self.reached_meeting += 1;
                self.reached_dc += 1;
                self.onboarded += 1;
            }
            OldGroup::Held => {
                self.reached_meeting += 1;
                self.reached_dc += 1;
            }
            OldGroup::Booked => self.reached_meeting += 1,
            OldGroup::DeadEnd => self.dead_ends += 1,
            OldGroup::OtherClosed => self.other_closed += 1,
            OldGroup::Open => self.still_open += 1,
        }
    }

    pub fn add(&mut self, o: &OldCounts) {
        self.leads_worked += o.leads_worked;
        self.reached_meeting += o.reached_meeting;
        self.reached_dc += o.reached_dc;
        self.onboarded += o.onboarded;
        self.dead_ends += o.dead_ends;
        self.other_closed += o.other_closed;
        self.still_open += o.still_open;
        self.old_notes += o.old_notes;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn d(m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, m, day).unwrap()
    }

    fn t(m: u32, day: u32, h: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, m, day, h, 0, 0).unwrap()
    }

    const MON_FRI: [u8; 5] = [1, 2, 3, 4, 5];

    #[test]
    fn rates_carry_their_counts_and_none_of_nothing() {
        assert_eq!(
            CountRatio::of(3, 4),
            CountRatio {
                num: 3,
                den: 4,
                rate: Some(0.75)
            }
        );
        assert_eq!(CountRatio::of(0, 0).rate, None);
        assert_eq!(CountPerDay::of(10, 4).per_day, Some(2.5));
        assert_eq!(CountPerDay::of(10, 0).per_day, None);
    }

    #[test]
    fn working_days_skip_weekends_holidays_and_days_away() {
        let holidays = [d(12, 25)];
        let away = [(d(12, 16), d(12, 17))];
        let cal = Calendar {
            weekdays: &MON_FRI,
            holidays: &holidays,
            away: &away,
        };
        // 14-27 Dec: ten weekdays, less 25 Dec and 16-17 Dec.
        assert_eq!(cal.working_days(d(12, 14), d(12, 27), d(12, 31)), 7);
        // Only the days up to today count: Mon 28 Dec to Tue 29 Dec of the week.
        assert_eq!(cal.working_days(d(12, 28), d(12, 31), d(12, 29)), 2);
        assert_eq!(cal.working_days(d(12, 28), d(12, 31), d(12, 27)), 0);
        // A six-day week.
        let six = [1, 2, 3, 4, 5, 6];
        let cal = Calendar {
            weekdays: &six,
            holidays: &[],
            away: &[],
        };
        assert_eq!(cal.working_days(d(12, 14), d(12, 20), d(12, 31)), 6);
        assert!(!cal.is_working(d(12, 20))); // Sunday
    }

    #[test]
    fn a_new_lead_is_called_in_time_by_the_second_working_day_after() {
        let holidays = [d(12, 25)];
        let cal = Calendar {
            weekdays: &MON_FRI,
            holidays: &holidays,
            away: &[],
        };
        // Given Friday 18 Dec: in time up to Tuesday 22 Dec.
        let given = d(12, 18);
        assert_eq!(
            cal.called_in_time(given, Some(d(12, 18)), d(12, 29)),
            Some(true)
        );
        assert_eq!(
            cal.called_in_time(given, Some(d(12, 22)), d(12, 29)),
            Some(true)
        );
        assert_eq!(
            cal.called_in_time(given, Some(d(12, 23)), d(12, 29)),
            Some(false)
        );
        assert_eq!(cal.called_in_time(given, None, d(12, 29)), Some(false));
        // Not called yet and Tuesday is today: still in time, counted in neither.
        assert_eq!(cal.called_in_time(given, None, d(12, 22)), None);
        assert_eq!(cal.called_in_time(given, None, d(12, 23)), Some(false));
        // Given Thursday 24 Dec: the holiday and the weekend skipped, in time to Tuesday 29 Dec.
        assert_eq!(
            cal.called_in_time(d(12, 24), Some(d(12, 29)), d(12, 30)),
            Some(true)
        );
        let mut n = NewLeads::default();
        for a in [Some(true), Some(false), None, Some(true)] {
            n.count(a);
        }
        assert_eq!(
            n,
            NewLeads {
                given: 3,
                called_in_time: 2
            }
        );
    }

    #[test]
    fn weeks_start_on_monday_and_are_cut_to_the_period() {
        assert_eq!(
            weeks(d(12, 16), d(12, 29)),
            vec![
                (d(12, 14), d(12, 16), d(12, 20)),
                (d(12, 21), d(12, 21), d(12, 27)),
                (d(12, 28), d(12, 28), d(12, 29)),
            ]
        );
        assert_eq!(
            weeks(d(12, 14), d(12, 14)),
            vec![(d(12, 14), d(12, 14), d(12, 14))]
        );
    }

    #[test]
    fn metrics_read_from_the_counts() {
        let raw = RawCounts {
            calls: 40,
            connected: 10,
            people_called: 30,
            leads_connected: 8,
            booked: 3,
            leads_booked: 2,
            held: 2,
            past_booked: 3,
            past_held: 1,
            past_no_shows: 1,
            fu_due: 5,
            fu_on_time: 4,
        };
        let m = RepMetrics::new(
            &raw,
            &Extras {
                working_days: 4,
                target: Some(50),
                expected: 200,
                new_leads: NewLeads {
                    given: 6,
                    called_in_time: 3,
                },
                overdue: Some(2),
            },
        );
        assert_eq!(m.calls_per_day.per_day, Some(10.0));
        assert_eq!(m.conversations_per_day.per_day, Some(2.5));
        assert_eq!(m.show_rate, CountRatio::of(1, 3));
        assert_eq!(m.awaiting_result, 1);
        assert_eq!(m.conversation_to_meeting, CountRatio::of(2, 8));
        assert_eq!(m.follow_ups_on_time, CountRatio::of(4, 5));
        assert_eq!(m.new_leads_called, CountRatio::of(3, 6));
        assert_eq!(m.pickup_rate, CountRatio::of(10, 40));
        assert!(RepMetrics::has_work(&raw, 0, 0));
        let none = RawCounts::default();
        assert!(!RepMetrics::has_work(&none, 0, 0));
        // No call or booking, but next actions due, overdue now or new leads given: work.
        assert!(RepMetrics::has_work(&RawCounts { fu_due: 3, ..none }, 0, 0));
        assert!(RepMetrics::has_work(&none, 2, 0));
        assert!(RepMetrics::has_work(&none, 0, 1));
    }

    #[test]
    fn status_groups_for_the_older_period() {
        use OldGroup::*;
        for (code, lane, g) in [
            ("CO", Lane::Closed, Onboarded),
            ("DC", Lane::Working, Held),
            ("DC_IRRELEVANT", Lane::Closed, Held),
            ("MS", Lane::Meeting, Booked),
            ("NS", Lane::Closed, Booked),
            ("NR", Lane::Working, DeadEnd),
            ("NNF", Lane::Closed, DeadEnd),
            ("NC", Lane::Closed, DeadEnd),
            ("FOK", Lane::Working, DeadEnd),
            ("NI", Lane::Closed, OtherClosed),
            ("COLD", Lane::Closed, OtherClosed),
            ("UNKNOWN", Lane::Working, Open),
            ("CB", Lane::Working, Open),
            ("MB", Lane::Working, Open),
            ("MADE_UP", Lane::Closed, OtherClosed),
            ("MADE_UP", Lane::Working, Open),
        ] {
            assert_eq!(OldGroup::of(code, lane), g, "{code}");
        }
        let mut c = OldCounts::default();
        for g in [Onboarded, Held, Booked, DeadEnd, OtherClosed, Open, Open] {
            c.count(g);
        }
        assert_eq!(
            c,
            OldCounts {
                leads_worked: 7,
                reached_meeting: 3,
                reached_dc: 2,
                onboarded: 1,
                dead_ends: 1,
                other_closed: 1,
                still_open: 2,
                old_notes: 0,
            }
        );
        // Everything worked is in exactly one of booked-or-further, dead end, other closed, open.
        assert_eq!(
            c.reached_meeting + c.dead_ends + c.other_closed + c.still_open,
            c.leads_worked
        );
    }

    #[test]
    fn an_older_lead_is_the_owners_before_the_first_change() {
        let (a, b) = (Uuid::from_u128(1), Uuid::from_u128(2));
        // Moved from A to B by the spreading: A's.
        assert_eq!(old_owner(Some(Some(a)), Some(b)), Some(a));
        // Nobody's before it was handed out: no rep.
        assert_eq!(old_owner(Some(None), Some(b)), None);
        // Never moved: its owner now.
        assert_eq!(old_owner(None, Some(b)), Some(b));
        assert_eq!(old_owner(None, None), None);
    }

    #[test]
    fn an_older_lead_was_last_worked_at_the_later_of_its_call_and_note() {
        let now = t(12, 29, 6);
        let exact = ist_start(exact_from());
        assert_eq!(exact, t(12, 13, 18) + chrono::Duration::minutes(30));
        let w = last_worked(Some(t(11, 3, 5)), Some(t(11, 20, 5)), now, exact);
        assert_eq!(w.at, Some(t(11, 20, 5)));
        assert!(!w.future_left_out);
        // A future-dated call is left out; the note still says when.
        let w = last_worked(Some(t(12, 31, 5)), Some(t(10, 2, 5)), now, exact);
        assert_eq!(w.at, Some(t(10, 2, 5)));
        assert!(w.future_left_out);
        // A call since exact numbers started is theirs, not the older period's.
        let w = last_worked(Some(t(12, 20, 5)), None, now, exact);
        assert_eq!(w.at, None);
        assert!(!w.future_left_out);
        assert_eq!(last_worked(None, None, now, exact).at, None);
        assert_eq!(month_of(d(11, 20)), d(11, 1));
    }
}
