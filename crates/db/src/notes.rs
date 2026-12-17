//! The one-line studio note on a project. Each post is a row; the newest is current, and an
//! empty body clears the note.

use chrono::{DateTime, Utc};
use domain::ids::{ProjectId, UserId};
use sqlx::PgConnection;

/// A note to post: its words, and the date the studio now expects a late step by (UX review
/// 11.2; only with words, the database enforces it).
pub struct NewNote<'a> {
    pub body: &'a str,
    pub expected_on: Option<chrono::NaiveDate>,
}

/// Post a note (at most 200 characters; the database enforces it). An empty body clears it.
/// `send_to_client` records the intent to tell the client (Plan 7 sends it); the database
/// refuses it on an empty body. Returns the new note's id, which the audit entry carries.
pub async fn post(
    conn: &mut PgConnection,
    project: ProjectId,
    body: &str,
    by: UserId,
    now: DateTime<Utc>,
    send_to_client: bool,
) -> Result<uuid::Uuid, sqlx::Error> {
    let note = NewNote {
        body,
        expected_on: None,
    };
    post_note(conn, project, note, by, now, send_to_client).await
}

/// `post`, with the expected date a late step's reason may carry (UX review 11.2).
pub async fn post_note(
    conn: &mut PgConnection,
    project: ProjectId,
    note: NewNote<'_>,
    by: UserId,
    now: DateTime<Utc>,
    send_to_client: bool,
) -> Result<uuid::Uuid, sqlx::Error> {
    sqlx::query_scalar(
        "insert into app.studio_notes \
         (studio_id, project_id, body, posted_by, posted_at, send_to_client, expected_on) \
         values (app.current_studio_id(), $1, $2, $3, $4, $5, $6) returning id",
    )
    .bind(project.as_uuid())
    .bind(note.body)
    .bind(by.as_uuid())
    .bind(now)
    .bind(send_to_client)
    .bind(note.expected_on)
    .fetch_one(conn)
    .await
}

/// The date the current note of each project says a late step is now expected by, for the
/// projects whose current note has one (UX review 11.2).
pub async fn expected_all(
    conn: &mut PgConnection,
) -> Result<std::collections::HashMap<uuid::Uuid, chrono::NaiveDate>, sqlx::Error> {
    let rows: Vec<(uuid::Uuid, Option<chrono::NaiveDate>)> = sqlx::query_as(
        "select distinct on (project_id) project_id, expected_on from app.studio_notes \
         order by project_id, posted_at desc, id desc",
    )
    .fetch_all(conn)
    .await?;
    Ok(rows
        .into_iter()
        .filter_map(|(project, on)| on.map(|d| (project, d)))
        .collect())
}

/// The Lead's sentence about a missed agreed date (owner answer 5). There is no field of its own:
/// the studio note is the one line a Lead writes for the client, so the current note is the
/// reason when it was posted on or after the agreed day (IST). An older note is about something
/// else. The studio home's "told / not told" and the client's `late.reason` both ask here.
pub fn late_reason(
    note: Option<&(String, DateTime<Utc>)>,
    agreed: chrono::NaiveDate,
) -> Option<String> {
    note.filter(|(_, at)| domain::planning::today_ist(*at) >= agreed)
        .map(|(body, _)| body.clone())
}

/// The current note of every project the caller can see, keyed by project id.
pub async fn current_all(
    conn: &mut PgConnection,
) -> Result<std::collections::HashMap<uuid::Uuid, (String, DateTime<Utc>)>, sqlx::Error> {
    let rows: Vec<(uuid::Uuid, String, DateTime<Utc>)> = sqlx::query_as(
        "select distinct on (project_id) project_id, body, posted_at from app.studio_notes \
         order by project_id, posted_at desc, id desc",
    )
    .fetch_all(conn)
    .await?;
    Ok(rows
        .into_iter()
        .filter(|(_, body, _)| !body.is_empty())
        .map(|(project, body, at)| (project, (body, at)))
        .collect())
}

/// The current note and when it was posted, if there is one.
pub async fn current(
    conn: &mut PgConnection,
    project: ProjectId,
) -> Result<Option<(String, DateTime<Utc>)>, sqlx::Error> {
    let latest: Option<(String, DateTime<Utc>)> = sqlx::query_as(
        "select body, posted_at from app.studio_notes where project_id = $1 \
         order by posted_at desc, id desc limit 1",
    )
    .bind(project.as_uuid())
    .fetch_optional(conn)
    .await?;
    Ok(latest.filter(|(body, _)| !body.is_empty()))
}
