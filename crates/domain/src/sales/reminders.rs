//! Automatic meeting reminders to the lead (owner, 22 Dec 2026): the schedule the sales manager
//! sets, when each reminder is due, and how the meeting's time is written. Pure: "now" is always
//! an argument.
//!
//! Reminders go to the lead only, never to reps: they have the meeting in their calendar.

use chrono::{DateTime, Duration, NaiveTime, Utc};
use chrono_tz::Tz;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::day::{local_instant, zone_or_default};
use super::google::meetings::abbrev;
use super::settings::SettingKey;

/// The email template the default schedule uses (seeded for every studio).
pub const EMAIL_TEMPLATE_NAME: &str = "Meeting reminder";
/// The WhatsApp template of a meeting with a video link, and of one without.
pub const WA_TEMPLATE: &str = "meeting_reminder";
pub const WA_TEMPLATE_NO_LINK: &str = "meeting_reminder_no_link";

pub const MAX_REMINDERS: usize = 10;
pub const MAX_DAYS: u32 = 30;
pub const MIN_MINUTES: u32 = 5;
/// Two days: anything longer is set in days.
pub const MAX_MINUTES: u32 = 48 * 60;

/// When a reminder goes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(tag = "unit", rename_all = "snake_case")]
pub enum When {
    /// `days` days before the meeting's day (0: on the day) at `time` (`HH:MM`), both in the
    /// lead's time.
    Days { days: u32, time: String },
    /// So many minutes before the meeting starts.
    Minutes { minutes: u32 },
}

/// One reminder of the schedule.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Reminder {
    /// Stays the same when the reminder is changed (1 to 40 of a-z, 0-9, `_`, `-`).
    pub id: String,
    pub when: When,
    pub whatsapp: bool,
    pub email: bool,
    /// The email's template; absent: the one named "Meeting reminder".
    #[serde(default)]
    pub email_template_id: Option<Uuid>,
    pub on: bool,
}

/// How a reminder goes out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Channel {
    WhatsApp,
    Email,
}

impl Channel {
    pub fn as_str(self) -> &'static str {
        match self {
            Channel::WhatsApp => "whatsapp",
            Channel::Email => "email",
        }
    }

    pub fn parse(s: &str) -> Option<Channel> {
        match s {
            "whatsapp" => Some(Channel::WhatsApp),
            "email" => Some(Channel::Email),
            _ => None,
        }
    }

    /// "on WhatsApp", "by email".
    pub fn words(self) -> &'static str {
        match self {
            Channel::WhatsApp => "on WhatsApp",
            Channel::Email => "by email",
        }
    }
}

fn parse_time(s: &str) -> Option<NaiveTime> {
    if s.len() != 5 {
        return None;
    }
    NaiveTime::parse_from_str(s, "%H:%M").ok()
}

impl Reminder {
    pub fn channels(&self) -> impl Iterator<Item = Channel> {
        [
            self.whatsapp.then_some(Channel::WhatsApp),
            self.email.then_some(Channel::Email),
        ]
        .into_iter()
        .flatten()
    }

    /// When it is due for a meeting at `at`, for a lead in `zone`.
    pub fn due_at(&self, at: DateTime<Utc>, zone: Tz) -> Option<DateTime<Utc>> {
        match &self.when {
            When::Days { days, time } => {
                let day = at
                    .with_timezone(&zone)
                    .date_naive()
                    .checked_sub_days(chrono::Days::new(u64::from(*days)))?;
                Some(local_instant(zone, day, parse_time(time)?))
            }
            When::Minutes { minutes } => Some(at - Duration::minutes(i64::from(*minutes))),
        }
    }

    /// [`Reminder::due_at`] when it is still worth sending: ahead of `now` and before the
    /// meeting starts. One whose time has passed is skipped.
    pub fn upcoming(
        &self,
        at: DateTime<Utc>,
        zone: Tz,
        now: DateTime<Utc>,
    ) -> Option<DateTime<Utc>> {
        self.due_at(at, zone).filter(|due| *due > now && *due < at)
    }

