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
//! - A6: drafts (Gmail lists every saved draft as an added message, from the rep to the lead)
//!   are skipped: never "Email sent", never a reply. Round 2 (5.1): only the rep's own mail in
//!   the trash or spam is skipped; a lead's reply there is kept, its preview saying where it is
//!   (it was lost for good, as "Not spam" is a label change). A draft sent from Gmail web, or
//!   mail out of spam or the trash, is read again then (the history's label changes).
//! - Round 2 (5.3): a message Gmail or the database refuses for good (unreadable, too large,
//!   data Postgres cannot store) is skipped and logged, never retried for ever; a connected rep
//!   with no successful check for [`LATE_AFTER_MINUTES`] raises an Admin alert.
//! - A15: progress is saved as the check goes (every [`SAVE_EVERY`] messages), and one rep's
//!   check reads at most [`MAX_MESSAGES_PER_CHECK`] messages from Gmail; the next check reads on
//!   from where this one stopped; a run starts no rep after [`RUN_BUDGET`], and each run starts
//!   with another rep. The job never queues behind itself and runs in a lane of its own
//!   (`sales_jobs::MAIL_KINDS`).
//! - Round 3 (5.1): only the message's own trouble refuses it for good (too large, not a
//!   message, a `400` for its id). A rate limit (Gmail answers some with `403`) is tried again
//!   after a short wait, then by the next check; any other refusal stops the check there, so the
//!   history marker stays and the hour's alert speaks. A lead's reply refused for good still
//!   leaves a trace: its sender and subject, "Could not be read: open Gmail", in the Inbox; and
//!   an Admin is told.
//! - Round 3 (5.5): a bounce found in spam is not acted on (it may be forged to block a lead's
//!   email); a lead's reply found there says so on its history entry (`in_spam`).
//! - Round 4 (6.1): the check refreshes a token with less than six minutes left (the job's
//!   lease), and a `401` part way through refreshes once and asks again. Only Google refusing
//!   the refresh itself marks the connection `needs_reconnect`; a connection that moved there in
//!   the last hour raises an Admin alert.
//! - Round 4 (6.2): a message the check stopped at [`STUCK_AFTER_CHECKS`] checks in a row (a
//!   repeated 5xx, or a `403` that is not a rate limit) is skipped as unreadable: its trace for a
//!   lead's reply, the Admin alert, and the check reads on.
//! - Round 4 (6.3): a "delayed delivery" notice is not a bounce, and a bounce is acted on only
//!   when it refers to mail the portal has with that lead (the same Gmail thread, or a
//!   Message-ID it quotes): a `postmaster@` mail from anywhere naming the lead is not enough.
//! - Round 4 (6.6): an automatic reply (out of office) is kept in the thread but raises no
//!   "Replied" and does not put the lead first on Today.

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
    CHECK_REFRESH_MARGIN_SECS, Ctx, GoogleAuthError, TokenKey, access_token_with_margin, open,
    refreshed_token,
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
/// A connected rep's mailbox not checked successfully for this long raises an Admin alert.
pub const LATE_AFTER_MINUTES: i64 = 60;
/// A message Gmail would not give for a moment ("too many requests") is asked again this many
/// times in the same check, after [`RATE_LIMIT_WAIT`], then twice that; then the next check.
pub const RATE_LIMIT_RETRIES: u32 = 2;
pub const RATE_LIMIT_WAIT: std::time::Duration = std::time::Duration::from_millis(500);
/// What a lead's reply Gmail would not give us says, in the Inbox and the thread.
pub const UNREADABLE_PREVIEW: &str = "Could not be read: open Gmail";
/// A message the check stopped at this many checks in a row (15 minutes) is skipped as
/// unreadable, so one message Gmail keeps refusing never stops a rep's mail for good (6.2).
pub const STUCK_AFTER_CHECKS: i32 = 5;
/// A connection that moved to "needs reconnect" this recently raises an Admin alert (6.1).
pub const RECONNECT_ALERT_MINUTES: i64 = 60;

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
        // The periodic run says when a rep's check has not worked for an hour (one failing
        // rep never fails the job while the others work).
        if ctx.payload.get("user_id").is_none()
            && let Err(e) = alert_late_checks(&state, ctx.studio, ctx.now).await
        {
            tracing::warn!("mailbox check: late checks not looked at: {e}");
        }
        if failed > 0 && failed == tried {
            return Err(JobError::Retry(format!("{failed} mailbox checks failed")));
        }
        Ok(())
    })
}

