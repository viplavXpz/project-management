//! The daily studio digest (D19): at or after 09:00 IST on studio working days, each active
//! studio person holding `notify.digest` (built-in Admin and Lead) gets one email over the
//! projects they can see. It is the studio home by email (`db::studio_home`, the one source of
//! both): what needs the person and what waits on clients, then overdue, at risk, due this week,
//! decisions recorded since the person's last summary (P-2: Saturday's decisions reach Monday's
//! summary), and for people who edit the schedule the clashes still open (P-4). Skipped, with
//! no row at all, when there is nothing to say.
//!
//! Every row names its project: the code is generated and hidden (owner answer 7).

use std::collections::HashMap;

use chrono::{DateTime, Duration, NaiveDate, NaiveTime, Utc};
use db::notify_side::studio_principals;
use domain::can::can;
use domain::capability::Cap;
use domain::ids::{ProjectId, StudioId, UserId};
use domain::notify::wording::{DIGEST_HEADINGS, EventFacts, day, decision_phrase};
use domain::planning::{Health, WorkStatus, today_ist};
use domain::principal::Principal;
use domain::studio_home::{HealthReasonCode, HealthReasonView, StudioItem, StudioItemKind};
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};
use uuid::Uuid;

use crate::NotifyError;
use crate::facts::Loaded;
use crate::outbox::OutboxRow;
use crate::recipients::Who;
use crate::waiting::studio_calendar;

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
    /// What needs the person (the studio home's first group), double-bookings aside: those are
    /// `clashes`.
    pub needs_you: Vec<DigestLine>,
    /// Some line of `needs_you` is more than the offer to archive a delivered project, which
    /// alone is no reason for an email.
    pub pressing: bool,
    pub waiting: Vec<DigestLine>,
    pub overdue: Vec<DigestLine>,
    pub at_risk: Vec<DigestLine>,
    /// Some line of `at_risk` is a late project.
    pub late: bool,
    pub due_this_week: Vec<DigestLine>,
    /// Decisions the studio recorded for clients since the person's last summary (P-2; the
    /// name is kept for the renderer).
    pub recorded_yesterday: Vec<DigestLine>,
    /// People booked on two things at once, today and the next 30 days (P-4): one line each,
    /// for people who edit the schedule. They link to `/schedule`.
    pub clashes: Vec<String>,
}

/// The page the summary's button opens (NOTIFY-8): the home, whose first group is "Needs you",
/// when something needs the person; otherwise the Projects home showing the projects of its
/// most pressing section (the counters above it lead to the others), the schedule for clashes
/// alone, the project of a recorded decision alone.
pub fn landing(s: &DigestSections) -> String {
    if !s.needs_you.is_empty() {
        "/".into()
    } else if s.late {
        "/?filter=late".into()
    } else if !s.at_risk.is_empty() {
        "/?filter=at_risk".into()
    } else if !s.waiting.is_empty() {
        "/?filter=waiting".into()
    } else if !s.due_this_week.is_empty() {
        "/?filter=due_week".into()
    } else if !s.clashes.is_empty() {
        "/schedule".into()
    } else {
        match s.recorded_yesterday.as_slice() {
            [first, rest @ ..] if rest.iter().all(|l| l.project == first.project) => {
                crate::links::project_page(first.project)
            }
            _ => "/".into(),
        }
    }
}

