//! The daily studio digest (D19): at or after 09:00 IST on studio working days, each active
//! studio person holding `notify.digest` (built-in Admin and Lead) gets one email over the
//! projects they can see. Sections: waiting on the client, overdue, at risk, due this week,
//! decisions recorded since the person's last summary (P-2: Saturday's decisions reach Monday's
//! summary), and for people who edit the schedule the clashes still open (P-4). Skipped, with
//! no row at all, when every section is empty.
//!
//! Health, turn and overdue come from `domain::planning` over `db::projects::facts`, the facts
//! the Projects home uses; nothing here decides them differently. The "waiting" and review due
//! days come from [`crate::waiting::client_waiting`], the same source as the reminders.

use std::collections::HashMap;

use chrono::{DateTime, Datelike, Duration, NaiveDate, NaiveTime, Utc};
use db::notify_side::{reaches, studio_principals};
use domain::can::can;
use domain::capability::Cap;
use domain::ids::{ProjectId, StudioId, UserId};
use domain::notify::wording::{DIGEST_HEADINGS, EventFacts, day, decision_phrase};
use domain::planning::{
    ClientReview, Health, MilestoneFacts, MilestoneKind, PlanStatus, ProjectFacts, WorkStatus,
    health, today_ist,
};
use domain::principal::Principal;
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};
use uuid::Uuid;

use crate::NotifyError;
use crate::facts::Loaded;
use crate::outbox::OutboxRow;
use crate::recipients::Who;
use crate::waiting::{Waiting, WaitingKind, client_waiting, studio_calendar};

pub const DIGEST_AT_IST: NaiveTime = NaiveTime::from_hms_opt(9, 0, 0).unwrap();
/// Rows shown per section; the rest read "and N more".
pub const MAX_ROWS: usize = 10;

/// Whether the day's digest may be built at `now`.
pub fn due_now(now: DateTime<Utc>) -> bool {
    now.with_timezone(&domain::clock::studio_tz()).time() >= DIGEST_AT_IST
}

/// One row of a section.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DigestLine {
    pub project: ProjectId,
    pub text: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DigestSections {
    pub waiting: Vec<DigestLine>,
    pub overdue: Vec<DigestLine>,
    pub at_risk: Vec<DigestLine>,
    pub due_this_week: Vec<DigestLine>,
    /// Decisions the studio recorded for clients since the person's last summary (P-2; the
    /// name is kept for the renderer).
    pub recorded_yesterday: Vec<DigestLine>,
    /// People booked on two things at once, today and the next 30 days (P-4): one line each,
    /// for people who edit the schedule. They link to `/schedule`.
    pub clashes: Vec<String>,
}

pub fn is_empty(s: &DigestSections) -> bool {
    s.waiting.is_empty()
        && s.overdue.is_empty()
        && s.at_risk.is_empty()
        && s.due_this_week.is_empty()
        && s.recorded_yesterday.is_empty()
        && s.clashes.is_empty()
}

/// The instant `day` starts in IST.
fn ist_start(day: NaiveDate) -> DateTime<Utc> {
    use chrono::TimeZone;
    domain::clock::studio_tz()
        .from_local_datetime(&day.and_time(NaiveTime::MIN))
        .earliest()
        .map_or_else(
            || day.and_time(NaiveTime::MIN).and_utc(),
            |t| t.with_timezone(&Utc),
        )
}

/// Since when `user`'s summary of `today` reports recorded decisions: their last summary
/// before today, else the start of the previous working day (IST).
async fn decisions_since(
    conn: &mut PgConnection,
    user: &Principal,
    today: NaiveDate,
    cal: &domain::schedule::Calendar<'_>,
) -> Result<DateTime<Utc>, sqlx::Error> {
    let last: Option<DateTime<Utc>> = sqlx::query_scalar(
        "select max(at) from app.notify_outbox where studio_id = $1 and source = 'scan' \
           and action = 'digest' and data ->> 'user' = $2 and at < $3",
    )
    .bind(user.studio_id.as_uuid())
    .bind(user.user_id.to_string())
    .bind(ist_start(today))
    .fetch_one(conn)
    .await?;
    if let Some(at) = last {
        return Ok(at);
    }
    let mut d = today - Duration::days(1);
    for _ in 0..31 {
        if cal.is_working(d) {
            break;
        }
        d -= Duration::days(1);
    }
    Ok(ist_start(d))
}

fn days(n: i64) -> String {
    if n == 1 {
        "1 day".to_string()
    } else {
        format!("{n} days")
    }
}

