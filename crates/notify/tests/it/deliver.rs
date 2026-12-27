//! S1: delivery. Claimed sends are re-checked, sent through the providers outside any
//! transaction, retried with backoff, fall back from WhatsApp to email, and end with their
//! payload cleared.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration as StdDuration;

use crate::common::*;
use async_trait::async_trait;
use chrono::{Duration, TimeZone, Utc};
use notify::deliver::{claim_sends, retry_delay};
use providers::{
    EmailMessage, EmailSender, ProviderError, ProviderMessageId, TemplateMessage, WhatsAppSender,
};
use serde_json::json;
use sqlx::PgPool;

/// A sender that answers from a script (then succeeds), recording what it was asked to send.
#[derive(Clone, Default)]
struct Scripted {
    script: Arc<Mutex<VecDeque<Result<(), ProviderError>>>>,
    calls: Arc<Mutex<u32>>,
}

impl Scripted {
    fn with(results: Vec<Result<(), ProviderError>>) -> Self {
        Scripted {
            script: Arc::new(Mutex::new(results.into())),
            calls: Arc::default(),
        }
    }

    fn next(&self) -> providers::Result<ProviderMessageId> {
        let mut calls = self.calls.lock().unwrap();
        *calls += 1;
        match self.script.lock().unwrap().pop_front() {
            Some(Err(e)) => Err(e),
            _ => Ok(ProviderMessageId(format!("scripted-{calls}"))),
        }
    }

    fn calls(&self) -> u32 {
        *self.calls.lock().unwrap()
    }
}

#[async_trait]
impl EmailSender for Scripted {
    async fn send(&self, _msg: EmailMessage) -> providers::Result<ProviderMessageId> {
        self.next()
    }
}

#[async_trait]
impl WhatsAppSender for Scripted {
    async fn send_template(
        &self,
        _to: &str,
        _template: &str,
        _params: Vec<String>,
    ) -> providers::Result<ProviderMessageId> {
        self.next()
    }

    async fn send_message(&self, _m: &TemplateMessage) -> providers::Result<ProviderMessageId> {
        self.next()
    }
}

