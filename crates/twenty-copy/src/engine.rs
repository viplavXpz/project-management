//! The re-runnable write: insert a row the first time, and on later runs update only the
//! fields that changed in Twenty and were not changed in the portal since (unless
//! `--twenty-wins`).
//!
//! For each copied row the tool keeps, in its own schema `twenty_copy`, what it read from
//! Twenty (`source`) and what the portal row held right after it wrote (`written`). On the next
//! run a field is
//! - left alone when Twenty did not change it;
//! - written when Twenty changed it and the portal still holds `written`;
//! - kept as the portal has it when Twenty changed it but somebody edited it here since
//!   (written when `--twenty-wins`).

use chrono::{DateTime, Utc};
use serde_json::{Map, Value};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::{Error, Result};

pub type Fields = Map<String, Value>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Created(Uuid),
    Updated(Uuid),
    Unchanged(Uuid),
    /// `insert: false` and no row with this `twenty_id`.
    Missing,
}

impl Outcome {
    pub fn id(&self) -> Option<Uuid> {
        match self {
            Outcome::Created(i) | Outcome::Updated(i) | Outcome::Unchanged(i) => Some(*i),
            Outcome::Missing => None,
        }
    }
}

/// One kind of copied row.
#[derive(Debug, Clone, Copy)]
pub struct Spec {
    /// Table inside schema `app`.
    pub table: &'static str,
    /// Key of the copy state: normally the table, but one table can hold two kinds.
    pub kind: &'static str,
    /// Create the row when it does not exist (otherwise only update an existing one).
    pub insert: bool,
}

pub async fn ensure_state(conn: &mut PgConnection) -> Result<()> {
    for sql in [
        "create schema if not exists twenty_copy",
        "create table if not exists twenty_copy.row_state (\
            studio_id uuid not null, kind text not null, twenty_id text not null, \
            source jsonb not null, written jsonb not null, copied_at timestamptz not null, \
            primary key (studio_id, kind, twenty_id))",
    ] {
        sqlx::query(sql).execute(&mut *conn).await?;
    }
    Ok(())
}

fn check_ident(name: &str) -> Result<()> {
    if name.is_empty()
        || !name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
    {
        return Err(Error::Other(format!("bad column name {name}")));
    }
    Ok(())
}

fn parse(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or(Value::Null)
}

/// The columns of `keys` as the portal holds them now.
async fn snapshot(
    conn: &mut PgConnection,
    table: &str,
    id: Uuid,
    keys: impl Iterator<Item = &String>,
) -> Result<Fields> {
    let text: String = sqlx::query_scalar(&format!(
        "select to_jsonb(t)::text from app.{table} t where t.id = $1"
    ))
    .bind(id)
    .fetch_one(conn)
    .await?;
    let all = parse(&text);
    let mut out = Fields::new();
    for k in keys {
        out.insert(k.clone(), all.get(k).cloned().unwrap_or(Value::Null));
    }
    Ok(out)
}

