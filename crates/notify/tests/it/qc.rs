//! QC by a colleague (the team runs itself, slice 3): the checker and who asked hear it, nobody else.

use crate::common::*;
use chrono::{DateTime, Duration, Utc};
use db::qc::{Powers, answer, ask, withdraw};
use db::testing::{NewFile, NewVersion};
use db::versions::{FileRef, ItemInput, Outcome, put_item};
use domain::ids::{FileId, QcRequestId, SlotId, UserId, VersionId};
use sqlx::PgPool;
use uuid::Uuid;

const ALL: Powers = Powers {
    upload: true,
    share: true,
};

fn at(s: i64) -> DateTime<Utc> {
    t0() + Duration::seconds(s)
}

/// Lighting, Draft 5: Arjun's.
async fn draft(w: &World) -> VersionId {
    let file =
        w.s.file(NewFile::ready(w.project, "review", "five.mp4", w.artist))
            .await
            .unwrap();
    let v =
        w.s.version(NewVersion {
            items: &[(w.slot, file)],
            ..NewVersion::internal(w.milestone, 5, w.artist)
        })
        .await
        .unwrap();
    VersionId(v)
}

async fn asked(w: &World, v: VersionId, checker: UserId, when: DateTime<Utc>) -> QcRequestId {
    let out = db::tx::with_user(&w.db.app, w.artist, async |c| {
        let look = Some("The label");
        ask(c, w.project, v, checker, look, w.artist, ALL, when).await
    })
    .await
    .unwrap();
    match out {
        Outcome::Done(q) => q.id,
        other => panic!("{other:?}"),
    }
}

async fn answered(w: &World, v: VersionId, q: QcRequestId, by: UserId, when: DateTime<Utc>) {
    let out = db::tx::with_user(&w.db.app, by, async |c| {
        answer(c, w.project, v, q, true, by, when).await
    })
    .await
    .unwrap();
    assert!(matches!(out, Outcome::Done(_)), "{out:?}");
}

async fn replaced(w: &World, v: VersionId, name: &str, when: DateTime<Utc>) {
    let f: Uuid =
        w.s.file(NewFile::ready(w.project, "review", name, w.artist))
            .await
            .unwrap();
    let out = db::tx::with_user(&w.db.app, w.artist, async |c| {
        let item = ItemInput {
            slot: SlotId(w.slot),
            file: FileRef::Uploaded(FileId(f)),
        };
        put_item(c, w.project, v, item, w.artist, when).await
    })
    .await
    .unwrap();
    assert_eq!(out, Outcome::Done(()));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_checker_and_the_asker_hear_and_nobody_else(pool: PgPool) {
    let w = world(pool).await;
    let v = draft(&w).await;
    let q = asked(&w, v, w.admin, at(0)).await;
    assert_eq!(fanout(&w, at(29)).await.claimed, 0, "30 seconds to undo");
    fanout(&w, at(30)).await;
    let all = notices(&w).await;
    assert_eq!(all.len(), 1, "{all:?}");
    let n = &notices_of(&all, w.admin)[0];
    assert_eq!(n.2, "qc_requested");
    assert_eq!(
        n.3,
        "Kestrel film: Arjun Artist asks you to check Lighting, Draft 5"
    );
    assert_eq!(n.4, "Look at: The label");
    assert_eq!(n.5, format!("/projects/{}/versions/{v}", w.project));
    let s = sends(&w).await;
    assert_eq!(s.len(), 2, "{s:?}");
    for channel in ["email", "whatsapp"] {
        assert_eq!(of(&s, w.admin, channel).len(), 1, "{channel}");
    }
    deliver(&w, at(31)).await;
    let sent = w.wa.messages();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].template, "xp_qc_request");

    answered(&w, v, q, w.admin, at(600)).await;
    fanout(&w, at(600)).await;
    let all = notices(&w).await;
    assert_eq!(all.len(), 2, "{all:?}");
    let n = &notices_of(&all, w.artist)[0];
    assert_eq!(n.2, "qc_answered");
    assert_eq!(n.3, "Kestrel film: Lighting, Draft 5 passed by Ada Admin");
    let s = sends(&w).await;
    assert_eq!(of(&s, w.artist, "email").len(), 1);
    assert_eq!(of(&s, w.artist, "whatsapp").len(), 1);

    // The files change after it: the checker reads it in the app, the asker did it.
    replaced(&w, v, "six.mp4", at(1200)).await;
    fanout(&w, at(1200)).await;
    let all = notices(&w).await;
    assert_eq!(all.len(), 3, "{all:?}");
    let n = &notices_of(&all, w.admin)[1];
    assert_eq!(n.2, "qc_ended");
    assert_eq!(
        n.3,
        "Kestrel film: Lighting, Draft 5 changed after you passed it"
    );
    assert_eq!(sends(&w).await.len(), 4, "in the app only");
    for user in [w.lead, w.riya, w.lou, w.viewer] {
        assert!(notices_of(&all, user).is_empty());
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_request_that_ended_at_once_tells_nobody(pool: PgPool) {
    let w = world(pool).await;
    let v = draft(&w).await;
    // Taken back within the 30 seconds.
    let q = asked(&w, v, w.admin, at(0)).await;
    db::tx::with_user(&w.db.app, w.artist, async |c| {
        withdraw(c, w.project, v, q, w.artist, ALL, at(10)).await
    })
    .await
    .unwrap();
    // Asked again, and the file replaced at once.
    asked(&w, v, w.admin, at(100)).await;
    replaced(&w, v, "six.mp4", at(110)).await;
    for s in [10, 30, 110, 200] {
        fanout(&w, at(s)).await;
    }
    assert!(notices(&w).await.is_empty(), "{:?}", notices(&w).await);
    assert!(sends(&w).await.is_empty());

    // Told in the app, and replaced before the messages went: they stay, and what is no longer true
    // leaves the bell (QA-4). What is left says so.
    asked(&w, v, w.admin, at(300)).await;
    fanout(&w, at(330)).await;
    replaced(&w, v, "seven.mp4", at(340)).await;
    fanout(&w, at(340)).await;
    deliver(&w, at(341)).await;
    assert!(w.email.sent().is_empty() && w.wa.sent().is_empty());
    let hers = notices_of(&notices(&w).await, w.admin);
    assert_eq!(hers.len(), 1, "{hers:?}");
    assert_eq!(
        hers[0].3,
        "Kestrel film: Lighting, Draft 5 no longer waits for your check"
    );
}

/// Taken back by a person after the checker was told: they read it in the app, and only there. Not
/// the one who took it back, nor a checker who was taken off the project since.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_checker_who_was_told_hears_of_a_withdrawal(pool: PgPool) {
    let w = world(pool).await;
    let v = draft(&w).await;
    let q = asked(&w, v, w.admin, at(0)).await;
    fanout(&w, at(30)).await;
    let before = sends(&w).await.len();
    db::tx::with_user(&w.db.app, w.artist, async |c| {
        withdraw(c, w.project, v, q, w.artist, ALL, at(600)).await
    })
    .await
    .unwrap();
    fanout(&w, at(600)).await;
    let all = notices(&w).await;
    let n = notices_of(&all, w.admin).pop().unwrap();
    assert_eq!(
        (n.2.as_str(), n.3.as_str(), n.5.as_str()),
        (
            "qc_ended",
            "Kestrel film: Lighting, Draft 5 no longer waits for your check",
            "/my-work"
        )
    );
    assert!(notices_of(&all, w.artist).is_empty());
    assert_eq!(sends(&w).await.len(), before, "in the app only");
}

