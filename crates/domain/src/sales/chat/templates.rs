//! WhatsApp templates: which merge fields a template takes, filling them from a person, and the
//! checks on a template the sales lead adds in settings.

use serde::{Deserialize, Serialize};

/// A value a template's body parameter can be filled with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum MergeVar {
    FirstName,
    Company,
    RepName,
    /// The meeting's time in words (reminders only).
    MeetingWhen,
    /// The meeting's video link (reminders only).
    MeetLink,
    /// The meeting's day and time, never "today" (reminders only).
    MeetingAt,
    /// The lead's address.
    LeadEmail,
    /// The address of the rep who sends (for a reminder, who booked).
    RepEmail,
}

impl MergeVar {
    pub const ALL: [MergeVar; 8] = [
        MergeVar::FirstName,
        MergeVar::Company,
        MergeVar::RepName,
        MergeVar::MeetingWhen,
        MergeVar::MeetLink,
        MergeVar::MeetingAt,
        MergeVar::LeadEmail,
        MergeVar::RepEmail,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            MergeVar::FirstName => "first_name",
            MergeVar::Company => "company",
            MergeVar::RepName => "rep_name",
            MergeVar::MeetingWhen => "meeting_when",
            MergeVar::MeetLink => "meet_link",
            MergeVar::MeetingAt => "meeting_at",
            MergeVar::LeadEmail => "lead_email",
            MergeVar::RepEmail => "rep_email",
        }
    }

    pub fn parse(s: &str) -> Option<MergeVar> {
        MergeVar::ALL.into_iter().find(|v| v.as_str() == s)
    }
}

/// What a template needs to know about the person.
#[derive(Debug, Clone, Copy)]
pub struct FillPerson<'a> {
    pub name: &'a str,
    pub company: Option<&'a str>,
    pub email: Option<&'a str>,
    pub rep_email: Option<&'a str>,
}

/// `value` trimmed, else `stand_in`.
fn or<'a>(value: Option<&'a str>, stand_in: &'a str) -> &'a str {
    value
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .unwrap_or(stand_in)
}

/// The first word of a name, or "there" when there is none ("Hi there").
pub fn first_name(name: &str) -> &str {
    name.split_whitespace().next().unwrap_or("there")
}

/// The values for a template's merge fields, in order. A field that cannot be filled gets a
/// plain stand-in, because Meta refuses an empty parameter: no first name is "there", no
/// company "your company". An unknown field name is filled with an empty-safe "there".
pub fn fill(params: &[String], person: &FillPerson, rep_name: &str) -> Vec<String> {
    params
        .iter()
        .map(|p| match MergeVar::parse(p) {
            Some(MergeVar::FirstName) => first_name(person.name).to_string(),
            Some(MergeVar::Company) => or(person.company, "your company").to_string(),
            Some(MergeVar::LeadEmail) => or(person.email, "your email").to_string(),
            Some(MergeVar::RepEmail) => or(person.rep_email, "our team email").to_string(),
            Some(MergeVar::RepName) => {
                let r = rep_name.trim();
                if r.is_empty() { "the team" } else { r }.to_string()
            }
            // Filled by a meeting reminder ([`fill_reminder`]); never sent by hand.
            Some(MergeVar::MeetingWhen) => "at the agreed time".to_string(),
            Some(MergeVar::MeetingAt) => "the agreed time".to_string(),
            Some(MergeVar::MeetLink) => "the link in your invitation".to_string(),
            None => "there".to_string(),
        })
        .collect()
}

/// Whether a template is a meeting reminder's: it takes the meeting's time or link, so reps do
/// not send it by hand.
pub fn is_reminder_template(params: &[String]) -> bool {
    params.iter().any(|p| {
        matches!(
            MergeVar::parse(p),
            Some(MergeVar::MeetingWhen | MergeVar::MeetingAt | MergeVar::MeetLink)
        )
    })
}

/// The meeting's time as a reminder's template takes it.
#[derive(Debug, Clone, Copy)]
pub struct FillMeeting<'a> {
    /// "today at 3:00 pm IST".
    pub when: &'a str,
    /// "Tuesday, 29 December at 3:00 pm IST".
    pub at: &'a str,
    pub link: Option<&'a str>,
}

