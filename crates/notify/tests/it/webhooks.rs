//! S3: signed SES and WhatsApp webhooks, bounce and complaint suppression, STOP opt-out,
//! the forward of other replies, one-click unsubscribe and the email rate guard.

use std::collections::HashMap;

use crate::common::*;
use async_trait::async_trait;
use chrono::Duration;
use domain::notify::catalogue::{Category, Channel};
use hmac::{Hmac, Mac};
use notify::maintenance::{self, EmailHealth};
use notify::webhooks::meta::{self, MetaEvent};
use notify::webhooks::sns::{self, CertFetcher, SesEvent, SnsMessage};
use notify::webhooks::unsubscribe;
use notify::webhooks::{WebhookError, fallback_failed_whatsapp};
use serde_json::{Value, json};
use sha2::Sha256;
use sqlx::PgPool;

const CERT_URL: &str = "https://sns.ap-south-1.amazonaws.com/SimpleNotificationService-test.pem";
const TOPIC: &str = "arn:aws:sns:ap-south-1:123456789012:xp-ses-events";
const CERT: &str = include_str!("../fixtures/sns_cert.pem");

/// Serves the fixture certificate under the Amazon URL, and nothing else.
struct Certs(HashMap<String, String>);

fn certs() -> Certs {
    Certs(HashMap::from([(CERT_URL.to_string(), CERT.to_string())]))
}

#[async_trait]
impl CertFetcher for Certs {
    async fn pem(&self, url: &str) -> Result<String, WebhookError> {
        self.0
            .get(url)
            .cloned()
            .ok_or_else(|| WebhookError::Certificate("not found".into()))
    }
}

