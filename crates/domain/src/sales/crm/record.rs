//! Cleaning of what a person types into a person or company record.

use crate::sales::phone::{Phone, PhoneKind, classify_phone, parse_phone};

pub const NAME_MAX_CHARS: usize = 200;
pub const TEXT_MAX_CHARS: usize = 500;
pub const NOTE_MAX_CHARS: usize = 4000;
pub const MAX_PHONES: usize = 10;

/// A value that is not acceptable for its field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Invalid;

fn has_control(s: &str) -> bool {
    s.chars().any(|c| c.is_control() && c != '\n' && c != '\t')
}

/// A name: trimmed, inner whitespace single-spaced; `None` when empty, too long or holding
/// control characters.
pub fn clean_name(raw: &str) -> Option<String> {
    if has_control(raw) {
        return None;
    }
    let name = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    (!name.is_empty() && name.chars().count() <= NAME_MAX_CHARS).then_some(name)
}

/// Free text of one line or a few: trimmed; empty is `Ok(None)` (clears the field); too long or
/// holding control characters is `Err`.
pub fn clean_text(raw: &str, max_chars: usize) -> Result<Option<String>, Invalid> {
    if has_control(raw) {
        return Err(Invalid);
    }
    let t = raw.trim();
    if t.chars().count() > max_chars {
        return Err(Invalid);
    }
    Ok((!t.is_empty()).then(|| t.to_string()))
}

/// An email address, lower-cased. `Ok(None)` when blank; `Err` when it is not an address.
pub fn clean_email(raw: &str) -> Result<Option<String>, Invalid> {
    let e = raw.trim();
    if e.is_empty() {
        return Ok(None);
    }
    let ok = e.chars().count() <= 254
        && !e
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || c == ',')
        && e.matches('@').count() == 1
        && e.split_once('@').is_some_and(|(l, d)| {
            !l.is_empty() && d.contains('.') && !d.starts_with('.') && !d.ends_with('.')
        });
    if ok {
        Ok(Some(e.to_lowercase()))
    } else {
        Err(Invalid)
    }
}

/// A two-letter country code, upper-cased. `Ok(None)` when blank.
pub fn clean_country(raw: &str) -> Result<Option<String>, Invalid> {
    let c = raw.trim();
    if c.is_empty() {
        return Ok(None);
    }
    let up = c.to_ascii_uppercase();
    if up.len() == 2 && up.chars().all(|ch| ch.is_ascii_uppercase()) {
        Ok(Some(up))
    } else {
        Err(Invalid)
    }
}

/// An IANA zone name the portal knows. `Ok(None)` when blank.
pub fn clean_zone(raw: &str) -> Result<Option<String>, Invalid> {
    let z = raw.trim();
    if z.is_empty() {
        return Ok(None);
    }
    z.parse::<chrono_tz::Tz>()
        .map(|t| Some(t.name().to_string()))
        .map_err(|_| Invalid)
}

/// The calendar day it is now in the IANA zone `zone` (Asia/Kolkata when the name is not a zone).
pub fn local_today(zone: &str, now: chrono::DateTime<chrono::Utc>) -> chrono::NaiveDate {
    let tz: chrono_tz::Tz = zone.parse().unwrap_or(chrono_tz::Asia::Kolkata);
    now.with_timezone(&tz).date_naive()
}

