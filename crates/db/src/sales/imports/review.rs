//! The review queue: rows the import would not decide by itself. The sales lead merges, creates
//! or skips each. These run as the person who decides, never in the system context.

use chrono::{DateTime, Utc};
use domain::ids::UserId;
use domain::sales::ids::SalesPersonId;
use domain::sales::imports::{
    Decision, LookupIndex, MappedRow, Plan, ReviewReason, plan, safe_to_close,
};
use domain::sales::status::SetStatus;
use domain::sales::timeline::{EntryKind, NewEntry};
use serde_json::json;
use sqlx::PgConnection;
use uuid::Uuid;

use super::jobs::ImportJob;
use super::stage::Staged;
use super::write::{
    CompanyCache, Ctx, create_person, ensure_company, load_index, lock_imports, map_staged,
    merge_fill, merge_into, settle_merged,
};
use crate::sales::{people, timeline};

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
    /// The lead's market: it keeps it when the row is merged into it (22 Dec 2026).
    pub market: String,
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
       p.created_at, p.market \
     from app.sales_people p left join app.companies c on c.id = p.company_id";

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
    /// The row's values cannot be saved (answer 422 `cannot_save`): add the lead by hand.
    #[error("cannot save")]
    CannotSave,
    /// "Add as new" on a row with no mobile (answer 422 `no_mobile`): a lead is never made
    /// without one (the owner, 23 Dec).
    #[error("no mobile")]
    NoMobile,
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
    lock_imports(&mut *conn, job.studio()).await?;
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
        Decision::Skip => true,
        // A row the database refused cannot be saved from here either.
        Decision::Create => reason != ReviewReason::CreateFailed,
        // A client's contact who fits two leads is not merged into a guess.
        Decision::Merge if reason == ReviewReason::ClientContact => people_ids.len() == 1,
        Decision::Merge => reason != ReviewReason::BadNumber && !people_ids.is_empty(),
        Decision::MarkRepeat => reason == ReviewReason::MatchesTwoPeople && people_ids.len() >= 2,
        Decision::MoveCompany => reason == ReviewReason::MovedCompany && !people_ids.is_empty(),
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
            if row.main_phone().is_none() {
                return Err(ReviewError::NoMobile);
            }
            use sqlx::Connection as _;
            let mut sp = conn.begin().await?;
            match create_person(&mut sp, &ctx, &mut index, &mut companies, &row).await {
                Ok(id) => {
                    sp.commit().await?;
                    ("created", Some(id), true)
                }
                Err(e) if super::write::row_failure(&e) => {
                    sp.rollback().await?;
                    return Err(ReviewError::CannotSave);
                }
                Err(e) => return Err(e.into()),
            }
        }
        Decision::Merge => {
            let target = people_ids[0];
            if reason == ReviewReason::StatusWouldChange {
                // The file's status first, then the numbers: a lead left with only office
                // lines ends NNF, whatever status the file gave it.
                merge_fill(conn, &ctx, &mut index, &mut companies, target, &row).await?;
                take_status(conn, actor, target, &row, now).await?;
                settle_merged(conn, &ctx, &mut index, target).await?;
            } else {
                merge_into(conn, &ctx, &mut index, &mut companies, target, &row).await?;
            }
            ("merged", Some(target), false)
        }
        Decision::MoveCompany => {
            let target = people_ids[0];
            merge_into(conn, &ctx, &mut index, &mut companies, target, &row).await?;
            move_company(conn, &ctx, &mut companies, target, &row).await?;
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
                Ok(change) => mark_imported(conn, change.timeline_id).await?,
                Err(people::SetStatusError::Db(e)) => return Err(e.into()),
                // A status that cannot be set leaves the person as they are.
                Err(_) => {}
            }
            merge_into(conn, &ctx, &mut index, &mut companies, older, &row).await?;
            ("merged", Some(older), false)
        }
    };

    record(
        conn,
        job,
        n,
        &Recorded {
            outcome: new_outcome,
            person,
            created,
            decision,
            reason,
            row: &row,
        },
        actor,
        now,
    )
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

