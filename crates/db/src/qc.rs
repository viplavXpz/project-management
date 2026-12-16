//! QC by a colleague (the team runs itself, slice 3): somebody asks a colleague to check a draft
//! before the client gets it, and the colleague says "passed" or "needs work". Studio only. What is
//! wrong is said in today's studio comments on the version (D9); there is no comment type of QC.
//!
//! Every write takes the project lock first. What ends a request without an answer (changed files,
//! a share, a deletion, an archived project, a checker who is gone) is done by the triggers of
//! migration 0049, whoever writes.

use std::collections::HashMap;

use chrono::{DateTime, NaiveDate, Utc};
use domain::ids::{ProjectId, QcRequestId, UserId, VersionId};
use domain::media::{VersionKind, can_edit_items};
use domain::qc::QcState;
use serde_json::json;
use sqlx::PgConnection;
use uuid::Uuid;

use crate::audit::record;
use crate::hand_over::{self, Colleague};
use crate::versions::{Outcome, audit_entry, lock_media_project};

/// The longest "what to look at".
pub const MAX_LOOK_AT_CHARS: usize = 300;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QcRow {
    pub id: QcRequestId,
    pub version: VersionId,
    pub state: QcState,
    pub asked_by: UserId,
    pub checker: UserId,
    pub look_at: Option<String>,
    pub asked_at: DateTime<Utc>,
    /// When it was answered, or ended without an answer.
    pub answered_at: Option<DateTime<Utc>>,
}

type Raw = (
    Uuid,
    Uuid,
    String,
    Uuid,
    Uuid,
    Option<String>,
    DateTime<Utc>,
    Option<DateTime<Utc>>,
);

const COLS: &str =
    "q.id, q.version_id, q.state, q.asked_by, q.checker_id, q.look_at, q.asked_at, q.answered_at";

fn row(r: Raw) -> Result<QcRow, sqlx::Error> {
    Ok(QcRow {
        id: QcRequestId(r.0),
        version: VersionId(r.1),
        state: QcState::parse(&r.2)
            .ok_or_else(|| sqlx::Error::Decode("unknown QC state".into()))?,
        asked_by: UserId(r.3),
        checker: UserId(r.4),
        look_at: r.5,
        asked_at: r.6,
        answered_at: r.7,
    })
}

/// The request that counts for each of `versions`: the latest, and one that was withdrawn only when
/// there is no other. Versions nobody asked about are left out. Changed files end a pass as well as
/// an open request, so beside a pass that stands a request that ended says nothing about the files
/// (the version was shared, say): the pass counts.
pub async fn current(
    conn: &mut PgConnection,
    versions: &[Uuid],
) -> Result<HashMap<Uuid, QcRow>, sqlx::Error> {
    let rows: Vec<Raw> = sqlx::query_as(&format!(
        "select distinct on (q.version_id) {COLS} from app.qc_requests q \
         where q.version_id = any($1) \
         order by q.version_id, q.state = 'withdrawn', \
                  q.state = 'reset' and exists (select 1 from app.qc_requests p \
                      where p.version_id = q.version_id and p.state = 'passed'), \
                  q.asked_at desc, q.id desc"
    ))
    .bind(versions)
    .fetch_all(conn)
    .await?;
    rows.into_iter().map(|r| Ok((r.1, row(r)?))).collect()
}

/// Whether the version's files as they are now passed QC, as far as the caller may see it.
pub async fn passed(conn: &mut PgConnection, version: VersionId) -> Result<bool, sqlx::Error> {
    let found = current(conn, &[version.as_uuid()]).await?;
    Ok(found.values().any(|q| q.state == QcState::Passed))
}

/// A draft somebody waits for the caller to check (My work).
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct CheckRow {
    pub request_id: Uuid,
    pub project_id: Uuid,
    pub project_code: String,
    pub project_name: String,
    pub milestone_name: String,
    pub version_id: Uuid,
    pub number: i32,
    pub asked_by: String,
    pub look_at: Option<String>,
    pub asked_at: DateTime<Utc>,
}

