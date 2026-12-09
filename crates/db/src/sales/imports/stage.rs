//! Staged rows: what a file or an Apollo list held, row by row, before anything is written to
//! people.

use domain::ids::StudioId;
use domain::sales::imports::MappedRow;
use serde_json::{Value, json};
use sqlx::PgConnection;
use uuid::Uuid;

/// The staged form of a row.
#[derive(Debug, Clone, PartialEq)]
pub enum Staged {
    /// A spreadsheet row: its cells, read through the mapping chosen later.
    Cells(Vec<String>),
    /// An Apollo contact, already a person's fields.
    Mapped(Box<MappedRow>),
}

impl Staged {
    pub fn to_json(&self) -> Value {
        match self {
            Staged::Cells(c) => json!({ "cells": c }),
            Staged::Mapped(m) => json!({ "mapped": m }),
        }
    }

    pub fn from_json(v: &Value) -> Option<Staged> {
        if let Some(c) = v.get("cells") {
            return serde_json::from_value(c.clone()).ok().map(Staged::Cells);
        }
        v.get("mapped")
            .and_then(|m| serde_json::from_value(m.clone()).ok())
            .map(|m| Staged::Mapped(Box::new(m)))
    }
}

/// Stage rows `(n, data)` in one statement (callers send at most [`super::STAGE_CHUNK`]).
pub async fn insert_rows(
    conn: &mut PgConnection,
    studio: StudioId,
    job: Uuid,
    rows: &[(i32, Staged)],
) -> Result<(), sqlx::Error> {
    if rows.is_empty() {
        return Ok(());
    }
    let ns: Vec<i32> = rows.iter().map(|(n, _)| *n).collect();
    let data: Vec<Value> = rows.iter().map(|(_, s)| s.to_json()).collect();
    sqlx::query(
        "insert into app.sales_import_rows (job_id, studio_id, n, data) \
         select $1, $2, n, d from unnest($3::int[], $4::jsonb[]) as t(n, d)",
    )
    .bind(job)
    .bind(studio.as_uuid())
    .bind(&ns)
    .bind(&data)
    .execute(conn)
    .await?;
    Ok(())
}

/// A page of staged rows after row `after_n`, in order.
pub async fn page(
    conn: &mut PgConnection,
    job: Uuid,
    after_n: i32,
    limit: i64,
) -> Result<Vec<(i32, Staged)>, sqlx::Error> {
    let rows: Vec<(i32, Value)> = sqlx::query_as(
        "select n, data from app.sales_import_rows where job_id = $1 and n > $2 \
         order by n limit $3",
    )
    .bind(job)
    .bind(after_n)
    .bind(limit)
    .fetch_all(conn)
    .await?;
    Ok(rows
        .into_iter()
        .filter_map(|(n, v)| Staged::from_json(&v).map(|s| (n, s)))
        .collect())
}

/// How many rows are staged.
pub async fn count(conn: &mut PgConnection, job: Uuid) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar("select count(*) from app.sales_import_rows where job_id = $1")
        .bind(job)
        .fetch_one(conn)
        .await
}
