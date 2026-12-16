//! Request-side media data (Plan 3 Task 5): versions, slots, items, sharing, release, deletes
//! that keep history, and the milestone restrictions. Everything runs through `with_user` as
//! `xp_app`, under forced row-level security, the way the API calls it.

use chrono::{DateTime, NaiveDate, TimeZone, Utc};
use db::date_changes::{self, Asked, DecideOutcome, RequestInput, RequestOutcome};
use db::milestones::{self, EditOutcome};
use db::testing::{MemberStatus, NewFile, StudioFixture, TestDb};
use db::tx::with_user;
use db::versions::{self, FileRef, ItemInput, Outcome};
use db::{files, slots};
use domain::capability::{Cap, studio_offerable_caps};
use domain::ids::{FileId, MilestoneId, ProjectId, SlotId, UserId, VersionId};
use domain::media::{VersionKind, WatermarkMode};
use domain::planning::MilestoneKind;
use domain::principal::{ProjectScope, Side};
use sqlx::{PgConnection, PgPool};
use uuid::Uuid;

pub fn d(month: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, month, day).unwrap()
}

pub fn now() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 1, 10, 0, 0).unwrap()
}

pub struct World {
    pub db: TestDb,
    pub s: StudioFixture,
    pub lead: UserId,
    pub artist: UserId,
    pub riya: UserId,
    pub omar: UserId,
    pub p1: ProjectId,
    pub p2: ProjectId,
    /// Client-facing review milestone of P1.
    pub m_review: MilestoneId,
    /// Internal milestone of P1.
    pub m_internal: MilestoneId,
    /// P1's Delivery milestone.
    pub m_delivery: MilestoneId,
    pub slot_hero: SlotId,
    pub slot_still: SlotId,
}

pub async fn world(pool: PgPool) -> World {
    let db = TestDb::new(pool).await.unwrap();
    let s = db.studio("Xperienz").await.unwrap();
    let lead_role = s
        .role(
            Side::Studio,
            "Lead",
            Some(ProjectScope::All),
            &studio_offerable_caps(),
        )
        .await
        .unwrap();
    let artist_role = s
        .role(
            Side::Studio,
            "Artist",
            Some(ProjectScope::Assigned),
            &[Cap::ProjectView],
        )
        .await
        .unwrap();
    let client_role = s
        .role(
            Side::Client,
            "Client lead",
            None,
            &[Cap::ProjectView, Cap::BriefUpload],
        )
        .await
        .unwrap();
    let lead = s
        .staff("Lena Lead", "lena@xperie.nz", lead_role)
        .await
        .unwrap();
    let artist = s
        .staff("Arjun Artist", "arjun@xperie.nz", artist_role)
        .await
        .unwrap();
    let kestrel = s.client_company("Kestrel").await.unwrap();
    let falcon = s.client_company("Falcon").await.unwrap();
    let riya = s.client(kestrel, "Riya", "riya@kestrel.com").await.unwrap();
    let omar = s.client(falcon, "Omar", "omar@falcon.com").await.unwrap();
    let p1 = s.project(kestrel, "KES-1", "Alpha").await.unwrap();
    let p2 = s.project(falcon, "FAL-1", "Beta").await.unwrap();
    s.assign(p1, artist).await.unwrap();
    s.member(p1, riya, Some(client_role), MemberStatus::Active)
        .await
        .unwrap();
    s.member(p2, omar, Some(client_role), MemberStatus::Active)
        .await
        .unwrap();
    let m_review = s
        .milestone(
            p1,
            1,
            "Layout review",
            MilestoneKind::Review,
            d(12, 1),
            d(12, 5),
        )
        .await
        .unwrap();
    let m_internal = s
        .milestone(
            p1,
            2,
            "Lookdev",
            MilestoneKind::Internal,
            d(12, 6),
            d(12, 8),
        )
        .await
        .unwrap();
    let m_delivery = s
        .milestone(
            p1,
            3,
            "Delivery",
            MilestoneKind::Delivery,
            d(12, 9),
            d(12, 12),
        )
        .await
        .unwrap();
    let slot_hero = SlotId(s.slot(m_review, 0, "Hero 16:9", lead).await.unwrap());
    let slot_still = SlotId(s.slot(m_review, 1, "Still 07", lead).await.unwrap());
    World {
        db,
        s,
        lead,
        artist,
        riya,
        omar,
        p1,
        p2,
        m_review,
        m_internal,
        m_delivery,
        slot_hero,
        slot_still,
    }
}

/// Run `f` as `user` in one transaction; panics on a database error.
pub async fn run<T>(
    w: &World,
    user: UserId,
    f: impl AsyncFnOnce(&mut PgConnection) -> Result<T, sqlx::Error>,
) -> T {
    with_user(&w.db.app, user, f).await.unwrap()
}

