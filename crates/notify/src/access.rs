//! The notice that a freelancer's access ends (UX redesign S3): three days before, in the app and
//! by email, once per end date. A scan that missed the day (the notifier was down, or the end was
//! set late) catches up until the last day. A new end date is a new notice.

use chrono::{DateTime, Days, NaiveTime, Utc};
use domain::planning::today_ist;
use serde_json::json;
use sqlx::PgPool;
use uuid::Uuid;

use crate::NotifyError;

/// How many days before the last day of access the person is told.
pub const DAYS_BEFORE: u64 = 3;

/// The scan runs at or after this IST time.
pub const SCAN_AT_IST: NaiveTime = NaiveTime::from_hms_opt(9, 0, 0).unwrap();

/// Whether the day's scan may run at `now`.
pub fn due_now(now: DateTime<Utc>) -> bool {
    now.with_timezone(&domain::clock::studio_tz()).time() >= SCAN_AT_IST
}

/// Write one outbox row per freelancer whose access ends within [`DAYS_BEFORE`] days and who was
/// not told yet. Returns the number of new rows; running it again changes nothing.
pub async fn scan(db: &PgPool, now: DateTime<Utc>) -> Result<u32, NotifyError> {
    if !due_now(now) {
        return Ok(0);
    }
    // Who waits for a checker whose last day went by, or whose role no longer reaches the project,
    // gets the request back (migration 0049; a deactivation ends it at once).
    let ended: i32 = sqlx::query_scalar("select app.end_stranded_qc($1)")
        .bind(now)
        .fetch_one(db)
        .await?;
    if ended > 0 {
        tracing::info!(requests = ended, "QC requests without a checker ended");
    }
    let today = today_ist(now);
    let until = today
        .checked_add_days(Days::new(DAYS_BEFORE))
        .unwrap_or(today);
    let people: Vec<(Uuid, Uuid, chrono::NaiveDate)> = sqlx::query_as(
        "select m.studio_id, m.user_id, m.access_ends_on from app.studio_memberships m \
         join app.users u on u.id = m.user_id and u.studio_id = m.studio_id \
         where u.status = 'active' and m.is_freelancer \
           and m.access_ends_on between $1 and $2 order by m.user_id",
    )
    .bind(today)
    .bind(until)
    .fetch_all(db)
    .await?;
    let mut written = 0;
    for (studio, user, ends_on) in people {
        let n = sqlx::query(
            "insert into app.notify_outbox \
               (studio_id, source, action, subject_type, subject_id, data, at, dedupe_key) \
             values ($1, 'scan', 'access_ending', 'user', $2, $3, $4, $5) \
             on conflict (studio_id, dedupe_key) do nothing",
        )
        .bind(studio)
        .bind(user)
        .bind(json!({ "event": "access_ending", "ends_on": ends_on }))
        .bind(now)
        .bind(format!("access_ending:{user}:{ends_on}"))
        .execute(db)
        .await?
        .rows_affected();
        written += u32::try_from(n).unwrap_or(0);
    }
    Ok(written)
}
