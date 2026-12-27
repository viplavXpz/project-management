//! S1: the fan-out. Outbox rows become in-app notices and sends, per person and channel, with
//! preferences, quiet hours and batching applied; once, whatever crashes or races happen.

use crate::common::*;
use chrono::{Duration, TimeZone, Utc};
use db::testing::MemberStatus;
use domain::ids::UserId;
use notify::fanout::fanout_once;
use notify::outbox;
use serde_json::json;
use sqlx::PgPool;
use uuid::Uuid;

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn review_ready_reaches_senders_and_approvers(pool: PgPool) {
    let w = world(pool).await;
    share(&w, t0()).await;
    let r = fanout(&w, t0()).await;
    assert_eq!(r.claimed, 1);

    let all = notices(&w).await;
    // Riya and Lou can send and approve; the viewer can do neither; the studio hears nothing.
    let to: Vec<Uuid> = all.iter().map(|n| n.1).collect();
    assert!(to.contains(&w.riya.as_uuid()) && to.contains(&w.lou.as_uuid()));
    assert_eq!(all.len(), 2, "{all:?}");
    let riya = &notices_of(&all, w.riya)[0];
    assert_eq!(riya.2, "review_ready");
    // UX review 11.6: "Version 3" and the two answers, as the portal says them.
    assert_eq!(riya.3, "Kestrel film: Lighting, Version 3 is ready for you");
    assert_eq!(
        riya.4,
        "Have a look, then approve it or send your changes by Fri 4 Dec.\nIf you approve it, we move on to the next step. If you send changes, we make them and show you a new version; sending uses one of your feedback rounds."
    );
    assert_eq!(
        riya.5,
        format!("/projects/{}/versions/{}", w.project, w.version)
    );

    let s = sends(&w).await;
    for user in [w.riya, w.lou] {
        let email = of(&s, user, "email");
        let wa = of(&s, user, "whatsapp");
        assert_eq!(email.len(), 1);
        assert_eq!(wa.len(), 1);
        assert_eq!(email[0].status, "queued");
        assert_eq!(wa[0].status, "queued");
        assert_eq!(email[0].send_after, t0());
    }
    assert_eq!(s.len(), 4);
    assert_eq!(
        outbox_status(&w).await,
        vec![("version.shared".into(), "done".into())]
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn reshare_is_announced_once(pool: PgPool) {
    let w = world(pool).await;
    share(&w, t0()).await;
    fanout(&w, t0()).await;
    // Unshared and shared again: the same version is not announced twice (dedupe shared:{v}).
    share(&w, mins(30)).await;
    fanout(&w, mins(30)).await;
    assert_eq!(notices(&w).await.len(), 2);
    assert_eq!(sends(&w).await.len(), 4);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn feedback_arrived_once_per_round(pool: PgPool) {
    let w = world(pool).await;
    let round = w.s.round(w.version, 1, w.riya, false, None).await.unwrap();
    let mut comments = vec![];
    for n in 1..=9 {
        comments.push(sent_comment(&w, round, n).await);
    }
    let data = json!({
        "project": w.project, "milestone": w.milestone, "version": w.version,
        "number": 1, "extra": false, "comments": comments, "comment_count": 9,
        "recorded": false,
    });
    audit(&w, w.riya, "round.sent", "round", round, data.clone(), t0()).await;
    // A repeated audit row of the same round changes nothing (one message per round).
    audit(&w, w.riya, "round.sent", "round", round, data, t0()).await;
    fanout(&w, t0()).await;

    let all = notices(&w).await;
    // Comment assigners (Admin, Lead) and the milestone's people (the Artist).
    for user in [w.admin, w.lead, w.artist] {
        let mine = notices_of(&all, user);
        assert_eq!(mine.len(), 1, "{user:?}");
        assert_eq!(mine[0].3, "Kestrel film: round 1 arrived on Lighting V3");
        assert_eq!(mine[0].4, "9 changes from Riya Rao.");
    }
    assert_eq!(all.len(), 3);
    let s = sends(&w).await;
    for user in [w.admin, w.lead, w.artist] {
        assert_eq!(of(&s, user, "email").len(), 1);
        assert_eq!(of(&s, user, "whatsapp").len(), 1);
    }
    assert_eq!(s.len(), 6);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn actor_is_never_notified(pool: PgPool) {
    let w = world(pool).await;
    let round = w.s.round(w.version, 1, w.riya, false, None).await.unwrap();
    let c = sent_comment(&w, round, 1).await;
    // The Lead assigns a change to themselves: nobody hears about it.
    audit(
        &w,
        w.lead,
        "comment.assigned",
        "comment",
        c,
        json!({"project": w.project, "before": {"assignee": null}, "after": {"assignee": w.lead}}),
        t0(),
    )
    .await;
    fanout(&w, t0()).await;
    assert!(notices(&w).await.is_empty());
    assert!(sends(&w).await.is_empty());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn fanout_is_idempotent(pool: PgPool) {
    let w = world(pool).await;
    share(&w, t0()).await;
    fanout(&w, t0()).await;
    let (n1, s1) = (notices(&w).await.len(), sends(&w).await.len());
    // Replay the row (a crash after the writes but before `done` committed looks like this).
    sqlx::query("update app.notify_outbox set status = 'pending', done_at = null")
        .execute(&w.db.admin)
        .await
        .unwrap();
    let r = fanout(&w, t0()).await;
    assert_eq!(r.claimed, 1);
    assert_eq!(notices(&w).await.len(), n1);
    assert_eq!(sends(&w).await.len(), s1);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn lost_lease_is_reclaimed(pool: PgPool) {
    let w = world(pool).await;
    share(&w, t0()).await;
    // A notifier claims the row and dies before processing it.
    let claimed = outbox::claim(&w.notifier, t0(), 50).await.unwrap();
    assert_eq!(claimed.len(), 1);
    let stale = claimed[0].clone();
    // While the lease runs, nobody else gets the row.
    assert_eq!(fanout(&w, t0() + Duration::seconds(60)).await.claimed, 0);
    // After it expires, another notifier does, and processes it.
    let later = t0() + Duration::seconds(outbox::LEASE_SECS + 1);
    let r = fanout(&w, later).await;
    assert_eq!(r.claimed, 1);
    assert_eq!(notices(&w).await.len(), 2);
    // The dead notifier's late write is fenced out.
    assert!(!outbox::mark_done(&w.notifier, &stale, later).await.unwrap());
    assert_eq!(outbox_status(&w).await[0].1, "done");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn two_notifiers_one_result(pool: PgPool) {
    let w = world(pool).await;
    let mut conn = w.notifier.acquire().await.unwrap();
    for i in 0..50 {
        let alert = notify::alerts::AdminAlert {
            kind: notify::alerts::AlertKind::DiskFull,
            dedupe_key: format!("disk:{i}"),
            title: format!("Disk {i} is full"),
            detail: "Free some space.".into(),
        };
        assert!(
            notify::alerts::raise(&mut conn, &alert, t0())
                .await
                .unwrap()
        );
    }
    drop(conn);
    let (a, b) = tokio::join!(
        fanout_once(&w.notifier, &w.cfg, t0(), 50),
        fanout_once(&w.notifier, &w.cfg, t0(), 50)
    );
    let (a, b) = (a.unwrap(), b.unwrap());
    let mut total = a.claimed + b.claimed;
    while total < 50 {
        let more = fanout(&w, t0()).await.claimed;
        assert!(more > 0, "rows left unclaimed");
        total += more;
    }
    assert_eq!(total, 50);
    // Alerts reach the Admin only (alerts.receive), each exactly once.
    let all = notices(&w).await;
    assert_eq!(all.len(), 50);
    assert!(all.iter().all(|n| n.1 == w.admin.as_uuid()));
    assert_eq!(sends(&w).await.len(), 100);
    assert!(outbox_status(&w).await.iter().all(|(_, s)| s == "done"));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn muted_category_skips_channel_keeps_notice(pool: PgPool) {
    let w = world(pool).await;
    mute(&w, w.riya, "reviews", "email").await;
    share(&w, t0()).await;
    fanout(&w, t0()).await;
    assert_eq!(notices_of(&notices(&w).await, w.riya).len(), 1);
    let s = sends(&w).await;
    let email = &of(&s, w.riya, "email")[0];
    assert_eq!(email.status, "skipped");
    assert_eq!(email.skip_reason.as_deref(), Some("muted"));
    assert!(!email.has_payload);
    assert_eq!(of(&s, w.riya, "whatsapp")[0].status, "queued");
    // Admin alerts cannot be muted.
    mute(&w, w.admin, "admin_alerts", "email").await;
    let mut conn = w.notifier.acquire().await.unwrap();
    notify::alerts::raise(
        &mut conn,
        &notify::alerts::AdminAlert {
            kind: notify::alerts::AlertKind::BackupFailed,
            dedupe_key: "backup".into(),
            title: "Backups failing".into(),
            detail: "Twice in a row.".into(),
        },
        t0(),
    )
    .await
    .unwrap();
    drop(conn);
    fanout(&w, t0()).await;
    let s = sends(&w).await;
    let alert_email: Vec<_> = of(&s, w.admin, "email");
    assert_eq!(alert_email.len(), 1);
    assert_eq!(alert_email[0].status, "queued");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn held_until_nine_local(pool: PgPool) {
    let w = world(pool).await;
    // 22:00 IST on Tue 1 Dec = 16:30 UTC = 08:30 in Los Angeles.
    let at = Utc.with_ymd_and_hms(2026, 12, 1, 16, 30, 0).unwrap();
    share(&w, at).await;
    fanout(&w, at).await;
    let s = sends(&w).await;
    let riya = &of(&s, w.riya, "email")[0];
    let lou = &of(&s, w.lou, "email")[0];
    // Riya (IST, no zone stored): 09:00 IST on Wed 2 Dec.
    assert_eq!(
        riya.send_after,
        Utc.with_ymd_and_hms(2026, 12, 2, 3, 30, 0).unwrap()
    );
    assert_eq!(riya.status, "held");
    // Lou: 09:00 in Los Angeles on Tue 1 Dec (17:00 UTC).
    assert_eq!(
        lou.send_after,
        Utc.with_ymd_and_hms(2026, 12, 1, 17, 0, 0).unwrap()
    );
    assert_eq!(of(&s, w.lou, "whatsapp")[0].send_after, lou.send_after);
    // In-app notices are never held.
    assert_eq!(notices(&w).await.len(), 2);
    // Nothing goes before its time.
    assert_eq!(deliver(&w, at + Duration::minutes(10)).await.sent, 0);
    assert_eq!(
        deliver(&w, Utc.with_ymd_and_hms(2026, 12, 1, 17, 0, 0).unwrap())
            .await
            .sent,
        2
    );
}

async fn assign(w: &World, comment: Uuid, to: UserId, at: chrono::DateTime<Utc>) {
    sqlx::query(
        "insert into app.comment_assignments (comment_id, studio_id, project_id, assignee_id, assigned_by, assigned_at) \
         values ($1, $2, $3, $4, $5, $6) on conflict (comment_id) do update set assignee_id = excluded.assignee_id",
    )
    .bind(comment)
    .bind(w.s.id.as_uuid())
    .bind(w.project.as_uuid())
    .bind(to.as_uuid())
    .bind(w.lead.as_uuid())
    .bind(at)
    .execute(&w.db.admin)
    .await
    .unwrap();
    audit(
        w,
        w.lead,
        "comment.assigned",
        "comment",
        comment,
        json!({"project": w.project, "before": {"assignee": null}, "after": {"assignee": to}}),
        at,
    )
    .await;
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn batch_merges_within_window(pool: PgPool) {
    let w = world(pool).await;
    let round = w.s.round(w.version, 1, w.riya, false, None).await.unwrap();
    let mut cs = vec![];
    for n in 1..=4 {
        cs.push(sent_comment(&w, round, n).await);
    }
    for (i, c) in cs.iter().take(3).enumerate() {
        let at = mins(2 * i as i64);
        assign(&w, *c, w.artist, at).await;
        fanout(&w, settled(at)).await;
    }
    let s = sends(&w).await;
    let email = of(&s, w.artist, "email");
    let wa = of(&s, w.artist, "whatsapp");
    assert_eq!(email.len(), 1, "{s:?}");
    assert_eq!(wa.len(), 1);
    assert_eq!(email[0].batch_count, 3);
    assert_eq!(email[0].send_after, mins(10));
    // One notice per item, grouped by the batch key.
    let n = notices_of(&notices(&w).await, w.artist);
    assert_eq!(n.len(), 3);
    assert!(n.iter().all(|x| x.6.is_some() && x.6 == n[0].6));
    assert_eq!(n[0].3, "Kestrel film: change #1 on Lighting is yours");

    // The batch goes with the counted wording.
    deliver(&w, mins(10)).await;
    let sent = w.email.sent();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].subject, "Kestrel film: 3 changes are yours");
    let wa_sent = w.wa.messages();
    assert_eq!(wa_sent[0].template, "xp_assigned");
    assert_eq!(wa_sent[0].body[1], "3 items");

    // A fourth after the window starts a new batch.
    assign(&w, cs[3], w.artist, mins(11)).await;
    fanout(&w, settled(mins(11))).await;
    let s = sends(&w).await;
    let email = of(&s, w.artist, "email");
    assert_eq!(email.len(), 2);
    assert_eq!(email[1].batch_count, 1);
    assert_eq!(email[1].send_after, mins(21));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn no_client_login_no_client_sends(pool: PgPool) {
    let w = world(pool).await;
    for u in [w.riya, w.lou, w.viewer] {
        w.s.set_member_status(w.project, u, MemberStatus::Removed)
            .await
            .unwrap();
    }
    share(&w, t0()).await;
    fanout(&w, t0()).await;
    assert!(notices(&w).await.is_empty());
    assert!(sends(&w).await.is_empty());
    assert_eq!(outbox_status(&w).await[0].1, "done");
}

/// D12 (owner, 23 Dec 2026): the comments a client adds to an open round within 15 minutes are one
/// notice and one message per person, naming everyone who added and all their changes; an addition
/// after the window is a new one. Round 2: the grouped notice is dated by its latest addition (the
/// bell lists it with the newest, and the merge is a live hint), the window still runs from the
/// first addition, and it ends exactly 15 minutes after it.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn comments_added_to_a_round_are_one_notice_per_15_minutes(pool: PgPool) {
    let w = world(pool).await;
    // Both have email on for feedback, stated here, so the email half below cannot pass with
    // nothing sent (round-2 tc #5).
    for user in [w.lead, w.artist] {
        sqlx::query(
            "insert into app.notify_prefs (user_id, studio_id, category, channel, enabled) \
             values ($1, $2, 'feedback', 'email', true)",
        )
        .bind(user.as_uuid())
        .bind(w.s.id.as_uuid())
        .execute(&w.db.admin)
        .await
        .unwrap();
    }
    let round = w.s.round(w.version, 1, w.riya, false, None).await.unwrap();
    let data = |n: i32| {
        json!({ "project": w.project, "milestone": w.milestone, "version": w.version,
                "number": 1, "extra": false, "comment_count": n, "recorded": false })
    };
    let hints = async || -> i64 {
        sqlx::query_scalar(
            "select count(*) from app.live_events where user_id = $1 and topic = 'notices'",
        )
        .bind(w.lead.as_uuid())
        .fetch_one(&w.db.admin)
        .await
        .unwrap()
    };
    let grouped_at = async || -> Vec<chrono::DateTime<Utc>> {
        sqlx::query_scalar(
            "select created_at from app.notifications where user_id = $1 \
             and batch_key like 'round_added:%' order by created_at, id",
        )
        .bind(w.lead.as_uuid())
        .fetch_all(&w.db.admin)
        .await
        .unwrap()
    };
    // A person's emails of the additions (the round's own went at once).
    let added_emails = async |user: UserId| {
        let s = sends(&w).await;
        of(&s, user, "email")
            .into_iter()
            .filter(|x| x.event == "feedback_arrived" && x.send_after > mins(10))
            .collect::<Vec<_>>()
    };
    audit(&w, w.riya, "round.sent", "round", round, data(3), t0()).await;
    audit(&w, w.lou, "round.added", "round", round, data(1), mins(5)).await;
    fanout(&w, mins(5)).await;
    audit(&w, w.riya, "round.added", "round", round, data(2), mins(9)).await;
    fanout(&w, mins(9)).await;
    assert_eq!(
        grouped_at().await,
        vec![mins(9)],
        "dated by its latest addition"
    );
    // Read meanwhile: the next addition makes it unread again.
    sqlx::query("update app.notifications set read_at = now() where user_id = $1")
        .bind(w.lead.as_uuid())
        .execute(&w.db.admin)
        .await
        .unwrap();
    let before = hints().await;
    audit(&w, w.lou, "round.added", "round", round, data(4), mins(12)).await;
    fanout(&w, mins(12)).await;
    assert!(hints().await > before, "the merge tells the open bell");
    // Replaying a row changes nothing.
    fanout(&w, mins(12)).await;
    assert_eq!(grouped_at().await, vec![mins(12)]);
    let lead = notices_of(&notices(&w).await, w.lead);
    let titles: Vec<&str> = lead.iter().map(|n| n.3.as_str()).collect();
    let added = "Kestrel film: comments were added to round 1 on Lighting V3";
    assert_eq!(
        titles,
        vec!["Kestrel film: round 1 arrived on Lighting V3", added]
    );
    assert_eq!(lead[1].4, "7 more changes from Lou Lane and Riya Rao.");
    let unread: i64 = sqlx::query_scalar(
        "select count(*) from app.notifications where user_id = $1 and read_at is null",
    )
    .bind(w.lead.as_uuid())
    .fetch_one(&w.db.admin)
    .await
    .unwrap();
    assert_eq!(unread, 1);
    // Both have email on: one email each for the three additions, 15 minutes after the first.
    for user in [w.lead, w.artist] {
        let one = added_emails(user).await;
        assert_eq!(one.len(), 1, "{user:?}: {one:?}");
        assert_eq!(
            (
                one[0].status.as_str(),
                one[0].batch_count,
                one[0].send_after
            ),
            ("queued", 3, mins(20)),
            "{user:?}"
        );
    }

    // A minute before the window ends: the same notice and email.
    audit(&w, w.riya, "round.added", "round", round, data(1), mins(19)).await;
    fanout(&w, mins(19)).await;
    let lead = notices_of(&notices(&w).await, w.lead);
    assert_eq!(lead.len(), 2);
    assert_eq!(lead[1].4, "8 more changes from Lou Lane and Riya Rao.");
    for user in [w.lead, w.artist] {
        let one = added_emails(user).await;
        assert_eq!(one.len(), 1, "{user:?}: {one:?}");
        assert_eq!(
            (one[0].batch_count, one[0].send_after),
            (4, mins(20)),
            "{user:?}"
        );
    }

    // 15 minutes after the first addition the window is over, though the notice was dated at
    // 19: a new notice and a new email.
    audit(&w, w.lou, "round.added", "round", round, data(1), mins(20)).await;
    fanout(&w, mins(20)).await;
    let lead = notices_of(&notices(&w).await, w.lead);
    assert_eq!(lead.len(), 3);
    assert_eq!(lead[2].4, "1 more change from Lou Lane.");
    assert_eq!(grouped_at().await, vec![mins(19), mins(20)]);
    for user in [w.lead, w.artist] {
        let two = added_emails(user).await;
        assert_eq!(two.len(), 2, "{user:?}: {two:?}");
        assert_eq!(
            (two[0].batch_count, two[1].batch_count, two[1].send_after),
            (4, 1, mins(35)),
            "{user:?}: the first batch is unchanged"
        );
    }
}

/// "I'm done" goes to the client leads, on their channels, and to nobody at the studio.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn client_ready_reaches_the_client_leads_only(pool: PgPool) {
    let w = world(pool).await;
    share(&w, t0()).await;
    fanout(&w, t0()).await;
    let before = notices(&w).await.len();
    db::tx::with_user(&w.db.app, w.riya, async |c| {
        sqlx::query("select app.notify_client_ready($1, $2)")
            .bind(w.version)
            .bind(mins(5))
            .execute(c)
            .await
    })
    .await
    .unwrap();
    fanout(&w, mins(5)).await;
    let all = notices(&w).await;
    let ready: Vec<_> = all.iter().filter(|n| n.2 == "client_ready").collect();
    assert_eq!(all.len(), before + ready.len());
    assert_eq!(ready.len(), 1, "the other lead, not the sender: {ready:?}");
    assert_eq!(ready[0].1, w.lou.as_uuid());
    assert_eq!(
        ready[0].3,
        "Kestrel film: Riya Rao is done commenting on Lighting V3"
    );
    let sent: Vec<_> = sends(&w)
        .await
        .into_iter()
        .filter(|s| s.event == "client_ready")
        .collect();
    assert_eq!(sent.len(), 2);
    assert!(sent.iter().all(|s| s.user == w.lou && s.status == "queued"));
}
