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
//! - Round 5 (3.1-3.4): a stuck message is skipped only after [`STUCK_AFTER_CHECKS`] checks
//!   **and** [`STUCK_AFTER_MINUTES`] (a short Gmail outage only delays mail), and only once its
//!   headers were read or are refused for good: headers Gmail cannot give for a moment stop the
//!   check there and keep counting. The headers read gets the same rate-limit retry as the full
//!   one. Only reading or skipping the stuck message itself, or a check that finishes, forgets
//!   it (another message read in the fallback search did, so it stayed stuck for good). The
//!   refused-mail alert is raised whatever way the check ends, in words that say whether a
//!   trace was kept. A rep's check stops reading at [`CHECK_DEADLINE`] into the job, keeping what
//!   it read, so one slow mailbox never runs the job out of time; the late-check alerts are
//!   raised before the reps are checked.
//! - Round 6 (3.1-3.3, 3.6): after [`STUCK_AFTER_CHECKS`] checks the check reads on past a stuck
//!   message and asks for it by id at the start of each check, so it no longer holds back the
//!   rep's later mail; it is skipped as before after [`STUCK_AFTER_MINUTES`], and unread past
//!   [`STUCK_GIVE_UP_MINUTES`] even when its headers still fail (a `403` on the headers that is
//!   no rate limit is refused for good). The listing (history pages, the fallback's searches)
//!   stops at the deadline too, and only a check that finished, or read something, stamps
//!   "checked". What is kept already is asked once per check. The alerts link to the person's
//!   page that exists (`/settings/people/<id>/data`).
//! - Round 7 (4.2-4.4): a second message Gmail refuses while one is held no longer stops the
//!   rep's mail for up to a day: once the held one is [`STUCK_AFTER_MINUTES`] old it is skipped
//!   unread (an Admin is told) and the new one is counted in its place; a younger one still stops
//!   the check. Past the deadline the held message is not asked for, nor its headers. A message
//!   held [`HELD_ALERT_MINUTES`] raises one Admin alert (per message), and the skipped-unread
//!   alert says since when to look in Gmail.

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
/// A message the check stopped at this many checks in a row (about 15 minutes) is read past: the
/// rep's later mail is read, and the message is asked for by id at the start of each check
/// (round 6, 3.1: it held back all later mail for 2 hours, or for good).
pub const STUCK_AFTER_CHECKS: i32 = 5;
/// It is skipped as unreadable once the first of those checks is this old, when its headers were
/// read or are refused for good: a Gmail outage of a few minutes only delays mail, never skips a
/// lead's reply (round 5, 3.1).
pub const STUCK_AFTER_MINUTES: i64 = 120;
/// Past this it is skipped unread even when Gmail still cannot give its headers, and an Admin is
/// told (`mail_skipped_unread`): the check never holds one message for good (round 6, 3.1).
pub const STUCK_GIVE_UP_MINUTES: i64 = 24 * 60;
/// A rep's check reads no new message after this long into the job (the job may run
/// [`super::JOB_TIMEOUT`]; one read may take 30 s): it keeps what it read and the next check
/// reads on (round 5, 3.4).
pub const CHECK_DEADLINE: std::time::Duration =
    std::time::Duration::from_secs(super::JOB_TIMEOUT.as_secs() - 90);
/// A connection that moved to "needs reconnect" this recently raises an Admin alert (6.1).
pub const RECONNECT_ALERT_MINUTES: i64 = 60;
/// A message held (read past) since this long raises [`held_mail_alert`] once (round 7, 4.4).
pub const HELD_ALERT_MINUTES: i64 = 30;
/// The held-mail alert is raised only while the message is younger than this: the alert's own
/// dedupe lasts 6 hours, so it speaks once per message, not every 6 hours of a day's hold.
const HELD_ALERT_UNTIL_MINUTES: i64 = 6 * 60;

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
        // The periodic run says when a rep's check has not worked for an hour (one failing
        // rep never fails the job while the others work). First, so a run the time limit cuts
        // short still says it (round 5, 3.4).
        if ctx.payload.get("user_id").is_none()
            && let Err(e) = alert_late_checks(&state, ctx.studio, ctx.now).await
        {
            tracing::warn!("mailbox check: late checks not looked at: {e}");
        }
        let mut failed = 0;
        let mut tried = 0;
        let started = std::time::Instant::now();
        let deadline = started + CHECK_DEADLINE;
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
            if let Err(e) = check_rep_by(&state, ctx.studio, *rep, deadline).await {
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
             {}/settings/people/{rep}/data",
            app_origin.trim_end_matches('/')
        ),
    }
}

