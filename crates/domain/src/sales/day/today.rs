//! Today (design §7.1): the sections, their order and the words on each row. The list is worked
//! out when it is opened; these rules take "now" as an argument.

use chrono::{DateTime, NaiveDate, NaiveTime, Timelike, Utc};
use chrono_tz::Tz;

use super::settings::Hours;

/// The five sections, in the order they are shown and walked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SectionKey {
    /// People who wrote back (WhatsApp or email) and wait for an answer: first, because a reply
    /// is the warmest lead (D1, owner 16 Dec).
    Replied,
    /// Priority: late and due follow-ups (no time, or a time on an earlier day), by status
    /// (MS, CB, MB, FP, then the rest) and then most overdue first; last, the open working leads
    /// with no next step at all ("No next step", audit 23 Dec: such a lead was listed nowhere).
    Due,
    /// Call-backs with a time today.
    Timed,
    /// People to try again (retry date before the end of today).
    Retry,
    /// New leads never called (the old "Fresh").
    Fresh,
}

impl SectionKey {
    pub const ALL: [SectionKey; 5] = [
        SectionKey::Replied,
        SectionKey::Due,
        SectionKey::Timed,
        SectionKey::Retry,
        SectionKey::Fresh,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            SectionKey::Replied => "replied",
            SectionKey::Due => "due",
            SectionKey::Timed => "timed",
            SectionKey::Retry => "retry",
            SectionKey::Fresh => "fresh",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            SectionKey::Replied => "Replied",
            SectionKey::Due => "Priority",
            SectionKey::Timed => "Timed call-backs",
            SectionKey::Retry => "Try again",
            SectionKey::Fresh => "New leads",
        }
    }
}

/// Why a person is on Today, as shown on their row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    /// A follow-up this many days late.
    Late(i64),
    /// A follow-up due today.
    Today,
    /// A call-back at this time today (the rep's clock).
    At(NaiveTime),
    /// The next try, out of the rule's tries.
    Attempt { n: i32, of: u8 },
    /// A fresh lead.
    New,
    /// An open working lead with no next action, no retry, no reply and not fresh: listed last
    /// in Priority so it is never lost (audit 23 Dec).
    NoNextStep,
}

impl Reason {
    pub fn text(&self) -> String {
        match *self {
            Reason::Late(1) => "1 day late".into(),
            Reason::Late(n) => format!("{n} days late"),
            Reason::Today => "today".into(),
            Reason::At(t) => time_text(t),
            Reason::Attempt { n, of } => format!("attempt {n} of {of}"),
            Reason::New => "new".into(),
            Reason::NoNextStep => "No next step".into(),
        }
    }
}

/// The reason for a person in `section` on the rep's `today`.
pub fn reason_for(
    section: SectionKey,
    follow_up_on: Option<NaiveDate>,
    follow_up_time: Option<NaiveTime>,
    tries: i32,
    max_tries: u8,
    today: NaiveDate,
) -> Reason {
    match section {
        // The words of a reply need its channel and moment: see `replied_text`.
        SectionKey::Replied => Reason::Today,
        SectionKey::Due => match follow_up_on {
            Some(on) if on < today => Reason::Late((today - on).num_days()),
            Some(_) => Reason::Today,
            None => Reason::NoNextStep,
        },
        SectionKey::Timed => match follow_up_time {
            Some(t) => Reason::At(t),
            None => Reason::Today,
        },
        SectionKey::Retry => Reason::Attempt {
            n: tries
                .saturating_add(1)
                .clamp(1, i32::from(max_tries.max(1))),
            of: max_tries,
        },
        SectionKey::Fresh => Reason::New,
    }
}

/// "Replied on WhatsApp 1 day ago", "Replied by email 3 hours ago", "Replied on WhatsApp just now".
pub fn replied_text(whatsapp: bool, at: DateTime<Utc>, now: DateTime<Utc>) -> String {
    let how = if whatsapp { "on WhatsApp" } else { "by email" };
    let mins = (now - at).num_minutes().max(0);
    let ago = match mins {
        0..=1 => "just now".to_string(),
        2..=59 => format!("{mins} min ago"),
        60..=119 => "1 hour ago".to_string(),
        120..=1439 => format!("{} hours ago", mins / 60),
        1440..=2879 => "1 day ago".to_string(),
        _ => format!("{} days ago", mins / 1440),
    };
    format!("Replied {how} {ago}")
}

