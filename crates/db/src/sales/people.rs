//! People and companies: reads, status changes and ownership (contract C4).

use chrono::{DateTime, NaiveDate, NaiveTime, Utc};
use domain::ids::{StudioId, UserId};
use domain::sales::day::{local_day, zone_or_default};
use domain::sales::ids::{SalesCompanyId, SalesListId, SalesPersonId};
use domain::sales::live::SalesTopic;
use domain::sales::phone::classify_phone;
use domain::sales::status::{
    Lane, LeadBefore, SetStatus, StatusDef, StatusError, StatusNames, StatusWrite, apply_status,
    meeting_next_action,
};
use domain::sales::timeline::{EntryKind, NewEntry};
use serde_json::json;
use sqlx::PgConnection;
use uuid::Uuid;

use super::{live, timeline};
use crate::audit::{self, AuditEntry};

/// One `app.sales_people` row.
#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct PersonRow {
    pub id: Uuid,
    pub studio_id: Uuid,
    pub company_id: Option<Uuid>,
    pub owner_id: Option<Uuid>,
    pub name: String,
    pub job_title: Option<String>,
    pub email: Option<String>,
    pub linkedin_url: Option<String>,
    pub location: Option<String>,
    pub country: Option<String>,
    pub time_zone: Option<String>,
    pub status: String,
    pub lane: String,
    pub follow_up_on: Option<NaiveDate>,
    pub follow_up_time: Option<NaiveTime>,
    /// The next action with the follow-up (`call`, `email`, `whatsapp`; none reads as a call) and
    /// what we are waiting for (CRM feedback, 14 Dec).
    pub follow_up_action: Option<String>,
    pub waiting_for: Option<String>,
    pub meeting_at: Option<DateTime<Utc>>,
    pub meeting_remarks: Option<String>,
    pub lost_reason: Option<String>,
    pub lead_date: Option<NaiveDate>,
    pub data_source: Option<String>,
    pub lead_category: Option<String>,
    pub list_id: Option<Uuid>,
    pub apollo_id: Option<String>,
    pub do_not_contact: bool,
    pub whatsapp_opt_out: bool,
    pub email_opt_out: bool,
    pub email_bounced: bool,
    pub tries: i32,
    pub last_try_at: Option<DateTime<Utc>>,
    pub next_try_at: Option<DateTime<Utc>>,
    pub parked_at: Option<DateTime<Utc>>,
    pub needs_whatsapp_at: Option<DateTime<Utc>>,
    pub needs_email_at: Option<DateTime<Utc>>,
    pub needs_call_at: Option<DateTime<Utc>>,
    pub needs_whatsapp_last_at: Option<DateTime<Utc>>,
    pub needs_email_last_at: Option<DateTime<Utc>>,
    pub needs_call_last_at: Option<DateTime<Utc>>,
    pub needs_preview: Option<String>,
    pub last_call_at: Option<DateTime<Utc>>,
    pub last_activity_at: Option<DateTime<Utc>>,
    pub twenty_id: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    /// Moved by themselves to another rep when their tries ran out (once only).
    pub reshuffled_at: Option<DateTime<Utc>>,
    /// The rep who booked the meeting, kept when the lead went to the closer.
    pub sdr_id: Option<Uuid>,
    /// `india` or `international` (22 Dec 2026).
    pub market: String,
}

impl PersonRow {
    pub fn person_id(&self) -> SalesPersonId {
        SalesPersonId(self.id)
    }
    pub fn owner(&self) -> Option<UserId> {
        self.owner_id.map(UserId)
    }
    pub fn list(&self) -> Option<SalesListId> {
        self.list_id.map(SalesListId)
    }
}

/// The select list of [`PersonRow`] (citext and char columns cast to text). Prefix-free: use it
/// as `select {PERSON_COLS} from app.sales_people`.
pub const PERSON_COLS: &str = "id, studio_id, company_id, owner_id, name, job_title, email::text as email, \
     linkedin_url, location, country::text as country, time_zone, status, lane, follow_up_on, \
     follow_up_time, follow_up_action, waiting_for, meeting_at, meeting_remarks, lost_reason, \
     lead_date, data_source, \
     lead_category, list_id, apollo_id, do_not_contact, whatsapp_opt_out, email_opt_out, \
     email_bounced, tries, last_try_at, next_try_at, parked_at, needs_whatsapp_at, \
     needs_email_at, needs_call_at, needs_whatsapp_last_at, needs_email_last_at, \n     needs_call_last_at, needs_preview, last_call_at, last_activity_at, twenty_id, \
     created_at, updated_at, reshuffled_at, sdr_id, market";

/// A company as sales sees it: the company and its sales part (`app.companies` and
/// `app.company_sales`, migration 0097). The sales fields are empty for a reader who may not
/// read the sales part.
#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct CompanyRow {
    pub id: Uuid,
    pub studio_id: Uuid,
    pub name: String,
    pub website: Option<String>,
    pub location: Option<String>,
    pub country: Option<String>,
    pub segment: Option<String>,
    pub sub_segment: Option<String>,
    pub notes: Option<String>,
    pub twenty_id: Option<String>,
    /// `None`: a prospect.
    pub client_since: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    /// The later of the company's and its sales part's.
    pub updated_at: DateTime<Utc>,
}

/// The select list of [`CompanyRow`] over [`COMPANY_FROM`].
pub const COMPANY_COLS: &str = "c.id, c.studio_id, c.name, c.website, c.location, \
     c.country::text as country, s.segment, s.sub_segment, s.notes, s.twenty_id, c.client_since, \
     c.created_at, greatest(c.updated_at, coalesce(s.updated_at, c.updated_at)) as updated_at";

