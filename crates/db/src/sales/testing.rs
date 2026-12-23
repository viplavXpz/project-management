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

/// A prospect added by `owner` (`None`: by nobody), with an empty sales part. People made with
/// [`person`] at it go to `owner` (a company has no owner since 15 Dec; this keeps the fixtures'
/// "this rep's company" short).
pub async fn company(
    conn: &mut PgConnection,
    studio: StudioId,
    owner: Option<UserId>,
    name: &str,
) -> sqlx::Result<SalesCompanyId> {
    let id: Uuid = sqlx::query_scalar(
        "insert into app.companies (studio_id, name, country) values ($1, $2, 'IN') returning id",
    )
    .bind(studio.as_uuid())
    .bind(name)
    .fetch_one(&mut *conn)
    .await?;
    sqlx::query(
        "insert into app.company_sales (company_id, studio_id, added_by) values ($1, $2, $3)",
    )
    .bind(id)
    .bind(studio.as_uuid())
    .bind(owner.map(|u| u.as_uuid()))
    .execute(conn)
    .await?;
    Ok(SalesCompanyId(id))
}

/// A person at `company` (owned by whoever added the company, see [`company`]) with `status`
/// and, when given, a main phone `phone` (E.164).
pub async fn person(
    conn: &mut PgConnection,
    company: SalesCompanyId,
    name: &str,
    status: &str,
    phone: Option<&str>,
) -> sqlx::Result<SalesPersonId> {
    let (studio, owner): (Uuid, Option<Uuid>) = sqlx::query_as(
        "select c.studio_id, s.added_by from app.companies c \
             left join app.company_sales s on s.company_id = c.id where c.id = $1",
    )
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
/// `user` (a studio-side user). One role per person (0089): the sales grant goes to a new
/// sales-only person, and "Takes leads" to a new built-in Admin, where those tables exist.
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
    let seller: Uuid = sqlx::query_scalar(
        "insert into app.users (studio_id, side, display_name, email, status) \
         values ($1, 'studio', 'Populate seller', 'populate-seller@xperie.nz', 'active') returning id",
    )
    .bind(studio.as_uuid())
    .fetch_one(&mut *conn)
    .await?;
    sqlx::query("insert into app.sales_grants (user_id, studio_id, role_id) values ($1, $2, $3)")
        .bind(seller)
        .bind(studio.as_uuid())
        .bind(role)
        .execute(&mut *conn)
        .await?;
    if sqlx::query_scalar::<_, bool>("select to_regclass('app.sales_takes_leads') is not null")
        .fetch_one(&mut *conn)
        .await?
    {
        sqlx::query(
            "insert into app.roles (studio_id, side, name, project_scope, is_builtin, builtin_key) \
             values ($1, 'studio', 'Populate Admin', 'all', true, 'admin') \
             on conflict (studio_id, builtin_key) do nothing",
        )
        .bind(studio.as_uuid())
        .execute(&mut *conn)
        .await?;
        let admin: Uuid = sqlx::query_scalar(
            "insert into app.users (studio_id, side, display_name, email, status) \
             values ($1, 'studio', 'Populate admin', 'populate-admin@xperie.nz', 'active') \
             returning id",
        )
        .bind(studio.as_uuid())
        .fetch_one(&mut *conn)
        .await?;
        sqlx::query(
            "insert into app.studio_memberships (user_id, studio_id, role_id) \
             select $1, $2, id from app.roles where studio_id = $2 and builtin_key = 'admin'",
        )
        .bind(admin)
        .bind(studio.as_uuid())
        .execute(&mut *conn)
        .await?;
        sqlx::query("insert into app.sales_takes_leads (user_id, studio_id) values ($1, $2)")
            .bind(admin)
            .bind(studio.as_uuid())
            .execute(&mut *conn)
            .await?;
    }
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
    let c = call(conn, p, user, "answered", Utc::now()).await?;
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
    // The sales tables' views and bulk edits (migration 0092): one row each.
    if sqlx::query_scalar::<_, bool>("select to_regclass('app.sales_views') is not null")
        .fetch_one(&mut *conn)
        .await?
    {
        let view: Uuid = sqlx::query_scalar(
            "insert into app.sales_views (studio_id, owner_id, table_name, name, view) \
             values ($1, $2, 'people', 'Populate', '{}'::jsonb) returning id",
        )
        .bind(studio.as_uuid())
        .bind(user.as_uuid())
        .fetch_one(&mut *conn)
        .await?;
        sqlx::query(
            "insert into app.sales_view_last (user_id, studio_id, table_name, view_id) \
             values ($1, $2, 'people', $3)",
        )
        .bind(user.as_uuid())
        .bind(studio.as_uuid())
        .bind(view)
        .execute(&mut *conn)
        .await?;
        sqlx::query(
            "insert into app.sales_bulk_edits \
               (studio_id, user_id, at, expires_at, kind, requested, changed) \
             values ($1, $2, now(), now() + interval '1 day', 'list', 1, 1)",
        )
        .bind(studio.as_uuid())
        .bind(user.as_uuid())
        .execute(&mut *conn)
        .await?;
    }
    populate_lanes(conn, studio, user, p, co, c).await
}

