//! Filling a person we already have from a repeat row: empty fields only, never an overwrite.
//! And what makes two company names the same company.

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};

use super::matching::ExistingPerson;
use super::rows::MappedRow;
use crate::sales::phone::zone_for_country;

/// One field to write on a person.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum FieldWrite {
    Email(String),
    JobTitle(String),
    LinkedinUrl(String),
    Location(String),
    Country(String),
    TimeZone(String),
    LeadDate(NaiveDate),
    DataSource(String),
    LeadCategory(String),
    ApolloId(String),
    /// A number the person does not have yet; `main` when they have no main number.
    Phone {
        e164: String,
        main: bool,
    },
}

/// Fill what the person lacks from `row`. Never overwrites a value; never touches the status,
/// the owner or the list (the writer stamps the list). Numbers the person already has are not
/// added again.
pub fn merge_fields(existing: &ExistingPerson, row: &MappedRow) -> Vec<FieldWrite> {
    let mut out = Vec::new();
    let empty = |v: &Option<String>| v.as_deref().is_none_or(|s| s.trim().is_empty());
    if empty(&existing.email)
        && let Some(e) = &row.email
    {
        out.push(FieldWrite::Email(e.clone()));
    }
    if empty(&existing.job_title)
        && let Some(v) = &row.job_title
    {
        out.push(FieldWrite::JobTitle(v.clone()));
    }
    if empty(&existing.linkedin_url)
        && let Some(v) = &row.linkedin_url
    {
        out.push(FieldWrite::LinkedinUrl(v.clone()));
    }
    if empty(&existing.location)
        && let Some(v) = &row.location
    {
        out.push(FieldWrite::Location(v.clone()));
    }
    // Country and time zone follow the main number: only when the person has neither.
    if empty(&existing.country)
        && let Some(c) = row.country()
    {
        if empty(&existing.time_zone)
            && let Some(z) = zone_for_country(&c)
        {
            out.push(FieldWrite::TimeZone(z.to_string()));
        }
        out.push(FieldWrite::Country(c));
    }
    if existing.lead_date.is_none()
        && let Some(d) = row.lead_date
    {
        out.push(FieldWrite::LeadDate(d));
    }
    if empty(&existing.data_source)
        && let Some(v) = &row.data_source
    {
        out.push(FieldWrite::DataSource(v.clone()));
    }
    if empty(&existing.lead_category)
        && let Some(v) = &row.lead_category
    {
        out.push(FieldWrite::LeadCategory(v.clone()));
    }
    if empty(&existing.apollo_id)
        && let Some(v) = &row.apollo_id
    {
        out.push(FieldWrite::ApolloId(v.clone()));
    }
    for p in [row.phone.as_ref(), row.corporate_phone.as_ref()]
        .into_iter()
        .flatten()
    {
        if !existing.phones.contains(p)
            && !out
                .iter()
                .any(|w| matches!(w, FieldWrite::Phone { e164, .. } if e164 == p))
        {
            let main = !existing.has_main_phone
                && !out
                    .iter()
                    .any(|w| matches!(w, FieldWrite::Phone { main: true, .. }));
            out.push(FieldWrite::Phone {
                e164: p.clone(),
                main,
            });
        }
    }
    out
}

/// What a company already has that a row can fill.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ExistingCompany {
    pub name: String,
    pub website: Option<String>,
    pub location: Option<String>,
    pub segment: Option<String>,
    pub sub_segment: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CompanyWrite {
    Website(String),
    Location(String),
    Segment(String),
    SubSegment(String),
}

/// Fill the company's empty fields from `row`.
pub fn merge_company_fields(existing: &ExistingCompany, row: &MappedRow) -> Vec<CompanyWrite> {
    let empty = |v: &Option<String>| v.as_deref().is_none_or(|s| s.trim().is_empty());
    let mut out = Vec::new();
    if empty(&existing.website)
        && let Some(v) = &row.website
    {
        out.push(CompanyWrite::Website(v.clone()));
    }
    if empty(&existing.location)
        && let Some(v) = &row.location
    {
        out.push(CompanyWrite::Location(v.clone()));
    }
    if empty(&existing.segment)
        && let Some(v) = &row.segment
    {
        out.push(CompanyWrite::Segment(v.clone()));
    }
    if empty(&existing.sub_segment)
        && let Some(v) = &row.sub_segment
    {
        out.push(CompanyWrite::SubSegment(v.clone()));
    }
    out
}

