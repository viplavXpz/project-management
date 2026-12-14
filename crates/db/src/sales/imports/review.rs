//! The review queue: rows the import would not decide by itself. The sales lead merges, creates
//! or skips each. These run as the person who decides, never in the system context.

use chrono::{DateTime, Utc};
use domain::ids::UserId;
use domain::sales::ids::SalesPersonId;
use domain::sales::imports::{Decision, LookupIndex, MappedRow, ReviewReason};
use domain::sales::status::SetStatus;
use sqlx::PgConnection;
use uuid::Uuid;

use super::jobs::ImportJob;
use super::stage::Staged;
use super::write::{CompanyCache, Ctx, create_person, map_staged, merge_into};
use crate::sales::people;

/// A person a doubtful row might be.
#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct PersonBrief {
    pub id: Uuid,
    pub name: String,
    pub email: Option<String>,
    pub status: String,
    pub owner_id: Option<Uuid>,
    pub company_name: Option<String>,
    pub phone: Option<String>,
    pub created_at: DateTime<Utc>,
}

/// One row waiting for a decision.
#[derive(Debug, Clone, PartialEq)]
pub struct ReviewItem {
    pub n: i32,
    pub reason: String,
    pub incoming: MappedRow,
    pub matches: Vec<PersonBrief>,
}

const BRIEF_SELECT: &str = "select p.id, p.name, p.email::text as email, p.status, p.owner_id, \
       c.name as company_name, \
       (select ph.e164 from app.sales_phones ph where ph.person_id = p.id \
        order by ph.is_main desc, ph.created_at, ph.id limit 1) as phone, \
       p.created_at \
     from app.sales_people p left join app.sales_companies c on c.id = p.company_id";

async fn briefs(conn: &mut PgConnection, ids: &[Uuid]) -> Result<Vec<PersonBrief>, sqlx::Error> {
    sqlx::query_as(&format!(
        "{BRIEF_SELECT} where p.id = any($1) order by p.created_at, p.id"
    ))
    .bind(ids)
    .fetch_all(conn)
    .await
}

/// The rows waiting after row `after_n`, oldest first.
pub async fn page(
    conn: &mut PgConnection,
    job: &ImportJob,
    after_n: i32,
    limit: i64,
) -> Result<Vec<ReviewItem>, sqlx::Error> {
    let rows: Vec<(i32, serde_json::Value, Option<String>, Vec<Uuid>)> = sqlx::query_as(
        "select n, data, reason, matches from app.sales_import_rows \
         where job_id = $1 and outcome = 'review' and n > $2 order by n limit $3",
    )
    .bind(job.id)
    .bind(after_n)
    .bind(limit.clamp(1, 100))
    .fetch_all(&mut *conn)
    .await?;
    let mapping = job.mapping();
    let names = people::status_names(conn).await?;
    let mut out = Vec::with_capacity(rows.len());
    for (n, data, reason, matches) in rows {
        let incoming = Staged::from_json(&data)
            .map(|s| map_staged(&s, &mapping, &names))
            .unwrap_or_default();
        let matches = briefs(conn, &matches).await?;
        out.push(ReviewItem {
            n,
            reason: reason.unwrap_or_default(),
            incoming,
            matches,
        });
    }
    Ok(out)
}

/// (staged data, outcome, reason, matches)
type WaitingRow = (serde_json::Value, Option<String>, Option<String>, Vec<Uuid>);

