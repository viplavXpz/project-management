//! Imports and lists. Owner: lane F. Path prefixes: `/api/sales/imports`, `/api/sales/lists`.
//!
//! An import has three steps. `POST /api/sales/imports/preview` reads a file (sent as the raw
//! request body, with `?file_name=`) or an Apollo list (a JSON body) and *stages* its rows:
//! nothing is written to people. A file is read in the request; an Apollo list in the background
//! (`202` with the token; round 4, 9.6: a long list took longer than a request may), and
//! `GET /api/sales/imports/{id}/preview` answers its preview once it is read. `POST /api/sales/imports` starts the job, which writes the rows
//! in batches of 200 in the background (`crate::sales_jobs::imports`). Doubtful rows wait in the
//! review queue; an import can be undone.
//!
//! Everything here needs `sales.import`; anyone else gets `404`.

use std::io::Write as _;
use std::path::{Path as FsPath, PathBuf};

use axum::{
    Json, Router,
    body::Body,
    extract::{DefaultBodyLimit, Path, Query, Request, State},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, patch, post, put},
};
use db::sales::imports::{
    jobs::{self, ImportJob, Options},
    lists as db_lists, review as db_review,
    stage::{self, Staged},
    undo as db_undo, write as db_write,
};
use db::tx::{with_user, with_user_read_only};
use domain::capability::Cap;
use domain::ids::UserId;
use domain::sales::imports::{
    Decision, Mapping, PreviewCounts, Target, clean_list_name, import_list_name, suggest_mapping,
};
use providers::apollo::ApolloError;
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::sync::mpsc;
use tokio_stream::StreamExt;
use uuid::Uuid;

use super::SalesUser;
use crate::sales_jobs::imports::{
    ABANDONED, ABANDONED_AFTER, APOLLO_STAGE, ApolloStage, MAX_APOLLO_PAGES, StageAt,
    fail_if_orphaned,
};
use crate::{AppState, error::ApiError};

/// The largest file taken, in bytes.
const MAX_FILE_BYTES: usize = 60 * 1024 * 1024;
/// The most rows a file may hold.
const MAX_ROWS: usize = 100_000;
/// Rows staged per transaction.
const CHUNK: usize = db::sales::imports::STAGE_CHUNK;
/// The widest header row taken (round 6, 5.6): a wider one is refused (`too_many_columns`), and
/// a cell further right than this is not read, so one stray cell in column XFD of a sheet never
/// makes every row 16,384 cells long.
const MAX_COLUMNS: usize = 200;

pub fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/api/sales/imports/preview",
            post(preview).layer(DefaultBodyLimit::disable()),
        )
        .route("/api/sales/imports/apollo/lists", get(apollo_lists))
        .route("/api/sales/imports", get(list_imports).post(start))
        .route("/api/sales/imports/{id}", get(get_import))
        .route("/api/sales/imports/{id}/preview", get(get_preview))
        .route("/api/sales/imports/{id}/recount", post(recount))
        .route("/api/sales/imports/{id}/people", get(import_people))
        .route("/api/sales/imports/{id}/undo", post(undo))
        .route("/api/sales/imports/{id}/review", get(review_page))
        .route(
            "/api/sales/imports/{id}/review/close-safe",
            post(review_close_safe),
        )
        .route("/api/sales/imports/{id}/review/{n}", post(review_decide))
        .route("/api/sales/lists", get(lists))
        .route("/api/sales/lists/order", put(lists_order))
        .route("/api/sales/lists/{id}", patch(list_rename))
        .route("/api/sales/lists/{id}/archive", post(list_archive))
        .route("/api/sales/lists/{id}/unarchive", post(list_unarchive))
}

// ------------------------------------------------------------------------------------------
// Shapes
// ------------------------------------------------------------------------------------------