/// A company with its sales part: aliases `c` and `s`.
pub const COMPANY_FROM: &str =
    "app.companies c left join app.company_sales s on s.company_id = c.id";

/// One `app.sales_phones` row.
#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct PhoneRow {
    pub id: Uuid,
    pub studio_id: Uuid,
    pub person_id: Uuid,
    pub e164: String,
    pub is_main: bool,
    pub raw: Option<String>,
    pub valid: bool,
    pub created_at: DateTime<Utc>,
    /// A valid number reps may call (migration 0137).
    pub usable: bool,
    /// mobile, landline, toll_free, shared_cost, premium, corporate, other; null before the tidy.
    pub kind: Option<String>,
}

impl PhoneRow {
    /// A number a rep may call, WhatsApp, and have as the main number.
    pub fn callable(&self) -> bool {
        self.valid && self.usable
    }

    /// A valid number of no use to us (a landline, toll-free, the company's): kept so the lead is
    /// found by it, never shown on the lead (the owner, 23 Dec).
    pub fn hidden(&self) -> bool {
        self.valid && !self.usable
    }
}

pub const PHONE_COLS: &str =
    "id, studio_id, person_id, e164, is_main, raw, valid, created_at, usable, kind";

/// One `app.sales_lists` row.
#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct ListRow {
    pub id: Uuid,
    pub studio_id: Uuid,
    pub name: String,
    pub priority: i32,
    pub source: String,
    pub twenty_id: Option<String>,
    pub created_at: DateTime<Utc>,
}

pub const LIST_COLS: &str = "id, studio_id, name, priority, source, twenty_id, created_at";

/// The person, or `None` when it does not exist or the context may not see it.
pub async fn person(
    conn: &mut PgConnection,
    id: SalesPersonId,
) -> Result<Option<PersonRow>, sqlx::Error> {
    sqlx::query_as(&format!(
        "select {PERSON_COLS} from app.sales_people where id = $1"
    ))
    .bind(id.as_uuid())
    .fetch_optional(conn)
    .await
}

/// The company, or `None` when it does not exist or the context may not see it.
pub async fn company(
    conn: &mut PgConnection,
    id: SalesCompanyId,
) -> Result<Option<CompanyRow>, sqlx::Error> {
    sqlx::query_as(&format!(
        "select {COMPANY_COLS} from {COMPANY_FROM} where c.id = $1"
    ))
    .bind(id.as_uuid())
    .fetch_optional(conn)
    .await
}

/// The person's phones, main first.
pub async fn phones(
    conn: &mut PgConnection,
    person: SalesPersonId,
) -> Result<Vec<PhoneRow>, sqlx::Error> {
    sqlx::query_as(&format!(
        "select {PHONE_COLS} from app.sales_phones where person_id = $1 \
         order by is_main desc, created_at, id"
    ))
    .bind(person.as_uuid())
    .fetch_all(conn)
    .await
}

/// The studio's status list, by position.
pub async fn statuses(conn: &mut PgConnection) -> Result<Vec<StatusDef>, sqlx::Error> {
    let rows: Vec<(String, String, String, bool, bool, bool, i32)> = sqlx::query_as(
        "select code, label, lane, needs_follow_up, quick_button, hidden, position \
         from app.sales_statuses where studio_id = app.sales_studio_id() \
         order by position, code",
    )
    .fetch_all(conn)
    .await?;
    Ok(rows
        .into_iter()
        .filter_map(
            |(code, label, lane, needs_follow_up, quick_button, hidden, position)| {
                Some(StatusDef {
                    code,
                    label,
                    lane: Lane::parse(&lane)?,
                    needs_follow_up,
                    quick_button,
                    hidden,
                    position,
                })
            },
        )
        .collect())
}

/// The context studio's statuses by key: shown code and name (`StatusNames`).
pub async fn status_names(conn: &mut PgConnection) -> Result<StatusNames, sqlx::Error> {
    let rows: Vec<(String, String, String)> = sqlx::query_as(
        "select code, short_code, label from app.sales_statuses \
         where studio_id = app.sales_studio_id()",
    )
    .fetch_all(conn)
    .await?;
    Ok(StatusNames::new(rows))
}

/// One status definition of the context's studio.
pub async fn status_def(
    conn: &mut PgConnection,
    code: &str,
) -> Result<Option<StatusDef>, sqlx::Error> {
    Ok(statuses(conn).await?.into_iter().find(|d| d.code == code))
}

/// Who a number belongs to (incoming calls and messages).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhoneOwner {
    pub person: SalesPersonId,
    pub company: Option<SalesCompanyId>,
    pub owner: Option<UserId>,
    pub name: String,
    pub company_name: Option<String>,
}

/// (person, company, owner, name, company name)
type PhoneOwnerRow = (Uuid, Option<Uuid>, Option<Uuid>, String, Option<String>);

/// Whose a number is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PhoneMatch {
    /// Nobody in the book has it.
    Nobody,
    /// One rep's person (or, with no rep holding it, an unassigned person).
    One(PhoneOwner),
    /// People of more than one rep have it: nobody can tell whose it is, so it is the sales
    /// lead's to sort out (design §5: a rep never sees another rep's person).
    Shared,
}

