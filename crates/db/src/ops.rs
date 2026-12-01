//! Operations reads (Plan 8). H4: the burst query (D9). H7 adds recipients, alerts and the
//! rest of the watchdog's reads here.

use chrono::{DateTime, Utc};
use domain::ids::{StudioId, UserId};
use sqlx::PgConnection;
use uuid::Uuid;

/// One recorder who wrote at least the threshold of on-behalf records within the window.
/// Studio-internal: a studio name, a count, instants and project codes; never a note.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Burst {
    pub studio: StudioId,
    pub recorded_by: UserId,
    pub name: String,
    pub n: i32,
    pub first_at: DateTime<Utc>,
    pub last_at: DateTime<Utc>,
    /// Project codes, sorted.
    pub projects: Vec<String>,
}

type BurstRow = (
    Uuid,
    Uuid,
    String,
    i32,
    DateTime<Utc>,
    DateTime<Utc>,
    Vec<String>,
);

/// Recorders with at least `threshold` records in `(now - window, now]` (`app.ops_record_bursts`).
/// Needs a role allowed to execute it: the owner, or `xp_ops` once H7 grants it; `xp_app`
/// cannot.
pub async fn record_bursts(
    conn: &mut PgConnection,
    window: chrono::Duration,
    threshold: i32,
    now: DateTime<Utc>,
) -> Result<Vec<Burst>, sqlx::Error> {
    let rows: Vec<BurstRow> = sqlx::query_as(
        "select studio_id, recorded_by, name, n, first_at, last_at, projects \
         from app.ops_record_bursts(make_interval(secs => $1), $2, $3)",
    )
    .bind(window.num_milliseconds() as f64 / 1000.0)
    .bind(threshold)
    .bind(now)
    .fetch_all(conn)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(studio, by, name, n, first_at, last_at, projects)| Burst {
            studio: StudioId(studio),
            recorded_by: UserId(by),
            name,
            n,
            first_at,
            last_at,
            projects,
        })
        .collect())
}
