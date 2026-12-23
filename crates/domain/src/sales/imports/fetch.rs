//! "Find numbers and emails" (Apollo, 15 Dec 2026): the limits, the credit rates and their
//! sentence, and reading the numbers out of Apollo's webhook. Pure functions; the calls, the
//! database and the job are elsewhere.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::sales::settings::SettingKey;

/// The most leads one press takes.
pub const MAX_PER_PRESS: usize = 500;
/// People per Apollo `bulk_match` request (Apollo's own limit).
pub const BATCH: usize = 10;
/// How long a lead waits for its number before it reads "Apollo found no number".
pub const NUMBER_WAIT_HOURS: i64 = 24;
/// A press "running" with no sign of its job for this long has died (the job runs at most
/// 5 minutes a try, 4 tries, backing off 30 s, 2 and 8 minutes): it reads as stopped, and its
/// leads are free for another press.
pub const STALE_AFTER_MINUTES: i64 = 60;

/// Studio setting "imports.apollo_credits": what Apollo charges per email and per phone number
/// (legacy plans differ). Not on a settings screen; the defaults are Apollo's current rates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(default)]
pub struct ApolloCredits {
    pub email: u32,
    pub phone: u32,
}

impl Default for ApolloCredits {
    fn default() -> Self {
        ApolloCredits { email: 1, phone: 8 }
    }
}

pub struct ApolloCreditsKey;
impl SettingKey for ApolloCreditsKey {
    const KEY: &'static str = "imports.apollo_credits";
    type Value = ApolloCredits;
}

fn plural(n: u64, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// The most credits a press can cost: (email credits, phone credits).
pub fn credits(need_email: u64, need_phone: u64, rates: ApolloCredits) -> (u64, u64) {
    (
        need_email * u64::from(rates.email),
        need_phone * u64::from(rates.phone),
    )
}

/// "12 leads have no email, 30 have no number. Up to 12 email credits and 240 phone credits
/// (Apollo charges only for what it finds)."
pub fn cost_sentence(need_email: u64, need_phone: u64, rates: ApolloCredits) -> String {
    let (e, p) = credits(need_email, need_phone, rates);
    let leads = if need_email == 1 {
        "1 lead has no email".to_string()
    } else {
        format!("{need_email} leads have no email")
    };
    let phones = format!(
        "{need_phone} {} no number",
        if need_phone == 1 { "has" } else { "have" }
    );
    format!(
        "{leads}, {phones}. Up to {} and {} (Apollo charges only for what it finds).",
        plural(e, "email credit", "email credits"),
        plural(p, "phone credit", "phone credits")
    )
}

fn text(v: Option<&Value>) -> Option<String> {
    v.and_then(Value::as_str)
        .map(|s| s.trim().trim_start_matches('\'').trim().to_string())
        .filter(|s| !s.is_empty())
}

/// A number in Apollo's webhook, as written. `corporate`: Apollo calls it the company's
/// (`work_hq`, `corporate`), stored as not usable even when it is a mobile (the owner, 23 Dec).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundNumber {
    pub raw: String,
    pub corporate: bool,
}

impl FoundNumber {
    pub fn own(raw: &str) -> FoundNumber {
        FoundNumber {
            raw: raw.into(),
            corporate: false,
        }
    }
}