/// What waits for `me` to check, oldest first. Always the caller's own.
pub async fn mine(conn: &mut PgConnection, me: UserId) -> Result<Vec<CheckRow>, sqlx::Error> {
    sqlx::query_as(
        "select q.id as request_id, p.id as project_id, p.code as project_code, \
                p.name as project_name, m.name as milestone_name, v.id as version_id, v.number, \
                u.display_name as asked_by, q.look_at, q.asked_at \
         from app.qc_requests q \
         join app.versions v on v.id = q.version_id \
         join app.milestones m on m.id = v.milestone_id \
         join app.projects p on p.id = q.project_id and p.archived_at is null \
         join app.users u on u.id = q.asked_by \
         where q.checker_id = $1 and $1 = app.current_user_id() and q.state = 'asked' \
         order by q.asked_at, q.id",
    )
    .bind(me.as_uuid())
    .fetch_all(conn)
    .await
}

/// A draft that came back from QC and the client does not have (My work).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DraftRow {
    pub project_id: Uuid,
    pub project_code: String,
    pub project_name: String,
    pub milestone_id: Uuid,
    pub milestone_name: String,
    pub milestone_kind: String,
    pub version_id: Uuid,
    pub number: i32,
    /// The caller created it or uploaded a file to it.
    pub made_by_me: bool,
    pub may_share: bool,
    /// `NeedsWork` or `Passed`.
    pub qc: QcRow,
}

/// The newest draft of each milestone that needs work, or passed and is not shared, where `me` made
/// it or may share it; oldest answer first. Not while its share waits, and a pass on an internal
/// milestone leaves nothing to do. Four statements at most, however many there are. Always the
/// caller's own.
pub async fn my_drafts(conn: &mut PgConnection, me: UserId) -> Result<Vec<DraftRow>, sqlx::Error> {
    type Raw = (Uuid, String, String, Uuid, String, String, Uuid, i32, bool);
    let rows: Vec<Raw> = sqlx::query_as(
        "select p.id, p.code, p.name, m.id, m.name, m.kind, v.id, v.number, \
                v.created_by = $1 or exists ( \
                    select 1 from app.version_items vi join app.files f on f.id = vi.file_id \
                    where vi.version_id = v.id and f.uploaded_by = $1 \
                      and vi.carried_from_version_id is null) \
         from app.versions v \
         join app.milestones m on m.id = v.milestone_id and m.status <> 'done' \
         join app.projects p on p.id = v.project_id and p.archived_at is null \
         where $1 = app.current_user_id() and app.current_side() = 'studio' \
           and v.kind = 'review' and v.deleted_at is null and not v.ever_shared \
           and exists (select 1 from app.qc_requests q \
                       where q.version_id = v.id and q.state in ('needs_work', 'passed')) \
           and not exists (select 1 from app.pending_shares s where s.version_id = v.id) \
           and not exists (select 1 from app.versions n \
                           where n.milestone_id = v.milestone_id and n.kind = v.kind \
                             and n.deleted_at is null and n.number > v.number)",
    )
    .bind(me.as_uuid())
    .fetch_all(&mut *conn)
    .await?;
    let ids: Vec<Uuid> = rows.iter().map(|r| r.6).collect();
    let mut qc = current(conn, &ids).await?;
    let may_share = crate::share_queue::may_share_many(conn, &ids).await?;
    let mut out: Vec<DraftRow> = rows
        .into_iter()
        .filter_map(|r| {
            let qc = qc.remove(&r.6)?;
            let waits = match qc.state {
                QcState::NeedsWork => true,
                QcState::Passed => r.5 != "internal",
                _ => false,
            };
            let may_share = may_share.contains(&r.6);
            // UX 10.4: the colleague who passed someone else's draft is not told it is theirs to
            // share (the maker, or the Lead's Home, has it).
            let checked_it = qc.checker == me && !r.8;
            (waits && (r.8 || may_share) && !checked_it).then_some(DraftRow {
                project_id: r.0,
                project_code: r.1,
                project_name: r.2,
                milestone_id: r.3,
                milestone_name: r.4,
                milestone_kind: r.5,
                version_id: r.6,
                number: r.7,
                made_by_me: r.8,
                may_share,
                qc,
            })
        })
        .collect();
    out.sort_by_key(|d| (d.qc.answered_at, d.version_id));
    Ok(out)
}

