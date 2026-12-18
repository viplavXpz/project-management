//! The keys that say two records are the same person (Apollo de-duplication, 18 Dec 2026).
//!
//! Each key has a twin in SQL (migration 0123: `app.sales_email_key`, `app.sales_linkedin_key`),
//! used by the indexes that find people by it. The two must agree; the DB test
//! `import_keys_agree_with_sql` holds a table of awkward inputs for both.

/// An email as a key: lower case, the `+tag` taken off, and for Gmail the dots taken off and
/// `googlemail.com` read as `gmail.com`. `None` for anything without a local part and a domain.
pub fn email_key(email: &str) -> Option<String> {
    let e = email.trim().to_lowercase();
    let (local, rest) = e.split_once('@')?;
    let domain = rest.split('@').next().unwrap_or("");
    let local = local.split('+').next().unwrap_or("");
    if local.is_empty() || domain.is_empty() {
        return None;
    }
    if domain == "gmail.com" || domain == "googlemail.com" {
        return Some(format!("{}@gmail.com", local.replace('.', "")));
    }
    Some(format!("{local}@{domain}"))
}

/// Mailboxes a whole team reads (`info@`, `sales@`): they do not say who a person is.
pub fn is_role_email(email: &str) -> bool {
    let e = email.trim().to_lowercase();
    let Some((local, _)) = e.split_once('@') else {
        return false;
    };
    let local = local.split('+').next().unwrap_or("");
    ROLE_MAILBOXES.contains(&local)
}

const ROLE_MAILBOXES: &[&str] = &[
    "info",
    "information",
    "sales",
    "contact",
    "contactus",
    "contact-us",
    "hello",
    "hi",
    "admin",
    "administrator",
    "office",
    "support",
    "help",
    "helpdesk",
    "enquiry",
    "enquiries",
    "inquiry",
    "inquiries",
    "marketing",
    "hr",
    "careers",
    "jobs",
    "mail",
    "email",
    "team",
    "accounts",
    "billing",
    "finance",
    "service",
    "services",
    "customercare",
    "customer.care",
    "care",
    "reception",
    "booking",
    "bookings",
    "reservations",
    "orders",
    "purchase",
    "procurement",
    "noreply",
    "no-reply",
    "webmaster",
    "business",
    "export",
    "exports",
];

/// A LinkedIn profile address as a key: `in/<name>` (or `pub/<name>/<..>` for the old public
/// addresses). The scheme, `www.`, a country subdomain (`in.linkedin.com`), a query, a fragment
/// and slashes at the end do not matter. `None` for anything that is not a LinkedIn profile.
pub fn linkedin_key(url: &str) -> Option<String> {
    let s = url.trim().to_lowercase();
    let s = match s.find("://") {
        Some(i) => &s[i + 3..],
        None => s.as_str(),
    };
    let s = s.split(['?', '#']).next().unwrap_or("");
    let (host, path) = s.split_once('/').unwrap_or((s, ""));
    if host != "linkedin.com" && !host.ends_with(".linkedin.com") {
        return None;
    }
    let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
    match parts.as_slice() {
        ["in", name, ..] => Some(format!("in/{name}")),
        ["pub", rest @ ..] if !rest.is_empty() => Some(format!("pub/{}", rest.join("/"))),
        _ => None,
    }
}

/// A person's name as a key: its words in lower case, single spaces, no punctuation.
pub fn person_name_key(name: &str) -> String {
    name.split(|c: char| !c.is_alphanumeric())
        .filter(|t| !t.is_empty())
        .map(str::to_lowercase)
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn emails() {
        assert_eq!(
            email_key(" Anita.Rao@Brightleaf.EXAMPLE ").as_deref(),
            Some("anita.rao@brightleaf.example")
        );
        assert_eq!(
            email_key("anita.rao+apollo@gmail.com"),
            email_key("AnitaRao@googlemail.com")
        );
        assert_eq!(
            email_key("ravi+list@x.example").as_deref(),
            Some("ravi@x.example")
        );
        // Dots matter outside Gmail.
        assert_ne!(email_key("a.b@x.example"), email_key("ab@x.example"));
        assert_eq!(email_key("nobody"), None);
        assert_eq!(email_key("@x.example"), None);
        assert_eq!(email_key("+tag@x.example"), None);
        assert_eq!(email_key("a@"), None);
    }

    #[test]
    fn role_mailboxes() {
        assert!(is_role_email("Info@Acme.example"));
        assert!(is_role_email("sales+in@acme.example"));
        assert!(!is_role_email("anita@acme.example"));
        assert!(!is_role_email("not an email"));
    }

    #[test]
    fn linkedin_addresses() {
        let k = Some("in/anita-rao".to_string());
        for u in [
            "https://www.linkedin.com/in/anita-rao",
            "http://linkedin.com/in/anita-rao/",
            "linkedin.com/in/Anita-Rao",
            "https://in.linkedin.com/in/anita-rao?trk=public_profile",
            "www.linkedin.com/in/anita-rao/#about",
            "https://www.linkedin.com/in/anita-rao/en",
        ] {
            assert_eq!(linkedin_key(u), k, "{u}");
        }
        assert_eq!(
            linkedin_key("https://www.linkedin.com/pub/anita-rao/12/345/678").as_deref(),
            Some("pub/anita-rao/12/345/678")
        );
        assert_eq!(
            linkedin_key("https://www.linkedin.com/company/brightleaf"),
            None
        );
        assert_eq!(linkedin_key("https://linkedin.example/in/anita"), None);
        assert_eq!(linkedin_key("https://notlinkedin.com/in/anita"), None);
        assert_eq!(linkedin_key("https://www.linkedin.com/in/"), None);
        assert_eq!(linkedin_key(""), None);
    }

    #[test]
    fn person_names() {
        assert_eq!(person_name_key("  Anita   K. RAO "), "anita k rao");
        assert_eq!(person_name_key("--"), "");
    }
}
