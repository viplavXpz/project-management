//! Phone numbers in international (E.164) form, and the time zone of a country.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Phone {
    /// `+919876501234`.
    pub e164: String,
    /// ISO 3166 alpha-2 of the number's country, when it maps to one.
    pub country: Option<[u8; 2]>,
}

impl Phone {
    pub fn country_str(&self) -> Option<&str> {
        self.country
            .as_ref()
            .and_then(|c| std::str::from_utf8(c).ok())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum PhoneError {
    #[error("not a valid phone number")]
    Invalid,
}

/// Parse a number typed by a person or found in an import. Any valid number in any country is
/// accepted (design §6.1). A number without `+` is read in `default_country` (e.g. "IN"); a
/// trunk `0` written after the country code (`+44 07911 …`) is tolerated.
pub fn parse_phone(raw: &str, default_country: Option<&str>) -> Result<Phone, PhoneError> {
    let raw = raw.trim();
    if raw.is_empty()
        || !raw
            .chars()
            .all(|c| c.is_ascii_digit() || matches!(c, '+' | ' ' | '-' | '(' | ')' | '.'))
    {
        return Err(PhoneError::Invalid);
    }
    let region: Option<phonenumber::country::Id> = default_country.and_then(|c| c.parse().ok());
    let try_parse = |s: &str| -> Option<phonenumber::PhoneNumber> {
        let n = phonenumber::parse(region, s).ok()?;
        phonenumber::is_valid(&n).then_some(n)
    };
    let number = try_parse(raw)
        .or_else(|| without_trunk_zero(raw).and_then(|s| try_parse(&s)))
        .ok_or(PhoneError::Invalid)?;
    let country = number.country().id().and_then(|id| {
        let s: &str = id.as_ref();
        let b = s.as_bytes();
        (b.len() == 2).then(|| [b[0], b[1]])
    });
    Ok(Phone {
        e164: number.format().mode(phonenumber::Mode::E164).to_string(),
        country,
    })
}

/// `+44 07911…` → `+447911…`: drop one `0` right after a 1–3 digit country code.
fn without_trunk_zero(raw: &str) -> Option<String> {
    let digits: String = raw.chars().filter(|c| c.is_ascii_digit()).collect();
    if !raw.trim_start().starts_with('+') {
        return None;
    }
    for cc_len in 1..=3 {
        if digits.len() > cc_len + 1 && digits.as_bytes()[cc_len] == b'0' {
            let candidate = format!("+{}{}", &digits[..cc_len], &digits[cc_len + 1..]);
            if let Ok(n) = phonenumber::parse(None, &candidate)
                && phonenumber::is_valid(&n)
                && n.code().value() as usize == digits[..cc_len].parse::<usize>().unwrap_or(0)
            {
                return Some(candidate);
            }
        }
    }
    None
}

/// IANA zone for an ISO country code; the most populous zone when the country has several.
pub fn zone_for_country(country: &str) -> Option<&'static str> {
    let c = country.trim().to_ascii_uppercase();
    ZONES
        .iter()
        .find(|(code, _)| *code == c)
        .map(|(_, zone)| *zone)
}

const ZONES: &[(&str, &str)] = &[
    ("AE", "Asia/Dubai"),
    ("AR", "America/Argentina/Buenos_Aires"),
    ("AT", "Europe/Vienna"),
    ("AU", "Australia/Sydney"),
    ("BD", "Asia/Dhaka"),
    ("BE", "Europe/Brussels"),
    ("BH", "Asia/Bahrain"),
    ("BR", "America/Sao_Paulo"),
    ("CA", "America/Toronto"),
    ("CH", "Europe/Zurich"),
    ("CL", "America/Santiago"),
    ("CN", "Asia/Shanghai"),
    ("CO", "America/Bogota"),
    ("CZ", "Europe/Prague"),
    ("DE", "Europe/Berlin"),
    ("DK", "Europe/Copenhagen"),
    ("EG", "Africa/Cairo"),
    ("ES", "Europe/Madrid"),
    ("FI", "Europe/Helsinki"),
    ("FR", "Europe/Paris"),
    ("GB", "Europe/London"),
    ("GR", "Europe/Athens"),
    ("HK", "Asia/Hong_Kong"),
    ("ID", "Asia/Jakarta"),
    ("IE", "Europe/Dublin"),
    ("IL", "Asia/Jerusalem"),
    ("IN", "Asia/Kolkata"),
    ("IT", "Europe/Rome"),
    ("JP", "Asia/Tokyo"),
    ("KE", "Africa/Nairobi"),
    ("KR", "Asia/Seoul"),
    ("KW", "Asia/Kuwait"),
    ("LK", "Asia/Colombo"),
    ("MX", "America/Mexico_City"),
    ("MY", "Asia/Kuala_Lumpur"),
    ("NG", "Africa/Lagos"),
    ("NL", "Europe/Amsterdam"),
    ("NO", "Europe/Oslo"),
    ("NP", "Asia/Kathmandu"),
    ("NZ", "Pacific/Auckland"),
    ("OM", "Asia/Muscat"),
    ("PH", "Asia/Manila"),
    ("PK", "Asia/Karachi"),
    ("PL", "Europe/Warsaw"),
    ("PT", "Europe/Lisbon"),
    ("QA", "Asia/Qatar"),
    ("RU", "Europe/Moscow"),
    ("SA", "Asia/Riyadh"),
    ("SE", "Europe/Stockholm"),
    ("SG", "Asia/Singapore"),
    ("TH", "Asia/Bangkok"),
    ("TR", "Europe/Istanbul"),
    ("TW", "Asia/Taipei"),
    ("UA", "Europe/Kyiv"),
    ("US", "America/New_York"),
    ("VN", "Asia/Ho_Chi_Minh"),
    ("ZA", "Africa/Johannesburg"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_indian_mobile_with_the_default_country() {
        let p = parse_phone("98765 01234", Some("IN")).unwrap();
        assert_eq!(p.e164, "+919876501234");
        assert_eq!(p.country_str(), Some("IN"));
    }

    #[test]
    fn an_international_number() {
        let p = parse_phone("+44 7911 123456", None).unwrap();
        assert_eq!(p.e164, "+447911123456");
        // +44 7911 is a Guernsey mobile range: the library is right to say GG.
        assert_eq!(p.country_str(), Some("GG"));
        let q = parse_phone("+4407911123456", Some("IN")).unwrap();
        assert_eq!(q.e164, "+447911123456");
        let gb = parse_phone("+44 7400 123456", None).unwrap();
        assert_eq!(gb.e164, "+447400123456");
        assert_eq!(gb.country_str(), Some("GB"));
    }

    #[test]
    fn junk_is_invalid() {
        assert_eq!(parse_phone("12345", Some("IN")), Err(PhoneError::Invalid));
        assert_eq!(parse_phone("", Some("IN")), Err(PhoneError::Invalid));
        assert_eq!(
            parse_phone("call me x123", Some("IN")),
            Err(PhoneError::Invalid)
        );
    }

    #[test]
    fn zones() {
        assert_eq!(zone_for_country("IN"), Some("Asia/Kolkata"));
        assert_eq!(zone_for_country("US"), Some("America/New_York"));
        assert_eq!(zone_for_country("AE"), Some("Asia/Dubai"));
        assert_eq!(zone_for_country("ZZ"), None);
        // Every zone is a real IANA zone.
        for (_, z) in ZONES {
            assert!(z.parse::<chrono_tz::Tz>().is_ok(), "{z}");
        }
    }
}
