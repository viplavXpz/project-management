//! Changing a person's status (with the "why" rule of design §9.4), and the studio's status list.

use chrono::{DateTime, Utc};
use domain::ids::{StudioId, UserId};
use domain::sales::crm::reason_needed;
use domain::sales::ids::SalesPersonId;
use domain::sales::status::{Lane, SetStatus, StatusDef, StatusError, StatusWrite, plain_change};
use serde_json::json;
use sqlx::PgConnection;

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
            .await?;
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