#[derive(Debug, Deserialize, utoipa::IntoParams)]
pub struct PreviewQuery {
    /// The file's name (its ending says whether it is a `.csv` or an `.xlsx`).
    pub file_name: Option<String>,
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct ApolloPreviewBody {
    pub apollo_list_id: String,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ImportColumn {
    pub header: String,
    /// The first values of the column.
    pub sample: Vec<String>,
    /// What the column holds by itself (the old sheet's names are recognised); `null`: ignored.
    pub target: Option<Target>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ImportPreview {
    /// Pass it to start the import.
    pub token: Uuid,
    pub columns: Vec<ImportColumn>,
    pub rows: i64,
    pub counts: PreviewCounts,
    /// What the import would do, in plain sentences (new, matched and how, left out and why,
    /// waiting for a decision).
    pub summary: Vec<String>,
    /// Things worth a look before starting, in plain words.
    pub problems: Vec<String>,
    pub suggested_list_name: String,
    pub file_name: Option<String>,
    /// The list's market as the leads' countries suggest it (an Apollo list: India when every
    /// country known is India, else International); null for a sheet, whose market must be
    /// chosen (22 Dec 2026).
    pub suggested_market: Option<domain::sales::market::Market>,
}

/// An Apollo list being read into its preview (round 4, 9.6).
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ImportStaging {
    /// The preview's token: ask `GET /api/sales/imports/{token}/preview` until it is ready.
    pub token: Uuid,
    /// Contacts read so far.
    pub rows: i64,
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct RecountBody {
    /// One entry per column; `null` ignores a column.
    pub mapping: Option<Vec<Option<Target>>>,
    /// Ignored since 23 Dec: a row with no mobile is always left out (the owner).
    pub keep_without_number: Option<bool>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ImportRecount {
    pub counts: PreviewCounts,
    /// As the preview's.
    pub summary: Vec<String>,
    pub problems: Vec<String>,
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct StartBody {
    pub token: Uuid,
    pub list_name: Option<String>,
    /// The list's market: required (`422 market_required`). An existing list keeps its own; one
    /// of the other market is `422 list_in_other_market`.
    pub market: Option<domain::sales::market::Market>,
    pub mapping: Option<Vec<Option<Target>>>,
    /// Ignored since 23 Dec: a row with no mobile is always left out (the owner).
    #[serde(default)]
    pub keep_without_number: bool,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct StartedImport {
    pub id: Uuid,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ImportView {
    pub id: Uuid,
    /// `sheet` or `apollo`.
    pub source: String,
    /// `running`, `done`, `failed` or `undone`.
    pub state: String,
    pub list_name: Option<String>,
    /// The import's list: Leads filtered by it (with "Fits its market: No") show its misfits.
    pub list_id: Option<Uuid>,
    pub file_name: Option<String>,
    pub total: i32,
    pub done: i32,
    pub created: i32,
    pub merged: i32,
    /// Rows left out with no mobile: no number, or only landline, toll-free or company numbers.
    pub skipped_no_number: i32,
    pub skipped_other: i32,
    /// Rows that needed a decision (all raised so far).
    pub review: i32,
    /// Rows still waiting for one.
    pub review_open: i64,
    pub keep_without_number: bool,
    pub created_at: chrono::DateTime<chrono::Utc>,
    pub finished_at: Option<chrono::DateTime<chrono::Utc>>,
    pub error: Option<String>,
    /// What an undo would do now (a finished or failed import only).
    pub undo: Option<UndoPreview>,
    /// What the import did, in plain sentences (one import only; empty in the list).
    #[serde(default)]
    pub summary: Vec<String>,
    /// The list's market (one import only).
    pub market: Option<domain::sales::market::Market>,
    /// Leads of the import whose number or country does not fit the list's market: flagged,
    /// never moved (one import only; Leads, "Fits its market: No", lists them).
    pub market_misfits: Option<i64>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct UndoPreview {
    /// People the import made that nobody has contacted: an undo removes them.
    pub removable: i64,
    /// People the import made who have been called, written to, noted or changed by hand: they
    /// stay.
    pub kept: i64,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ImportList {
    pub items: Vec<ImportView>,
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
pub struct PeopleQuery {
    /// `created` (default) or `merged`.
    pub kind: Option<String>,
    pub cursor: Option<Uuid>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ImportPersonLine {
    pub id: Uuid,
    pub name: String,
    pub company_name: Option<String>,
    /// The status's key.
    pub status: String,
    /// The status's shown code.
    pub status_code: String,
    /// The status's name.
    pub status_label: String,
    pub phone: Option<String>,
    pub assigned: bool,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ImportPeoplePage {
    pub items: Vec<ImportPersonLine>,
    pub next_cursor: Option<Uuid>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct UndoResult {
    /// People removed: made by the import and never contacted.
    pub removed: i64,
    /// People made by the import who stay: someone has called, written or noted them.
    pub kept: i64,
    pub companies_removed: i64,
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
pub struct ReviewQuery {
    pub cursor: Option<i32>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ReviewPerson {
    pub id: Uuid,
    pub name: String,
    pub email: Option<String>,
    /// The status's key.
    pub status: String,
    /// The status's shown code.
    pub status_code: String,
    /// The status's name.
    pub status_label: String,
    pub company_name: Option<String>,
    pub phone: Option<String>,
    /// The lead's market; merged, it keeps it (22 Dec 2026).
    pub market: Option<domain::sales::market::Market>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ReviewItemView {
    /// The row's number in the file.
    pub n: i32,
    /// `status_would_change`, `name_differs_on_phone_match`, `matches_two_people`, `bad_number`,
    /// `bad_email`, `same_name_at_company`, `create_failed`, `moved_company` or `client_contact`.
    pub reason: String,
    /// The reason in plain words.
    pub reason_words: String,
    pub incoming: domain::sales::imports::MappedRow,
    pub matches: Vec<ReviewPerson>,
    /// What can be decided for this row.
    pub choices: Vec<Decision>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ReviewPage {
    pub items: Vec<ReviewItemView>,
    /// The import's list's market: the incoming rows', shown beside each lead's own on the merge
    /// screen (22 Dec 2026).
    pub market: Option<domain::sales::market::Market>,
    pub next_cursor: Option<i32>,
    /// Rows "Close safe conflicts" would close now (see [`review_close_safe`]).
    pub safe_count: i64,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ClosedSafe {
    /// Rows closed.
    pub closed: i64,
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct ReviewBody {
    pub decision: Decision,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ReviewDone {
    /// `created`, `merged` or `skipped`.
    pub outcome: String,
    pub person_id: Option<Uuid>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ApolloListView {
    pub id: String,
    pub name: String,
    pub count: u64,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ApolloLists {
    pub lists: Vec<ApolloListView>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ListView {
    pub id: Uuid,
    pub name: String,
    pub priority: i32,
    pub source: String,
    pub people: i64,
    pub unassigned: i64,
    pub called: i64,
    pub meetings: i64,
    pub created_at: chrono::DateTime<chrono::Utc>,
    /// The list's market (22 Dec 2026): its new leads arrive in it.
    pub market: domain::sales::market::Market,
    /// Leads in the list of the other market.
    pub other_market: i64,
    /// Leads the top-up could still hand out, by the pool's own conditions (any market). Less
    /// than `unassigned`, which also counts closed, do-not-contact, parked and no-number leads.
    pub fresh_left: i64,
    /// Where the Imports page shows the list: in the calling order, used up (no fresh lead left,
    /// an empty list too) or archived. Worked out on every read.
    pub section: ListSection,
    /// When the list was archived; null while it is not.
    pub archived_at: Option<chrono::DateTime<chrono::Utc>>,
}

/// Where a list shows on the Imports page (27 Dec 2026).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ListSection {
    /// In the calling order: fresh leads are left to hand out.
    Order,
    /// No fresh lead left to hand out. Back in the order by itself once it has one.
    UsedUp,
    /// Archived: out of the order, hands out no leads.
    Archived,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ListsView {
    pub items: Vec<ListView>,
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct OrderBody {
    /// List ids, highest priority first.
    pub ids: Vec<Uuid>,
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct RenameBody {
    pub name: String,
}

fn parse_uuid(s: &str) -> Result<Uuid, ApiError> {
    Uuid::parse_str(s).map_err(|_| ApiError::NotFound)
}

fn view(job: &ImportJob, review_open: i64) -> ImportView {
    ImportView {
        id: job.id,
        source: job.source.clone(),
        state: job.state.clone(),
        list_name: job.list_name.clone(),
        list_id: job.list_id,
        file_name: job.file_name.clone(),
        total: job.total,
        done: job.done,
        created: job.created,
        merged: job.merged,
        skipped_no_number: job.skipped_no_number,
        skipped_other: job.skipped_other,
        review: job.review,
        review_open,
        keep_without_number: job.options().keep_without_number,
        created_at: job.created_at,
        finished_at: job.finished_at,
        error: job.error.clone(),
        undo: None,
        summary: vec![],
        market: None,
        market_misfits: None,
    }
}

/// "3 leads already belong to the India market and kept it." (D17, the owner, 23 Dec).
pub fn kept_market_line(m: domain::sales::market::Market, n: i64) -> String {
    if n == 1 {
        format!(
            "1 lead already belongs to the {} market and kept it.",
            m.label()
        )
    } else {
        format!(
            "{n} leads already belong to the {} market and kept it.",
            m.label()
        )
    }
}

fn apollo_error(e: ApolloError) -> ApiError {
    match e {
        ApolloError::NotSetUp => ApiError::Conflict("apollo_not_set_up"),
        ApolloError::RateLimited => ApiError::Unprocessable("apollo_busy"),
        ApolloError::Forbidden(_) => ApiError::Unprocessable("apollo_key_cannot_read"),
        ApolloError::UnknownList => ApiError::NotFound,
        ApolloError::Rejected(_) => ApiError::Unprocessable("apollo_rejected"),
        ApolloError::Unavailable(_) | ApolloError::Unanswered(_) => {
            ApiError::Unprocessable("apollo_unavailable")
        }
        ApolloError::OutOfCredits => ApiError::Unprocessable("apollo_out_of_credits"),
        ApolloError::KeyRefused => ApiError::Unprocessable("apollo_key_cannot_read"),
    }
}

// ------------------------------------------------------------------------------------------
// Reading files
// ------------------------------------------------------------------------------------------

mod files {
    //! Spreadsheet files, read row by row on a blocking thread. Only a chunk of rows is ever in
    //! memory: the upload goes to a temporary file, and the reader hands rows over in chunks of
    //! 1,000 through a small channel, so a slow database slows the reader down.

    use super::*;
    use calamine::{DataRef, Reader, Xlsx, open_workbook};

    #[derive(Clone, Copy, PartialEq, Eq)]
    pub enum Kind {
        Csv,
        Xlsx,
    }

    /// What the reader sends.
    pub enum Parsed {
        Headers(Vec<String>),
        /// `(row number in the file, cells)`
        Rows(Vec<(i32, Vec<String>)>),
    }

    pub type Sender = mpsc::Sender<Result<Parsed, &'static str>>;

    /// A temporary file that goes away when dropped.
    pub struct TempFile(pub PathBuf);

    impl Drop for TempFile {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    pub fn kind_of(file_name: &str) -> Option<Kind> {
        let lower = file_name.to_lowercase();
        let ext = lower.rsplit('.').next()?;
        match ext {
            "csv" | "tsv" | "txt" => Some(Kind::Csv),
            "xlsx" | "xlsm" => Some(Kind::Xlsx),
            _ => None,
        }
    }

    /// Write the request body to a temporary file, refusing more than [`MAX_FILE_BYTES`].
    pub async fn save_upload(body: Body) -> Result<TempFile, ApiError> {
        let path = std::env::temp_dir().join(format!("xp-import-{}.upload", Uuid::now_v7()));
        let guard = TempFile(path.clone());
        let (tx, mut rx) = mpsc::channel::<axum::body::Bytes>(4);
        let writer = tokio::task::spawn_blocking(move || -> std::io::Result<()> {
            let mut f = std::fs::File::create(&path)?;
            while let Some(chunk) = rx.blocking_recv() {
                f.write_all(&chunk)?;
            }
            f.flush()
        });
        let mut stream = body.into_data_stream();
        let mut total = 0usize;
        let mut too_big = false;
        let mut broken = false;
        while let Some(next) = stream.next().await {
            match next {
                Ok(chunk) => {
                    total += chunk.len();
                    if total > MAX_FILE_BYTES {
                        too_big = true;
                        break;
                    }
                    if tx.send(chunk).await.is_err() {
                        broken = true;
                        break;
                    }
                }
                Err(_) => {
                    broken = true;
                    break;
                }
            }
        }
        drop(tx);
        let written = writer.await;
        if too_big {
            return Err(ApiError::Unprocessable("file_too_large"));
        }
        if broken || !matches!(written, Ok(Ok(()))) || total == 0 {
            return Err(ApiError::Unprocessable("unreadable_file"));
        }
        Ok(guard)
    }

    /// Read the file on a blocking thread, sending the header row and then the rows.
    pub fn spawn_reader(path: PathBuf, kind: Kind, tx: Sender) -> tokio::task::JoinHandle<()> {
        tokio::task::spawn_blocking(move || {
            let result = match kind {
                Kind::Csv => read_csv(&path, &tx),
                Kind::Xlsx => read_xlsx(&path, &tx),
            };
            if let Err(code) = result {
                let _ = tx.blocking_send(Err(code));
            }
        })
    }

    /// The header row as kept: empty cells at its end go (a formatted but empty column is no
    /// column), and one wider than [`MAX_COLUMNS`] is refused (round 6, 5.6).
    pub fn header_row(mut h: Vec<String>) -> Result<Vec<String>, &'static str> {
        while h.last().is_some_and(String::is_empty) {
            h.pop();
        }
        if h.len() > MAX_COLUMNS {
            return Err("too_many_columns");
        }
        Ok(h)
    }

    fn send(tx: &Sender, p: Parsed) -> Result<(), &'static str> {
        tx.blocking_send(Ok(p)).map_err(|_| "unreadable_file")
    }

    fn decode(bytes: &[u8]) -> String {
        match std::str::from_utf8(bytes) {
            Ok(s) => s.trim().to_string(),
            // A file saved by Excel in the old Windows code page: read each byte as a letter.
            Err(_) => bytes
                .iter()
                .map(|&b| char::from(b))
                .collect::<String>()
                .trim()
                .to_string(),
        }
    }

    /// The delimiter of the first line: the one that appears most outside quotes.
    pub fn delimiter(path: &FsPath) -> std::io::Result<u8> {
        use std::io::Read;
        let mut buf = vec![0u8; 64 * 1024];
        let n = std::fs::File::open(path)?.read(&mut buf)?;
        let (mut commas, mut semis, mut tabs) = (0usize, 0usize, 0usize);
        let mut quoted = false;
        for &b in &buf[..n] {
            match b {
                b'"' => quoted = !quoted,
                b'\n' if !quoted => break,
                b',' if !quoted => commas += 1,
                b';' if !quoted => semis += 1,
                b'\t' if !quoted => tabs += 1,
                _ => {}
            }
        }
        Ok(if semis > commas && semis >= tabs {
            b';'
        } else if tabs > commas && tabs > semis {
            b'\t'
        } else {
            b','
        })
    }

    fn read_csv(path: &FsPath, tx: &Sender) -> Result<(), &'static str> {
        let delim = delimiter(path).map_err(|_| "unreadable_file")?;
        let mut rdr = csv::ReaderBuilder::new()
            .delimiter(delim)
            .has_headers(false)
            .flexible(true)
            .from_path(path)
            .map_err(|_| "unreadable_file")?;
        let mut record = csv::ByteRecord::new();
        let mut headers_sent = false;
        let mut chunk: Vec<(i32, Vec<String>)> = Vec::with_capacity(CHUNK);
        let mut rows = 0usize;
        let mut line = 0i32;
        while rdr
            .read_byte_record(&mut record)
            .map_err(|_| "unreadable_file")?
        {
            line += 1;
            // Never more than the columns a header may have (round 6, 5.6): the header row's
            // own cells past them are looked at only to refuse it.
            let take = if headers_sent {
                MAX_COLUMNS
            } else {
                usize::MAX
            };
            let cells: Vec<String> = record.iter().take(take).map(decode).collect();
            if cells.iter().all(String::is_empty) {
                continue;
            }
            if !headers_sent {
                let h = cells
                    .into_iter()
                    .map(|c| c.trim_start_matches('\u{feff}').trim().to_string())
                    .collect();
                send(tx, Parsed::Headers(header_row(h)?))?;
                headers_sent = true;
                continue;
            }
            rows += 1;
            if rows > MAX_ROWS {
                return Err("too_many_rows");
            }
            chunk.push((line, cells));
            if chunk.len() >= CHUNK {
                send(tx, Parsed::Rows(std::mem::take(&mut chunk)))?;
            }
        }
        if !headers_sent {
            return Err("empty_file");
        }
        if !chunk.is_empty() {
            send(tx, Parsed::Rows(chunk))?;
        }
        Ok(())
    }

    fn cell_text(v: &DataRef<'_>) -> String {
        match v {
            DataRef::Int(i) => i.to_string(),
            DataRef::Float(f) if f.fract() == 0.0 && f.abs() < 1e15 => format!("{}", *f as i64),
            DataRef::Float(f) => f.to_string(),
            DataRef::String(s) => s.trim().to_string(),
            DataRef::SharedString(s) => s.trim().to_string(),
            DataRef::Bool(b) => b.to_string(),
            // A date or time as Excel's day number; the importer reads it as a date.
            DataRef::DateTime(d) => d.as_f64().to_string(),
            DataRef::DateTimeIso(s) | DataRef::DurationIso(s) => s.clone(),
            DataRef::Error(_) | DataRef::Empty => String::new(),
        }
    }

    fn read_xlsx(path: &FsPath, tx: &Sender) -> Result<(), &'static str> {
        let mut wb: Xlsx<_> = open_workbook(path).map_err(|_| "unreadable_file")?;
        let name = wb.sheet_names().first().cloned().ok_or("unreadable_file")?;
        let mut reader = wb
            .worksheet_cells_reader(&name)
            .map_err(|_| "unreadable_file")?;
        let mut state = XlsxState::default();
        let mut row_cells: Vec<String> = Vec::new();
        let mut current: Option<u32> = None;
        while let Some(cell) = reader.next_cell().map_err(|_| "unreadable_file")? {
            let (r, c) = cell.get_position();
            if current != Some(r) {
                if let Some(prev) = current {
                    state.flush(prev, std::mem::take(&mut row_cells), tx)?;
                }
                current = Some(r);
            }
            let c = c as usize;
            let text = cell_text(cell.get_value());
            // A cell past the widest header taken (round 6, 5.6) is not read: on the header row
            // a filled one refuses the file, on a later row it is left out.
            if c >= MAX_COLUMNS {
                if !state.headers_sent && !text.is_empty() {
                    return Err("too_many_columns");
                }
                continue;
            }
            if row_cells.len() <= c {
                row_cells.resize(c + 1, String::new());
            }
            row_cells[c] = text;
        }
        if let Some(prev) = current {
            state.flush(prev, row_cells, tx)?;
        }
        if !state.headers_sent {
            return Err("empty_file");
        }
        if !state.chunk.is_empty() {
            send(tx, Parsed::Rows(state.chunk))?;
        }
        Ok(())
    }

    #[derive(Default)]
    struct XlsxState {
        headers_sent: bool,
        chunk: Vec<(i32, Vec<String>)>,
        rows: usize,
    }

    impl XlsxState {
        fn flush(&mut self, row: u32, cells: Vec<String>, tx: &Sender) -> Result<(), &'static str> {
            if cells.iter().all(String::is_empty) {
                return Ok(());
            }
            if !self.headers_sent {
                let h = cells.into_iter().map(|c| c.trim().to_string()).collect();
                send(tx, Parsed::Headers(header_row(h)?))?;
                self.headers_sent = true;
                return Ok(());
            }
            self.rows += 1;
            if self.rows > MAX_ROWS {
                return Err("too_many_rows");
            }
            self.chunk.push((row as i32 + 1, cells));
            if self.chunk.len() >= CHUNK {
                send(tx, Parsed::Rows(std::mem::take(&mut self.chunk)))?;
            }
            Ok(())
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        fn fixture(name: &str) -> PathBuf {
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/fixtures/sales")
                .join(name)
        }

        /// What a reader sent: the header row and every row's cells, or its refusal.
        fn read(
            path: &FsPath,
            kind: Kind,
        ) -> Result<(Vec<String>, Vec<Vec<String>>), &'static str> {
            let (tx, mut rx) = mpsc::channel(64);
            let result = match kind {
                Kind::Csv => read_csv(path, &tx),
                Kind::Xlsx => read_xlsx(path, &tx),
            };
            drop(tx);
            result?;
            let (mut headers, mut rows) = (Vec::new(), Vec::new());
            while let Ok(Ok(p)) = rx.try_recv() {
                match p {
                    Parsed::Headers(h) => headers = h,
                    Parsed::Rows(r) => rows.extend(r.into_iter().map(|(_, c)| c)),
                }
            }
            Ok((headers, rows))
        }

        /// A temporary CSV file.
        fn csv(text: &str) -> TempFile {
            let path = std::env::temp_dir().join(format!("xp-import-test-{}.csv", Uuid::now_v7()));
            std::fs::write(&path, text).unwrap();
            TempFile(path)
        }

        /// Round 6, 5.6: a stray cell in column XFD of a sheet is not read (the row stays a few
        /// cells long), and a header row wider than 200 columns is refused.
        #[test]
        fn far_right_cells_are_not_read_and_wide_headers_refused() {
            let (headers, rows) = read(&fixture("far_cell.xlsx"), Kind::Xlsx).unwrap();
            assert_eq!(headers, ["KDM Name", "Contact No", "Email Id"]);
            assert_eq!(rows.len(), 1);
            assert_eq!(
                rows[0][..3],
                ["Far Cell", "+91 98765 00701", "far.cell@excel.example"]
            );
            assert!(rows[0].len() <= MAX_COLUMNS, "{} cells", rows[0].len());
            assert_eq!(
                read(&fixture("wide_header.xlsx"), Kind::Xlsx).err(),
                Some("too_many_columns")
            );

            let names: Vec<String> = (0..=MAX_COLUMNS).map(|i| format!("Column {i}")).collect();
            let wide = csv(&format!("{}\nAsha,1\n", names.join(",")));
            assert_eq!(read(&wide.0, Kind::Csv).err(), Some("too_many_columns"));
            // A long data row is cut at the widest header taken; empty header cells at the end
            // are no columns.
            let long = csv(&format!("Name,Phone,,,\nAsha,1{}\n", ",x".repeat(300)));
            let (headers, rows) = read(&long.0, Kind::Csv).unwrap();
            assert_eq!(headers, ["Name", "Phone"]);
            assert_eq!(rows[0].len(), MAX_COLUMNS);
        }
    }
}

// ------------------------------------------------------------------------------------------
// Preview
// ------------------------------------------------------------------------------------------

fn file_stem(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
    match base.rsplit_once('.') {
        Some((stem, _)) if !stem.is_empty() => stem.to_string(),
        _ => base.to_string(),
    }
}

/// Stage a file or an Apollo list and say what an import of it would do. Nothing is written to
/// people. A file is the raw request body with `?file_name=`; an Apollo list is a JSON body.
#[utoipa::path(
    post, path = "/api/sales/imports/preview", tag = "sales_imports", security(("session" = [])),
    params(PreviewQuery),
    request_body(content(
        (ApolloPreviewBody = "application/json"),
        ("application/octet-stream")
    )),
    responses(
        (status = 200, body = ImportPreview, description = "A file, read"),
        (status = 202, body = ImportStaging, description = "An Apollo list, being read: ask GET /api/sales/imports/{token}/preview"),
        (status = 404, description = "not_found"),
        (status = 409, description = "apollo_not_set_up"),
        (status = 422, description = "unsupported_file | file_too_large | too_many_rows | too_many_columns | unreadable_file | empty_file | apollo_busy | apollo_key_cannot_read")
    )
)]
async fn preview(
    State(state): State<AppState>,
    user: SalesUser,
    Query(q): Query<PreviewQuery>,
    req: Request,
) -> Result<Response, ApiError> {
    user.require(Cap::SalesImport)?;
    let (parts, body) = req.into_parts();
    let is_json = parts
        .headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.to_ascii_lowercase().starts_with("application/json"));
    if is_json {
        let bytes = axum::body::to_bytes(body, 16 * 1024)
            .await
            .map_err(|_| ApiError::InvalidRequest)?;
        let b: ApolloPreviewBody =
            serde_json::from_slice(&bytes).map_err(|_| ApiError::InvalidRequest)?;
        let staging = preview_apollo(&state, &user, b.apollo_list_id).await?;
        return Ok((StatusCode::ACCEPTED, Json(staging)).into_response());
    }
    let file_name = q
        .file_name
        .as_deref()
        .map(|n| n.rsplit(['/', '\\']).next().unwrap_or(n).trim().to_string())
        .filter(|n| !n.is_empty())
        .map(|n| n.chars().take(200).collect::<String>())
        .ok_or(ApiError::BadBody(Some("file_name".into())))?;
    let kind = files::kind_of(&file_name).ok_or(ApiError::Unprocessable("unsupported_file"))?;
    preview_file(&state, &user, file_name, kind, body)
        .await
        .map(|p| Json(p).into_response())
}

async fn preview_file(
    state: &AppState,
    user: &SalesUser,
    file_name: String,
    kind: files::Kind,
    body: Body,
) -> Result<ImportPreview, ApiError> {
    let uid = user.0.user_id;
    let studio = user.0.studio_id;
    let tmp = files::save_upload(body).await?;
    let (tx, mut rx) = mpsc::channel(2);
    let reader = files::spawn_reader(tmp.0.clone(), kind, tx);
    let now = state.clock.now();
    let mut job: Option<Uuid> = None;
    let mut headers: Vec<String> = Vec::new();
    let mut total: i64 = 0;
    let mut failure: Option<ApiError> = None;
    while let Some(msg) = rx.recv().await {
        match msg {
            Ok(files::Parsed::Headers(h)) => {
                let id = with_user(&state.db, uid, async |c| {
                    jobs::create_staged(c, studio, "sheet", Some(&file_name), None, &h, uid, now)
                        .await
                })
                .await?;
                job = Some(id);
                headers = h;
            }
            Ok(files::Parsed::Rows(rows)) => {
                let Some(id) = job else { continue };
                total += rows.len() as i64;
                let staged: Vec<(i32, Staged)> = rows
                    .into_iter()
                    .map(|(n, c)| (n, Staged::Cells(c)))
                    .collect();
                with_user(&state.db, uid, async |c| {
                    stage::insert_rows(c, studio, id, &staged).await
                })
                .await?;
            }
            Err(code) => {
                failure = Some(ApiError::Unprocessable(code));
                break;
            }
        }
    }
    drop(rx);
    let _ = reader.await;
    drop(tmp);
    let Some(job_id) = job else {
        return Err(failure.unwrap_or(ApiError::Unprocessable("empty_file")));
    };
    if let Some(e) = failure {
        with_user(&state.db, uid, async |c| {
            jobs::delete_staged(c, job_id).await
        })
        .await?;
        return Err(e);
    }
    with_user(&state.db, uid, async |c| {
        jobs::set_total(c, job_id, total as i32).await
    })
    .await?;

    let mapping = suggest_mapping(&headers);
    let options = Options::default();
    let sample: Vec<(i32, Staged)> =
        with_user_read_only(&state.db, uid, async |c| stage::page(c, job_id, 0, 3).await).await?;
    let columns = headers
        .iter()
        .enumerate()
        .map(|(i, h)| ImportColumn {
            header: h.clone(),
            sample: sample
                .iter()
                .filter_map(|(_, s)| match s {
                    Staged::Cells(c) => c.get(i).cloned(),
                    Staged::Mapped(_) => None,
                })
                .filter(|v| !v.is_empty())
                .collect(),
            target: mapping.0.get(i).copied().flatten(),
        })
        .collect();
    with_user(&state.db, uid, async |c| {
        jobs::set_choice(c, job_id, Some(&mapping), &options).await
    })
    .await?;
    let (counts, summary, mut problems) = count_all(state, uid, job_id, &mapping).await?;
    problems.splice(0..0, mapping.problems());
    Ok(ImportPreview {
        token: job_id,
        columns,
        rows: total,
        counts,
        summary,
        problems,
        suggested_list_name: import_list_name(false, None, None, Some(&file_stem(&file_name))),
        file_name: Some(file_name),
        suggested_market: None,
    })
}

/// Start reading an Apollo list into a preview: the list must be one of the account's (one quick
/// read), then a job reads it page by page (`sales_jobs::imports`, `imports.apollo_stage`).
///
/// Round 5, 5.1: a person's preview of the same list that is still being read (and asked after)
/// is answered again instead of a second reading of the whole list.
async fn preview_apollo(
    state: &AppState,
    user: &SalesUser,
    list_id: String,
) -> Result<ImportStaging, ApiError> {
    let uid = user.0.user_id;
    let studio = user.0.studio_id;
    let list_id = list_id.trim().to_string();
    if list_id.is_empty() || list_id.len() > 100 {
        return Err(ApiError::BadBody(Some("apollo_list_id".into())));
    }
    let client = state
        .sales
        .apollo
        .client
        .clone()
        .ok_or(ApiError::Conflict("apollo_not_set_up"))?;
    let now = state.clock.now();
    let since = now - ABANDONED_AFTER;
    // Pressed again while the list is read: the same preview, and Apollo is not asked again.
    let running = with_user(&state.db, uid, async |c| {
        let Some(id) = jobs::live_apollo_preview(c, &list_id, uid, since).await? else {
            return Ok::<_, sqlx::Error>(None);
        };
        jobs::touch_polled(c, id, now).await?;
        Ok(Some((id, stage::count(c, id).await?)))
    })
    .await?;
    if let Some((token, rows)) = running {
        return Ok(ImportStaging { token, rows });
    }
    // The list's name, from the account's own lists (a read, waiting little on "busy": 5.3).
    let lists = client.lists_now().await.map_err(apollo_error)?;
    let name = lists
        .iter()
        .find(|l| l.id == list_id)
        .map(|l| l.name.clone())
        .ok_or(ApiError::NotFound)?;
    let stage = json!(ApolloStage {
        staging: true,
        list_name: name,
        ..ApolloStage::default()
    });
    let (token, rows) = with_user(&state.db, uid, async |c| {
        // Two presses at once: the second finds the first's preview.
        jobs::lock_apollo_preview(c, &list_id, uid).await?;
        if let Some(id) = jobs::live_apollo_preview(c, &list_id, uid, since).await? {
            jobs::touch_polled(c, id, now).await?;
            return Ok::<_, sqlx::Error>((id, stage::count(c, id).await?));
        }
        let id =
            jobs::create_staged(c, studio, "apollo", None, Some(&list_id), &[], uid, now).await?;
        db_write::set_apollo_stage(c, id, &stage).await?;
        let mut payload = json!(StageAt::start());
        payload["job_id"] = json!(id);
        payload["list_id"] = json!(list_id);
        db::sales::jobs::enqueue(
            c,
            studio,
            APOLLO_STAGE,
            &payload,
            &format!("{APOLLO_STAGE}:{id}:1"),
            now,
        )
        .await?;
        Ok((id, 0))
    })
    .await?;
    Ok(ImportStaging { token, rows })
}

/// The preview's error for a code the reading stopped on ([`ApolloStage::error`]).
fn stage_error(code: &str) -> ApiError {
    match code {
        "not_found" => ApiError::NotFound,
        "apollo_not_set_up" => ApiError::Conflict("apollo_not_set_up"),
        "apollo_busy" => ApiError::Unprocessable("apollo_busy"),
        "apollo_key_cannot_read" => ApiError::Unprocessable("apollo_key_cannot_read"),
        "apollo_rejected" => ApiError::Unprocessable("apollo_rejected"),
        "apollo_out_of_credits" => ApiError::Unprocessable("apollo_out_of_credits"),
        ABANDONED => ApiError::Unprocessable("preview_abandoned"),
        _ => ApiError::Unprocessable("apollo_unavailable"),
    }
}

/// The preview's line for a list cut at [`MAX_APOLLO_PAGES`] pages (round 5, 5.1).
const TRUNCATED_LINE: &str = "Apollo's list is longer than 50,000 contacts: only the first 50,000 \
     were read. Split the list in Apollo to bring in the rest.";
const _: () = assert!(MAX_APOLLO_PAGES * providers::apollo::PAGE_SIZE == 50_000);

/// An Apollo list's preview: `202` while the list is being read (with the contacts read so
/// far), then the preview as `POST /api/sales/imports/preview` answers a file's. A reading that
/// failed answers its error (as the request did before: `apollo_unavailable`, `apollo_busy`...).
/// Each ask is remembered: a reading nobody asks after stops (`preview_abandoned`, round 5, 5.1).
#[utoipa::path(
    get, path = "/api/sales/imports/{id}/preview", tag = "sales_imports", security(("session" = [])),
    params(("id" = String, Path, description = "The preview's token")),
    responses(
        (status = 200, body = ImportPreview),
        (status = 202, body = ImportStaging, description = "Still reading the list: ask again"),
        (status = 404, description = "not_found"),
        (status = 409, description = "apollo_not_set_up"),
        (status = 422, description = "apollo_busy | apollo_key_cannot_read | apollo_rejected | apollo_unavailable | apollo_out_of_credits | preview_abandoned")
    )
)]
async fn get_preview(
    State(state): State<AppState>,
    user: SalesUser,
    Path(id): Path<String>,
) -> Result<Response, ApiError> {
    user.require(Cap::SalesImport)?;
    let id = parse_uuid(&id)?;
    let uid = user.0.user_id;
    let now = state.clock.now();
    let (job, read, looked) = with_user(&state.db, uid, async |c| {
        let Some(job) = jobs::get(c, id).await? else {
            return Ok::<_, sqlx::Error>((None, 0, false));
        };
        // Someone is still waiting for it: the reading goes on (written at most every 15 s,
        // not on every ask).
        let looked = ApolloStage::of(&job).is_some_and(|s| s.staging)
            && job.polled_at() < now - chrono::Duration::seconds(15);
        if looked {
            jobs::touch_polled(c, id, now).await?;
        }
        let read = stage::count(c, id).await?;
        Ok((Some(job), read, looked))
    })
    .await?;
    let mut job = job.ok_or(ApiError::NotFound)?;
    // As often as the ask is remembered: a reading whose job died (round 6, 5.3) says so instead
    // of "still reading" for good.
    if looked && fail_if_orphaned(&state, user.0.studio_id, id).await? {
        job = with_user(&state.db, uid, async |c| jobs::get(c, id).await)
            .await?
            .ok_or(ApiError::NotFound)?;
    }
    let stage = ApolloStage::of(&job).ok_or(ApiError::NotFound)?;
    if let Some(code) = stage.error.as_deref() {
        return Err(stage_error(code));
    }
    if stage.staging {
        return Ok((
            StatusCode::ACCEPTED,
            Json(ImportStaging {
                token: id,
                rows: read,
            }),
        )
            .into_response());
    }
    let mapping = Mapping::default();
    let (counts, summary, mut problems) = count_all(&state, uid, id, &mapping).await?;
    if stage.truncated {
        problems.insert(0, TRUNCATED_LINE.to_string());
    }
    Ok(Json(ImportPreview {
        token: id,
        columns: vec![],
        rows: i64::from(job.total),
        counts,
        summary,
        problems,
        suggested_list_name: import_list_name(
            true,
            Some(&stage.list_name),
            job.apollo_list_id.as_deref(),
            None,
        ),
        file_name: None,
        suggested_market: stage.market,
    })
    .into_response())
}

/// Refuse to recount or start a preview that is still being read, or whose reading failed.
fn preview_ready(job: &ImportJob) -> Result<(), ApiError> {
    match ApolloStage::of(job) {
        Some(s) if s.staging => Err(ApiError::Unprocessable("not_finished")),
        Some(ApolloStage {
            error: Some(code), ..
        }) => Err(stage_error(&code)),
        _ => Ok(()),
    }
}

/// Count every staged row as an import would treat it (in chunks, writing nothing).
async fn count_all(
    state: &AppState,
    uid: UserId,
    job_id: Uuid,
    mapping: &Mapping,
) -> Result<(PreviewCounts, Vec<String>, Vec<String>), ApiError> {
    let job = with_user_read_only(&state.db, uid, async |c| jobs::get(c, job_id).await)
        .await?
        .ok_or(ApiError::NotFound)?;
    let mut st = db_write::PreviewState::default();
    let mut after = 0;
    loop {
        let more = with_user_read_only(&state.db, uid, async |c| {
            let page = stage::page(c, job_id, after, CHUNK as i64).await?;
            if page.is_empty() {
                return Ok::<_, sqlx::Error>(None);
            }
            db_write::count_chunk(c, &job, mapping, &page, &mut st).await?;
            Ok(page.last().map(|(n, _)| *n))
        })
        .await?;
        match more {
            Some(n) => after = n,
            None => break,
        }
    }
    let summary = db_write::preview_lines(&st);
    let mut issues: Vec<(String, i64)> = st.issues.into_iter().collect();
    issues.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let problems = issues
        .into_iter()
        .take(8)
        .map(|(issue, n)| {
            let rows = st.issue_rows.get(&issue).map_or(&[][..], Vec::as_slice);
            problem_line(&issue, n, rows)
        })
        .collect();
    Ok((st.counts, summary, problems))
}

/// What happens to a row with this problem (the import never stops for one).
fn consequence(issue: &str) -> &'static str {
    if issue == "Invalid email" {
        "the row waits for your decision, with the email as written"
    } else if issue == "Not a phone number" {
        "the number is left out; a person with no mobile number is not brought in"
    } else if issue == "Unknown status" {
        "a new lead starts as Fresh Unqualified Lead (FU), with a note of what the file said"
    } else if issue.ends_with("is not a time") {
        "the time is left out; the person is still added"
    } else if issue.ends_with("is not a date") {
        "the date is left out; the person is still added"
    } else {
        "that cell is left out; the person is still added"
    }
}

/// One problem as a sentence naming its rows: "Row 4: invalid email, the email is left out; the
/// person is still added." (`rows` are the first few; `count` is all of them.)
fn problem_line(issue: &str, count: i64, rows: &[i32]) -> String {
    let mut named: Vec<String> = rows.iter().map(|n| n.to_string()).collect();
    let more = count - named.len() as i64;
    let who = if named.is_empty() {
        format!("{count} {}", if count == 1 { "row" } else { "rows" })
    } else if more > 0 {
        format!("Rows {} and {more} more", named.join(", "))
    } else if named.len() == 1 {
        format!("Row {}", named[0])
    } else {
        let last = named.pop().unwrap_or_default();
        format!("Rows {} and {last}", named.join(", "))
    };
    let mut chars = issue.chars();
    let what = chars
        .next()
        .map(|c| c.to_lowercase().chain(chars).collect::<String>())
        .unwrap_or_default();
    format!("{who}: {what}, {}.", consequence(issue))
}

/// A mapping for the job: the one given (it must have one entry per column), else the one saved
/// on the job, else the suggestion.
fn mapping_for(job: &ImportJob, given: Option<Vec<Option<Target>>>) -> Result<Mapping, ApiError> {
    if job.is_apollo() {
        return Ok(Mapping::default());
    }
    let headers = job.header_list();
    match given {
        Some(m) if m.len() == headers.len() => Ok(Mapping(m)),
        Some(_) => Err(ApiError::BadBody(Some("mapping".into()))),
        None => {
            let saved = job.mapping();
            Ok(if saved.0.len() == headers.len() {
                saved
            } else {
                suggest_mapping(&headers)
            })
        }
    }
}

/// Count a staged file again with another mapping or option.
#[utoipa::path(
    post, path = "/api/sales/imports/{id}/recount", tag = "sales_imports", security(("session" = [])),
    params(("id" = String, Path, description = "The preview's token")),
    request_body = RecountBody,
    responses((status = 200, body = ImportRecount), (status = 404, description = "not_found"))
)]
async fn recount(
    State(state): State<AppState>,
    user: SalesUser,
    Path(id): Path<String>,
    body: Result<Json<RecountBody>, axum::extract::rejection::JsonRejection>,
) -> Result<Json<ImportRecount>, ApiError> {
    user.require(Cap::SalesImport)?;
    let Json(body) = body.map_err(ApiError::bad_json)?;
    let id = parse_uuid(&id)?;
    let uid = user.0.user_id;
    let job = with_user_read_only(&state.db, uid, async |c| jobs::get(c, id).await)
        .await?
        .filter(|j| j.state == "staged")
        .ok_or(ApiError::NotFound)?;
    preview_ready(&job)?;
    let mapping = mapping_for(&job, body.mapping)?;
    let options = Options {
        keep_without_number: body
            .keep_without_number
            .unwrap_or(job.options().keep_without_number),
    };
    // The options are written afresh: an Apollo preview keeps where its reading stands.
    let stage = ApolloStage::of(&job).map(|s| json!(s));
    with_user(&state.db, uid, async |c| {
        jobs::set_choice(c, id, Some(&mapping), &options).await?;
        if let Some(stage) = &stage {
            db_write::set_apollo_stage(c, id, stage).await?;
        }
        Ok::<_, sqlx::Error>(())
    })
    .await?;
    let (counts, summary, mut problems) = count_all(&state, uid, id, &mapping).await?;
    if !job.is_apollo() {
        problems.splice(0..0, mapping.problems());
    }
    if ApolloStage::of(&job).is_some_and(|s| s.truncated) {
        problems.insert(0, TRUNCATED_LINE.to_string());
    }
    Ok(Json(ImportRecount {
        counts,
        summary,
        problems,
    }))
}

// ------------------------------------------------------------------------------------------
// Start, progress, people, undo
// ------------------------------------------------------------------------------------------

/// Start the import of a previewed file or list. It runs in the background.
#[utoipa::path(
    post, path = "/api/sales/imports", tag = "sales_imports", security(("session" = [])),
    request_body = StartBody,
    responses(
        (status = 202, body = StartedImport),
        (status = 404, description = "not_found"),
        (status = 409, description = "already_started"),
        (status = 422, description = "invalid_mapping | market_required | list_in_other_market")
    )
)]
async fn start(
    State(state): State<AppState>,
    user: SalesUser,
    body: Result<Json<StartBody>, axum::extract::rejection::JsonRejection>,
) -> Result<(StatusCode, Json<StartedImport>), ApiError> {
    user.require(Cap::SalesImport)?;
    let Json(body) = body.map_err(ApiError::bad_json)?;
    let uid = user.0.user_id;
    let studio = user.0.studio_id;
    let now = state.clock.now();
    let job = with_user_read_only(&state.db, uid, async |c| jobs::get(c, body.token).await)
        .await?
        .ok_or(ApiError::NotFound)?;
    if job.state != "staged" {
        return Err(ApiError::Conflict("already_started"));
    }
    preview_ready(&job)?;
    // Every list belongs to one market, chosen when it is made (22 Dec 2026).
    let market = body
        .market
        .ok_or(ApiError::Unprocessable("market_required"))?;
    let mapping = mapping_for(&job, body.mapping)?;
    if !job.is_apollo() && !mapping.problems().is_empty() {
        return Err(ApiError::Unprocessable("invalid_mapping"));
    }
    let options = Options {
        keep_without_number: body.keep_without_number,
    };
    let stem = job.file_name.as_deref().map(file_stem);
    let list_name = import_list_name(
        job.is_apollo(),
        body.list_name.as_deref(),
        job.apollo_list_id.as_deref(),
        stem.as_deref(),
    );
    let source = if job.is_apollo() { "apollo" } else { "sheet" };
    let id = job.id;
    with_user(&state.db, uid, async |c| {
        let list_id = db_lists::ensure(c, &list_name, source, market, now)
            .await?
            .ok_or(ApiError::Unprocessable("list_in_other_market"))?;
        let used = jobs::mark_started(
            c,
            id,
            list_id,
            &list_name,
            (!job.is_apollo()).then_some(&mapping),
            &options,
            now,
        )
        .await?;
        if !used {
            return Err(ApiError::Conflict("already_started"));
        }
        db::audit::record(
            c,
            db::audit::AuditEntry {
                actor: Some(uid),
                preview_of: user.0.preview_of,
                action: "sales.import_started",
                target_type: "sales_import",
                target_id: Some(id),
                data: json!({ "list": list_name, "source": source, "rows": job.total }),
                at: now,
            },
        )
        .await?;
        db::sales::jobs::enqueue(
            c,
            studio,
            "imports.run",
            &json!({ "job_id": id }),
            &format!("imports.run:{id}:0"),
            now,
        )
        .await?;
        Ok::<_, ApiError>(())
    })
    .await?;
    Ok((StatusCode::ACCEPTED, Json(StartedImport { id })))
}

/// The newest imports.
#[utoipa::path(
    get, path = "/api/sales/imports", tag = "sales_imports", security(("session" = [])),
    responses((status = 200, body = ImportList), (status = 404, description = "not_found"))
)]
async fn list_imports(
    State(state): State<AppState>,
    user: SalesUser,
) -> Result<Json<ImportList>, ApiError> {
    user.require(Cap::SalesImport)?;
    let items = with_user_read_only(&state.db, user.0.user_id, async |c| {
        let jobs = jobs::recent(c, 50).await?;
        let mut out = Vec::with_capacity(jobs.len());
        for j in &jobs {
            let open = if j.review > 0 {
                jobs::open_reviews(c, j.id).await?
            } else {
                0
            };
            out.push(view(j, open));
        }
        Ok::<_, sqlx::Error>(out)
    })
    .await?;
    Ok(Json(ImportList { items }))
}

/// One import: its progress and counts.
#[utoipa::path(
    get, path = "/api/sales/imports/{id}", tag = "sales_imports", security(("session" = [])),
    params(("id" = String, Path, description = "Import id")),
    responses((status = 200, body = ImportView), (status = 404, description = "not_found"))
)]
async fn get_import(
    State(state): State<AppState>,
    user: SalesUser,
    Path(id): Path<String>,
) -> Result<Json<ImportView>, ApiError> {
    user.require(Cap::SalesImport)?;
    let id = parse_uuid(&id)?;
    let out = with_user_read_only(&state.db, user.0.user_id, async |c| {
        let Some(job) = jobs::get(c, id).await? else {
            return Ok::<_, sqlx::Error>(None);
        };
        let open = jobs::open_reviews(c, id).await?;
        let mut v = view(&job, open);
        if job.state == "done" || job.state == "failed" {
            let (removable, kept) = db_undo::preview(c, &job).await?;
            v.undo = Some(UndoPreview { removable, kept });
        }
        if job.state != "staged" {
            v.summary = db_write::result_lines(&db_write::outcome_groups(c, id).await?);
        }
        if let Some(list) = job.list_id {
            v.market = db::sales::markets::list_market(c, list).await?;
            v.market_misfits = Some(db::sales::markets::import_misfits(c, id).await?);
            // Found again in a list of the other market, a lead keeps its own (D17, 23 Dec).
            if job.state != "staged" {
                for (m, n) in db::sales::markets::kept_other_market(c, id).await? {
                    v.summary.push(kept_market_line(m, n));
                }
            }
        }
        Ok(Some(v))
    })
    .await?
    .filter(|v| v.state != "staged")
    .ok_or(ApiError::NotFound)?;
    Ok(Json(out))
}

/// The people an import made (`kind=created`) or found again (`kind=merged`).
#[utoipa::path(
    get, path = "/api/sales/imports/{id}/people", tag = "sales_imports", security(("session" = [])),
    params(("id" = String, Path, description = "Import id"), PeopleQuery),
    responses((status = 200, body = ImportPeoplePage), (status = 404, description = "not_found"))
)]
async fn import_people(
    State(state): State<AppState>,
    user: SalesUser,
    Path(id): Path<String>,
    Query(q): Query<PeopleQuery>,
) -> Result<Json<ImportPeoplePage>, ApiError> {
    user.require(Cap::SalesImport)?;
    let id = parse_uuid(&id)?;
    let created = match q.kind.as_deref() {
        None | Some("created") => true,
        Some("merged") => false,
        Some(_) => return Err(ApiError::BadBody(Some("kind".into()))),
    };
    const LIMIT: i64 = 50;
    let lines = with_user_read_only(&state.db, user.0.user_id, async |c| {
        if jobs::get(c, id).await?.is_none() {
            return Ok::<_, sqlx::Error>(None);
        }
        Ok(Some((
            db_undo::people(c, id, created, q.cursor, LIMIT).await?,
            db::sales::people::status_names(c).await?,
        )))
    })
    .await?
    .ok_or(ApiError::NotFound)?;
    let (lines, names) = lines;
    let next_cursor = (lines.len() as i64 == LIMIT)
        .then(|| lines.last().map(|l| l.id))
        .flatten();
    Ok(Json(ImportPeoplePage {
        items: lines
            .into_iter()
            .map(|l| ImportPersonLine {
                id: l.id,
                name: l.name,
                company_name: l.company_name,
                status_code: names.code(&l.status),
                status_label: names.label(&l.status),
                status: l.status,
                phone: l.phone,
                assigned: l.owner_id.is_some(),
            })
            .collect(),
        next_cursor,
    }))
}

/// Remove the people this import made that nobody has contacted. People who were called,
/// written to, noted or changed by hand stay; the answer says how many of each. A finished
/// import and one that failed half-way can be undone.
#[utoipa::path(
    post, path = "/api/sales/imports/{id}/undo", tag = "sales_imports", security(("session" = [])),
    params(("id" = String, Path, description = "Import id")),
    responses(
        (status = 200, body = UndoResult),
        (status = 404, description = "not_found"),
        (status = 409, description = "not_finished | already_undone")
    )
)]
async fn undo(
    State(state): State<AppState>,
    user: SalesUser,
    Path(id): Path<String>,
) -> Result<Json<UndoResult>, ApiError> {
    user.require(Cap::SalesImport)?;
    let id = parse_uuid(&id)?;
    let uid = user.0.user_id;
    let now = state.clock.now();
    let r = with_user(&state.db, uid, async |c| {
        let job = jobs::get(c, id).await?.ok_or(ApiError::NotFound)?;
        match job.state.as_str() {
            "done" | "failed" => {}
            "undone" => return Err(ApiError::Conflict("already_undone")),
            "staged" => return Err(ApiError::NotFound),
            _ => return Err(ApiError::Conflict("not_finished")),
        }
        let r = db_undo::undo(c, &job, now).await?;
        db::audit::record(
            c,
            db::audit::AuditEntry {
                actor: Some(uid),
                preview_of: user.0.preview_of,
                action: "sales.import_undone",
                target_type: "sales_import",
                target_id: Some(id),
                data: json!({ "removed": r.removed, "kept": r.kept }),
                at: now,
            },
        )
        .await?;
        Ok::<_, ApiError>(r)
    })
    .await?;
    Ok(Json(UndoResult {
        removed: r.removed,
        kept: r.kept,
        companies_removed: r.companies_removed,
    }))
}

// ------------------------------------------------------------------------------------------
// Review queue
// ------------------------------------------------------------------------------------------

fn choices(reason: &str, matches: usize) -> Vec<Decision> {
    use Decision::*;
    let reason = domain::sales::imports::ReviewReason::parse(reason);
    // A row the database refused can only be left out (add the lead by hand).
    if reason == Some(domain::sales::imports::ReviewReason::CreateFailed) {
        return vec![Skip];
    }
    let mut out = Vec::new();
    // A client's contact who fits two leads is not merged into a guess.
    let guess = reason == Some(domain::sales::imports::ReviewReason::ClientContact) && matches > 1;
    if reason != Some(domain::sales::imports::ReviewReason::BadNumber) && matches > 0 && !guess {
        out.push(Merge);
        if reason == Some(domain::sales::imports::ReviewReason::MovedCompany) {
            out.push(MoveCompany);
        }
    }
    out.push(Create);
    if reason == Some(domain::sales::imports::ReviewReason::MatchesTwoPeople) && matches >= 2 {
        out.push(MarkRepeat);
    }
    out.push(Skip);
    out
}

/// The rows waiting for a decision, with both sides.
#[utoipa::path(
    get, path = "/api/sales/imports/{id}/review", tag = "sales_imports", security(("session" = [])),
    params(("id" = String, Path, description = "Import id"), ReviewQuery),
    responses((status = 200, body = ReviewPage), (status = 404, description = "not_found"))
)]
async fn review_page(
    State(state): State<AppState>,
    user: SalesUser,
    Path(id): Path<String>,
    Query(q): Query<ReviewQuery>,
) -> Result<Json<ReviewPage>, ApiError> {
    user.require(Cap::SalesImport)?;
    let id = parse_uuid(&id)?;
    const LIMIT: i64 = 20;
    let items = with_user_read_only(&state.db, user.0.user_id, async |c| {
        let Some(job) = jobs::get(c, id).await? else {
            return Ok::<_, sqlx::Error>(None);
        };
        let market = match job.list_id {
            Some(l) => db::sales::markets::list_market(c, l).await?,
            None => None,
        };
        Ok(Some((
            db_review::page(c, &job, q.cursor.unwrap_or(0), LIMIT).await?,
            db::sales::people::status_names(c).await?,
            db_review::safe_count(c, &job).await?,
            market,
        )))
    })
    .await?
    .ok_or(ApiError::NotFound)?;
    let (items, names, safe_count, market) = items;
    let next_cursor = (items.len() as i64 == LIMIT)
        .then(|| items.last().map(|i| i.n))
        .flatten();
    Ok(Json(ReviewPage {
        items: items
            .into_iter()
            .map(|i| ReviewItemView {
                n: i.n,
                choices: choices(&i.reason, i.matches.len()),
                reason_words: db_write::review_words(&i.reason, &i.incoming, &i.matches),
                reason: i.reason,
                incoming: i.incoming,
                matches: i
                    .matches
                    .into_iter()
                    .map(|m| ReviewPerson {
                        id: m.id,
                        name: m.name,
                        email: m.email,
                        status_code: names.code(&m.status),
                        status_label: names.label(&m.status),
                        status: m.status,
                        company_name: m.company_name,
                        phone: m.phone,
                        market: domain::sales::market::Market::parse(&m.market),
                    })
                    .collect(),
            })
            .collect(),
        market,
        next_cursor,
        safe_count,
    }))
}

/// "Close safe conflicts": close every waiting row whose only doubt is that the file has another
/// status for exactly one lead. Each is merged into that lead, which keeps its own status; only
/// empty fields are filled, as for any repeat. Every other doubt still needs a person. The
/// review page's `safe_count` says beforehand how many this closes.
#[utoipa::path(
    post, path = "/api/sales/imports/{id}/review/close-safe", tag = "sales_imports",
    security(("session" = [])),
    params(("id" = String, Path, description = "Import id")),
    responses(
        (status = 200, body = ClosedSafe),
        (status = 404, description = "not_found")
    )
)]
async fn review_close_safe(
    State(state): State<AppState>,
    user: SalesUser,
    Path(id): Path<String>,
) -> Result<Json<ClosedSafe>, ApiError> {
    user.require(Cap::SalesImport)?;
    let id = parse_uuid(&id)?;
    let uid = user.0.user_id;
    let now = state.clock.now();
    let closed = with_user(&state.db, uid, async |c| {
        let job = jobs::get(c, id).await?.ok_or(ApiError::NotFound)?;
        if job.state == "staged" || job.list_id.is_none() {
            return Err(ApiError::NotFound);
        }
        let closed = db_review::close_safe(c, &job, uid, now).await?;
        if closed > 0 {
            db::audit::record(
                c,
                db::audit::AuditEntry {
                    actor: Some(uid),
                    preview_of: user.0.preview_of,
                    action: "sales.import_closed_safe",
                    target_type: "sales_import",
                    target_id: Some(id),
                    data: json!({ "closed": closed }),
                    at: now,
                },
            )
            .await?;
        }
        Ok::<_, ApiError>(closed)
    })
    .await?;
    Ok(Json(ClosedSafe { closed }))
}