/// [`fill`] for a meeting reminder: the meeting's time, and its link when it has one.
pub fn fill_reminder(
    params: &[String],
    person: &FillPerson,
    rep_name: &str,
    meeting: &FillMeeting,
) -> Vec<String> {
    fill(params, person, rep_name)
        .into_iter()
        .zip(params)
        .map(|(value, p)| match (MergeVar::parse(p), meeting.link) {
            (Some(MergeVar::MeetingWhen), _) => meeting.when.to_string(),
            (Some(MergeVar::MeetingAt), _) => meeting.at.to_string(),
            (Some(MergeVar::MeetLink), Some(l)) => l.to_string(),
            _ => value,
        })
        .collect()
}

/// Walk the codes of a template's text and replace each one `f` answers for; the rest stays as
/// written. One syntax for email and WhatsApp (UI review 2.3): `{{first_name}}`, with an optional
/// fallback `{{first_name|there}}`. The old WhatsApp form `{first_name}` (single braces, known
/// codes only) is still read, so templates saved before the change keep working without a
/// migration.
fn map_codes(text: &str, mut f: impl FnMut(&str, Option<&str>) -> Option<String>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start]);
        let at = &rest[start..];
        if let Some(after) = at.strip_prefix("{{") {
            if let Some(end) = after.find("}}") {
                let inner = &after[..end];
                let (code, fallback) = match inner.split_once('|') {
                    Some((n, fb)) => (n.trim(), Some(fb.trim())),
                    None => (inner.trim(), None),
                };
                let whole = &at[..end + 4];
                out.push_str(&f(code, fallback).unwrap_or_else(|| whole.to_string()));
                rest = &at[whole.len()..];
                continue;
            }
        } else if let Some(end) = at[1..].find('}') {
            let code = &at[1..1 + end];
            if MergeVar::parse(code).is_some() {
                let whole = &at[..end + 2];
                out.push_str(&f(code, None).unwrap_or_else(|| whole.to_string()));
                rest = &at[whole.len()..];
                continue;
            }
        }
        out.push('{');
        rest = &at[1..];
    }
    out.push_str(rest);
    out
}

/// A template's text with every known code written the one way, `{{code}}` or
/// `{{code|fallback}}` (old `{code}` included); unknown codes stay as written.
pub fn normalize_codes(text: &str) -> String {
    map_codes(text, |code, fallback| {
        let v = MergeVar::parse(code)?;
        Some(match fallback {
            Some(fb) => format!("{{{{{}|{fb}}}}}", v.as_str()),
            None => format!("{{{{{}}}}}", v.as_str()),
        })
    })
}

