//! Live updates (Plan 7 S6; D21–D25): hints written by the statement-level triggers of 0028
//! into `app.live_events`, read with the gap-free transaction-horizon cursor (`app.live_read`),
//! filtered per connection ([`filter`]) and streamed as server-sent events on `GET /api/live`
//! (`routes::live`). A hint is ids only (topic, project, subject): the browser refetches through
//! the audience-exact endpoints, which already decide what each side sees.

pub mod filter;
pub mod hub;

pub use hub::{Hub, HubEvent, LiveTiming};

use domain::ids::{ProjectId, UserId};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use uuid::Uuid;

/// Who may receive a hint (the `audience` column).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Audience {
    Studio,
    Client,
    Both,
    /// One person (`Hint::user`).
    User,
    /// Sales CRM: holders of `sales.see_all` (the sales lead, Admin).
    SalesAll,
}

impl Audience {
    fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "studio" => Audience::Studio,
            "client" => Audience::Client,
            "both" => Audience::Both,
            "user" => Audience::User,
            "sales_all" => Audience::SalesAll,
            _ => return None,
        })
    }
}

/// What changed (the `topic` column; the browser maps it to the data to refetch).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Topic {
    Project,
    Planning,
    Schedule,
    Versions,
    Comments,
    Review,
    History,
    Work,
    Notices,
    Access,
    // Sales CRM (never about a project).
    SalesToday,
    SalesInbox,
    SalesPerson,
    SalesCalls,
    SalesBoard,
}

impl Topic {
    fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "project" => Topic::Project,
            "planning" => Topic::Planning,
            "schedule" => Topic::Schedule,
            "versions" => Topic::Versions,
            "comments" => Topic::Comments,
            "review" => Topic::Review,
            "history" => Topic::History,
            "work" => Topic::Work,
            "notices" => Topic::Notices,
            "access" => Topic::Access,
            "sales_today" => Topic::SalesToday,
            "sales_inbox" => Topic::SalesInbox,
            "sales_person" => Topic::SalesPerson,
            "sales_calls" => Topic::SalesCalls,
            "sales_board" => Topic::SalesBoard,
            _ => return None,
        })
    }
}

/// One hint row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hint {
    /// The writing transaction (the cursor unit): a stream skips hints below its cursor.
    pub txid: u64,
    pub project: Option<ProjectId>,
    pub audience: Audience,
    pub user: Option<UserId>,
    pub topic: Topic,
    pub subject: Option<Uuid>,
}

/// Every hint with `from <= txid < to`, in `(txid, id)` order. `to` is the next cursor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Batch {
    pub from: u64,
    pub to: u64,
    pub hints: Vec<Hint>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReadOutcome {
    Batch(Batch),
    /// Hints from `from` on were pruned (D23): the reader must reset.
    TooOld {
        horizon: u64,
    },
}

/// The wire form of a cursor: `h.<xid8 decimal>` (opaque to the browser).
pub fn cursor_str(c: u64) -> String {
    format!("h.{c}")
}

/// Parse a wire cursor; anything else is `None`.
pub fn parse_cursor(s: &str) -> Option<u64> {
    let digits = s.trim().strip_prefix("h.")?;
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

#[derive(Deserialize)]
struct RawHint {
    txid: String,
    project: Option<Uuid>,
    audience: String,
    user: Option<Uuid>,
    topic: String,
    subject: Option<Uuid>,
}

/// Read hints from `from` through `app.live_read` (at most about `limit`; one transaction
/// larger than the limit comes whole). Rows with an unknown audience or topic are dropped
/// (0028's checks make them impossible).
pub async fn read(db: &PgPool, from: u64, limit: i64) -> Result<ReadOutcome, sqlx::Error> {
    let limit = i32::try_from(limit.clamp(1, i64::from(i32::MAX))).unwrap_or(i32::MAX);
    let (horizon, too_old, events): (String, bool, serde_json::Value) = sqlx::query_as(
        "select horizon::text, too_old, events from app.live_read($1::text::xid8, $2)",
    )
    .bind(from.to_string())
    .bind(limit)
    .fetch_one(db)
    .await?;
    let horizon = parse_xid(&horizon)?;
    if too_old {
        return Ok(ReadOutcome::TooOld { horizon });
    }
    let raw: Vec<RawHint> =
        serde_json::from_value(events).map_err(|e| sqlx::Error::Decode(Box::new(e)))?;
    let hints = raw
        .into_iter()
        .filter_map(|r| {
            Some(Hint {
                txid: r.txid.parse().ok()?,
                project: r.project.map(ProjectId),
                audience: Audience::parse(&r.audience)?,
                user: r.user.map(UserId),
                topic: Topic::parse(&r.topic)?,
                subject: r.subject,
            })
        })
        .collect();
    Ok(ReadOutcome::Batch(Batch {
        from,
        to: horizon,
        hints,
    }))
}

/// The current transaction horizon: every transaction below it has finished.
pub async fn current_horizon(db: &PgPool) -> Result<u64, sqlx::Error> {
    let h: String = sqlx::query_scalar("select pg_snapshot_xmin(pg_current_snapshot())::text")
        .fetch_one(db)
        .await?;
    parse_xid(&h)
}

fn parse_xid(s: &str) -> Result<u64, sqlx::Error> {
    s.parse()
        .map_err(|e: std::num::ParseIntError| sqlx::Error::Decode(Box::new(e)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cursors_round_trip_and_refuse_anything_else() {
        assert_eq!(parse_cursor(&cursor_str(0)), Some(0));
        assert_eq!(parse_cursor(&cursor_str(123_456)), Some(123_456));
        assert_eq!(parse_cursor(" h.42 "), Some(42));
        for bad in [
            "",
            "h.",
            "42",
            "h.-1",
            "h.4x",
            "x.42",
            "h.99999999999999999999999",
        ] {
            assert_eq!(parse_cursor(bad), None, "{bad}");
        }
    }
}
