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
    // Digits and the usual separators only: a letter would be a vanity number or an extension
    // ("x123"), which the E.164 form cannot carry and used to be dropped silently (FUZZ-24).
    if !raw
        .chars()
        .all(|c| c.is_ascii_digit() || matches!(c, '+' | ' ' | '-' | '(' | ')' | '.'))
    {
        return Err(IdentifierError::Invalid);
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

/// Longest whole address, local part and domain label RFC 5321 allows.
const MAX_EMAIL: usize = 254;
const MAX_LOCAL: usize = 64;
const MAX_LABEL: usize = 63;

/// A strict, practical email check (FUZZ-2): ASCII only, one `@`, a dot-atom local part (no
/// quotes, comments, angle brackets, `;` or `,`), a hostname domain of at least two labels with
/// an alphabetic top level (so no IP literals), and the RFC length limits. Anything the studio
/// could not really mail is refused here, before an invitation is sent or a code is requested.
fn normalise_email(raw: &str) -> Result<Identifier, IdentifierError> {
    let email = raw.to_ascii_lowercase();
    if !email.is_ascii() || email.len() > MAX_EMAIL {
        return Err(IdentifierError::Invalid);
    }
    let Some((local, domain)) = email.split_once('@') else {
        return Err(IdentifierError::Invalid);
    };
    if !local_ok(local) || !domain_ok(domain) {
        return Err(IdentifierError::Invalid);
    }
    Ok(Identifier::Email(email))
}

fn local_ok(local: &str) -> bool {
    !local.is_empty()
        && local.len() <= MAX_LOCAL
        && !local.starts_with('.')
        && !local.ends_with('.')
        && !local.contains("..")
        && local
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+/=?^_`{|}~.-".contains(&b))
}

fn domain_ok(domain: &str) -> bool {
    let labels: Vec<&str> = domain.split('.').collect();
    if labels.len() < 2 {
        return false;
    }
    let label_ok = |l: &str| {
        !l.is_empty()
            && l.len() <= MAX_LABEL
            && !l.starts_with('-')
            && !l.ends_with('-')
            && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
    };
    let tld = labels[labels.len() - 1];
    labels.iter().all(|l| label_ok(l))
        && tld.len() >= 2
        && tld.bytes().all(|b| b.is_ascii_alphabetic())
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

    /// FUZZ-2: the addresses the old normaliser let through, and ordinary ones that must pass.
    #[test]
    fn email_table() {
        let long_local = format!("{}@kestrel.com", "a".repeat(65));
        let ok_local = format!("{}@kestrel.com", "a".repeat(64));
        let long_label = format!("a@{}.com", "b".repeat(64));
        let long_all = format!("a@{}.com", vec!["b".repeat(60); 5].join("."));
        let bad: Vec<&str> = vec![
            "<a@b.co>",
            "a@b.co;",
            "a@b.co,",
            "a@b.co>",
            "a@\u{200b}b.co",
            "\u{200b}a@b.co",
            "a@b.co\u{200b}",
            "a@[127.0.0.1]",
            "a@127.0.0.1",
            "a@b.123",
            ".a@b.co",
            "a.@b.co",
            "a..b@b.co",
            "a@.b.co",
            "a@b..co",
            "a@b.co.",
            "a@-b.co",
            "a@b-.co",
            "\"a b\"@b.co",
            "\"a\"@b.co",
            "a(c)@b.co",
            "a@b(c).co",
            "a@b.c",
            "a@@b.co",
            "a@b@c.co",
            "a@b_c.co",
            "\u{ff41}@b.co",
            "a@\u{ff42}.co",
            "a@b\u{fe0f}.co",
            "a@m\u{fc}nchen.de",
            "a\u{200e}@b.co",
            "a\nb@b.co",
            "a\tb@b.co",
            &long_local,
            &long_label,
            &long_all,
        ];
        for raw in bad {
            assert!(phone(raw).is_err(), "should be refused: {raw:?}");
        }
        for (raw, want) in [
            ("riya@kestrel.com", "riya@kestrel.com"),
            (
                "Riya.Sharma+tag@Mail.Kestrel.Co.UK",
                "riya.sharma+tag@mail.kestrel.co.uk",
            ),
            ("o'brien@kestrel.io", "o'brien@kestrel.io"),
            ("a-b_c@x-y.org", "a-b_c@x-y.org"),
            (ok_local.as_str(), ok_local.as_str()),
        ] {
            assert_eq!(
                phone(raw).expect(raw),
                Identifier::Email(want.into()),
                "{raw}"
            );
        }
    }

    /// FUZZ-24: an extension or vanity letters would be dropped silently; refuse them.
    #[test]
    fn phone_with_extension_or_letters_rejected() {
        for raw in [
            "98765 43210 x12",
            "98765 43210 ext 5",
            "98765 43210;ext=5",
            "1-800-FLOWERS",
            "98765 43210#1",
        ] {
            assert!(phone(raw).is_err(), "{raw}");
        }
    }
}