/// The Admin alert for a connected rep whose mailbox has had no successful check for
/// [`LATE_AFTER_MINUTES`] (or none since Connect): their leads' replies are not reaching the
/// portal. One per rep every 6 hours (the alert's own dedupe); no name or address in it.
pub fn late_check_alert(rep: UserId, app_origin: &str) -> notify::alerts::AdminAlert {
    notify::alerts::AdminAlert {
        kind: notify::alerts::AlertKind::QueueStuck,
        dedupe_key: format!("mail_check_late:{rep}"),
        title: "A rep's mail is not being read".into(),
        detail: format!(
            "One rep's mailbox has not been checked for over an hour, so replies from their \
             leads are not showing in the portal. They can see when it was last checked in \
             Settings > Email and calendar, and connect Google again there if asked. The person: \
             {}/settings/people/{rep}",
            app_origin.trim_end_matches('/')
        ),
    }
}

/// The Admin alert for a rep's mail Gmail would not give the portal (round 3, 5.1): their
/// leads' replies among it show as "Could not be read: open Gmail". One per rep every 6 hours;
/// no name or address in it.
pub fn refused_mail_alert(
    rep: UserId,
    refused: usize,
    app_origin: &str,
) -> notify::alerts::AdminAlert {
    notify::alerts::AdminAlert {
        kind: notify::alerts::AlertKind::QueueStuck,
        dedupe_key: format!("mail_refused:{rep}"),
        title: "Some of a rep's mail could not be read".into(),
        detail: format!(
            "{refused} message(s) in one rep's mailbox could not be read by the portal and were \
             skipped. A lead's reply among them shows in the Inbox and on the lead's history as \
             \"{UNREADABLE_PREVIEW}\": the rep should read it in Gmail. The person: \
             {}/settings/people/{rep}",
            app_origin.trim_end_matches('/')
        ),
    }
}

/// The Admin alert for a rep whose Google connection Google no longer accepts (round 4, 6.1):
/// their leads' replies stop reaching the portal, and Send and Book refuse, until they connect
/// again. One per rep every 6 hours; no name or address in it.
pub fn needs_reconnect_alert(rep: UserId, app_origin: &str) -> notify::alerts::AdminAlert {
    notify::alerts::AdminAlert {
        kind: notify::alerts::AlertKind::QueueStuck,
        dedupe_key: format!("mail_needs_reconnect:{rep}"),
        title: "A rep must connect Google again".into(),
        detail: format!(
            "Google no longer accepts one rep's connection, so replies from their leads are not \
             showing in the portal and they cannot send email or book meetings. They should \
             connect Google again in Settings > Email and calendar. The person: \
             {}/settings/people/{rep}",
            app_origin.trim_end_matches('/')
        ),
    }
}

