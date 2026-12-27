//! Migration 0144 (round 2 of the 23 Dec audit, area 2), on a database made before 0141: a bulk
//! status change made before #54 (no `no_call`) is tagged and counted nowhere (data #1, tc #20);
//! a qualified lead the old rule parked is out of Parked (sdr #6); one it moved to another SDR
//! goes back to its rep, on its history and in the audit log (B2, the owner, 24 Dec). Round 3
//! narrows the move back to leads qualified when the rule moved them (data #1) and marks the D13
//! closes of the release before (data #8.2).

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
    // Ravi to Rina (Ravi had reached it the day before); another it moved the manager has since
    // taken.
    status_entry(
        &pool,
        fx.id,
        moved_dc,
        w.rep_a,
        t0 - Duration::days(1),
        json!({ "from": "NR", "to": "DC" }),
    )
    .await;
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

/// Drops the test's database however the test ends, a failed assertion included.
struct DropDb {
    base: String,
    name: String,
}

impl Drop for DropDb {
    fn drop(&mut self) {
        let (base, name) = (self.base.clone(), self.name.clone());
        let _ = std::thread::spawn(move || {
            let Ok(rt) = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            else {
                return;
            };
            rt.block_on(async {
                if let Ok(mut c) = PgConnection::connect(&base).await {
                    let _ =
                        sqlx::query(&format!("drop database if exists \"{name}\" with (force)"))
                            .execute(&mut c)
                            .await;
                }
            });
        })
        .join();
    }
}

/// A new database migrated up to (not including) `before`, dropped when the guard goes.
async fn database_before(before: i64) -> (DropDb, String, PgPool) {
    let _ = dotenvy::dotenv();
    let base = std::env::var("MIGRATOR_DATABASE_URL")
        .or_else(|_| std::env::var("DATABASE_URL"))
        .expect("MIGRATOR_DATABASE_URL");
    let name = format!("xp_r3_sales_{}", Uuid::now_v7().simple());
    let mut server = PgConnection::connect(&base).await.unwrap();
    sqlx::query(&format!("create database \"{name}\" template template0"))
        .execute(&mut server)
        .await
        .unwrap();
    let guard = DropDb {
        base: base.clone(),
        name: name.clone(),
    };
    let url = url_with_db(&base, &name);
    migrate(&url, |v| v < before).await;
    let pool = PgPoolOptions::new()
        .max_connections(3)
        .connect(&url)
        .await
        .unwrap();
    (guard, url, pool)
}

/// A history entry of `kind` on `p`, as the release before wrote it.
async fn entry(
    pool: &PgPool,
    studio: StudioId,
    p: SalesPersonId,
    actor: Option<UserId>,
    at: DateTime<Utc>,
    kind: &str,
    data: Value,
) -> Uuid {
    sqlx::query_scalar(
        "insert into app.sales_timeline (studio_id, person_id, at, actor_id, kind, summary, data) \
         values ($1, $2, $3, $4, $5, 'Before the release', $6) returning id",
    )
    .bind(studio.as_uuid())
    .bind(p.as_uuid())
    .bind(at)
    .bind(actor.map(|u| u.as_uuid()))
    .bind(kind)
    .bind(data)
    .fetch_one(pool)
    .await
    .unwrap()
}

/// The rule's move of `p` from `from` to `to` at `at` (`actor`: none for the rule itself).
#[allow(clippy::too_many_arguments)]
async fn moved_by_rule(
    pool: &PgPool,
    studio: StudioId,
    p: SalesPersonId,
    from: UserId,
    to: UserId,
    actor: Option<UserId>,
    at: DateTime<Utc>,
) {
    exec(
        pool,
        "update app.sales_people set reshuffled_at = coalesce(reshuffled_at, now()) where id = $1",
        p,
    )
    .await;
    audit(
        pool,
        studio,
        actor,
        "sales.owner_changed",
        ("sales_person", Some(p.as_uuid())),
        json!({ "from": from, "to": to, "reason": "no_answer", "person_id": p, "tries": 5 }),
        at,
    )
    .await;
}