/// Decide one row: merge it into the person, create a new person, skip it, or (for a row that
/// fits two people) mark the newer as a repeat entry and merge into the older, or (for a person
/// the file has at another company) merge and move them there.
#[utoipa::path(
    post, path = "/api/sales/imports/{id}/review/{n}", tag = "sales_imports",
    security(("session" = [])),
    params(
        ("id" = String, Path, description = "Import id"),
        ("n" = i32, Path, description = "The row's number")
    ),
    request_body = ReviewBody,
    responses(
        (status = 200, body = ReviewDone),
        (status = 404, description = "not_found"),
        (status = 409, description = "already_decided"),
        (status = 422, description = "not_allowed | cannot_save | no_mobile")
    )
)]
async fn review_decide(
    State(state): State<AppState>,
    user: SalesUser,
    Path((id, n)): Path<(String, i32)>,
    body: Result<Json<ReviewBody>, axum::extract::rejection::JsonRejection>,
) -> Result<Json<ReviewDone>, ApiError> {
    user.require(Cap::SalesImport)?;
    let Json(body) = body.map_err(ApiError::bad_json)?;
    let id = parse_uuid(&id)?;
    let uid = user.0.user_id;
    let now = state.clock.now();
    let d = with_user(&state.db, uid, async |c| {
        let job = jobs::get(c, id).await?.ok_or(ApiError::NotFound)?;
        if job.state == "staged" || job.list_id.is_none() {
            return Err(ApiError::NotFound);
        }
        db_review::decide(c, &job, n, body.decision, uid, now)
            .await
            .map_err(|e| match e {
                db_review::ReviewError::NotFound => ApiError::NotFound,
                db_review::ReviewError::AlreadyDecided => ApiError::Conflict("already_decided"),
                db_review::ReviewError::NotAllowed => ApiError::Unprocessable("not_allowed"),
                db_review::ReviewError::CannotSave => ApiError::Unprocessable("cannot_save"),
                db_review::ReviewError::NoMobile => ApiError::Unprocessable("no_mobile"),
                db_review::ReviewError::Db(e) => e.into(),
            })
    })
    .await?;
    Ok(Json(ReviewDone {
        outcome: d.outcome.to_string(),
        person_id: d.person_id,
    }))
}

