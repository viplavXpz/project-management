//! One row of a file (or one Apollo contact), cleaned: phone numbers in international form,
//! dates as dates, a status as one of the studio's codes.

use chrono::{DateTime, NaiveDate, NaiveTime, TimeZone, Utc};
use serde::{Deserialize, Serialize};

use super::dates::{parse_date, parse_time};
use super::headers::{Mapping, Target};
use crate::sales::market::Market;
use crate::sales::phone::{indian_unreachable, is_usable, parse_phone};
use crate::sales::status::StatusNames;

/// A row after mapping. Stored as JSON in the staged rows, so every field is plain.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, utoipa::ToSchema)]
pub struct MappedRow {
    pub lead_date: Option<NaiveDate>,
    pub data_source: Option<String>,
    pub lead_category: Option<String>,
    pub location: Option<String>,
    pub segment: Option<String>,
    pub sub_segment: Option<String>,
    pub company_name: Option<String>,
    pub name: Option<String>,
    pub job_title: Option<String>,
    /// The person's own number in international form (`+919876501234`).
    pub phone: Option<String>,
    /// The number as written, kept when it is not a number we can read (never lost silently).
    pub raw_phone: Option<String>,
    /// ISO country of the main number.
    pub phone_country: Option<String>,
    /// The company's number, in international form.
    pub corporate_phone: Option<String>,
    pub email: Option<String>,
    /// The email cell as written when it is not an email (the row waits for a decision: the
    /// value is never dropped silently).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raw_email: Option<String>,
    pub linkedin_url: Option<String>,
    pub website: Option<String>,
    pub call_date: Option<NaiveDate>,
    pub latest_call_date: Option<NaiveDate>,
    pub follow_up_date: Option<NaiveDate>,
    /// One of the studio's status keys, when the cell named one (see
    /// [`MappedRow::resolve_status`]).
    pub status: Option<String>,
    /// The status cell as written, read against the studio's statuses at write time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status_text: Option<String>,
    pub remarks: Option<String>,
    pub meeting_date: Option<NaiveDate>,
    pub meeting_time: Option<NaiveTime>,
    pub meeting_remarks: Option<String>,
    pub assignee: Option<String>,
    /// The contact's own id in Apollo (how a list imported again finds its people).
    pub apollo_id: Option<String>,
    /// The Apollo person behind the contact (what `bulk_match` matches on). Apollo lists only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub apollo_person_id: Option<String>,
    pub do_not_contact: bool,
    /// Things worth telling the sales lead ("Invalid email"), in plain words.
    pub issues: Vec<String>,
    /// The person's own one-line summary (Apollo's `headline`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub headline: Option<String>,
    /// The person's IANA time zone, when the source gives a real one (Apollo's `time_zone`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_zone: Option<String>,
    /// Facts about the company from the source (Apollo's free answer), stored where the company
    /// has none yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub company_facts: Option<CompanyFacts>,
}

/// What Apollo's free contact search says about a person's company (lead page, 16 Dec 2026).
/// Every field is optional; nothing here overwrites what a person typed.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(default)]
pub struct CompanyFacts {
    /// "Pune, Maharashtra, India": the company's own city, not the person's.
    pub location: Option<String>,
    /// ISO code of the company's country.
    pub country: Option<String>,
    pub linkedin_url: Option<String>,
    /// The switchboard in international form.
    pub phone: Option<String>,
    pub founded_year: Option<i16>,
    /// The first NAICS code (`335220`); the industry's words are read from it.
    pub naics_code: Option<String>,
    /// The first SIC code (`3634`), the fallback.
    pub sic_code: Option<String>,
}

impl CompanyFacts {
    /// Nothing worth storing.
    pub fn is_empty(&self) -> bool {
        *self == CompanyFacts::default()
    }
}

impl MappedRow {
    /// The number to call: the person's own when it is a mobile (or a number the plan cannot
    /// place). Never a landline, a toll-free number or the company's number, even a mobile: a
    /// row with only those has no number to call and is not brought in (the owner, 23 Dec).
    pub fn main_phone(&self) -> Option<&str> {
        self.phone
            .as_deref()
            .filter(|p| is_usable(p) && indian_unreachable(p, Market::India).is_none())
    }

