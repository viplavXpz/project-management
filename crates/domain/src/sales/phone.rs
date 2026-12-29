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

/// The country a number typed for a lead without its `+` country code is read in (sdr #41, the
/// owner, 23 Dec): the lead's own `country` (never its company's, sdr #4), else its market's,
/// which is India for the India market. An International lead whose country is not known has none: a UK
/// "07911 123456" must never become an Indian mobile, so its numbers are typed with their `+`
/// code ([`needs_country_code`]).
pub fn typed_country(
    country: Option<&str>,
    market: crate::sales::market::Market,
) -> Option<String> {
    let known = country
        .map(str::trim)
        .filter(|c| c.len() == 2 && c.bytes().all(|b| b.is_ascii_alphabetic()))
        .map(str::to_ascii_uppercase);
    match (known, market) {
        (Some(c), _) => Some(c),
        (None, crate::sales::market::Market::India) => Some("IN".into()),
        (None, crate::sales::market::Market::International) => None,
    }
}

/// The other reading of a typed number for a lead of the India market: India, tried first for a
/// number that is an Indian mobile as typed (an Indian mobile of a lead whose country is abroad),
/// and last for a number the lead's country cannot read at all
/// ([`crate::sales::crm::record::parse_phones_or`]). None for an International lead: India is
/// never assumed for it.
pub fn typed_fallback(market: crate::sales::market::Market) -> Option<&'static str> {
    match market {
        crate::sales::market::Market::India => Some("IN"),
        crate::sales::market::Market::International => None,
    }
}

/// A number typed with no `+` country code where no country can be assumed (`country` from
/// [`typed_country`] is `None`): it is refused, never read as Indian. Blank text is not.
pub fn needs_country_code(raw: &str, country: Option<&str>) -> bool {
    let raw = raw.trim();
    country.is_none() && !raw.is_empty() && !raw.starts_with('+')
}

/// What kind of line a stored number is (migration 0137): what decides whether reps may call it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PhoneKind {
    /// A mobile, or a number the plan does not tell from one (US and Canada).
    Mobile,
    /// A fixed line: an Indian STD number, a UK or UAE landline.
    Landline,
    /// 1800 in India, and the like elsewhere.
    TollFree,
    /// 1860 in India, and the like elsewhere.
    SharedCost,
    Premium,
    /// The company's number (Apollo's work_hq, corporate or the organisation's switchboard, the
    /// import's "Corporate Ph no"), even when it is a mobile.
    Corporate,
    /// Anything else: valid but of no known kind (callable), a pager, a VoIP or personal number
    /// (not callable), or a number that is not a number at all.
    Other,
}

impl PhoneKind {
    pub fn as_str(self) -> &'static str {
        match self {
            PhoneKind::Mobile => "mobile",
            PhoneKind::Landline => "landline",
            PhoneKind::TollFree => "toll_free",
            PhoneKind::SharedCost => "shared_cost",
            PhoneKind::Premium => "premium",
            PhoneKind::Corporate => "corporate",
            PhoneKind::Other => "other",
        }
    }

    pub fn parse(s: &str) -> Option<PhoneKind> {
        Some(match s {
            "mobile" => PhoneKind::Mobile,
            "landline" => PhoneKind::Landline,
            "toll_free" => PhoneKind::TollFree,
            "shared_cost" => PhoneKind::SharedCost,
            "premium" => PhoneKind::Premium,
            "corporate" => PhoneKind::Corporate,
            "other" => PhoneKind::Other,
            _ => return None,
        })
    }
}

/// A stored number's kind and whether a rep may call it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PhoneClass {
    pub kind: PhoneKind,
    /// A rep may call it, WhatsApp it, and it may be the main number.
    pub usable: bool,
}