/// The Admin alert for a rep's mail Gmail would not give the portal (round 3, 5.1) when its
/// headers were read: their leads' replies among it show as "Could not be read: open Gmail". One
/// per rep every 6 hours; no name or address in it.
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
             {}/settings/people/{rep}/data",
            app_origin.trim_end_matches('/')
        ),
    }
}

/// The Admin alert for a rep's mail skipped with no trace at all (round 5, 3.1): Gmail would give
/// neither the message nor its headers, or the database could not store it, so nothing shows in
/// the portal. It names the rep (a colleague, never a lead) so an Admin can ask them to look in
/// Gmail. One per rep every 6 hours.
/// `since`: when the first of them stopped the check (a held message), so the rep knows from
/// when to look (round 7, 4.4); `None` for mail skipped as it came.
pub fn skipped_unread_alert(
    rep: UserId,
    rep_name: &str,
    skipped: usize,
    since: Option<DateTime<Utc>>,
    app_origin: &str,
) -> notify::alerts::AdminAlert {
    let when = since.map_or_else(
        || "from the last few hours".to_string(),
        |t| format!("since {}", ist(t)),
    );
    notify::alerts::AdminAlert {
        kind: notify::alerts::AlertKind::QueueStuck,
        dedupe_key: format!("mail_skipped_unread:{rep}"),
        title: "Some of a rep's mail was skipped unread".into(),
        detail: format!(
            "{skipped} message(s) in {rep_name}'s mailbox could not be read by the portal and were \
             skipped unread: nothing of them shows in the Inbox or on any lead. {rep_name} should \
             look through their Gmail for leads' replies {when}. The person: \
             {}/settings/people/{rep}/data",
            app_origin.trim_end_matches('/')
        ),
    }
}

/// The Admin alert for a message the check has held (read past, asked for every check) for
/// [`HELD_ALERT_MINUTES`] (round 7, 4.4): it may be a lead's reply nobody sees yet. Once per
/// message (the dedupe names it); it names the rep (a colleague), never the lead.
pub fn held_mail_alert(
    rep: UserId,
    rep_name: &str,
    message_id: &str,
    since: DateTime<Utc>,
    app_origin: &str,
) -> notify::alerts::AdminAlert {
    notify::alerts::AdminAlert {
        kind: notify::alerts::AlertKind::QueueStuck,
        dedupe_key: format!("mail_held:{rep}:{message_id}"),
        title: "A message in a rep's mail can't be read yet".into(),
        detail: format!(
            "One message in {rep_name}'s Gmail can't be read by the portal yet; it keeps trying. \
             {rep_name} should check Gmail for leads' replies since {}. The person: \
             {}/settings/people/{rep}/data",
            ist(since),
            app_origin.trim_end_matches('/')
        ),
    }
}

/// A time as the studio reads it, in an alert: "Sun 27 Dec, 14:05 IST".
fn ist(t: DateTime<Utc>) -> String {
    t.with_timezone(&domain::clock::studio_tz())
        .format("%a %-d %b, %H:%M IST")
        .to_string()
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
             {}/settings/people/{rep}/data",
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
    /// Of those, the ones skipped with no trace (their headers could not be read either, or the
    /// database could not store them): round 5, 3.1.
    pub skipped_unread: usize,
    /// When the oldest of the held messages skipped unread first stopped the check (round 7,
    /// 4.4): the skipped-unread alert says since when to look in Gmail.
    pub unread_since: Option<DateTime<Utc>>,
    /// The message held at the end of the check (read past, asked for again next check), and
    /// since when (round 7, 4.4).
    pub holding: Option<(String, DateTime<Utc>)>,
}

impl Checked {
    fn count(&mut self, r: Read) {
        match r {
            Read::Kept(n) => self.kept += n,
            Read::Bounce => self.bounces += 1,
            Read::Skipped => {}
        }
    }

