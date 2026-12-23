//! May this rep call this number now (design §8.1, §8.2, §8.7)?

use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// The person being called (the fields the checks need).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallPerson {
    pub id: Uuid,
    pub do_not_contact: bool,
}

/// The number being called.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallPhone {
    pub e164: String,
    pub valid: bool,
}

/// A rep's calling state.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RepCalling {
    pub user: Uuid,
    /// Calling is set up and switched on for the rep.
    pub enabled: bool,
    /// The rep's phone (one browser tab) is registered and ready.
    pub ready: bool,
    /// The rep's user at the provider (the email Exotel knows them by).
    pub provider_user: Option<String>,
    /// The browser device's SIP id at the provider (`sip:…`), for incoming calls.
    pub sip_id: Option<String>,
    /// The rep's own mobile (E.164), the last step of an incoming call.
    pub mobile: Option<String>,
    /// A call of theirs has no result yet.
    pub call_in_progress: bool,
    /// The person of a finished call still waiting for its wrap-up.
    pub wrap_up_pending_for: Option<Uuid>,
}

/// Why a call cannot start (the API answers `409 { code, message }`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WhyNot {
    DoNotContact,
    InvalidNumber,
    CountryNotEnabled,
    CallingOff,
    CallInProgress,
    WrapUpPending,
}

impl WhyNot {
    pub fn code(self) -> &'static str {
        match self {
            WhyNot::DoNotContact => "do_not_contact",
            WhyNot::InvalidNumber => "invalid_number",
            WhyNot::CountryNotEnabled => "country_not_enabled",
            WhyNot::CallingOff => "calling_off",
            WhyNot::CallInProgress => "call_in_progress",
            WhyNot::WrapUpPending => "wrap_up_pending",
        }
    }

    /// Plain words for the rep.
    pub fn message(self) -> &'static str {
        match self {
            WhyNot::DoNotContact => "This person asked not to be contacted.",
            WhyNot::InvalidNumber => {
                "This number can't be called: it is not a valid mobile number."
            }
            WhyNot::CountryNotEnabled => {
                "Calls to this country are not switched on. Call from your phone instead."
            }
            WhyNot::CallingOff => "Your phone is not ready.",
            WhyNot::CallInProgress => "You are already on a call.",
            WhyNot::WrapUpPending => "Wrap up your last call first.",
        }
    }
}

/// The checks, in the order the rep needs to hear them. A pending wrap-up does not stop "Call
/// again" to the same person.
pub fn may_call(
    person: &CallPerson,
    phone: &CallPhone,
    countries: &[String],
    rep: &RepCalling,
) -> Result<(), WhyNot> {
    if person.do_not_contact {
        return Err(WhyNot::DoNotContact);
    }
    if !phone.valid || !phone.e164.starts_with('+') || phone.e164.len() < 8 {
        return Err(WhyNot::InvalidNumber);
    }
    if !country_enabled(&phone.e164, countries) {
        return Err(WhyNot::CountryNotEnabled);
    }
    if !rep.enabled || !rep.ready || rep.provider_user.is_none() {
        return Err(WhyNot::CallingOff);
    }
    if rep
        .wrap_up_pending_for
        .is_some_and(|pending| pending != person.id)
    {
        return Err(WhyNot::WrapUpPending);
    }
    if rep.call_in_progress {
        return Err(WhyNot::CallInProgress);
    }
    Ok(())
}

