//! A client's question about the plan they were sent ("Something doesn't work", UX redesign S3).
//! It changes nothing about the plan. It is open until a studio person marks it answered, the
//! project is archived, or a newer plan is sent (`app.plan_question_open`, the one rule).

use chrono::{DateTime, Utc};
use domain::ids::{ProjectId, UserId};
use sqlx::PgConnection;
use uuid::Uuid;

/// Questions one person may ask about one version of a plan.
pub const MAX_PER_PLAN: i32 = 3;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AskOutcome {
    Asked {
        id: Uuid,
        version: i32,
        at: DateTime<Utc>,
    },
    /// `not_sent | too_many_questions | project_archived`.
    Refused(&'static str),
    NotFound,
}

/// Ask, as the context's client member (`app.ask_plan_question` checks everything and writes the
/// notification's outbox row). `text` is already validated.
pub async fn ask(
    conn: &mut PgConnection,
    project: ProjectId,
    text: &str,
    now: DateTime<Utc>,
) -> Result<AskOutcome, sqlx::Error> {
    let (outcome, id, version, at): (String, Option<Uuid>, Option<i32>, Option<DateTime<Utc>>) =
        sqlx::query_as("select * from app.ask_plan_question($1, $2, $3, $4)")
            .bind(project.as_uuid())
            .bind(text)
            .bind(now)
            .bind(MAX_PER_PLAN)
            .fetch_one(conn)
            .await?;
    Ok(match (outcome.as_str(), id, version, at) {
        ("ok", Some(id), Some(version), Some(at)) => AskOutcome::Asked { id, version, at },
        ("not_sent", ..) => AskOutcome::Refused("not_sent"),
        ("too_many_questions", ..) => AskOutcome::Refused("too_many_questions"),
        ("project_archived", ..) => AskOutcome::Refused("project_archived"),
        _ => AskOutcome::NotFound,
    })
}

/// An open question.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct PlanQuestion {
    pub id: Uuid,
    pub project_id: Uuid,
    /// The plan version it is about.
    pub version: i32,
    pub body: String,
    pub asked_by: Uuid,
    /// The client person's name.
    pub asked_by_name: String,
    pub asked_at: DateTime<Utc>,
}

/// The open questions about the plans of `projects`, oldest first, under the caller's row-level
/// view. One statement whatever the number of projects (for the studio's needs-you list, the
/// project overview and the digest).
pub async fn open_plan_questions(
    conn: &mut PgConnection,
    projects: &[ProjectId],
) -> Result<Vec<PlanQuestion>, sqlx::Error> {
    let ids: Vec<Uuid> = projects.iter().map(|p| p.as_uuid()).collect();
    sqlx::query_as(
        "select q.id, q.project_id, s.version, q.body, q.asked_by, \
                coalesce(u.display_name, '') as asked_by_name, q.asked_at \
         from app.plan_questions q \
         join app.plan_snapshots s on s.id = q.snapshot_id \
         left join app.users u on u.id = q.asked_by \
         where q.project_id = any($1) and app.plan_question_open(q) \
         order by q.asked_at, q.id",
    )
    .bind(&ids)
    .fetch_all(conn)
    .await
}

/// Mark a question answered. `None`: no such question on the project the caller may answer;
/// `Some(false)`: it was answered before (kept as it was).
pub async fn mark_answered(
    conn: &mut PgConnection,
    project: ProjectId,
    id: Uuid,
    by: UserId,
    now: DateTime<Utc>,
) -> Result<Option<bool>, sqlx::Error> {
    let changed = sqlx::query(
        "update app.plan_questions set answered_by = $3, answered_at = $4 \
         where id = $1 and project_id = $2 and answered_at is null",
    )
    .bind(id)
    .bind(project.as_uuid())
    .bind(by.as_uuid())
    .bind(now)
    .execute(&mut *conn)
    .await?
    .rows_affected();
    if changed == 1 {
        return Ok(Some(true));
    }
    let known: bool = sqlx::query_scalar(
        "select exists (select 1 from app.plan_questions where id = $1 and project_id = $2)",
    )
    .bind(id)
    .bind(project.as_uuid())
    .fetch_one(conn)
    .await?;
    Ok(known.then_some(false))
}
