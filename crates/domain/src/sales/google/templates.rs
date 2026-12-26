//! Email and brochure templates: `{{token}}` and `{{token|fallback}}` filled for one person.
//!
//! Tokens are listed in [`FIELDS`]: about the lead (`first_name`, `last_name`, `full_name`,
//! `designation`, `company`, `company_website`, `location`, `status`, `follow_up_date`,
//! `meeting_date`, `meeting_time`, `meeting_day`, `meeting_when`, `meet_link`) and about the sender (`rep_name`, `rep_job_title`,
//! `rep_email`, `rep_phone`). An unknown token is left as written and reported, so the composer
//! can warn before sending. A known token with no value and no fallback is left as written too
//! and reported in [`Rendered::empty`]: such an email must not go out ("Hi ,"). A fallback, even
//! an empty one (`{{last_name|}}`), says blank is fine.
//!
//! The web mirrors this list (`web/src/lib/sales/google/template-codes.ts`); a test on each side
//! keeps the codes and their plain names in agreement.

use chrono::{DateTime, NaiveDate, Utc};

/// Whose value a token is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Whose {
    /// Read from the lead (or their company).
    Lead,
    /// Read from the signed-in rep.
    Rep,
}

/// One token: its code, its short plain name, whose it is, and a fallback to suggest.
#[derive(Debug, Clone, Copy)]
pub struct Field {
    pub code: &'static str,
    pub label: &'static str,
    pub whose: Whose,
    /// What the "add a fallback" hint shows after the bar.
    pub example: &'static str,
}

/// Every token, in the order the insert chips show them.
pub const FIELDS: [Field; 18] = [
    f("first_name", "First name", Whose::Lead, "there"),
    f("last_name", "Last name", Whose::Lead, ""),
    f("full_name", "Full name", Whose::Lead, "there"),
    f("designation", "Job title", Whose::Lead, "your role"),
    f("company", "Company", Whose::Lead, "your company"),
    f("company_website", "Website", Whose::Lead, "your website"),
    f("location", "Location", Whose::Lead, "your city"),
    f("status", "Status", Whose::Lead, "in progress"),
    f("follow_up_date", "Follow-up date", Whose::Lead, "soon"),
    f("meeting_date", "Meeting date", Whose::Lead, "our meeting"),
    f(
        "meeting_time",
        "Meeting time",
        Whose::Lead,
        "the agreed time",
    ),
    f(
        "meeting_day",
        "Meeting day",
        Whose::Lead,
        "the day we agreed",
    ),
    f(
        "meeting_when",
        "Meeting time in words",
        Whose::Lead,
        "at the agreed time",
    ),
    f("meet_link", "Meet link", Whose::Lead, ""),
    f("rep_name", "My name", Whose::Rep, "the team"),
    f("rep_job_title", "My job title", Whose::Rep, ""),
    f("rep_email", "My email", Whose::Rep, "our team email"),
    f("rep_phone", "My phone", Whose::Rep, "our office line"),
];

const fn f(code: &'static str, label: &'static str, whose: Whose, example: &'static str) -> Field {
    Field {
        code,
        label,
        whose,
        example,
    }
}

/// The field a code names.
pub fn field(code: &str) -> Option<&'static Field> {
    FIELDS.iter().find(|f| f.code == code)
}

/// The sentence for a token that has no value for this send, in the portal's words: which field,
/// whose it is to fill, and the fallback that makes it fine.
pub fn empty_message(code: &str) -> String {
    let Some(fd) = field(code) else {
        return format!("{{{{{code}}}}} is empty. Fill it in or add a fallback.");
    };
    let hint = format!("{{{{{}|{}}}}}", fd.code, fd.example);
    match fd.whose {
        Whose::Lead => format!(
            "{} is empty for this lead. Fill it in or add a fallback like {hint}.",
            fd.label
        ),
        Whose::Rep => format!(
            "{} is empty. Add it in Settings, You, Email and calendar, or add a fallback like {hint}.",
            fd.label
        ),
    }
}

