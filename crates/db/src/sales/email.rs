//! The client's email rules (owner's decisions, 23 Dec 2026; the rules are
//! [`domain::sales::email`]): the check every rep path that sets Mail brochure or Meeting
//! scheduled makes, the email carried with a status change, "Client won't share an email", and
//! the rep's reminder list.

use chrono::{DateTime, Utc};
use domain::ids::{StudioId, UserId};
use domain::sales::crm::record::{Invalid, clean_email};
use domain::sales::email::{WONT_SHARE, needs_email};
use domain::sales::ids::SalesPersonId;
use domain::sales::status::{SetStatus, StatusError};
use domain::sales::timeline::{EntryKind, NewEntry};
use serde_json::json;
use sqlx::PgConnection;
use uuid::Uuid;

use super::{people, timeline};

/// The SQL of [`domain::sales::email::missing`] on a person row aliased `p`.
pub const MISSING_SQL: &str = "app.sales_email_missing(p.email, p.email_bounced)";

/// The SQL of "needs an email" on a person row aliased `p` (the People filter and the reminder):
/// missing, at one of `domain::sales::email::REMINDED`, open, and not marked "won't share".
pub const NEEDS_EMAIL_SQL: &str = "(app.sales_email_missing(p.email, p.email_bounced) \
     and p.status in ('CB', 'MB', 'MS', 'DC', 'FP') and p.lane <> 'closed' \
     and p.email_wont_share_at is null)";

/// Why taking the email carried with a change failed.
#[derive(Debug, thiserror::Error)]
pub enum EmailFail {
    #[error("{0}")]
    Status(#[from] StatusError),
    #[error(transparent)]
    Db(#[from] sqlx::Error),
}

/// The email sent with a status change, then the check: a valid email is saved to the lead first
/// ([`save_email`]), so "Mail brochure" with the email typed in the outcome form is one save. A
/// blank email is none; one that is not an email is refused (`invalid_email`). Then
/// [`require_email`] for `req.code`.
pub async fn take_email(
    conn: &mut PgConnection,
    person: SalesPersonId,
    req: &SetStatus,
    now: DateTime<Utc>,
) -> Result<(), EmailFail> {
    if let Some(raw) = &req.email {
        let cleaned = clean_email(raw).map_err(|Invalid| StatusError::InvalidEmail)?;
        if let Some(email) = cleaned {
            save_email(conn, person, &email, now).await?;
        }
    }
    require_email(conn, person, &req.code).await
}

/// May a rep set `code` on `person`? Refused with [`StatusError::EmailRequired`] (422
/// `email_required`) when `code` is Mail brochure or Meeting scheduled and the lead's email is
/// missing (none, blank, or bounced). A person the caller does not see passes: the caller's own
/// lookup answers 404.
///
/// The one server check: the wrap-up, a status set by hand (the lead page and the table's Status
/// cell), a changed outcome, bulk (which leaves such leads out first) and booking a meeting call
/// it after their own status rules, inside their transaction.
pub async fn require_email(
    conn: &mut PgConnection,
    person: SalesPersonId,
    code: &str,
) -> Result<(), EmailFail> {
    if missing_for(conn, person, code).await? {
        Err(StatusError::EmailRequired.into())
    } else {
        Ok(())
    }
}

/// `true` when `code` needs an email and `person`'s is missing.
pub async fn missing_for(
    conn: &mut PgConnection,
    person: SalesPersonId,
    code: &str,
) -> Result<bool, sqlx::Error> {
    if !needs_email(code) {
        return Ok(false);
    }
    let missing: Option<bool> = sqlx::query_scalar(&format!(
        "select {MISSING_SQL} from app.sales_people p where p.id = $1"
    ))
    .bind(person.as_uuid())
    .fetch_optional(conn)
    .await?;
    Ok(missing == Some(true))
}

/// Save a cleaned email (see `clean_email`) to the lead, as the lead page's email edit does: the
/// field is marked edited by hand (an import never writes over it), and the reminder's state goes
/// with it: the email is not bounced, and "won't share" is cleared. A rep typing an address
/// confirms it (23 Dec review): the same address that bounced, typed again, is no longer bounced.
/// `Ok(false)` when the person is not there for the caller.
pub async fn save_email(
    conn: &mut PgConnection,
    person: SalesPersonId,
    email: &str,
    now: DateTime<Utc>,
) -> Result<bool, sqlx::Error> {
    let row: Option<(Uuid, Option<Uuid>)> = sqlx::query_as(
        "update app.sales_people set \
           email_bounced = false, \
           hand_edited = case when email is distinct from $2::public.citext \
                              then array(select distinct f from unnest(hand_edited || '{email}'::text[]) f order by f) \
                              else hand_edited end, \
           email = $2::public.citext, email_wont_share_at = null, updated_at = $3 \
         where id = $1 returning studio_id, owner_id",
    )
    .bind(person.as_uuid())
    .bind(email)
    .bind(now)
    .fetch_optional(&mut *conn)
    .await?;
    let Some((studio, owner)) = row else {
        return Ok(false);
    };
    people::hint_person(conn, StudioId(studio), owner.map(UserId), person).await?;
    Ok(true)
}

/// What "Client won't share an email" did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WontShare {
    /// Marked now, or already marked before.
    Done,
    /// The person is not there for the caller.
    NotFound,
    /// The lead does not need an email (it has one, or is not at a status the reminder covers,
    /// or is closed): nothing is written (`409 not_needed`).
    NotNeeded,
}

/// "Client won't share an email": the reminder stops for this lead, with a history entry. Adding an
/// email later clears it. Only where the reminder applies ([`NEEDS_EMAIL_SQL`]); already said is
/// [`WontShare::Done`] with nothing written again.
pub async fn wont_share(
    conn: &mut PgConnection,
    actor: UserId,
    person: SalesPersonId,
    now: DateTime<Utc>,
) -> Result<WontShare, sqlx::Error> {
    let row: Option<(Uuid, Option<Uuid>, bool, bool)> = sqlx::query_as(&format!(
        "select p.studio_id, p.owner_id, p.email_wont_share_at is not null, {NEEDS_EMAIL_SQL} \
         from app.sales_people p where p.id = $1 for update"
    ))
    .bind(person.as_uuid())
    .fetch_optional(&mut *conn)
    .await?;
    let Some((studio, owner, already, needs)) = row else {
        return Ok(WontShare::NotFound);
    };
    if already {
        return Ok(WontShare::Done);
    }
    if !needs {
        return Ok(WontShare::NotNeeded);
    }
    sqlx::query(
        "update app.sales_people set email_wont_share_at = $2, updated_at = $2 where id = $1",
    )
    .bind(person.as_uuid())
    .bind(now)
    .execute(&mut *conn)
    .await?;
    let studio = StudioId(studio);
    timeline::add(
        conn,
        studio,
        &NewEntry {
            person,
            at: now,
            actor: Some(actor),
            kind: EntryKind::Change,
            summary: WONT_SHARE.to_string(),
            data: json!({ "field": "email_wont_share", "to": true }),
            ref_id: None,
        },
    )
    .await?;
    people::hint_person(conn, studio, owner.map(UserId), person).await?;
    Ok(WontShare::Done)
}

/// One lead of the reminder.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct NeedsEmailRow {
    pub id: Uuid,
    pub name: String,
    pub company_name: Option<String>,
    /// The status key.
    pub status: String,
}

