//! Sales fixtures for tests (cargo feature `testing`). Writes go through the owner connection
//! (`xp_migrator`, which row-level security lets through); read back as `xp_app` in
//! `with_user` to test what people see.

use chrono::{DateTime, Utc};
use domain::ids::{RoleId, StudioId, UserId};
use domain::sales::ids::{SalesCallId, SalesCompanyId, SalesListId, SalesPersonId};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::roles::{BuiltinRoles, seed_builtin_roles};
use crate::testing::{StudioFixture, TestDb};

/// A studio with an Admin, a sales lead, two reps, a studio artist and two lists.
#[derive(Debug, Clone)]
pub struct SalesWorld {
    pub studio: StudioId,
    pub roles: BuiltinRoles,
    pub admin: UserId,
    pub lead: UserId,
    pub rep_a: UserId,
    pub rep_b: UserId,
    /// A studio artist with no sales access.
    pub artist: UserId,
    pub list_hot: SalesListId,
    pub list_cold: SalesListId,
}

/// Build a [`SalesWorld`] in a new studio.
pub async fn world(db: &TestDb) -> sqlx::Result<SalesWorld> {
    let fx = db.studio("Xperienz").await?;
    let mut conn = db.admin.acquire().await?;
    let roles = seed_builtin_roles(&mut conn, fx.id).await?;
    world_in(&fx, &mut conn, roles).await
}

/// Build a [`SalesWorld`] in an existing studio whose built-in roles are `roles`.
pub async fn world_in(
    fx: &StudioFixture,
    conn: &mut PgConnection,
    roles: BuiltinRoles,
) -> sqlx::Result<SalesWorld> {
    let admin = fx
        .staff("Asha Admin", "asha@xperie.nz", roles.admin)
        .await?;
    let lead = fx
        .sales_staff("Lata Lead", "lata@xperie.nz", roles.sales_lead)
        .await?;
    let rep_a = fx
        .sales_staff("Ravi Rep", "ravi@xperie.nz", roles.sales_rep)
        .await?;
    let rep_b = fx
        .sales_staff("Rina Rep", "rina@xperie.nz", roles.sales_rep)
        .await?;
    let artist = fx
        .staff("Arun Artist", "arun@xperie.nz", roles.artist)
        .await?;
    let list_hot = list(conn, fx.id, "Hot list", 10).await?;
    let list_cold = list(conn, fx.id, "Cold list", 100).await?;
    Ok(SalesWorld {
        studio: fx.id,
        roles,
        admin,
        lead,
        rep_a,
        rep_b,
        artist,
        list_hot,
        list_cold,
    })
}

/// A user with a sales grant only (no studio membership).
pub async fn sales_user(
    fx: &StudioFixture,
    name: &str,
    email: &str,
    role: RoleId,
) -> sqlx::Result<UserId> {
    fx.sales_staff(name, email, role).await
}

pub async fn list(
    conn: &mut PgConnection,
    studio: StudioId,
    name: &str,
    priority: i32,
) -> sqlx::Result<SalesListId> {
    let id: Uuid = sqlx::query_scalar(
        "insert into app.sales_lists (studio_id, name, priority, source) values ($1, $2, $3, 'manual') returning id",
    )
    .bind(studio.as_uuid())
    .bind(name)
    .bind(priority)
    .fetch_one(conn)
    .await?;
    Ok(SalesListId(id))
}

/// A company owned by `owner` (`None`: unassigned).
pub async fn company(
    conn: &mut PgConnection,
    studio: StudioId,
    owner: Option<UserId>,
    name: &str,
) -> sqlx::Result<SalesCompanyId> {
    let id: Uuid = sqlx::query_scalar(
        "insert into app.sales_companies (studio_id, name, owner_id, country) values ($1, $2, $3, 'IN') returning id",
    )
    .bind(studio.as_uuid())
    .bind(name)
    .bind(owner.map(|u| u.as_uuid()))
    .fetch_one(conn)
    .await?;
    Ok(SalesCompanyId(id))
}

/// A person at `company` (owned by the company's owner) with `status` and, when given, a main
/// phone `phone` (E.164).
pub async fn person(
    conn: &mut PgConnection,
    company: SalesCompanyId,
    name: &str,
    status: &str,
    phone: Option<&str>,
) -> sqlx::Result<SalesPersonId> {
    let (studio, owner): (Uuid, Option<Uuid>) =
        sqlx::query_as("select studio_id, owner_id from app.sales_companies where id = $1")
            .bind(company.as_uuid())
            .fetch_one(&mut *conn)
            .await?;
    insert_person(
        conn,
        StudioId(studio),
        Some(company),
        owner.map(UserId),
        name,
        status,
        phone,
    )
    .await
}

/// A person with no company, owned by `owner` (`None`: unassigned).
pub async fn person_alone(
    conn: &mut PgConnection,
    studio: StudioId,
    owner: Option<UserId>,
    name: &str,
    status: &str,
    phone: Option<&str>,
) -> sqlx::Result<SalesPersonId> {
    insert_person(conn, studio, None, owner, name, status, phone).await
}