/// Raise [`late_check_alert`] for every connected rep with no successful check for
/// [`LATE_AFTER_MINUTES`], and [`needs_reconnect_alert`] for every rep whose connection moved to
/// "needs reconnect" in the last [`RECONNECT_ALERT_MINUTES`]. Returns how many were raised (a
/// repeat within 6 hours is not).
pub async fn alert_late_checks(
    state: &AppState,
    studio: StudioId,
    now: DateTime<Utc>,
) -> Result<usize, sqlx::Error> {
    let origin = state.config.app_origin.clone();
    with_system(&state.db, studio, async |c| {
        let late: Vec<uuid::Uuid> = sqlx::query_scalar(
            "select g.user_id from app.sales_google_connections g \
             where g.state = 'connected' and coalesce(g.checked_at, g.connected_at) < $1 \
               and g.user_id in (select r.user_id from app.sales_reps(app.sales_studio_id()) r) \
             order by g.user_id",
        )
        .bind(now - Duration::minutes(LATE_AFTER_MINUTES))
        .fetch_all(&mut *c)
        .await?;
        // `mark_needs_reconnect` stamps `checked_at` when it moves the connection.
        let lost: Vec<uuid::Uuid> = sqlx::query_scalar(
            "select g.user_id from app.sales_google_connections g \
             where g.state = 'needs_reconnect' and g.checked_at >= $1 and g.checked_at <= $2 \
               and g.user_id in (select r.user_id from app.sales_reps(app.sales_studio_id()) r) \
             order by g.user_id",
        )
        .bind(now - Duration::minutes(RECONNECT_ALERT_MINUTES))
        .bind(now)
        .fetch_all(&mut *c)
        .await?;
        let mut raised = 0;
        let alerts = late
            .into_iter()
            .map(|r| late_check_alert(UserId(r), &origin))
            .chain(
                lost.into_iter()
                    .map(|r| needs_reconnect_alert(UserId(r), &origin)),
            );
        for a in alerts {
            if notify::alerts::raise_in(c, Some(studio), &a, now).await? {
                raised += 1;
            }
        }
        Ok(raised)
    })
    .await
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
    /// Messages refused for good (unreadable, too large, data the database cannot store):
    /// skipped and logged, so the check reads on.
    pub refused: usize,
}

