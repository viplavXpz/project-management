//! Personal data (Plan 8 H5, D11–D13) and an Admin's deletion of an archived project's media
//! (D15). Everything here runs inside `db::tx::with_user` for the acting Admin.
//!
//! - [`export_person`]: one JSON object with a section per kind of data held about a person,
//!   built by the functions in [`SECTIONS`] (Plan 7 appends its notifications section, C7-3).
//! - [`erase`]: erasure as anonymisation (owner answer Q2). The person is deactivated (the
//!   existing path), then `app.privacy_erase_user` removes the name, contacts and sign-in state,
//!   rewrites the history's copies of the name and scrubs contact values from audit data, and
//!   replaces each chosen agreement note with [`REDACTED_NOTE`]. Every function in
//!   [`FORGET_HOOKS`] runs in the same transaction, just before the anonymisation (Plan 7's
//!   `forget_person`, C7-3). Comments,
//!   decisions and history stay, under "Former client member" / "Former studio member".
//! - [`delete_project_media`] / [`restore_project_media`]: one batch per deletion, undone while
//!   none of its files has been queued for purge (30 days after the deletion).
//!
//! Nothing here logs: personal data never reaches a log line (D14).

use std::future::Future;
use std::pin::Pin;

use chrono::{DateTime, NaiveDate, Utc};
use domain::ids::{OnBehalfId, ProjectId, UserId};
use serde_json::{Map, Value, json};
use sqlx::{PgConnection, Row};
use uuid::Uuid;

use crate::audit::{AuditEntry, record};

/// What replaces a redacted note; `{date}` is the IST day of the erasure ("2 Dec 2026"). The
/// database computes it (`app.privacy_redaction_text`), so no caller chooses the text.
pub const REDACTED_NOTE: &str = "[Removed at the person's request on {date}]";
/// The name an erased client person is shown under.
pub const FORMER_CLIENT: &str = "Former client member";
/// The name an erased studio person is shown under.
pub const FORMER_STUDIO: &str = "Former studio member";
/// The reason logged for an export (an access request needs no other words).
pub const EXPORT_REASON: &str = "Personal data export";

/// [`REDACTED_NOTE`] for an instant.
pub fn redacted_note(at: DateTime<Utc>) -> String {
    let day = at.with_timezone(&domain::clock::studio_tz()).date_naive();
    REDACTED_NOTE.replace("{date}", &day.format("%-d %b %Y").to_string())
}

/// A boxed future borrowing the connection (sections and hooks are plain `fn`s so other
/// modules can append them to the static lists).
pub type ConnFuture<'c, T> = Pin<Box<dyn Future<Output = Result<T, sqlx::Error>> + Send + 'c>>;

/// One export section: its name and its value (usually an array).
pub type SectionFn =
    for<'c> fn(&'c mut PgConnection, UserId) -> ConnFuture<'c, (&'static str, Value)>;

/// Something another plan forgets about an erased person, in the erasure's transaction.
pub type ForgetFn = for<'c> fn(&'c mut PgConnection, UserId, DateTime<Utc>) -> ConnFuture<'c, ()>;

/// The export's sections, in order. Append-only (`// Plan N:` comment per added line).
pub static SECTIONS: &[SectionFn] = &[
    profile,
    studio_membership,
    project_memberships,
    invitations,
    sessions,
    comments_authored,
    plan_questions_asked,
    // The team runs itself (0049).
    qc_requests,
    decisions_in_portal,
    hand_over_reasons,
    share_reasons,
    notes_mentioning,
    audit_as_actor,
    downloads,
    // Plan 7 (C7-3): notifications.
    crate::notify::export_person,
];

/// Run by [`erase`] after the deactivation and before the anonymisation (the person's email and
/// phone are still readable), in the same transaction. Append-only.
pub static FORGET_HOOKS: &[ForgetFn] = &[
    // Plan 7 (C7-3): preferences, deliveries and notices go; the WhatsApp opt-out tombstone
    // stays.
    crate::notify::forget_person,
    // The reasons of shares that wait (migration 0050).
    crate::share_queue::forget_person,
];

fn iso(t: DateTime<Utc>) -> String {
    t.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

fn rows_to_array(rows: Vec<Value>) -> Value {
    Value::Array(rows)
}

fn profile(c: &mut PgConnection, user: UserId) -> ConnFuture<'_, (&'static str, Value)> {
    Box::pin(async move {
        let row = sqlx::query(
            "select display_name, email::text as email, phone, side, status, created_at, \
                    last_active_at, deactivated_at, google_sub is not null as google_bound \
             from app.users where id = $1",
        )
        .bind(user.as_uuid())
        .fetch_one(&mut *c)
        .await?;
        Ok((
            "profile",
            json!({
                "name": row.try_get::<String, _>("display_name")?,
                "email": row.try_get::<Option<String>, _>("email")?,
                "phone": row.try_get::<Option<String>, _>("phone")?,
                "side": row.try_get::<String, _>("side")?,
                "status": row.try_get::<String, _>("status")?,
                "created_at": iso(row.try_get("created_at")?),
                "last_active_at": row.try_get::<Option<DateTime<Utc>>, _>("last_active_at")?.map(iso),
                "deactivated_at": row.try_get::<Option<DateTime<Utc>>, _>("deactivated_at")?.map(iso),
                "google_sign_in": row.try_get::<bool, _>("google_bound")?,
            }),
        ))
    })
}

