#![allow(clippy::type_complexity)]
//! WhatsApp messages and recordings (plan task G5).

mod common;

use chrono::{DateTime, Utc};
use common::*;
use sqlx::PgPool;
use uuid::Uuid;

async fn wa(
    w: &World,
    person: Uuid,
    direction: &str,
    body: &str,
    status: &str,
    sent: &str,
    wa_id: &str,
) {
    sqlx::query(
        r#"insert into tw."_whatsAppMessage" (direction, body, status, "waMessageId", "templateName", "sentAt", "personId")
           values ($1, $2, $3, $4, case when $1 = 'OUT' and $2 = '' then 'intro' end, $5::timestamptz, $6)"#,
    )
    .bind(direction)
    .bind(body)
    .bind(status)
    .bind(wa_id)
    .bind(sent)
    .bind(person)
    .execute(&w.pool)
    .await
    .unwrap();
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn whatsapp_messages_arrive_in_order_and_once(pool: PgPool) {
    let w = setup(pool).await;
    let p = person(
        &w.pool,
        P {
            first: "Anita",
            last: "Rao",
            number: Some("9876501234"),
            ..Default::default()
        },
    )
    .await;
    let gone = person(
        &w.pool,
        P {
            first: "Gone",
            last: "X",
            deleted: true,
            ..Default::default()
        },
    )
    .await;
    wa(
        &w,
        p,
        "OUT",
        "",
        "DELIVERED",
        "2026-11-10T05:00:00Z",
        "wamid.1",
    )
    .await;
    wa(
        &w,
        p,
        "IN",
        "Yes, send details",
        "READ",
        "2026-11-10T06:30:00Z",
        "wamid.2",
    )
    .await;
    wa(
        &w,
        p,
        "OUT",
        "Sent the deck",
        "FAILED",
        "2026-11-10T07:00:00Z",
        "wamid.3",
    )
    .await;
    wa(
        &w,
        gone,
        "IN",
        "hello",
        "READ",
        "2026-11-10T07:00:00Z",
        "wamid.4",
    )
    .await;
    let report = copy(&w, |_| {}).await;
    let s = report.step("whatsapp").unwrap();
    assert_eq!((s.read, s.created), (4, 3));
    assert_eq!(s.skipped.get("person not copied"), Some(&1));
    let rows: Vec<(String, String, String, Option<String>, DateTime<Utc>)> = sqlx::query_as(
        "select direction, body, status, template, at from app.sales_wa_messages where studio_id = $1 order by at, id",
    )
    .bind(w.studio)
    .fetch_all(&w.pool)
    .await
    .unwrap();
    assert_eq!(rows.len(), 3);
    assert_eq!(
        (rows[0].0.as_str(), rows[0].2.as_str(), rows[0].3.as_deref()),
        ("out", "delivered", Some("intro"))
    );
    assert_eq!(
        (rows[1].0.as_str(), rows[1].1.as_str(), rows[1].2.as_str()),
        ("in", "Yes, send details", "read")
    );
    assert_eq!(rows[2].2, "failed");
    assert!(rows[0].4 < rows[1].4 && rows[1].4 < rows[2].4);
    let again = copy(&w, |_| {}).await;
    let s = again.step("whatsapp").unwrap();
    assert_eq!((s.created, s.updated, s.unchanged), (0, 0, 3));
}

async fn call_with_recording(w: &World, person: Uuid, file_id: &str) -> Uuid {
    sqlx::query_scalar(
        r#"insert into tw."_voipCall" ("exotelCallSid", direction, status, "repMemberId", "toNumber", "startedAt", "personId", recording)
           values ('CA-9', 'OUT', 'COMPLETED', $1::text, '9876501234', '2026-11-10T05:00:00Z', $2,
                   jsonb_build_array(jsonb_build_object('fileId', $3::text, 'label', 'call.mp3'))) returning id"#,
    )
    .bind(w.m_ravi)
    .bind(person)
    .bind(file_id)
    .fetch_one(&w.pool)
    .await
    .unwrap()
}

fn temp_dir(tag: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("twenty-copy-{tag}-{}", Uuid::now_v7()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_recording_file_becomes_an_attachment_on_its_call(pool: PgPool) {
    let w = setup(pool).await;
    let p = person(
        &w.pool,
        P {
            first: "Anita",
            last: "Rao",
            number: Some("9876501234"),
            ..Default::default()
        },
    )
    .await;
    let fid = Uuid::now_v7().to_string();
    call_with_recording(&w, p, &fid).await;
    let files = temp_dir("in");
    std::fs::create_dir_all(files.join("workspace-x")).unwrap();
    std::fs::write(
        files.join("workspace-x").join(format!("{fid}.mp3")),
        b"made-up audio",
    )
    .unwrap();
    let out = temp_dir("out");
    let report = copy(&w, |o| {
        o.files = Some(files.clone());
        o.files_out = Some(out.clone());
    })
    .await;
    let s = report.step("recordings").unwrap();
    assert_eq!((s.read, s.created), (1, 1));
    let (kind, key, bytes, ref_id, person_id): (String, String, i64, Option<Uuid>, Option<Uuid>) = sqlx::query_as(
        "select kind, object_key, bytes, ref_id, person_id from app.sales_attachments where studio_id = $1",
    )
    .bind(w.studio)
    .fetch_one(&w.pool)
    .await
    .unwrap();
    let call: Uuid = sqlx::query_scalar("select id from app.sales_calls where studio_id = $1")
        .bind(w.studio)
        .fetch_one(&w.pool)
        .await
        .unwrap();
    assert_eq!(
        (kind.as_str(), bytes, ref_id, person_id.is_some()),
        ("recording", 13, Some(call), true)
    );
    assert!(key.starts_with(&format!("sales/{}/recording/", w.studio)));
    assert_eq!(std::fs::read(out.join(&key)).unwrap(), b"made-up audio");
    let again = copy(&w, |o| {
        o.files = Some(files.clone());
        o.files_out = Some(out.clone());
    })
    .await;
    let s = again.step("recordings").unwrap();
    assert_eq!((s.created, s.unchanged), (0, 1));
    std::fs::remove_dir_all(&files).ok();
    std::fs::remove_dir_all(&out).ok();
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn without_file_access_recordings_are_counted_not_failed(pool: PgPool) {
    let w = setup(pool).await;
    let p = person(
        &w.pool,
        P {
            first: "Anita",
            last: "Rao",
            number: Some("9876501234"),
            ..Default::default()
        },
    )
    .await;
    call_with_recording(&w, p, &Uuid::now_v7().to_string()).await;
    let report = copy(&w, |_| {}).await;
    let s = report.step("recordings").unwrap();
    assert_eq!((s.read, s.created), (1, 0));
    assert_eq!(s.skipped.get("not copied: no file access"), Some(&1));
    assert_eq!(
        count(
            &w.pool,
            "select count(*) from app.sales_attachments where studio_id = $1",
            w.studio
        )
        .await,
        0
    );
    // The call itself is copied.
    assert_eq!(report.step("calls").unwrap().created, 1);
}