/// One row in each lane table (migrations 0057 on), for the same check. Lanes whose migration is
/// not present (older schemas in migration tests) are skipped table by table.
async fn populate_lanes(
    conn: &mut PgConnection,
    studio: StudioId,
    user: UserId,
    p: SalesPersonId,
    co: SalesCompanyId,
    c: SalesCallId,
) -> sqlx::Result<()> {
    // (table that must exist, statement); $1 studio, $2 user, $3 person, $4 company, $5 call.
    const ROWS: &[(&str, &str)] = &[
        (
            "sales_topups",
            "insert into app.sales_topups (studio_id, rep_id, day) values ($1, $2, '2026-12-01')",
        ),
        (
            "sales_rep_markets",
            "insert into app.sales_rep_markets (user_id, studio_id, market) values ($2, $1, 'india') \
             on conflict (user_id) do nothing",
        ),
        (
            "sales_cover",
            "insert into app.sales_cover (studio_id, covered_rep, covering_rep, from_on, to_on, until_at, created_at)           values ($1, $2, (select id from app.users where studio_id = $1 and id <> $2 order by id limit 1),                   '2026-12-01', '2026-12-02', now(), now())",
        ),
        (
            "sales_softphones",
            "insert into app.sales_softphones (user_id, studio_id, updated_at) values ($2, $1, now())",
        ),
        (
            "sales_call_events",
            "insert into app.sales_call_events (studio_id, provider, received_at, body) values ($1, 'fake', now(), '{}')",
        ),
        (
            "sales_call_state",
            "insert into app.sales_call_state (call_id, studio_id, updated_at) values ($5, $1, now())",
        ),
        (
            "sales_wa_messages",
            "insert into app.sales_wa_messages (studio_id, person_id, direction, body, at) values ($1, $3, 'in', 'x', now())",
        ),
        (
            "sales_wa_pending_status",
            "insert into app.sales_wa_pending_status (studio_id, wa_message_id, status, at) values ($1, 'wamid.populate', 'read', now())",
        ),
        (
            "sales_inbox_undo",
            "insert into app.sales_inbox_undo (studio_id, person_id, user_id, snapshot, expires_at) values ($1, $3, $2, '{}', now())",
        ),
        (
            "sales_google_connections",
            "insert into app.sales_google_connections (user_id, studio_id, email, scopes, refresh_token_enc, connected_at)           values ($2, $1, 'populate@example.test', '{}', decode('00', 'hex'), now())",
        ),
        (
            "sales_email_threads",
            "insert into app.sales_email_threads (studio_id, person_id, rep_id, gmail_thread_id, last_at) values ($1, $3, $2, 't1', now())",
        ),
        (
            "sales_email_messages",
            "insert into app.sales_email_messages (studio_id, thread_id, direction, gmail_message_id, from_addr, at)           select $1, id, 'out', 'm1', 'populate@example.test', now() from app.sales_email_threads           where studio_id = $1 and person_id = $3 limit 1",
        ),
        (
            "sales_email_sends",
            "insert into app.sales_email_sends (studio_id, rep_id, idempotency_key, person_id, state, created_at) values ($1, $2, 'k', $3, 'sent', now())",
        ),
        (
            "sales_email_template_files",
            "insert into app.sales_email_template_files (template_id, attachment_id, studio_id)           select t.id, a.id, $1 from app.sales_email_templates t, app.sales_attachments a           where t.studio_id = $1 and a.studio_id = $1 limit 1",
        ),
        (
            "sales_meetings",
            "insert into app.sales_meetings (studio_id, person_id, rep_id, at, minutes, created_at) values ($1, $3, $2, now(), 30, now())",
        ),
        (
            "sales_meeting_reminders",
            "insert into app.sales_meeting_reminders (studio_id, meeting_id, reminder_key, channel, due_at, meeting_at, created_at, updated_at) \
             select $1, id, 'k', 'email', now(), now(), now(), now() from app.sales_meetings where studio_id = $1 limit 1",
        ),
        (
            "sales_import_jobs",
            "insert into app.sales_import_jobs (studio_id, source, created_at) values ($1, 'sheet', now())",
        ),
        (
            "sales_import_rows",
            "insert into app.sales_import_rows (studio_id, job_id, n, data)           select $1, id, 1, '{}' from app.sales_import_jobs where studio_id = $1 limit 1",
        ),
        (
            "sales_people_imports",
            "insert into app.sales_people_imports (studio_id, person_id, job_id, created)           select $1, $3, id, true from app.sales_import_jobs where studio_id = $1 limit 1",
        ),
        (
            "sales_import_companies",
            "insert into app.sales_import_companies (studio_id, company_id, job_id)           select $1, $4, id from app.sales_import_jobs where studio_id = $1 limit 1",
        ),
        (
            "sales_import_memory",
            "insert into app.sales_import_memory (studio_id, fingerprint, reason, decision, job_id, n, decided_at)           select $1, 'e:populate@example.com', 'bad_email', 'skip', id, 1, now() from app.sales_import_jobs where studio_id = $1 limit 1",
        ),
        (
            "sales_apollo_fetches",
            "insert into app.sales_apollo_fetches (studio_id, started_by, want_phone, created_at, heartbeat_at) values ($1, $2, true, now(), now())",
        ),
        (
            "sales_apollo_requests",
            "insert into app.sales_apollo_requests (studio_id, fetch_id, token_hash, created_at, expires_at)           select $1, id, sha256('populate'::bytea), now(), now() from app.sales_apollo_fetches where studio_id = $1 limit 1",
        ),
        (
            "sales_apollo_fetch_people",
            "insert into app.sales_apollo_fetch_people (fetch_id, person_id, studio_id, n, want_email, want_phone)           select id, $3, $1, 1, true, true from app.sales_apollo_fetches where studio_id = $1 limit 1",
        ),
    ];
    // The ids sit in a temporary table: a statement may use any of them, and Postgres refuses
    // bound parameters a statement does not use.
    sqlx::query("create temporary table populate_ids (s uuid, u uuid, p uuid, co uuid, c uuid)")
        .execute(&mut *conn)
        .await?;
    sqlx::query("insert into pg_temp.populate_ids values ($1, $2, $3, $4, $5)")
        .bind(studio.as_uuid())
        .bind(user.as_uuid())
        .bind(p.as_uuid())
        .bind(co.as_uuid())
        .bind(c.as_uuid())
        .execute(&mut *conn)
        .await?;
    for (table, sql) in ROWS {
        let present: bool = sqlx::query_scalar("select to_regclass('app.' || $1) is not null")
            .bind(table)
            .fetch_one(&mut *conn)
            .await?;
        if !present {
            continue;
        }
        let sql = [
            ("$1", "s"),
            ("$2", "u"),
            ("$3", "p"),
            ("$4", "co"),
            ("$5", "c"),
        ]
        .iter()
        .fold(sql.to_string(), |q, (param, col)| {
            q.replace(param, &format!("(select {col} from pg_temp.populate_ids)"))
        });
        sqlx::query(&sql).execute(&mut *conn).await?;
    }
    sqlx::query("drop table pg_temp.populate_ids")
        .execute(&mut *conn)
        .await?;
    Ok(())
}