/// A checker who passed a draft and was taken off the project since is not told what happens there.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_former_checker_hears_nothing_more(pool: PgPool) {
    let w = world(pool).await;
    let v = draft(&w).await;
    let role: Uuid = sqlx::query_scalar("select id from app.roles where name = 'Artist'")
        .fetch_one(&w.db.admin)
        .await
        .unwrap();
    let mia =
        w.s.staff("Mia Moss", "mia@xperie.nz", domain::ids::RoleId(role))
            .await
            .unwrap();
    w.s.assign(w.project, mia).await.unwrap();
    let q = asked(&w, v, mia, at(0)).await;
    fanout(&w, at(30)).await;
    answered(&w, v, q, mia, at(600)).await;
    fanout(&w, at(600)).await;
    sqlx::query("update app.project_members set status = 'removed' where user_id = $1")
        .bind(mia.as_uuid())
        .execute(&w.db.admin)
        .await
        .unwrap();
    replaced(&w, v, "six.mp4", at(1200)).await;
    fanout(&w, at(1200)).await;
    let hers = notices_of(&notices(&w).await, mia);
    assert_eq!(hers.len(), 1, "{hers:?}");
    assert_eq!(hers[0].2, "qc_requested");
}

/// A guest whose access ended with the request still reads why.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_guest_hears_that_it_ended(pool: PgPool) {
    let w = world(pool).await;
    let v = draft(&w).await;
    let role: Uuid = sqlx::query_scalar("select id from app.roles where name = 'Artist'")
        .fetch_one(&w.db.admin)
        .await
        .unwrap();
    for cap in ["project.view", "version.view_internal", "comment.create"] {
        sqlx::query(
            "insert into app.role_capabilities (role_id, studio_id, cap_key) values ($1, $2, $3) \
             on conflict do nothing",
        )
        .bind(role)
        .bind(w.s.id.as_uuid())
        .bind(cap)
        .execute(&w.db.admin)
        .await
        .unwrap();
    }
    let mia =
        w.s.staff("Mia Moss", "mia@xperie.nz", domain::ids::RoleId(role))
            .await
            .unwrap();
    asked(&w, v, mia, at(0)).await;
    fanout(&w, at(30)).await;
    replaced(&w, v, "six.mp4", at(600)).await;
    fanout(&w, at(600)).await;
    let hers = notices_of(&notices(&w).await, mia);
    assert_eq!(hers.len(), 2, "{hers:?}");
    assert_eq!(
        (hers[1].2.as_str(), hers[1].5.as_str()),
        ("qc_ended", "/my-work")
    );
}

/// A freelancer's last day went by: the morning scan ends the request and who asked hears it.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_asker_hears_that_the_checker_left(pool: PgPool) {
    let w = world(pool).await;
    let v = draft(&w).await;
    asked(&w, v, w.lead, at(0)).await;
    fanout(&w, at(30)).await;
    let before = notices(&w).await.len();
    // Reaching the project no more, as a role change or a last day leaves it.
    sqlx::query(
        "update app.studio_memberships set is_freelancer = true, access_ends_on = '2026-12-01' \
         where user_id = $1",
    )
    .bind(w.lead.as_uuid())
    .execute(&w.db.admin)
    .await
    .unwrap();
    let morning = t0() + Duration::days(2);
    notify::access::scan(&w.notifier, morning).await.unwrap();
    notify::access::scan(&w.notifier, morning).await.unwrap();
    fanout(&w, morning).await;
    let all = notices(&w).await;
    assert_eq!(all.len(), before + 1, "{all:?}");
    let n = notices_of(&all, w.artist).pop().unwrap();
    assert_eq!(n.2, "qc_ended");
    assert_eq!(
        n.3,
        "Kestrel film: Lena Lead can no longer check Lighting, Draft 5"
    );
}
