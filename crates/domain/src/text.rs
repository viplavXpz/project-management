//! Rules for free text people type that other people then read (review S-10).

/// The most characters a person's display name may have.
pub const DISPLAY_NAME_MAX_CHARS: usize = 200;

/// Characters that reorder or hide text without being visible: bidirectional embeddings,
/// overrides and isolates, directional marks, and zero-width characters. A name containing one
/// can render as something other than what it is (in the app and in emails).
fn is_invisible_or_bidi(c: char) -> bool {
    matches!(
        c,
        '\u{061C}'
            | '\u{200B}'..='\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{2064}'
            | '\u{2066}'..='\u{2069}'
            | '\u{FEFF}'
    )
}

/// Whether the text looks like it carries a link: a scheme (`://`), `www.`, or a word directly
/// followed by `.` and two or more letters (`evil.com`, `a@b.io`). Names with initials
/// ("J. Smith", "St. John") stay valid: there the dot is followed by a space.
fn looks_like_url(text: &str) -> bool {
    let lower = text.to_lowercase();
    if lower.contains("://") || lower.contains("www.") {
        return true;
    }
    let chars: Vec<char> = lower.chars().collect();
    chars.iter().enumerate().any(|(i, &c)| {
        c == '.'
            && i > 0
            && chars[i - 1].is_alphanumeric()
            && chars[i + 1..].iter().take_while(|c| c.is_ascii_alphabetic()).count() >= 2
    })
}

/// The trimmed display name, or `None` when it is empty, too long, or contains control
/// characters (newlines included), invisible or bidirectional controls, or a link.
pub fn clean_display_name(raw: &str) -> Option<String> {
    let name = raw.trim();
    if name.is_empty()
        || name.chars().count() > DISPLAY_NAME_MAX_CHARS
        || name.chars().any(|c| c.is_control() || is_invisible_or_bidi(c))
        || looks_like_url(name)
    {
        return None;
    }
    Some(name.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordinary_names_pass_trimmed() {
        assert_eq!(clean_display_name("  Riya Shah "), Some("Riya Shah".into()));
        for ok in ["J. Smith", "St. John", "Anne-Marie O'Neil", "李小龙", "Dr. A. B. Rao", "José"] {
            assert!(clean_display_name(ok).is_some(), "{ok}");
        }
    }

    #[test]
    fn control_and_bidi_characters_are_refused() {
        for bad in [
            "Riya\nShah",
            "Riya\r\nClick here",
            "Riya\tShah",
            "Riya\0",
            "Riya\u{202E}moc.live",
            "Riya\u{2066}x\u{2069}",
            "Ri\u{200B}ya",
            "Riya\u{200F}",
            "\u{FEFF}Riya",
        ] {
            assert_eq!(clean_display_name(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn links_are_refused() {
        for bad in [
            "http://evil.example",
            "Visit https://x",
            "www.evil",
            "Riya evil.com",
            "riya@kestrel.com",
            "Pay at bit.ly now",
        ] {
            assert_eq!(clean_display_name(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn empty_and_too_long_are_refused() {
        assert_eq!(clean_display_name("   "), None);
        assert_eq!(clean_display_name(&"a".repeat(DISPLAY_NAME_MAX_CHARS + 1)), None);
        assert!(clean_display_name(&"a".repeat(DISPLAY_NAME_MAX_CHARS)).is_some());
    }
}
