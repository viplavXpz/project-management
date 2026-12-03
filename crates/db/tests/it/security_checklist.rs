//! Plan 8 H6: the security review written as tests. Each test reads the live catalogue of a
//! migrated database (so objects added by later plans are covered at merge) or acts as the
//! runtime roles. `docs/operations/security-checklist.md` (H9) lists these names.

use chrono::NaiveDate;
use db::roles::seed_builtin_roles;
use db::testing::{MemberStatus, TestDb};
use db::tx::with_user;
use serde_json::json;
use sqlx::PgPool;
use uuid::Uuid;

fn d(m: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, m, day).unwrap()
}

fn refusal(res: Result<sqlx::postgres::PgQueryResult, sqlx::Error>) -> String {
    match res {
        Ok(r) => panic!("expected a refusal, {} rows changed", r.rows_affected()),
        Err(e) => {
            let db = e.as_database_error().expect("a database refusal");
            format!(
                "{}:{}",
                db.code().map(|c| c.into_owned()).unwrap_or_default(),
                db.message()
            )
        }
    }
}

/// The decision tables of Plans 3B and 4, named explicitly as well as found by their column.
const DECISION_TABLES: &[&str] = &[
    "plan_snapshots",
    "date_change_requests",
    "rounds",
    "approvals",
    "approval_requests",
];

/// Tables with an `on_behalf_id` column that are not decisions themselves: the history copies
/// a decision and is append-only instead.
const NOT_DECISIONS: &[&str] = &["project_history"];