/// The reminder: `rep`'s own open leads at CB, MB, MS, DC or FP whose email is missing, not
/// marked "won't share"; the first `limit` (meetings first, then by the next action day, then the
/// name) and how many there are in all.
pub async fn needs_email_list(
    conn: &mut PgConnection,
    rep: UserId,
    limit: i64,
) -> Result<(i64, Vec<NeedsEmailRow>), sqlx::Error> {
    let total: i64 = sqlx::query_scalar(&format!(
        "select count(*) from app.sales_people p where p.owner_id = $1 and {NEEDS_EMAIL_SQL}"
    ))
    .bind(rep.as_uuid())
    .fetch_one(&mut *conn)
    .await?;
    let rows = sqlx::query_as(&format!(
        "select p.id, p.name, c.name as company_name, p.status \
         from app.sales_people p left join app.companies c on c.id = p.company_id \
         where p.owner_id = $1 and {NEEDS_EMAIL_SQL} \
         order by array_position(array['MS', 'MB', 'CB', 'DC', 'FP'], p.status), \
                  p.follow_up_on nulls last, p.name, p.id \
         limit $2"
    ))
    .bind(rep.as_uuid())
    .bind(limit)
    .fetch_all(conn)
    .await?;
    Ok((total, rows))
}

#[cfg(test)]
mod tests {
    use super::*;
    use domain::sales::email::REMINDED;

    #[test]
    fn the_sql_names_the_reminded_statuses() {
        for c in REMINDED {
            assert!(NEEDS_EMAIL_SQL.contains(&format!("'{c}'")), "{c}");
        }
        assert_eq!(NEEDS_EMAIL_SQL.matches("', '").count() + 1, REMINDED.len());
    }
}
