//! Follow-ups the sales lead asked for after launch (Dec 2026):
//!
//! - **Retry and reshuffle.** When a person's tries run out with no answer, they move once, by
//!   themselves, to another rep ([`pick_rep`]); the second time they are parked as before.
//! - **"Later today"** on the after-call card: a call-back a few hours on, or the next working
//!   morning when that is past the rep's working hours ([`later_today`]).
//! - **WhatsApp after the brochure** (an email with files, such as the "Brochure" template's PDF):
//!   the template sent by one click ([`WhatsAppFollowUp`]).
//! - **A closer after the meeting**: a person who takes leads that reach DC ([`Closer`]).
//!
//! Every rule takes "now" as an argument (never the database clock).

use chrono::{DateTime, Duration, NaiveDate, NaiveTime, Timelike, Utc};
use chrono_tz::Tz;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::day::settings::Hours;
use super::settings::SettingKey;

/// Studio setting "day.later_today": how many hours "Later today" puts a call-back ahead.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(default)]
pub struct LaterToday {
    /// 1 to 8.
    pub hours: u8,
}

impl Default for LaterToday {
    fn default() -> Self {
        LaterToday { hours: 3 }
    }
}

pub struct LaterTodayKey;
impl SettingKey for LaterTodayKey {
    const KEY: &'static str = "day.later_today";
    type Value = LaterToday;
}

/// The template the launch had made for a follow-up after a call (design §8.4).
pub const DEFAULT_FOLLOW_UP_TEMPLATE: &str = "cgi_call_followup";

/// Studio setting "chat.follow_up": the WhatsApp template sent after the brochure.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(default)]
pub struct WhatsAppFollowUp {
    /// A template name of `app.sales_wa_templates`.
    pub template: String,
}

impl Default for WhatsAppFollowUp {
    fn default() -> Self {
        WhatsAppFollowUp {
            template: DEFAULT_FOLLOW_UP_TEMPLATE.into(),
        }
    }
}

pub struct WhatsAppFollowUpKey;
impl SettingKey for WhatsAppFollowUpKey {
    const KEY: &'static str = "chat.follow_up";
    type Value = WhatsAppFollowUp;
}

/// Studio setting "lead.closer": who closes deals after a meeting, one per market (22 Dec
/// 2026; one person may be both). Empty: nobody (off) for that market.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(default)]
pub struct Closer {
    /// The India closer, a sales user of the studio (the name the release before reads).
    pub user_id: Option<Uuid>,
    /// The International closer.
    pub international_id: Option<Uuid>,
}

impl Closer {
    /// The closer of a lead of `market`.
    pub fn for_market(&self, market: crate::sales::market::Market) -> Option<Uuid> {
        match market {
            crate::sales::market::Market::India => self.user_id,
            crate::sales::market::Market::International => self.international_id,
        }
    }
}

pub struct CloserKey;
impl SettingKey for CloserKey {
    const KEY: &'static str = "lead.closer";
    type Value = Closer;
}

/// The status that sends a lead to the closer (Discovery call done).
pub const DISCOVERY_DONE: &str = "DC";

/// Does a status change from `from` to `to` send the lead to the closer?
pub fn goes_to_closer(from: &str, to: &str) -> bool {
    to == DISCOVERY_DONE && from != DISCOVERY_DONE
}

/// Why a follow-up setting was refused (the API's `422` code).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FollowUpSettingError {
    LaterToday,
    Template,
    Closer,
}

impl FollowUpSettingError {
    pub fn code(self) -> &'static str {
        match self {
            FollowUpSettingError::LaterToday => "later_today_out_of_range",
            FollowUpSettingError::Template => "unknown_template",
            FollowUpSettingError::Closer => "closer_not_in_sales",
        }
    }
}

/// "Later today" is 1 to 8 hours ahead.
pub fn check_later_today(v: &LaterToday) -> Result<(), FollowUpSettingError> {
    if (1..=8).contains(&v.hours) {
        Ok(())
    } else {
        Err(FollowUpSettingError::LaterToday)
    }
}

