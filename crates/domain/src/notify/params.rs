//! WhatsApp template parameters (D31): Meta rejects parameters with newlines, tabs or more than
//! four consecutive spaces, so every parameter is cleaned before a send.

/// The most characters a cleaned parameter keeps (the last one is "…" when cut).
pub const WA_PARAM_MAX: usize = 300;

/// Newlines and tabs become spaces, runs of more than 3 spaces shrink to 3, the ends are
/// trimmed, and text longer than [`WA_PARAM_MAX`] characters is cut to that length ending in
/// "…". Other characters (emoji included) are kept.
pub fn wa_param(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut spaces = 0usize;
    for c in text.chars() {
        let c = if matches!(c, '\n' | '\r' | '\t') || c.is_whitespace() {
            ' '
        } else {
            c
        };
        if c == ' ' {
            spaces += 1;
            if spaces > 3 {
                continue;
            }
        } else {
            spaces = 0;
        }
        out.push(c);
    }
    let trimmed = out.trim();
    if trimmed.chars().count() <= WA_PARAM_MAX {
        return trimmed.to_string();
    }
    let mut cut: String = trimmed.chars().take(WA_PARAM_MAX - 1).collect();
    cut.truncate(cut.trim_end().len());
    cut.push('…');
    cut
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wa_param_cleans() {
        assert_eq!(wa_param("line one\nline two"), "line one line two");
        assert_eq!(wa_param("a\r\nb"), "a  b");
        assert_eq!(wa_param("tab\there"), "tab here");
        assert_eq!(wa_param("five     spaces"), "five   spaces");
        assert_eq!(wa_param("  padded  "), "padded");
        assert_eq!(wa_param("\n\n"), "");
        assert_eq!(wa_param("Lighting 🎬 V3"), "Lighting 🎬 V3");

        let exact = "x".repeat(WA_PARAM_MAX);
        assert_eq!(wa_param(&exact), exact);
        let long = "y".repeat(WA_PARAM_MAX + 1);
        let cut = wa_param(&long);
        assert_eq!(cut.chars().count(), WA_PARAM_MAX);
        assert!(cut.ends_with('…'));
        assert_eq!(cut.chars().filter(|c| *c == 'y').count(), WA_PARAM_MAX - 1);
        // Emoji count as one character each and are never split.
        let emoji = "🎬".repeat(WA_PARAM_MAX + 5);
        let cut = wa_param(&emoji);
        assert_eq!(cut.chars().count(), WA_PARAM_MAX);
        assert!(cut.ends_with('…'));
    }
}
