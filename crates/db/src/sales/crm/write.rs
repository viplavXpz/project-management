//! Creating and editing people, companies, numbers and notes.
//!
//! "Already exists" checks never reveal another rep's record: a duplicate among what the caller can
//! see is named; one among what they cannot see answers only [`CreateError::WithSalesTeam`], through
//! the narrow definer functions of migration 0056.

use chrono::{DateTime, NaiveDate, NaiveTime, Utc};
use domain::ids::{StudioId, UserId};
use domain::sales::crm::dupe;
use domain::sales::crm::record::ParsedPhone;
use domain::sales::ids::{SalesCompanyId, SalesPersonId};
use domain::sales::phone::zone_for_country;
use domain::sales::status::FollowUpAction;
use domain::sales::timeline::{EntryKind, NewEntry};
use serde_json::json;
use sqlx::{PgConnection, Postgres, QueryBuilder};
use uuid::Uuid;

use crate::sales::crm::numbers;
use crate::sales::people::{self, PHONE_COLS, PersonRow, PhoneRow};
use crate::sales::timeline;

/// Who is writing, as far as ownership goes.
#[derive(Debug, Clone, Copy)]
pub struct Actor {
    pub user: UserId,
    pub studio: StudioId,
    /// Holds `sales.see_all` (the sales lead, Admin): what they create is not theirs but the pool's.
    pub sees_all: bool,
}

impl Actor {
    /// The owner of a record the actor creates with no company to follow.
    fn owns_new(&self) -> Option<Uuid> {
        (!self.sees_all).then(|| self.user.as_uuid())
    }
}

#[derive(Debug, thiserror::Error)]
pub enum CreateError {
    /// The company does not exist or may not be used (404).
    #[error("not found")]
    NotFound,
    /// The caller's own record has the same email or number (409 `duplicate`, names it).
    #[error("duplicate")]
    Duplicate(Uuid),
    /// Someone else holds it (409 `with_sales_team`, names nothing).
    #[error("with_sales_team")]
    WithSalesTeam,
    /// A company the caller sees has the same name once case, punctuation and legal words (Ltd,
    /// Pvt, Inc ...) are left out (409 `similar`, names it; "add anyway" skips this check).
    #[error("similar")]
    Similar(Uuid, String),
    #[error(transparent)]
    Db(#[from] sqlx::Error),
}

/// Take the advisory lock of each key, in order, until the transaction ends: two creates with a
/// key in common run one after the other, and the second sees the first's row.
async fn lock_keys(
    conn: &mut PgConnection,
    studio: StudioId,
    keys: &[String],
) -> Result<(), sqlx::Error> {
    for key in keys {
        sqlx::query("select pg_advisory_xact_lock(hashtextextended($1, 0))")
            .bind(format!("{studio}:{key}"))
            .execute(&mut *conn)
            .await?;
    }
    Ok(())
}

/// Which company a new person goes to.
#[derive(Debug, Clone)]
pub enum CompanyRef {
    None,
    Existing(SalesCompanyId),
    /// By name: the caller's own company of that name is used, otherwise one is created.
    Named(String),
}

#[derive(Debug, Clone)]
pub struct NewPerson {
    pub name: String,
    pub company: CompanyRef,
    pub job_title: Option<String>,
    pub email: Option<String>,
    pub phones: Vec<ParsedPhone>,
    pub linkedin_url: Option<String>,
    pub location: Option<String>,
    pub country: Option<String>,
    /// Start with a next action (CRM feedback, 14 Dec: "emailed them, back in two days").
    pub next_action: Option<NextActionInput>,
    /// The rep who gets the lead (Add lead, 17 Dec: the sales lead's or an Admin's choice). The
    /// caller has checked that they may give leads out and that this is a sales rep. `None`: the
    /// creator's, or the pool's when the creator sees everything (as before).
    pub owner: Option<UserId>,
    /// The list the lead joins (the pool's top-up reads lists in order).
    pub list: Option<Uuid>,
    /// Where the lead came from ("Referral", "Event"); `None` is [`ADDED_BY_HAND`].
    pub data_source: Option<String>,
    /// The first note on the lead's Activity (already cleaned).
    pub note: Option<String>,
    /// What is known of the company when `company` names a new one (used only if it is made).
    pub company_facts: CompanyFacts,
    /// Refuse a new company whose name is near one the caller sees (409 `similar`, names it),
    /// as Add company does; the caller then picks that one or sends again without this.
    pub check_company: bool,
}

/// The source of a lead added by hand (shown as is in the brief's "Came from" and the Leads
/// table's Source; it was `manual` before 17 Dec, see migration 0114).
pub const ADDED_BY_HAND: &str = "Added by hand";

/// A new company's website, location and country, given with its first lead.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CompanyFacts {
    pub website: Option<String>,
    pub location: Option<String>,
    pub country: Option<String>,
}

/// A next action given with a new lead.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NextActionInput {
    pub on: NaiveDate,
    pub time: Option<NaiveTime>,
    pub action: FollowUpAction,
    /// What we are waiting for, already cleaned (at most 200 characters).
    pub waiting_for: Option<String>,
}

/// The company named `name` among the caller's visible ones (a client first).
async fn visible_company_named(
    conn: &mut PgConnection,
    studio: StudioId,
    name: &str,
) -> Result<Option<Uuid>, sqlx::Error> {
    sqlx::query_scalar(
        "select id from app.companies where studio_id = $1 and lower(name) = lower(btrim($2)) \
         order by client_since is null, created_at, id limit 1",
    )
    .bind(studio.as_uuid())
    .bind(name)
    .fetch_optional(conn)
    .await
}

/// The company name as compared for "looks like": lower case, no punctuation, single spaces, and
/// no trailing legal words (Pvt, Private, Ltd, Limited, Inc, LLC, LLP, Co, Corp, GmbH). SQL, so
/// the stored name and the typed one are cleaned by the same rule.
const CLEAN_NAME: &str = "regexp_replace(btrim(regexp_replace(regexp_replace(lower({}), '[^[:alnum:][:space:]]', '', 'g'), '\\s+', ' ', 'g')), '( (pvt|private|ltd|limited|inc|llc|llp|co|corp|gmbh))+$', '')";

/// A company the caller sees whose cleaned name equals the cleaned `name` (not the same name).
async fn similar_company_named(
    conn: &mut PgConnection,
    studio: StudioId,
    name: &str,
) -> Result<Option<(Uuid, String)>, sqlx::Error> {
    let stored = CLEAN_NAME.replace("{}", "c.name");
    let typed = CLEAN_NAME.replace("{}", "$2");
    sqlx::query_as(&format!(
        "select c.id, c.name from app.companies c where c.studio_id = $1 and {typed} <> '' \
         and {stored} = {typed} order by c.client_since is null, c.created_at, c.id limit 1"
    ))
    .bind(studio.as_uuid())
    .bind(name)
    .fetch_optional(conn)
    .await
}

