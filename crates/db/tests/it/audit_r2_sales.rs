//! Migration 0144 (round 2 of the 23 Dec audit, area 2), on a database made before 0141: a bulk
//! status change made before #54 (no `no_call`) is tagged and counted nowhere (data #1, tc #20);
//! a qualified lead the old rule parked is out of Parked (sdr #6); one it moved to another SDR
//! goes back to its rep, on its history and in the audit log (B2, the owner, 24 Dec).

use std::borrow::Cow;

use chrono::{DateTime, Duration, Utc};
use db::testing::StudioFixture;
use domain::ids::{StudioId, UserId};
use domain::sales::ids::SalesPersonId;
use serde_json::{Value, json};
use sqlx::migrate::{Migration, Migrator};
use sqlx::postgres::PgPoolOptions;
use sqlx::{Connection, PgConnection, PgPool};
use uuid::Uuid;

fn url_with_db(base: &str, db: &str) -> String {
    let (head, _) = base.rsplit_once('/').expect("a database URL");
    format!("{head}/{db}")
}

async fn migrate(url: &str, keep: impl Fn(i64) -> bool) {
    let subset: Vec<Migration> = db::MIGRATOR
        .iter()
        .filter(|m| keep(m.version))
        .cloned()
        .collect();
    let migrator = Migrator {
        migrations: Cow::Owned(subset),
        ignore_missing: true,
        locking: true,
        no_tx: false,
    };
    let mut conn = PgConnection::connect(url).await.unwrap();
    migrator.run(&mut conn).await.unwrap();
}

async fn exec(pool: &PgPool, sql: &str, p: SalesPersonId) {
    sqlx::query(sql)
        .bind(p.as_uuid())
        .execute(pool)
        .await
        .unwrap();
}

/// A status entry by `actor` at `at`, as the release before wrote it.
async fn status_entry(
    pool: &PgPool,
    studio: StudioId,
    p: SalesPersonId,
    actor: UserId,
    at: DateTime<Utc>,
    data: Value,
) -> Uuid {
    sqlx::query_scalar(
        "insert into app.sales_timeline (studio_id, person_id, at, actor_id, kind, summary, data) \
         values ($1, $2, $3, $4, 'status', 'Fresh → Not interested', $5) returning id",
    )
    .bind(studio.as_uuid())
    .bind(p.as_uuid())
    .bind(at)
    .bind(actor.as_uuid())
    .bind(data)
    .fetch_one(pool)
    .await
    .unwrap()
}

async fn audit(
    pool: &PgPool,
    studio: StudioId,
    actor: Option<UserId>,
    action: &str,
    target: (&str, Option<Uuid>),
    data: Value,
    at: DateTime<Utc>,
) {
    sqlx::query(
        "insert into app.audit_events (studio_id, actor_user_id, action, target_type, target_id, \
           data, at) values ($1, $2, $3, $4, $5, $6, $7)",
    )
    .bind(studio.as_uuid())
    .bind(actor.map(|u| u.as_uuid()))
    .bind(action)
    .bind(target.0)
    .bind(target.1)
    .bind(data)
    .bind(at)
    .execute(pool)
    .await
    .unwrap();
}

async fn data_of(pool: &PgPool, entry: Uuid) -> Value {
    sqlx::query_scalar("select data from app.sales_timeline where id = $1")
        .bind(entry)
        .fetch_one(pool)
        .await
        .unwrap()
}

/// (owner, tries, parked, moved by the rule)
async fn lead(pool: &PgPool, p: SalesPersonId) -> (Option<Uuid>, i32, bool, bool) {
    sqlx::query_as(
        "select owner_id, tries, parked_at is not null, reshuffled_at is not null \
         from app.sales_people where id = $1",
    )
    .bind(p.as_uuid())
    .fetch_one(pool)
    .await
    .unwrap()
}