/// The country a free-text location names (its last comma-separated part), for the common cases.
pub fn country_from_location(location: &str) -> Option<&'static str> {
    let last = location.rsplit(',').next()?.trim().to_lowercase();
    let last = last.trim_end_matches('.');
    Some(match last {
        "india" | "in" => "IN",
        "united states" | "usa" | "us" | "u.s." | "u.s.a." | "united states of america" => "US",
        "united kingdom" | "uk" | "u.k." | "england" | "scotland" | "wales" | "great britain" => {
            "GB"
        }
        "uae" | "united arab emirates" | "dubai" | "abu dhabi" => "AE",
        "singapore" => "SG",
        "australia" => "AU",
        "canada" => "CA",
        "germany" => "DE",
        "france" => "FR",
        "saudi arabia" | "ksa" => "SA",
        "qatar" => "QA",
        "bahrain" => "BH",
        "kuwait" => "KW",
        "oman" => "OM",
        "sri lanka" => "LK",
        "bangladesh" => "BD",
        "nepal" => "NP",
        "netherlands" => "NL",
        "spain" => "ES",
        "italy" => "IT",
        "south africa" => "ZA",
        "malaysia" => "MY",
        "hong kong" => "HK",
        "japan" => "JP",
        _ => return None,
    })
}

/// A number as typed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhoneInput {
    pub raw: String,
    pub is_main: bool,
}

/// A number ready to store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedPhone {
    /// E.164 when `valid`; the text as typed otherwise.
    pub e164: String,
    pub raw: String,
    pub valid: bool,
    pub is_main: bool,
    pub country: Option<String>,
    /// What kind of line it is (migration 0137).
    pub kind: PhoneKind,
    /// A valid number reps may call: never a landline, toll-free or company number.
    pub usable: bool,
}

impl ParsedPhone {
    /// A valid number of no use to us (a landline, toll-free, a company's): stored so the lead
    /// is found by it again, but never shown, called or main (the owner, 23 Dec).
    pub fn hidden(&self) -> bool {
        self.valid && !self.usable
    }
}

/// Parse the numbers typed for a person: blanks are dropped, a number that is not valid is kept as
/// the text typed (`valid: false`), repeats are dropped, and at most one is main: the first marked
/// main that is not hidden, else the first usable one, else the first that is not valid. A hidden
/// number (a landline, toll-free: [`ParsedPhone::hidden`]) is never main, so a person with only
/// those has no main number (the owner, 23 Dec).
pub fn parse_phones(inputs: &[PhoneInput], default_country: Option<&str>) -> Vec<ParsedPhone> {
    parse_phones_or(inputs, default_country, None)
}