/// "15:30", "11:05", "00:15": the app's one 24-hour clock (UX review 2.2).
pub fn time_text(t: NaiveTime) -> String {
    format!("{:02}:{:02}", t.hour(), t.minute())
}

/// Is it inside working hours for someone in `zone` at `now`?
pub fn inside_hours(now: DateTime<Utc>, zone: Tz, hours: &Hours) -> bool {
    let local = now.with_timezone(&zone).time();
    hours.start <= local && local < hours.end
}

/// Calling hours in the lead's own time (22 Dec 2026): 9:00 to 19:00. Today holds back a call
/// outside them; the Call button still works, with a warning. Separate from the meeting warning
/// (08:00 to 20:00), which is its own setting.
pub const CALLING_START: (u32, u32) = (9, 0);
pub const CALLING_END: (u32, u32) = (19, 0);

fn hm(h: u32, m: u32) -> NaiveTime {
    NaiveTime::from_hms_opt(h, m, 0).unwrap_or(NaiveTime::MIN)
}

/// Studio setting "test.calling_hours_off": calling hours are not kept (nothing is held back,
/// Call never asks). Only the browser tests' fixture (`/api/dev/sales/fixture`, a test build)
/// writes it, so a test passes whatever the hour; no screen or route of a release sets it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct CallingHoursOff(pub bool);

pub struct CallingHoursOffKey;
impl crate::sales::settings::SettingKey for CallingHoursOffKey {
    const KEY: &'static str = "test.calling_hours_off";
    type Value = CallingHoursOff;
}

/// Is the next thing to do with a lead a call? Not for a reply waiting for an answer, nor a next
/// action to email or WhatsApp: calling hours hold back calls only.
pub fn is_call(key: SectionKey, follow_up_action: Option<&str>) -> bool {
    key != SectionKey::Replied && follow_up_action.is_none_or(|a| a == "call")
}

/// When a lead in `zone` can next be called: `None` while it is inside calling hours there now,
/// else the next 9:00 in their time (today when it is still early there, else tomorrow).
pub fn calls_from(now: DateTime<Utc>, zone: Tz) -> Option<DateTime<Utc>> {
    let local = now.with_timezone(&zone);
    let (start, end) = (
        hm(CALLING_START.0, CALLING_START.1),
        hm(CALLING_END.0, CALLING_END.1),
    );
    let t = local.time();
    if start <= t && t < end {
        return None;
    }
    let day = if t < start {
        local.date_naive()
    } else {
        local.date_naive().succ_opt().unwrap_or(local.date_naive())
    };
    Some(super::local_instant(zone, day, start))
}

/// "calls from 14:30 your time": when a held-back lead can be called, on the SDR's clock (with
/// the day when it is not the SDR's today).
pub fn calls_from_text(at: DateTime<Utc>, now: DateTime<Utc>, rep_zone: Tz) -> String {
    let local = at.with_timezone(&rep_zone);
    let today = now.with_timezone(&rep_zone).date_naive();
    let time = time_text(local.time());
    if local.date_naive() == today {
        format!("calls from {time} your time")
    } else if Some(local.date_naive()) == today.succ_opt() {
        format!("calls from {time} tomorrow your time")
    } else {
        format!("calls from {time} on {} your time", local.format("%-d %b"))
    }
}

/// How many minutes before its time a timed call-back comes up (round 2, 24 Dec: Save and next
/// offered a call-back promised for 16:00 at 10:10, and again after every save).
pub const TIMED_EARLY_MINUTES: i64 = 10;

/// When a timed call-back for `at` on `on` (the rep's clock, `rep_zone`) comes up: 10 minutes
/// before its time ([`TIMED_EARLY_MINUTES`]).
pub fn timed_from(on: NaiveDate, at: NaiveTime, rep_zone: Tz) -> DateTime<Utc> {
    super::local_instant(rep_zone, on, at) - chrono::Duration::minutes(TIMED_EARLY_MINUTES)
}