fn fixture(name: &str) -> Value {
    let path = format!("{}/tests/fixtures/{name}.json", env!("CARGO_MANIFEST_DIR"));
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn bytes(v: &Value) -> Vec<u8> {
    serde_json::to_vec(v).unwrap()
}

async fn verify(v: &Value) -> Result<SnsMessage, WebhookError> {
    sns::verify(&bytes(v), TOPIC, &certs(), t0()).await
}

// ---- SNS ----------------------------------------------------------------------------

#[tokio::test]
async fn sns_accepts_signed_v1_and_v2() {
    for name in [
        "sns_bounce_permanent_v1",
        "sns_bounce_transient_v2",
        "sns_complaint_v2",
        "sns_delivery_v2",
    ] {
        let m = verify(&fixture(name))
            .await
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        assert!(matches!(m, SnsMessage::Notification { .. }), "{name}");
    }
    let SnsMessage::Notification { message } =
        verify(&fixture("sns_bounce_permanent_v1")).await.unwrap()
    else {
        panic!()
    };
    assert_eq!(
        sns::parse_ses(&message).unwrap(),
        SesEvent::Bounce {
            permanent: true,
            recipients: vec!["riya@kestrel.com".into()],
            message_id: "ses-msg-1".into()
        }
    );
}

#[tokio::test]
async fn sns_rejects_forged() {
    let good = fixture("sns_bounce_permanent_v1");
    assert!(verify(&good).await.is_ok());

    // A changed message, a changed signature, a signature version that does not match.
    let mut v = good.clone();
    v["Message"] = json!("{\"eventType\":\"Bounce\"}");
    assert_eq!(verify(&v).await, Err(WebhookError::Forged));
    let mut v = good.clone();
    let sig = v["Signature"].as_str().unwrap().to_string();
    v["Signature"] = json!(format!("A{}", &sig[1..]));
    assert_eq!(verify(&v).await, Err(WebhookError::Forged));
    let mut v = good.clone();
    v["SignatureVersion"] = json!("2");
    assert_eq!(verify(&v).await, Err(WebhookError::Forged));
    let mut v = good.clone();
    v["SignatureVersion"] = json!("3");
    assert_eq!(verify(&v).await, Err(WebhookError::Forged));

    // Another topic: even a message properly signed for it.
    assert_eq!(
        verify(&fixture("sns_other_topic")).await,
        Err(WebhookError::Forged)
    );
    assert_eq!(
        sns::verify(&bytes(&good), "", &certs(), t0()).await,
        Err(WebhookError::Forged)
    );

    // A certificate from another host, over http, on another port, with user info, not a .pem.
    for url in [
        "https://evil.example/SimpleNotificationService-test.pem",
        "http://sns.ap-south-1.amazonaws.com/SimpleNotificationService-test.pem",
        "https://sns.ap-south-1.amazonaws.com.evil.example/x.pem",
        "https://sns.ap-south-1.amazonaws.com:444/x.pem",
        "https://sns.ap-south-1.amazonaws.com@evil.example/x.pem",
        "https://sns..amazonaws.com/x.pem",
        "https://sns.ap-south-1.amazonaws.com/x.txt",
        "https://sns.ap-south-1.amazonaws.com/x.pem?redirect=1",
        "https://s3.ap-south-1.amazonaws.com/x.pem",
    ] {
        let mut v = good.clone();
        v["SigningCertURL"] = json!(url);
        assert_eq!(verify(&v).await, Err(WebhookError::Forged), "{url}");
    }

    // Missing fields, not JSON, an unknown type.
    for field in [
        "Signature",
        "SigningCertURL",
        "SignatureVersion",
        "Message",
        "TopicArn",
        "Type",
    ] {
        let mut v = good.clone();
        v.as_object_mut().unwrap().remove(field);
        assert!(verify(&v).await.is_err(), "{field}");
    }
    assert!(sns::verify(b"nope", TOPIC, &certs(), t0()).await.is_err());
    let mut v = good.clone();
    v["Type"] = json!("Other");
    assert_eq!(verify(&v).await, Err(WebhookError::Forged));
}

#[tokio::test]
async fn subscription_confirm_only_for_our_topic() {
    let confirm = fixture("sns_confirm_v2");
    let SnsMessage::Confirm { subscribe_url } = verify(&confirm).await.unwrap() else {
        panic!("a confirmation for our topic");
    };
    assert!(
        subscribe_url
            .starts_with("https://sns.ap-south-1.amazonaws.com/?Action=ConfirmSubscription")
    );
    // The same message for a topic that is not ours is refused before anything is fetched.
    assert_eq!(
        sns::verify(
            &bytes(&confirm),
            "arn:aws:sns:ap-south-1:999999999999:other",
            &certs(),
            t0()
        )
        .await,
        Err(WebhookError::Forged)
    );
    // A confirmation whose URL points elsewhere is not followed (and its signature breaks).
    let mut v = confirm.clone();
    v["SubscribeURL"] = json!("https://evil.example/confirm");
    assert_eq!(verify(&v).await, Err(WebhookError::Forged));
    assert_eq!(
        sns::confirm("https://evil.example/confirm", TOPIC).await,
        Err(WebhookError::Forged)
    );
}

#[test]
fn ses_events_parse() {
    let e = sns::parse_ses(
        r#"{"notificationType":"Bounce","mail":{"messageId":"m1"},"bounce":{"bounceType":"Undetermined","bouncedRecipients":[{"emailAddress":" A@B.com "}]}}"#,
    )
    .unwrap();
    assert_eq!(
        e,
        SesEvent::Bounce {
            permanent: false,
            recipients: vec!["a@b.com".into()],
            message_id: "m1".into()
        }
    );
    assert_eq!(
        sns::parse_ses(r#"{"eventType":"Send","mail":{"messageId":"m1"}}"#).unwrap(),
        SesEvent::Other
    );
    assert!(sns::parse_ses("{}").is_err());
}

/// A client's share lands: Riya has an email send (and a WhatsApp one), not yet delivered.
async fn shared(w: &World) {
    share(w, t0()).await;
    fanout(w, t0()).await;
}

async fn apply_ses(w: &World, fixture_name: &str) {
    let SnsMessage::Notification { message } = verify(&fixture(fixture_name)).await.unwrap() else {
        panic!()
    };
    let e = sns::parse_ses(&message).unwrap();
    let mut conn = w.db.app.acquire().await.unwrap();
    sns::apply_ses(&mut conn, &e, mins(1)).await.unwrap();
}

async fn riya_profile(w: &World) -> Option<(String, bool)> {
    sqlx::query_as(
        "select email_suppressed_reason, email_suppressed_address = 'riya@kestrel.com'::citext \
         from app.notify_profiles where user_id = $1 and email_suppressed_at is not null",
    )
    .bind(w.riya.as_uuid())
    .fetch_optional(&w.db.admin)
    .await
    .unwrap()
}

async fn provider_events(w: &World) -> Vec<(String, String, Option<String>)> {
    sqlx::query_as("select provider, kind, code from app.notify_provider_events order by id")
        .fetch_all(&w.db.admin)
        .await
        .unwrap()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn bounce_suppresses_and_skips(pool: PgPool) {
    let w = world(pool).await;
    shared(&w).await;
    let before = sends(&w).await;
    assert_eq!(of(&before, w.riya, "email")[0].status, "queued");

    // A transient bounce is recorded and nothing else.
    apply_ses(&w, "sns_bounce_transient_v2").await;
    assert!(riya_profile(&w).await.is_none());
    assert_eq!(of(&sends(&w).await, w.riya, "email")[0].status, "queued");
    assert_eq!(
        provider_events(&w).await,
        vec![("ses".into(), "bounce".into(), Some("transient".into()))]
    );

    // A permanent one suppresses the address (any letter case) and skips what is unsent.
    apply_ses(&w, "sns_bounce_permanent_v1").await;
    assert_eq!(riya_profile(&w).await, Some(("bounce".into(), true)));
    let after = sends(&w).await;
    let email = &of(&after, w.riya, "email")[0];
    assert_eq!(email.status, "skipped");
    assert_eq!(email.skip_reason.as_deref(), Some("suppressed"));
    assert!(!email.has_payload);
    // Other people are untouched, and nothing is sent to the suppressed address.
    assert_eq!(of(&after, w.lou, "email")[0].status, "queued");
    deliver(&w, mins(2)).await;
    assert!(w.email.sent().iter().all(|m| m.to != "riya@kestrel.com"));

    // Later messages to her skip email with the same reason (no fallback: email has none).
    sqlx::query(
        "insert into app.notify_outbox (studio_id, source, action, data, at) \
         values ($1, 'test', 'test', $2, $3)",
    )
    .bind(w.s.id.as_uuid())
    .bind(json!({"user": w.riya}))
    .bind(mins(3))
    .execute(&w.db.admin)
    .await
    .unwrap();
    fanout(&w, mins(3)).await;
    let later = sends(&w).await;
    assert!(later.iter().any(|s| s.user == w.riya
        && s.channel == "email"
        && s.event == "test"
        && s.skip_reason.as_deref() == Some("suppressed")));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn complaint_suppresses(pool: PgPool) {
    let w = world(pool).await;
    shared(&w).await;
    apply_ses(&w, "sns_complaint_v2").await;
    assert_eq!(riya_profile(&w).await, Some(("complaint".into(), true)));
    let email = &of(&sends(&w).await, w.riya, "email")[0].clone();
    assert_eq!(email.skip_reason.as_deref(), Some("suppressed"));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn delivery_marks_delivered(pool: PgPool) {
    let w = world(pool).await;
    shared(&w).await;
    deliver(&w, mins(1)).await;
    sqlx::query("update app.notify_sends set provider_message_id = 'ses-msg-1' where user_id = $1 and channel = 'email'")
        .bind(w.riya.as_uuid())
        .execute(&w.db.admin)
        .await
        .unwrap();
    assert_eq!(of(&sends(&w).await, w.riya, "email")[0].status, "sent");
    apply_ses(&w, "sns_delivery_v2").await;
    assert_eq!(of(&sends(&w).await, w.riya, "email")[0].status, "delivered");
    // A delivery nobody asked for is only recorded.
    let mut conn = w.db.app.acquire().await.unwrap();
    sns::apply_ses(
        &mut conn,
        &SesEvent::Delivery {
            message_id: "unknown".into(),
        },
        mins(2),
    )
    .await
    .unwrap();
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn permanent_bounce_of_a_sent_email_fails_it(pool: PgPool) {
    let w = world(pool).await;
    shared(&w).await;
    deliver(&w, mins(1)).await;
    sqlx::query("update app.notify_sends set provider_message_id = 'ses-msg-1' where user_id = $1 and channel = 'email'")
        .bind(w.riya.as_uuid())
        .execute(&w.db.admin)
        .await
        .unwrap();
    apply_ses(&w, "sns_bounce_permanent_v1").await;
    let s = &of(&sends(&w).await, w.riya, "email")[0].clone();
    assert_eq!(s.status, "failed");
    assert_eq!(s.last_error.as_deref(), Some("bounce"));
}

// ---- Meta -----------------------------------------------------------------------------

fn sign(body: &[u8], secret: &[u8]) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(secret).unwrap();
    mac.update(body);
    let hex: String = mac
        .finalize()
        .into_bytes()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    format!("sha256={hex}")
}

#[test]
fn meta_rejects_bad_signature() {
    let body = std::fs::read(format!(
        "{}/tests/fixtures/meta_inbound_text.json",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    let secret = b"app-secret";
    let good = sign(&body, secret);
    assert!(meta::verify_signature(&body, Some(&good), secret));
    assert!(!meta::verify_signature(&body, None, secret));
    assert!(!meta::verify_signature(&body, Some(""), secret));
    assert!(!meta::verify_signature(&body, Some(&good), b"other-secret"));
    assert!(!meta::verify_signature(&body, Some(&good), b""));
    assert!(!meta::verify_signature(b"{}", Some(&good), secret));
    assert!(!meta::verify_signature(
        &body,
        Some(&good.replace("sha256=", "sha1=")),
        secret
    ));
    assert!(!meta::verify_signature(
        &body,
        Some(&good[..good.len() - 2]),
        secret
    ));
    assert!(!meta::verify_signature(&body, Some("sha256=zz"), secret));
}

#[test]
fn meta_bodies_parse() {
    let read = |n: &str| {
        std::fs::read(format!(
            "{}/tests/fixtures/{n}.json",
            env!("CARGO_MANIFEST_DIR")
        ))
        .unwrap()
    };
    assert_eq!(
        meta::parse(&read("meta_status_failed_131026")).unwrap(),
        vec![MetaEvent::Status {
            message_id: "wamid.OUT1".into(),
            status: "failed".into(),
            error_code: Some(131026)
        }]
    );
    let MetaEvent::Inbound {
        from_e164,
        text,
        message_id,
    } = meta::parse(&read("meta_inbound_text")).unwrap().remove(0)
    else {
        panic!()
    };
    assert_eq!(from_e164, "+919800000010");
    assert_eq!(message_id, "wamid.IN1");
    assert!(text.starts_with("Can we move"));
    assert!(meta::parse(b"nope").is_err());
    assert!(meta::parse(b"{}").unwrap().is_empty());
    for stop in [
        "STOP",
        "stop",
        " Stop ",
        "Unsubscribe",
        "stop all",
        "STOP ALL",
        "please stop",
        "stop it",
    ] {
        assert!(meta::is_stop(stop), "{stop}");
    }
    for other in ["stopping", "please stop the render", "", "yes"] {
        assert!(!meta::is_stop(other), "{other}");
    }
}

async fn apply_meta(w: &World, e: &MetaEvent, at: chrono::DateTime<chrono::Utc>) {
    let mut conn = w.db.app.acquire().await.unwrap();
    meta::apply_meta(&mut conn, e, at).await.unwrap();
}

fn failed(code: i64) -> MetaEvent {
    MetaEvent::Status {
        message_id: "wamid.OUT1".into(),
        status: "failed".into(),
        error_code: Some(code),
    }
}

/// Riya's review email is muted, so her only message is the WhatsApp one; it goes out and
/// Meta then says it failed.
async fn whatsapp_sent_to_riya(w: &World) {
    mute(w, w.riya, "reviews", "email").await;
    shared(w).await;
    deliver(w, mins(1)).await;
    sqlx::query("update app.notify_sends set provider_message_id = 'wamid.OUT1' where user_id = $1 and channel = 'whatsapp'")
        .bind(w.riya.as_uuid())
        .execute(&w.db.admin)
        .await
        .unwrap();
    let all = sends(w).await;
    assert_eq!(of(&all, w.riya, "whatsapp")[0].status, "sent");
    assert!(of(&all, w.riya, "email")[0].skip_reason.as_deref() == Some("muted"));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn meta_failed_status_falls_back(pool: PgPool) {
    let w = world(pool).await;
    whatsapp_sent_to_riya(&w).await;
    w.email.clear();

    apply_meta(&w, &failed(131049), mins(5)).await;
    let all = sends(&w).await;
    let wa = &of(&all, w.riya, "whatsapp")[0].clone();
    assert_eq!(wa.status, "failed");
    assert_eq!(wa.last_error.as_deref(), Some("131049"));
    assert!(!wa.has_payload, "the webhook cleared the payload");
    assert_eq!(
        all.iter().filter(|s| s.fallback_of == Some(wa.id)).count(),
        0
    );

    // The notifier recomposes the message from the outbox row: an email despite the mute.
    assert_eq!(
        fallback_failed_whatsapp(&w.notifier, &w.cfg, mins(6))
            .await
            .unwrap(),
        1
    );
    // Once only, whoever asks.
    assert_eq!(
        fallback_failed_whatsapp(&w.notifier, &w.cfg, mins(6))
            .await
            .unwrap(),
        0
    );
    let all = sends(&w).await;
    let fb: Vec<_> = all
        .iter()
        .filter(|s| s.fallback_of == Some(wa.id))
        .collect();
    assert_eq!(fb.len(), 1);
    assert_eq!(fb[0].channel, "email");
    assert_eq!(fb[0].status, "queued");
    assert!(fb[0].has_payload);
    deliver(&w, mins(7)).await;
    let mails: Vec<_> = w
        .email
        .sent()
        .into_iter()
        .filter(|m| m.to == "riya@kestrel.com")
        .collect();
    assert_eq!(mails.len(), 1);
    assert!(mails[0].subject.contains("Lighting") || mails[0].text.contains("Lighting"));
    assert!(mails[0].text.contains("Kestrel film"));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn failed_status_with_an_email_already_going_makes_no_second_one(pool: PgPool) {
    let w = world(pool).await;
    shared(&w).await;
    deliver(&w, mins(1)).await;
    sqlx::query("update app.notify_sends set provider_message_id = 'wamid.OUT1' where user_id = $1 and channel = 'whatsapp'")
        .bind(w.riya.as_uuid())
        .execute(&w.db.admin)
        .await
        .unwrap();
    apply_meta(&w, &failed(131000), mins(5)).await;
    assert_eq!(
        fallback_failed_whatsapp(&w.notifier, &w.cfg, mins(6))
            .await
            .unwrap(),
        0
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn unreachable_131026_skips_whatsapp_30_days(pool: PgPool) {
    let w = world(pool).await;
    whatsapp_sent_to_riya(&w).await;
    apply_meta(&w, &failed(131026), mins(5)).await;

    let at = |days: i64| t0() + Duration::days(days);
    let mut conn = w.notifier.acquire().await.unwrap();
    let c = db::notify_side::contacts(&mut conn, &[w.riya], at(10))
        .await
        .unwrap()
        .remove(0);
    assert!(c.whatsapp_unreachable, "unreachable for 30 days");
    let c = db::notify_side::contacts(&mut conn, &[w.riya], at(31))
        .await
        .unwrap()
        .remove(0);
    assert!(!c.whatsapp_unreachable, "and then tried again");
    drop(conn);

    // The next message skips WhatsApp and her email (not muted for "test") carries it.
    sqlx::query(
        "insert into app.notify_outbox (studio_id, source, action, data, at) \
         values ($1, 'test', 'test', $2, $3)",
    )
    .bind(w.s.id.as_uuid())
    .bind(json!({"user": w.riya}))
    .bind(at(2))
    .execute(&w.db.admin)
    .await
    .unwrap();
    fanout(&w, at(2)).await;
    let all = sends(&w).await;
    let wa = all
        .iter()
        .find(|s| s.user == w.riya && s.channel == "whatsapp" && s.event == "test")
        .expect("a skipped WhatsApp send is recorded");
    assert_eq!(wa.skip_reason.as_deref(), Some("unreachable"));
    assert!(all.iter().any(|s| s.user == w.riya
        && s.channel == "email"
        && s.event == "test"
        && s.status != "skipped"));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn stop_reply_opts_out(pool: PgPool) {
    let w = world(pool).await;
    shared(&w).await;
    // Her WhatsApp message is still waiting when she replies.
    let waiting = of(&sends(&w).await, w.riya, "whatsapp")[0].clone();
    assert_eq!(waiting.status, "queued");

    let words = ["STOP", "stop", " Stop ", "Unsubscribe", "stop all"];
    for (i, word) in words.iter().enumerate() {
        apply_meta(
            &w,
            &MetaEvent::Inbound {
                message_id: format!("wamid.STOP{i}"),
                from_e164: "+919800000010".into(),
                text: (*word).into(),
            },
            mins(2 + i as i64),
        )
        .await;
    }
    let (at, source): (Option<chrono::DateTime<chrono::Utc>>, Option<String>) = sqlx::query_as(
        "select whatsapp_opted_out_at, whatsapp_opt_out_source from app.notify_profiles where user_id = $1",
    )
    .bind(w.riya.as_uuid())
    .fetch_one(&w.db.admin)
    .await
    .unwrap();
    assert_eq!(at, Some(mins(2)), "the first STOP counts");
    assert_eq!(source.as_deref(), Some("whatsapp_reply"));
    let consent: Vec<(String, String)> = sqlx::query_as(
        "select event, source from app.whatsapp_consent where user_id = $1 and event <> 'informed' order by at, id",
    )
    .bind(w.riya.as_uuid())
    .fetch_all(&w.db.admin)
    .await
    .unwrap();
    assert_eq!(consent.len(), words.len());
    assert!(
        consent
            .iter()
            .all(|c| c == &("stop_received".to_string(), "whatsapp_reply".to_string()))
    );

    // Her waiting WhatsApp message is skipped as opted out; nothing is forwarded or sent back.
    let after = of(&sends(&w).await, w.riya, "whatsapp")[0].clone();
    assert_eq!(
        (after.status.as_str(), after.skip_reason.as_deref()),
        ("skipped", Some("opted_out"))
    );
    let inbound: i64 =
        sqlx::query_scalar("select count(*) from app.notify_outbox where source = 'inbound'")
            .fetch_one(&w.db.admin)
            .await
            .unwrap();
    assert_eq!(inbound, 0);
    deliver(&w, mins(10)).await;
    assert!(w.wa.messages().iter().all(|m| m.to_e164 != "+919800000010"));

    // A sender nobody knows changes nothing.
    apply_meta(
        &w,
        &MetaEvent::Inbound {
            message_id: "wamid.X".into(),
            from_e164: "+15550009999".into(),
            text: "STOP".into(),
        },
        mins(11),
    )
    .await;
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn other_inbound_is_forwarded(pool: PgPool) {
    let mut w = world(pool).await;
    w.cfg.reply_to = Some("studio@xperie.nz".into());
    let reply = MetaEvent::Inbound {
        message_id: "wamid.IN1".into(),
        from_e164: "+919800000010".into(),
        text: "Can we move the review to Monday? <b>thanks</b>".into(),
    };
    apply_meta(&w, &reply, t0()).await;
    // The same message delivered twice by Meta is one row.
    apply_meta(&w, &reply, t0()).await;
    let rows: i64 =
        sqlx::query_scalar("select count(*) from app.notify_outbox where source = 'inbound'")
            .fetch_one(&w.db.admin)
            .await
            .unwrap();
    assert_eq!(rows, 1);

    fanout(&w, t0()).await;
    deliver(&w, t0()).await;

    // UX review 11.1: no contact is named, so the person the client sees hears it (nobody
    // started the project here, so the Admin); the Lead does not.
    let all = notices(&w).await;
    assert!(notices_of(&all, w.lead).is_empty(), "{all:?}");
    let n = notices_of(&all, w.admin);
    assert_eq!(n.len(), 1, "{all:?}");
    assert_eq!(n[0].2, "whatsapp_reply");
    assert_eq!(n[0].3, "WhatsApp from Riya Rao (Kestrel film)");
    assert!(n[0].4.contains("Can we move the review to Monday?"));
    assert_eq!(n[0].5, format!("/projects/{}", w.project));
    assert!(notices_of(&all, w.artist).is_empty());
    assert!(notices_of(&all, w.riya).is_empty());

    // Email: one message, to that person, with the text escaped in the HTML.
    let mails = w.email.sent();
    assert_eq!(mails.len(), 1, "one email, not one per person");
    let m = &mails[0];
    assert_eq!(m.to, "ada@xperie.nz");
    assert!(m.subject.contains("Riya Rao"));
    assert!(
        m.text
            .contains("Can we move the review to Monday? <b>thanks</b>")
    );
    let html = m.html.as_deref().unwrap();
    assert!(html.contains("&lt;b&gt;thanks&lt;/b&gt;") && !html.contains("<b>thanks"));
    assert!(
        m.headers
            .iter()
            .all(|(k, _)| !k.starts_with("List-Unsubscribe")),
        "nobody's to unsubscribe"
    );

    // No auto-reply: nothing went to her on WhatsApp or email.
    assert!(w.wa.messages().is_empty());
    assert!(m.to != "riya@kestrel.com");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn reply_from_an_unknown_number_is_forwarded_too(pool: PgPool) {
    let w = world(pool).await;
    apply_meta(
        &w,
        &MetaEvent::Inbound {
            message_id: "wamid.U1".into(),
            from_e164: "+15550009999".into(),
            text: "Hello?".into(),
        },
        t0(),
    )
    .await;
    fanout(&w, t0()).await;
    deliver(&w, t0()).await;
    let n = notices_of(&notices(&w).await, w.admin);
    assert_eq!(n.len(), 1);
    assert_eq!(n[0].3, "WhatsApp from an unknown number (+15550009999)");
    assert_eq!(w.email.sent().len(), 1);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn reply_without_a_studio_inbox_still_reaches_the_person_the_client_sees(pool: PgPool) {
    let mut w = world(pool).await;
    w.cfg.reply_to = None;
    apply_meta(
        &w,
        &MetaEvent::Inbound {
            message_id: "wamid.U2".into(),
            from_e164: "+919800000010".into(),
            text: "Hi".into(),
        },
        t0(),
    )
    .await;
    fanout(&w, t0()).await;
    deliver(&w, t0()).await;
    assert_eq!(notices_of(&notices(&w).await, w.admin).len(), 1);
    // UX review 11.1: a known client's reply goes to the person they see, by email too; the
    // studio inbox is not needed for it.
    let to: Vec<String> = w.email.sent().into_iter().map(|m| m.to).collect();
    assert_eq!(to, vec!["ada@xperie.nz".to_string()]);
}

// ---- Unsubscribe -----------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn unsubscribe_token_roundtrip(pool: PgPool) {
    let w = world(pool).await;
    let key = w.cfg.unsubscribe_key;
    let t = unsubscribe::token(&key, w.riya, Category::Reviews, Channel::Email);
    assert!(unsubscribe::check(
        &key,
        w.riya,
        Category::Reviews,
        Channel::Email,
        &t
    ));
    // Only for what it was made for.
    assert!(!unsubscribe::check(
        &key,
        w.lou,
        Category::Reviews,
        Channel::Email,
        &t
    ));
    assert!(!unsubscribe::check(
        &key,
        w.riya,
        Category::Rounds,
        Channel::Email,
        &t
    ));
    assert!(!unsubscribe::check(
        &key,
        w.riya,
        Category::Reviews,
        Channel::WhatsApp,
        &t
    ));
    assert!(!unsubscribe::check(
        &[9u8; 32],
        w.riya,
        Category::Reviews,
        Channel::Email,
        &t
    ));
    for bad in ["", "x", "!!!", &t[..t.len() - 1]] {
        assert!(!unsubscribe::check(
            &key,
            w.riya,
            Category::Reviews,
            Channel::Email,
            bad
        ));
    }
    // Alerts cannot be stopped, even with a valid-looking token.
    let t = unsubscribe::token(&key, w.admin, Category::AdminAlerts, Channel::Email);
    assert!(!unsubscribe::check(
        &key,
        w.admin,
        Category::AdminAlerts,
        Channel::Email,
        &t
    ));

    // The link S1 puts in an email is this token.
    let url =
        notify::links::unsubscribe_url(ORIGIN, &key, w.riya, Category::Reviews, Channel::Email);
    assert!(url.ends_with(&format!(
        "&t={}",
        unsubscribe::token(&key, w.riya, Category::Reviews, Channel::Email)
    )));

    // Applying it mutes that category on that channel, once or many times; unknown people are refused.
    let mut conn = w.db.app.acquire().await.unwrap();
    for _ in 0..2 {
        assert_eq!(
            unsubscribe::apply(&mut conn, w.riya, Category::Reviews, Channel::Email)
                .await
                .unwrap(),
            unsubscribe::Unsubscribed::Done
        );
    }
    assert_eq!(
        unsubscribe::apply(
            &mut conn,
            domain::ids::UserId(uuid::Uuid::now_v7()),
            Category::Reviews,
            Channel::Email
        )
        .await
        .unwrap(),
        unsubscribe::Unsubscribed::NotFound
    );
    let on: Option<bool> = sqlx::query_scalar(
        "select enabled from app.notify_prefs where user_id = $1 and category = 'reviews' and channel = 'email'",
    )
    .bind(w.riya.as_uuid())
    .fetch_optional(&w.db.admin)
    .await
    .unwrap();
    assert_eq!(on, Some(false));
    // Her WhatsApp switch for the category is untouched.
    let wa: Option<bool> = sqlx::query_scalar(
        "select enabled from app.notify_prefs where user_id = $1 and category = 'reviews' and channel = 'whatsapp'",
    )
    .bind(w.riya.as_uuid())
    .fetch_optional(&w.db.admin)
    .await
    .unwrap();
    assert_eq!(wa, None);
}

// ---- The rate guard ----------------------------------------------------------------------

/// `n` email sends to Riya sent in the last days, `bounced` of them bounced.
async fn email_history(w: &World, n: i64, bounced: i64) {
    sqlx::query(
        "insert into app.notify_sends (studio_id, event, user_id, channel, idempotency_key, status, \
            send_after, sent_at, final_at, last_error) \
         select $1, 'review_ready', $2, 'email', 'hist:' || g, \
                case when g <= $4 then 'failed' else 'sent' end, \
                $3, $3, $3, case when g <= $4 then 'bounce' end \
         from generate_series(1, $5::int) g",
    )
    .bind(w.s.id.as_uuid())
    .bind(w.riya.as_uuid())
    .bind(t0() - Duration::days(3))
    .bind(bounced)
    .bind(n)
    .execute(&w.db.admin)
    .await
    .unwrap();
}

async fn paused(w: &World) -> bool {
    let mut conn = w.notifier.acquire().await.unwrap();
    notify::fanout::email_paused(&mut conn, w.s.id)
        .await
        .unwrap()
}

async fn email_alerts(w: &World) -> i64 {
    sqlx::query_scalar("select count(*) from app.notify_outbox where source = 'alert' and data ->> 'kind' = 'email_paused'")
        .fetch_one(&w.db.admin)
        .await
        .unwrap()
}

#[test]
fn health_limits() {
    assert!(
        !EmailHealth::new(199, 50, 5).over_limit(),
        "under 200 sends: never"
    );
    assert!(!EmailHealth::new(200, 9, 0).over_limit(), "4.5% bounced");
    assert!(EmailHealth::new(200, 10, 0).over_limit(), "5% bounced");
    assert!(
        !EmailHealth::new(1000, 0, 2).over_limit(),
        "0.2% complaints"
    );
    assert!(EmailHealth::new(1000, 0, 3).over_limit(), "0.3% complaints");
    assert!(EmailHealth::new(400, 0, 1).over_limit(), "0.25% complaints");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn rate_guard_pauses_and_alerts(pool: PgPool) {
    let w = world(pool).await;
    email_history(&w, 199, 40).await;
    assert_eq!(
        maintenance::email_guard(&w.notifier, t0()).await.unwrap(),
        0,
        "199 sends is too few"
    );
    assert!(!paused(&w).await);

    // 200 sends, 9 bounced: under 5%.
    sqlx::query("delete from app.notify_sends where idempotency_key like 'hist:%'")
        .execute(&w.db.admin)
        .await
        .unwrap();
    email_history(&w, 200, 9).await;
    assert_eq!(
        maintenance::email_guard(&w.notifier, t0()).await.unwrap(),
        0
    );

    // 200 sends, 10 bounced: paused, one alert, however often the guard runs.
    sqlx::query("delete from app.notify_sends where idempotency_key like 'hist:%'")
        .execute(&w.db.admin)
        .await
        .unwrap();
    email_history(&w, 200, 10).await;
    assert_eq!(
        maintenance::email_guard(&w.notifier, t0()).await.unwrap(),
        1
    );
    assert_eq!(
        maintenance::email_guard(&w.notifier, mins(5))
            .await
            .unwrap(),
        0
    );
    assert!(paused(&w).await);
    assert_eq!(email_alerts(&w).await, 1);
    let reason: String = sqlx::query_scalar(
        "select paused_reason from app.notify_channel_state where channel = 'email'",
    )
    .fetch_one(&w.db.admin)
    .await
    .unwrap();
    assert!(
        reason.contains("10 of 200") && reason.contains("5.0%"),
        "{reason}"
    );

    // Notification email now waits (held, C-14 ruling); the alert reaches Admins in-app and on
    // WhatsApp.
    fanout(&w, mins(6)).await;
    deliver(&w, mins(6)).await;
    let all = sends(&w).await;
    let admin_email = of(&all, w.admin, "email");
    assert_eq!(admin_email[0].status, "held");
    assert!(
        of(&all, w.admin, "whatsapp")
            .iter()
            .any(|s| s.status == "sent")
    );
    assert_eq!(notices_of(&notices(&w).await, w.admin).len(), 1);
    assert!(w.email.sent().is_empty());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn complaints_pause_too_and_resuming_counts_from_the_resume(pool: PgPool) {
    let w = world(pool).await;
    email_history(&w, 400, 0).await;
    sqlx::query(
        "insert into app.notify_profiles (user_id, studio_id, email_suppressed_at, email_suppressed_reason, email_suppressed_address) \
         values ($1, $2, $3, 'complaint', 'riya@kestrel.com') \n         on conflict (user_id) do update set email_suppressed_at = excluded.email_suppressed_at, \n           email_suppressed_reason = 'complaint', email_suppressed_address = excluded.email_suppressed_address",
    )
    .bind(w.riya.as_uuid())
    .bind(w.s.id.as_uuid())
    .bind(t0() - Duration::days(1))
    .execute(&w.db.admin)
    .await
    .unwrap();
    assert_eq!(
        maintenance::email_guard(&w.notifier, t0()).await.unwrap(),
        1
    );
    assert!(paused(&w).await);

    // An Admin resumes: the old numbers do not pause it again at once.
    sqlx::query("update app.notify_channel_state set resumed_at = $1 where channel = 'email'")
        .bind(mins(10))
        .execute(&w.db.admin)
        .await
        .unwrap();
    assert!(!paused(&w).await);
    assert_eq!(
        maintenance::email_guard(&w.notifier, mins(11))
            .await
            .unwrap(),
        0
    );
    assert!(!paused(&w).await);
}
