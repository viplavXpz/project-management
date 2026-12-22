//! Markets (migration 0136, 22 Dec 2026): Lead preferences saved before markets narrow only
//! within the SDR's market. Every SDR becomes India, so countries other than India go from their
//! preferences, and lists of the other market; the sales manager (no market) keeps hers. A limit
//! that would be left empty (an SDR set to "UAE only") is kept as it is, never widened to "any".

use std::borrow::Cow;

use db::testing::StudioFixture;
use domain::ids::StudioId;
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

async fn takes(pool: &PgPool, user: domain::ids::UserId) -> Value {
    sqlx::query_scalar(
        "select value from app.sales_rep_settings where user_id = $1 and key = 'day.takes'",
    )
    .bind(user.as_uuid())
    .fetch_one(pool)
    .await
    .unwrap()
}

async fn put_takes(pool: &PgPool, studio: StudioId, user: domain::ids::UserId, v: Value) {
    sqlx::query(
        "insert into app.sales_rep_settings (studio_id, user_id, key, value, updated_at) \
         values ($1, $2, 'day.takes', $3, now())",
    )
    .bind(studio.as_uuid())
    .bind(user.as_uuid())
    .bind(v)
    .execute(pool)
    .await
    .unwrap();
}

#[tokio::test]
async fn lead_preferences_keep_only_the_sdrs_markets_countries() {
    let _ = dotenvy::dotenv();
    let base = std::env::var("MIGRATOR_DATABASE_URL")
        .or_else(|_| std::env::var("DATABASE_URL"))
        .expect("MIGRATOR_DATABASE_URL");
    let name = format!("xp_markets_{}", Uuid::now_v7().simple());
    let mut server = PgConnection::connect(&base).await.unwrap();
    sqlx::query(&format!("create database \"{name}\" template template0"))
        .execute(&mut server)
        .await
        .unwrap();
    let url = url_with_db(&base, &name);
    migrate(&url, |v| v < 136).await;
    let pool = PgPoolOptions::new()
        .max_connections(3)
        .connect(&url)
        .await
        .unwrap();

    let studio: Uuid =
        sqlx::query_scalar("insert into app.studios (name) values ('Before markets') returning id")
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
    drop(c);
    // Ravi: India and the UK, a segment and a list. Rina: the UK only. The sales manager: the UK
    // (she has no market, so nothing to narrow to).
    put_takes(
        &pool,
        fx.id,
        w.rep_a,
        json!({ "countries": ["IN", "GB"], "segments": ["Retail"], "list_ids": [w.list_hot] }),
    )
    .await;
    put_takes(&pool, fx.id, w.rep_b, json!({ "countries": ["AE"] })).await;
    put_takes(
        &pool,
        fx.id,
        w.lead,
        json!({ "countries": ["GB"], "segments": [], "list_ids": [] }),
    )
    .await;

    migrate(&url, |_| true).await;

    assert_eq!(
        takes(&pool, w.rep_a).await,
        json!({ "countries": ["IN"], "segments": ["Retail"], "list_ids": [w.list_hot] })
    );
    // "UAE only" stays "UAE only": nothing of India would be left, and an empty limit is "any".
    assert_eq!(takes(&pool, w.rep_b).await, json!({ "countries": ["AE"] }));
    assert_eq!(
        takes(&pool, w.lead).await,
        json!({ "countries": ["GB"], "segments": [], "list_ids": [] })
    );
    let markets: Vec<(Uuid, String)> =
        sqlx::query_as("select user_id, market from app.sales_rep_markets order by user_id")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(markets.len(), 2, "{markets:?}");
    assert!(markets.iter().all(|(_, m)| m == "india"));

    pool.close().await;
    let _ = sqlx::query(&format!("drop database \"{name}\" with (force)"))
        .execute(&mut server)
        .await;
}
