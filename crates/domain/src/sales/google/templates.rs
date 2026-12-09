//! Email and brochure templates: `{{token}}` and `{{token|fallback}}` filled for one person.
//!
//! Tokens: `first_name`, `company`, `rep_name`. An unknown token is left as written and reported,
//! so the composer can warn before sending.

/// What a template is filled with.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TemplateVars {
    pub first_name: Option<String>,
    pub company: Option<String>,
    pub rep_name: Option<String>,
}

impl TemplateVars {
    fn get(&self, token: &str) -> Option<Option<&str>> {
        let v = match token {
            "first_name" => &self.first_name,
            "company" => &self.company,
            "rep_name" => &self.rep_name,
            _ => return None,
        };
        Some(v.as_deref().map(str::trim).filter(|s| !s.is_empty()))
    }
}

/// The first word of a person's name.
pub fn first_name(name: &str) -> Option<String> {
    name.split_whitespace().next().map(str::to_string)
}

/// A filled subject and body, and the tokens that were not understood.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rendered {
    pub subject: String,
    pub body: String,
    pub unknown: Vec<String>,
}

fn fill(text: &str, vars: &TemplateVars, unknown: &mut Vec<String>) -> String {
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
            Some(Some(value)) => out.push_str(value),
            Some(None) => out.push_str(fallback.unwrap_or("")),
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
    let subject = fill(subject, vars, &mut unknown);
    let body = fill(body, vars, &mut unknown);
    Rendered {
        subject,
        body,
        unknown,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vars() -> TemplateVars {
        TemplateVars {
            first_name: Some("Anita".into()),
            company: Some("Brightleaf".into()),
            rep_name: Some("Asha".into()),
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
    }

    #[test]
    fn a_missing_value_uses_the_fallback() {
        let r = render(
            "",
            "Hi {{first_name|there}}, {{company}}.",
            &TemplateVars::default(),
        );
        assert_eq!(r.body, "Hi there, .");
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
    }

    #[test]
    fn first_name_is_the_first_word() {
        assert_eq!(first_name("  Anita Rao ").as_deref(), Some("Anita"));
        assert_eq!(first_name(" "), None);
    }
}