fn studio_membership(c: &mut PgConnection, user: UserId) -> ConnFuture<'_, (&'static str, Value)> {
    Box::pin(async move {
        let row = sqlx::query(
            "select r.name, m.is_freelancer, m.access_ends_on, m.created_at \
             from app.studio_memberships m join app.roles r on r.id = m.role_id \
             where m.user_id = $1",
        )
        .bind(user.as_uuid())
        .fetch_optional(&mut *c)
        .await?;
        let value = match row {
            None => Value::Null,
            Some(r) => json!({
                "role": r.try_get::<String, _>("name")?,
                "freelancer": r.try_get::<bool, _>("is_freelancer")?,
                "access_ends_on": r.try_get::<Option<NaiveDate>, _>("access_ends_on")?,
                "since": iso(r.try_get("created_at")?),
            }),
        };
        Ok(("studio_membership", value))
    })
}

fn project_memberships(
    c: &mut PgConnection,
    user: UserId,
) -> ConnFuture<'_, (&'static str, Value)> {
    Box::pin(async move {
        let rows = sqlx::query(
            "select p.code, p.name, r.name as role, pm.status, pm.created_at \
             from app.project_members pm \
             join app.projects p on p.id = pm.project_id \
             left join app.roles r on r.id = pm.role_id \
             where pm.user_id = $1 order by pm.created_at, p.code",
        )
        .bind(user.as_uuid())
        .fetch_all(&mut *c)
        .await?;
        let out = rows
            .iter()
            .map(|r| {
                Ok(json!({
                    "project_code": r.try_get::<String, _>("code")?,
                    "project_name": r.try_get::<String, _>("name")?,
                    "role": r.try_get::<Option<String>, _>("role")?,
                    "status": r.try_get::<String, _>("status")?,
                    "since": iso(r.try_get("created_at")?),
                }))
            })
            .collect::<Result<Vec<_>, sqlx::Error>>()?;
        Ok(("project_memberships", rows_to_array(out)))
    })
}

fn invitations(c: &mut PgConnection, user: UserId) -> ConnFuture<'_, (&'static str, Value)> {
    Box::pin(async move {
        let rows = sqlx::query(
            "select i.side, i.identifier, p.code, i.created_at, i.expires_at, i.accepted_at, \
                    i.revoked_at \
             from app.invitations i left join app.projects p on p.id = i.project_id \
             where i.user_id = $1 order by i.created_at",
        )
        .bind(user.as_uuid())
        .fetch_all(&mut *c)
        .await?;
        let out = rows
            .iter()
            .map(|r| {
                Ok(json!({
                    "side": r.try_get::<String, _>("side")?,
                    "sent_to": r.try_get::<String, _>("identifier")?,
                    "project_code": r.try_get::<Option<String>, _>("code")?,
                    "sent_at": iso(r.try_get("created_at")?),
                    "expires_at": iso(r.try_get("expires_at")?),
                    "accepted_at": r.try_get::<Option<DateTime<Utc>>, _>("accepted_at")?.map(iso),
                    "withdrawn_at": r.try_get::<Option<DateTime<Utc>>, _>("revoked_at")?.map(iso),
                }))
            })
            .collect::<Result<Vec<_>, sqlx::Error>>()?;
        Ok(("invitations", rows_to_array(out)))
    })
}

fn sessions(c: &mut PgConnection, user: UserId) -> ConnFuture<'_, (&'static str, Value)> {
    Box::pin(async move {
        let row = sqlx::query("select sessions, last_seen_at from app.privacy_session_summary($1)")
            .bind(user.as_uuid())
            .fetch_one(&mut *c)
            .await?;
        Ok((
            "sessions",
            json!({
                "signed_in_sessions": row.try_get::<i32, _>("sessions")?,
                "last_seen_at": row.try_get::<Option<DateTime<Utc>>, _>("last_seen_at")?.map(iso),
            }),
        ))
    })
}

fn comments_authored(c: &mut PgConnection, user: UserId) -> ConnFuture<'_, (&'static str, Value)> {
    Box::pin(async move {
        let rows = sqlx::query(
            "select p.code, v.number, v.client_number, cm.created_at, cm.body, \
                    cm.deleted_at is not null as deleted \
             from app.comments cm \
             join app.projects p on p.id = cm.project_id \
             join app.versions v on v.id = cm.version_id \
             where cm.author_id = $1 order by cm.created_at, cm.id",
        )
        .bind(user.as_uuid())
        .fetch_all(&mut *c)
        .await?;
        let out = rows
            .iter()
            .map(|r| {
                Ok(json!({
                    "project_code": r.try_get::<String, _>("code")?,
                    "version": r.try_get::<Option<i32>, _>("client_number")?
                        .unwrap_or(r.try_get::<i32, _>("number")?),
                    "created_at": iso(r.try_get("created_at")?),
                    "body": r.try_get::<String, _>("body")?,
                    "deleted": r.try_get::<bool, _>("deleted")?,
                }))
            })
            .collect::<Result<Vec<_>, sqlx::Error>>()?;
        Ok(("comments_authored", rows_to_array(out)))
    })
}

