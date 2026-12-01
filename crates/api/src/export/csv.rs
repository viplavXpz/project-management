//! D5: the export as CSV. UTF-8 with a BOM (Excel), RFC 4180 quoting (every cell quoted, `"`
//! doubled), CRLF line ends. A cell that starts with `=`, `+`, `-`, `@`, TAB, CR or LF gets a
//! leading `'` so a spreadsheet never runs it as a formula. The header block comes first, as
//! two-cell rows padded to the table's width, then an empty row, then the table.

use super::{ExportHeader, ExportRow};

/// The table's columns.
pub const COLUMNS: [&str; 10] = [
    "Date (IST)",
    "Time (IST)",
    "Decision",
    "Item",
    "Decided by",
    "How",
    "Agreed on",
    "Recorded by",
    "Recorded at (IST)",
    "Note",
];

/// One cell, neutralised and quoted.
pub fn csv_cell(value: &str) -> String {
    let risky = value
        .chars()
        .next()
        .is_some_and(|c| matches!(c, '=' | '+' | '-' | '@' | '\t' | '\r' | '\n'));
    let mut out = String::with_capacity(value.len() + 3);
    out.push('"');
    if risky {
        out.push('\'');
    }
    for c in value.chars() {
        if c == '"' {
            out.push('"');
        }
        out.push(c);
    }
    out.push('"');
    out
}

fn line(out: &mut Vec<u8>, cells: &[String]) {
    let mut padded: Vec<String> = cells.iter().map(|c| csv_cell(c)).collect();
    while padded.len() < COLUMNS.len() {
        padded.push(csv_cell(""));
    }
    out.extend_from_slice(padded.join(",").as_bytes());
    out.extend_from_slice(b"\r\n");
}

fn opt<T: ToString>(v: &Option<T>) -> String {
    v.as_ref().map(ToString::to_string).unwrap_or_default()
}

/// The whole file.
pub fn csv_bytes(h: &ExportHeader, rows: &[ExportRow]) -> Vec<u8> {
    let mut out = Vec::with_capacity(256 + rows.len() * 200);
    out.extend_from_slice("\u{feff}".as_bytes());
    let kv = |k: &str, v: String| vec![k.to_string(), v];
    line(&mut out, &kv("Decision history", String::new()));
    line(&mut out, &kv("Project", format!("{} · {}", h.code, h.name)));
    line(&mut out, &kv("Client", h.company.clone()));
    line(
        &mut out,
        &kv(
            "Exported by",
            format!("{} on {} IST", h.exported_by, h.exported_at_ist),
        ),
    );
    line(&mut out, &kv("Entries", h.rows.to_string()));
    line(&mut out, &[]);
    line(
        &mut out,
        &COLUMNS.iter().map(|c| c.to_string()).collect::<Vec<_>>(),
    );
    for r in rows {
        line(
            &mut out,
            &[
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
            ],
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cells_are_quoted_and_formulas_neutralised() {
        assert_eq!(csv_cell("plain"), "\"plain\"");
        assert_eq!(csv_cell("say \"hi\", ok"), "\"say \"\"hi\"\", ok\"");
        assert_eq!(csv_cell("=HYPERLINK(\"x\")"), "\"'=HYPERLINK(\"\"x\"\")\"");
        for lead in ["+1", "-1", "@SUM(A1)", "\tx", "\rx", "\nx"] {
            assert!(csv_cell(lead).starts_with("\"'"), "{lead:?}");
        }
        assert_eq!(csv_cell("a=b"), "\"a=b\"");
        assert_eq!(csv_cell(""), "\"\"");
    }
}
