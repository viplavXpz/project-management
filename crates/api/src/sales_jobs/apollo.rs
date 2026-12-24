//! "Find numbers and emails" (Apollo): `imports.apollo_fetch { fetch_id }` sends a press's
//! leads to Apollo's `bulk_match` in batches of 10, each answer written in its own transaction
//! in the system context, until every lead went or 150 seconds passed (then a follow-up job).
//!
//! A batch is all leads that want a number or all that do not (Apollo reveals, and charges,
//! numbers for a whole request). Just before the call the batch is taken (`claim`): its leads
//! count as sent and are never sent again, and when it asks for numbers they wait on a fresh
//! request whose token travels in the webhook address (only its hash is kept).
//!
//! - Out of credits, a refused key, no key: the batch is given back and the press stops (the
//!   import page says why).
//! - Busy ("too many requests" after the retries) or not reachable (the connection never
//!   opened): Apollo surely did nothing, so the batch is given back and the job tries again later.
//! - No answer after sending (a timeout, a dropped connection, a 5xx from Apollo): Apollo may
//!   have done it, so nothing is sent again; the leads keep waiting for numbers that may still
//!   come. [`UNANSWERED_STOP`] such batches in a row stop the press (round 2, 5.10): Apollo is
//!   down, and every further batch would be claimed and lost the same way.
//! - Any other refusal of one batch: its leads get nothing (no number) and the press goes on.
//!
//! `imports.apollo_waits_end` (every 15 minutes) ends the waits for numbers that ran out: a lead
//! left with only office lines closes as NNF then, never while it waits (the owner, 23 Dec).

use std::time::{Duration, Instant};

use db::sales::imports::apollo_fetch::{self as fetch_db, Answer, BatchLead, FetchRow};
use db::sales::jobs::JobCtx;
use domain::ids::StudioId;
use domain::sales::imports::merge::site_domain;
use providers::apollo::{ApolloError, MatchDetail};
use uuid::Uuid;

use super::{BoxFuture, Handler, JobError, Periodic};
use crate::AppState;
use crate::routes::sales::apollo_fetch::{JOB_KIND, token_hash, webhook_url};

/// How long one run works before it hands over to a follow-up job.
const TIME_BUDGET: Duration = Duration::from_secs(150);

/// Batches in a row with no answer from Apollo that stop the press (`failed`).
pub const UNANSWERED_STOP: usize = 2;

/// Every 15 minutes: the waits for Apollo's numbers that ran out end, and a lead left with only
/// office lines closes as NNF ([`fetch_db::end_waits`]; the owner, 23 Dec).
pub const WAITS_END: &str = "imports.apollo_waits_end";

pub fn handlers() -> Vec<(&'static str, Handler)> {
    vec![
        (JOB_KIND, run as Handler),
        (WAITS_END, end_waits as Handler),
    ]
}

pub fn periodic() -> Vec<Periodic> {
    vec![Periodic {
        kind: WAITS_END,
        every: chrono::Duration::minutes(15),
    }]
}

fn end_waits(state: AppState, ctx: JobCtx) -> BoxFuture<Result<(), JobError>> {
    Box::pin(async move {
        db::sales::with_system(&state.db, ctx.studio, async |c| {
            fetch_db::end_waits(c, ctx.studio, ctx.now).await
        })
        .await
        .map(|_| ())
        .map_err(|e| JobError::Retry(e.to_string()))
    })
}

/// Where a run stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// Every lead went to Apollo; the press is done.
    Finished,
    /// Out of time or batches; leads are left. Carries leads done so far.
    More(i32),
    /// The press is gone or not running (stopped, finished).
    Stopped,
}

/// "Anita Rao" as Apollo's first and last name.
fn split_name(name: &str) -> (Option<String>, Option<String>) {
    let mut parts = name.split_whitespace();
    let first = parts.next().map(str::to_string);
    let rest: Vec<&str> = parts.collect();
    (first, (!rest.is_empty()).then(|| rest.join(" ")))
}

/// What Apollo is told about a lead: its person id with the rest, or (only a contact id known,
/// an import before 16 Dec) its LinkedIn address alone, so Apollo can match that very person and
/// never a namesake at the same company (review I-4). The contact id is never sent: Apollo reads
/// `details[].id` as a person id.
fn detail(l: &BatchLead) -> MatchDetail {
    let person = l.apollo_person_id.trim();
    if person.is_empty() {
        return MatchDetail {
            linkedin_url: l.linkedin_url.clone(),
            ..MatchDetail::default()
        };
    }
    let (first_name, last_name) = split_name(&l.name);
    MatchDetail {
        apollo_id: person.to_string(),
        first_name,
        last_name,
        organization_name: l.company.clone(),
        domain: l.website.as_deref().and_then(site_domain),
        linkedin_url: l.linkedin_url.clone(),
    }
}