/// Whose work a version is: its creator and everybody who uploaded one of its files. `None` when
/// the caller cannot see it, and for a final (the Lead's alone).
async fn makers(
    conn: &mut PgConnection,
    project: ProjectId,
    version: VersionId,
) -> Result<Option<Vec<UserId>>, sqlx::Error> {
    let found: Option<(Vec<Uuid>,)> = sqlx::query_as(
        "select array(select v.created_by union \
                      select f.uploaded_by from app.version_items vi \
                      join app.files f on f.id = vi.file_id where vi.version_id = v.id) \
         from app.versions v where v.id = $1 and v.project_id = $2 and v.kind = $3",
    )
    .bind(version.as_uuid())
    .bind(project.as_uuid())
    .bind(VersionKind::Review.key())
    .fetch_optional(conn)
    .await?;
    Ok(found.map(|(ids,)| ids.into_iter().map(UserId).collect()))
}

/// Those of `people` who can check: open a draft and write a studio comment on it.
async fn able(conn: &mut PgConnection, people: &[Uuid]) -> Result<Vec<Uuid>, sqlx::Error> {
    sqlx::query_scalar(
        "select m.user_id from app.studio_memberships m \
         join app.role_capabilities rc on rc.role_id = m.role_id \
          and rc.cap_key in ('project.view', 'version.view_internal', 'comment.create') \
         where m.user_id = any($1) group by m.user_id having count(distinct rc.cap_key) = 3",
    )
    .bind(people)
    .fetch_all(conn)
    .await
}

/// A person the caller may ask.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checker {
    pub person: Colleague,
    /// The last one used on the project, of those listed.
    pub checked_last: bool,
}

/// Who can be asked to check on `project` ([`hand_over::colleagues`], D7), without those whose work
/// `version` is. Who checked last on the project comes first, then as in the picker of Pass on.
/// `None` when the caller cannot see the version.
pub async fn colleagues(
    conn: &mut PgConnection,
    project: ProjectId,
    version: Option<VersionId>,
    today: NaiveDate,
) -> Result<Option<Vec<Checker>>, sqlx::Error> {
    let theirs = match version {
        None => vec![],
        Some(v) => match makers(conn, project, v).await? {
            None => return Ok(None),
            Some(m) => m,
        },
    };
    let people = hand_over::colleagues(conn, project, today).await?;
    let ids: Vec<Uuid> = people.iter().map(|c| c.user_id.as_uuid()).collect();
    let able = able(conn, &ids).await?;
    let mut people: Vec<Colleague> = people
        .into_iter()
        .filter(|c| !theirs.contains(&c.user_id) && able.contains(&c.user_id.as_uuid()))
        .collect();
    let ids: Vec<Uuid> = people.iter().map(|c| c.user_id.as_uuid()).collect();
    let last: Option<Uuid> = sqlx::query_scalar(
        "select checker_id from app.qc_requests \
         where project_id = $1 and checker_id = any($2) and state <> 'withdrawn' \
         order by asked_at desc, id desc limit 1",
    )
    .bind(project.as_uuid())
    .bind(&ids)
    .fetch_optional(conn)
    .await?;
    let is_last = |c: &Colleague| last == Some(c.user_id.as_uuid());
    people.sort_by_key(|c| !is_last(c));
    Ok(Some(
        people
            .into_iter()
            .map(|person| {
                let checked_last = is_last(&person);
                Checker {
                    person: Colleague {
                        suggested: person.suggested || checked_last,
                        ..person
                    },
                    checked_last,
                }
            })
            .collect(),
    ))
}

/// What the caller holds on the project.
#[derive(Debug, Clone, Copy)]
pub struct Powers {
    /// `version.upload`: enough on a version that is their own work.
    pub upload: bool,
    /// `version.share`: any version.
    pub share: bool,
}

/// Whether someone may ask for QC of a version, and take a request back; `theirs`: they are one of
/// its makers.
pub fn may_ask(powers: Powers, theirs: bool) -> bool {
    powers.share || (powers.upload && theirs)
}

