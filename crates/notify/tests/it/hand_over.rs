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

/// A Lead who may not see names on the screens does not read who got the round.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_round_went_to_a_colleague_without_names(pool: PgPool) {
    let w = world(pool).await;
    sqlx::query("delete from app.role_capabilities where cap_key = 'people.view_artist_names'")
        .execute(&w.db.admin)
        .await
        .unwrap();
    let round = w.s.round(w.version, 1, w.riya, false, None).await.unwrap();
    let c = sent_comment(&w, round, 1).await;
    send(&w, round, &[c], "round.sent", t0()).await;
    fanout(&w, t0()).await;
    let all = notices(&w).await;
    assert_eq!(
        notices_of(&all, w.lead)[0].4,
        "1 change from Riya Rao. It went to a colleague."
    );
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
        assert_eq!(
            n[0].4,
            "5 changes from Riya Rao. They went to Arjun Artist."
        );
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
    // One line for a Lead per send, never a second one about the assignment, and nothing outside
    // the app.
    let all = notices(&w).await;
    for user in [w.lead, w.admin] {
        let n = notices_of(&all, user);
        assert_eq!(n.len(), 2);
        assert!(n.iter().all(|x| x.2 == "feedback_arrived"));
        assert_eq!(
            n[1].4,
            "1 more change from Riya Rao. It went to Arjun Artist."
        );
    }
    assert!(s.iter().all(|x| x.user == w.artist));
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

