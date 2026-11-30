//! Plan 4 migration 0022: comments, rounds, approvals and requests with audience-exact
//! row-level security, the review guards and the widened on-behalf primitive. Checked in SQL
//! as `xp_app` (through `with_user`), as `xp_worker` and as the owner.

use chrono::NaiveDate;
use db::roles::{BuiltinRoles, seed_builtin_roles};
use db::testing::{MemberStatus, NewComment, NewFile, NewVersion, Recorded, StudioFixture, TestDb};
use db::tx::with_user;
use domain::ids::{MilestoneId, ProjectId, UserId};
use domain::planning::MilestoneKind;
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

fn message(err: &sqlx::Error) -> String {
    err.as_database_error()
        .map(|e| e.message().to_string())
        .unwrap_or_else(|| err.to_string())
}

#[track_caller]
fn assert_raises<T: std::fmt::Debug>(res: Result<T, sqlx::Error>, expected: &str, what: &str) {
    match res {
        Ok(v) => panic!("{what}: expected {expected}, got Ok({v:?})"),
        Err(e) => assert_eq!(message(&e), expected, "{what}: {e}"),
    }
}

#[track_caller]
fn assert_state<T: std::fmt::Debug>(res: Result<T, sqlx::Error>, state: &str, what: &str) {
    match res {
        Ok(v) => panic!("{what}: expected SQLSTATE {state}, got Ok({v:?})"),
        Err(e) => assert_eq!(sqlstate(&e).as_deref(), Some(state), "{what}: {e}"),
    }
}

/// Run one statement as `user`, optionally inside the review window; rows affected.
async fn run(
    w: &World,
    user: UserId,
    review_window: bool,
    sql: &str,
    binds: &[Uuid],
) -> Result<u64, sqlx::Error> {
    with_user(&w.db.app, user, async |c| {
        if review_window {
            sqlx::query("select set_config('app.allow_review_write', 'on', true)")
                .execute(&mut *c)
                .await?;
        }
        let mut q = sqlx::query(sql);
        for b in binds {
            q = q.bind(*b);
        }
        q.execute(c).await.map(|r| r.rows_affected())
    })
    .await
}

/// A count as `user`.
async fn count(w: &World, user: UserId, sql: &str, binds: &[Uuid]) -> Result<i64, sqlx::Error> {
    with_user(&w.db.app, user, async |c| {
        let mut q = sqlx::query_scalar::<_, i64>(sql);
        for b in binds {
            q = q.bind(*b);
        }
        q.fetch_one(c).await
    })
    .await
}

/// Run one statement as the owner in a transaction that is rolled back.
async fn owner_try(db: &TestDb, sql: &str, binds: &[Uuid]) -> Result<u64, sqlx::Error> {
    let mut tx = db.admin.begin().await?;
    let mut q = sqlx::query(sql);
    for b in binds {
        q = q.bind(*b);
    }
    let n = q.execute(&mut *tx).await?.rows_affected();
    tx.rollback().await?;
    Ok(n)
}

async fn owner(db: &TestDb, sql: &str, binds: &[Uuid]) {
    let mut q = sqlx::query(sql);
    for b in binds {
        q = q.bind(*b);
    }
    q.execute(&db.admin).await.unwrap();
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
    internal: MilestoneId,
    v2: Uuid,
    v3: Uuid,
    item2: Uuid,
    round1: Uuid,
    draft: Uuid,
    sent: Uuid,
    studio_comment: Uuid,
    logged: Uuid,
    flag: Uuid,
}

