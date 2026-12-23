//! Apollo contacts as the list already holds them. Only what is there is read: nothing here
//! reveals or enriches (that spends Apollo credits and is done in Apollo).

use serde::{Deserialize, Serialize};

use super::rows::{CompanyFacts, MappedRow, clean_email, country_from_location};
use crate::sales::phone::{is_usable, parse_phone};

/// A contact of a saved Apollo list. Every field is optional: Apollo's answers vary.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ApolloContact {
    /// The contact's own id in the account (a list imported again finds its people by it).
    pub id: Option<String>,
    pub contact_id: Option<String>,
    /// The Apollo person behind the contact: what `bulk_match` and its webhook know them by.
    pub person_id: Option<String>,
    pub first_name: Option<String>,
    pub last_name: Option<String>,
    pub last_name_obfuscated: Option<String>,
    pub name: Option<String>,
    pub title: Option<String>,
    pub email: Option<String>,
    pub linkedin_url: Option<String>,
    pub city: Option<String>,
    pub state: Option<String>,
    pub country: Option<String>,
    pub mobile_phone: Option<String>,
    pub sanitized_phone: Option<String>,
    pub do_not_contact: Option<bool>,
    pub do_not_call: Option<bool>,
    pub phone_numbers: Vec<ApolloPhone>,
    pub organization: Option<ApolloOrganization>,
    /// The company as saved in the Apollo account (a contact search answers it beside, or
    /// instead of, `organization`).
    pub account: Option<ApolloOrganization>,
    pub organization_name: Option<String>,
    pub website_url: Option<String>,
    /// The person's own one-line summary.
    pub headline: Option<String>,
    /// An IANA zone ("Asia/Kolkata").
    pub time_zone: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ApolloPhone {
    #[serde(rename = "type")]
    pub kind: Option<String>,
    pub sanitized_number: Option<String>,
    pub raw_number: Option<String>,
    pub number: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ApolloOrganization {
    pub name: Option<String>,
    pub website_url: Option<String>,
    pub primary_domain: Option<String>,
    pub domain: Option<String>,
    pub phone: Option<String>,
    pub sanitized_phone: Option<String>,
    pub industry: Option<String>,
    pub linkedin_url: Option<String>,
    /// `{ "number": "...", "sanitized_number": "..." }`, or a plain string: read loosely.
    pub primary_phone: Option<serde_json::Value>,
    /// A number, or a number as text: read loosely.
    pub founded_year: Option<serde_json::Value>,
    pub city: Option<String>,
    pub state: Option<String>,
    pub country: Option<String>,
    pub raw_address: Option<String>,
    /// Strings or numbers: read loosely.
    pub naics_codes: Option<Vec<serde_json::Value>>,
    pub sic_codes: Option<Vec<serde_json::Value>>,
}

impl ApolloPhone {
    fn text(&self) -> Option<String> {
        [&self.sanitized_number, &self.raw_number, &self.number]
            .into_iter()
            .flatten()
            .map(|s| s.trim().trim_start_matches('\'').trim().to_string())
            .find(|s| !s.is_empty())
    }

    fn kind_has(&self, word: &str) -> bool {
        self.kind
            .as_deref()
            .is_some_and(|k| k.to_lowercase().contains(word))
    }
}

fn clean(v: &Option<String>) -> Option<String> {
    v.as_deref()
        .map(|s| s.trim().trim_start_matches('\'').trim().to_string())
        .filter(|s| !s.is_empty())
}

/// Turn one contact into a row. The person's number is the first that reads as a number among:
/// a mobile, the typed work or direct lines, Apollo's sanitized phone; the company's switchboard
/// goes in the corporate number (and is the main number when nothing else is there).
pub fn from_contact(c: &ApolloContact) -> MappedRow {
    let org = c.organization.clone().unwrap_or_default();
    let location = [&c.city, &c.state, &c.country]
        .into_iter()
        .filter_map(clean)
        .collect::<Vec<_>>()
        .join(", ");
    let location = (!location.is_empty()).then_some(location);
    let default_country = c
        .country
        .as_deref()
        .and_then(country_from_location)
        .or_else(|| location.as_deref().and_then(country_from_location))
        .unwrap_or("IN");

    let typed = |word: &str| -> Option<String> {
        c.phone_numbers
            .iter()
            .filter(|p| p.kind_has(word) && !p.kind_has("hq"))
            .find_map(ApolloPhone::text)
    };
    // The company's numbers: Apollo's work_hq or corporate lines, and the organisation's phone as
    // written and as sanitized. Compared as numbers (E.164), never as text: "(212) 555-0100" and
    // "+12125550100" are one number.
    let corporate_texts: Vec<String> = c
        .phone_numbers
        .iter()
        .filter(|p| p.kind_has("corporate") || p.kind_has("hq"))
        .filter_map(ApolloPhone::text)
        .chain(clean(&org.phone))
        .chain(clean(&org.sanitized_phone))
        .collect();
    let corporate_text = corporate_texts.first().cloned();
    let corporate: Vec<_> = corporate_texts
        .iter()
        .filter_map(|t| parse_phone(t, Some(default_country)).ok())
        .collect();
    let is_corporate = |e164: &str| corporate.iter().any(|p| p.e164 == e164);
    let personal: Vec<String> = [
        typed("mobile"),
        clean(&c.mobile_phone),
        typed("work"),
        typed("direct"),
        clean(&c.sanitized_phone),
    ]
    .into_iter()
    .flatten()
    .collect();

    let mut row = MappedRow {
        name: full_name(c),
        job_title: clean(&c.title),
        company_name: clean(&org.name).or_else(|| clean(&c.organization_name)),
        website: clean(&org.website_url)
            .or_else(|| clean(&org.primary_domain))
            .or_else(|| clean(&org.domain))
            .or_else(|| clean(&c.website_url)),
        linkedin_url: clean(&c.linkedin_url),
        location,
        data_source: Some("Apollo".into()),
        apollo_id: clean(&c.id).or_else(|| clean(&c.contact_id)),
        apollo_person_id: clean(&c.person_id),
        do_not_contact: c.do_not_contact == Some(true) || c.do_not_call == Some(true),
        headline: clean(&c.headline),
        time_zone: clean(&c.time_zone).filter(|z| z.parse::<chrono_tz::Tz>().is_ok()),
        company_facts: company_facts(c, default_country),
        ..MappedRow::default()
    };
    if let Some(raw) = clean(&c.email) {
        match clean_email(&raw) {
            Some(e) => row.email = Some(e),
            None => {
                row.raw_email = Some(raw.clone());
                row.issues.push("Invalid email".into());
            }
        }
    }
    // The first mobile among them, else the first that reads as a number (a landline: kept so
    // the lead is known by it, never called; the owner, 23 Dec). One that is the company's
    // number is the company's, even a mobile, and stays out.
    let read: Vec<_> = personal
        .iter()
        .filter_map(|t| parse_phone(t, Some(default_country)).ok())
        .filter(|p| !is_corporate(&p.e164))
        .collect();
    if let Some(p) = read
        .iter()
        .find(|p| is_usable(&p.e164))
        .or_else(|| read.first())
    {
        row.phone_country = p.country_str().map(str::to_string);
        row.phone = Some(p.e164.clone());
    }
    if let Some(p) = corporate.first() {
        if row.phone.is_none() {
            row.phone_country = p.country_str().map(str::to_string);
        }
        row.corporate_phone = Some(p.e164.clone());
    }
    if row.phone.is_none() && row.corporate_phone.is_none() {
        // Written but not readable: kept as written, never dropped.
        row.raw_phone = personal.first().cloned().or(corporate_text);
        if row.raw_phone.is_some() {
            row.issues.push("Not a phone number".into());
        }
    }
    row
}

/// A loose JSON value as text: a string as it is, a number in digits.
fn value_text(v: &serde_json::Value) -> Option<String> {
    match v {
        serde_json::Value::String(s) => Some(s.trim().to_string()).filter(|s| !s.is_empty()),
        serde_json::Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

/// The company's facts from the contact's `organization`, each missing one from its `account`.
/// Free data only (no enrichment): city, country, LinkedIn, switchboard, founded year, and the
/// first NAICS and SIC codes. `None` when Apollo said nothing about the company.
fn company_facts(c: &ApolloContact, default_country: &str) -> Option<CompanyFacts> {
    let empty = ApolloOrganization::default();
    let org = c.organization.as_ref().unwrap_or(&empty);
    let acc = c.account.as_ref().unwrap_or(&empty);
    let pick =
        |f: fn(&ApolloOrganization) -> &Option<String>| clean(f(org)).or_else(|| clean(f(acc)));
    let (city, state, country) = (pick(|o| &o.city), pick(|o| &o.state), pick(|o| &o.country));
    let location = [city, state, country.clone()]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(", ");
    let location = (!location.is_empty()).then_some(location);
    let country_code = country
        .as_deref()
        .and_then(country_from_location)
        .map(str::to_string);
    let phone_text = |o: &ApolloOrganization| -> Option<String> {
        let primary = o.primary_phone.as_ref().and_then(|v| match v {
            serde_json::Value::Object(m) => ["sanitized_number", "number"]
                .into_iter()
                .find_map(|k| m.get(k).and_then(value_text)),
            other => value_text(other),
        });
        primary
            .or_else(|| clean(&o.sanitized_phone))
            .or_else(|| clean(&o.phone))
    };
    // Each fact is read whole from the organization, then the account: junk on the
    // organization ("n/a") must not hide a good value on the account.
    let region = Some(country_code.as_deref().unwrap_or(default_country));
    let phone = [org, acc]
        .into_iter()
        .find_map(|o| phone_text(o).and_then(|t| parse_phone(&t, region).ok()))
        .map(|p| p.e164);
    let founded_year = [org, acc].into_iter().find_map(|o| {
        o.founded_year
            .as_ref()
            .and_then(value_text)
            .and_then(|t| t.parse::<i16>().ok())
            .filter(|y| (1600..=2100).contains(y))
    });
    let first_code = |f: fn(&ApolloOrganization) -> &Option<Vec<serde_json::Value>>| {
        [org, acc].into_iter().find_map(|o| {
            f(o).as_ref()
                .and_then(|codes| codes.iter().find_map(value_text))
                .filter(|t| t.chars().all(|ch| ch.is_ascii_digit()))
        })
    };
    let facts = CompanyFacts {
        location,
        country: country_code,
        linkedin_url: pick(|o| &o.linkedin_url),
        phone,
        founded_year,
        naics_code: first_code(|o| &o.naics_codes),
        sic_code: first_code(|o| &o.sic_codes),
    };
    (!facts.is_empty()).then_some(facts)
}

fn full_name(c: &ApolloContact) -> Option<String> {
    let last = clean(&c.last_name)
        .or_else(|| clean(&c.last_name_obfuscated))
        .map(|l| l.replace('•', ""))
        .filter(|l| !l.trim().is_empty());
    let joined = [clean(&c.first_name), last]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" ");
    if joined.is_empty() {
        clean(&c.name)
    } else {
        Some(joined)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn contact(json: serde_json::Value) -> ApolloContact {
        serde_json::from_value(json).unwrap()
    }

    #[test]
    fn a_mobile_is_preferred_over_other_numbers() {
        let c = contact(serde_json::json!({
            "id": "ap1", "first_name": "Anita", "last_name": "Rao", "title": "Head of Sales",
            "email": "Anita@Brightleaf.example", "country": "India", "city": "Pune",
            "phone_numbers": [
                {"type": "work_direct", "sanitized_number": "+912025531234"},
                {"type": "mobile", "sanitized_number": "+919876501234"}
            ],
            "organization": {"name": "Brightleaf Appliances Pvt Ltd", "website_url": "https://brightleaf.example", "phone": "+912040001234"}
        }));
        let row = from_contact(&c);
        assert_eq!(row.phone.as_deref(), Some("+919876501234"));
        assert_eq!(row.corporate_phone.as_deref(), Some("+912040001234"));
        assert_eq!(row.name.as_deref(), Some("Anita Rao"));
        assert_eq!(row.email.as_deref(), Some("anita@brightleaf.example"));
        assert_eq!(row.apollo_id.as_deref(), Some("ap1"));
        assert_eq!(row.apollo_person_id, None, "no person id given");
        assert_eq!(row.data_source.as_deref(), Some("Apollo"));
        assert_eq!(row.location.as_deref(), Some("Pune, India"));
        assert_eq!(
            row.company_name.as_deref(),
            Some("Brightleaf Appliances Pvt Ltd")
        );
    }

    /// The contact search answers the contact's own id and, beside it, the person's: both are
    /// kept, the person's for "Find numbers and emails" (review I-4).
    #[test]
    fn the_person_id_is_kept_beside_the_contact_id() {
        let row = from_contact(&contact(serde_json::json!({
            "id": "66f0c0ffee", "person_id": " 5f1e2d3c ", "first_name": "Anita"
        })));
        assert_eq!(row.apollo_id.as_deref(), Some("66f0c0ffee"));
        assert_eq!(row.apollo_person_id.as_deref(), Some("5f1e2d3c"));
    }

    #[test]
    fn a_contact_with_no_number_has_none_to_keep() {
        let row = from_contact(&contact(
            serde_json::json!({"id": "ap2", "first_name": "Ravi"}),
        ));
        assert_eq!(row.main_phone(), None);
        assert_eq!(row.raw_phone, None);
        assert!(row.issues.is_empty());
    }

    #[test]
    fn a_contact_with_only_a_company_number_has_no_number_to_call() {
        let row = from_contact(&contact(serde_json::json!({
            "id": "ap3", "first_name": "Ravi", "country": "India",
            "organization": {"name": "Acme", "phone": "+91 20 4000 1234"}
        })));
        assert_eq!(row.phone, None);
        assert_eq!(row.corporate_phone.as_deref(), Some("+912040001234"));
        assert_eq!(row.main_phone(), None);
    }

    /// A work_hq or corporate number is the company's, even a mobile; a direct landline is the
    /// person's but not one to call; a later mobile wins over it (the owner, 23 Dec).
    #[test]
    fn company_numbers_and_landlines_are_no_number_to_call() {
        let row = from_contact(&contact(serde_json::json!({
            "id": "ap6", "first_name": "Ravi", "country": "India",
            "phone_numbers": [
                {"type": "work_hq", "sanitized_number": "+919876501234"},
                {"type": "work_direct", "sanitized_number": "+918041234567"}
            ]
        })));
        assert_eq!(row.corporate_phone.as_deref(), Some("+919876501234"));
        assert_eq!(row.phone.as_deref(), Some("+918041234567"));
        assert_eq!(row.main_phone(), None);
        let row = from_contact(&contact(serde_json::json!({
            "id": "ap7", "first_name": "Ravi", "country": "India",
            "phone_numbers": [
                {"type": "work_direct", "sanitized_number": "+918041234567"},
                {"type": "other", "sanitized_number": "+919876501234"}
            ],
            "sanitized_phone": "+919876501234"
        })));
        assert_eq!(row.main_phone(), Some("+919876501234"));
    }

    #[test]
    fn a_sanitized_phone_that_is_the_switchboard_is_not_the_persons() {
        let row = from_contact(&contact(serde_json::json!({
            "id": "ap4", "first_name": "Ravi", "sanitized_phone": "+912040001234",
            "phone_numbers": [{"type": "work_hq", "sanitized_number": "+912040001234"}]
        })));
        assert_eq!(row.phone, None);
        assert_eq!(row.corporate_phone.as_deref(), Some("+912040001234"));
    }

    /// The organisation's phone written one way and the contact's sanitized phone the other are
    /// one number: the company's, even an Indian mobile (review, 23 Dec).
    #[test]
    fn the_companys_number_written_another_way_is_still_the_companys() {
        for (country, written, sanitized) in [
            ("United States", "(212) 555-0100", "+12125550100"),
            ("India", "+91 98765 00401", "+919876500401"),
        ] {
            for org in [
                serde_json::json!({"name": "Acme", "phone": written}),
                serde_json::json!({"name": "Acme", "sanitized_phone": sanitized}),
                serde_json::json!({"name": "Acme", "phone": written, "sanitized_phone": sanitized}),
            ] {
                let row = from_contact(&contact(serde_json::json!({
                    "id": "ap8", "first_name": "Ravi", "country": country,
                    "sanitized_phone": sanitized,
                    "phone_numbers": [{"type": "other", "sanitized_number": sanitized}],
                    "organization": org
                })));
                assert_eq!(row.phone, None, "{country} {org}");
                assert_eq!(row.corporate_phone.as_deref(), Some(sanitized), "{org}");
                assert_eq!(row.main_phone(), None);
            }
            // The contact's own mobile beside it is theirs.
            let row = from_contact(&contact(serde_json::json!({
                "id": "ap9", "first_name": "Ravi", "country": country,
                "sanitized_phone": sanitized,
                "mobile_phone": "+91 98765 00499",
                "organization": {"name": "Acme", "phone": written}
            })));
            assert_eq!(row.main_phone(), Some("+919876500499"));
            assert_eq!(row.corporate_phone.as_deref(), Some(sanitized));
        }
    }

    #[test]
    fn an_unreadable_number_is_kept_as_written() {
        let row = from_contact(&contact(serde_json::json!({
            "id": "ap5", "first_name": "Ravi", "mobile_phone": "12345"
        })));
        assert_eq!(row.phone, None);
        assert_eq!(row.raw_phone.as_deref(), Some("12345"));
    }

    #[test]
    fn the_companys_free_facts_are_read_from_the_organization_then_the_account() {
        let row = from_contact(&contact(serde_json::json!({
            "id": "ap7", "first_name": "Priya", "country": "India", "city": "Mumbai",
            "headline": "Brand Manager at Brightleaf", "time_zone": "Asia/Kolkata",
            "organization": {
                "name": "Brightleaf Appliances", "website_url": "http://brightleaf.example",
                "linkedin_url": "http://www.linkedin.com/company/brightleaf",
                "primary_phone": {"number": "+91 20 4000 1234", "sanitized_number": "+912040001234"},
                "founded_year": 2004, "city": "Pune", "state": "Maharashtra", "country": "India",
                "naics_codes": ["33522"], "sic_codes": [3634], "logo_url": "https://x.example/l.png"
            },
            "account": {"founded_year": "1999", "linkedin_url": "http://other.example"}
        })));
        let f = row.company_facts.expect("facts");
        assert_eq!(f.location.as_deref(), Some("Pune, Maharashtra, India"));
        assert_eq!(f.country.as_deref(), Some("IN"));
        assert_eq!(
            f.linkedin_url.as_deref(),
            Some("http://www.linkedin.com/company/brightleaf")
        );
        assert_eq!(f.phone.as_deref(), Some("+912040001234"));
        assert_eq!(f.founded_year, Some(2004));
        assert_eq!(f.naics_code.as_deref(), Some("33522"));
        assert_eq!(f.sic_code.as_deref(), Some("3634"));
        assert_eq!(row.headline.as_deref(), Some("Brand Manager at Brightleaf"));
        assert_eq!(row.time_zone.as_deref(), Some("Asia/Kolkata"));
        // The person's own city stays the person's.
        assert_eq!(row.location.as_deref(), Some("Mumbai, India"));
    }

    #[test]
    fn the_account_fills_what_the_organization_lacks_and_junk_is_dropped() {
        let row = from_contact(&contact(serde_json::json!({
            "id": "ap8", "first_name": "Ravi", "time_zone": "Mars/Olympus",
            "organization": {"name": "Acme", "founded_year": "n/a", "naics_codes": null},
            "account": {"founded_year": "1999", "city": "Delhi", "sic_codes": ["7371"]}
        })));
        let f = row.company_facts.expect("facts");
        assert_eq!(f.founded_year, Some(1999));
        assert_eq!(f.location.as_deref(), Some("Delhi"));
        assert_eq!(f.sic_code.as_deref(), Some("7371"));
        assert_eq!(f.naics_code, None);
        assert_eq!(row.time_zone, None);
    }

    #[test]
    fn a_junk_switchboard_on_the_organization_falls_back_to_the_account() {
        let row = from_contact(&contact(serde_json::json!({
            "id": "ap9", "first_name": "Ravi",
            "organization": {"name": "Acme", "phone": "n/a"},
            "account": {"phone": "+91 98765 43210", "country": "India"}
        })));
        let f = row.company_facts.expect("facts");
        assert_eq!(f.phone.as_deref(), Some("+919876543210"));
    }

    #[test]
    fn no_company_facts_when_apollo_says_nothing() {
        let row = from_contact(&contact(
            serde_json::json!({"id": "ap9", "first_name": "Ravi", "organization": {"name": "Acme"}}),
        ));
        assert_eq!(row.company_facts, None);
    }

    #[test]
    fn an_obfuscated_last_name_and_do_not_contact() {
        let row = from_contact(&contact(serde_json::json!({
            "id": "ap6", "first_name": "Ravi", "last_name_obfuscated": "I••", "do_not_contact": true,
            "mobile_phone": "+971 50 123 4567"
        })));
        assert_eq!(row.name.as_deref(), Some("Ravi I"));
        assert!(row.do_not_contact);
        assert_eq!(row.phone.as_deref(), Some("+971501234567"));
    }
}
