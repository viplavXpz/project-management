//! F: what the notifier sees of the outbox: rows written by committed business transactions,
//! readable and leasable as `xp_notifier`.

use chrono::{TimeZone, Utc};
use db::audit::{AuditEntry, record};
use db::testing::TestDb;
use db::tx::with_user;
use domain::capability::studio_offerable_caps;
use domain::principal::{ProjectScope, Side};
use serde_json::json;
use sqlx::PgPool;
use uuid::Uuid;

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn notifier_claims_committed_rows(pool: PgPool) {
    let db = TestDb::new(pool).await.unwrap();
    let s = db.studio("Xperienz").await.unwrap();
    let role = s
        .role(
            Side::Studio,
            "Lead",
            Some(ProjectScope::All),
            &studio_offerable_caps(),
        )
        .await
        .unwrap();
    let lead = s.staff("Lena", "lena@xperie.nz", role).await.unwrap();
    let at = Utc.with_ymd_and_hms(2026, 12, 1, 10, 0, 0).unwrap();
    with_user(&db.app, lead, async |c| {
        record(
            c,
            AuditEntry {
                actor: Some(lead),
                preview_of: None,
                action: "round.sent",
                target_type: "round",
                target_id: Some(Uuid::now_v7()),
                data: json!({"comment_count": 3}),
                at,
            },
        )
        .await
    })
    .await
    .unwrap();

    let notifier = db.notifier_pool().await.unwrap();
    let mut tx = notifier.begin().await.unwrap();
    let token = Uuid::now_v7();
    let claimed: Vec<Uuid> = sqlx::query_scalar(
        "update app.notify_outbox set status = 'leased', lease_token = $1, \
           lease_expires_at = $2 + interval '120 seconds', attempts = attempts + 1 \
         where id in (select id from app.notify_outbox where status = 'pending' \
                      order by created_at limit 50 for update skip locked) \
         returning id",
    )
    .bind(token)
    .bind(at)
    .fetch_all(&mut *tx)
    .await
    .unwrap();
    tx.commit().await.unwrap();
    assert_eq!(claimed.len(), 1);
    let done = sqlx::query(
        "update app.notify_outbox set status = 'done', lease_token = null, lease_expires_at = null, done_at = $2 \
         where id = $1 and lease_token = $3",
    )
    .bind(claimed[0])
    .bind(at)
    .bind(token)
    .execute(&notifier)
    .await
    .unwrap()
    .rows_affected();
    assert_eq!(done, 1);
    // A stale token writes nothing (fencing).
    let stale = sqlx::query(
        "update app.notify_outbox set last_error = 'x' where id = $1 and lease_token = $2",
    )
    .bind(claimed[0])
    .bind(Uuid::now_v7())
    .execute(&notifier)
    .await
    .unwrap()
    .rows_affected();
    assert_eq!(stale, 0);
}