/// Arjun's hand-over of `comments`, as `db::hand_over` writes it.
async fn pass_on(
    w: &World,
    by: UserId,
    comments: &[Uuid],
    (from, to): (UserId, UserId),
    at: DateTime<Utc>,
) {
    for c in comments {
        sqlx::query(
            "insert into app.comment_assignments \
             (comment_id, studio_id, project_id, assignee_id, assigned_by, assigned_at) \
             values ($1, $2, $3, $4, $5, $6) \
             on conflict (comment_id) do update set assignee_id = excluded.assignee_id",
        )
        .bind(c)
        .bind(w.s.id.as_uuid())
        .bind(w.project.as_uuid())
        .bind(to.as_uuid())
        .bind(by.as_uuid())
        .bind(at)
        .execute(&w.db.admin)
        .await
        .unwrap();
        audit(
            w,
            by,
            "comment.assigned",
            "comment",
            *c,
            json!({ "project": w.project, "before": { "assignee": from },
                    "after": { "assignee": to }, "passed_on": true }),
            at,
        )
        .await;
    }
    audit(
        w,
        by,
        "comments.handed_over",
        "comment",
        comments[0],
        json!({ "project": w.project, "comments": comments, "before": { "assignees": [from] },
                "after": { "assignee": to }, "reason": "Out on Friday" }),
        at,
    )
    .await;
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn passed_on_is_said_to_the_new_holder_and_quietly_to_the_lead(pool: PgPool) {
    let w = world(pool).await;
    let mia = colleague(&w, "Mia Moss", "mia@xperie.nz").await;
    let round = w.s.round(w.version, 1, w.riya, false, None).await.unwrap();
    let cs = [
        sent_comment(&w, round, 1).await,
        sent_comment(&w, round, 2).await,
    ];
    pass_on(&w, w.artist, &cs, (w.artist, mia), t0()).await;
    assert_eq!(fanout(&w, t0() + Duration::seconds(29)).await.claimed, 0);
    fanout(&w, t0() + Duration::seconds(30)).await;
    let all = notices(&w).await;
    let s = sends(&w).await;
    assert!(notices_of(&all, w.artist).is_empty(), "the old holder");
    let hers = notices_of(&all, mia);
    assert_eq!(hers.len(), 1, "one for all of them: {hers:?}");
    assert_eq!(hers[0].2, "assigned_to_you");
    assert_eq!(hers[0].3, "Kestrel film: 2 changes are yours");
    let why = "Arjun Artist passed this on to you: “Out on Friday”";
    assert_eq!(hers[0].4, why);
    assert_eq!(of(&s, mia, "email").len(), 1);
    for user in [w.lead, w.admin] {
        let n = notices_of(&all, user);
        assert_eq!(n.len(), 1);
        assert_eq!(n[0].2, "handed_over");
        assert_eq!(n[0].3, "2 comments on Kestrel film went to Mia Moss");
        assert_eq!(
            n[0].4,
            "Lighting. Arjun Artist passed them on: “Out on Friday”"
        );
    }
    // The app alone for a Lead; nobody at the client hears anything.
    assert!(s.iter().all(|x| x.user == mia), "{s:?}");
    assert_eq!(all.len(), hers.len() + 2);
    // One more with another hand-over joins the same email; both reasons are said.
    let late = sent_comment(&w, round, 3).await;
    pass_on(&w, w.lead, &[late], (w.artist, mia), mins(2)).await;
    fanout(&w, mins(3)).await;
    deliver(&w, mins(10)).await;
    let sent = w.email.sent();
    let hers: Vec<_> = sent.iter().filter(|m| m.to == "mia@xperie.nz").collect();
    assert_eq!(hers.len(), 1);
    assert_eq!(hers[0].subject, "Kestrel film: 3 changes are yours");
    assert!(hers[0].text.contains(why), "{}", hers[0].text);
    assert!(hers[0].text.contains("Lena Lead passed this on to you"));
}

/// Part of it comes back within 30 seconds: both messages count the rest.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_hand_over_undone_in_part_says_the_rest(pool: PgPool) {
    let w = world(pool).await;
    let mia = colleague(&w, "Mia Moss", "mia@xperie.nz").await;
    let round = w.s.round(w.version, 1, w.riya, false, None).await.unwrap();
    let cs = [
        sent_comment(&w, round, 1).await,
        sent_comment(&w, round, 2).await,
    ];
    let at = |s| t0() + Duration::seconds(s);
    pass_on(&w, w.artist, &cs, (w.artist, mia), at(0)).await;
    pass_on(&w, w.artist, &cs[..1], (mia, w.artist), at(20)).await;
    fanout(&w, at(60)).await;
    let all = notices(&w).await;
    let hers = notices_of(&all, mia);
    assert_eq!(hers.len(), 1);
    assert_eq!(hers[0].3, "Kestrel film: change #2 on Lighting is yours");
    let lead = notices_of(&all, w.lead);
    assert_eq!(lead.len(), 1, "{lead:?}");
    assert_eq!(lead[0].3, "1 comment on Kestrel film went to Mia Moss");
    assert!(notices_of(&all, w.artist).is_empty());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_undone_hand_over_tells_nobody(pool: PgPool) {
    let w = world(pool).await;
    let mia = colleague(&w, "Mia Moss", "mia@xperie.nz").await;
    let round = w.s.round(w.version, 1, w.riya, false, None).await.unwrap();
    let cs = [
        sent_comment(&w, round, 1).await,
        sent_comment(&w, round, 2).await,
    ];
    let at = |s| t0() + Duration::seconds(s);
    pass_on(&w, w.artist, &cs, (w.artist, mia), at(0)).await;
    pass_on(&w, w.artist, &cs, (mia, w.artist), at(20)).await;
    fanout(&w, at(30)).await;
    fanout(&w, at(120)).await;
    assert!(notices(&w).await.is_empty(), "{:?}", notices(&w).await);
    assert!(sends(&w).await.is_empty());
}

/// Work that came back to who passed it on, later than an Undo tells nobody: a Lead is not told
/// that somebody passed something on to themself.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn taken_back_is_no_news_for_the_lead(pool: PgPool) {
    let w = world(pool).await;
    let mia = colleague(&w, "Mia Moss", "mia@xperie.nz").await;
    let round = w.s.round(w.version, 1, w.riya, false, None).await.unwrap();
    let cs = [sent_comment(&w, round, 1).await];
    pass_on(&w, w.artist, &cs, (mia, w.artist), t0()).await;
    fanout(&w, mins(1)).await;
    assert!(notices(&w).await.is_empty(), "{:?}", notices(&w).await);
}

