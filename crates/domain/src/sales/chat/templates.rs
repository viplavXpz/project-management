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
}

impl MergeVar {
    pub const ALL: [MergeVar; 3] = [MergeVar::FirstName, MergeVar::Company, MergeVar::RepName];

    pub fn as_str(self) -> &'static str {
        match self {
            MergeVar::FirstName => "first_name",
            MergeVar::Company => "company",
            MergeVar::RepName => "rep_name",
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
            Some(MergeVar::Company) => person
                .company
                .map(str::trim)
                .filter(|c| !c.is_empty())
                .unwrap_or("your company")
                .to_string(),
            Some(MergeVar::RepName) => {
                let r = rep_name.trim();
                if r.is_empty() { "the team" } else { r }.to_string()
            }
            None => "there".to_string(),
        })
        .collect()
}

/// The thread's text for a template send: the template's preview with each `{field}` replaced
/// by what it was filled with. (The approved wording lives at Meta; this is the closest we
/// know.) With no preview, the template's name.
pub fn render_preview(name: &str, preview: &str, params: &[String], values: &[String]) -> String {
    if preview.trim().is_empty() {
        return format!("Template: {name}");
    }
    let mut out = preview.to_string();
    for (p, v) in params.iter().zip(values) {
        out = out.replace(&format!("{{{p}}}"), v);
    }
    out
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
            TemplateError::UnknownField(f) => format!("We cannot fill \"{f}\". Use first_name, company or rep_name."),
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
        };
        assert_eq!(
            fill(&s(&["first_name", "company"]), &p, ""),
            s(&["there", "your company"])
        );
        assert_eq!(fill(&s(&["rep_name"]), &p, " "), s(&["the team"]));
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
}