/// Whether a number is worth calling (the owner, 23 Dec): landlines, toll-free, shared-cost and
/// premium numbers, and every company number, are of no use to us; mobiles are, and so is a
/// valid number the plan cannot place. The `phonenumber` plan decides, never the first digit:
/// STD codes start with 6, 7 or 8 too (Bangalore is +91 80). `valid` false: a number that is
/// not a number, never callable. `corporate`: the number came in as the company's.
pub fn classify_phone(e164: &str, valid: bool, corporate: bool) -> PhoneClass {
    let class = |kind, usable| PhoneClass { kind, usable };
    if !valid {
        return class(PhoneKind::Other, false);
    }
    if corporate {
        return class(PhoneKind::Corporate, false);
    }
    let Ok(n) = phonenumber::parse(None, e164.trim()) else {
        return class(PhoneKind::Other, true);
    };
    use phonenumber::Type;
    match n.number_type(&phonenumber::metadata::DATABASE) {
        Type::Mobile | Type::FixedLineOrMobile => class(PhoneKind::Mobile, true),
        Type::FixedLine => class(PhoneKind::Landline, false),
        Type::TollFree => class(PhoneKind::TollFree, false),
        Type::SharedCost => class(PhoneKind::SharedCost, false),
        Type::PremiumRate => class(PhoneKind::Premium, false),
        // Not a person's mobile: a UAN is a company's one number for all its lines, a VoIP
        // number rings a computer or a desk, a pager takes no call, and a "personal number" is a
        // forwarding number of no one line. The owner wants mobiles only (23 Dec).
        Type::Uan | Type::Voip | Type::Pager | Type::PersonalNumber => {
            class(PhoneKind::Other, false)
        }
        _ => class(PhoneKind::Other, true),
    }
}

/// Why an Indian number is one nobody can call (29 Dec 2026).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnreachableReason {
    Landline,
    TollFree,
    SharedCost,
    Premium,
    /// A company's one number for all its lines.
    Uan,
    /// A 3 to 5 digit service code (139).
    ShortCode,
    /// A landline written with an extension or extra digits, so it reads as no number.
    BrokenLandline,
}

impl UnreachableReason {
    pub fn as_str(self) -> &'static str {
        match self {
            UnreachableReason::Landline => "landline",
            UnreachableReason::TollFree => "toll-free",
            UnreachableReason::SharedCost => "shared-cost",
            UnreachableReason::Premium => "premium",
            UnreachableReason::Uan => "company line (UAN)",
            UnreachableReason::ShortCode => "short service code",
            UnreachableReason::BrokenLandline => "landline with extension or extra digits",
        }
    }
}

/// Whether `raw` is an Indian landline, customer-care or service number (the owner, 29 Dec):
/// such a number is never stored. It looks at `+91` numbers, and at numbers written without a
/// `+` for a lead of the India `market`. A company's mobile is not one, and neither is any
/// number of another country. The phone plan decides, never the first digit (Bangalore is 080).
pub fn indian_unreachable(
    raw: &str,
    market: crate::sales::market::Market,
) -> Option<UnreachableReason> {
    let (number, extension) = split_extension(raw.trim());
    let digits: String = number.chars().filter(char::is_ascii_digit).collect();
    let plus = number.trim_start().starts_with('+');
    // The number without India's code and the trunk 0, and whether either was written.
    let (nsn, prefixed) = if plus || digits.starts_with("00") {
        let rest = if plus { &digits[..] } else { &digits[2..] };
        (rest.strip_prefix("91")?.trim_start_matches('0'), true)
    } else {
        if market != crate::sales::market::Market::India {
            return None;
        }
        let local = digits.trim_start_matches('0');
        match local.strip_prefix("91") {
            // 91 written without its +: an Indian mobile starting 91 has 10 digits in all.
            Some(rest) if local.len() >= 12 => (rest.trim_start_matches('0'), true),
            _ => (local, local.len() != digits.len()),
        }
    };
    if nsn.starts_with("1800") {
        return Some(UnreachableReason::TollFree);
    }
    if nsn.starts_with("1860") {
        return Some(UnreachableReason::SharedCost);
    }
    if nsn.starts_with("1900") {
        return Some(UnreachableReason::Premium);
    }
    if (3..=5).contains(&nsn.len()) {
        return Some(UnreachableReason::ShortCode);
    }
    if let Ok(n) = phonenumber::parse(None, format!("+91{nsn}"))
        && phonenumber::is_valid(&n)
    {
        use phonenumber::Type;
        return match n.number_type(&phonenumber::metadata::DATABASE) {
            Type::FixedLine => Some(UnreachableReason::Landline),
            Type::TollFree => Some(UnreachableReason::TollFree),
            Type::SharedCost => Some(UnreachableReason::SharedCost),
            Type::PremiumRate => Some(UnreachableReason::Premium),
            Type::Uan => Some(UnreachableReason::Uan),
            _ => None,
        };
    }
    // Not a number at all. An STD code starting 1 to 5 with too many digits, or with an
    // extension, is a landline; a badly written mobile (6 to 9) is left for a rep to correct.
    let std_code = nsn.starts_with(['1', '2', '3', '4', '5']);
    (prefixed && std_code && (nsn.len() > 10 || (extension && nsn.len() >= 6)))
        .then_some(UnreachableReason::BrokenLandline)
}