fn plan_questions_asked(
    c: &mut PgConnection,
    user: UserId,
) -> ConnFuture<'_, (&'static str, Value)> {
    Box::pin(async move {
        let rows = sqlx::query(
            "select p.code, q.asked_at, q.body from app.plan_questions q \
             join app.projects p on p.id = q.project_id \
             where q.asked_by = $1 order by q.asked_at, q.id",
        )
        .bind(user.as_uuid())
        .fetch_all(&mut *c)
        .await?;
        let out = rows
            .iter()
            .map(|r| {
                Ok(json!({
                    "project_code": r.try_get::<String, _>("code")?,
                    "asked_at": iso(r.try_get("asked_at")?),
                    "text": r.try_get::<String, _>("body")?,
                }))
            })
            .collect::<Result<Vec<_>, sqlx::Error>>()?;
        Ok(("plan_questions_asked", rows_to_array(out)))
    })
}

/// Drafts they asked a colleague to check, with what to look at, and drafts they were asked to
/// check (what to look at is the other person's text).
fn qc_requests(c: &mut PgConnection, user: UserId) -> ConnFuture<'_, (&'static str, Value)> {
    Box::pin(async move {
        let rows = sqlx::query(
            "select p.code, v.number, q.asked_by = $1 as mine, q.state, q.asked_at, \
                    q.answered_at, case when q.asked_by = $1 then q.look_at end as look_at \
             from app.qc_requests q join app.projects p on p.id = q.project_id \
             left join app.versions v on v.id = q.version_id \
             where $1 in (q.asked_by, q.checker_id) order by q.asked_at, q.id",
        )
        .bind(user.as_uuid())
        .fetch_all(&mut *c)
        .await?;
        let out = rows
            .iter()
            .map(|r| {
                Ok(json!({
                    "project_code": r.try_get::<String, _>("code")?,
                    "version": r.try_get::<Option<i32>, _>("number")?,
                    "as": if r.try_get::<bool, _>("mine")? { "asked" } else { "checker" },
                    "state": r.try_get::<String, _>("state")?,
                    "asked_at": iso(r.try_get("asked_at")?),
                    "answered_at": r.try_get::<Option<DateTime<Utc>>, _>("answered_at")?.map(iso),
                    "look_at": r.try_get::<Option<String>, _>("look_at")?,
                }))
            })
            .collect::<Result<Vec<_>, sqlx::Error>>()?;
        Ok(("qc_requests", rows_to_array(out)))
    })
}

fn decisions_in_portal(
    c: &mut PgConnection,
    user: UserId,
) -> ConnFuture<'_, (&'static str, Value)> {
    Box::pin(async move {
        let rows = sqlx::query(
            "select p.code, h.kind, h.at, h.happened_on \
             from app.project_history h join app.projects p on p.id = h.project_id \
             where h.actor_id = $1 and h.on_behalf_id is null order by h.at, h.id",
        )
        .bind(user.as_uuid())
        .fetch_all(&mut *c)
        .await?;
        let out = rows
            .iter()
            .map(|r| {
                Ok(json!({
                    "project_code": r.try_get::<String, _>("code")?,
                    "decision": r.try_get::<String, _>("kind")?,
                    "at": iso(r.try_get("at")?),
                    "day": r.try_get::<NaiveDate, _>("happened_on")?,
                }))
            })
            .collect::<Result<Vec<_>, sqlx::Error>>()?;
        Ok(("decisions_in_portal", rows_to_array(out)))
    })
}

/// Why they passed comments on to a colleague: what they wrote, and when.
fn hand_over_reasons(c: &mut PgConnection, user: UserId) -> ConnFuture<'_, (&'static str, Value)> {
    reasons(
        c,
        user,
        ["hand_over_reasons", "comments.handed_over", "reason"],
    )
}

/// Why they shared a version without QC, where the project wants one.
fn share_reasons(c: &mut PgConnection, user: UserId) -> ConnFuture<'_, (&'static str, Value)> {
    let what = [
        "share_reasons",
        "version.share_requested",
        "without_qc_reason",
    ];
    reasons(c, user, what)
}

/// The export's `section`: the text under `key` of the person's own `action` entries.
fn reasons<'c>(
    c: &'c mut PgConnection,
    user: UserId,
    [section, action, key]: [&'static str; 3],
) -> ConnFuture<'c, (&'static str, Value)> {
    Box::pin(async move {
        let rows = sqlx::query(
            "select p.code, a.at, a.data ->> $3 as reason from app.audit_events a \
             join app.projects p on p.id = a.project_id \
             where a.actor_user_id = $1 and a.action = $2 \
               and a.data ->> $3 is not null order by a.at, a.id",
        )
        .bind(user.as_uuid())
        .bind(action)
        .bind(key)
        .fetch_all(&mut *c)
        .await?;
        let out = rows
            .iter()
            .map(|r| {
                Ok(json!({
                    "project_code": r.try_get::<String, _>("code")?,
                    "at": iso(r.try_get("at")?),
                    "text": r.try_get::<String, _>("reason")?,
                }))
            })
            .collect::<Result<Vec<_>, sqlx::Error>>()?;
        Ok((section, rows_to_array(out)))
    })
}