    fn skip(&mut self, kind: Unreadable) {
        self.refused += 1;
        if kind == Unreadable::Gone {
            self.skipped_unread += 1;
        }
    }

    /// [`Self::skip`] for a held message that first stopped the check at `since`.
    fn skip_held(&mut self, kind: Unreadable, since: DateTime<Utc>) {
        self.skip(kind);
        if kind == Unreadable::Gone {
            self.unread_since = Some(self.unread_since.map_or(since, |t| t.min(since)));
        }
    }
}

/// Check one rep's mailbox now. A rep who is not connected (or must reconnect) is skipped.
pub async fn check_rep(
    state: &AppState,
    studio: StudioId,
    rep: UserId,
) -> Result<Checked, CheckError> {
    check_rep_by(
        state,
        studio,
        rep,
        std::time::Instant::now() + CHECK_DEADLINE,
    )
    .await
}

/// [`check_rep`], reading no new message after `deadline` (round 5, 3.4): what was read is kept
/// and the next check reads on from there. Mail skipped on the way is told to an Admin however
/// the check ends (round 5, 3.3).
pub async fn check_rep_by(
    state: &AppState,
    studio: StudioId,
    rep: UserId,
    deadline: std::time::Instant,
) -> Result<Checked, CheckError> {
    let mut checked = Checked::default();
    let result = check_into(state, studio, rep, deadline, &mut checked).await;
    if checked.refused > 0 || checked.holding.is_some() {
        alert_refused(state, studio, rep, &checked).await;
    }
    result.map(|()| checked)
}

