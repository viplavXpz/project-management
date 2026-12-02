//! Plan 4 Slice A1: client drafts, studio comments, logged client feedback, conflict flags and
//! the polling reads, through `with_user` (the real `xp_app` pool under forced RLS).

use chrono::{DateTime, Duration, TimeZone, Utc};
use db::comments::{self, Cursor, NewComment, StudioFilter};
use db::conflicts;
use db::roles::{BuiltinRoles, seed_builtin_roles};
use db::testing::{MemberStatus, NewFile, NewVersion, StudioFixture, TestDb};
use db::tx::with_user;
use db::versions::Outcome;
use domain::ids::{CommentId, MilestoneId, ProjectId, UserId, VersionId, VersionItemId};
use domain::planning::MilestoneKind;
use domain::review::{
    AnchorInput, ClientStatus, CommentSide, CommentStatus, Lighting, Mark, Norm, NormRect, Pin,
    RenderMode,
};
use sqlx::PgPool;
use uuid::Uuid;

fn d(month: u32, day: u32) -> chrono::NaiveDate {
    chrono::NaiveDate::from_ymd_opt(2026, month, day).unwrap()
}

fn t(minutes: i64) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 2, 10, 0, 0).unwrap() + Duration::minutes(minutes)
}

fn point(x: f64, y: f64, frame: Option<u64>) -> AnchorInput {
    AnchorInput {
        mark: Mark::Point(Norm { x, y }),
        frame,
        range: None,
    }
}

fn whole(frame: Option<u64>) -> AnchorInput {
    AnchorInput {
        mark: Mark::Whole,
        frame,
        range: None,
    }
}

struct World {
    db: TestDb,
    s: StudioFixture,
    lead: UserId,
    artist: UserId,
    riya: UserId,
    ravi: UserId,
    omar: UserId,
    p1: ProjectId,
    m1: MilestoneId,
    /// Shared client version 1 of the review milestone (older).
    v1: VersionId,
    v1_video: VersionItemId,
    /// Shared client version 2 (current): a video (25 fps, 100 frames), a still and a model.
    v2: VersionId,
    video: VersionItemId,
    image: VersionItemId,
    model: VersionItemId,
    model_file: Uuid,
    glb_web: Uuid,
    glb_mobile: Uuid,
    /// An internal version of an internal milestone.
    internal_v: VersionId,
    internal_item: VersionItemId,
}

async fn file(s: &StudioFixture, p: ProjectId, kind: &str, name: &str, by: UserId) -> Uuid {
    let mut f = NewFile::ready(p, "review", name, by);
    f.media_kind = kind;
    f.source_format = match kind {
        "image" => "png",
        "model" => "glb",
        _ => "mp4",
    };
    let id = s.file(f).await.unwrap();
    if kind == "video" {
        sqlx::query(
            "update app.files set fps_num = 25, fps_den = 1, frame_count = 100, width = 1920, \
             height = 1080 where id = $1",
        )
        .bind(id)
        .execute(&s.admin)
        .await
        .unwrap();
    }
    id
}

async fn items_of(db: &TestDb, version: Uuid) -> Vec<Uuid> {
    sqlx::query_scalar("select id from app.version_items where version_id = $1 order by position")
        .bind(version)
        .fetch_all(&db.admin)
        .await
        .unwrap()
}