/// A Lead and an artist on P1, a client lead (Riya) and a client reviewer (Ravi) on P1, a
/// client lead (Omar) on P2. P1's review milestone has a shared V2 with one item: a draft by
/// Ravi (held back by Riya), a sent comment by Riya in round 1 (assigned to the artist, with a
/// snapshot), a studio comment, a logged comment by the Lead, a client conflict flag between
/// the draft and the sent comment, and an approval. An internal V3 carries an addressed mark.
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
    let slot = s.slot(m1, 0, "Hero 16:9", lead).await.unwrap();
    let f2 = s
        .file(NewFile::ready(p1, "review", "hero_v2.mp4", lead))
        .await
        .unwrap();
    let f3 = s
        .file(NewFile::ready(p1, "review", "hero_v3.mp4", lead))
        .await
        .unwrap();
    let v2 = s
        .version(NewVersion {
            shared_as: Some(1),
            items: &[(slot, f2)],
            ..NewVersion::internal(m1, 2, lead)
        })
        .await
        .unwrap();
    let v3 = s
        .version(NewVersion {
            items: &[(slot, f3)],
            ..NewVersion::internal(m1, 3, lead)
        })
        .await
        .unwrap();
    let item2: Uuid = sqlx::query_scalar("select id from app.version_items where version_id = $1")
        .bind(v2)
        .fetch_one(&db.admin)
        .await
        .unwrap();
    let round1 = s.round(v2, 1, riya, false, None).await.unwrap();
    let draft = s
        .comment(NewComment {
            held_back_by: Some(riya),
            ..NewComment::draft(item2, ravi)
        })
        .await
        .unwrap();
    let sent = s
        .comment(NewComment::sent(item2, riya, round1, 1))
        .await
        .unwrap();
    let studio_comment = s.comment(NewComment::studio(item2, lead)).await.unwrap();
    let logged = s
        .logged_comment(item2, lead, "From the call: brighten the label")
        .await
        .unwrap();
    owner(
        &db,
        "insert into app.comment_assignments (comment_id, studio_id, project_id, assignee_id, \
         assigned_by, assigned_at) select c.id, c.studio_id, c.project_id, $2, $3, now() \
         from app.comments c where c.id = $1",
        &[sent, artist.as_uuid(), lead.as_uuid()],
    )
    .await;
    owner(
        &db,
        "insert into app.comment_snapshots (comment_id, studio_id, project_id, object_key, \
         content_type, width, height, created_at) select c.id, c.studio_id, c.project_id, \
         's/x/c/' || c.id || '/snapshot.jpg', 'image/jpeg', 480, 270, now() \
         from app.comments c where c.id = $1",
        &[sent],
    )
    .await;
    let (a, b) = if draft < sent {
        (draft, sent)
    } else {
        (sent, draft)
    };
    let flag: Uuid = sqlx::query_scalar(
        "insert into app.conflict_flags (studio_id, project_id, milestone_id, comment_a, \
         comment_b, side, flagged_by, created_at) select studio_id, project_id, milestone_id, \
         $1, $2, 'client', $3, now() from app.comments where id = $1 returning id",
    )
    .bind(a)
    .bind(b)
    .bind(riya.as_uuid())
    .fetch_one(&db.admin)
    .await
    .unwrap();
    s.approval(item2, riya, Some(round1), None).await.unwrap();
    owner(
        &db,
        "insert into app.comment_addresses (comment_id, version_id, studio_id, project_id, \
         marked_by, marked_at) select c.id, $2, c.studio_id, c.project_id, $3, now() \
         from app.comments c where c.id = $1",
        &[sent, v3, lead.as_uuid()],
    )
    .await;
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
        internal,
        v2,
        v3,
        item2,
        round1,
        draft,
        sent,
        studio_comment,
        logged,
        flag,
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn studio_cannot_read_drafts_or_verdicts_in_sql(pool: PgPool) {
    let w = world(pool).await;
    for who in [w.lead, w.artist] {
        let drafts = count(
            &w,
            who,
            "select count(*) from app.comments where status = 'pending'",
            &[],
        )
        .await
        .unwrap();
        assert_eq!(drafts, 0, "no draft reaches the studio");
        let all = count(&w, who, "select count(*) from app.comments", &[])
            .await
            .unwrap();
        assert_eq!(all, 3, "sent, studio and logged comments");
        assert_state(
            count(
                &w,
                who,
                "select count(pending_verdict) from app.comments",
                &[],
            )
            .await,
            "42501",
            "pending_verdict is not readable",
        );
        assert_state(
            count(&w, who, "select count(held_back_by) from app.comments", &[]).await,
            "42501",
            "held_back_by is not readable",
        );
        let marks = count(
            &w,
            who,
            "select count(*) from app.client_draft_marks($1)",
            &[w.v2],
        )
        .await
        .unwrap();
        assert_eq!(marks, 0, "the definer function answers the studio nothing");
    }
    // The client reads its marks through the function.
    let marks = count(
        &w,
        w.riya,
        "select count(*) from app.client_draft_marks($1)",
        &[w.v2],
    )
    .await
    .unwrap();
    assert_eq!(marks, 1);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn client_members_share_the_draft_batch(pool: PgPool) {
    let w = world(pool).await;
    for who in [w.riya, w.ravi] {
        let n = count(
            &w,
            who,
            "select count(*) from app.comments where id = $1",
            &[w.draft],
        )
        .await
        .unwrap();
        assert_eq!(n, 1, "{who}");
    }
    // A deleted draft stays readable to the client side as a tombstone (polling), never to
    // the studio.
    assert!(
        with_user(&w.db.app, w.ravi, async |c| {
            sqlx::query_scalar::<_, bool>("select app.soft_delete_comment($1, now())")
                .bind(w.draft)
                .fetch_one(c)
                .await
        })
        .await
        .unwrap()
    );
    let n = count(
        &w,
        w.riya,
        "select count(*) from app.comments where id = $1 and deleted_at is not null",
        &[w.draft],
    )
    .await
    .unwrap();
    assert_eq!(n, 1);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn client_cannot_read_studio_comments_or_assignments(pool: PgPool) {
    let w = world(pool).await;
    for who in [w.riya, w.ravi] {
        for (sql, what) in [
            (
                "select count(*) from app.comments where side = 'studio'",
                "studio comments",
            ),
            (
                "select count(*) from app.comment_assignments",
                "assignments",
            ),
            ("select count(*) from app.comment_snapshots", "snapshots"),
            (
                "select count(*) from app.comment_addresses",
                "marks of the internal V3",
            ),
        ] {
            assert_eq!(count(&w, who, sql, &[]).await.unwrap(), 0, "{what}");
        }
        assert_eq!(
            count(
                &w,
                who,
                "select count(*) from app.comments where id = $1",
                &[w.studio_comment]
            )
            .await
            .unwrap(),
            0
        );
    }
    // Once V3 is shared, its marks are the client's to read.
    owner(
        &w.db,
        "update app.versions set visibility = 'shared', ever_shared = true, client_number = 2, \
         shared_at = now(), shared_by = created_by where id = $1",
        &[w.v3],
    )
    .await;
    assert_eq!(
        count(
            &w,
            w.riya,
            "select count(*) from app.comment_addresses",
            &[]
        )
        .await
        .unwrap(),
        1
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn other_project_client_sees_nothing(pool: PgPool) {
    let w = world(pool).await;
    for sql in [
        "select count(*) from app.comments",
        "select count(*) from app.rounds",
        "select count(*) from app.approvals",
        "select count(*) from app.approval_requests",
        "select count(*) from app.conflict_flags",
        "select count(*) from app.comment_addresses",
        "select count(*) from app.open_requests",
    ] {
        assert_eq!(count(&w, w.omar, sql, &[]).await.unwrap(), 0, "{sql}");
    }
    assert_eq!(
        with_user(&w.db.app, w.omar, async |c| {
            sqlx::query_scalar::<_, i64>("select count(*) from app.client_draft_marks($1)")
                .bind(w.v2)
                .fetch_one(c)
                .await
        })
        .await
        .unwrap(),
        0
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn client_flag_with_draft_hidden_from_studio_until_both_sent(pool: PgPool) {
    let w = world(pool).await;
    let flags = "select count(*) from app.conflict_flags where id = $1";
    assert_eq!(count(&w, w.riya, flags, &[w.flag]).await.unwrap(), 1);
    assert_eq!(count(&w, w.lead, flags, &[w.flag]).await.unwrap(), 0);
    // The draft is sent: the studio sees the flag.
    owner(
        &w.db,
        "update app.comments set status = 'open', number = 2, round_id = $2, sent_at = now(), \
         held_back_by = null, held_back_at = null where id = $1",
        &[w.draft, w.round1],
    )
    .await;
    assert_eq!(count(&w, w.lead, flags, &[w.flag]).await.unwrap(), 1);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn client_cannot_send_by_sql(pool: PgPool) {
    let w = world(pool).await;
    let send = "update app.comments set status = 'open', number = 2, round_id = $2, \
                sent_at = now() where id = $1";
    // The author: the row is theirs, but the move needs the review window.
    assert_raises(
        run(&w, w.ravi, false, send, &[w.draft, w.round1]).await,
        "review_window_closed",
        "author sends outside the window",
    );
    // A colleague: outside the window the row is not theirs to update.
    assert_eq!(
        run(&w, w.riya, false, send, &[w.draft, w.round1])
            .await
            .unwrap(),
        0
    );
    // A round needs the window too.
    let round = "insert into app.rounds (id, studio_id, project_id, milestone_id, version_id, \
                 number, extra, sent_by, sent_at, arrived_on) select $1, studio_id, project_id, \
                 milestone_id, id, 9, false, $3, now(), current_date from app.versions where id = $2";
    assert_state(
        run(
            &w,
            w.riya,
            false,
            round,
            &[Uuid::now_v7(), w.v2, w.riya.as_uuid()],
        )
        .await,
        "42501",
        "client round outside the window",
    );
    // Inside the window the client may write its own round (the paths of Slice B).
    assert_eq!(
        run(
            &w,
            w.riya,
            true,
            round,
            &[Uuid::now_v7(), w.v2, w.riya.as_uuid()]
        )
        .await
        .unwrap(),
        1
    );
    // And never someone else's name, nor logged rows.
    assert_raises(
        run(
            &w,
            w.riya,
            true,
            round,
            &[Uuid::now_v7(), w.v2, w.ravi.as_uuid()],
        )
        .await,
        "client_decision_forged",
        "client round in another's name",
    );
    assert_eq!(
        run(
            &w,
            w.riya,
            true,
            "update app.comments set body = 'x' where id = $1",
            &[w.logged]
        )
        .await
        .unwrap(),
        0
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn sent_comment_is_immutable(pool: PgPool) {
    let w = world(pool).await;
    for (who, window) in [(w.lead, false), (w.riya, true)] {
        for sql in [
            "update app.comments set body = 'Changed words' where id = $1",
            "update app.comments set anchor_kind = 'point', x = 0.5, y = 0.5 where id = $1",
        ] {
            assert_raises(
                run(&w, who, window, sql, &[w.sent]).await,
                "comment_sent",
                sql,
            );
        }
        // Identity columns are not even granted for update (the guard's `comment_fixed` is
        // the backstop behind the grant).
        assert_state(
            run(
                &w,
                who,
                window,
                "update app.comments set file_id = $2 where id = $1",
                &[w.sent, Uuid::now_v7()],
            )
            .await,
            "42501",
            "identity",
        );
    }
    // A studio comment's author may still edit it while it is open.
    assert_eq!(
        run(
            &w,
            w.lead,
            false,
            "update app.comments set body = 'Internal: cap mesh fixed?' where id = $1",
            &[w.studio_comment]
        )
        .await
        .unwrap(),
        1
    );
    // The studio moves a sent comment's status.
    assert_eq!(
        run(
            &w,
            w.artist,
            false,
            "update app.comments set status = 'in_progress' where id = $1",
            &[w.sent]
        )
        .await
        .unwrap(),
        1
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn studio_cannot_edit_pending_row(pool: PgPool) {
    let w = world(pool).await;
    for sql in [
        "update app.comments set body = 'Studio words' where id = $1",
        "update app.comments set status = 'open' where id = $1",
    ] {
        assert_eq!(
            run(&w, w.lead, false, sql, &[w.draft]).await.unwrap(),
            0,
            "{sql}"
        );
    }
    assert!(
        !with_user(&w.db.app, w.lead, async |c| {
            sqlx::query_scalar::<_, bool>("select app.soft_delete_comment($1, now())")
                .bind(w.draft)
                .fetch_one(c)
                .await
        })
        .await
        .unwrap()
    );
    // Nor the verdict or hold-back marks of a sent row.
    owner(
        &w.db,
        "update app.comments set status = 'addressed', addressed_in_version_id = $2 where id = $1",
        &[w.sent, w.v3],
    )
    .await;
    assert_raises(
        run(
            &w,
            w.lead,
            false,
            "update app.comments set pending_verdict = 'verified' where id = $1",
            &[w.sent],
        )
        .await,
        "comment_not_visible",
        "studio verdict",
    );
    // The studio deletes a logged comment (D38).
    assert!(
        with_user(&w.db.app, w.lead, async |c| {
            sqlx::query_scalar::<_, bool>("select app.soft_delete_comment($1, now())")
                .bind(w.logged)
                .fetch_one(c)
                .await
        })
        .await
        .unwrap()
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn round_counted_only_goes_false(pool: PgPool) {
    let w = world(pool).await;
    assert_eq!(
        run(
            &w,
            w.lead,
            false,
            "update app.rounds set counted = false, not_counted_reason = 'Our mistake', \
             not_counted_by = $2, not_counted_at = now() where id = $1",
            &[w.round1, w.lead.as_uuid()]
        )
        .await
        .unwrap(),
        1
    );
    for sql in [
        "update app.rounds set counted = true where id = $1",
        "update app.rounds set number = 7 where id = $1",
        "update app.rounds set not_counted_reason = 'Another reason' where id = $1",
    ] {
        assert_state(
            run(&w, w.lead, false, sql, &[w.round1]).await,
            if sql.contains("number") {
                "42501"
            } else {
                "P0001"
            },
            sql,
        );
    }
    assert_raises(
        run(
            &w,
            w.lead,
            false,
            "update app.rounds set counted = true where id = $1",
            &[w.round1],
        )
        .await,
        "round_fixed",
        "back to counted",
    );
    // A client cannot touch rounds at all.
    assert_eq!(
        run(
            &w,
            w.riya,
            true,
            "update app.rounds set counted = true where id = $1",
            &[w.round1]
        )
        .await
        .unwrap(),
        0
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn review_milestone_status_needs_the_writer(pool: PgPool) {
    let w = world(pool).await;
    let done = "update app.milestones set status = 'done', completed_at = now() where id = $1";
    assert_raises(
        run(&w, w.lead, false, done, &[w.m1.as_uuid()]).await,
        "review_status_automatic",
        "manual status of a review milestone",
    );
    let inside = with_user(&w.db.app, w.lead, async |c| {
        sqlx::query("select set_config('app.review_status_write', 'on', true)")
            .execute(&mut *c)
            .await?;
        sqlx::query(done)
            .bind(w.m1.as_uuid())
            .execute(c)
            .await
            .map(|r| r.rows_affected())
    })
    .await
    .unwrap();
    assert_eq!(inside, 1);
    assert_eq!(
        run(&w, w.lead, false, done, &[w.internal.as_uuid()])
            .await
            .unwrap(),
        1,
        "an internal milestone as before"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn constraint_table(pool: PgPool) {
    let w = world(pool).await;
    let check = "23514";
    let unique = "23505";
    for (sql, binds, state, what) in [
        (
            "update app.comments set anchor_kind = 'pin' where id = $1",
            vec![w.sent],
            check,
            "a pin anchor without a pin",
        ),
        (
            "update app.comments set anchor_kind = 'rect', x = 0.1, y = 0.1, w = 0.2 where id = $1",
            vec![w.sent],
            check,
            "a rect missing h",
        ),
        (
            "update app.comments set status = 'not_changing' where id = $1",
            vec![w.sent],
            check,
            "not_changing without a reason",
        ),
        (
            "update app.comments set status = 'open', number = 1, round_id = $2, sent_at = now(), \
             held_back_by = null, held_back_at = null where id = $1",
            vec![w.draft, w.round1],
            unique,
            "a duplicate number in the milestone",
        ),
        (
            "insert into app.conflict_flags (studio_id, project_id, milestone_id, comment_a, \
             comment_b, side, flagged_by, created_at) select studio_id, project_id, milestone_id, \
             comment_a, comment_b, 'client', flagged_by, now() from app.conflict_flags where id = $1",
            vec![w.flag],
            unique,
            "a duplicate active flag pair",
        ),
        (
            "insert into app.conflict_flags (studio_id, project_id, milestone_id, comment_a, \
             comment_b, side, flagged_by, created_at) select studio_id, project_id, milestone_id, \
             comment_b, comment_a, 'client', flagged_by, now() from app.conflict_flags where id = $1",
            vec![w.flag],
            check,
            "comment_a > comment_b",
        ),
        (
            "insert into app.approvals (studio_id, project_id, milestone_id, version_id, slot_id, \
             file_id, approved_by, approved_at) select studio_id, project_id, milestone_id, \
             version_id, slot_id, file_id, approved_by, now() from app.approvals limit 1",
            vec![],
            unique,
            "a second approval of the same (slot, file)",
        ),
        (
            "update app.comments set status = 'resolved' where id = $1",
            vec![w.sent],
            check,
            "resolved is for studio comments",
        ),
        (
            "update app.comments set status = 'logged', logged_by = null where id = $1",
            vec![w.logged],
            check,
            "a logged comment without its logger",
        ),
    ] {
        assert_state(owner_try(&w.db, sql, &binds).await, state, what);
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn open_requests_unions_both_kinds(pool: PgPool) {
    let w = world(pool).await;
    let extra = w.s.round(w.v2, 2, w.riya, true, None).await.unwrap();
    let request = w.s.extra_request(extra, w.riya).await.unwrap();
    let change: Uuid = sqlx::query_scalar(
        "insert into app.date_change_requests (studio_id, project_id, milestone_id, from_date, \
         to_date, reason, requested_by, requested_at) values ($1, $2, $3, '2026-12-05', \
         '2026-12-08', 'Assets arrived late', $4, now()) returning id",
    )
    .bind(w.s.id.as_uuid())
    .bind(w.p1.as_uuid())
    .bind(w.m1.as_uuid())
    .bind(w.lead.as_uuid())
    .fetch_one(&w.db.admin)
    .await
    .unwrap();
    for who in [w.lead, w.riya] {
        let rows: Vec<(Uuid, String, String)> = with_user(&w.db.app, who, async |c| {
            sqlx::query_as(
                "select id, kind, decider_side from app.open_requests where project_id = $1 \
                 order by decider_side",
            )
            .bind(w.p1.as_uuid())
            .fetch_all(c)
            .await
        })
        .await
        .unwrap();
        assert_eq!(
            rows,
            vec![
                (change, "date_move".to_string(), "client".to_string()),
                (request, "extra_round".to_string(), "studio".to_string()),
            ]
        );
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn client_cannot_read_logged_comments(pool: PgPool) {
    let w = world(pool).await;
    let logged = "select count(*) from app.comments where id = $1";
    for who in [w.riya, w.ravi] {
        assert_eq!(count(&w, who, logged, &[w.logged]).await.unwrap(), 0);
        assert_eq!(
            count(
                &w,
                who,
                "select count(*) from app.comments where status = 'logged'",
                &[]
            )
            .await
            .unwrap(),
            0
        );
    }
    for who in [w.lead, w.artist] {
        assert_eq!(count(&w, who, logged, &[w.logged]).await.unwrap(), 1);
    }
    // Recorded, it is the client's to read like any sent comment.
    let recorded =
        w.s.round(
            w.v2,
            2,
            w.lead,
            false,
            Some(Recorded::call(d(12, 2), w.lead)),
        )
        .await
        .unwrap();
    owner(
        &w.db,
        "update app.comments set status = 'open', number = 2, round_id = $2, sent_at = now() \
         where id = $1",
        &[w.logged, recorded],
    )
    .await;
    assert_eq!(count(&w, w.riya, logged, &[w.logged]).await.unwrap(), 1);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn studio_round_without_record_is_refused_in_sql(pool: PgPool) {
    let w = world(pool).await;
    let round = "insert into app.rounds (id, studio_id, project_id, milestone_id, version_id, \
                 number, extra, sent_by, sent_at, arrived_on, on_behalf_id) select $1, \
                 studio_id, project_id, milestone_id, id, $4::int, false, $3, now(), current_date, \
                 $5 from app.versions where id = $2";
    let record = "insert into app.on_behalf_records (id, studio_id, project_id, subject_kind, \
                  subject_id, via, agreed_on, note, recorded_by, recorded_at) select $1, \
                  studio_id, id, $4, $2, 'call', current_date, 'Agreed on the call.', $3, now() \
                  from app.projects where id = $5";
    let run_round = |id: Uuid, by: UserId, number: i32, record: Option<Uuid>, window: bool| {
        let w = &w;
        async move {
            with_user(&w.db.app, by, async |c| {
                if window {
                    sqlx::query("select set_config('app.allow_review_write', 'on', true)")
                        .execute(&mut *c)
                        .await?;
                }
                sqlx::query(round)
                    .bind(id)
                    .bind(w.v2)
                    .bind(by.as_uuid())
                    .bind(number)
                    .bind(record)
                    .execute(c)
                    .await
                    .map(|r| r.rows_affected())
            })
            .await
        }
    };
    let add_record = |id: Uuid, subject: Uuid, kind: &'static str| {
        let w = &w;
        async move {
            with_user(&w.db.app, w.lead, async |c| {
                sqlx::query(record)
                    .bind(id)
                    .bind(subject)
                    .bind(w.lead.as_uuid())
                    .bind(kind)
                    .bind(w.p1.as_uuid())
                    .execute(c)
                    .await
                    .map(|r| r.rows_affected())
            })
            .await
        }
    };

    // Rounds: without a record refused; with the round's record accepted.
    assert_raises(
        run_round(Uuid::now_v7(), w.lead, 5, None, false).await,
        "client_decision_unrecorded",
        "studio round without a record",
    );
    let (r_id, rec) = (Uuid::now_v7(), Uuid::now_v7());
    assert_eq!(add_record(rec, r_id, "round").await.unwrap(), 1);
    assert_eq!(
        run_round(r_id, w.lead, 5, Some(rec), false).await.unwrap(),
        1
    );
    // Another round's record does not fit.
    assert_raises(
        run_round(Uuid::now_v7(), w.lead, 6, Some(rec), false).await,
        "client_decision_unrecorded",
        "another round's record",
    );
    // A client round carrying a record is forged.
    assert_raises(
        run_round(Uuid::now_v7(), w.riya, 6, Some(rec), true).await,
        "client_decision_forged",
        "client round with a record",
    );

    // Approvals: a studio approval needs the round's record or the version's approval record.
    let s2 = w.s.slot(w.m1, 1, "Hero 9:16", w.lead).await.unwrap();
    let f =
        w.s.file(NewFile::ready(w.p1, "review", "vertical.mp4", w.lead))
            .await
            .unwrap();
    let approve = "insert into app.approvals (studio_id, project_id, milestone_id, version_id, \
                   slot_id, file_id, round_id, approved_by, approved_at, on_behalf_id) select \
                   studio_id, project_id, milestone_id, id, $2, $3, $4, $5, now(), $6 \
                   from app.versions where id = $1";
    let try_approve = |round: Option<Uuid>, record: Option<Uuid>| {
        let w = &w;
        async move {
            with_user(&w.db.app, w.lead, async |c| {
                sqlx::query(approve)
                    .bind(w.v2)
                    .bind(s2)
                    .bind(f)
                    .bind(round)
                    .bind(w.lead.as_uuid())
                    .bind(record)
                    .execute(c)
                    .await
                    .map(|r| r.rows_affected())
            })
            .await
        }
    };
    assert_raises(
        try_approve(None, None).await,
        "client_decision_unrecorded",
        "studio approval without a record",
    );
    assert_raises(
        try_approve(None, Some(rec)).await,
        "client_decision_unrecorded",
        "a round's record on an approval outside the round",
    );
    assert_eq!(try_approve(Some(r_id), Some(rec)).await.unwrap(), 1);
    let approval_record = Uuid::now_v7();
    assert_eq!(
        add_record(approval_record, w.v2, "approval").await.unwrap(),
        1
    );

    // Extra-round requests: the round's record.
    let request = "insert into app.approval_requests (id, studio_id, project_id, kind, round_id, \
                   requested_by, requested_at, on_behalf_id) select $1, studio_id, project_id, \
                   'extra_round', $2, $3, now(), $4 from app.rounds where id = $2";
    let try_request = |round: Uuid, record: Option<Uuid>| {
        let w = &w;
        async move {
            with_user(&w.db.app, w.lead, async |c| {
                sqlx::query(request)
                    .bind(Uuid::now_v7())
                    .bind(round)
                    .bind(w.lead.as_uuid())
                    .bind(record)
                    .execute(c)
                    .await
                    .map(|r| r.rows_affected())
            })
            .await
        }
    };
    assert_raises(
        try_request(w.round1, None).await,
        "client_decision_unrecorded",
        "studio request without a record",
    );
    assert_eq!(try_request(r_id, Some(rec)).await.unwrap(), 1);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn widened_checks_accept_review_kinds(pool: PgPool) {
    let w = world(pool).await;
    let round = Uuid::now_v7();
    let record =
        w.s.on_behalf(
            w.p1,
            "round",
            round,
            "call",
            d(12, 2),
            "Agreed on the call.",
            w.lead,
        )
        .await
        .unwrap();
    owner(
        &w.db,
        "insert into app.rounds (id, studio_id, project_id, milestone_id, version_id, number, \
         extra, sent_by, sent_at, arrived_on, on_behalf_id) select $1, studio_id, project_id, \
         milestone_id, id, 3, false, $3, now(), '2026-12-02', $4 from app.versions where id = $2",
        &[round, w.v2, w.lead.as_uuid(), record],
    )
    .await;
    w.s.history_row(
        w.p1,
        "feedback_sent",
        "studio",
        Some(w.lead),
        Some(record),
        round,
        d(12, 2),
        serde_json::json!({"milestone_name": "Layout review", "round": 3}),
    )
    .await
    .unwrap();
    for kind in ["approval", "extra_round_request"] {
        w.s.on_behalf(
            w.p1,
            kind,
            Uuid::now_v7(),
            "email",
            d(12, 2),
            "By email.",
            w.lead,
        )
        .await
        .unwrap();
    }
    // A client decision told as the studio's without a record is still refused.
    assert_state(
        w.s.history_row(
            w.p1,
            "version_approved",
            "studio",
            Some(w.lead),
            None,
            w.v2,
            d(12, 2),
            serde_json::json!({}),
        )
        .await,
        "23514",
        "honest check",
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn worker_role_reads_comment_anchor_only(pool: PgPool) {
    let w = world(pool).await;
    let worker = w.db.worker_pool().await.unwrap();
    let anchor: (String, String) =
        sqlx::query_as("select anchor_kind, status from app.comments where id = $1")
            .bind(w.sent)
            .fetch_one(&worker)
            .await
            .unwrap();
    assert_eq!(anchor, ("whole".to_string(), "open".to_string()));
    assert_state(
        sqlx::query_scalar::<_, String>("select body from app.comments where id = $1")
            .bind(w.sent)
            .fetch_one(&worker)
            .await,
        "42501",
        "the worker never reads the words",
    );
    let n: i64 = sqlx::query_scalar("select count(*) from app.comment_snapshots")
        .fetch_one(&worker)
        .await
        .unwrap();
    assert_eq!(n, 1);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn app_can_enqueue_comment_snapshot(pool: PgPool) {
    let w = world(pool).await;
    let id = Uuid::now_v7();
    let got: Uuid = with_user(&w.db.app, w.riya, async |c| {
        sqlx::query_scalar(
            "select app.job_enqueue($1, $2, 'comment_snapshot', $3, $4, 100::smallint, now(), 4, now())",
        )
        .bind(id)
        .bind(w.s.id.as_uuid())
        .bind(serde_json::json!({ "comment_id": w.sent }))
        .bind(format!("snapshot:{}", w.sent))
        .fetch_one(c)
        .await
    })
    .await
    .unwrap();
    assert_eq!(got, id, "the client's send enqueues the snapshot job");
    let kind: String = sqlx::query_scalar("select kind from app.jobs where id = $1")
        .bind(id)
        .fetch_one(&w.db.admin)
        .await
        .unwrap();
    assert_eq!(kind, "comment_snapshot");
    // The worker may enqueue snapshot and poster jobs itself (replays).
    let worker = w.db.worker_pool().await.unwrap();
    sqlx::query(
        "insert into app.jobs (studio_id, kind, idempotency_key, run_after, max_attempts) \
         values ($1, 'render_model_poster', 'poster:x:1', now(), 4)",
    )
    .bind(w.s.id.as_uuid())
    .execute(&worker)
    .await
    .unwrap();
    let _ = (w.item2, w.v3);
}