/// Plan 7: tables that carry a decision's `on_behalf_id` only to route a message about it (the
/// notification outbox copies it from the history and audit triggers). They are not decisions
/// and the runtime role cannot write them at all, which the test checks instead.
const ROUTING_COPIES: &[&str] = &["notify_outbox"];

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn every_decision_table_has_the_backstop(pool: PgPool) {
    let with_column: Vec<String> = sqlx::query_scalar(
        "select c.relname::text from pg_attribute a \
         join pg_class c on c.oid = a.attrelid \
         join pg_namespace n on n.oid = c.relnamespace \
         where n.nspname = 'app' and c.relkind in ('r', 'p') \
           and a.attname = 'on_behalf_id' and not a.attisdropped \
         order by 1",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    let guarded: Vec<String> = sqlx::query_scalar(
        "select distinct c.relname::text from pg_trigger t \
         join pg_class c on c.oid = t.tgrelid \
         join pg_namespace n on n.oid = c.relnamespace \
         join pg_proc p on p.oid = t.tgfoid \
         where n.nspname = 'app' and p.proname = 'guard_client_decision' \
           and not t.tgisinternal and t.tgenabled <> 'D' \
           and (t.tgtype & 1) = 1 \
           and (t.tgtype & 2) = 2",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    for t in DECISION_TABLES {
        assert!(
            with_column.iter().any(|c| c == t),
            "{t} lost its on_behalf_id column"
        );
    }
    for t in &with_column {
        if NOT_DECISIONS.contains(&t.as_str()) {
            continue;
        }
        if ROUTING_COPIES.contains(&t.as_str()) {
            let app_writes: bool = sqlx::query_scalar(
                "select has_table_privilege('xp_app', 'app.' || $1, 'INSERT') or has_table_privilege('xp_app', 'app.' || $1, 'UPDATE')",
            )
            .bind(t)
            .fetch_one(&pool)
            .await
            .unwrap();
            assert!(!app_writes, "xp_app must not write app.{t}");
            continue;
        }
        assert!(
            guarded.contains(t),
            "app.{t} has an on_behalf_id column but no row-level BEFORE trigger calling \
             app.guard_client_decision(): a client decision there is not backstopped"
        );
    }
    // The exempt history is append-only instead.
    for t in NOT_DECISIONS {
        let n: i64 = sqlx::query_scalar(
            "select count(*) from pg_trigger t join pg_proc p on p.oid = t.tgfoid \
             where t.tgrelid = ('app.' || $1)::regclass and p.proname = 'guard_append_only' \
               and t.tgenabled <> 'D'",
        )
        .bind(t)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(n, 1, "app.{t} must be append-only");
    }
}

struct World {
    db: TestDb,
    admin: domain::ids::UserId,
    client: domain::ids::UserId,
    record: Uuid,
    history: Uuid,
}

async fn world(pool: PgPool) -> World {
    let db = TestDb::new(pool).await.unwrap();
    let s = db.studio("Xperienz").await.unwrap();
    let mut conn = db.admin.acquire().await.unwrap();
    let roles = seed_builtin_roles(&mut conn, s.id).await.unwrap();
    drop(conn);
    let admin = s
        .staff("Asha", "asha@xperie.nz", roles.admin)
        .await
        .unwrap();
    let lead = s.staff("Lena", "lena@xperie.nz", roles.lead).await.unwrap();
    let company = s.client_company("Lumen").await.unwrap();
    let client = s
        .client(company, "Ravi Kumar", "ravi@lumen.in")
        .await
        .unwrap();
    let p = s.project(company, "LUM-1", "Lobby").await.unwrap();
    s.member(p, client, Some(roles.client_lead), MemberStatus::Active)
        .await
        .unwrap();
    s.assign(p, lead).await.unwrap();
    let subject = Uuid::now_v7();
    let record = s
        .on_behalf(
            p,
            "plan_confirmation",
            subject,
            "call",
            d(11, 30),
            "Agreed on the call",
            lead,
        )
        .await
        .unwrap();
    let history = s
        .history_row(
            p,
            "plan_confirmed",
            "studio",
            Some(lead),
            Some(record),
            subject,
            d(11, 30),
            json!({"version": 1}),
        )
        .await
        .unwrap();
    World {
        db,
        admin,
        client,
        record,
        history,
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn on_behalf_and_history_are_append_only(pool: PgPool) {
    let w = world(pool).await;
    let statements = [
        "update app.on_behalf_records set note = 'changed' where id = $1",
        "update app.on_behalf_records set agreed_on = agreed_on - 1 where id = $1",
        "delete from app.on_behalf_records where id = $1",
        "update app.project_history set facts = '{}' where id = $1",
        "delete from app.project_history where id = $1",
    ];
    for sql in statements {
        let id = if sql.contains("history") {
            w.history
        } else {
            w.record
        };
        // As the app, for a studio Admin and for the client.
        for user in [w.admin, w.client] {
            let res = with_user(&w.db.app, user, async |c| {
                sqlx::query(sql).bind(id).execute(&mut *c).await
            })
            .await;
            let why = refusal(res);
            assert!(
                why.starts_with("42501:") || why.ends_with(":append_only"),
                "{sql} as xp_app: {why}"
            );
        }
        // As the worker.
        let worker = w.db.worker_pool().await.unwrap();
        let why = refusal(sqlx::query(sql).bind(id).execute(&worker).await);
        assert!(
            why.starts_with("42501:") || why.ends_with(":append_only"),
            "{sql} as xp_worker: {why}"
        );
    }
    // Defence in depth: even with the privilege, the trigger refuses.
    for (table, sql) in [
        (
            "on_behalf_records",
            "update app.on_behalf_records set note = 'changed' where id = $1",
        ),
        (
            "project_history",
            "update app.project_history set facts = '{}' where id = $1",
        ),
    ] {
        let id = if table == "project_history" {
            w.history
        } else {
            w.record
        };
        // Inside a rolled-back transaction the owner hands xp_app UPDATE and an open policy.
        let mut tx = w.db.admin.begin().await.unwrap();
        for stmt in [
            format!("grant update on app.{table} to xp_app"),
            format!("create policy h6_probe on app.{table} for all to xp_app using (true)"),
            "set local role xp_app".to_string(),
        ] {
            sqlx::query(&stmt).execute(&mut *tx).await.unwrap();
        }
        let why = refusal(sqlx::query(sql).bind(id).execute(&mut *tx).await);
        assert_eq!(why, "P0001:append_only", "{table}");
        tx.rollback().await.unwrap();
    }
    // Nothing changed.
    let note: String = sqlx::query_scalar("select note from app.on_behalf_records where id = $1")
        .bind(w.record)
        .fetch_one(&w.db.admin)
        .await
        .unwrap();
    assert_eq!(note, "Agreed on the call");
}

/// The only functions that can write the append-only tables are owner-owned SECURITY DEFINER
/// functions (inside them `current_user` is the owner, which the guard lets through). Each one
/// is a hole and must be on this list, reviewed (H5's privacy redaction, D13).
const APPEND_ONLY_WRITERS: &[&str] = &[
    "privacy_erase_core",
    "privacy_redact_core",
    // Plan 8 H5: export ledger and erasure cores call these; listed when they write.
    "privacy_erase_user",
    "privacy_redact_note",
    "privacy_reapply",
    // Gate C-6: the 0030 backfill sets `project_id` on entries that had none (owner only, run
    // once by the migration; never callable by the runtime roles).
    "audit_backfill_projects",
    // 0050: the words of an erased person about sharing without QC, when their row is erased (a
    // trigger on app.users; nothing calls it).
    "forget_share_reasons",
];

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn append_only_holes_are_known(pool: PgPool) {
    let writers: Vec<String> = sqlx::query_scalar(
        "select p.proname::text from pg_proc p join pg_namespace n on n.oid = p.pronamespace \
         where n.nspname = 'app' and p.prosecdef \
           and p.prosrc ~* '(update|delete\\s+from|truncate)\\s+(only\\s+)?app\\.(on_behalf_records|project_history|audit_events)\\M' \
         order by 1",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    for f in &writers {
        assert!(
            APPEND_ONLY_WRITERS.contains(&f.as_str()),
            "app.{f} is a SECURITY DEFINER function that rewrites an append-only table; \
             review it and add it to APPEND_ONLY_WRITERS"
        );
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn audit_is_append_only_for_the_app(pool: PgPool) {
    let w = world(pool).await;
    for role in ["xp_app", "xp_worker"] {
        for privilege in ["UPDATE", "DELETE", "TRUNCATE"] {
            let has: bool =
                sqlx::query_scalar("select has_table_privilege($1, 'app.audit_events', $2)")
                    .bind(role)
                    .bind(privilege)
                    .fetch_one(&w.db.admin)
                    .await
                    .unwrap();
            assert!(!has, "{role} holds {privilege} on app.audit_events");
        }
        let column_update: bool =
            sqlx::query_scalar("select has_any_column_privilege($1, 'app.audit_events', 'UPDATE')")
                .bind(role)
                .fetch_one(&w.db.admin)
                .await
                .unwrap();
        assert!(
            !column_update,
            "{role} may update a column of app.audit_events"
        );
    }
    let id: i64 = sqlx::query_scalar(
        "insert into app.audit_events (studio_id, actor_user_id, action, target_type, at) \
         select studio_id, id, 'user.signed_in', 'user', now() from app.users where id = $1 \
         returning id",
    )
    .bind(w.admin.as_uuid())
    .fetch_one(&w.db.admin)
    .await
    .unwrap();
    for sql in [
        "update app.audit_events set data = '{}' where id = $1",
        "delete from app.audit_events where id = $1",
    ] {
        let res = with_user(&w.db.app, w.admin, async |c| {
            sqlx::query(sql).bind(id).execute(&mut *c).await
        })
        .await;
        assert!(refusal(res).starts_with("42501:"), "{sql}");
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn client_cannot_resolve_recorded_by_to_a_person(pool: PgPool) {
    let w = world(pool).await;
    // Residual (a), kept and documented (README "Known limits"): the opaque id is readable...
    let recorded_by: Option<Uuid> = with_user(&w.db.app, w.client, async |c| {
        sqlx::query_scalar("select recorded_by from app.on_behalf_records where id = $1")
            .bind(w.record)
            .fetch_optional(&mut *c)
            .await
    })
    .await
    .unwrap();
    let recorded_by = recorded_by.expect("the client reads its project's record");
    // ...but leads to no person: no studio user row, membership or invitation is readable, so
    // no id of any studio person (recorded_by, actor_id, decided_by, a project's contact) can
    // be turned into a name or contact.
    let (by_id, studio_users, memberships, invitations): (i64, i64, i64, i64) =
        with_user(&w.db.app, w.client, async |c| {
            sqlx::query_as(
                "select (select count(*) from app.users where id = $1), \
                        (select count(*) from app.users where side = 'studio'), \
                        (select count(*) from app.studio_memberships), \
                        (select count(*) from app.invitations where side = 'studio')",
            )
            .bind(recorded_by)
            .fetch_one(&mut *c)
            .await
        })
        .await
        .unwrap();
    assert_eq!(
        (by_id, studio_users, memberships, invitations),
        (0, 0, 0, 0)
    );
    // The client still sees itself (the check is not vacuous).
    let me: i64 = with_user(&w.db.app, w.client, async |c| {
        sqlx::query_scalar("select count(*) from app.users where id = $1")
            .bind(w.client.as_uuid())
            .fetch_one(&mut *c)
            .await
    })
    .await
    .unwrap();
    assert_eq!(me, 1);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn definer_functions_pin_search_path(pool: PgPool) {
    let loose: Vec<String> = sqlx::query_scalar(
        "select p.proname::text || coalesce(' ' || array_to_string(p.proconfig, ','), '') \
         from pg_proc p join pg_namespace n on n.oid = p.pronamespace \
         where n.nspname = 'app' and p.prosecdef \
           and not exists ( \
               select 1 from unnest(coalesce(p.proconfig, '{}')) cfg \
               where cfg like 'search_path=%' \
                 and cfg !~* '(public|\\$user)' ) \
         order by 1",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert!(
        loose.is_empty(),
        "SECURITY DEFINER functions without a pinned search_path (or one naming public): {loose:?}"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn no_function_executable_by_public(pool: PgPool) {
    let open: Vec<String> = sqlx::query_scalar(
        "select p.oid::regprocedure::text from pg_proc p \
         join pg_namespace n on n.oid = p.pronamespace \
         where n.nspname = 'app' \
           and (p.proacl is null \
                or exists (select 1 from aclexplode(p.proacl) a \
                           where a.grantee = 0 and a.privilege_type = 'EXECUTE')) \
         order by 1",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert!(
        open.is_empty(),
        "functions in app executable by PUBLIC: {open:?}"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn xp_app_owns_nothing(pool: PgPool) {
    for role in ["xp_app", "xp_worker"] {
        let owned: Vec<String> = sqlx::query_scalar(
            "select 'relation ' || c.oid::regclass::text from pg_class c \
               where c.relowner = (select oid from pg_roles where rolname = $1) \
             union all \
             select 'function ' || p.oid::regprocedure::text from pg_proc p \
               where p.proowner = (select oid from pg_roles where rolname = $1) \
             union all \
             select 'schema ' || n.nspname from pg_namespace n \
               where n.nspowner = (select oid from pg_roles where rolname = $1) \
             union all \
             select 'type ' || t.typname from pg_type t \
               where t.typowner = (select oid from pg_roles where rolname = $1)",
        )
        .bind(role)
        .fetch_all(&pool)
        .await
        .unwrap();
        assert!(owned.is_empty(), "{role} owns {owned:?}");
        let (superuser, bypass): (bool, bool) =
            sqlx::query_as("select rolsuper, rolbypassrls from pg_roles where rolname = $1")
                .bind(role)
                .fetch_one(&pool)
                .await
                .unwrap();
        assert!(!superuser && !bypass, "{role} is superuser or bypasses RLS");
    }
}

/// Gate S-3: a function the owner creates in `app` later (a future migration) is not executable
/// by PUBLIC without an explicit revoke: the default privileges really apply.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn later_owner_functions_not_executable_by_public(pool: PgPool) {
    let db = TestDb::new(pool).await.unwrap();
    sqlx::query("create function app.zz_probe() returns int language sql as 'select 1'")
        .execute(&db.admin)
        .await
        .unwrap();
    let open: bool =
        sqlx::query_scalar("select has_function_privilege('public', 'app.zz_probe()', 'execute')")
            .fetch_one(&db.admin)
            .await
            .unwrap();
    assert!(!open, "a new owner function is executable by PUBLIC");
    let refused = sqlx::query("select app.zz_probe()").execute(&db.app).await;
    assert!(refused.is_err(), "xp_app may not run it without a grant");
}
