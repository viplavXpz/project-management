//! The lead page's call brief (16 Dec 2026): the short words the server works out for it.

/// What one send was, in a few words, from its timeline entry: "Brochure", the WhatsApp
/// template's name, an email's subject, "Email · Brochure.pdf" for an email with files (since
/// 17 Dec), or "Message". The entry's own summary is the source (the words the sending code
/// wrote: "Brochure sent: Studio reel", "Sent the intro WhatsApp template.", "Email sent: CGI
/// films for Brightleaf").
pub fn sent_what(kind: &str, summary: &str, brochure: bool, files: &[String]) -> String {
    let s = summary.trim();
    if kind == "email" && !files.is_empty() {
        return format!("Email · {}", files.join(", "));
    }
    if brochure {
        return match s.strip_prefix("Brochure sent:").map(str::trim) {
            Some(name) if !name.is_empty() => format!("Brochure ({name})"),
            _ => "Brochure".to_string(),
        };
    }
    match kind {
        "whatsapp" => s
            .strip_prefix("Sent the ")
            .and_then(|r| r.strip_suffix(" WhatsApp template."))
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| "Message".to_string()),
        _ => s
            .strip_prefix("Email sent:")
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .map(|t| format!("“{t}”"))
            .unwrap_or_else(|| "Email".to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_email_with_files_names_them() {
        let files = ["Brochure.pdf".to_string(), "Rates.xlsx".to_string()];
        assert_eq!(
            sent_what("email", "Email sent: Our brochure", false, &files),
            "Email · Brochure.pdf, Rates.xlsx"
        );
    }

    #[test]
    fn a_brochure_names_its_template() {
        assert_eq!(
            sent_what("email", "Brochure sent: Studio reel", true, &[]),
            "Brochure (Studio reel)"
        );
        assert_eq!(sent_what("email", "whatever", true, &[]), "Brochure");
    }

    #[test]
    fn a_whatsapp_template_by_its_name_else_a_message() {
        assert_eq!(
            sent_what(
                "whatsapp",
                "Sent the intro_reel WhatsApp template.",
                false,
                &[]
            ),
            "intro_reel"
        );
        assert_eq!(
            sent_what("whatsapp", "Sent a WhatsApp message.", false, &[]),
            "Message"
        );
    }

    #[test]
    fn an_email_by_its_subject() {
        assert_eq!(
            sent_what("email", "Email sent: CGI films for Brightleaf", false, &[]),
            "“CGI films for Brightleaf”"
        );
        assert_eq!(sent_what("email", "Email sent: ", false, &[]), "Email");
    }
}