/// A new person, with their numbers. Atomic: either all of it is saved or none.
pub async fn create_person(
    conn: &mut PgConnection,
    actor: &Actor,
    new: &NewPerson,
    now: DateTime<Utc>,
) -> Result<SalesPersonId, CreateError> {
    let valid_numbers: Vec<String> = new
        .phones
        .iter()
        .filter(|p| p.valid)
        .map(|p| p.e164.clone())
        .collect();
    let mut keys = dupe::key(new.email.as_deref(), &valid_numbers);
    if let CompanyRef::Named(name) = &new.company {
        keys.push(dupe::company_key(name));
        keys.sort();
    }
    lock_keys(conn, actor.studio, &keys).await?;

    // The same person among what the caller can see: say which.
    let own: Option<Uuid> = sqlx::query_scalar(
        "select p.id from app.sales_people p \
         where p.studio_id = $1 \
           and (($2::text is not null and p.id in (select k from app.sales_people_by_keys( \
                     array[app.sales_email_key($2::text)], '{}'::text[], '{}'::text[]) k)) \
                or exists (select 1 from app.sales_phones ph \
                           where ph.person_id = p.id and ph.valid and ph.e164 = any($3))) \
         order by p.id limit 1",
    )
    .bind(actor.studio.as_uuid())
    .bind(new.email.as_deref())
    .bind(&valid_numbers)
    .fetch_optional(&mut *conn)
    .await?;
    if let Some(id) = own {
        return Err(CreateError::Duplicate(id));
    }
    // Among what they cannot: only that it is taken.
    let taken: bool = sqlx::query_scalar("select app.sales_person_taken($1, $2)")
        .bind(new.email.as_deref())
        .bind(&valid_numbers)
        .fetch_one(&mut *conn)
        .await?;
    if taken {
        return Err(CreateError::WithSalesTeam);
    }

    let company: Option<Uuid> = match &new.company {
        CompanyRef::None => None,
        CompanyRef::Existing(id) => Some(
            people::company(conn, *id)
                .await?
                .ok_or(CreateError::NotFound)?
                .id,
        ),
        // Any company of that name, whoever works it (15 Dec): it becomes visible to the
        // caller through this person; the other reps' people there stay hidden.
        CompanyRef::Named(name) => {
            if new.check_company
                && visible_company_named(conn, actor.studio, name)
                    .await?
                    .is_none()
                && crate::companies::find_for_sales(conn, name)
                    .await?
                    .is_none()
                && let Some((id, near)) = similar_company_named(conn, actor.studio, name).await?
            {
                return Err(CreateError::Similar(id, near));
            }
            Some(company_with_facts(conn, actor, name, &new.company_facts, now).await?)
        }
    };
    if let Some(list) = new.list {
        let seen: bool =
            sqlx::query_scalar("select exists (select 1 from app.sales_lists where id = $1)")
                .bind(list)
                .fetch_one(&mut *conn)
                .await?;
        if !seen {
            return Err(CreateError::NotFound);
        }
    }

    let main_country = new
        .phones
        .iter()
        .find(|p| p.is_main && p.valid)
        .and_then(|p| p.country.clone());
    let country = new.country.clone().or(main_country);
    let zone = country.as_deref().and_then(zone_for_country);
    // The creator owns what they make (the sales lead's goes to the pool), at a company or not.
    let owner = actor.owns_new();
    let source = new.data_source.as_deref().unwrap_or(ADDED_BY_HAND);
    let id: Uuid = sqlx::query_scalar(
        "insert into app.sales_people (studio_id, company_id, owner_id, name, job_title, email, \
           linkedin_url, location, country, time_zone, data_source, list_id, created_at, \
           updated_at, status) \
         values ($1, $2, $3, $4, $5, $6::public.citext, $7, $8, $9, $10, $12, $13, $11, $11, 'FU') \
         returning id",
    )
    .bind(actor.studio.as_uuid())
    .bind(company)
    .bind(owner)
    .bind(&new.name)
    .bind(&new.job_title)
    .bind(&new.email)
    .bind(&new.linkedin_url)
    .bind(&new.location)
    .bind(&country)
    .bind(zone)
    .bind(now)
    .bind(source)
    .bind(new.list)
    .fetch_one(&mut *conn)
    .await?;
    if let Some(n) = &new.next_action {
        sqlx::query(
            "update app.sales_people set follow_up_on = $2, follow_up_time = $3, \
             follow_up_action = $4, waiting_for = $5 where id = $1",
        )
        .bind(id)
        .bind(n.on)
        .bind(n.time)
        .bind(n.action.as_str())
        .bind(&n.waiting_for)
        .execute(&mut *conn)
        .await?;
        timeline::add(
            conn,
            actor.studio,
            &NewEntry {
                person: SalesPersonId(id),
                at: now,
                actor: Some(actor.user),
                kind: EntryKind::NextAction,
                summary: next_action_summary(
                    Some(n.on),
                    n.time,
                    Some(n.action),
                    n.waiting_for.as_deref(),
                ),
                data: json!({ "to": { "on": n.on, "time": n.time, "action": n.action.as_str(),
                                      "waiting_for": n.waiting_for } }),
                ref_id: None,
            },
        )
        .await?;
    }
    for p in &new.phones {
        sqlx::query(
            "insert into app.sales_phones (studio_id, person_id, e164, is_main, raw, valid, \
               usable, kind) \
             values ($1, $2, $3, $4, $5, $6, $7, $8)",
        )
        .bind(actor.studio.as_uuid())
        .bind(id)
        .bind(&p.e164)
        .bind(p.is_main && !p.hidden())
        .bind(&p.raw)
        .bind(p.valid)
        .bind(p.usable)
        .bind(p.kind.as_str())
        .execute(&mut *conn)
        .await?;
    }
    let person = SalesPersonId(id);
    if let Some(text) = &new.note {
        timeline::add(
            conn,
            actor.studio,
            &NewEntry {
                person,
                at: now,
                actor: Some(actor.user),
                kind: EntryKind::Note,
                summary: text.clone(),
                data: json!({}),
                ref_id: None,
            },
        )
        .await?;
    }
    // Given to a rep (the sales lead's choice on Add lead): the same move as "Move to…", so the
    // rep's history says who gave it and the audit has it.
    if let Some(rep) = new.owner
        && owner != Some(rep.as_uuid())
    {
        people::assign_person(conn, Some(actor.user), person, Some(rep), now).await?;
    }
    let owner_now: Option<Uuid> =
        sqlx::query_scalar("select owner_id from app.sales_people where id = $1")
            .bind(id)
            .fetch_one(&mut *conn)
            .await?;
    people::hint_person(conn, actor.studio, owner_now.map(UserId), person).await?;
    Ok(person)
}

/// The company a person in sales means by `name`: one they see, else any of that name, else
/// a new prospect.
async fn company_for_name(
    conn: &mut PgConnection,
    actor: &Actor,
    name: &str,
    now: DateTime<Utc>,
) -> Result<Uuid, sqlx::Error> {
    company_with_facts(conn, actor, name, &CompanyFacts::default(), now).await
}