    /// How many of the row's numbers are Indian landline or customer-care numbers, which are
    /// never stored ([`indian_unreachable`]); `market` reads one written without its `+`.
    pub fn unreachable_numbers(&self, market: Market) -> usize {
        let corporate = self
            .corporate_phone
            .as_ref()
            .filter(|c| self.phone.as_ref() != Some(*c));
        [self.phone.as_ref(), corporate, self.raw_phone.as_ref()]
            .into_iter()
            .flatten()
            .filter(|n| indian_unreachable(n, market).is_some())
            .count()
    }

    /// Nothing to tell this row apart from nothing: no name, no email, no number, no Apollo id.
    pub fn is_empty(&self) -> bool {
        self.name.is_none()
            && self.email.is_none()
            && self.phone.is_none()
            && self.corporate_phone.is_none()
            && self.raw_phone.is_none()
            && self.raw_email.is_none()
            && self.apollo_id.is_none()
    }

    /// A number was written but cannot be read as a number.
    pub fn has_bad_number_only(&self) -> bool {
        self.phone.is_none() && self.corporate_phone.is_none() && self.raw_phone.is_some()
    }

    /// The name to show and store: the cell, else the email, else the number.
    pub fn display_name(&self) -> String {
        self.name
            .clone()
            .or_else(|| self.email.clone())
            .or_else(|| self.phone.clone())
            .or_else(|| self.corporate_phone.clone())
            .or_else(|| self.raw_phone.clone())
            .or_else(|| self.company_name.clone())
            .unwrap_or_else(|| "Unnamed".into())
    }

    /// Country of the person: the main number's, else the location text's.
    pub fn country(&self) -> Option<String> {
        self.phone_country.clone().or_else(|| {
            self.location
                .as_deref()
                .and_then(country_from_location)
                .map(String::from)
        })
    }

    /// The meeting's instant, read in `zone` (an IANA name); needs both a date and a time.
    pub fn meeting_at(&self, zone: &str) -> Option<DateTime<Utc>> {
        let tz: chrono_tz::Tz = zone.parse().ok()?;
        let local = self.meeting_date?.and_time(self.meeting_time?);
        tz.from_local_datetime(&local)
            .earliest()
            .map(|d| d.with_timezone(&Utc))
    }
}

/// The issue of a status cell that names none of the studio's statuses.
pub const UNKNOWN_STATUS: &str = "Unknown status";

impl MappedRow {
    /// Read the status cell against the studio's statuses: its shown code first, then its key,
    /// then its name (any letter case), then the old sheets' words ("Call back", `cb`). A cell
    /// that names none of them leaves no status and the issue "Unknown status". A status from
    /// elsewhere (an Apollo row) is kept while the studio still has it.
    pub fn resolve_status(&mut self, names: &StatusNames) {
        let Some(text) = self.status_text.clone() else {
            if self.status.as_deref().is_some_and(|k| !names.has(k)) {
                self.status = None;
            }
            return;
        };
        let key = names.key_of(&text).or_else(|| {
            normalize_status(&text)
                .filter(|k| names.has(k))
                .map(str::to_string)
        });
        self.issues.retain(|i| i != UNKNOWN_STATUS);
        match key {
            Some(k) => self.status = Some(k),
            None => {
                self.status = None;
                self.issues.push(UNKNOWN_STATUS.into());
            }
        }
    }
}