/// When a call may go, when it is held back `now`: a timed call-back until it comes up
/// (`comes_up`, [`timed_from`]); a call outside calling hours in the lead's time (`lead_zone`,
/// when `calling_hours` are kept) until they begin there; both, the later of the two.
pub fn held_until(
    comes_up: Option<DateTime<Utc>>,
    now: DateTime<Utc>,
    lead_zone: Tz,
    calling_hours: bool,
) -> Option<DateTime<Utc>> {
    let early = comes_up.filter(|t| *t > now);
    let hours = calling_hours
        .then(|| calls_from(early.unwrap_or(now), lead_zone))
        .flatten();
    hours.or(early)
}

/// How long after a missed call a timed call-back is offered again, when the call came in the
/// minutes before its time (round 3, sdr #3: a call at 15:52 for 16:00 that went unanswered
/// ticked the lead for the rest of the day).
pub const EARLY_MISS_GAP_MINUTES: i64 = 15;

/// What the rep's calls to one lead today say, for a timed call-back: the start of their last
/// answered call, and of their last call (or try) that went unanswered.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CallsToday {
    pub connected: Option<DateTime<Utc>>,
    pub missed: Option<DateTime<Utc>>,
}

impl CallsToday {
    /// The later of the two.
    pub fn last(&self) -> Option<DateTime<Utc>> {
        self.connected.max(self.missed)
    }
}

/// When a timed call-back for `at` on `on` (promised on the clock of `zone`) comes up: 10 minutes
/// before its time ([`timed_from`]). A miss in the minutes before its time (one that would be
/// offered again after it came up anyway: within [`EARLY_MISS_GAP_MINUTES`] of it) offers it again
/// at its time, or 15 minutes after the miss, whichever is later (round 3, sdr #3).
pub fn timed_comes_up(
    on: NaiveDate,
    at: NaiveTime,
    zone: Tz,
    missed: Option<DateTime<Utc>>,
) -> DateTime<Utc> {
    let promised = super::local_instant(zone, on, at);
    let from = timed_from(on, at, zone);
    let gap = chrono::Duration::minutes(EARLY_MISS_GAP_MINUTES);
    match missed {
        Some(m) if m < promised && m + gap > from => promised.max(m + gap),
        _ => from,
    }
}

/// A timed call-back is worked for now when the rep got through after it came up, or called
/// (answered or not) at or after the promised time. An unanswered call before the time does not
/// tick it: it comes up again ([`timed_comes_up`], round 3, sdr #3).
pub fn timed_worked(on: NaiveDate, at: NaiveTime, zone: Tz, calls: CallsToday) -> bool {
    let promised = super::local_instant(zone, on, at);
    calls
        .connected
        .is_some_and(|c| c >= timed_from(on, at, zone))
        || calls.last().is_some_and(|c| c >= promised)
}

/// When a listed lead came into its section, for whether the rep has already worked it today
/// (audit 23 Dec: a call-back promised this morning for 16:00 was taken as done all day, because
/// the lead had been called this morning). A timed call-back comes in when it comes up
/// ([`timed_comes_up`]: 10 minutes before its time on the clock it was promised on, `zone`, or
/// later after a miss just before it, `missed`), a reply when it came; every other section at
/// the start of the rep's day. Never before the start of the day.
pub fn listed_since(
    key: SectionKey,
    follow_up_on: Option<NaiveDate>,
    follow_up_time: Option<NaiveTime>,
    replied_at: Option<DateTime<Utc>>,
    day_start: DateTime<Utc>,
    zone: Tz,
    missed: Option<DateTime<Utc>>,
) -> DateTime<Utc> {
    let at = match (key, follow_up_on, follow_up_time) {
        (SectionKey::Timed, Some(on), Some(t)) => Some(timed_comes_up(on, t, zone, missed)),
        (SectionKey::Replied, _, _) => replied_at,
        _ => None,
    };
    at.map_or(day_start, |a| a.max(day_start))
}

/// Worked for now: the rep's last call to the lead (or the last try recorded) came at or after it
/// came into its section ([`listed_since`]). Save and next passes such a lead by.
pub fn worked_since(last_touch: Option<DateTime<Utc>>, since: DateTime<Utc>) -> bool {
    last_touch.is_some_and(|t| t >= since)
}

