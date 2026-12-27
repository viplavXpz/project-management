//! The delay warnings (catalogue `LateWarning`; owner decision, 18 Dec 2026): once a day, at or
//! after 09:20 IST on a studio working day, tell the people who may move a project's dates
//!
//! - `due_tomorrow`: a client-facing step is due on the next working day and nothing waits with
//!   the client for it;
//! - `studio_late`: a client-facing step the studio holds is past its due day
//!   (`domain::delays::studio_late`);
//! - `client_late`: a review's feedback day passed and the client still holds it (passed in the
//!   client's own day, D15: a client behind IST is not late during their due day);
//! - `plan_late`: a sent plan was not confirmed by its day.
//!
//! Only in the first two working days of it (older lateness is on the pages already), and each is
//! said once: `late:{kind}:{subject}:{due}` (a new due day is new news). A paused project
//! says nothing (its clock stopped), nor does an archived or delivered one. The project page's
//! banner carries the suggestion itself; this only points at it.

use chrono::{DateTime, NaiveDate, NaiveTime, Utc};
use domain::capability::Cap;
use domain::ids::{MilestoneId, ProjectId, StudioId};
use domain::needs_you::{NeedKind, client_due_on};
use domain::notify::wording::EventFacts;
use domain::planning::{PlanStatus, WorkStatus, due, today_ist};
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};
use uuid::Uuid;

use crate::NotifyError;
use crate::facts::Loaded;
use crate::links;
use crate::outbox::OutboxRow;
use crate::recipients::Who;
use crate::waiting::studio_calendar;

pub const SCAN_AT_IST: NaiveTime = NaiveTime::from_hms_opt(9, 20, 0).unwrap();

/// Whether the day's scan may run at `now`.
pub fn due_now(now: DateTime<Utc>) -> bool {
    now.with_timezone(&domain::clock::studio_tz()).time() >= SCAN_AT_IST
}

/// A thing is news for this many working days after its day: a scan that was missed is caught up,
/// and nobody hears about what was late long before (the first scan after a release included).
const NEWS_DAYS: u32 = 2;

/// One warning to write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Warning {
    pub project: ProjectId,
    pub kind: &'static str,
    pub subject: Uuid,
    pub milestone: String,
    pub due_on: NaiveDate,
}

impl Warning {
    pub fn key(&self) -> String {
        format!("late:{}:{}:{}", self.kind, self.subject, self.due_on)
    }
}

/// The warnings of one project today, from its planning facts (the rules above). `client_today`:
/// the client's own day (`domain::notify::quiet::client_day`), on which their reviews are late.
pub fn warnings(
    project: ProjectId,
    f: &db::projects::PlanFacts,
    plan_due: Option<NaiveDate>,
    today: NaiveDate,
    client_today: NaiveDate,
    tomorrow: NaiveDate,
) -> Vec<Warning> {
    if f.on_hold.is_some() {
        return Vec::new();
    }
    let pf = f.planning();
    if domain::planning::stage(&pf) == domain::planning::Stage::Delivered {
        return Vec::new();
    }
    let name = |position: i32| {
        f.milestone_names
            .get(&position)
            .cloned()
            .unwrap_or((Uuid::nil(), String::new()))
    };
    let mut out = Vec::new();
    for position in domain::delays::studio_late(&pf, today) {
        let Some(m) = f.milestones.iter().find(|m| m.position == position) else {
            continue;
        };
        let (id, milestone) = name(position);
        out.push(Warning {
            project,
            kind: "studio_late",
            subject: id,
            milestone,
            due_on: due(m),
        });
    }
    for r in &f.client_reviews {
        if r.feedback_due < client_today {
            let (id, milestone) = name(r.position);
            out.push(Warning {
                project,
                kind: "client_late",
                subject: id,
                milestone,
                due_on: r.feedback_due,
            });
        }
    }
    if f.ever_sent {
        for m in &f.milestones {
            let held = f.client_reviews.iter().any(|r| r.position == m.position);
            if m.kind.client_facing()
                && m.status != WorkStatus::Done
                && !m.dates_placeholder
                && !held
                && due(m) == tomorrow
            {
                let (id, milestone) = name(m.position);
                out.push(Warning {
                    project,
                    kind: "due_tomorrow",
                    subject: id,
                    milestone,
                    due_on: tomorrow,
                });
            }
        }
    }
    if f.plan == PlanStatus::Sent
        && let Some(d) = plan_due.filter(|d| *d < today)
    {
        out.push(Warning {
            project,
            kind: "plan_late",
            subject: project.as_uuid(),
            milestone: String::new(),
            due_on: d,
        });
    }
    out
}