async fn world(pool: PgPool) -> World {
    let db = TestDb::new(pool).await.unwrap();
    let s = db.studio("Xperienz").await.unwrap();
    let roles: BuiltinRoles = {
        let mut conn = db.admin.acquire().await.unwrap();
        seed_builtin_roles(&mut conn, s.id).await.unwrap()
    };
    let lead = s
        .staff("Lena Lead", "lena@xperie.nz", roles.lead)
        .await
        .unwrap();
    let artist = s
        .staff("Arjun Artist", "arjun@xperie.nz", roles.artist)
        .await
        .unwrap();
    let kestrel = s.client_company("Kestrel").await.unwrap();
    let falcon = s.client_company("Falcon").await.unwrap();
    let riya = s.client(kestrel, "Riya", "riya@kestrel.com").await.unwrap();
    let ravi = s.client(kestrel, "Ravi", "ravi@kestrel.com").await.unwrap();
    let omar = s.client(falcon, "Omar", "omar@falcon.com").await.unwrap();
    let p1 = s.project(kestrel, "KES-1", "Alpha").await.unwrap();
    let p2 = s.project(falcon, "FAL-1", "Beta").await.unwrap();
    s.assign(p1, lead).await.unwrap();
    s.assign(p1, artist).await.unwrap();
    s.member(p1, riya, Some(roles.client_lead), MemberStatus::Active)
        .await
        .unwrap();
    s.member(p1, ravi, Some(roles.client_reviewer), MemberStatus::Active)
        .await
        .unwrap();
    s.member(p2, omar, Some(roles.client_lead), MemberStatus::Active)
        .await
        .unwrap();
    let internal = s
        .milestone(
            p1,
            0,
            "Modelling",
            MilestoneKind::Internal,
            d(11, 20),
            d(11, 30),
        )
        .await
        .unwrap();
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
    let vslot = s.slot(m1, 0, "Hero 16:9", lead).await.unwrap();
    let islot = s.slot(m1, 1, "Still", lead).await.unwrap();
    let mslot = s.slot(m1, 2, "Bottle", lead).await.unwrap();
    let v1_file = file(&s, p1, "video", "hero_v1.mp4", lead).await;
    let video = file(&s, p1, "video", "hero_v2.mp4", lead).await;
    let image = file(&s, p1, "image", "still.png", lead).await;
    let model_file = file(&s, p1, "model", "bottle.glb", lead).await;
    let glb_web = s.rendition(model_file, "glb_web").await.unwrap();
    let glb_mobile = s.rendition(model_file, "glb_mobile").await.unwrap();
    let v1 = s
        .version(NewVersion {
            shared_as: Some(1),
            items: &[(vslot, v1_file)],
            ..NewVersion::internal(m1, 1, lead)
        })
        .await
        .unwrap();
    let v2 = s
        .version(NewVersion {
            shared_as: Some(2),
            items: &[(vslot, video), (islot, image), (mslot, model_file)],
            ..NewVersion::internal(m1, 2, lead)
        })
        .await
        .unwrap();
    let islot0 = s.slot(internal, 0, "Clay", lead).await.unwrap();
    let ifile = file(&s, p1, "video", "clay.mp4", lead).await;
    let internal_v = s
        .version(NewVersion {
            items: &[(islot0, ifile)],
            ..NewVersion::internal(internal, 1, lead)
        })
        .await
        .unwrap();
    let v1_items = items_of(&db, v1).await;
    let v2_items = items_of(&db, v2).await;
    let internal_items = items_of(&db, internal_v).await;
    World {
        db,
        s,
        lead,
        artist,
        riya,
        ravi,
        omar,
        p1,
        m1,
        v1: VersionId(v1),
        v1_video: VersionItemId(v1_items[0]),
        v2: VersionId(v2),
        video: VersionItemId(v2_items[0]),
        image: VersionItemId(v2_items[1]),
        model: VersionItemId(v2_items[2]),
        model_file,
        glb_web,
        glb_mobile,
        internal_v: VersionId(internal_v),
        internal_item: VersionItemId(internal_items[0]),
    }
}

fn new<'a>(
    version: VersionId,
    item: VersionItemId,
    body: &'a str,
    anchor: AnchorInput,
) -> NewComment<'a> {
    NewComment {
        version,
        item,
        body,
        anchor,
        reopens: None,
        whole_version: false,
    }
}

async fn draft(
    w: &World,
    who: UserId,
    c: &NewComment<'_>,
    now: DateTime<Utc>,
) -> Outcome<CommentId> {
    with_user(&w.db.app, who, async |conn| {
        comments::create_draft(conn, w.p1, who, c, now).await
    })
    .await
    .unwrap()
}

async fn logged(
    w: &World,
    who: UserId,
    c: &NewComment<'_>,
    now: DateTime<Utc>,
) -> Outcome<CommentId> {
    with_user(&w.db.app, who, async |conn| {
        comments::create_logged(conn, w.p1, who, c, now).await
    })
    .await
    .unwrap()
}

async fn studio(
    w: &World,
    who: UserId,
    c: &NewComment<'_>,
    now: DateTime<Utc>,
) -> Outcome<CommentId> {
    with_user(&w.db.app, who, async |conn| {
        comments::create_studio(conn, w.p1, who, c, now).await
    })
    .await
    .unwrap()
}

fn done<T: std::fmt::Debug>(o: Outcome<T>) -> T {
    match o {
        Outcome::Done(v) => v,
        other => panic!("expected Done, got {other:?}"),
    }
}

async fn approve_all(w: &World, version: VersionId) {
    for item in items_of(&w.db, version.as_uuid()).await {
        w.s.approval(item, w.riya, None, None).await.unwrap();
    }
}

