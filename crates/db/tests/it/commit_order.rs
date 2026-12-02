//! RACE-1: what several people did to one project at once reads in the order it was committed,
//! with real clocks and real lock waits (no fixed clock): a request that read its clock first
//! but waited for the project lock does not slip in front of the one it waited for.

use std::time::Duration;

use chrono::{DateTime, Utc};
use db::history;
use db::tx::with_user;
use db::versions::{self, FileRef, ItemInput, Outcome};
use domain::ids::{SlotId, VersionId};
use domain::media::VersionKind;
use domain::planning::today_ist;
use sqlx::PgPool;
use uuid::Uuid;

use crate::versions::{World, ready_file, run, world};

async fn final_version(w: &World, n: i32) -> VersionId {
    let (p1, lead, md) = (w.p1, w.lead, w.m_delivery);
    let Outcome::Done(v) = run(w, lead, async |c| {
        versions::create(c, p1, md, VersionKind::Final, None, lead, Utc::now()).await
    })
    .await
    else {
        panic!("create");
    };
    let slot = SlotId(w.s.slot(md, n, &format!("Master {n}"), lead).await.unwrap());
    let file = ready_file(w, p1, "final", "master.mov").await;
    let items = [ItemInput {
        slot,
        file: FileRef::Uploaded(file),
    }];
    let o = run(w, lead, async |c| {
        versions::set_items(c, p1, v, &items, lead, Utc::now()).await
    })
    .await;
    assert_eq!(o, Outcome::Done(()));
    v
}

