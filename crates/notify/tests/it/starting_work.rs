//! UX redesign S3: assignment messages wait 30 seconds for an Undo; a freelancer hears three days
//! before their access ends; the plan's message says its dates.

use crate::common::*;
use chrono::{DateTime, Duration, TimeZone, Utc};
use domain::ids::UserId;
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

fn secs(s: i64) -> DateTime<Utc> {
    t0() + Duration::seconds(s)
}

async fn give(w: &World, from: Option<UserId>, to: Option<UserId>, at: DateTime<Utc>) {
    audit(
        w,
        w.lead,
        "milestone.assigned",
        "milestone",
        w.milestone.as_uuid(),
        json!({"project": w.project, "source": "planning", "from": from, "to": to}),
        at,
    )
    .await;
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_assignment_waits_30_seconds(pool: PgPool) {
    let w = world(pool).await;
    give(&w, None, Some(w.artist), secs(0)).await;
    assert_eq!(fanout(&w, secs(29)).await.claimed, 0);
    // Other messages do not wait for it.
    share(&w, secs(1)).await;
    assert_eq!(fanout(&w, secs(29)).await.claimed, 1);
    assert_eq!(fanout(&w, secs(30)).await.claimed, 1);
    let mine = notices_of(&notices(&w).await, w.artist);
    assert_eq!(mine.len(), 1);
    assert_eq!(mine[0].2, "assigned_to_you");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_undone_assignment_tells_nobody(pool: PgPool) {
    let w = world(pool).await;
    // Arjun's milestone goes to Ada and back within 20 seconds.
    give(&w, Some(w.artist), Some(w.admin), secs(0)).await;
    give(&w, Some(w.admin), Some(w.artist), secs(20)).await;
    fanout(&w, secs(30)).await;
    fanout(&w, secs(120)).await;
    assert_eq!(outbox_status(&w).await.len(), 2);
    assert!(outbox_status(&w).await.iter().all(|r| r.1 == "done"));
    assert!(notices(&w).await.is_empty());
    assert!(sends(&w).await.is_empty());

    // Undone after 40 seconds: everyone was told, so everyone is told again.
    give(&w, Some(w.artist), Some(w.admin), secs(600)).await;
    fanout(&w, secs(630)).await;
    give(&w, Some(w.admin), Some(w.artist), secs(640)).await;
    fanout(&w, secs(670)).await;
    let all = notices(&w).await;
    let kinds = |u| -> Vec<String> { notices_of(&all, u).into_iter().map(|n| n.2).collect() };
    assert_eq!(kinds(w.admin), ["assigned_to_you", "no_longer_yours"]);
    assert_eq!(kinds(w.artist), ["no_longer_yours", "assigned_to_you"]);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn given_undone_and_given_again_is_one_message(pool: PgPool) {
    let w = world(pool).await;
    let round = w.s.round(w.version, 1, w.riya, false, None).await.unwrap();
    let c = sent_comment(&w, round, 4).await;
    let set = async |before: Option<UserId>, after: Option<UserId>, at| {
        audit(
            &w,
            w.lead,
            "comment.assigned",
            "comment",
            c,
            json!({"project": w.project, "before": {"assignee": before}, "after": {"assignee": after}}),
            at,
        )
        .await;
    };
    set(None, Some(w.artist), secs(0)).await;
    set(Some(w.artist), None, secs(5)).await;
    set(None, Some(w.artist), secs(9)).await;
    // Worked through late and in one go: the same answer.
    fanout(&w, secs(900)).await;
    assert_eq!(notices_of(&notices(&w).await, w.artist).len(), 1);
}

async fn freelancer(w: &World, ends: chrono::NaiveDate) -> UserId {
    let role =
        w.s.role(
            domain::principal::Side::Studio,
            "Freelancer",
            Some(domain::principal::ProjectScope::Assigned),
            &[domain::capability::Cap::ProjectView],
        )
        .await
        .unwrap();
    w.s.freelancer("Fay Free", "fay@mail.com", role, ends)
        .await
        .unwrap()
}

fn morning(day: u32) -> DateTime<Utc> {
    // 10:00 IST.
    Utc.with_ymd_and_hms(2026, 12, day, 4, 30, 0).unwrap()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_freelancer_hears_three_days_before_once(pool: PgPool) {
    let w = world(pool).await;
    let fay = freelancer(&w, d(12, 9)).await;
    // Muted My work email does not hide it.
    mute(&w, fay, "my_work", "email").await;
    let scan = async |at| notify::access::scan(&w.notifier, at).await.unwrap();
    assert_eq!(scan(morning(5)).await, 0, "four days before");
    assert_eq!(
        scan(morning(6) - Duration::hours(2)).await,
        0,
        "before 09:00 IST"
    );
    // Sun 6 Dec: the day counts, working or not.
    assert_eq!(scan(morning(6)).await, 1);
    assert_eq!(scan(morning(6)).await, 0);
    assert_eq!(scan(morning(7)).await, 0);
    fanout(&w, morning(6)).await;
    let mine = notices_of(&notices(&w).await, fay);
    assert_eq!(mine.len(), 1);
    assert_eq!(mine[0].3, "Your access to the portal ends on Wed 9 Dec");
    assert_eq!(notices(&w).await.len(), 1, "nobody else");
    deliver(&w, morning(6)).await;
    let sent = w.email.sent();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].to, "fay@mail.com");
    // A new end date is a new notice.
    sqlx::query("update app.studio_memberships set access_ends_on = $2 where user_id = $1")
        .bind(fay.as_uuid())
        .bind(d(12, 10))
        .execute(&w.db.admin)
        .await
        .unwrap();
    assert_eq!(scan(morning(7)).await, 1);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_extended_access_takes_the_message_back(pool: PgPool) {
    let w = world(pool).await;
    let fay = freelancer(&w, d(12, 4)).await;
    assert_eq!(
        notify::access::scan(&w.notifier, morning(1)).await.unwrap(),
        1
    );
    fanout(&w, morning(1)).await;
    sqlx::query("update app.studio_memberships set access_ends_on = $2 where user_id = $1")
        .bind(fay.as_uuid())
        .bind(d(12, 31))
        .execute(&w.db.admin)
        .await
        .unwrap();
    assert_eq!(deliver(&w, morning(1)).await.cancelled, 1);
    assert!(w.email.sent().is_empty());
    assert!(notices(&w).await.is_empty());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_plan_message_says_the_clients_dates_only(pool: PgPool) {
    let w = world(pool).await;
    let content: Value = json!([
        {"id": Uuid::now_v7(), "name": "Rigging by Arjun", "kind": "internal", "position": 0, "status": "not_started"},
        {"id": w.milestone, "name": "Lighting", "kind": "review", "position": 1, "status": "not_started",
         "start": "2026-12-01", "due": "2026-12-10"},
    ]);
    sqlx::query("update app.projects set plan_status = 'sent' where id = $1")
        .bind(w.project.as_uuid())
        .execute(&w.db.admin)
        .await
        .unwrap();
    sqlx::query(
        "insert into app.plan_snapshots (studio_id, project_id, version, status, content, sent_by, sent_at) \
         values ($1, $2, 1, 'sent', $3, $4, $5)",
    )
    .bind(w.s.id.as_uuid())
    .bind(w.project.as_uuid())
    .bind(content)
    .bind(w.lead.as_uuid())
    .bind(t0())
    .execute(&w.db.admin)
    .await
    .unwrap();
    audit(
        &w,
        w.lead,
        "plan.sent",
        "project",
        w.project.as_uuid(),
        json!({"project": w.project, "version": 1}),
        t0(),
    )
    .await;
    fanout(&w, t0()).await;
    deliver(&w, t0()).await;
    let mail = w
        .email
        .sent()
        .into_iter()
        .find(|m| m.to == "riya@kestrel.com")
        .unwrap();
    assert!(
        mail.text
            .contains("confirm them by Thu 3 Dec. The plan: Lighting: Thu 10 Dec."),
        "{}",
        mail.text
    );
    assert!(!mail.text.contains("Rigging"));
    let wa = w.wa.messages();
    let m = wa.iter().find(|m| m.template == "xp_plan_ready").unwrap();
    assert_eq!(m.body[1..], ["Kestrel film", "by Thu 3 Dec"]);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_question_about_the_plan_reaches_the_contact(pool: PgPool) {
    let w = world(pool).await;
    sqlx::query(
        "update app.projects set plan_status = 'sent', contact_user_id = null where id = $1",
    )
    .bind(w.project.as_uuid())
    .execute(&w.db.admin)
    .await
    .unwrap();
    sqlx::query(
        "insert into app.plan_snapshots (studio_id, project_id, version, status, content, sent_by, sent_at) \
         values ($1, $2, 1, 'sent', '[]'::jsonb, $3, $4)",
    )
    .bind(w.s.id.as_uuid())
    .bind(w.project.as_uuid())
    .bind(w.lead.as_uuid())
    .bind(t0())
    .execute(&w.db.admin)
    .await
    .unwrap();
    let ask = async |text: &str| {
        db::tx::with_user(&w.db.app, w.riya, async |c| {
            db::plan_questions::ask(c, w.project, text, t0()).await
        })
        .await
        .unwrap()
    };
    // No contact named: UX review 11.1, the person the client sees hears it (nobody started
    // the project here, so the Admin).
    ask("See https://evil.example now").await;
    fanout(&w, t0()).await;
    let all = notices(&w).await;
    assert_eq!(all.len(), 1, "the Admin: {all:?}");
    assert_eq!(notices_of(&all, w.admin).len(), 1, "{all:?}");
    assert!(all.iter().all(|n| n.2 == "plan_question"));
    assert_eq!(
        all[0].3,
        "Kestrel film: Riya Rao has a question about the plan"
    );
    assert!(all[0].4.contains("hxxps") && !all[0].4.contains("https://evil"));
    assert_eq!(all[0].5, format!("/projects/{}#plan", w.project));
    // A contact: only them.
    sqlx::query("update app.projects set contact_user_id = $2 where id = $1")
        .bind(w.project.as_uuid())
        .bind(w.lead.as_uuid())
        .execute(&w.db.admin)
        .await
        .unwrap();
    ask("Can Friday move?").await;
    fanout(&w, t0()).await;
    assert_eq!(notices_of(&notices(&w).await, w.lead).len(), 1);
    assert_eq!(notices_of(&notices(&w).await, w.admin).len(), 1);
    // Closed before the messages went: they do not go.
    sqlx::query("update app.projects set plan_status = 'draft' where id = $1")
        .bind(w.project.as_uuid())
        .execute(&w.db.admin)
        .await
        .unwrap();
    sqlx::query("update app.plan_snapshots set status = 'superseded'")
        .execute(&w.db.admin)
        .await
        .unwrap();
    let r = deliver(&w, t0()).await;
    assert_eq!((r.sent, r.cancelled), (0, 2));
}
