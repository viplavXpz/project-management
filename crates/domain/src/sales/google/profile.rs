//! The rep's details that go into their emails: a job title and a phone number, for the
//! `{{rep_job_title}}` and `{{rep_phone}}` codes. Kept per rep in `app.sales_rep_settings` under
//! "email.profile", so a rep reads and writes only their own row (the policy of that table); the
//! sales lead's wider reach is not used by any screen. Optional: empty is fine, and a template
//! that uses a code without a fallback then refuses to send until it is filled.

use serde::{Deserialize, Serialize};

use crate::sales::phone::parse_phone;
use crate::sales::settings::SettingKey;

/// Longest job title.
pub const JOB_TITLE_MAX: usize = 100;
/// Where a number typed without a `+` is read.
pub const DEFAULT_REGION: &str = "IN";

/// Rep setting "email.profile".
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(default)]
pub struct RepProfile {
    /// "Sales lead".
    pub job_title: Option<String>,
    /// E.164 (`+919876543210`), as parsed when it was saved.
    pub phone: Option<String>,
}

pub struct RepProfileKey;
impl SettingKey for RepProfileKey {
    const KEY: &'static str = "email.profile";
    type Value = RepProfile;
}

/// What is wrong with a profile a rep sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ProfileError {
    #[error("invalid_job_title")]
    JobTitle,
    #[error("invalid_phone")]
    Phone,
}

impl ProfileError {
    /// The code the API answers with.
    pub fn code(self) -> &'static str {
        match self {
            ProfileError::JobTitle => "invalid_job_title",
            ProfileError::Phone => "invalid_phone",
        }
    }
}

/// A job title: one line of up to [`JOB_TITLE_MAX`] characters, no control characters. Empty
/// clears it.
pub fn clean_job_title(raw: Option<&str>) -> Result<Option<String>, ProfileError> {
    let t = raw.map(str::trim).unwrap_or("");
    if t.is_empty() {
        return Ok(None);
    }
    if t.chars().count() > JOB_TITLE_MAX || t.chars().any(char::is_control) {
        return Err(ProfileError::JobTitle);
    }
    Ok(Some(t.split_whitespace().collect::<Vec<_>>().join(" ")))
}

/// A phone number as any valid number in any country (like every other number in the sales area),
/// kept as E.164. Empty clears it.
pub fn clean_phone(raw: Option<&str>) -> Result<Option<String>, ProfileError> {
    let t = raw.map(str::trim).unwrap_or("");
    if t.is_empty() {
        return Ok(None);
    }
    parse_phone(t, Some(DEFAULT_REGION))
        .map(|p| Some(p.e164))
        .map_err(|_| ProfileError::Phone)
}

/// The number as it reads in a letter: "+91 98765 43210". The stored form when it is not one the
/// parser reads.
pub fn shown_phone(e164: &str) -> String {
    phonenumber::parse(None, e164)
        .map(|n| {
            n.format()
                .mode(phonenumber::Mode::International)
                .to_string()
        })
        .unwrap_or_else(|_| e164.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_job_title_is_one_short_line() {
        assert_eq!(clean_job_title(None), Ok(None));
        assert_eq!(clean_job_title(Some("  ")), Ok(None));
        assert_eq!(
            clean_job_title(Some("  Sales   lead ")),
            Ok(Some("Sales lead".to_string()))
        );
        assert_eq!(
            clean_job_title(Some("Sales\nlead")),
            Err(ProfileError::JobTitle)
        );
        assert_eq!(
            clean_job_title(Some(&"x".repeat(JOB_TITLE_MAX + 1))),
            Err(ProfileError::JobTitle)
        );
        assert!(clean_job_title(Some(&"x".repeat(JOB_TITLE_MAX))).is_ok());
    }

    #[test]
    fn a_phone_is_any_valid_number_kept_as_e164() {
        assert_eq!(clean_phone(Some("")), Ok(None));
        assert_eq!(
            clean_phone(Some("98765 43210")),
            Ok(Some("+919876543210".to_string()))
        );
        assert_eq!(
            clean_phone(Some("+44 20 7946 0958")),
            Ok(Some("+442079460958".to_string()))
        );
        assert_eq!(clean_phone(Some("12345")), Err(ProfileError::Phone));
        assert_eq!(clean_phone(Some("call me")), Err(ProfileError::Phone));
    }

    #[test]
    fn a_phone_reads_with_spaces_in_a_letter() {
        assert_eq!(shown_phone("+919876543210"), "+91 98765 43210");
        assert_eq!(shown_phone("nonsense"), "nonsense");
    }

    #[test]
    fn a_stored_profile_with_missing_parts_still_reads() {
        let p: RepProfile = serde_json::from_str(r#"{"phone":"+919876543210"}"#).unwrap();
        assert_eq!(p.job_title, None);
        assert_eq!(p.phone.as_deref(), Some("+919876543210"));
    }
}
