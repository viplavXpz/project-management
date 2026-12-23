//! Plan 7 gate fixes, round A: the delivery engine and the webhooks (S-1..S-9, C-1..C-14,
//! P-2, P-4, P-7, the MilestoneDone and reminder-volume rulings).

use std::sync::{Arc, Mutex};
use std::time::Instant;

use crate::common::*;
use async_trait::async_trait;
use chrono::{DateTime, Duration, TimeZone, Utc};
use domain::ids::UserId;
use domain::notify::catalogue::{Category, Channel};
use notify::deliver::claim_sends;
use notify::outbox;
use notify::webhooks::meta::{self, MetaEvent};
use notify::webhooks::sns::{self, CertFetcher, FetchLimiter};
use notify::webhooks::unsubscribe::{self, Unsubscribed};
use notify::webhooks::{WebhookError, fallback_failed_whatsapp};
use providers::{ProviderError, ProviderMessageId, TemplateMessage, WhatsAppSender};
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

/// `day` December 2026 at `h:m` IST.
fn ist(day: u32, h: u32, m: u32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, day, h, m, 0).unwrap() - Duration::minutes(330)
}

// ---- S-1, S-2, S-3: SNS ---------------------------------------------------------------

const TOPIC: &str = "arn:aws:sns:ap-south-1:123456789012:xp-ses-events";
const CERT: &str = include_str!("../fixtures/sns_cert.pem");

/// Serves the fixture certificate under any URL it is asked for (so only the host rule can
/// refuse one).
struct AnyCert;

#[async_trait]
impl CertFetcher for AnyCert {
    async fn pem(&self, _url: &str) -> Result<String, WebhookError> {
        Ok(CERT.to_string())
    }
}

fn fixture(name: &str) -> Value {
    let path = format!("{}/tests/fixtures/{name}.json", env!("CARGO_MANIFEST_DIR"));
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

#[tokio::test]
async fn s1_cert_host_must_be_our_topics_region() {
    let good = fixture("sns_bounce_permanent_v1");
    let body = |v: &Value| serde_json::to_vec(v).unwrap();
    assert!(
        sns::verify(&body(&good), TOPIC, &AnyCert, t0())
            .await
            .is_ok()
    );
    for url in [
        // An S3 bucket called "sns" answers on this host.
        "https://sns.s3.amazonaws.com/SimpleNotificationService-test.pem",
        "https://sns.s3-website.amazonaws.com/SimpleNotificationService-test.pem",
        // Another region than our topic's.
        "https://sns.us-east-1.amazonaws.com/SimpleNotificationService-test.pem",
    ] {
        let mut v = good.clone();
        v["SigningCertURL"] = json!(url);
        assert_eq!(
            sns::verify(&body(&v), TOPIC, &AnyCert, t0()).await,
            Err(WebhookError::Forged),
            "{url}"
        );
    }
    // The China partition of the same region is fine.
    assert!(sns::sns_url_ok(
        "https://sns.ap-south-1.amazonaws.com.cn/x.pem",
        "ap-south-1"
    ));
    assert_eq!(
        sns::confirm("https://sns.us-east-1.amazonaws.com/?Action=x", TOPIC).await,
        Err(WebhookError::Forged)
    );
}

#[tokio::test]
async fn s2_old_messages_are_refused() {
    let good = serde_json::to_vec(&fixture("sns_bounce_permanent_v1")).unwrap();
    // Signed at t0: fine within the hour, refused after it (a replay).
    assert!(
        sns::verify(&good, TOPIC, &AnyCert, t0() + Duration::minutes(50))
            .await
            .is_ok()
    );
    assert_eq!(
        sns::verify(&good, TOPIC, &AnyCert, t0() + Duration::minutes(61)).await,
        Err(WebhookError::Forged)
    );
    assert_eq!(
        sns::verify(&good, TOPIC, &AnyCert, t0() - Duration::minutes(61)).await,
        Err(WebhookError::Forged)
    );
}

#[test]
fn s3_certificate_fetches_are_limited() {
    let mut l = FetchLimiter::default();
    let start = Instant::now();
    for i in 0..sns::FETCHES_PER_MINUTE {
        assert!(l.allow(
            &format!("https://sns.ap-south-1.amazonaws.com/{i}.pem"),
            start
        ));
    }
    assert!(!l.allow("https://sns.ap-south-1.amazonaws.com/more.pem", start));
    let later = start + std::time::Duration::from_secs(61);
    assert!(l.allow("https://sns.ap-south-1.amazonaws.com/more.pem", later));
    // A URL that failed is not fetched again for five minutes.
    l.failed("https://sns.ap-south-1.amazonaws.com/bad.pem", later);
    let soon = later + std::time::Duration::from_secs(120);
    assert!(!l.allow("https://sns.ap-south-1.amazonaws.com/bad.pem", soon));
    let after = later + std::time::Duration::from_secs(301);
    assert!(l.allow("https://sns.ap-south-1.amazonaws.com/bad.pem", after));
}

// ---- S-5: inbound replies --------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn s5_inbound_replies_are_rate_limited_per_number(pool: PgPool) {
    let w = world(pool).await;
    let mut conn = w.db.app.acquire().await.unwrap();
    for i in 0..25 {
        let e = MetaEvent::Inbound {
            message_id: format!("wamid.IN{i}"),
            from_e164: "+919800000010".into(),
            text: format!("hello {i}"),
        };
        meta::apply_meta(&mut conn, &e, mins(i)).await.unwrap();
    }
    // Another number is not affected.
    let e = MetaEvent::Inbound {
        message_id: "wamid.OTHER".into(),
        from_e164: "+13105550100".into(),
        text: "hi".into(),
    };
    meta::apply_meta(&mut conn, &e, mins(30)).await.unwrap();
    let n: i64 = sqlx::query_scalar(
        "select count(*) from app.notify_outbox where source = 'inbound' and data ->> 'from' = '+919800000010'",
    )
    .fetch_one(&w.db.admin)
    .await
    .unwrap();
    assert_eq!(n, 20);
    let other: i64 = sqlx::query_scalar(
        "select count(*) from app.notify_outbox where source = 'inbound' and data ->> 'from' = '+13105550100'",
    )
    .fetch_one(&w.db.admin)
    .await
    .unwrap();
    assert_eq!(other, 1);
    // An hour after the burst the number is forwarded again.
    let e = MetaEvent::Inbound {
        message_id: "wamid.LATER".into(),
        from_e164: "+919800000010".into(),
        text: "later".into(),
    };
    meta::apply_meta(&mut conn, &e, mins(90)).await.unwrap();
    let n: i64 = sqlx::query_scalar(
        "select count(*) from app.notify_outbox where source = 'inbound' and data ->> 'from' = '+919800000010'",
    )
    .fetch_one(&w.db.admin)
    .await
    .unwrap();
    assert_eq!(n, 21);
}

