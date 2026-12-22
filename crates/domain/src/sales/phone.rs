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

/// The country of a number in E.164 form (ISO code), when it settles one: the common dialling
/// codes of one country at once (`+91` India, `+44` the UK, `+971` the UAE, `+61` Australia),
/// else the number's own country, else its dialling plan's main country (`+1` the US).
pub fn country_of_phone(e164: &str) -> Option<&'static str> {
    let e = e164.trim();
    const QUICK: [(&str, &str); 4] = [("+91", "IN"), ("+44", "GB"), ("+971", "AE"), ("+61", "AU")];
    if let Some((_, c)) = QUICK.iter().find(|(prefix, _)| e.starts_with(prefix)) {
        return Some(c);
    }
    if let Ok(p) = parse_phone(e, None)
        && let Some(c) = p.country_str()
        && let Some((code, _)) = ZONES.iter().find(|(code, _)| *code == c)
    {
        return Some(code);
    }
    e.starts_with("+1").then_some("US")
}

/// IANA zone for an ISO country code; the most populous zone when the country has several.
pub fn zone_for_country(country: &str) -> Option<&'static str> {
    let c = country.trim().to_ascii_uppercase();
    ZONES
        .iter()
        .find(|(code, _)| *code == c)
        .map(|(_, zone)| *zone)
}

/// The zone of a number's area code, for the countries that span several zones (22 Dec 2026):
/// the US and Canada (`+1`) and Australia (`+61`). `None` when the area code does not settle it
/// (an unknown code, an Australian mobile, the `08` area that spans three zones) and for every
/// other country: their main zone is [`zone_for_country`]'s.
pub fn zone_for_phone(e164: &str) -> Option<&'static str> {
    let digits = e164.trim().strip_prefix('+')?;
    if let Some(rest) = digits.strip_prefix("61") {
        return match rest.as_bytes().first()? {
            b'2' => Some("Australia/Sydney"),
            b'3' => Some("Australia/Melbourne"),
            b'7' => Some("Australia/Brisbane"),
            _ => None,
        };
    }
    let rest = digits.strip_prefix('1')?;
    let area: u16 = rest.get(..3)?.parse().ok()?;
    NANP_ZONES
        .iter()
        .find(|(_, codes)| codes.contains(&area))
        .map(|(zone, _)| *zone)
}