/// Check one rep's mailbox now. A rep who is not connected (or must reconnect) is skipped.
pub async fn check_rep(
    state: &AppState,
    studio: StudioId,
    rep: UserId,
) -> Result<Checked, CheckError> {
    let ctx = Ctx::System(studio);
    // A token that would run out during the check is refreshed first (round 4, 6.1).
    let mut token = match access_token_with_margin(state, ctx, rep, CHECK_REFRESH_MARGIN_SECS).await
    {
        Ok(t) => t,
        Err(
            GoogleAuthError::NotConnected
            | GoogleAuthError::NeedsReconnect
            | GoogleAuthError::NotSetUp,
        ) => return Ok(Checked::default()),
        Err(GoogleAuthError::Db(e)) => return Err(e.into()),
        Err(GoogleAuthError::Unavailable(e)) => return Err(CheckError::Auth(e)),
    };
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
    // Gmail refusing the token part way: refreshed once, and the call asked again (6.1).
    let mut refreshed = false;
    let listed = loop {
        match list(state, conn_row.history_id.as_deref(), &token, &recent).await {
            Err(MailError::Unauthorized) if !refreshed => {
                refreshed = true;
                match renew(state, ctx, rep).await? {
                    Some(t) => token = t,
                    None => return Ok(Checked::default()),
                }
            }
            other => break other,
        }
    };
    let (ids, marks, next_marker) = match listed {
        Ok(l) => {
            checked.fell_back = l.fell_back;
            (l.ids, l.marks, l.next_marker)
        }
        Err(MailError::Unauthorized) => return Err(fresh_token_refused()),
        Err(e) => return Err(CheckError::Mail(e)),
    };

    let mut fetched = 0;
    let mut stopped_early = false;
    // The check was stuck at a message last time (6.2): forgotten once it reads on.
    let mut stuck = conn_row.stuck_message_id.is_some();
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
            let mut read = read_one(state, studio, rep, &token, id, conn_row.connected_at).await;
            if matches!(read, Err(ReadError::Revoked)) && !refreshed {
                refreshed = true;
                let renewed = renew(state, ctx, rep).await;
                match renewed {
                    Ok(Some(t)) => {
                        token = t;
                        read =
                            read_one(state, studio, rep, &token, id, conn_row.connected_at).await;
                    }
                    // Google refused the refresh itself: marked "needs reconnect" by then.
                    other => {
                        save_done(state, studio, rep, done_mark).await?;
                        return other.map(|_| checked);
                    }
                }
            }
            match read {
                Ok(r) => {
                    match r {
                        Read::Kept(n) => checked.kept += n,
                        Read::Bounce => checked.bounces += 1,
                        Read::Skipped => {}
                    }
                    if stuck {
                        unstick(state, studio, rep).await?;
                        stuck = false;
                    }
                }
                Err(ReadError::Refused(why)) => {
                    // Never retried for ever: one bad message stopped the rep's check for good.
                    // A lead's reply among them was kept as a trace (`read_one`).
                    tracing::warn!(
                        rep = %rep,
                        gmail_message = %id,
                        reason = why,
                        "mailbox check: a message was refused for good and skipped"
                    );
                    checked.refused += 1;
                    if stuck {
                        unstick(state, studio, rep).await?;
                        stuck = false;
                    }
                }
                Err(ReadError::Revoked) => {
                    // Refused even with a token just refreshed: the next check tries again, and
                    // the hour's alert speaks if it never works.
                    save_done(state, studio, rep, done_mark).await?;
                    return Err(fresh_token_refused());
                }
                Err(ReadError::Check(CheckError::Mail(e))) if !e.surely_not_done() => {
                    // Gmail refuses this message, not for a moment (a rate limit): counted, and
                    // skipped as unreadable once it has stopped enough checks in a row (6.2).
                    let n = with_system(&state.db, studio, async |c| {
                        connections::note_stuck(c, rep, id).await
                    })
                    .await?;
                    if n < STUCK_AFTER_CHECKS {
                        save_done(state, studio, rep, done_mark).await?;
                        return Err(CheckError::Mail(e));
                    }
                    match keep_unreadable(state, studio, rep, &token, id, conn_row.connected_at)
                        .await
                    {
                        Ok(()) | Err(ReadError::Refused(_)) => {}
                        Err(ReadError::Revoked) => {
                            save_done(state, studio, rep, done_mark).await?;
                            return Err(fresh_token_refused());
                        }
                        Err(ReadError::Check(e)) => {
                            save_done(state, studio, rep, done_mark).await?;
                            return Err(e);
                        }
                    }
                    tracing::warn!(
                        rep = %rep,
                        gmail_message = %id,
                        checks = n,
                        "mailbox check: a message Gmail keeps refusing was skipped"
                    );
                    checked.refused += 1;
                    unstick(state, studio, rep).await?;
                    stuck = false;
                }
                Err(ReadError::Check(e)) => {
                    // What was handled so far stays handled.
                    save_done(state, studio, rep, done_mark).await?;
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
    if checked.refused > 0 {
        alert_refused(state, studio, rep, checked.refused).await;
    }
    Ok(checked)
}

/// What the check reads: message ids in order, where to read on from after each (history reads
/// only), the marker to keep afterwards, and whether it was the bounded search.
struct Listed {
    ids: Vec<String>,
    marks: Vec<String>,
    next_marker: Option<String>,
    fell_back: bool,
}

/// The changes since the marker, or the bounded search (no marker, or an expired one). The
/// marker to keep is read before a search, so nothing in between is missed.
async fn list(
    state: &AppState,
    history_id: Option<&str>,
    token: &str,
    recent: &HashMap<String, SalesPersonId>,
) -> Result<Listed, MailError> {
    if let Some(h) = history_id {
        match state.sales.google.mail.changes_since(token, h).await {
            Ok(ch) => {
                return Ok(Listed {
                    ids: ch.message_ids,
                    marks: ch.resume_marks,
                    next_marker: Some(ch.history_id),
                    fell_back: false,
                });
            }
            Err(MailError::HistoryExpired) => {}
            Err(e) => return Err(e),
        }
    }
    let (ids, next_marker) = fallback(state, token, recent).await?;
    Ok(Listed {
        ids,
        marks: Vec::new(),
        next_marker,
        fell_back: true,
    })
}

/// A newly refreshed token after Gmail refused the stored one (6.1). `None`: the rep is not
/// connected any more, or Google refused the refresh (`invalid_grant`, which marked the
/// connection "needs reconnect").
async fn renew(state: &AppState, ctx: Ctx, rep: UserId) -> Result<Option<String>, CheckError> {
    match refreshed_token(state, ctx, rep).await {
        Ok(t) => Ok(Some(t)),
        Err(
            GoogleAuthError::NotConnected
            | GoogleAuthError::NeedsReconnect
            | GoogleAuthError::NotSetUp,
        ) => Ok(None),
        Err(GoogleAuthError::Db(e)) => Err(e.into()),
        Err(GoogleAuthError::Unavailable(e)) => Err(CheckError::Auth(e)),
    }
}

fn fresh_token_refused() -> CheckError {
    CheckError::Auth("gmail refused a newly refreshed token".into())
}

/// Keep the marker of what was handled so far, if any (a check that stops part way).
async fn save_done(
    state: &AppState,
    studio: StudioId,
    rep: UserId,
    done_mark: Option<&String>,
) -> Result<(), sqlx::Error> {
    match done_mark {
        Some(mark) => save_marker(state, studio, rep, Some(mark.as_str())).await,
        None => Ok(()),
    }
}

/// The check read on past the message it was stuck at.
async fn unstick(state: &AppState, studio: StudioId, rep: UserId) -> Result<(), sqlx::Error> {
    with_system(&state.db, studio, async |c| {
        connections::clear_stuck(c, rep).await
    })
    .await
}

/// Tell an Admin that mail was skipped (best effort: the check itself worked).
async fn alert_refused(state: &AppState, studio: StudioId, rep: UserId, refused: usize) {
    let a = refused_mail_alert(rep, refused, &state.config.app_origin);
    let now = state.clock.now();
    let raised = with_system(&state.db, studio, async |c| {
        notify::alerts::raise_in(c, Some(studio), &a, now).await
    })
    .await;
    if let Err(e) = raised {
        tracing::warn!(rep = %rep, "mailbox check: the refused-mail alert was not raised: {e}");
    }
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
    /// Not ours, gone, a draft, or the rep's own mail in the trash or spam: nothing written.
    Skipped,
}

enum ReadError {
    /// Google no longer accepts the rep's token.
    Revoked,
    /// This message can never be read or kept (the reason, for the log): skip it.
    Refused(&'static str),
    Check(CheckError),
}

/// A database error no retry fixes: the message's own data (a data exception, class 22, such
/// as text Postgres cannot store; or a check it fails).
fn refused_for_good(e: &sqlx::Error) -> bool {
    e.as_database_error()
        .and_then(|d| d.code())
        .is_some_and(|c| c.starts_with("22") || c == "23514")
}

impl From<sqlx::Error> for ReadError {
    fn from(e: sqlx::Error) -> Self {
        if refused_for_good(&e) {
            return ReadError::Refused("data the database cannot store");
        }
        ReadError::Check(CheckError::Db(e))
    }
}

/// Should this message be read for the CRM at all? Never a draft (A6); mail in the trash or
/// spam only when it is not the rep's own (`from_rep`): a lead's reply there is still a reply
/// (round 2, 5.1).
pub fn worth_reading(m: &InMail, from_rep: bool) -> bool {
    !m.is_draft() && !(from_rep && (m.is_spam() || m.is_trash()))
}

/// The Inbox preview of a lead's reply: where it is when not in the inbox.
pub fn reply_preview(m: &InMail) -> String {
    let text: String = if m.snippet.is_empty() {
        m.body_text.chars().take(200).collect()
    } else {
        m.snippet.clone()
    };
    if m.is_spam() {
        format!("(In your spam folder) {text}")
    } else if m.is_trash() {
        format!("(In your trash) {text}")
    } else {
        text
    }
}

/// Fetch one message, asking again after a short wait while Gmail says "too many requests".
async fn fetch(state: &AppState, token: &str, id: &str) -> Result<InMail, MailError> {
    let mailbox = &state.sales.google.mail;
    let mut wait = RATE_LIMIT_WAIT;
    for _ in 0..RATE_LIMIT_RETRIES {
        match mailbox.message(token, id).await {
            Err(e) if e.surely_not_done() => {
                tokio::time::sleep(wait).await;
                wait *= 2;
            }
            other => return other,
        }
    }
    mailbox.message(token, id).await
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
    let m = match fetch(state, token, id).await {
        Ok(m) => m,
        Err(MailError::NotFound) => return Ok(Read::Skipped),
        Err(MailError::Unauthorized) => return Err(ReadError::Revoked),
        // Too large, or not a message: the same every time. A lead's reply still leaves its
        // trace in the Inbox (round 3, 5.1).
        Err(e) if e.refused_for_good() => {
            keep_unreadable(state, studio, rep, token, id, connected_at).await?;
            return Err(ReadError::Refused("gmail's answer could not be read"));
        }
        // A rate limit, a missing scope, an outage: the mailbox's trouble, not this message's.
        // The check stops here and the next one reads it again.
        Err(e) => return Err(ReadError::Check(CheckError::Mail(e))),
    };
    if m.is_draft() {
        // A draft is not mail sent.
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
    if let Some(addr) = &bounce {
        // A "bounce" in spam may be forged to stop the rep emailing a lead (round 3, 5.5): it
        // is not acted on.
        if m.is_spam() {
            return Ok(Read::Skipped);
        }
        // Only a bounce of mail the portal has with that lead counts (round 4, 6.3); anything
        // else is ordinary mail, kept or not by who it is from and to.
        if let Some(person) = known.get(addr)
            && bounces_our_mail(state, studio, rep, *person, &m).await?
        {
            bounced(state, studio, *person, &m).await?;
            return Ok(Read::Bounce);
        }
    }
    let Some(rel) = mail::relevant(&facts, &known_set) else {
        // Not ours to keep: not written, not logged.
        return Ok(Read::Skipped);
    };
    if !worth_reading(&m, rel.direction == Direction::Out) {
        // The rep's own mail in the trash or spam was never sent to the lead.
        return Ok(Read::Skipped);
    }
    let mut kept = 0;
    for addr in &rel.people {
        let Some(person) = known.get(addr) else {
            continue;
        };
        if keep(
            state,
            studio,
            rep,
            *person,
            &m,
            rel.direction,
            connected_at,
            false,
        )
        .await?
        {
            kept += 1;
        }
    }
    Ok(if kept > 0 {
        Read::Kept(kept)
    } else {
        Read::Skipped
    })
}

/// Whether a bounce refers to mail the rep has with `person` (round 4, 6.3): it is in the same
/// Gmail thread as a message to them (Gmail threads its own bounces with the original), or it
/// quotes such a message's Message-ID (`In-Reply-To`, `References`, the report's copy).
async fn bounces_our_mail(
    state: &AppState,
    studio: StudioId,
    rep: UserId,
    person: SalesPersonId,
    m: &InMail,
) -> Result<bool, sqlx::Error> {
    with_system(&state.db, studio, async |c| {
        sqlx::query_scalar(
            "select exists (select 1 from app.sales_email_threads t \
               join app.sales_email_messages e on e.thread_id = t.id \
               where t.person_id = $1 and t.rep_id = $2 and e.direction = 'out' \
                 and ((t.gmail_thread_id = $3 and $3 <> '') \
                      or btrim(e.rfc_message_id) = any($4)))",
        )
        .bind(person.as_uuid())
        .bind(rep.as_uuid())
        .bind(&m.thread_id)
        .bind(&m.references)
        .fetch_one(c)
        .await
    })
    .await
}

/// A message Gmail will never give whole: when its headers show a lead's reply, keep a trace of
/// it (the sender and subject, "Could not be read: open Gmail") and raise the Inbox, so the
/// reply is not lost without anyone knowing. Best effort: headers Gmail will not give either
/// leave only the log line and the Admin alert.
async fn keep_unreadable(
    state: &AppState,
    studio: StudioId,
    rep: UserId,
    token: &str,
    id: &str,
    connected_at: DateTime<Utc>,
) -> Result<(), ReadError> {
    let head = match state.sales.google.mail.message_headers(token, id).await {
        Ok(h) if !h.is_draft() => h,
        Ok(_) => return Ok(()),
        Err(MailError::Unauthorized) => return Err(ReadError::Revoked),
        Err(e) => {
            tracing::warn!(rep = %rep, gmail_message = %id, "an unreadable message's headers: {e}");
            return Ok(());
        }
    };
    let m = InMail {
        id: id.to_string(),
        snippet: UNREADABLE_PREVIEW.into(),
        body_text: UNREADABLE_PREVIEW.into(),
        has_attachments: false,
        ..head
    };
    let facts = facts_of(&m);
    let mut addrs: Vec<String> = std::iter::once(&facts.from)
        .chain(&facts.to)
        .chain(&facts.cc)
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
    // Only a lead's reply: the rep's own mail is in their Sent folder.
    let Some(rel) = mail::relevant(&facts, &known_set) else {
        return Ok(());
    };
    if rel.direction != Direction::In {
        return Ok(());
    }
    for addr in &rel.people {
        if let Some(person) = known.get(addr) {
            keep(
                state,
                studio,
                rep,
                *person,
                &m,
                Direction::In,
                connected_at,
                true,
            )
            .await?;
        }
    }
    Ok(())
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
        // Drafts are found by a search too (A6). A lead's reply in spam or the trash is still a
        // reply (round 2, 5.1): `in:anywhere` takes them in, the rep's own are skipped on read.
        let q = format!(
            "newer_than:14d in:anywhere -in:draft ({})",
            terms.join(" OR ")
        );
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
        references: m.references.clone(),
        delivery_status: m.delivery_status.clone(),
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

/// Keep one message for one person. True when it was new. `unreadable`: only its headers could
/// be read (its text is [`UNREADABLE_PREVIEW`]).
#[allow(clippy::too_many_arguments)]
async fn keep(
    state: &AppState,
    studio: StudioId,
    rep: UserId,
    person: SalesPersonId,
    m: &InMail,
    direction: Direction,
    connected_at: DateTime<Utc>,
    unreadable: bool,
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
        let mut data = json!({
            "thread_id": thread,
            "direction": direction.as_str(),
            "from_mailbox": true,
        });
        // A lead's reply found in spam says so on its history (round 3, 5.5).
        if direction == Direction::In && m.is_spam() {
            data["in_spam"] = json!(true);
        }
        if unreadable {
            data["unreadable"] = json!(true);
        }
        // An automatic reply (out of office) is kept, but is no reply to answer (6.6).
        let auto_reply = direction == Direction::In && m.auto_submitted;
        if auto_reply {
            data["auto_reply"] = json!(true);
        }
        timeline::add(
            c,
            studio,
            &NewEntry {
                person,
                at: m.at,
                actor: None,
                kind: EntryKind::Email,
                summary,
                data,
                ref_id: Some(msg),
            },
        )
        .await?;
        match direction {
            // A reply waits in the rep's Inbox (only replies after Connect: older ones were
            // the old tool's business; never an automatic one).
            Direction::In if m.at > connected_at && !auto_reply => {
                inbox::raise(c, person, Channel::Email, m.at, &reply_preview(m)).await?;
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
    /// one and had one marked as spam. Only the mail sent or received for real is read; round 2
    /// (5.1): a lead's reply in spam or the trash is still a reply.
    #[test]
    fn drafts_and_the_reps_own_trash_and_spam_are_never_read() {
        let listed = [
            mail("sent", &["SENT"]),
            mail("draft", &["DRAFT"]),
            mail("autosave", &["DRAFT", "IMPORTANT"]),
            mail("binned", &["TRASH", "SENT"]),
            mail("spam", &["SPAM", "UNREAD"]),
            mail("reply", &["INBOX", "UNREAD", "CATEGORY_PERSONAL"]),
            mail("no-labels", &[]),
        ];
        let mine: Vec<&str> = listed
            .iter()
            .filter(|m| worth_reading(m, true))
            .map(|m| m.id.as_str())
            .collect();
        assert_eq!(mine, vec!["sent", "reply", "no-labels"]);
        let theirs: Vec<&str> = listed
            .iter()
            .filter(|m| worth_reading(m, false))
            .map(|m| m.id.as_str())
            .collect();
        assert_eq!(theirs, vec!["sent", "binned", "spam", "reply", "no-labels"]);
    }

    #[test]
    fn a_reply_in_spam_says_so_in_its_preview() {
        let mut m = mail("spam", &["SPAM", "UNREAD"]);
        m.snippet = "Yes, let's talk".into();
        assert_eq!(reply_preview(&m), "(In your spam folder) Yes, let's talk");
        m.labels = vec!["TRASH".into()];
        assert_eq!(reply_preview(&m), "(In your trash) Yes, let's talk");
        m.labels = vec!["INBOX".into()];
        assert_eq!(reply_preview(&m), "Yes, let's talk");
    }

    #[test]
    fn only_the_messages_own_data_is_refused_for_good() {
        assert!(!refused_for_good(&sqlx::Error::PoolTimedOut));
        assert!(!refused_for_good(&sqlx::Error::RowNotFound));
    }
}