/// The thread's text for a template send: the template's preview with each code (`{{field}}`,
/// or the old `{field}`) replaced by what it was filled with. (The approved wording lives at
/// Meta; this is the closest we know.) With no preview, the template's name.
pub fn render_preview(name: &str, preview: &str, params: &[String], values: &[String]) -> String {
    if preview.trim().is_empty() {
        return format!("Template: {name}");
    }
    map_codes(preview, |code, _| {
        params
            .iter()
            .zip(values)
            .find(|(p, _)| p.as_str() == code)
            .map(|(_, v)| v.clone())
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TemplateError {
    /// Meta names are lower-case letters, digits and underscores.
    BadName,
    BadLanguage,
    UnknownField(String),
    /// `param_names` must be empty (positional) or as long as `params`.
    NameCountMismatch,
    BadParamName,
    TooManyParams,
}

impl TemplateError {
    pub fn message(&self) -> String {
        match self {
            TemplateError::BadName => {
                "Use the template's exact name from WhatsApp: lower-case letters, digits and underscores.".into()
            }
            TemplateError::BadLanguage => "Use the language code from WhatsApp, such as en.".into(),
            TemplateError::UnknownField(f) => {
                format!("We cannot fill \"{f}\". Use First name, Company or My name.")
            }
            TemplateError::NameCountMismatch => {
                "Give a name for every field, or for none.".into()
            }
            TemplateError::BadParamName => {
                "Field names are lower-case letters, digits and underscores.".into()
            }
            TemplateError::TooManyParams => "A template can have at most 8 fields.".into(),
        }
    }
}

fn is_meta_name(s: &str, max: usize) -> bool {
    !s.is_empty()
        && s.len() <= max
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

/// Check a template before it is saved.
pub fn validate_template(
    name: &str,
    language: &str,
    params: &[String],
    param_names: &[String],
) -> Result<(), TemplateError> {
    if !is_meta_name(name, 255) {
        return Err(TemplateError::BadName);
    }
    let lang_ok = (2..=8).contains(&language.len())
        && language
            .bytes()
            .all(|b| b.is_ascii_alphabetic() || b == b'_');
    if !lang_ok {
        return Err(TemplateError::BadLanguage);
    }
    if params.len() > 8 {
        return Err(TemplateError::TooManyParams);
    }
    if let Some(p) = params.iter().find(|p| MergeVar::parse(p).is_none()) {
        return Err(TemplateError::UnknownField(p.clone()));
    }
    if !param_names.is_empty() {
        if param_names.len() != params.len() {
            return Err(TemplateError::NameCountMismatch);
        }
        if param_names.iter().any(|n| !is_meta_name(n, 100)) {
            return Err(TemplateError::BadParamName);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn fields_are_filled_in_order() {
        let p = FillPerson {
            name: "Anita Rao",
            company: Some("Brightleaf"),
            email: None,
            rep_email: None,
        };
        assert_eq!(
            fill(&s(&["first_name", "company", "rep_name"]), &p, "Ravi Rep"),
            s(&["Anita", "Brightleaf", "Ravi Rep"])
        );
        assert_eq!(
            fill(&s(&["rep_name", "first_name"]), &p, "Ravi"),
            s(&["Ravi", "Anita"])
        );
    }

    #[test]
    fn a_missing_first_name_is_there() {
        let p = FillPerson {
            name: "  ",
            company: None,
            email: None,
            rep_email: None,
        };
        assert_eq!(
            fill(&s(&["first_name", "company"]), &p, ""),
            s(&["there", "your company"])
        );
        assert_eq!(fill(&s(&["rep_name"]), &p, " "), s(&["the team"]));
    }

    #[test]
    fn a_reminder_fills_its_params_in_order() {
        let p = FillPerson {
            name: "Anita Rao",
            company: None,
            email: Some("anita@brightleaf.example"),
            rep_email: None,
        };
        let m = FillMeeting {
            when: "today at 3:00 pm IST",
            at: "Tuesday, 29 December at 3:00 pm IST",
            link: Some("https://meet.google.com/abc"),
        };
        let params = s(&[
            "first_name",
            "meeting_at",
            "lead_email",
            "meet_link",
            "rep_name",
        ]);
        assert_eq!(
            fill_reminder(&params, &p, "Devyani", &m),
            s(&[
                "Anita",
                "Tuesday, 29 December at 3:00 pm IST",
                "anita@brightleaf.example",
                "https://meet.google.com/abc",
                "Devyani"
            ])
        );
        assert!(is_reminder_template(&s(&["meeting_at"])));
        assert!(!is_reminder_template(&s(&["lead_email", "rep_email"])));
    }

    #[test]
    fn the_preview_shows_what_was_filled_in() {
        let params = s(&["first_name", "company"]);
        let values = s(&["Anita", "Brightleaf"]);
        assert_eq!(
            render_preview(
                "intro",
                "Hello {first_name} at {company}.",
                &params,
                &values
            ),
            "Hello Anita at Brightleaf."
        );
        assert_eq!(
            render_preview("intro", " ", &params, &values),
            "Template: intro"
        );
    }

    #[test]
    fn a_template_is_checked_before_it_is_saved() {
        let ok = validate_template("intro", "en", &s(&["first_name"]), &[]);
        assert_eq!(ok, Ok(()));
        assert_eq!(
            validate_template("Intro", "en", &[], &[]),
            Err(TemplateError::BadName)
        );
        assert_eq!(
            validate_template("intro", "", &[], &[]),
            Err(TemplateError::BadLanguage)
        );
        assert_eq!(
            validate_template("intro", "en", &s(&["nickname"]), &[]),
            Err(TemplateError::UnknownField("nickname".into()))
        );
        assert_eq!(
            validate_template(
                "intro",
                "en",
                &s(&["first_name", "company"]),
                &s(&["customer_name"])
            ),
            Err(TemplateError::NameCountMismatch)
        );
        assert_eq!(
            validate_template("intro", "en", &s(&["first_name"]), &s(&["Customer Name"])),
            Err(TemplateError::BadParamName)
        );
    }

    #[test]
    fn reminder_params_in_another_order_with_nothing_to_say() {
        let p = FillPerson {
            name: "",
            company: Some(" "),
            email: Some("  "),
            rep_email: None,
        };
        let m = FillMeeting {
            when: "today at 3:00 pm IST",
            at: "Tuesday, 29 December at 3:00 pm IST",
            link: None,
        };
        let params = s(&[
            "meet_link",
            "meeting_when",
            "rep_email",
            "lead_email",
            "company",
            "first_name",
        ]);
        assert_eq!(
            fill_reminder(&params, &p, "", &m),
            s(&[
                "the link in your invitation",
                "today at 3:00 pm IST",
                "our team email",
                "your email",
                "your company",
                "there"
            ])
        );
    }
}
