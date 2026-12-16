//! Media schema (migration 0017): client-aware row-level security on versions, slots, items,
//! files, renditions and upload sessions, the constraints that keep history intact, and the
//! least-privilege `xp_worker` grants. Everything here is checked by querying the tables
//! directly as `xp_app` (or `xp_worker`), not through the request-side code.

use chrono::{NaiveDate, TimeZone, Utc};
use db::testing::{MemberStatus, NewFile, NewVersion, StudioFixture, TestDb};
use db::tx::with_user;
use domain::capability::{Cap, studio_offerable_caps};
use domain::ids::{MilestoneId, ProjectId, UserId};
use domain::planning::MilestoneKind;
use domain::principal::{ProjectScope, Side};
use sqlx::PgPool;
use uuid::Uuid;

fn d(month: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, month, day).unwrap()
}

fn sqlstate(err: &sqlx::Error) -> Option<String> {
    err.as_database_error()
        .and_then(|e| e.code())
        .map(|c| c.into_owned())
}

struct World {
    db: TestDb,
    s: StudioFixture,
    lead: UserId,
    artist: UserId,
    riya: UserId,
    dev: UserId,
    omar: UserId,
    p1: ProjectId,
    p2: ProjectId,
    m1: MilestoneId,
    /// Slot used by V1 and V2 (client sees it through V2).
    slot_hero: Uuid,
    /// Slot used only by the internal V1.
    slot_internal: Uuid,
    v1: Uuid,
    v2: Uuid,
    v3: Uuid,
    f1: Uuid,
    f2: Uuid,
    f3: Uuid,
    f4: Uuid,
    brief_p1: Uuid,
    brief_p2: Uuid,
    deleted_brief: Uuid,
    r1: Uuid,
    r2: Uuid,
}

async fn world(pool: PgPool) -> World {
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
    let dev = s.client(kestrel, "Dev", "dev@kestrel.com").await.unwrap();
    let omar = s.client(falcon, "Omar", "omar@falcon.com").await.unwrap();
    let p1 = s.project(kestrel, "KES-1", "Alpha").await.unwrap();
    let p2 = s.project(falcon, "FAL-1", "Beta").await.unwrap();
    // UX D4: a new project keeps its milestones in date order and renumbers them; these tests
    // place milestones at chosen positions, so their projects keep the order by hand.
    sqlx::query("update app.projects set milestone_order = 'manual' where id = any($1)")
        .bind(vec![p1.as_uuid(), p2.as_uuid()])
        .execute(&db.admin)
        .await
        .unwrap();
    s.assign(p1, artist).await.unwrap();
    for (project, user) in [(p1, riya), (p1, dev), (p2, omar)] {
        s.member(project, user, Some(client_role), MemberStatus::Active)
            .await
            .unwrap();
    }
    let m1 = s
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
    let m2 = s
        .milestone(
            p2,
            1,
            "Their review",
            MilestoneKind::Review,
            d(12, 1),
            d(12, 5),
        )
        .await
        .unwrap();

    let slot_hero = s.slot(m1, 1, "Hero 16:9", lead).await.unwrap();
    let slot_internal = s.slot(m1, 2, "Still 07", lead).await.unwrap();
    let slot_p2 = s.slot(m2, 1, "Their hero", lead).await.unwrap();

    let f1 = s
        .file(NewFile::ready(p1, "review", "arjun_hero_v1.mov", artist))
        .await
        .unwrap();
    let f2 = s
        .file(NewFile::ready(p1, "review", "arjun_hero_v2.mov", artist))
        .await
        .unwrap();
    let f3 = s
        .file(NewFile::ready(p1, "review", "arjun_still_07.exr", artist))
        .await
        .unwrap();
    let f4 = s
        .file(NewFile::ready(p2, "review", "falcon_hero.mov", lead))
        .await
        .unwrap();
    let brief_p1 = s
        .file(NewFile::ready(p1, "brief", "kestrel_brief.pdf", riya))
        .await
        .unwrap();
    let brief_p2 = s
        .file(NewFile::ready(p2, "brief", "falcon_brief.pdf", omar))
        .await
        .unwrap();
    let deleted_brief = s
        .file(NewFile {
            deleted_at: Some(Utc.with_ymd_and_hms(2026, 11, 30, 9, 0, 0).unwrap()),
            ..NewFile::ready(p1, "brief", "old_brief.pdf", riya)
        })
        .await
        .unwrap();

    let v1 = s
        .version(NewVersion {
            items: &[(slot_hero, f1), (slot_internal, f3)],
            ..NewVersion::internal(m1, 1, lead)
        })
        .await
        .unwrap();
    let v2 = s
        .version(NewVersion {
            items: &[(slot_hero, f2)],
            shared_as: Some(1),
            ..NewVersion::internal(m1, 2, lead)
        })
        .await
        .unwrap();
    let v3 = s
        .version(NewVersion {
            items: &[(slot_p2, f4)],
            shared_as: Some(1),
            ..NewVersion::internal(m2, 1, lead)
        })
        .await
        .unwrap();
    let r1 = s.rendition(f1, "video_720").await.unwrap();
    let r2 = s.rendition(f2, "video_720").await.unwrap();
    s.rendition(f4, "video_720").await.unwrap();

    World {
        db,
        s,
        lead,
        artist,
        riya,
        dev,
        omar,
        p1,
        p2,
        m1,
        slot_hero,
        slot_internal,
        v1,
        v2,
        v3,
        f1,
        f2,
        f3,
        f4,
        brief_p1,
        brief_p2,
        deleted_brief,
        r1,
        r2,
    }
}

