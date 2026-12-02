//! Rules for free text people type that other people then read (review S-10).

/// The most characters a person's display name may have.
pub const DISPLAY_NAME_MAX_CHARS: usize = 200;

/// Characters that reorder or hide text without being visible: bidirectional embeddings,
/// overrides and isolates, directional marks, and zero-width characters. A name containing one
/// can render as something other than what it is (in the app and in emails). The line and
/// paragraph separators (U+2028, U+2029) break a line like a newline without being control
/// characters (review S3-7).
fn is_invisible_or_bidi(c: char) -> bool {
    matches!(
        c,
        '\u{061C}'
            | '\u{200B}'..='\u{200F}'
            | '\u{2028}'..='\u{202E}'
            | '\u{2060}'..='\u{2064}'
            | '\u{2066}'..='\u{2069}'
            | '\u{FEFF}'
    )
}

/// Whether one line of text people read contains something that does not belong there:
/// control characters (newlines included), line or paragraph separators, or invisible and
/// bidirectional controls.
pub fn has_hidden_or_control(text: &str) -> bool {
    text.chars()
        .any(|c| c.is_control() || is_invisible_or_bidi(c))
}

/// The text in compatibility-normalised form (NFKC): an accent spelled with a combining mark
/// equals the precomposed letter, a full-width `Ｅ` is `E` (FUZZ-10). Names that must stay unique
/// are stored in this form.
pub fn nfkc(text: &str) -> String {
    use unicode_normalization::UnicodeNormalization;
    text.nfkc().collect()
}

/// Bidirectional overrides, embeddings and isolates: text that reorders what follows it, so
/// "gpj.exe" can read as "exe.jpg" (FUZZ-3).
pub fn is_bidi_override(c: char) -> bool {
    matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

/// Whether a character may appear in multi-line text people read (comments, notes, reasons):
/// letters, marks and symbols, newline and tab; no other control and no bidi override
/// (FUZZ-3, FUZZ-4: one rule for every multi-line field).
pub fn multiline_char_ok(c: char) -> bool {
    c == '\n' || c == '\t' || (!c.is_control() && !is_bidi_override(c))
}

/// Line endings as `\n`: `\r\n` and a lone `\r` both become a newline (FUZZ-4).
pub fn normalise_newlines(raw: &str) -> String {
    raw.replace("\r\n", "\n").replace('\r', "\n")
}

/// Dots that mail clients and browsers may read as `.` in a link: the ideographic and
/// full-width full stops (review S3-7).
fn is_dot(c: char) -> bool {
    matches!(c, '.' | '\u{3002}' | '\u{FF0E}' | '\u{FF61}')
}

/// Whether the text looks like it carries a link: a scheme (`://`), `www.`, or a word directly
/// followed by `.` and two or more letters (`evil.com`, `a@b.io`). Names with initials
/// ("J. Smith", "St. John") stay valid: there the dot is followed by a space.
fn looks_like_url(text: &str) -> bool {
    let lower: String = text
        .to_lowercase()
        .chars()
        .map(|c| if is_dot(c) { '.' } else { c })
        .collect();
    if lower.contains("://") || lower.contains("www.") {
        return true;
    }
    let chars: Vec<char> = lower.chars().collect();
    chars.iter().enumerate().any(|(i, &c)| {
        c == '.'
            && i > 0
            && chars[i - 1].is_alphanumeric()
            && chars[i + 1..]
                .iter()
                .take_while(|c| c.is_ascii_alphabetic())
                .count()
                >= 2
    })
}

/// The trimmed display name, or `None` when it is empty, too long, or contains control
/// characters (newlines included), invisible or bidirectional controls, or a link.
pub fn clean_display_name(raw: &str) -> Option<String> {
    let name = raw.trim();
    if name.is_empty()
        || name.chars().count() > DISPLAY_NAME_MAX_CHARS
        || has_hidden_or_control(name)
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
        for ok in [
            "J. Smith",
            "St. John",
            "Anne-Marie O'Neil",
            "李小龙",
            "Dr. A. B. Rao",
            "José",
        ] {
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
            "Riya\u{2028}Click here",
            "Riya\u{2029}Shah",
        ] {
            assert_eq!(clean_display_name(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn multiline_rule_is_one_rule() {
        assert_eq!(normalise_newlines("a\r\nb\rc\nd"), "a\nb\nc\nd");
        for ok in ['a', '\n', '\t', '\u{200D}', '\u{200F}', '\u{1F600}'] {
            assert!(multiline_char_ok(ok), "{ok:?}");
        }
        for bad in [
            '\0', '\r', '\u{1B}', '\u{202A}', '\u{202E}', '\u{2066}', '\u{2069}',
        ] {
            assert!(!multiline_char_ok(bad), "{bad:?}");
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
            "Riya evil\u{3002}com",
            "Riya evil\u{FF0E}com",
            "Riya evil\u{FF61}io",
        ] {
            assert_eq!(clean_display_name(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn empty_and_too_long_are_refused() {
        assert_eq!(clean_display_name("   "), None);
        assert_eq!(
            clean_display_name(&"a".repeat(DISPLAY_NAME_MAX_CHARS + 1)),
            None
        );
        assert!(clean_display_name(&"a".repeat(DISPLAY_NAME_MAX_CHARS)).is_some());
    }
}
