//! Delivery reliability (review O-13): every sign-in code and invitation send is recorded,
//! transient failures are retried a bounded number of times, and staff see "delivery failed"
//! on an invitation whose last delivery failed.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use api::{AppState, build_app};
use async_trait::async_trait;
use axum::http::{Method, StatusCode};
use db::testing::MemberStatus;
use providers::{EmailMessage, EmailSender, ProviderError, ProviderMessageId};
use serde_json::{Value, json};
use sqlx::PgPool;

use crate::common::*;

/// An email sender that answers from a script (then succeeds), counting calls.
#[derive(Clone, Default)]
struct Scripted {
    script: Arc<Mutex<VecDeque<Result<(), ProviderError>>>>,
    calls: Arc<Mutex<usize>>,
}

impl Scripted {
    fn new(script: Vec<Result<(), ProviderError>>) -> Self {
        Self {
            script: Arc::new(Mutex::new(script.into())),
            calls: Arc::default(),
        }
    }
    fn calls(&self) -> usize {
        *self.calls.lock().unwrap()
    }
}

#[async_trait]
impl EmailSender for Scripted {
    async fn send(&self, _msg: EmailMessage) -> providers::Result<ProviderMessageId> {
        *self.calls.lock().unwrap() += 1;
        match self.script.lock().unwrap().pop_front() {
            Some(Err(e)) => Err(e),
            _ => Ok(ProviderMessageId("ses-ok".into())),
        }
    }
}

fn unavailable() -> Result<(), ProviderError> {
    Err(ProviderError::Unavailable(
        "ses request failed (Throttling)".into(),
    ))
}

fn rejected() -> Result<(), ProviderError> {
    Err(ProviderError::Rejected("ses error MessageRejected".into()))
}

/// The harness with its email sender replaced.
async fn harness_with_email(pool: PgPool, email: Scripted) -> Harness {
    let mut h = harness(pool).await;
    let mut config = api::Config::test_default();
    config.google_client_id = "client".into();
    config.google_client_secret = "secret".into();
    config.google_workspace_domain = "xperie.nz".into();
    h.app = build_app(AppState {
        db: h.db.app.clone(),
        live: api::live::Hub::new(h.db.app.clone()),
        config: Arc::new(config),
        clock: h.clock.clone(),
        email: Arc::new(email),
        whatsapp: Arc::new(h.wa.clone()),
        google: h.google.clone(),
        storage: h.storage.clone(),
        sales: std::sync::Arc::new(api::sales_deps::SalesDeps::fake()),
        assistant: api::state::AssistantDeps::not_configured(),
    });
    h
}

