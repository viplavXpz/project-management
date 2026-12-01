//! S3: the provider webhooks and one-click unsubscribe need no session and trust nothing
//! unsigned.

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use hmac::{Hmac, Mac};
use serde_json::json;
use sha2::Sha256;
use sqlx::PgPool;

use crate::common::*;
use domain::ids::UserId;
use domain::notify::catalogue::{Category, Channel};

const TOPIC: &str = "arn:aws:sns:ap-south-1:123456789012:xp-ses-events";
const SECRET: &str = "meta-app-secret";
const VERIFY: &str = "verify-me";
/// `NOTIFY_UNSUBSCRIBE_SECRET` of `Config::test_default` (S-4: not the sign-in secret).
const UNSUBSCRIBE_SECRET: &str = "test-unsubscribe-secret-test-unsubscribe-00";

async fn world(pool: PgPool) -> Harness {
    harness_with(pool, |c| {
        c.ses_sns_topic_arn = TOPIC.into();
        c.aws_ses_account_id = "123456789012".into();
        c.whatsapp_app_secret = SECRET.into();
        c.whatsapp_webhook_verify_token = VERIFY.into();
    })
    .await
}

fn signature(body: &[u8]) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(SECRET.as_bytes()).unwrap();
    mac.update(body);
    let hex: String = mac
        .finalize()
        .into_bytes()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    format!("sha256={hex}")
}

async fn post(h: &Harness, uri: &str, sig: Option<&str>, body: Vec<u8>) -> StatusCode {
    let mut req = Request::post(uri).header(header::CONTENT_TYPE, "text/plain");
    if let Some(s) = sig {
        req = req.header("x-hub-signature-256", s);
    }
    h.send(req.body(Body::from(body)).unwrap()).await.status()
}

/// A client with a phone, in a company.
async fn client(h: &Harness) -> UserId {
    let company = h.studio.client_company("Kestrel").await.unwrap();
    let u = h
        .studio
        .client(company, "Riya Rao", "riya@kestrel.com")
        .await
        .unwrap();
    sqlx::query("update app.users set phone = '+919800000010' where id = $1")
        .bind(u.as_uuid())
        .execute(&h.db.admin)
        .await
        .unwrap();
    u
}