/// Map one row of cells through `mapping`. `default_country` (`"IN"`) reads numbers written
/// without a country code when the row's own location names no country.
pub fn map_row(cells: &[String], m: &Mapping, default_country: &str) -> MappedRow {
    let get = |t: Target| m.cell(cells, t).map(str::to_string);
    let mut row = MappedRow {
        data_source: get(Target::DataSource),
        lead_category: get(Target::LeadCategory),
        location: get(Target::Location),
        segment: get(Target::Segment),
        sub_segment: get(Target::SubSegment),
        company_name: get(Target::CompanyName),
        job_title: get(Target::JobTitle),
        linkedin_url: get(Target::LinkedinUrl),
        website: get(Target::Website),
        remarks: get(Target::Remarks),
        meeting_remarks: get(Target::MeetingRemarks),
        assignee: get(Target::Assignee),
        apollo_id: get(Target::ApolloId),
        ..MappedRow::default()
    };

    row.name = get(Target::Name).or_else(|| {
        let joined = [get(Target::FirstName), get(Target::LastName)]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" ");
        (!joined.is_empty()).then_some(joined)
    });

    let default_country = row
        .location
        .as_deref()
        .and_then(country_from_location)
        .unwrap_or(default_country);

    if let Some(raw) = get(Target::Email) {
        match clean_email(&raw) {
            Some(e) => row.email = Some(e),
            None => {
                row.raw_email = Some(raw);
                row.issues.push("Invalid email".into());
            }
        }
    }
    if let Some(raw) = get(Target::Phone) {
        match parse_phone(&raw, Some(default_country)) {
            Ok(p) => {
                row.phone_country = p.country_str().map(str::to_string);
                row.phone = Some(p.e164);
            }
            Err(_) => {
                row.raw_phone = Some(raw);
                row.issues.push("Not a phone number".into());
            }
        }
    }
    if let Some(raw) = get(Target::CorporatePhone) {
        match parse_phone(&raw, Some(default_country)) {
            Ok(p) => {
                if row.phone.is_none() && row.phone_country.is_none() {
                    row.phone_country = p.country_str().map(str::to_string);
                }
                row.corporate_phone = Some(p.e164);
            }
            Err(_) => {
                if row.raw_phone.is_none() {
                    row.raw_phone = Some(raw);
                }
                row.issues
                    .push("Company number is not a phone number".into());
            }
        }
    }

    let date = |t: Target, label: &str, issues: &mut Vec<String>| -> Option<NaiveDate> {
        let raw = m.cell(cells, t)?;
        let d = parse_date(raw);
        if d.is_none() {
            issues.push(format!("{label} is not a date"));
        }
        d
    };
    row.lead_date = date(Target::LeadDate, "Date", &mut row.issues);
    row.call_date = date(Target::CallDate, "Call date", &mut row.issues);
    row.latest_call_date = date(Target::LatestCallDate, "Latest call date", &mut row.issues);
    row.meeting_date = date(Target::MeetingDate, "Meeting date", &mut row.issues);
    // A follow-up cell sometimes holds a rep's name instead of a date: not a date, not an issue.
    if let Some(raw) = m.cell(cells, Target::FollowUpDate) {
        let text = raw.trim_end_matches('.');
        match parse_date(text) {
            Some(d) => row.follow_up_date = Some(d),
            None if looks_like_a_name(text) => {
                if row.assignee.is_none() {
                    row.assignee = Some(text.to_string());
                }
            }
            None => row.issues.push("Follow up date is not a date".into()),
        }
    }
    if let Some(raw) = m.cell(cells, Target::MeetingTime) {
        match parse_time(raw) {
            Some(t) => row.meeting_time = Some(t),
            None => row.issues.push("Meeting time is not a time".into()),
        }
    }
    if let Some(raw) = m.cell(cells, Target::Status) {
        row.status_text = Some(raw.trim().to_string());
        match normalize_status(raw) {
            Some(code) => row.status = Some(code.to_string()),
            None => row.issues.push(UNKNOWN_STATUS.into()),
        }
    }
    row
}

fn looks_like_a_name(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_alphabetic() || c == ' ')
}

/// A lower-cased email, or `None` when it cannot be one.
pub fn clean_email(raw: &str) -> Option<String> {
    let e = raw.trim().to_lowercase();
    let (local, domain) = e.split_once('@')?;
    let ok = !local.is_empty()
        && !domain.is_empty()
        && !e.chars().any(char::is_whitespace)
        && !domain.contains('@')
        && domain.contains('.')
        && !domain.starts_with('.')
        && !domain.ends_with('.');
    ok.then_some(e)
}

