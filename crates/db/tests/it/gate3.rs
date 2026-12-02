//! Plan 3 gate review, request side, at the database: the retried complete keeps its session
//! (B-4), the narrow media lock (S-3), deleted slots (P-1) and the version numbers (B-7).

use chrono::Duration;
use db::tx::with_user;
use db::uploads::{self, NewUpload};
use db::versions::{self, Outcome};
use domain::ids::{FileId, UploadId};
use domain::media::{FilePurpose, VersionKind};
use sqlx::PgPool;

use crate::versions::{now, run, world};

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_retried_complete_refreshes_completing_since(pool: PgPool) {
    let w = world(pool).await;
    let (lead, p1) = (w.lead, w.p1);
    let ids = (UploadId::new(), FileId::new());
    let u = NewUpload {
        purpose: FilePurpose::Review,
        filename: "a.mp4",
        size: 10,
        note: None,
        target: None,
    };
    let Outcome::Done(row) = run(&w, lead, async |c| {
        uploads::begin(c, p1, lead, &u, "s3", ids, now()).await
    })
    .await
    else {
        panic!("begin");
    };
    let id = row.id;
    for at in [now(), now() + Duration::minutes(9)] {
        let out = run(&w, lead, async |c| {
            uploads::mark_completing(c, id, at).await
        })
        .await;
        assert!(
            matches!(out, Outcome::Done(ref r) if r.status == "completing"),
            "{out:?}"
        );
        let since: chrono::DateTime<chrono::Utc> =
            sqlx::query_scalar("select completing_since from app.upload_sessions where id = $1")
                .bind(id.as_uuid())
                .fetch_one(&w.db.admin)
                .await
                .unwrap();
        assert_eq!(since, at);
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_media_lock_admits_only_visible_projects_and_opens_no_window(pool: PgPool) {
    let w = world(pool).await;
    let (riya, p1, p2) = (w.riya, w.p1, w.p2);
    let (mine, other, window): (Option<bool>, Option<bool>, Option<String>) =
        with_user(&w.db.app, riya, async |c| {
            let mine = sqlx::query_scalar("select archived from app.lock_media_project($1)")
                .bind(p1.as_uuid())
                .fetch_optional(&mut *c)
                .await?;
            let other = sqlx::query_scalar("select archived from app.lock_media_project($1)")
                .bind(p2.as_uuid())
                .fetch_optional(&mut *c)
                .await?;
            let window = sqlx::query_scalar("select current_setting('app.agreed_change', true)")
                .fetch_one(&mut *c)
                .await?;
            Ok::<_, sqlx::Error>((mine, other, window))
        })
        .await
        .unwrap();
    assert_eq!(mine, Some(false));
    assert_eq!(other, None);
    assert!(window.as_deref().unwrap_or("").is_empty(), "{window:?}");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn numbers_count_deleted_versions_and_deleted_slots_take_no_items(pool: PgPool) {
    let w = world(pool).await;
    let (lead, p1, m) = (w.lead, w.p1, w.m_review);
    let create = async || -> versions::VersionRow {
        let Outcome::Done(id) = run(&w, lead, async |c| {
            versions::create(c, p1, m, VersionKind::Review, None, lead, now()).await
        })
        .await
        else {
            panic!("create");
        };
        run(&w, lead, async |c| versions::get_studio(c, p1, id).await)
            .await
            .unwrap()
    };
    let v1 = create().await;
    let out = run(&w, lead, async |c| {
        versions::delete(c, p1, v1.id, lead, now()).await
    })
    .await;
    assert_eq!(out, Outcome::Done(()));
    let v2 = create().await;
    assert_eq!(v2.number, 2, "a deleted version keeps its number");

    // A soft-deleted slot cannot take an item, even written past the application's checks.
    let slot = w.s.slot(m, 0, "Hero", lead).await.unwrap();
    let file = crate::versions::ready_file(&w, p1, "review", "a.mp4").await;
    sqlx::query("update app.slots set deleted_at = now(), deleted_by = created_by where id = $1")
        .bind(slot)
        .execute(&w.db.admin)
        .await
        .unwrap();
    let err = sqlx::query(
        "insert into app.version_items (studio_id, project_id, version_id, slot_id, file_id, position) \
         select v.studio_id, v.project_id, v.id, $2, $3, 0 from app.versions v where v.id = $1",
    )
    .bind(v2.id.as_uuid())
    .bind(slot)
    .bind(file.as_uuid())
    .execute(&w.db.admin)
    .await
    .unwrap_err();
    assert!(err.to_string().contains("slot_not_found"), "{err}");
}