// ------------------------------------------------------------------------------------------
// Apollo lists and import lists
// ------------------------------------------------------------------------------------------

/// The Apollo account's saved contact lists. `409 apollo_not_set_up` without the key.
#[utoipa::path(
    get, path = "/api/sales/imports/apollo/lists", tag = "sales_imports", security(("session" = [])),
    responses(
        (status = 200, body = ApolloLists),
        (status = 404, description = "not_found"),
        (status = 409, description = "apollo_not_set_up")
    )
)]
async fn apollo_lists(
    State(state): State<AppState>,
    user: SalesUser,
) -> Result<Json<ApolloLists>, ApiError> {
    user.require(Cap::SalesImport)?;
    let client = state
        .sales
        .apollo
        .client
        .clone()
        .ok_or(ApiError::Conflict("apollo_not_set_up"))?;
    // Inside the request: "busy" at once rather than a long wait (round 5, 5.3).
    let lists = client.lists_now().await.map_err(apollo_error)?;
    Ok(Json(ApolloLists {
        lists: lists
            .into_iter()
            .map(|l| ApolloListView {
                id: l.id,
                name: l.name,
                count: l.count,
            })
            .collect(),
    }))
}

/// Import lists in priority order, with what each holds and where the Imports page shows it.
/// Used-up and archived lists come in their places in the order too: the page sends the whole
/// order back when it moves a list, so their places stay.
#[utoipa::path(
    get, path = "/api/sales/lists", tag = "sales_imports", security(("session" = [])),
    responses((status = 200, body = ListsView), (status = 404, description = "not_found"))
)]
async fn lists(
    State(state): State<AppState>,
    user: SalesUser,
) -> Result<Json<ListsView>, ApiError> {
    user.require(Cap::SalesImport)?;
    let items = with_user_read_only(&state.db, user.0.user_id, async |c| {
        db_lists::with_counts(c).await
    })
    .await?;
    Ok(Json(ListsView {
        items: items.into_iter().map(list_view).collect(),
    }))
}