fn what(w: &Waiting) -> String {
    let milestone = w.milestone.as_deref().unwrap_or("the review");
    match w.kind {
        WaitingKind::Review => {
            format!("feedback on {milestone} V{}", w.version_number.unwrap_or(1))
        }
        WaitingKind::Plan => "confirming the plan".to_string(),
        WaitingKind::DateChange => format!("the date change for {milestone}"),
    }
}

/// The Monday–Sunday IST week containing `today`, as its Sunday.
fn week_end(today: NaiveDate) -> NaiveDate {
    today + Duration::days(6 - i64::from(today.weekday().num_days_from_monday()))
}

/// The planning facts of a project, as `db::projects::facts` reads them for the Projects home.
/// That function asks `app.review_complete`, which only the application role may run, so the
/// notifier reads the same tables itself; the reviews the client holds come from
/// [`client_waiting`] (the same rule as `review_state::client_reviews`).
struct Facts {
    plan: PlanStatus,
    milestones: Vec<MilestoneFacts>,
    pending_date_change: bool,
    ever_sent: bool,
    ever_confirmed: bool,
    client_reviews: Vec<ClientReview>,
}

async fn plan_facts(
    conn: &mut PgConnection,
    project: ProjectId,
    client_reviews: Vec<ClientReview>,
) -> Result<Facts, sqlx::Error> {
    let (plan, ever_sent, ever_confirmed, pending): (String, bool, bool, bool) = sqlx::query_as(
        "select p.plan_status,                 p.plan_status <> 'draft'                     or exists (select 1 from app.plan_snapshots s where s.project_id = p.id),                 p.plan_status = 'confirmed'                     or exists (select 1 from app.plan_snapshots s                                where s.project_id = p.id and s.confirmed_at is not null),                 exists (select 1 from app.date_change_requests r                         where r.project_id = p.id and r.status = 'pending')          from app.projects p where p.id = $1",
    )
    .bind(project.as_uuid())
    .fetch_one(&mut *conn)
    .await?;
    type Row = (
        i32,
        String,
        String,
        NaiveDate,
        NaiveDate,
        Option<NaiveDate>,
        bool,
    );
    let rows: Vec<Row> = sqlx::query_as(
        "select position, kind, status, planned_start, planned_end, agreed_date, dates_placeholder          from app.milestones where project_id = $1 order by position",
    )
    .bind(project.as_uuid())
    .fetch_all(&mut *conn)
    .await?;
    let milestones = rows
        .into_iter()
        .filter_map(
            |(position, kind, status, start, end, agreed, placeholder)| {
                Some(MilestoneFacts {
                    position,
                    kind: MilestoneKind::parse(&kind)?,
                    status: WorkStatus::parse(&status)?,
                    planned_start: start,
                    planned_end: end,
                    agreed_date: agreed,
                    dates_placeholder: placeholder,
                })
            },
        )
        .collect();
    Ok(Facts {
        plan: PlanStatus::parse(&plan).unwrap_or(PlanStatus::Draft),
        milestones,
        pending_date_change: pending,
        ever_sent,
        ever_confirmed,
        client_reviews,
    })
}

