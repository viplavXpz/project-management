//! Changing a person's status (with the "why" rule of design §9.4), and the studio's status list.

use chrono::{DateTime, Utc};
use domain::ids::{StudioId, UserId};
use domain::sales::crm::reason_needed;
use domain::sales::ids::SalesPersonId;
use domain::sales::status::{
    Lane, SetStatus, StatusDef, StatusError, StatusWrite, apply_status, clear_on_give_up,
    is_system, key_for, plain_change, set_one_by_one, valid_short_code,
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

impl From<crate::sales::email::EmailFail> for StatusFail {
    fn from(e: crate::sales::email::EmailFail) -> Self {
        match e {
            crate::sales::email::EmailFail::Status(s) => StatusFail::Status(s),
            crate::sales::email::EmailFail::Db(d) => StatusFail::Db(d),
        }
    }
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

/// The "why" rule for a change from `from` to `req.code` (owner's decision D3, 15 Dec): the
/// closed status IS the reason. Closing after a meeting (from MS or DC, not to CO) with no
/// reason given records the status's name as the reason, so Numbers count it as "not going
/// ahead". A reason that is given is kept (an older screen, the bulk API); one too long is
/// refused. Returns the request to use.
pub fn with_reason(from: &str, def: &StatusDef, req: &SetStatus) -> Result<SetStatus, StatusFail> {
    let given = req
        .lost_reason
        .as_deref()
        .map(str::trim)
        .filter(|r| !r.is_empty());
    if given.is_some_and(|r| r.chars().count() > REASON_MAX_CHARS) {
        return Err(StatusFail::ReasonRequired);
    }
    let mut out = req.clone();
    if reason_needed(from, &def.code, def.lane) && given.is_none() {
        out.lost_reason = Some(def.label.clone());
    }
    // Every person's change comes through here: CB or MB to NR or FOK clears the next action.
    clear_on_give_up(from, &mut out);
    Ok(out)
}

/// A status change by a person on the person page: the rules of design §6.2, the "why" rule and
/// the email rule (Mail brochure and Meeting scheduled need the client's email; an email sent with
/// the change is saved first, `email::take_email`). Nothing is written when a rule refuses it.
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
    let req = with_reason(&from, &def, req)?;
    // The status's own rules first (a meeting's time), so their sentence is the one shown.
    apply_status(&def, &req)?;
    crate::sales::email::take_email(conn, person, &req, now).await?;
    Ok(people::set_status_by(conn, Some(actor), person, &req, now).await?)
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
    people::write_status_fields(conn, person, w, w.reset_retry && from != w.code, now).await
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
    /// One of the nine the tool relies on.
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
    /// The lane of one of the nine the tool relies on.
    #[error("lane_fixed")]
    LaneFixed,
    /// Removing one of the nine.
    #[error("system_status")]
    SystemStatus,
    /// People are on it and no status to move them to was named (the count).
    #[error("move_to_required")]
    MoveToRequired(i64),
    /// A new meeting lane while people are on the status (the count): they would have no
    /// meeting time.
    #[error("meeting_lane_has_people")]
    MeetingLaneHasPeople(i64),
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

/// Lock the studio's statuses for one change (writers queue behind each other). `removing`
/// takes the row locks a key change needs (`FOR UPDATE`): a person write onto a dying status
/// waits, then finds it gone. Any other change takes `FOR NO KEY UPDATE`, which leaves people's
/// status writes (their foreign key's key-share lock) free to go on.
async fn lock_rows(conn: &mut PgConnection, removing: bool) -> Result<Vec<StatusRow>, sqlx::Error> {
    let lock = if removing {
        "for update"
    } else {
        "for no key update"
    };
    sqlx::query(&format!(
        "select 1 from app.sales_statuses where studio_id = app.sales_studio_id() {lock}"
    ))
    .execute(&mut *conn)
    .await?;
    status_rows(conn).await
}

/// Is `e` a person's status naming a status that is not there (removed meanwhile)?
pub fn is_status_gone(e: &sqlx::Error) -> bool {
    e.as_database_error()
        .is_some_and(|d| d.constraint() == Some("sales_people_studio_id_status_fkey"))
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
    let rows = lock_rows(conn, false).await?;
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
/// everything stored names the key. Moving reorders the whole list `0..n`. A new lane moves the
/// status's people (`app.sales_status_relane`): answers them and their owners, for live hints.
pub async fn update_status(
    conn: &mut PgConnection,
    actor: UserId,
    key: &str,
    p: &StatusPatch,
    now: DateTime<Utc>,
) -> Result<Vec<(Uuid, Option<Uuid>)>, StatusWriteFail> {
    let mut rows = lock_rows(conn, false).await?;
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
    // The lane goes through `app.sales_status_relane`, which moves the people with it.
    .bind(None::<&str>)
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
    // A new lane takes the people on the status with it (the protected statuses keep theirs);
    // never into the meeting lane while people are on it (they would have no meeting time).
    let new_lane = p.lane.filter(|l| l.as_str() != before.lane);
    let mut moved: Vec<(Uuid, Option<Uuid>)> = Vec::new();
    if let Some(lane) = new_lane {
        if lane == Lane::Meeting {
            let people: Option<i64> = sqlx::query_scalar("select app.sales_status_people($1)")
                .bind(key)
                .fetch_one(&mut *conn)
                .await?;
            let people = people.ok_or(StatusWriteFail::NotFound)?;
            if people > 0 {
                return Err(StatusWriteFail::MeetingLaneHasPeople(people));
            }
        }
        moved = sqlx::query_as("select * from app.sales_status_relane($1, $2, $3)")
            .bind(key)
            .bind(lane.as_str())
            .bind(now)
            .fetch_all(&mut *conn)
            .await?;
    }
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
            "lane": new_lane.map(|l| json!({
                "from": before.lane, "to": l.as_str(), "people": moved.len(),
            })),
        }),
        now,
    )
    .await?;
    Ok(moved)
}

/// Remove a status (needs `sales.settings`), moving its people to `move_to` in the same
/// transaction, one timeline entry each (`app.sales_status_remove`). Not one of the nine.
/// Answers the people moved and their owners, for the live hints.
pub async fn remove_status(
    conn: &mut PgConnection,
    actor: UserId,
    key: &str,
    move_to: Option<&str>,
    now: DateTime<Utc>,
) -> Result<Vec<(Uuid, Option<Uuid>)>, StatusWriteFail> {
    let rows = lock_rows(conn, true).await?;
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
                .find(|r| r.code == to && r.code != key && !r.hidden && !set_one_by_one(&r.code))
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
