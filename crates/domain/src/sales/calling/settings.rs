//! The calling settings (studio, `app.sales_settings`), edited on the calling setup screen.

use serde::{Deserialize, Serialize};

use crate::sales::settings::SettingKey;

/// "calling.countries": country codes browser calling is on for (design §8.7). India only at
/// launch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(transparent)]
pub struct CallingCountries(pub Vec<String>);

impl Default for CallingCountries {
    fn default() -> Self {
        CallingCountries(vec!["+91".into()])
    }
}

pub struct CallingCountriesKey;
impl SettingKey for CallingCountriesKey {
    const KEY: &'static str = "calling.countries";
    type Value = CallingCountries;
}

/// "calling.abroad": calls to numbers outside India go through the browser (22 Dec 2026). Off
/// until Exotel international calling or a foreign number is set up: a non-Indian number then
/// gets "Call with your phone" (dial it on your own phone, then log the outcome), whatever the
/// countries list says. On: the countries list decides, as before.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(transparent)]
pub struct CallingAbroad(pub bool);

pub struct CallingAbroadKey;
impl SettingKey for CallingAbroadKey {
    const KEY: &'static str = "calling.abroad";
    type Value = CallingAbroad;
}

/// The country codes browser calling is on for: the list, less every country but India while
/// calling abroad is off.
pub fn effective_countries(countries: &[String], abroad: bool) -> Vec<String> {
    countries
        .iter()
        .filter(|c| abroad || c.trim().trim_start_matches('+') == "91")
        .cloned()
        .collect()
}

/// "calling.retention_months": recordings are deleted after this many months (design §8.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(transparent)]
pub struct RetentionMonths(pub u32);

impl Default for RetentionMonths {
    fn default() -> Self {
        RetentionMonths(12)
    }
}

pub struct RetentionMonthsKey;
impl SettingKey for RetentionMonthsKey {
    const KEY: &'static str = "calling.retention_months";
    type Value = RetentionMonths;
}

/// "calling.ring": the incoming ring order's three numbers (design §8.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(default)]
pub struct RingSettings {
    /// How long the owner's browser rings.
    pub owner_seconds: u32,
    /// How long each other ready rep's browser rings.
    pub other_seconds: u32,
    /// How many other ready reps ring, one at a time.
    pub others: u32,
}

impl Default for RingSettings {
    fn default() -> Self {
        RingSettings {
            owner_seconds: 20,
            other_seconds: 15,
            others: 3,
        }
    }
}

pub struct RingSettingsKey;
impl SettingKey for RingSettingsKey {
    const KEY: &'static str = "calling.ring";
    type Value = RingSettings;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn abroad_off_keeps_only_india() {
        let list = vec!["+91".to_string(), "+44".to_string(), "971".to_string()];
        assert_eq!(effective_countries(&list, false), ["+91"]);
        assert_eq!(effective_countries(&list, true), list);
        assert!(!CallingAbroad::default().0);
    }
}