/// A ready file of `purpose` on `project`.
pub async fn ready_file(w: &World, project: ProjectId, purpose: &str, name: &str) -> FileId {
    FileId(
        w.s.file(NewFile::ready(project, purpose, name, w.lead))
            .await
            .unwrap(),
    )
}

pub async fn file_with_status(w: &World, purpose: &str, name: &str, status: &str) -> FileId {
    let mut f = NewFile::ready(w.p1, purpose, name, w.lead);
    f.status = status;
    FileId(w.s.file(f).await.unwrap())
}

pub async fn new_version(w: &World, milestone: MilestoneId, kind: VersionKind) -> VersionId {
    let (p1, lead) = (w.p1, w.lead);
    match run(w, lead, async |c| {
        versions::create(c, p1, milestone, kind, None, lead, now()).await
    })
    .await
    {
        Outcome::Done(id) => id,
        other => panic!("create: {other:?}"),
    }
}

pub async fn set_items(w: &World, v: VersionId, items: &[ItemInput]) -> Outcome<()> {
    let (p1, lead) = (w.p1, w.lead);
    run(w, lead, async |c| {
        versions::set_items(c, p1, v, items, lead, now()).await
    })
    .await
}

/// A review version on the review milestone holding one ready file in the hero slot.
pub async fn ready_version(w: &World) -> (VersionId, FileId) {
    let v = new_version(w, w.m_review, VersionKind::Review).await;
    let f = ready_file(w, w.p1, "review", "arjun_hero.mov").await;
    let items = [ItemInput {
        slot: w.slot_hero,
        file: FileRef::Uploaded(f),
    }];
    assert_eq!(set_items(w, v, &items).await, Outcome::Done(()));
    (v, f)
}

pub async fn share(w: &World, v: VersionId) -> Outcome<i32> {
    let (p1, lead) = (w.p1, w.lead);
    run(w, lead, async |c| {
        versions::share(c, p1, v, lead, now()).await
    })
    .await
}

pub async fn unshare(w: &World, v: VersionId) -> Outcome<()> {
    let (p1, lead) = (w.p1, w.lead);
    run(w, lead, async |c| {
        versions::unshare(c, p1, v, lead, now()).await
    })
    .await
}

