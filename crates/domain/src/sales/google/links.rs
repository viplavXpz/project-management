//! Links in an email's message: `[words](https://address)`, markdown-style. Only `http` and
//! `https` addresses; nothing else in the message is read as markup, so no other HTML can get in.
//! The message is checked after its merge codes are filled.
//!
//! The web mirrors this (`web/src/lib/sales/google/links.ts`), with the same sentences.

/// A piece of a message: words as typed, or one good link.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Piece<'a> {
    Text(&'a str),
    Link { words: &'a str, address: &'a str },
}

/// Whether an address may be linked to: `http://` or `https://`, something after it, no spaces.
pub fn is_web_address(address: &str) -> bool {
    let lower = address.to_ascii_lowercase();
    let Some(rest) = lower
        .strip_prefix("https://")
        .or_else(|| lower.strip_prefix("http://"))
    else {
        return false;
    };
    !rest.is_empty()
        && !rest.starts_with(['/', '?', '#'])
        && !scheme_twice(rest)
        && !address.chars().any(|c| c.is_whitespace() || c.is_control())
}

/// Whether what follows the scheme starts with another (`https://http://x`): the "host" then
/// ends with a colon. A `://` further on, as in `?next=https://y`, is an ordinary address.
fn scheme_twice(rest: &str) -> bool {
    rest.split(['/', '?', '#'])
        .next()
        .is_some_and(|host| host.ends_with(':'))
}

/// Something written as a link, good or not: its byte range, words and address (`None` when the
/// closing bracket is missing).
struct Found<'a> {
    start: usize,
    end: usize,
    words: &'a str,
    address: Option<&'a str>,
}

/// Every `[words](address)` on one line. Brackets inside the address are kept when they pair up.
fn find(text: &str) -> Vec<Found<'_>> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(i) = text[from..].find("](") {
        let close = from + i;
        let after = close + 2;
        let open = text[from..close]
            .rfind('[')
            .map(|o| from + o)
            .filter(|&o| !text[o + 1..close].contains([']', '\n']));
        let Some(start) = open else {
            from = after;
            continue;
        };
        let mut depth = 0usize;
        let mut end = None;
        for (j, c) in text[after..].char_indices() {
            match c {
                '\n' => break,
                '(' => depth += 1,
                ')' if depth == 0 => {
                    end = Some(after + j);
                    break;
                }
                ')' => depth -= 1,
                _ => {}
            }
        }
        let words = &text[start + 1..close];
        match end {
            Some(e) => {
                out.push(Found {
                    start,
                    end: e + 1,
                    words,
                    address: Some(text[after..e].trim()),
                });
                from = e + 1;
            }
            None => {
                out.push(Found {
                    start,
                    end: after,
                    words,
                    address: None,
                });
                from = after;
            }
        }
    }
    out
}

/// The message cut into text and good links. A link that is not good stays as text, as written.
pub fn pieces(text: &str) -> Vec<Piece<'_>> {
    let mut out = Vec::new();
    let mut last = 0;
    for f in find(text) {
        let words = f.words.trim();
        let Some(address) = f.address.filter(|a| is_web_address(a)) else {
            continue;
        };
        if words.is_empty() {
            continue;
        }
        if f.start > last {
            out.push(Piece::Text(&text[last..f.start]));
        }
        out.push(Piece::Link { words, address });
        last = f.end;
    }
    if last < text.len() {
        out.push(Piece::Text(&text[last..]));
    }
    out
}

/// The sentence for the first link that must stop the send, or `None`.
pub fn problem(text: &str) -> Option<String> {
    find(text).into_iter().find_map(|f| {
        let words = f.words.trim();
        let named = if words.is_empty() {
            "A link".to_string()
        } else {
            format!("The link “{words}”")
        };
        let Some(address) = f.address else {
            return Some(format!("{named} is missing the closing “)” after its address."));
        };
        if words.is_empty() {
            Some("A link has no words. Write them between the square brackets, or remove the link.".to_string())
        } else if address.is_empty() {
            Some(format!("{named} has no address. Add one starting with https://, or remove the link."))
        } else if !is_web_address(address) {
            Some(format!("{named} cannot be sent: its address “{address}” must be a full one starting with http:// or https://."))
        } else {
            None
        }
    })
}

/// Whether the message has at least one good link.
pub fn has_links(text: &str) -> bool {
    pieces(text).iter().any(|p| matches!(p, Piece::Link { .. }))
}

/// The message for a plain-text reader: each link as `words (address)`.
pub fn plain_text(text: &str) -> String {
    pieces(text)
        .into_iter()
        .map(|p| match p {
            Piece::Text(t) => t.to_string(),
            Piece::Link { words, address } => format!("{words} ({address})"),
        })
        .collect()
}

fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(c),
        }
    }
    out
}