/// Round 3 (data #1, #2, #8.2; sec #6; tc #6): 0144 moves back only a lead that was qualified when
/// the rule moved it and that the new rep has not worked since, only for the rule's own moves,
/// only to an active SDR of the lead's market, and only while the lead is still open with the
/// rep it was moved to. Part 3 clears old retries; part 5 marks the D13 closes of the release
/// before.
#[tokio::test]
async fn moves_back_only_leads_qualified_at_the_move_and_marks_old_number_closes() {
    let (_guard, url, pool) = database_before(144).await;
    let studio: Uuid =
        sqlx::query_scalar("insert into app.studios (name) values ('Before 0144') returning id")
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
    let asha = fx
        .sales_staff("Asha Rep", "asha.rep@xperie.nz", roles.sales_rep)
        .await
        .unwrap();
    let gone = fx
        .sales_staff("Gopal Rep", "gopal.rep@xperie.nz", roles.sales_rep)
        .await
        .unwrap();
    sqlx::query(
        "update app.users set status = 'deactivated', deactivated_at = now() where id = $1",
    )
    .bind(gone.as_uuid())
    .execute(&pool)
    .await
    .unwrap();
    let person = async |c: &mut PgConnection, owner: UserId, name: &str, status: &str| {
        db::sales::testing::person_alone(c, fx.id, Some(owner), name, status, None)
            .await
            .unwrap()
    };
    // Each moved from Ravi (rep A) to Rina (rep B) unless said otherwise.
    let qualified = person(&mut c, w.rep_b, "Qualified Then Moved", "DC").await;
    let won_after = person(&mut c, w.rep_b, "Won After The Move", "MS").await;
    let still_fresh = person(&mut c, w.rep_b, "Still Fresh", "FU").await;
    let closed = person(&mut c, w.rep_b, "Closed Discovery", "DC").await;
    let to_inactive = person(&mut c, w.rep_b, "Back To Nobody", "DC").await;
    let twice = person(&mut c, asha, "Moved Twice", "CB").await;
    let by_person = person(&mut c, w.rep_b, "Moved By A Person", "DC").await;
    let worked = person(&mut c, w.rep_b, "Worked By Rina", "DC").await;
    let on_whatsapp = person(&mut c, w.rep_b, "On WhatsApp With Rina", "DC").await;
    let by_email = person(&mut c, w.rep_b, "Emailed By Rina", "MB").await;
    let not_contactable = person(&mut c, w.rep_a, "Not Contactable", "NC").await;
    let retrying = person(&mut c, w.rep_a, "Old Retry", "CB").await;
    let emptied = person(&mut c, w.rep_a, "Number Taken Away", "NNF").await;
    let after_call = person(&mut c, w.rep_a, "Closed After A Call", "NNF").await;
    let by_system = person(&mut c, w.rep_a, "Closed By Apollo", "NNF").await;
    drop(c);
    let before: DateTime<Utc> = "2026-12-17T05:00:00Z".parse().unwrap();
    let t0: DateTime<Utc> = "2026-12-18T05:00:00Z".parse().unwrap();
    let later = t0 + Duration::hours(2);
    let qual = |to: &str| json!({ "from": "NR", "to": to });

    // Qualified before the move, never worked since: back to Ravi.
    entry(
        &pool,
        fx.id,
        qualified,
        Some(w.rep_a),
        before,
        "status",
        qual("DC"),
    )
    .await;
    moved_by_rule(&pool, fx.id, qualified, w.rep_a, w.rep_b, None, t0).await;
    // No response at the move (the rule was right), then Rina booked a meeting: stays with Rina.
    entry(
        &pool,
        fx.id,
        won_after,
        Some(w.rep_a),
        before,
        "call",
        qual("NR"),
    )
    .await;
    moved_by_rule(&pool, fx.id, won_after, w.rep_a, w.rep_b, None, t0).await;
    entry(
        &pool,
        fx.id,
        won_after,
        Some(w.rep_b),
        later,
        "call",
        json!({ "from": "NR", "to": "MS" }),
    )
    .await;
    // Untouched now: stays.
    moved_by_rule(&pool, fx.id, still_fresh, w.rep_a, w.rep_b, None, t0).await;
    // Closed since: stays.
    entry(
        &pool,
        fx.id,
        closed,
        Some(w.rep_a),
        before,
        "status",
        qual("DC"),
    )
    .await;
    moved_by_rule(&pool, fx.id, closed, w.rep_a, w.rep_b, None, t0).await;
    exec(
        &pool,
        "update app.sales_people set lane = 'closed' where id = $1",
        closed,
    )
    .await;
    // Its rep has left: stays, with no entry.
    entry(
        &pool,
        fx.id,
        to_inactive,
        Some(gone),
        before,
        "status",
        qual("DC"),
    )
    .await;
    moved_by_rule(&pool, fx.id, to_inactive, gone, w.rep_b, None, t0).await;
    // Moved twice (Ravi to Rina, then Rina to Asha): back to Rina, the rep of the latest move.
    entry(
        &pool,
        fx.id,
        twice,
        Some(w.rep_a),
        before,
        "status",
        qual("CB"),
    )
    .await;
    moved_by_rule(&pool, fx.id, twice, w.rep_a, w.rep_b, None, t0).await;
    moved_by_rule(&pool, fx.id, twice, w.rep_b, asha, None, later).await;
    // A "no_answer" move someone made by hand is not the rule's: stays.
    entry(
        &pool,
        fx.id,
        by_person,
        Some(w.rep_a),
        before,
        "status",
        qual("DC"),
    )
    .await;
    moved_by_rule(&pool, fx.id, by_person, w.rep_a, w.rep_b, Some(w.lead), t0).await;
    // Qualified at the move, but Rina has worked it since: stays.
    entry(
        &pool,
        fx.id,
        worked,
        Some(w.rep_a),
        before,
        "status",
        qual("DC"),
    )
    .await;
    moved_by_rule(&pool, fx.id, worked, w.rep_a, w.rep_b, None, t0).await;
    entry(
        &pool,
        fx.id,
        worked,
        Some(w.rep_b),
        later,
        "call",
        json!({ "from": "DC", "to": "DC", "connected": true }),
    )
    .await;
    // Qualified at the move, and Rina has been in a WhatsApp conversation or emailed since:
    // that is work too (data #10, round 4), so both stay.
    for (p, kind) in [(on_whatsapp, "whatsapp"), (by_email, "email")] {
        entry(&pool, fx.id, p, Some(w.rep_a), before, "status", qual("DC")).await;
        moved_by_rule(&pool, fx.id, p, w.rep_a, w.rep_b, None, t0).await;
        entry(
            &pool,
            fx.id,
            p,
            Some(w.rep_b),
            later,
            kind,
            json!({ "direction": "out" }),
        )
        .await;
    }
    // Part 6: a lead at Not contactable while the status was still open, parked with a retry and
    // a next action (round 5, 1.3).
    exec(
        &pool,
        "update app.sales_people set tries = 5, parked_at = '2026-12-18 10:00+05:30', \
           next_try_at = '2026-12-19 09:00+05:30', follow_up_on = '2026-12-20', \
           follow_up_time = '11:00', follow_up_action = 'whatsapp', \
           waiting_for = 'A reply' where id = $1",
        not_contactable,
    )
    .await;
    // Part 3: a call-back with the old wrap-up's retry, never parked.
    exec(
        &pool,
        "update app.sales_people set next_try_at = '2026-12-19 09:00+05:30' where id = $1",
        retrying,
    )
    .await;
    // Part 5: three no-mobile closes of the release before.
    for p in [emptied, after_call, by_system] {
        exec(
            &pool,
            "update app.sales_people set lane = 'closed', lost_reason = 'No mobile number to call', \
               hand_removed_phones = '{+919876509999}' where id = $1",
            p,
        )
        .await;
    }
    let close = json!({ "from": "FU", "to": "NNF", "rule": "no_mobile", "no_call": true });
    let emptied_close = entry(
        &pool,
        fx.id,
        emptied,
        Some(w.rep_a),
        t0,
        "status",
        close.clone(),
    )
    .await;
    let call_close = entry(
        &pool,
        fx.id,
        after_call,
        Some(w.rep_a),
        t0,
        "status",
        close.clone(),
    )
    .await;
    entry(
        &pool,
        fx.id,
        after_call,
        Some(w.rep_a),
        t0,
        "call",
        json!({ "from": "FU", "to": "FU", "connected": false }),
    )
    .await;
    let system_close = entry(&pool, fx.id, by_system, None, t0, "status", close).await;

    migrate(&url, |_| true).await;

    let owner = async |p: SalesPersonId| lead(&pool, p).await.0;
    assert_eq!(
        owner(qualified).await,
        Some(w.rep_a.as_uuid()),
        "back to Ravi"
    );
    assert_eq!(
        owner(won_after).await,
        Some(w.rep_b.as_uuid()),
        "Rina won it"
    );
    assert_eq!(owner(still_fresh).await, Some(w.rep_b.as_uuid()));
    assert_eq!(owner(closed).await, Some(w.rep_b.as_uuid()));
    assert_eq!(owner(to_inactive).await, Some(w.rep_b.as_uuid()));
    assert_eq!(
        owner(twice).await,
        Some(w.rep_b.as_uuid()),
        "the latest move's rep"
    );
    assert_eq!(owner(by_person).await, Some(w.rep_b.as_uuid()));
    assert_eq!(owner(worked).await, Some(w.rep_b.as_uuid()));
    assert_eq!(
        owner(on_whatsapp).await,
        Some(w.rep_b.as_uuid()),
        "on WhatsApp"
    );
    assert_eq!(owner(by_email).await, Some(w.rep_b.as_uuid()), "emailed");
    let moved_back: Vec<Uuid> = sqlx::query_scalar(
        "select person_id from app.sales_timeline where kind = 'owner' \
           and data ->> 'reason' = 'moved_back' order by person_id",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    let mut expected = vec![qualified.as_uuid(), twice.as_uuid()];
    expected.sort();
    assert_eq!(moved_back, expected, "an entry only where it moved back");
    let audited: i64 = sqlx::query_scalar(
        "select count(*) from app.audit_events where data ->> 'reason' = 'moved_back'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(audited, 2);

    // Part 3: no retry left on the call-back.
    let next: Option<DateTime<Utc>> =
        sqlx::query_scalar("select next_try_at from app.sales_people where id = $1")
            .bind(retrying.as_uuid())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(next, None);

    // Part 5: only the close made by taking a number away is marked.
    let marked = async |e: Uuid| data_of(&pool, e).await.get("emptied") == Some(&json!(true));
    assert!(marked(emptied_close).await);
    assert!(!marked(call_close).await, "a close after a call");
    assert!(!marked(system_close).await, "a close nobody made by hand");

    // Part 6: Not contactable is closed, and so is the lead at it: off Today, not parked, no
    // retry, with no history entry.
    let nc_lane: String = sqlx::query_scalar(
        "select lane from app.sales_statuses where studio_id = $1 and code = 'NC'",
    )
    .bind(studio)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(nc_lane, "closed");
    let nc: (String, bool, Option<DateTime<Utc>>) = sqlx::query_as(
        "select lane, parked_at is not null, next_try_at from app.sales_people where id = $1",
    )
    .bind(not_contactable.as_uuid())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(nc, ("closed".to_string(), false, None));
    // Its next action and tries went too, as a change to a closed status leaves them (round 5,
    // 1.3).
    type NextAction = (
        i32,
        Option<chrono::NaiveDate>,
        Option<chrono::NaiveTime>,
        Option<String>,
        Option<String>,
    );
    let next: NextAction = sqlx::query_as(
        "select tries, follow_up_on, follow_up_time, follow_up_action, waiting_for \
         from app.sales_people where id = $1",
    )
    .bind(not_contactable.as_uuid())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(next, (0, None, None, None, None));
    let nc_entries: i64 =
        sqlx::query_scalar("select count(*) from app.sales_timeline where person_id = $1")
            .bind(not_contactable.as_uuid())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(nc_entries, 0);

    // Part 7: a status moved to the closed lane takes its parked lead out of Parked, with its
    // next action (round 5, 1.3: data #3).
    let parked = {
        let mut c = pool.acquire().await.unwrap();
        db::sales::testing::person_alone(&mut c, fx.id, Some(w.rep_a), "Parked Kdm", "FOK", None)
            .await
            .unwrap()
    };
    exec(
        &pool,
        "update app.sales_people set tries = 5, parked_at = '2026-12-18 10:00+05:30', \
           follow_up_on = '2026-12-20', follow_up_action = 'email', waiting_for = 'A reply' \
         where id = $1",
        parked,
    )
    .await;
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("select set_config('app.user_id', $1, true)")
        .bind(w.lead.as_uuid().to_string())
        .execute(&mut *tx)
        .await
        .unwrap();
    let moved: Vec<(Uuid, Option<Uuid>)> =
        sqlx::query_as("select * from app.sales_status_relane('FOK', 'closed', now())")
            .fetch_all(&mut *tx)
            .await
            .unwrap();
    tx.commit().await.unwrap();
    assert_eq!(moved, vec![(parked.as_uuid(), Some(w.rep_a.as_uuid()))]);
    // Its tries go too (round 6, 1.3: data #3, tc #12).
    let after: (
        String,
        bool,
        Option<chrono::NaiveDate>,
        Option<String>,
        Option<String>,
        i32,
    ) = sqlx::query_as(
        "select lane, parked_at is not null, follow_up_on, follow_up_action, waiting_for, tries \
             from app.sales_people where id = $1",
    )
    .bind(parked.as_uuid())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(after, ("closed".to_string(), false, None, None, None, 0));
    pool.close().await;
}

/// A call to `p` by `rep` at `at` (`result`; `counted`: D11's flag), as the release before saved it.
async fn call(
    pool: &PgPool,
    studio: StudioId,
    p: SalesPersonId,
    rep: UserId,
    at: DateTime<Utc>,
    result: &str,
    counted: bool,
) {
    sqlx::query(
        "insert into app.sales_calls (studio_id, person_id, rep_id, direction, source, \
           number_e164, result, started_at, ended_at, counted) \
         values ($1, $2, $3, 'out', 'phone', '+919876500000', $4, $5, $5, $6)",
    )
    .bind(studio.as_uuid())
    .bind(p.as_uuid())
    .bind(rep.as_uuid())
    .bind(result)
    .bind(at)
    .bind(counted)
    .execute(pool)
    .await
    .unwrap();
}

/// Round 6, 1.5 (B20, the owner, 27 Dec; data #2): leads the old "Call back on…" turned from
/// never reached into CB go back to No response before part 3 zeroes their tries: their day kept,
/// their tries recounted from the counted misses since their last answered call, and one history
/// entry each, marked as the rule's. A lead someone reached, or made CB by hand or after an
/// answered call, stays at CB. Part 7's relane and the one-off clean-up leave no closed lead with
/// tries (round 6, 1.3: invariant SA11).
#[tokio::test]
async fn old_call_backs_of_never_reached_leads_go_back_to_no_response() {
    let (_guard, url, pool) = database_before(144).await;
    let studio: Uuid =
        sqlx::query_scalar("insert into app.studios (name) values ('Before 0144') returning id")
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
    let person = async |c: &mut PgConnection, name: &str, status: &str| {
        db::sales::testing::person_alone(c, fx.id, Some(w.rep_a), name, status, None)
            .await
            .unwrap()
    };
    let fresh = person(&mut c, "Never Reached", "CB").await;
    let after_answer = person(&mut c, "Reached Once Before", "CB").await;
    let missed_again = person(&mut c, "Missed Again At Cb", "CB").await;
    let answered_since = person(&mut c, "Answered Since", "CB").await;
    let answered_entry = person(&mut c, "Answered Entry Since", "CB").await;
    let qualified = person(&mut c, "Reached Then Missed", "CB").await;
    let by_hand = person(&mut c, "Call Back By Hand", "CB").await;
    let connected = person(&mut c, "Answered Call Back", "CB").await;
    let closed_tries = person(&mut c, "Closed With Tries", "NI").await;
    drop(c);
    let t0: DateTime<Utc> = "2026-12-18T05:00:00Z".parse().unwrap();
    let day = |d: i64| t0 + Duration::days(d);
    let cb_from = |from: &str, connected: bool| {
        json!({ "from": from, "to": "CB", "connected": connected,
                "follow_up_on": "2026-12-30" })
    };
    for p in [
        fresh,
        after_answer,
        missed_again,
        answered_since,
        answered_entry,
        qualified,
        by_hand,
        connected,
    ] {
        exec(
            &pool,
            "update app.sales_people set follow_up_on = '2026-12-30', follow_up_action = 'call', \
               tries = 1 where id = $1",
            p,
        )
        .await;
    }
    exec(
        &pool,
        "update app.sales_people set tries = 4 where id = $1",
        closed_tries,
    )
    .await;
    let (sid, rep) = (fx.id, w.rep_a);
    let miss = async |p: SalesPersonId, at: DateTime<Utc>, counted: bool| {
        call(&pool, sid, p, rep, at, "no_answer", counted).await
    };
    // Three misses, one a repeat of its half-day (uncounted), the last with "Call back on…".
    miss(fresh, day(-2), true).await;
    miss(fresh, day(-1), true).await;
    miss(fresh, day(-1) + Duration::hours(1), false).await;
    miss(fresh, t0, true).await;
    entry(
        &pool,
        fx.id,
        fresh,
        Some(w.rep_a),
        t0,
        "call",
        cb_from("NR", false),
    )
    .await;
    // Answered once (and set back to Fresh), then two misses: tries 2.
    miss(after_answer, day(-3), true).await;
    call(
        &pool,
        fx.id,
        after_answer,
        w.rep_a,
        day(-2),
        "answered",
        true,
    )
    .await;
    miss(after_answer, day(-1), true).await;
    miss(after_answer, t0, true).await;
    entry(
        &pool,
        fx.id,
        after_answer,
        Some(w.rep_a),
        t0,
        "call",
        cb_from("FU", false),
    )
    .await;
    // Made CB from New, then missed again at CB: still nobody reached it.
    miss(missed_again, t0, true).await;
    entry(
        &pool,
        fx.id,
        missed_again,
        Some(w.rep_a),
        t0,
        "call",
        cb_from("UNKNOWN", false),
    )
    .await;
    miss(missed_again, day(1), true).await;
    entry(
        &pool,
        fx.id,
        missed_again,
        Some(w.rep_a),
        day(1),
        "call",
        json!({ "from": "CB", "to": "CB", "connected": false }),
    )
    .await;
    // Answered since (a call not wrapped up, then one saved as answered): stays.
    entry(
        &pool,
        fx.id,
        answered_since,
        Some(w.rep_a),
        t0,
        "call",
        cb_from("NR", false),
    )
    .await;
    call(
        &pool,
        fx.id,
        answered_since,
        w.rep_a,
        day(1),
        "answered",
        true,
    )
    .await;
    entry(
        &pool,
        fx.id,
        answered_entry,
        Some(w.rep_a),
        t0,
        "call",
        cb_from("NR", false),
    )
    .await;
    entry(
        &pool,
        fx.id,
        answered_entry,
        Some(w.rep_a),
        day(1),
        "call",
        json!({ "from": "CB", "to": "CB", "connected": true }),
    )
    .await;
    // Someone reached it (Discovery call done), then a miss with "Call back on…": stays.
    entry(
        &pool,
        fx.id,
        qualified,
        Some(w.rep_a),
        t0,
        "call",
        cb_from("DC", false),
    )
    .await;
    // Set to Call back by hand, or after an answered call: stays.
    entry(
        &pool,
        fx.id,
        by_hand,
        Some(w.rep_a),
        t0,
        "status",
        json!({ "from": "NR", "to": "CB" }),
    )
    .await;
    entry(
        &pool,
        fx.id,
        connected,
        Some(w.rep_a),
        t0,
        "call",
        cb_from("NR", true),
    )
    .await;

    migrate(&url, |_| true).await;

    type Row = (String, String, i32, Option<chrono::NaiveDate>, bool, bool);
    let row = async |p: SalesPersonId| -> Row {
        sqlx::query_as(
            "select status, lane, tries, follow_up_on, next_try_at is not null, \
               parked_at is not null from app.sales_people where id = $1",
        )
        .bind(p.as_uuid())
        .fetch_one(&pool)
        .await
        .unwrap()
    };
    let on = chrono::NaiveDate::from_ymd_opt(2026, 12, 30);
    let nr = |tries: i32| -> Row { ("NR".into(), "working".into(), tries, on, false, false) };
    assert_eq!(row(fresh).await, nr(3), "three counted misses");
    assert_eq!(
        row(after_answer).await,
        nr(2),
        "the misses since the answer"
    );
    assert_eq!(row(missed_again).await, nr(2), "missed again at CB");
    // Left at CB; part 3 then zeroes their tries, as before.
    let cb: Row = ("CB".into(), "working".into(), 0, on, false, false);
    for (p, why) in [
        (answered_since, "answered since"),
        (answered_entry, "an answered call entry since"),
        (qualified, "someone reached it"),
        (by_hand, "set by hand"),
        (connected, "after an answered call"),
    ] {
        assert_eq!(row(p).await, cb, "{why}");
    }
    // One history entry on each lead moved back, marked as the rule's (no call, no Numbers).
    let entries: Vec<(Uuid, Option<Uuid>, Value)> = sqlx::query_as(
        "select person_id, actor_id, data from app.sales_timeline \
         where data ->> 'rule' = 'b9_backfill' order by person_id",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    let mut expected = vec![
        fresh.as_uuid(),
        after_answer.as_uuid(),
        missed_again.as_uuid(),
    ];
    expected.sort();
    assert_eq!(
        entries.iter().map(|e| e.0).collect::<Vec<_>>(),
        expected,
        "one entry each"
    );
    for (_, actor, data) in &entries {
        assert_eq!(*actor, None);
        assert_eq!(
            (&data["from"], &data["to"], &data["no_call"]),
            (&json!("CB"), &json!("NR"), &json!(true))
        );
    }
    // Run again (as after the deploy): nothing more changes.
    let again = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/migrations/0144_audit_r2_sales_rules.sql"
    ))
    .unwrap();
    let mut tx = pool.begin().await.unwrap();
    sqlx::raw_sql(&again).execute(&mut *tx).await.unwrap();
    tx.commit().await.unwrap();
    let count: i64 = sqlx::query_scalar(
        "select count(*) from app.sales_timeline where data ->> 'rule' = 'b9_backfill'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(count, 3, "re-runnable");
    assert_eq!(row(fresh).await, nr(3));
    // A closed lead an earlier relane left with tries has none (invariant SA11).
    let tries: i32 = sqlx::query_scalar("select tries from app.sales_people where id = $1")
        .bind(closed_tries.as_uuid())
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(tries, 0);
    pool.close().await;
}

/// Round 7, 2.1 (data #3, tc #2): B20 counts a moved lead's tries as D11 does, on data like
/// live's: every call before 0141 is `counted` (the column's default), so a repeat in one
/// half-day (by the same rep or another) is one try; a change of rep starts them again; and no
/// lead comes out with more than the studio's retry limit less one, so none parks on its first
/// miss after the release. 2.2 (data #4, reg #3, tc #11): a Not contactable lead made CB moves
/// too; one that wrote since, or whose reply waits, stays; an undated one gets a retry now and
/// its entry doesn't say it keeps a day. 2.3: deploy/sql/b20-call-backs.sql moves what the
/// release before wrote after 0144, leaves what came before, and changes nothing a second time.
#[tokio::test]
async fn old_call_back_tries_follow_d11_for_calls_before_0141() {
    let (_guard, url, pool) = database_before(144).await;
    let studio: Uuid =
        sqlx::query_scalar("insert into app.studios (name) values ('Before 0144') returning id")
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
    let person = async |c: &mut PgConnection, name: &str| {
        db::sales::testing::person_alone(c, fx.id, Some(w.rep_a), name, "CB", None)
            .await
            .unwrap()
    };
    let repeats = person(&mut c, "Repeat In One Half Day").await;
    let brought = person(&mut c, "Brought Back Then Missed").await;
    let many = person(&mut c, "Seven Half Days").await;
    let from_nc = person(&mut c, "Not Contactable Before").await;
    let wrote = person(&mut c, "Wrote On Whatsapp").await;
    let waiting = person(&mut c, "Email Reply Waiting").await;
    let undated = person(&mut c, "No Day Set").await;
    drop(c);
    // The studio's retry limit is 4: at most 3 tries come out.
    sqlx::query(
        "insert into app.sales_settings (studio_id, key, value) values ($1, 'day.retry', $2)",
    )
    .bind(studio)
    .bind(json!({ "max_tries": 4, "gap_working_days": 2, "alternate_half_day": true }))
    .execute(&pool)
    .await
    .unwrap();
    for p in [repeats, brought, many, from_nc, wrote, waiting] {
        exec(
            &pool,
            "update app.sales_people set follow_up_on = '2026-12-30', follow_up_action = 'call' \
             where id = $1",
            p,
        )
        .await;
    }
    exec(
        &pool,
        "update app.sales_people set needs_email_at = '2026-12-19T06:00:00Z' where id = $1",
        waiting,
    )
    .await;
    // 05:00 UTC is 10:30 on an India lead's clock: a morning.
    let t0: DateTime<Utc> = "2026-12-18T05:00:00Z".parse().unwrap();
    let day = |d: i64| t0 + Duration::days(d);
    let (sid, rep_a, rep_b) = (fx.id, w.rep_a, w.rep_b);
    let miss = async |p: SalesPersonId, rep: UserId, at: DateTime<Utc>| {
        call(&pool, sid, p, rep, at, "no_answer", true).await
    };
    let made_cb = async |p: SalesPersonId, from: &str, at: DateTime<Utc>| {
        entry(
            &pool,
            sid,
            p,
            Some(rep_a),
            at,
            "call",
            json!({ "from": from, "to": "CB", "connected": false }),
        )
        .await;
    };
    // Two misses 20 minutes apart (two reps), then one the next day: two half-days.
    miss(repeats, rep_a, day(-1)).await;
    miss(repeats, rep_b, day(-1) + Duration::minutes(20)).await;
    miss(repeats, rep_a, t0).await;
    made_cb(repeats, "NR", t0).await;
    // Five misses, then the manager brought it back to another rep, then one miss: one try.
    for d in -7..=-3 {
        miss(brought, rep_a, day(d)).await;
    }
    entry(
        &pool,
        sid,
        brought,
        Some(w.lead),
        day(-2),
        "owner",
        json!({ "from": rep_a, "to": rep_b }),
    )
    .await;
    miss(brought, rep_b, t0).await;
    made_cb(brought, "NR", t0).await;
    // Seven half-days of misses: capped at the limit less one, not parked.
    for d in -6..=0 {
        miss(many, rep_a, day(d)).await;
    }
    made_cb(many, "NR", t0).await;
    // Not contactable, then a miss with "Call back on…".
    miss(from_nc, rep_a, t0).await;
    made_cb(from_nc, "NC", t0).await;
    // The lead wrote on WhatsApp after the Call back: the rep may be answering it.
    miss(wrote, rep_a, t0).await;
    made_cb(wrote, "NR", t0).await;
    sqlx::query(
        "insert into app.sales_wa_messages (studio_id, person_id, direction, body, status, at) \
         values ($1, $2, 'in', 'Call me after 4', 'delivered', $3)",
    )
    .bind(studio)
    .bind(wrote.as_uuid())
    .bind(day(1))
    .execute(&pool)
    .await
    .unwrap();
    // An email reply waits in the rep's Inbox.
    miss(waiting, rep_a, t0).await;
    made_cb(waiting, "NR", t0).await;
    // No day set at all.
    miss(undated, rep_a, t0).await;
    made_cb(undated, "UNKNOWN", t0).await;

    migrate(&url, |_| true).await;

    type Row = (String, i32, Option<chrono::NaiveDate>, bool, bool);
    let row = async |p: SalesPersonId| -> Row {
        sqlx::query_as(
            "select status, tries, follow_up_on, next_try_at is not null, \
               parked_at is not null from app.sales_people where id = $1",
        )
        .bind(p.as_uuid())
        .fetch_one(&pool)
        .await
        .unwrap()
    };
    let on = chrono::NaiveDate::from_ymd_opt(2026, 12, 30);
    let nr = |tries: i32| -> Row { ("NR".into(), tries, on, false, false) };
    assert_eq!(row(repeats).await, nr(2), "one try per half-day");
    assert_eq!(
        row(brought).await,
        nr(1),
        "the change of rep started them again"
    );
    assert_eq!(row(many).await, nr(3), "the retry limit less one");
    assert_eq!(row(from_nc).await, nr(1), "Not contactable made CB");
    let cb: Row = ("CB".into(), 0, on, false, false);
    assert_eq!(row(wrote).await, cb, "wrote on WhatsApp since");
    assert_eq!(row(waiting).await, cb, "a reply waits");
    assert_eq!(
        row(undated).await,
        ("NR".into(), 1, None, true, false),
        "no day: a retry now"
    );
    let summary = async |p: SalesPersonId| -> String {
        sqlx::query_scalar(
            "select summary from app.sales_timeline \
             where person_id = $1 and data ->> 'rule' = 'b9_backfill'",
        )
        .bind(p.as_uuid())
        .fetch_one(&pool)
        .await
        .unwrap()
    };
    assert!(summary(repeats).await.ends_with("and keeps its day"));
    assert!(
        summary(undated).await.ends_with("goes back to No response"),
        "no day to keep"
    );

    // After 0144: the release before makes two more never-reached leads CB. One was saved before
    // 0144 ran (left: the migration already decided on it), one after (moved).
    let mut c = pool.acquire().await.unwrap();
    let before = person(&mut c, "Call Back Before The Migration").await;
    let after = person(&mut c, "Call Back After The Migration").await;
    drop(c);
    let ran: DateTime<Utc> =
        sqlx::query_scalar("select installed_on from _sqlx_migrations where version = 144")
            .fetch_one(&pool)
            .await
            .unwrap();
    miss(before, rep_a, t0).await;
    made_cb(before, "NR", t0).await;
    let later = ran + Duration::minutes(5);
    miss(after, rep_a, later).await;
    made_cb(after, "NR", later).await;
    let helper = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../deploy/sql/b20-call-backs.sql"
    ))
    .unwrap();
    // The helper's function is the migration's, character for character.
    let migration = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/migrations/0144_audit_r2_sales_rules.sql"
    ))
    .unwrap();
    let function = |sql: &str| -> String {
        let start = sql
            .find("create or replace function pg_temp.sales_b20_call_backs")
            .expect("the B20 function");
        let end = start + sql[start..].find("$$;").expect("its end") + 3;
        sql[start..end].to_string()
    };
    assert_eq!(function(&helper), function(&migration), "one B20 move");
    let run = async || -> String {
        let mut c = PgConnection::connect(&url).await.unwrap();
        sqlx::raw_sql(&helper).execute(&mut c).await.unwrap();
        let said: String = sqlx::query_scalar("select current_setting('xp.b20')")
            .fetch_one(&mut c)
            .await
            .unwrap();
        c.close().await.unwrap();
        said
    };
    assert_eq!(
        run().await,
        "1 never-reached Call backs moved back to No response"
    );
    assert_eq!(row(after).await, ("NR".into(), 1, None, true, false));
    assert_eq!(row(before).await.0, "CB", "settled by the migration");
    assert_eq!(
        run().await,
        "0 never-reached Call backs moved back to No response"
    );
    pool.close().await;
}

/// Round 5, 1.4 (tc #1, data #4, reg #6): a studio made after 0144 (a new server, every test
/// database) is seeded with Not contactable closed, as 0144 made it on the live studio.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_new_studio_seeds_not_contactable_closed(pool: PgPool) {
    let db = db::testing::TestDb::new(pool).await.unwrap();
    let fx = db.studio("New Studio").await.unwrap();
    let mut c = db.admin.acquire().await.unwrap();
    db::roles::seed_builtin_roles(&mut c, fx.id).await.unwrap();
    let lane: String = sqlx::query_scalar(
        "select lane from app.sales_statuses where studio_id = $1 and code = 'NC'",
    )
    .bind(fx.id.as_uuid())
    .fetch_one(&mut *c)
    .await
    .unwrap();
    assert_eq!(lane, "closed");
}
