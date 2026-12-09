//! Lane E's jobs: the mailbox check (design §8.5).
//!
//! Every 3 minutes, for each connected rep: read only the mailbox changes since the last check
//! (Gmail's history marker) and keep only messages to or from a person **that rep owns**.
//! Everything else in the mailbox is skipped without being written or logged. A marker that
//! has expired (a rep away for weeks), or none yet (just connected), falls back to a bounded
//! search: messages with known addresses in the last 14 days, 50 addresses a query.
//!
//! A connection Google no longer accepts is marked `needs_reconnect` and simply skipped from
//! then on: the check stops instead of failing forever.

use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Duration, Utc};
use db::sales::google::{connections, threads};
use db::sales::jobs::JobCtx;
use db::sales::{inbox, people, timeline, with_system};
use domain::ids::{StudioId, UserId};
use domain::sales::google::mail::{self, Direction, Mail};
use domain::sales::ids::SalesPersonId;
use domain::sales::inbox::Channel;
use domain::sales::timeline::{EntryKind, NewEntry};
use providers::gmail::{InMail, MailError};
use serde_json::json;

use super::{BoxFuture, Handler, JobError, Periodic};
use crate::AppState;
use crate::sales_deps::google::{
    Ctx, GoogleAuthError, TokenKey, access_token, mark_needs_reconnect, open,
};

/// Reads connected reps' mailboxes for mail with known people. Payload `{}` (the periodic run:
/// every connected rep of the studio) or `{ "user_id": … }` (one rep, right after Connect).
pub const MAILBOX_CHECK: &str = "google.mailbox_check";
/// How often the periodic check runs.
pub const EVERY_MINUTES: i64 = 3;
/// Addresses in one fallback search.
pub const SEARCH_BATCH: usize = 50;
/// Most addresses searched in one fallback (the rep's most recently active people).
pub const SEARCH_MAX_ADDRESSES: i64 = 2000;
/// Messages read from one fallback query.
const SEARCH_MAX_RESULTS: u32 = 100;

pub fn handlers() -> Vec<(&'static str, Handler)> {
    vec![
        (MAILBOX_CHECK, mailbox_check),
        (connections::FORGET_JOB, forget),
    ]
}

/// Someone stopped using sales (their sales role was taken): revoke their grant at Google
/// (best effort) and forget the connection, so nothing keeps a standing grant to read their
/// mailbox. Payload `{ "user_id": … }`. A person given a sales role again meanwhile keeps it.
fn forget(state: AppState, ctx: JobCtx) -> BoxFuture<Result<(), JobError>> {
    Box::pin(async move {
        let Some(user) = ctx
            .payload
            .get("user_id")
            .and_then(|v| v.as_str())
            .and_then(|s| s.parse().ok())
            .map(UserId)
        else {
            return Err(JobError::Dead("no user_id".into()));
        };
        let row = with_system(&state.db, ctx.studio, async |c| {
            if connections::uses_sales(c, user).await? {
                return Ok::<_, sqlx::Error>(None);
            }
            connections::get(c, user).await
        })
        .await
        .map_err(|e| JobError::Retry(e.to_string()))?;
        let Some(row) = row else {
            return Ok(());
        };
        let deps = &state.sales.google;
        if let (Some(TokenKey(key)), Some(oauth)) = (deps.key, deps.oauth_client(&state.config))
            && let Ok(plain) = open(&key, &row.refresh_token_enc)
            && let Ok(token) = String::from_utf8(plain)
            && let Err(e) = oauth.revoke(&token).await
        {
            tracing::warn!(reason = %e, "forget google: revoke failed");
        }
        with_system(&state.db, ctx.studio, async |c| {
            connections::delete(c, user).await
        })
        .await
        .map_err(|e| JobError::Retry(e.to_string()))?;
        Ok(())
    })
}

pub fn periodic() -> Vec<Periodic> {
    vec![Periodic {
        kind: MAILBOX_CHECK,
        every: Duration::minutes(EVERY_MINUTES),
    }]
}

fn mailbox_check(state: AppState, ctx: JobCtx) -> BoxFuture<Result<(), JobError>> {
    Box::pin(async move {
        let reps: Vec<UserId> = match ctx
            .payload
            .get("user_id")
            .and_then(|v| v.as_str())
            .and_then(|s| s.parse().ok())
        {
            Some(u) => vec![UserId(u)],
            None => with_system(&state.db, ctx.studio, async |c| {
                connections::connected_users(c).await
            })
            .await
            .map_err(|e| JobError::Retry(e.to_string()))?,
        };
        let mut failed = 0;
        for rep in &reps {
            if let Err(e) = check_rep(&state, ctx.studio, *rep).await {
                failed += 1;
                tracing::warn!(rep = %rep, "mailbox check failed: {e}");
            }
        }
        if failed > 0 && failed == reps.len() {
            return Err(JobError::Retry(format!("{failed} mailbox checks failed")));
        }
        Ok(())
    })
}

