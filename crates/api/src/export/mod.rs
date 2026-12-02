//! Plan 8 H3: a project's decision history as an export (D4-D6).
//!
//! [`rows`] reads every history entry of the project the caller may see (all pages of
//! `db::history::page`, at most [`MAX_ROWS`]), oldest first, as studio users read them: client
//! people by name, studio people by name only with `people.view_artist_names` (otherwise
//! "Studio", through `routes::history::StudioNames`). Nothing else goes in: no internal dates,
//! no comments, no artist names beyond the recorder.
//!
//! [`csv_bytes`] (D5) and [`html_document`] (D6) render the same rows; [`fingerprint`] is the
//! SHA-256 of the CSV bytes, written to the audit entry and printed on the PDF.

mod csv;
mod html;

pub use csv::{csv_bytes, csv_cell};
pub use html::{html_document, html_escape};

use chrono::{DateTime, NaiveDate, Utc};
use db::history::HistoryRow;
use domain::clock::studio_tz;
use domain::history_text;
use domain::ids::{ProjectId, UserId};
use domain::on_behalf::via_phrase;
use domain::principal::{Principal, Side};
use sha2::{Digest, Sha256};
use sqlx::PgConnection;

use crate::routes::history::StudioNames;

/// The most history entries one export holds (`422 history_too_large` beyond).
pub const MAX_ROWS: usize = 5_000;
/// Entries read per page.
const PAGE: i64 = 200;

/// One history entry in the export.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportRow {
    /// The day it happened (IST): the day agreed, for a decision recorded for the client.
    pub date_ist: NaiveDate,
    /// When it was decided in the portal (IST, `HH:MM`); empty for a recorded decision, whose
    /// hour of agreement nobody knows (its recording time is under "Recorded at").
    pub time_ist: String,
    pub decision: String,
    pub item: String,
    /// The client person, "Recorded by the studio", or (for the studio's own events) the
    /// studio person as the caller may name them.
    pub decided_by: String,
    /// "In the portal", or "Recorded for the client: agreed on a call".
    pub how: String,
    pub agreed_on: Option<NaiveDate>,
    /// The recorder: named with `people.view_artist_names`, otherwise "Studio".
    pub recorded_by: Option<String>,
    /// IST, `YYYY-MM-DD HH:MM`.
    pub recorded_at: Option<String>,
    pub note: Option<String>,
}

/// The export's header block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportHeader {
    pub code: String,
    pub name: String,
    pub company: String,
    pub exported_by: String,
    /// IST, `YYYY-MM-DD HH:MM`.
    pub exported_at_ist: String,
    pub rows: usize,
}

/// An instant in IST as `YYYY-MM-DD HH:MM`.
pub fn ist_minute(t: DateTime<Utc>) -> String {
    t.with_timezone(&studio_tz())
        .format("%Y-%m-%d %H:%M")
        .to_string()
}

/// An instant's IST day as `YYYYMMDD` (file names).
pub fn ist_compact_day(t: DateTime<Utc>) -> String {
    t.with_timezone(&studio_tz()).format("%Y%m%d").to_string()
}

/// Lowercase hex SHA-256 of the CSV bytes.
pub fn fingerprint(csv: &[u8]) -> String {
    Sha256::digest(csv)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// `{project name}-decision-history-{YYYYMMDD}.{ext}`, never the hidden project code: ASCII only
/// (letters, digits, `-` and `_` of the name; every run of anything else becomes one `-`).
pub fn file_name(project: &str, now: DateTime<Utc>, ext: &str) -> String {
    let mut safe = String::new();
    for c in project.chars() {
        if c.is_ascii_alphanumeric() || c == '_' {
            safe.push(c);
        } else if !safe.ends_with('-') {
            safe.push('-');
        }
    }
    let safe = safe.trim_matches('-');
    let safe = if safe.is_empty() { "project" } else { safe };
    format!("{safe}-decision-history-{}.{ext}", ist_compact_day(now))
}

/// Every history entry of `project` the caller may see, oldest first. `Err("history_too_large")`
/// beyond [`MAX_ROWS`]. Run inside the caller's `with_user` transaction, after the capability
/// check; the caller must have checked that the project is visible.
pub async fn rows(
    c: &mut PgConnection,
    caller: &Principal,
    project: ProjectId,
) -> Result<Result<Vec<ExportRow>, &'static str>, sqlx::Error> {
    let mut all: Vec<HistoryRow> = Vec::new();
    let mut before = None;
    loop {
        // Plan 6 contract C6-1: called, never edited.
        let Some(page) = db::history::page(c, project, PAGE, before).await? else {
            break;
        };
        let short = (page.len() as i64) < PAGE;
        before = page.last().map(|r| r.id);
        all.extend(page);
        if all.len() > MAX_ROWS {
            return Ok(Err("history_too_large"));
        }
        if short {
            break;
        }
    }
    all.reverse();
    let mut ids: Vec<UserId> = Vec::new();
    for r in &all {
        if r.actor_side == Side::Studio {
            ids.extend(r.actor);
        }
        ids.extend(r.on_behalf.as_ref().map(|o| o.recorded_by));
    }
    let names = StudioNames::load(c, caller, project, ids).await?;
    Ok(Ok(all.into_iter().map(|r| export_row(r, &names)).collect()))
}