/// US and Canadian area codes by zone. Codes split between two zones are left out (their
/// country's main zone is used).
const NANP_ZONES: &[(&str, &[u16])] = &[
    (
        "America/New_York",
        &[
            201, 202, 203, 207, 212, 215, 216, 220, 223, 229, 231, 234, 239, 240, 248, 252, 260,
            267, 269, 272, 276, 283, 301, 302, 304, 305, 313, 315, 317, 321, 326, 330, 332, 336,
            339, 347, 351, 352, 380, 386, 401, 404, 407, 410, 412, 413, 419, 423, 434, 440, 443,
            445, 463, 470, 475, 478, 484, 502, 508, 513, 516, 517, 518, 540, 551, 561, 567, 570,
            571, 574, 582, 585, 586, 603, 606, 607, 609, 610, 614, 616, 617, 631, 640, 646, 667,
            678, 680, 681, 689, 703, 704, 706, 716, 717, 718, 724, 727, 732, 734, 740, 743, 754,
            757, 762, 765, 770, 771, 772, 774, 781, 786, 802, 803, 804, 810, 813, 814, 826, 828,
            835, 838, 839, 843, 845, 848, 854, 856, 857, 859, 860, 862, 863, 864, 865, 878, 904,
            908, 910, 912, 914, 917, 919, 929, 930, 934, 937, 941, 943, 947, 948, 954, 959, 973,
            978, 980, 984, 989, // Ontario and Quebec
            226, 249, 263, 289, 343, 354, 365, 367, 382, 416, 418, 437, 438, 450, 468, 514, 519,
            548, 579, 581, 613, 647, 683, 705, 742, 753, 819, 873, 905, 942,
        ],
    ),
    (
        "America/Chicago",
        &[
            205, 210, 214, 217, 218, 219, 224, 225, 228, 251, 254, 256, 262, 270, 274, 281, 309,
            312, 314, 316, 318, 319, 320, 325, 327, 331, 334, 337, 346, 361, 364, 402, 405, 409,
            414, 417, 430, 447, 464, 469, 479, 501, 504, 507, 512, 515, 531, 534, 539, 557, 563,
            572, 573, 580, 601, 608, 612, 615, 618, 620, 629, 630, 636, 641, 651, 659, 660, 662,
            682, 701, 708, 712, 713, 715, 726, 730, 731, 737, 763, 769, 773, 779, 785, 806, 815,
            816, 817, 830, 832, 847, 861, 870, 872, 901, 903, 913, 918, 920, 931, 936, 938, 940,
            945, 952, 956, 972, 975, 979, 985, // Manitoba
            204, 431, 584,
        ],
    ),
    // Saskatchewan keeps standard time all year.
    ("America/Regina", &[306, 474, 639]),
    (
        "America/Denver",
        &[
            208, 303, 307, 385, 406, 435, 505, 575, 719, 720, 801, 915, 970, 983, 986,
            // Alberta
            368, 403, 587, 780, 825,
        ],
    ),
    // Arizona keeps standard time all year.
    ("America/Phoenix", &[480, 520, 602, 623, 928]),
    (
        "America/Los_Angeles",
        &[
            206, 209, 213, 253, 279, 310, 323, 341, 350, 360, 369, 408, 415, 424, 425, 442, 458,
            503, 509, 510, 530, 541, 559, 562, 564, 619, 626, 628, 650, 657, 661, 669, 702, 707,
            714, 725, 747, 760, 775, 805, 818, 820, 831, 840, 858, 909, 916, 925, 949, 951, 971,
            // British Columbia
            236, 250, 257, 604, 672, 778,
        ],
    ),
    ("America/Anchorage", &[907]),
    ("Pacific/Honolulu", &[808]),
    ("America/Halifax", &[428, 506, 782, 902]),
    ("America/St_Johns", &[709, 879]),
];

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
    fn area_codes_settle_the_zone_in_the_us_canada_and_australia() {
        assert_eq!(zone_for_phone("+12125550100"), Some("America/New_York"));
        assert_eq!(zone_for_phone("+14155550100"), Some("America/Los_Angeles"));
        assert_eq!(zone_for_phone("+13125550100"), Some("America/Chicago"));
        assert_eq!(zone_for_phone("+16025550100"), Some("America/Phoenix"));
        assert_eq!(zone_for_phone("+16045550100"), Some("America/Los_Angeles"));
        assert_eq!(zone_for_phone("+14165550100"), Some("America/New_York"));
        assert_eq!(zone_for_phone("+40355501000"), None);
        assert_eq!(zone_for_phone("+61290000000"), Some("Australia/Sydney"));
        assert_eq!(zone_for_phone("+61390000000"), Some("Australia/Melbourne"));
        assert_eq!(zone_for_phone("+61730000000"), Some("Australia/Brisbane"));
        // 08 spans Perth, Adelaide and Darwin; a mobile says nothing.
        assert_eq!(zone_for_phone("+61890000000"), None);
        assert_eq!(zone_for_phone("+61412345678"), None);
        // Other countries: the country's main zone, not this.
        assert_eq!(zone_for_phone("+447400123456"), None);
        assert_eq!(zone_for_phone("+919800000001"), None);
        // An area code split between zones is not guessed.
        assert_eq!(zone_for_phone("+18505550100"), None);
        // Every zone named is a real one.
        for (zone, _) in NANP_ZONES {
            assert!(zone.parse::<chrono_tz::Tz>().is_ok(), "{zone}");
        }
    }

    #[test]
    fn no_area_code_is_in_two_zones() {
        let mut seen = std::collections::HashSet::new();
        for (_, codes) in NANP_ZONES {
            for c in *codes {
                assert!(seen.insert(*c), "{c} is listed twice");
            }
        }
    }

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