/// Put a lead at the row's company (found or made), as the company cell of a lead does: the
/// rep, the status, the list and the filled fields stay. Written on the lead's history by the
/// person who decided.
async fn move_company(
    conn: &mut PgConnection,
    ctx: &Ctx<'_>,
    companies: &mut CompanyCache,
    person: Uuid,
    row: &MappedRow,
) -> Result<(), sqlx::Error> {
    let Some(to) = ensure_company(conn, ctx, companies, row).await? else {
        return Ok(());
    };
    let (from, from_name): (Option<Uuid>, Option<String>) = sqlx::query_as(
        "select p.company_id, c.name from app.sales_people p \
         left join app.companies c on c.id = p.company_id where p.id = $1",
    )
    .bind(person)
    .fetch_one(&mut *conn)
    .await?;
    if from == Some(to) {
        return Ok(());
    }
    sqlx::query("update app.sales_people set company_id = $2, updated_at = $3 where id = $1")
        .bind(person)
        .bind(to)
        .bind(ctx.now)
        .execute(&mut *conn)
        .await?;
    let to_name: Option<String> =
        sqlx::query_scalar("select name from app.companies where id = $1")
            .bind(to)
            .fetch_optional(&mut *conn)
            .await?;
    let name = to_name
        .or_else(|| row.company_name.clone())
        .unwrap_or_default();
    let summary = match &from_name {
        Some(f) => format!("Company changed from {f} to {name}"),
        None => format!("Company set to {name}"),
    };
    timeline::add(
        conn,
        ctx.job.studio(),
        &NewEntry {
            person: SalesPersonId(person),
            at: ctx.now,
            actor: ctx.actor,
            kind: EntryKind::Change,
            summary,
            data: json!({ "field": "company", "from": { "id": from, "name": from_name },
                          "to": { "id": to, "name": name } }),
            ref_id: Some(ctx.job.id),
        },
    )
    .await?;
    Ok(())
}

/// A decision to write down.
struct Recorded<'a> {
    outcome: &'static str,
    person: Option<Uuid>,
    created: bool,
    decision: Decision,
    reason: ReviewReason,
    row: &'a MappedRow,
}

/// Write a decided row: its outcome, the person it touched, the job's counts, and the decision
/// remembered for the next import of the same row (migration 0124).
async fn record(
    conn: &mut PgConnection,
    job: &ImportJob,
    n: i32,
    d: &Recorded<'_>,
    actor: UserId,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "update app.sales_import_rows set outcome = $3, person_id = $4, decision = $5, \
           decided_by = $6, decided_at = $7 where job_id = $1 and n = $2",
    )
    .bind(job.id)
    .bind(n)
    .bind(d.outcome)
    .bind(d.person)
    .bind(d.decision.as_str())
    .bind(actor.as_uuid())
    .bind(now)
    .execute(&mut *conn)
    .await?;
    if let Some(p) = d.person {
        sqlx::query(
            "insert into app.sales_people_imports (person_id, job_id, studio_id, created) \
             values ($1, $2, $3, $4) on conflict (person_id, job_id) do nothing",
        )
        .bind(p)
        .bind(job.id)
        .bind(job.studio_id)
        .bind(d.created)
        .execute(&mut *conn)
        .await?;
    }
    if let Some(fp) = d.row.fingerprint() {
        sqlx::query(
            "insert into app.sales_import_memory \
               (studio_id, fingerprint, reason, decision, person_id, job_id, n, decided_by, decided_at) \
             values ($1, $2, $3, $4, $5, $6, $7, $8, $9) \
             on conflict (studio_id, fingerprint) do update set reason = excluded.reason, \
               decision = excluded.decision, person_id = excluded.person_id, \
               job_id = excluded.job_id, n = excluded.n, decided_by = excluded.decided_by, \
               decided_at = excluded.decided_at",
        )
        .bind(job.studio_id)
        .bind(&fp)
        .bind(d.reason.as_str())
        .bind(d.decision.as_str())
        .bind(d.person)
        .bind(job.id)
        .bind(n)
        .bind(actor.as_uuid())
        .bind(now)
        .execute(&mut *conn)
        .await?;
    }
    let (c, m, s) = (
        i32::from(d.outcome == "created"),
        i32::from(d.outcome == "merged"),
        i32::from(d.outcome == "skipped"),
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
    Ok(())
}

/// A waiting row as "Close safe conflicts" reads it.
struct Waiting {
    n: i32,
    reason: ReviewReason,
    row: MappedRow,
    /// The people of its matches this caller sees, oldest first.
    people: Vec<Uuid>,
}

/// How many waiting rows are looked at again per read.
const SAFE_CHUNK: usize = 1000;