async fn check_into(
    state: &AppState,
    studio: StudioId,
    rep: UserId,
    deadline: std::time::Instant,
    checked: &mut Checked,
) -> Result<(), CheckError> {
    let ctx = Ctx::System(studio);
    // A token that would run out during the check is refreshed first (round 4, 6.1).
    let token = match access_token_with_margin(state, ctx, rep, CHECK_REFRESH_MARGIN_SECS).await {
        Ok(t) => t,
        Err(
            GoogleAuthError::NotConnected
            | GoogleAuthError::NeedsReconnect
            | GoogleAuthError::NotSetUp,
        ) => return Ok(()),
        Err(GoogleAuthError::Db(e)) => return Err(e.into()),
        Err(GoogleAuthError::Unavailable(e)) => return Err(CheckError::Auth(e)),
    };
    let Some(conn_row) =
        with_system(&state.db, studio, async |c| connections::get(c, rep).await).await?
    else {
        return Ok(());
    };
    let connected_at = conn_row.connected_at;
    // The fallback search is bounded to the rep's most recently active people (Ruling E9).
    let recent = with_system(&state.db, studio, async |c| {
        threads::known_addresses(c, rep, SEARCH_MAX_ADDRESSES).await
    })
    .await?;
    // Gmail refusing the token part way: refreshed once, and the call asked again (6.1).
    let mut reader = Reader {
        state,
        ctx,
        studio,
        rep,
        token,
        refreshed: false,
        connected_at,
        deadline,
    };

    // A message read past (round 6, 3.1): the history marker is beyond it, so it is asked for by
    // id first, every check, until it is read or skipped.
    let held = conn_row
        .stuck_message_id
        .clone()
        .filter(|_| conn_row.stuck_count >= STUCK_AFTER_CHECKS);
    let held_since = conn_row.stuck_since.unwrap_or_else(|| state.clock.now());
    // The message held (read past), and since when it first stopped the check.
    let mut holding: Option<(String, DateTime<Utc>)> = None;
    if let Some(id) = &held {
        // Out of time already (round 7, 4.3): not asked for; it stays held.
        if std::time::Instant::now() >= deadline {
            holding = Some((id.clone(), held_since));
        } else {
            match retry_held(&mut reader, id, held_since, checked).await? {
                Held::Done => {}
                Held::Still(since) => holding = Some((id.clone(), since)),
                Held::End => return Ok(()),
            }
        }
    }
    checked.holding.clone_from(&holding);

    let listed = loop {
        let history = conn_row.history_id.as_deref();
        match list(state, history, &reader.token, &recent, deadline).await {
            Err(MailError::Unauthorized) if !reader.refreshed => {
                reader.refreshed = true;
                match renew(state, ctx, rep).await? {
                    Some(t) => reader.token = t,
                    None => return Ok(()),
                }
            }
            other => break other,
        }
    };
    let Listed {
        ids,
        marks,
        next_marker,
        fell_back,
        stopped_early: list_cut,
    } = match listed {
        Ok(l) => l,
        Err(MailError::Unauthorized) => return Err(fresh_token_refused()),
        Err(e) => return Err(CheckError::Mail(e)),
    };
    checked.fell_back = fell_back;
    // What is kept already, in one query for the whole check (round 6, 3.3).
    let have = with_system(&state.db, studio, async |c| {
        threads::have_messages(c, rep, &ids).await
    })
    .await?;

    let mut fetched = 0;
    // The loop stopped before the end of the list: out of messages or out of time.
    let mut loop_cut = false;
    // Out of time before the end (round 6, 3.2): the listing or the reads.
    let mut timed_out = list_cut;
    // The message the check stopped at last time, not read past (6.2): forgotten once it is read
    // or skipped, or the check finishes without meeting it, never for reading another message
    // (round 5, 3.2: in the fallback search that kept the check stuck for good).
    let waiting = conn_row.stuck_message_id.clone().filter(|_| held.is_none());
    let mut unmet = waiting.is_some();
    // Where the next check reads on from, once everything up to here is handled.
    let mut done_mark: Option<&String> = None;
    for (i, id) in ids.iter().enumerate() {
        // Kept already, or the held message, asked for above.
        let skip = have.contains(id) || held.as_deref() == Some(id.as_str());
        if !skip {
            // Out of messages for this check, or out of time (round 5, 3.4): the next check
            // reads on from here.
            let late = std::time::Instant::now() >= deadline;
            if fetched == MAX_MESSAGES_PER_CHECK || late {
                loop_cut = true;
                timed_out |= late;
                break;
            }
            fetched += 1;
            let is_waiting = unmet && waiting.as_deref() == Some(id.as_str());
            if is_waiting {
                unmet = false;
            }
            let read = match reader.read(id).await {
                Renewed::Read(r) => r,
                // Google refused the refresh itself: marked "needs reconnect" by then.
                Renewed::End(r) => {
                    save_done(state, studio, rep, done_mark).await?;
                    return r;
                }
            };
            match read {
                Ok(r) => {
                    checked.count(r);
                    if is_waiting {
                        unstick(state, studio, rep).await?;
                    }
                }
                Err(ReadError::Refused(why, kind)) => {
                    // Never retried for ever: one bad message stopped the rep's check for good.
                    // A lead's reply among them was kept as a trace when its headers could be
                    // read (`read_one`).
                    tracing::warn!(
                        rep = %rep,
                        gmail_message = %id,
                        reason = why,
                        "mailbox check: a message was refused for good and skipped"
                    );
                    checked.skip(kind);
                    if is_waiting {
                        unstick(state, studio, rep).await?;
                    }
                }
                Err(ReadError::Revoked) => {
                    // Refused even with a token just refreshed: the next check tries again, and
                    // the hour's alert speaks if it never works.
                    save_done(state, studio, rep, done_mark).await?;
                    return Err(fresh_token_refused());
                }
                Err(ReadError::Check(CheckError::Mail(e))) if !e.surely_not_done() => {
                    // One message is held already (read past, asked for every check). While it
                    // is younger than STUCK_AFTER_MINUTES this one stops the check, and never
                    // takes its place, which would lose it (round 6, 3.1). Once it is older (its
                    // headers could not be read either: else it was skipped with its trace when
                    // asked for above), it is skipped unread, an Admin is told, and this one is
                    // counted in its place: one message stops the rep's mail for about two hours
                    // at most, never a day (round 7, 4.2).
                    if let Some((h, since)) = &holding {
                        let age = state.clock.now() - *since;
                        if age < Duration::minutes(STUCK_AFTER_MINUTES) {
                            save_done(state, studio, rep, done_mark).await?;
                            return Err(CheckError::Mail(e));
                        }
                        tracing::warn!(
                            rep = %rep,
                            gmail_message = %h,
                            "mailbox check: a held message was skipped unread for another one \
                             Gmail refuses"
                        );
                        checked.skip_held(Unreadable::Gone, *since);
                        holding = None;
                        checked.holding = None;
                    }
                    // Counted from here (it replaces whatever was stuck before).
                    unmet = false;
                    match on_stuck(&reader, id, e).await? {
                        Stuck::Stop(e) => {
                            save_done(state, studio, rep, done_mark).await?;
                            return Err(e);
                        }
                        Stuck::ReadPast(since) => {
                            tracing::warn!(
                                rep = %rep,
                                gmail_message = %id,
                                "mailbox check: reading on past a message Gmail keeps refusing"
                            );
                            holding = Some((id.clone(), since));
                            checked.holding.clone_from(&holding);
                        }
                        Stuck::Skipped(kind, since) => {
                            checked.skip_held(kind, since);
                            unstick(state, studio, rep).await?;
                        }
                    }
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
    // A check that read everything without meeting the stuck message is stuck no more (it was
    // kept meanwhile, or is no longer listed).
    if unmet && !loop_cut && !list_cut {
        unstick(state, studio, rep).await?;
    }
    // A check that stopped early keeps the marker of what it handled (a fallback search, none:
    // the next check searches again, and skips what is already kept).
    let marker = if loop_cut {
        done_mark.cloned()
    } else {
        next_marker
    };
    // Only a check that finished, or read something before its time ran out, says the mailbox
    // was checked (round 6, 3.2): one that ran out of time before reading anything leaves the
    // "not checked for an hour" alert to speak.
    if !timed_out || fetched > 0 {
        finish(state, studio, rep, marker.as_deref()).await?;
    } else {
        save_marker(state, studio, rep, marker.as_deref()).await?;
    }
    Ok(())
}

/// Reads one message for the check, refreshing the token once when Gmail refuses it (6.1).
struct Reader<'a> {
    state: &'a AppState,
    ctx: Ctx,
    studio: StudioId,
    rep: UserId,
    token: String,
    refreshed: bool,
    connected_at: DateTime<Utc>,
    /// No Gmail call for the held message, nor its headers, after this (round 7, 4.3).
    deadline: std::time::Instant,
}

/// What [`Reader::read`] did.
enum Renewed {
    Read(Result<Read, ReadError>),
    /// Google refused the refresh (marked "needs reconnect"; `Ok`), or did not answer it: the
    /// check ends here.
    End(Result<(), CheckError>),
}

impl Reader<'_> {
    async fn read(&mut self, id: &str) -> Renewed {
        let (state, studio, rep, at) = (self.state, self.studio, self.rep, self.connected_at);
        let read = read_one(state, studio, rep, &self.token, id, at).await;
        if !matches!(read, Err(ReadError::Revoked)) || self.refreshed {
            return Renewed::Read(read);
        }
        self.refreshed = true;
        match renew(state, self.ctx, rep).await {
            Ok(Some(t)) => {
                self.token = t;
                Renewed::Read(read_one(state, studio, rep, &self.token, id, at).await)
            }
            other => Renewed::End(other.map(|_| ())),
        }
    }
}

/// What became of the message read past, asked for again at the start of a check.
enum Held {
    /// Read, kept meanwhile, or skipped: forgotten.
    Done,
    /// Still refused: asked for again next check. It first stopped the check then.
    Still(DateTime<Utc>),
    /// The rep is not connected any more.
    End,
}

/// Ask Gmail again for the message the check read past (round 6, 3.1): read, it is kept and
/// forgotten; still refused, it is skipped once it is old enough ([`on_stuck`]), else kept for
/// the next check.
async fn retry_held(
    reader: &mut Reader<'_>,
    id: &str,
    since: DateTime<Utc>,
    checked: &mut Checked,
) -> Result<Held, CheckError> {
    let (state, studio, rep) = (reader.state, reader.studio, reader.rep);
    let kept = with_system(&state.db, studio, async |c| {
        threads::have_message(c, rep, id).await
    })
    .await?;
    if kept {
        unstick(state, studio, rep).await?;
        return Ok(Held::Done);
    }
    let read = match reader.read(id).await {
        Renewed::Read(r) => r,
        Renewed::End(r) => return r.map(|()| Held::End),
    };
    let kind = match read {
        Ok(r) => {
            checked.count(r);
            None
        }
        Err(ReadError::Refused(why, kind)) => {
            tracing::warn!(
                rep = %rep,
                gmail_message = %id,
                reason = why,
                "mailbox check: a message was refused for good and skipped"
            );
            Some((kind, since))
        }
        Err(ReadError::Revoked) => return Err(fresh_token_refused()),
        Err(ReadError::Check(CheckError::Mail(e))) if !e.surely_not_done() => {
            match on_stuck(reader, id, e).await? {
                Stuck::Stop(e) => return Err(e),
                Stuck::ReadPast(since) => return Ok(Held::Still(since)),
                Stuck::Skipped(kind, since) => Some((kind, since)),
            }
        }
        Err(ReadError::Check(e)) => return Err(e),
    };
    if let Some((kind, since)) = kind {
        checked.skip_held(kind, since);
    }
    unstick(state, studio, rep).await?;
    Ok(Held::Done)
}

/// What to do with a message Gmail refused again, not for a moment (a 5xx, a `403` that is not a
/// rate limit).
enum Stuck {
    /// Stop the check here (fewer than [`STUCK_AFTER_CHECKS`] checks: a short outage only delays
    /// mail; or the token was refused).
    Stop(CheckError),
    /// Read on past it, and ask for it again next check. It first stopped the check then.
    ReadPast(DateTime<Utc>),
    /// Skipped as unreadable. It first stopped the check then.
    Skipped(Unreadable, DateTime<Utc>),
}

/// One more check refused `id` ([`connections::note_stuck`]). Fewer than [`STUCK_AFTER_CHECKS`]
/// in a row stop the check (round 5, 3.1); then the check reads on past it (round 6, 3.1). Once
/// it is [`STUCK_AFTER_MINUTES`] old it is skipped as unreadable when its headers were read (a
/// lead's reply keeps its trace) or Gmail refuses them for good; headers Gmail cannot give for a
/// moment keep it held, up to [`STUCK_GIVE_UP_MINUTES`], after which it is skipped unread. Past
/// the check's deadline its headers are not asked for: it stays held (round 7, 4.3).
async fn on_stuck(reader: &Reader<'_>, id: &str, e: MailError) -> Result<Stuck, CheckError> {
    let (state, studio, rep) = (reader.state, reader.studio, reader.rep);
    let now = state.clock.now();
    let n = with_system(&state.db, studio, async |c| {
        connections::note_stuck(c, rep, id, now).await
    })
    .await?;
    if n.count < STUCK_AFTER_CHECKS {
        return Ok(Stuck::Stop(CheckError::Mail(e)));
    }
    let age = now - n.since;
    if age < Duration::minutes(STUCK_AFTER_MINUTES) || std::time::Instant::now() >= reader.deadline
    {
        return Ok(Stuck::ReadPast(n.since));
    }
    let kind =
        match keep_unreadable(state, studio, rep, &reader.token, id, reader.connected_at).await {
            Ok(kind) | Err(ReadError::Refused(_, kind)) => kind,
            Err(ReadError::Revoked) => return Ok(Stuck::Stop(fresh_token_refused())),
            Err(ReadError::Check(CheckError::Mail(h))) => {
                if age < Duration::minutes(STUCK_GIVE_UP_MINUTES) {
                    return Ok(Stuck::ReadPast(n.since));
                }
                tracing::warn!(
                    rep = %rep,
                    gmail_message = %id,
                    reason = %h,
                    "mailbox check: a message refused for a day was skipped unread"
                );
                Unreadable::Gone
            }
            Err(ReadError::Check(other)) => return Err(other),
        };
    tracing::warn!(
        rep = %rep,
        gmail_message = %id,
        checks = n.count,
        "mailbox check: a message Gmail keeps refusing was skipped"
    );
    Ok(Stuck::Skipped(kind, n.since))
}

/// What the check reads: message ids in order, where to read on from after each (history reads
/// only), the marker to keep afterwards, whether it was the bounded search, and whether the
/// listing ran out of time before its end (round 6, 3.2).
struct Listed {
    ids: Vec<String>,
    marks: Vec<String>,
    next_marker: Option<String>,
    fell_back: bool,
    stopped_early: bool,
}

/// The changes since the marker, or the bounded search (no marker, or an expired one). The
/// marker to keep is read before a search, so nothing in between is missed. No page or search
/// is asked for after `deadline` (round 6, 3.2: a slow Gmail ran the job out of time before its
/// first read): what was listed is given, a history listing with the last record read as its
/// marker, a search with none (the next check searches again).
async fn list(
    state: &AppState,
    history_id: Option<&str>,
    token: &str,
    recent: &HashMap<String, SalesPersonId>,
    deadline: std::time::Instant,
) -> Result<Listed, MailError> {
    if let Some(h) = history_id {
        let mailbox = &state.sales.google.mail;
        match mailbox.changes_since_by(token, h, Some(deadline)).await {
            Ok(ch) => {
                return Ok(Listed {
                    ids: ch.message_ids,
                    marks: ch.resume_marks,
                    next_marker: Some(ch.history_id),
                    fell_back: false,
                    stopped_early: ch.stopped_early,
                });
            }
            Err(MailError::HistoryExpired) => {}
            Err(e) => return Err(e),
        }
    }
    let (ids, next_marker, stopped_early) = fallback(state, token, recent, deadline).await?;
    Ok(Listed {
        ids,
        marks: Vec::new(),
        next_marker,
        fell_back: true,
        stopped_early,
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

/// The message the check was stuck at is read or skipped: forget it.
async fn unstick(state: &AppState, studio: StudioId, rep: UserId) -> Result<(), sqlx::Error> {
    with_system(&state.db, studio, async |c| {
        connections::clear_stuck(c, rep).await
    })
    .await
}

/// Tell an Admin that mail was skipped (best effort, whether or not the check then worked): in
/// the words for a trace kept, and in those for mail skipped with none (round 5, 3.1 and 3.3).
async fn alert_refused(state: &AppState, studio: StudioId, rep: UserId, checked: &Checked) {
    let origin = state.config.app_origin.clone();
    let now = state.clock.now();
    let traced = checked.refused.saturating_sub(checked.skipped_unread);
    let unread = checked.skipped_unread;
    // A message held for half an hour (round 7, 4.4), told once: past the alert's 6-hour dedupe
    // it is not raised again.
    let held = checked.holding.as_ref().filter(|(_, since)| {
        let age = now - *since;
        age >= Duration::minutes(HELD_ALERT_MINUTES)
            && age < Duration::minutes(HELD_ALERT_UNTIL_MINUTES)
    });
    if traced == 0 && unread == 0 && held.is_none() {
        return;
    }
    let raised = with_system(&state.db, studio, async |c| {
        if traced > 0 {
            let a = refused_mail_alert(rep, traced, &origin);
            notify::alerts::raise_in(c, Some(studio), &a, now).await?;
        }
        if unread > 0 || held.is_some() {
            let name = db::sales::access::sales_reps(c, studio)
                .await?
                .into_iter()
                .find(|r| r.user_id == rep)
                .map(|r| r.name)
                .filter(|n| !n.trim().is_empty())
                .unwrap_or_else(|| "One rep".into());
            if unread > 0 {
                let a = skipped_unread_alert(rep, &name, unread, checked.unread_since, &origin);
                notify::alerts::raise_in(c, Some(studio), &a, now).await?;
            }
            if let Some((id, since)) = held {
                let a = held_mail_alert(rep, &name, id, *since, &origin);
                notify::alerts::raise_in(c, Some(studio), &a, now).await?;
            }
        }
        Ok::<_, sqlx::Error>(())
    })
    .await;
    if let Err(e) = raised {
        tracing::warn!(rep = %rep, "mailbox check: the refused-mail alert was not raised: {e}");
    }
}

/// Save the history marker part way (`None` keeps the one saved): not the time of the check
/// (round 6, 3.2).
async fn save_marker(
    state: &AppState,
    studio: StudioId,
    rep: UserId,
    marker: Option<&str>,
) -> Result<(), sqlx::Error> {
    with_system(&state.db, studio, async |c| {
        connections::save_marker(c, rep, marker).await
    })
    .await
}

/// A check that finished: the history marker (`None` keeps the one saved) and the time of the
/// check, which keeps the "not checked for an hour" alert quiet.
async fn finish(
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
    /// This message can never be read or kept (the reason, for the log): skip it. Whether its
    /// headers were read, so a lead's reply among them left a trace.
    Refused(&'static str, Unreadable),
    Check(CheckError),
}

/// What became of a message the check skips as unreadable (round 5, 3.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Unreadable {
    /// Its headers were read: a lead's reply kept its trace (anything else needs none).
    Headers,
    /// Nothing of it could be read or stored: skipped with no trace.
    Gone,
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
            return ReadError::Refused("data the database cannot store", Unreadable::Gone);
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

/// Ask Gmail, asking again after a short wait while it says "too many requests".
async fn patiently<T, F, Fut>(mut ask: F) -> Result<T, MailError>
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Result<T, MailError>>,
{
    let mut wait = RATE_LIMIT_WAIT;
    for _ in 0..RATE_LIMIT_RETRIES {
        match ask().await {
            Err(e) if e.surely_not_done() => {
                tokio::time::sleep(wait).await;
                wait *= 2;
            }
            other => return other,
        }
    }
    ask().await
}

/// Fetch one message whole ([`patiently`]).
async fn fetch(state: &AppState, token: &str, id: &str) -> Result<InMail, MailError> {
    let mailbox = &state.sales.google.mail;
    patiently(|| mailbox.message(token, id)).await
}

/// Fetch one message's headers only, as patiently as [`fetch`] (round 5, 3.1).
async fn fetch_headers(state: &AppState, token: &str, id: &str) -> Result<InMail, MailError> {
    let mailbox = &state.sales.google.mail;
    patiently(|| mailbox.message_headers(token, id)).await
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
            let kind = match keep_unreadable(state, studio, rep, token, id, connected_at).await {
                Ok(kind) | Err(ReadError::Refused(_, kind)) => kind,
                Err(e) => return Err(e),
            };
            return Err(ReadError::Refused("gmail's answer could not be read", kind));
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
/// reply is not lost without anyone knowing. Headers Gmail refuses for good, or a message gone,
/// leave only the log line and the Admin alert ([`Unreadable::Gone`]); headers it cannot give
/// for a moment (a 5xx, a timeout, a rate limit asked again) are an error, so the message is not
/// skipped yet (round 5, 3.1).
async fn keep_unreadable(
    state: &AppState,
    studio: StudioId,
    rep: UserId,
    token: &str,
    id: &str,
    connected_at: DateTime<Utc>,
) -> Result<Unreadable, ReadError> {
    let head = match fetch_headers(state, token, id).await {
        Ok(h) if !h.is_draft() => h,
        Ok(_) => return Ok(Unreadable::Headers),
        Err(MailError::Unauthorized) => return Err(ReadError::Revoked),
        // A `403` that is no rate limit is the same every time (round 6, 3.1): it held the
        // rep's later mail for good.
        Err(e) if e.refused_for_good() || e.forbidden() || e == MailError::NotFound => {
            tracing::warn!(rep = %rep, gmail_message = %id, "an unreadable message's headers: {e}");
            return Ok(Unreadable::Gone);
        }
        Err(e) => return Err(ReadError::Check(CheckError::Mail(e))),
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
        return Ok(Unreadable::Headers);
    };
    if rel.direction != Direction::In {
        return Ok(Unreadable::Headers);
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
    Ok(Unreadable::Headers)
}

/// The bounded search: the current marker first, then messages of the last 14 days with the
/// known addresses, [`SEARCH_BATCH`] at a time. Past `deadline` it asks for nothing more and
/// gives what it found with no marker, and `true` (round 6, 3.2).
async fn fallback(
    state: &AppState,
    token: &str,
    known: &HashMap<String, SalesPersonId>,
    deadline: std::time::Instant,
) -> Result<(Vec<String>, Option<String>, bool), MailError> {
    let late = || std::time::Instant::now() >= deadline;
    if late() {
        return Ok((Vec::new(), None, true));
    }
    let mailbox = &state.sales.google.mail;
    let marker = mailbox.profile(token).await?.history_id;
    let mut addrs: Vec<&String> = known.keys().collect();
    addrs.sort();
    let mut ids: Vec<String> = Vec::new();
    for batch in addrs.chunks(SEARCH_BATCH) {
        if late() {
            ids.reverse();
            return Ok((ids, None, true));
        }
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
    Ok((ids, Some(marker), false))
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
