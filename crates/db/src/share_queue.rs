//! Sharing with the 5 minutes in between (the team runs itself, slice 4): a share is first a row
//! of `app.pending_shares`, which only the studio can read; `api::share_runner` carries it out when
//! its time has come, with the unchanged writer `versions::share_with`, as the person who pressed.
//! Undone before that, the client saw nothing.
//!
//! Locks: the project first, as every writer. The runner never waits for one: what somebody else
//! holds waits for the next run (`app.claim_share`). So an undo and the runner, or two runners,
//! always go one after the other, and the second finds nothing left to do.
//!
//! Every check runs at the press and again when it is carried out (D10). Who may is
//! `app.may_share_review`, also the insert policy's rule.

use std::collections::HashMap;

use chrono::{DateTime, Duration, Utc};
use domain::ids::{MilestoneId, ProjectId, UserId, VersionId};
use domain::qc::QcState;
use serde_json::json;
use sqlx::{Connection, PgConnection, PgPool};
use uuid::Uuid;

use crate::audit::record;
use crate::history::after_lock;
use crate::privacy::ConnFuture;
use crate::versions::{Outcome, audit_entry, check_share, lock_media_project, share_with};

/// A share that could not be carried out this long after its time is refused (`not_in_time`): the
/// client never gets an old one by surprise, after an outage or a restore.
pub const MAX_OVERDUE_MINUTES: i64 = 60;

/// The longest reason for sharing without QC.
pub const MAX_REASON_CHARS: usize = 300;

/// Who passed QC on each of `versions` as their files are now, in one statement
/// (`qc::current`). A version that is not in it has not passed.
async fn passed_by(
    conn: &mut PgConnection,
    versions: &[Uuid],
) -> Result<HashMap<Uuid, UserId>, sqlx::Error> {
    let found = crate::qc::current(conn, versions).await?;
    Ok(found
        .into_iter()
        .filter(|(_, q)| q.state == QcState::Passed)
        .map(|(v, q)| (v, q.checker))
        .collect())
}

/// Which of `versions` have passed QC.
pub async fn qc_passed_many(
    conn: &mut PgConnection,
    versions: &[Uuid],
) -> Result<Vec<Uuid>, sqlx::Error> {
    Ok(passed_by(conn, versions).await?.into_keys().collect())
}

/// Who checked those of `qc` ([`crate::qc::current`]) that passed, by name (the Lead's row).
pub async fn passed_names(
    conn: &mut PgConnection,
    qc: &HashMap<Uuid, crate::qc::QcRow>,
) -> Result<HashMap<Uuid, String>, sqlx::Error> {
    let passed: Vec<(Uuid, Uuid)> = qc
        .iter()
        .filter(|(_, q)| q.state == QcState::Passed)
        .map(|(v, q)| (*v, q.checker.as_uuid()))
        .collect();
    let ids: Vec<Uuid> = passed.iter().map(|(_, who)| *who).collect();
    let rows: Vec<(Uuid, String)> =
        sqlx::query_as("select id, display_name from app.users where id = any($1)")
            .bind(&ids)
            .fetch_all(conn)
            .await?;
    let names: HashMap<Uuid, String> = rows.into_iter().collect();
    Ok(passed
        .into_iter()
        .filter_map(|(v, who)| Some((v, names.get(&who)?.clone())))
        .collect())
}

/// Who passed QC on `version`, for the Lead's note.
pub async fn qc_passed_by(
    conn: &mut PgConnection,
    version: VersionId,
) -> Result<Option<String>, sqlx::Error> {
    let found = passed_by(conn, &[version.as_uuid()]).await?;
    let Some(checker) = found.get(&version.as_uuid()) else {
        return Ok(None);
    };
    sqlx::query_scalar("select display_name from app.users where id = $1")
        .bind(checker.as_uuid())
        .fetch_optional(conn)
        .await
}

/// Which of `versions` no artist can share (`app.not_for_artists`): the Lead's home has a row for
/// them also where the artists share.
pub async fn not_for_artists(
    conn: &mut PgConnection,
    versions: &[Uuid],
) -> Result<Vec<Uuid>, sqlx::Error> {
    sqlx::query_scalar("select app.not_for_artists($1)")
        .bind(versions)
        .fetch_all(conn)
        .await
}