/// An agreement note on one of the person's projects (candidates for redaction).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoteCandidate {
    pub id: OnBehalfId,
    pub project_code: String,
    pub project_name: String,
    pub agreed_on: NaiveDate,
    pub recorded_at: DateTime<Utc>,
    pub note: String,
    /// The note contains the person's name, email or phone (case-insensitive).
    pub mentions: bool,
    /// Already replaced by a redaction.
    pub redacted: bool,
}

/// Every agreement note on the person's projects (any membership, or recorded by them), the
/// ones mentioning them first, newest first within each group.
pub async fn note_candidates(
    conn: &mut PgConnection,
    user: UserId,
) -> Result<Vec<NoteCandidate>, sqlx::Error> {
    let rows = sqlx::query(
        "with me as (select display_name, email::text as email, phone from app.users where id = $1), \
              needles as ( \
                 select lower(n) as n from me, \
                 lateral unnest(array[me.display_name, me.email, me.phone, ltrim(me.phone, '+')]) n \
                 where n is not null and char_length(n) >= 3) \
         select r.id, p.code, p.name, r.agreed_on, r.recorded_at, r.note, \
                exists (select 1 from needles where strpos(lower(r.note), needles.n) > 0) as mentions, \
                r.note like '[Removed at the person''s request on %]' as redacted \
         from app.on_behalf_records r join app.projects p on p.id = r.project_id \
         where r.recorded_by = $1 \
            or exists (select 1 from app.project_members pm \
                       where pm.project_id = r.project_id and pm.user_id = $1) \
         order by mentions desc, r.recorded_at desc, r.id",
    )
    .bind(user.as_uuid())
    .fetch_all(conn)
    .await?;
    rows.iter()
        .map(|r| {
            Ok(NoteCandidate {
                id: OnBehalfId(r.try_get("id")?),
                project_code: r.try_get("code")?,
                project_name: r.try_get("name")?,
                agreed_on: r.try_get("agreed_on")?,
                recorded_at: r.try_get("recorded_at")?,
                note: r.try_get("note")?,
                mentions: r.try_get("mentions")?,
                redacted: r.try_get("redacted")?,
            })
        })
        .collect()
}

fn notes_mentioning(c: &mut PgConnection, user: UserId) -> ConnFuture<'_, (&'static str, Value)> {
    Box::pin(async move {
        let out: Vec<Value> = note_candidates(&mut *c, user)
            .await?
            .into_iter()
            .filter(|n| n.mentions)
            .map(|n| {
                json!({
                    "record_id": n.id,
                    "project_code": n.project_code,
                    "agreed_on": n.agreed_on,
                    "recorded_at": iso(n.recorded_at),
                    "note": n.note,
                })
            })
            .collect();
        Ok(("notes_mentioning", rows_to_array(out)))
    })
}

fn audit_as_actor(c: &mut PgConnection, user: UserId) -> ConnFuture<'_, (&'static str, Value)> {
    Box::pin(async move {
        let rows = sqlx::query(
            "select action, at, target_type from app.audit_events \
             where actor_user_id = $1 order by at, id",
        )
        .bind(user.as_uuid())
        .fetch_all(&mut *c)
        .await?;
        let out = rows
            .iter()
            .map(|r| {
                Ok(json!({
                    "action": r.try_get::<String, _>("action")?,
                    "at": iso(r.try_get("at")?),
                    "target_type": r.try_get::<String, _>("target_type")?,
                }))
            })
            .collect::<Result<Vec<_>, sqlx::Error>>()?;
        Ok(("audit_as_actor", rows_to_array(out)))
    })
}

fn downloads(c: &mut PgConnection, user: UserId) -> ConnFuture<'_, (&'static str, Value)> {
    Box::pin(async move {
        let rows = sqlx::query(
            "select a.at, f.original_name, p.code \
             from app.audit_events a \
             left join app.files_including_deleted f on f.id::text = a.data ->> 'file_id' \
             left join app.projects p on p.id = f.project_id \
             where a.actor_user_id = $1 and a.action = 'file.downloaded' order by a.at, a.id",
        )
        .bind(user.as_uuid())
        .fetch_all(&mut *c)
        .await?;
        let out = rows
            .iter()
            .map(|r| {
                Ok(json!({
                    "at": iso(r.try_get("at")?),
                    "file": r.try_get::<Option<String>, _>("original_name")?,
                    "project_code": r.try_get::<Option<String>, _>("code")?,
                }))
            })
            .collect::<Result<Vec<_>, sqlx::Error>>()?;
        Ok(("downloads", rows_to_array(out)))
    })
}

