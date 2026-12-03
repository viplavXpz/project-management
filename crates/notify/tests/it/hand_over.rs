//! The team runs itself, slice 2: what is said about feedback that assigned itself and about work
//! passed on.

use crate::common::*;
use chrono::{DateTime, Duration, Utc};
use domain::ids::UserId;
use serde_json::json;
use sqlx::PgPool;
use uuid::Uuid;

/// Riya's send of `comments`, as the database leaves it: the round's audit row, and what
/// `app.auto_assign_round` does in her transaction.
async fn send(w: &World, round: Uuid, comments: &[Uuid], action: &str, at: DateTime<Utc>) {
    audit(
        w,
        w.riya,
        action,
        "round",
        round,
        json!({
            "project": w.project, "milestone": w.milestone, "version": w.version, "number": 1,
            "extra": false, "comments": comments, "comment_count": comments.len(),
            "recorded": false,
        }),
        at,
    )
    .await;
    db::tx::with_user(&w.db.app, w.riya, async |c| {
        db::review_core::allowing_review_write_for_tests(c, async |c| {
            sqlx::query_scalar::<_, i32>("select app.auto_assign_round($1, $2)")
                .bind(round)
                .bind(at)
                .fetch_one(c)
                .await
        })
        .await
    })
    .await
    .unwrap();
}

async fn colleague(w: &World, name: &str, email: &str) -> UserId {
    let role: Uuid =
        sqlx::query_scalar("select role_id from app.studio_memberships where user_id = $1")
            .bind(w.artist.as_uuid())
            .fetch_one(&w.db.admin)
            .await
            .unwrap();
    let user =
        w.s.staff(name, email, domain::ids::RoleId(role))
            .await
            .unwrap();
    w.s.assign(w.project, user).await.unwrap();
    user
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_round_that_assigned_itself_is_said_once(pool: PgPool) {
    let w = world(pool).await;
    let round = w.s.round(w.version, 1, w.riya, false, None).await.unwrap();
    let mut cs = vec![];
    for n in 1..=5 {
        cs.push(sent_comment(&w, round, n).await);
    }
    send(&w, round, &cs, "round.sent", t0()).await;
    fanout(&w, t0()).await;

    let all = notices(&w).await;
    let mine = notices_of(&all, w.artist);
    assert_eq!(mine.len(), 1, "{mine:?}");
    assert_eq!(mine[0].2, "assigned_to_you");
    assert_eq!(mine[0].3, "Kestrel film: 5 changes are yours");
    assert_eq!(mine[0].5, "/my-work");
    let s = sends(&w).await;
    for channel in ["email", "whatsapp"] {
        let one = of(&s, w.artist, channel);
        assert_eq!(one.len(), 1, "{channel}");
        assert_eq!(one[0].batch_count, 5);
    }
    // Nothing to do for who gives out work: in the app only.
    for user in [w.lead, w.admin] {
        let n = notices_of(&all, user);
        assert_eq!(n.len(), 1);
        assert_eq!(n[0].3, "Kestrel film: round 1 arrived on Lighting V3");
        assert_eq!(n[0].4, "5 changes from Riya Rao. With Arjun Artist.");
        assert!(of(&s, user, "email").is_empty() && of(&s, user, "whatsapp").is_empty());
    }
    assert_eq!((all.len(), s.len()), (3, 2));

    // A late comment a minute later joins the same message.
    let late = sent_comment(&w, round, 6).await;
    send(&w, round, &[late], "round.added", mins(1)).await;
    fanout(&w, mins(1)).await;
    let s = sends(&w).await;
    let one = of(&s, w.artist, "email");
    assert_eq!((one.len(), one[0].batch_count), (1, 6));
    deliver(&w, mins(10)).await;
    let sent = w.email.sent();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].subject, "Kestrel film: 6 changes are yours");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn one_comment_without_a_holder_is_the_leads_business(pool: PgPool) {
    let w = world(pool).await;
    // Two people on the milestone and a Lead's file: only the second send has an uploader.
    let mia = colleague(&w, "Mia Moss", "mia@xperie.nz").await;
    sqlx::query(
        "insert into app.milestone_assignees (studio_id, project_id, milestone_id, user_id) \
         values ($1, $2, $3, $4)",
    )
    .bind(w.s.id.as_uuid())
    .bind(w.project.as_uuid())
    .bind(w.milestone.as_uuid())
    .bind(mia.as_uuid())
    .execute(&w.db.admin)
    .await
    .unwrap();
    let round = w.s.round(w.version, 1, w.riya, false, None).await.unwrap();
    let a = sent_comment(&w, round, 1).await;
    send(&w, round, &[a], "round.sent", t0()).await;
    fanout(&w, t0()).await;
    let s = sends(&w).await;
    for user in [w.lead, w.admin, w.artist, mia] {
        let n = notices_of(&notices(&w).await, user);
        assert_eq!(n.len(), 1);
        assert_eq!(n[0].2, "feedback_arrived");
        assert_eq!(of(&s, user, "email").len(), 1, "as before");
    }
    assert_eq!(of(&s, w.lead, "whatsapp").len(), 1);

    // The uploader gets the next one; the other person on the milestone hears as before.
    sqlx::query("update app.files set uploaded_by = $1")
        .bind(w.artist.as_uuid())
        .execute(&w.db.admin)
        .await
        .unwrap();
    let b = sent_comment(&w, round, 2).await;
    send(&w, round, &[b], "round.added", mins(60)).await;
    fanout(&w, mins(60)).await;
    let s = sends(&w).await;
    assert_eq!(of(&s, w.lead, "email").len(), 1, "in the app only");
    assert_eq!(of(&s, mia, "email").len(), 2);
    let n = notices_of(&notices(&w).await, w.artist);
    assert_eq!(n.len(), 2);
    assert_eq!(n[1].2, "assigned_to_you");
    // Both were still without a holder: he gets the first one too.
    assert_eq!(n[1].3, "Kestrel film: 2 changes are yours");
}

/// Given away before the message went: only what is still theirs is counted.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_comment_given_away_is_not_counted(pool: PgPool) {
    let w = world(pool).await;
    let round = w.s.round(w.version, 1, w.riya, false, None).await.unwrap();
    let a = sent_comment(&w, round, 1).await;
    let b = sent_comment(&w, round, 2).await;
    send(&w, round, &[a, b], "round.sent", t0()).await;
    fanout(&w, t0()).await;
    sqlx::query("update app.comment_assignments set assignee_id = $1, auto = false, assigned_by = $1 where comment_id = $2")
        .bind(w.lead.as_uuid())
        .bind(a)
        .execute(&w.db.admin)
        .await
        .unwrap();
    deliver(&w, t0() + Duration::minutes(10)).await;
    let sent = w.email.sent();
    assert_eq!(sent.len(), 1);
    assert_eq!(
        sent[0].subject,
        "Kestrel film: change #2 on Lighting is yours"
    );
}