/// The call-back "Later today" sets, on the rep's own clock (the follow-up date and time Today
/// reads in the rep's zone): `delay_hours` from `now`, to the minute. When that is past the end
/// of working hours, or today is not a working day, the start of the next working day; when it
/// is before the start of a working day, that day's start.
pub fn later_today(
    now: DateTime<Utc>,
    rep_zone: Tz,
    hours: &Hours,
    delay_hours: u8,
    is_working_day: impl Fn(NaiveDate) -> bool,
) -> (NaiveDate, NaiveTime) {
    let local = now.with_timezone(&rep_zone);
    let today = local.date_naive();
    let target = local.naive_local() + Duration::hours(i64::from(delay_hours));
    let target_time = target
        .time()
        .with_second(0)
        .and_then(|t| t.with_nanosecond(0))
        .unwrap_or(target.time());
    if is_working_day(today) && target.date() == today && target_time < hours.end {
        return (today, target_time.max(hours.start));
    }
    let mut day = today;
    for _ in 0..366 {
        day = day.succ_opt().unwrap_or(day);
        if is_working_day(day) {
            return (day, hours.start);
        }
    }
    (today.succ_opt().unwrap_or(today), hours.start)
}

/// How many working days after an Email or WhatsApp next action is sent the lead comes back
/// (audit 23 Dec: sending cleared the date and the lead fell off Today for good).
pub const REPLY_WAIT_WORKING_DAYS: u32 = 2;

/// The day `n` working days after `from` (`from` itself never counts; at least one day on).
pub fn working_days_on(
    from: NaiveDate,
    n: u32,
    is_working_day: impl Fn(NaiveDate) -> bool,
) -> NaiveDate {
    let mut day = from;
    let mut left = n.max(1);
    // At most a year ahead: a calendar with no working day at all still gets an answer.
    for _ in 0..366 {
        day = day.succ_opt().unwrap_or(day);
        if is_working_day(day) {
            left -= 1;
            if left == 0 {
                return day;
            }
        }
    }
    day
}

/// What a lead waits for once the Email or WhatsApp its next action asked for has gone: the
/// studio's own "A reply to my email", or its WhatsApp twin.
pub fn reply_waiting(sent: super::status::FollowUpAction) -> &'static str {
    match sent {
        super::status::FollowUpAction::WhatsApp => "A reply to my WhatsApp",
        _ => "A reply to my email",
    }
}

/// A rep who might take a person whose tries ran out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub rep: Uuid,
    pub name: String,
    /// People they own who are not closed and not parked.
    pub open: i64,
    /// Away on their own today.
    pub away: bool,
    /// Their country, segment and list limits take this person.
    pub takes: bool,
    /// People they already have at this person's company (0 with no company).
    pub at_company: i64,
}

/// The rep a person moves to when their tries ran out: never `from`, never a rep away today or
/// whose limits do not take the person; a rep with nobody at the person's company first (15 Dec:
/// leads at one company go to different reps), then the fewest open leads, then by name. `None`
/// when nobody qualifies (the person is parked as before).
pub fn pick_rep(candidates: &[Candidate], from: Option<Uuid>) -> Option<Uuid> {
    candidates
        .iter()
        .filter(|c| Some(c.rep) != from && !c.away && c.takes)
        .min_by(|a, b| {
            (a.at_company > 0, a.open, a.name.to_lowercase(), a.rep).cmp(&(
                b.at_company > 0,
                b.open,
                b.name.to_lowercase(),
                b.rep,
            ))
        })
        .map(|c| c.rep)
}

/// The timeline line of a reshuffle: "No answer 5 times; moved from Asha to Meera".
pub fn reshuffle_text(tries: i32, from: &str, to: &str) -> String {
    let times = if tries == 1 {
        "once".to_string()
    } else {
        format!("{tries} times")
    };
    format!("No answer {times}; moved from {from} to {to}")
}