/// [`company_for_name`], with what is known of the company if it has to be made (a company that
/// exists keeps its own facts).
async fn company_with_facts(
    conn: &mut PgConnection,
    actor: &Actor,
    name: &str,
    facts: &CompanyFacts,
    now: DateTime<Utc>,
) -> Result<Uuid, sqlx::Error> {
    if let Some(id) = visible_company_named(conn, actor.studio, name).await? {
        return Ok(id);
    }
    if let Some(id) = crate::companies::find_for_sales(conn, name).await? {
        return Ok(id);
    }
    insert_company(conn, name, facts, now).await
}

async fn insert_company(
    conn: &mut PgConnection,
    name: &str,
    facts: &CompanyFacts,
    now: DateTime<Utc>,
) -> Result<Uuid, sqlx::Error> {
    let new = crate::companies::NewCompany {
        name: name.to_string(),
        website: facts.website.clone(),
        location: facts.location.clone(),
        country: facts.country.clone(),
        ..Default::default()
    };
    crate::companies::create(conn, &new, now)
        .await
        .map_err(|e| match e {
            crate::companies::Fail::Db(d) => d,
            other => sqlx::Error::Protocol(other.to_string()),
        })
}

#[derive(Debug, Clone, Default)]
pub struct NewCompany {
    pub name: String,
    pub website: Option<String>,
    pub location: Option<String>,
    pub country: Option<String>,
    pub segment: Option<String>,
    pub sub_segment: Option<String>,
    pub notes: Option<String>,
    /// The caller was told of a company with a near name and chose to add this one anyway.
    pub add_anyway: bool,
}

/// A new company. The same name among what the caller sees is named, among what they do not
/// see answers only that it is taken.
pub async fn create_company(
    conn: &mut PgConnection,
    actor: &Actor,
    new: &NewCompany,
    now: DateTime<Utc>,
) -> Result<SalesCompanyId, CreateError> {
    lock_keys(conn, actor.studio, &[dupe::company_key(&new.name)]).await?;
    if let Some(id) = visible_company_named(conn, actor.studio, &new.name).await? {
        return Err(CreateError::Duplicate(id));
    }
    let hidden: bool = sqlx::query_scalar("select app.sales_company_taken($1)")
        .bind(&new.name)
        .fetch_one(&mut *conn)
        .await?;
    if hidden {
        return Err(CreateError::WithSalesTeam);
    }
    if !new.add_anyway
        && let Some((id, name)) = similar_company_named(conn, actor.studio, &new.name).await?
    {
        return Err(CreateError::Similar(id, name));
    }
    let made = crate::companies::NewCompany {
        name: new.name.clone(),
        website: new.website.clone(),
        location: new.location.clone(),
        country: new.country.clone(),
        as_client: false,
    };
    let id = crate::companies::create(conn, &made, now)
        .await
        .map_err(company_fail)?;
    if new.segment.is_some() || new.sub_segment.is_some() || new.notes.is_some() {
        crate::companies::set_sales(
            conn,
            id,
            new.segment.as_deref(),
            new.sub_segment.as_deref(),
            new.notes.as_deref(),
            now,
        )
        .await
        .map_err(company_fail)?;
    }
    sqlx::query("select app.sales_live_hint(null, 'sales_board', null)")
        .execute(conn)
        .await?;
    Ok(SalesCompanyId(id))
}

fn company_fail(e: crate::companies::Fail) -> CreateError {
    match e {
        crate::companies::Fail::Db(d) => CreateError::Db(d),
        crate::companies::Fail::NotFound => CreateError::NotFound,
        other => CreateError::Db(sqlx::Error::Protocol(other.to_string())),
    }
}