/// A company name with case, punctuation and the legal ending (`Pvt Ltd`, `Private Limited`,
/// `LLP`, `Inc`, `Ltd`) taken off.
pub fn name_key(name: &str) -> String {
    let cleaned: String = name
        .to_lowercase()
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '&' {
                c
            } else {
                ' '
            }
        })
        .collect();
    let mut words: Vec<&str> = cleaned.split_whitespace().collect();
    loop {
        let n = words.len();
        if n >= 3 && matches!(&words[n - 2..], ["pvt", "ltd"] | ["private", "limited"]) {
            words.truncate(n - 2);
        } else if n >= 2
            && matches!(
                words[n - 1],
                "llp" | "inc" | "ltd" | "limited" | "pvt" | "private" | "llc"
            )
        {
            words.truncate(n - 1);
        } else {
            break;
        }
    }
    words.join(" ")
}

/// The site's domain: no scheme, no `www.`, no path, no port, lower case. `None` for nothing
/// that looks like a site.
pub fn site_domain(website: &str) -> Option<String> {
    let w = website.trim().to_lowercase();
    let w = w.split_once("://").map_or(w.as_str(), |(_, rest)| rest);
    let host = w.split(['/', '?', '#']).next().unwrap_or("");
    let host = host.rsplit('@').next().unwrap_or("");
    let host = host.split(':').next().unwrap_or("");
    let host = host.strip_prefix("www.").unwrap_or(host);
    (host.contains('.') && !host.contains(' ')).then(|| host.to_string())
}

/// The key of a company: its name key, and the site's domain when there is one.
pub fn company_key(name: &str, website: Option<&str>) -> String {
    let n = name_key(name);
    match website.and_then(site_domain) {
        Some(d) => format!("{n}|{d}"),
        None => n,
    }
}