/// The timeline line of a move to the closer: "Moved to Devyani for closure after the meeting",
/// or "... after the discovery call" when the lead never had a meeting (round 3, ui no. 22: it
/// said "after the meeting" beside "Meeting: None booked").
pub fn closer_text(closer: &str, had_meeting: bool) -> String {
    let after = if had_meeting {
        "the meeting"
    } else {
        "the discovery call"
    };
    format!("Moved to {closer} for closure after {after}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Datelike, TimeZone, Weekday};

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    fn t(h: u32, m: u32) -> NaiveTime {
        NaiveTime::from_hms_opt(h, m, 0).unwrap()
    }

    #[test]
    fn a_sent_email_comes_back_two_working_days_on() {
        let weekdays = |d: NaiveDate| d.weekday().number_from_monday() <= 5;
        // Wed 23 Dec 2026: Fri 25.
        assert_eq!(
            working_days_on(d(2026, 12, 23), REPLY_WAIT_WORKING_DAYS, weekdays),
            d(2026, 12, 25)
        );
        // Thu 24: past the weekend, Mon 28.
        assert_eq!(
            working_days_on(d(2026, 12, 24), REPLY_WAIT_WORKING_DAYS, weekdays),
            d(2026, 12, 28)
        );
        // A holiday on Fri 25 counts as no day: Mon 28.
        let no_xmas = |x: NaiveDate| weekdays(x) && x != d(2026, 12, 25);
        assert_eq!(
            working_days_on(d(2026, 12, 23), 2, no_xmas),
            d(2026, 12, 28)
        );
        assert_eq!(
            reply_waiting(crate::sales::status::FollowUpAction::Email),
            "A reply to my email"
        );
        assert_eq!(
            reply_waiting(crate::sales::status::FollowUpAction::WhatsApp),
            "A reply to my WhatsApp"
        );
    }

    fn at(zone: Tz, day: NaiveDate, h: u32, m: u32, s: u32) -> DateTime<Utc> {
        zone.with_ymd_and_hms(day.year(), day.month(), day.day(), h, m, s)
            .unwrap()
            .with_timezone(&Utc)
    }

    fn weekdays(day: NaiveDate) -> bool {
        !matches!(day.weekday(), Weekday::Sat | Weekday::Sun)
    }

    const IST: Tz = chrono_tz::Asia::Kolkata;
    const LONDON: Tz = chrono_tz::Europe::London;

    #[test]
    fn defaults_are_the_sales_leads() {
        assert_eq!(LaterToday::default().hours, 3);
        assert_eq!(WhatsAppFollowUp::default().template, "cgi_call_followup");
        assert_eq!(Closer::default().user_id, None);
        // A stored value with a missing field reads the default.
        let v: LaterToday = serde_json::from_str("{}").unwrap();
        assert_eq!(v.hours, 3);
    }

    #[test]
    fn one_closer_per_market_and_the_old_shape_still_reads() {
        use crate::sales::market::Market;
        let a = Uuid::now_v7();
        let b = Uuid::now_v7();
        let c = Closer {
            user_id: Some(a),
            international_id: Some(b),
        };
        assert_eq!(c.for_market(Market::India), Some(a));
        assert_eq!(c.for_market(Market::International), Some(b));
        // The release before wrote only `user_id`: India's; International has none.
        let old: Closer = serde_json::from_value(serde_json::json!({ "user_id": a })).unwrap();
        assert_eq!(old.for_market(Market::India), Some(a));
        assert_eq!(old.for_market(Market::International), None);
    }

    #[test]
    fn later_today_is_1_to_8_hours() {
        for ok in [1, 3, 8] {
            assert!(check_later_today(&LaterToday { hours: ok }).is_ok(), "{ok}");
        }
        for bad in [0, 9, 24] {
            assert_eq!(
                check_later_today(&LaterToday { hours: bad }),
                Err(FollowUpSettingError::LaterToday),
                "{bad}"
            );
        }
        assert_eq!(
            FollowUpSettingError::LaterToday.code(),
            "later_today_out_of_range"
        );
    }

    #[test]
    fn later_today_inside_working_hours_is_today_a_few_hours_on() {
        // Wednesday 11:07:42 in India: back at 14:07 the same day.
        let wed = d(2026, 12, 9);
        let r = later_today(at(IST, wed, 11, 7, 42), IST, &Hours::default(), 3, weekdays);
        assert_eq!(r, (wed, t(14, 7)));
    }

    #[test]
    fn later_today_past_working_hours_is_the_next_working_morning() {
        let hours = Hours::default();
        // Wednesday 15:30 + 3 h = 18:30, past 18:00: Thursday 09:00.
        let wed = d(2026, 12, 9);
        let r = later_today(at(IST, wed, 15, 30, 0), IST, &hours, 3, weekdays);
        assert_eq!(r, (d(2026, 12, 10), t(9, 0)));
        // Exactly the end of the day is outside it too.
        let r = later_today(at(IST, wed, 15, 0, 0), IST, &hours, 3, weekdays);
        assert_eq!(r, (d(2026, 12, 10), t(9, 0)));
        // Friday evening: Monday morning.
        let fri = d(2026, 12, 11);
        let r = later_today(at(IST, fri, 16, 0, 0), IST, &hours, 3, weekdays);
        assert_eq!(r, (d(2026, 12, 14), t(9, 0)));
        // Late at night, the clock passing midnight: the next working morning.
        let r = later_today(at(IST, wed, 22, 0, 0), IST, &hours, 3, weekdays);
        assert_eq!(r, (d(2026, 12, 10), t(9, 0)));
        // A holiday is skipped like a weekend.
        let r = later_today(at(IST, wed, 16, 0, 0), IST, &hours, 3, |x| {
            weekdays(x) && x != d(2026, 12, 10)
        });
        assert_eq!(r, (d(2026, 12, 11), t(9, 0)));
    }

    #[test]
    fn later_today_early_in_the_morning_waits_for_the_start() {
        let wed = d(2026, 12, 9);
        let r = later_today(at(IST, wed, 5, 0, 0), IST, &Hours::default(), 3, weekdays);
        assert_eq!(r, (wed, t(9, 0)));
    }

    #[test]
    fn later_today_on_a_day_off_is_the_next_working_morning() {
        let sat = d(2026, 12, 12);
        let r = later_today(at(IST, sat, 10, 0, 0), IST, &Hours::default(), 3, weekdays);
        assert_eq!(r, (d(2026, 12, 14), t(9, 0)));
    }

    #[test]
    fn later_today_follows_the_reps_own_zone() {
        // 14:00 in London is 19:30 in India. A London rep: 17:00 London, inside the day.
        let wed = d(2026, 12, 9);
        let now = at(LONDON, wed, 14, 0, 0);
        assert_eq!(
            later_today(now, LONDON, &Hours::default(), 3, weekdays),
            (wed, t(17, 0))
        );
        // The same instant for a rep in India is past their day.
        assert_eq!(
            later_today(now, IST, &Hours::default(), 3, weekdays),
            (d(2026, 12, 10), t(9, 0))
        );
        // A London rep at 16:00 + 3 h: Thursday 09:00 London.
        let r = later_today(
            at(LONDON, wed, 16, 0, 0),
            LONDON,
            &Hours::default(),
            3,
            weekdays,
        );
        assert_eq!(r, (d(2026, 12, 10), t(9, 0)));
    }

    fn cand(n: u128, name: &str, open: i64) -> Candidate {
        Candidate {
            rep: Uuid::from_u128(n),
            name: name.into(),
            open,
            away: false,
            takes: true,
            at_company: 0,
        }
    }

    #[test]
    fn pick_rep_takes_the_fewest_open_leads_never_the_same_rep() {
        let asha = cand(1, "Asha", 0);
        let meera = cand(2, "Meera", 7);
        let kabir = cand(3, "Kabir", 3);
        let all = [asha.clone(), meera.clone(), kabir.clone()];
        // Asha has the fewest, but the person comes from her.
        assert_eq!(pick_rep(&all, Some(asha.rep)), Some(kabir.rep));
        assert_eq!(pick_rep(&all, Some(kabir.rep)), Some(asha.rep));
        // A tie goes by name.
        let tie = [cand(4, "Zoe", 2), cand(5, "Bina", 2)];
        assert_eq!(pick_rep(&tie, None), Some(Uuid::from_u128(5)));
    }

    #[test]
    fn pick_rep_skips_the_away_and_those_whose_limits_say_no() {
        let mut away = cand(1, "Asha", 0);
        away.away = true;
        let mut limited = cand(2, "Meera", 1);
        limited.takes = false;
        let busy = cand(3, "Kabir", 40);
        let from = Uuid::from_u128(9);
        assert_eq!(
            pick_rep(&[away.clone(), limited.clone(), busy.clone()], Some(from)),
            Some(busy.rep)
        );
        assert_eq!(pick_rep(&[away, limited], Some(from)), None);
        assert_eq!(pick_rep(&[cand(9, "Self", 0)], Some(from)), None);
        assert_eq!(pick_rep(&[], Some(from)), None);
    }

    #[test]
    fn the_timeline_lines() {
        assert_eq!(
            reshuffle_text(5, "Asha", "Meera"),
            "No answer 5 times; moved from Asha to Meera"
        );
        assert_eq!(
            reshuffle_text(1, "Asha", "Meera"),
            "No answer once; moved from Asha to Meera"
        );
        assert_eq!(
            closer_text("Devyani", true),
            "Moved to Devyani for closure after the meeting"
        );
        assert_eq!(
            closer_text("Devyani", false),
            "Moved to Devyani for closure after the discovery call"
        );
    }

    #[test]
    fn only_reaching_dc_goes_to_the_closer() {
        assert!(goes_to_closer("MS", "DC"));
        assert!(goes_to_closer("CB", "DC"));
        assert!(!goes_to_closer("DC", "DC"));
        assert!(!goes_to_closer("MS", "CB"));
    }

    #[test]
    fn reshuffle_prefers_a_rep_with_nobody_at_that_company() {
        let mut busy_there = cand(1, "Asha", 1);
        busy_there.at_company = 2;
        let free_there = cand(2, "Meera", 9);
        assert_eq!(
            pick_rep(&[busy_there, free_there.clone()], None),
            Some(free_there.rep)
        );
    }
}