#[derive(Debug, thiserror::Error)]
pub enum PatchError {
    /// Not there, or not the caller's to see or write (404).
    #[error("not found")]
    NotFound,
    /// Changed by someone since the caller read it (409 `stale`).
    #[error("stale")]
    Stale,
    /// The company named does not exist or the caller may not use it (404, as on create).
    #[error("company not found")]
    CompanyNotFound,
    /// A company of that name is with someone the caller does not see (409 `with_sales_team`).
    #[error("with_sales_team")]
    WithSalesTeam,
    /// Another client has that name (409 `name_taken`).
    #[error("name_taken")]
    NameTaken,
    /// The list does not exist (404).
    #[error("list not found")]
    ListNotFound,
    /// The person's status needs a follow-up date, so it cannot be cleared (422
    /// `follow_up_date_required`).
    #[error("follow_up_date_required")]
    FollowUpRequired,
    /// A next action on a closed lead (422 `lead_closed`).
    #[error("lead_closed")]
    LeadClosed,
    /// A next action on a parked lead (422 `lead_parked`).
    #[error("lead_parked")]
    LeadParked,
    #[error(transparent)]
    Db(#[from] sqlx::Error),
}

/// A person's new company in a [`PersonPatch`].
#[derive(Debug, Clone)]
pub enum CompanyChange {
    /// No company (the company itself stays, even with nobody left at it).
    Clear,
    /// A company the caller sees.
    Existing(SalesCompanyId),
    /// By name: one the caller sees, else any of that name, else a new one.
    Named(String),
}

/// Fields of a person a rep may edit. `None`: leave; `Some(None)`: clear.
#[derive(Debug, Clone, Default)]
pub struct PersonPatch {
    pub name: Option<String>,
    pub job_title: Option<Option<String>>,
    pub email: Option<Option<String>>,
    pub linkedin_url: Option<Option<String>>,
    pub location: Option<Option<String>>,
    pub country: Option<Option<String>>,
    pub time_zone: Option<Option<String>>,
    pub lead_category: Option<Option<String>>,
    pub data_source: Option<Option<String>>,
    pub do_not_contact: Option<bool>,
    pub whatsapp_opt_out: Option<bool>,
    pub email_opt_out: Option<bool>,
    pub company: Option<CompanyChange>,
    pub list_id: Option<Option<Uuid>>,
    pub follow_up_on: Option<Option<NaiveDate>>,
    pub follow_up_time: Option<Option<NaiveTime>>,
    /// "Set next action" (CRM feedback, 14 Dec): what to do and what we are waiting for, with the
    /// follow-up above. A patch that sends either writes one `next_action` history entry.
    pub follow_up_action: Option<Option<FollowUpAction>>,
    /// Already cleaned (trimmed, at most 200 characters).
    pub waiting_for: Option<Option<String>>,
}

fn set_text(
    q: &mut QueryBuilder<'_, Postgres>,
    column: &str,
    value: &Option<Option<String>>,
    cast: &str,
) {
    if let Some(v) = value {
        q.push(format!(", {column} = ")).push_bind(v.clone());
        q.push(cast);
    }
}

/// "Next action: Email on Thu 18 Dec · waiting for a reply", "Next action: Call on Thu 18 Dec
/// 15:30". The waiting-for reads as part of the sentence ([`waiting_words`]).
pub fn next_action_summary(
    on: Option<NaiveDate>,
    time: Option<NaiveTime>,
    action: Option<FollowUpAction>,
    waiting_for: Option<&str>,
) -> String {
    let Some(on) = on else {
        return "Next action removed".to_string();
    };
    let what = action.unwrap_or(FollowUpAction::Call).label();
    let mut s = format!("Next action: {what} on {}", follow_up_text(on, time));
    if let Some(w) = waiting_for.filter(|w| !w.is_empty()) {
        s.push_str(" · waiting for ");
        s.push_str(&waiting_words(w));
    }
    s
}

/// "A reply to my email" reads "a reply to my email" after "waiting for", "Costing approval or
/// PO" reads "costing approval or PO"; words starting with an abbreviation ("PO from Ravi",
/// "NDA signed") stay as typed.
pub fn waiting_words(w: &str) -> String {
    let mut chars = w.chars();
    match (chars.next(), chars.next()) {
        (Some(a), Some(b)) if a.is_uppercase() && !b.is_uppercase() => a
            .to_lowercase()
            .chain(std::iter::once(b))
            .chain(chars)
            .collect(),
        _ => w.to_string(),
    }
}

/// "Mon 14 Dec", or "Mon 14 Dec 15:30" with a time.
pub fn follow_up_text(on: NaiveDate, time: Option<NaiveTime>) -> String {
    let day = on.format("%a %-d %b").to_string();
    match time {
        Some(t) => format!("{day} {}", t.format("%H:%M")),
        None => day,
    }
}

/// The history line of a change of the next action's day (17 Dec: "Next action", one word).
pub fn follow_up_summary(
    from: (Option<NaiveDate>, Option<NaiveTime>),
    to: (Option<NaiveDate>, Option<NaiveTime>),
) -> String {
    match (from.0, to.0) {
        (Some(a), Some(b)) => format!(
            "Next action moved from {} to {}",
            follow_up_text(a, from.1),
            follow_up_text(b, to.1)
        ),
        (None, Some(b)) => format!("Next action set for {}", follow_up_text(b, to.1)),
        (Some(a), None) => format!("Next action removed (was {})", follow_up_text(a, from.1)),
        (None, None) => "Next action removed".to_string(),
    }
}

/// A "changed in a cell" history entry (`EntryKind::Change`).
#[allow(clippy::too_many_arguments)]
async fn change_entry(
    conn: &mut PgConnection,
    studio: StudioId,
    actor: Option<UserId>,
    person: SalesPersonId,
    field: &str,
    summary: String,
    data: serde_json::Value,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    let mut d = data;
    if let Some(o) = d.as_object_mut() {
        o.insert("field".into(), json!(field));
    }
    timeline::add(
        conn,
        studio,
        &NewEntry {
            person,
            at: now,
            actor,
            kind: EntryKind::Change,
            summary,
            data: d,
            ref_id: None,
        },
    )
    .await?;
    Ok(())
}

async fn company_name(
    conn: &mut PgConnection,
    id: Option<Uuid>,
) -> Result<Option<String>, sqlx::Error> {
    match id {
        None => Ok(None),
        Some(id) => {
            sqlx::query_scalar("select name from app.companies where id = $1")
                .bind(id)
                .fetch_optional(conn)
                .await
        }
    }
}

async fn list_name(
    conn: &mut PgConnection,
    id: Option<Uuid>,
) -> Result<Option<String>, sqlx::Error> {
    match id {
        None => Ok(None),
        Some(id) => {
            sqlx::query_scalar("select name from app.sales_lists where id = $1")
                .bind(id)
                .fetch_optional(conn)
                .await
        }
    }
}

pub fn list_summary(from: Option<&str>, to: Option<&str>) -> String {
    match (from, to) {
        (Some(a), Some(b)) => format!("List changed from {a} to {b}"),
        (None, Some(b)) => format!("Added to the list {b}"),
        (Some(a), None) => format!("Taken off the list {a}"),
        (None, None) => "List cleared".to_string(),
    }
}

/// The company a patch moves the person to (checked, made when new), as its id.
async fn resolve_company(
    conn: &mut PgConnection,
    actor: &Actor,
    change: &CompanyChange,
    now: DateTime<Utc>,
) -> Result<Option<Uuid>, PatchError> {
    match change {
        CompanyChange::Clear => Ok(None),
        CompanyChange::Existing(id) => {
            let c = people::company(conn, *id)
                .await?
                .ok_or(PatchError::CompanyNotFound)?;
            Ok(Some(c.id))
        }
        CompanyChange::Named(name) => {
            lock_keys(conn, actor.studio, &[dupe::company_key(name)]).await?;
            Ok(Some(company_for_name(conn, actor, name, now).await?))
        }
    }
}

/// Edit a person, only when they have not changed since `expected` (their `updated_at` as the
/// caller read it). Returns the saved row. A company, list or follow-up change writes a history
/// entry (and an Owner entry when the company's owner takes the person over).
pub async fn patch_person(
    conn: &mut PgConnection,
    actor: &Actor,
    person: SalesPersonId,
    expected: DateTime<Utc>,
    patch: &PersonPatch,
    now: DateTime<Utc>,
) -> Result<PersonRow, PatchError> {
    let before = people::person(conn, person)
        .await?
        .ok_or(PatchError::NotFound)?;
    if before.updated_at != expected {
        return Err(PatchError::Stale);
    }
    // Clearing the follow-up date of a status that needs one is refused, as on the status form.
    if matches!(patch.follow_up_on, Some(None)) {
        let needs = people::status_def(conn, &before.status)
            .await?
            .is_some_and(|d| d.needs_follow_up);
        if needs {
            return Err(PatchError::FollowUpRequired);
        }
    }
    // "Set next action": never on a closed or parked lead.
    let next_touched = patch.follow_up_action.is_some() || patch.waiting_for.is_some();
    if next_touched {
        if before.lane == "closed" {
            return Err(PatchError::LeadClosed);
        }
        if before.parked_at.is_some() {
            return Err(PatchError::LeadParked);
        }
    }
    let new_company: Option<Option<Uuid>> = match &patch.company {
        None => None,
        Some(c) => Some(resolve_company(conn, actor, c, now).await?),
    };
    // The company names, read before the person moves: a rep sees a prospect only through a
    // person of theirs there, so the one left behind may be out of sight afterwards.
    let (from_company_name, to_company_name) = match new_company {
        Some(now_company) if now_company != before.company_id => (
            company_name(conn, before.company_id).await?,
            company_name(conn, now_company).await?,
        ),
        _ => (None, None),
    };
    if let Some(Some(list)) = patch.list_id {
        let there: bool =
            sqlx::query_scalar("select exists (select 1 from app.sales_lists where id = $1)")
                .bind(list)
                .fetch_one(&mut *conn)
                .await?;
        if !there {
            return Err(PatchError::ListNotFound);
        }
    }
    let mut q: QueryBuilder<Postgres> =
        QueryBuilder::new("update app.sales_people set updated_at = ");
    q.push_bind(now);
    if let Some(name) = &patch.name {
        q.push(", name = ").push_bind(name.clone());
    }
    set_text(&mut q, "job_title", &patch.job_title, "");
    set_text(&mut q, "email", &patch.email, "::public.citext");
    // An email saved by the rep is one they confirm, even the same address that bounced, typed
    // again; and the client did share one (the email rules, 23 Dec): the reminder lets the lead go.
    if let Some(new) = &patch.email {
        q.push(", email_bounced = false");
        if new.is_some() {
            q.push(", email_wont_share_at = null");
        }
    }
    set_text(&mut q, "linkedin_url", &patch.linkedin_url, "");
    set_text(&mut q, "location", &patch.location, "");
    set_text(&mut q, "country", &patch.country, "");
    set_text(&mut q, "time_zone", &patch.time_zone, "");
    set_text(&mut q, "lead_category", &patch.lead_category, "");
    set_text(&mut q, "data_source", &patch.data_source, "");
    if let Some(b) = patch.do_not_contact {
        q.push(", do_not_contact = ").push_bind(b);
    }
    if let Some(b) = patch.whatsapp_opt_out {
        q.push(", whatsapp_opt_out = ").push_bind(b);
    }
    if let Some(b) = patch.email_opt_out {
        q.push(", email_opt_out = ").push_bind(b);
    }
    if let Some(c) = new_company {
        q.push(", company_id = ").push_bind(c);
    }
    if let Some(l) = patch.list_id {
        q.push(", list_id = ").push_bind(l);
    }
    // The follow-up: a cleared date clears the time too; a time alone keeps the date.
    let (new_on, new_time) = match (patch.follow_up_on, patch.follow_up_time) {
        (None, None) => (before.follow_up_on, before.follow_up_time),
        (Some(None), _) => (None, None),
        (on, time) => (
            on.unwrap_or(before.follow_up_on),
            time.unwrap_or(before.follow_up_time),
        ),
    };
    let follow_up_touched = patch.follow_up_on.is_some() || patch.follow_up_time.is_some();
    if follow_up_touched {
        q.push(", follow_up_on = ").push_bind(new_on);
        q.push(", follow_up_time = ")
            .push_bind(if new_on.is_some() { new_time } else { None });
        // A new next action cancels the old retry (sdr #11, 23 Dec): it is what happens next. Only
        // a new day or time does (data #4): the dialog sends the date with every change of the
        // action or "waiting for". The count of tries stays (B1, the owner, 24 Dec), and a parked
        // lead comes out of Parked, so the day brings it back to Today; its next miss parks it
        // again (data #5, round 3).
        let new_time_kept = if new_on.is_some() { new_time } else { None };
        if new_on.is_some()
            && (new_on, new_time_kept) != (before.follow_up_on, before.follow_up_time)
        {
            q.push(", next_try_at = null, parked_at = null");
        }
    }
    // The next action goes with the follow-up: set with it, and cleared with a cleared date.
    let before_action = before
        .follow_up_action
        .as_deref()
        .and_then(FollowUpAction::parse);
    let new_action = if new_on.is_none() {
        None
    } else {
        patch.follow_up_action.unwrap_or(before_action)
    };
    let new_waiting = if new_on.is_none() {
        None
    } else {
        patch
            .waiting_for
            .clone()
            .unwrap_or(before.waiting_for.clone())
    };
    if next_touched || (follow_up_touched && new_on.is_none()) {
        q.push(", follow_up_action = ")
            .push_bind(new_action.map(|a| a.as_str()));
        q.push(", waiting_for = ").push_bind(new_waiting.clone());
    }
    // What the rep changed by hand (migration 0123): an import never fills it back.
    let mut edited: Vec<String> = Vec::new();
    // A field counts when its value changes: an Edit form sends every field each time.
    let changed = |new: &Option<Option<String>>, old: &Option<String>| {
        new.as_ref().is_some_and(|v| {
            v.as_deref().map(str::trim).filter(|t| !t.is_empty())
                != old.as_deref().map(str::trim).filter(|t| !t.is_empty())
        })
    };
    let email_changed = patch.email.as_ref().is_some_and(|v| {
        v.as_deref().map(str::to_lowercase) != before.email.as_deref().map(str::to_lowercase)
    });
    for (field, touched) in [
        (
            "name",
            patch.name.as_ref().is_some_and(|n| {
                *n != before.name.split_whitespace().collect::<Vec<_>>().join(" ")
            }),
        ),
        ("job_title", changed(&patch.job_title, &before.job_title)),
        ("email", email_changed),
        (
            "linkedin_url",
            changed(&patch.linkedin_url, &before.linkedin_url),
        ),
        ("location", changed(&patch.location, &before.location)),
        ("country", changed(&patch.country, &before.country)),
        ("time_zone", changed(&patch.time_zone, &before.time_zone)),
        (
            "lead_category",
            changed(&patch.lead_category, &before.lead_category),
        ),
        (
            "data_source",
            changed(&patch.data_source, &before.data_source),
        ),
        (
            "company",
            new_company.is_some_and(|c| c != before.company_id),
        ),
        (
            "do_not_contact",
            patch
                .do_not_contact
                .is_some_and(|b| b != before.do_not_contact),
        ),
    ] {
        if touched {
            edited.push(field.to_string());
        }
    }
    if !edited.is_empty() {
        q.push(", hand_edited = array(select distinct f from unnest(hand_edited || ")
            .push_bind(edited)
            .push("::text[]) f order by f)");
    }
    q.push(" where id = ").push_bind(person.as_uuid());
    q.push(" and updated_at = ").push_bind(expected);
    q.push(" returning studio_id, owner_id");
    let row: Option<(Uuid, Option<Uuid>)> = q
        .build_query_as()
        .fetch_optional(&mut *conn)
        .await
        .map_err(|e| {
            // The database's company rule (a rep placing someone at a company that is not theirs).
            if e.as_database_error()
                .is_some_and(|d| d.message() == "sales_not_found")
            {
                return PatchError::CompanyNotFound;
            }
            PatchError::Db(e)
        })?;
    let Some((studio, owner)) = row else {
        // Not updated: gone from view (404) or changed under the caller (stale).
        return match people::person(conn, person).await? {
            None => Err(PatchError::NotFound),
            Some(_) => Err(PatchError::Stale),
        };
    };
    let studio = StudioId(studio);
    let who = Some(actor.user);
    // Do not contact and the two opt-outs: every change is on the lead's history and in the audit
    // log, with who and when (priv #3). Any rep may turn one off, but never unseen (B6, the
    // owner, 24 Dec).
    for (field, label, was, asked) in [
        (
            "do_not_contact",
            "Do not contact",
            before.do_not_contact,
            patch.do_not_contact,
        ),
        (
            "whatsapp_opt_out",
            "No WhatsApp",
            before.whatsapp_opt_out,
            patch.whatsapp_opt_out,
        ),
        (
            "email_opt_out",
            "No email",
            before.email_opt_out,
            patch.email_opt_out,
        ),
    ] {
        let Some(on) = asked.filter(|b| *b != was) else {
            continue;
        };
        change_entry(
            conn,
            studio,
            who,
            person,
            field,
            format!("{label} turned {}", if on { "on" } else { "off" }),
            json!({ "from": was, "to": on }),
            now,
        )
        .await?;
        crate::audit::record(
            conn,
            crate::audit::AuditEntry {
                actor: Some(actor.user),
                preview_of: None,
                action: "sales.contact_flag_changed",
                target_type: "sales_person",
                target_id: Some(person.as_uuid()),
                data: json!({ "field": field, "from": was, "to": on }),
                at: now,
            },
        )
        .await?;
    }
    if let Some(now_company) = new_company
        && now_company != before.company_id
    {
        let from = from_company_name.clone();
        let to = to_company_name.clone();
        let summary = match (&from, &to) {
            (Some(a), Some(b)) => format!("Company changed from {a} to {b}"),
            (None, Some(b)) => format!("Company set to {b}"),
            (Some(a), None) => format!("Company removed (was {a})"),
            (None, None) => "Company changed".to_string(),
        };
        change_entry(
            conn,
            studio,
            who,
            person,
            "company",
            summary,
            json!({ "from": { "id": before.company_id, "name": from },
                    "to": { "id": now_company, "name": to } }),
            now,
        )
        .await?;
    }
    if owner != before.owner_id {
        timeline::add(
            conn,
            studio,
            &NewEntry {
                person,
                at: now,
                actor: who,
                kind: EntryKind::Owner,
                summary: String::new(),
                data: json!({ "from": before.owner_id, "to": owner, "company_id": new_company.flatten() }),
                ref_id: new_company.flatten(),
            },
        )
        .await?;
        crate::audit::record(
            conn,
            crate::audit::AuditEntry {
                actor: Some(actor.user),
                preview_of: None,
                action: "sales.owner_changed",
                target_type: "sales_person",
                target_id: Some(person.as_uuid()),
                data: json!({ "from": before.owner_id, "to": owner, "with_company": true }),
                at: now,
            },
        )
        .await?;
        if let Some(old) = before.owner_id {
            people::hint_person(conn, studio, Some(UserId(old)), person).await?;
        }
    }
    if let Some(l) = patch.list_id
        && l != before.list_id
    {
        let from = list_name(conn, before.list_id).await?;
        let to = list_name(conn, l).await?;
        change_entry(
            conn,
            studio,
            who,
            person,
            "list",
            list_summary(from.as_deref(), to.as_deref()),
            json!({ "from": { "id": before.list_id, "name": from }, "to": { "id": l, "name": to } }),
            now,
        )
        .await?;
    }
    let after_time = if new_on.is_some() { new_time } else { None };
    if next_touched {
        // One "Next action" entry: planning, not contact (it does not move Last activity).
        timeline::add(
            conn,
            studio,
            &NewEntry {
                person,
                at: now,
                actor: who,
                kind: EntryKind::NextAction,
                summary: next_action_summary(
                    new_on,
                    after_time,
                    new_action,
                    new_waiting.as_deref(),
                ),
                data: json!({
                    "from": { "on": before.follow_up_on, "time": before.follow_up_time,
                              "action": before.follow_up_action, "waiting_for": before.waiting_for },
                    "to": { "on": new_on, "time": after_time,
                            "action": new_action.map(|a| a.as_str()), "waiting_for": new_waiting },
                }),
                ref_id: None,
            },
        )
        .await?;
    } else if follow_up_touched
        && (new_on, after_time) != (before.follow_up_on, before.follow_up_time)
    {
        change_entry(
            conn,
            studio,
            who,
            person,
            "follow_up",
            follow_up_summary(
                (before.follow_up_on, before.follow_up_time),
                (new_on, after_time),
            ),
            json!({ "from": { "on": before.follow_up_on, "time": before.follow_up_time },
                    "to": { "on": new_on, "time": after_time } }),
            now,
        )
        .await?;
    }
    people::hint_person(conn, studio, owner.map(UserId), person).await?;
    people::person(conn, person)
        .await?
        .ok_or(PatchError::NotFound)
}

/// A person's studio, owner and follow-up as `set_follow_up` reads them.
type FollowUpRow = (Uuid, Option<Uuid>, Option<NaiveDate>, Option<NaiveTime>);

/// Set a person's follow-up date and time on their own (the table's bulk change): the same
/// update and history line as a single edit. `Ok(false)` when it was already so.
pub async fn set_follow_up(
    conn: &mut PgConnection,
    actor: UserId,
    person: SalesPersonId,
    on: Option<NaiveDate>,
    time: Option<NaiveTime>,
    now: DateTime<Utc>,
) -> Result<bool, sqlx::Error> {
    let row: Option<FollowUpRow> = sqlx::query_as(
        "select studio_id, owner_id, follow_up_on, follow_up_time from app.sales_people \
         where id = $1 for update",
    )
    .bind(person.as_uuid())
    .fetch_optional(&mut *conn)
    .await?;
    let Some((studio, owner, was_on, was_time)) = row else {
        return Err(sqlx::Error::RowNotFound);
    };
    let time = if on.is_some() { time } else { None };
    if (was_on, was_time) == (on, time) {
        return Ok(false);
    }
    sqlx::query(
        // A cleared date clears its next action too (CRM feedback, 14 Dec); a date set cancels
        // the old retry (sdr #11, 23 Dec), keeps the count of tries (B1, the owner, 24 Dec) and
        // takes the lead out of Parked (data #5, round 3).
        "update app.sales_people set follow_up_on = $2, follow_up_time = $3, updated_at = $4, \
           follow_up_action = case when $2::date is null then null else follow_up_action end, \
           waiting_for = case when $2::date is null then null else waiting_for end, \
           next_try_at = case when $2::date is null then next_try_at end, \
           parked_at = case when $2::date is null then parked_at end \
         where id = $1",
    )
    .bind(person.as_uuid())
    .bind(on)
    .bind(time)
    .bind(now)
    .execute(&mut *conn)
    .await?;
    let studio = StudioId(studio);
    change_entry(
        conn,
        studio,
        Some(actor),
        person,
        "follow_up",
        follow_up_summary((was_on, was_time), (on, time)),
        json!({ "from": { "on": was_on, "time": was_time }, "to": { "on": on, "time": time } }),
        now,
    )
    .await?;
    people::hint_person(conn, studio, owner.map(UserId), person).await?;
    Ok(true)
}

/// Put a person on a list (or off), with the history line. `Ok(false)` when it was already so.
pub async fn set_list(
    conn: &mut PgConnection,
    actor: UserId,
    person: SalesPersonId,
    list: Option<Uuid>,
    now: DateTime<Utc>,
) -> Result<bool, sqlx::Error> {
    let row: Option<(Uuid, Option<Uuid>, Option<Uuid>)> = sqlx::query_as(
        "select studio_id, owner_id, list_id from app.sales_people where id = $1 for update",
    )
    .bind(person.as_uuid())
    .fetch_optional(&mut *conn)
    .await?;
    let Some((studio, owner, was)) = row else {
        return Err(sqlx::Error::RowNotFound);
    };
    if was == list {
        return Ok(false);
    }
    sqlx::query("update app.sales_people set list_id = $2, updated_at = $3 where id = $1")
        .bind(person.as_uuid())
        .bind(list)
        .bind(now)
        .execute(&mut *conn)
        .await?;
    let studio = StudioId(studio);
    let from = list_name(conn, was).await?;
    let to = list_name(conn, list).await?;
    change_entry(
        conn,
        studio,
        Some(actor),
        person,
        "list",
        list_summary(from.as_deref(), to.as_deref()),
        json!({ "from": { "id": was, "name": from }, "to": { "id": list, "name": to } }),
        now,
    )
    .await?;
    people::hint_person(conn, studio, owner.map(UserId), person).await?;
    Ok(true)
}

/// Fields of a company a rep may edit.
#[derive(Debug, Clone, Default)]
pub struct CompanyPatch {
    pub name: Option<String>,
    pub website: Option<Option<String>>,
    pub location: Option<Option<String>>,
    pub country: Option<Option<String>>,
    pub segment: Option<Option<String>>,
    pub sub_segment: Option<Option<String>>,
    pub notes: Option<Option<String>>,
}

pub async fn patch_company(
    conn: &mut PgConnection,
    company: SalesCompanyId,
    expected: DateTime<Utc>,
    patch: &CompanyPatch,
    now: DateTime<Utc>,
) -> Result<crate::sales::people::CompanyRow, PatchError> {
    use crate::companies::{self as co, Fail};
    let fail = |e: Fail| match e {
        Fail::NotFound => PatchError::NotFound,
        Fail::NameTaken => PatchError::NameTaken,
        Fail::InvalidName => PatchError::NotFound,
        Fail::Db(d) => PatchError::Db(d),
    };
    let id = company.as_uuid();
    co::lock(conn, id).await?;
    let before = people::company(conn, company)
        .await?
        .ok_or(PatchError::NotFound)?;
    if before.updated_at != expected {
        return Err(PatchError::Stale);
    }
    if let Some(name) = &patch.name
        && *name != before.name
    {
        co::rename(conn, id, name, now).await.map_err(fail)?;
    }
    if patch.website.is_some() || patch.location.is_some() || patch.country.is_some() {
        let pick = |p: &Option<Option<String>>, was: &Option<String>| match p {
            None => was.clone(),
            Some(v) => v.clone(),
        };
        co::set_details(
            conn,
            id,
            pick(&patch.website, &before.website).as_deref(),
            pick(&patch.location, &before.location).as_deref(),
            pick(&patch.country, &before.country).as_deref(),
            now,
        )
        .await
        .map_err(fail)?;
    }
    if patch.segment.is_some() || patch.sub_segment.is_some() || patch.notes.is_some() {
        let pick = |p: &Option<Option<String>>, was: &Option<String>| match p {
            None => was.clone(),
            Some(v) => v.clone(),
        };
        co::set_sales(
            conn,
            id,
            pick(&patch.segment, &before.segment).as_deref(),
            pick(&patch.sub_segment, &before.sub_segment).as_deref(),
            pick(&patch.notes, &before.notes).as_deref(),
            now,
        )
        .await
        .map_err(fail)?;
    }
    people::company(conn, company)
        .await?
        .ok_or(PatchError::NotFound)
}

#[derive(Debug, thiserror::Error)]
pub enum PhoneError {
    #[error("not found")]
    NotFound,
    /// The person already has this number (409 `phone_exists`).
    #[error("phone_exists")]
    Exists,
    /// Another person the caller sees has this number (409 `duplicate`, names them).
    #[error("duplicate")]
    Duplicate(Uuid),
    /// Someone the caller does not see has this number (409 `with_sales_team`, names nothing).
    #[error("with_sales_team")]
    WithSalesTeam,
    /// A landline, toll-free or other number of no use to sales (422 `not_a_mobile`): a rep
    /// cannot add one or make one main (the owner, 23 Dec).
    #[error("not_a_mobile")]
    NotMobile,
    #[error(transparent)]
    Db(#[from] sqlx::Error),
}

/// The "already with the sales team" check of [`create_person`], for a number given to
/// `person`: the same rules, so a number never ends up on two reps' people (whose replies and
/// incoming calls would then go to whichever was touched last). Another person the caller sees
/// with it is named; one they do not see answers only that it is taken. Invalid numbers are
/// kept as text and not checked, as at create. Takes the number's create lock.
async fn number_free(
    conn: &mut PgConnection,
    studio: StudioId,
    person: SalesPersonId,
    p: &ParsedPhone,
) -> Result<(), PhoneError> {
    if !p.valid {
        return Ok(());
    }
    lock_keys(
        conn,
        studio,
        &dupe::key(None, std::slice::from_ref(&p.e164)),
    )
    .await?;
    let seen: Option<Uuid> = sqlx::query_scalar(
        "select ph.person_id from app.sales_phones ph \
         join app.sales_people p on p.id = ph.person_id \
         where ph.studio_id = $1 and ph.valid and ph.e164 = $2 and ph.person_id <> $3 \
         order by ph.person_id limit 1",
    )
    .bind(studio.as_uuid())
    .bind(&p.e164)
    .bind(person.as_uuid())
    .fetch_optional(&mut *conn)
    .await?;
    if let Some(id) = seen {
        return Err(PhoneError::Duplicate(id));
    }
    // The person's own rows were checked by the caller, so any hit is someone else's.
    let taken: bool = sqlx::query_scalar("select app.sales_person_taken(null, $1)")
        .bind(std::slice::from_ref(&p.e164))
        .fetch_one(&mut *conn)
        .await?;
    if taken {
        return Err(PhoneError::WithSalesTeam);
    }
    Ok(())
}

async fn lock_person(
    conn: &mut PgConnection,
    person: SalesPersonId,
) -> Result<(StudioId, Option<Uuid>), PhoneError> {
    let row: Option<(Uuid, Option<Uuid>)> =
        sqlx::query_as("select studio_id, owner_id from app.sales_people where id = $1 for update")
            .bind(person.as_uuid())
            .fetch_optional(conn)
            .await?;
    row.map(|(s, o)| (StudioId(s), o))
        .ok_or(PhoneError::NotFound)
}

async fn demote_main(conn: &mut PgConnection, person: SalesPersonId) -> Result<(), sqlx::Error> {
    sqlx::query("update app.sales_phones set is_main = false where person_id = $1 and is_main")
        .bind(person.as_uuid())
        .execute(conn)
        .await?;
    Ok(())
}

/// Note what a rep changed by hand (migration 0123): an import never fills these fields back,
/// never adds a removed number back, and an Undo keeps the lead. `updated_at` is left alone (an
/// open Edit form is not made stale by a number).
pub async fn mark_hand_edited(
    conn: &mut PgConnection,
    person: SalesPersonId,
    fields: &[&str],
    removed_number: Option<&str>,
) -> Result<(), sqlx::Error> {
    let fields: Vec<String> = fields.iter().map(|f| f.to_string()).collect();
    sqlx::query(
        "update app.sales_people set \
           hand_edited = array(select distinct f from unnest(hand_edited || $2::text[]) f order by f), \
           hand_removed_phones = case when $3::text is null or $3 = any(hand_removed_phones) \
             then hand_removed_phones else hand_removed_phones || $3::text end \
         where id = $1",
    )
    .bind(person.as_uuid())
    .bind(&fields)
    .bind(removed_number)
    .execute(conn)
    .await?;
    Ok(())
}

/// Add a number. It becomes the main one when the person has none, or when `p.is_main`. A
/// landline or toll-free number is refused ([`PhoneError::NotMobile`]). A lead the rule closed
/// for having no mobile is back in play with it ([`numbers::settle`]).
pub async fn add_phone(
    conn: &mut PgConnection,
    actor: UserId,
    person: SalesPersonId,
    p: &ParsedPhone,
    now: DateTime<Utc>,
) -> Result<PhoneRow, PhoneError> {
    if p.hidden() {
        return Err(PhoneError::NotMobile);
    }
    let (studio, owner) = lock_person(conn, person).await?;
    let same: bool = sqlx::query_scalar(
        "select exists (select 1 from app.sales_phones where person_id = $1 and e164 = $2)",
    )
    .bind(person.as_uuid())
    .bind(&p.e164)
    .fetch_one(&mut *conn)
    .await?;
    if same {
        return Err(PhoneError::Exists);
    }
    number_free(conn, studio, person, p).await?;
    let has_main: bool = sqlx::query_scalar(
        "select exists (select 1 from app.sales_phones \
                        where person_id = $1 and is_main and (usable or not valid))",
    )
    .bind(person.as_uuid())
    .fetch_one(&mut *conn)
    .await?;
    let main = !has_main || p.is_main;
    if main {
        demote_main(conn, person).await?;
    }
    let row: PhoneRow = sqlx::query_as(&format!(
        "insert into app.sales_phones (studio_id, person_id, e164, is_main, raw, valid, usable, \
           kind) \
         values ($1, $2, $3, $4, $5, $6, $7, $8) returning {PHONE_COLS}"
    ))
    .bind(studio.as_uuid())
    .bind(person.as_uuid())
    .bind(&p.e164)
    .bind(main)
    .bind(&p.raw)
    .bind(p.valid)
    .bind(p.usable)
    .bind(p.kind.as_str())
    .fetch_one(&mut *conn)
    .await?;
    mark_hand_edited(conn, person, &["phones"], None).await?;
    numbers::settle(conn, Some(actor), person, false, now).await?;
    people::hint_person(conn, studio, owner.map(UserId), person).await?;
    Ok(row)
}

/// Change a number (`new`) and/or make it the main one. Never into a landline or toll-free
/// number, and never such a number main ([`PhoneError::NotMobile`]). A lead the rule closed for
/// having no mobile is back in play with one ([`numbers::settle`]).
pub async fn update_phone(
    conn: &mut PgConnection,
    actor: UserId,
    person: SalesPersonId,
    phone: Uuid,
    new: Option<&ParsedPhone>,
    make_main: bool,
    now: DateTime<Utc>,
) -> Result<PhoneRow, PhoneError> {
    if new.is_some_and(ParsedPhone::hidden) {
        return Err(PhoneError::NotMobile);
    }
    let (studio, owner) = lock_person(conn, person).await?;
    let current: Option<PhoneRow> = sqlx::query_as(&format!(
        "select {PHONE_COLS} from app.sales_phones where id = $1 and person_id = $2"
    ))
    .bind(phone)
    .bind(person.as_uuid())
    .fetch_optional(&mut *conn)
    .await?;
    let current = current.ok_or(PhoneError::NotFound)?;
    if make_main && new.is_none() && current.hidden() {
        return Err(PhoneError::NotMobile);
    }
    if let Some(p) = new {
        let clash: bool = sqlx::query_scalar(
            "select exists (select 1 from app.sales_phones \
             where person_id = $1 and e164 = $2 and id <> $3)",
        )
        .bind(person.as_uuid())
        .bind(&p.e164)
        .bind(phone)
        .fetch_one(&mut *conn)
        .await?;
        if clash {
            return Err(PhoneError::Exists);
        }
        // The same number written again (another spelling of it) is not a new number.
        if p.e164 != current.e164 {
            number_free(conn, studio, person, p).await?;
        }
        sqlx::query(
            "update app.sales_phones set e164 = $2, raw = $3, valid = $4, usable = $5, kind = $6 \
             where id = $1",
        )
        .bind(phone)
        .bind(&p.e164)
        .bind(&p.raw)
        .bind(p.valid)
        .bind(p.usable)
        .bind(p.kind.as_str())
        .execute(&mut *conn)
        .await?;
        // The number it was is one the rep took away.
        let removed = (p.e164 != current.e164 && current.valid).then_some(current.e164.as_str());
        mark_hand_edited(conn, person, &["phones"], removed).await?;
    }
    if make_main && !current.is_main {
        demote_main(conn, person).await?;
        sqlx::query("update app.sales_phones set is_main = true where id = $1")
            .bind(phone)
            .execute(&mut *conn)
            .await?;
    }
    numbers::settle(conn, Some(actor), person, false, now).await?;
    let row: PhoneRow = sqlx::query_as(&format!(
        "select {PHONE_COLS} from app.sales_phones where id = $1"
    ))
    .bind(phone)
    .fetch_one(&mut *conn)
    .await?;
    people::hint_person(conn, studio, owner.map(UserId), person).await?;
    Ok(row)
}

/// Remove a number. When it was the main one, the best other number takes over; an open lead
/// left with no number to call is closed as NNF (the owner, 23 Dec: see
/// [`numbers::settle`]). True when the lead was closed.
pub async fn delete_phone(
    conn: &mut PgConnection,
    actor: UserId,
    person: SalesPersonId,
    phone: Uuid,
    now: DateTime<Utc>,
) -> Result<bool, PhoneError> {
    let (studio, owner) = lock_person(conn, person).await?;
    let gone: Option<(bool, String, bool)> = sqlx::query_as(
        "delete from app.sales_phones where id = $1 and person_id = $2 \
         returning is_main, e164, valid",
    )
    .bind(phone)
    .bind(person.as_uuid())
    .fetch_optional(&mut *conn)
    .await?;
    let Some((_, e164, valid)) = gone else {
        return Err(PhoneError::NotFound);
    };
    mark_hand_edited(conn, person, &["phones"], valid.then_some(e164.as_str())).await?;
    let left: bool =
        sqlx::query_scalar("select exists (select 1 from app.sales_phones where person_id = $1)")
            .bind(person.as_uuid())
            .fetch_one(&mut *conn)
            .await?;
    let settled = numbers::settle_removed(conn, Some(actor), person, !left, now).await?;
    people::hint_person(conn, studio, owner.map(UserId), person).await?;
    Ok(settled == numbers::Settled::Closed)
}

/// A note on the person's timeline. `NotFound` when the person is not visible.
pub async fn add_note(
    conn: &mut PgConnection,
    actor: UserId,
    person: SalesPersonId,
    text: &str,
    now: DateTime<Utc>,
) -> Result<Uuid, PhoneError> {
    let (studio, owner) = lock_person(conn, person).await?;
    let id = timeline::add(
        conn,
        studio,
        &NewEntry {
            person,
            at: now,
            actor: Some(actor),
            kind: EntryKind::Note,
            summary: text.to_string(),
            data: json!({}),
            ref_id: None,
        },
    )
    .await?;
    people::hint_person(conn, studio, owner.map(UserId), person).await?;
    Ok(id)
}
