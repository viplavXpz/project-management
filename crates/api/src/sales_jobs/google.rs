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
//!
//! Audit of 23 Dec:
//! - A6: drafts (Gmail lists every saved draft as an added message, from the rep to the lead),
//!   and mail in the trash or spam, are skipped: never "Email sent", never a reply.
//! - A15: progress is saved as the check goes (every [`SAVE_EVERY`] messages), and one rep's
//!   check reads at most [`MAX_MESSAGES_PER_CHECK`] messages from Gmail; the next check reads on
//!   from where this one stopped; a run starts no rep after [`RUN_BUDGET`], and each run starts
//!   with another rep. The job never queues behind itself and runs in a lane of its own
//!   (`sales_jobs::MAIL_KINDS`).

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
/// Messages one rep's check reads from Gmail at most; the next check reads on from there.
pub const MAX_MESSAGES_PER_CHECK: usize = 200;
/// The history marker is saved after this many handled messages, not only at the end.
pub const SAVE_EVERY: usize = 20;
/// No rep's check starts after the periodic run has used this long (the job may run 5 minutes);
/// the reps left wait for the next run, which starts with a different rep.
pub const RUN_BUDGET: std::time::Duration = std::time::Duration::from_secs(3 * 60);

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
        let mut tried = 0;
        let started = std::time::Instant::now();
        // Each run starts with another rep, so a slow mailbox never always delays the same ones.
        let first = usize::try_from(ctx.now.timestamp().div_euclid(EVERY_MINUTES * 60))
            .unwrap_or(0)
            % reps.len().max(1);
        for rep in reps[first..].iter().chain(&reps[..first]) {
            if started.elapsed() > RUN_BUDGET {
                tracing::warn!(
                    left = reps.len() - tried,
                    "mailbox check: out of time; the rest wait for the next run"
                );
                break;
            }
            tried += 1;
            if let Err(e) = check_rep(&state, ctx.studio, *rep).await {
                failed += 1;
                tracing::warn!(rep = %rep, "mailbox check failed: {e}");
            }
        }
        if failed > 0 && failed == tried {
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
    // `marks` (history reads only) say where to read on from after each message.
    let listed = match &conn_row.history_id {
        Some(h) => match mailbox.changes_since(&token, h).await {
            Ok(ch) => Ok((ch.message_ids, ch.resume_marks, Some(ch.history_id))),
            Err(MailError::HistoryExpired) => {
                checked.fell_back = true;
                fallback(state, &token, &recent)
                    .await
                    .map(|(ids, m)| (ids, Vec::new(), m))
            }
            Err(e) => Err(e),
        },
        None => {
            checked.fell_back = true;
            fallback(state, &token, &recent)
                .await
                .map(|(ids, m)| (ids, Vec::new(), m))
        }
    };
    let (ids, marks, next_marker) = match listed {
        Ok(x) => x,
        Err(MailError::Unauthorized) => {
            mark_needs_reconnect(state, ctx, rep, "revoked").await?;
            return Ok(Checked::default());
        }
        Err(e) => return Err(CheckError::Mail(e)),
    };

    let mut fetched = 0;
    let mut stopped_early = false;
    // Where the next check reads on from, once everything up to here is handled.
    let mut done_mark: Option<&String> = None;
    for (i, id) in ids.iter().enumerate() {
        let have = with_system(&state.db, studio, async |c| {
            threads::have_message(c, rep, id).await
        })
        .await?;
        if !have {
            if fetched == MAX_MESSAGES_PER_CHECK {
                stopped_early = true;
                break;
            }
            fetched += 1;
            match read_one(state, studio, rep, &token, id, conn_row.connected_at).await {
                Ok(Read::Kept(n)) => checked.kept += n,
                Ok(Read::Bounce) => checked.bounces += 1,
                Ok(Read::Skipped) => {}
                Err(ReadError::Revoked) => {
                    if let Some(mark) = done_mark {
                        save_marker(state, studio, rep, Some(mark.as_str())).await?;
                    }
                    mark_needs_reconnect(state, ctx, rep, "revoked").await?;
                    return Ok(checked);
                }
                Err(ReadError::Check(e)) => {
                    // What was handled so far stays handled.
                    if let Some(mark) = done_mark {
                        save_marker(state, studio, rep, Some(mark.as_str())).await?;
                    }
                    return Err(e);
                }
            }
        }
        done_mark = marks.get(i);
        if let Some(mark) = done_mark
            && (i + 1) % SAVE_EVERY == 0
        {
            save_marker(state, studio, rep, Some(mark.as_str())).await?;
        }
    }
    // A check that stopped early keeps the marker of what it handled (a fallback search, none:
    // the next check searches again, and skips what is already kept).
    let marker = if stopped_early {
        done_mark.cloned()
    } else {
        next_marker
    };
    save_marker(state, studio, rep, marker.as_deref()).await?;
    Ok(checked)
}