#[derive(Debug, thiserror::Error)]
pub enum CheckError {
    #[error("database: {0}")]
    Db(#[from] sqlx::Error),
    #[error("gmail: {0}")]
    Mail(MailError),
    #[error("google: {0}")]
    Auth(String),
}

/// What one check did (tests read it).
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Checked {
    pub kept: usize,
    pub bounces: usize,
    pub fell_back: bool,
}

/// Check one rep's mailbox now. A rep who is not connected (or must reconnect) is skipped.
pub async fn check_rep(
    state: &AppState,
    studio: StudioId,
    rep: UserId,
) -> Result<Checked, CheckError> {
    let ctx = Ctx::System(studio);
    let token = match access_token(state, ctx, rep).await {
        Ok(t) => t,
        Err(
            GoogleAuthError::NotConnected
            | GoogleAuthError::NeedsReconnect
            | GoogleAuthError::NotSetUp,
        ) => return Ok(Checked::default()),
        Err(GoogleAuthError::Db(e)) => return Err(e.into()),
        Err(GoogleAuthError::Unavailable(e)) => return Err(CheckError::Auth(e)),
    };
    let mailbox = &state.sales.google.mail;
    let Some(conn_row) =
        with_system(&state.db, studio, async |c| connections::get(c, rep).await).await?
    else {
        return Ok(Checked::default());
    };
    // The fallback search is bounded to the rep's most recently active people (Ruling E9).
    let recent = with_system(&state.db, studio, async |c| {
        threads::known_addresses(c, rep, SEARCH_MAX_ADDRESSES).await
    })
    .await?;

    let mut checked = Checked::default();
    // The marker to keep afterwards; read before a search so nothing in between is missed.
    let listed = match &conn_row.history_id {
        Some(h) => match mailbox.changes_since(&token, h).await {
            Ok(ch) => Ok((ch.message_ids, Some(ch.history_id))),
            Err(MailError::HistoryExpired) => {
                checked.fell_back = true;
                fallback(state, &token, &recent).await
            }
            Err(e) => Err(e),
        },
        None => {
            checked.fell_back = true;
            fallback(state, &token, &recent).await
        }
    };
    let (ids, next_marker) = match listed {
        Ok(x) => x,
        Err(MailError::Unauthorized) => {
            mark_needs_reconnect(state, ctx, rep, "revoked").await?;
            return Ok(Checked::default());
        }
        Err(e) => return Err(CheckError::Mail(e)),
    };

    for id in ids {
        let have = with_system(&state.db, studio, async |c| {
            threads::have_message(c, rep, &id).await
        })
        .await?;
        if have {
            continue;
        }
        let m = match mailbox.message(&token, &id).await {
            Ok(m) => m,
            Err(MailError::NotFound) => continue,
            Err(MailError::Unauthorized) => {
                mark_needs_reconnect(state, ctx, rep, "revoked").await?;
                return Ok(checked);
            }
            Err(e) => return Err(CheckError::Mail(e)),
        };
        let facts = facts_of(&m);
        // Whose this message is, from the database: any of the rep's people, not only the
        // most recently active ones the fallback search is bounded to (review finding C5).
        let bounce = mail::is_bounce(&facts);
        let mut addrs: Vec<String> = std::iter::once(&facts.from)
            .chain(&facts.to)
            .chain(&facts.cc)
            .chain(bounce.iter())
            .map(|a| mail::normalise(a))
            .filter(|a| !a.is_empty())
            .collect();
        addrs.sort();
        addrs.dedup();
        let known = with_system(&state.db, studio, async |c| {
            threads::people_by_addresses(c, studio, rep, &addrs).await
        })
        .await?;
        let known_set: HashSet<String> = known.keys().cloned().collect();
        if let Some(addr) = bounce {
            if let Some(person) = known.get(&addr) {
                bounced(state, studio, *person, &m).await?;
                checked.bounces += 1;
            }
            continue;
        }
        let Some(rel) = mail::relevant(&facts, &known_set) else {
            // Not ours to keep: not written, not logged.
            continue;
        };
        for addr in &rel.people {
            let Some(person) = known.get(addr) else {
                continue;
            };
            let new = keep(
                state,
                studio,
                rep,
                *person,
                &m,
                rel.direction,
                conn_row.connected_at,
            )
            .await?;
            if new {
                checked.kept += 1;
            }
        }
    }
    let now = state.clock.now();
    with_system(&state.db, studio, async |c| {
        connections::set_checked(c, rep, next_marker.as_deref(), now).await
    })
    .await?;
    Ok(checked)
}

/// The bounded search: the current marker first, then messages of the last 14 days with the
/// known addresses, [`SEARCH_BATCH`] at a time.
async fn fallback(
    state: &AppState,
    token: &str,
    known: &HashMap<String, SalesPersonId>,
) -> Result<(Vec<String>, Option<String>), MailError> {
    let mailbox = &state.sales.google.mail;
    let marker = mailbox.profile(token).await?.history_id;
    let mut addrs: Vec<&String> = known.keys().collect();
    addrs.sort();
    let mut ids: Vec<String> = Vec::new();
    for batch in addrs.chunks(SEARCH_BATCH) {
        let terms: Vec<String> = batch
            .iter()
            .map(|a| format!("from:{a} OR to:{a}"))
            .collect();
        let q = format!("newer_than:14d ({})", terms.join(" OR "));
        for r in mailbox.search(token, &q, SEARCH_MAX_RESULTS).await? {
            if !ids.contains(&r.id) {
                ids.push(r.id);
            }
        }
    }
    // Oldest first, so threads read in order.
    ids.reverse();
    Ok((ids, Some(marker)))
}

fn facts_of(m: &InMail) -> Mail {
    Mail {
        from: m.from_addr.clone(),
        to: m.to.clone(),
        cc: m.cc.clone(),
        subject: m.subject.clone(),
        body_text: m.body_text.clone(),
        failed_recipients: m.failed_recipients.clone(),
        is_report: m.is_report,
    }
}

fn subject_or_default(s: &str) -> String {
    let s = s.trim();
    if s.is_empty() {
        "(no subject)".into()
    } else {
        s.chars().take(200).collect()
    }
}

/// Keep one message for one person. True when it was new.
async fn keep(
    state: &AppState,
    studio: StudioId,
    rep: UserId,
    person: SalesPersonId,
    m: &InMail,
    direction: Direction,
    connected_at: DateTime<Utc>,
) -> Result<bool, sqlx::Error> {
    let mut to = m.to.clone();
    to.extend(m.cc.iter().cloned());
    with_system(&state.db, studio, async |c| {
        let thread =
            threads::upsert_thread(c, studio, person, rep, &m.thread_id, &m.subject, m.at).await?;
        let Some(msg) = threads::insert_message(
            c,
            studio,
            thread,
            &threads::NewMessage {
                direction: direction.as_str(),
                gmail_message_id: &m.id,
                rfc_message_id: m.rfc_message_id.as_deref(),
                from_addr: &m.from_addr,
                to_addrs: &to,
                at: m.at,
                snippet: &m.snippet,
                body_text: &m.body_text,
                has_attachments: m.has_attachments,
            },
        )
        .await?
        else {
            return Ok(false);
        };
        let subject = subject_or_default(&m.subject);
        let summary = match direction {
            Direction::In => format!("Email reply: {subject}"),
            Direction::Out => format!("Email sent: {subject}"),
        };
        timeline::add(
            c,
            studio,
            &NewEntry {
                person,
                at: m.at,
                actor: None,
                kind: EntryKind::Email,
                summary,
                data: json!({
                    "thread_id": thread,
                    "direction": direction.as_str(),
                    "from_mailbox": true,
                }),
                ref_id: Some(msg),
            },
        )
        .await?;
        match direction {
            // A reply waits in the rep's Inbox (only replies after Connect: older ones were
            // the old tool's business).
            Direction::In if m.at > connected_at => {
                let preview: String = if m.snippet.is_empty() {
                    m.body_text.chars().take(200).collect()
                } else {
                    m.snippet.clone()
                };
                inbox::raise(c, person, Channel::Email, m.at, &preview).await?;
            }
            Direction::In => {}
            // Answered from Gmail itself: the email wait is over.
            Direction::Out => {
                inbox::clear(c, person, Channel::Email, m.at).await?;
            }
        }
        let owner = people::person(c, person).await?.and_then(|p| p.owner());
        people::hint_person(c, studio, owner, person).await?;
        Ok(true)
    })
    .await
}

/// The person's address bounced: no more email to them, and the timeline says so.
async fn bounced(
    state: &AppState,
    studio: StudioId,
    person: SalesPersonId,
    m: &InMail,
) -> Result<(), sqlx::Error> {
    let now = state.clock.now();
    with_system(&state.db, studio, async |c| {
        if threads::set_bounced(c, person, now).await? {
            timeline::add(
                c,
                studio,
                &NewEntry {
                    person,
                    at: m.at,
                    actor: None,
                    kind: EntryKind::Email,
                    summary: "Email bounced".into(),
                    data: json!({ "bounced": true }),
                    ref_id: None,
                },
            )
            .await?;
            let owner = people::person(c, person).await?.and_then(|p| p.owner());
            people::hint_person(c, studio, owner, person).await?;
        }
        Ok(())
    })
    .await
}
