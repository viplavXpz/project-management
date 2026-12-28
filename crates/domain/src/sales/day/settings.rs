//! Settings of the rep's day (lane B). Studio keys `day.retry`, `day.hours`; rep keys
//! `day.takes`, `day.away` (and the shared `day.rep`, `crate::sales::settings::RepDay`).

use chrono::{NaiveDate, NaiveTime};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::sales::settings::{RepDay, SettingKey};

/// The retry rule (design §9.1): how many tries, how far apart, alternating time of day.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(default)]
pub struct RetryRule {
    /// Retries on (the default). Off (hotfix, 28 Dec 2026): a miss plans no next try and never
    /// parks or hands the lead on, and Today has no Try again (those leads stay with their rep,
    /// hidden, and do not count toward the target), so fresh leads fill the day. Nothing is
    /// cleared: turned back on, Try again is as it was.
    pub enabled: bool,
    /// Tries before the lead is parked.
    pub max_tries: u8,
    /// Working days between two tries.
    pub gap_working_days: u8,
    /// A morning try is followed by an afternoon one, and the other way round.
    pub alternate_half_day: bool,
}

impl Default for RetryRule {
    fn default() -> Self {
        RetryRule {
            enabled: true,
            max_tries: 5,
            gap_working_days: 2,
            alternate_half_day: true,
        }
    }
}

pub struct RetryRuleKey;
impl SettingKey for RetryRuleKey {
    const KEY: &'static str = "day.retry";
    type Value = RetryRule;
}

/// Working hours, in each person's own time zone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(default)]
pub struct Hours {
    #[schema(value_type = String, example = "09:00:00")]
    pub start: NaiveTime,
    #[schema(value_type = String, example = "18:00:00")]
    pub end: NaiveTime,
}

impl Default for Hours {
    fn default() -> Self {
        Hours {
            start: NaiveTime::from_hms_opt(9, 0, 0).unwrap_or(NaiveTime::MIN),
            end: NaiveTime::from_hms_opt(18, 0, 0).unwrap_or(NaiveTime::MIN),
        }
    }
}

pub struct HoursKey;
impl SettingKey for HoursKey {
    const KEY: &'static str = "day.hours";
    type Value = Hours;
}

/// Which fresh leads a rep takes. Empty = no limit.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(default)]
pub struct Takes {
    /// ISO country codes ("IN", "AE").
    pub countries: Vec<String>,
    /// Company segments.
    pub segments: Vec<String>,
    /// Import lists.
    pub list_ids: Vec<Uuid>,
}

impl Takes {
    /// Does this rep take a lead from `country`, `segment` and `list`?
    pub fn allows(&self, country: Option<&str>, segment: Option<&str>, list: Option<Uuid>) -> bool {
        let fits = |wanted: &[String], have: Option<&str>| {
            wanted.is_empty()
                || have.is_some_and(|h| wanted.iter().any(|w| w.eq_ignore_ascii_case(h.trim())))
        };
        fits(&self.countries, country)
            && fits(&self.segments, segment)
            && (self.list_ids.is_empty() || list.is_some_and(|l| self.list_ids.contains(&l)))
    }
}

pub struct TakesKey;
impl SettingKey for TakesKey {
    const KEY: &'static str = "day.takes";
    type Value = Takes;
}

/// Days a rep is away (both ends included).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct Away {
    pub from: NaiveDate,
    pub to: NaiveDate,
}

impl Away {
    pub fn includes(&self, day: NaiveDate) -> bool {
        self.from <= day && day <= self.to
    }
}

/// Is `day` inside any of `away`?
pub fn is_away(away: &[Away], day: NaiveDate) -> bool {
    away.iter().any(|a| a.includes(day))
}

pub struct AwayKey;
impl SettingKey for AwayKey {
    const KEY: &'static str = "day.away";
    type Value = Vec<Away>;
}

/// Why a setting was refused (the API's `422` code).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingError {
    MaxTries,
    Gap,
    Hours,
    Target,
    WorkingDays,
    TimeZone,
    AwayDates,
    Country,
}