/// The person's data, one key per section of [`SECTIONS`] in order, or `None` when the caller
/// cannot see the person. Logs an `export` request (no content); the caller audits
/// `privacy.exported` with [`section_counts`].
pub async fn export_person(
    conn: &mut PgConnection,
    user: UserId,
) -> Result<Option<Value>, sqlx::Error> {
    let known: bool = sqlx::query_scalar("select exists (select 1 from app.users where id = $1)")
        .bind(user.as_uuid())
        .fetch_one(&mut *conn)
        .await?;
    if !known {
        return Ok(None);
    }
    let mut out = Map::new();
    for section in SECTIONS {
        let (name, value) = section(&mut *conn, user).await?;
        out.insert(name.to_string(), value);
    }
    Ok(Some(Value::Object(out)))
}

/// Log an export of `user`'s data in the privacy ledger (ids only).
pub async fn log_export(
    conn: &mut PgConnection,
    user: UserId,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    sqlx::query("select app.privacy_log_export($1, $2, $3)")
        .bind(user.as_uuid())
        .bind(now)
        .bind(EXPORT_REASON)
        .execute(conn)
        .await?;
    Ok(())
}

/// How many entries each section of an export holds (arrays: their length; objects: 1; null:
/// 0). What the audit entry carries instead of the content.
pub fn section_counts(export: &Value) -> Value {
    let mut out = Map::new();
    if let Some(o) = export.as_object() {
        for (k, v) in o {
            let n = match v {
                Value::Array(a) => a.len(),
                Value::Null => 0,
                _ => 1,
            };
            out.insert(k.clone(), json!(n));
        }
    }
    Value::Object(out)
}

/// What an Admin sees about a person before exporting or erasing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PersonSummary {
    pub id: UserId,
    pub display_name: String,
    pub side: domain::principal::Side,
    pub status: String,
    pub erased_at: Option<DateTime<Utc>>,
    pub role_id: Option<domain::ids::RoleId>,
}

/// The person as the caller sees them, or `None`.
pub async fn person(
    conn: &mut PgConnection,
    user: UserId,
) -> Result<Option<PersonSummary>, sqlx::Error> {
    let row = sqlx::query(
        "select u.id, u.display_name, u.side, u.status, u.erased_at, m.role_id \
         from app.users u left join app.studio_memberships m on m.user_id = u.id \
         where u.id = $1",
    )
    .bind(user.as_uuid())
    .fetch_optional(conn)
    .await?;
    let Some(r) = row else { return Ok(None) };
    let side: String = r.try_get("side")?;
    Ok(Some(PersonSummary {
        id: UserId(r.try_get("id")?),
        display_name: r.try_get("display_name")?,
        side: crate::users::parse_side(&side).ok_or_else(|| sqlx::Error::ColumnDecode {
            index: "side".into(),
            source: format!("unknown side {side:?}").into(),
        })?,
        status: r.try_get("status")?,
        erased_at: r.try_get("erased_at")?,
        role_id: r
            .try_get::<Option<Uuid>, _>("role_id")?
            .map(domain::ids::RoleId),
    }))
}

/// An erasure request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EraseInput {
    pub user: UserId,
    /// Must equal the person's display name (trimmed), so nobody erases the wrong person.
    pub confirm_name: String,
    /// Why (1–300 characters, without the person's name or contacts): kept in the ledger.
    pub reason: String,
    /// Agreement notes to redact; each must be on one of the person's projects.
    pub redact: Vec<OnBehalfId>,
}

/// What became of an erasure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EraseOutcome {
    Erased {
        redacted: usize,
    },
    NotFound,
    /// `cannot_erase_self | last_admin | confirm_mismatch | not_on_their_projects |
    /// already_erased | invalid_reason | reason_has_personal_data`.
    Refused(&'static str),
}