/// The message as minimal HTML: everything escaped, links as `<a href>`, and every line break,
/// indent and repeated space kept as typed.
pub fn html(text: &str) -> String {
    let body: String = pieces(text)
        .into_iter()
        .map(|p| match p {
            Piece::Text(t) => escape(t),
            Piece::Link { words, address } => {
                format!("<a href=\"{}\">{}</a>", escape(address), escape(words))
            }
        })
        .collect();
    let body = body.replace("\r\n", "\n").replace('\n', "\r\n");
    format!(
        "<!DOCTYPE html>\r\n<html><body><div style=\"white-space:pre-wrap\">{body}</div></body></html>\r\n"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_are_cut_out_of_the_text() {
        assert_eq!(
            pieces("See our [portfolio](https://xperie.nz/work) today."),
            vec![
                Piece::Text("See our "),
                Piece::Link {
                    words: "portfolio",
                    address: "https://xperie.nz/work"
                },
                Piece::Text(" today."),
            ]
        );
        // Brackets that pair up are part of the address; a capital scheme is fine.
        assert_eq!(
            pieces("[a](HTTPS://x.test/A_(b))."),
            vec![
                Piece::Link {
                    words: "a",
                    address: "HTTPS://x.test/A_(b)"
                },
                Piece::Text("."),
            ]
        );
        assert_eq!(
            pieces("[1] and (2), a](b"),
            vec![Piece::Text("[1] and (2), a](b")]
        );
        assert_eq!(problem("[1] and (2), a](b"), None);
        assert!(has_links("[a](https://x.test:8080/?next=https://y.test)"));
        assert!(html("  two  spaces").contains("\">  two  spaces</div>"));
        assert!(!has_links("no link here"));
    }

    #[test]
    fn a_bad_or_empty_link_is_named_and_never_linked() {
        for (text, says) in [
            ("[x](javascript:alert(1))", "must be a full one"),
            ("[x](xperie.nz)", "must be a full one"),
            ("[x](https://)", "must be a full one"),
            ("[x](https://a b)", "must be a full one"),
            ("[x](https://http://x.test)", "must be a full one"),
            ("[x](http://HTTPS://x.test)", "must be a full one"),
            ("[x](mailto:a@b.c)", "must be a full one"),
            ("[x]({{website}})", "must be a full one"),
            ("[x]()", "has no address"),
            ("[ ](https://xperie.nz)", "has no words"),
            ("[x](https://xperie.nz", "missing the closing"),
        ] {
            let p = problem(text).unwrap_or_default();
            assert!(p.contains(says), "{text}: {p}");
            assert!(!has_links(text), "{text}");
            assert!(!html(text).contains("<a "), "{text}");
        }
        assert_eq!(
            problem("[ok](https://a.test) then [our site](ftp://b.test)").as_deref(),
            Some(
                "The link “our site” cannot be sent: its address “ftp://b.test” must be a full one starting with http:// or https://."
            )
        );
    }

    #[test]
    fn plain_text_shows_the_address_and_html_escapes_everything() {
        let text =
            "Hi <b>Anita</b> & co,\n\n[our \"best\" <work>](https://x.test/?a=1&b=\"2\")\nBye";
        assert_eq!(
            plain_text(text),
            "Hi <b>Anita</b> & co,\n\nour \"best\" <work> (https://x.test/?a=1&b=\"2\")\nBye"
        );
        let h = html(text);
        assert!(
            h.contains(
                "<div style=\"white-space:pre-wrap\">Hi &lt;b&gt;Anita&lt;/b&gt; &amp; co,\r\n\r\n"
            ),
            "{h}"
        );
        assert!(
            h.contains("<a href=\"https://x.test/?a=1&amp;b=&quot;2&quot;\">our &quot;best&quot; &lt;work&gt;</a>\r\nBye"),
            "{h}"
        );
        assert!(!h.contains("<b>"));
    }

    /// The same cases run in the web (`links.cases.test.ts`): the two validators must agree.
    #[test]
    fn the_cases_shared_with_the_web() {
        let cases: Vec<serde_json::Value> =
            serde_json::from_str(include_str!("link_cases.json")).unwrap();
        for case in cases {
            let name = case["name"].as_str().unwrap();
            let text = case["text"].as_str().unwrap();
            let links: Vec<(&str, &str)> = pieces(text)
                .into_iter()
                .filter_map(|p| match p {
                    Piece::Link { words, address } => Some((words, address)),
                    Piece::Text(_) => None,
                })
                .collect();
            let want: Vec<(&str, &str)> = case["links"]
                .as_array()
                .unwrap()
                .iter()
                .map(|l| (l[0].as_str().unwrap(), l[1].as_str().unwrap()))
                .collect();
            assert_eq!(links, want, "{name}");
            match case["problem"].as_str() {
                None => assert_eq!(problem(text), None, "{name}"),
                Some(says) => {
                    let p = problem(text).unwrap_or_default();
                    assert!(p.contains(says), "{name}: {p}");
                }
            }
        }
    }
}
