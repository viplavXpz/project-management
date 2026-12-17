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
    /// Late and due follow-ups (no time, or a time on an earlier day).
    Due,
    /// Call-backs with a time today.
    Timed,
    /// People to try again (retry date before the end of today).
    Retry,
    /// Fresh leads never called.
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
            SectionKey::Due => "Next actions due",
            SectionKey::Timed => "Call back at a set time",
            SectionKey::Retry => "Try again",
            SectionKey::Fresh => "Fresh leads",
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
            _ => Reason::Today,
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