/// What a template is filled with.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TemplateVars {
    pub first_name: Option<String>,
    pub last_name: Option<String>,
    pub full_name: Option<String>,
    pub designation: Option<String>,
    pub company: Option<String>,
    pub company_website: Option<String>,
    pub location: Option<String>,
    pub status: Option<String>,
    pub follow_up_date: Option<String>,
    pub meeting_date: Option<String>,
    pub meeting_time: Option<String>,
    /// "Tuesday, 29 December".
    pub meeting_day: Option<String>,
    /// "today at 3:00 pm IST" ([`crate::sales::reminders::meeting_when`]).
    pub meeting_when: Option<String>,
    pub meet_link: Option<String>,
    pub rep_name: Option<String>,
    pub rep_job_title: Option<String>,
    pub rep_email: Option<String>,
    pub rep_phone: Option<String>,
}

impl TemplateVars {
    fn slot(&self, token: &str) -> Option<&Option<String>> {
        Some(match token {
            "first_name" => &self.first_name,
            "last_name" => &self.last_name,
            "full_name" => &self.full_name,
            "designation" => &self.designation,
            "company" => &self.company,
            "company_website" => &self.company_website,
            "location" => &self.location,
            "status" => &self.status,
            "follow_up_date" => &self.follow_up_date,
            "meeting_date" => &self.meeting_date,
            "meeting_time" => &self.meeting_time,
            "meeting_day" => &self.meeting_day,
            "meeting_when" => &self.meeting_when,
            "meet_link" => &self.meet_link,
            "rep_name" => &self.rep_name,
            "rep_job_title" => &self.rep_job_title,
            "rep_email" => &self.rep_email,
            "rep_phone" => &self.rep_phone,
            _ => return None,
        })
    }

    /// The value of a known token: `None` for an unknown one, `Some(None)` for one with no value.
    fn get(&self, token: &str) -> Option<Option<&str>> {
        let v = self.slot(token)?;
        Some(v.as_deref().map(str::trim).filter(|s| !s.is_empty()))
    }

    /// The codes that have no value now, in [`FIELDS`] order.
    pub fn empty_codes(&self) -> Vec<&'static str> {
        FIELDS
            .iter()
            .filter(|f| self.get(f.code) == Some(None))
            .map(|f| f.code)
            .collect()
    }
}

/// The first word of a person's name.
pub fn first_name(name: &str) -> Option<String> {
    name.split_whitespace().next().map(str::to_string)
}

/// Everything after the first word of a person's name ("Rao" of "Anita Rao"); `None` for one word.
pub fn last_name(name: &str) -> Option<String> {
    let mut words = name.split_whitespace();
    words.next()?;
    let rest = words.collect::<Vec<_>>().join(" ");
    (!rest.is_empty()).then_some(rest)
}

/// The name on one line, extra spaces gone.
pub fn full_name(name: &str) -> Option<String> {
    let n = name.split_whitespace().collect::<Vec<_>>().join(" ");
    (!n.is_empty()).then_some(n)
}

/// "Fri 18 Dec".
pub fn day_label(d: NaiveDate) -> String {
    d.format("%a %-d %b").to_string()
}

/// A meeting's day and time in `zone` (the lead's, for anything a client reads):
/// ("Fri 18 Dec", "3:00 pm"). Outside India the time carries the zone's short name
/// ("4:30 am EST"), so a client never reads someone else's clock as their own. An unknown zone
/// reads as India's, as the rest of the sales area does.
pub fn meeting_parts(at: DateTime<Utc>, zone: &str) -> (String, String) {
    let tz: chrono_tz::Tz = zone.parse().unwrap_or(chrono_tz::Asia::Kolkata);
    let t = at.with_timezone(&tz);
    let time = t.format("%-I:%M %P").to_string();
    let time = if matches!(tz, chrono_tz::Asia::Kolkata | chrono_tz::Asia::Calcutta) {
        time
    } else {
        format!("{time} {}", super::meetings::abbrev(&t))
    };
    (t.format("%a %-d %b").to_string(), time)
}

