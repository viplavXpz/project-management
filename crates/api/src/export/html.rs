//! D6: the export as a self-contained HTML document for the render service to print: inline
//! CSS, no scripts, no URLs (the service also runs it with JavaScript off and every request
//! aborted). Every value goes through [`html_escape`], the one escaping function. The print
//! layout is A4 landscape with the table header repeated on every page; the service adds
//! "Page n of m" in the footer.

use super::csv::COLUMNS;
use super::{ExportHeader, ExportRow};

/// Escape text for an HTML element or a quoted attribute.
pub fn html_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            // Control characters other than newlines and tabs never belong in a printed cell.
            c if c.is_control() && c != '\n' && c != '\t' => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

const STYLE: &str = "\
@page { size: A4 landscape; margin: 14mm 10mm 16mm 10mm; }
* { box-sizing: border-box; }
body { font-family: 'Liberation Sans', Arial, Helvetica, sans-serif; font-size: 9pt; color: #111; margin: 0; }
h1 { font-size: 15pt; margin: 0 0 4mm 0; }
dl.head { display: grid; grid-template-columns: max-content 1fr; gap: 1mm 6mm; margin: 0 0 5mm 0; }
dl.head dt { font-weight: 700; }
dl.head dd { margin: 0; overflow-wrap: anywhere; }
.fingerprint { font-family: 'Liberation Mono', 'Courier New', monospace; font-size: 8pt; }
table { width: 100%; border-collapse: collapse; table-layout: fixed; }
thead { display: table-header-group; }
tr { page-break-inside: avoid; break-inside: avoid; }
th, td { border: 0.4pt solid #888; padding: 1.2mm 1.5mm; text-align: left; vertical-align: top;
         overflow-wrap: anywhere; white-space: pre-wrap; }
th { background: #eee; font-weight: 700; }
col.date { width: 8%; } col.time { width: 5%; } col.decision { width: 20%; } col.item { width: 10%; }
col.by { width: 9%; } col.how { width: 11%; } col.agreed { width: 7%; } col.recorder { width: 8%; }
col.recorded { width: 8%; } col.note { width: 14%; }
p.empty { font-style: italic; }
";

fn opt<T: ToString>(v: &Option<T>) -> String {
    v.as_ref().map(ToString::to_string).unwrap_or_default()
}

/// The whole document.
pub fn html_document(h: &ExportHeader, rows: &[ExportRow], fingerprint: &str) -> String {
    let e = html_escape;
    let mut out = String::with_capacity(2048 + rows.len() * 400);
    out.push_str("<!doctype html>\n<html lang=\"en\"><head><meta charset=\"utf-8\">");
    out.push_str(&format!(
        "<title>Decision history · {} · {}</title>",
        e(&h.code),
        e(&h.name)
    ));
    out.push_str(&format!("<style>{STYLE}</style></head><body>"));
    out.push_str("<h1>Decision history</h1><dl class=\"head\">");
    for (k, v) in [
        ("Project", format!("{} · {}", h.code, h.name)),
        ("Client", h.company.clone()),
        (
            "Exported by",
            format!("{} on {} IST", h.exported_by, h.exported_at_ist),
        ),
        ("Entries", h.rows.to_string()),
    ] {
        out.push_str(&format!("<dt>{}</dt><dd>{}</dd>", e(k), e(&v)));
    }
    out.push_str(&format!(
        "<dt>Fingerprint</dt><dd><span class=\"fingerprint\">{}</span><br>SHA-256 of this export's CSV; the audit log keeps the same value.</dd></dl>",
        e(fingerprint)
    ));
    if rows.is_empty() {
        out.push_str("<p class=\"empty\">Nothing has been decided yet.</p>");
    } else {
        out.push_str(
            "<table><colgroup><col class=\"date\"><col class=\"time\"><col class=\"decision\">\
             <col class=\"item\"><col class=\"by\"><col class=\"how\"><col class=\"agreed\">\
             <col class=\"recorder\"><col class=\"recorded\"><col class=\"note\"></colgroup><thead><tr>",
        );
        for c in COLUMNS {
            out.push_str(&format!("<th scope=\"col\">{}</th>", e(c)));
        }
        out.push_str("</tr></thead><tbody>");
        for r in rows {
            out.push_str("<tr>");
            for cell in [
                r.date_ist.to_string(),
                r.time_ist.clone(),
                r.decision.clone(),
                r.item.clone(),
                r.decided_by.clone(),
                r.how.clone(),
                opt(&r.agreed_on),
                opt(&r.recorded_by),
                opt(&r.recorded_at),
                opt(&r.note),
            ] {
                out.push_str(&format!("<td>{}</td>", e(&cell)));
            }
            out.push_str("</tr>");
        }
        out.push_str("</tbody></table>");
    }
    out.push_str("</body></html>\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_markup_quotes_and_controls() {
        assert_eq!(
            html_escape("</td><script>x</script>\"'&<"),
            "&lt;/td&gt;&lt;script&gt;x&lt;/script&gt;&quot;&#39;&amp;&lt;"
        );
        assert_eq!(html_escape("a\u{0}b\u{7}c"), "a b c");
        assert_eq!(html_escape("line\nnext"), "line\nnext");
    }
}
