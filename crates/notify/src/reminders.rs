//! Reminders for the client's open decisions (D18, owner rule).
//!
//! One day-bound scan (at or after 09:30 IST, working days only) walks everything that waits on
//! the client ([`crate::waiting::client_waiting`]) and writes one outbox row per due step with
//! `dedupe_key = "reminder:{key}:{step}"`, so scanning twice, or from two notifiers, changes
//! nothing. On a project that was paused and picked up again, the key also names the due day: the
//! feedback day moved, so the steps count again for the new one ([`insert_row`] keeps any step from
//! being said twice for one due day, or twice in one day). The ordinary fan-out then makes the notices and sends (quiet hours hold them for
//! recipients elsewhere), and relevance re-checks at send time that the item still waits.
//!
//! - **One message a day** (owner ruling at the gate): each person's reminders of a day gather
//!   in one batch (`fanout::batch_key`), so they get one email and one WhatsApp message listing
//!   everything ([`compose_batch`]), and one in-app notice per item.
//! - **Catch-up** (C-11): every scan leaves a marker row (`reminder_scan:{day}`). A working day
//!   of the last [`CATCH_UP_WORKING_DAYS`] with no marker was missed (the notifier was down):
//!   the latest step that fell on a missed day goes today, once (the step's dedupe key).

use std::collections::HashMap;

use chrono::{DateTime, Duration, NaiveDate, NaiveTime, Utc};
use domain::ids::{ProjectId, StudioId, UserId};
use domain::notify::params::wa_param;
use domain::notify::remind::{Step, due_next_working_day, effective_due, step_for};
use domain::notify::wording::{
    Composed, EventFacts, ReminderText, ReminderTiming, ReminderWhat, WaMessage, email_html,
    reminder_action, reminder_ask, reminder_body, reminder_line, reminder_text, reminder_what_text,
};
use domain::planning::today_ist;
use domain::schedule::Calendar;
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};
use uuid::Uuid;

use crate::NotifyError;
use crate::deliver::SendRow;
use crate::facts::Loaded;
use crate::links;
use crate::outbox::OutboxRow;
use crate::waiting::{StudioCalendar, Waiting, WaitingKind, client_waiting, studio_calendar};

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

/// The delivery date each project's client agreed to (a planned date promises nothing).
async fn agreed_deliveries(
    conn: &mut PgConnection,
    studio: StudioId,
) -> Result<HashMap<Uuid, NaiveDate>, sqlx::Error> {
    let rows: Vec<(Uuid, NaiveDate)> = sqlx::query_as(
        "select m.project_id, m.agreed_date from app.milestones m \
           join app.projects p on p.id = m.project_id \
          where p.studio_id = $1 and m.kind = 'delivery' \
            and m.agreed_date is not null and not m.dates_placeholder",
    )
    .bind(studio.as_uuid())
    .fetch_all(conn)
    .await?;
    Ok(rows.into_iter().collect())
}

/// The first name of each project's contact the client may see (the Reply-To person).
async fn contact_names(
    conn: &mut PgConnection,
    projects: &[Uuid],
) -> Result<HashMap<Uuid, String>, sqlx::Error> {
    let rows: Vec<(Uuid, String)> = sqlx::query_as(
        "select p.id, u.display_name from unnest($1::uuid[]) as p (id) \
         cross join lateral app.notify_project_contact(p.id) c \
         join app.users u on u.id = c.user_id",
    )
    .bind(projects)
    .fetch_all(conn)
    .await?;
    Ok(rows.into_iter().map(|(p, n)| (p, first_name(&n))).collect())
}