/// Ids returned by `sql` (which must select one uuid column) in a `user` context, sorted.
async fn ids(w: &World, user: UserId, sql: &str) -> Vec<Uuid> {
    let mut out = with_user(&w.db.app, user, async |c| {
        sqlx::query_scalar::<_, Uuid>(sql).fetch_all(c).await
    })
    .await
    .unwrap();
    out.sort();
    out
}

fn sorted(mut v: Vec<Uuid>) -> Vec<Uuid> {
    v.sort();
    v
}

/// Run one statement in a `user` context and return rows affected or the error.
async fn exec(w: &World, user: UserId, sql: &str, binds: &[Uuid]) -> Result<u64, sqlx::Error> {
    let sql = sql.to_string();
    let binds = binds.to_vec();
    with_user(&w.db.app, user, async move |c| {
        let mut q = sqlx::query(&sql);
        for b in &binds {
            q = q.bind(*b);
        }
        q.execute(c).await.map(|r| r.rows_affected())
    })
    .await
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn client_sees_only_shared_versions_and_their_files(pool: PgPool) {
    let w = world(pool).await;
    // Riya (client of P1) sees V2 only: its item, its slot, its file and its rendition.
    assert_eq!(
        ids(&w, w.riya, "select id from app.versions").await,
        vec![w.v2]
    );
    assert_eq!(
        ids(&w, w.riya, "select version_id from app.version_items").await,
        vec![w.v2]
    );
    assert_eq!(
        ids(&w, w.riya, "select id from app.slots").await,
        vec![w.slot_hero]
    );
    assert_eq!(
        ids(
            &w,
            w.riya,
            "select id from app.files where purpose <> 'brief'"
        )
        .await,
        vec![w.f2]
    );
    assert_eq!(
        ids(&w, w.riya, "select id from app.renditions").await,
        vec![w.r2]
    );
    // Forged ids of V1 and its contents return nothing.
    for (table, id) in [
        ("versions", w.v1),
        ("slots", w.slot_internal),
        ("files", w.f1),
        ("files", w.f3),
        ("renditions", w.r1),
        ("versions", w.v3),
        ("files", w.f4),
    ] {
        let sql = format!("select id from app.{table} where id = $1");
        let got: Vec<Uuid> = with_user(&w.db.app, w.riya, async |c| {
            sqlx::query_scalar(&sql).bind(id).fetch_all(c).await
        })
        .await
        .unwrap();
        assert!(got.is_empty(), "client reached {table} {id}");
    }
    // Omar (P2) sees only P2's shared version.
    assert_eq!(
        ids(&w, w.omar, "select id from app.versions").await,
        vec![w.v3]
    );
    assert_eq!(
        ids(
            &w,
            w.omar,
            "select id from app.files where purpose <> 'brief'"
        )
        .await,
        vec![w.f4]
    );
    // The studio sees all versions of both projects.
    assert_eq!(
        ids(&w, w.lead, "select id from app.versions").await,
        sorted(vec![w.v1, w.v2, w.v3])
    );
    assert_eq!(
        ids(
            &w,
            w.lead,
            &format!(
                "select id from app.slots where project_id = '{}'",
                w.p1.as_uuid()
            )
        )
        .await,
        sorted(vec![w.slot_hero, w.slot_internal])
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn client_sees_briefs_of_own_project_only(pool: PgPool) {
    let w = world(pool).await;
    let sql = "select id from app.files where purpose = 'brief'";
    assert_eq!(ids(&w, w.riya, sql).await, vec![w.brief_p1]);
    assert_eq!(ids(&w, w.dev, sql).await, vec![w.brief_p1]);
    assert_eq!(ids(&w, w.omar, sql).await, vec![w.brief_p2]);
    // Assigned studio members see their project's briefs too; Leads see every project's.
    assert_eq!(ids(&w, w.artist, sql).await, vec![w.brief_p1]);
    assert_eq!(
        ids(&w, w.lead, sql).await,
        sorted(vec![w.brief_p1, w.brief_p2])
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn client_cannot_see_deleted_files(pool: PgPool) {
    let w = world(pool).await;
    let sql = format!("select id from app.files where id = '{}'", w.deleted_brief);
    assert!(ids(&w, w.riya, &sql).await.is_empty());
    assert!(ids(&w, w.lead, &sql).await.is_empty());
    // The studio keeps the audit trail through the security-barrier view; clients do not.
    let view = format!(
        "select id from app.files_including_deleted where id = '{}'",
        w.deleted_brief
    );
    assert_eq!(ids(&w, w.lead, &view).await, vec![w.deleted_brief]);
    assert!(ids(&w, w.riya, &view).await.is_empty());
    // The view respects project visibility for the studio too: the artist reaches P1 only.
    assert!(
        !ids(&w, w.artist, "select id from app.files_including_deleted")
            .await
            .contains(&w.f4)
    );
    // Soft-deleting through the definer function: Riya may delete her own brief, not Omar's
    // (not visible) nor a review file.
    let del = |user: UserId, file: Uuid| {
        let app = w.db.app.clone();
        async move {
            with_user(&app, user, async |c| {
                sqlx::query_scalar::<_, bool>("select app.soft_delete_file($1, $2)")
                    .bind(file)
                    .bind(Utc.with_ymd_and_hms(2026, 12, 1, 9, 0, 0).unwrap())
                    .fetch_one(c)
                    .await
            })
            .await
            .unwrap()
        }
    };
    assert!(!del(w.riya, w.brief_p2).await);
    assert!(!del(w.riya, w.f2).await);
    assert!(
        !del(w.dev, w.brief_p1).await,
        "a client deletes only their own briefs"
    );
    assert!(del(w.riya, w.brief_p1).await);
    assert!(!del(w.riya, w.brief_p1).await, "already deleted");
    let (at, by): (Option<chrono::DateTime<Utc>>, Option<Uuid>) =
        sqlx::query_as("select deleted_at, deleted_by from app.files where id = $1")
            .bind(w.brief_p1)
            .fetch_one(&w.db.admin)
            .await
            .unwrap();
    assert!(at.is_some());
    assert_eq!(by, Some(w.riya.as_uuid()));
    // The studio deletes any brief of a visible project; the artist cannot reach P2.
    assert!(!del(w.artist, w.brief_p2).await);
    assert!(del(w.lead, w.brief_p2).await);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn client_can_insert_only_own_brief_file_and_session(pool: PgPool) {
    let w = world(pool).await;
    let insert_file = |user: UserId, project: ProjectId, purpose: &'static str, by: UserId| {
        let app = w.db.app.clone();
        let studio = w.s.id.as_uuid();
        async move {
            let id = Uuid::now_v7();
            let key = format!("s/{studio}/p/{}/f/{id}/original", project.as_uuid());
            with_user(&app, user, async |c| {
                sqlx::query(
                    "insert into app.files (id, studio_id, project_id, purpose, media_kind, \
                     source_format, original_name, content_type, size_bytes, object_key, uploaded_by) \
                     values ($1, $2, $3, $4, case when $4 = 'brief' then 'document' else 'video' end, \
                     'pdf', 'x.pdf', 'application/pdf', 10, $5, $6)",
                )
                .bind(id)
                .bind(studio)
                .bind(project.as_uuid())
                .bind(purpose)
                .bind(&key)
                .bind(by.as_uuid())
                .execute(c)
                .await
            })
            .await
            .map(|_| id)
        }
    };
    let own = insert_file(w.riya, w.p1, "brief", w.riya).await.unwrap();
    for (label, res) in [
        (
            "review purpose",
            insert_file(w.riya, w.p1, "review", w.riya).await,
        ),
        (
            "final purpose",
            insert_file(w.riya, w.p1, "final", w.riya).await,
        ),
        (
            "someone else as uploader",
            insert_file(w.riya, w.p1, "brief", w.dev).await,
        ),
        (
            "another project",
            insert_file(w.riya, w.p2, "brief", w.riya).await,
        ),
    ] {
        let err = res.expect_err(label);
        assert_eq!(sqlstate(&err).as_deref(), Some("42501"), "{label}: {err}");
    }
    let insert_session = |user: UserId, file: Uuid, by: UserId| {
        let app = w.db.app.clone();
        let studio = w.s.id.as_uuid();
        let project = w.p1.as_uuid();
        async move {
            with_user(&app, user, async |c| {
                sqlx::query(
                    "insert into app.upload_sessions (studio_id, project_id, file_id, s3_upload_id, \
                     part_bytes, parts, created_by, expires_at) \
                     values ($1, $2, $3, 'u-1', 16777216, 1, $4, now() + interval '7 days')",
                )
                .bind(studio)
                .bind(project)
                .bind(file)
                .bind(by.as_uuid())
                .execute(c)
                .await
            })
            .await
        }
    };
    let err = insert_session(w.riya, own, w.dev).await.unwrap_err();
    assert_eq!(sqlstate(&err).as_deref(), Some("42501"), "{err}");
    let err = insert_session(w.riya, w.f2, w.riya).await.unwrap_err();
    assert_eq!(
        sqlstate(&err).as_deref(),
        Some("42501"),
        "session for a review file: {err}"
    );
    insert_session(w.riya, own, w.riya).await.unwrap();
    // She may move her brief to uploaded and record her hash, but not touch studio columns.
    assert_eq!(
        exec(
            &w,
            w.riya,
            "update app.files set status = 'uploaded', sha256_claimed = decode(repeat('ab', 32), 'hex') where id = $1",
            &[own],
        )
        .await
        .unwrap(),
        1
    );
    let err = exec(
        &w,
        w.riya,
        "update app.files set status = 'ready' where id = $1",
        &[own],
    )
    .await
    .unwrap_err();
    assert_eq!(sqlstate(&err).as_deref(), Some("42501"), "{err}");
    let err = exec(
        &w,
        w.riya,
        "update app.files set exr_view = 'aces_sdr' where id = $1",
        &[own],
    )
    .await
    .unwrap_err();
    assert_eq!(sqlstate(&err).as_deref(), Some("42501"), "{err}");
    // Another client's brief, a review file: nothing changes.
    assert_eq!(
        exec(
            &w,
            w.dev,
            "update app.files set status = 'uploaded' where id = $1",
            &[own]
        )
        .await
        .unwrap(),
        0
    );
    assert_eq!(
        exec(
            &w,
            w.riya,
            "update app.files set status = 'uploaded' where id = $1",
            &[w.f2]
        )
        .await
        .unwrap(),
        0
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn client_cannot_update_versions_or_renditions(pool: PgPool) {
    let w = world(pool).await;
    assert_eq!(
        exec(
            &w,
            w.riya,
            "update app.versions set label = 'mine' where id = $1",
            &[w.v2]
        )
        .await
        .unwrap(),
        0
    );
    assert_eq!(
        exec(
            &w,
            w.riya,
            "update app.slots set name = 'mine' where id = $1",
            &[w.slot_hero]
        )
        .await
        .unwrap(),
        0
    );
    for sql in [
        "update app.renditions set size_bytes = 1 where id = $1",
        "delete from app.renditions where id = $1",
        "delete from app.versions where id = $1",
        "delete from app.files where id = $1",
    ] {
        let err = exec(&w, w.riya, sql, &[w.r2]).await.unwrap_err();
        assert_eq!(sqlstate(&err).as_deref(), Some("42501"), "{sql}: {err}");
    }
    let err = exec(
        &w,
        w.riya,
        "insert into app.versions (studio_id, project_id, milestone_id, kind, number, created_by) \
         select studio_id, project_id, id, 'review', 9, $2 from app.milestones where id = $1",
        &[w.m1.as_uuid(), w.riya.as_uuid()],
    )
    .await
    .unwrap_err();
    assert_eq!(sqlstate(&err).as_deref(), Some("42501"), "{err}");
    // The studio can still update, and the client cannot soft-delete a version.
    assert_eq!(
        exec(
            &w,
            w.lead,
            "update app.versions set label = 'Layout A' where id = $1",
            &[w.v1]
        )
        .await
        .unwrap(),
        1
    );
    let deleted: bool = with_user(&w.db.app, w.riya, async |c| {
        sqlx::query_scalar("select app.soft_delete_version($1, now())")
            .bind(w.v2)
            .fetch_one(c)
            .await
    })
    .await
    .unwrap();
    assert!(!deleted);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn artist_sees_assigned_project_media_only(pool: PgPool) {
    let w = world(pool).await;
    assert_eq!(
        ids(&w, w.artist, "select id from app.versions").await,
        sorted(vec![w.v1, w.v2])
    );
    assert_eq!(
        ids(
            &w,
            w.artist,
            "select id from app.files where purpose <> 'brief'"
        )
        .await,
        sorted(vec![w.f1, w.f2, w.f3])
    );
    assert_eq!(
        ids(&w, w.artist, "select id from app.renditions").await,
        sorted(vec![w.r1, w.r2])
    );
    assert!(
        !ids(&w, w.artist, "select project_id from app.slots")
            .await
            .contains(&w.p2.as_uuid())
    );
    // The artist sees no rows of P2 at all.
    for table in ["versions", "slots", "files", "renditions", "version_items"] {
        let sql = format!("select project_id from app.{table}");
        assert!(
            !ids(&w, w.artist, &sql).await.contains(&w.p2.as_uuid()),
            "artist reached P2 {table}"
        );
    }
    let _ = (w.v3, w.f4);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn upload_sessions_visible_to_creator_only(pool: PgPool) {
    let w = world(pool).await;
    let file =
        w.s.file(NewFile {
            status: "uploading",
            ..NewFile::ready(w.p1, "review", "hero_v3.mov", w.lead)
        })
        .await
        .unwrap();
    let session: Uuid = sqlx::query_scalar(
        "insert into app.upload_sessions (studio_id, project_id, file_id, s3_upload_id, part_bytes, \
         parts, created_by, expires_at) values ($1, $2, $3, 'u-9', 16777216, 1, $4, now() + interval '7 days') \
         returning id",
    )
    .bind(w.s.id.as_uuid())
    .bind(w.p1.as_uuid())
    .bind(file)
    .bind(w.lead.as_uuid())
    .fetch_one(&w.db.admin)
    .await
    .unwrap();
    let sql = "select id from app.upload_sessions";
    assert_eq!(ids(&w, w.lead, sql).await, vec![session]);
    assert!(ids(&w, w.artist, sql).await.is_empty());
    assert!(ids(&w, w.riya, sql).await.is_empty());
    // Nor can another user move it.
    assert_eq!(
        exec(
            &w,
            w.artist,
            "update app.upload_sessions set status = 'aborted' where id = $1",
            &[session]
        )
        .await
        .unwrap(),
        0
    );
    assert_eq!(
        exec(
            &w,
            w.lead,
            "update app.upload_sessions set status = 'aborted' where id = $1",
            &[session]
        )
        .await
        .unwrap(),
        1
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn constraint_table(pool: PgPool) {
    let w = world(pool).await;
    let admin = &w.db.admin;
    let file_with_size = |size: i64| NewFile {
        size_bytes: size,
        ..NewFile::ready(w.p1, "review", "x.mov", w.lead)
    };
    for size in [0_i64, 10_737_418_241] {
        let err = w.s.file(file_with_size(size)).await.unwrap_err();
        assert_eq!(
            sqlstate(&err).as_deref(),
            Some("23514"),
            "size {size}: {err}"
        );
    }
    w.s.file(file_with_size(10_737_418_240)).await.unwrap();
    let err =
        w.s.file(NewFile {
            media_kind: "document",
            ..NewFile::ready(w.p1, "review", "x.pdf", w.lead)
        })
        .await
        .unwrap_err();
    assert_eq!(
        sqlstate(&err).as_deref(),
        Some("23514"),
        "document as review: {err}"
    );

    // client_number is unique per milestone.
    let err =
        w.s.version(NewVersion {
            shared_as: Some(1),
            ..NewVersion::internal(w.m1, 3, w.lead)
        })
        .await
        .unwrap_err();
    assert_eq!(
        sqlstate(&err).as_deref(),
        Some("23505"),
        "client_number dup: {err}"
    );
    // number is unique per milestone.
    let err =
        w.s.version(NewVersion::internal(w.m1, 2, w.lead))
            .await
            .unwrap_err();
    assert_eq!(
        sqlstate(&err).as_deref(),
        Some("23505"),
        "number dup: {err}"
    );
    // One item per slot per version.
    let f = w.s.file(file_with_size(5)).await.unwrap();
    let err =
        w.s.version(NewVersion {
            items: &[(w.slot_internal, f), (w.slot_internal, w.f3)],
            ..NewVersion::internal(w.m1, 4, w.lead)
        })
        .await
        .unwrap_err();
    assert_eq!(
        sqlstate(&err).as_deref(),
        Some("23505"),
        "duplicate slot: {err}"
    );
    // Only a final version can be released.
    let err = sqlx::query(
        "update app.versions set released_at = now(), released_by = created_by where id = $1",
    )
    .bind(w.v1)
    .execute(admin)
    .await
    .unwrap_err();
    assert_eq!(
        sqlstate(&err).as_deref(),
        Some("23514"),
        "released review: {err}"
    );
    // Shared implies ever shared.
    let err = sqlx::query("update app.versions set visibility = 'shared' where id = $1")
        .bind(w.v1)
        .execute(admin)
        .await
        .unwrap_err();
    assert_eq!(
        sqlstate(&err).as_deref(),
        Some("23514"),
        "shared without ever_shared: {err}"
    );
    // Slot names are unique per milestone, case-insensitively, and 1..=80 characters.
    for name in ["hero 16:9", "", &"x".repeat(81)] {
        let err = w.s.slot(w.m1, 9, name, w.lead).await.unwrap_err();
        assert!(
            matches!(sqlstate(&err).as_deref(), Some("23505") | Some("23514")),
            "slot {name:?}: {err}"
        );
    }
    // Once shared, a version stays "ever shared" and its items are frozen.
    let err = sqlx::query(
        "update app.versions set visibility = 'internal', ever_shared = false where id = $1",
    )
    .bind(w.v2)
    .execute(admin)
    .await
    .unwrap_err();
    assert_eq!(
        sqlstate(&err).as_deref(),
        Some("P0001"),
        "ever_shared reset: {err}"
    );
    let err = sqlx::query("delete from app.version_items where version_id = $1")
        .bind(w.v2)
        .execute(admin)
        .await
        .unwrap_err();
    assert_eq!(
        sqlstate(&err).as_deref(),
        Some("P0001"),
        "frozen items: {err}"
    );
    // A final version is released, never shared; only finals on the Delivery milestone are
    // released; versions of internal milestones are never shared.
    let delivery =
        w.s.milestone(
            w.p1,
            3,
            "Delivery",
            MilestoneKind::Delivery,
            d(12, 10),
            d(12, 12),
        )
        .await
        .unwrap();
    let internal =
        w.s.milestone(
            w.p1,
            4,
            "Internal",
            MilestoneKind::Internal,
            d(12, 13),
            d(12, 14),
        )
        .await
        .unwrap();
    let err =
        w.s.version(NewVersion {
            kind: "final",
            shared_as: Some(1),
            ..NewVersion::internal(delivery, 1, w.lead)
        })
        .await
        .unwrap_err();
    assert_eq!(
        sqlstate(&err).as_deref(),
        Some("23514"),
        "shared final: {err}"
    );
    let err =
        w.s.version(NewVersion {
            kind: "final",
            released: true,
            ..NewVersion::internal(w.m1, 6, w.lead)
        })
        .await
        .unwrap_err();
    assert_eq!(
        sqlstate(&err).as_deref(),
        Some("P0001"),
        "final released off Delivery: {err}"
    );
    w.s.version(NewVersion {
        kind: "final",
        released: true,
        ..NewVersion::internal(delivery, 2, w.lead)
    })
    .await
    .unwrap();
    let err =
        w.s.version(NewVersion {
            shared_as: Some(1),
            ..NewVersion::internal(internal, 1, w.lead)
        })
        .await
        .unwrap_err();
    assert_eq!(
        sqlstate(&err).as_deref(),
        Some("P0001"),
        "shared internal milestone: {err}"
    );
    // A final file cannot sit in a review version.
    let master =
        w.s.file(NewFile::ready(w.p1, "final", "master.mov", w.lead))
            .await
            .unwrap();
    let err =
        w.s.version(NewVersion {
            items: &[(w.slot_hero, master)],
            ..NewVersion::internal(w.m1, 7, w.lead)
        })
        .await
        .unwrap_err();
    assert_eq!(
        sqlstate(&err).as_deref(),
        Some("P0001"),
        "final file in review version: {err}"
    );
    // An item's slot must belong to the version's milestone.
    let m_other =
        w.s.milestone(
            w.p1,
            2,
            "Lighting",
            MilestoneKind::Review,
            d(12, 6),
            d(12, 9),
        )
        .await
        .unwrap();
    let slot_other = w.s.slot(m_other, 1, "Hero 16:9", w.lead).await.unwrap();
    let err =
        w.s.version(NewVersion {
            items: &[(slot_other, f)],
            ..NewVersion::internal(w.m1, 5, w.lead)
        })
        .await
        .unwrap_err();
    assert_eq!(
        sqlstate(&err).as_deref(),
        Some("P0001"),
        "slot of another milestone: {err}"
    );
    // A version that was ever shared cannot be soft-deleted, an internal one can.
    let del = |v: Uuid| {
        let app = w.db.app.clone();
        let lead = w.lead;
        async move {
            with_user(&app, lead, async |c| {
                sqlx::query_scalar::<_, bool>("select app.soft_delete_version($1, now())")
                    .bind(v)
                    .fetch_one(c)
                    .await
            })
            .await
            .unwrap()
        }
    };
    assert!(!del(w.v2).await);
    assert!(del(w.v1).await);
    assert!(
        ids(
            &w,
            w.lead,
            &format!("select id from app.versions where id = '{}'", w.v1)
        )
        .await
        .is_empty()
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn milestone_with_versions_cannot_be_deleted(pool: PgPool) {
    let w = world(pool).await;
    let err = exec(
        &w,
        w.lead,
        "delete from app.milestones where id = $1",
        &[w.m1.as_uuid()],
    )
    .await
    .unwrap_err();
    assert_eq!(sqlstate(&err).as_deref(), Some("23001"), "{err}");
    // RESTRICT foreign keys raise restrict_violation (23001). Even the owner cannot cascade the
    // history away.
    let err = sqlx::query("delete from app.milestones where id = $1")
        .bind(w.m1.as_uuid())
        .execute(&w.db.admin)
        .await
        .unwrap_err();
    assert_eq!(sqlstate(&err).as_deref(), Some("23001"), "{err}");
    // Neither can files with renditions or items be hard-deleted.
    for (sql, id) in [
        ("delete from app.files where id = $1", w.f2),
        ("delete from app.versions where id = $1", w.v2),
        ("delete from app.slots where id = $1", w.slot_hero),
    ] {
        let err = sqlx::query(sql)
            .bind(id)
            .execute(&w.db.admin)
            .await
            .unwrap_err();
        assert!(
            matches!(sqlstate(&err).as_deref(), Some("23001")),
            "{sql}: {err}"
        );
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn worker_role_reads_media_but_not_planning(pool: PgPool) {
    let w = world(pool).await;
    let mut tx = w.db.admin.begin().await.unwrap();
    sqlx::query("set local role xp_worker")
        .execute(&mut *tx)
        .await
        .unwrap();
    let files: i64 = sqlx::query_scalar("select count(*) from app.files")
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    // The worker sees every file, including soft-deleted ones (it must GC their objects).
    assert_eq!(files, 7);
    let renditions: i64 = sqlx::query_scalar("select count(*) from app.renditions")
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    assert_eq!(renditions, 3);
    for sql in [
        "select count(*) from app.versions",
        "select count(*) from app.version_items",
        "select count(*) from app.upload_sessions",
        "select count(*) from app.gc_queue",
        "select count(name) + count(proxy_4k::int) from app.projects",
    ] {
        sqlx::query("savepoint s").execute(&mut *tx).await.unwrap();
        let res = sqlx::query_scalar::<_, i64>(sql).fetch_one(&mut *tx).await;
        assert!(res.is_ok(), "{sql}: {res:?}");
    }
    for sql in [
        "select count(*) from app.tasks",
        "select count(*) from app.users",
        "select count(*) from app.milestones",
        "select count(*) from app.sessions",
        "select count(code) from app.projects",
        "select count(*) from app.audit_events",
    ] {
        sqlx::query("savepoint s").execute(&mut *tx).await.unwrap();
        let err = sqlx::query_scalar::<_, i64>(sql)
            .fetch_one(&mut *tx)
            .await
            .unwrap_err();
        assert_eq!(sqlstate(&err).as_deref(), Some("42501"), "{sql}: {err}");
        sqlx::query("rollback to savepoint s")
            .execute(&mut *tx)
            .await
            .unwrap();
    }
    // It records results on files and renditions, not names or purposes.
    sqlx::query("update app.files set status = 'processing' where id = $1")
        .bind(w.f1)
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::query("savepoint s").execute(&mut *tx).await.unwrap();
    let err = sqlx::query("update app.files set original_name = 'x' where id = $1")
        .bind(w.f1)
        .execute(&mut *tx)
        .await
        .unwrap_err();
    assert_eq!(sqlstate(&err).as_deref(), Some("42501"), "{err}");
    tx.rollback().await.unwrap();
    let _ = (w.r1, w.r2, w.f3, w.f4, w.v3, w.brief_p1, w.brief_p2);
}