// ---- S-8: the audience's side only -----------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn s8_studio_messages_never_reach_a_client(pool: PgPool) {
    let w = world(pool).await;
    let round = w.s.round(w.version, 1, w.riya, false, None).await.unwrap();
    let c = sent_comment(&w, round, 1).await;
    // A broken (or hostile) audit row names a client as the assignee of a studio change.
    audit(
        &w,
        w.lead,
        "comment.assigned",
        "comment",
        c,
        json!({"project": w.project, "before": {"assignee": null}, "after": {"assignee": w.riya}}),
        t0(),
    )
    .await;
    fanout(&w, t0()).await;
    assert!(notices_of(&notices(&w).await, w.riya).is_empty());
    assert!(of(&sends(&w).await, w.riya, "email").is_empty());
}

// ---- C-1: quiet hours at every step ----------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn c1_a_backlog_row_waits_for_the_morning(pool: PgPool) {
    let w = world(pool).await;
    // Shared at 09:00 IST, but the notifier only gets to it at 22:00 IST.
    share(&w, t0()).await;
    fanout(&w, ist(1, 22, 0)).await;
    let s = sends(&w).await;
    let email = &of(&s, w.riya, "email")[0];
    assert_eq!(email.status, "held");
    assert_eq!(email.send_after, ist(2, 9, 0));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn c1_a_send_due_at_night_is_held_again(pool: PgPool) {
    let w = world(pool).await;
    share(&w, t0()).await;
    fanout(&w, t0()).await;
    // Delivery only runs at 22:00 IST (a retry, a backlog, a fallback): nothing goes at night.
    let r = deliver(&w, ist(1, 22, 0)).await;
    assert_eq!(r.sent, 0, "{r:?}");
    assert!(w.email.sent().is_empty() && w.wa.messages().is_empty());
    let s = sends(&w).await;
    let riya = &of(&s, w.riya, "email")[0];
    assert_eq!(riya.status, "held");
    assert_eq!(riya.send_after, ist(2, 9, 0));
    assert_eq!(riya.attempts, 0, "a re-hold is not an attempt");
    // Lou is in Los Angeles: 08:30 there, so 09:00 Los Angeles time.
    let lou = &of(&s, w.lou, "email")[0];
    assert_eq!(lou.status, "held");
    assert_eq!(
        lou.send_after,
        Utc.with_ymd_and_hms(2026, 12, 1, 17, 0, 0).unwrap()
    );
    // In the morning they go.
    deliver(&w, ist(2, 9, 0)).await;
    assert!(w.email.sent().iter().any(|m| m.to == "riya@kestrel.com"));
}

// ---- C-2: a re-share after a cancelled message -----------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn c2_reshare_after_a_cancelled_message_is_announced(pool: PgPool) {
    let w = world(pool).await;
    share(&w, t0()).await;
    fanout(&w, t0()).await;
    // Unshared before anything went: the messages are cancelled.
    sqlx::query("update app.versions set visibility = 'internal' where id = $1")
        .bind(w.version)
        .execute(&w.db.admin)
        .await
        .unwrap();
    let r = deliver(&w, mins(1)).await;
    assert_eq!(r.cancelled, 4, "{r:?}");
    // Shared again: the client hears about it now.
    sqlx::query("update app.versions set visibility = 'shared' where id = $1")
        .bind(w.version)
        .execute(&w.db.admin)
        .await
        .unwrap();
    share(&w, mins(30)).await;
    fanout(&w, mins(30)).await;
    let s = sends(&w).await;
    let email = of(&s, w.riya, "email");
    assert_eq!(email.len(), 2, "{s:?}");
    assert_eq!(email[1].status, "queued");
    deliver(&w, mins(31)).await;
    assert!(w.email.sent().iter().any(|m| m.to == "riya@kestrel.com"));
    // A third share while that one went: not again.
    share(&w, mins(60)).await;
    fanout(&w, mins(60)).await;
    assert_eq!(of(&sends(&w).await, w.riya, "email").len(), 2);
}

