//! Changing a person's status (with the "why" rule of design §9.4), and the studio's status list.

use chrono::{DateTime, Utc};
use domain::ids::{StudioId, UserId};
use domain::sales::crm::reason_needed;
use domain::sales::ids::SalesPersonId;
use domain::sales::status::{
    Lane, SetStatus, StatusDef, StatusError, StatusWrite, is_system, key_for, plain_change,
    valid_short_code,
};
use serde_json::json;
use sqlx::PgConnection;
use uuid::Uuid;

use crate::audit::{self, AuditEntry};
use crate::sales::people::{self, SetStatusError, StatusChange};

/// Most characters of a lost reason.
pub const REASON_MAX_CHARS: usize = 100;
/// Most quick buttons the picker shows.
pub const MAX_QUICK_BUTTONS: usize = 6;

#[derive(Debug, thiserror::Error)]
pub enum StatusFail {
    /// The person is not there or not visible (404).
    #[error("not found")]
    NotFound,
    #[error("{0}")]
    Status(#[from] StatusError),
    /// Leaving a meeting or a discovery call for a closed status needs a reason (422).
    #[error("reason_required")]
    ReasonRequired,
    #[error(transparent)]
    Db(#[from] sqlx::Error),
}

impl From<SetStatusError> for StatusFail {
    fn from(e: SetStatusError) -> Self {
        match e {
            SetStatusError::NotFound => StatusFail::NotFound,
            SetStatusError::Status(s) => StatusFail::Status(s),
            SetStatusError::Db(d) => StatusFail::Db(d),
        }
    }
}

/// The status of a visible person, `None` when absent.
pub async fn current_status(
    conn: &mut PgConnection,
    person: SalesPersonId,
) -> Result<Option<String>, sqlx::Error> {
    sqlx::query_scalar("select status from app.sales_people where id = $1")
        .bind(person.as_uuid())
        .fetch_optional(conn)
        .await
}

/// When the context user sees `person` through a cover now, keep seeing them to the end of the
/// transaction (`app.sales_cover_hold`). A wrap-up or status change decides visibility once,
/// at its start; the statements after the status write would otherwise lose a person whose new
/// follow-up or retry falls after the cover (review finding C1). Nothing for anyone else.
pub async fn hold_cover(conn: &mut PgConnection, person: SalesPersonId) -> Result<(), sqlx::Error> {
    sqlx::query("select app.sales_cover_hold($1)")
        .bind(person.as_uuid())
        .execute(conn)
        .await?;
    Ok(())
}

/// Check the "why" rule for a change from `from` to `req.code`.
pub fn check_reason(from: &str, def: &StatusDef, req: &SetStatus) -> Result<(), StatusFail> {
    let given = req
        .lost_reason
        .as_deref()
        .map(str::trim)
        .filter(|r| !r.is_empty());
    if given.is_some_and(|r| r.chars().count() > REASON_MAX_CHARS) {
        return Err(StatusFail::ReasonRequired);
    }
    if reason_needed(from, &def.code, def.lane) && given.is_none() {
        return Err(StatusFail::ReasonRequired);
    }
    Ok(())
}

/// A status change by a person on the person page: the rules of design §6.2 and the "why" rule.
/// Nothing is written when a rule refuses it.
pub async fn change_status(
    conn: &mut PgConnection,
    actor: UserId,
    person: SalesPersonId,
    req: &SetStatus,
    now: DateTime<Utc>,
) -> Result<StatusChange, StatusFail> {
    let from = current_status(conn, person)
        .await?
        .ok_or(StatusFail::NotFound)?;
    hold_cover(conn, person).await?;
    plain_change(&from, &req.code)?;
    let def = people::status_def(conn, &req.code)
        .await?
        .ok_or(StatusError::UnknownStatus)?;
    check_reason(&from, &def, req)?;
    Ok(people::set_status_by(conn, Some(actor), person, req, now).await?)
}

/// Write the person's status fields without a timeline entry (the wrap-up writes its own single
/// entry). The same update as `people::set_status_by`.
pub async fn write_status(
    conn: &mut PgConnection,
    person: SalesPersonId,
    w: &StatusWrite,
    from: &str,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "update app.sales_people set status = $2, lane = $3, follow_up_on = $4, \
           follow_up_time = $5, meeting_at = coalesce($6, meeting_at), \
           meeting_remarks = case when $6::timestamptz is not null then $7 else meeting_remarks end, \
           lost_reason = case when $3 = 'closed' then coalesce($8, lost_reason) else null end, \
           tries = case when $9 then 0 else tries end, \
           next_try_at = case when $9 then null else next_try_at end, \
           parked_at = case when $9 then null else parked_at end, \
           updated_at = $10 \
         where id = $1",
    )
    .bind(person.as_uuid())
    .bind(&w.code)
    .bind(w.lane.as_str())
    .bind(w.follow_up_on)
    .bind(w.follow_up_time)
    .bind(w.meeting_at)
    .bind(&w.meeting_remarks)
    .bind(&w.lost_reason)
    .bind(w.reset_retry && from != w.code)
    .bind(now)
    .execute(conn)
    .await?;
    Ok(())
}

/// One status as sent by the settings screen. The array order is the display order.
#[derive(Debug, Clone)]
pub struct StatusInput {
    pub code: String,
    pub label: String,
    /// Required for a new status; ignored for a built-in one (its lane is fixed).
    pub lane: Option<Lane>,
    pub colour: Option<String>,
    pub needs_follow_up: bool,
    pub quick_button: bool,
    pub hidden: bool,
}

#[derive(Debug, thiserror::Error)]
pub enum StatusesFail {
    /// A built-in status left out of the list (they are hidden, never deleted).
    #[error("builtin_cannot_be_deleted")]
    BuiltinMissing,
    /// A custom status with people on it left out of the list.
    #[error("status_in_use")]
    InUse,
    #[error("too_many_quick_buttons")]
    TooManyQuickButtons,
    #[error("invalid_status")]
    Invalid,
    #[error(transparent)]
    Db(#[from] sqlx::Error),
}

/// Replace the studio's status list (needs `sales.settings`; the policy refuses anyone else).
pub async fn put_statuses(
    conn: &mut PgConnection,
    studio: StudioId,
    actor: UserId,
    input: &[StatusInput],
    now: DateTime<Utc>,
) -> Result<(), StatusesFail> {
    if input.iter().filter(|s| s.quick_button).count() > MAX_QUICK_BUTTONS {
        return Err(StatusesFail::TooManyQuickButtons);
    }
    let mut seen = std::collections::HashSet::new();
    if !input.iter().all(|s| seen.insert(s.code.as_str())) {
        return Err(StatusesFail::Invalid);
    }
    let existing: Vec<(String, bool)> = sqlx::query_as(
        "select code, builtin from app.sales_statuses where studio_id = $1 for update",
    )
    .bind(studio.as_uuid())
    .fetch_all(&mut *conn)
    .await?;
    for (code, builtin) in &existing {
        if input.iter().any(|s| &s.code == code) {
            continue;
        }
        if *builtin {
            return Err(StatusesFail::BuiltinMissing);
        }
        let used: bool = sqlx::query_scalar(
            "select exists (select 1 from app.sales_people where studio_id = $1 and status = $2)",
        )
        .bind(studio.as_uuid())
        .bind(code)
        .fetch_one(&mut *conn)
        .await?;
        if used {
            return Err(StatusesFail::InUse);
        }
        sqlx::query("delete from app.sales_statuses where studio_id = $1 and code = $2")
            .bind(studio.as_uuid())
            .bind(code)
            .execute(&mut *conn)
            .await?;
    }
    for (position, s) in input.iter().enumerate() {
        let position = position as i32;
        if existing.iter().any(|(c, _)| c == &s.code) {
            sqlx::query(
                "update app.sales_statuses set label = $3, colour = coalesce($4, colour), \
                   needs_follow_up = $5, quick_button = $6, hidden = $7, position = $8, \
                   lane = case when builtin then lane else coalesce($9, lane) end \
                 where studio_id = $1 and code = $2",
            )
            .bind(studio.as_uuid())
            .bind(&s.code)
            .bind(&s.label)
            .bind(&s.colour)
            .bind(s.needs_follow_up)
            .bind(s.quick_button)
            .bind(s.hidden)
            .bind(position)
            .bind(s.lane.map(|l| l.as_str()))
            .execute(&mut *conn)
            .await?;
        } else {
            let Some(lane) = s.lane else {
                return Err(StatusesFail::Invalid);
            };
            sqlx::query(
                "insert into app.sales_statuses (studio_id, code, label, lane, colour, \
                   needs_follow_up, position, quick_button, hidden, builtin) \
                 values ($1, $2, $3, $4, coalesce($5, 'gray'), $6, $7, $8, $9, false)",
            )
            .bind(studio.as_uuid())
            .bind(&s.code)
            .bind(&s.label)
            .bind(lane.as_str())
            .bind(&s.colour)
            .bind(s.needs_follow_up)
            .bind(position)
            .bind(s.quick_button)
            .bind(s.hidden)
            .execute(&mut *conn)
            .await
            .map_err(|e| {
                // A new key whose code another status already shows.
                if unique_taken(&e) {
                    StatusesFail::Invalid
                } else {
                    StatusesFail::Db(e)
                }
            })?;
        }
    }
    audit::record(
        conn,
        AuditEntry {
            actor: Some(actor),
            preview_of: None,
            action: "sales.settings_changed",
            target_type: "sales_setting",
            target_id: None,
            data: json!({ "key": "statuses" }),
            at: now,
        },
    )
    .await?;
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// The status list, one status at a time (sales redesign Part 2, 0090)
// ---------------------------------------------------------------------------------------------

/// One status as the settings screen and the outcome form read it.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct StatusRow {
    /// The key: never changes; what people, rules and the timeline store.
    pub code: String,
    /// The shown code (editable).
    pub short_code: String,
    pub label: String,
    pub lane: String,
    pub colour: String,
    pub needs_follow_up: bool,
    pub quick_button: bool,
    pub hidden: bool,
    pub position: i32,
    /// People on it: everyone's for holders of `sales.settings`, else those the caller sees.
    pub people: i64,
}

impl StatusRow {
    /// One of the six the tool sets itself.
    pub fn system(&self) -> bool {
        is_system(&self.code)
    }
}

/// The context studio's statuses, by position.
pub async fn status_rows(conn: &mut PgConnection) -> Result<Vec<StatusRow>, sqlx::Error> {
    sqlx::query_as(
        "select s.code, s.short_code, s.label, s.lane, s.colour, s.needs_follow_up, \
                s.quick_button, s.hidden, s.position, \
                coalesce(app.sales_status_people(s.code), \
                         (select count(*) from app.sales_people p \
                          where p.studio_id = s.studio_id and p.status = s.code)) as people \
         from app.sales_statuses s where s.studio_id = app.sales_studio_id() \
         order by s.position, s.code",
    )
    .fetch_all(conn)
    .await
}

/// Why a status write was refused (the API's 404 and 422 codes).
#[derive(Debug, thiserror::Error)]
pub enum StatusWriteFail {
    /// No such status (404).
    #[error("not found")]
    NotFound,
    #[error("invalid_code")]
    InvalidCode,
    #[error("code_taken")]
    CodeTaken,
    /// A name that is empty or too long, or an unknown colour.
    #[error("invalid_status")]
    Invalid,
    #[error("too_many_quick_buttons")]
    TooManyQuickButtons,
    /// The lane of one of the six the tool sets itself.
    #[error("lane_fixed")]
    LaneFixed,
    /// Removing one of the six.
    #[error("system_status")]
    SystemStatus,
    /// People are on it and no status to move them to was named (the count).
    #[error("move_to_required")]
    MoveToRequired(i64),
    /// The status to move to is this one, hidden, or not there.
    #[error("invalid_move_to")]
    InvalidMoveTo,
    #[error(transparent)]
    Db(#[from] sqlx::Error),
}

/// A new status as sent (the shown code already cleaned; checked here).
#[derive(Debug, Clone)]
pub struct NewStatus {
    pub short_code: String,
    pub label: String,
    pub lane: Lane,
    pub colour: Option<String>,
    pub needs_follow_up: bool,
    pub quick_button: bool,
    pub hidden: bool,
}

/// Changes to a status; `None` leaves a field alone.
#[derive(Debug, Clone, Default)]
pub struct StatusPatch {
    pub short_code: Option<String>,
    pub label: Option<String>,
    pub lane: Option<Lane>,
    pub colour: Option<String>,
    pub needs_follow_up: Option<bool>,
    pub quick_button: Option<bool>,
    pub hidden: Option<bool>,
    /// Move up (`-1`) or down (`1`) one place.
    pub move_by: Option<i8>,
}

fn unique_taken(e: &sqlx::Error) -> bool {
    e.as_database_error()
        .is_some_and(|d| d.constraint() == Some("sales_statuses_short_code_idx"))
}

/// Lock the studio's statuses for one change (writers queue behind each other).
async fn lock_rows(conn: &mut PgConnection) -> Result<Vec<StatusRow>, sqlx::Error> {
    sqlx::query(
        "select 1 from app.sales_statuses where studio_id = app.sales_studio_id() for update",
    )
    .execute(&mut *conn)
    .await?;
    status_rows(conn).await
}

async fn audit_change(
    conn: &mut PgConnection,
    actor: UserId,
    data: serde_json::Value,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    audit::record(
        conn,
        AuditEntry {
            actor: Some(actor),
            preview_of: None,
            action: "sales.settings_changed",
            target_type: "sales_setting",
            target_id: None,
            data,
            at: now,
        },
    )
    .await?;
    Ok(())
}

/// Add a status at the end of the list (needs `sales.settings`). Its key is its shown code when
/// that key was never used, else the code and a digit. Answers the key.
pub async fn create_status(
    conn: &mut PgConnection,
    studio: StudioId,
    actor: UserId,
    s: &NewStatus,
    now: DateTime<Utc>,
) -> Result<String, StatusWriteFail> {
    if !valid_short_code(&s.short_code) {
        return Err(StatusWriteFail::InvalidCode);
    }
    let rows = lock_rows(conn).await?;
    if rows.iter().any(|r| r.short_code == s.short_code) {
        return Err(StatusWriteFail::CodeTaken);
    }
    if s.quick_button && rows.iter().filter(|r| r.quick_button).count() >= MAX_QUICK_BUTTONS {
        return Err(StatusWriteFail::TooManyQuickButtons);
    }
    // A key is free when no status has it and the timeline never named it.
    let mut used = std::collections::HashSet::new();
    let mut key = String::new();
    for _ in 0..100 {
        let candidate = key_for(&s.short_code, |k| used.contains(k));
        let taken: bool = sqlx::query_scalar("select app.sales_status_key_used($1)")
            .bind(&candidate)
            .fetch_one(&mut *conn)
            .await?;
        if !taken {
            key = candidate;
            break;
        }
        used.insert(candidate);
    }
    if key.is_empty() {
        return Err(StatusWriteFail::CodeTaken);
    }
    let position = rows.iter().map(|r| r.position).max().map_or(0, |p| p + 1);
    sqlx::query(
        "insert into app.sales_statuses (studio_id, code, short_code, label, lane, colour, \
           needs_follow_up, position, quick_button, hidden, builtin) \
         values ($1, $2, $3, $4, $5, coalesce($6, 'gray'), $7, $8, $9, $10, false)",
    )
    .bind(studio.as_uuid())
    .bind(&key)
    .bind(&s.short_code)
    .bind(&s.label)
    .bind(s.lane.as_str())
    .bind(&s.colour)
    .bind(s.needs_follow_up)
    .bind(position)
    .bind(s.quick_button)
    .bind(s.hidden)
    .execute(&mut *conn)
    .await
    .map_err(|e| {
        if unique_taken(&e) {
            StatusWriteFail::CodeTaken
        } else {
            StatusWriteFail::Db(e)
        }
    })?;
    audit_change(
        conn,
        actor,
        json!({ "key": "statuses", "change": "created", "status": key,
                "short_code": s.short_code, "label": s.label }),
        now,
    )
    .await?;
    Ok(key)
}

/// Change one status (needs `sales.settings`). A new shown code or name is one row's update:
/// everything stored names the key. Moving reorders the whole list `0..n`.
pub async fn update_status(
    conn: &mut PgConnection,
    actor: UserId,
    key: &str,
    p: &StatusPatch,
    now: DateTime<Utc>,
) -> Result<(), StatusWriteFail> {
    let mut rows = lock_rows(conn).await?;
    let Some(at) = rows.iter().position(|r| r.code == key) else {
        return Err(StatusWriteFail::NotFound);
    };
    let before = rows[at].clone();
    if let Some(c) = &p.short_code {
        if !valid_short_code(c) {
            return Err(StatusWriteFail::InvalidCode);
        }
        if rows.iter().any(|r| r.code != key && &r.short_code == c) {
            return Err(StatusWriteFail::CodeTaken);
        }
    }
    if let Some(lane) = p.lane
        && before.system()
        && lane.as_str() != before.lane
    {
        return Err(StatusWriteFail::LaneFixed);
    }
    if p.quick_button == Some(true)
        && !before.quick_button
        && rows.iter().filter(|r| r.quick_button).count() >= MAX_QUICK_BUTTONS
    {
        return Err(StatusWriteFail::TooManyQuickButtons);
    }
    sqlx::query(
        "update app.sales_statuses set short_code = coalesce($2, short_code), \
           label = coalesce($3, label), lane = coalesce($4, lane), colour = coalesce($5, colour), \
           needs_follow_up = coalesce($6, needs_follow_up), \
           quick_button = coalesce($7, quick_button), hidden = coalesce($8, hidden) \
         where studio_id = app.sales_studio_id() and code = $1",
    )
    .bind(key)
    .bind(&p.short_code)
    .bind(&p.label)
    .bind(p.lane.map(|l| l.as_str()))
    .bind(&p.colour)
    .bind(p.needs_follow_up)
    .bind(p.quick_button)
    .bind(p.hidden)
    .execute(&mut *conn)
    .await
    .map_err(|e| {
        if unique_taken(&e) {
            StatusWriteFail::CodeTaken
        } else {
            StatusWriteFail::Db(e)
        }
    })?;
    if let Some(by) = p.move_by {
        let to = at as i64 + i64::from(by);
        if (0..rows.len() as i64).contains(&to) {
            rows.swap(at, to as usize);
        }
        let keys: Vec<String> = rows.iter().map(|r| r.code.clone()).collect();
        sqlx::query(
            "update app.sales_statuses s set position = o.n - 1 \
             from unnest($1::text[]) with ordinality as o (code, n) \
             where s.studio_id = app.sales_studio_id() and s.code = o.code",
        )
        .bind(&keys)
        .execute(&mut *conn)
        .await?;
    }
    audit_change(
        conn,
        actor,
        json!({
            "key": "statuses", "change": "changed", "status": key,
            "from": { "short_code": before.short_code, "label": before.label },
            "to": { "short_code": p.short_code.as_ref().unwrap_or(&before.short_code),
                    "label": p.label.as_ref().unwrap_or(&before.label) },
            "moved": p.move_by,
        }),
        now,
    )
    .await?;
    Ok(())
}

/// Remove a status (needs `sales.settings`), moving its people to `move_to` in the same
/// transaction, one timeline entry each (`app.sales_status_remove`). Not one of the six.
/// Answers the people moved and their owners, for the live hints.
pub async fn remove_status(
    conn: &mut PgConnection,
    actor: UserId,
    key: &str,
    move_to: Option<&str>,
    now: DateTime<Utc>,
) -> Result<Vec<(Uuid, Option<Uuid>)>, StatusWriteFail> {
    let rows = lock_rows(conn).await?;
    let Some(this) = rows.iter().find(|r| r.code == key) else {
        return Err(StatusWriteFail::NotFound);
    };
    if this.system() {
        return Err(StatusWriteFail::SystemStatus);
    }
    let people: Option<i64> = sqlx::query_scalar("select app.sales_status_people($1)")
        .bind(key)
        .fetch_one(&mut *conn)
        .await?;
    let people = people.ok_or(StatusWriteFail::NotFound)?;
    let target = match move_to {
        Some(to) => Some(
            rows.iter()
                .find(|r| r.code == to && r.code != key && !r.hidden)
                .ok_or(StatusWriteFail::InvalidMoveTo)?,
        ),
        None if people > 0 => return Err(StatusWriteFail::MoveToRequired(people)),
        None => None,
    };
    let moved: Vec<(Uuid, Option<Uuid>)> =
        sqlx::query_as("select * from app.sales_status_remove($1, $2, $3)")
            .bind(key)
            .bind(target.map(|t| t.code.as_str()))
            .bind(now)
            .fetch_all(&mut *conn)
            .await?;
    audit_change(
        conn,
        actor,
        json!({
            "key": "statuses", "change": "removed", "status": key,
            "short_code": this.short_code, "label": this.label,
            "move_to": target.map(|t| t.code.clone()), "people": moved.len(),
        }),
        now,
    )
    .await?;
    Ok(moved)
}