/// The numbers of each person of Apollo's webhook body, by Apollo's person id. Reads `people`
/// (or `matches`); each person's `phone_numbers[]` (`sanitized_number`, `raw_number`, `number`,
/// and its `type` or `type_cd`), then `sanitized_phone` and `mobile_phone`. A person without an
/// id is left out; repeats are kept once, in Apollo's order (a number Apollo calls the company's
/// anywhere stays the company's).
pub fn webhook_numbers(body: &Value) -> Vec<(String, Vec<FoundNumber>)> {
    let people = body
        .get("people")
        .or_else(|| body.get("matches"))
        .or_else(|| body.get("person").map(|_| body))
        .and_then(|v| match v {
            Value::Array(a) => Some(a.clone()),
            Value::Object(o) => o.get("person").map(|p| vec![p.clone()]),
            _ => None,
        })
        .unwrap_or_default();
    people
        .iter()
        .filter_map(|p| {
            let id = text(p.get("id"))?;
            let mut numbers: Vec<FoundNumber> = Vec::new();
            let mut push = |n: Option<String>, corporate: bool| {
                let Some(raw) = n else { return };
                match numbers.iter_mut().find(|x| x.raw == raw) {
                    Some(seen) => seen.corporate |= corporate,
                    None => numbers.push(FoundNumber { raw, corporate }),
                }
            };
            for ph in p
                .get("phone_numbers")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                let kind = text(ph.get("type"))
                    .or_else(|| text(ph.get("type_cd")))
                    .unwrap_or_default()
                    .to_ascii_lowercase();
                push(
                    text(ph.get("sanitized_number"))
                        .or_else(|| text(ph.get("raw_number")))
                        .or_else(|| text(ph.get("number"))),
                    kind.contains("hq") || kind.contains("corporate"),
                );
            }
            push(text(p.get("sanitized_phone")), false);
            push(text(p.get("mobile_phone")), false);
            Some((id, numbers))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn the_cost_sentence_is_the_specs() {
        let r = ApolloCredits::default();
        assert_eq!((r.email, r.phone), (1, 8));
        assert_eq!(
            cost_sentence(12, 30, r),
            "12 leads have no email, 30 have no number. Up to 12 email credits and 240 phone \
             credits (Apollo charges only for what it finds)."
        );
        assert_eq!(
            cost_sentence(1, 1, ApolloCredits { email: 1, phone: 1 }),
            "1 lead has no email, 1 has no number. Up to 1 email credit and 1 phone credit \
             (Apollo charges only for what it finds)."
        );
        assert_eq!(credits(3, 2, ApolloCredits { email: 2, phone: 5 }), (6, 10));
    }

    #[test]
    fn webhook_numbers_reads_people_and_matches() {
        let body = json!({
            "status": "success",
            "people": [
                {"id": "p1", "phone_numbers": [
                    {"raw_number": "+91 98765 00001", "sanitized_number": "+919876500001", "type_cd": "mobile"},
                    {"raw_number": "020 4000 1234"},
                    {"sanitized_number": "+919876500001"}
                ]},
                {"id": "p2", "phone_numbers": []},
                {"phone_numbers": [{"sanitized_number": "+15550000000"}]},
                {"id": "p3", "sanitized_phone": "+447911123456"}
            ]
        });
        assert_eq!(
            webhook_numbers(&body),
            vec![
                (
                    "p1".to_string(),
                    vec![
                        FoundNumber::own("+919876500001"),
                        FoundNumber::own("020 4000 1234")
                    ]
                ),
                ("p2".to_string(), vec![]),
                ("p3".to_string(), vec![FoundNumber::own("+447911123456")]),
            ]
        );
        let matches =
            json!({"matches": [{"id": "m1", "phone_numbers": [{"number": "+12025550123"}]}]});
        assert_eq!(
            webhook_numbers(&matches),
            vec![("m1".to_string(), vec![FoundNumber::own("+12025550123")])]
        );
        // The company's number, by either key, even when it is also the sanitized phone.
        let corp = json!({"people": [{"id": "c1",
            "phone_numbers": [
                {"sanitized_number": "+919876500002", "type": "work_hq"},
                {"sanitized_number": "+919876500003", "type_cd": "Corporate"}
            ],
            "sanitized_phone": "+919876500002"}]});
        assert_eq!(
            webhook_numbers(&corp),
            vec![(
                "c1".to_string(),
                vec![
                    FoundNumber {
                        raw: "+919876500002".into(),
                        corporate: true
                    },
                    FoundNumber {
                        raw: "+919876500003".into(),
                        corporate: true
                    }
                ]
            )]
        );
        assert!(webhook_numbers(&json!("nonsense")).is_empty());
    }
}