// ---- C-3: the email mute and the WhatsApp fallback -------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn c3_mute_is_honoured_when_whatsapp_cannot_be_used(pool: PgPool) {
    let mut w = world(pool).await;
    mute(&w, w.riya, "reviews", "email").await;
    // Riya opted out of WhatsApp: her email mute stands (no fallback).
    sqlx::query(
        "update app.notify_profiles set whatsapp_opted_out_at = $2, whatsapp_opt_out_source = 'portal' \
         where user_id = $1",
    )
    .bind(w.riya.as_uuid())
    .bind(t0() - Duration::hours(1))
    .execute(&w.db.admin)
    .await
    .unwrap();
    // Lou muted email too; WhatsApp is switched off by the time delivery runs.
    mute(&w, w.lou, "reviews", "email").await;
    share(&w, t0()).await;
    fanout(&w, t0()).await;
    let s = sends(&w).await;
    let riya = of(&s, w.riya, "email");
    assert_eq!(riya.len(), 1, "{s:?}");
    assert_eq!(riya[0].skip_reason.as_deref(), Some("muted"));
    w.cfg.whatsapp_live = false;
    let r = deliver(&w, t0()).await;
    assert_eq!(r.fell_back, 0, "{r:?}");
    let s = sends(&w).await;
    assert_eq!(
        of(&s, w.lou, "whatsapp")[0].skip_reason.as_deref(),
        Some("channel_off")
    );
    assert_eq!(of(&s, w.lou, "email").len(), 1);
    assert!(w.email.sent().is_empty());
}

// ---- C-5: the reopen of an older cycle -------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn c5_a_reopen_before_the_current_version_is_not_a_new_cycle(pool: PgPool) {
    let w = world(pool).await;
    // Reopened on 30 Nov; V3 was put in front of the client after that, on 1 Dec.
    sqlx::query("update app.milestones set review_reopened_at = $2 where id = $1")
        .bind(w.milestone.as_uuid())
        .bind(ist(1, 9, 0) - Duration::days(1))
        .execute(&w.db.admin)
        .await
        .unwrap();
    sqlx::query(
        "update app.versions set review_opened_at = $2, feedback_due_on = $3 where id = $1",
    )
    .bind(w.version)
    .bind(ist(1, 9, 0))
    .bind(d(12, 4))
    .execute(&w.db.admin)
    .await
    .unwrap();
    let mut conn = w.notifier.acquire().await.unwrap();
    let cal = notify::waiting::studio_calendar(&mut conn, w.s.id)
        .await
        .unwrap();
    let waiting =
        notify::waiting::client_waiting(&mut conn, w.s.id, &cal.cal(), chrono::Utc::now())
            .await
            .unwrap();
    let review: Vec<_> = waiting
        .iter()
        .filter(|x| x.kind == notify::waiting::WaitingKind::Review)
        .collect();
    assert_eq!(review.len(), 1);
    assert_eq!(review[0].key(), format!("review:{}", w.version));
    assert_eq!(review[0].due, d(12, 4), "its own feedback day stands");
}

// ---- C-7: the Meta-failed fallback scan ------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn c7_a_failure_that_cannot_be_recomposed_is_marked(pool: PgPool) {
    let w = world(pool).await;
    mute(&w, w.riya, "reviews", "email").await;
    share(&w, t0()).await;
    fanout(&w, t0()).await;
    deliver(&w, mins(1)).await;
    sqlx::query("update app.notify_sends set provider_message_id = 'wamid.OUT1' where user_id = $1 and channel = 'whatsapp'")
        .bind(w.riya.as_uuid())
        .execute(&w.db.admin)
        .await
        .unwrap();
    let mut conn = w.db.app.acquire().await.unwrap();
    meta::apply_meta(
        &mut conn,
        &MetaEvent::Status {
            message_id: "wamid.OUT1".into(),
            status: "failed".into(),
            error_code: Some(131049),
        },
        mins(5),
    )
    .await
    .unwrap();
    // The version is no longer shared: there is nothing to recompose.
    sqlx::query("update app.versions set visibility = 'internal' where id = $1")
        .bind(w.version)
        .execute(&w.db.admin)
        .await
        .unwrap();
    assert_eq!(
        fallback_failed_whatsapp(&w.notifier, &w.cfg, mins(6))
            .await
            .unwrap(),
        0
    );
    let wa = of(&sends(&w).await, w.riya, "whatsapp")[0].clone();
    let marker: Vec<(String, Option<String>)> =
        sqlx::query_as("select status, cancel_reason from app.notify_sends where fallback_of = $1")
            .bind(wa.id)
            .fetch_all(&w.db.admin)
            .await
            .unwrap();
    assert_eq!(
        marker,
        vec![("cancelled".to_string(), Some("no_fallback".to_string()))],
        "a marker, so the scan never looks at it again"
    );
}

// ---- C-8: an old sent batch covers nothing ---------------------------------------------

