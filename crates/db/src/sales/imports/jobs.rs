//! The import job row: state, counters and options.

use chrono::{DateTime, Utc};
use domain::ids::{StudioId, UserId};
use domain::sales::imports::Mapping;
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct ImportJob {
    pub id: Uuid,
    pub studio_id: Uuid,
    pub source: String,
    pub list_id: Option<Uuid>,
    pub list_name: Option<String>,
    pub file_name: Option<String>,
    pub apollo_list_id: Option<String>,
    pub headers: serde_json::Value,
    pub mapping: Option<serde_json::Value>,
    pub options: serde_json::Value,
    pub state: String,
    pub total: i32,
    pub done: i32,
    pub created: i32,
    pub merged: i32,
    pub skipped_no_number: i32,
    pub skipped_other: i32,
    pub review: i32,
    pub started_by: Option<Uuid>,
    pub created_at: DateTime<Utc>,
    pub started_at: Option<DateTime<Utc>>,
    pub finished_at: Option<DateTime<Utc>>,
    pub error: Option<String>,
}

pub const JOB_COLS: &str = "id, studio_id, source, list_id, list_name, file_name, apollo_list_id, \
     headers, mapping, options, state, total, done, created, merged, skipped_no_number, \
     skipped_other, review, started_by, created_at, started_at, finished_at, error";

/// What the person starting an import chose besides the mapping.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Options {
    /// Once: bring in people with no number as "No number found". Kept as it was stored, and
    /// read by nothing since 23 Dec: a row with no mobile is always left out (the owner).
    pub keep_without_number: bool,
}

impl ImportJob {
    pub fn studio(&self) -> StudioId {
        StudioId(self.studio_id)
    }

    pub fn is_apollo(&self) -> bool {
        self.source == "apollo"
    }

    pub fn header_list(&self) -> Vec<String> {
        serde_json::from_value(self.headers.clone()).unwrap_or_default()
    }

    pub fn mapping(&self) -> Mapping {
        self.mapping
            .clone()
            .and_then(|m| serde_json::from_value(m).ok())
            .unwrap_or_default()
    }

    pub fn options(&self) -> Options {
        serde_json::from_value(self.options.clone()).unwrap_or_default()
    }

    pub fn started_by_user(&self) -> Option<UserId> {
        self.started_by.map(UserId)
    }

    /// When the person last asked for this Apollo preview (round 5, 5.1): `options.apollo_polled_at`,
    /// else when it was made.
    pub fn polled_at(&self) -> DateTime<Utc> {
        self.options
            .get(POLLED_AT)
            .and_then(|v| serde_json::from_value::<DateTime<Utc>>(v.clone()).ok())
            .unwrap_or(self.created_at)
    }
}

/// The key of [`ImportJob::polled_at`] in a staged Apollo job's options.
const POLLED_AT: &str = "apollo_polled_at";

/// Make the staging job (state `staged`) for an upload or an Apollo list.
#[allow(clippy::too_many_arguments)]
pub async fn create_staged(
    conn: &mut PgConnection,
    studio: StudioId,
    source: &str,
    file_name: Option<&str>,
    apollo_list_id: Option<&str>,
    headers: &[String],
    by: UserId,
    now: DateTime<Utc>,
) -> Result<Uuid, sqlx::Error> {
    sqlx::query_scalar(
        "insert into app.sales_import_jobs \
           (studio_id, source, file_name, apollo_list_id, headers, started_by, created_at) \
         values ($1, $2, $3, $4, $5, $6, $7) returning id",
    )
    .bind(studio.as_uuid())
    .bind(source)
    .bind(file_name)
    .bind(apollo_list_id)
    .bind(serde_json::json!(headers))
    .bind(by.as_uuid())
    .bind(now)
    .fetch_one(conn)
    .await
}

pub async fn get(conn: &mut PgConnection, id: Uuid) -> Result<Option<ImportJob>, sqlx::Error> {
    sqlx::query_as(&format!(
        "select {JOB_COLS} from app.sales_import_jobs where id = $1"
    ))
    .bind(id)
    .fetch_optional(conn)
    .await
}

/// Remember that the person asked for this Apollo preview now (round 5, 5.1): a reading nobody
/// asks after for a while stops ([`ImportJob::polled_at`]).
pub async fn touch_polled(
    conn: &mut PgConnection,
    id: Uuid,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "update app.sales_import_jobs \
         set options = options || jsonb_build_object($2::text, $3::jsonb) \
         where id = $1 and state = 'staged' and source = 'apollo'",
    )
    .bind(id)
    .bind(POLLED_AT)
    .bind(serde_json::json!(now))
    .execute(conn)
    .await?;
    Ok(())
}

/// One Apollo preview of a list is made at a time per person (round 5, 5.1): hold this until
/// the transaction ends, then look for a live one ([`live_apollo_preview`]) before making one.
pub async fn lock_apollo_preview(
    conn: &mut PgConnection,
    apollo_list_id: &str,
    by: UserId,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "select pg_advisory_xact_lock(hashtextextended( \
           'sales_apollo_preview:' || $1::text || ':' || $2::text, 0))",
    )
    .bind(by.as_uuid())
    .bind(apollo_list_id)
    .execute(conn)
    .await?;
    Ok(())
}

