//! Reminders for the client's open decisions (D18, owner rule).
//!
//! One day-bound scan (at or after 09:30 IST, working days only) walks everything that waits on
//! the client ([`crate::waiting::client_waiting`]) and writes one outbox row per due step with
//! `dedupe_key = "reminder:{key}:{step}"`, so scanning twice, or from two notifiers, changes
//! nothing. The ordinary fan-out then makes the notices and sends (quiet hours hold them for
//! recipients elsewhere), and relevance re-checks at send time that the item still waits.

use chrono::{DateTime, NaiveDate, NaiveTime, Utc};
use domain::ids::ProjectId;
use domain::notify::remind::{Step, step_for};
use domain::notify::wording::{EventFacts, ReminderWhat};
use domain::planning::today_ist;
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

use crate::NotifyError;
use crate::facts::Loaded;
use crate::links;
use crate::outbox::OutboxRow;
use crate::waiting::{Waiting, WaitingKind, client_waiting, studio_calendar};

/// The scan runs at or after this IST time (a restart later in the day catches up).
pub const SCAN_AT_IST: NaiveTime = NaiveTime::from_hms_opt(9, 30, 0).unwrap();

/// Whether the day's scan may run at `now`.
pub fn due_now(now: DateTime<Utc>) -> bool {
    now.with_timezone(&domain::clock::studio_tz()).time() >= SCAN_AT_IST
}

fn kind_text(kind: WaitingKind) -> &'static str {
    match kind {
        WaitingKind::Review => "review",
        WaitingKind::Plan => "plan",
        WaitingKind::DateChange => "date_change",
    }
}

/// The outbox `data` of one reminder (what the wording needs, nothing studio-only).
fn row_data(w: &Waiting, step: Step) -> Value {
    json!({
        "event": "reminder",
        "key": w.key(),
        "kind": kind_text(w.kind),
        "step": step.as_str(),
        "due_on": w.due,
        "since": w.since,
        "milestone": w.milestone,
        "version_number": w.version_number,
    })
}

/// Write today's reminders. Returns the number of new outbox rows. Idempotent per day.
pub async fn scan(db: &PgPool, now: DateTime<Utc>) -> Result<u32, NotifyError> {
    if !due_now(now) {
        return Ok(0);
    }
    let today = today_ist(now);
    let mut conn = db.acquire().await?;
    let studios: Vec<Uuid> = sqlx::query_scalar("select id from app.studios")
        .fetch_all(&mut *conn)
        .await?;
    let mut written = 0;
    for studio in studios {
        let studio = domain::ids::StudioId(studio);
        let calendar = studio_calendar(&mut conn, studio).await?;
        let cal = calendar.cal();
        // Reminders go on working days only.
        if !cal.is_working(today) {
            continue;
        }
        for w in client_waiting(&mut conn, studio, &cal).await? {
            let Some(step) = step_for(today, w.due, w.since, &cal) else {
                continue;
            };
            let n = sqlx::query(
                "insert into app.notify_outbox \
                   (studio_id, source, action, project_id, subject_type, subject_id, data, at, dedupe_key) \
                 values ($1, 'scan', 'reminder', $2, $3, $4, $5, $6, $7) \
                 on conflict (studio_id, dedupe_key) do nothing",
            )
            .bind(studio.as_uuid())
            .bind(w.project.as_uuid())
            .bind(kind_text(w.kind))
            .bind(w.subject)
            .bind(row_data(&w, step))
            .bind(now)
            .bind(format!("reminder:{}:{}", w.key(), step.as_str()))
            .execute(&mut *conn)
            .await?
            .rows_affected();
            written += u32::try_from(n).unwrap_or(0);
        }
    }
    Ok(written)
}

fn date(v: &Value, key: &str) -> Option<NaiveDate> {
    v.get(key)?.as_str()?.parse().ok()
}

/// The facts, recipients and target of a reminder row (`None` when the row is malformed or the
/// project is gone).
pub fn load(
    row: &OutboxRow,
    project: Option<ProjectId>,
    label: Option<domain::notify::wording::ProjectLabel>,
) -> Option<Loaded> {
    let (Some(project), Some(label)) = (project, label) else {
        return None;
    };
    let d = &row.data;
    let (Some(kind), Some(step), Some(due_on)) = (
        d.get("kind").and_then(Value::as_str),
        d.get("step").and_then(Value::as_str).and_then(Step::parse),
        date(d, "due_on"),
    ) else {
        return None;
    };
    let milestone = d
        .get("milestone")
        .and_then(Value::as_str)
        .unwrap_or("the review")
        .to_string();
    let number = d
        .get("version_number")
        .and_then(Value::as_i64)
        .and_then(|n| i32::try_from(n).ok());
    let (what, who, target) = match kind {
        "review" => (
            ReminderWhat::Feedback {
                milestone,
                version: number.unwrap_or(1),
            },
            vec![crate::recipients::Who::ClientSenders],
            row.subject_id.map_or_else(
                || links::project_page(project),
                |v| links::version_page(project, v),
            ),
        ),
        "plan" => (
            ReminderWhat::Plan,
            vec![crate::recipients::Who::ClientHolders(
                domain::capability::Cap::PlanConfirm,
            )],
            links::project_page(project),
        ),
        "date_change" => (
            ReminderWhat::DateChange { milestone },
            vec![crate::recipients::Who::ClientHolders(
                domain::capability::Cap::DateChangeDecide,
            )],
            links::project_page(project),
        ),
        _ => return None,
    };
    Some(Loaded {
        facts: EventFacts::Reminder {
            project: label,
            what,
            step,
            due_on,
        },
        project: Some(project),
        who,
        // Nobody holds the capability: every active client member hears it (D18).
        else_client_all: true,
        exclude: vec![],
        target,
        dedupe_by_subject: false,
        inbox: false,
        batch_item: None,
    })
}