/// [`parse_phones`], with `fallback` the other country a number typed without `+` may be read in
/// (an India-market lead's India: [`crate::sales::phone::typed_fallback`]). A number is read in
/// `default_country` (the lead's own country, else its market's) first when it is a mobile there:
/// an India-market lead who lives in the US has "917 555 1234" read as a US number, never as an
/// Indian mobile (tc #7, round 3). Otherwise a number that is an Indian mobile as typed, with no
/// trunk `0`, is one ("98765 01234" for a German lead, which Germany reads only as a landline:
/// sdr #4). Anything else is read in `default_country`, and in `fallback` only when that cannot
/// read it at all: a UK "0800 …" stays a UK toll-free number, hidden (tc #8).
pub fn parse_phones_or(
    inputs: &[PhoneInput],
    default_country: Option<&str>,
    fallback: Option<&str>,
) -> Vec<ParsedPhone> {
    let mobile = |p: &Phone| {
        let c = classify_phone(&p.e164, true, false);
        c.usable && c.kind == PhoneKind::Mobile
    };
    let mut out: Vec<ParsedPhone> = Vec::new();
    for input in inputs {
        let raw = input.raw.trim();
        if raw.is_empty() {
            continue;
        }
        let other = fallback.filter(|f| Some(*f) != default_country && !raw.starts_with('+'));
        let own = parse_phone(raw, default_country);
        let read = match (own, other) {
            (Ok(p), _) if mobile(&p) => Ok(p),
            (own, Some(f)) => {
                let there = (!raw.starts_with('0'))
                    .then(|| parse_phone(raw, Some(f)).ok())
                    .flatten()
                    .filter(|p| mobile(p));
                match (there, own) {
                    (Some(p), _) => Ok(p),
                    (None, Ok(p)) => Ok(p),
                    (None, Err(_)) => parse_phone(raw, Some(f)),
                }
            }
            (own, None) => own,
        };
        let parsed = match read {
            Ok(Phone { e164, country }) => {
                let class = classify_phone(&e164, true, false);
                ParsedPhone {
                    e164,
                    raw: raw.to_string(),
                    valid: true,
                    is_main: input.is_main,
                    country: country.and_then(|c| String::from_utf8(c.to_vec()).ok()),
                    kind: class.kind,
                    usable: class.usable,
                }
            }
            Err(_) => ParsedPhone {
                e164: raw.chars().take(40).collect(),
                raw: raw.chars().take(40).collect(),
                valid: false,
                is_main: input.is_main,
                country: None,
                kind: PhoneKind::Other,
                usable: false,
            },
        };
        if let Some(existing) = out.iter_mut().find(|p| p.e164 == parsed.e164) {
            existing.is_main |= parsed.is_main;
            continue;
        }
        out.push(parsed);
    }
    let main = out
        .iter()
        .position(|p| p.is_main && !p.hidden())
        .or_else(|| out.iter().position(|p| p.usable))
        .or_else(|| out.iter().position(|p| !p.valid));
    for (i, p) in out.iter_mut().enumerate() {
        p.is_main = Some(i) == main;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(raw: &str, is_main: bool) -> PhoneInput {
        PhoneInput {
            raw: raw.into(),
            is_main,
        }
    }

    #[test]
    fn a_lead_abroad_reads_a_mobile_in_its_own_country_and_an_indian_mobile_in_india() {
        // A German lead of the India market: the German mobile is German; the Indian mobile,
        // which Germany would read only as a landline, is Indian.
        let p = parse_phones_or(
            &[input("0151 23456789", true), input("98765 01234", false)],
            Some("DE"),
            Some("IN"),
        );
        assert_eq!(p[0].e164, "+4915123456789");
        assert_eq!(p[1].e164, "+919876501234");
        // No fallback (an International lead): read in its own country only.
        let p = parse_phones_or(&[input("98765 01234", false)], Some("DE"), None);
        assert_ne!(p[0].e164, "+919876501234");
    }

    #[test]
    fn a_number_is_read_in_the_leads_own_country_before_india() {
        // tc #7 (round 3): an India-market lead who lives in the US (D17 keeps the market) has a
        // local number typed without +1. It is a US number, not an Indian mobile.
        let p = parse_phones_or(&[input("917 555 1234", false)], Some("US"), Some("IN"));
        assert_eq!(p[0].e164, "+19175551234");
        assert_eq!(p[0].country.as_deref(), Some("US"));
        let p = parse_phones_or(&[input("98045 61234", false)], Some("US"), Some("IN"));
        assert_eq!(p[0].e164, "+19804561234");
        // A UK mobile typed without its trunk 0, for a lead in the UK.
        let p = parse_phones_or(&[input("7911 123456", false)], Some("GB"), Some("IN"));
        assert_eq!(p[0].e164, "+447911123456");
        // An India lead with no country of its own reads it in India (its market's country).
        let p = parse_phones_or(&[input("98045 61234", false)], Some("IN"), Some("IN"));
        assert_eq!(p[0].e164, "+919804561234");
        // An International lead stays in its own country.
        let p = parse_phones_or(&[input("98045 61234", false)], Some("US"), None);
        assert_eq!(p[0].e164, "+19804561234");
        // A number with its + code is read as written.
        let p = parse_phones_or(&[input("+91 98045 61234", false)], Some("US"), Some("IN"));
        assert_eq!(p[0].e164, "+919804561234");
    }

    #[test]
    fn a_hidden_number_abroad_is_never_read_again_as_an_indian_mobile() {
        // tc #8: a UK toll-free and a shared-cost number stay the UK's, and hidden.
        for (raw, e164) in [
            ("0800 123 4567", "+448001234567"),
            ("0845 123 4567", "+448451234567"),
        ] {
            let p = parse_phones_or(&[input(raw, false)], Some("GB"), Some("IN"));
            assert_eq!(p[0].e164, e164, "{raw}");
            assert_eq!(p[0].country.as_deref(), Some("GB"), "{raw}");
            assert!(p[0].hidden(), "{raw}: {:?}", p[0].kind);
        }
        // India is still the last reading of what the lead's country cannot read at all.
        let p = parse_phones_or(&[input("98765 01234", false)], Some("GB"), Some("IN"));
        assert_eq!(p[0].e164, "+919876501234");
    }

    #[test]
    fn numbers_are_normalised_and_the_country_read() {
        let p = parse_phones(&[input("98765 01234", false)], Some("IN"));
        assert_eq!(p.len(), 1);
        assert_eq!(p[0].e164, "+919876501234");
        assert_eq!(p[0].country.as_deref(), Some("IN"));
        assert!(p[0].valid && p[0].is_main);
    }

    #[test]
    fn a_bad_number_is_kept_as_text_and_never_main_over_a_good_one() {
        let p = parse_phones(
            &[input("12345", true), input("+44 7911 123456", false)],
            Some("IN"),
        );
        assert_eq!(p.len(), 2);
        assert!(!p[0].valid);
        assert_eq!(p[0].e164, "12345");
        // The first marked main wins, even when invalid: the person said so.
        assert!(p[0].is_main && !p[1].is_main);
        let p = parse_phones(
            &[input("12345", false), input("+44 7911 123456", false)],
            Some("IN"),
        );
        assert!(!p[0].is_main && p[1].is_main);
    }

    #[test]
    fn a_landline_is_kept_but_never_main() {
        // Marked main, a Bangalore landline steps aside for the mobile.
        let p = parse_phones(
            &[input("+91 80 4123 4567", true), input("98765 01234", false)],
            Some("IN"),
        );
        assert!(p[0].hidden() && !p[0].is_main);
        assert_eq!(p[0].kind, PhoneKind::Landline);
        assert!(p[1].usable && p[1].is_main);
        // Only office lines: no main number at all.
        let p = parse_phones(
            &[
                input("1800 123 4567", true),
                input("+91 20 2553 1234", false),
            ],
            Some("IN"),
        );
        assert!(p.iter().all(|x| x.hidden() && !x.is_main));
        // A mobile beats a number that is not a number, which beats nothing.
        let p = parse_phones(
            &[input("12345", false), input("+91 20 2553 1234", false)],
            Some("IN"),
        );
        assert!(p[0].is_main && !p[1].is_main);
    }

    #[test]
    fn repeats_and_blanks_are_dropped() {
        let p = parse_phones(
            &[
                input("98765 01234", false),
                input(" ", false),
                input("+91 98765 01234", false),
            ],
            Some("IN"),
        );
        assert_eq!(p.len(), 1);
    }

    #[test]
    fn cleaning() {
        assert_eq!(clean_name("  Anita   Rao ").as_deref(), Some("Anita Rao"));
        assert_eq!(clean_name("   "), None);
        assert_eq!(clean_name(&"x".repeat(201)), None);
        assert_eq!(
            clean_email(" Anita@Example.com "),
            Ok(Some("anita@example.com".into()))
        );
        assert_eq!(clean_email(""), Ok(None));
        assert!(clean_email("anita").is_err());
        assert_eq!(clean_country("in"), Ok(Some("IN".into())));
        assert!(clean_country("India").is_err());
        assert_eq!(clean_zone("Asia/Kolkata"), Ok(Some("Asia/Kolkata".into())));
        assert!(clean_zone("Mars/Base").is_err());
        assert_eq!(
            country_from_location("Pune, Maharashtra, India"),
            Some("IN")
        );
        assert_eq!(country_from_location("Pune"), None);
    }
}