/// Whether the caller may share `version` with the client (`app.may_share_review`).
pub async fn may_share(conn: &mut PgConnection, version: VersionId) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar("select app.may_share_review($1)")
        .bind(version.as_uuid())
        .fetch_one(conn)
        .await
}

/// Which of `versions` the caller may share.
pub async fn may_share_many(
    conn: &mut PgConnection,
    versions: &[Uuid],
) -> Result<Vec<Uuid>, sqlx::Error> {
    if versions.is_empty() {
        return Ok(vec![]);
    }
    sqlx::query_scalar("select x from unnest($1::uuid[]) x where app.may_share_review(x)")
        .bind(versions)
        .fetch_all(conn)
        .await
}

/// Whether the caller holds `version.share` on `project`.
async fn holds_version_share(
    conn: &mut PgConnection,
    project: ProjectId,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar("select app.current_user_has_project_cap($1, 'version.share')")
        .bind(project.as_uuid())
        .fetch_one(conn)
        .await
}

/// A share that waits for its time.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct Pending {
    pub version_id: Uuid,
    pub asked_by: Uuid,
    pub due_at: DateTime<Utc>,
}

/// The shares of `project` that wait, by version (studio only, by row-level security).
pub async fn pending_of(
    conn: &mut PgConnection,
    project: ProjectId,
) -> Result<HashMap<Uuid, Pending>, sqlx::Error> {
    let rows: Vec<Pending> = sqlx::query_as(
        "select version_id, asked_by, due_at from app.pending_shares where project_id = $1",
    )
    .bind(project.as_uuid())
    .fetch_all(conn)
    .await?;
    Ok(rows.into_iter().map(|r| (r.version_id, r)).collect())
}

/// One of the caller's own shares that waits (UX 6.1: Home shows it with its Undo).
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct MineWaiting {
    pub version_id: Uuid,
    pub project_id: Uuid,
    pub project_name: String,
    pub milestone_id: Uuid,
    pub milestone_name: String,
    pub number: i32,
    pub client_number: Option<i32>,
    pub due_at: DateTime<Utc>,
}

/// The shares the caller asked for that still wait, soonest first (studio only, by row-level
/// security).
pub async fn mine_waiting(conn: &mut PgConnection) -> Result<Vec<MineWaiting>, sqlx::Error> {
    sqlx::query_as(
        "select s.version_id, v.project_id, p.name as project_name, v.milestone_id, \
                m.name as milestone_name, v.number, v.client_number, s.due_at \
         from app.pending_shares s \
         join app.versions v on v.id = s.version_id \
         join app.projects p on p.id = v.project_id \
         join app.milestones m on m.id = v.milestone_id \
         where s.asked_by = app.current_user_id() \
         order by s.due_at, v.id",
    )
    .fetch_all(conn)
    .await
}

/// Who shares and whether QC is needed (`version.share`, the caller's check).
pub async fn set_sharing(
    conn: &mut PgConnection,
    project: ProjectId,
    share_by: &str,
    qc_required: bool,
    by: UserId,
    now: DateTime<Utc>,
) -> Result<Outcome<()>, sqlx::Error> {
    let Some(locked) = lock_media_project(conn, project).await? else {
        return Ok(Outcome::NotFound);
    };
    if locked.archived {
        return Ok(Outcome::Refused("project_archived"));
    }
    let now = after_lock(conn, project, now).await?;
    if !["artist", "lead"].contains(&share_by) {
        return Ok(Outcome::Refused("invalid_share_by"));
    }
    let before: (String, bool) =
        sqlx::query_as("select share_by, qc_required from app.projects where id = $1")
            .bind(project.as_uuid())
            .fetch_one(&mut *conn)
            .await?;
    if before.0 == share_by && before.1 == qc_required {
        return Ok(Outcome::Done(()));
    }
    sqlx::query(
        "update app.projects set share_by = $2, qc_required = $3, updated_at = $4 where id = $1",
    )
    .bind(project.as_uuid())
    .bind(share_by)
    .bind(qc_required)
    .bind(now)
    .execute(&mut *conn)
    .await?;
    record(
        conn,
        audit_entry(
            by,
            "project.sharing_changed",
            "project",
            project.as_uuid(),
            json!({
                "project": project,
                "before": { "share_by": before.0, "qc_required": before.1 },
                "after": { "share_by": share_by, "qc_required": qc_required },
            }),
            now,
        ),
    )
    .await?;
    Ok(Outcome::Done(()))
}