/// Are these the same company? The names agree once the legal ending is off, and the sites
/// agree when both have one. A company with no site matches by name alone.
pub fn company_matches(
    existing_name: &str,
    existing_site: Option<&str>,
    row_name: &str,
    row_site: Option<&str>,
) -> bool {
    let a = name_key(existing_name);
    if a.is_empty() || a != name_key(row_name) {
        return false;
    }
    match (
        existing_site.and_then(site_domain),
        row_site.and_then(site_domain),
    ) {
        (Some(x), Some(y)) => x == y,
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    fn bare() -> ExistingPerson {
        ExistingPerson {
            id: Uuid::from_u128(1),
            name: "Anita Rao".into(),
            status: "UNKNOWN".into(),
            ..Default::default()
        }
    }

    #[test]
    fn a_repeat_fills_only_what_is_empty() {
        let mut p = bare();
        p.job_title = Some("Head of Sales".into());
        p.email = Some("anita@x.example".into());
        p.phones = vec!["+919876501234".into()];
        p.has_main_phone = true;
        let row = MappedRow {
            name: Some("Anita Rao".into()),
            job_title: Some("CEO".into()),
            email: Some("other@x.example".into()),
            linkedin_url: Some("https://linkedin.example/in/anita".into()),
            location: Some("Pune, India".into()),
            phone: Some("+919876501234".into()),
            data_source: Some("Apollo".into()),
            ..Default::default()
        };
        let w = merge_fields(&p, &row);
        assert!(
            !w.iter().any(|f| matches!(f, FieldWrite::JobTitle(_))),
            "no overwrite"
        );
        assert!(
            !w.iter().any(|f| matches!(f, FieldWrite::Email(_))),
            "no overwrite"
        );
        assert!(
            !w.iter().any(|f| matches!(f, FieldWrite::Phone { .. })),
            "number already there"
        );
        assert!(w.contains(&FieldWrite::LinkedinUrl(
            "https://linkedin.example/in/anita".into()
        )));
        assert!(w.contains(&FieldWrite::Location("Pune, India".into())));
        assert!(w.contains(&FieldWrite::DataSource("Apollo".into())));
    }

    #[test]
    fn a_new_number_becomes_the_main_one_only_without_a_main() {
        let row = MappedRow {
            phone: Some("+919876501234".into()),
            corporate_phone: Some("+912040001234".into()),
            phone_country: Some("IN".into()),
            ..Default::default()
        };
        let w = merge_fields(&bare(), &row);
        assert!(w.contains(&FieldWrite::Phone {
            e164: "+919876501234".into(),
            main: true
        }));
        assert!(w.contains(&FieldWrite::Phone {
            e164: "+912040001234".into(),
            main: false
        }));
        assert!(w.contains(&FieldWrite::Country("IN".into())));
        assert!(w.contains(&FieldWrite::TimeZone("Asia/Kolkata".into())));
        let mut has_main = bare();
        has_main.has_main_phone = true;
        has_main.phones = vec!["+911111111111".into()];
        let w = merge_fields(&has_main, &row);
        assert!(
            w.iter()
                .all(|f| !matches!(f, FieldWrite::Phone { main: true, .. }))
        );
    }

    #[test]
    fn nothing_to_fill_nothing_to_write() {
        assert!(merge_fields(&bare(), &MappedRow::default()).is_empty());
    }

    #[test]
    fn company_keys() {
        assert_eq!(
            company_key(
                "Brightleaf Appliances Pvt Ltd",
                Some("https://www.brightleaf.example/in")
            ),
            company_key("brightleaf appliances", Some("brightleaf.example"))
        );
        assert_eq!(name_key("Acme Private Limited"), "acme");
        assert_eq!(name_key("Acme Pvt. Ltd."), "acme");
        assert_eq!(name_key("ACME LLP"), "acme");
        assert_eq!(name_key("Acme Inc"), "acme");
        assert!(
            !name_key("Pvt Ltd").is_empty(),
            "a name is never stripped to nothing"
        );
        assert_ne!(
            company_key("Acme", Some("acme.example")),
            company_key("Acme", Some("acme.other"))
        );
        assert_eq!(company_key("Acme", None), "acme");
    }

    #[test]
    fn domains() {
        assert_eq!(
            site_domain("HTTPS://www.Brightleaf.example:8080/in?x=1").as_deref(),
            Some("brightleaf.example")
        );
        assert_eq!(
            site_domain("brightleaf.example").as_deref(),
            Some("brightleaf.example")
        );
        assert_eq!(site_domain("not a site"), None);
        assert_eq!(site_domain(""), None);
    }

    #[test]
    fn the_same_company_by_name_and_site() {
        assert!(company_matches(
            "Acme Pvt Ltd",
            Some("acme.example"),
            "ACME",
            Some("https://acme.example")
        ));
        assert!(company_matches(
            "Acme",
            None,
            "Acme Ltd",
            Some("acme.example")
        ));
        assert!(!company_matches(
            "Acme",
            Some("acme.example"),
            "Acme",
            Some("acme.other")
        ));
        assert!(!company_matches("Acme", None, "Acme Labs", None));
    }

    #[test]
    fn company_fields_fill_empties() {
        let c = ExistingCompany {
            name: "Acme".into(),
            segment: Some("Retail".into()),
            ..Default::default()
        };
        let row = MappedRow {
            segment: Some("Other".into()),
            sub_segment: Some("Fashion".into()),
            website: Some("acme.example".into()),
            ..Default::default()
        };
        assert_eq!(
            merge_company_fields(&c, &row),
            vec![
                CompanyWrite::Website("acme.example".into()),
                CompanyWrite::SubSegment("Fashion".into())
            ]
        );
    }
}
