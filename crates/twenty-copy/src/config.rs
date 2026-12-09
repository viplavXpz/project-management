//! Command line.

use std::path::PathBuf;

use chrono::{DateTime, Utc};
use uuid::Uuid;

#[derive(Debug, Clone)]
pub struct Options {
    pub twenty_url: String,
    pub portal_url: String,
    pub studio: Uuid,
    /// The Twenty workspace schema, e.g. `workspace_abc123`.
    pub schema: String,
    pub dry_run: bool,
    /// Overwrite fields that were changed in the portal since the last copy.
    pub twenty_wins: bool,
    /// Run one step only (`reps`, `lists`, `companies`, `people`, `notes`, `calls`, `flags`, `templates`).
    pub only: Option<String>,
    pub report: Option<PathBuf>,
    pub templates_out: Option<PathBuf>,
    /// Folder holding Twenty's stored files (recordings). Without it recordings are counted, not copied.
    pub files: Option<PathBuf>,
    /// Folder the recordings are copied into, laid out like the bucket (`sales/<studio>/recording/<id>`).
    pub files_out: Option<PathBuf>,
    /// The clock of the run (tests pass a fixed one).
    pub now: DateTime<Utc>,
}

impl Options {
    pub fn new(twenty_url: &str, portal_url: &str, studio: Uuid, schema: &str) -> Self {
        Options {
            twenty_url: twenty_url.to_owned(),
            portal_url: portal_url.to_owned(),
            studio,
            schema: schema.to_owned(),
            dry_run: false,
            twenty_wins: false,
            only: None,
            report: None,
            templates_out: None,
            files: None,
            files_out: None,
            now: Utc::now(),
        }
    }
}

#[derive(Debug, Clone)]
pub enum Command {
    Copy(Options),
    Verify(Options),
}

pub const USAGE: &str = "\
twenty-copy [verify] --twenty-url <url> --portal-url <url> --studio <uuid> --schema <workspace schema>
            [--dry-run] [--twenty-wins] [--only <step>] [--report <file.json>] [--templates-out <file.json>]
            [--files <twenty files folder> --files-out <folder to upload to the bucket>]

The urls may also come from the environment (TWENTY_COPY_TWENTY_URL, TWENTY_COPY_PORTAL_URL).
The portal url must log in as the schema owner (xp_migrator).";

pub fn parse<I: Iterator<Item = String>>(args: I) -> Result<Command, String> {
    let mut verify = false;
    let mut twenty_url = std::env::var("TWENTY_COPY_TWENTY_URL").ok();
    let mut portal_url = std::env::var("TWENTY_COPY_PORTAL_URL").ok();
    let mut studio = None;
    let mut schema = None;
    let mut dry_run = false;
    let mut twenty_wins = false;
    let mut only = None;
    let mut report = None;
    let mut templates_out = None;
    let mut files = None;
    let mut files_out = None;
    let mut it = args.peekable();
    if it.peek().map(String::as_str) == Some("verify") {
        verify = true;
        it.next();
    }
    while let Some(arg) = it.next() {
        let mut value = |name: &str| it.next().ok_or_else(|| format!("{name} needs a value"));
        match arg.as_str() {
            "--twenty-url" => twenty_url = Some(value("--twenty-url")?),
            "--portal-url" => portal_url = Some(value("--portal-url")?),
            "--studio" => {
                studio = Some(
                    value("--studio")?
                        .parse::<Uuid>()
                        .map_err(|_| "--studio must be a uuid".to_owned())?,
                )
            }
            "--schema" => schema = Some(value("--schema")?),
            "--only" => only = Some(value("--only")?),
            "--report" => report = Some(PathBuf::from(value("--report")?)),
            "--templates-out" => templates_out = Some(PathBuf::from(value("--templates-out")?)),
            "--files" => files = Some(PathBuf::from(value("--files")?)),
            "--files-out" => files_out = Some(PathBuf::from(value("--files-out")?)),
            "--dry-run" => dry_run = true,
            "--twenty-wins" => twenty_wins = true,
            other => return Err(format!("unknown argument {other}")),
        }
    }
    let schema = schema.ok_or("--schema is required")?;
    if schema.is_empty()
        || !schema
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_')
    {
        return Err("--schema may only hold letters, digits and underscores".into());
    }
    let mut o = Options::new(
        &twenty_url.ok_or("--twenty-url is required")?,
        &portal_url.ok_or("--portal-url is required")?,
        studio.ok_or("--studio is required")?,
        &schema,
    );
    o.dry_run = dry_run;
    o.twenty_wins = twenty_wins;
    o.only = only;
    o.report = report;
    o.templates_out = templates_out;
    if files.is_some() != files_out.is_some() {
        return Err("--files and --files-out go together".into());
    }
    o.files = files;
    o.files_out = files_out;
    Ok(if verify {
        Command::Verify(o)
    } else {
        Command::Copy(o)
    })
}