/// Erase `input.user` (see the module docs) at `now`, by the context user `by`. The capability
/// check (`users.manage`) and "not beyond the actor's own role" are the caller's; the database
/// re-checks the capability.
pub async fn erase(
    conn: &mut PgConnection,
    by: UserId,
    input: &EraseInput,
    now: DateTime<Utc>,
) -> Result<EraseOutcome, sqlx::Error> {
    crate::roles::lock_admin_set(conn).await?;
    // Projects before the person's row, like every other writer.
    crate::users::lock_projects_of(conn, input.user).await?;
    let row = sqlx::query(
        "select display_name, email::text as email, phone, erased_at from app.users where id = $1 for update",
    )
    .bind(input.user.as_uuid())
    .fetch_optional(&mut *conn)
    .await?;
    let Some(row) = row else {
        return Ok(EraseOutcome::NotFound);
    };
    let name: String = row.try_get("display_name")?;
    let email: Option<String> = row.try_get("email")?;
    let phone: Option<String> = row.try_get("phone")?;
    let erased: Option<DateTime<Utc>> = row.try_get("erased_at")?;
    if input.user == by {
        return Ok(EraseOutcome::Refused("cannot_erase_self"));
    }
    if erased.is_some() {
        return Ok(EraseOutcome::Refused("already_erased"));
    }
    if input.confirm_name.trim() != name.trim() {
        return Ok(EraseOutcome::Refused("confirm_mismatch"));
    }
    let reason = input.reason.trim();
    if reason.is_empty() || reason.chars().count() > 300 || reason.contains('\0') {
        return Ok(EraseOutcome::Refused("invalid_reason"));
    }
    if mentions_person(reason, &name, email.as_deref(), phone.as_deref()) {
        return Ok(EraseOutcome::Refused("reason_has_personal_data"));
    }
    let mut redact: Vec<Uuid> = input.redact.iter().map(|r| r.as_uuid()).collect();
    redact.sort();
    redact.dedup();
    for record in &redact {
        let theirs: bool = sqlx::query_scalar("select app.privacy_note_is_theirs($1, $2)")
            .bind(record)
            .bind(input.user.as_uuid())
            .fetch_one(&mut *conn)
            .await?;
        if !theirs {
            return Ok(EraseOutcome::Refused("not_on_their_projects"));
        }
    }
    let admins_before = crate::roles::count_effective_admins(conn, None).await?;
    let remaining = crate::roles::count_effective_admins(conn, Some(input.user)).await?;
    if admins_before > 0 && remaining == 0 {
        return Ok(EraseOutcome::Refused("last_admin"));
    }

    // Deactivate through the existing path (audited, sessions end, assignments go), then
    // anonymise and redact in the database.
    crate::users::deactivate(conn, input.user, now).await?;
    // Before the anonymisation: Plan 7's hook still reads the phone for its opt-out tombstone.
    for hook in FORGET_HOOKS {
        hook(&mut *conn, input.user, now).await?;
    }
    let redacted: i32 = sqlx::query_scalar("select app.privacy_erase_user($1, $2, $3, $4)")
        .bind(input.user.as_uuid())
        .bind(now)
        .bind(reason)
        .bind(&redact)
        .fetch_one(&mut *conn)
        .await?;
    for record_id in &redact {
        record(
            conn,
            AuditEntry {
                actor: Some(by),
                preview_of: None,
                action: "privacy.note_redacted",
                target_type: "on_behalf_record",
                target_id: Some(*record_id),
                data: json!({}),
                at: now,
            },
        )
        .await?;
    }
    record(
        conn,
        AuditEntry {
            actor: Some(by),
            preview_of: None,
            action: "privacy.erased",
            target_type: "user",
            target_id: Some(input.user.as_uuid()),
            data: json!({ "redacted": redact }),
            at: now,
        },
    )
    .await?;
    Ok(EraseOutcome::Erased {
        redacted: usize::try_from(redacted).unwrap_or(0),
    })
}

/// What became of a single-note redaction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RedactOutcome {
    Redacted,
    NotFound,
    /// `invalid_reason | reason_has_personal_data | not_on_their_projects | already_redacted`.
    Refused(&'static str),
}

/// Replace one agreement note `record` on a project of `user` with [`REDACTED_NOTE`] at `now`,
/// on its own (gate C-12): a person's request without an erasure, or a note found after their
/// erasure. Logged in the privacy ledger as `note_redaction` (so a restore replays it), audited
/// `privacy.note_redacted {person}`, and the live exports of the note's project are dropped
/// (S-4). The capability check (`users.manage`) is the caller's; the database re-checks it.
pub async fn redact_note(
    conn: &mut PgConnection,
    by: UserId,
    user: UserId,
    record_id: OnBehalfId,
    reason: &str,
    now: DateTime<Utc>,
) -> Result<RedactOutcome, sqlx::Error> {
    let row = sqlx::query(
        "select display_name, email::text as email, phone from app.users where id = $1",
    )
    .bind(user.as_uuid())
    .fetch_optional(&mut *conn)
    .await?;
    let Some(row) = row else {
        return Ok(RedactOutcome::NotFound);
    };
    let name: String = row.try_get("display_name")?;
    let email: Option<String> = row.try_get("email")?;
    let phone: Option<String> = row.try_get("phone")?;
    let reason = reason.trim();
    if reason.is_empty() || reason.chars().count() > 300 || reason.contains('\0') {
        return Ok(RedactOutcome::Refused("invalid_reason"));
    }
    if mentions_person(reason, &name, email.as_deref(), phone.as_deref()) {
        return Ok(RedactOutcome::Refused("reason_has_personal_data"));
    }
    // A note that does not exist is "not found", not "not on their projects" (PERM-4).
    let note_exists: bool =
        sqlx::query_scalar("select exists (select 1 from app.on_behalf_records where id = $1)")
            .bind(record_id.as_uuid())
            .fetch_one(&mut *conn)
            .await?;
    if !note_exists {
        return Ok(RedactOutcome::NotFound);
    }
    let theirs: bool = sqlx::query_scalar("select app.privacy_note_is_theirs($1, $2)")
        .bind(record_id.as_uuid())
        .bind(user.as_uuid())
        .fetch_one(&mut *conn)
        .await?;
    if !theirs {
        return Ok(RedactOutcome::Refused("not_on_their_projects"));
    }
    let current: Option<String> =
        sqlx::query_scalar("select note from app.on_behalf_records where id = $1")
            .bind(record_id.as_uuid())
            .fetch_optional(&mut *conn)
            .await?;
    if current.as_deref().is_some_and(is_redacted) {
        return Ok(RedactOutcome::Refused("already_redacted"));
    }
    sqlx::query("select app.privacy_redact_note($1, $2, $3, $4)")
        .bind(user.as_uuid())
        .bind(record_id.as_uuid())
        .bind(now)
        .bind(reason)
        .execute(&mut *conn)
        .await?;
    record(
        conn,
        AuditEntry {
            actor: Some(by),
            preview_of: None,
            action: "privacy.note_redacted",
            target_type: "on_behalf_record",
            target_id: Some(record_id.as_uuid()),
            data: json!({ "person": user }),
            at: now,
        },
    )
    .await?;
    Ok(RedactOutcome::Redacted)
}