/// Who may not see names on the screens reads none in a message either.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn names_only_for_who_may_see_them(pool: PgPool) {
    let w = world(pool).await;
    let mia = colleague(&w, "Mia Moss", "mia@xperie.nz").await;
    sqlx::query("delete from app.role_capabilities where cap_key = 'people.view_artist_names'")
        .execute(&w.db.admin)
        .await
        .unwrap();
    let round = w.s.round(w.version, 1, w.riya, false, None).await.unwrap();
    let cs = [sent_comment(&w, round, 1).await];
    pass_on(&w, w.artist, &cs, (w.artist, mia), t0()).await;
    fanout(&w, mins(1)).await;
    let all = notices(&w).await;
    let hers = notices_of(&all, mia);
    assert_eq!(hers[0].4, "Studio passed this on to you: “Out on Friday”");
    let lead = notices_of(&all, w.lead);
    assert_eq!(lead[0].3, "1 comment on Kestrel film went to a colleague");
    assert_eq!(lead[0].4, "Lighting. Studio passed it on: “Out on Friday”");
}

/// Somebody is erased while a message with a reason about them is with the provider, and the
/// provider fails: nothing of it is tried again.
struct ErasesFirst {
    admin: PgPool,
    user: UserId,
}

#[async_trait::async_trait]
impl providers::EmailSender for ErasesFirst {
    async fn send(
        &self,
        _: providers::EmailMessage,
    ) -> providers::Result<providers::ProviderMessageId> {
        sqlx::query("select app.notify_forget_core($1, $2)")
            .bind(self.user.as_uuid())
            .bind(t0())
            .execute(&self.admin)
            .await
            .unwrap();
        Err(providers::ProviderError::Unavailable("down".into()))
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_erasure_during_the_sending_is_not_undone_by_a_retry(pool: PgPool) {
    let w = world(pool).await;
    let mia = colleague(&w, "Mia Moss", "mia@xperie.nz").await;
    let round = w.s.round(w.version, 1, w.riya, false, None).await.unwrap();
    let cs = [sent_comment(&w, round, 1).await];
    let copies = async || -> i64 {
        sqlx::query_scalar(
            "select count(*) from app.notify_sends \
             where coalesce(payload::text, '') || batch_items::text like '%Out on Friday%'",
        )
        .fetch_one(&w.db.admin)
        .await
        .unwrap()
    };
    pass_on(&w, w.artist, &cs, (w.artist, mia), t0()).await;
    fanout(&w, mins(1)).await;
    assert!(copies().await > 0);
    let mut senders = w.senders.clone();
    senders.email = std::sync::Arc::new(ErasesFirst {
        admin: w.db.admin.clone(),
        user: w.artist,
    });
    notify::deliver::deliver_once(&w.notifier, &senders, &w.cfg, mins(10), 20)
        .await
        .unwrap();
    assert_eq!(copies().await, 0);
    let (status, why): (String, Option<String>) = sqlx::query_as(
        "select status, cancel_reason from app.notify_sends where channel = 'email'",
    )
    .fetch_one(&w.db.admin)
    .await
    .unwrap();
    assert_eq!(
        (status.as_str(), why.as_deref()),
        ("cancelled", Some("privacy"))
    );
    // The notice says that something was removed; it is not taken away.
    assert_eq!(notices_of(&notices(&w).await, mia).len(), 1);

    // The notifier died while it was sending: the next one does not send it either.
    let cs = [sent_comment(&w, round, 2).await];
    pass_on(&w, w.lead, &cs, (w.artist, mia), mins(20)).await;
    fanout(&w, mins(21)).await;
    let claimed = notify::deliver::claim_sends(&w.notifier, mins(30), 20)
        .await
        .unwrap();
    assert_eq!(claimed.len(), 1);
    sqlx::query("select app.notify_forget_core($1, $2)")
        .bind(w.lead.as_uuid())
        .bind(t0())
        .execute(&w.db.admin)
        .await
        .unwrap();
    assert_eq!(copies().await, 0);
    deliver(&w, mins(120)).await;
    assert!(w.email.sent().is_empty());
}