pub async fn audit_actions(w: &World, target: Uuid) -> Vec<(String, serde_json::Value)> {
    sqlx::query_as("select action, data from app.audit_events where target_id = $1 order by id")
        .bind(target)
        .fetch_all(&w.db.admin)
        .await
        .unwrap()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn numbers_are_sequential_per_milestone_and_client_numbers_only_on_share(pool: PgPool) {
    let w = world(pool).await;
    let mut ids = Vec::new();
    for _ in 0..4 {
        let (v, _) = ready_version(&w).await;
        ids.push(v);
    }
    let (p1, lead, riya) = (w.p1, w.lead, w.riya);
    let studio = run(&w, lead, async |c| {
        versions::list_studio(c, p1, None, true).await
    })
    .await;
    let numbers: Vec<i32> = studio.iter().map(|v| v.number).collect();
    assert_eq!(numbers, vec![1, 2, 3, 4]);
    assert!(studio.iter().all(|v| v.client_number.is_none()));

    assert_eq!(share(&w, ids[2]).await, Outcome::Done(1));
    let client = run(&w, riya, async |c| versions::list_client(c, p1).await).await;
    assert_eq!(client.len(), 1);
    assert_eq!(client[0].id, ids[2]);
    assert_eq!(client[0].client_number, 1);

    assert_eq!(share(&w, ids[3]).await, Outcome::Done(2));
    assert_eq!(unshare(&w, ids[2]).await, Outcome::Done(()));
    let client = run(&w, riya, async |c| versions::list_client(c, p1).await).await;
    assert_eq!(
        client.iter().map(|v| v.client_number).collect::<Vec<_>>(),
        vec![2]
    );
    // The unshared version keeps its client number, and gets it back when shared again.
    let v3 = run(&w, lead, async |c| {
        versions::get_studio(c, p1, ids[2]).await
    })
    .await
    .unwrap();
    assert_eq!(v3.client_number, Some(1));
    assert_eq!(share(&w, ids[2]).await, Outcome::Done(1));
    // A new milestone starts again at 1.
    let other = new_version(&w, w.m_internal, VersionKind::Review).await;
    let row = run(&w, lead, async |c| versions::get_studio(c, p1, other).await)
        .await
        .unwrap();
    assert_eq!(row.number, 1);
    // A soft-deleted version's number is never reused.
    let doomed = new_version(&w, w.m_review, VersionKind::Review).await;
    let gone = run(&w, lead, async |c| {
        versions::delete(c, p1, doomed, lead, now()).await
    })
    .await;
    assert_eq!(gone, Outcome::Done(()));
    let next = new_version(&w, w.m_review, VersionKind::Review).await;
    let row = run(&w, lead, async |c| versions::get_studio(c, p1, next).await)
        .await
        .unwrap();
    assert_eq!(row.number, 6);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn concurrent_version_creates_number_uniquely(pool: PgPool) {
    let w = world(pool).await;
    let app = w.db.app_pool(10).await.unwrap();
    let (p1, lead, m) = (w.p1, w.lead, w.m_review);
    let mut handles = Vec::new();
    for _ in 0..10 {
        let app = app.clone();
        handles.push(tokio::spawn(async move {
            with_user(&app, lead, async |c| {
                versions::create(c, p1, m, VersionKind::Review, None, lead, now()).await
            })
            .await
        }));
    }
    for h in handles {
        assert!(matches!(h.await.unwrap(), Ok(Outcome::Done(_))));
    }
    let rows = run(&w, lead, async |c| {
        versions::list_studio(c, p1, Some(m), true).await
    })
    .await;
    let mut numbers: Vec<i32> = rows.iter().map(|v| v.number).collect();
    numbers.sort_unstable();
    assert_eq!(numbers, (1..=10).collect::<Vec<_>>());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn concurrent_shares_assign_one_client_number(pool: PgPool) {
    let w = world(pool).await;
    let (v, _) = ready_version(&w).await;
    let app = w.db.app_pool(4).await.unwrap();
    let (p1, lead) = (w.p1, w.lead);
    let mut handles = Vec::new();
    for _ in 0..2 {
        let app = app.clone();
        handles.push(tokio::spawn(async move {
            with_user(&app, lead, async |c| {
                versions::share(c, p1, v, lead, now()).await
            })
            .await
        }));
    }
    let mut results = Vec::new();
    for h in handles {
        results.push(h.await.unwrap().unwrap());
    }
    results.sort_by_key(|r| format!("{r:?}"));
    assert_eq!(
        results,
        vec![Outcome::Done(1), Outcome::Refused("already_shared")]
    );
    assert_eq!(
        audit_actions(&w, v.as_uuid())
            .await
            .iter()
            .filter(|a| a.0 == "version.shared")
            .count(),
        1
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn share_requires_ready_files_and_review_milestone(pool: PgPool) {
    let w = world(pool).await;
    // Empty.
    let empty = new_version(&w, w.m_review, VersionKind::Review).await;
    assert_eq!(share(&w, empty).await, Outcome::Refused("empty_version"));
    // A file still processing.
    let v = new_version(&w, w.m_review, VersionKind::Review).await;
    let busy = file_with_status(&w, "review", "busy.mov", "processing").await;
    let items = [ItemInput {
        slot: w.slot_hero,
        file: FileRef::Uploaded(busy),
    }];
    assert_eq!(set_items(&w, v, &items).await, Outcome::Done(()));
    assert_eq!(share(&w, v).await, Outcome::Refused("files_not_ready"));
    // An internal milestone's version is never shared.
    let lookdev_slot = SlotId(w.s.slot(w.m_internal, 0, "Look", w.lead).await.unwrap());
    let internal = new_version(&w, w.m_internal, VersionKind::Review).await;
    let f = ready_file(&w, w.p1, "review", "look.png").await;
    let items = [ItemInput {
        slot: lookdev_slot,
        file: FileRef::Uploaded(f),
    }];
    assert_eq!(set_items(&w, internal, &items).await, Outcome::Done(()));
    assert_eq!(
        share(&w, internal).await,
        Outcome::Refused("internal_milestone")
    );
    // Archived projects share nothing.
    let (ok, _) = ready_version(&w).await;
    sqlx::query("update app.projects set archived_at = now() where id = $1")
        .bind(w.p1.as_uuid())
        .execute(&w.db.admin)
        .await
        .unwrap();
    assert_eq!(share(&w, ok).await, Outcome::Refused("project_archived"));
    // Another project's version is a 404, not a refusal.
    let (p2, lead) = (w.p2, w.lead);
    let out = run(&w, lead, async |c| {
        versions::share(c, p2, ok, lead, now()).await
    })
    .await;
    assert_eq!(out, Outcome::NotFound);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn final_version_only_on_delivery_milestone_and_released_not_shared(pool: PgPool) {
    let w = world(pool).await;
    let (p1, lead, riya) = (w.p1, w.lead, w.riya);
    let on_review = run(&w, lead, async |c| {
        versions::create(c, p1, w.m_review, VersionKind::Final, None, lead, now()).await
    })
    .await;
    assert_eq!(on_review, Outcome::Refused("not_delivery_milestone"));

    let fin = new_version(&w, w.m_delivery, VersionKind::Final).await;
    let master_slot = SlotId(w.s.slot(w.m_delivery, 0, "Master", lead).await.unwrap());
    // A review file does not go into a final version.
    let review_file = ready_file(&w, p1, "review", "proxy.mov").await;
    let items = [ItemInput {
        slot: master_slot,
        file: FileRef::Uploaded(review_file),
    }];
    assert_eq!(
        set_items(&w, fin, &items).await,
        Outcome::Refused("file_purpose_mismatch")
    );
    let master = ready_file(&w, p1, "final", "master_prores.mov").await;
    let items = [ItemInput {
        slot: master_slot,
        file: FileRef::Uploaded(master),
    }];
    assert_eq!(set_items(&w, fin, &items).await, Outcome::Done(()));

    assert_eq!(
        share(&w, fin).await,
        Outcome::Refused("final_not_shareable")
    );
    // Before release the client sees nothing.
    let none = run(&w, riya, async |c| db::finals::list_client(c, p1).await).await;
    assert!(none.is_empty());
    // Plan 4 D23: the final review is approved and the plan confirmed.
    w.s.ready_to_release(p1, lead).await.unwrap();
    let out = run(&w, lead, async |c| {
        versions::release(c, p1, fin, lead, now()).await
    })
    .await;
    assert_eq!(out, Outcome::Done(()));
    let again = run(&w, lead, async |c| {
        versions::release(c, p1, fin, lead, now()).await
    })
    .await;
    assert_eq!(again, Outcome::Refused("already_released"));
    let released = run(&w, riya, async |c| db::finals::list_client(c, p1).await).await;
    assert_eq!(released.len(), 1);
    assert_eq!(released[0].items.len(), 1);
    assert_eq!(released[0].items[0].slot_name, "Master");
    let studio = run(&w, lead, async |c| db::finals::list_studio(c, p1).await).await;
    assert_eq!(studio[0].items[0].file.original_name, "master_prores.mov");
    // A review version is not released.
    let (rv, _) = ready_version(&w).await;
    let out = run(&w, lead, async |c| {
        versions::release(c, p1, rv, lead, now()).await
    })
    .await;
    assert_eq!(out, Outcome::Refused("not_final"));
    // Items of a released final are frozen.
    assert_eq!(
        set_items(&w, fin, &[]).await,
        Outcome::Refused("version_frozen")
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn items_frozen_after_first_share_even_when_unshared(pool: PgPool) {
    let w = world(pool).await;
    let (v, _) = ready_version(&w).await;
    assert_eq!(share(&w, v).await, Outcome::Done(1));
    let other = ready_file(&w, w.p1, "review", "other.mov").await;
    let items = [ItemInput {
        slot: w.slot_hero,
        file: FileRef::Uploaded(other),
    }];
    assert_eq!(
        set_items(&w, v, &items).await,
        Outcome::Refused("version_frozen")
    );
    assert_eq!(unshare(&w, v).await, Outcome::Done(()));
    assert_eq!(
        set_items(&w, v, &items).await,
        Outcome::Refused("version_frozen")
    );
    assert_eq!(unshare(&w, v).await, Outcome::Refused("not_shared"));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn carry_over_reuses_file_without_upload(pool: PgPool) {
    let w = world(pool).await;
    let (v1, hero) = ready_version(&w).await;
    let v2 = new_version(&w, w.m_review, VersionKind::Review).await;
    let still = ready_file(&w, w.p1, "review", "still07.exr").await;
    let items = [
        ItemInput {
            slot: w.slot_hero,
            file: FileRef::CarryFrom(v1),
        },
        ItemInput {
            slot: w.slot_still,
            file: FileRef::Uploaded(still),
        },
    ];
    assert_eq!(set_items(&w, v2, &items).await, Outcome::Done(()));
    let (p1, lead) = (w.p1, w.lead);
    let row = run(&w, lead, async |c| versions::get_studio(c, p1, v2).await)
        .await
        .unwrap();
    assert_eq!(row.items.len(), 2);
    assert_eq!(row.items[0].slot_name, "Hero 16:9");
    assert_eq!(row.items[0].file.id, hero);
    assert_eq!(row.items[0].carried_from, Some(v1));
    assert_eq!(row.items[1].file.id, still);
    assert_eq!(row.items[1].carried_from, None);
    let files: i64 = sqlx::query_scalar("select count(*) from app.files where project_id = $1")
        .bind(p1.as_uuid())
        .fetch_one(&w.db.admin)
        .await
        .unwrap();
    assert_eq!(files, 2, "the carried item reuses the file");
    // Carrying a slot the source version does not hold is refused.
    let v3 = new_version(&w, w.m_review, VersionKind::Review).await;
    let items = [ItemInput {
        slot: w.slot_still,
        file: FileRef::CarryFrom(v1),
    }];
    assert_eq!(
        set_items(&w, v3, &items).await,
        Outcome::Refused("carry_source_missing")
    );
    // Two items for one slot are refused.
    let items = [
        ItemInput {
            slot: w.slot_hero,
            file: FileRef::Uploaded(hero),
        },
        ItemInput {
            slot: w.slot_hero,
            file: FileRef::Uploaded(still),
        },
    ];
    assert_eq!(
        set_items(&w, v3, &items).await,
        Outcome::Refused("duplicate_slot")
    );
    // Another project's file is refused as if it did not exist.
    let foreign = ready_file(&w, w.p2, "review", "theirs.mov").await;
    let items = [ItemInput {
        slot: w.slot_hero,
        file: FileRef::Uploaded(foreign),
    }];
    assert_eq!(
        set_items(&w, v3, &items).await,
        Outcome::Refused("file_not_found")
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn ever_shared_version_cannot_be_deleted(pool: PgPool) {
    let w = world(pool).await;
    let (v, _) = ready_version(&w).await;
    assert_eq!(share(&w, v).await, Outcome::Done(1));
    assert_eq!(unshare(&w, v).await, Outcome::Done(()));
    let (p1, lead) = (w.p1, w.lead);
    let out = run(&w, lead, async |c| {
        versions::delete(c, p1, v, lead, now()).await
    })
    .await;
    assert_eq!(out, Outcome::Refused("version_shared"));
    let deleted: Option<DateTime<Utc>> =
        sqlx::query_scalar("select deleted_at from app.versions where id = $1")
            .bind(v.as_uuid())
            .fetch_one(&w.db.admin)
            .await
            .unwrap();
    assert!(deleted.is_none());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn deleted_version_invisible_to_client_and_listed_for_studio_history(pool: PgPool) {
    let w = world(pool).await;
    let (v, f) = ready_version(&w).await;
    let (p1, lead, riya) = (w.p1, w.lead, w.riya);
    let out = run(&w, lead, async |c| {
        versions::delete(c, p1, v, lead, now()).await
    })
    .await;
    assert_eq!(out, Outcome::Done(()));
    assert!(
        run(&w, lead, async |c| versions::get_studio(c, p1, v).await)
            .await
            .is_none()
    );
    assert!(
        run(&w, riya, async |c| versions::get_client(c, p1, v).await)
            .await
            .is_none()
    );
    let history = run(&w, lead, async |c| {
        versions::list_deleted_studio(c, p1).await
    })
    .await;
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].id, v);
    assert_eq!(history[0].number, 1);
    assert_eq!(history[0].deleted_by, lead);
    // The row itself survives, soft-deleted, with its items and file.
    let (deleted_by, items): (Option<Uuid>, i64) = sqlx::query_as(
        "select v.deleted_by, (select count(*) from app.version_items where version_id = v.id) \
         from app.versions v where v.id = $1",
    )
    .bind(v.as_uuid())
    .fetch_one(&w.db.admin)
    .await
    .unwrap();
    assert_eq!(deleted_by, Some(lead.as_uuid()));
    assert_eq!(items, 1);
    // The file is free to delete now that no live version holds it.
    let out = run(&w, lead, async |c| {
        files::soft_delete(c, p1, f, lead, now()).await
    })
    .await;
    assert_eq!(out, Outcome::Done(()));
    // A client never deletes or sees a deleted version.
    let out = run(&w, riya, async |c| {
        versions::delete(c, p1, v, riya, now()).await
    })
    .await;
    assert_eq!(out, Outcome::NotFound);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn milestone_with_versions_is_restricted(pool: PgPool) {
    let w = world(pool).await;
    let (p1, lead) = (w.p1, w.lead);
    let m =
        w.s.milestone(
            p1,
            4,
            "Extra review",
            MilestoneKind::Review,
            d(12, 13),
            d(12, 14),
        )
        .await
        .unwrap();
    let v = new_version(&w, m, VersionKind::Review).await;
    let out = run(&w, lead, async |c| milestones::delete(c, m, now()).await).await;
    assert_eq!(out, EditOutcome::Refused("has_versions"));
    // Still refused once the only version is soft-deleted: history keeps the milestone.
    let gone = run(&w, lead, async |c| {
        versions::delete(c, p1, v, lead, now()).await
    })
    .await;
    assert_eq!(gone, Outcome::Done(()));
    let out = run(&w, lead, async |c| milestones::delete(c, m, now()).await).await;
    assert_eq!(out, EditOutcome::Refused("has_versions"));
    // A milestone without media still deletes.
    let bare =
        w.s.milestone(p1, 5, "Bare", MilestoneKind::Review, d(12, 15), d(12, 16))
            .await
            .unwrap();
    let out = run(&w, lead, async |c| milestones::delete(c, bare, now()).await).await;
    assert!(matches!(out, EditOutcome::Applied { .. }), "{out:?}");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn removal_request_refused_with_versions(pool: PgPool) {
    let w = world(pool).await;
    let (p1, lead, riya) = (w.p1, w.lead, w.riya);
    let with_media =
        w.s.milestone(
            p1,
            4,
            "Animatic",
            MilestoneKind::Review,
            d(12, 13),
            d(12, 14),
        )
        .await
        .unwrap();
    w.s.agree(with_media, d(12, 14)).await.unwrap();
    let _v = new_version(&w, with_media, VersionKind::Review).await;
    let input = RequestInput {
        milestone: with_media,
        asked: Asked::Remove,
        reason: "cut".into(),
    };
    let out = run(&w, lead, async |c| {
        date_changes::request(c, p1, &input, lead, now()).await
    })
    .await;
    assert_eq!(out, RequestOutcome::Refused("has_versions"));

    // A request made before any version existed is stale at approval once one does, even an
    // internal version the client cannot see.
    let later =
        w.s.milestone(p1, 5, "Grade", MilestoneKind::Review, d(12, 15), d(12, 16))
            .await
            .unwrap();
    w.s.agree(later, d(12, 16)).await.unwrap();
    let input = RequestInput {
        milestone: later,
        asked: Asked::Remove,
        reason: "cut".into(),
    };
    let RequestOutcome::Created(req) = run(&w, lead, async |c| {
        date_changes::request(c, p1, &input, lead, now()).await
    })
    .await
    else {
        panic!("request not created");
    };
    let _internal = new_version(&w, later, VersionKind::Review).await;
    let out = run(&w, riya, async |c| {
        date_changes::decide(c, req, true, None, riya, now()).await
    })
    .await;
    assert_eq!(out, DecideOutcome::Refused("request_stale"));
    let still: bool =
        sqlx::query_scalar("select exists (select 1 from app.milestones where id = $1)")
            .bind(later.as_uuid())
            .fetch_one(&w.db.admin)
            .await
            .unwrap();
    assert!(still);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn file_in_version_cannot_be_deleted(pool: PgPool) {
    let w = world(pool).await;
    let (_v, f) = ready_version(&w).await;
    let (p1, lead, artist) = (w.p1, w.lead, w.artist);
    let out = run(&w, lead, async |c| {
        files::soft_delete(c, p1, f, lead, now()).await
    })
    .await;
    assert_eq!(out, Outcome::Refused("file_in_version"));
    let loose = ready_file(&w, p1, "review", "loose.mov").await;
    // FX1 (SEC-11): without an upload capability the database itself refuses (as the API does).
    let out = run(&w, artist, async |c| {
        files::soft_delete(c, p1, loose, artist, now()).await
    })
    .await;
    assert_eq!(out, Outcome::NotFound);
    let out = run(&w, lead, async |c| {
        files::soft_delete(c, p1, loose, lead, now()).await
    })
    .await;
    assert_eq!(out, Outcome::Done(()));
    // Deleted: a 404 from then on, the row kept for history.
    let again = run(&w, lead, async |c| {
        files::soft_delete(c, p1, loose, lead, now()).await
    })
    .await;
    assert_eq!(again, Outcome::NotFound);
    let actions = audit_actions(&w, loose.as_uuid()).await;
    assert_eq!(actions.len(), 1);
    assert_eq!(actions[0].0, "file.deleted");
    assert_eq!(actions[0].1["before"]["original_name"], "loose.mov");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn reprocess_enqueues_next_attempt_key(pool: PgPool) {
    let w = world(pool).await;
    let (p1, lead) = (w.p1, w.lead);
    let mut exr = NewFile::ready(p1, "review", "shot.exr", lead);
    exr.media_kind = "image";
    exr.source_format = "exr";
    let exr = FileId(w.s.file(exr).await.unwrap());
    let first = run(&w, lead, async |c| {
        files::request_reprocess(c, p1, exr, Some("aces_sdr"), lead, now()).await
    })
    .await;
    // One run at a time (gate 3, B-1): refused while the first waits, queued once it is done.
    let busy = run(&w, lead, async |c| {
        files::request_reprocess(c, p1, exr, None, lead, now()).await
    })
    .await;
    assert_eq!(busy, Outcome::Refused("file_processing"));
    sqlx::query("update app.jobs set status = 'succeeded'")
        .execute(&w.db.admin)
        .await
        .unwrap();
    let second = run(&w, lead, async |c| {
        files::request_reprocess(c, p1, exr, None, lead, now()).await
    })
    .await;
    let (Outcome::Done(j1), Outcome::Done(j2)) = (first, second) else {
        panic!("reprocess refused");
    };
    assert_ne!(j1, j2);
    let keys: Vec<(String, String)> = sqlx::query_as(
        "select idempotency_key, kind from app.jobs where id = any($1) order by idempotency_key",
    )
    .bind(vec![j1.as_uuid(), j2.as_uuid()])
    .fetch_all(&w.db.admin)
    .await
    .unwrap();
    assert_eq!(
        keys,
        vec![
            (format!("process:{exr}:2"), "process_image".to_string()),
            (format!("process:{exr}:3"), "process_image".to_string()),
        ]
    );
    let view: Option<String> = sqlx::query_scalar("select exr_view from app.files where id = $1")
        .bind(exr.as_uuid())
        .fetch_one(&w.db.admin)
        .await
        .unwrap();
    assert_eq!(view.as_deref(), Some("aces_sdr"));
    // An EXR view only applies to EXR files.
    let mov = ready_file(&w, p1, "review", "clip.mov").await;
    let out = run(&w, lead, async |c| {
        files::request_reprocess(c, p1, mov, Some("aces_sdr"), lead, now()).await
    })
    .await;
    assert_eq!(out, Outcome::Refused("exr_view_not_applicable"));
    let actions = audit_actions(&w, exr.as_uuid()).await;
    assert_eq!(actions.len(), 2);
    assert_eq!(actions[0].0, "file.reprocessed");
    assert_eq!(actions[0].1["before"]["exr_view"], serde_json::Value::Null);
    assert_eq!(actions[0].1["after"]["exr_view"], "aces_sdr");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn slots_are_unique_per_milestone(pool: PgPool) {
    let w = world(pool).await;
    let (p1, lead, m) = (w.p1, w.lead, w.m_review);
    let out = run(&w, lead, async |c| {
        slots::create(c, p1, m, "hero 16:9", lead, now()).await
    })
    .await;
    assert_eq!(out, Outcome::Refused("slot_name_taken"));
    let Outcome::Done(s) = run(&w, lead, async |c| {
        slots::create(c, p1, m, "  Turntable ", lead, now()).await
    })
    .await
    else {
        panic!("slot not created");
    };
    let list = run(&w, lead, async |c| slots::list(c, m).await).await;
    assert_eq!(
        list.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(),
        ["Hero 16:9", "Still 07", "Turntable"]
    );
    let out = run(&w, lead, async |c| {
        slots::rename(c, p1, s, "Still 07", lead, now()).await
    })
    .await;
    assert_eq!(out, Outcome::Refused("slot_name_taken"));
    let out = run(&w, lead, async |c| {
        slots::rename(c, p1, s, "turntable", lead, now()).await
    })
    .await;
    assert_eq!(out, Outcome::Done(()));
    let out = run(&w, lead, async |c| {
        slots::rename(c, p1, s, "   ", lead, now()).await
    })
    .await;
    assert_eq!(out, Outcome::Refused("bad_slot_name"));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn every_write_is_audited_with_before_after(pool: PgPool) {
    let w = world(pool).await;
    let (p1, lead) = (w.p1, w.lead);
    let (v, f) = ready_version(&w).await;
    let out = run(&w, lead, async |c| {
        versions::update(
            c,
            p1,
            v,
            Some(Some("First pass")),
            Some(Some("Grade pending")),
            lead,
            now(),
        )
        .await
    })
    .await;
    assert_eq!(out, Outcome::Done(()));
    let out = run(&w, lead, async |c| {
        versions::set_watermark(c, p1, v, WatermarkMode::Off, lead, now()).await
    })
    .await;
    assert_eq!(out, Outcome::Done(()));
    assert_eq!(share(&w, v).await, Outcome::Done(1));
    assert_eq!(unshare(&w, v).await, Outcome::Done(()));
    let actions = audit_actions(&w, v.as_uuid()).await;
    let names: Vec<&str> = actions.iter().map(|a| a.0.as_str()).collect();
    assert_eq!(
        names,
        [
            "version.created",
            "version.updated",
            "version.updated",
            "watermark.changed",
            "version.shared",
            "version.unshared"
        ]
    );
    // Items: before nothing, after the hero file.
    assert_eq!(actions[1].1["before"]["items"], serde_json::json!([]));
    assert_eq!(
        actions[1].1["after"]["items"][0]["file"],
        serde_json::json!(f)
    );
    assert_eq!(actions[2].1["before"]["label"], serde_json::Value::Null);
    assert_eq!(actions[2].1["after"]["label"], "First pass");
    assert_eq!(actions[3].1["before"]["watermark_mode"], "inherit");
    assert_eq!(actions[3].1["after"]["watermark_mode"], "off");
    assert_eq!(actions[4].1["before"]["visibility"], "internal");
    assert_eq!(actions[4].1["after"]["client_number"], 1);
    assert_eq!(actions[5].1["after"]["visibility"], "internal");
    // Nothing in the audit trail carries a URL or an object key.
    let all: Vec<String> = sqlx::query_scalar("select data::text from app.audit_events")
        .fetch_all(&w.db.admin)
        .await
        .unwrap();
    assert!(
        all.iter()
            .all(|t| !t.contains("http") && !t.contains("/original"))
    );
    // Project watermark switch.
    let out = run(&w, lead, async |c| {
        versions::set_project_watermark(c, p1, false, lead, now()).await
    })
    .await;
    assert_eq!(out, Outcome::Done(()));
    let actions = audit_actions(&w, p1.as_uuid()).await;
    assert_eq!(actions.last().unwrap().0, "watermark.changed");
    assert_eq!(
        actions.last().unwrap().1["after"]["watermark_enabled"],
        false
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn client_reads_have_no_internal_fields(pool: PgPool) {
    let w = world(pool).await;
    let (v, f) = ready_version(&w).await;
    let (internal, _) = ready_version(&w).await;
    assert_eq!(share(&w, v).await, Outcome::Done(1));
    let (p1, riya, omar) = (w.p1, w.riya, w.omar);
    let row = run(&w, riya, async |c| versions::get_client(c, p1, v).await)
        .await
        .unwrap();
    assert_eq!(row.client_number, 1);
    assert_eq!(row.items[0].slot_name, "Hero 16:9");
    assert_eq!(row.items[0].file.id, f);
    assert!(
        run(&w, riya, async |c| versions::get_client(c, p1, internal)
            .await)
        .await
        .is_none()
    );
    assert!(
        run(&w, omar, async |c| versions::get_client(c, p1, v).await)
            .await
            .is_none()
    );
    // Media access: the client gets the file through the shared version, with the watermark on.
    let media = run(&w, riya, async |c| files::get_for_media(c, p1, f).await)
        .await
        .unwrap();
    assert_eq!(media.2.versions, vec![v]);
    assert!(media.2.watermark);
    let other = ready_file(&w, p1, "review", "loose.mov").await;
    assert!(
        run(&w, riya, async |c| files::get_for_media(c, p1, other).await)
            .await
            .is_none()
    );
    // Switching the watermark off on the version turns it off for its files.
    let (lead, p1c) = (w.lead, w.p1);
    let out = run(&w, lead, async |c| {
        versions::set_watermark(c, p1c, v, WatermarkMode::Off, lead, now()).await
    })
    .await;
    assert_eq!(out, Outcome::Done(()));
    let media = run(&w, riya, async |c| files::get_for_media(c, p1, f).await)
        .await
        .unwrap();
    assert!(!media.2.watermark);
}

/// Review of the lead page (minor 5): a freelancer works on a milestone through a fix given to her
/// only while that fix is open (0100's own words). Once it is resolved she no longer uploads
/// there for good.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_freelancer_works_on_a_milestone_only_while_her_fix_is_open(pool: PgPool) {
    let w = world(pool).await;
    let role = w.s.limited_artist().await.unwrap();
    let fay =
        w.s.freelancer("Fay Free", "fay@example.com", role, d(12, 31))
            .await
            .unwrap();
    w.s.assign(w.p1, fay).await.unwrap();
    let (v, _) = ready_version(&w).await;
    let item: Uuid = sqlx::query_scalar("select id from app.version_items where version_id = $1")
        .bind(v.as_uuid())
        .fetch_one(&w.db.admin)
        .await
        .unwrap();
    let comment =
        w.s.comment(db::testing::NewComment {
            side: "studio",
            status: "open",
            body: "Fix the cap",
            ..db::testing::NewComment::draft(item, w.lead)
        })
        .await
        .unwrap();
    sqlx::query(
        "insert into app.comment_assignments (comment_id, studio_id, project_id, assignee_id, \
         assigned_by, assigned_at) select id, studio_id, project_id, $2, $3, now() \
         from app.comments where id = $1",
    )
    .bind(comment)
    .bind(fay.as_uuid())
    .bind(w.lead.as_uuid())
    .execute(&w.db.admin)
    .await
    .unwrap();
    let works = || {
        let m = w.m_review.as_uuid();
        run(&w, fay, async move |c| {
            sqlx::query_scalar::<_, bool>("select app.current_user_works_on_milestone($1)")
                .bind(m)
                .fetch_one(c)
                .await
        })
    };
    assert!(works().await, "her fix is open");
    sqlx::query("update app.comments set status = 'resolved' where id = $1")
        .bind(comment)
        .execute(&w.db.admin)
        .await
        .unwrap();
    assert!(!works().await, "her fix is resolved");
}

/// Review of the lead page (minor 5): a freelancer changes a version (its label, its note, its
/// deletion) only on her own jobs, in the database too (the API's `writable` already asks).
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_freelancer_changes_versions_of_her_own_jobs_only(pool: PgPool) {
    let w = world(pool).await;
    let role = w.s.limited_artist().await.unwrap();
    let fay =
        w.s.freelancer("Fay Free", "fay@example.com", role, d(12, 31))
            .await
            .unwrap();
    w.s.assign(w.p1, fay).await.unwrap();
    let (v, _) = ready_version(&w).await;
    let relabel = || {
        let v = v.as_uuid();
        run(&w, fay, async move |c| {
            sqlx::query("update app.versions set label = 'Fay was here' where id = $1")
                .bind(v)
                .execute(c)
                .await
                .map(|r| r.rows_affected())
        })
    };
    assert_eq!(relabel().await, 0, "not her milestone");
    sqlx::query(
        "insert into app.milestone_assignees (milestone_id, user_id, studio_id, project_id) \
         values ($1, $2, $3, $4)",
    )
    .bind(w.m_review.as_uuid())
    .bind(fay.as_uuid())
    .bind(w.s.id.as_uuid())
    .bind(w.p1.as_uuid())
    .execute(&w.db.admin)
    .await
    .unwrap();
    assert_eq!(relabel().await, 1, "her milestone");
}
