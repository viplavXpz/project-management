//! Reminders for the client's open decisions (D18, owner rule).
//!
//! One day-bound scan (at or after 09:30 IST, working days only) walks everything that waits on
//! the client ([`crate::waiting::client_waiting`]) and writes one outbox row per due step with
//! `dedupe_key = "reminder:{key}:{step}"`, so scanning twice, or from two notifiers, changes
//! nothing. The ordinary fan-out then makes the notices and sends (quiet hours hold them for
//! recipients elsewhere), and relevance re-checks at send time that the item still waits.
//!
//! - **One message a day** (owner ruling at the gate): each person's reminders of a day gather
//!   in one batch (`fanout::batch_key`), so they get one email and one WhatsApp message listing
//!   everything ([`compose_batch`]), and one in-app notice per item.
//! - **Catch-up** (C-11): every scan leaves a marker row (`reminder_scan:{day}`). A working day
//!   of the last [`CATCH_UP_WORKING_DAYS`] with no marker was missed (the notifier was down):
//!   the latest step that fell on a missed day goes today, once (the step's dedupe key).

use chrono::{DateTime, Duration, NaiveDate, NaiveTime, Utc};
use domain::ids::{ProjectId, StudioId};
use domain::notify::params::wa_param;
use domain::notify::remind::{Step, step_for};
use domain::notify::wording::{Composed, EventFacts, ReminderWhat, WaMessage, compose, email_html};
use domain::planning::today_ist;
use domain::principal::Side;
use domain::schedule::Calendar;
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};
use uuid::Uuid;

use crate::NotifyError;
use crate::deliver::SendRow;
use crate::facts::Loaded;
use crate::links;
use crate::outbox::OutboxRow;
use crate::waiting::{Waiting, WaitingKind, client_waiting, studio_calendar};

/// How many working days before today a missed scan is caught up from.
pub const CATCH_UP_WORKING_DAYS: usize = 2;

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
        // Plan 6 x 7: the people this reminder is for (Needs-you `can_finish`, else everyone
        // who sees it), fixed at scan time; relevance re-checks the item at send time.
        "to": w.to,
    })
}

/// The working days before `today` (newest first, at most [`CATCH_UP_WORKING_DAYS`]) on which
/// the scan did not run.
async fn missed_days(
    conn: &mut PgConnection,
    studio: StudioId,
    today: NaiveDate,
    cal: &Calendar<'_>,
) -> Result<Vec<NaiveDate>, sqlx::Error> {
    let mut days = vec![];
    let mut d = today;
    for _ in 0..31 {
        if days.len() >= CATCH_UP_WORKING_DAYS {
            break;
        }
        d -= Duration::days(1);
        if cal.is_working(d) {
            days.push(d);
        }
    }
    let ran: Vec<String> = sqlx::query_scalar(
        "select dedupe_key from app.notify_outbox where studio_id = $1 and source = 'scan' \
           and action = 'reminder_scan' and dedupe_key = any($2)",
    )
    .bind(studio.as_uuid())
    .bind(days.iter().map(|d| marker_key(*d)).collect::<Vec<_>>())
    .fetch_all(conn)
    .await?;
    Ok(days
        .into_iter()
        .filter(|d| !ran.contains(&marker_key(*d)))
        .collect())
}