#[derive(Debug, thiserror::Error)]
pub enum ReviewError {
    /// No such row waiting for review (answer 404).
    #[error("not found")]
    NotFound,
    /// Someone decided it already (answer 409).
    #[error("already decided")]
    AlreadyDecided,
    /// This decision does not fit this row (answer 422).
    #[error("not allowed")]
    NotAllowed,
    #[error(transparent)]
    Db(#[from] sqlx::Error),
}

/// What a decision did.
#[derive(Debug, Clone, PartialEq)]
pub struct Decided {
    pub outcome: &'static str,
    pub person_id: Option<Uuid>,
}

/// Decide row `n` of the job. A row is decided once.
pub async fn decide(
    conn: &mut PgConnection,
    job: &ImportJob,
    n: i32,
    decision: Decision,
    actor: UserId,
    now: DateTime<Utc>,
) -> Result<Decided, ReviewError> {
    let row: Option<WaitingRow> = sqlx::query_as(
        "select data, outcome, reason, matches from app.sales_import_rows \
             where job_id = $1 and n = $2 for update",
    )
    .bind(job.id)
    .bind(n)
    .fetch_optional(&mut *conn)
    .await?;
    let Some((data, outcome, reason, matches)) = row else {
        return Err(ReviewError::NotFound);
    };
    match outcome.as_deref() {
        Some("review") => {}
        None => return Err(ReviewError::NotFound),
        Some(_) => return Err(ReviewError::AlreadyDecided),
    }
    let reason = reason
        .as_deref()
        .and_then(ReviewReason::parse)
        .ok_or(ReviewError::NotFound)?;
    // Who the row may be, oldest first; people this caller may not see are not offered.
    let people_ids: Vec<Uuid> = briefs(conn, &matches)
        .await?
        .into_iter()
        .map(|b| b.id)
        .collect();
    let allowed = match decision {
        Decision::Skip | Decision::Create => true,
        Decision::Merge => reason != ReviewReason::BadNumber && !people_ids.is_empty(),
        Decision::MarkRepeat => reason == ReviewReason::MatchesTwoPeople && people_ids.len() >= 2,
    };
    if !allowed {
        return Err(ReviewError::NotAllowed);
    }
    let staged = Staged::from_json(&data).ok_or(ReviewError::NotFound)?;
    let mut ctx = Ctx::load(conn, job, now).await?;
    let row = map_staged(&staged, &job.mapping(), &ctx.names);
    ctx.actor = Some(actor);
    let mut index = LookupIndex::new();
    let mut companies = CompanyCache::new();

    let (new_outcome, person, created) = match decision {
        Decision::Skip => ("skipped", None, false),
        Decision::Create => {
            let id = create_person(conn, &ctx, &mut index, &mut companies, &row, false).await?;
            ("created", Some(id), true)
        }
        Decision::Merge => {
            let target = people_ids[0];
            merge_into(conn, &ctx, &mut index, &mut companies, target, &row).await?;
            if reason == ReviewReason::StatusWouldChange {
                take_status(conn, actor, target, &row, now).await?;
            }
            ("merged", Some(target), false)
        }
        Decision::MarkRepeat => {
            let (older, newer) = (people_ids[0], people_ids[people_ids.len() - 1]);
            match people::set_status_by(
                conn,
                Some(actor),
                SalesPersonId(newer),
                &SetStatus {
                    code: "RE".into(),
                    ..SetStatus::default()
                },
                now,
            )
            .await
            {
                Ok(_) => {}
                Err(people::SetStatusError::Db(e)) => return Err(e.into()),
                // A status that cannot be set leaves the person as they are.
                Err(_) => {}
            }
            merge_into(conn, &ctx, &mut index, &mut companies, older, &row).await?;
            ("merged", Some(older), false)
        }
    };

    sqlx::query(
        "update app.sales_import_rows set outcome = $3, person_id = $4, decision = $5, \
           decided_by = $6, decided_at = $7 where job_id = $1 and n = $2",
    )
    .bind(job.id)
    .bind(n)
    .bind(new_outcome)
    .bind(person)
    .bind(decision.as_str())
    .bind(actor.as_uuid())
    .bind(now)
    .execute(&mut *conn)
    .await?;
    if let Some(p) = person {
        sqlx::query(
            "insert into app.sales_people_imports (person_id, job_id, studio_id, created) \
             values ($1, $2, $3, $4) on conflict (person_id, job_id) do nothing",
        )
        .bind(p)
        .bind(job.id)
        .bind(job.studio_id)
        .bind(created)
        .execute(&mut *conn)
        .await?;
    }
    let (c, m, s) = (
        i32::from(new_outcome == "created"),
        i32::from(new_outcome == "merged"),
        i32::from(new_outcome == "skipped"),
    );
    sqlx::query(
        "update app.sales_import_jobs set created = created + $2, merged = merged + $3, \
           skipped_other = skipped_other + $4 where id = $1",
    )
    .bind(job.id)
    .bind(c)
    .bind(m)
    .bind(s)
    .execute(&mut *conn)
    .await?;
    crate::sales::live::hint_all(
        conn,
        job.studio(),
        domain::sales::live::SalesTopic::Board,
        None,
    )
    .await?;
    Ok(Decided {
        outcome: new_outcome,
        person_id: person,
    })
}

/// Take the status the file has: the sales lead chose to merge a row whose status differs.
/// A status that cannot be set from the row alone (a follow-up date or meeting time is missing)
/// is left as it is.
async fn take_status(
    conn: &mut PgConnection,
    actor: UserId,
    person: Uuid,
    row: &MappedRow,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    let Some(code) = row.status.clone() else {
        return Ok(());
    };
    let zone: Option<String> =
        sqlx::query_scalar("select time_zone from app.sales_people where id = $1")
            .bind(person)
            .fetch_optional(&mut *conn)
            .await?
            .flatten();
    let req = SetStatus {
        code,
        follow_up_on: row.follow_up_date,
        follow_up_time: None,
        meeting_at: row.meeting_at(zone.as_deref().unwrap_or("Asia/Kolkata")),
        meeting_remarks: row.meeting_remarks.clone(),
        lost_reason: None,
                ..Default::default()
    };
    match people::set_status_by(conn, Some(actor), SalesPersonId(person), &req, now).await {
        Ok(_) => Ok(()),
        Err(people::SetStatusError::Db(e)) => Err(e),
        Err(_) => Ok(()),
    }
}