/// Whether the project wants QC and `version` has not passed it.
async fn qc_missing(
    conn: &mut PgConnection,
    project: ProjectId,
    version: VersionId,
) -> Result<bool, sqlx::Error> {
    let required: Option<bool> =
        sqlx::query_scalar("select qc_required from app.projects where id = $1")
            .bind(project.as_uuid())
            .fetch_optional(&mut *conn)
            .await?;
    Ok(required == Some(true) && !crate::qc::passed(conn, version).await?)
}

/// The press: every check of the share, then the row that waits until `now + hold`. Answers that
/// time. `qc_required` without QC, unless a holder of `version.share` gives a reason; an artist's
/// `discard_drafts` counts for nothing (`client_drafting`). `share_pending` while a share of this
/// milestone waits already.
#[allow(clippy::too_many_arguments)]
pub async fn ask(
    conn: &mut PgConnection,
    project: ProjectId,
    version: VersionId,
    discard_drafts: bool,
    reason: Option<&str>,
    by: UserId,
    hold: Duration,
    now: DateTime<Utc>,
) -> Result<Outcome<DateTime<Utc>>, sqlx::Error> {
    if lock_media_project(conn, project).await?.is_none() || !may_share(conn, version).await? {
        return Ok(Outcome::NotFound);
    }
    // The wait counts from a time after the lock, like every entry of the history.
    let now = after_lock(conn, project, now).await?;
    let lead = holds_version_share(conn, project).await?;
    let discard = discard_drafts && lead;
    let milestone = match check_share(conn, project, version, discard, now).await? {
        Outcome::Done(m) => m,
        Outcome::Refused(code) => return Ok(Outcome::Refused(code)),
        Outcome::NotFound => return Ok(Outcome::NotFound),
    };
    let waits: bool = sqlx::query_scalar(
        "select exists (select 1 from app.pending_shares s join app.versions v \
                        on v.milestone_id = s.milestone_id where v.id = $1)",
    )
    .bind(version.as_uuid())
    .fetch_one(&mut *conn)
    .await?;
    if waits {
        return Ok(Outcome::Refused("share_pending"));
    }
    let without_qc = qc_missing(conn, project, version).await?;
    let reason = reason
        .map(str::trim)
        .filter(|r| !r.is_empty() && lead && without_qc);
    if without_qc && reason.is_none() {
        return Ok(Outcome::Refused("qc_required"));
    }
    if reason.is_some_and(|r| r.chars().count() > MAX_REASON_CHARS) {
        return Ok(Outcome::Refused("share_reason_too_long"));
    }
    let due = now + hold;
    sqlx::query(
        "insert into app.pending_shares \
         (version_id, studio_id, project_id, milestone_id, asked_by, asked_at, due_at, \
          discard_drafts, reason) \
         values ($1, app.current_studio_id(), $2, $3, $4, $5, $6, $7, $8)",
    )
    .bind(version.as_uuid())
    .bind(project.as_uuid())
    .bind(milestone.as_uuid())
    .bind(by.as_uuid())
    .bind(now)
    .bind(due)
    .bind(discard)
    .bind(reason)
    .execute(&mut *conn)
    .await?;
    record(
        conn,
        audit_entry(
            by,
            "version.share_requested",
            "version",
            version.as_uuid(),
            json!({
                "project": project,
                "milestone": milestone,
                "before": null,
                "after": { "due_at": due, "discard_drafts": discard },
                "without_qc_reason": reason,
            }),
            now,
        ),
    )
    .await?;
    Ok(Outcome::Done(due))
}