/// People inside working hours first; the order is otherwise kept.
pub fn inside_first<T>(items: Vec<T>, inside: impl Fn(&T) -> bool) -> Vec<T> {
    let (mut first, rest): (Vec<T>, Vec<T>) = items.into_iter().partition(|i| inside(i));
    first.extend(rest);
    first
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sales::day::{day_bounds, local_day, local_instant};
    use chrono::TimeZone;

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    fn t(h: u32, m: u32) -> NaiveTime {
        NaiveTime::from_hms_opt(h, m, 0).unwrap()
    }

    #[test]
    fn the_sections_keep_their_keys_under_the_owners_names() {
        // Rule B (23 Dec 2026): Priority and New leads; the keys stay.
        let named: Vec<(&str, &str)> = SectionKey::ALL
            .iter()
            .map(|k| (k.as_str(), k.label()))
            .collect();
        assert_eq!(
            named,
            [
                ("replied", "Replied"),
                ("due", "Priority"),
                ("timed", "Timed call-backs"),
                ("retry", "Try again"),
                ("fresh", "New leads")
            ]
        );
    }

    #[test]
    fn a_due_lead_with_no_date_says_no_next_step() {
        let today = d(2026, 12, 23);
        let r = reason_for(SectionKey::Due, None, None, 2, 5, today);
        assert_eq!(r, Reason::NoNextStep);
        assert_eq!(r.text(), "No next step");
        assert_eq!(
            reason_for(SectionKey::Due, Some(today), None, 0, 5, today),
            Reason::Today
        );
    }

    #[test]
    fn a_call_back_for_later_today_is_not_worked_by_the_morning_call() {
        let ist = chrono_tz::Asia::Kolkata;
        let today = d(2026, 12, 23);
        let (start, _) = day_bounds(today, ist);
        let morning = local_instant(ist, today, t(10, 5));
        let since = listed_since(
            SectionKey::Timed,
            Some(today),
            Some(t(16, 0)),
            None,
            start,
            ist,
            Some(morning),
        );
        // It comes up 10 minutes early (round 2, 24 Dec); a miss this morning changes nothing.
        assert_eq!(since, local_instant(ist, today, t(15, 50)));
        let at = |h, m| Some(local_instant(ist, today, t(h, m)));
        let worked = |connected, missed| {
            timed_worked(today, t(16, 0), ist, CallsToday { connected, missed })
        };
        assert!(!worked(Some(morning), None), "promised for 16:00");
        assert!(!worked(None, Some(morning)));
        // Got through once it came up, or called at its time (answered or not): worked.
        assert!(worked(at(15, 55), None));
        assert!(worked(None, at(16, 2)));
        assert!(worked(at(10, 0), at(16, 0)));
        // Priority, retries and new leads: any call today.
        let due = listed_since(SectionKey::Due, Some(today), None, None, start, ist, None);
        assert_eq!(due, start);
        assert!(worked_since(Some(morning), due));
        assert!(!worked_since(None, due));
        // A reply that came after the call is waiting again.
        let reply = local_instant(ist, today, t(11, 0));
        let r = listed_since(
            SectionKey::Replied,
            None,
            None,
            Some(reply),
            start,
            ist,
            None,
        );
        assert!(!worked_since(Some(morning), r));
        // A reply from yesterday: any call today answers it.
        let old = start - chrono::Duration::hours(5);
        let r = listed_since(SectionKey::Replied, None, None, Some(old), start, ist, None);
        assert!(worked_since(Some(morning), r));
    }

    /// Round 3, sdr #3: Pooja asked for 16:00. She comes up at 15:50, the rep dials at 15:52 and
    /// she is in a meeting: she is not ticked for the day, she comes up again at 16:07.
    #[test]
    fn a_miss_in_the_early_minutes_offers_the_call_back_again_at_its_time() {
        let ist = chrono_tz::Asia::Kolkata;
        let today = d(2026, 12, 8);
        let at = |h, m| local_instant(ist, today, t(h, m));
        let up = |missed| timed_comes_up(today, t(16, 0), ist, missed);
        let worked = |missed| {
            timed_worked(
                today,
                t(16, 0),
                ist,
                CallsToday {
                    connected: None,
                    missed,
                },
            )
        };
        // 15:52, unanswered: not worked, back at 16:07 (15 minutes after the miss).
        assert!(!worked(Some(at(15, 52))));
        assert_eq!(up(Some(at(15, 52))), at(16, 7));
        // 15:45, a call while it was still held: back at its time, 16:00.
        assert!(!worked(Some(at(15, 45))));
        assert_eq!(up(Some(at(15, 45))), at(16, 0));
        // A miss long before (the morning's) leaves it at 15:50.
        assert_eq!(up(Some(at(10, 5))), at(15, 50));
        assert_eq!(up(Some(at(15, 34))), at(15, 50));
        // A miss at or after its time is a try at the promised time: worked.
        assert!(worked(Some(at(16, 0))));
        assert!(worked(Some(at(16, 3))));
        assert_eq!(up(Some(at(16, 3))), at(15, 50));
        // Held until it comes up again.
        let again = up(Some(at(15, 52)));
        assert_eq!(held_until(Some(again), at(15, 55), ist, true), Some(again));
        assert_eq!(held_until(Some(again), at(16, 7), ist, true), None);
        // The listed-since moment follows it.
        let (start, _) = day_bounds(today, ist);
        assert_eq!(
            listed_since(
                SectionKey::Timed,
                Some(today),
                Some(t(16, 0)),
                None,
                start,
                ist,
                Some(at(15, 52))
            ),
            at(16, 7)
        );
    }

    /// Tc #8: the timed hold outside India's clock and the middle of the day.
    #[test]
    fn the_timed_hold_follows_the_clock_it_was_promised_on() {
        let london: Tz = chrono_tz::Europe::London;
        let ist = chrono_tz::Asia::Kolkata;
        let today = d(2026, 12, 8);
        // A London rep's 16:00 comes up at 15:50 London (21:20 India).
        assert_eq!(
            timed_comes_up(today, t(16, 0), london, None),
            Utc.with_ymd_and_hms(2026, 12, 8, 15, 50, 0).unwrap()
        );
        // Early and late in the day: 09:05 comes up at 08:55, 19:05 at 18:55.
        assert_eq!(
            timed_comes_up(today, t(9, 5), ist, None),
            local_instant(ist, today, t(8, 55))
        );
        assert_eq!(
            timed_comes_up(today, t(19, 5), ist, None),
            local_instant(ist, today, t(18, 55))
        );
        // 00:05 comes up at 23:55 the evening before (never lost across midnight).
        assert_eq!(
            timed_comes_up(today, t(0, 5), ist, None),
            local_instant(ist, d(2026, 12, 7), t(23, 55))
        );
    }

    #[test]
    fn a_timed_call_back_is_held_until_10_minutes_before_its_time() {
        let ist = chrono_tz::Asia::Kolkata;
        let today = d(2026, 12, 8);
        let up = timed_from(today, t(16, 0), ist);
        assert_eq!(up, local_instant(ist, today, t(15, 50)));
        let at = |h, m| local_instant(ist, today, t(h, m));
        // At 10:10 it is held until 15:50; from 15:50 it is not.
        assert_eq!(held_until(Some(up), at(10, 10), ist, true), Some(up));
        assert_eq!(held_until(Some(up), at(15, 50), ist, true), None);
        assert_eq!(held_until(Some(up), at(16, 2), ist, true), None);
        // Held whether or not calling hours are kept (the browser tests switch those off).
        assert_eq!(held_until(Some(up), at(10, 10), ist, false), Some(up));
        // Not timed: only calling hours hold it.
        assert_eq!(held_until(None, at(10, 10), ist, true), None);
        assert_eq!(
            held_until(None, at(7, 0), ist, true),
            Some(local_instant(ist, today, t(9, 0)))
        );
        assert_eq!(held_until(None, at(7, 0), ist, false), None);
        // A call-back for 18:00 India time with a lead in London: it comes up at 17:50 India,
        // 12:20 London, inside their hours; one for 08:30 India is 03:00 London, so it waits for
        // 09:00 London.
        let london: Tz = "Europe/London".parse().unwrap();
        let late = timed_from(today, t(18, 0), ist);
        assert_eq!(held_until(Some(late), at(10, 0), london, true), Some(late));
        let early = timed_from(today, t(8, 30), ist);
        assert_eq!(
            held_until(Some(early), at(7, 0), london, true),
            Some(local_instant(london, today, t(9, 0)))
        );
    }

    #[test]
    fn only_a_call_is_held_back() {
        assert!(is_call(SectionKey::Fresh, None));
        assert!(is_call(SectionKey::Due, Some("call")));
        assert!(!is_call(SectionKey::Due, Some("email")));
        assert!(!is_call(SectionKey::Timed, Some("whatsapp")));
        assert!(!is_call(SectionKey::Replied, None));
    }

    #[test]
    fn calling_hours_hold_a_lead_outside_9_to_19_their_time() {
        use chrono::TimeZone;
        let london: Tz = "Europe/London".parse().unwrap();
        let kolkata = chrono_tz::Asia::Kolkata;
        // 10:00 in India is 04:30 in London (winter): held until 09:00 London, 14:30 India.
        let now = Utc.with_ymd_and_hms(2026, 12, 21, 4, 30, 0).unwrap();
        let from = calls_from(now, london).expect("held");
        assert_eq!(from, Utc.with_ymd_and_hms(2026, 12, 21, 9, 0, 0).unwrap());
        assert_eq!(
            calls_from_text(from, now, kolkata),
            "calls from 14:30 your time"
        );
        // Inside: not held.
        let noon = Utc.with_ymd_and_hms(2026, 12, 21, 12, 0, 0).unwrap();
        assert_eq!(calls_from(noon, london), None);
        // 19:00 sharp is outside: tomorrow at 09:00.
        let seven = Utc.with_ymd_and_hms(2026, 12, 21, 19, 0, 0).unwrap();
        let next = calls_from(seven, london).unwrap();
        assert_eq!(next, Utc.with_ymd_and_hms(2026, 12, 22, 9, 0, 0).unwrap());
        assert_eq!(
            calls_from_text(next, seven, london),
            "calls from 09:00 tomorrow your time"
        );
    }

    #[test]
    fn a_leads_zone_follows_the_area_code_in_the_us() {
        use crate::sales::day::lead_zone;
        // A US lead whose import stored the country's main zone: the area code wins.
        assert_eq!(
            lead_zone(Some("America/New_York"), Some("US"), Some("+14155550100")).name(),
            "America/Los_Angeles"
        );
        // A zone someone chose stays.
        assert_eq!(
            lead_zone(Some("America/Denver"), Some("US"), Some("+14155550100")).name(),
            "America/Denver"
        );
        // An area code that does not settle it: the country's main zone.
        assert_eq!(
            lead_zone(None, Some("US"), Some("+18505550100")).name(),
            "America/New_York"
        );
        // Other countries: their main zone, whatever the number.
        assert_eq!(
            lead_zone(None, Some("GB"), Some("+14155550100")).name(),
            "Europe/London"
        );
        assert_eq!(
            lead_zone(None, None, Some("+61290000000")).name(),
            "Australia/Sydney"
        );
        assert_eq!(lead_zone(None, None, None).name(), "Asia/Kolkata");
    }

    #[test]
    fn a_lead_with_no_country_takes_its_numbers_countrys_zone() {
        use crate::sales::day::lead_zone;
        // No country known: the main number's country, not India.
        assert_eq!(
            lead_zone(None, None, Some("+447400123456")).name(),
            "Europe/London"
        );
        assert_eq!(
            lead_zone(None, Some(" "), Some("+971501234567")).name(),
            "Asia/Dubai"
        );
        // A US number and no country: its area code.
        assert_eq!(
            lead_zone(None, None, Some("+14155550100")).name(),
            "America/Los_Angeles"
        );
        // An area code only counts for a number of the lead's own country.
        assert_eq!(
            lead_zone(None, Some("IN"), Some("+14155550100")).name(),
            "Asia/Kolkata"
        );
        assert_eq!(
            lead_zone(None, Some("AU"), Some("+14155550100")).name(),
            "Australia/Sydney"
        );
        // A Canadian lead with a US number shares the plan: the area code counts.
        assert_eq!(
            lead_zone(None, Some("CA"), Some("+14155550100")).name(),
            "America/Los_Angeles"
        );
    }

    #[test]
    fn reason_text() {
        let today = d(2026, 12, 8);
        let r = |s, on, at, tries| reason_for(s, on, at, tries, 4, today).text();
        assert_eq!(
            r(SectionKey::Due, Some(d(2026, 12, 6)), None, 0),
            "2 days late"
        );
        assert_eq!(
            r(SectionKey::Due, Some(d(2026, 12, 7)), None, 0),
            "1 day late"
        );
        // A timed follow-up from an earlier day is late too.
        assert_eq!(
            r(SectionKey::Due, Some(d(2026, 12, 7)), Some(t(15, 30)), 0),
            "1 day late"
        );
        assert_eq!(r(SectionKey::Due, Some(today), None, 0), "today");
        assert_eq!(
            r(SectionKey::Timed, Some(today), Some(t(15, 30)), 0),
            "15:30"
        );
        assert_eq!(r(SectionKey::Retry, None, None, 2), "attempt 3 of 4");
        assert_eq!(r(SectionKey::Fresh, None, None, 0), "new");
        // The app's one 24-hour clock (UX review 2.2).
        assert_eq!(time_text(t(11, 5)), "11:05");
        assert_eq!(time_text(t(12, 0)), "12:00");
        assert_eq!(time_text(t(0, 15)), "00:15");
    }

    #[test]
    fn replied_words() {
        let now = Utc.with_ymd_and_hms(2026, 12, 16, 12, 0, 0).unwrap();
        let ago = |m: i64| now - chrono::Duration::minutes(m);
        assert_eq!(
            replied_text(true, ago(0), now),
            "Replied on WhatsApp just now"
        );
        assert_eq!(
            replied_text(true, ago(5), now),
            "Replied on WhatsApp 5 min ago"
        );
        assert_eq!(
            replied_text(false, ago(180), now),
            "Replied by email 3 hours ago"
        );
        assert_eq!(
            replied_text(true, ago(1500), now),
            "Replied on WhatsApp 1 day ago"
        );
        assert_eq!(
            replied_text(true, ago(4400), now),
            "Replied on WhatsApp 3 days ago"
        );
    }

    #[test]
    fn inside_hours_first_keeps_order_otherwise() {
        let items = vec![(1, false), (2, true), (3, false), (4, true)];
        let ordered: Vec<i32> = inside_first(items, |i| i.1)
            .into_iter()
            .map(|i| i.0)
            .collect();
        assert_eq!(ordered, [2, 4, 1, 3]);
    }

    #[test]
    fn inside_hours_follows_the_persons_zone() {
        let ist: Tz = chrono_tz::Asia::Kolkata;
        let dubai: Tz = chrono_tz::Asia::Dubai;
        let london: Tz = chrono_tz::Europe::London;
        // 10:00 in India is 08:30 in Dubai and 04:30 in London.
        let now = local_instant(ist, d(2026, 12, 8), t(10, 0));
        assert!(inside_hours(now, ist, &Hours::default()));
        assert!(!inside_hours(now, dubai, &Hours::default()));
        assert!(!inside_hours(now, london, &Hours::default()));
        let evening = local_instant(ist, d(2026, 12, 8), t(18, 0));
        assert!(
            !inside_hours(evening, ist, &Hours::default()),
            "the end is outside"
        );
    }

    #[test]
    fn today_for_a_rep_in_london_at_01_00_ist_is_still_yesterday() {
        let ist: Tz = chrono_tz::Asia::Kolkata;
        let london: Tz = chrono_tz::Europe::London;
        let now = local_instant(ist, d(2026, 12, 8), t(1, 0));
        assert_eq!(local_day(now, ist), d(2026, 12, 8));
        assert_eq!(local_day(now, london), d(2026, 12, 7));
        let (start, end) = day_bounds(d(2026, 12, 7), london);
        assert_eq!(start, Utc.with_ymd_and_hms(2026, 12, 7, 0, 0, 0).unwrap());
        assert_eq!(end, Utc.with_ymd_and_hms(2026, 12, 8, 0, 0, 0).unwrap());
    }
}
