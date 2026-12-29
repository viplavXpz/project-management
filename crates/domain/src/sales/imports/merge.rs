//! Filling a person we already have from a repeat row: empty fields only, never an overwrite.
//! And what makes two company names the same company.

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};

use super::matching::ExistingPerson;
use super::rows::MappedRow;
use crate::sales::market::Market;
use crate::sales::phone::{indian_unreachable, is_usable, zone_for_country};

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
    /// A number the person does not have yet; `main` when they have no main number and it is
    /// usable. `corporate`: it came in as the company's number, stored as not usable (the owner,
    /// 23 Dec).
    Phone {
        e164: String,
        main: bool,
        #[serde(default)]
        corporate: bool,
    },
}

/// Fill what the person lacks from `row`. Never overwrites a value; never touches the status,
/// the owner or the list (the writer stamps the list). Numbers the person already has are not
/// added again.
pub fn merge_fields(existing: &ExistingPerson, row: &MappedRow) -> Vec<FieldWrite> {
    let mut out = Vec::new();
    // Empty, and not emptied by a rep: a value a rep cleared by hand stays cleared.
    let open = |field: &str, v: &Option<String>| {
        v.as_deref().is_none_or(|s| s.trim().is_empty())
            && !existing.hand_edited.iter().any(|f| f == field)
    };
    if open("email", &existing.email)
        && let Some(e) = &row.email
    {
        out.push(FieldWrite::Email(e.clone()));
    }
    if open("job_title", &existing.job_title)
        && let Some(v) = &row.job_title
    {
        out.push(FieldWrite::JobTitle(v.clone()));
    }
    if open("linkedin_url", &existing.linkedin_url)
        && let Some(v) = &row.linkedin_url
    {
        out.push(FieldWrite::LinkedinUrl(v.clone()));
    }
    if open("location", &existing.location)
        && let Some(v) = &row.location
    {
        out.push(FieldWrite::Location(v.clone()));
    }
    // Country and time zone follow the main number: only when the person has neither.
    if open("country", &existing.country)
        && let Some(c) = row.country()
    {
        if open("time_zone", &existing.time_zone)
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
    if open("data_source", &existing.data_source)
        && let Some(v) = &row.data_source
    {
        out.push(FieldWrite::DataSource(v.clone()));
    }
    if open("lead_category", &existing.lead_category)
        && let Some(v) = &row.lead_category
    {
        out.push(FieldWrite::LeadCategory(v.clone()));
    }
    if open("apollo_id", &existing.apollo_id)
        && let Some(v) = &row.apollo_id
    {
        out.push(FieldWrite::ApolloId(v.clone()));
    }
    for (p, corporate) in [
        (row.phone.as_ref(), false),
        (row.corporate_phone.as_ref(), true),
    ]
    .into_iter()
    .filter_map(|(p, c)| p.map(|p| (p, c)))
    {
        // A number a rep deleted is not brought back; an Indian landline or customer-care
        // number is never stored (29 Dec).
        if indian_unreachable(p, Market::India).is_none()
            && !existing.phones.contains(p)
            && !existing.removed_phones.contains(p)
            && !out
                .iter()
                .any(|w| matches!(w, FieldWrite::Phone { e164, .. } if e164 == p))
        {
            // Only a mobile becomes the main number; the company's is kept, hidden.
            let main = !corporate
                && is_usable(p)
                && !existing.has_main_phone
                && !out
                    .iter()
                    .any(|w| matches!(w, FieldWrite::Phone { main: true, .. }));
            out.push(FieldWrite::Phone {
                e164: p.clone(),
                main,
                corporate,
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

/// Hosts that say nothing about which company it is (a social page, a free mailbox, a site
/// builder): two companies "on" them are not the same company.
const SHARED_HOSTS: &[&str] = &[
    "linkedin.com",
    "facebook.com",
    "instagram.com",
    "twitter.com",
    "x.com",
    "youtube.com",
    "google.com",
    "sites.google.com",
    "gmail.com",
    "yahoo.com",
    "yahoo.co.in",
    "hotmail.com",
    "outlook.com",
    "rediffmail.com",
    "wixsite.com",
    "wordpress.com",
    "blogspot.com",
    "business.site",
    "indiamart.com",
    "justdial.com",
    "bit.ly",
    "linktr.ee",
    "tradeindia.com",
    "exportersindia.com",
    "sulekha.com",
    "zomato.com",
    "swiggy.com",
    "booking.com",
    "tripadvisor.com",
    "makemytrip.com",
    "amazon.in",
    "amazon.com",
    "flipkart.com",
    "medium.com",
    "wa.me",
    "g.page",
    "goo.gl",
    "maps.app.goo.gl",
    "github.io",
    "netlify.app",
    "vercel.app",
    "myshopify.com",
];

/// The site's domain when it can tell a company apart (not a shared host like linkedin.com).
pub fn company_domain(website: &str) -> Option<String> {
    site_domain(website).filter(|d| {
        !SHARED_HOSTS
            .iter()
            .any(|h| d == h || d.ends_with(&format!(".{h}")))
    })
}

/// Are these the same company?
///
/// - Both have a site of their own: another site is another company; the same site is the same
///   company when the names share a word ("Brightleaf" and "Brightleaf Appliances India" on
///   brightleaf.example), so a site that hosts many companies cannot join two of them.
/// - Otherwise the names agree once case, punctuation and the legal ending are off.
pub fn company_matches(
    existing_name: &str,
    existing_site: Option<&str>,
    row_name: &str,
    row_site: Option<&str>,
) -> bool {
    let a = name_key(existing_name);
    let b = name_key(row_name);
    if let (Some(x), Some(y)) = (
        existing_site.and_then(company_domain),
        row_site.and_then(company_domain),
    ) {
        let shared = a
            .split(' ')
            .any(|w| !w.is_empty() && b.split(' ').any(|v| v == w));
        return x == y && (a == b || shared);
    }
    !a.is_empty() && a == b
}

/// Is the row's company this *client* of the studio? Only when the cleaned names and the sites'
/// own domains are both the same (owner, 18 Dec); the name alone makes a separate prospect.
pub fn client_company_matches(
    client_name: &str,
    client_site: Option<&str>,
    row_name: &str,
    row_site: Option<&str>,
) -> bool {
    let name = name_key(client_name);
    let site = client_site.and_then(company_domain);
    !name.is_empty()
        && name == name_key(row_name)
        && site.is_some()
        && site == row_site.and_then(company_domain)
}

/// Words a company column holds when there is no company.
const NO_COMPANY: &[&str] = &[
    "n a",
    "na",
    "none",
    "nil",
    "null",
    "not available",
    "unknown",
];

/// Does the row put the person at another company than the one they have? The names differ once
/// cleaned and the sites do not say it is the same company. `false` when either has no company.
pub fn company_moved(
    have: Option<&str>,
    have_site: Option<&str>,
    row_name: Option<&str>,
    row_site: Option<&str>,
) -> bool {
    let (Some(have), Some(row)) = (have, row_name) else {
        return false;
    };
    let (a, b) = (name_key(have), name_key(row));
    !a.is_empty()
        && !b.is_empty()
        && !NO_COMPANY.contains(&b.as_str())
        && a != b
        && !company_matches(have, have_site, row, row_site)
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
            corporate_phone: Some("+919876500009".into()),
            phone_country: Some("IN".into()),
            ..Default::default()
        };
        let w = merge_fields(&bare(), &row);
        assert!(w.contains(&FieldWrite::Phone {
            e164: "+919876501234".into(),
            main: true,
            corporate: false
        }));
        assert!(w.contains(&FieldWrite::Phone {
            e164: "+919876500009".into(),
            main: false,
            corporate: true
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
    fn a_landline_or_a_company_mobile_never_becomes_the_main_number() {
        // A person with no main number: a UK landline and the company's mobile come in.
        let row = MappedRow {
            phone: Some("+442079460958".into()),
            corporate_phone: Some("+919876501234".into()),
            ..Default::default()
        };
        let w = merge_fields(&bare(), &row);
        assert!(w.contains(&FieldWrite::Phone {
            e164: "+442079460958".into(),
            main: false,
            corporate: false
        }));
        assert!(w.contains(&FieldWrite::Phone {
            e164: "+919876501234".into(),
            main: false,
            corporate: true
        }));
    }

    #[test]
    fn an_indian_landline_is_never_written() {
        let row = MappedRow {
            phone: Some("+912025531234".into()),
            corporate_phone: Some("+918041234567".into()),
            ..Default::default()
        };
        assert!(
            !merge_fields(&bare(), &row)
                .iter()
                .any(|f| matches!(f, FieldWrite::Phone { .. }))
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
        // The same site under another name is the same company.
        assert!(company_matches(
            "Brightleaf",
            Some("https://www.brightleaf.example"),
            "Brightleaf Appliances India",
            Some("brightleaf.example/in")
        ));
        // A shared host says nothing: the names decide.
        assert!(!company_matches(
            "Acme",
            Some("https://www.linkedin.com/company/acme"),
            "Zeta",
            Some("linkedin.com/company/zeta")
        ));
        assert!(company_matches(
            "Acme Pvt Ltd",
            Some("https://facebook.com/acme"),
            "ACME",
            Some("acme.example")
        ));
        // A site shared by unrelated names is not one company.
        assert!(!company_matches(
            "Acme Traders",
            Some("https://acmetrade.example"),
            "Zeta Exports",
            Some("acmetrade.example")
        ));
        // A directory's site says nothing: the names decide.
        assert!(!company_matches(
            "Acme Traders",
            Some("https://www.tradeindia.com/acme"),
            "Zeta Exports",
            Some("https://www.tradeindia.com/zeta")
        ));
        // Punctuation is not a different company.
        assert!(company_matches(
            "Acme-Tech Solutions",
            None,
            "Acme Tech Solutions Pvt. Ltd.",
            None
        ));
    }

    #[test]
    fn a_client_company_needs_the_name_and_the_site() {
        let c = |site, row, row_site| client_company_matches("Acme Pvt Ltd", site, row, row_site);
        assert!(c(
            Some("https://www.acme.example"),
            "ACME",
            Some("acme.example/in")
        ));
        assert!(!c(Some("acme.example"), "Acme", None));
        assert!(!c(None, "Acme", Some("acme.example")));
        assert!(!c(None, "Acme", None));
        assert!(!c(Some("acme.example"), "Acme", Some("acme.other")));
        assert!(!c(Some("acme.example"), "Acme Labs", Some("acme.example")));
        // A shared host is nobody's site.
        assert!(!c(
            Some("linkedin.com/company/acme"),
            "Acme",
            Some("linkedin.com/company/acme")
        ));
    }

    #[test]
    fn a_move_is_another_company_not_another_spelling() {
        let m = |a: Option<&str>, b: Option<&str>| company_moved(a, None, b, None);
        assert!(m(Some("Acme"), Some("Beta")));
        assert!(!m(Some("Acme Pvt. Ltd."), Some("ACME")));
        assert!(!m(None, Some("Beta")));
        assert!(!m(Some("Acme"), None));
        assert!(!m(Some("Acme"), Some("N/A")));
        assert!(!m(Some("Acme"), Some("-")));
        // The same site under a longer name is the same company.
        assert!(!company_moved(
            Some("Brightleaf"),
            Some("brightleaf.example"),
            Some("Brightleaf Appliances India"),
            Some("www.brightleaf.example")
        ));
        // The same name on another site: not shown as a move from a name to itself.
        assert!(!company_moved(
            Some("Acme"),
            Some("acme.example"),
            Some("Acme"),
            Some("acme.other")
        ));
    }

    #[test]
    fn hand_edits_are_not_filled_back() {
        let mut p = bare();
        p.hand_edited = vec!["job_title".into(), "email".into()];
        p.phones = vec![];
        p.removed_phones = vec!["+919876501234".into()];
        let row = MappedRow {
            job_title: Some("CEO".into()),
            email: Some("anita@x.example".into()),
            location: Some("Pune".into()),
            phone: Some("+919876501234".into()),
            ..Default::default()
        };
        let w = merge_fields(&p, &row);
        assert_eq!(w, vec![FieldWrite::Location("Pune".into())]);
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
