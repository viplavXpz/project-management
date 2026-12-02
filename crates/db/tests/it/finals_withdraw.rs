//! Withdrawing released finals (Plan 3B D11, Task 6): the client loses the version, the studio
//! keeps it frozen with the reason, the history and the audit trail say what happened, and the
//! renditions stay. Also D8: the gates that assumed a client login are information only.

use chrono::{DateTime, Duration, TimeZone, Utc};
use db::history::{self, HistoryKind};
use db::jobs;
use db::project_people::{self, PersonChange};
use db::testing::{MemberStatus, NewFile, NewUser, UserStatus};
use db::tx::with_user;
use db::users::{self, InviteeDeletion};
use db::versions::{self, FileRef, ItemInput, Outcome};
use db::worker_side::{self, CommitResult, NewRendition, ProbeRow};
use domain::capability::Cap;
use domain::ids::{FileId, RenditionId, SlotId, VersionId};
use domain::media::{JobKind, Rendition, VersionKind};
use domain::planning::today_ist;
use domain::principal::Side;
use serde_json::json;
use sqlx::PgPool;

use crate::versions::{World, audit_actions, new_version, now, ready_file, run, set_items, world};

const REASON: &str = "Wrong grade on the master; a corrected one follows.";

/// A final on P1's Delivery milestone holding one ready master; not released.
async fn ready_final(w: &World) -> (VersionId, FileId, SlotId) {
    // Plan 4 D23: releasable only after the final review's approval (and a confirmed plan).
    w.s.ready_to_release_at(w.p1, w.lead, now()).await.unwrap();
    let fin = new_version(w, w.m_delivery, VersionKind::Final).await;
    let slot = SlotId(w.s.slot(w.m_delivery, 0, "Master", w.lead).await.unwrap());
    let master = ready_file(w, w.p1, "final", "master_prores.mov").await;
    let items = [ItemInput {
        slot,
        file: FileRef::Uploaded(master),
    }];
    assert_eq!(set_items(w, fin, &items).await, Outcome::Done(()));
    (fin, master, slot)
}

/// When the tests withdraw (an hour after `now()`, when they release).
fn later() -> DateTime<Utc> {
    now() + Duration::hours(1)
}

/// When the tests release again.
fn again() -> DateTime<Utc> {
    now() + Duration::hours(2)
}

async fn release_at(w: &World, v: VersionId, at: DateTime<Utc>) -> Outcome<()> {
    let (p1, lead) = (w.p1, w.lead);
    run(w, lead, async |c| {
        versions::release(c, p1, v, lead, at).await
    })
    .await
}

async fn release(w: &World, v: VersionId) -> Outcome<()> {
    release_at(w, v, now()).await
}

async fn withdraw(w: &World, v: VersionId, reason: &str) -> Outcome<()> {
    let (p1, lead) = (w.p1, w.lead);
    run(w, lead, async |c| {
        versions::withdraw(c, p1, v, reason, lead, later()).await
    })
    .await
}

/// A released final with one master: (version, master file, slot).
async fn released_final(w: &World) -> (VersionId, FileId, SlotId) {
    let out = ready_final(w).await;
    assert_eq!(release(w, out.0).await, Outcome::Done(()));
    out
}