/// Whether a note already reads [`REDACTED_NOTE`] (of any day).
pub fn is_redacted(note: &str) -> bool {
    let (head, tail) = REDACTED_NOTE
        .split_once("{date}")
        .unwrap_or((REDACTED_NOTE, ""));
    note.starts_with(head) && note.ends_with(tail) && note.len() > head.len() + tail.len()
}

/// Whether `text` contains the person's name, email or phone (case-insensitive; the phone also
/// without its `+`).
pub fn mentions_person(text: &str, name: &str, email: Option<&str>, phone: Option<&str>) -> bool {
    let hay = text.to_lowercase();
    let mut needles: Vec<String> = vec![name.trim().to_lowercase()];
    needles.extend(email.map(str::to_lowercase));
    if let Some(p) = phone {
        needles.push(p.to_string());
        needles.push(p.trim_start_matches('+').to_string());
    }
    needles
        .iter()
        .filter(|n| n.chars().count() >= 3)
        .any(|n| hay.contains(n.as_str()))
}

// ---------------------------------------------------------------------------------------------
// Media of archived projects (D15)
// ---------------------------------------------------------------------------------------------

/// What became of a media deletion or restore.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MediaOutcome {
    Deleted {
        files: i32,
        bytes: i64,
    },
    Restored {
        files: i32,
    },
    NotFound,
    /// `project_not_archived | nothing_to_restore | too_late_to_restore`.
    Refused(&'static str),
}

/// How long a deleted batch can be restored: until the 30-day purge queues its objects.
pub const RESTORE_WINDOW: chrono::Duration = crate::worker_side::DELETED_FILE_GRACE;

/// The newest batch of a project that can still be undone, as the Admin sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaBatchView {
    pub deleted_at: DateTime<Utc>,
    pub deleted_by: String,
    pub files: i32,
    pub bytes: i64,
    /// `deleted_at + 30 days`: after that the objects are queued for purge.
    pub restore_until: DateTime<Utc>,
    /// No file of it has been queued for purge yet.
    pub restorable: bool,
    /// Every file of it has been queued for purge: the objects are gone (or going) from storage.
    pub purged: bool,
}

/// A project's media as the Admin's settings show it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaStatus {
    pub archived: bool,
    pub live_files: i64,
    pub live_bytes: i64,
    pub deleted: Option<MediaBatchView>,
}

/// The project's media status, or `None` when the caller cannot see the project.
pub async fn media_status(
    conn: &mut PgConnection,
    project: ProjectId,
) -> Result<Option<MediaStatus>, sqlx::Error> {
    let row = sqlx::query(
        "select p.archived_at is not null as archived, \
                (select count(*) from app.files f where f.project_id = p.id and f.deleted_at is null and f.status <> 'rejected') as n, \
                (select coalesce(sum(f.size_bytes), 0)::bigint from app.files f \
                  where f.project_id = p.id and f.deleted_at is null and f.status <> 'rejected') as bytes \
         from app.projects p where p.id = $1",
    )
    .bind(project.as_uuid())
    .fetch_optional(&mut *conn)
    .await?;
    let Some(row) = row else { return Ok(None) };
    let batch = sqlx::query(
        "select b.deleted_at, u.display_name, cardinality(b.file_ids) as files, b.bytes, \
                not exists (select 1 from app.files_including_deleted f \
                            where f.id = any(b.file_ids) and 'objects_purged' = any(f.flags)) as restorable, \
                not exists (select 1 from app.files_including_deleted f \
                            where f.id = any(b.file_ids) \
                              and not ('objects_purged' = any(f.flags))) as purged \
         from app.media_batch b join app.users u on u.id = b.deleted_by \
         where b.project_id = $1 and b.restored_at is null \
         order by b.deleted_at desc, b.id desc limit 1",
    )
    .bind(project.as_uuid())
    .fetch_optional(&mut *conn)
    .await?;
    let deleted = batch
        .map(|b| -> Result<MediaBatchView, sqlx::Error> {
            let at: DateTime<Utc> = b.try_get("deleted_at")?;
            Ok(MediaBatchView {
                deleted_at: at,
                deleted_by: b.try_get("display_name")?,
                files: b.try_get("files")?,
                bytes: b.try_get("bytes")?,
                restore_until: at + RESTORE_WINDOW,
                restorable: b.try_get("restorable")?,
                purged: b.try_get("purged")?,
            })
        })
        .transpose()?;
    Ok(Some(MediaStatus {
        archived: row.try_get("archived")?,
        live_files: row.try_get("n")?,
        live_bytes: row.try_get("bytes")?,
        deleted,
    }))
}