/// Whose a number is, main or extra number, in `studio`. Meant for the system context
/// ([`super::with_system`]); in a person's context it finds only people they see.
///
/// Never a guess between reps: when people of two or more reps have the number, the answer is
/// [`PhoneMatch::Shared`]. Among the people of one rep (and unassigned people), a rep's person
/// wins, then a main number, then the most recent activity.
pub async fn match_phone(
    conn: &mut PgConnection,
    studio: StudioId,
    e164: &str,
) -> Result<PhoneMatch, sqlx::Error> {
    let rows: Vec<PhoneOwnerRow> = sqlx::query_as(
        "select p.id, p.company_id, p.owner_id, p.name, c.name \
         from app.sales_phones ph \
         join app.sales_people p on p.id = ph.person_id \
         left join app.companies c on c.id = p.company_id \
         where ph.studio_id = $1 and ph.e164 = $2 and ph.valid \
         order by p.owner_id is null, ph.is_main desc, p.last_activity_at desc nulls last, \
                  p.created_at desc, p.id",
    )
    .bind(studio.as_uuid())
    .bind(e164)
    .fetch_all(conn)
    .await?;
    let mut owners = rows.iter().filter_map(|r| r.2).collect::<Vec<_>>();
    owners.sort();
    owners.dedup();
    if owners.len() > 1 {
        return Ok(PhoneMatch::Shared);
    }
    Ok(match rows.into_iter().next() {
        None => PhoneMatch::Nobody,
        Some((person, company, owner, name, company_name)) => PhoneMatch::One(PhoneOwner {
            person: SalesPersonId(person),
            company: company.map(SalesCompanyId),
            owner: owner.map(UserId),
            name,
            company_name,
        }),
    })
}

/// The person a number belongs to (see [`match_phone`]): `None` when nobody has it, and when
/// it is shared between reps (then it is treated as an unknown number).
pub async fn owner_of_phone(
    conn: &mut PgConnection,
    studio: StudioId,
    e164: &str,
) -> Result<Option<PhoneOwner>, sqlx::Error> {
    Ok(match match_phone(conn, studio, e164).await? {
        PhoneMatch::One(o) => Some(o),
        PhoneMatch::Nobody | PhoneMatch::Shared => None,
    })
}

/// What a shared number's person is called (followed by the number).
pub const SHARED_NUMBER: &str = "Shared number";

/// Where messages and missed calls from a number shared between reps go: one unassigned person
/// for the number that only the sales lead and Admin see (system context). Closed (`RE`,
/// repetitive entry), so no list and no top-up ever hands them to a rep, and never an unknown
/// caller a rep may claim. Made at the first need; one per number: callers at the same moment
/// wait for each other (the same lock as an unknown caller's lead).
pub async fn shared_number_person(
    conn: &mut PgConnection,
    studio: StudioId,
    e164: &str,
    now: DateTime<Utc>,
) -> Result<SalesPersonId, sqlx::Error> {
    sqlx::query("select pg_advisory_xact_lock(hashtextextended('sales_unknown_caller:' || $1, 0))")
        .bind(e164)
        .execute(&mut *conn)
        .await?;
    let found: Option<Uuid> = sqlx::query_scalar(
        "select p.id from app.sales_people p \
         join app.sales_phones ph on ph.person_id = p.id \
         where ph.studio_id = $1 and ph.e164 = $2 and p.owner_id is null \
           and p.data_source = $3 \
         order by p.created_at, p.id limit 1",
    )
    .bind(studio.as_uuid())
    .bind(e164)
    .bind(SHARED_NUMBER)
    .fetch_optional(&mut *conn)
    .await?;
    if let Some(id) = found {
        return Ok(SalesPersonId(id));
    }
    let id: Uuid = sqlx::query_scalar(
        "insert into app.sales_people (studio_id, name, status, lane, data_source, created_at, \
           updated_at) \
         values ($1, $2, 'RE', 'closed', $3, $4, $4) returning id",
    )
    .bind(studio.as_uuid())
    .bind(format!("{SHARED_NUMBER} {e164}"))
    .bind(SHARED_NUMBER)
    .bind(now)
    .fetch_one(&mut *conn)
    .await?;
    let class = classify_phone(e164, true, false);
    sqlx::query(
        "insert into app.sales_phones (studio_id, person_id, e164, is_main, raw, created_at, \
           usable, kind) \
         values ($1, $2, $3, $5, $3, $4, $5, $6)",
    )
    .bind(studio.as_uuid())
    .bind(id)
    .bind(e164)
    .bind(now)
    .bind(class.usable)
    .bind(class.kind.as_str())
    .execute(conn)
    .await?;
    Ok(SalesPersonId(id))
}

/// What [`set_status`] changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusChange {
    pub from: String,
    pub to: String,
    pub lane: Lane,
    pub timeline_id: Uuid,
}

