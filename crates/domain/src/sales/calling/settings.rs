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