/// The waiting rows that [`safe_to_close`] lets close without a person looking. `lock`: take
/// them for update (to close them); the count reads without locking, so it works in a
/// read-only transaction.
async fn safe_rows(
    conn: &mut PgConnection,
    job: &ImportJob,
    lock: bool,
) -> Result<Vec<Waiting>, sqlx::Error> {
    let rows: Vec<(i32, serde_json::Value, Option<String>, Vec<Uuid>)> = sqlx::query_as(&format!(
        "select n, data, reason, matches from app.sales_import_rows \
         where job_id = $1 and outcome = 'review' and reason = $2 \
           and cardinality(matches) = 1 order by n{}",
        if lock { " for update" } else { "" }
    ))
    .bind(job.id)
    .bind(ReviewReason::StatusWouldChange.as_str())
    .fetch_all(&mut *conn)
    .await?;
    if rows.is_empty() {
        return Ok(Vec::new());
    }
    let mapping = job.mapping();
    let names = people::status_names(conn).await?;
    let mapped: Vec<MappedRow> = rows
        .iter()
        .map(|(_, data, ..)| {
            Staged::from_json(data)
                .map(|s| map_staged(&s, &mapping, &names))
                .unwrap_or_default()
        })
        .collect();
    // Looked at again as things are now: a row that has waited (or was raised before a doubt
    // existed) may be a moved person, a client's contact or fit two leads today.
    let mut out = Vec::new();
    let mut index = LookupIndex::new();
    for (i, ((n, _, reason, matches), row)) in rows.into_iter().zip(&mapped).enumerate() {
        if i % SAFE_CHUNK == 0 {
            let chunk = &mapped[i..mapped.len().min(i + SAFE_CHUNK)];
            index = load_index(conn, job.studio(), chunk).await?;
        }
        let Some(reason) = reason.as_deref().and_then(ReviewReason::parse) else {
            continue;
        };
        let people = index.review_matches(row);
        let still_safe = people == matches
            && match plan(row, &index) {
                Plan::Review(r) => r == ReviewReason::StatusWouldChange,
                Plan::Merge { person, .. } => people == [person],
                _ => false,
            };
        if still_safe && safe_to_close(reason, people.len(), row) {
            out.push(Waiting {
                n,
                reason,
                row: row.clone(),
                people,
            });
        }
    }
    Ok(out)
}

/// How many waiting rows "Close safe conflicts" would close now.
pub async fn safe_count(conn: &mut PgConnection, job: &ImportJob) -> Result<i64, sqlx::Error> {
    Ok(safe_rows(conn, job, false).await?.len() as i64)
}

/// "Close safe conflicts": every waiting row whose only doubt is another status for one lead is
/// merged into that lead, which keeps its own status (only empty fields are filled). Returns how
/// many rows were closed.
pub async fn close_safe(
    conn: &mut PgConnection,
    job: &ImportJob,
    actor: UserId,
    now: DateTime<Utc>,
) -> Result<i64, sqlx::Error> {
    lock_imports(&mut *conn, job.studio()).await?;
    let rows = safe_rows(conn, job, true).await?;
    if rows.is_empty() {
        return Ok(0);
    }
    let mut ctx = Ctx::load(conn, job, now).await?;
    ctx.actor = Some(actor);
    let mut index = LookupIndex::new();
    let mut companies = CompanyCache::new();
    for w in &rows {
        let target = w.people[0];
        merge_into(conn, &ctx, &mut index, &mut companies, target, &w.row).await?;
        record(
            conn,
            job,
            w.n,
            &Recorded {
                outcome: "merged",
                person: Some(target),
                created: false,
                decision: Decision::Merge,
                reason: w.reason,
                row: &w.row,
            },
            actor,
            now,
        )
        .await?;
    }
    crate::sales::live::hint_all(
        conn,
        job.studio(),
        domain::sales::live::SalesTopic::Board,
        None,
    )
    .await?;
    Ok(rows.len() as i64)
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
    // FU (and the old UNKNOWN) only says the lead is fresh: it never replaces a status.
    let Some(code) = row
        .status
        .clone()
        .filter(|c| !matches!(c.as_str(), "FU" | "UNKNOWN"))
    else {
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
        Ok(change) => mark_imported(conn, change.timeline_id).await,
        Err(people::SetStatusError::Db(e)) => Err(e),
        Err(_) => Ok(()),
    }
}

/// Mark a Status history entry the import review wrote (a status taken from the file, a repeat
/// marked RE) as no call (My numbers, `app.sales_rep_calls`) and as the file's (`import`): team
/// numbers, My numbers' results and the board count no meeting or outcome for the person who
/// merged the file (round 7, 3.3; sdr #8).
async fn mark_imported(conn: &mut PgConnection, entry: Uuid) -> Result<(), sqlx::Error> {
    sqlx::query(
        "update app.sales_timeline \
         set data = data || '{\"no_call\": true, \"import\": true}'::jsonb where id = $1",
    )
    .bind(entry)
    .execute(conn)
    .await?;
    Ok(())
}