/// Ask `checker` to check `version`. Someone from outside the project becomes a guest of it (D8).
/// Refusals: `project_archived`, `version_frozen`, `empty_version`, `files_not_ready` (one is still
/// being made ready, or on its way), `qc_open`, `own_work`, `not_available` (D7, or someone who
/// could not open it). The same request again (a retry) answers the open one and changes nothing.
/// The caller must roll back unless the answer is `Done`.
#[allow(clippy::too_many_arguments)]
pub async fn ask(
    conn: &mut PgConnection,
    project: ProjectId,
    version: VersionId,
    checker: UserId,
    look_at: Option<&str>,
    by: UserId,
    powers: Powers,
    now: DateTime<Utc>,
) -> Result<Outcome<QcRow>, sqlx::Error> {
    let Some(locked) = lock_media_project(conn, project).await? else {
        return Ok(Outcome::NotFound);
    };
    let now = crate::history::after_lock(conn, project, now).await?;
    let Some(makers) = makers(conn, project, version).await? else {
        return Ok(Outcome::NotFound);
    };
    if !may_ask(powers, makers.contains(&by)) {
        return Ok(Outcome::NotFound);
    }
    let open: Option<Raw> = sqlx::query_as(&format!(
        "select {COLS} from app.qc_requests q where q.version_id = $1 and q.state = 'asked'"
    ))
    .bind(version.as_uuid())
    .fetch_optional(&mut *conn)
    .await?;
    let open = open.map(row).transpose()?;
    if let Some(q) = open
        .as_ref()
        .filter(|q| (q.asked_by, q.checker, q.look_at.as_deref()) == (by, checker, look_at))
    {
        return Ok(Outcome::Done(q.clone()));
    }
    let Some(facts) = crate::versions::facts(conn, version).await? else {
        return Ok(Outcome::NotFound);
    };
    if let Err(code) = can_edit_items(&facts) {
        return Ok(Outcome::Refused(code));
    }
    if facts.items_total == 0 {
        return Ok(Outcome::Refused("empty_version"));
    }
    // A file on its way would end the request the moment it arrives.
    if facts.items_ready < facts.items_total
        || !crate::uploads::unfinished_for(conn, &[version.as_uuid()], now)
            .await?
            .is_empty()
    {
        return Ok(Outcome::Refused("files_not_ready"));
    }
    if open.is_some() {
        return Ok(Outcome::Refused("qc_open"));
    }
    if makers.contains(&checker) {
        return Ok(Outcome::Refused("own_work"));
    }
    if able(conn, &[checker.as_uuid()]).await?.is_empty()
        || checker == by
        || hand_over::ensure_guest(conn, project, checker, now)
            .await?
            .is_none()
    {
        return Ok(Outcome::Refused("not_available"));
    }
    let raw: Raw = sqlx::query_as(&format!(
        "insert into app.qc_requests as q \
         (id, studio_id, project_id, version_id, asked_by, checker_id, look_at, asked_at) \
         values ($1, $2, $3, $4, $5, $6, $7, $8) returning {COLS}"
    ))
    .bind(QcRequestId::new().as_uuid())
    .bind(locked.studio.as_uuid())
    .bind(project.as_uuid())
    .bind(version.as_uuid())
    .bind(by.as_uuid())
    .bind(checker.as_uuid())
    .bind(look_at)
    .bind(now)
    .fetch_one(&mut *conn)
    .await?;
    let asked = row(raw)?;
    log(conn, project, &asked, "qc.requested", None, by, now).await?;
    Ok(Outcome::Done(asked))
}

/// The audit entry of a request (and the source of its notices). Never the text of `look_at`.
async fn log(
    conn: &mut PgConnection,
    project: ProjectId,
    q: &QcRow,
    action: &'static str,
    before: Option<QcState>,
    by: UserId,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    record(
        conn,
        audit_entry(
            by,
            action,
            "qc_request",
            q.id.as_uuid(),
            json!({
                "project": project,
                "version": q.version,
                "checker": q.checker,
                "before": { "state": before },
                "after": { "state": q.state },
            }),
            now,
        ),
    )
    .await
}

/// A request as it is now, under the project lock.
async fn get(
    conn: &mut PgConnection,
    project: ProjectId,
    version: VersionId,
    id: QcRequestId,
) -> Result<Option<QcRow>, sqlx::Error> {
    let found: Option<Raw> = sqlx::query_as(&format!(
        "select {COLS} from app.qc_requests q \
         where q.id = $1 and q.version_id = $2 and q.project_id = $3"
    ))
    .bind(id.as_uuid())
    .bind(version.as_uuid())
    .bind(project.as_uuid())
    .fetch_optional(conn)
    .await?;
    found.map(row).transpose()
}