/// Undo: for who pressed, and for a holder of `version.share`, never a freelancer (D12). `already_shared` when it has reached
/// the client. Once undone (or refused at the end), pressing again is fine: nothing waits.
pub async fn undo(
    conn: &mut PgConnection,
    project: ProjectId,
    version: VersionId,
    by: UserId,
    now: DateTime<Utc>,
) -> Result<Outcome<()>, sqlx::Error> {
    if lock_media_project(conn, project).await?.is_none() {
        return Ok(Outcome::NotFound);
    }
    let now = after_lock(conn, project, now).await?;
    let freelancer: bool = sqlx::query_scalar("select app.current_user_is_freelancer()")
        .fetch_one(&mut *conn)
        .await?;
    if freelancer {
        return Ok(Outcome::NotFound);
    }
    let row: Option<(Uuid, bool, Option<Uuid>)> = sqlx::query_as(
        "select milestone_id, visibility = 'shared', shared_by from app.versions \
         where id = $1 and project_id = $2",
    )
    .bind(version.as_uuid())
    .bind(project.as_uuid())
    .fetch_optional(&mut *conn)
    .await?;
    let Some((milestone, shared, shared_by)) = row else {
        return Ok(Outcome::NotFound);
    };
    let me = by.as_uuid();
    let lead = holds_version_share(conn, project).await?;
    let pending: Option<Pending> = sqlx::query_as(
        "select version_id, asked_by, due_at from app.pending_shares where version_id = $1",
    )
    .bind(version.as_uuid())
    .fetch_optional(&mut *conn)
    .await?;
    let Some(pending) = pending else {
        if !lead && shared_by != Some(me) && !may_share(conn, version).await? {
            return Ok(Outcome::NotFound);
        }
        return Ok(if shared {
            Outcome::Refused("already_shared")
        } else {
            Outcome::Done(())
        });
    };
    if !lead && pending.asked_by != me {
        return Ok(Outcome::NotFound);
    }
    sqlx::query("delete from app.pending_shares where version_id = $1")
        .bind(version.as_uuid())
        .execute(&mut *conn)
        .await?;
    record(
        conn,
        audit_entry(
            by,
            "version.share_undone",
            "version",
            version.as_uuid(),
            json!({
                "project": project,
                "milestone": MilestoneId(milestone),
                "before": { "due_at": pending.due_at, "asked_by": pending.asked_by },
                "after": null,
            }),
            now,
        ),
    )
    .await?;
    Ok(Outcome::Done(()))
}

// ---------------------------------------------------------------------------------------------
// The runner's side: connections without a user
// ---------------------------------------------------------------------------------------------

/// The versions whose share is due, oldest first.
pub async fn due(pool: &PgPool, now: DateTime<Utc>) -> Result<Vec<VersionId>, sqlx::Error> {
    let ids: Vec<Uuid> = sqlx::query_scalar("select app.due_shares($1)")
        .bind(now)
        .fetch_all(pool)
        .await?;
    Ok(ids.into_iter().map(VersionId).collect())
}

/// What became of one due share.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ran {
    /// The client has it: its client number.
    Shared(i32),
    /// Refused now; the row is gone, the history and the sharer know the code.
    Refused(String),
    /// Undone, or somebody else has the project or the row at this moment, or a file is being made
    /// again: the next run asks again.
    Nothing,
}

#[derive(sqlx::FromRow)]
struct Claimed {
    version_id: Uuid,
    project_id: Uuid,
    asked_by: Uuid,
    due_at: DateTime<Utc>,
    discard_drafts: bool,
    reason: Option<String>,
}

/// Carry out one due share, in one transaction: claim it, and as the person who pressed, under
/// their own row-level view, check again and share. The row is gone exactly when the client has the
/// version or the refusal is written. A failed connection leaves everything as it was, for the next
/// run.
pub async fn carry_out(
    pool: &PgPool,
    version: VersionId,
    now: DateTime<Utc>,
) -> Result<Ran, sqlx::Error> {
    let mut tx = pool.begin().await?;
    // One share that waits for a lock or hangs ends in an error, and the next one has its turn.
    sqlx::query(
        "select set_config('lock_timeout', '5s', true), set_config('statement_timeout', '20s', true)",
    )
    .execute(&mut *tx)
    .await?;
    let claimed: Option<Claimed> = sqlx::query_as(
        "select version_id, project_id, asked_by, due_at, discard_drafts, reason \
         from app.claim_share($1, $2)",
    )
    .bind(version.as_uuid())
    .bind(now)
    .fetch_optional(&mut *tx)
    .await?;
    let Some(claimed) = claimed else {
        return Ok(Ran::Nothing);
    };
    crate::tx::set_local_user(&mut tx, UserId(claimed.asked_by)).await?;
    // Everything of the attempt is taken back when it is refused.
    let mut attempt = tx.begin().await?;
    let code = match share_claimed(&mut attempt, &claimed, now).await {
        Ok(Step::Shared(number)) => {
            attempt.commit().await?;
            tx.commit().await?;
            return Ok(Ran::Shared(number));
        }
        // The row stays as it was, until the new picture is there or the hour is over.
        Ok(Step::Wait) => {
            attempt.rollback().await?;
            tx.rollback().await?;
            return Ok(Ran::Nothing);
        }
        Ok(Step::Refused(code)) => code.to_string(),
        // A rule of the database itself says no, now and next time.
        Err(e) if refused_by_database(&e) => {
            tracing::warn!(version = %version, "the database refused a waiting share: {e}");
            match e.as_database_error().map(|d| d.message()) {
                Some("project_archived") => "project_archived".to_string(),
                _ => "refused".to_string(),
            }
        }
        Err(e) => return Err(e),
    };
    attempt.rollback().await?;
    sqlx::query("select set_config('app.user_id', '', true)")
        .execute(&mut *tx)
        .await?;
    sqlx::query("select app.fail_share($1, $2, $3)")
        .bind(version.as_uuid())
        .bind(&code)
        .bind(now)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(Ran::Refused(code))
}

