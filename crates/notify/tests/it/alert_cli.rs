//! Plan 8 H7: `xp-notifier alert` raises through Plan 7's interface and, when the database cannot
//! take the alert, emails `ALERT_FALLBACK_EMAIL` directly.

use db::testing::TestDb;
use notify::alerts::{
    AdminAlert, AlertKind, RaiseOutcome, parse_fallback_recipients, raise_or_email,
};
use providers::CaptureEmail;
use sqlx::PgPool;

fn alert(key: &str) -> AdminAlert {
    AdminAlert {
        kind: AlertKind::BackupFailed,
        dedupe_key: key.into(),
        title: "Backups failing".into(),
        detail: "The nightly backup failed twice in a row.".into(),
    }
}

fn now() -> chrono::DateTime<chrono::Utc> {
    chrono::Utc::now()
}

#[test]
fn fallback_addresses_are_parsed() {
    assert_eq!(
        parse_fallback_recipients(" a@x.com;b@y.com , nope, c d@z.com"),
        vec!["a@x.com", "b@y.com"]
    );
    assert!(parse_fallback_recipients("").is_empty());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn cli_raises_through_the_database_and_dedupes(pool: PgPool) {
    let db = TestDb::new(pool).await.unwrap();
    db.studio("Xperienz").await.unwrap();
    let notifier = db.notifier_pool().await.unwrap();
    let email = CaptureEmail::new();
    let to = vec!["owner@example.com".to_string()];
    let a = alert("backup:nightly");
    let first = raise_or_email(&notifier, &email, &to, None, &a, now()).await;
    assert_eq!(first, Ok(RaiseOutcome::Raised));
    let second = raise_or_email(&notifier, &email, &to, None, &a, now()).await;
    assert_eq!(second, Ok(RaiseOutcome::Deduped));
    assert!(
        email.sent().is_empty(),
        "the database took it: no direct email"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn cli_emails_the_fallback_when_the_database_is_down(pool: PgPool) {
    let db = TestDb::new(pool).await.unwrap();
    db.studio("Xperienz").await.unwrap();
    let notifier = db.notifier_pool().await.unwrap();
    notifier.close().await;
    let email = CaptureEmail::new();
    let to = vec![
        "owner@example.com".to_string(),
        "second@example.com".to_string(),
    ];
    let out = raise_or_email(
        &notifier,
        &email,
        &to,
        Some("alerts@example.com"),
        &alert("k"),
        now(),
    )
    .await;
    assert_eq!(out, Ok(RaiseOutcome::Emailed(2)));
    let sent = email.sent();
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[0].subject, "[Xperienz] Backups failing");
    assert_eq!(sent[0].from.as_deref(), Some("alerts@example.com"));
    assert!(sent[0].text.contains("twice in a row"));
    assert!(sent[0].text.contains("sent directly"));
    // No fallback addresses: the failure is reported to the caller (the CLI exits non-zero).
    let err = raise_or_email(&notifier, &email, &[], None, &alert("k"), now())
        .await
        .unwrap_err();
    assert!(err.starts_with("database:"), "{err}");
    assert_eq!(email.sent().len(), 2);
}