/// A filled subject and body, the tokens that were not understood, and the known tokens that had
/// no value and no fallback (left as written in the text).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rendered {
    pub subject: String,
    pub body: String,
    pub unknown: Vec<String>,
    /// Codes (in the order they first appear) with nothing to fill them: the email must not go.
    pub empty: Vec<String>,
}

/// A merge value as it goes into a message's body: lead data must never become a link. Square
/// brackets would let it write `[words](address)`, so they become round ones; where the value is
/// itself a link's address (`[x]({{company_website}})`, the template's own link) they are encoded.
fn no_links(value: &str, is_address: bool) -> String {
    let (open, close) = if is_address {
        ("%5B", "%5D")
    } else {
        ("(", ")")
    };
    value.replace('[', open).replace(']', close)
}

fn fill(
    text: &str,
    body: bool,
    vars: &TemplateVars,
    unknown: &mut Vec<String>,
    empty: &mut Vec<String>,
) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("{{") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let Some(end) = after.find("}}") else {
            out.push_str(&rest[start..]);
            return out;
        };
        let inner = &after[..end];
        let (name, fallback) = match inner.split_once('|') {
            Some((n, f)) => (n.trim(), Some(f.trim())),
            None => (inner.trim(), None),
        };
        match vars.get(name) {
            Some(Some(value)) => {
                // A website is often kept without its scheme ("brightleaf.example"): as a
                // link's address it gets one (`[our site]({{company_website}})`).
                let is_address = out.trim_end().ends_with("](");
                if name == "company_website"
                    && is_address
                    && !value.contains(':')
                    && value.contains('.')
                {
                    out.push_str("https://");
                }
                if body {
                    out.push_str(&no_links(value, is_address));
                } else {
                    out.push_str(value);
                }
            }
            // A fallback, even an empty one, says what to write when there is nothing.
            Some(None) if fallback.is_some() => out.push_str(fallback.unwrap_or("")),
            Some(None) => {
                out.push_str(&rest[start..start + 2 + end + 2]);
                if !empty.iter().any(|u| u == name) {
                    empty.push(name.to_string());
                }
            }
            None => {
                out.push_str(&rest[start..start + 2 + end + 2]);
                if !unknown.iter().any(|u| u == name) {
                    unknown.push(name.to_string());
                }
            }
        }
        rest = &after[end + 2..];
    }
    out.push_str(rest);
    out
}