/// Run batches until the press is finished, or `max_batches` batches or `budget` passed.
pub async fn run_batches(
    state: &AppState,
    studio: StudioId,
    fetch_id: Uuid,
    max_batches: Option<usize>,
    budget: Duration,
) -> Result<Step, JobError> {
    let started = Instant::now();
    let mut batches = 0usize;
    let mut unanswered = 0usize;
    let retry = |e: sqlx::Error| JobError::Retry(e.to_string());
    loop {
        let now = state.clock.now();
        // 1. The next leads, and (when numbers are wanted) their request and token.
        let picked = db::sales::with_system(&state.db, studio, async |c| {
            let Some(fetch) = fetch_db::get(c, fetch_id).await? else {
                return Ok::<_, sqlx::Error>(None);
            };
            if fetch.state != "running" || fetch_db::stop_if_stale(c, fetch_id, now).await? {
                return Ok(None);
            }
            let leads = fetch_db::next_batch(c, fetch_id, now).await?;
            if leads.is_empty() {
                fetch_db::finish(c, fetch_id, now).await?;
                return Ok(Some((fetch, leads, None)));
            }
            // Apollo left the last batches unanswered: the press stops before taking another,
            // and the leads not yet sent are free again.
            if unanswered >= UNANSWERED_STOP {
                fetch_db::stop(c, fetch_id, "failed", now).await?;
                return Ok(None);
            }
            // A batch is uniform: all want a number, or none does.
            let token = if leads.iter().any(|l| l.want_phone) {
                Some(
                    auth::google::random_token()
                        .map_err(|_| sqlx::Error::Protocol("no randomness".into()))?,
                )
            } else {
                None
            };
            let hash = token.as_deref().map(token_hash);
            fetch_db::claim(c, studio, fetch_id, &leads, hash.as_deref(), now).await?;
            Ok(Some((fetch, leads, token)))
        })
        .await
        .map_err(retry)?;
        let Some((fetch, leads, token)) = picked else {
            return Ok(Step::Stopped);
        };
        if leads.is_empty() {
            return Ok(Step::Finished);
        }

        // 2. Ask Apollo (outside any transaction).
        let Some(client) = state.sales.apollo.client.clone() else {
            give_back(state, studio, fetch_id, &leads, Some("not_set_up")).await?;
            return Ok(Step::Stopped);
        };
        let details: Vec<MatchDetail> = leads.iter().map(detail).collect();
        let url = token
            .as_deref()
            .map(|t| webhook_url(&state.config.app_origin, t));
        let answers = match client.bulk_match(&details, url.as_deref()).await {
            Ok(found) => found,
            Err(ApolloError::OutOfCredits) => {
                give_back(state, studio, fetch_id, &leads, Some("out_of_credits")).await?;
                return Ok(Step::Stopped);
            }
            Err(ApolloError::KeyRefused | ApolloError::Forbidden(_)) => {
                give_back(state, studio, fetch_id, &leads, Some("key_refused")).await?;
                return Ok(Step::Stopped);
            }
            Err(ApolloError::NotSetUp) => {
                give_back(state, studio, fetch_id, &leads, Some("not_set_up")).await?;
                return Ok(Step::Stopped);
            }
            Err(e) if e.is_transient() => {
                give_back(state, studio, fetch_id, &leads, None).await?;
                return Err(JobError::Retry(e.to_string()));
            }
            Err(ApolloError::Unanswered(e)) => {
                // Apollo may have done it: never sent again; numbers may still come.
                tracing::warn!("apollo fetch: a batch got no answer: {e}");
                unanswered += 1;
                batches += 1;
                if max_batches.is_some_and(|m| batches >= m) || started.elapsed() >= budget {
                    let done = fetch.done + leads.len() as i32;
                    return Ok(Step::More(done));
                }
                continue;
            }
            Err(e) => {
                tracing::warn!("apollo fetch: a batch was refused: {e}");
                vec![None; leads.len()]
            }
        };
        let answers: Vec<Option<Answer>> = answers
            .into_iter()
            .map(|m| {
                m.map(|m| Answer {
                    apollo_person_id: m.id,
                    email: m.email,
                })
            })
            .collect();

        unanswered = 0;
        // 3. Write what came back.
        let now = state.clock.now();
        let done = record(
            state,
            studio,
            &fetch,
            &leads,
            &answers,
            token.is_some(),
            now,
        )
        .await
        .map_err(retry)?;
        batches += 1;
        if max_batches.is_some_and(|m| batches >= m) || started.elapsed() >= budget {
            return Ok(Step::More(done));
        }
        let pause = state.sales.apollo.page_pause;
        if !pause.is_zero() {
            tokio::time::sleep(pause).await;
        }
    }
}