fn list_view(l: db_lists::ListWithCounts) -> ListView {
    let section = match l.section() {
        db_lists::ListSection::Order => ListSection::Order,
        db_lists::ListSection::UsedUp => ListSection::UsedUp,
        db_lists::ListSection::Archived => ListSection::Archived,
    };
    ListView {
        id: l.id,
        name: l.name,
        priority: l.priority,
        source: l.source,
        people: l.people,
        unassigned: l.unassigned,
        called: l.called,
        meetings: l.meetings,
        created_at: l.created_at,
        market: domain::sales::market::Market::parse(&l.market)
            .unwrap_or(domain::sales::market::Market::India),
        other_market: l.other_market,
        fresh_left: l.fresh_left,
        section,
        archived_at: l.archived_at,
    }
}

/// Put the lists in this order (priority 10, 20, 30 and so on).
#[utoipa::path(
    put, path = "/api/sales/lists/order", tag = "sales_imports", security(("session" = [])),
    request_body = OrderBody,
    responses((status = 200, body = ListsView), (status = 404, description = "not_found"))
)]
async fn lists_order(
    State(state): State<AppState>,
    user: SalesUser,
    body: Result<Json<OrderBody>, axum::extract::rejection::JsonRejection>,
) -> Result<Json<ListsView>, ApiError> {
    user.require(Cap::SalesImport)?;
    let Json(body) = body.map_err(ApiError::bad_json)?;
    let items = with_user(&state.db, user.0.user_id, async |c| {
        db_lists::set_order(c, &body.ids).await?;
        db_lists::with_counts(c).await
    })
    .await?;
    Ok(Json(ListsView {
        items: items.into_iter().map(list_view).collect(),
    }))
}