/// Save the history marker (`None` keeps the one saved) and the time of the check.
async fn save_marker(
    state: &AppState,
    studio: StudioId,
    rep: UserId,
    marker: Option<&str>,
) -> Result<(), sqlx::Error> {
    let now = state.clock.now();
    with_system(&state.db, studio, async |c| {
        connections::set_checked(c, rep, marker, now).await
    })
    .await
}

/// What reading one message did.
enum Read {
    /// Kept for this many of the rep's people.
    Kept(usize),
    Bounce,
    /// Not ours, gone, a draft, or in the trash or spam: nothing written.
    Skipped,
}

enum ReadError {
    /// Google no longer accepts the rep's token.
    Revoked,
    Check(CheckError),
}

impl From<sqlx::Error> for ReadError {
    fn from(e: sqlx::Error) -> Self {
        ReadError::Check(CheckError::Db(e))
    }
}

/// Should this message be read for the CRM at all? Not a draft, nor in the trash or spam (A6).
pub fn worth_reading(m: &InMail) -> bool {
    !m.is_unsent()
}

/// Fetch one message and keep it for the rep's people it concerns.
async fn read_one(
    state: &AppState,
    studio: StudioId,
    rep: UserId,
    token: &str,
    id: &str,
    connected_at: DateTime<Utc>,
) -> Result<Read, ReadError> {
    let m = match state.sales.google.mail.message(token, id).await {
        Ok(m) => m,
        Err(MailError::NotFound) => return Ok(Read::Skipped),
        Err(MailError::Unauthorized) => return Err(ReadError::Revoked),
        Err(e) => return Err(ReadError::Check(CheckError::Mail(e))),
    };
    if !worth_reading(&m) {
        // A draft is not mail sent; spam and the trash are nobody's reply.
        return Ok(Read::Skipped);
    }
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
            return Ok(Read::Bounce);
        }
        return Ok(Read::Skipped);
    }
    let Some(rel) = mail::relevant(&facts, &known_set) else {
        // Not ours to keep: not written, not logged.
        return Ok(Read::Skipped);
    };
    let mut kept = 0;
    for addr in &rel.people {
        let Some(person) = known.get(addr) else {
            continue;
        };
        if keep(state, studio, rep, *person, &m, rel.direction, connected_at).await? {
            kept += 1;
        }
    }
    Ok(if kept > 0 {
        Read::Kept(kept)
    } else {
        Read::Skipped
    })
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
        // Drafts are found by a search too (A6); the trash and spam are left out by Gmail.
        let q = format!("newer_than:14d -in:draft ({})", terms.join(" OR "));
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

#[cfg(test)]
mod tests {
    use super::*;

    fn mail(id: &str, labels: &[&str]) -> InMail {
        InMail {
            id: id.into(),
            from_addr: "ravi@xperie.nz".into(),
            to: vec!["anita@brightleaf.example".into()],
            subject: "Films for Brightleaf".into(),
            labels: labels.iter().map(|l| l.to_string()).collect(),
            ..InMail::default()
        }
    }

    /// Audit of 23 Dec (A6): what Gmail lists after a rep started a reply and saved it, binned
    /// one and had one marked as spam. Only the mail sent or received for real is read.
    #[test]
    fn drafts_trash_and_spam_are_never_read() {
        let listed = [
            mail("sent", &["SENT"]),
            mail("draft", &["DRAFT"]),
            mail("autosave", &["DRAFT", "IMPORTANT"]),
            mail("binned", &["TRASH", "SENT"]),
            mail("spam", &["SPAM", "UNREAD"]),
            mail("reply", &["INBOX", "UNREAD", "CATEGORY_PERSONAL"]),
            mail("no-labels", &[]),
        ];
        let read: Vec<&str> = listed
            .iter()
            .filter(|m| worth_reading(m))
            .map(|m| m.id.as_str())
            .collect();
        assert_eq!(read, vec!["sent", "reply", "no-labels"]);
    }
}