    /// "3 days before, at 10:00", "1 hour before".
    pub fn label(&self) -> String {
        let n = |n: u32, unit: &str| {
            if n == 1 {
                format!("1 {unit}")
            } else {
                format!("{n} {unit}s")
            }
        };
        match &self.when {
            When::Days { days: 0, time } => format!("On the day, at {time}"),
            When::Days { days, time } => format!("{} before, at {time}", n(*days, "day")),
            When::Minutes { minutes } if minutes % 60 == 0 => {
                format!("{} before", n(minutes / 60, "hour"))
            }
            When::Minutes { minutes } => format!("{} before", n(*minutes, "minute")),
        }
    }
}

/// Why a schedule cannot be saved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScheduleError {
    TooMany,
    BadId,
    BadDays,
    BadTime,
    BadMinutes,
    NoChannel,
}

impl ScheduleError {
    pub fn code(self) -> &'static str {
        match self {
            ScheduleError::TooMany => "too_many_reminders",
            ScheduleError::BadId => "bad_reminder_id",
            ScheduleError::BadDays => "bad_days",
            ScheduleError::BadTime => "bad_time",
            ScheduleError::BadMinutes => "bad_minutes",
            ScheduleError::NoChannel => "no_channel",
        }
    }
}

/// Studio setting "meeting.reminders".
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Schedule {
    pub reminders: Vec<Reminder>,
}

impl Default for Schedule {
    fn default() -> Self {
        let r = |id: &str, when: When| Reminder {
            id: id.into(),
            when,
            whatsapp: true,
            email: true,
            email_template_id: None,
            on: true,
        };
        Schedule {
            reminders: vec![
                r(
                    "days-before",
                    When::Days {
                        days: 3,
                        time: "10:00".into(),
                    },
                ),
                r(
                    "on-the-day",
                    When::Days {
                        days: 0,
                        time: "09:00".into(),
                    },
                ),
                r("shortly-before", When::Minutes { minutes: 60 }),
            ],
        }
    }
}

impl Schedule {
    pub fn check(&self) -> Result<(), ScheduleError> {
        if self.reminders.len() > MAX_REMINDERS {
            return Err(ScheduleError::TooMany);
        }
        for (i, r) in self.reminders.iter().enumerate() {
            let id_ok = !r.id.is_empty()
                && r.id.len() <= 40
                && r.id.bytes().all(|b| {
                    b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'-')
                });
            if !id_ok || self.reminders[..i].iter().any(|o| o.id == r.id) {
                return Err(ScheduleError::BadId);
            }
            match &r.when {
                When::Days { days, .. } if *days > MAX_DAYS => return Err(ScheduleError::BadDays),
                When::Days { time, .. } if parse_time(time).is_none() => {
                    return Err(ScheduleError::BadTime);
                }
                When::Minutes { minutes } if !(MIN_MINUTES..=MAX_MINUTES).contains(minutes) => {
                    return Err(ScheduleError::BadMinutes);
                }
                _ => {}
            }
            if !r.whatsapp && !r.email {
                return Err(ScheduleError::NoChannel);
            }
        }
        Ok(())
    }

    /// The reminder with this id, when it is switched on and uses `channel`.
    pub fn live(&self, id: &str, channel: Channel) -> Option<&Reminder> {
        self.reminders
            .iter()
            .find(|r| r.id == id && r.on && r.channels().any(|c| c == channel))
    }
}

pub struct ScheduleKey;
impl SettingKey for ScheduleKey {
    const KEY: &'static str = "meeting.reminders";
    type Value = Schedule;
}

/// The lead's zone: their own, else their country's, else the booking rep's, else India's.
pub fn lead_zone(time_zone: Option<&str>, country: Option<&str>, rep_zone: &str) -> Tz {
    let known = |z: &str| z.trim().parse::<Tz>().is_ok();
    let own = time_zone.filter(|z| known(z));
    let of_country = country.and_then(crate::sales::phone::zone_for_country);
    if own.is_some() || of_country.is_some_and(known) {
        zone_or_default(own, country)
    } else {
        zone_or_default(Some(rep_zone), None)
    }
}

