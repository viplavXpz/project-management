//! Typed sales settings. Each lane defines its own keys (and defaults) in its own folder; the
//! keys read by more than one lane are defined here.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize, de::DeserializeOwned};

/// A setting stored as JSON under `KEY` in `app.sales_settings` (studio) or
/// `app.sales_rep_settings` (per rep). A missing or unreadable row reads as `Default`.
pub trait SettingKey {
    const KEY: &'static str;
    type Value: Serialize + DeserializeOwned + Default;
}

/// Rep setting "day.rep": target, working days and time zone. Written by lane B's screens; read
/// by lanes B and H.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(default)]
pub struct RepDay {
    /// Different people to call a day.
    pub target: u32,
    /// ISO weekdays, 1 = Monday .. 7 = Sunday.
    pub working_days: Vec<u8>,
    /// IANA zone.
    pub time_zone: String,
}

impl Default for RepDay {
    fn default() -> Self {
        RepDay {
            target: 50,
            working_days: vec![1, 2, 3, 4, 5],
            time_zone: "Asia/Kolkata".into(),
        }
    }
}

pub struct RepDayKey;
impl SettingKey for RepDayKey {
    const KEY: &'static str = "day.rep";
    type Value = RepDay;
}

/// Studio setting "lead.lost_reasons": reasons for "not going ahead". Edited in lane H's
/// settings; read by lane A's status picker.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(transparent)]
pub struct LostReasons(pub Vec<String>);

impl Default for LostReasons {
    fn default() -> Self {
        LostReasons(
            [
                "Budget",
                "Timing",
                "Went elsewhere",
                "No need",
                "No reply",
                "Other",
            ]
            .into_iter()
            .map(String::from)
            .collect(),
        )
    }
}

/// Studio setting "lead.waiting_for": what a next action can be waiting for (CRM feedback, 14
/// Dec), edited beside the lost reasons. A rep may also type their own words ("Other").
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(transparent)]
pub struct WaitingFor(pub Vec<String>);

impl Default for WaitingFor {
    fn default() -> Self {
        WaitingFor(
            [
                "A reply to my email",
                "Meeting date confirmation",
                "Brief or references",
                "Costing approval or PO",
                "Files or documents",
            ]
            .into_iter()
            .map(String::from)
            .collect(),
        )
    }
}

pub struct WaitingForKey;
impl SettingKey for WaitingForKey {
    const KEY: &'static str = "lead.waiting_for";
    type Value = WaitingFor;
}

pub struct LostReasonsKey;
impl SettingKey for LostReasonsKey {
    const KEY: &'static str = "lead.lost_reasons";
    type Value = LostReasons;
}

/// Studio setting "chat.number_health": the WhatsApp number's quality rating. Written by lane
/// D's daily check; read by lane H's board.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(default)]
pub struct NumberHealth {
    /// "GREEN" | "YELLOW" | "RED".
    pub rating: Option<String>,
    pub checked_at: Option<DateTime<Utc>>,
}

pub struct NumberHealthKey;
impl SettingKey for NumberHealthKey {
    const KEY: &'static str = "chat.number_health";
    type Value = NumberHealth;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_the_designs() {
        let d = RepDay::default();
        assert_eq!(d.target, 50);
        assert_eq!(d.working_days, [1, 2, 3, 4, 5]);
        assert_eq!(d.time_zone, "Asia/Kolkata");
        assert_eq!(LostReasons::default().0.len(), 6);
        // A partial stored value fills the rest from the default.
        let partial: RepDay = serde_json::from_str(r#"{"target":40}"#).unwrap();
        assert_eq!(partial.target, 40);
        assert_eq!(partial.time_zone, "Asia/Kolkata");
    }
}
