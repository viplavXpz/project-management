//! Request construction of the real provider adapters, against a local mock server (Meta) or
//! the pure request builder (SES). Nothing here talks to Meta or AWS.

use std::sync::{Arc, Mutex};

use axum::{
    Json, Router,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    routing::post,
};
use providers::email::{EmailMessage, SesEmail, ses_email_content};
use providers::whatsapp::{MetaCloudWhatsApp, MetaConfig};
use providers::{ProviderError, WhatsAppSender};
use serde_json::{Value, json};

/// (api version, phone number id, authorization header, JSON body) per request.
type Request = (String, String, Option<String>, Value);

#[derive(Clone, Default)]
struct Seen(Arc<Mutex<Vec<Request>>>);

async fn mock(status: StatusCode, reply: Value) -> (String, Seen) {
    let seen = Seen::default();
    let app = Router::new()
        .route(
            "/{version}/{phone_id}/messages",
            post(
                move |State(seen): State<Seen>,
                      Path((version, phone_id)): Path<(String, String)>,
                      headers: HeaderMap,
                      Json(body): Json<Value>| {
                    let reply = reply.clone();
                    async move {
                        let auth = headers
                            .get("authorization")
                            .and_then(|v| v.to_str().ok())
                            .map(str::to_string);
                        seen.0.lock().unwrap().push((version, phone_id, auth, body));
                        (status, Json(reply))
                    }
                },
            ),
        )
        .with_state(seen.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    (format!("http://{addr}"), seen)
}

fn meta(base_url: String) -> MetaCloudWhatsApp {
    MetaCloudWhatsApp::new(MetaConfig {
        base_url,
        api_version: "v23.0".into(),
        phone_number_id: "1234567890".into(),
        token: "test-token-not-real".into(),
        otp_template: "xp_sign_in_code".into(),
        language: "en".into(),
        invite_language: "en_GB".into(),
    })
    .unwrap()
}

#[tokio::test]
async fn meta_sends_authentication_template_with_copy_code_button() {
    let (base, seen) = mock(
        StatusCode::OK,
        json!({"messaging_product": "whatsapp", "messages": [{"id": "wamid.ABC"}]}),
    )
    .await;
    let wa = meta(base);
    let id = wa
        .send_template("+919876543210", "xp_sign_in_code", vec!["123456".into()])
        .await
        .unwrap();
    assert_eq!(id.0, "wamid.ABC");

    let seen = seen.0.lock().unwrap().clone();
    assert_eq!(seen.len(), 1);
    let (version, phone_id, auth, body) = &seen[0];
    assert_eq!(version, "v23.0");
    assert_eq!(phone_id, "1234567890");
    assert_eq!(auth.as_deref(), Some("Bearer test-token-not-real"));
    assert_eq!(
        body,
        &json!({
            "messaging_product": "whatsapp",
            "recipient_type": "individual",
            "to": "919876543210",
            "type": "template",
            "template": {
                "name": "xp_sign_in_code",
                "language": {"code": "en"},
                "components": [
                    {"type": "body", "parameters": [{"type": "text", "text": "123456"}]},
                    {"type": "button", "sub_type": "url", "index": "0",
                     "parameters": [{"type": "text", "text": "123456"}]}
                ]
            }
        })
    );
}

#[tokio::test]
async fn meta_other_templates_have_no_button() {
    let (base, seen) = mock(StatusCode::OK, json!({"messages": [{"id": "wamid.X"}]})).await;
    let wa = meta(base);
    wa.send_template(
        "+919876543210",
        "xp_review_ready",
        vec!["P1".into(), "v3".into()],
    )
    .await
    .unwrap();
    let body = seen.0.lock().unwrap()[0].3.clone();
    assert_eq!(
        body["template"]["components"],
        json!([{"type": "body", "parameters": [
            {"type": "text", "text": "P1"}, {"type": "text", "text": "v3"}]}])
    );
}

#[tokio::test]
async fn meta_error_maps_without_echoing_body() {
    let (base, _) = mock(
        StatusCode::BAD_REQUEST,
        json!({"error": {"message": "secret 123456 echoed", "code": 131009}}),
    )
    .await;
    let wa = meta(base);
    let err = wa
        .send_template("+919876543210", "xp_sign_in_code", vec!["123456".into()])
        .await
        .unwrap_err();
    let text = format!("{err} {err:?}");
    assert!(matches!(err, ProviderError::Rejected(_)), "{text}");
    assert!(text.contains("131009"), "{text}");
    assert!(!text.contains("123456"), "{text}");
    assert!(!format!("{wa:?}").contains("test-token-not-real"));
}

#[tokio::test]
async fn meta_rate_limits_are_retried_not_final() {
    // Meta answers its rate limits with a 400 (review O3-4).
    for code in [130429, 131056] {
        let (base, _) = mock(StatusCode::BAD_REQUEST, json!({"error": {"code": code}})).await;
        let err = meta(base)
            .send_template("+919876543210", "xp_sign_in_code", vec!["123456".into()])
            .await
            .unwrap_err();
        assert!(
            matches!(err, ProviderError::Unavailable(_)),
            "{code}: {err}"
        );
    }
    assert!(providers::whatsapp::meta_error_is_transient(503, 0));
    assert!(!providers::whatsapp::meta_error_is_transient(400, 131026));
}

#[test]
fn ses_throttling_and_service_failures_are_retried() {
    use providers::email::ses_error_is_transient;
    for code in [
        "Throttling",
        "TooManyRequestsException",
        "InternalFailure",
        "ServiceUnavailable",
    ] {
        assert!(ses_error_is_transient(code, Some(400)), "{code}");
    }
    assert!(ses_error_is_transient("Whatever", Some(503)));
    assert!(ses_error_is_transient("Whatever", Some(429)));
    for code in [
        "MessageRejected",
        "MailFromDomainNotVerifiedException",
        "AccountSuspendedException",
    ] {
        assert!(!ses_error_is_transient(code, Some(400)), "{code}");
    }
}

#[test]
fn ses_builds_simple_message_with_configuration_set() {
    let msg = EmailMessage {
        to: "riya@kestrel.com".into(),
        subject: "Your code".into(),
        text: "Code 123456".into(),
        html: Some("<p>Code 123456</p>".into()),
        configuration_set: Some("xp-otp".into()),
        ..Default::default()
    };
    let content = ses_email_content(&msg).unwrap();
    let simple = content.simple().unwrap();
    assert_eq!(simple.subject().unwrap().data(), "Your code");
    assert_eq!(simple.subject().unwrap().charset(), Some("UTF-8"));
    let body = simple.body().unwrap();
    assert_eq!(body.text().unwrap().data(), "Code 123456");
    assert_eq!(body.html().unwrap().data(), "<p>Code 123456</p>");

    // The full request: sender, recipient and the configuration set (no AWS call is made).
    let conf = aws_sdk_sesv2::Config::builder()
        .behavior_version(aws_sdk_sesv2::config::BehaviorVersion::latest())
        .region(aws_sdk_sesv2::config::Region::new("ap-south-1"))
        .build();
    let ses = SesEmail::with_client(aws_sdk_sesv2::Client::from_conf(conf), "codes@xperie.nz");
    let req = ses.request(&msg).unwrap();
    assert_eq!(
        req.get_from_email_address().as_deref(),
        Some("codes@xperie.nz")
    );
    assert_eq!(req.get_configuration_set_name().as_deref(), Some("xp-otp"));
    let to = req.get_destination().as_ref().unwrap().to_addresses();
    assert_eq!(to, ["riya@kestrel.com".to_string()]);
    assert!(req.get_content().as_ref().unwrap().simple().is_some());

    let none = EmailMessage {
        configuration_set: None,
        ..msg
    };
    assert_eq!(
        ses.request(&none).unwrap().get_configuration_set_name(),
        &None
    );
}

#[test]
fn an_invitation_template_uses_its_own_language() {
    let wa = meta("http://unused".into());
    let otp = wa.message_body("+919876543210", "xp_sign_in_code", &["123456".into()]);
    assert_eq!(otp["template"]["language"]["code"], "en");
    let invite = wa.message_body(
        "+919876543210",
        "xp_invitation",
        &["Asha".into(), "https://portal.xperie.nz/sign-in".into()],
    );
    assert_eq!(invite["template"]["language"]["code"], "en_GB");
}

#[tokio::test]
async fn stand_in_providers_keep_only_the_most_recent_messages() {
    use providers::{CAPTURE_LIMIT, CaptureEmail, EmailSender, FakeWhatsApp};
    let email = CaptureEmail::new();
    let wa = FakeWhatsApp::new();
    for i in 0..CAPTURE_LIMIT + 5 {
        email
            .send(EmailMessage {
                to: format!("p{i}@example.com"),
                subject: "s".into(),
                text: "t".into(),
                html: None,
                configuration_set: None,
                ..Default::default()
            })
            .await
            .unwrap();
        wa.send_template("+919876543210", "t", vec![i.to_string()])
            .await
            .unwrap();
    }
    let sent = email.sent();
    assert_eq!(sent.len(), CAPTURE_LIMIT);
    assert_eq!(
        sent.last().unwrap().to,
        format!("p{}@example.com", CAPTURE_LIMIT + 4)
    );
    assert_eq!(wa.sent().len(), CAPTURE_LIMIT);
    email.clear();
    wa.clear();
    assert!(email.sent().is_empty() && wa.sent().is_empty());
}

#[test]
fn ses_calls_have_timeouts() {
    let t = providers::email::ses_timeouts();
    assert!(t.connect_timeout().is_some());
    assert!(t.operation_attempt_timeout().is_some());
    assert!(t.operation_timeout().is_some());
}

// ---- Plan 7 (notifications) ----

#[test]
fn ses_request_has_from_reply_to_headers_and_set() {
    let conf = aws_sdk_sesv2::Config::builder()
        .behavior_version(aws_sdk_sesv2::config::BehaviorVersion::latest())
        .region(aws_sdk_sesv2::config::Region::new("ap-south-1"))
        .build();
    let ses = SesEmail::with_client(aws_sdk_sesv2::Client::from_conf(conf), "codes@xperie.nz");
    let msg = EmailMessage {
        to: "riya@kestrel.com".into(),
        subject: "Lumen: Lighting V3 is ready for your review".into(),
        text: "Please send your feedback by Tue 2 Dec.".into(),
        configuration_set: Some("xp-notify".into()),
        from: Some("updates@mail.xperie.nz".into()),
        reply_to: Some("lena@xperie.nz".into()),
        headers: vec![
            (
                "List-Unsubscribe".into(),
                "<https://portal.xperie.nz/u?t=abc>".into(),
            ),
            (
                "List-Unsubscribe-Post".into(),
                "List-Unsubscribe=One-Click".into(),
            ),
        ],
        ..Default::default()
    };
    let req = ses.request(&msg).unwrap();
    assert_eq!(
        req.get_from_email_address().as_deref(),
        Some("updates@mail.xperie.nz")
    );
    assert_eq!(
        req.get_reply_to_addresses().as_deref(),
        Some(&["lena@xperie.nz".to_string()][..])
    );
    assert_eq!(
        req.get_configuration_set_name().as_deref(),
        Some("xp-notify")
    );
    let content = req.get_content().as_ref().unwrap();
    let headers = content.simple().unwrap().headers();
    let pairs: Vec<(&str, &str)> = headers.iter().map(|h| (h.name(), h.value())).collect();
    assert_eq!(
        pairs,
        vec![
            ("List-Unsubscribe", "<https://portal.xperie.nz/u?t=abc>"),
            ("List-Unsubscribe-Post", "List-Unsubscribe=One-Click"),
        ]
    );

    // Without the new fields the sign-in path is unchanged: default From, no Reply-To, no headers.
    let plain = EmailMessage {
        to: "riya@kestrel.com".into(),
        subject: "Your code".into(),
        text: "Code 123456".into(),
        ..Default::default()
    };
    let req = ses.request(&plain).unwrap();
    assert_eq!(
        req.get_from_email_address().as_deref(),
        Some("codes@xperie.nz")
    );
    assert_eq!(req.get_reply_to_addresses(), &None);
    assert!(
        req.get_content()
            .as_ref()
            .unwrap()
            .simple()
            .unwrap()
            .headers()
            .is_empty()
    );
}

#[tokio::test]
async fn meta_body_has_url_button_and_language() {
    use providers::TemplateMessage;
    let (base, seen) = mock(StatusCode::OK, json!({"messages": [{"id": "wamid.N"}]})).await;
    let wa = meta(base);
    let id = wa
        .send_message(&TemplateMessage {
            to_e164: "+919876543210".into(),
            template: "xp_review_ready".into(),
            language: "en".into(),
            body: vec![
                "Asha".into(),
                "Lumen film".into(),
                "Lighting V3".into(),
                "Tue 2 Dec".into(),
            ],
            url_suffix: Some("0193c7a2-0000-7000-8000-000000000001".into()),
        })
        .await
        .unwrap();
    assert_eq!(id.0, "wamid.N");
    let body = seen.0.lock().unwrap()[0].3.clone();
    assert_eq!(body["template"]["name"], "xp_review_ready");
    // The notification's own language, not the invite language of the config.
    assert_eq!(body["template"]["language"]["code"], "en");
    assert_eq!(body["to"], "919876543210");
    assert_eq!(
        body["template"]["components"],
        json!([
            {"type": "body", "parameters": [
                {"type": "text", "text": "Asha"}, {"type": "text", "text": "Lumen film"},
                {"type": "text", "text": "Lighting V3"}, {"type": "text", "text": "Tue 2 Dec"}]},
            {"type": "button", "sub_type": "url", "index": "0",
             "parameters": [{"type": "text", "text": "0193c7a2-0000-7000-8000-000000000001"}]}
        ])
    );
}

#[tokio::test]
async fn fake_records_template_messages() {
    use providers::{FakeWhatsApp, TemplateMessage};
    let wa = FakeWhatsApp::new();
    let m = TemplateMessage {
        to_e164: "+919876543210".into(),
        template: "xp_plan_ready".into(),
        language: "en".into(),
        body: vec!["Asha".into(), "Lumen film".into()],
        url_suffix: Some("n1".into()),
    };
    wa.send_message(&m).await.unwrap();
    wa.send_template("+919876543211", "xp_sign_in_code", vec!["123456".into()])
        .await
        .unwrap();
    let all = wa.messages();
    assert_eq!(all.len(), 2);
    assert_eq!(all[0], m);
    assert_eq!(all[1].template, "xp_sign_in_code");
    assert_eq!(all[1].url_suffix, None);
    // sent() keeps its old shape for the sign-in path's tests.
    assert_eq!(
        wa.sent()[0],
        (
            "+919876543210".to_string(),
            "xp_plan_ready".to_string(),
            m.body.clone()
        )
    );
}