async fn insert_person(
    conn: &mut PgConnection,
    studio: StudioId,
    company: Option<SalesCompanyId>,
    owner: Option<UserId>,
    name: &str,
    status: &str,
    phone: Option<&str>,
) -> sqlx::Result<SalesPersonId> {
    let lane: String = sqlx::query_scalar(
        "select lane from app.sales_statuses where studio_id = $1 and code = $2",
    )
    .bind(studio.as_uuid())
    .bind(status)
    .fetch_one(&mut *conn)
    .await?;
    let id: Uuid = sqlx::query_scalar(
        "insert into app.sales_people (studio_id, company_id, owner_id, name, status, lane, country, time_zone) \
         values ($1, $2, $3, $4, $5, $6, 'IN', 'Asia/Kolkata') returning id",
    )
    .bind(studio.as_uuid())
    .bind(company.map(|c| c.as_uuid()))
    .bind(owner.map(|u| u.as_uuid()))
    .bind(name)
    .bind(status)
    .bind(lane)
    .fetch_one(&mut *conn)
    .await?;
    if let Some(e164) = phone {
        phone_for(conn, studio, SalesPersonId(id), e164, true).await?;
    }
    Ok(SalesPersonId(id))
}

/// Another number for a person.
pub async fn phone_for(
    conn: &mut PgConnection,
    studio: StudioId,
    person: SalesPersonId,
    e164: &str,
    is_main: bool,
) -> sqlx::Result<Uuid> {
    sqlx::query_scalar(
        "insert into app.sales_phones (studio_id, person_id, e164, is_main) values ($1, $2, $3, $4) returning id",
    )
    .bind(studio.as_uuid())
    .bind(person.as_uuid())
    .bind(e164)
    .bind(is_main)
    .fetch_one(conn)
    .await
}

/// A finished outgoing browser call with `result` at `at` (one minute long when answered).
pub async fn call(
    conn: &mut PgConnection,
    person: SalesPersonId,
    rep: UserId,
    result: &str,
    at: DateTime<Utc>,
) -> sqlx::Result<SalesCallId> {
    let answered = result == "answered";
    let id: Uuid = sqlx::query_scalar(
        "insert into app.sales_calls (studio_id, person_id, rep_id, direction, source, number_e164, \
           result, started_at, answered_at, ended_at, duration_s, talk_s) \
         select p.studio_id, p.id, $2, 'out', 'browser', \
           coalesce((select e164 from app.sales_phones where person_id = p.id and is_main), '+919800000000'), \
           $3, $4, case when $5 then $4 end, $4 + interval '1 minute', 60, case when $5 then 50 end \
         from app.sales_people p where p.id = $1 returning id",
    )
    .bind(person.as_uuid())
    .bind(rep.as_uuid())
    .bind(result)
    .bind(at)
    .bind(answered)
    .fetch_one(conn)
    .await?;
    Ok(SalesCallId(id))
}

/// One row in every Wave 0 sales table (for the "no context sees zero rows" check), owned by
/// `user` (a studio-side user, who is given a sales grant).
pub async fn populate_all(
    conn: &mut PgConnection,
    studio: StudioId,
    user: UserId,
) -> sqlx::Result<()> {
    sqlx::query("select app.sales_seed_studio($1)")
        .bind(studio.as_uuid())
        .execute(&mut *conn)
        .await?;
    let role: Uuid = sqlx::query_scalar(
        "insert into app.roles (studio_id, side, name, project_scope, area) \
         values ($1, 'studio', 'Populate sales role', 'all', 'sales') returning id",
    )
    .bind(studio.as_uuid())
    .fetch_one(&mut *conn)
    .await?;
    sqlx::query("insert into app.sales_grants (user_id, studio_id, role_id) values ($1, $2, $3)")
        .bind(user.as_uuid())
        .bind(studio.as_uuid())
        .bind(role)
        .execute(&mut *conn)
        .await?;
    let l = list(conn, studio, "Populate list", 1).await?;
    let co = company(conn, studio, Some(user), "Populate Co").await?;
    let p = person(
        conn,
        co,
        "Populate Person",
        "UNKNOWN",
        Some("+919876509999"),
    )
    .await?;
    sqlx::query("update app.sales_people set list_id = $2 where id = $1")
        .bind(p.as_uuid())
        .bind(l.as_uuid())
        .execute(&mut *conn)
        .await?;
    call(conn, p, user, "answered", Utc::now()).await?;
    sqlx::query(
        "insert into app.sales_timeline (studio_id, person_id, at, kind, summary) values ($1, $2, now(), 'note', 'x')",
    )
    .bind(studio.as_uuid())
    .bind(p.as_uuid())
    .execute(&mut *conn)
    .await?;
    let id = Uuid::now_v7();
    sqlx::query(
        "insert into app.sales_attachments (id, studio_id, kind, object_key, file_name, content_type, bytes, person_id) \
         values ($1, $2, 'brochure', $3, 'b.pdf', 'application/pdf', 1, $4)",
    )
    .bind(id)
    .bind(studio.as_uuid())
    .bind(crate::sales::attachments::object_key(
        studio,
        crate::sales::attachments::AttachmentKind::Brochure,
        id,
    ))
    .bind(p.as_uuid())
    .execute(&mut *conn)
    .await?;
    sqlx::query(
        "insert into app.sales_settings (studio_id, key, value) values ($1, 'test.populate', '1')",
    )
    .bind(studio.as_uuid())
    .execute(&mut *conn)
    .await?;
    sqlx::query(
        "insert into app.sales_rep_settings (studio_id, user_id, key, value) values ($1, $2, 'test.populate', '1')",
    )
    .bind(studio.as_uuid())
    .bind(user.as_uuid())
    .execute(&mut *conn)
    .await?;
    if sqlx::query_scalar::<_, bool>("select to_regclass('app.sales_jobs') is not null")
        .fetch_one(&mut *conn)
        .await?
    {
        sqlx::query(
            "insert into app.sales_jobs (studio_id, kind, idempotency_key, run_after, created_at, updated_at) \
             values ($1, 'test.populate', 'populate', now(), now(), now())",
        )
        .bind(studio.as_uuid())
        .execute(&mut *conn)
        .await?;
    }
    Ok(())
}