/// The outbox `data` of one reminder (what the wording needs, nothing studio-only).
fn row_data(w: &Waiting, step: Step, cal: &Calendar<'_>, delivery_on: Option<NaiveDate>) -> Value {
    let due = effective_due(w.due, cal);
    json!({
        "event": "reminder",
        "key": w.key(),
        "kind": kind_text(w.kind),
        "step": step.as_str(),
        // A due day that is not a working day is the next working day for every reminder, so
        // the words and the dates agree (NOTIFY-1, NOTIFY-11).
        "due_on": due,
        "since": w.since,
        // The words name the delivery only when the client agreed to a date; late days are counted
        // when the message is made. Not the contact: no first name is stored, an erasure could not
        // find it (`items_left` reads it when the message goes).
        "delivery_on": delivery_on,
        // Nobody at the client can finish it: all of them are told and the text says who must.
        "cannot_finish": w.nobody_can_finish,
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
        let deliveries = agreed_deliveries(&mut conn, studio).await?;
        let waiting = client_waiting(&mut conn, studio, &cal, now).await?;
        // Read after what waits: a project that is live there has its resume in here.
        let resumed: std::collections::HashSet<Uuid> = sqlx::query_scalar(
            "select distinct project_id from app.project_pauses \
             where studio_id = $1 and resumed_at is not null",
        )
        .bind(studio.as_uuid())
        .fetch_all(&mut *conn)
        .await?
        .into_iter()
        .collect();
        for w in &waiting {
            // Nobody at the client can sign in to the project: nobody to remind.
            if w.to.is_empty() {
                continue;
            }
            // Today's step, else the latest step of a day the scan missed (C-11).
            let Some(step) = std::iter::once(today)
                .chain(missed.iter().copied())
                .find_map(|day| step_for(day, w.due, w.since, &cal))
            else {
                continue;
            };
            let mut data = row_data(w, step, &cal, deliveries.get(&w.project.as_uuid()).copied());
            let again = resumed.contains(&w.project.as_uuid());
            // D15: whoever had the due-day reminder the evening before is not told again.
            if step == Step::DueDay {
                let told = told_early(&mut conn, studio, w, &cal).await?;
                let to: Vec<UserId> = w.to.iter().copied().filter(|u| !told.contains(u)).collect();
                if to.is_empty() {
                    continue;
                }
                data["to"] = json!(to);
            }
            // B5 (owner, 24 Dec 2026): a client behind IST has only the evening-before due-day
            // reminder (below) that day, not this morning's "due tomorrow" as well.
            if step == Step::DayBefore && due_next_working_day(today, w.due, w.since, &cal) {
                let west = behind_ist_now(&mut conn, &w.to, now).await?;
                let to: Vec<UserId> = w.to.iter().copied().filter(|u| !west.contains(u)).collect();
                if to.is_empty() {
                    continue;
                }
                data["to"] = json!(to);
            }
            written += insert_row(&mut conn, studio, w, step, &cal, data, again, now).await?;
        }
        // D15 (owner, 23 Dec 2026): a client behind IST would read the due-day reminder after
        // the day's deadline in IST, so theirs goes the evening before, in their own time.
        for w in &waiting {
            if w.to.is_empty() || !due_next_working_day(today, w.due, w.since, &cal) {
                continue;
            }
            let west = behind_ist_now(&mut conn, &w.to, now).await?;
            if west.is_empty() {
                continue;
            }
            let mut data = row_data(
                w,
                Step::DueDay,
                &cal,
                deliveries.get(&w.project.as_uuid()).copied(),
            );
            data["early"] = json!(true);
            data["to"] = json!(west);
            written += insert_early(&mut conn, studio, w, &cal, data, now).await?;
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

/// The key of the due-day reminder a client behind IST gets the evening before (D15).
fn early_key(w: &Waiting, cal: &Calendar<'_>) -> String {
    format!(
        "reminder:{}:due_day_early:{}",
        w.key(),
        effective_due(w.due, cal)
    )
}

/// Of `users`, those behind IST now (their stored zone; none stored is IST).
async fn behind_ist_now(
    conn: &mut PgConnection,
    users: &[UserId],
    now: DateTime<Utc>,
) -> Result<Vec<UserId>, sqlx::Error> {
    let ids: Vec<Uuid> = users.iter().map(|u| u.as_uuid()).collect();
    let zones: Vec<(Uuid, Option<String>)> = sqlx::query_as(
        "select user_id, time_zone from app.notify_profiles where user_id = any($1)",
    )
    .bind(&ids)
    .fetch_all(conn)
    .await?;
    Ok(users
        .iter()
        .copied()
        .filter(|u| {
            zones.iter().any(|(id, tz)| {
                *id == u.as_uuid()
                    && domain::notify::quiet::behind_ist(
                        now,
                        domain::notify::quiet::time_zone(tz.as_deref()),
                    )
            })
        })
        .collect())
}

/// The people who had this item's due-day reminder the evening before (D15).
async fn told_early(
    conn: &mut PgConnection,
    studio: StudioId,
    w: &Waiting,
    cal: &Calendar<'_>,
) -> Result<Vec<UserId>, sqlx::Error> {
    let to: Option<Value> = sqlx::query_scalar(
        "select data -> 'to' from app.notify_outbox where studio_id = $1 and dedupe_key = $2",
    )
    .bind(studio.as_uuid())
    .bind(early_key(w, cal))
    .fetch_optional(conn)
    .await?
    .flatten();
    Ok(to
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default()
        .iter()
        .filter_map(Value::as_str)
        .filter_map(|s| Uuid::parse_str(s).ok())
        .map(UserId)
        .collect())
}

/// Write the evening-before due-day reminder of the clients behind IST (0 when written before).
async fn insert_early(
    conn: &mut PgConnection,
    studio: StudioId,
    w: &Waiting,
    cal: &Calendar<'_>,
    data: Value,
    now: DateTime<Utc>,
) -> Result<u32, sqlx::Error> {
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
    .bind(data)
    .bind(now)
    .bind(early_key(w, cal))
    .execute(conn)
    .await?
    .rows_affected();
    Ok(u32::try_from(n).unwrap_or(0))
}

/// When a reminder row written for the evening before its due day (D15) goes to someone in `tz`:
/// 18:00 their time on the day before. `None` for every other row.
pub fn early_evening(row: &OutboxRow, tz: Option<&str>) -> Option<DateTime<Utc>> {
    if row.action != "reminder" || row.data.get("early").and_then(Value::as_bool) != Some(true) {
        return None;
    }
    let due = date(&row.data, "due_on")?;
    let zone = domain::notify::quiet::time_zone(tz);
    let evening = (due - Duration::days(1)).and_time(NaiveTime::from_hms_opt(18, 0, 0)?);
    chrono::TimeZone::from_local_datetime(&zone, &evening)
        .earliest()
        .map(|t| t.with_timezone(&Utc))
}

/// Write one reminder row (0 when it was written before). `again`: the project was paused and picked
/// up again, so the same step may come round for a new due day. Then the key names the due day, and
/// nothing is written when this item already had a reminder today, or had this step for this due
/// day under the plain key. Every other project keeps the plain key, so nothing sent before 0126
/// can repeat.
#[allow(clippy::too_many_arguments)]
async fn insert_row(
    conn: &mut PgConnection,
    studio: StudioId,
    w: &Waiting,
    step: Step,
    cal: &Calendar<'_>,
    data: Value,
    again: bool,
    now: DateTime<Utc>,
) -> Result<u32, sqlx::Error> {
    let due = effective_due(w.due, cal);
    let mut key = format!("reminder:{}:{}", w.key(), step.as_str());
    if again {
        let said: bool = sqlx::query_scalar(
            "select exists (select 1 from app.notify_outbox \
               where studio_id = $1 and source = 'scan' and action = 'reminder' \
                 and subject_id = $2 and data ->> 'key' = $3 and data ->> 'early' is null \
                 and ((at at time zone 'Asia/Kolkata')::date = $4 \
                      or (data ->> 'step' = $5 and data ->> 'due_on' = $6)))",
        )
        .bind(studio.as_uuid())
        .bind(w.subject)
        .bind(w.key())
        .bind(today_ist(now))
        .bind(step.as_str())
        .bind(due.to_string())
        .fetch_one(&mut *conn)
        .await?;
        if said {
            return Ok(0);
        }
        key = format!("{key}:{due}");
    }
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
    .bind(data)
    .bind(now)
    .bind(key)
    .execute(conn)
    .await?
    .rows_affected();
    Ok(u32::try_from(n).unwrap_or(0))
}

/// The first word of a name ("Lena Fischer" is "Lena").
fn first_name(name: &str) -> String {
    name.split_whitespace().next().unwrap_or(name).to_string()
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
    studio_cal: &StudioCalendar,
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
            links::plan_section(project),
        ),
        "date_change" => (
            ReminderWhat::DateChange { milestone },
            vec![crate::recipients::Who::ClientHolders(
                domain::capability::Cap::DateChangeDecide,
            )],
            row.subject_id.map_or_else(
                || links::project_page(project),
                |request| links::date_change_section(project, request),
            ),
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
    let cannot_act = d
        .get("cannot_finish")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let today = today_ist(row.at);
    let delivery_on = date(d, "delivery_on");
    // D15: the evening-before reminder of a client behind IST, worded in their own day.
    let early = d.get("early").and_then(Value::as_bool) == Some(true);
    let facts = EventFacts::Reminder {
        project: label.clone(),
        what: what.clone(),
        step,
        due_on,
        cannot_act,
        today,
        local_today: today,
        weekdays: studio_cal.weekdays.clone(),
        holidays: studio_cal.holidays.clone(),
        delivery_on,
        contact: None,
        your_time: early,
    };
    // The day's list of a person is built from these items (one message per person per day).
    // An item carries what the wording needs, so the message is worded when it is sent, from
    // the due day and that day's date (NOTIFY-2), never from the scan's step.
    let what_text = reminder_what_text(&what, cannot_act);
    let action = reminder_action(&what, cannot_act);
    let ask = reminder_ask(&what);
    let nobody = cannot_act.then(|| reminder_body(&what, true));
    let cal = studio_cal.cal();
    let text = reminder_text(
        &label.name,
        &action,
        ask,
        nobody.as_deref(),
        &ReminderTiming {
            due: due_on,
            today,
            local_today: today,
            after_deadline: false,
            your_time: early,
            cal: &cal,
            delivery_on,
            contact: None,
        },
    );
    let (title, when) = (text.title.clone(), text.when.clone());
    let wait_key = d.get("key").and_then(Value::as_str).unwrap_or_default();
    let item = json!({
        "key": format!("reminder:{wait_key}"),
        "kind": "reminder",
        "id": row.subject_id,
        "wait_key": wait_key,
        "project_id": project,
        "title": title,
        "project": label.name,
        "what": what_text,
        "when": when,
        "due_on": due_on,
        "cannot_act": cannot_act,
        "body": text.body,
        // What the words of the day of sending are made from (see `item_text`).
        "action": action,
        "ask": ask,
        "nobody": nobody,
        "delivery_on": delivery_on,
        "early": early,
        // The app path of this item, for the line of a list (SPEC-9).
        "target": target,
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
        batch_items: vec![item],
        in_app_only: vec![],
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

/// The words of one item of a day's list, from its due day, the day it is read and the studio's
/// calendar as it is then (the same count as the bar). `None` only for an item written before
/// this release and already waiting in a batch: it has no action to word, so it says what it
/// said when it was written (its outbox row, if not yet fanned out, is worded afresh).
fn item_text(
    i: &Value,
    today: NaiveDate,
    local_today: NaiveDate,
    after_deadline: bool,
    cal: &Calendar<'_>,
) -> Option<ReminderText> {
    let action = i.get("action")?.as_str()?;
    Some(reminder_text(
        &text(i, "project"),
        action,
        &text(i, "ask"),
        i.get("nobody").and_then(Value::as_str),
        &ReminderTiming {
            due: date(i, "due_on")?,
            today,
            local_today,
            after_deadline,
            your_time: i.get("early").and_then(Value::as_bool) == Some(true),
            cal,
            delivery_on: date(i, "delivery_on"),
            contact: i.get("contact").and_then(Value::as_str),
        },
    ))
}

/// The wording of one item of a day's list: its line (with the project, as a list shows several)
/// and its "when".
fn item_line(
    i: &Value,
    today: NaiveDate,
    local_today: NaiveDate,
    after_deadline: bool,
    cal: &Calendar<'_>,
) -> (String, String) {
    if let Some(t) = item_text(i, today, local_today, after_deadline, cal) {
        return (format!("{} ({})", t.title, text(i, "project")), t.when);
    }
    match (date(i, "due_on"), i.get("project").and_then(Value::as_str)) {
        (Some(due), Some(project)) if i.get("what").is_some() => {
            reminder_line(project, &text(i, "what"), due, today, local_today)
        }
        // A row from before this wording: what it said when it was written.
        _ => (text(i, "title"), text(i, "when")),
    }
}

/// The message of a person's reminders of one day, worded for `today` (the studio's IST day) and
/// the person's own calendar day `local_today`. One item reads as the single reminder; several
/// read as a list ("2 things are waiting for you", one line each, each with its own link). The
/// WhatsApp message uses `xp_reminder` ("Hi {name}, a friendly reminder about {projects}:
/// {what}, {when}.") with the projects, "N things are waiting for you" and the most pressing due
/// day ("the earliest due today"), so one body reads well for one item or many.
pub fn compose_batch(
    items: &[Value],
    first_name: &str,
    origin: &str,
    today: NaiveDate,
    local_today: NaiveDate,
    after_deadline: bool,
    cal: &Calendar<'_>,
) -> Composed {
    let n = items.len().max(1);
    let lines: Vec<(String, String)> = items
        .iter()
        .map(|i| item_line(i, today, local_today, after_deadline, cal))
        .collect();
    let (title, body, project, what, when) = if let ([one], [(line, when)]) = (items, &lines[..]) {
        // The single reminder reads as its own title and sentence, worded for this day.
        let now = item_text(one, today, local_today, after_deadline, cal);
        let body = now.as_ref().map_or_else(
            || {
                one.get("body")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string()
            },
            |t| t.body.clone(),
        );
        (
            now.map_or_else(|| line.clone(), |t| t.title),
            body,
            text(one, "project"),
            text(one, "what"),
            when.clone(),
        )
    } else {
        let mut projects: Vec<String> = vec![];
        for i in items {
            let p = text(i, "project");
            if !p.is_empty() && !projects.contains(&p) {
                projects.push(p);
            }
        }
        // The most pressing: the most working days late, then the earliest due day. Its own
        // words, so the delivery is named only when it belongs to that item.
        let mut ranked: Vec<(std::cmp::Reverse<u32>, String, String)> = items
            .iter()
            .zip(&lines)
            .map(
                |(i, (_, w))| match item_text(i, today, local_today, after_deadline, cal) {
                    Some(t) => (std::cmp::Reverse(t.late), text(i, "due_on"), t.among),
                    None => (
                        std::cmp::Reverse(0),
                        text(i, "due_on"),
                        format!("the earliest {w}"),
                    ),
                },
            )
            .collect();
        ranked.sort();
        let when = ranked
            .first()
            .map_or_else(|| "the earliest soon".to_string(), |(_, _, w)| w.clone());
        (
            format!("{n} things are waiting for you"),
            lines
                .iter()
                .map(|(l, _)| format!("{l}."))
                .collect::<Vec<_>>()
                .join(" "),
            and_list(&projects),
            format!("{n} things are waiting for you"),
            when,
        )
    };
    let email_text = if items.len() > 1 {
        let rows: Vec<String> = items
            .iter()
            .zip(&lines)
            .map(|(i, (line, _))| {
                let target = text(i, "target");
                if target.is_empty() {
                    format!("- {line}")
                } else {
                    format!("- {line}: {}{target}", origin.trim_end_matches('/'))
                }
            })
            .collect();
        format!("{title}\n\n{}", rows.join("\n"))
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

/// The items of a day's reminder message that still wait on the client (send-time relevance), each
/// with its project's contact as it is now. For the words that go out, never to be stored.
pub async fn items_left(
    conn: &mut PgConnection,
    send: &SendRow,
    now: DateTime<Utc>,
) -> Result<Vec<Value>, sqlx::Error> {
    let mut left = vec![];
    for item in send.batch_items.as_array().cloned().unwrap_or_default() {
        let project = item
            .get("project_id")
            .and_then(Value::as_str)
            .and_then(|s| Uuid::parse_str(s).ok())
            .map(ProjectId);
        let key = text(&item, "wait_key");
        let mut still = match project {
            Some(p) if !key.is_empty() => {
                crate::waiting::still_waiting(conn, send.studio, p, &key, now).await?
            }
            // An item this code cannot read is kept (never drop a message by mistake).
            _ => true,
        };
        // A later reminder of the same item (another day's step, caught up or held with this
        // one) says it better: this older one stops (NOTIFY-2).
        if still && !key.is_empty() {
            let later: bool = sqlx::query_scalar(
                "select exists (select 1 from app.notify_sends s                  where s.user_id = $1 and s.event = 'reminder' and s.channel = $2                    and s.id > $3 and s.status in ('held', 'queued', 'sending', 'sent', 'delivered')                    and s.batch_items @> $4::jsonb)",
            )
            .bind(send.user.as_uuid())
            .bind(send.channel.as_str())
            .bind(send.id)
            .bind(json!([{ "wait_key": key }]))
            .fetch_one(&mut *conn)
            .await?;
            still = !later;
        }
        if still {
            left.push(item);
        }
    }
    let project = |i: &Value| Uuid::parse_str(i.get("project_id")?.as_str()?).ok();
    let projects: Vec<Uuid> = left.iter().filter_map(project).collect();
    let contacts = contact_names(conn, &projects).await?;
    for item in &mut left {
        if let Some(p) = project(item) {
            item["contact"] = json!(contacts.get(&p));
        }
    }
    Ok(left)
}