/// The person's Apollo preview of this list that is still being read and was asked after since
/// `since` (round 5, 5.1): a second press goes on with it instead of reading the list again.
pub async fn live_apollo_preview(
    conn: &mut PgConnection,
    apollo_list_id: &str,
    by: UserId,
    since: DateTime<Utc>,
) -> Result<Option<Uuid>, sqlx::Error> {
    sqlx::query_scalar(
        "select id from app.sales_import_jobs \
         where source = 'apollo' and state = 'staged' and apollo_list_id = $1 \
           and started_by = $2 \
           and coalesce((options -> 'apollo_stage' ->> 'staging')::boolean, false) \
           and (options -> 'apollo_stage' ->> 'error') is null \
           and coalesce((options ->> 'apollo_polled_at')::timestamptz, created_at) > $3 \
         order by created_at desc, id desc limit 1",
    )
    .bind(apollo_list_id)
    .bind(by.as_uuid())
    .bind(since)
    .fetch_optional(conn)
    .await
}

/// Whether a job of `kind` that reads the preview `id` is still queued or running (round 6,
/// 5.3): a reading whose job died at the runner (a panic, a timeout, a killed process on its last
/// attempt) has none, and would otherwise say "still reading" for good. In the sales system
/// context (`app.sales_jobs` is read there). Each run queues the next before it ends, so a live
/// reading always has one.
pub async fn stage_job_pending(
    conn: &mut PgConnection,
    kind: &str,
    id: Uuid,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "select exists (select 1 from app.sales_jobs \
           where kind = $1 and (status = 'queued' or status = 'running') \
             and payload ->> 'job_id' = $2::text)",
    )
    .bind(kind)
    .bind(id)
    .fetch_one(conn)
    .await
}

/// The newest imports (staged previews that were never started are left out).
pub async fn recent(conn: &mut PgConnection, limit: i64) -> Result<Vec<ImportJob>, sqlx::Error> {
    sqlx::query_as(&format!(
        "select {JOB_COLS} from app.sales_import_jobs where state <> 'staged' \
         order by created_at desc, id desc limit $1"
    ))
    .bind(limit.clamp(1, 200))
    .fetch_all(conn)
    .await
}

pub async fn set_total(conn: &mut PgConnection, id: Uuid, total: i32) -> Result<(), sqlx::Error> {
    sqlx::query("update app.sales_import_jobs set total = $2 where id = $1")
        .bind(id)
        .bind(total)
        .execute(conn)
        .await?;
    Ok(())
}

/// Rows of the job not yet decided by a person (review rows waiting).
pub async fn open_reviews(conn: &mut PgConnection, id: Uuid) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar(
        "select count(*) from app.sales_import_rows \
         where job_id = $1 and outcome = 'review'",
    )
    .bind(id)
    .fetch_one(conn)
    .await
}

/// Staged → running, with the list, the mapping and the options. `false` when the job is not
/// staged any more (started already).
pub async fn mark_started(
    conn: &mut PgConnection,
    id: Uuid,
    list_id: Uuid,
    list_name: &str,
    mapping: Option<&Mapping>,
    options: &Options,
    now: DateTime<Utc>,
) -> Result<bool, sqlx::Error> {
    let r = sqlx::query(
        "update app.sales_import_jobs set state = 'running', list_id = $2, list_name = $3, \
           mapping = $4, options = $5, started_at = $6 \
         where id = $1 and state = 'staged'",
    )
    .bind(id)
    .bind(list_id)
    .bind(list_name)
    .bind(mapping.map(|m| serde_json::json!(m)))
    .bind(serde_json::json!(options))
    .bind(now)
    .execute(conn)
    .await?;
    Ok(r.rows_affected() == 1)
}

/// Remember a mapping and options chosen while the job is still staged (a recount).
pub async fn set_choice(
    conn: &mut PgConnection,
    id: Uuid,
    mapping: Option<&Mapping>,
    options: &Options,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "update app.sales_import_jobs set mapping = $2, options = $3 \
         where id = $1 and state = 'staged'",
    )
    .bind(id)
    .bind(mapping.map(|m| serde_json::json!(m)))
    .bind(serde_json::json!(options))
    .execute(conn)
    .await?;
    Ok(())
}

pub async fn mark_failed(
    conn: &mut PgConnection,
    id: Uuid,
    error: &str,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "update app.sales_import_jobs set state = 'failed', error = left($2, 2000), finished_at = $3 \
         where id = $1 and state = 'running'",
    )
    .bind(id)
    .bind(error)
    .bind(now)
    .execute(conn)
    .await?;
    Ok(())
}

/// Delete previews that were never started and are older than `before` (their rows go too).
pub async fn purge_stale_staged(
    conn: &mut PgConnection,
    before: DateTime<Utc>,
) -> Result<u64, sqlx::Error> {
    let r =
        sqlx::query("delete from app.sales_import_jobs where state = 'staged' and created_at < $1")
            .bind(before)
            .execute(conn)
            .await?;
    Ok(r.rows_affected())
}

/// Delete one staged job (a preview that could not be read).
pub async fn delete_staged(conn: &mut PgConnection, id: Uuid) -> Result<(), sqlx::Error> {
    sqlx::query("delete from app.sales_import_jobs where id = $1 and state = 'staged'")
        .bind(id)
        .execute(conn)
        .await?;
    Ok(())
}