/// A status as the old sheets wrote it (`"Call back"`, `cb`, `Future_Prospect`), as the code.
pub fn normalize_status(raw: &str) -> Option<&'static str> {
    let key = raw
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    STATUS_ALIASES
        .iter()
        .find(|(alias, _)| *alias == key)
        .map(|(_, code)| *code)
}

const STATUS_ALIASES: &[(&str, &str)] = &[
    ("unknown", "UNKNOWN"),
    ("nc", "NC"),
    ("not contactable", "NC"),
    ("cb", "CB"),
    ("call back", "CB"),
    ("fu", "FU"),
    ("fresh unqualified leads", "FU"),
    ("fresh unqualified lead", "FU"),
    ("fp", "FP"),
    ("future prospect", "FP"),
    ("future_prospect", "FP"),
    ("futureprospect", "FP"),
    ("fok", "FOK"),
    ("find other kdm", "FOK"),
    ("co", "CO"),
    ("company onboarded", "CO"),
    ("ms", "MS"),
    ("meeting scheduled", "MS"),
    ("meeting booked", "MS"),
    ("mb", "MB"),
    ("mail brochure", "MB"),
    ("ni", "NI"),
    ("not interested", "NI"),
    ("dc", "DC"),
    ("discovery call done", "DC"),
    ("nnf", "NNF"),
    ("no number found", "NNF"),
    ("nr", "NR"),
    ("no response", "NR"),
    ("ns", "NS"),
    ("in", "IN"),
    ("international number", "IN"),
    ("irrelevant", "IRRELEVANT"),
    ("lo", "LO"),
    ("left org", "LO"),
    // UNFIT was merged into Irrelevant.
    ("unfit", "IRRELEVANT"),
    ("re", "RE"),
    ("repetitive entry", "RE"),
    ("dc irrelevant", "DC_IRRELEVANT"),
    ("dc - irrelevant", "DC_IRRELEVANT"),
    ("dc_irrelevant", "DC_IRRELEVANT"),
    ("cold", "COLD"),
];

/// The ISO country a location text ends with (`"Pune, Maharashtra, India"`), for the common
/// markets. `None` when it names none of them.
pub fn country_from_location(location: &str) -> Option<&'static str> {
    for part in location.rsplit(',') {
        let key: String = part
            .trim()
            .trim_end_matches('.')
            .to_lowercase()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        if key.is_empty() {
            continue;
        }
        if let Some((_, code)) = COUNTRY_NAMES.iter().find(|(n, _)| *n == key) {
            return Some(code);
        }
        // Only the last part that is not empty may name the country.
        return None;
    }
    None
}

const COUNTRY_NAMES: &[(&str, &str)] = &[
    ("india", "IN"),
    ("united arab emirates", "AE"),
    ("uae", "AE"),
    ("united states", "US"),
    ("united states of america", "US"),
    ("usa", "US"),
    ("us", "US"),
    ("united kingdom", "GB"),
    ("uk", "GB"),
    ("england", "GB"),
    ("scotland", "GB"),
    ("canada", "CA"),
    ("australia", "AU"),
    ("new zealand", "NZ"),
    ("singapore", "SG"),
    ("malaysia", "MY"),
    ("indonesia", "ID"),
    ("thailand", "TH"),
    ("vietnam", "VN"),
    ("philippines", "PH"),
    ("hong kong", "HK"),
    ("china", "CN"),
    ("japan", "JP"),
    ("south korea", "KR"),
    ("germany", "DE"),
    ("france", "FR"),
    ("italy", "IT"),
    ("spain", "ES"),
    ("netherlands", "NL"),
    ("belgium", "BE"),
    ("switzerland", "CH"),
    ("sweden", "SE"),
    ("norway", "NO"),
    ("denmark", "DK"),
    ("ireland", "IE"),
    ("saudi arabia", "SA"),
    ("qatar", "QA"),
    ("kuwait", "KW"),
    ("oman", "OM"),
    ("bahrain", "BH"),
    ("israel", "IL"),
    ("turkey", "TR"),
    ("egypt", "EG"),
    ("south africa", "ZA"),
    ("nigeria", "NG"),
    ("kenya", "KE"),
    ("nepal", "NP"),
    ("sri lanka", "LK"),
    ("bangladesh", "BD"),
    ("pakistan", "PK"),
    ("brazil", "BR"),
    ("mexico", "MX"),
];