/// The digest's five sections for `user` (over the projects they can see) on IST day `today`.
pub async fn sections_for(
    conn: &mut PgConnection,
    user: &Principal,
    today: NaiveDate,
) -> Result<DigestSections, sqlx::Error> {
    let studio: StudioId = user.studio_id;
    let calendar = studio_calendar(conn, studio).await?;
    let projects: Vec<(Uuid, String)> = sqlx::query_as(
        "select id, code from app.projects where studio_id = $1 and archived_at is null \
         order by code, id",
    )
    .bind(studio.as_uuid())
    .fetch_all(&mut *conn)
    .await?;
    let visible: Vec<(ProjectId, String)> = projects
        .into_iter()
        .map(|(id, code)| (ProjectId(id), code))
        .filter(|(id, _)| reaches(user, *id))
        .collect();
    let codes: HashMap<ProjectId, &str> = visible.iter().map(|(p, c)| (*p, c.as_str())).collect();
    let mut s = DigestSections::default();
    let sunday = week_end(today);

    // Waiting on the client, and the review due days of this week.
    let waiting = client_waiting(conn, studio, &calendar.cal()).await?;
    let mut reviews: HashMap<ProjectId, Vec<ClientReview>> = HashMap::new();
    for w in &waiting {
        if let (WaitingKind::Review, Some(position), Some(feedback_due)) =
            (w.kind, w.milestone_position, w.feedback_due)
        {
            reviews.entry(w.project).or_default().push(ClientReview {
                position,
                feedback_due,
            });
        }
    }
    for w in waiting {
        let Some(code) = codes.get(&w.project) else {
            continue;
        };
        let waited = (today - w.since).num_days().max(0);
        // An overdue review is said once, here ("overdue by N days"), not again under Overdue.
        let late = if w.due < today {
            format!(", overdue by {}", days((today - w.due).num_days()))
        } else {
            String::new()
        };
        s.waiting.push(DigestLine {
            project: w.project,
            text: format!(
                "{code}: {}, with the client {} (since {}), due {}{late}",
                what(&w),
                days(waited),
                day(w.since),
                day(w.due)
            ),
        });
        if w.kind == WaitingKind::Review && w.due >= today && w.due <= sunday {
            s.due_this_week.push(DigestLine {
                project: w.project,
                text: format!("{code}: {} due {}", what(&w), day(w.due)),
            });
        }
    }

    // Health, overdue milestones and agreed dates, from the Projects home's facts.
    let ids: Vec<Uuid> = visible.iter().map(|(p, _)| p.as_uuid()).collect();
    let names: Vec<(Uuid, i32, String)> = sqlx::query_as(
        "select project_id, position, name from app.milestones where project_id = any($1)",
    )
    .bind(&ids)
    .fetch_all(&mut *conn)
    .await?;
    let name_of: HashMap<(Uuid, i32), String> =
        names.into_iter().map(|(p, pos, n)| ((p, pos), n)).collect();
    for (project, code) in &visible {
        let facts = plan_facts(conn, *project, reviews.remove(project).unwrap_or_default()).await?;
        let f = ProjectFacts {
            plan: facts.plan,
            milestones: &facts.milestones,
            pending_date_change: facts.pending_date_change,
            client_reviews: &facts.client_reviews,
            ever_sent: facts.ever_sent,
            ever_confirmed: facts.ever_confirmed,
        };
        let the_name = |position: i32| {
            name_of
                .get(&(project.as_uuid(), position))
                .map_or("a milestone", String::as_str)
        };
        let h = health(&f, today);
        if h != Health::OnTrack {
            let open = |m: &&MilestoneFacts| {
                m.status != WorkStatus::Done
                    && !m.dates_placeholder
                    && !facts
                        .client_reviews
                        .iter()
                        .any(|r| r.position == m.position)
            };
            let reason = if h == Health::Late {
                facts
                    .milestones
                    .iter()
                    .filter(open)
                    .filter(|m| m.kind.client_facing())
                    .map(|m| (m.agreed_date.unwrap_or(m.planned_end), m.position))
                    .filter(|(due, _)| today > *due)
                    .min()
                    .map(|(due, position)| format!("{} was due {}", the_name(position), day(due)))
            } else if facts.pending_date_change {
                Some("a date change is waiting for the client".to_string())
            } else {
                facts
                    .milestones
                    .iter()
                    .filter(open)
                    .filter(|m| today > m.planned_end)
                    .map(|m| (m.planned_end, m.position))
                    .min()
                    .map(|(end, position)| {
                        format!(
                            "{} is past its planned end ({})",
                            the_name(position),
                            day(end)
                        )
                    })
            };
            let label = if h == Health::Late { "late" } else { "at risk" };
            s.at_risk.push(DigestLine {
                project: *project,
                text: match reason {
                    Some(r) => format!("{code}: {label}, {r}"),
                    None => format!("{code}: {label}"),
                },
            });
        }
        for m in &facts.milestones {
            if m.status == WorkStatus::Done || m.dates_placeholder {
                continue;
            }
            let held = facts
                .client_reviews
                .iter()
                .any(|r| r.position == m.position);
            let due = m.agreed_date.unwrap_or(m.planned_end);
            if facts.ever_sent && m.kind.client_facing() && !held && today > due {
                s.overdue.push(DigestLine {
                    project: *project,
                    text: format!(
                        "{code}: {} was due {} ({} ago)",
                        the_name(m.position),
                        day(due),
                        days((today - due).num_days())
                    ),
                });
            }
            if let Some(agreed) = m.agreed_date
                && agreed >= today
                && agreed <= sunday
            {
                s.due_this_week.push(DigestLine {
                    project: *project,
                    text: format!("{code}: {} due {}", the_name(m.position), day(agreed)),
                });
            }
        }
    }

    // Decisions the studio recorded for clients since the person's last summary (P-2).
    let since = decisions_since(conn, user, today, &calendar.cal()).await?;
    let recorded: Vec<(Uuid, String, Value, String, String)> = sqlx::query_as(
        "select h.project_id, h.kind, h.facts, p.name, u.display_name \
         from app.on_behalf_records r \
         join app.project_history h on h.on_behalf_id = r.id \
         join app.projects p on p.id = h.project_id \
         join app.users u on u.id = r.recorded_by \
         where r.studio_id = $1 and r.recorded_at >= $2 and r.recorded_at < $3 \
         order by r.recorded_at, r.id",
    )
    .bind(studio.as_uuid())
    .bind(since)
    .bind(ist_start(today + Duration::days(1)))
    .fetch_all(&mut *conn)
    .await?;
    for (project, kind, facts, project_name, recorder) in recorded {
        let project = ProjectId(project);
        let Some(code) = codes.get(&project) else {
            continue;
        };
        let Some(phrase) = decision_phrase(&kind, &project_name, &facts, false) else {
            continue;
        };
        s.recorded_yesterday.push(DigestLine {
            project,
            text: format!("{code}: {phrase}, recorded by {recorder}"),
        });
    }

    // Clashes still open, for the people who fix them (P-4).
    if can(user, Cap::ScheduleEdit, None) {
        s.clashes = crate::clashes::open_lines(conn, studio, today).await?;
    }
    Ok(s)
}