fn transient() -> Result<(), ProviderError> {
    Err(ProviderError::Unavailable("http 503".into()))
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn sends_with_fake_and_records_provider_id(pool: PgPool) {
    let w = world(pool).await;
    share(&w, t0()).await;
    fanout(&w, t0()).await;
    let r = deliver(&w, t0()).await;
    assert_eq!(r.sent, 4);

    let notice = notices_of(&notices(&w).await, w.riya)[0].0;
    let wa: Vec<_> =
        w.wa.messages()
            .into_iter()
            .filter(|m| m.to_e164 == "+919800000010")
            .collect();
    assert_eq!(wa.len(), 1);
    assert_eq!(wa[0].template, "xp_review_ready");
    assert_eq!(wa[0].language, "en");
    assert_eq!(
        wa[0].body,
        vec![
            "Riya",
            "Kestrel film",
            "Lighting, Version 3",
            "by Fri 4 Dec"
        ]
    );
    assert_eq!(
        wa[0].url_suffix.as_deref(),
        Some(notice.to_string().as_str())
    );

    let email: Vec<_> = w
        .email
        .sent()
        .into_iter()
        .filter(|m| m.to == "riya@kestrel.com")
        .collect();
    assert_eq!(email.len(), 1);
    assert_eq!(
        email[0].subject,
        // UX review 11.6.
        "Kestrel film: Lighting, Version 3 is ready for you"
    );
    assert!(email[0].text.contains(&format!("{ORIGIN}/n/{notice}")));

    for s in sends(&w).await {
        assert_eq!(s.status, "sent");
        assert!(s.provider_message_id.is_some());
        assert!(!s.has_payload);
        assert_eq!(s.attempts, 1);
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn email_uses_notify_from_set_and_reply_to(pool: PgPool) {
    let w = world(pool).await;
    share(&w, t0()).await;
    fanout(&w, t0()).await;
    deliver(&w, t0()).await;
    let m = w
        .email
        .sent()
        .into_iter()
        .find(|m| m.to == "riya@kestrel.com")
        .unwrap();
    assert_eq!(m.from.as_deref(), Some("updates@mail.xperie.nz"));
    assert_eq!(m.configuration_set.as_deref(), Some("xp-notify"));
    // UX review 11.1, 11.6: a reply goes to the studio person the client sees (no contact is
    // named here, so the Admin, Ada).
    assert_eq!(m.reply_to.as_deref(), Some("ada@xperie.nz"));
    let header = |name: &str| {
        m.headers
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.clone())
    };
    let unsub = header("List-Unsubscribe").expect("List-Unsubscribe");
    assert!(unsub.starts_with(&format!("<{ORIGIN}/api/notify/unsubscribe?")));
    assert!(unsub.contains("c=reviews") && unsub.contains("ch=email"));
    assert_eq!(
        header("List-Unsubscribe-Post").as_deref(),
        Some("List-Unsubscribe=One-Click")
    );
    assert!(
        m.html
            .as_deref()
            .unwrap()
            .contains("/settings/notifications")
    );
}

#[test]
fn retry_delays() {
    let m = |n: u64| Some(StdDuration::from_secs(n * 60));
    assert_eq!(retry_delay(1), m(1));
    assert_eq!(retry_delay(2), m(5));
    assert_eq!(retry_delay(3), m(30));
    assert_eq!(retry_delay(4), m(120));
    assert_eq!(retry_delay(5), m(360));
    assert_eq!(retry_delay(6), None);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn retry_schedule(pool: PgPool) {
    let mut w = world(pool).await;
    w.cfg.whatsapp_live = false;
    w.senders.whatsapp_live = false;
    // Riya only (Lou and the viewer leave), email only.
    sqlx::query("update app.project_members set status = 'removed' where user_id <> $1")
        .bind(w.riya.as_uuid())
        .execute(&w.db.admin)
        .await
        .unwrap();
    let flaky = Scripted::with(vec![
        transient(),
        transient(),
        transient(),
        transient(),
        transient(),
    ]);
    w.senders.email = Arc::new(flaky.clone());
    share(&w, t0()).await;
    fanout(&w, t0()).await;
    let mut now = t0();
    for attempt in 1..=5u32 {
        let r = deliver(&w, now).await;
        assert_eq!(r.retried, 1, "attempt {attempt}");
        let s = &of(&sends(&w).await, w.riya, "email")[0];
        assert_eq!(s.status, "queued");
        assert!(s.has_payload);
        let wait = Duration::from_std(retry_delay(attempt).unwrap()).unwrap();
        assert_eq!(s.send_after, now + wait);
        // Not before its time.
        assert_eq!(
            deliver(&w, now + wait - Duration::seconds(1)).await.retried,
            0
        );
        now += wait;
    }
    assert_eq!(deliver(&w, now).await.sent, 1);
    assert_eq!(flaky.calls(), 6);
    let s = &of(&sends(&w).await, w.riya, "email")[0];
    assert_eq!((s.status.as_str(), s.attempts), ("sent", 6));

    // Six transient failures in a row: failed (an admin alert this time, by email).
    let always = Scripted::with((0..6).map(|_| transient()).collect());
    w.senders.email = Arc::new(always.clone());
    let mut conn = w.notifier.acquire().await.unwrap();
    notify::alerts::raise(
        &mut conn,
        &notify::alerts::AdminAlert {
            kind: notify::alerts::AlertKind::DiskFull,
            dedupe_key: "disk".into(),
            title: "Disk full".into(),
            detail: "Free space.".into(),
        },
        now,
    )
    .await
    .unwrap();
    drop(conn);
    fanout(&w, now).await;
    for attempt in 1..=6u32 {
        deliver(&w, now).await;
        if let Some(wait) = retry_delay(attempt) {
            now += Duration::from_std(wait).unwrap();
        }
    }
    let s = &of(&sends(&w).await, w.admin, "email")[0];
    assert_eq!(s.status, "failed");
    assert_eq!(s.attempts, 6);
    assert!(!s.has_payload);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn rejection_is_final(pool: PgPool) {
    let mut w = world(pool).await;
    let reject = Scripted::with(vec![
        Err(ProviderError::Rejected("ses error MessageRejected".into())),
        Err(ProviderError::Rejected("ses error MessageRejected".into())),
    ]);
    w.senders.email = Arc::new(reject.clone());
    share(&w, t0()).await;
    fanout(&w, t0()).await;
    let r = deliver(&w, t0()).await;
    assert_eq!(r.failed, 2);
    let s = sends(&w).await;
    for user in [w.riya, w.lou] {
        let e = &of(&s, user, "email")[0];
        assert_eq!(e.status, "failed");
        assert_eq!(e.attempts, 1);
        assert!(e.last_error.as_deref().unwrap().contains("rejected"));
        // Email never falls back to WhatsApp (which went anyway).
        assert_eq!(of(&s, user, "whatsapp")[0].status, "sent");
    }
    assert_eq!(deliver(&w, t0() + Duration::hours(7)).await.sent, 0);
    assert_eq!(reject.calls(), 2);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn fallback_to_email_ignores_email_mute(pool: PgPool) {
    let mut w = world(pool).await;
    mute(&w, w.riya, "reviews", "email").await;
    let reject = Scripted::with(vec![
        Err(ProviderError::Rejected(
            "whatsapp http 400, meta error 132001/0".into(),
        )),
        Err(ProviderError::Rejected(
            "whatsapp http 400, meta error 132001/0".into(),
        )),
    ]);
    w.senders.whatsapp = Arc::new(reject);
    share(&w, t0()).await;
    fanout(&w, t0()).await;
    let r = deliver(&w, t0()).await;
    assert_eq!(r.fell_back, 1);
    let s = sends(&w).await;
    let wa = &of(&s, w.riya, "whatsapp")[0];
    assert_eq!(wa.status, "failed");
    let emails = of(&s, w.riya, "email");
    // The muted email was skipped; the fallback goes anyway (WhatsApp was the chosen channel).
    assert_eq!(emails.len(), 2);
    assert_eq!(emails[0].skip_reason.as_deref(), Some("muted"));
    assert_eq!(emails[1].fallback_of, Some(wa.id));
    deliver(&w, t0()).await;
    let s = sends(&w).await;
    assert_eq!(of(&s, w.riya, "email")[1].status, "sent");
    // Lou already had an email queued: no second email for the same event.
    assert_eq!(of(&s, w.lou, "email").len(), 1);
    assert_eq!(
        w.email
            .sent()
            .iter()
            .filter(|m| m.to == "riya@kestrel.com")
            .count(),
        1
    );
}

/// Round 6 (4.1): Meta answered `200 {}` (a yes without a message id, which the Meta adapter
/// reports as `ACCEPTED_UNREADABLE`): the notice most likely went, so it ends as sent,
/// unconfirmed, once. No retry sends the client a second copy, and no email fallback either.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_whatsapp_meta_accepted_without_an_id_is_never_sent_again(pool: PgPool) {
    let mut w = world(pool).await;
    let unreadable = || {
        Err(ProviderError::Unavailable(
            providers::whatsapp::ACCEPTED_UNREADABLE.into(),
        ))
    };
    let meta = Scripted::with(vec![unreadable(), unreadable()]);
    w.senders.whatsapp = Arc::new(meta.clone());
    share(&w, t0()).await;
    fanout(&w, t0()).await;
    let r = deliver(&w, t0()).await;
    assert_eq!((r.retried, r.failed, r.fell_back), (0, 0, 0));
    let wa_sends = meta.calls();
    let s = sends(&w).await;
    // One call per WhatsApp send, no more (round 7, tc #7).
    let wa_rows = s.iter().filter(|x| x.channel == "whatsapp").count();
    assert_eq!(usize::try_from(wa_sends).unwrap(), wa_rows);
    let wa = &of(&s, w.riya, "whatsapp")[0];
    assert_eq!(wa.status, "sent");
    assert_eq!(wa.attempts, 1);
    assert!(wa.provider_message_id.is_none());
    assert!(!wa.has_payload);
    assert_eq!(
        wa.last_error.as_deref(),
        Some(
            format!(
                "provider unavailable: {}",
                providers::whatsapp::ACCEPTED_UNREADABLE
            )
            .as_str()
        )
    );
    // No email in WhatsApp's place: Riya has her own email only.
    assert!(
        of(&s, w.riya, "email")
            .iter()
            .all(|e| e.fallback_of.is_none())
    );
    // Hours later nothing is sent again.
    for h in [1, 7, 24] {
        deliver(&w, t0() + Duration::hours(h)).await;
    }
    assert_eq!(meta.calls(), wa_sends);
}

/// Round 7 (4.1): a WhatsApp send that timed out (or met a 5xx, or a dropped connection) may have
/// reached Meta. It ends as sent, unconfirmed, after one call: no retry that sends the client a
/// second copy, and no email in its place. Admin health counts it as sent, never as failed.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_whatsapp_timeout_is_sent_unconfirmed_after_one_call(pool: PgPool) {
    let mut w = world(pool).await;
    let timeout = || {
        Err(ProviderError::Unavailable(
            "whatsapp request failed: operation timed out".into(),
        ))
    };
    let meta = Scripted::with(vec![
        timeout(),
        Err(ProviderError::Unavailable(
            "whatsapp http 503, meta error 0/0".into(),
        )),
    ]);
    w.senders.whatsapp = Arc::new(meta.clone());
    share(&w, t0()).await;
    fanout(&w, t0()).await;
    let r = deliver(&w, t0()).await;
    assert_eq!((r.retried, r.failed, r.fell_back), (0, 0, 0));
    let s = sends(&w).await;
    let wa: Vec<_> = s.iter().filter(|x| x.channel == "whatsapp").collect();
    assert_eq!(wa.len(), 2);
    assert_eq!(meta.calls(), 2);
    for x in &wa {
        assert_eq!((x.status.as_str(), x.attempts), ("sent", 1));
        assert!(x.last_error.is_some());
        assert!(!x.has_payload);
    }
    assert!(s.iter().all(|x| x.fallback_of.is_none()));
    for h in [1, 7, 24] {
        deliver(&w, t0() + Duration::hours(h)).await;
    }
    assert_eq!(meta.calls(), 2);

    // Admin health's counts: sent WhatsApp (the daily unique limit) and failed sends.
    let (sent, failed): (i64, i64) = sqlx::query_as(
        "select count(distinct user_id) filter (where status in ('sent', 'delivered')), \
                count(*) filter (where status = 'failed') \
         from app.notify_sends where channel = 'whatsapp'",
    )
    .fetch_one(&w.db.admin)
    .await
    .unwrap();
    assert_eq!((sent, failed), (2, 0));
}

/// Round 7 (4.1): "too many requests" (a 429, or Meta's rate-limit codes) and a connection that
/// never opened sent nothing, so those are tried again.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_whatsapp_429_or_a_failed_connect_is_retried(pool: PgPool) {
    let mut w = world(pool).await;
    let meta = Scripted::with(vec![
        Err(ProviderError::Unavailable(
            "whatsapp http 429, meta error 130429/0".into(),
        )),
        Err(ProviderError::Unavailable(format!(
            "{}: connection refused",
            providers::whatsapp::CONNECT_FAILED
        ))),
    ]);
    w.senders.whatsapp = Arc::new(meta.clone());
    share(&w, t0()).await;
    fanout(&w, t0()).await;
    let r = deliver(&w, t0()).await;
    assert_eq!(r.retried, 2);
    assert_eq!(meta.calls(), 2);
    let wa: Vec<_> = sends(&w)
        .await
        .into_iter()
        .filter(|x| x.channel == "whatsapp")
        .collect();
    assert!(wa.iter().all(|x| x.status == "queued" && x.has_payload));
    let later = t0() + Duration::from_std(retry_delay(1).unwrap()).unwrap();
    assert_eq!(deliver(&w, later).await.sent, 2);
    assert_eq!(meta.calls(), 4);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn opted_out_never_gets_whatsapp(pool: PgPool) {
    let w = world(pool).await;
    sqlx::query(
        "update app.notify_profiles set whatsapp_opted_out_at = $2, whatsapp_opt_out_source = 'portal' \
         where user_id = $1",
    )
    .bind(w.riya.as_uuid())
    .bind(t0() - Duration::hours(1))
    .execute(&w.db.admin)
    .await
    .unwrap();
    share(&w, t0()).await;
    fanout(&w, t0()).await;
    let s = sends(&w).await;
    let wa = &of(&s, w.riya, "whatsapp")[0];
    assert_eq!(wa.skip_reason.as_deref(), Some("opted_out"));
    // The email already queued covers the fallback.
    assert_eq!(of(&s, w.riya, "email").len(), 1);

    // Lou replies STOP after the fan-out, before the send: honoured at delivery.
    sqlx::query("select app.notify_whatsapp_event('+13105550100', 'stop', $1)")
        .bind(t0())
        .execute(&w.db.admin)
        .await
        .unwrap();
    // A send queued before the opt-out function ran would be caught at delivery too.
    deliver(&w, t0()).await;
    assert!(
        w.wa.messages()
            .iter()
            .all(|m| m.to_e164 != "+919800000010" && m.to_e164 != "+13105550100")
    );
    assert_eq!(w.email.sent().len(), 2);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn no_consent_waits_for_notice(pool: PgPool) {
    let w = world(pool).await;
    sqlx::query("update app.notify_profiles set whatsapp_informed_at = null where user_id = $1")
        .bind(w.riya.as_uuid())
        .execute(&w.db.admin)
        .await
        .unwrap();
    share(&w, t0()).await;
    fanout(&w, t0()).await;
    let s = sends(&w).await;
    assert_eq!(
        of(&s, w.riya, "whatsapp")[0].skip_reason.as_deref(),
        Some("no_consent")
    );
    deliver(&w, t0()).await;
    assert!(w.email.sent().iter().any(|m| m.to == "riya@kestrel.com"));
    assert!(w.wa.messages().iter().all(|m| m.to_e164 != "+919800000010"));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn relevance_cancels_stale_sends(pool: PgPool) {
    let w = world(pool).await;
    // (1) Shared at 22:00 IST, unshared during the night: the morning message is cancelled.
    let night = Utc.with_ymd_and_hms(2026, 12, 1, 16, 30, 0).unwrap();
    share(&w, night).await;
    fanout(&w, night).await;
    sqlx::query("update app.versions set visibility = 'internal', unshared_at = $2 where id = $1")
        .bind(w.version)
        .bind(night + Duration::hours(1))
        .execute(&w.db.admin)
        .await
        .unwrap();
    let morning = Utc.with_ymd_and_hms(2026, 12, 2, 3, 30, 0).unwrap();
    let r = deliver(&w, morning).await;
    assert_eq!(r.cancelled, 4);
    for s in sends(&w).await {
        assert_eq!(s.status, "cancelled");
        assert_eq!(s.cancel_reason.as_deref(), Some("version_unshared"));
        assert!(!s.has_payload);
    }
    // QA-4: the in-app notices go too (no longer true).
    assert_eq!(notices(&w).await.len(), 0);

    // (2) A plan sent at night and confirmed before its message goes.
    sqlx::query("update app.projects set plan_status = 'sent' where id = $1")
        .bind(w.project.as_uuid())
        .execute(&w.db.admin)
        .await
        .unwrap();
    let snapshot: uuid::Uuid = sqlx::query_scalar(
        "insert into app.plan_snapshots (studio_id, project_id, version, status, content, sent_by, sent_at) \
         values ($1, $2, 1, 'sent', '{}', $3, $4) returning id",
    )
    .bind(w.s.id.as_uuid())
    .bind(w.project.as_uuid())
    .bind(w.lead.as_uuid())
    .bind(night)
    .fetch_one(&w.db.admin)
    .await
    .unwrap();
    audit(
        &w,
        w.lead,
        "plan.sent",
        "project",
        w.project.as_uuid(),
        json!({"version": 1}),
        night,
    )
    .await;
    // (3) A date change asked at night, then recorded as approved on the client's behalf.
    let request: uuid::Uuid = sqlx::query_scalar(
        "insert into app.date_change_requests (studio_id, project_id, milestone_id, from_date, to_date, reason, requested_by, requested_at) \
         values ($1, $2, $3, $4, $5, 'The pack shots arrived late', $6, $7) returning id",
    )
    .bind(w.s.id.as_uuid())
    .bind(w.project.as_uuid())
    .bind(w.milestone.as_uuid())
    .bind(d(12, 10))
    .bind(d(12, 14))
    .bind(w.lead.as_uuid())
    .bind(night)
    .fetch_one(&w.db.admin)
    .await
    .unwrap();
    audit(
        &w,
        w.lead,
        "date_change.requested",
        "date_change_request",
        request,
        json!({"project": w.project, "milestone": w.milestone, "from": "2026-12-10", "to": "2026-12-14"}),
        night,
    )
    .await;
    fanout(&w, night).await;
    let pending = |s: &[SendView], event: &str| {
        s.iter()
            .filter(|x| x.event == event && x.status == "held")
            .count()
    };
    let s = sends(&w).await;
    assert_eq!(pending(&s, "plan_sent"), 4);
    assert_eq!(pending(&s, "date_change_requested"), 4);
    sqlx::query("update app.plan_snapshots set status = 'confirmed', confirmed_by = $2, confirmed_at = $3 where id = $1")
        .bind(snapshot)
        .bind(w.riya.as_uuid())
        .bind(night + Duration::hours(2))
        .execute(&w.db.admin)
        .await
        .unwrap();
    sqlx::query("update app.projects set plan_status = 'confirmed' where id = $1")
        .bind(w.project.as_uuid())
        .execute(&w.db.admin)
        .await
        .unwrap();
    sqlx::query("update app.date_change_requests set status = 'approved', decided_by = $2, decided_at = $3 where id = $1")
        .bind(request)
        .bind(w.lead.as_uuid())
        .bind(night + Duration::hours(2))
        .execute(&w.db.admin)
        .await
        .unwrap();
    deliver(&w, morning).await;
    let s = sends(&w).await;
    for x in s.iter().filter(|x| x.event == "plan_sent") {
        assert_eq!(x.cancel_reason.as_deref(), Some("plan_answered"));
    }
    for x in s.iter().filter(|x| x.event == "date_change_requested") {
        assert_eq!(x.cancel_reason.as_deref(), Some("request_answered"));
    }
    assert!(w.email.sent().is_empty());
    assert!(w.wa.messages().is_empty());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn crash_mid_call_sends_at_most_twice(pool: PgPool) {
    let w = world(pool).await;
    sqlx::query("update app.project_members set status = 'removed' where user_id <> $1")
        .bind(w.riya.as_uuid())
        .execute(&w.db.admin)
        .await
        .unwrap();
    share(&w, t0()).await;
    fanout(&w, t0()).await;
    // A notifier claims the sends, calls the provider, and dies before writing the result.
    let claimed = claim_sends(&w.notifier, t0(), 20).await.unwrap();
    assert_eq!(claimed.len(), 2);
    for s in &claimed {
        if s.channel == domain::notify::catalogue::Channel::Email {
            w.email
                .send(EmailMessage {
                    to: "riya@kestrel.com".into(),
                    subject: "first copy".into(),
                    ..Default::default()
                })
                .await
                .unwrap();
        }
    }
    // While the lease runs nothing is sent again.
    let lease = notify::deliver::lease_secs(20);
    assert_eq!(
        deliver(&w, t0() + Duration::seconds(lease - 1)).await.sent,
        0
    );
    // After it expires the send is retried: a second copy at most (documented).
    let later = t0() + Duration::seconds(lease + 1);
    let r = deliver(&w, later).await;
    assert_eq!(r.sent, 2);
    let copies = w
        .email
        .sent()
        .iter()
        .filter(|m| m.to == "riya@kestrel.com")
        .count();
    assert_eq!(copies, 2);
    let e = &of(&sends(&w).await, w.riya, "email")[0];
    assert_eq!((e.status.as_str(), e.attempts), ("sent", 2));
    // And never a third.
    deliver(&w, later + Duration::hours(1)).await;
    assert_eq!(w.email.sent().len(), 2);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn daily_unique_limit_falls_back_and_alerts_once(pool: PgPool) {
    let mut w = world(pool).await;
    // 90% of 2 is 1 unique recipient per rolling 24 h.
    w.cfg.daily_unique_limit = 2;
    share(&w, t0()).await;
    fanout(&w, t0()).await;
    let r = deliver(&w, t0()).await;
    assert_eq!(r.skipped, 1);
    let s = sends(&w).await;
    let wa_sent: Vec<_> = s
        .iter()
        .filter(|x| x.channel == "whatsapp" && x.status == "sent")
        .collect();
    assert_eq!(wa_sent.len(), 1);
    let limited: Vec<_> = s
        .iter()
        .filter(|x| x.skip_reason.as_deref() == Some("daily_limit"))
        .collect();
    assert_eq!(limited.len(), 1);
    // The person kept off WhatsApp already had an email: no second one.
    let alerts = |w: &World| {
        let pool = w.db.admin.clone();
        async move {
            sqlx::query_scalar::<_, i64>(
                "select count(*) from app.notify_outbox where source = 'alert' and action = 'whatsapp_limit_near'",
            )
            .fetch_one(&pool)
            .await
            .unwrap()
        }
    };
    assert_eq!(alerts(&w).await, 1);
    // Another new recipient (the Admin, for an alert) is limited too; still one alert a day.
    let mut conn = w.notifier.acquire().await.unwrap();
    notify::alerts::raise(
        &mut conn,
        &notify::alerts::AdminAlert {
            kind: notify::alerts::AlertKind::DiskFull,
            dedupe_key: "disk".into(),
            title: "Disk full".into(),
            detail: "Free space.".into(),
        },
        mins(400),
    )
    .await
    .unwrap();
    drop(conn);
    fanout(&w, mins(400)).await;
    deliver(&w, mins(400)).await;
    assert_eq!(alerts(&w).await, 1);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn stand_in_on_public_origin_is_failed(pool: PgPool) {
    let mut w = world(pool).await;
    w.senders.stand_in_email = true;
    w.senders.stand_in_whatsapp = true;
    share(&w, t0()).await;
    fanout(&w, t0()).await;
    deliver(&w, t0()).await;
    deliver(&w, t0()).await;
    let s = sends(&w).await;
    assert!(s.iter().all(|x| x.status == "failed"), "{s:?}");
    assert!(
        s.iter()
            .all(|x| x.last_error.as_deref() == Some("stand_in_provider"))
    );
    assert!(w.email.sent().is_empty());
    assert!(w.wa.messages().is_empty());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn channel_off_skips(pool: PgPool) {
    let mut w = world(pool).await;
    w.cfg.email_live = false;
    w.cfg.whatsapp_live = false;
    w.senders.email_live = false;
    w.senders.whatsapp_live = false;
    share(&w, t0()).await;
    fanout(&w, t0()).await;
    let s = sends(&w).await;
    assert!(!s.is_empty());
    assert!(
        s.iter()
            .all(|x| x.status == "skipped" && x.skip_reason.as_deref() == Some("channel_off")),
        "{s:?}"
    );
    // In-app still works.
    assert_eq!(notices(&w).await.len(), 2);
    deliver(&w, t0()).await;
    assert!(w.email.sent().is_empty());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn payload_cleared_when_final(pool: PgPool) {
    let w = world(pool).await;
    mute(&w, w.lou, "reviews", "whatsapp").await;
    share(&w, t0()).await;
    fanout(&w, t0()).await;
    for s in sends(&w).await {
        assert_eq!(s.has_payload, s.status != "skipped", "{s:?}");
    }
    deliver(&w, t0()).await;
    for s in sends(&w).await {
        assert!(!s.has_payload, "{s:?}");
    }
}