/// `022 4001 2345 ext 12` -> the number, and that an extension (up to 6 digits) followed it.
fn split_extension(raw: &str) -> (&str, bool) {
    let lower = raw.to_ascii_lowercase();
    let Some(at) = ["ext", "x", "#", ",", ";", "/"]
        .iter()
        .filter_map(|m| lower.find(m))
        .min()
    else {
        return (raw, false);
    };
    let digits = |s: &str| s.chars().filter(char::is_ascii_digit).count();
    if digits(&raw[..at]) >= 6 && (1..=6).contains(&digits(&raw[at..])) {
        (&raw[..at], true)
    } else {
        (raw, false)
    }
}

/// A valid number in international form that a rep may call (not the company's).
pub fn is_usable(e164: &str) -> bool {
    classify_phone(e164, true, false).usable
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
    fn a_uk_number_without_plus_is_read_in_the_leads_country_never_as_indian() {
        use crate::sales::market::Market;
        // The lead's country first: a UK mobile typed as at home is the UK's.
        let gb = typed_country(Some("gb"), Market::International);
        assert_eq!(gb.as_deref(), Some("GB"));
        assert_eq!(
            parse_phone("07911 123456", gb.as_deref()).unwrap().e164,
            "+447911123456"
        );
        // Also on an India lead that is in fact abroad.
        assert_eq!(
            typed_country(Some("GB"), Market::India).as_deref(),
            Some("GB")
        );
        // No country: the India market reads it as Indian, as before.
        assert_eq!(typed_country(None, Market::India).as_deref(), Some("IN"));
        assert_eq!(
            typed_country(Some(" "), Market::India).as_deref(),
            Some("IN")
        );
        // An International lead with no country never assumes India: the number needs its +.
        let none = typed_country(None, Market::International);
        assert_eq!(none, None);
        assert!(needs_country_code("07911 123456", none.as_deref()));
        assert!(!needs_country_code("+44 7911 123456", none.as_deref()));
        assert!(!needs_country_code("  ", none.as_deref()));
        assert!(!needs_country_code("98765 01234", Some("IN")));
    }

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
    fn mobiles_are_usable_and_office_lines_are_not() {
        let kind = |raw: &str, country: Option<&str>| {
            let p = parse_phone(raw, country).unwrap();
            classify_phone(&p.e164, true, false)
        };
        let usable = |k: PhoneKind| PhoneClass {
            kind: k,
            usable: true,
        };
        let useless = |k: PhoneKind| PhoneClass {
            kind: k,
            usable: false,
        };
        // An Indian mobile, and one starting with 6.
        assert_eq!(kind("98765 01234", Some("IN")), usable(PhoneKind::Mobile));
        assert_eq!(kind("+91 63000 12345", None), usable(PhoneKind::Mobile));
        // A Bangalore landline: its STD code starts with 8, like a mobile.
        assert_eq!(kind("+91 80 4123 4567", None), useless(PhoneKind::Landline));
        assert_eq!(
            kind("020 2553 1234", Some("IN")),
            useless(PhoneKind::Landline)
        );
        // Toll-free 1800 and shared-cost 1860.
        assert_eq!(
            kind("1800 123 4567", Some("IN")),
            useless(PhoneKind::TollFree)
        );
        assert_eq!(
            kind("1860 123 4567", Some("IN")),
            useless(PhoneKind::SharedCost)
        );
        // A UK landline, a UK mobile, a UAE landline and mobile.
        assert_eq!(kind("+44 20 7946 0958", None), useless(PhoneKind::Landline));
        assert_eq!(kind("+44 7400 123456", None), usable(PhoneKind::Mobile));
        assert_eq!(kind("+971 4 234 5678", None), useless(PhoneKind::Landline));
        assert_eq!(kind("+971 50 123 4567", None), usable(PhoneKind::Mobile));
        // A US number: the plan cannot tell a mobile from a landline, so it may be called.
        assert_eq!(kind("+1 212 555 0100", None), usable(PhoneKind::Mobile));
    }

    #[test]
    fn a_company_number_is_never_usable_even_a_mobile() {
        assert_eq!(
            classify_phone("+919876501234", true, true),
            PhoneClass {
                kind: PhoneKind::Corporate,
                usable: false
            }
        );
        assert!(is_usable("+919876501234"));
    }

    #[test]
    fn indian_landlines_and_service_numbers_are_unreachable() {
        use crate::sales::market::Market::{India, International};
        use UnreachableReason::*;
        for (raw, why) in [
            ("+91 80 4123 4567", Landline),
            ("080 4123 4567", Landline),
            ("+91 (0)20 2553 1234", Landline),
            ("80 4123 4567", Landline),
            ("1800 123 4567", TollFree),
            ("+91 1800 123 4567", TollFree),
            ("1860 123 4567", SharedCost),
            ("139", ShortCode),
            ("+91 139", ShortCode),
            ("022 4001 2345 ext 12", Landline),
            ("+91 22 4001 2345 678", BrokenLandline),
            ("022 4001 23 ext 4", BrokenLandline),
        ] {
            assert_eq!(indian_unreachable(raw, India), Some(why), "{raw}");
        }
        for raw in [
            "98765 01234",
            "+91 88765 01234",
            "+919876501234",
            "91 98765 01234",
            "09876501234",
            // A badly written mobile is left for a rep to correct.
            "+91 98765 01234 5",
            // Not Indian.
            "+44 20 7946 0958",
            "+44 7400 123456",
            "+1 212 555 0100",
            "not a number",
            "",
        ] {
            assert_eq!(indian_unreachable(raw, India), None, "{raw}");
        }
        // Without a +, only an India-market lead's number is read as Indian.
        assert_eq!(indian_unreachable("080 4123 4567", International), None);
        assert_eq!(
            indian_unreachable("+91 80 4123 4567", International),
            Some(Landline)
        );
    }

    #[test]
    fn a_number_that_is_no_number_is_not_usable() {
        assert_eq!(
            classify_phone("12345", false, false),
            PhoneClass {
                kind: PhoneKind::Other,
                usable: false
            }
        );
    }

    #[test]
    fn kinds_read_back() {
        for k in [
            PhoneKind::Mobile,
            PhoneKind::Landline,
            PhoneKind::TollFree,
            PhoneKind::SharedCost,
            PhoneKind::Premium,
            PhoneKind::Corporate,
            PhoneKind::Other,
        ] {
            assert_eq!(PhoneKind::parse(k.as_str()), Some(k));
        }
        assert_eq!(PhoneKind::parse("fax"), None);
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
