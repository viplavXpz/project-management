//! Lane H's setting: the board's thresholds ("lead.board"). The reasons for "not going ahead"
//! are the shared `LostReasonsKey` of `domain::sales::settings`.

use serde::{Deserialize, Serialize};

use crate::sales::settings::SettingKey;

/// When the board flags a rep or raises an alert (design §9.4).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(default)]
pub struct BoardRules {
    /// A rep's pick-up rate under this share of the team's is flagged.
    pub pickup_ratio: f32,
    /// Working days the pick-up rate is read over.
    pub pickup_days: u8,
    /// The fewest dials in those days for the flag to apply.
    pub pickup_min_dials: u32,
    /// More late follow-ups than this flags a rep.
    pub late_follow_ups: u32,
    /// Fresh leads for fewer working days of team targets than this raise an alert.
    pub fresh_days: u8,
    /// A rep who has called fewer people than this percent of what they should have called by
    /// now is flagged "Behind on calls" (UX review 7.1).
    pub calls_behind_percent: u8,
}

impl Default for BoardRules {
    fn default() -> Self {
        BoardRules {
            pickup_ratio: 0.5,
            pickup_days: 3,
            pickup_min_dials: 60,
            late_follow_ups: 5,
            fresh_days: 5,
            calls_behind_percent: 70,
        }
    }
}

impl BoardRules {
    /// The first thing wrong with the rules, in plain words (`None` when they are fine).
    pub fn problem(&self) -> Option<&'static str> {
        if !(self.pickup_ratio > 0.0 && self.pickup_ratio <= 1.0) {
            Some("invalid_pickup_ratio")
        } else if !(1..=14).contains(&self.pickup_days) {
            Some("invalid_pickup_days")
        } else if self.pickup_min_dials > 10_000 || self.late_follow_ups > 10_000 {
            Some("invalid_count")
        } else if !(1..=60).contains(&self.fresh_days) {
            Some("invalid_fresh_days")
        } else if !(1..=100).contains(&self.calls_behind_percent) {
            Some("invalid_calls_behind")
        } else {
            None
        }
    }
}

pub struct BoardKey;
impl SettingKey for BoardKey {
    const KEY: &'static str = "lead.board";
    type Value = BoardRules;
}

/// The longest a reason for "not going ahead" may be, and how many there may be.
pub const REASON_MAX_CHARS: usize = 60;
pub const REASONS_MAX: usize = 20;

/// Trim, drop blanks and repeats (any letter case), keep the order; an error code when a reason
/// is too long or has control characters, or when none is left.
pub fn clean_reasons(raw: &[String]) -> Result<Vec<String>, &'static str> {
    let mut out: Vec<String> = Vec::new();
    for r in raw {
        let t = r.trim();
        if t.is_empty() {
            continue;
        }
        if t.chars().count() > REASON_MAX_CHARS || crate::text::has_hidden_or_control(t) {
            return Err("invalid_reason");
        }
        if !out.iter().any(|o| o.to_lowercase() == t.to_lowercase()) {
            out.push(t.to_string());
        }
    }
    if out.is_empty() || out.len() > REASONS_MAX {
        return Err("invalid_reasons");
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_the_designs() {
        let d = BoardRules::default();
        assert_eq!(
            (
                d.pickup_days,
                d.pickup_min_dials,
                d.late_follow_ups,
                d.fresh_days
            ),
            (3, 60, 5, 5)
        );
        assert!((d.pickup_ratio - 0.5).abs() < f32::EPSILON);
        assert_eq!(d.problem(), None);
        let partial: BoardRules = serde_json::from_str(r#"{"late_follow_ups":9}"#).unwrap();
        assert_eq!(partial.late_follow_ups, 9);
        assert_eq!(partial.pickup_min_dials, 60);
    }

    #[test]
    fn nonsense_rules_are_named() {
        let rules = |f: fn(&mut BoardRules)| {
            let mut r = BoardRules::default();
            f(&mut r);
            r
        };
        assert_eq!(
            rules(|r| r.pickup_ratio = 0.0).problem(),
            Some("invalid_pickup_ratio")
        );
        assert_eq!(
            rules(|r| r.pickup_days = 0).problem(),
            Some("invalid_pickup_days")
        );
        assert_eq!(
            rules(|r| r.fresh_days = 0).problem(),
            Some("invalid_fresh_days")
        );
    }

    #[test]
    fn reasons_are_trimmed_and_deduplicated() {
        let got = clean_reasons(&[
            " Budget ".into(),
            "budget".into(),
            "".into(),
            "Timing".into(),
        ]);
        assert_eq!(got, Ok(vec!["Budget".to_string(), "Timing".to_string()]));
        assert_eq!(clean_reasons(&["  ".into()]), Err("invalid_reasons"));
        assert_eq!(clean_reasons(&["x".repeat(61)]), Err("invalid_reason"));
    }
}