/// "3:00 pm IST".
fn time_words(at: DateTime<Utc>, zone: Tz) -> String {
    let t = at.with_timezone(&zone);
    format!("{} {}", t.format("%-I:%M %P"), abbrev(&t))
}

/// "Tuesday, 29 December at 3:00 pm IST", in the lead's `zone`: the day and time in full.
pub fn meeting_at_words(at: DateTime<Utc>, zone: Tz) -> String {
    let day = at.with_timezone(&zone).format("%A, %-d %B");
    format!("{day} at {}", time_words(at, zone))
}

/// The meeting's time as the reminder says it, read at `now` in the lead's `zone`:
/// "on Tuesday, 29 December at 3:00 pm IST", "today at 3:00 pm IST", or, under 2 hours away,
/// "in about an hour, at 3:00 pm IST" ("in less than an hour" under 45 minutes).
pub fn meeting_when(at: DateTime<Utc>, now: DateTime<Utc>, zone: Tz) -> String {
    let time = time_words(at, zone);
    let away = at - now;
    if away > Duration::zero() && away < Duration::hours(2) {
        let about = if away < Duration::minutes(45) {
            "in less than an hour"
        } else {
            "in about an hour"
        };
        return format!("{about}, at {time}");
    }
    if at.with_timezone(&zone).date_naive() == now.with_timezone(&zone).date_naive() {
        format!("today at {time}")
    } else {
        format!("on {}", meeting_at_words(at, zone))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    const IST: Tz = chrono_tz::Asia::Kolkata;

    fn utc(d: u32, h: u32, m: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, d, h, m, 0).unwrap()
    }

    /// Tue 29 Dec, 3:00 pm in India.
    fn meeting() -> DateTime<Utc> {
        utc(29, 9, 30)
    }

    #[test]
    fn meeting_when_reads_as_the_design_says() {
        assert_eq!(
            meeting_when(meeting(), utc(26, 4, 30), IST),
            "on Tuesday, 29 December at 3:00 pm IST"
        );
        assert_eq!(
            meeting_when(meeting(), utc(29, 3, 30), IST),
            "today at 3:00 pm IST"
        );
        assert_eq!(
            meeting_when(meeting(), utc(29, 8, 30), IST),
            "in about an hour, at 3:00 pm IST"
        );
        assert_eq!(
            meeting_when(meeting(), utc(29, 7, 30), IST),
            "today at 3:00 pm IST",
            "two hours away is not \"about an hour\""
        );
        assert_eq!(
            meeting_when(meeting(), utc(29, 9, 0), IST),
            "in less than an hour, at 3:00 pm IST"
        );
    }

    #[test]
    fn today_is_the_leads_day_and_the_zone_is_named() {
        // 9:30 UTC on the 29th is 4:30 am in New York; 20:00 UTC on the 28th is still the 28th
        // there (and already the 29th in India).
        let ny = chrono_tz::America::New_York;
        assert_eq!(
            meeting_when(meeting(), utc(28, 20, 0), ny),
            "on Tuesday, 29 December at 4:30 am EST"
        );
        assert_eq!(
            meeting_when(meeting(), utc(28, 20, 0), IST),
            "today at 3:00 pm IST"
        );
        assert_eq!(
            meeting_when(meeting(), utc(26, 0, 0), chrono_tz::Asia::Dubai),
            "on Tuesday, 29 December at 1:30 pm GMT+4"
        );
    }

    #[test]
    fn the_day_and_time_in_full_never_say_today() {
        assert_eq!(
            meeting_at_words(meeting(), IST),
            "Tuesday, 29 December at 3:00 pm IST"
        );
    }

    #[test]
    fn the_default_schedule_is_three_reminders_in_the_leads_time() {
        let s = Schedule::default();
        assert_eq!(s.check(), Ok(()));
        let due: Vec<_> = s
            .reminders
            .iter()
            .map(|r| r.due_at(meeting(), IST).unwrap())
            .collect();
        assert_eq!(due, [utc(26, 4, 30), utc(29, 3, 30), utc(29, 8, 30)]);
        let labels: Vec<_> = s.reminders.iter().map(Reminder::label).collect();
        assert_eq!(
            labels,
            [
                "3 days before, at 10:00",
                "On the day, at 09:00",
                "1 hour before"
            ]
        );
    }

    #[test]
    fn a_reminder_whose_time_has_passed_is_skipped() {
        let s = Schedule::default();
        // Booked the day before: the 3-day one has passed.
        let now = utc(28, 6, 0);
        let left: Vec<_> = s
            .reminders
            .iter()
            .filter(|r| r.upcoming(meeting(), IST, now).is_some())
            .map(|r| r.id.as_str())
            .collect();
        assert_eq!(left, ["on-the-day", "shortly-before"]);
        // "On the day at 09:00" is after a meeting at 8 am.
        let early = utc(29, 2, 30);
        assert_eq!(s.reminders[1].upcoming(early, IST, now), None);
    }

    #[test]
    fn a_schedule_is_checked() {
        let one = |when: When| Schedule {
            reminders: vec![Reminder {
                id: "a".into(),
                when,
                whatsapp: true,
                email: false,
                email_template_id: None,
                on: true,
            }],
        };
        let days = |days, time: &str| {
            one(When::Days {
                days,
                time: time.into(),
            })
        };
        assert_eq!(days(31, "10:00").check(), Err(ScheduleError::BadDays));
        assert_eq!(days(1, "25:00").check(), Err(ScheduleError::BadTime));
        assert_eq!(days(1, "9:00").check(), Err(ScheduleError::BadTime));
        assert_eq!(
            one(When::Minutes { minutes: 1 }).check(),
            Err(ScheduleError::BadMinutes)
        );
        assert_eq!(
            one(When::Minutes { minutes: 2881 }).check(),
            Err(ScheduleError::BadMinutes)
        );
        let mut s = one(When::Minutes { minutes: 30 });
        assert_eq!(s.check(), Ok(()));
        assert_eq!(s.reminders[0].label(), "30 minutes before");
        s.reminders.push(s.reminders[0].clone());
        assert_eq!(s.check(), Err(ScheduleError::BadId));
        s.reminders.pop();
        s.reminders[0].whatsapp = false;
        assert_eq!(s.check(), Err(ScheduleError::NoChannel));
    }

    #[test]
    fn the_leads_zone_falls_back_to_country_then_rep_then_india() {
        assert_eq!(
            lead_zone(Some("Asia/Dubai"), Some("IN"), "Europe/London"),
            chrono_tz::Asia::Dubai
        );
        assert_eq!(
            lead_zone(None, Some("AE"), "Europe/London"),
            chrono_tz::Asia::Dubai
        );
        assert_eq!(
            lead_zone(None, None, "Europe/London"),
            chrono_tz::Europe::London
        );
        assert_eq!(lead_zone(Some("No/Where"), None, "nope"), IST);
    }

    fn at(m: u32, d: u32, h: u32, min: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2027, m, d, h, min, 0).unwrap()
    }

    fn days(days: u32, time: &str) -> Reminder {
        Reminder {
            id: "a".into(),
            when: When::Days {
                days,
                time: time.into(),
            },
            whatsapp: true,
            email: true,
            email_template_id: None,
            on: true,
        }
    }

    /// London's clocks go forward on 28 March 2027 at 01:00 UTC.
    #[test]
    fn reminders_across_the_clocks_going_forward_keep_the_leads_clock() {
        let london = chrono_tz::Europe::London;
        // Tue 30 March, 3:00 pm BST.
        let meeting = at(3, 30, 14, 0);
        assert_eq!(
            days(3, "10:00").due_at(meeting, london),
            Some(at(3, 27, 10, 0))
        );
        assert_eq!(
            days(0, "09:00").due_at(meeting, london),
            Some(at(3, 30, 8, 0))
        );
        // 01:30 does not exist on the 28th: an hour later, 02:30 BST.
        assert_eq!(
            days(2, "01:30").due_at(meeting, london),
            Some(at(3, 28, 1, 30))
        );
        let minutes = Reminder {
            when: When::Minutes { minutes: 2880 },
            ..days(0, "09:00")
        };
        assert_eq!(minutes.due_at(meeting, london), Some(at(3, 28, 14, 0)));
        assert_eq!(
            meeting_at_words(meeting, london),
            "Tuesday, 30 March at 3:00 pm BST"
        );
        assert_eq!(
            meeting_at_words(at(3, 27, 15, 0), london),
            "Saturday, 27 March at 3:00 pm GMT"
        );
    }

    /// And back on 31 October 2027: 01:30 happens twice, and the first of the two is used.
    #[test]
    fn a_time_that_happens_twice_is_the_first_one() {
        let london = chrono_tz::Europe::London;
        assert_eq!(
            days(0, "01:30").due_at(at(10, 31, 12, 0), london),
            Some(at(10, 31, 0, 30))
        );
    }

    #[test]
    fn a_reminder_due_now_or_at_the_start_is_not_sent() {
        let meeting = meeting();
        let hour = Reminder {
            when: When::Minutes { minutes: 60 },
            ..days(0, "09:00")
        };
        let due = hour.due_at(meeting, IST).unwrap();
        assert_eq!(hour.upcoming(meeting, IST, due), None);
        assert_eq!(
            hour.upcoming(meeting, IST, due - Duration::seconds(1)),
            Some(due)
        );
        // "On the day at 15:00" for a meeting at 3 pm is not before it.
        assert_eq!(days(0, "15:00").upcoming(meeting, IST, utc(28, 0, 0)), None);
    }

    #[test]
    fn the_exact_bounds_of_a_schedule() {
        let check = |r: Reminder| Schedule { reminders: vec![r] }.check();
        let minutes = |m| Reminder {
            when: When::Minutes { minutes: m },
            ..days(0, "09:00")
        };
        for ok in [
            minutes(5),
            minutes(2880),
            days(30, "00:00"),
            days(0, "23:59"),
        ] {
            assert_eq!(check(ok), Ok(()));
        }
        assert_eq!(check(minutes(4)), Err(ScheduleError::BadMinutes));
        for time in ["24:00", "12:60", "", "0900", "09:00:00"] {
            assert_eq!(check(days(1, time)), Err(ScheduleError::BadTime), "{time}");
        }
        for id in ["", "A", "with space", &"a".repeat(41)] {
            let r = Reminder {
                id: id.into(),
                ..days(1, "09:00")
            };
            assert_eq!(check(r), Err(ScheduleError::BadId), "{id}");
        }
        let many = |n: usize| Schedule {
            reminders: (0..n)
                .map(|i| Reminder {
                    id: format!("r{i}"),
                    ..days(1, "09:00")
                })
                .collect(),
        };
        assert_eq!(many(10).check(), Ok(()));
        assert_eq!(many(11).check(), Err(ScheduleError::TooMany));
    }

    #[test]
    fn a_reminder_is_live_only_when_on_and_for_its_channel() {
        let mut s = Schedule {
            reminders: vec![Reminder {
                email: false,
                ..days(1, "09:00")
            }],
        };
        assert!(s.live("a", Channel::WhatsApp).is_some());
        assert!(s.live("a", Channel::Email).is_none());
        assert!(s.live("b", Channel::WhatsApp).is_none());
        s.reminders[0].on = false;
        assert!(s.live("a", Channel::WhatsApp).is_none());
    }

    #[test]
    fn meeting_when_at_its_edges() {
        let m = meeting();
        let said = |before: i64| meeting_when(m, m - Duration::minutes(before), IST);
        assert_eq!(said(44), "in less than an hour, at 3:00 pm IST");
        assert_eq!(said(45), "in about an hour, at 3:00 pm IST");
        assert_eq!(said(119), "in about an hour, at 3:00 pm IST");
        assert_eq!(said(120), "today at 3:00 pm IST");
        assert_eq!(said(0), "today at 3:00 pm IST");
        // Just after midnight, 30 minutes before a meeting that day.
        let early = utc(28, 18, 45);
        assert_eq!(
            meeting_when(early, early - Duration::minutes(30), IST),
            "in less than an hour, at 12:15 am IST"
        );
    }
}