#[derive(Debug, thiserror::Error)]
pub enum SetStatusError {
    /// The person does not exist or the context may not see it (answer 404).
    #[error("not found")]
    NotFound,
    #[error("{0}")]
    Status(#[from] StatusError),
    #[error(transparent)]
    Db(#[from] sqlx::Error),
}

/// Set a person's status by the rules of design §6.2: writes the person's fields, a Status
/// timeline entry and live hints (the owner and the sales lead).
pub async fn set_status(
    conn: &mut PgConnection,
    actor: UserId,
    person: SalesPersonId,
    req: &SetStatus,
    now: DateTime<Utc>,
) -> Result<StatusChange, SetStatusError> {
    set_status_by(conn, Some(actor), person, req, now).await
}

/// Write a status change's fields on the person: the one statement every status write uses
/// (the person page, the wrap-up, the tables). The follow-up, its next action and what we wait
/// for are left as they are when `w.keep_follow_up` (CRM feedback, 14 Dec). A follow-up date
/// written cancels the old retry (sdr #11, 23 Dec) and keeps the count of tries (B1, the owner,
/// 24 Dec): a lead nobody reaches still parks. `reset_retry` starts the tries again.
///
/// A meeting status is settled first ([`settle_meeting`]): the time of a booked meeting, and the
/// call after the meeting as the next action. Every status write comes through here, so no path
/// misses it; callers that record the write settle it before, so their history says the same.
pub async fn write_status_fields(
    conn: &mut PgConnection,
    person: SalesPersonId,
    w: &StatusWrite,
    reset_retry: bool,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    let mut settled = w.clone();
    settle_meeting(conn, person, &mut settled, now).await?;
    let w = &settled;
    sqlx::query(
        "update app.sales_people set status = $2, lane = $3, \
           follow_up_on = case when $11 then follow_up_on else $4 end, \
           follow_up_time = case when $11 then follow_up_time else $5 end, \
           follow_up_action = case when $11 then follow_up_action else $12 end, \
           waiting_for = case when $11 then waiting_for else $13 end, \
           meeting_at = coalesce($6, meeting_at), \
           meeting_remarks = case when $6::timestamptz is not null then $7 else meeting_remarks end, \
           lost_reason = case when $3 = 'closed' then coalesce($8, lost_reason) else null end, \
           tries = case when $9 then 0 else tries end, \
           next_try_at = case when $9 or ($4::date is not null and not $11) then null \
                              else next_try_at end, \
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
    .bind(reset_retry)
    .bind(now)
    .bind(w.keep_follow_up)
    .bind(w.follow_up_action.map(|a| a.as_str()))
    .bind(&w.waiting_for)
    .execute(&mut *conn)
    .await?;
    super::reminders::sync_person(conn, person, now).await
}

/// The lead's confirmed booked meeting still ahead, if any: its time is the lead's meeting time.
pub async fn booked_meeting_at(
    conn: &mut PgConnection,
    person: SalesPersonId,
    now: DateTime<Utc>,
) -> Result<Option<DateTime<Utc>>, sqlx::Error> {
    Ok(super::google::meetings::next_booked(conn, person, now)
        .await?
        .map(|m| m.at))
}

/// A meeting status asked for with no time, on a lead with a booked meeting ahead: the booking's
/// time (round 7, 1.2: the forms no longer ask again for a booked meeting's time). `None` when
/// the request stands as sent.
pub async fn with_booked_time(
    conn: &mut PgConnection,
    person: SalesPersonId,
    req: &SetStatus,
    now: DateTime<Utc>,
) -> Result<Option<SetStatus>, sqlx::Error> {
    if req.meeting_at.is_some()
        || status_def(conn, &req.code)
            .await?
            .is_none_or(|d| d.lane != Lane::Meeting)
    {
        return Ok(None);
    }
    Ok(booked_meeting_at(conn, person, now)
        .await?
        .map(|at| SetStatus {
            meeting_at: Some(at),
            ..req.clone()
        }))
}

/// What [`settle_meeting`] reads of the lead: lane, follow-up day and action, meeting time, zone
/// and country.
type MeetingLeadRow = (
    String,
    Option<NaiveDate>,
    Option<String>,
    Option<DateTime<Utc>>,
    Option<String>,
    Option<String>,
);

/// Round 7, 1.1 and 1.2 (B22, the owner, 27 Dec): a write in the meeting lane, settled against
/// the lead as it is now.
///
/// - A booked meeting ahead is the lead's meeting: its time is written whatever time was typed
///   (a retyped "03:30" for a 15:30 booking moved the lead off its booking, the reminders and the
///   client emails with it).
/// - The next action follows [`meeting_next_action`]: into the lane, a call on the lead's day
///   after the meeting; in it, that call moves with the meeting's day.
///
/// Idempotent: settling a settled write changes nothing. Nothing for another lane.
pub async fn settle_meeting(
    conn: &mut PgConnection,
    person: SalesPersonId,
    w: &mut StatusWrite,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    if w.lane != Lane::Meeting {
        return Ok(());
    }
    if let Some(at) = booked_meeting_at(conn, person, now).await? {
        w.meeting_at = Some(at);
    }
    let row: Option<MeetingLeadRow> = sqlx::query_as(
        "select lane, follow_up_on, follow_up_action, meeting_at, time_zone, country::text \
         from app.sales_people where id = $1",
    )
    .bind(person.as_uuid())
    .fetch_optional(&mut *conn)
    .await?;
    let Some((lane, follow_up_on, follow_up_action, meeting_at, tz, country)) = row else {
        return Ok(());
    };
    let zone = zone_or_default(tz.as_deref(), country.as_deref());
    let before = LeadBefore {
        lane: Lane::parse(&lane).unwrap_or(Lane::Working),
        follow_up_on,
        follow_up_action,
        meeting_at,
    };
    meeting_next_action(w, &before, zone, local_day(now, zone));
    Ok(())
}

/// [`set_status`] with an optional actor (the tool's own mechanical statuses have none).
pub async fn set_status_by(
    conn: &mut PgConnection,
    actor: Option<UserId>,
    person: SalesPersonId,
    req: &SetStatus,
    now: DateTime<Utc>,
) -> Result<StatusChange, SetStatusError> {
    let before: Option<(String, Uuid, Option<Uuid>)> = sqlx::query_as(
        "select status, studio_id, owner_id from app.sales_people where id = $1 for update",
    )
    .bind(person.as_uuid())
    .fetch_optional(&mut *conn)
    .await?;
    let Some((from, studio, owner)) = before else {
        return Err(SetStatusError::NotFound);
    };
    // The lead as it was, so this outcome can be undone (CRM feedback, 14 Dec).
    let snapshot = before_of(conn, person).await?;
    let def = status_def(conn, &req.code)
        .await?
        .ok_or(StatusError::UnknownStatus)?;
    // A booked meeting's time when none is sent (round 7, 1.2).
    let booked = with_booked_time(conn, person, req, now).await?;
    let req = booked.as_ref().unwrap_or(req);
    let mut w = apply_status(&def, req)?;
    // The meeting lane's time and next action, as written (round 7, 1.1), so the entry says so.
    settle_meeting(conn, person, &mut w, now).await?;
    // A rep's status change resets the tries; picking the same status again does not.
    write_status_fields(conn, person, &w, w.reset_retry && from != w.code, now)
        .await
        .map_err(|e| {
            // Removed while this change waited for it (the removal holds its row).
            if super::crm::status::is_status_gone(&e) {
                SetStatusError::Status(StatusError::UnknownStatus)
            } else {
                SetStatusError::Db(e)
            }
        })?;
    let studio = StudioId(studio);
    // The names of the day go with the entry: a later rename leaves it as it was written.
    let from_label = status_names(conn).await?.label(&from);
    let summary = if from == w.code {
        def.label.clone()
    } else {
        format!("{from_label} → {}", def.label)
    };
    let timeline_id = timeline::add(
        conn,
        studio,
        &NewEntry {
            person,
            at: now,
            actor,
            kind: EntryKind::Status,
            summary,
            data: json!({
                "from": from,
                "to": w.code,
                "from_label": from_label,
                "to_label": def.label,
                "follow_up_on": w.follow_up_on,
                "follow_up_time": w.follow_up_time,
                "meeting_at": w.meeting_at,
                // A re-save at the same status is no new "not going ahead" (data #1, round 4).
                "lost_reason": if from == w.code { None } else { w.lost_reason.clone() },
                "follow_up_action": w.follow_up_action.map(|a| a.as_str()),
                "waiting_for": w.waiting_for,
                "before": snapshot,
            }),
            ref_id: None,
        },
    )
    .await?;
    // A lead reaching DC goes to the closer, when one is set (a job: the move needs the system).
    // Such an outcome cannot be undone: the closer may already be at work on it.
    if super::followups::ask_closer(conn, studio, person, &from, &w.code, now).await? {
        mark_handed_on(conn, timeline_id).await?;
    }
    hint_person(conn, studio, owner.map(UserId), person).await?;
    Ok(StatusChange {
        from,
        to: w.code,
        lane: w.lane,
        timeline_id,
    })
}

/// Live hints for a changed person: their owner's Today and person page, and the sales lead.
pub async fn hint_person(
    conn: &mut PgConnection,
    studio: StudioId,
    owner: Option<UserId>,
    person: SalesPersonId,
) -> Result<(), sqlx::Error> {
    if let Some(owner) = owner {
        live::hint_user(
            conn,
            studio,
            owner,
            SalesTopic::Person,
            Some(person.as_uuid()),
        )
        .await?;
        live::hint_user(conn, studio, owner, SalesTopic::Today, None).await?;
    }
    live::hint_all(conn, studio, SalesTopic::Person, Some(person.as_uuid())).await
}

/// Give everyone at a company to `to` (`None`: back to the unassigned pool): the sales lead's
/// "Move everyone at this company" (15 Dec: otherwise people, not companies, are handed out).
/// One Owner timeline entry per person whose owner changed; live hints to the old and new
/// owners and the sales lead; an audit event when a person acted. `RowNotFound` when the
/// context does not see the company.
pub async fn assign_company(
    conn: &mut PgConnection,
    actor: Option<UserId>,
    company: SalesCompanyId,
    to: Option<UserId>,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    crate::companies::lock(conn, company.as_uuid()).await?;
    let Some(row) = self::company(conn, company).await? else {
        return Err(sqlx::Error::RowNotFound);
    };
    let studio = StudioId(row.studio_id);
    let to_uuid = to.map(|u| u.as_uuid());
    let moved: Vec<(Uuid, Option<Uuid>)> = sqlx::query_as(
        "with old as (select id, owner_id from app.sales_people \
                      where company_id = $1 and owner_id is distinct from $2 for update) \
         update app.sales_people p set owner_id = $2, updated_at = $3 \
         from old where p.id = old.id \
         returning p.id, old.owner_id",
    )
    .bind(company.as_uuid())
    .bind(to_uuid)
    .bind(now)
    .fetch_all(&mut *conn)
    .await?;
    let mut old_owners: Vec<Uuid> = moved.iter().filter_map(|(_, o)| *o).collect();
    old_owners.sort();
    old_owners.dedup();
    for (person, from) in &moved {
        timeline::add(
            conn,
            studio,
            &NewEntry {
                person: SalesPersonId(*person),
                at: now,
                actor,
                kind: EntryKind::Owner,
                summary: String::new(),
                data: json!({ "from": from, "to": to_uuid, "company_id": company.as_uuid() }),
                ref_id: Some(company.as_uuid()),
            },
        )
        .await?;
    }
    if let Some(actor) = actor {
        audit::record(
            conn,
            AuditEntry {
                actor: Some(actor),
                preview_of: None,
                action: "sales.owner_changed",
                target_type: "sales_company",
                target_id: Some(company.as_uuid()),
                data: json!({ "to": to_uuid, "people": moved.len() }),
                at: now,
            },
        )
        .await?;
    }
    for owner in old_owners.iter().copied().chain(to_uuid) {
        live::hint_user(conn, studio, UserId(owner), SalesTopic::Today, None).await?;
    }
    live::hint_all(conn, studio, SalesTopic::Board, None).await
}

/// Give a person to `to`: the person alone, wherever they work (15 Dec: leads at one company go
/// to different reps).
pub async fn assign_person(
    conn: &mut PgConnection,
    actor: Option<UserId>,
    person: SalesPersonId,
    to: Option<UserId>,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    let row: Option<(Uuid, Option<Uuid>, Option<Uuid>)> = sqlx::query_as(
        "select studio_id, company_id, owner_id from app.sales_people where id = $1 for update",
    )
    .bind(person.as_uuid())
    .fetch_optional(&mut *conn)
    .await?;
    let Some((studio, company, from)) = row else {
        return Err(sqlx::Error::RowNotFound);
    };
    let studio = StudioId(studio);
    let to_uuid = to.map(|u| u.as_uuid());
    if from == to_uuid {
        return Ok(());
    }
    let updated =
        sqlx::query("update app.sales_people set owner_id = $2, updated_at = $3 where id = $1")
            .bind(person.as_uuid())
            .bind(to_uuid)
            .bind(now)
            .execute(&mut *conn)
            .await?;
    if updated.rows_affected() == 0 {
        return Err(sqlx::Error::RowNotFound);
    }
    timeline::add(
        conn,
        studio,
        &NewEntry {
            person,
            at: now,
            actor,
            kind: EntryKind::Owner,
            summary: String::new(),
            data: json!({ "from": from, "to": to_uuid, "company_id": company }),
            ref_id: company,
        },
    )
    .await?;
    if let Some(actor) = actor {
        audit::record(
            conn,
            AuditEntry {
                actor: Some(actor),
                preview_of: None,
                action: "sales.owner_changed",
                target_type: "sales_person",
                target_id: Some(person.as_uuid()),
                data: json!({ "from": from, "to": to_uuid }),
                at: now,
            },
        )
        .await?;
    }
    for owner in from.into_iter().chain(to_uuid) {
        live::hint_user(conn, studio, UserId(owner), SalesTopic::Today, None).await?;
    }
    live::hint_all(conn, studio, SalesTopic::Board, None).await
}

/// An Email or WhatsApp next action was done (CRM feedback, 14 Dec): one sent from the lead page to
/// a lead whose next action is of that `kind` and due on `today` (the sender's day) or earlier
/// moves it on. Until 23 Dec it was cleared, and the lead fell off Today for good (audit 23 Dec):
/// now the lead comes back [`REPLY_WAIT_WORKING_DAYS`] working days on (the working days of the
/// rep whose Today it lands on), as a call, waiting for the reply, with a "Next action" line on
/// its history. True when it moved one.
///
/// [`REPLY_WAIT_WORKING_DAYS`]: domain::sales::followups::REPLY_WAIT_WORKING_DAYS
pub async fn move_due_action(
    conn: &mut PgConnection,
    studio: StudioId,
    actor: UserId,
    person: SalesPersonId,
    kind: domain::sales::status::FollowUpAction,
    today: NaiveDate,
    now: DateTime<Utc>,
) -> Result<bool, sqlx::Error> {
    use domain::sales::followups::{REPLY_WAIT_WORKING_DAYS, reply_waiting, working_days_on};
    type Due = (
        Option<Uuid>,
        Option<NaiveDate>,
        Option<NaiveTime>,
        Option<String>,
    );
    let due: Option<Due> = sqlx::query_as(
        "select owner_id, follow_up_on, follow_up_time, waiting_for from app.sales_people \
         where id = $1 and follow_up_action = $2 and follow_up_on <= $3 for update",
    )
    .bind(person.as_uuid())
    .bind(kind.as_str())
    .bind(today)
    .fetch_optional(&mut *conn)
    .await?;
    let Some((owner, was_on, was_time, was_waiting)) = due else {
        return Ok(false);
    };
    let rep = owner.map_or(actor, UserId);
    let (days, _) = crate::sales::day::retry::working_days(conn, Some(rep), today).await?;
    let on = working_days_on(today, REPLY_WAIT_WORKING_DAYS, |d| days.is_working(d));
    let waiting = reply_waiting(kind);
    sqlx::query(
        "update app.sales_people set follow_up_on = $2, follow_up_time = null, \
           follow_up_action = null, waiting_for = $3, updated_at = $4 where id = $1",
    )
    .bind(person.as_uuid())
    .bind(on)
    .bind(waiting)
    .bind(now)
    .execute(&mut *conn)
    .await?;
    timeline::add(
        conn,
        studio,
        &NewEntry {
            person,
            at: now,
            actor: Some(actor),
            kind: EntryKind::NextAction,
            summary: crate::sales::crm::write::next_action_summary(
                Some(on),
                None,
                None,
                Some(waiting),
            ),
            data: json!({
                "from": { "on": was_on, "time": was_time, "action": kind.as_str(),
                          "waiting_for": was_waiting },
                "to": { "on": on, "time": null, "action": null, "waiting_for": waiting },
                "sent": kind.as_str(),
            }),
            ref_id: None,
        },
    )
    .await?;
    Ok(true)
}

/// The lead as it was just before an outcome (CRM feedback, 14 Dec): kept in the outcome's history
/// entry (`data.before`), so the outcome can be changed or deleted and the lead put back.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, sqlx::FromRow)]
pub struct Before {
    pub status: String,
    pub lane: String,
    pub follow_up_on: Option<NaiveDate>,
    pub follow_up_time: Option<NaiveTime>,
    pub follow_up_action: Option<String>,
    pub waiting_for: Option<String>,
    pub meeting_at: Option<DateTime<Utc>>,
    pub meeting_remarks: Option<String>,
    pub lost_reason: Option<String>,
    pub tries: i32,
    pub next_try_at: Option<DateTime<Utc>>,
    pub parked_at: Option<DateTime<Utc>>,
    /// Every wrap-up sets it; Today's fresh section needs it empty (review finding 1).
    #[serde(default)]
    pub last_try_at: Option<DateTime<Utc>>,
}

/// The lead's [`Before`] now (read under the row lock the outcome already holds).
pub async fn before_of(
    conn: &mut PgConnection,
    person: SalesPersonId,
) -> Result<Option<Before>, sqlx::Error> {
    sqlx::query_as(
        "select status, lane, follow_up_on, follow_up_time, follow_up_action, waiting_for, \
           meeting_at, meeting_remarks, lost_reason, tries, next_try_at, parked_at, last_try_at \
         from app.sales_people where id = $1",
    )
    .bind(person.as_uuid())
    .fetch_optional(conn)
    .await
}

/// Put the lead back as `b` says (undoing an outcome). A lead put back at a status that counts no
/// tries, or closed, has no retry and is not parked, whatever the snapshot says (data #6, round
/// 4): 0144 cleared those on qualified leads with no history entry, so a snapshot taken before
/// it would park the lead again. The lane is the status's lane now ([`lane_now`]), not the
/// snapshot's (round 5, 1.2): a lead saved at Not contactable before 0144 closed it, or at a
/// status an Admin has moved to the closed lane since, comes back closed, with no retry and no
/// next action (as the move to the closed lane left its other leads). A lead put back closed has
/// no tries either (round 6, 1.3): reopened later, it starts again.
pub async fn restore(
    conn: &mut PgConnection,
    person: SalesPersonId,
    b: &Before,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    let lane = lane_now(conn, person, &b.status, &b.lane).await?;
    let (next_try_at, parked_at) = retry_fits(&b.status, &lane, b.next_try_at, b.parked_at);
    let tries = tries_fit(&lane, b.tries);
    // Closed since the snapshot: the next action went with the move to the closed lane.
    let closed_since = lane == Lane::Closed.as_str() && b.lane != lane;
    let (follow_up_on, follow_up_time, follow_up_action, waiting_for) = if closed_since {
        (None, None, None, None)
    } else {
        (
            b.follow_up_on,
            b.follow_up_time,
            b.follow_up_action.clone(),
            b.waiting_for.clone(),
        )
    };
    sqlx::query(
        "update app.sales_people set status = $2, lane = $3, follow_up_on = $4, \
           follow_up_time = $5, follow_up_action = $6, waiting_for = $7, meeting_at = $8, \
           meeting_remarks = $9, lost_reason = $10, tries = $11, next_try_at = $12, \
           parked_at = $13, updated_at = $14, last_try_at = $15 \
         where id = $1",
    )
    .bind(person.as_uuid())
    .bind(&b.status)
    .bind(&lane)
    .bind(follow_up_on)
    .bind(follow_up_time)
    .bind(&follow_up_action)
    .bind(&waiting_for)
    .bind(b.meeting_at)
    .bind(&b.meeting_remarks)
    .bind(&b.lost_reason)
    .bind(tries)
    .bind(next_try_at)
    .bind(parked_at)
    .bind(now)
    .bind(b.last_try_at)
    .execute(&mut *conn)
    .await?;
    super::reminders::sync_person(conn, person, now).await
}

/// The lane `status` has now in `person`'s studio, for putting saved values back (an outcome's
/// Undo or Change, a bulk Undo): a snapshot's lane may be out of date (round 5, 1.2). `saved` when
/// the status is gone (the write then refuses it as before).
pub async fn lane_now(
    conn: &mut PgConnection,
    person: SalesPersonId,
    status: &str,
    saved: &str,
) -> Result<String, sqlx::Error> {
    sqlx::query_scalar(
        "select coalesce((select s.lane from app.sales_statuses s \
                            join app.sales_people p on p.studio_id = s.studio_id \
                          where p.id = $1 and s.code = $2), $3)",
    )
    .bind(person.as_uuid())
    .bind(status)
    .bind(saved)
    .fetch_one(conn)
    .await
}

/// May a lead at `status` in `lane` have a retry date and be parked? Only when the status counts
/// tries and the lead is open (invariants SA1–SA3).
pub fn may_retry(status: &str, lane: &str) -> bool {
    domain::sales::status::counts_tries(status) && lane != Lane::Closed.as_str()
}

/// The retry date and parked time a lead at `status` in `lane` may keep ([`may_retry`]): for
/// every put-back of saved values.
pub fn retry_fits(
    status: &str,
    lane: &str,
    next_try_at: Option<DateTime<Utc>>,
    parked_at: Option<DateTime<Utc>>,
) -> (Option<DateTime<Utc>>, Option<DateTime<Utc>>) {
    if may_retry(status, lane) {
        (next_try_at, parked_at)
    } else {
        (None, None)
    }
}

/// The tries a lead in `lane` may keep when saved values are put back: none when closed (round
/// 6, 1.3: invariant SA11), as a change to a closed status leaves it.
pub fn tries_fit(lane: &str, tries: i32) -> i32 {
    if lane == Lane::Closed.as_str() {
        0
    } else {
        tries
    }
}

/// Of `ids`, the parked open leads a move to `to` would give a new rep (read before the move,
/// with no lock: the move takes the company's lock first); [`unpark_moved`] takes them after it.
/// None when `to` is nobody (round 6, 1.2: sdr #2): an unassigned lead is on no rep's Today and
/// the morning top-up hands out only fresh leads, so it stays in Parked, where the sales manager
/// sees it.
pub async fn parked_moving(
    conn: &mut PgConnection,
    ids: &[Uuid],
    to: Option<UserId>,
) -> Result<Vec<Uuid>, sqlx::Error> {
    sqlx::query_scalar(
        "select id from app.sales_people \
         where id = any($1) and parked_at is not null and lane <> 'closed' \
           and $2::uuid is not null and owner_id is distinct from $2 \
         order by id",
    )
    .bind(ids)
    .bind(to.map(|u| u.as_uuid()))
    .fetch_all(conn)
    .await
}

/// A parked lead the sales manager moved to another rep starts again with that rep (sdr #4,
/// round 4): [`start_afresh`], free to move on again. Only the manager's moves (Assign, the
/// table's bulk move, a leaver's Hand over, a market change that gives the lead to someone else:
/// round 5, 1.6); the rule's reshuffle and the closer keep the lead as it is.
pub async fn unpark_moved(
    conn: &mut PgConnection,
    ids: &[Uuid],
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    start_afresh(conn, ids, true, now).await.map(|_| ())
}

/// The one fresh start of a parked lead (round 5, 1.6), for the manager's moves and Parked's
/// "Bring back" alike: no tries, not parked, due from the start of its owner's next working day
/// (the owner's working days and the studio's holidays; with no owner, the default day). `free`:
/// it may be moved on by the rule again (`reshuffled_at` cleared), as after a manager's move;
/// Bring back keeps a lead the rule moved once from being moved again. Open parked leads of `ids`
/// with an owner only (round 6, 1.2: a lead with no rep stays in Parked, as nobody's Today would
/// take it); answers them. The owner's days are read once per owner, and each owner's leads are
/// written in one update.
pub async fn start_afresh(
    conn: &mut PgConnection,
    ids: &[Uuid],
    free: bool,
    now: DateTime<Utc>,
) -> Result<Vec<Uuid>, sqlx::Error> {
    use domain::sales::day::{day_bounds, local_day, zone_or_default};
    let rows: Vec<(Uuid, Option<Uuid>)> = sqlx::query_as(
        "select id, owner_id from app.sales_people \
         where id = any($1) and parked_at is not null and lane <> 'closed' \
           and owner_id is not null order by id for update",
    )
    .bind(ids)
    .fetch_all(&mut *conn)
    .await?;
    let mut by_owner: std::collections::BTreeMap<Option<Uuid>, Vec<Uuid>> =
        std::collections::BTreeMap::new();
    for (id, owner) in &rows {
        by_owner.entry(*owner).or_default().push(*id);
    }
    // The holidays are read a year either way, so the default zone's day is near enough.
    let around = local_day(now, zone_or_default(None, None));
    for (owner, ids) in by_owner {
        let (days, rep_day) =
            super::day::retry::working_days(conn, owner.map(UserId), around).await?;
        let zone = zone_or_default(Some(&rep_day.time_zone), None);
        let today = local_day(now, zone);
        let mut next = today.succ_opt().unwrap_or(today);
        for _ in 0..400 {
            if days.is_working(next) {
                break;
            }
            next = next.succ_opt().unwrap_or(next);
        }
        let (start, _) = day_bounds(next, zone);
        sqlx::query(
            "update app.sales_people set tries = 0, parked_at = null, \
               reshuffled_at = case when $4 then null else reshuffled_at end, \
               next_try_at = $2, updated_at = $3 where id = any($1)",
        )
        .bind(&ids)
        .bind(start)
        .bind(now)
        .bind(free)
        .execute(&mut *conn)
        .await?;
    }
    Ok(rows.into_iter().map(|(id, _)| id).collect())
}

/// Mark a Status history entry as a change that was not a call with the lead (a bulk change,
/// a hand-set status with no number or already on record as a call): My numbers
/// (`app.sales_rep_calls`) does not count it as a call from the rep's phone.
pub async fn mark_no_call(conn: &mut PgConnection, entry: Uuid) -> Result<(), sqlx::Error> {
    sqlx::query(
        "update app.sales_timeline set data = data || '{\"no_call\": true}'::jsonb where id = $1",
    )
    .bind(entry)
    .execute(conn)
    .await?;
    Ok(())
}

/// The outcome `entry` handed the lead on (parked it, moved it to another rep, asked the closer):
/// it cannot be undone.
pub async fn mark_handed_on(conn: &mut PgConnection, entry: Uuid) -> Result<(), sqlx::Error> {
    sqlx::query(
        "update app.sales_timeline set data = data || '{\"handed_on\": true}'::jsonb where id = $1",
    )
    .bind(entry)
    .execute(conn)
    .await?;
    Ok(())
}