#[tokio::test]
async fn bulk_entries_before_54_are_tagged_and_the_old_rules_qualified_leads_are_put_back() {
    let _ = dotenvy::dotenv();
    let base = std::env::var("MIGRATOR_DATABASE_URL")
        .or_else(|_| std::env::var("DATABASE_URL"))
        .expect("MIGRATOR_DATABASE_URL");
    let name = format!("xp_r2_sales_{}", Uuid::now_v7().simple());
    let mut server = PgConnection::connect(&base).await.unwrap();
    sqlx::query(&format!("create database \"{name}\" template template0"))
        .execute(&mut server)
        .await
        .unwrap();
    let url = url_with_db(&base, &name);
    migrate(&url, |v| v < 141).await;
    let pool = PgPoolOptions::new()
        .max_connections(3)
        .connect(&url)
        .await
        .unwrap();

    let studio: Uuid =
        sqlx::query_scalar("insert into app.studios (name) values ('Before 0141') returning id")
            .fetch_one(&pool)
            .await
            .unwrap();
    let fx = StudioFixture {
        admin: pool.clone(),
        id: StudioId(studio),
    };
    let mut c = pool.acquire().await.unwrap();
    let roles = db::roles::seed_builtin_roles(&mut c, fx.id).await.unwrap();
    let w = db::sales::testing::world_in(&fx, &mut c, roles)
        .await
        .unwrap();
    let person = async |c: &mut PgConnection, owner: UserId, name: &str, status: &str| {
        db::sales::testing::person_alone(c, fx.id, Some(owner), name, status, None)
            .await
            .unwrap()
    };
    let bulked = person(&mut c, w.lead, "Bulk Lead", "FU").await;
    let by_hand = person(&mut c, w.rep_a, "Hand Lead", "FU").await;
    let parked_cb = person(&mut c, w.rep_a, "Parked Call Back", "CB").await;
    let parked_nr = person(&mut c, w.rep_a, "Parked No Response", "NR").await;
    let moved_dc = person(&mut c, w.rep_b, "Moved Discovery", "DC").await;
    let moved_on = person(&mut c, w.lead, "Moved Again", "CB").await;
    drop(c);
    let t0: DateTime<Utc> = "2026-12-18T05:00:00Z".parse().unwrap();

    // 18 Dec: the sales manager closes a lead in bulk (the release before #54 wrote no
    // `no_call`); a rep sets a status by hand a minute later.
    let bulk_entry = status_entry(
        &pool,
        fx.id,
        bulked,
        w.lead,
        t0,
        json!({ "from": "FU", "to": "NI", "lost_reason": "Not interested" }),
    )
    .await;
    audit(
        &pool,
        fx.id,
        Some(w.lead),
        "sales.bulk_changed",
        ("sales_bulk_edit", Some(Uuid::now_v7())),
        json!({ "change": { "kind": "status", "code": "NI" }, "changed": 1 }),
        t0,
    )
    .await;
    let hand_entry = status_entry(
        &pool,
        fx.id,
        by_hand,
        w.rep_a,
        t0 + Duration::minutes(1),
        json!({ "from": "FU", "to": "NI", "lost_reason": "Not interested" }),
    )
    .await;

    // The old rule parked a call-back and an untouched lead, and moved a discovery call from
    // Ravi to Rina; another it moved the manager has since taken.
    for p in [parked_cb, parked_nr] {
        exec(
            &pool,
            "update app.sales_people set tries = 5, parked_at = '2026-12-18 10:00+05:30' \
             where id = $1",
            p,
        )
        .await;
    }
    for p in [moved_dc, moved_on] {
        exec(
            &pool,
            "update app.sales_people set tries = 0, reshuffled_at = '2026-12-18 10:00+05:30', \
               next_try_at = '2026-12-19 09:00+05:30' where id = $1",
            p,
        )
        .await;
        audit(
            &pool,
            fx.id,
            None,
            "sales.owner_changed",
            ("sales_person", Some(p.as_uuid())),
            json!({ "from": w.rep_a, "to": w.rep_b, "reason": "no_answer", "person_id": p,
                    "tries": 5 }),
            t0,
        )
        .await;
    }

    migrate(&url, |_| true).await;

    // 1. The bulk entry is tagged both ways; the one set by hand is not.
    let bulk = data_of(&pool, bulk_entry).await;
    assert_eq!(
        (&bulk["bulk"], &bulk["no_call"]),
        (&json!(true), &json!(true)),
        "{bulk}"
    );
    let hand = data_of(&pool, hand_entry).await;
    assert!(
        hand.get("bulk").is_none() && hand.get("no_call").is_none(),
        "{hand}"
    );
    // Team numbers leave the bulk close out and keep the one by hand.
    let reasons: Vec<(String, i64)> = sqlx::query_as(
        "select reason, n from app.sales_numbers_reasons_core($1, '2026-12-18', '2026-12-18', \
           null::uuid, null::text)",
    )
    .bind(studio)
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(reasons, vec![("Not interested".to_string(), 1)]);
    // 2. My numbers' calls leave bulk entries out as well.
    let leaves_bulk_out: bool = sqlx::query_scalar(
        "select pg_get_functiondef('app.sales_rep_calls(uuid, uuid, date, date)'::regprocedure) \
           like '%''no_call'', ''bulk'']%'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(leaves_bulk_out);

    // 3. The parked call-back is back in play; the parked untouched lead stays parked.
    assert_eq!(
        lead(&pool, parked_cb).await,
        (Some(w.rep_a.as_uuid()), 0, false, false)
    );
    assert_eq!(
        lead(&pool, parked_nr).await,
        (Some(w.rep_a.as_uuid()), 5, true, false)
    );

    // 4. The discovery call is back with Ravi, with no retry, on its history and in the audit
    // log; the lead the manager took since stays with the manager.
    assert_eq!(
        lead(&pool, moved_dc).await,
        (Some(w.rep_a.as_uuid()), 0, false, false)
    );
    let next: Option<DateTime<Utc>> =
        sqlx::query_scalar("select next_try_at from app.sales_people where id = $1")
            .bind(moved_dc.as_uuid())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(next, None);
    let (summary, data): (String, Value) = sqlx::query_as(
        "select summary, data from app.sales_timeline where person_id = $1 and kind = 'owner'",
    )
    .bind(moved_dc.as_uuid())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        summary,
        "Moved back from Rina Rep to Ravi Rep: a qualified lead stays with its rep"
    );
    assert_eq!(
        (&data["from"], &data["to"], &data["reason"]),
        (
            &json!(w.rep_b.as_uuid()),
            &json!(w.rep_a.as_uuid()),
            &json!("moved_back")
        )
    );
    let logged: i64 = sqlx::query_scalar(
        "select count(*) from app.audit_events where action = 'sales.owner_changed' \
           and target_id = $1 and data ->> 'reason' = 'moved_back' \
           and (data ->> 'to')::uuid = $2",
    )
    .bind(moved_dc.as_uuid())
    .bind(w.rep_a.as_uuid())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(logged, 1);
    assert_eq!(lead(&pool, moved_on).await.0, Some(w.lead.as_uuid()));
    let moved_on_entries: i64 =
        sqlx::query_scalar("select count(*) from app.sales_timeline where person_id = $1")
            .bind(moved_on.as_uuid())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(moved_on_entries, 0);

    pool.close().await;
    let _ = sqlx::query(&format!("drop database \"{name}\" with (force)"))
        .execute(&mut server)
        .await;
}