/// Wait until `n` connections of this database wait for a lock.
async fn blocked(w: &World, n: i64) {
    for _ in 0..500 {
        let waiting: i64 = sqlx::query_scalar(
            "select count(*) from pg_stat_activity \
             where datname = current_database() and wait_event_type = 'Lock'",
        )
        .fetch_one(&w.db.admin)
        .await
        .unwrap();
        if waiting >= n {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("the writes never queued");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn queued_writes_read_in_commit_order(pool: PgPool) {
    let w = world(pool).await;
    w.s.ready_to_release(w.p1, w.lead).await.unwrap();
    let (p1, lead, m) = (w.p1, w.lead, w.m_review);
    let early = final_version(&w, 1).await;
    let late = final_version(&w, 2).await;
    let o = run(&w, lead, async |c| {
        versions::release(c, p1, early, lead, Utc::now()).await
    })
    .await;
    assert_eq!(o, Outcome::Done(()));

    // One request holds the project while four others, whose clocks were read before, queue.
    let app = w.db.app_pool(8).await.unwrap();
    let mut holder = w.db.admin.begin().await.unwrap();
    sqlx::query("select 1 from app.projects where id = $1 for update")
        .bind(p1.as_uuid())
        .execute(&mut *holder)
        .await
        .unwrap();
    let mut queued = Vec::new();
    for n in 0..3 {
        let app = app.clone();
        queued.push(tokio::spawn(async move {
            let now = Utc::now();
            with_user(&app, lead, async |c| {
                db::slots::create(c, p1, m, &format!("Queued {n}"), lead, now).await
            })
            .await
            .map(|o| assert!(matches!(o, Outcome::Done(_)), "{o:?}"))
            .unwrap();
        }));
    }
    {
        let app = app.clone();
        queued.push(tokio::spawn(async move {
            let now = Utc::now();
            let o = with_user(&app, lead, async |c| {
                versions::withdraw(c, p1, early, "Wrong grade", lead, now).await
            })
            .await
            .unwrap();
            assert_eq!(o, Outcome::Done(()));
        }));
    }
    blocked(&w, 4).await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    // The holder's own request, on the same connection: its clock is read last and it commits
    // first.
    sqlx::query("select set_config('role', 'xp_app', true), set_config('app.user_id', $1, true)")
        .bind(lead.to_string())
        .execute(&mut *holder)
        .await
        .unwrap();
    let first = Utc::now();
    let o = versions::release(&mut holder, p1, late, lead, first)
        .await
        .unwrap();
    assert_eq!(o, Outcome::Done(()));
    holder.commit().await.unwrap();
    for q in queued {
        q.await.unwrap();
    }

    // The columns written after the wait are not earlier than what they waited for.
    let created: Vec<DateTime<Utc>> =
        sqlx::query_scalar("select created_at from app.slots where name like 'Queued %'")
            .fetch_all(&w.db.admin)
            .await
            .unwrap();
    assert_eq!(created.len(), 3);
    assert!(
        created
            .iter()
            .all(|at| *at >= first - chrono::Duration::microseconds(1)),
        "{created:?} before {first}"
    );

    // The audit viewer: newest first is last committed first (ids are given out under the lock).
    let day = today_ist(Utc::now());
    let page = run(&w, lead, async |c| {
        db::audit_read::page(
            c,
            &db::audit_read::AuditFilter {
                from: day - chrono::Duration::days(1),
                to: day + chrono::Duration::days(1),
                actor: None,
                project: Some(p1),
                groups: vec![],
                recorded_only: false,
                source: None,
                before: None,
            },
            100,
        )
        .await
    })
    .await;
    let ids: Vec<i64> = page.iter().map(|r| r.id).collect();
    let mut commit = ids.clone();
    commit.sort_unstable_by(|a, b| b.cmp(a));
    assert_eq!(
        ids,
        commit,
        "{:?}",
        page.iter().map(|r| (&r.action, r.at)).collect::<Vec<_>>()
    );
    let pos = |action: &str, target: Uuid| {
        page.iter()
            .position(|r| r.action == action && r.target_id == Some(target))
            .unwrap()
    };
    assert!(
        pos("version.withdrawn", early.as_uuid()) < pos("version.released", late.as_uuid()),
        "the withdrawal was committed after the release"
    );

    // The project history: the same order, and every page of it.
    let entries: Vec<Uuid> = sqlx::query_scalar(
        "select id from app.project_history where project_id = $1 order by seq desc",
    )
    .bind(p1.as_uuid())
    .fetch_all(&w.db.admin)
    .await
    .unwrap();
    let listed = run(&w, lead, async |c| history::list(c, p1, 50).await).await;
    let listed: Vec<Uuid> = listed.iter().map(|h| h.id.as_uuid()).collect();
    assert_eq!(listed, entries);
}

/// History rows of one instant (a queued write takes the time of the one it waited for) read by
/// commit order, in the list, page by page, and in the client home's recent entries.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn history_of_one_instant_reads_in_commit_order(pool: PgPool) {
    let w = world(pool).await;
    let (p1, lead) = (w.p1, w.lead);
    let day = today_ist(Utc::now());
    for n in 0..8 {
        w.s.history_row(
            p1,
            "finals_released",
            "studio",
            Some(lead),
            None,
            Uuid::now_v7(),
            day,
            serde_json::json!({ "n": n }),
        )
        .await
        .unwrap();
    }
    // The same instant for all, and ids that say nothing about the order.
    sqlx::raw_sql(
        "alter table app.project_history disable trigger user; \
         update app.project_history set at = '2026-12-01T10:00:00Z', id = gen_random_uuid(); \
         alter table app.project_history enable trigger user;",
    )
    .execute(&w.db.admin)
    .await
    .unwrap();
    let want: Vec<Uuid> =
        sqlx::query_scalar("select id from app.project_history order by seq desc")
            .fetch_all(&w.db.admin)
            .await
            .unwrap();
    let mut paged = Vec::new();
    let mut before = None;
    loop {
        let page = run(&w, lead, async |c| history::page(c, p1, 3, before).await)
            .await
            .unwrap();
        let Some(last) = page.last() else { break };
        before = Some(last.id);
        paged.extend(page.iter().map(|h| h.id.as_uuid()));
    }
    assert_eq!(paged, want);
    let recent = run(&w, lead, async |c| history::recent_many(c, &[p1], 5).await).await;
    let recent: Vec<Uuid> = recent[&p1.as_uuid()]
        .iter()
        .map(|h| h.id.as_uuid())
        .collect();
    assert_eq!(recent, want[..5]);
}