async fn plan_sent_on(conn: &mut PgConnection) -> Result<Vec<(Uuid, DateTime<Utc>)>, sqlx::Error> {
    sqlx::query_as(
        "select project_id, max(sent_at) from app.plan_snapshots where status = 'sent' \
         group by project_id",
    )
    .fetch_all(conn)
    .await
}

/// Write today's warnings. Returns the number of new outbox rows.
pub async fn scan(db: &PgPool, now: DateTime<Utc>) -> Result<u32, NotifyError> {
    if !due_now(now) {
        return Ok(0);
    }
    let today = today_ist(now);
    let mut conn = db.acquire().await?;
    let projects: Vec<(Uuid, Uuid)> = sqlx::query_as(
        "select id, studio_id from app.projects where archived_at is null order by studio_id, id",
    )
    .fetch_all(&mut *conn)
    .await?;
    let facts = db::projects::facts_all(&mut conn).await?;
    let zones = db::delays::answerer_zones(&mut conn, None).await?;
    let sent = plan_sent_on(&mut conn).await?;
    // A late step somebody already decided about (moved, kept, or asked the client) is not news.
    let decided: std::collections::HashSet<(Uuid, NaiveDate)> = sqlx::query_as(
        "select subject_id, due_on from app.date_shifts where cause = 'studio_late'",
    )
    .fetch_all(&mut *conn)
    .await?
    .into_iter()
    .collect();
    let mut written = 0;
    let mut calendars: std::collections::HashMap<Uuid, crate::waiting::StudioCalendar> =
        std::collections::HashMap::new();
    for (project, studio) in projects {
        if let std::collections::hash_map::Entry::Vacant(e) = calendars.entry(studio) {
            e.insert(studio_calendar(&mut conn, StudioId(studio)).await?);
        }
        let calendar = &calendars[&studio];
        let cal = calendar.cal();
        if !cal.is_working(today) {
            continue;
        }
        let Some(f) = facts.get(&project) else {
            continue;
        };
        let tomorrow = domain::delays::shift_working(today, 1, &cal);
        // The day every screen shows: a paused project's plan counts again from the day it was
        // picked up (`db::client_progress`).
        let plan_due = sent.iter().find(|(p, _)| *p == project).map(|(_, at)| {
            let since = domain::delays::clock_from(today_ist(*at), &f.pauses);
            client_due_on(NeedKind::ConfirmPlan, since, None, &cal)
        });
        let client_today = domain::notify::quiet::client_day(
            now,
            zones
                .get(&project)
                .into_iter()
                .flatten()
                .map(Option::as_deref),
        );
        for w in warnings(
            ProjectId(project),
            f,
            plan_due,
            today,
            client_today,
            tomorrow,
        ) {
            let day = if w.kind == "client_late" {
                client_today
            } else {
                today
            };
            let old = domain::delays::working_days_after(w.due_on, day, &cal) > NEWS_DAYS;
            if old || w.kind == "studio_late" && decided.contains(&(w.subject, w.due_on)) {
                continue;
            }
            let data = json!({
                "event": "late_warning",
                "kind": w.kind,
                "milestone": w.milestone,
                "due_on": w.due_on,
            });
            let n = sqlx::query(
                "insert into app.notify_outbox \
                   (studio_id, source, action, project_id, subject_type, subject_id, data, at, \
                    dedupe_key) \
                 values ($1, 'scan', 'late_warning', $2, 'project', $3, $4, $5, $6) \
                 on conflict (studio_id, dedupe_key) do nothing",
            )
            .bind(studio)
            .bind(project)
            .bind(w.subject)
            .bind(data)
            .bind(now)
            .bind(w.key())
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

/// The facts and recipients of a warning: who may move the project's dates.
pub fn load(
    row: &OutboxRow,
    project: Option<ProjectId>,
    label: Option<domain::notify::wording::ProjectLabel>,
) -> Option<Loaded> {
    let (p, label) = (project?, label?);
    let d = &row.data;
    Some(Loaded {
        facts: EventFacts::LateWarning {
            project: label,
            kind: d.get("kind")?.as_str()?.to_string(),
            milestone: d
                .get("milestone")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            due_on: date(d, "due_on")?,
        },
        project: Some(p),
        who: match (d.get("kind").and_then(Value::as_str), row.subject_id) {
            // The day before, whoever works on the step hears it too.
            (Some("due_tomorrow"), Some(m)) => vec![
                Who::StudioHolders(Cap::DateChangeRequest),
                Who::MilestonePeople(MilestoneId(m)),
            ],
            _ => vec![Who::StudioHolders(Cap::DateChangeRequest)],
        },
        else_client_all: false,
        exclude: vec![],
        target: links::project_page(p),
        dedupe_by_subject: false,
        inbox: false,
        batch_items: vec![],
        in_app_only: vec![],
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use domain::planning::{ClientReview, MilestoneFacts, MilestoneKind};
    use std::collections::HashMap;

    fn d(m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2027, m, day).unwrap()
    }

    fn m(position: i32, kind: MilestoneKind, end: NaiveDate) -> MilestoneFacts {
        MilestoneFacts {
            position,
            kind,
            status: WorkStatus::NotStarted,
            planned_start: d(1, 1),
            planned_end: end,
            agreed_date: Some(end),
            dates_placeholder: false,
        }
    }

    fn facts() -> db::projects::PlanFacts {
        let mut f = db::projects::PlanFacts::empty();
        f.plan = PlanStatus::Confirmed;
        f.ever_sent = true;
        f.ever_confirmed = true;
        f.milestones = vec![
            m(0, MilestoneKind::Review, d(1, 4)),
            m(1, MilestoneKind::Review, d(1, 15)),
            m(2, MilestoneKind::Delivery, d(1, 22)),
        ];
        f.milestone_names = HashMap::from([
            (0, (Uuid::from_u128(1), "Look".to_string())),
            (1, (Uuid::from_u128(2), "Hero film".to_string())),
            (2, (Uuid::from_u128(3), "Delivery".to_string())),
        ]);
        f
    }

    #[test]
    fn warns_of_late_steps_late_answers_and_what_is_due_tomorrow() {
        let p = ProjectId::new();
        let mut f = facts();
        // Thu 14 Jan: Look is late (the studio's), Hero film is due tomorrow.
        let w = warnings(p, &f, None, d(1, 14), d(1, 14), d(1, 15));
        let kinds: Vec<(&str, &str)> = w.iter().map(|w| (w.kind, w.milestone.as_str())).collect();
        assert_eq!(
            kinds,
            vec![("studio_late", "Look"), ("due_tomorrow", "Hero film")]
        );
        assert_eq!(
            w[0].key(),
            format!("late:studio_late:{}:2027-01-04", Uuid::from_u128(1))
        );
        // With the client: the lateness is theirs.
        f.client_reviews = vec![ClientReview {
            position: 0,
            feedback_due: d(1, 4),
        }];
        let w = warnings(p, &f, None, d(1, 14), d(1, 14), d(1, 15));
        assert_eq!(w[0].kind, "client_late");
        // On hold: nothing.
        f.on_hold = Some((d(1, 11), None));
        assert!(warnings(p, &f, None, d(1, 14), d(1, 14), d(1, 15)).is_empty());
    }

    /// D15, round 2 (4.1): on the IST day after the feedback day a client behind IST may still be
    /// on their due day: not late yet; once their own day is past, late.
    #[test]
    fn a_client_behind_ist_is_late_only_after_their_own_due_day() {
        let p = ProjectId::new();
        let mut f = facts();
        f.client_reviews = vec![ClientReview {
            position: 1,
            feedback_due: d(1, 15),
        }];
        let late = |client_today| {
            warnings(p, &f, None, d(1, 16), client_today, d(1, 18))
                .iter()
                .any(|w| w.kind == "client_late")
        };
        assert!(!late(d(1, 15)), "still their due day");
        assert!(late(d(1, 16)));
    }

    #[test]
    fn a_plan_not_confirmed_in_time() {
        let p = ProjectId::new();
        let mut f = facts();
        f.plan = PlanStatus::Sent;
        let w = warnings(p, &f, Some(d(1, 6)), d(1, 7), d(1, 7), d(1, 8));
        assert!(
            w.iter()
                .any(|w| w.kind == "plan_late" && w.due_on == d(1, 6))
        );
        assert!(
            !warnings(p, &f, Some(d(1, 7)), d(1, 7), d(1, 7), d(1, 8))
                .iter()
                .any(|w| w.kind == "plan_late")
        );
    }
}
