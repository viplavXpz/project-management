//! The numbers page's aggregates, grouped in SQL by `app.sales_numbers` (a definer function
//! that checks `sales.numbers` / `sales.see_all` inside; a rep's row-level security would hide
//! their colleagues' rows).

use chrono::NaiveDate;
use domain::ids::StudioId;
use domain::sales::lead::numbers::{By, Counts};
use domain::sales::market::Market;
use sqlx::PgConnection;
use uuid::Uuid;

/// One cut of the numbers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cut {
    pub key: String,
    pub label: String,
    pub counts: Counts,
    /// People in the list, when cut by list.
    pub people: Option<i64>,
}

type CutRow = (
    String,
    String,
    i64,
    i64,
    i64,
    i64,
    i64,
    i64,
    i64,
    i64,
    Option<i64>,
);

/// The cuts in `from..=to` (the reps' local dates), `rep` limiting them to one rep. A caller
/// without `sales.numbers` always gets their own numbers by week (the function forces it).
pub async fn cuts(
    conn: &mut PgConnection,
    studio: StudioId,
    from: NaiveDate,
    to: NaiveDate,
    by: By,
    rep: Option<Uuid>,
    market: Option<Market>,
) -> Result<Vec<Cut>, sqlx::Error> {
    let rows: Vec<CutRow> = sqlx::query_as(
        "select k, label, dials, people_called, pickups, talk_s, meetings, discovery_done, \
                onboarded, not_going_ahead, people \
         from app.sales_numbers($1, $2, $3, $4, $5, $6)",
    )
    .bind(studio.as_uuid())
    .bind(from)
    .bind(to)
    .bind(by.as_str())
    .bind(rep)
    .bind(market.map(Market::as_str))
    .fetch_all(conn)
    .await?;
    Ok(rows
        .into_iter()
        .map(
            |(
                key,
                label,
                dials,
                people_called,
                pickups,
                talk_s,
                meetings,
                disc,
                onb,
                lost,
                people,
            )| Cut {
                key,
                label,
                counts: Counts {
                    dials,
                    people_called,
                    pickups,
                    talk_s,
                    meetings,
                    discovery_done: disc,
                    onboarded: onb,
                    not_going_ahead: lost,
                    emails_sent: 0,
                },
                people,
            },
        )
        .collect())
}

/// The whole team's cuts by `by`, each split by the market of the leads worked (one pass): (the
/// cut, the leads' market; `None` for calls to no lead). `market` limits them to one market.
pub async fn cuts_by_market(
    conn: &mut PgConnection,
    studio: StudioId,
    from: NaiveDate,
    to: NaiveDate,
    by: By,
    market: Option<Market>,
) -> Result<Vec<(Cut, Option<Market>)>, sqlx::Error> {
    let rows: Vec<CutRow> = sqlx::query_as(
        "select k, label, dials, people_called, pickups, talk_s, meetings, discovery_done, \
                onboarded, not_going_ahead, people \
         from app.sales_numbers($1, $2, $3, $4, null, $5)",
    )
    .bind(studio.as_uuid())
    .bind(from)
    .bind(to)
    .bind(format!("{}:market", by.as_str()))
    .bind(market.map(Market::as_str))
    .fetch_all(conn)
    .await?;
    Ok(rows
        .into_iter()
        .map(
            |(
                key,
                label,
                dials,
                people_called,
                pickups,
                talk_s,
                meetings,
                disc,
                onb,
                lost,
                people,
            )| {
                let (k, m) = key.rsplit_once('|').unwrap_or((key.as_str(), ""));
                (
                    Cut {
                        key: k.to_string(),
                        label,
                        counts: Counts {
                            dials,
                            people_called,
                            pickups,
                            talk_s,
                            meetings,
                            discovery_done: disc,
                            onboarded: onb,
                            not_going_ahead: lost,
                            emails_sent: 0,
                        },
                        people,
                    },
                    Market::parse(m),
                )
            },
        )
        .collect())
}

/// Emails sent on the IST days `from..=to`, cut as [`cuts`] cuts (`by_market`: keyed
/// `key|market`): (key, label, how many). A caller without the team's numbers gets their own by
/// week.
#[allow(clippy::too_many_arguments)]
pub async fn emails(
    conn: &mut PgConnection,
    studio: StudioId,
    from: NaiveDate,
    to: NaiveDate,
    by: By,
    by_market: bool,
    rep: Option<Uuid>,
    market: Option<Market>,
) -> Result<Vec<(String, String, i64)>, sqlx::Error> {
    let by = if by_market {
        format!("{}:market", by.as_str())
    } else {
        by.as_str().to_string()
    };
    sqlx::query_as("select k, label, n from app.sales_email_counts($1, $2, $3, $4, $5, $6)")
        .bind(studio.as_uuid())
        .bind(from)
        .bind(to)
        .bind(by)
        .bind(rep)
        .bind(market.map(Market::as_str))
        .fetch_all(conn)
        .await
}

/// Reasons for "not going ahead" in the range, most common first.
pub async fn reasons(
    conn: &mut PgConnection,
    studio: StudioId,
    from: NaiveDate,
    to: NaiveDate,
    rep: Option<Uuid>,
    market: Option<Market>,
) -> Result<Vec<(String, i64)>, sqlx::Error> {
    sqlx::query_as("select reason, n from app.sales_numbers_reasons($1, $2, $3, $4, $5)")
        .bind(studio.as_uuid())
        .bind(from)
        .bind(to)
        .bind(rep)
        .bind(market.map(Market::as_str))
        .fetch_all(conn)
        .await
}