/// Close an open request, log it, and end the access of a checker who was there for it alone.
/// `None` when something else ended it.
async fn close(
    conn: &mut PgConnection,
    project: ProjectId,
    q: &QcRow,
    (state, action): (QcState, &'static str),
    by: UserId,
    now: DateTime<Utc>,
) -> Result<Option<QcRow>, sqlx::Error> {
    let done: Option<Raw> = sqlx::query_as(&format!(
        "update app.qc_requests q set state = $2, answered_at = $3 \
         where q.id = $1 and q.state = 'asked' returning {COLS}"
    ))
    .bind(q.id.as_uuid())
    .bind(state.as_str())
    .bind(now)
    .fetch_optional(&mut *conn)
    .await?;
    let Some(done) = done.map(row).transpose()? else {
        return Ok(None);
    };
    log(conn, project, &done, action, Some(q.state), by, now).await?;
    hand_over::end_guest_after_undo(conn, project, q.checker, now).await?;
    Ok(Some(done))
}

/// The checker's answer. Refusals: `project_archived`, `qc_changed` (the files changed, it was
/// taken back, or answered the other way), `files_not_ready` (one is being made again) and `comment_needed` ("needs work" without a studio
/// comment of theirs on the version since they were asked). The same answer again changes nothing.
/// `NotFound` for everybody but the checker.
pub async fn answer(
    conn: &mut PgConnection,
    project: ProjectId,
    version: VersionId,
    id: QcRequestId,
    pass: bool,
    by: UserId,
    now: DateTime<Utc>,
) -> Result<Outcome<QcRow>, sqlx::Error> {
    let Some(locked) = lock_media_project(conn, project).await? else {
        return Ok(Outcome::NotFound);
    };
    let now = crate::history::after_lock(conn, project, now).await?;
    let Some(q) = get(conn, project, version, id)
        .await?
        .filter(|q| q.checker == by)
    else {
        return Ok(Outcome::NotFound);
    };
    let state = if pass {
        QcState::Passed
    } else {
        QcState::NeedsWork
    };
    if q.state == state {
        return Ok(Outcome::Done(q));
    }
    if locked.archived {
        return Ok(Outcome::Refused("project_archived"));
    }
    if q.state != QcState::Asked {
        return Ok(Outcome::Refused("qc_changed"));
    }
    // The checker looks at the old picture: the answer would be about another one.
    if crate::files::being_remade(conn, version).await? {
        return Ok(Outcome::Refused("files_not_ready"));
    }
    if !pass {
        let said: bool = sqlx::query_scalar(
            "select exists (select 1 from app.comments \
               where version_id = $1 and author_id = $2 and side = 'studio' \
                 and deleted_at is null and created_at >= $3)",
        )
        .bind(version.as_uuid())
        .bind(by.as_uuid())
        .bind(q.asked_at)
        .fetch_one(&mut *conn)
        .await?;
        if !said {
            return Ok(Outcome::Refused("comment_needed"));
        }
    }
    Ok(
        match close(conn, project, &q, (state, "qc.answered"), by, now).await? {
            Some(done) => Outcome::Done(done),
            None => Outcome::Refused("qc_changed"),
        },
    )
}

/// Take a request back: whoever may ask for it. Refusals: `project_archived`, `qc_changed` (it was
/// answered, or ended). Again changes nothing.
pub async fn withdraw(
    conn: &mut PgConnection,
    project: ProjectId,
    version: VersionId,
    id: QcRequestId,
    by: UserId,
    powers: Powers,
    now: DateTime<Utc>,
) -> Result<Outcome<QcRow>, sqlx::Error> {
    let Some(locked) = lock_media_project(conn, project).await? else {
        return Ok(Outcome::NotFound);
    };
    let now = crate::history::after_lock(conn, project, now).await?;
    let makers = makers(conn, project, version).await?;
    let Some(q) = get(conn, project, version, id).await? else {
        return Ok(Outcome::NotFound);
    };
    if !makers.is_some_and(|m| may_ask(powers, m.contains(&by))) {
        return Ok(Outcome::NotFound);
    }
    if q.state == QcState::Withdrawn {
        return Ok(Outcome::Done(q));
    }
    if locked.archived {
        return Ok(Outcome::Refused("project_archived"));
    }
    let end = (QcState::Withdrawn, "qc.withdrawn");
    Ok(match close(conn, project, &q, end, by, now).await? {
        Some(done) => Outcome::Done(done),
        None => Outcome::Refused("qc_changed"),
    })
}