async fn history_kinds(w: &World) -> Vec<(HistoryKind, serde_json::Value)> {
    let (p1, lead) = (w.p1, w.lead);
    // Newest first from the list; oldest first here.
    let mut rows = run(w, lead, async |c| history::list(c, p1, 50).await).await;
    rows.reverse();
    // The fixture's confirmed plan (`ready_to_release` goes through `confirm_plan`) is not
    // what these tests are about.
    rows.into_iter()
        .filter(|r| r.kind != HistoryKind::PlanConfirmed)
        .map(|r| (r.kind, r.facts))
        .collect()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn withdraw_hides_and_keeps_history(pool: PgPool) {
    let w = world(pool).await;
    let (fin, master, _) = released_final(&w).await;
    let (p1, riya, lead) = (w.p1, w.riya, w.lead);
    assert_eq!(
        run(&w, riya, async |c| db::finals::list_client(c, p1).await)
            .await
            .len(),
        1
    );
    assert_eq!(
        withdraw(&w, fin, &format!("  {REASON} ")).await,
        Outcome::Done(())
    );

    // The client: no version, no master, no media.
    assert!(
        run(&w, riya, async |c| db::finals::list_client(c, p1).await)
            .await
            .is_empty()
    );
    assert!(
        run(&w, riya, async |c| versions::get_client(c, p1, fin).await)
            .await
            .is_none()
    );
    assert!(
        run(&w, riya, async |c| db::files::get_for_media(c, p1, master)
            .await)
        .await
        .is_none()
    );

    // The studio: still there, with the withdrawal and the trimmed reason.
    let studio = run(&w, lead, async |c| db::finals::list_studio(c, p1).await).await;
    assert_eq!(studio.len(), 1);
    let row = &studio[0];
    assert!(row.ever_released);
    assert_eq!(row.released_at, None);
    assert_eq!(row.withdrawn_at, Some(later()));
    assert_eq!(row.withdraw_reason.as_deref(), Some(REASON));
    assert_eq!(row.client_number, Some(1));

    // History: released, then withdrawn, client-safe facts only.
    let kinds = history_kinds(&w).await;
    assert_eq!(
        kinds,
        vec![
            (
                HistoryKind::FinalsReleased,
                json!({"client_number": 1, "label": null})
            ),
            (
                HistoryKind::FinalsWithdrawn,
                json!({"client_number": 1, "label": null, "reason": REASON})
            ),
        ]
    );
    let mut rows = run(&w, lead, async |c| history::list(c, p1, 50).await).await;
    rows.retain(|r| r.kind != HistoryKind::PlanConfirmed);
    assert_eq!(rows[0].at, later());
    for r in &rows {
        assert_eq!(r.actor_side, Side::Studio);
        assert_eq!(r.actor, Some(lead));
        assert_eq!(r.happened_on, today_ist(r.at));
        assert!(r.on_behalf.is_none());
    }

    // Audit: the withdrawal with before and after.
    let audit = audit_actions(&w, fin.as_uuid()).await;
    let (action, data) = audit.last().unwrap();
    assert_eq!(action, "version.withdrawn");
    assert_eq!(data["before"]["released_at"], json!(now()));
    assert_eq!(data["after"], json!({"withdrawn": true, "reason": REASON}));
    assert_eq!(data["project"], json!(p1));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn withdrawn_final_is_frozen_and_hidden(pool: PgPool) {
    let w = world(pool).await;
    let (fin, _, slot) = released_final(&w).await;
    assert_eq!(withdraw(&w, fin, REASON).await, Outcome::Done(()));
    let (p1, lead) = (w.p1, w.lead);
    let other = ready_file(&w, p1, "final", "master_v2.mov").await;
    let put = run(&w, lead, async |c| {
        versions::put_item(
            c,
            p1,
            fin,
            ItemInput {
                slot,
                file: FileRef::Uploaded(other),
            },
            lead,
            now(),
        )
        .await
    })
    .await;
    assert_eq!(put, Outcome::Refused("version_frozen"));
    let removed = run(&w, lead, async |c| {
        versions::remove_item(c, p1, fin, slot, lead, now()).await
    })
    .await;
    assert_eq!(removed, Outcome::Refused("version_frozen"));
    let deleted = run(&w, lead, async |c| {
        versions::delete(c, p1, fin, lead, now()).await
    })
    .await;
    assert_eq!(deleted, Outcome::Refused("version_shared"));
    // The rule facts read the real columns.
    let facts = run(&w, lead, async |c| versions::facts(c, fin).await)
        .await
        .unwrap();
    assert!(facts.ever_released && facts.withdrawn && !facts.released);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn withdraw_rules(pool: PgPool) {
    let w = world(pool).await;
    // Unreleased final.
    let (fin, _, _) = ready_final(&w).await;
    assert_eq!(
        withdraw(&w, fin, REASON).await,
        Outcome::Refused("not_released")
    );
    // A review version.
    let (rv, _) = crate::versions::ready_version(&w).await;
    assert_eq!(
        withdraw(&w, rv, REASON).await,
        Outcome::Refused("not_final")
    );
    // Reason rules (nothing written).
    assert_eq!(release(&w, fin).await, Outcome::Done(()));
    assert_eq!(
        withdraw(&w, fin, "   ").await,
        Outcome::Refused("withdraw_reason_required")
    );
    assert_eq!(
        withdraw(&w, fin, &"x".repeat(301)).await,
        Outcome::Refused("withdraw_reason_too_long")
    );
    // Allowed on an archived project.
    sqlx::query("update app.projects set archived_at = now() where id = $1")
        .bind(w.p1.as_uuid())
        .execute(&w.db.admin)
        .await
        .unwrap();
    assert_eq!(withdraw(&w, fin, &"x".repeat(300)).await, Outcome::Done(()));
    // Already withdrawn.
    assert_eq!(
        withdraw(&w, fin, REASON).await,
        Outcome::Refused("not_released")
    );
    // Someone who cannot see the project gets nothing.
    let (p1, omar) = (w.p1, w.omar);
    let out = run(&w, omar, async |c| {
        versions::withdraw(c, p1, fin, REASON, omar, now()).await
    })
    .await;
    assert_eq!(out, Outcome::NotFound);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn rerelease_keeps_client_number_and_clears_withdrawal(pool: PgPool) {
    let w = world(pool).await;
    let (fin, _, _) = released_final(&w).await;
    assert_eq!(withdraw(&w, fin, REASON).await, Outcome::Done(()));
    assert_eq!(release_at(&w, fin, again()).await, Outcome::Done(()));
    let (p1, lead, riya) = (w.p1, w.lead, w.riya);
    let studio = run(&w, lead, async |c| db::finals::list_studio(c, p1).await).await;
    let row = &studio[0];
    assert_eq!(row.client_number, Some(1));
    assert_eq!(row.released_at, Some(again()));
    assert_eq!(row.withdrawn_at, None);
    assert_eq!(row.withdraw_reason, None);
    assert!(row.ever_released);
    let client = run(&w, riya, async |c| db::finals::list_client(c, p1).await).await;
    assert_eq!(client.len(), 1);
    assert_eq!(client[0].client_number, 1);
    // The released-again version no longer shows as withdrawn to the client.
    assert!(
        run(&w, riya, async |c| db::finals::list_client_withdrawn(c, p1)
            .await)
        .await
        .is_empty()
    );
    let kinds: Vec<HistoryKind> = history_kinds(&w).await.into_iter().map(|k| k.0).collect();
    assert_eq!(
        kinds,
        vec![
            HistoryKind::FinalsReleased,
            HistoryKind::FinalsWithdrawn,
            HistoryKind::FinalsReleased
        ]
    );
    let audit = audit_actions(&w, fin.as_uuid()).await;
    let releases: Vec<&serde_json::Value> = audit
        .iter()
        .filter(|(a, _)| a == "version.released")
        .map(|(_, d)| d)
        .collect();
    assert_eq!(releases.len(), 2);
    assert_eq!(releases[0].get("rerelease"), None);
    assert_eq!(releases[1]["rerelease"], json!(true));
    assert_eq!(releases[1]["after"]["client_number"], json!(1));
}

fn probe() -> ProbeRow {
    ProbeRow {
        width: Some(1920),
        height: Some(1080),
        fps: Some((24, 1)),
        frame_count: Some(48),
        duration_ms: Some(2000),
        has_alpha: Some(false),
        flags: vec![],
        raw: json!({}),
    }
}

fn rendition(w: &World, file: FileId, name: &str) -> NewRendition {
    let id = RenditionId::new();
    NewRendition {
        id,
        kind: Rendition::Video1080,
        object_key: domain::media::object_key_rendition(w.s.id, w.p1, file, id, name),
        content_type: "video/mp4".into(),
        size_bytes: 100,
        width: Some(1920),
        height: Some(1080),
        meta: json!({}),
    }
}

async fn claimed(
    w: &World,
    worker: &PgPool,
    file: FileId,
    key: &str,
    at: chrono::DateTime<Utc>,
) -> jobs::Claimed {
    sqlx::query(
        "insert into app.jobs (studio_id, kind, payload, idempotency_key, run_after, max_attempts) \
         values ($1, $2, $3, $4, $5, 3)",
    )
    .bind(w.s.id.as_uuid())
    .bind(JobKind::ProcessVideo.key())
    .bind(json!({ "file_id": file.as_uuid() }))
    .bind(key)
    .bind(at)
    .execute(&w.db.admin)
    .await
    .unwrap();
    jobs::claim(
        worker,
        &[JobKind::ProcessVideo],
        "w1",
        std::time::Duration::from_secs(120),
        at,
    )
    .await
    .unwrap()
    .expect("a job to claim")
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn withdrawn_renditions_are_not_collected(pool: PgPool) {
    let w = world(pool).await;
    let worker = w.db.worker_pool().await.unwrap();
    let t0 = Utc.with_ymd_and_hms(2026, 12, 1, 9, 0, 0).unwrap();
    // A master processed once, put in a final, released and withdrawn.
    let master = FileId(
        w.s.file(NewFile {
            status: "uploaded",
            ..NewFile::ready(w.p1, "final", "master.mov", w.lead)
        })
        .await
        .unwrap(),
    );
    let first = claimed(&w, &worker, master, "process:m:1", t0).await;
    let old = [rendition(&w, master, "1080.mp4")];
    let got = worker_side::commit_success(&worker, &first, master, [1; 32], &probe(), &old, t0)
        .await
        .unwrap();
    assert_eq!(got, CommitResult::Committed);
    let fin = new_version(&w, w.m_delivery, VersionKind::Final).await;
    let slot = SlotId(w.s.slot(w.m_delivery, 0, "Master", w.lead).await.unwrap());
    let items = [ItemInput {
        slot,
        file: FileRef::Uploaded(master),
    }];
    assert_eq!(set_items(&w, fin, &items).await, Outcome::Done(()));
    w.s.ready_to_release_at(w.p1, w.lead, now()).await.unwrap();
    assert_eq!(release(&w, fin).await, Outcome::Done(()));
    assert_eq!(withdraw(&w, fin, REASON).await, Outcome::Done(()));

    // A re-process supersedes the rendition: the old object is kept, not queued for GC, and the
    // facts the client saw (size, frames) stay.
    let t1 = t0 + Duration::minutes(5);
    let second = claimed(&w, &worker, master, "process:m:2", t1).await;
    worker_side::mark_processing(&worker, master, t1)
        .await
        .unwrap();
    let changed = ProbeRow {
        width: Some(1280),
        ..probe()
    };
    let new = [rendition(&w, master, "1080b.mp4")];
    let got = worker_side::commit_success(&worker, &second, master, [1; 32], &changed, &new, t1)
        .await
        .unwrap();
    assert_eq!(got, CommitResult::Committed);
    let queued: i64 = sqlx::query_scalar("select count(*) from app.gc_queue")
        .fetch_one(&w.db.admin)
        .await
        .unwrap();
    assert_eq!(queued, 0, "a withdrawn final's rendition was queued for GC");
    let width: Option<i32> = sqlx::query_scalar("select width from app.files where id = $1")
        .bind(master.as_uuid())
        .fetch_one(&w.db.admin)
        .await
        .unwrap();
    assert_eq!(width, Some(1920), "a withdrawn final's facts changed");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn client_sees_withdrawn_lines_from_history(pool: PgPool) {
    let w = world(pool).await;
    let (fin, _, _) = released_final(&w).await;
    sqlx::query("update app.versions set label = 'Hero cut' where id = $1")
        .bind(fin.as_uuid())
        .execute(&w.db.admin)
        .await
        .unwrap();
    assert_eq!(withdraw(&w, fin, REASON).await, Outcome::Done(()));
    let (p1, p2, riya, omar) = (w.p1, w.p2, w.riya, w.omar);
    let lines = run(&w, riya, async |c| {
        db::finals::list_client_withdrawn(c, p1).await
    })
    .await;
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0].client_number, 1);
    assert_eq!(lines[0].label.as_deref(), Some("Hero cut"));
    assert_eq!(lines[0].reason, REASON);
    assert_eq!(lines[0].withdrawn_at, later());
    // Another project's client sees nothing of it.
    assert!(
        run(&w, omar, async |c| db::finals::list_client_withdrawn(c, p1)
            .await)
        .await
        .is_empty()
    );
    assert!(
        run(&w, omar, async |c| db::finals::list_client_withdrawn(c, p2)
            .await)
        .await
        .is_empty()
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn concurrent_withdraw_and_release_one_wins(pool: PgPool) {
    let w = world(pool).await;
    let (fin, _, _) = released_final(&w).await;
    let app = w.db.app_pool(4).await.unwrap();
    let (p1, lead) = (w.p1, w.lead);
    // Two withdrawals at once: one wins, the other finds it no longer released.
    let a = with_user(&app, lead, async |c| {
        versions::withdraw(c, p1, fin, "first", lead, later()).await
    });
    let b = with_user(&app, lead, async |c| {
        versions::withdraw(c, p1, fin, "second", lead, later()).await
    });
    let (a, b) = tokio::join!(a, b);
    let mut got = vec![a.unwrap(), b.unwrap()];
    got.sort_by_key(|o| format!("{o:?}"));
    assert_eq!(
        got,
        vec![Outcome::Done(()), Outcome::Refused("not_released")]
    );
    // Two re-releases at once: one wins, the other finds it released.
    let a = with_user(&app, lead, async |c| {
        versions::release(c, p1, fin, lead, again()).await
    });
    let b = with_user(&app, lead, async |c| {
        versions::release(c, p1, fin, lead, again()).await
    });
    let (a, b) = tokio::join!(a, b);
    let mut got = vec![a.unwrap(), b.unwrap()];
    got.sort_by_key(|o| format!("{o:?}"));
    assert_eq!(
        got,
        vec![Outcome::Done(()), Outcome::Refused("already_released")]
    );
    let kinds: Vec<HistoryKind> = history_kinds(&w).await.into_iter().map(|k| k.0).collect();
    assert_eq!(
        kinds,
        vec![
            HistoryKind::FinalsReleased,
            HistoryKind::FinalsWithdrawn,
            HistoryKind::FinalsReleased
        ]
    );
    let audit = audit_actions(&w, fin.as_uuid()).await;
    assert_eq!(
        audit
            .iter()
            .filter(|(a, _)| a == "version.withdrawn")
            .count(),
        1
    );
}

/// A client role that can confirm plans and decide date changes, and a sent plan on P1.
async fn plan_waits_for(w: &World) -> domain::ids::RoleId {
    let role =
        w.s.role(
            Side::Client,
            "Confirmer",
            None,
            &[Cap::ProjectView, Cap::PlanConfirm, Cap::DateChangeDecide],
        )
        .await
        .unwrap();
    sqlx::query(
        "insert into app.plan_snapshots (studio_id, project_id, version, status, content, sent_by, sent_at) \
         values ($1, $2, 1, 'sent', '[]', $3, now())",
    )
    .bind(w.s.id.as_uuid())
    .bind(w.p1.as_uuid())
    .bind(w.lead.as_uuid())
    .execute(&w.db.admin)
    .await
    .unwrap();
    role
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn last_client_person_can_go_while_a_plan_waits(pool: PgPool) {
    let w = world(pool).await;
    let role = plan_waits_for(&w).await;
    let (p1, lead, riya) = (w.p1, w.lead, w.riya);
    sqlx::query(
        "update app.project_members set role_id = $3 where project_id = $1 and user_id = $2",
    )
    .bind(p1.as_uuid())
    .bind(riya.as_uuid())
    .bind(role.as_uuid())
    .execute(&w.db.admin)
    .await
    .unwrap();
    // A role change that leaves nobody to confirm is applied.
    let viewer =
        w.s.role(Side::Client, "Viewer", None, &[Cap::ProjectView])
            .await
            .unwrap();
    let out = run(&w, lead, async |c| {
        project_people::set_role(c, p1, riya, viewer, lead, now()).await
    })
    .await;
    assert_eq!(out, PersonChange::Applied);
    let out = run(&w, lead, async |c| {
        project_people::set_role(c, p1, riya, role, lead, now()).await
    })
    .await;
    assert_eq!(out, PersonChange::Applied);
    // Removing the only confirmer while the plan waits is applied too.
    let out = run(&w, lead, async |c| {
        project_people::remove(c, p1, riya, lead, now()).await
    })
    .await;
    assert_eq!(out, PersonChange::Applied);
    let status: String = sqlx::query_scalar(
        "select status from app.project_members where project_id = $1 and user_id = $2",
    )
    .bind(p1.as_uuid())
    .bind(riya.as_uuid())
    .fetch_one(&w.db.admin)
    .await
    .unwrap();
    assert_eq!(status, "removed");
    // The information stays: nobody at the client can confirm now.
    let keeps = run(&w, lead, async |c| {
        project_people::waiting_work_keeps_a_decider(c, p1, now(), None).await
    })
    .await;
    assert!(!keeps);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn invitee_with_last_confirm_right_can_be_deleted(pool: PgPool) {
    let w = world(pool).await;
    let role = plan_waits_for(&w).await;
    let (p1, lead) = (w.p1, w.lead);
    let kestrel: uuid::Uuid =
        sqlx::query_scalar("select client_company_id from app.projects where id = $1")
            .bind(p1.as_uuid())
            .fetch_one(&w.db.admin)
            .await
            .unwrap();
    let nia =
        w.s.user(NewUser {
            side: Side::Client,
            display_name: "Nia",
            email: Some("nia@kestrel.com"),
            phone: None,
            google_sub: None,
            status: UserStatus::Invited,
        })
        .await
        .unwrap();
    w.s.link_client(nia, domain::ids::ClientCompanyId(kestrel))
        .await
        .unwrap();
    w.s.member(p1, nia, Some(role), MemberStatus::Invited)
        .await
        .unwrap();
    let left = run(&w, lead, async |c| {
        project_people::projects_left_without_decider(c, nia, now()).await
    })
    .await;
    assert_eq!(left, vec![p1], "Nia is the only one who could confirm");
    let out = run(&w, lead, async |c| {
        users::delete_invitee_checked(c, nia, now()).await
    })
    .await;
    assert_eq!(out, InviteeDeletion::Deleted);
    let users: i64 = sqlx::query_scalar("select count(*) from app.users where id = $1")
        .bind(nia.as_uuid())
        .fetch_one(&w.db.admin)
        .await
        .unwrap();
    assert_eq!(users, 0);
}

/// Wait until another connection of this test database waits on a lock.
async fn wait_for_lock_waiter(w: &World) {
    for _ in 0..500 {
        let waiting: i64 = sqlx::query_scalar(
            "select count(*) from pg_stat_activity \
             where datname = current_database() and wait_event_type = 'Lock'",
        )
        .fetch_one(&w.db.admin)
        .await
        .unwrap();
        if waiting > 0 {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("nobody waited on the lock");
}

/// Gate C-7: a withdrawal and a re-release of the same final really race. One holds the lock
/// in an open transaction while the other waits on it, and the waiter then acts on what the
/// first left: committed, or rolled back.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn withdraw_and_release_race_through_the_lock(pool: PgPool) {
    let w = world(pool).await;
    let (fin, _, _) = released_final(&w).await;
    let app = w.db.app_pool(4).await.unwrap();
    let (p1, lead) = (w.p1, w.lead);
    let spawn_release = |app: sqlx::PgPool| {
        tokio::spawn(async move {
            with_user(&app, lead, async |c| {
                versions::release(c, p1, fin, lead, again()).await
            })
            .await
            .unwrap()
        })
    };
    let spawn_withdraw = |app: sqlx::PgPool| {
        tokio::spawn(async move {
            with_user(&app, lead, async |c| {
                versions::withdraw(c, p1, fin, "second thoughts", lead, again()).await
            })
            .await
            .unwrap()
        })
    };

    // 1. A withdrawal holds the lock; the re-release waits, then releases the withdrawn final.
    let mut tx = app.begin().await.unwrap();
    db::tx::set_local_user(&mut tx, lead).await.unwrap();
    assert_eq!(
        versions::withdraw(&mut tx, p1, fin, REASON, lead, later())
            .await
            .unwrap(),
        Outcome::Done(())
    );
    let waiter = spawn_release(app.clone());
    wait_for_lock_waiter(&w).await;
    assert!(!waiter.is_finished());
    tx.commit().await.unwrap();
    assert_eq!(waiter.await.unwrap(), Outcome::Done(()));

    // 2. A withdrawal holds the lock and is rolled back: the waiting release finds the final
    //    still released.
    let mut tx = app.begin().await.unwrap();
    db::tx::set_local_user(&mut tx, lead).await.unwrap();
    assert_eq!(
        versions::withdraw(&mut tx, p1, fin, REASON, lead, later())
            .await
            .unwrap(),
        Outcome::Done(())
    );
    let waiter = spawn_release(app.clone());
    wait_for_lock_waiter(&w).await;
    tx.rollback().await.unwrap();
    assert_eq!(waiter.await.unwrap(), Outcome::Refused("already_released"));

    // 3. After a committed withdrawal, a re-release holds the lock; the waiting withdrawal
    //    then withdraws the final it released.
    assert_eq!(withdraw(&w, fin, REASON).await, Outcome::Done(()));
    let mut tx = app.begin().await.unwrap();
    db::tx::set_local_user(&mut tx, lead).await.unwrap();
    assert_eq!(
        versions::release(&mut tx, p1, fin, lead, again())
            .await
            .unwrap(),
        Outcome::Done(())
    );
    let waiter = spawn_withdraw(app.clone());
    wait_for_lock_waiter(&w).await;
    tx.commit().await.unwrap();
    assert_eq!(waiter.await.unwrap(), Outcome::Done(()));

    // The history and the audit tell exactly the committed moves (the test's clock values are
    // not in order, so count them): the first release, then three withdrawals and two
    // re-releases; the rolled-back withdrawal left nothing.
    let kinds: Vec<HistoryKind> = history_kinds(&w).await.into_iter().map(|k| k.0).collect();
    let count = |k: HistoryKind| kinds.iter().filter(|x| **x == k).count();
    assert_eq!(
        (
            count(HistoryKind::FinalsReleased),
            count(HistoryKind::FinalsWithdrawn)
        ),
        (3, 3),
        "{kinds:?}"
    );
    let row: (Option<DateTime<Utc>>, Option<String>) =
        sqlx::query_as("select released_at, withdraw_reason from app.versions where id = $1")
            .bind(fin.as_uuid())
            .fetch_one(&w.db.admin)
            .await
            .unwrap();
    assert_eq!(row, (None, Some("second thoughts".to_string())));
    let audit = audit_actions(&w, fin.as_uuid()).await;
    assert_eq!(
        audit
            .iter()
            .filter(|(a, _)| a == "version.withdrawn")
            .count(),
        3
    );
}
