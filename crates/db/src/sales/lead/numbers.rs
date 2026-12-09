//! The numbers page's aggregates, grouped in SQL by `app.sales_numbers` (a definer function
//! that checks `sales.numbers` / `sales.see_all` inside; a rep's row-level security would hide
//! their colleagues' rows).

use chrono::NaiveDate;
use domain::ids::StudioId;
use domain::sales::lead::numbers::{By, Counts};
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
) -> Result<Vec<Cut>, sqlx::Error> {
    let rows: Vec<CutRow> = sqlx::query_as(
        "select k, label, dials, people_called, pickups, talk_s, meetings, discovery_done, \
                onboarded, not_going_ahead, people \
         from app.sales_numbers($1, $2, $3, $4, $5)",
    )
    .bind(studio.as_uuid())
    .bind(from)
    .bind(to)
    .bind(by.as_str())
    .bind(rep)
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
                },
                people,
            },
        )
        .collect())
}

/// Reasons for "not going ahead" in the range, most common first.
pub async fn reasons(
    conn: &mut PgConnection,
    studio: StudioId,
    from: NaiveDate,
    to: NaiveDate,
    rep: Option<Uuid>,
) -> Result<Vec<(String, i64)>, sqlx::Error> {
    sqlx::query_as("select reason, n from app.sales_numbers_reasons($1, $2, $3, $4)")
        .bind(studio.as_uuid())
        .bind(from)
        .bind(to)
        .bind(rep)
        .fetch_all(conn)
        .await
}
