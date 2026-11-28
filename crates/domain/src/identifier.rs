/// A login/contact identifier in canonical form.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Identifier {
    Email(String),
    Phone(String),
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum IdentifierError {
    #[error("not a valid email address or phone number")]
    Invalid,
}

/// Normalise raw user input to a canonical email (trimmed, lowercased) or an
/// E.164 phone number parsed against `default_region` (e.g. "IN").
pub fn normalise_identifier(
    raw: &str,
    default_region: &str,
) -> Result<Identifier, IdentifierError> {
    let raw = raw.trim();
    if raw.contains('@') {
        return normalise_email(raw);
    }
    let region: phonenumber::country::Id = default_region
        .parse()
        .map_err(|_| IdentifierError::Invalid)?;
    let number = phonenumber::parse(Some(region), raw).map_err(|_| IdentifierError::Invalid)?;
    if !phonenumber::is_valid(&number) {
        return Err(IdentifierError::Invalid);
    }
    Ok(Identifier::Phone(
        number.format().mode(phonenumber::Mode::E164).to_string(),
    ))
}

fn normalise_email(raw: &str) -> Result<Identifier, IdentifierError> {
    let email = raw.to_lowercase();
    let Some((local, domain)) = email.split_once('@') else {
        return Err(IdentifierError::Invalid);
    };
    let domain_ok = domain.contains('.') && domain.split('.').all(|label| !label.is_empty());
    if local.is_empty()
        || !domain_ok
        || domain.contains('@')
        || email.chars().any(char::is_whitespace)
    {
        return Err(IdentifierError::Invalid);
    }
    Ok(Identifier::Email(email))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn phone(s: &str) -> Result<Identifier, IdentifierError> {
        normalise_identifier(s, "IN")
    }

    #[test]
    fn email_trim_and_lowercase() {
        assert_eq!(
            phone("  Riya@Kestrel.COM ").expect("valid"),
            Identifier::Email("riya@kestrel.com".into())
        );
    }

    #[test]
    fn indian_phone_formats_match() {
        for raw in ["98765 43210", "+91-98765-43210", "09876543210"] {
            assert_eq!(
                phone(raw).expect("valid"),
                Identifier::Phone("+919876543210".into()),
                "{raw}"
            );
        }
    }

    #[test]
    fn garbage_rejected() {
        assert!(phone("hello").is_err());
    }

    #[test]
    fn malformed_emails_rejected() {
        for raw in ["a b@kestrel.com", "riya@", "@kestrel.com", "riya@kestrel"] {
            assert!(phone(raw).is_err(), "{raw}");
        }
    }

    #[test]
    fn invalid_length_phone_rejected() {
        assert!(phone("12345").is_err());
        assert!(phone("+91 98765 432").is_err());
    }
}