async fn audit_rows(w: &World) -> i64 {
    sqlx::query_scalar("select count(*) from app.audit_events")
        .fetch_one(&w.db.admin)
        .await
        .unwrap()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn client_drafts_on_current_review_only(pool: PgPool) {
    let w = world(pool).await;
    // The current review version takes drafts.
    let id = done(
        draft(
            &w,
            w.ravi,
            &new(w.v2, w.video, "Darker cap", point(0.4, 0.3, Some(10))),
            t(0),
        )
        .await,
    );
    let (status, side, author): (String, String, Uuid) =
        sqlx::query_as("select status, side, author_id from app.comments where id = $1")
            .bind(id.as_uuid())
            .fetch_one(&w.db.admin)
            .await
            .unwrap();
    assert_eq!(
        (status.as_str(), side.as_str(), author),
        ("pending", "client", w.ravi.as_uuid())
    );

    // An older shared version is read-only.
    assert_eq!(
        draft(
            &w,
            w.ravi,
            &new(w.v1, w.v1_video, "Old", whole(Some(0))),
            t(1)
        )
        .await,
        Outcome::Refused("not_current_review")
    );
    // Another project's client cannot see the version at all.
    assert_eq!(
        draft(
            &w,
            w.omar,
            &new(w.v2, w.video, "Nope", whole(Some(0))),
            t(1)
        )
        .await,
        Outcome::NotFound
    );
    // An item of another version.
    assert_eq!(
        draft(
            &w,
            w.ravi,
            &new(w.v2, w.v1_video, "Wrong item", whole(Some(0))),
            t(1)
        )
        .await,
        Outcome::Refused("item_not_in_version")
    );
    // An approved review.
    approve_all(&w, w.v2).await;
    assert_eq!(
        draft(
            &w,
            w.ravi,
            &new(w.v2, w.video, "Late", whole(Some(0))),
            t(2)
        )
        .await,
        Outcome::Refused("review_approved")
    );
    // An archived project.
    sqlx::query("update app.projects set archived_at = now() where id = $1")
        .bind(w.p1.as_uuid())
        .execute(&w.db.admin)
        .await
        .unwrap();
    assert_eq!(
        draft(
            &w,
            w.ravi,
            &new(w.v2, w.video, "Archived", whole(Some(0))),
            t(3)
        )
        .await,
        Outcome::Refused("project_archived")
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn anchor_is_validated_and_fps_copied_from_file(pool: PgPool) {
    let w = world(pool).await;
    let id = done(
        draft(
            &w,
            w.riya,
            &new(
                w.v2,
                w.video,
                "Range",
                AnchorInput {
                    mark: Mark::Rect(NormRect {
                        x: 0.1,
                        y: 0.1,
                        w: 0.5,
                        h: 0.5,
                    }),
                    frame: Some(40),
                    range: Some((30, 60)),
                },
            ),
            t(0),
        )
        .await,
    );
    let row: (String, i64, i32, i32, i64, i64, f64) = sqlx::query_as(
        "select anchor_kind, frame_index, fps_num, fps_den, range_start, range_end, w \
         from app.comments where id = $1",
    )
    .bind(id.as_uuid())
    .fetch_one(&w.db.admin)
    .await
    .unwrap();
    assert_eq!(row, ("rect".to_string(), 40, 25, 1, 30, 60, 0.5));

    let bad = [
        (w.video, whole(None), "frame_required"),
        (w.video, whole(Some(100)), "frame_out_of_range"),
        (
            w.video,
            AnchorInput {
                mark: Mark::Whole,
                frame: Some(10),
                range: Some((20, 30)),
            },
            "bad_range",
        ),
        (w.video, point(1.2, 0.5, Some(1)), "bad_anchor"),
        (w.video, point(f64::NAN, 0.5, Some(1)), "bad_anchor"),
        (
            w.image,
            AnchorInput {
                mark: Mark::Rect(NormRect {
                    x: 0.8,
                    y: 0.1,
                    w: 0.3,
                    h: 0.2,
                }),
                frame: None,
                range: None,
            },
            "bad_anchor",
        ),
        (w.image, point(0.5, 0.5, Some(3)), "bad_anchor"),
        (w.model, point(0.5, 0.5, None), "mark_needs_media"),
    ];
    for (item, anchor, code) in bad {
        assert_eq!(
            draft(&w, w.riya, &new(w.v2, item, "x", anchor), t(1)).await,
            Outcome::Refused(code),
            "{code}"
        );
    }
    // A still stores no fps.
    let still = done(
        draft(
            &w,
            w.riya,
            &new(w.v2, w.image, "Still", point(0.2, 0.2, None)),
            t(2),
        )
        .await,
    );
    let fps: Option<i32> = sqlx::query_scalar("select fps_num from app.comments where id = $1")
        .bind(still.as_uuid())
        .fetch_one(&w.db.admin)
        .await
        .unwrap();
    assert_eq!(fps, None);
    // Bodies are checked too.
    assert_eq!(
        draft(
            &w,
            w.riya,
            &new(w.v2, w.image, "   ", point(0.2, 0.2, None)),
            t(2)
        )
        .await,
        Outcome::Refused("empty_comment")
    );
}

fn pin(rendition: Uuid) -> Pin {
    Pin {
        rendition_id: domain::ids::RenditionId(rendition),
        mesh_path: "Bottle/Cap".to_string(),
        face_index: Some(12),
        local_point: [0.1, 0.2, 0.3],
        normal: Some([0.0, 1.0, 0.0]),
        eye: [2.0, 2.0, 2.0],
        target: [0.0, 0.0, 0.0],
        fov: 45.0,
        render_mode: RenderMode::Shaded,
        lighting: Lighting::Studio,
        exposure: 1.0,
        approximate: false,
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn pin_anchor_needs_a_glb_web_rendition_of_this_file(pool: PgPool) {
    let w = world(pool).await;
    let anchor = |r: Uuid| AnchorInput {
        mark: Mark::Pin(pin(r)),
        frame: None,
        range: None,
    };
    let id = done(
        draft(
            &w,
            w.riya,
            &new(w.v2, w.model, "Cap", anchor(w.glb_web)),
            t(0),
        )
        .await,
    );
    let stored: serde_json::Value =
        sqlx::query_scalar("select pin from app.comments where id = $1")
            .bind(id.as_uuid())
            .fetch_one(&w.db.admin)
            .await
            .unwrap();
    assert_eq!(stored["mesh_path"], "Bottle/Cap");
    assert_eq!(
        draft(
            &w,
            w.riya,
            &new(w.v2, w.model, "Cap", anchor(w.glb_mobile)),
            t(1)
        )
        .await,
        Outcome::Refused("unknown_rendition")
    );
    // Another file's glb_web rendition.
    let other = file(&w.s, w.p1, "model", "other.glb", w.lead).await;
    let other_web = w.s.rendition(other, "glb_web").await.unwrap();
    assert_eq!(
        draft(
            &w,
            w.riya,
            &new(w.v2, w.model, "Cap", anchor(other_web)),
            t(1)
        )
        .await,
        Outcome::Refused("unknown_rendition")
    );
    // A pin on a video.
    assert_eq!(
        draft(
            &w,
            w.riya,
            &new(
                w.v2,
                w.video,
                "Cap",
                AnchorInput {
                    mark: Mark::Pin(pin(w.glb_web)),
                    frame: Some(1),
                    range: None
                }
            ),
            t(1)
        )
        .await,
        Outcome::Refused("pin_needs_model")
    );
    let _ = w.model_file;
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn draft_limit_500(pool: PgPool) {
    let w = world(pool).await;
    // 499 drafts written by the owner, then the 500th through the code, then the 501st refused.
    sqlx::query(
        "insert into app.comments (studio_id, project_id, milestone_id, version_id, \
         version_item_id, slot_id, file_id, side, author_id, body, anchor_kind, status, \
         created_at, updated_at) \
         select vi.studio_id, vi.project_id, v.milestone_id, vi.version_id, vi.id, vi.slot_id, \
         vi.file_id, 'client', $2, 'n' || g, 'whole', 'pending', now(), now() \
         from app.version_items vi join app.versions v on v.id = vi.version_id, \
         generate_series(1, 499) g where vi.id = $1",
    )
    .bind(w.image.as_uuid())
    .bind(w.ravi.as_uuid())
    .execute(&w.db.admin)
    .await
    .unwrap();
    done(draft(&w, w.riya, &new(w.v2, w.image, "500th", whole(None)), t(0)).await);
    assert_eq!(
        draft(&w, w.riya, &new(w.v2, w.image, "501st", whole(None)), t(1)).await,
        Outcome::Refused("too_many_comments")
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn author_edits_and_deletes_own_draft_only(pool: PgPool) {
    let w = world(pool).await;
    let id = done(
        draft(
            &w,
            w.ravi,
            &new(w.v2, w.image, "First", point(0.1, 0.1, None)),
            t(0),
        )
        .await,
    );
    let edit = |who: UserId, body: &'static str| {
        let w = &w;
        async move {
            with_user(&w.db.app, who, async |c| {
                comments::edit(
                    c,
                    w.p1,
                    id,
                    who,
                    Some(body),
                    Some(point(0.6, 0.6, None)),
                    t(1),
                )
                .await
            })
            .await
            .unwrap()
        }
    };
    assert_eq!(
        edit(w.riya, "Colleague").await,
        Outcome::Refused("not_author")
    );
    assert_eq!(
        edit(w.lead, "Studio").await,
        Outcome::NotFound,
        "the studio never sees a draft"
    );
    assert_eq!(edit(w.ravi, "Second").await, Outcome::Done(()));
    let (body, x): (String, f64) = sqlx::query_as("select body, x from app.comments where id = $1")
        .bind(id.as_uuid())
        .fetch_one(&w.db.admin)
        .await
        .unwrap();
    assert_eq!((body.as_str(), x), ("Second", 0.6));

    let del = |who: UserId| {
        let w = &w;
        async move {
            with_user(&w.db.app, who, async |c| {
                comments::delete_draft(c, w.p1, id, who, t(2)).await
            })
            .await
            .unwrap()
        }
    };
    assert_eq!(del(w.riya).await, Outcome::Refused("not_author"));
    assert_eq!(del(w.lead).await, Outcome::NotFound);
    assert_eq!(del(w.ravi).await, Outcome::Done(()));
    let deleted: (Option<DateTime<Utc>>, Option<Uuid>) =
        sqlx::query_as("select deleted_at, deleted_by from app.comments where id = $1")
            .bind(id.as_uuid())
            .fetch_one(&w.db.admin)
            .await
            .unwrap();
    assert_eq!(deleted, (Some(t(2)), Some(w.ravi.as_uuid())));
    assert_eq!(del(w.ravi).await, Outcome::NotFound, "already deleted");

    // A sent comment is not a draft.
    let round =
        w.s.round(w.v2.as_uuid(), 1, w.riya, false, None)
            .await
            .unwrap();
    let sent =
        w.s.comment(db::testing::NewComment::sent(
            w.image.as_uuid(),
            w.ravi,
            round,
            1,
        ))
        .await
        .unwrap();
    let res = with_user(&w.db.app, w.ravi, async |c| {
        comments::edit(
            c,
            w.p1,
            CommentId(sent),
            w.ravi,
            Some("Changed"),
            None,
            t(3),
        )
        .await
    })
    .await
    .unwrap();
    assert_eq!(res, Outcome::Refused("not_draft"));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn hold_back_keeps_colleague_draft(pool: PgPool) {
    let w = world(pool).await;
    let id = done(draft(&w, w.ravi, &new(w.v2, w.image, "Mine", whole(None)), t(0)).await);
    let hold = |who: UserId, held: bool| {
        let w = &w;
        async move {
            with_user(&w.db.app, who, async |c| {
                comments::set_held_back(c, w.p1, id, who, held, t(1)).await
            })
            .await
            .unwrap()
        }
    };
    assert_eq!(hold(w.riya, true).await, Outcome::Done(()));
    type Held = (
        String,
        Option<Uuid>,
        Option<DateTime<Utc>>,
        Option<DateTime<Utc>>,
    );
    let row: Held = sqlx::query_as(
        "select status, held_back_by, held_back_at, deleted_at from app.comments where id = $1",
    )
    .bind(id.as_uuid())
    .fetch_one(&w.db.admin)
    .await
    .unwrap();
    assert_eq!(
        row,
        (
            "pending".to_string(),
            Some(w.riya.as_uuid()),
            Some(t(1)),
            None
        )
    );
    // The client lists show who left it out.
    let page = with_user(&w.db.app, w.ravi, async |c| {
        comments::list_client(c, w.p1, w.v2, w.ravi, None).await
    })
    .await
    .unwrap();
    let mine = page.rows.iter().find(|r| r.id == id).unwrap();
    assert_eq!(mine.held_back_by_name.as_deref(), Some("Riya"));
    assert!(mine.mine);
    // The studio cannot touch it.
    assert_eq!(hold(w.lead, false).await, Outcome::NotFound);
    assert_eq!(hold(w.riya, false).await, Outcome::Done(()));
    let held: Option<Uuid> =
        sqlx::query_scalar("select held_back_by from app.comments where id = $1")
            .bind(id.as_uuid())
            .fetch_one(&w.db.admin)
            .await
            .unwrap();
    assert_eq!(held, None);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn studio_comment_on_internal_version(pool: PgPool) {
    let w = world(pool).await;
    let id = done(
        studio(
            &w,
            w.artist,
            &new(
                w.internal_v,
                w.internal_item,
                "Check the clay",
                whole(Some(5)),
            ),
            t(0),
        )
        .await,
    );
    let rows = with_user(&w.db.app, w.lead, async |c| {
        comments::list_studio(
            c,
            w.p1,
            &StudioFilter {
                version: Some(w.internal_v),
                ..Default::default()
            },
        )
        .await
    })
    .await
    .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].id, id);
    assert_eq!(rows[0].side, CommentSide::Studio);
    assert_eq!(rows[0].status, CommentStatus::Open);
    assert_eq!(rows[0].author.id, w.artist);
    assert_eq!(
        rows[0].anchor.fps.map(|f| (f.num(), f.den())),
        Some((25, 1))
    );
    // Audited, and never a client row.
    let audited: i64 = sqlx::query_scalar(
        "select count(*) from app.audit_events where action = 'comment.created' and target_id = $1",
    )
    .bind(id.as_uuid())
    .fetch_one(&w.db.admin)
    .await
    .unwrap();
    assert_eq!(audited, 1);
    // A client cannot write a studio comment (no studio context): the internal version is
    // invisible to it.
    assert_eq!(
        draft(
            &w,
            w.riya,
            &new(w.internal_v, w.internal_item, "x", whole(Some(1))),
            t(1)
        )
        .await,
        Outcome::NotFound
    );
    // The author edits it while open; others cannot.
    let res = with_user(&w.db.app, w.lead, async |c| {
        comments::edit(c, w.p1, id, w.lead, Some("Mine now"), None, t(2)).await
    })
    .await
    .unwrap();
    assert_eq!(res, Outcome::Refused("not_author"));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn conflict_flag_same_milestone_once(pool: PgPool) {
    let w = world(pool).await;
    let a = done(draft(&w, w.ravi, &new(w.v2, w.image, "Darker", whole(None)), t(0)).await);
    let b = done(
        draft(
            &w,
            w.riya,
            &new(w.v2, w.image, "Lighter", whole(None)),
            t(0),
        )
        .await,
    );
    let other = done(
        studio(
            &w,
            w.lead,
            &new(w.internal_v, w.internal_item, "Elsewhere", whole(Some(1))),
            t(0),
        )
        .await,
    );
    let flag = |who: UserId, x: CommentId, y: CommentId, side: CommentSide| {
        let w = &w;
        async move {
            with_user(&w.db.app, who, async |c| {
                conflicts::flag(c, w.p1, x, y, side, who, Some("These disagree"), t(1)).await
            })
            .await
            .unwrap()
        }
    };
    assert_eq!(
        flag(w.ravi, a, a, CommentSide::Client).await,
        Outcome::Refused("same_comment")
    );
    let id = done(flag(w.ravi, b, a, CommentSide::Client).await);
    assert_eq!(
        flag(w.riya, a, b, CommentSide::Client).await,
        Outcome::Refused("already_flagged")
    );
    // Studio flag across milestones.
    let sent_round =
        w.s.round(w.v2.as_uuid(), 1, w.riya, false, None)
            .await
            .unwrap();
    let sent = CommentId(
        w.s.comment(db::testing::NewComment::sent(
            w.image.as_uuid(),
            w.riya,
            sent_round,
            1,
        ))
        .await
        .unwrap(),
    );
    assert_eq!(
        flag(w.lead, sent, other, CommentSide::Studio).await,
        Outcome::Refused("not_same_review")
    );
    // The client sees its flag; the studio does not while drafts are involved.
    let client_flags = with_user(&w.db.app, w.riya, async |c| {
        conflicts::list_for_milestone(c, w.p1, w.m1).await
    })
    .await
    .unwrap();
    assert_eq!(client_flags.len(), 1);
    assert_eq!(client_flags[0].id, id);
    assert!(client_flags[0].comment_a < client_flags[0].comment_b);
    let studio_flags = with_user(&w.db.app, w.lead, async |c| {
        conflicts::list_for_milestone(c, w.p1, w.m1).await
    })
    .await
    .unwrap();
    assert!(studio_flags.is_empty());
    // Client flags are not audited before the send.
    let audited: i64 =
        sqlx::query_scalar("select count(*) from app.audit_events where action like 'conflict.%'")
            .fetch_one(&w.db.admin)
            .await
            .unwrap();
    assert_eq!(audited, 0);
    // Someone who is neither the flagger nor allowed to clear any gets 404; the flagger clears.
    let clear = |who: UserId, any: bool| {
        let w = &w;
        async move {
            with_user(&w.db.app, who, async |c| {
                conflicts::clear(c, w.p1, id, who, any, t(2)).await
            })
            .await
            .unwrap()
        }
    };
    assert_eq!(clear(w.riya, false).await, Outcome::NotFound);
    assert_eq!(clear(w.ravi, false).await, Outcome::Done(()));
    // Once cleared, the pair can be flagged again.
    done(flag(w.riya, a, b, CommentSide::Client).await);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn client_list_since_cursor_returns_changes_and_tombstones(pool: PgPool) {
    let w = world(pool).await;
    let a = done(draft(&w, w.ravi, &new(w.v2, w.image, "A", whole(None)), t(0)).await);
    let b = done(draft(&w, w.riya, &new(w.v2, w.image, "B", whole(None)), t(0)).await);
    let list = |since: Option<Cursor>| {
        let w = &w;
        async move {
            with_user(&w.db.app, w.riya, async |c| {
                comments::list_client(c, w.p1, w.v2, w.riya, since).await
            })
            .await
            .unwrap()
        }
    };
    let first = list(None).await;
    assert_eq!(first.rows.len(), 2);
    assert!(first.removed.is_empty());
    let cursor = first.last.unwrap();
    assert_eq!(cursor.0, t(0));

    // Nothing changed: nothing comes back.
    let again = list(Some(cursor)).await;
    assert!(again.rows.is_empty() && again.removed.is_empty());

    // Edit A, delete B, add C, and a studio comment and a draft on another version.
    with_user(&w.db.app, w.ravi, async |c| {
        comments::edit(c, w.p1, a, w.ravi, Some("A2"), None, t(5)).await
    })
    .await
    .unwrap();
    with_user(&w.db.app, w.riya, async |c| {
        comments::delete_draft(c, w.p1, b, w.riya, t(5)).await
    })
    .await
    .unwrap();
    let cc = done(draft(&w, w.ravi, &new(w.v2, w.video, "C", whole(Some(3))), t(6)).await);
    done(
        studio(
            &w,
            w.lead,
            &new(w.v2, w.image, "Internal", whole(None)),
            t(6),
        )
        .await,
    );
    w.s.comment(db::testing::NewComment::draft(w.v1_video.as_uuid(), w.ravi))
        .await
        .unwrap();

    let next = list(Some(cursor)).await;
    let mut ids: Vec<CommentId> = next.rows.iter().map(|r| r.id).collect();
    ids.sort();
    let mut want = vec![a, cc];
    want.sort();
    assert_eq!(ids, want, "only this version's changed client rows");
    assert_eq!(next.removed, vec![b]);
    assert_eq!(next.last.unwrap().0, t(6));
    let a_row = next.rows.iter().find(|r| r.id == a).unwrap();
    assert_eq!(a_row.body, "A2");
    assert_eq!(a_row.status, ClientStatus::Draft);
    assert_eq!(a_row.author_name, "Ravi");
    assert!(!a_row.mine);

    // Without a cursor, deleted drafts never appear.
    let full = list(None).await;
    assert_eq!(full.rows.len(), 2);
    assert!(full.removed.is_empty());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn logged_comments_follow_the_client_rules(pool: PgPool) {
    let w = world(pool).await;
    let id = done(
        logged(
            &w,
            w.lead,
            &new(
                w.v2,
                w.video,
                "From the call: darker cap",
                point(0.3, 0.3, Some(12)),
            ),
            t(0),
        )
        .await,
    );
    let row: (String, String, Option<Uuid>, Uuid) =
        sqlx::query_as("select side, status, logged_by, author_id from app.comments where id = $1")
            .bind(id.as_uuid())
            .fetch_one(&w.db.admin)
            .await
            .unwrap();
    assert_eq!(
        row,
        (
            "client".into(),
            "logged".into(),
            Some(w.lead.as_uuid()),
            w.lead.as_uuid()
        )
    );
    // Audited when written (studio data).
    let audited: i64 = sqlx::query_scalar(
        "select count(*) from app.audit_events where action = 'comment.logged' and target_id = $1",
    )
    .bind(id.as_uuid())
    .fetch_one(&w.db.admin)
    .await
    .unwrap();
    assert_eq!(audited, 1);
    // Current review only; anchors validated.
    assert_eq!(
        logged(
            &w,
            w.lead,
            &new(w.v1, w.v1_video, "Old", whole(Some(0))),
            t(1)
        )
        .await,
        Outcome::Refused("not_current_review")
    );
    assert_eq!(
        logged(
            &w,
            w.lead,
            &new(w.v2, w.video, "No frame", whole(None)),
            t(1)
        )
        .await,
        Outcome::Refused("frame_required")
    );
    // Any record holder edits and deletes it (the artist stands in for the database: the
    // capability itself is the API's, see api comments::logged_comments_need_the_record_capability).
    let res = with_user(&w.db.app, w.lead, async |c| {
        comments::edit_logged(
            c,
            w.p1,
            id,
            w.lead,
            Some("From the call: darker cap, please"),
            None,
            t(2),
        )
        .await
    })
    .await
    .unwrap();
    assert_eq!(res, Outcome::Done(()));
    // The studio list has it with its logger; a client list never does.
    let rows = with_user(&w.db.app, w.artist, async |c| {
        comments::list_studio(
            c,
            w.p1,
            &StudioFilter {
                version: Some(w.v2),
                ..Default::default()
            },
        )
        .await
    })
    .await
    .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].status, CommentStatus::Logged);
    assert_eq!(rows[0].logged_by.as_ref().map(|a| a.id), Some(w.lead));
    for who in [w.riya, w.ravi] {
        let page = with_user(&w.db.app, who, async |c| {
            comments::list_client(c, w.p1, w.v2, who, None).await
        })
        .await
        .unwrap();
        assert!(page.rows.is_empty(), "a client never reads logged feedback");
        let one = with_user(&w.db.app, who, async |c| {
            comments::get_client(c, w.p1, id, who).await
        })
        .await
        .unwrap();
        assert!(one.is_none());
    }
    // A client cannot edit it through the draft path either.
    let res = with_user(&w.db.app, w.riya, async |c| {
        comments::edit(c, w.p1, id, w.riya, Some("x"), None, t(3)).await
    })
    .await
    .unwrap();
    assert_eq!(res, Outcome::NotFound);

    // A logged reopen needs an addressed original of this milestone.
    let round =
        w.s.round(w.v1.as_uuid(), 1, w.riya, false, None)
            .await
            .unwrap();
    let open =
        w.s.comment(db::testing::NewComment::sent(
            w.v1_video.as_uuid(),
            w.riya,
            round,
            1,
        ))
        .await
        .unwrap();
    let addressed =
        w.s.comment(db::testing::NewComment {
            status: "addressed",
            addressed_in: Some(w.v2.as_uuid()),
            ..db::testing::NewComment::sent(w.v1_video.as_uuid(), w.riya, round, 2)
        })
        .await
        .unwrap();
    let reopen = |original: Uuid| NewComment {
        reopens: Some(CommentId(original)),
        ..new(w.v2, w.video, "Still too light", whole(Some(4)))
    };
    assert_eq!(
        logged(&w, w.lead, &reopen(open), t(4)).await,
        Outcome::Refused("not_addressed")
    );
    let r = done(logged(&w, w.lead, &reopen(addressed), t(4)).await);
    let reopens: Option<Uuid> =
        sqlx::query_scalar("select reopens_comment_id from app.comments where id = $1")
            .bind(r.as_uuid())
            .fetch_one(&w.db.admin)
            .await
            .unwrap();
    assert_eq!(reopens, Some(addressed));

    // Delete; then it is gone for the studio and editing it is a 404.
    let res = with_user(&w.db.app, w.artist, async |c| {
        comments::delete_logged(c, w.p1, id, w.artist, t(5)).await
    })
    .await
    .unwrap();
    assert_eq!(res, Outcome::Done(()));
    let res = with_user(&w.db.app, w.lead, async |c| {
        comments::edit_logged(c, w.p1, id, w.lead, Some("again"), None, t(6)).await
    })
    .await
    .unwrap();
    assert_eq!(res, Outcome::NotFound);
    // A sent client comment is not logged.
    let res = with_user(&w.db.app, w.lead, async |c| {
        comments::edit_logged(c, w.p1, CommentId(open), w.lead, Some("again"), None, t(6)).await
    })
    .await
    .unwrap();
    assert_eq!(res, Outcome::Refused("not_logged"));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn nothing_is_audited_for_drafts(pool: PgPool) {
    let w = world(pool).await;
    let before = audit_rows(&w).await;
    let id = done(draft(&w, w.ravi, &new(w.v2, w.image, "Draft", whole(None)), t(0)).await);
    let other = done(draft(&w, w.riya, &new(w.v2, w.image, "Other", whole(None)), t(0)).await);
    with_user(&w.db.app, w.ravi, async |c| {
        comments::edit(c, w.p1, id, w.ravi, Some("Edited"), None, t(1)).await
    })
    .await
    .unwrap();
    with_user(&w.db.app, w.riya, async |c| {
        comments::set_held_back(c, w.p1, id, w.riya, true, t(2)).await
    })
    .await
    .unwrap();
    with_user(&w.db.app, w.riya, async |c| {
        conflicts::flag(c, w.p1, id, other, CommentSide::Client, w.riya, None, t(2)).await
    })
    .await
    .unwrap();
    with_user(&w.db.app, w.riya, async |c| {
        comments::delete_draft(c, w.p1, other, w.riya, t(3)).await
    })
    .await
    .unwrap();
    assert_eq!(
        audit_rows(&w).await,
        before,
        "no draft-side write is audited"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn concurrent_draft_and_studio_writes_do_not_deadlock(pool: PgPool) {
    let w = world(pool).await;
    let app = w.db.app_pool(20).await.unwrap();
    let mut tasks = Vec::new();
    for n in 0..20u64 {
        let app = app.clone();
        let (p1, v2, video, image) = (w.p1, w.v2, w.video, w.image);
        let who = match n % 4 {
            0 => w.riya,
            1 => w.ravi,
            _ => w.lead,
        };
        tasks.push(tokio::spawn(async move {
            with_user(&app, who, async |c| {
                let body = format!("Note {n}");
                let c_new = NewComment {
                    version: v2,
                    item: if n % 2 == 0 { video } else { image },
                    body: &body,
                    anchor: if n % 2 == 0 {
                        whole(Some(n))
                    } else {
                        whole(None)
                    },
                    reopens: None,
                    whole_version: false,
                };
                match n % 4 {
                    0 | 1 => comments::create_draft(c, p1, who, &c_new, t(0)).await,
                    2 => comments::create_studio(c, p1, who, &c_new, t(0)).await,
                    _ => comments::create_logged(c, p1, who, &c_new, t(0)).await,
                }
            })
            .await
        }));
    }
    for task in tasks {
        let res = task.await.unwrap();
        match res {
            Ok(Outcome::Done(_)) => {}
            other => panic!("every write succeeds: {other:?}"),
        }
    }
    let n: i64 = sqlx::query_scalar("select count(*) from app.comments where version_id = $1")
        .bind(w.v2.as_uuid())
        .fetch_one(&w.db.admin)
        .await
        .unwrap();
    assert_eq!(n, 20);
}