/// (purpose, channel, status, attempts, error_code) of every delivery, oldest first, once none
/// is still queued.
async fn settled(h: &Harness, n: usize) -> Vec<(String, String, String, i32, Option<String>)> {
    for _ in 0..300 {
        let rows: Vec<(String, String, String, i32, Option<String>)> = sqlx::query_as(
            "select purpose, channel, status, attempts, error_code \
             from app.message_deliveries order by id",
        )
        .fetch_all(&h.db.admin)
        .await
        .unwrap();
        if rows.len() >= n && rows.iter().all(|r| r.2 != "queued") {
            return rows;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("deliveries did not settle");
}

async fn invite_sam(h: &Harness, session: &str) -> Value {
    let res = h
        .call(
            Method::POST,
            "/api/admin/invitations/studio",
            Some(session),
            Some(json!({"display_name": "Sam", "email": "sam@xperie.nz",
                        "role_id": h.roles.artist, "is_freelancer": false})),
        )
        .await;
    assert_eq!(res.status(), StatusCode::CREATED);
    body_json(res).await
}

async fn admin_view_of(h: &Harness, session: &str, name: &str) -> Value {
    let res = h
        .get("/api/admin/users", Some(&format!("xp_session={session}")))
        .await;
    assert_eq!(res.status(), StatusCode::OK);
    let users = body_json(res).await;
    users
        .as_array()
        .unwrap()
        .iter()
        .find(|u| u["display_name"] == name)
        .cloned()
        .unwrap()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_transient_failure_is_retried_and_recorded(pool: PgPool) {
    let email = Scripted::new(vec![unavailable(), unavailable()]);
    let h = harness_with_email(pool, email.clone()).await;
    let asha = h.admin_user().await;
    let s = h.session_for(asha).await;
    invite_sam(&h, &s).await;
    let rows = settled(&h, 1).await;
    assert_eq!(
        rows,
        vec![("invitation".into(), "email".into(), "sent".into(), 3, None)]
    );
    assert_eq!(email.calls(), 3);
    assert_eq!(
        admin_view_of(&h, &s, "Sam").await["invitation_delivery_failed"],
        false
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn retries_are_bounded_and_a_failed_invitation_shows_until_resent(pool: PgPool) {
    let email = Scripted::new(vec![unavailable(), unavailable(), unavailable()]);
    let h = harness_with_email(pool, email.clone()).await;
    let asha = h.admin_user().await;
    let s = h.session_for(asha).await;
    let created = invite_sam(&h, &s).await;
    let rows = settled(&h, 1).await;
    assert_eq!(rows.len(), 1);
    assert_eq!((rows[0].2.as_str(), rows[0].3), ("failed", 3));
    assert_eq!(
        rows[0].4.as_deref(),
        Some("provider unavailable: ses request failed (Throttling)")
    );
    assert_eq!(email.calls(), 3, "three attempts, no more");
    let sam = admin_view_of(&h, &s, "Sam").await;
    assert_eq!(sam["invitation_delivery_failed"], true);

    // Resend: this time it goes through, and the warning disappears.
    let id = created["id"].as_str().unwrap();
    let res = h
        .call(
            Method::POST,
            &format!("/api/admin/invitations/{id}/resend"),
            Some(&s),
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::OK);
    let rows = settled(&h, 2).await;
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[1].2, "sent");
    assert_eq!(
        admin_view_of(&h, &s, "Sam").await["invitation_delivery_failed"],
        false
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_rejection_is_not_retried_and_project_people_show_it(pool: PgPool) {
    let email = Scripted::new(vec![rejected()]);
    let h = harness_with_email(pool, email.clone()).await;
    let asha = h.admin_user().await;
    let s = h.session_for(asha).await;
    let kestrel = h.studio.client_company("Kestrel").await.unwrap();
    let p1 = h
        .studio
        .project(kestrel, "P1", "Launch film")
        .await
        .unwrap();
    let res = h
        .call(
            Method::POST,
            &format!("/api/projects/{}/invitations", p1.as_uuid()),
            Some(&s),
            Some(json!({"display_name": "Neha", "email": "neha@kestrel.com",
                        "role_id": h.roles.client_reviewer})),
        )
        .await;
    assert!(res.status().is_success(), "{}", res.status());
    let rows = settled(&h, 1).await;
    assert_eq!((rows[0].2.as_str(), rows[0].3), ("failed", 1));
    assert_eq!(email.calls(), 1);

    let res = h
        .get(
            &format!("/api/projects/{}/people", p1.as_uuid()),
            Some(&format!("xp_session={s}")),
        )
        .await;
    assert_eq!(res.status(), StatusCode::OK);
    let body = body_json(res).await;
    let neha = body["people"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["name"] == "Neha")
        .cloned()
        .unwrap();
    assert_eq!(neha["invitation_delivery_failed"], true);

    // Client callers never see delivery details.
    let riya = h
        .studio
        .client(kestrel, "Riya", "riya@kestrel.com")
        .await
        .unwrap();
    h.studio
        .member(p1, riya, Some(h.roles.client_lead), MemberStatus::Active)
        .await
        .unwrap();
    let rs = h.session_for(riya).await;
    let res = h
        .get(
            &format!("/api/projects/{}/people", p1.as_uuid()),
            Some(&format!("xp_session={rs}")),
        )
        .await;
    let text = body_json(res).await.to_string();
    assert!(!text.contains("delivery"), "{text}");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn sign_in_code_sends_are_recorded_without_the_recipient(pool: PgPool) {
    let email = Scripted::new(vec![]);
    let h = harness_with_email(pool, email.clone()).await;
    let kestrel = h.studio.client_company("Kestrel").await.unwrap();
    h.studio
        .client(kestrel, "Riya", "riya@kestrel.com")
        .await
        .unwrap();
    let res = h
        .call(
            Method::POST,
            "/api/auth/code/request",
            None,
            Some(json!({"identifier": "riya@kestrel.com", "channel": "email"})),
        )
        .await;
    assert_eq!(res.status(), StatusCode::ACCEPTED);
    let rows = settled(&h, 1).await;
    assert_eq!(
        rows,
        vec![(
            "sign_in_code".into(),
            "email".into(),
            "sent".into(),
            1,
            None
        )]
    );
    let leaked: i64 = sqlx::query_scalar(
        "select count(*) from app.message_deliveries d where d::text like '%riya%'",
    )
    .fetch_one(&h.db.admin)
    .await
    .unwrap();
    assert_eq!(leaked, 0);
}