/// Rename a list.
#[utoipa::path(
    patch, path = "/api/sales/lists/{id}", tag = "sales_imports", security(("session" = [])),
    params(("id" = String, Path, description = "List id")),
    request_body = RenameBody,
    responses(
        (status = 204),
        (status = 404, description = "not_found"),
        (status = 409, description = "name_taken")
    )
)]
async fn list_rename(
    State(state): State<AppState>,
    user: SalesUser,
    Path(id): Path<String>,
    body: Result<Json<RenameBody>, axum::extract::rejection::JsonRejection>,
) -> Result<StatusCode, ApiError> {
    user.require(Cap::SalesImport)?;
    let Json(body) = body.map_err(ApiError::bad_json)?;
    let id = parse_uuid(&id)?;
    let name = clean_list_name(Some(&body.name)).ok_or(ApiError::BadBody(Some("name".into())))?;
    with_user(&state.db, user.0.user_id, async |c| {
        db_lists::rename(c, id, &name).await.map_err(|e| match e {
            db_lists::RenameError::NotFound => ApiError::NotFound,
            db_lists::RenameError::NameTaken => ApiError::Conflict("name_taken"),
            db_lists::RenameError::Db(e) => e.into(),
        })
    })
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Archive a list: it leaves the calling order and hands out no fresh leads. Its people stay as
/// they are (those with a rep keep being worked); its place is kept for Unarchive.
#[utoipa::path(
    post, path = "/api/sales/lists/{id}/archive", tag = "sales_imports", security(("session" = [])),
    params(("id" = String, Path, description = "List id")),
    responses((status = 204), (status = 404, description = "not_found"))
)]
async fn list_archive(
    State(state): State<AppState>,
    user: SalesUser,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    set_list_archived(state, user, id, true).await
}