fn section(out: &mut String, heading: &str, lines: &[DigestLine], origin: &str) {
    if lines.is_empty() {
        return;
    }
    if !out.is_empty() {
        out.push('\n');
    }
    out.push_str(heading);
    out.push('\n');
    for l in lines.iter().take(MAX_ROWS) {
        out.push_str(&format!(
            "- {} ({}/projects/{})\n",
            l.text,
            origin.trim_end_matches('/'),
            l.project
        ));
    }
    if lines.len() > MAX_ROWS {
        out.push_str(&format!("- and {} more\n", lines.len() - MAX_ROWS));
    }
}

/// The email text: one heading per non-empty section, at most [`MAX_ROWS`] rows each, with a
/// link to the project on every row.
pub fn render(s: &DigestSections, origin: &str) -> String {
    let mut out = String::new();
    let [waiting, overdue, at_risk, due, recorded, clashes] = DIGEST_HEADINGS;
    section(&mut out, waiting, &s.waiting, origin);
    section(&mut out, overdue, &s.overdue, origin);
    section(&mut out, at_risk, &s.at_risk, origin);
    section(&mut out, due, &s.due_this_week, origin);
    section(&mut out, recorded, &s.recorded_yesterday, origin);
    if !s.clashes.is_empty() {
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(clashes);
        out.push('\n');
        for line in s.clashes.iter().take(MAX_ROWS) {
            out.push_str(&format!(
                "- {line} ({}/schedule)\n",
                origin.trim_end_matches('/')
            ));
        }
        if s.clashes.len() > MAX_ROWS {
            out.push_str(&format!("- and {} more\n", s.clashes.len() - MAX_ROWS));
        }
    }
    out.trim_end().to_string()
}

/// Build today's digests. Returns the number of new outbox rows (one per person with
/// something to read). Idempotent per day.
pub async fn scan(db: &PgPool, origin: &str, now: DateTime<Utc>) -> Result<u32, NotifyError> {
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
        let studio = StudioId(studio);
        // Studio working days only (owner answer Q6).
        let calendar = studio_calendar(&mut conn, studio).await?;
        if !calendar.cal().is_working(today) {
            continue;
        }
        for p in studio_principals(&mut conn, studio, now).await? {
            if !can(&p, Cap::NotifyDigest, None) {
                continue;
            }
            let sections = sections_for(&mut conn, &p, today).await?;
            if is_empty(&sections) {
                tracing::info!(user = %p.user_id, %today, "digest skipped: nothing to say");
                continue;
            }
            let n = sqlx::query(
                "insert into app.notify_outbox \
                   (studio_id, source, action, data, at, dedupe_key) \
                 values ($1, 'scan', 'digest', $2, $3, $4) \
                 on conflict (studio_id, dedupe_key) do nothing",
            )
            .bind(studio.as_uuid())
            .bind(json!({
                "event": "digest",
                "user": p.user_id,
                "date": today,
                "text": render(&sections, origin),
            }))
            .bind(now)
            .bind(format!("digest:{}:{today}", p.user_id))
            .execute(&mut *conn)
            .await?
            .rows_affected();
            written += u32::try_from(n).unwrap_or(0);
        }
    }
    Ok(written)
}

/// The facts and the one recipient of a digest row.
pub fn load(row: &OutboxRow) -> Option<Loaded> {
    let d = &row.data;
    let user = d
        .get("user")?
        .as_str()
        .and_then(|s| Uuid::parse_str(s).ok())
        .map(UserId)?;
    Some(Loaded {
        facts: EventFacts::Digest {
            date: d.get("date")?.as_str()?.parse().ok()?,
            text: d.get("text")?.as_str()?.to_string(),
        },
        project: None,
        who: vec![Who::User(user)],
        else_client_all: false,
        exclude: vec![],
        target: "/".to_string(),
        dedupe_by_subject: false,
        inbox: false,
        batch_item: None,
    })
}