fn marker_key(day: NaiveDate) -> String {
    format!("reminder_scan:{day}")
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
        let missed = missed_days(&mut conn, studio, today, &cal).await?;
        for w in client_waiting(&mut conn, studio, &cal).await? {
            // Today's step, else the latest step of a day the scan missed (C-11).
            let Some(step) = std::iter::once(today)
                .chain(missed.iter().copied())
                .find_map(|day| step_for(day, w.due, w.since, &cal))
            else {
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
        // The scan ran today (a marker the fan-out finishes without a message).
        sqlx::query(
            "insert into app.notify_outbox (studio_id, source, action, data, at, dedupe_key) \
             values ($1, 'scan', 'reminder_scan', '{\"event\":\"reminder_scan\"}'::jsonb, $2, $3) \
             on conflict (studio_id, dedupe_key) do nothing",
        )
        .bind(studio.as_uuid())
        .bind(now)
        .bind(marker_key(today))
        .execute(&mut *conn)
        .await?;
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
    // Rows written since the Plan 6 merge name their people; older rows resolve by capability.
    let named: Option<Vec<crate::recipients::Who>> =
        d.get("to").and_then(Value::as_array).map(|to| {
            to.iter()
                .filter_map(Value::as_str)
                .filter_map(|s| Uuid::parse_str(s).ok())
                .map(|u| crate::recipients::Who::User(domain::ids::UserId(u)))
                .collect()
        });
    let else_client_all = named.is_none();
    let who = named.unwrap_or(who);
    let facts = EventFacts::Reminder {
        project: label,
        what,
        step,
        due_on,
    };
    // The day's list of a person is built from these items (one message per person per day).
    let single = compose(&facts, Side::Client, "", 1);
    let param = |i: usize| {
        single
            .whatsapp
            .as_ref()
            .and_then(|w| w.params.get(i).cloned())
            .unwrap_or_default()
    };
    let wait_key = d.get("key").and_then(Value::as_str).unwrap_or_default();
    let item = json!({
        "key": format!("reminder:{wait_key}"),
        "kind": "reminder",
        "id": row.subject_id,
        "wait_key": wait_key,
        "project_id": project,
        "title": single.title,
        "project": param(1),
        "what": param(2),
        "when": param(3),
        "due_on": due_on,
    });
    Some(Loaded {
        facts,
        project: Some(project),
        who,
        // Old rows only: nobody holds the capability, so every active client member hears it
        // (D18). Named rows already carry that fallback.
        else_client_all,
        exclude: vec![],
        target,
        dedupe_by_subject: false,
        inbox: false,
        batch_item: Some(item),
    })
}

fn text(v: &Value, k: &str) -> String {
    v.get(k)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

/// "A", "A and B", "A, B and C".
fn and_list(items: &[String]) -> String {
    match items {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// The message of a person's reminders of one day. One item reads as the single reminder;
/// several read as a list ("2 things are waiting for you", one line each). The WhatsApp
/// message uses `xp_reminder` ("Hi {name}, a friendly reminder about {projects}: {what}, {when}.")
/// with the projects, "N things are waiting for you" and the most pressing due day ("the
/// earliest due today"), so one body reads well for one item or many.
pub fn compose_batch(items: &[Value], first_name: &str) -> Composed {
    let n = items.len().max(1);
    let (title, body, project, what, when) = if let [one] = items {
        (
            text(one, "title"),
            String::new(),
            text(one, "project"),
            text(one, "what"),
            text(one, "when"),
        )
    } else {
        let mut projects: Vec<String> = vec![];
        for i in items {
            let p = text(i, "project");
            if !p.is_empty() && !projects.contains(&p) {
                projects.push(p);
            }
        }
        // The most pressing: the oldest overdue day, else today, else tomorrow.
        let mut by_due: Vec<&Value> = items.iter().collect();
        by_due.sort_by_key(|i| text(i, "due_on"));
        let when = by_due.first().map_or_else(
            || "the earliest soon".to_string(),
            |i| format!("the earliest {}", text(i, "when")),
        );
        (
            format!("{n} things are waiting for you"),
            items
                .iter()
                .map(|i| format!("{}.", text(i, "title")))
                .collect::<Vec<_>>()
                .join(" "),
            and_list(&projects),
            format!("{n} things are waiting for you"),
            when,
        )
    };
    let email_text = if items.len() > 1 {
        let lines: Vec<String> = items
            .iter()
            .map(|i| format!("- {}", text(i, "title")))
            .collect();
        format!("{title}\n\n{}", lines.join("\n"))
    } else {
        title.clone()
    };
    Composed {
        email_subject: title.clone(),
        email_html: email_html(&title, &body, "", "", ""),
        whatsapp: Some(WaMessage {
            template: "xp_reminder",
            params: [first_name, &project, &what, &when]
                .iter()
                .map(|p| wa_param(p))
                .collect(),
        }),
        title,
        body,
        email_text,
    }
}

/// The items of a day's reminder message that still wait on the client (send-time relevance).
pub async fn items_left(
    conn: &mut PgConnection,
    send: &SendRow,
) -> Result<Vec<Value>, sqlx::Error> {
    let mut left = vec![];
    for item in send.batch_items.as_array().cloned().unwrap_or_default() {
        let project = item
            .get("project_id")
            .and_then(Value::as_str)
            .and_then(|s| Uuid::parse_str(s).ok())
            .map(ProjectId);
        let key = text(&item, "wait_key");
        let still = match project {
            Some(p) if !key.is_empty() => {
                crate::waiting::still_waiting(conn, send.studio, p, &key).await?
            }
            // An item this code cannot read is kept (never drop a message by mistake).
            _ => true,
        };
        if still {
            left.push(item);
        }
    }
    Ok(left)
}