/// Bring an archived list back to its place in the calling order (or to Used up when it has no
/// fresh lead left).
#[utoipa::path(
    post, path = "/api/sales/lists/{id}/unarchive", tag = "sales_imports", security(("session" = [])),
    params(("id" = String, Path, description = "List id")),
    responses((status = 204), (status = 404, description = "not_found"))
)]
async fn list_unarchive(
    State(state): State<AppState>,
    user: SalesUser,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    set_list_archived(state, user, id, false).await
}

async fn set_list_archived(
    state: AppState,
    user: SalesUser,
    id: String,
    archived: bool,
) -> Result<StatusCode, ApiError> {
    user.require(Cap::SalesImport)?;
    let id = parse_uuid(&id)?;
    let uid = user.0.user_id;
    let now = state.clock.now();
    with_user(&state.db, uid, async |c| {
        if !db_lists::set_archived(c, id, archived, now).await? {
            return Err(ApiError::NotFound);
        }
        db::audit::record(
            c,
            db::audit::AuditEntry {
                actor: Some(uid),
                preview_of: user.0.preview_of,
                action: if archived {
                    "sales.list_archived"
                } else {
                    "sales.list_unarchived"
                },
                target_type: "sales_list",
                target_id: Some(id),
                data: json!({}),
                at: now,
            },
        )
        .await?;
        Ok::<_, ApiError>(())
    })
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// This module's slice of the OpenAPI contract.
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(
        preview,
        recount,
        start,
        list_imports,
        get_import,
        get_preview,
        import_people,
        undo,
        review_page,
        review_close_safe,
        review_decide,
        apollo_lists,
        lists,
        lists_order,
        list_rename,
        list_archive,
        list_unarchive
    ),
    components(schemas(
        ApolloPreviewBody,
        ImportColumn,
        ImportPreview,
        ImportStaging,
        RecountBody,
        ImportRecount,
        StartBody,
        StartedImport,
        ImportView,
        UndoPreview,
        ImportList,
        ImportPersonLine,
        ImportPeoplePage,
        UndoResult,
        ReviewPerson,
        ReviewItemView,
        ReviewPage,
        ClosedSafe,
        ReviewBody,
        ReviewDone,
        ApolloListView,
        ApolloLists,
        ListView,
        ListSection,
        ListsView,
        OrderBody,
        RenameBody,
        Target,
        domain::sales::imports::MappedRow,
        domain::sales::imports::CompanyFacts,
        Decision,
        PreviewCounts
    ))
)]
pub struct Doc;