/// Fill `subject` and `body` for one person.
pub fn render(subject: &str, body: &str, vars: &TemplateVars) -> Rendered {
    let mut unknown = Vec::new();
    let mut empty = Vec::new();
    let subject = fill(subject, false, vars, &mut unknown, &mut empty);
    let body = fill(body, true, vars, &mut unknown, &mut empty);
    Rendered {
        subject,
        body,
        unknown,
        empty,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn vars() -> TemplateVars {
        TemplateVars {
            first_name: Some("Anita".into()),
            last_name: Some("Rao".into()),
            full_name: Some("Anita Rao".into()),
            designation: Some("Head of Marketing".into()),
            company: Some("Brightleaf".into()),
            company_website: Some("brightleaf.in".into()),
            location: Some("Pune".into()),
            status: Some("Call back".into()),
            follow_up_date: Some("Fri 18 Dec".into()),
            meeting_date: Some("Mon 21 Dec".into()),
            meeting_time: Some("3:00 pm".into()),
            meeting_day: Some("Monday, 21 December".into()),
            meeting_when: Some("today at 3:00 pm IST".into()),
            meet_link: Some("https://meet.google.com/abc".into()),
            rep_name: Some("Asha".into()),
            rep_job_title: Some("Sales lead".into()),
            rep_email: Some("asha@xperienz.test".into()),
            rep_phone: Some("+91 98765 43210".into()),
        }
    }

    #[test]
    fn tokens_are_filled() {
        let r = render(
            "Films for {{company}}",
            "Hi {{first_name|there}},\n— {{ rep_name }}",
            &vars(),
        );
        assert_eq!(r.subject, "Films for Brightleaf");
        assert_eq!(r.body, "Hi Anita,\n— Asha");
        assert!(r.unknown.is_empty());
        assert!(r.empty.is_empty());
    }

    #[test]
    fn every_token_is_filled() {
        let all: String = FIELDS
            .iter()
            .map(|f| format!("[{{{{{}}}}}]", f.code))
            .collect();
        let r = render("", &all, &vars());
        assert_eq!(
            r.body,
            "[Anita][Rao][Anita Rao][Head of Marketing][Brightleaf][brightleaf.in][Pune][Call back]\
             [Fri 18 Dec][Mon 21 Dec][3:00 pm]\
             [Monday, 21 December][today at 3:00 pm IST][https://meet.google.com/abc][Asha][Sales lead][asha@xperienz.test][+91 98765 43210]"
        );
        assert!(r.unknown.is_empty() && r.empty.is_empty());
    }

    #[test]
    fn a_leads_data_never_becomes_a_link() {
        let v = TemplateVars {
            first_name: Some("[click](https://evil.test)".into()),
            company: Some("Acme [India]".into()),
            company_website: Some("x.test/?a[]=1".into()),
            ..TemplateVars::default()
        };
        let r = render(
            "{{company}}",
            "Hi {{first_name}}, [{{company}}]({{company_website}})",
            &v,
        );
        assert_eq!(
            r.subject, "Acme [India]",
            "a subject is never read as links"
        );
        assert_eq!(
            r.body,
            "Hi (click)(https://evil.test), [Acme (India)](https://x.test/?a%5B%5D=1)"
        );
    }

    #[test]
    fn a_missing_value_uses_the_fallback() {
        let r = render(
            "",
            "Hi {{first_name|there}}, {{company|your company}}, {{last_name|}}.",
            &TemplateVars::default(),
        );
        assert_eq!(r.body, "Hi there, your company, .");
        assert!(r.empty.is_empty());
    }

    #[test]
    fn a_missing_value_with_no_fallback_stays_and_is_reported() {
        let r = render(
            "About {{company}}",
            "Hi {{first_name}}, {{company}} {{ rep_phone }} {{first_name|there}}",
            &TemplateVars::default(),
        );
        assert_eq!(r.subject, "About {{company}}");
        assert_eq!(
            r.body,
            "Hi {{first_name}}, {{company}} {{ rep_phone }} there"
        );
        assert_eq!(r.empty, vec!["company", "first_name", "rep_phone"]);
        assert!(r.unknown.is_empty());
    }

    #[test]
    fn a_blank_value_counts_as_missing() {
        let v = TemplateVars {
            company: Some("   ".into()),
            ..vars()
        };
        assert_eq!(render("{{company}}", "", &v).empty, vec!["company"]);
        assert_eq!(v.empty_codes(), vec!["company"]);
    }

    #[test]
    fn an_unknown_token_stays_and_is_reported() {
        let r = render(
            "{{deal_size}}",
            "Hi {{first_name}} {{deal_size}} {{oops",
            &vars(),
        );
        assert_eq!(r.subject, "{{deal_size}}");
        assert_eq!(r.body, "Hi Anita {{deal_size}} {{oops");
        assert_eq!(r.unknown, vec!["deal_size"]);
        assert!(r.empty.is_empty());
    }

    #[test]
    fn a_website_used_as_a_links_address_gets_a_scheme() {
        let r = render(
            "",
            "[our site]({{company_website}}) at {{company_website}} [b]({{company_website|x}})",
            &vars(),
        );
        assert_eq!(
            r.body,
            "[our site](https://brightleaf.in) at brightleaf.in [b](https://brightleaf.in)"
        );
        let v = TemplateVars {
            company_website: Some("javascript:alert(1)".into()),
            ..vars()
        };
        assert_eq!(
            render("", "[a]({{company_website}})", &v).body,
            "[a](javascript:alert(1))"
        );
    }

    #[test]
    fn names_are_cut_into_parts() {
        assert_eq!(first_name("  Anita Rao ").as_deref(), Some("Anita"));
        assert_eq!(first_name(" "), None);
        assert_eq!(last_name("Anita  Rao").as_deref(), Some("Rao"));
        assert_eq!(last_name("Anita de la Rosa").as_deref(), Some("de la Rosa"));
        assert_eq!(last_name("Anita"), None);
        assert_eq!(full_name(" Anita   Rao ").as_deref(), Some("Anita Rao"));
        assert_eq!(full_name("  "), None);
    }

    #[test]
    fn dates_and_times_read_plainly_in_the_given_zone() {
        let d = NaiveDate::from_ymd_opt(2026, 12, 18).unwrap();
        assert_eq!(day_label(d), "Fri 18 Dec");
        // 09:30 UTC is 3:00 pm in India, 4:30 am in New York.
        let at = Utc.with_ymd_and_hms(2026, 12, 18, 9, 30, 0).unwrap();
        assert_eq!(
            meeting_parts(at, "Asia/Kolkata"),
            ("Fri 18 Dec".to_string(), "3:00 pm".to_string())
        );
        // Outside India the time names its zone.
        assert_eq!(
            meeting_parts(at, "America/New_York"),
            ("Fri 18 Dec".to_string(), "4:30 am EST".to_string())
        );
        assert_eq!(meeting_parts(at, "Asia/Calcutta").1, "3:00 pm");
        assert_eq!(meeting_parts(at, "Europe/London").1, "9:30 am GMT");
        // A zone the database knows only by its offset reads "GMT+4".
        assert_eq!(meeting_parts(at, "Asia/Dubai").1, "1:30 pm GMT+4");
        // The day moves with the zone.
        let late = Utc.with_ymd_and_hms(2026, 12, 18, 20, 0, 0).unwrap();
        assert_eq!(meeting_parts(late, "Asia/Kolkata").0, "Sat 19 Dec");
        // A zone nobody knows reads as India's.
        assert_eq!(meeting_parts(at, "Nowhere/Land").1, "3:00 pm");
    }

    #[test]
    fn the_empty_message_names_the_field_and_the_way_out() {
        assert_eq!(
            empty_message("company"),
            "Company is empty for this lead. Fill it in or add a fallback like {{company|your company}}."
        );
        assert!(empty_message("rep_phone").starts_with("My phone is empty. Add it in Settings"));
        assert!(empty_message("rep_phone").contains("{{rep_phone|our office line}}"));
    }

    /// The web lists the same codes with the same plain names and hints: a change on one side
    /// without the other fails here.
    #[test]
    fn the_web_lists_the_same_codes() {
        let web = include_str!("../../../../../web/src/lib/sales/google/template-codes.ts");
        for f in FIELDS {
            let whose = match f.whose {
                Whose::Lead => "lead",
                Whose::Rep => "rep",
            };
            let line = format!(
                "{{ code: '{}', label: '{}', whose: '{}', example: '{}' }}",
                f.code, f.label, whose, f.example
            );
            assert!(web.contains(&line), "template-codes.ts lacks: {line}");
        }
        assert_eq!(web.matches("whose: '").count(), FIELDS.len());
    }

    #[test]
    fn codes_are_unique_and_known() {
        for (i, f) in FIELDS.iter().enumerate() {
            assert!(FIELDS[i + 1..].iter().all(|g| g.code != f.code));
            assert!(field(f.code).is_some());
        }
        assert!(field("deal_size").is_none());
    }
}