/// The number's country code is one of `countries` (each `+<digits>`, the `+` optional).
pub fn country_enabled(e164: &str, countries: &[String]) -> bool {
    let Ok(phone) = crate::sales::phone::parse_phone(e164, None) else {
        return false;
    };
    let Ok(n) = phonenumber::parse(None, &phone.e164) else {
        return false;
    };
    let code = n.code().value().to_string();
    countries
        .iter()
        .any(|c| c.trim().trim_start_matches('+') == code)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn person() -> CallPerson {
        CallPerson {
            id: Uuid::from_u128(1),
            do_not_contact: false,
        }
    }

    fn phone(e164: &str) -> CallPhone {
        CallPhone {
            e164: e164.into(),
            valid: true,
        }
    }

    fn ready() -> RepCalling {
        RepCalling {
            user: Uuid::from_u128(9),
            enabled: true,
            ready: true,
            provider_user: Some("ravi@xperie.nz".into()),
            ..Default::default()
        }
    }

    fn india() -> Vec<String> {
        vec!["+91".into()]
    }

    #[test]
    fn a_ready_rep_may_call_an_indian_number() {
        assert_eq!(
            may_call(&person(), &phone("+919876501234"), &india(), &ready()),
            Ok(())
        );
    }

    #[test]
    fn do_not_contact() {
        let p = CallPerson {
            do_not_contact: true,
            ..person()
        };
        assert_eq!(
            may_call(&p, &phone("+919876501234"), &india(), &ready()),
            Err(WhyNot::DoNotContact)
        );
    }

    #[test]
    fn invalid_number() {
        let ph = CallPhone {
            valid: false,
            ..phone("+919876501234")
        };
        assert_eq!(
            may_call(&person(), &ph, &india(), &ready()),
            Err(WhyNot::InvalidNumber)
        );
        assert_eq!(
            may_call(&person(), &phone(""), &india(), &ready()),
            Err(WhyNot::InvalidNumber)
        );
    }

    #[test]
    fn a_uae_number_is_refused_under_the_default_setting() {
        assert_eq!(
            may_call(&person(), &phone("+971501234567"), &india(), &ready()),
            Err(WhyNot::CountryNotEnabled)
        );
        let both = vec!["+91".to_string(), "+971".to_string()];
        assert_eq!(
            may_call(&person(), &phone("+971501234567"), &both, &ready()),
            Ok(())
        );
        // "+9" is not "+91": a code matches whole, never as a prefix of another code.
        assert!(!country_enabled("+919876501234", &["+9".to_string()]));
        assert!(country_enabled("+919876501234", &["91".to_string()]));
    }

    #[test]
    fn calling_off_when_not_set_up_or_not_ready() {
        for rep in [
            RepCalling {
                enabled: false,
                ..ready()
            },
            RepCalling {
                ready: false,
                ..ready()
            },
            RepCalling {
                provider_user: None,
                ..ready()
            },
        ] {
            assert_eq!(
                may_call(&person(), &phone("+919876501234"), &india(), &rep),
                Err(WhyNot::CallingOff)
            );
        }
    }

    #[test]
    fn call_in_progress() {
        let rep = RepCalling {
            call_in_progress: true,
            ..ready()
        };
        assert_eq!(
            may_call(&person(), &phone("+919876501234"), &india(), &rep),
            Err(WhyNot::CallInProgress)
        );
    }

    #[test]
    fn wrap_up_pending_except_call_again_to_the_same_person() {
        let other = RepCalling {
            wrap_up_pending_for: Some(Uuid::from_u128(2)),
            ..ready()
        };
        assert_eq!(
            may_call(&person(), &phone("+919876501234"), &india(), &other),
            Err(WhyNot::WrapUpPending)
        );
        let same = RepCalling {
            wrap_up_pending_for: Some(person().id),
            ..ready()
        };
        assert_eq!(
            may_call(&person(), &phone("+919876501234"), &india(), &same),
            Ok(())
        );
    }

    #[test]
    fn codes_are_snake_case_and_messages_plain() {
        assert_eq!(WhyNot::CountryNotEnabled.code(), "country_not_enabled");
        assert_eq!(
            serde_json::to_value(WhyNot::WrapUpPending).unwrap(),
            "wrap_up_pending"
        );
        for w in [
            WhyNot::DoNotContact,
            WhyNot::InvalidNumber,
            WhyNot::CountryNotEnabled,
            WhyNot::CallingOff,
            WhyNot::CallInProgress,
            WhyNot::WrapUpPending,
        ] {
            assert!(w.message().ends_with('.'));
        }
    }
}