impl SettingError {
    pub fn code(self) -> &'static str {
        match self {
            SettingError::MaxTries => "max_tries_out_of_range",
            SettingError::Gap => "gap_out_of_range",
            SettingError::Hours => "hours_invalid",
            SettingError::Target => "target_out_of_range",
            SettingError::WorkingDays => "working_days_invalid",
            SettingError::TimeZone => "time_zone_invalid",
            SettingError::AwayDates => "away_dates_invalid",
            SettingError::Country => "country_invalid",
        }
    }
}

pub fn check_retry(r: &RetryRule) -> Result<(), SettingError> {
    if !(1..=10).contains(&r.max_tries) {
        return Err(SettingError::MaxTries);
    }
    if !(1..=10).contains(&r.gap_working_days) {
        return Err(SettingError::Gap);
    }
    Ok(())
}

pub fn check_hours(h: &Hours) -> Result<(), SettingError> {
    if h.start >= h.end {
        return Err(SettingError::Hours);
    }
    Ok(())
}

pub fn check_rep_day(d: &RepDay) -> Result<(), SettingError> {
    if !(1..=500).contains(&d.target) {
        return Err(SettingError::Target);
    }
    if d.working_days.is_empty() || d.working_days.iter().any(|w| !(1..=7).contains(w)) {
        return Err(SettingError::WorkingDays);
    }
    let tz = d.time_zone.trim();
    if tz != d.time_zone || tz.parse::<chrono_tz::Tz>().is_err() {
        return Err(SettingError::TimeZone);
    }
    Ok(())
}

pub fn check_away(away: &[Away]) -> Result<(), SettingError> {
    if away.len() > 50 || away.iter().any(|a| a.from > a.to) {
        return Err(SettingError::AwayDates);
    }
    Ok(())
}

pub fn check_takes(t: &Takes) -> Result<(), SettingError> {
    if t.countries
        .iter()
        .any(|c| c.len() != 2 || !c.chars().all(|ch| ch.is_ascii_uppercase()))
    {
        return Err(SettingError::Country);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_the_designs() {
        let r = RetryRule::default();
        assert_eq!(
            (r.max_tries, r.gap_working_days, r.alternate_half_day),
            (5, 2, true)
        );
        let h = Hours::default();
        assert_eq!(h.start.to_string(), "09:00:00");
        assert_eq!(h.end.to_string(), "18:00:00");
        assert!(Takes::default().allows(None, None, None));
    }

    /// A `day.retry` row saved before the switch existed keeps retries on.
    #[test]
    fn a_saved_rule_without_the_switch_keeps_retries_on() {
        let r: RetryRule = serde_json::from_value(serde_json::json!({
            "max_tries": 3, "gap_working_days": 1, "alternate_half_day": false
        }))
        .unwrap();
        assert!(r.enabled);
        assert_eq!(r.max_tries, 3);
        let off: RetryRule =
            serde_json::from_value(serde_json::json!({ "enabled": false })).unwrap();
        assert!(!off.enabled);
        assert_eq!(off.max_tries, 5);
    }

    #[test]
    fn takes_limits_by_country_segment_and_list() {
        let t = Takes {
            countries: vec!["AE".into()],
            ..Takes::default()
        };
        assert!(t.allows(Some("AE"), None, None));
        assert!(!t.allows(Some("IN"), None, None));
        assert!(!t.allows(None, None, None));
        let l = Uuid::now_v7();
        let t = Takes {
            list_ids: vec![l],
            ..Takes::default()
        };
        assert!(t.allows(None, None, Some(l)));
        assert!(!t.allows(None, None, Some(Uuid::now_v7())));
    }

    #[test]
    fn checks_refuse_nonsense() {
        assert!(
            check_retry(&RetryRule {
                max_tries: 0,
                ..RetryRule::default()
            })
            .is_err()
        );
        assert!(
            check_hours(&Hours {
                start: Hours::default().end,
                end: Hours::default().start
            })
            .is_err()
        );
        let d = RepDay {
            time_zone: "Mars/Base".into(),
            ..RepDay::default()
        };
        assert_eq!(check_rep_day(&d), Err(SettingError::TimeZone));
        assert!(check_rep_day(&RepDay::default()).is_ok());
    }
}