async fn project_visible(conn: &mut PgConnection, project: ProjectId) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar("select exists (select 1 from app.projects where id = $1)")
        .bind(project.as_uuid())
        .fetch_one(conn)
        .await
}

/// Soft-delete every live file of an archived project as one batch, audited
/// `project.media_deleted {project_id, files, bytes}`. The capability (`settings.manage`) is
/// checked by the caller and again by the database.
pub async fn delete_project_media(
    conn: &mut PgConnection,
    project: ProjectId,
    by: UserId,
    now: DateTime<Utc>,
) -> Result<MediaOutcome, sqlx::Error> {
    if !project_visible(conn, project).await? {
        return Ok(MediaOutcome::NotFound);
    }
    let row = sqlx::query("select outcome, files, bytes from app.media_delete_project($1, $2)")
        .bind(project.as_uuid())
        .bind(now)
        .fetch_one(&mut *conn)
        .await?;
    let outcome: String = row.try_get("outcome")?;
    if outcome == "project_not_archived" {
        return Ok(MediaOutcome::Refused("project_not_archived"));
    }
    let files: i32 = row.try_get("files")?;
    let bytes: i64 = row.try_get("bytes")?;
    if files > 0 {
        record(
            conn,
            AuditEntry {
                actor: Some(by),
                preview_of: None,
                action: "project.media_deleted",
                target_type: "project",
                target_id: Some(project.as_uuid()),
                data: json!({ "project_id": project, "files": files, "bytes": bytes }),
                at: now,
            },
        )
        .await?;
    }
    Ok(MediaOutcome::Deleted { files, bytes })
}

/// Undo the project's newest media deletion while none of its objects has been queued for
/// purge, audited `project.media_restored {project_id, files}`.
pub async fn restore_project_media(
    conn: &mut PgConnection,
    project: ProjectId,
    by: UserId,
    now: DateTime<Utc>,
) -> Result<MediaOutcome, sqlx::Error> {
    if !project_visible(conn, project).await? {
        return Ok(MediaOutcome::NotFound);
    }
    let row = sqlx::query("select outcome, files from app.media_restore_project($1, $2)")
        .bind(project.as_uuid())
        .bind(now)
        .fetch_one(&mut *conn)
        .await?;
    let outcome: String = row.try_get("outcome")?;
    match outcome.as_str() {
        "nothing_to_restore" => return Ok(MediaOutcome::Refused("nothing_to_restore")),
        "too_late_to_restore" => return Ok(MediaOutcome::Refused("too_late_to_restore")),
        _ => {}
    }
    let files: i32 = row.try_get("files")?;
    record(
        conn,
        AuditEntry {
            actor: Some(by),
            preview_of: None,
            action: "project.media_restored",
            target_type: "project",
            target_id: Some(project.as_uuid()),
            data: json!({ "project_id": project, "files": files }),
            at: now,
        },
    )
    .await?;
    Ok(MediaOutcome::Restored { files })
}

/// How many personal-data exports and erasures `by` made after `since`, from the privacy ledger
/// (Plan 8 H4, D8 / H5-R9: the privacy limit). Readable by `users.manage` holders only; for
/// anyone else it is 0, and they are refused before counting anyway.
pub async fn requests_since(
    conn: &mut PgConnection,
    by: UserId,
    since: DateTime<Utc>,
) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar(
        "select count(*) from app.privacy_requests \
         where by_user = $1 and kind in ('export', 'erasure') and at > $2",
    )
    .bind(by.as_uuid())
    .bind(since)
    .fetch_one(conn)
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn redacted_note_uses_the_ist_day() {
        // 20:00 UTC on 1 Dec is 01:30 IST on 2 Dec.
        let at = Utc.with_ymd_and_hms(2026, 12, 1, 20, 0, 0).unwrap();
        assert_eq!(
            redacted_note(at),
            "[Removed at the person's request on 2 Dec 2026]"
        );
    }

    #[test]
    fn mentions_name_email_and_phone() {
        let (n, e, p) = ("Ravi Kumar", Some("ravi@lumen.in"), Some("+919812345678"));
        assert!(mentions_person("call with ravi kumar", n, e, p));
        assert!(mentions_person("mail RAVI@lumen.in", n, e, p));
        assert!(mentions_person("whatsapp 919812345678", n, e, p));
        assert!(!mentions_person("client asked for a delay", n, e, p));
    }

    #[test]
    fn counts_sections() {
        let v = json!({"a": [1, 2], "b": {"x": 1}, "c": null});
        assert_eq!(section_counts(&v), json!({"a": 2, "b": 1, "c": 0}));
    }
}