fn export_row(r: HistoryRow, names: &StudioNames) -> ExportRow {
    let kind = r.kind.as_str();
    let decision = history_text::line(kind, &r.facts);
    let item = history_text::item(kind, &r.facts);
    match r.on_behalf {
        Some(ob) => ExportRow {
            date_ist: r.happened_on,
            time_ist: String::new(),
            decision,
            item,
            decided_by: "Recorded by the studio".to_string(),
            how: format!("Recorded for the client: agreed {}", via_phrase(ob.via)),
            agreed_on: Some(ob.agreed_on),
            recorded_by: Some(names.person(ob.recorded_by).name),
            recorded_at: Some(ist_minute(ob.recorded_at)),
            note: Some(ob.note),
        },
        None => {
            let decided_by = match (r.actor_side, r.actor) {
                (Side::Client, _) => r
                    .facts
                    .get("actor_name")
                    .and_then(|n| n.as_str())
                    .unwrap_or("Client")
                    .to_string(),
                (Side::Studio, Some(user)) => names.person(user).name,
                (Side::Studio, None) => crate::routes::history::STUDIO.to_string(),
            };
            ExportRow {
                date_ist: r.happened_on,
                time_ist: r.at.with_timezone(&studio_tz()).format("%H:%M").to_string(),
                decision,
                item,
                decided_by,
                how: "In the portal".to_string(),
                agreed_on: None,
                recorded_by: None,
                recorded_at: None,
                note: None,
            }
        }
    }
}

/// The header of an export of `project` by the caller, read in the caller's transaction.
/// `None` when the project is not visible.
pub async fn header(
    c: &mut PgConnection,
    caller: &Principal,
    project: ProjectId,
    rows: usize,
    now: DateTime<Utc>,
) -> Result<Option<ExportHeader>, sqlx::Error> {
    let row: Option<(String, String, String)> = sqlx::query_as(
        "select p.code, p.name, c.name from app.projects p \
         join app.client_companies c on c.id = p.client_company_id \
         where p.id = $1",
    )
    .bind(project.as_uuid())
    .fetch_optional(&mut *c)
    .await?;
    let Some((code, name, company)) = row else {
        return Ok(None);
    };
    let me = db::tasks::display_names(c, &[caller.user_id.as_uuid()]).await?;
    let exported_by = me
        .get(&caller.user_id.as_uuid())
        .cloned()
        .unwrap_or_else(|| crate::routes::history::STUDIO.to_string());
    Ok(Some(ExportHeader {
        code,
        name,
        company,
        exported_by,
        exported_at_ist: ist_minute(now),
        rows,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn file_names_are_ascii_from_the_project_name() {
        let now = Utc.with_ymd_and_hms(2026, 12, 1, 20, 0, 0).unwrap(); // 2 Dec in IST
        assert_eq!(
            file_name("Tove tea jar stills", now, "csv"),
            "Tove-tea-jar-stills-decision-history-20261202.csv"
        );
        assert_eq!(
            file_name("Ré/../x\"y", now, "pdf"),
            "R-x-y-decision-history-20261202.pdf"
        );
        assert_eq!(
            file_name("東京", now, "csv"),
            "project-decision-history-20261202.csv"
        );
    }

    #[test]
    fn fingerprint_is_lowercase_hex_sha256() {
        assert_eq!(
            fingerprint(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