/// An attempt ended in an error. True when it was given up: 15 minutes after the first one that did
/// (`app.share_attempt_failed`), and the sharer is told.
pub async fn attempt_failed(
    pool: &PgPool,
    version: VersionId,
    now: DateTime<Utc>,
) -> Result<bool, sqlx::Error> {
    let mut tx = pool.begin().await?;
    sqlx::query("select set_config('lock_timeout', '5s', true)")
        .execute(&mut *tx)
        .await?;
    let given_up = sqlx::query_scalar("select app.share_attempt_failed($1, $2)")
        .bind(version.as_uuid())
        .bind(now)
        .fetch_one(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(given_up)
}

/// A check, constraint or privilege of the database (not a lost connection, a deadlock or a full
/// disk, which the next run may well not meet).
fn refused_by_database(e: &sqlx::Error) -> bool {
    e.as_database_error()
        .and_then(|d| d.code())
        .is_some_and(|c| c == "P0001" || c == "42501" || c.starts_with("22") || c.starts_with("23"))
}

/// What one attempt came to.
enum Step {
    Shared(i32),
    Refused(&'static str),
    Wait,
}

/// The end of the 5 minutes, as the person who pressed.
async fn share_claimed(
    conn: &mut PgConnection,
    c: &Claimed,
    now: DateTime<Utc>,
) -> Result<Step, sqlx::Error> {
    if now - c.due_at > Duration::minutes(MAX_OVERDUE_MINUTES) {
        return Ok(Step::Refused("not_in_time"));
    }
    let (project, version) = (ProjectId(c.project_id), VersionId(c.version_id));
    let may: bool =
        sqlx::query_scalar("select app.can_have_work($1, $2, $3) and app.may_share_review($4)")
            .bind(c.project_id)
            .bind(c.asked_by)
            .bind(domain::planning::today_ist(now))
            .bind(c.version_id)
            .fetch_one(&mut *conn)
            .await?;
    if !may {
        return Ok(Step::Refused("not_allowed"));
    }
    // What only `version.share` may decide still needs it now.
    // QC is asked before anything is written: the share itself ends an open request (0049).
    let lead = holds_version_share(conn, project).await?;
    if qc_missing(conn, project, version).await? && !(lead && c.reason.is_some()) {
        return Ok(Step::Refused("qc_required"));
    }
    if crate::files::being_remade(conn, version).await? {
        return Ok(Step::Wait);
    }
    // First: the version does not change while its share waits (`app.guard_share_pending`).
    sqlx::query("delete from app.pending_shares where version_id = $1")
        .bind(c.version_id)
        .execute(&mut *conn)
        .await?;
    let discard = c.discard_drafts && lead;
    Ok(
        match share_with(conn, project, version, discard, UserId(c.asked_by), now).await? {
            Outcome::Done(number) => Step::Shared(number),
            Outcome::Refused(code) => Step::Refused(code),
            Outcome::NotFound => Step::Refused("not_allowed"),
        },
    )
}

/// Erasure of personal data: the reasons that wait (`db::privacy::FORGET_HOOKS`).
pub fn forget_person(c: &mut PgConnection, user: UserId, now: DateTime<Utc>) -> ConnFuture<'_, ()> {
    Box::pin(async move {
        sqlx::query("select app.share_forget_person($1, $2)")
            .bind(user.as_uuid())
            .bind(now)
            .execute(&mut *c)
            .await?;
        Ok(())
    })
}
