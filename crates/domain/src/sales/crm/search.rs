//! Search text of the People and Companies lists.

/// Most characters of a query that count.
pub const MAX_QUERY_CHARS: usize = 100;
/// Most words of a query that count.
pub const MAX_TERMS: usize = 5;

/// The words of a query, lower-cased and ready for `like ... escape '\'`: `%`, `_` and `\` are
/// escaped, a query longer than [`MAX_QUERY_CHARS`] is cut, and only the first [`MAX_TERMS`] words
/// are kept. Quotes need no care here: every term is a bound parameter.
///
/// A query that is a phone number written with spaces ("+91 98765 00002") is one term, the spaces
/// taken out, so it matches the stored number as Find does (review 9.7).
pub fn terms(q: &str) -> Vec<String> {
    let cut: String = q.chars().take(MAX_QUERY_CHARS).collect();
    if cut.split_whitespace().count() > 1 {
        let compact: String = cut.chars().filter(|c| !c.is_whitespace()).collect();
        if phone_digits(&compact).is_some() {
            return vec![compact];
        }
    }
    cut.split_whitespace()
        .filter(|w| !w.chars().all(|c| c.is_control()))
        .take(MAX_TERMS)
        .map(|w| {
            let mut out = String::with_capacity(w.len());
            for c in w.chars().filter(|c| !c.is_control()) {
                if matches!(c, '%' | '_' | '\\') {
                    out.push('\\');
                }
                out.extend(c.to_lowercase());
            }
            out
        })
        .filter(|t| !t.is_empty())
        .collect()
}

/// The digits of a term when it can be part of a phone number (at least three digits, nothing but
/// digits, `+`, `-`, `(`, `)`, `.`), else `None`. Matched against stored E.164 numbers.
pub fn phone_digits(term: &str) -> Option<String> {
    let unescaped = term.replace('\\', "");
    if unescaped
        .chars()
        .all(|c| c.is_ascii_digit() || matches!(c, '+' | '-' | '(' | ')' | '.'))
    {
        let digits: String = unescaped.chars().filter(|c| c.is_ascii_digit()).collect();
        (digits.len() >= 3).then_some(digits)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_spaced_phone_number_is_one_term() {
        assert_eq!(terms("+91 98765 00002"), ["+919876500002"]);
        assert_eq!(terms("98765 00002"), ["9876500002"]);
        assert_eq!(terms("Anita 98765"), ["anita", "98765"]);
    }

    #[test]
    fn terms_split_and_lowercase() {
        assert_eq!(terms("  Anita   rao "), ["anita", "rao"]);
        assert!(terms("   ").is_empty());
    }

    #[test]
    fn a_long_query_is_cut_to_a_hundred_characters() {
        let q = "a".repeat(300);
        let t = terms(&q);
        assert_eq!(t.len(), 1);
        assert_eq!(t[0].chars().count(), 100);
    }

    #[test]
    fn like_wildcards_are_escaped() {
        assert_eq!(terms("100%_x"), ["100\\%\\_x"]);
        assert_eq!(terms(r"a\b"), [r"a\\b"]);
        assert_eq!(terms("o'brien \"x\""), ["o'brien", "\"x\""]);
    }

    #[test]
    fn at_most_five_words() {
        assert_eq!(terms("a b c d e f g").len(), 5);
    }

    #[test]
    fn numbers_search_phones() {
        assert_eq!(phone_digits("98765").as_deref(), Some("98765"));
        assert_eq!(phone_digits("+91-98765").as_deref(), Some("9198765"));
        assert_eq!(phone_digits("98"), None);
        assert_eq!(phone_digits("anita"), None);
        assert_eq!(phone_digits("a98765"), None);
    }
}