fn meta_body(text: &str) -> Vec<u8> {
    json!({"object": "whatsapp_business_account", "entry": [{"changes": [{"field": "messages",
        "value": {"messages": [{"from": "919800000010", "id": "wamid.IN1", "type": "text",
                                "text": {"body": text}}]}}]}]})
    .to_string()
    .into_bytes()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn hooks_need_no_session_and_reject_unsigned(pool: PgPool) {
    let h = world(pool).await;
    let u = client(&h).await;

    // SES: no session is asked for, and anything not signed by SNS is refused.
    assert_eq!(
        post(&h, "/api/hooks/ses", None, b"nope".to_vec()).await,
        StatusCode::FORBIDDEN
    );
    let unsigned = json!({"Type": "Notification", "TopicArn": TOPIC, "MessageId": "m", "Message": "{}",
        "Timestamp": "2026-12-01T00:00:00Z", "SignatureVersion": "2", "Signature": "AAAA",
        "SigningCertURL": "https://sns.ap-south-1.amazonaws.com/x.pem"});
    assert_eq!(
        post(
            &h,
            "/api/hooks/ses",
            None,
            unsigned.to_string().into_bytes()
        )
        .await,
        StatusCode::FORBIDDEN
    );
    // A certificate on another host is refused before anything is fetched.
    let evil = json!({"Type": "Notification", "TopicArn": TOPIC, "MessageId": "m", "Message": "{}",
        "Timestamp": "2026-12-01T00:00:00Z", "SignatureVersion": "2", "Signature": "AAAA",
        "SigningCertURL": "https://evil.example/x.pem"});
    assert_eq!(
        post(&h, "/api/hooks/ses", None, evil.to_string().into_bytes()).await,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        post(&h, "/api/hooks/ses", None, vec![b'x'; 256 * 1024 + 1]).await,
        StatusCode::PAYLOAD_TOO_LARGE
    );

    // WhatsApp: the signature is required.
    let body = meta_body("Hello there");
    assert_eq!(
        post(&h, "/api/hooks/whatsapp", None, body.clone()).await,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        post(&h, "/api/hooks/whatsapp", Some("sha256=00"), body.clone()).await,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        post(
            &h,
            "/api/hooks/whatsapp",
            Some(&signature(b"other")),
            body.clone()
        )
        .await,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        post(
            &h,
            "/api/hooks/whatsapp",
            Some(&signature(&body)),
            vec![b' '; 256 * 1024 + 1]
        )
        .await,
        StatusCode::PAYLOAD_TOO_LARGE
    );
    let queued = |h: &Harness| {
        let db = h.db.admin.clone();
        async move {
            sqlx::query_scalar::<_, i64>(
                "select count(*) from app.notify_outbox where source = 'inbound'",
            )
            .fetch_one(&db)
            .await
            .unwrap()
        }
    };
    assert_eq!(queued(&h).await, 0, "nothing unsigned was acted on");

    // Signed: acknowledged with 200, and a reply is queued for the notifier.
    assert_eq!(
        post(
            &h,
            "/api/hooks/whatsapp",
            Some(&signature(&body)),
            body.clone()
        )
        .await,
        StatusCode::OK
    );
    assert_eq!(queued(&h).await, 1);
    // A signed body nobody can read is still acknowledged (Meta must not retry it).
    let junk = b"not json".to_vec();
    assert_eq!(
        post(&h, "/api/hooks/whatsapp", Some(&signature(&junk)), junk).await,
        StatusCode::OK
    );

    // STOP, signed: opts the person out.
    let stop = meta_body("STOP");
    assert_eq!(
        post(&h, "/api/hooks/whatsapp", Some(&signature(&stop)), stop).await,
        StatusCode::OK
    );
    let source: Option<String> = sqlx::query_scalar(
        "select whatsapp_opt_out_source from app.notify_profiles where user_id = $1",
    )
    .bind(u.as_uuid())
    .fetch_one(&h.db.admin)
    .await
    .unwrap();
    assert_eq!(source.as_deref(), Some("whatsapp_reply"));
    assert_eq!(queued(&h).await, 1, "a STOP is not forwarded");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn whatsapp_handshake_answers_only_our_token(pool: PgPool) {
    let h = world(pool).await;
    let res = h
        .get(
            &format!("/api/hooks/whatsapp?hub.mode=subscribe&hub.verify_token={VERIFY}&hub.challenge=12345"),
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::OK);
    let body = http_body_util::BodyExt::collect(res.into_body())
        .await
        .unwrap()
        .to_bytes();
    assert_eq!(&body[..], b"12345");
    for uri in [
        "/api/hooks/whatsapp?hub.mode=subscribe&hub.verify_token=wrong&hub.challenge=1",
        "/api/hooks/whatsapp?hub.mode=subscribe&hub.challenge=1",
        "/api/hooks/whatsapp?hub.mode=other&hub.verify_token=verify-me&hub.challenge=1",
        "/api/hooks/whatsapp",
    ] {
        assert_eq!(
            h.get(uri, None).await.status(),
            StatusCode::FORBIDDEN,
            "{uri}"
        );
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn unconfigured_hooks_refuse_everything(pool: PgPool) {
    let h = harness(pool).await;
    let body = meta_body("Hello");
    assert_eq!(
        post(&h, "/api/hooks/ses", None, b"{}".to_vec()).await,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        post(&h, "/api/hooks/whatsapp", None, body.clone()).await,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        post(&h, "/api/hooks/whatsapp", Some("sha256="), body).await,
        StatusCode::FORBIDDEN
    );
    // No verify token: an empty one proves nothing.
    assert_eq!(
        h.get(
            "/api/hooks/whatsapp?hub.mode=subscribe&hub.verify_token=&hub.challenge=1",
            None
        )
        .await
        .status(),
        StatusCode::FORBIDDEN
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn one_click_unsubscribe_mutes_one_category(pool: PgPool) {
    let h = world(pool).await;
    let u = client(&h).await;
    let key = notify::config::unsubscribe_key(UNSUBSCRIBE_SECRET);
    let url = |user: UserId, c: Category, ch: Channel, t: &str| {
        format!(
            "/api/notify/unsubscribe?u={user}&c={}&ch={}&t={t}",
            c.as_str(),
            ch.as_str()
        )
    };
    let token = notify::links::unsubscribe_token(&key, u, Category::Reviews, Channel::Email);
    let post_url = |uri: String| {
        let h = &h;
        async move {
            h.send(
                Request::post(uri)
                    .header("list-unsubscribe", "One-Click")
                    .body(Body::from("List-Unsubscribe=One-Click"))
                    .unwrap(),
            )
            .await
            .status()
        }
    };

    // Bad or foreign tokens do nothing.
    assert_eq!(
        post_url(url(u, Category::Reviews, Channel::Email, "AAAA")).await,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        post_url(url(u, Category::Rounds, Channel::Email, &token)).await,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        post_url("/api/notify/unsubscribe".into()).await,
        StatusCode::NOT_FOUND
    );
    let alerts = notify::links::unsubscribe_token(&key, u, Category::AdminAlerts, Channel::Email);
    assert_eq!(
        post_url(url(u, Category::AdminAlerts, Channel::Email, &alerts)).await,
        StatusCode::NOT_FOUND
    );
    let n: i64 = sqlx::query_scalar("select count(*) from app.notify_prefs")
        .fetch_one(&h.db.admin)
        .await
        .unwrap();
    assert_eq!(n, 0);

    // The real one (no session): 204, once or twice, and only that category on email.
    for _ in 0..2 {
        assert_eq!(
            post_url(url(u, Category::Reviews, Channel::Email, &token)).await,
            StatusCode::NO_CONTENT
        );
    }
    let prefs: Vec<(String, String, bool)> = sqlx::query_as(
        "select category, channel, enabled from app.notify_prefs where user_id = $1",
    )
    .bind(u.as_uuid())
    .fetch_all(&h.db.admin)
    .await
    .unwrap();
    assert_eq!(prefs, vec![("reviews".into(), "email".into(), false)]);

    // A person following the link in the email lands on the confirmation page; nothing changes.
    let res = h
        .get(
            &url(
                u,
                Category::Rounds,
                Channel::Email,
                &notify::links::unsubscribe_token(&key, u, Category::Rounds, Channel::Email),
            ),
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::SEE_OTHER);
    let to = location(&res);
    assert!(
        to.contains("/unsubscribe?u=") && to.contains("&c=rounds&ch=email&t="),
        "{to}"
    );
    assert_eq!(
        h.get(&url(u, Category::Rounds, Channel::Email, "AAAA"), None)
            .await
            .status(),
        StatusCode::NOT_FOUND
    );
    let n: i64 = sqlx::query_scalar("select count(*) from app.notify_prefs")
        .fetch_one(&h.db.admin)
        .await
        .unwrap();
    assert_eq!(n, 1);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn unsubscribe_links_are_signed_with_their_own_secret(pool: PgPool) {
    // S-4: a token made with the sign-in code secret is worthless; without the unsubscribe
    // secret the endpoint refuses everything.
    let h = world(pool).await;
    let u = client(&h).await;
    let uri = |key: [u8; 32]| {
        let t = notify::links::unsubscribe_token(&key, u, Category::Reviews, Channel::Email);
        format!("/api/notify/unsubscribe?u={u}&c=reviews&ch=email&t={t}")
    };
    let otp = notify::config::unsubscribe_key("test-secret-test-secret-test-secret-00");
    let res = h
        .send(Request::post(uri(otp)).body(Body::empty()).unwrap())
        .await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
    let good = notify::config::unsubscribe_key(UNSUBSCRIBE_SECRET);
    let res = h
        .send(Request::post(uri(good)).body(Body::empty()).unwrap())
        .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);

    let h = harness_with(h.db.admin.clone(), |c| {
        c.notify_unsubscribe_secret = String::new()
    })
    .await;
    let res = h
        .send(Request::post(uri(good)).body(Body::empty()).unwrap())
        .await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn unsubscribe_keeps_the_last_way_to_reach_someone(pool: PgPool) {
    // P-7: "recorded for you" by email cannot be stopped when WhatsApp cannot reach the person.
    let h = world(pool).await;
    let u = client(&h).await;
    sqlx::query("update app.users set phone = null where id = $1")
        .bind(u.as_uuid())
        .execute(&h.db.admin)
        .await
        .unwrap();
    let key = notify::config::unsubscribe_key(UNSUBSCRIBE_SECRET);
    let t = notify::links::unsubscribe_token(&key, u, Category::RecordedForYou, Channel::Email);
    let res = h
        .send(
            Request::post(format!(
                "/api/notify/unsubscribe?u={u}&c=recorded_for_you&ch=email&t={t}"
            ))
            .body(Body::empty())
            .unwrap(),
        )
        .await;
    assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body_json(res).await, json!({"error": "last_channel"}));
}

/// Plan 7 x 8 (H6): the provider webhooks and one-click unsubscribe authenticate by signature
/// or token, never by cookie, so Plan 8's cross-site guard and control-character refusal must
/// not stand in their way: a provider cannot change what it sends, and a refused webhook is
/// retried for days.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn plan8_guards_let_provider_and_one_click_posts_through(pool: PgPool) {
    let h = world(pool).await;
    let u = client(&h).await;
    let send = |req: axum::http::request::Builder, body: Vec<u8>| {
        let h = &h;
        async move {
            let res = h.send(req.body(Body::from(body)).unwrap()).await;
            let status = res.status();
            let bytes = http_body_util::BodyExt::collect(res.into_body())
                .await
                .unwrap()
                .to_bytes();
            (status, String::from_utf8_lossy(&bytes).to_string())
        }
    };

    // Meta posts JSON; a client's reply may hold a control character (and even NUL, which
    // Postgres cannot store): acknowledged, and the reply is queued without it.
    for (n, text) in ["Ring me \u{7} later", "Nul \u{0} here"].iter().enumerate() {
        let body = meta_body(text)
            .iter()
            .copied()
            .collect::<Vec<u8>>();
        let body = String::from_utf8(body)
            .unwrap()
            .replace("wamid.IN1", &format!("wamid.CTRL{n}"))
            .into_bytes();
        let (status, _) = send(
            Request::post("/api/hooks/whatsapp")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-hub-signature-256", signature(&body)),
            body,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{text:?}");
    }
    let texts: Vec<String> = sqlx::query_scalar(
        "select data ->> 'text' from app.notify_outbox where source = 'inbound' order by at, id",
    )
    .fetch_all(&h.db.admin)
    .await
    .unwrap();
    assert_eq!(texts.len(), 2, "{texts:?}");
    assert!(
        texts
            .iter()
            .all(|t| !t.chars().any(api::security::is_bad_char)),
        "{texts:?}"
    );

    // SES (SNS) with a browser's cross-site headers: the signature decides, not the guard.
    let (status, body) = send(
        Request::post("/api/hooks/ses")
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::ORIGIN, "https://evil.example")
            .header("sec-fetch-site", "cross-site"),
        b"{}".to_vec(),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert!(!body.contains("cross_site"), "{body}");

    // One-click unsubscribe started from a webmail page (another site): the token decides.
    let key = notify::config::unsubscribe_key(UNSUBSCRIBE_SECRET);
    let token = notify::links::unsubscribe_token(&key, u, Category::Reviews, Channel::Email);
    let (status, body) = send(
        Request::post(format!(
            "/api/notify/unsubscribe?u={u}&c=reviews&ch=email&t={token}"
        ))
        .header(header::ORIGIN, "https://mail.example.com")
        .header("sec-fetch-site", "cross-site"),
        b"List-Unsubscribe=One-Click".to_vec(),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
}