const MAX_LIST_NAME: usize = 120;

/// A list name as one tidy line of at most 120 characters, or `None` when empty.
pub fn clean_list_name(value: Option<&str>) -> Option<String> {
    let text = value?.split_whitespace().collect::<Vec<_>>().join(" ");
    (!text.is_empty()).then(|| text.chars().take(MAX_LIST_NAME).collect())
}

/// The list an import is stamped with: the name typed wins; without one, an Apollo import is
/// `Apollo <list id>` and a file import keeps the file name.
pub fn import_list_name(
    apollo: bool,
    typed: Option<&str>,
    apollo_list_id: Option<&str>,
    file_name: Option<&str>,
) -> String {
    if let Some(t) = clean_list_name(typed) {
        return t;
    }
    if apollo {
        return format!("Apollo {}", apollo_list_id.unwrap_or("").trim())
            .trim()
            .to_string();
    }
    clean_list_name(file_name).unwrap_or_else(|| "Sheet import".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sales::imports::headers::suggest_mapping;

    fn cells(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    fn old_sheet() -> Mapping {
        let h = cells(&[
            "Date",
            "Data Source",
            "Location",
            "Company name",
            "KDM Name",
            "Designation",
            "Contact No",
            "Corporate Ph no",
            "Email Id",
            "Status",
            "Follow Up Date",
            "SDR Remarks",
            "Meeting Date",
            "Meeting Time",
        ]);
        suggest_mapping(&h)
    }

    #[test]
    fn a_row_of_the_old_sheet_is_cleaned() {
        let row = map_row(
            &cells(&[
                "12/11/2026",
                "Apollo",
                "Pune, Maharashtra, India",
                "Brightleaf Appliances Pvt Ltd",
                "Anita Rao",
                "Head of Sales",
                "98765 01234",
                "+91 20 4000 1234",
                " Anita.Rao@Brightleaf.example ",
                "Call back",
                "20-Nov-2026",
                "Asked for a call",
                "25/11/2026",
                "2:30 PM",
            ]),
            &old_sheet(),
            "IN",
        );
        assert_eq!(row.phone.as_deref(), Some("+919876501234"));
        assert_eq!(row.phone_country.as_deref(), Some("IN"));
        assert_eq!(row.corporate_phone.as_deref(), Some("+912040001234"));
        assert_eq!(row.email.as_deref(), Some("anita.rao@brightleaf.example"));
        assert_eq!(row.lead_date, NaiveDate::from_ymd_opt(2026, 11, 12));
        assert_eq!(row.follow_up_date, NaiveDate::from_ymd_opt(2026, 11, 20));
        assert_eq!(row.status.as_deref(), Some("CB"));
        assert_eq!(row.name.as_deref(), Some("Anita Rao"));
        assert_eq!(row.remarks.as_deref(), Some("Asked for a call"));
        assert_eq!(row.meeting_time, NaiveTime::from_hms_opt(14, 30, 0));
        assert!(row.issues.is_empty(), "{:?}", row.issues);
        // 2:30 PM in Kolkata is 09:00 UTC.
        let at = row.meeting_at("Asia/Kolkata").unwrap();
        assert_eq!(at.to_rfc3339(), "2026-11-25T09:00:00+00:00");
    }

    #[test]
    fn the_indian_mobile_rule_is_dropped() {
        let m = Mapping(vec![Some(Target::Name), Some(Target::Phone)]);
        let uae = map_row(&cells(&["Omar", "+971 50 123 4567"]), &m, "IN");
        assert_eq!(uae.phone.as_deref(), Some("+971501234567"));
        assert_eq!(uae.phone_country.as_deref(), Some("AE"));
        // A landline is read, but it is no number to call (the owner, 23 Dec).
        let land = map_row(&cells(&["Omar", "020 2553 1234"]), &m, "IN");
        assert_eq!(land.phone.as_deref(), Some("+912025531234"));
        assert_eq!(land.main_phone(), None);
        assert!(!land.has_bad_number_only());
        // The location names the country when the number has no code.
        let m2 = Mapping(vec![
            Some(Target::Name),
            Some(Target::Phone),
            Some(Target::Location),
        ]);
        let sg = map_row(&cells(&["Li", "8123 4567", "Singapore"]), &m2, "IN");
        assert_eq!(sg.phone.as_deref(), Some("+6581234567"));
    }

    #[test]
    fn a_number_that_is_no_number_is_kept_as_written() {
        let m = Mapping(vec![Some(Target::Name), Some(Target::Phone)]);
        let row = map_row(&cells(&["Anita", "12345"]), &m, "IN");
        assert_eq!(row.phone, None);
        assert_eq!(row.raw_phone.as_deref(), Some("12345"));
        assert!(row.has_bad_number_only());
        let none = map_row(&cells(&["Anita", ""]), &m, "IN");
        assert!(none.raw_phone.is_none() && none.main_phone().is_none());
        assert!(!none.has_bad_number_only());
    }

    #[test]
    fn a_company_number_is_never_the_number_to_call() {
        let m = Mapping(vec![Some(Target::Name), Some(Target::CorporatePhone)]);
        let row = map_row(&cells(&["Anita", "+91 20 4000 1234"]), &m, "IN");
        assert_eq!(row.phone, None);
        assert_eq!(row.corporate_phone.as_deref(), Some("+912040001234"));
        assert_eq!(row.main_phone(), None);
        // Not even a mobile in the "Corporate Ph no" column.
        let row = map_row(&cells(&["Anita", "98765 01234"]), &m, "IN");
        assert_eq!(row.main_phone(), None);
        assert_eq!(row.display_name(), "Anita");
    }

    #[test]
    fn first_and_last_name_are_joined_and_a_full_name_wins() {
        let m = Mapping(vec![Some(Target::FirstName), Some(Target::LastName)]);
        let row = map_row(&cells(&["Anita", "Rao"]), &m, "IN");
        assert_eq!(row.name.as_deref(), Some("Anita Rao"));
        let m = Mapping(vec![Some(Target::Name), Some(Target::FirstName)]);
        let row = map_row(&cells(&["Anita Rao", "Anita"]), &m, "IN");
        assert_eq!(row.name.as_deref(), Some("Anita Rao"));
    }

    #[test]
    fn bad_values_become_issues_and_never_guesses() {
        let m = Mapping(vec![
            Some(Target::Name),
            Some(Target::Email),
            Some(Target::LeadDate),
            Some(Target::Status),
            Some(Target::FollowUpDate),
        ]);
        let row = map_row(
            &cells(&["A", "not-an-email", "31/02/2026", "Wow", "Asha"]),
            &m,
            "IN",
        );
        assert_eq!(row.email, None);
        assert_eq!(
            row.raw_email.as_deref(),
            Some("not-an-email"),
            "kept as written"
        );
        assert_eq!(row.lead_date, None);
        assert_eq!(row.status, None);
        assert_eq!(row.follow_up_date, None);
        assert_eq!(row.assignee.as_deref(), Some("Asha"));
        assert_eq!(
            row.issues,
            vec!["Invalid email", "Date is not a date", "Unknown status"]
        );
    }

    #[test]
    fn statuses_in_the_old_words() {
        assert_eq!(normalize_status("Call  back"), Some("CB"));
        assert_eq!(normalize_status("Future_Prospect"), Some("FP"));
        assert_eq!(normalize_status("DC - irrelevant"), Some("DC_IRRELEVANT"));
        assert_eq!(normalize_status("Unfit"), Some("IRRELEVANT"));
        assert_eq!(normalize_status("whatever"), None);
    }

    #[test]
    fn countries_from_locations() {
        assert_eq!(
            country_from_location("Pune, Maharashtra, India"),
            Some("IN")
        );
        assert_eq!(country_from_location("Dubai, UAE"), Some("AE"));
        assert_eq!(country_from_location("Mumbai"), None);
        assert_eq!(country_from_location(""), None);
    }

    #[test]
    fn the_numbers_the_test_files_use_are_numbers() {
        use crate::sales::phone::parse_phone;
        let mut all: Vec<String> = Vec::new();
        for i in (101..=124).chain([201, 301, 302, 303, 401, 402, 555, 777, 888, 999]) {
            all.push(format!("98765 {i:05}"));
        }
        for i in [10_000, 10_001, 10_449, 19_999, 29_999] {
            all.push(format!("+91 98765 {i:05}"));
        }
        for i in (20_000..20_150).step_by(7) {
            all.push(format!("+91 98760 {i:05}"));
        }
        for i in (30_000..30_040).step_by(3) {
            all.push(format!("+91 98761 {i:05}"));
        }
        for n in &all {
            assert!(parse_phone(n, Some("IN")).is_ok(), "{n}");
        }
    }

    #[test]
    fn list_names() {
        assert_eq!(clean_list_name(Some(" a\n b ")).as_deref(), Some("a b"));
        assert_eq!(clean_list_name(Some(&"x".repeat(300))).unwrap().len(), 120);
        assert_eq!(clean_list_name(Some("  ")), None);
        assert_eq!(
            import_list_name(true, Some("  Dev   Furniture "), Some("6af4"), None),
            "Dev Furniture"
        );
        assert_eq!(
            import_list_name(true, Some(" "), Some("abc123"), None),
            "Apollo abc123"
        );
        assert_eq!(import_list_name(true, None, None, None), "Apollo");
        assert_eq!(
            import_list_name(false, None, None, Some("AD 25 OCT - Sheet1.csv")),
            "AD 25 OCT - Sheet1.csv"
        );
        assert_eq!(
            import_list_name(false, None, None, Some("")),
            "Sheet import"
        );
    }

    #[test]
    fn a_status_cell_is_read_against_the_studios_statuses() {
        let names = StatusNames::new([
            ("CB".to_string(), "RB".to_string(), "Ring back".to_string()),
            ("CB2".to_string(), "CB".to_string(), "Cold back".to_string()),
            (
                "UNKNOWN".to_string(),
                "UNKNOWN".to_string(),
                "Unknown".to_string(),
            ),
        ]);
        let read = |cell: &str| {
            let mut r = MappedRow {
                status_text: Some(cell.into()),
                status: normalize_status(cell).map(str::to_string),
                issues: if normalize_status(cell).is_none() {
                    vec![UNKNOWN_STATUS.into()]
                } else {
                    vec![]
                },
                ..MappedRow::default()
            };
            r.resolve_status(&names);
            (r.status, r.issues)
        };
        assert_eq!(read("rb"), (Some("CB".into()), vec![]));
        assert_eq!(read("CB"), (Some("CB2".into()), vec![]));
        assert_eq!(read("Call back"), (Some("CB".into()), vec![]));
        assert_eq!(read("Ring back"), (Some("CB".into()), vec![]));
        assert_eq!(
            read("Not interested"),
            (None, vec![UNKNOWN_STATUS.to_string()])
        );
        assert_eq!(read("Whatever"), (None, vec![UNKNOWN_STATUS.to_string()]));
        // An Apollo row's status stays while the studio has it.
        let mut r = MappedRow {
            status: Some("CB".into()),
            ..MappedRow::default()
        };
        r.resolve_status(&names);
        assert_eq!(r.status.as_deref(), Some("CB"));
        let mut r = MappedRow {
            status: Some("GONE".into()),
            ..MappedRow::default()
        };
        r.resolve_status(&names);
        assert_eq!(r.status, None);
    }
}