async fn record(
    state: &AppState,
    studio: StudioId,
    fetch: &FetchRow,
    leads: &[BatchLead],
    answers: &[Option<Answer>],
    asked_phone: bool,
    now: chrono::DateTime<chrono::Utc>,
) -> Result<i32, sqlx::Error> {
    db::sales::with_system(&state.db, studio, async |c| {
        fetch_db::record_answer(c, fetch, leads, answers, asked_phone, now).await?;
        Ok(fetch_db::get(c, fetch.id).await?.map_or(0, |f| f.done))
    })
    .await
}

/// Give a taken batch back (Apollo surely did nothing), and stop the press when `reason`.
async fn give_back(
    state: &AppState,
    studio: StudioId,
    fetch_id: Uuid,
    leads: &[BatchLead],
    reason: Option<&str>,
) -> Result<(), JobError> {
    let now = state.clock.now();
    db::sales::with_system(&state.db, studio, async |c| {
        fetch_db::release(c, fetch_id, leads).await?;
        match reason {
            Some(r) => fetch_db::stop(c, fetch_id, r, now).await,
            None => Ok(()),
        }
    })
    .await
    .map_err(|e| JobError::Retry(e.to_string()))
}

async fn stop(
    state: &AppState,
    studio: StudioId,
    fetch_id: Uuid,
    reason: &str,
) -> Result<(), JobError> {
    let now = state.clock.now();
    db::sales::with_system(&state.db, studio, async |c| {
        fetch_db::stop(c, fetch_id, reason, now).await
    })
    .await
    .map_err(|e| JobError::Retry(e.to_string()))
}

fn run(state: AppState, ctx: JobCtx) -> BoxFuture<Result<(), JobError>> {
    Box::pin(async move {
        let fetch_id = ctx
            .payload
            .get("fetch_id")
            .and_then(|v| v.as_str())
            .and_then(|s| Uuid::parse_str(s).ok())
            .ok_or_else(|| JobError::Dead("the job names no press".into()))?;
        // A test can ask for a few batches only (as if the process were stopped after them).
        let max_batches = ctx
            .payload
            .get("max_batches")
            .and_then(|v| v.as_u64())
            .map(|n| n as usize);
        let step = match run_batches(&state, ctx.studio, fetch_id, max_batches, TIME_BUDGET).await {
            Ok(step) => step,
            // The fourth failure is the last: stop the press, so its leads are free again.
            Err(e) if ctx.attempt >= 4 => {
                stop(&state, ctx.studio, fetch_id, "failed").await?;
                return Err(match e {
                    JobError::Retry(m) | JobError::Dead(m) => JobError::Dead(m),
                });
            }
            Err(e) => return Err(e),
        };
        match step {
            Step::More(done) => {
                let now = state.clock.now();
                db::sales::with_system(&state.db, ctx.studio, async |c| {
                    db::sales::jobs::enqueue(
                        c,
                        ctx.studio,
                        JOB_KIND,
                        &serde_json::json!({ "fetch_id": fetch_id }),
                        &format!("{JOB_KIND}:{fetch_id}:{done}"),
                        now,
                    )
                    .await
                })
                .await
                .map(|_| ())
                .map_err(|e| JobError::Retry(e.to_string()))
            }
            Step::Finished | Step::Stopped => Ok(()),
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lead(person: &str, linkedin: Option<&str>) -> BatchLead {
        BatchLead {
            person_id: Uuid::nil(),
            want_email: true,
            want_phone: false,
            apollo_person_id: person.into(),
            name: "Anita Rao".into(),
            company: Some("Dev Co".into()),
            website: Some("https://dev.example".into()),
            linkedin_url: linkedin.map(str::to_string),
        }
    }

    #[test]
    fn apollo_is_told_the_person_id_or_the_linkedin_address_alone() {
        let d = detail(&lead(" p1 ", Some("https://www.linkedin.com/in/anita")));
        assert_eq!(d.apollo_id, "p1");
        assert_eq!(
            (d.first_name.as_deref(), d.organization_name.as_deref()),
            (Some("Anita"), Some("Dev Co"))
        );
        // Only a contact id was kept: no id, no name, no company (a namesake could match).
        let d = detail(&lead("", Some("https://www.linkedin.com/in/anita")));
        assert_eq!(
            d,
            MatchDetail {
                linkedin_url: Some("https://www.linkedin.com/in/anita".into()),
                ..MatchDetail::default()
            }
        );
    }

    #[test]
    fn names_split_for_apollo() {
        assert_eq!(
            split_name("Anita  Rao Kumar"),
            (Some("Anita".into()), Some("Rao Kumar".into()))
        );
        assert_eq!(split_name("Cher"), (Some("Cher".into()), None));
        assert_eq!(split_name(""), (None, None));
    }
}