pub fn is_empty(s: &DigestSections) -> bool {
    !s.pressing
        && s.waiting.is_empty()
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

fn milestone(i: &StudioItem) -> &str {
    i.milestone_name.as_deref().unwrap_or("the review")
}

/// " V2", the studio's own number where the item has one.
fn version(i: &StudioItem) -> String {
    i.version_number
        .or(i.client_number)
        .map(|n| format!(" V{n}"))
        .unwrap_or_default()
}

/// A "needs you" row in words, without its project ("assign 3 comments on Lighting V3").
fn need_text(i: &StudioItem, today: NaiveDate) -> String {
    let count = |n: usize| match n {
        1 => "1 comment".to_string(),
        n => format!("{n} comments"),
    };
    let text = match i.kind {
        StudioItemKind::LateWork => {
            return format!(
                "{} is late by {}, agreed {}, the client {} why",
                milestone(i),
                days(i.overdue_days.unwrap_or_default()),
                i.due_on.map(day).unwrap_or_default(),
                if i.client_told == Some(true) {
                    "has been told"
                } else {
                    "has not been told"
                }
            );
        }
        StudioItemKind::PlanQuestion => "the client has a question about the plan".to_string(),
        StudioItemKind::ExtraRound => format!(
            "answer the extra round {} on {}{}",
            i.round_number.unwrap_or_default(),
            milestone(i),
            version(i)
        ),
        StudioItemKind::UnassignedFeedback => format!(
            "assign {} on {}{}",
            count(i.comment_ids.as_ref().map_or(0, Vec::len)),
            milestone(i),
            version(i)
        ),
        StudioItemKind::VersionReadyToShare => {
            format!("{}{} is ready to share", milestone(i), version(i))
        }
        StudioItemKind::NobodyOnIt => format!("nobody is on {} yet", milestone(i)),
        StudioItemKind::ClientLate => {
            let late = i.overdue_days.unwrap_or_default();
            let what = format!("feedback on {} came {} late", milestone(i), days(late));
            return match &i.new_date {
                Some(n) => format!(
                    "{what}, ask for a new date for {} or keep {}",
                    n.milestone_name,
                    day(n.agreed_date)
                ),
                None => format!("{what}, move the dates or keep them"),
            };
        }
        StudioItemKind::PlanNotSent if i.plan_update == Some(true) => {
            "the changed plan is not sent".to_string()
        }
        StudioItemKind::PlanNotSent => "the plan is not sent".to_string(),
        StudioItemKind::ClientNotSignedIn => {
            let names: Vec<&str> = i
                .invited
                .iter()
                .flatten()
                .map(|p| p.name.as_str())
                .collect();
            format!("not signed in yet: {}", names.join(", "))
        }
        StudioItemKind::DeliveredArchive => "delivered, archive it?".to_string(),
        // Not "needs you" rows without their own wording.
        StudioItemKind::DoubleBooking
        | StudioItemKind::ConfirmPlan
        | StudioItemKind::DecideDateChange
        | StudioItemKind::Review => String::new(),
    };
    match i.since_on.filter(|s| *s < today) {
        Some(since) => format!("{text} (since {})", day(since)),
        None => text,
    }
}

/// A "waiting on the client" row in words, without its project.
fn waiting_text(i: &StudioItem, today: NaiveDate) -> String {
    let what = match i.kind {
        StudioItemKind::ConfirmPlan => "confirming the plan".to_string(),
        StudioItemKind::DecideDateChange => format!("the date change for {}", milestone(i)),
        _ => format!("feedback on {}{}", milestone(i), version(i)),
    };
    let mut text = what;
    if let Some(since) = i.since_on {
        let waited = (today - since).num_days().max(0);
        text.push_str(&format!(
            ", with the client {} (since {})",
            days(waited),
            day(since)
        ));
    }
    if let Some(due) = i.due_on {
        text.push_str(&format!(", due {}", day(due)));
    }
    // An overdue review is said once, here, not again under Late.
    if let Some(n) = i.overdue_days {
        text.push_str(&format!(", late by {}", days(n)));
    }
    text
}

/// A double-booking in words.
fn clash_text(i: &StudioItem) -> String {
    let things: Vec<String> = i
        .booked
        .iter()
        .flatten()
        .map(|b| format!("{}: {}", b.project_name, b.name))
        .collect();
    let more = (i.booked_count.unwrap_or_default() as usize).saturating_sub(things.len());
    let more = match more {
        0 => String::new(),
        n => format!(" and {n} more"),
    };
    let range = match (i.from, i.to) {
        (Some(from), Some(to)) => domain::notify::wording::range(from, to),
        _ => String::new(),
    };
    format!(
        "{} is double-booked {range}: {}{more}",
        i.person_name.as_deref().unwrap_or("Someone"),
        things.join(", ")
    )
}

/// Why a project is in trouble, in words.
fn reason_text(r: &HealthReasonView) -> String {
    let name = r.milestone_name.as_deref().unwrap_or("a milestone");
    match (r.code, r.due_on) {
        (HealthReasonCode::MilestoneLate, Some(due)) => format!("{name} was due {}", day(due)),
        (HealthReasonCode::VersionAfterAgreed, Some(agreed)) => format!(
            "the next version of {name} is expected {}, after the agreed {}",
            r.expected_on.map(day).unwrap_or_default(),
            day(agreed)
        ),
        (HealthReasonCode::MilestoneOverrun, Some(end)) => {
            format!("{name} is past its planned end ({})", day(end))
        }
        _ => "a date change is waiting for the client".to_string(),
    }
}

/// The digest's sections for `user` (over the projects they can see) on IST day `today`.
pub async fn sections_for(
    conn: &mut PgConnection,
    user: &Principal,
    today: NaiveDate,
) -> Result<DigestSections, sqlx::Error> {
    let studio: StudioId = user.studio_id;
    let calendar = studio_calendar(conn, studio).await?;
    let home = db::studio_home::load(conn, user, None, ist_start(today)).await?;
    let names: HashMap<ProjectId, &str> = home
        .running
        .iter()
        .map(|r| (ProjectId(r.project_id), r.name.as_str()))
        .collect();
    let line = |i: &StudioItem, text: String| DigestLine {
        project: ProjectId(i.project_id.unwrap_or_default()),
        text: format!("{}: {text}", i.project_name.as_deref().unwrap_or_default()),
    };
    let mut s = DigestSections {
        pressing: home.needs_you.iter().any(|i| {
            !matches!(
                i.kind,
                StudioItemKind::DeliveredArchive | StudioItemKind::DoubleBooking
            )
        }),
        waiting: home
            .waiting
            .iter()
            .map(|i| line(i, waiting_text(i, today)))
            .collect(),
        ..DigestSections::default()
    };
    for i in &home.needs_you {
        // Clashes are for the people who fix them (P-4): the home lists them to nobody else.
        if i.kind == StudioItemKind::DoubleBooking {
            s.clashes.push(clash_text(i));
        } else {
            s.needs_you.push(line(i, need_text(i, today)));
        }
    }

    // Health, overdue milestones and agreed dates, from the same facts.
    for r in &home.running {
        let project = ProjectId(r.project_id);
        let Some(facts) = home.facts.get(&r.project_id) else {
            continue;
        };
        let f = facts.planning();
        if r.health != Health::OnTrack {
            let label = if r.health == Health::Late {
                "late"
            } else {
                "at risk"
            };
            s.late |= r.health == Health::Late;
            s.at_risk.push(DigestLine {
                project,
                text: match &r.health_reason {
                    Some(why) => format!("{}: {label}, {}", r.name, reason_text(why)),
                    None => format!("{}: {label}", r.name),
                },
            });
        }
        for m in &facts.milestones {
            // On hold (0126): no day counts.
            if m.status == WorkStatus::Done || m.dates_placeholder || f.on_hold {
                continue;
            }
            let held = facts
                .client_reviews
                .iter()
                .any(|r| r.position == m.position);
            let due = domain::planning::due(m);
            if facts.ever_sent && m.kind.client_facing() && !held && today > due {
                let name = facts
                    .milestone_names
                    .get(&m.position)
                    .map_or("a milestone", |(_, n)| n.as_str());
                s.overdue.push(DigestLine {
                    project,
                    text: format!(
                        "{}: {name} was due {} ({} ago)",
                        r.name,
                        day(due),
                        days((today - due).num_days())
                    ),
                });
            }
        }
        // "Due this week" is the Projects home's definition: a project not yet delivered whose
        // delivery date falls in this Monday-to-Sunday week (SPEC-11). A review's feedback day
        // is said under "Waiting on the client".
        if let Some(due) = domain::planning::delivery_due_this_week(&f, today) {
            s.due_this_week.push(DigestLine {
                project,
                text: format!("{}: delivery due {}", r.name, day(due)),
            });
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
        let Some(name) = names.get(&project) else {
            continue;
        };
        let Some(phrase) = decision_phrase(&kind, &project_name, &facts, false) else {
            continue;
        };
        s.recorded_yesterday.push(DigestLine {
            project,
            text: format!("{name}: {phrase}, recorded by {recorder}"),
        });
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
    let [needs_you, waiting, overdue, at_risk, due, recorded, clashes] = DIGEST_HEADINGS;
    section(&mut out, needs_you, &s.needs_you, origin);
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
                "open": landing(&sections),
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
        target: d
            .get("open")
            .and_then(Value::as_str)
            .unwrap_or("/")
            .to_string(),
        dedupe_by_subject: false,
        inbox: false,
        batch_items: vec![],
        in_app_only: vec![],
    })
}
