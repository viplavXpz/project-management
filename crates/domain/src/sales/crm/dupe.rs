//! "This person already exists" keys (design §5): the email in lower case and each number in
//! E.164. Two creates with a key in common are serialised by an advisory lock on it.

/// Keys of a person: `email:<lower case>` and `phone:<e164>`, sorted and without repeats (so
/// two callers locking them in order cannot deadlock). Blank values are skipped.
pub fn key(email: Option<&str>, phones: &[String]) -> Vec<String> {
    let mut keys: Vec<String> = Vec::new();
    if let Some(e) = email
        .map(|e| e.trim().to_lowercase())
        .filter(|e| !e.is_empty())
    {
        keys.push(format!("email:{e}"));
    }
    keys.extend(
        phones
            .iter()
            .map(|p| p.trim())
            .filter(|p| !p.is_empty())
            .map(|p| format!("phone:{p}")),
    );
    keys.sort();
    keys.dedup();
    keys
}

/// The key of a company name: lower case, words separated by single spaces.
pub fn company_key(name: &str) -> String {
    format!(
        "company:{}",
        name.split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn email_is_lower_cased_and_numbers_stay_e164() {
        let k = key(
            Some(" Anita@Brightleaf.EXAMPLE "),
            &["+919876501234".into(), "+919876501234".into()],
        );
        assert_eq!(k, ["email:anita@brightleaf.example", "phone:+919876501234"]);
    }

    #[test]
    fn blank_values_are_skipped() {
        assert!(key(Some("  "), &["".into()]).is_empty());
        assert!(key(None, &[]).is_empty());
    }

    #[test]
    fn company_names_ignore_case_and_spacing() {
        assert_eq!(
            company_key("  Brightleaf   Appliances "),
            "company:brightleaf appliances"
        );
    }
}