#[derive(Clone, Default)]
struct Rejecting(Arc<Mutex<u32>>);

#[async_trait]
impl WhatsAppSender for Rejecting {
    async fn send_template(
        &self,
        _to: &str,
        _t: &str,
        _p: Vec<String>,
    ) -> providers::Result<ProviderMessageId> {
        Err(ProviderError::Rejected("meta error 132001".into()))
    }
    async fn send_message(&self, _m: &TemplateMessage) -> providers::Result<ProviderMessageId> {
        *self.0.lock().unwrap() += 1;
        Err(ProviderError::Rejected("meta error 132001".into()))
    }
}

async fn assign(w: &World, comment: Uuid, to: UserId, at: DateTime<Utc>) {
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
async fn c8_an_old_sent_batch_does_not_cover_a_new_failure(pool: PgPool) {
    let mut w = world(pool).await;
    let round = w.s.round(w.version, 1, w.riya, false, None).await.unwrap();
    let c1 = sent_comment(&w, round, 1).await;
    let c2 = sent_comment(&w, round, 2).await;
    assign(&w, c1, w.artist, t0()).await;
    fanout(&w, settled(t0())).await;
    deliver(&w, mins(10)).await;
    assert_eq!(w.email.sent().len(), 1, "the first batch went");
    // The artist then mutes My work email; the next WhatsApp is rejected by Meta.
    mute(&w, w.artist, "my_work", "email").await;
    w.senders.whatsapp = Arc::new(Rejecting::default());
    assign(&w, c2, w.artist, mins(20)).await;
    fanout(&w, settled(mins(20))).await;
    let r = deliver(&w, mins(30)).await;
    assert_eq!(r.fell_back, 1, "{r:?}");
    deliver(&w, mins(30)).await;
    assert_eq!(
        w.email
            .sent()
            .iter()
            .filter(|m| m.to == "arjun@xperie.nz")
            .count(),
        2
    );
}

// ---- C-9: leases and locks -------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn c9_the_delivery_lease_covers_the_pass(pool: PgPool) {
    let w = world(pool).await;
    share(&w, t0()).await;
    fanout(&w, t0()).await;
    let claimed = claim_sends(&w.notifier, t0(), 50).await.unwrap();
    assert!(!claimed.is_empty());
    let expires: DateTime<Utc> = sqlx::query_scalar(
        "select max(lease_expires_at) from app.notify_sends where status = 'sending'",
    )
    .fetch_one(&w.db.admin)
    .await
    .unwrap();
    // Paced at one email a second at worst, a pass of 50 takes 50 s, plus the provider calls.
    assert!(
        expires >= t0() + Duration::seconds(50 + 60),
        "{}",
        expires - t0()
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn c9_two_guards_raise_one_alert(pool: PgPool) {
    let w = world(pool).await;
    sqlx::query(
        "insert into app.notify_sends (studio_id, event, user_id, channel, idempotency_key, status, \
            send_after, sent_at, final_at, last_error) \
         select $1, 'review_ready', $2, 'email', 'hist:' || g, \
                case when g <= 30 then 'failed' else 'sent' end, \
                $3, $3, $3, case when g <= 30 then 'bounce' end \
         from generate_series(1, 300) g",
    )
    .bind(w.s.id.as_uuid())
    .bind(w.riya.as_uuid())
    .bind(t0() - Duration::days(1))
    .execute(&w.db.admin)
    .await
    .unwrap();
    for _ in 0..5 {
        let (a, b) = tokio::join!(
            notify::maintenance::email_guard(&w.notifier, t0()),
            notify::maintenance::email_guard(&w.notifier, t0()),
        );
        a.unwrap();
        b.unwrap();
    }
    let alerts: i64 = sqlx::query_scalar(
        "select count(*) from app.notify_outbox where source = 'alert' and action = 'email_paused'",
    )
    .fetch_one(&w.db.admin)
    .await
    .unwrap();
    assert_eq!(alerts, 1);
}

// ---- C-10: outbox backoff and the delivery_failing alert -------------------------------

async fn scan_row(w: &World, key: &str) {
    sqlx::query(
        "insert into app.notify_outbox (studio_id, source, action, data, at, dedupe_key) \
         values ($1, 'scan', 'reminder', '{\"event\":\"reminder\"}', $2, $3)",
    )
    .bind(w.s.id.as_uuid())
    .bind(t0())
    .bind(key)
    .execute(&w.db.admin)
    .await
    .unwrap();
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn c10_a_failed_outbox_row_waits_before_its_retry(pool: PgPool) {
    let w = world(pool).await;
    scan_row(&w, "c10:a").await;
    let rows = outbox::claim(&w.notifier, t0(), 10).await.unwrap();
    assert_eq!(rows.len(), 1);
    outbox::release_failed(&w.notifier, &rows[0], t0(), "boom")
        .await
        .unwrap();
    assert!(
        outbox::claim(&w.notifier, t0() + Duration::seconds(10), 10)
            .await
            .unwrap()
            .is_empty(),
        "not retried at once"
    );
    let again = outbox::claim(&w.notifier, t0() + Duration::minutes(1), 10)
        .await
        .unwrap();
    assert_eq!(again.len(), 1);
    // The second failure waits longer (5 minutes).
    outbox::release_failed(&w.notifier, &again[0], t0() + Duration::minutes(1), "boom")
        .await
        .unwrap();
    assert!(
        outbox::claim(&w.notifier, t0() + Duration::minutes(4), 10)
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        outbox::claim(&w.notifier, t0() + Duration::minutes(6), 10)
            .await
            .unwrap()
            .len(),
        1
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn c10_a_row_given_up_raises_delivery_failing(pool: PgPool) {
    let w = world(pool).await;
    scan_row(&w, "c10:b").await;
    let mut now = t0();
    for _ in 0..outbox::MAX_ATTEMPTS {
        let rows = outbox::claim(&w.notifier, now, 10).await.unwrap();
        assert_eq!(rows.len(), 1);
        outbox::release_failed(&w.notifier, &rows[0], now, "boom")
            .await
            .unwrap();
        now += Duration::hours(3);
    }
    let alert: Vec<String> = sqlx::query_scalar(
        "select data ->> 'title' from app.notify_outbox where source = 'alert' and action = 'delivery_failing'",
    )
    .fetch_all(&w.db.admin)
    .await
    .unwrap();
    assert_eq!(alert.len(), 1, "{alert:?}");
}

// ---- C-11: a missed reminder step ------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn c11_a_missed_reminder_step_is_caught_up(pool: PgPool) {
    let w = world(pool).await;
    sqlx::query(
        "update app.versions set review_opened_at = $2, feedback_due_on = $3 where id = $1",
    )
    .bind(w.version)
    .bind(ist(1, 9, 0))
    .bind(d(12, 4))
    .execute(&w.db.admin)
    .await
    .unwrap();
    // The scan ran on Wed 2 Dec; the notifier was down on Thu 3 (day before) and Fri 4 (due
    // day). On Sat 5 the latest missed step (due day) goes, once; the day before does not.
    notify::reminders::scan(&w.notifier, ist(2, 9, 31))
        .await
        .unwrap();
    assert_eq!(
        notify::reminders::scan(&w.notifier, ist(5, 9, 31))
            .await
            .unwrap(),
        1
    );
    let steps: Vec<String> = sqlx::query_scalar(
        "select data ->> 'step' from app.notify_outbox where action = 'reminder' order by at, id",
    )
    .fetch_all(&w.db.admin)
    .await
    .unwrap();
    assert_eq!(steps, vec!["due_day".to_string()]);
    // A day the scan did run is not caught up again: Mon 7 (overdue_1) as usual.
    assert_eq!(
        notify::reminders::scan(&w.notifier, ist(7, 9, 31))
            .await
            .unwrap(),
        1
    );
}

// ---- C-12: one item counts once in a batch ---------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn c12_the_same_item_twice_counts_once(pool: PgPool) {
    let w = world(pool).await;
    let task =
        w.s.task(w.milestone, 0, "Grade", d(12, 3), d(12, 5), Some(w.artist))
            .await
            .unwrap();
    for (i, end) in ["2026-12-06", "2026-12-07"].iter().enumerate() {
        audit(
            &w,
            w.lead,
            "task.updated",
            "task",
            task.as_uuid(),
            json!({"project": w.project, "source": "schedule",
                   "before": {"start": "2026-12-03", "end": "2026-12-05", "assignee": w.artist},
                   "after": {"start": "2026-12-03", "end": end, "assignee": w.artist}}),
            mins(i as i64),
        )
        .await;
    }
    fanout(&w, mins(1)).await;
    let email = of(&sends(&w).await, w.artist, "email");
    assert_eq!(email.len(), 1);
    assert_eq!(email[0].batch_count, 1, "one task moved twice is one item");
    deliver(&w, mins(11)).await;
    let sent = w.email.sent();
    assert_eq!(sent.len(), 1);
    assert_eq!(
        sent[0].subject, "Kestrel film: Grade now runs 3–7 Dec",
        "the latest dates"
    );
}

// ---- C-14: held while email is paused --------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn c14_email_is_held_while_paused_and_goes_after_resume(pool: PgPool) {
    let w = world(pool).await;
    sqlx::query(
        "insert into app.notify_channel_state (studio_id, channel, paused_at, paused_reason) \
         values ($1, 'email', $2, 'test')",
    )
    .bind(w.s.id.as_uuid())
    .bind(t0() - Duration::hours(1))
    .execute(&w.db.admin)
    .await
    .unwrap();
    share(&w, t0()).await;
    fanout(&w, t0()).await;
    let s = sends(&w).await;
    let email = &of(&s, w.riya, "email")[0];
    assert_eq!(email.status, "held", "{s:?}");
    assert!(email.skip_reason.is_none());
    deliver(&w, mins(5)).await;
    assert!(w.email.sent().is_empty(), "nothing while paused");
    assert_eq!(of(&sends(&w).await, w.riya, "email")[0].status, "held");
    // Resumed: the held email goes (re-checked first).
    sqlx::query("update app.notify_channel_state set resumed_at = $2 where studio_id = $1")
        .bind(w.s.id.as_uuid())
        .bind(mins(10))
        .execute(&w.db.admin)
        .await
        .unwrap();
    deliver(&w, mins(11)).await;
    assert!(w.email.sent().iter().any(|m| m.to == "riya@kestrel.com"));
}

// ---- P-4: clashes once per interval; the digest lists open ones ------------------------

async fn two_tasks(w: &World, from: chrono::NaiveDate, to: chrono::NaiveDate) {
    for (pos, name) in [(1, "Lighting pass"), (2, "Look dev")] {
        w.s.task(w.milestone, pos, name, from, to, Some(w.artist))
            .await
            .unwrap();
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn p4_a_clash_is_announced_once_per_interval(pool: PgPool) {
    let w = world(pool).await;
    two_tasks(&w, d(12, 8), d(12, 10)).await;
    let scan = |at| notify::clashes::scan(&w.notifier, at);
    assert_eq!(scan(ist(8, 9, 20)).await.unwrap(), 1);
    assert_eq!(
        scan(ist(9, 9, 20)).await.unwrap(),
        0,
        "not again the next day"
    );
    assert_eq!(scan(ist(10, 9, 20)).await.unwrap(), 0);
    // The interval changes: announced again.
    sqlx::query("update app.tasks set planned_end = $1 where name = 'Look dev'")
        .bind(d(12, 11))
        .execute(&w.db.admin)
        .await
        .unwrap();
    sqlx::query("update app.tasks set planned_end = $1 where name = 'Lighting pass'")
        .bind(d(12, 11))
        .execute(&w.db.admin)
        .await
        .unwrap();
    assert_eq!(scan(ist(10, 9, 21)).await.unwrap(), 1);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn p4_the_digest_lists_open_clashes(pool: PgPool) {
    let w = world(pool).await;
    two_tasks(&w, d(12, 8), d(12, 10)).await;
    let mut conn = w.notifier.acquire().await.unwrap();
    let people = db::notify_side::studio_principals(&mut conn, w.s.id, ist(9, 9, 0))
        .await
        .unwrap();
    let lead = people.into_iter().find(|p| p.user_id == w.lead).unwrap();
    let s = notify::digest::sections_for(&mut conn, &lead, d(12, 9))
        .await
        .unwrap();
    assert_eq!(s.clashes.len(), 1, "{s:?}");
    assert!(s.clashes[0].contains("Arjun Artist"), "{:?}", s.clashes);
    // Gone once it is fixed.
    sqlx::query(
        "update app.tasks set planned_start = $1, planned_end = $1 where name = 'Look dev'",
    )
    .bind(d(12, 14))
    .execute(&w.db.admin)
    .await
    .unwrap();
    let s = notify::digest::sections_for(&mut conn, &lead, d(12, 9))
        .await
        .unwrap();
    assert!(s.clashes.is_empty());
}

// ---- P-2 / C-4: decisions since the last summary ---------------------------------------

async fn record(w: &World, at: DateTime<Utc>, kind: &str, subject_kind: &str) {
    let subject = Uuid::now_v7();
    let rec =
        w.s.on_behalf(
            w.project,
            subject_kind,
            subject,
            "call",
            at.date_naive(),
            "Agreed on a call",
            w.lead,
        )
        .await
        .unwrap();
    w.s.history_row(
        w.project,
        kind,
        "studio",
        Some(w.lead),
        Some(rec),
        subject,
        at.date_naive(),
        json!({}),
    )
    .await
    .unwrap();
    sqlx::query("update app.on_behalf_records set recorded_at = $2 where id = $1")
        .bind(rec)
        .bind(at)
        .execute(&w.db.admin)
        .await
        .unwrap();
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn p2_the_digest_lists_decisions_since_the_last_summary(pool: PgPool) {
    let w = world(pool).await;
    sqlx::query("update app.milestones set status = 'done', completed_at = now()")
        .execute(&w.db.admin)
        .await
        .unwrap();
    // The Lead's last summary went on Fri 4 Dec at 09:00 IST.
    sqlx::query(
        "insert into app.notify_outbox (studio_id, source, action, data, at, dedupe_key, status) \
         values ($1, 'scan', 'digest', $2, $3, $4, 'done')",
    )
    .bind(w.s.id.as_uuid())
    .bind(json!({"event": "digest", "user": w.lead, "date": "2026-12-04", "text": "x"}))
    .bind(ist(4, 9, 0))
    .bind(format!("digest:{}:2026-12-04", w.lead))
    .execute(&w.db.admin)
    .await
    .unwrap();
    record(&w, ist(4, 8, 0), "plan_confirmed", "plan_confirmation").await;
    record(
        &w,
        ist(4, 15, 0),
        "date_change_approved",
        "date_change_decision",
    )
    .await;
    record(&w, ist(5, 15, 0), "plan_confirmed", "plan_confirmation").await;
    let mut conn = w.notifier.acquire().await.unwrap();
    let people = db::notify_side::studio_principals(&mut conn, w.s.id, ist(7, 9, 0))
        .await
        .unwrap();
    let lead = people.into_iter().find(|p| p.user_id == w.lead).unwrap();
    // Mon 7 Dec: Friday afternoon's and Saturday's decisions, not Friday morning's (already told).
    let s = notify::digest::sections_for(&mut conn, &lead, d(12, 7))
        .await
        .unwrap();
    assert_eq!(s.recorded_yesterday.len(), 2, "{s:?}");
}

// ---- Rulings: MilestoneDone dropped; reminders merged per person per day ----------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn milestone_done_is_not_announced(pool: PgPool) {
    let w = world(pool).await;
    let delivery =
        w.s.milestone(
            w.project,
            1,
            "Delivery",
            domain::planning::MilestoneKind::Delivery,
            d(12, 4),
            d(12, 7),
        )
        .await
        .unwrap();
    audit(
        &w,
        w.lead,
        "milestone.status",
        "milestone",
        delivery.as_uuid(),
        json!({"project": w.project, "status": "done"}),
        t0(),
    )
    .await;
    fanout(&w, t0()).await;
    assert!(notices(&w).await.is_empty());
    assert!(sends(&w).await.is_empty());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn reminders_are_one_message_per_person_per_day(pool: PgPool) {
    let w = world(pool).await;
    // Lou in IST: a client behind IST also has an evening message of the due day (D15).
    set_tz(&w, w.lou, "Asia/Kolkata").await;
    // A review due Fri 4 Dec and a plan sent Tue 1 Dec (due Thu 3 Dec): on Thu 3 Dec Riya
    // has two reminders (day before, due day).
    sqlx::query(
        "update app.versions set review_opened_at = $2, feedback_due_on = $3 where id = $1",
    )
    .bind(w.version)
    .bind(ist(1, 9, 0))
    .bind(d(12, 4))
    .execute(&w.db.admin)
    .await
    .unwrap();
    // A sent plan is the snapshot and the project's plan status (Plan 6's rule needs both).
    sqlx::query("update app.projects set plan_status = 'sent' where id = $1")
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
    .bind(ist(1, 9, 0))
    .execute(&w.db.admin)
    .await
    .unwrap();
    let now = ist(3, 9, 31);
    assert_eq!(notify::reminders::scan(&w.notifier, now).await.unwrap(), 2);
    fanout(&w, now).await;
    // Two notices (each opens its own page), one email and one WhatsApp message.
    assert_eq!(notices_of(&notices(&w).await, w.riya).len(), 2);
    let s = sends(&w).await;
    let email = of(&s, w.riya, "email");
    let wa = of(&s, w.riya, "whatsapp");
    assert_eq!((email.len(), wa.len()), (1, 1), "{s:?}");
    assert_eq!(email[0].batch_count, 2);
    deliver(&w, now + Duration::minutes(10)).await;
    let mails: Vec<_> = w
        .email
        .sent()
        .into_iter()
        .filter(|m| m.to == "riya@kestrel.com")
        .collect();
    assert_eq!(mails.len(), 1);
    assert!(
        mails[0].text.contains("review Lighting") && mails[0].text.contains("confirm the plan"),
        "{}",
        mails[0].text
    );
    let msgs: Vec<_> =
        w.wa.messages()
            .into_iter()
            .filter(|m| m.to_e164 == "+919800000010")
            .collect();
    assert_eq!(msgs.len(), 1);
    assert_eq!(msgs[0].template, "xp_reminder");
}

// ---- P-7: one-click unsubscribe keeps a way to reach the person ------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn p7_unsubscribe_keeps_the_last_working_channel(pool: PgPool) {
    let w = world(pool).await;
    let mut conn = w.db.app.acquire().await.unwrap();
    // Riya has WhatsApp: her "recorded for you" email can be stopped.
    assert_eq!(
        unsubscribe::apply(&mut conn, w.riya, Category::RecordedForYou, Channel::Email)
            .await
            .unwrap(),
        Unsubscribed::Done
    );
    // The viewer has no phone: email is the only way, so it stays on.
    assert_eq!(
        unsubscribe::apply(
            &mut conn,
            w.viewer,
            Category::RecordedForYou,
            Channel::Email
        )
        .await
        .unwrap(),
        Unsubscribed::LastChannel
    );
    // Lou opted out of WhatsApp: the same.
    sqlx::query(
        "update app.notify_profiles set whatsapp_opted_out_at = $2, whatsapp_opt_out_source = 'whatsapp_reply' \
         where user_id = $1",
    )
    .bind(w.lou.as_uuid())
    .bind(t0())
    .execute(&w.db.admin)
    .await
    .unwrap();
    assert_eq!(
        unsubscribe::apply(&mut conn, w.lou, Category::RecordedForYou, Channel::Email)
            .await
            .unwrap(),
        Unsubscribed::LastChannel
    );
    // Other categories stop as before; an unknown person is not found.
    assert_eq!(
        unsubscribe::apply(&mut conn, w.viewer, Category::Reviews, Channel::Email)
            .await
            .unwrap(),
        Unsubscribed::Done
    );
    assert_eq!(
        unsubscribe::apply(
            &mut conn,
            UserId(Uuid::now_v7()),
            Category::Reviews,
            Channel::Email
        )
        .await
        .unwrap(),
        Unsubscribed::NotFound
    );
}

// ---- QA round ---------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn qa4_a_cancelled_message_takes_its_notice_with_it(pool: PgPool) {
    let w = world(pool).await;
    share(&w, t0()).await;
    fanout(&w, t0()).await;
    assert_eq!(notices_of(&notices(&w).await, w.riya).len(), 1);
    sqlx::query("update app.versions set visibility = 'internal' where id = $1")
        .bind(w.version)
        .execute(&w.db.admin)
        .await
        .unwrap();
    deliver(&w, mins(1)).await;
    // No longer true: the bell does not say it either.
    assert!(notices_of(&notices(&w).await, w.riya).is_empty());
}

async fn date_request(w: &World) -> Uuid {
    sqlx::query_scalar(
        "insert into app.date_change_requests (studio_id, project_id, milestone_id, from_date, to_date, reason, requested_by, requested_at) \
         values ($1, $2, $3, $4, $5, 'The pack shots arrived late', $6, $7) returning id",
    )
    .bind(w.s.id.as_uuid())
    .bind(w.project.as_uuid())
    .bind(w.milestone.as_uuid())
    .bind(d(12, 10))
    .bind(d(12, 14))
    .bind(w.lead.as_uuid())
    .bind(t0())
    .fetch_one(&w.db.admin)
    .await
    .unwrap()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn qa5_an_answered_request_no_longer_asks_for_an_answer(pool: PgPool) {
    let w = world(pool).await;
    let request = date_request(&w).await;
    audit(
        &w,
        w.lead,
        "date_change.requested",
        "date_change_request",
        request,
        json!({"project": w.project, "milestone": w.milestone}),
        t0(),
    )
    .await;
    fanout(&w, t0()).await;
    sqlx::query(
        "update app.date_change_requests set status = 'approved', decided_by = $2, decided_at = $3, \
           decision_note = 'Fine by us' where id = $1",
    )
    .bind(request)
    .bind(w.riya.as_uuid())
    .bind(mins(5))
    .execute(&w.db.admin)
    .await
    .unwrap();
    audit(
        &w,
        w.riya,
        "date_change.approved",
        "date_change_request",
        request,
        json!({"project": w.project, "to": "2026-12-14"}),
        mins(5),
    )
    .await;
    fanout(&w, mins(5)).await;
    let all = notices(&w).await;
    let asked: Vec<_> = all
        .iter()
        .filter(|n| n.2 == "date_change_requested")
        .collect();
    assert!(!asked.is_empty());
    for n in asked {
        assert!(!n.4.contains("Approve or decline"), "{n:?}");
        assert!(n.4.contains("approved"), "{n:?}");
    }
    // QA-10: the Lead reads the client's note.
    let lead = all
        .iter()
        .find(|n| n.2 == "date_change_answered" && n.1 == w.lead.as_uuid())
        .expect("the Lead hears the answer");
    assert!(lead.4.contains("Fine by us"), "{lead:?}");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn qa6_a_task_created_with_an_assignee_is_announced(pool: PgPool) {
    let w = world(pool).await;
    let task =
        w.s.task(w.milestone, 0, "Grade", d(12, 3), d(12, 5), Some(w.artist))
            .await
            .unwrap();
    audit(
        &w,
        w.lead,
        "task.created",
        "task",
        task.as_uuid(),
        json!({"project": w.project,
               "after": {"start": "2026-12-03", "end": "2026-12-05", "assignee": w.artist}}),
        t0(),
    )
    .await;
    fanout(&w, settled(t0())).await;
    let mine = notices_of(&notices(&w).await, w.artist);
    assert_eq!(mine.len(), 1);
    assert_eq!(mine[0].2, "assigned_to_you");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn qa7_the_digest_opens_the_home_page(pool: PgPool) {
    let w = world(pool).await;
    sqlx::query(
        "insert into app.notify_outbox (studio_id, source, action, data, at, dedupe_key) \
         values ($1, 'scan', 'digest', $2, $3, 'digest:x')",
    )
    .bind(w.s.id.as_uuid())
    .bind(json!({"event": "digest", "user": w.lead, "date": "2026-12-01", "text": "Waiting on the client\n- x"}))
    .bind(t0())
    .execute(&w.db.admin)
    .await
    .unwrap();
    fanout(&w, t0()).await;
    deliver(&w, t0()).await;
    let mail = w
        .email
        .sent()
        .into_iter()
        .find(|m| m.to == "lena@xperie.nz")
        .unwrap();
    assert!(
        mail.text
            .contains(&format!("Open it in the portal: {ORIGIN}/\n")),
        "{}",
        mail.text
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn qa8_an_over_limit_round_is_one_message_to_the_deciders(pool: PgPool) {
    let w = world(pool).await;
    let round = w.s.round(w.version, 1, w.riya, true, None).await.unwrap();
    audit(
        &w,
        w.riya,
        "round.sent",
        "round",
        round,
        json!({"project": w.project, "extra": true, "comment_count": 2}),
        t0(),
    )
    .await;
    fanout(&w, t0()).await;
    // The Lead can decide extra rounds: the extra-round request tells them; the round's own
    // arrival (which would say the same) does not.
    let lead = notices_of(&notices(&w).await, w.lead);
    assert!(lead.iter().all(|n| n.2 != "feedback_arrived"), "{lead:?}");
    // The assigned artist, who cannot decide, still hears the round.
    assert!(
        notices_of(&notices(&w).await, w.artist)
            .iter()
            .any(|n| n.2 == "feedback_arrived")
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn qa10_plan_sent_says_when_it_is_due(pool: PgPool) {
    let w = world(pool).await;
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
    fanout(&w, t0()).await;
    let n = notices_of(&notices(&w).await, w.riya);
    // Sent Tue 1 Dec: due two working days later, Thu 3 Dec.
    assert!(n[0].4.contains("Thu 3 Dec"), "{n:?}");
}