pub async fn apply(
    conn: &mut PgConnection,
    studio: Uuid,
    now: DateTime<Utc>,
    twenty_wins: bool,
    spec: Spec,
    twenty_id: &str,
    fields: &Fields,
) -> Result<Outcome> {
    for k in fields.keys() {
        check_ident(k)?;
    }
    // A company merged into another in the portal is found by its Twenty id there (0097).
    let merged = if spec.table == "company_rows" {
        " or $2 = any (t.merged_twenty_ids)"
    } else {
        ""
    };
    let existing: Option<(Uuid, String)> = sqlx::query_as(&format!(
        "select id, (to_jsonb(t) - 'merged_twenty_ids')::text from app.{} t \
         where studio_id = $1 and (twenty_id = $2{merged}) order by twenty_id = $2 desc limit 1",
        spec.table
    ))
    .bind(studio)
    .bind(twenty_id)
    .fetch_optional(&mut *conn)
    .await?;

    let Some((id, current_text)) = existing else {
        if !spec.insert {
            return Ok(Outcome::Missing);
        }
        let cols: Vec<&String> = fields.keys().collect();
        let col_list = cols
            .iter()
            .map(|c| c.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        let sel_list = cols
            .iter()
            .map(|c| format!("r.{c}"))
            .collect::<Vec<_>>()
            .join(", ");
        let sep = if cols.is_empty() { "" } else { ", " };
        let id: Uuid = sqlx::query_scalar(&format!(
            "insert into app.{t} (studio_id, twenty_id{sep}{col_list}) \
             select $1, $2{sep}{sel_list} from jsonb_populate_record(null::app.{t}, $3::jsonb) r \
             returning id",
            t = spec.table
        ))
        .bind(studio)
        .bind(twenty_id)
        .bind(Value::Object(fields.clone()).to_string())
        .fetch_one(&mut *conn)
        .await?;
        let written = snapshot(conn, spec.table, id, fields.keys()).await?;
        save_state(conn, studio, spec.kind, twenty_id, fields, &written, now).await?;
        return Ok(Outcome::Created(id));
    };

    let current = parse(&current_text);
    let state: Option<(String, String)> = sqlx::query_as(
        "select source::text, written::text from twenty_copy.row_state \
         where studio_id = $1 and kind = $2 and twenty_id = $3",
    )
    .bind(studio)
    .bind(spec.kind)
    .bind(twenty_id)
    .fetch_optional(&mut *conn)
    .await?;
    let (old_source, old_written) = match &state {
        Some((s, w)) => (parse(s), parse(w)),
        None => (Value::Null, Value::Null),
    };

    let mut to_write = Fields::new();
    let mut new_written = Fields::new();
    for (k, v) in fields {
        let source_changed = old_source.get(k) != Some(v);
        let portal_untouched = match old_written.get(k) {
            Some(w) => current.get(k) == Some(w),
            None => false,
        };
        let write = if twenty_wins {
            source_changed || !portal_untouched
        } else {
            // No state at all: nothing to protect, bring the row in line.
            state.is_none() || (source_changed && portal_untouched)
        };
        if write {
            to_write.insert(k.clone(), v.clone());
        } else if let Some(w) = old_written.get(k) {
            new_written.insert(k.clone(), w.clone());
        }
    }

    if !to_write.is_empty() {
        let sets = to_write
            .keys()
            .map(|c| format!("{c} = r.{c}"))
            .collect::<Vec<_>>()
            .join(", ");
        sqlx::query(&format!(
            "update app.{t} t set {sets} \
             from jsonb_populate_record(null::app.{t}, $2::jsonb) r where t.id = $1",
            t = spec.table
        ))
        .bind(id)
        .bind(Value::Object(to_write.clone()).to_string())
        .execute(&mut *conn)
        .await?;
        let fresh = snapshot(conn, spec.table, id, to_write.keys()).await?;
        for (k, v) in fresh {
            new_written.insert(k, v);
        }
    }

    // Nothing to record when nothing at all differs and the state is current.
    let state_current = state.is_some() && old_source == Value::Object(fields.clone());
    if !state_current || !to_write.is_empty() {
        save_state(
            conn,
            studio,
            spec.kind,
            twenty_id,
            fields,
            &new_written,
            now,
        )
        .await?;
    }
    Ok(if to_write.is_empty() {
        Outcome::Unchanged(id)
    } else {
        Outcome::Updated(id)
    })
}

async fn save_state(
    conn: &mut PgConnection,
    studio: Uuid,
    kind: &str,
    twenty_id: &str,
    source: &Fields,
    written: &Fields,
    now: DateTime<Utc>,
) -> Result<()> {
    sqlx::query(
        "insert into twenty_copy.row_state (studio_id, kind, twenty_id, source, written, copied_at) \
         values ($1, $2, $3, $4::jsonb, $5::jsonb, $6) \
         on conflict (studio_id, kind, twenty_id) \
         do update set source = excluded.source, written = excluded.written, copied_at = excluded.copied_at",
    )
    .bind(studio)
    .bind(kind)
    .bind(twenty_id)
    .bind(Value::Object(source.clone()).to_string())
    .bind(Value::Object(written.clone()).to_string())
    .bind(now)
    .execute(conn)
    .await?;
    Ok(())
}
