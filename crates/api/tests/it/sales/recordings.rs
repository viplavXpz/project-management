//! Lane C, Task C3: recordings are copied into our storage, played only from there by the
//! call's rep or a holder of `sales.recordings_all`, and deleted after the retention period.

use axum::http::{Method, StatusCode};
use chrono::Duration;
use providers::calls::{CallDetails, RecordingBytes};
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

use super::calls::{Calling, HOOK_KEY, calling, completed};

const URL: &str = "https://recordings.exotel.example/rec-1.mp3";
const AUDIO: &[u8] = &[0xFF, 0xFB, 0x90, 0x64, 1, 2, 3, 4];

fn answered_with_recording() -> CallDetails {
    CallDetails {
        recording_url: Some(URL.into()),
        ..completed(14)
    }
}

/// Rep A calls Anita, she answers, the call ends; the recording is (or is not) there.
async fn answered_call(t: &Calling, recording_ready: bool) -> Uuid {
    if recording_ready {
        t.fake.script_recording(
            URL,
            Ok(RecordingBytes {
                content_type: "audio/mpeg".into(),
                bytes: AUDIO.to_vec(),
            }),
        );
    }
    let id = t.start().await;
    let sid = t.provider_id(id).await;
    t.fake.set_details(&sid, Ok(answered_with_recording()));
    assert_eq!(
        t.hook(HOOK_KEY, json!({ "CallSid": sid, "Status": "completed" }))
            .await,
        StatusCode::OK
    );
    t.jobs().await;
    id
}

async fn tab(t: &Calling, session: &str) -> Value {
    let (s, b) = t
        .call(
            Method::GET,
            &format!("/api/sales/people/{}/calls", t.anita),
            session,
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{b}");
    b
}

async fn object_key(t: &Calling, call: Uuid) -> Option<String> {
    sqlx::query_scalar(
        "select object_key from app.sales_attachments where kind = 'recording' and ref_id = $1",
    )
    .bind(call)
    .fetch_optional(&t.h.db.admin)
    .await
    .unwrap()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_recording_is_copied_and_playable_by_its_rep(pool: PgPool) {
    let t = calling(pool).await;
    let id = answered_call(&t, true).await;
    let key = object_key(&t, id).await.expect("a recording attachment");
    assert_eq!(t.h.storage().object(&key).as_deref(), Some(AUDIO));
    let (person, by, bytes, ct): (Option<Uuid>, Option<Uuid>, i64, String) = sqlx::query_as(
        "select person_id, created_by, bytes, content_type from app.sales_attachments where object_key = $1",
    )
    .bind(&key)
    .fetch_one(&t.h.db.admin)
    .await
    .unwrap();
    assert_eq!(person, Some(t.anita.as_uuid()));
    assert_eq!(by, Some(t.w.rep_a.as_uuid()));
    assert_eq!((bytes, ct.as_str()), (AUDIO.len() as i64, "audio/mpeg"));
    let b = tab(&t, &t.rep_a).await;
    let calls = b["calls"].as_array().unwrap();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0]["id"], id.to_string());
    assert_eq!(calls[0]["recording"], "ready");
    assert_eq!(calls[0]["result"], "answered");
    assert_eq!(calls[0]["rep_name"], "Ravi Rep");
    assert_eq!(calls[0]["talk_s"], 14);
    let (s, b) = t
        .call(
            Method::GET,
            &format!("/api/sales/calls/{id}/recording"),
            &t.rep_a,
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{b}");
    assert!(b["url"].as_str().unwrap().contains(&key));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn another_rep_cannot_play_it_and_the_lead_can(pool: PgPool) {
    let t = calling(pool).await;
    let id = answered_call(&t, true).await;
    let uri = format!("/api/sales/calls/{id}/recording");
    let (s, _) = t.call(Method::GET, &uri, &t.rep_b, None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _) = t.call(Method::GET, &uri, &t.lead, None).await;
    assert_eq!(s, StatusCode::OK);
    // Anita moves to rep B: rep B now sees her calls, but still cannot play rep A's recording.
    sqlx::query("update app.sales_companies set owner_id = $1")
        .bind(t.w.rep_b.as_uuid())
        .execute(&t.h.db.admin)
        .await
        .unwrap();
    sqlx::query("update app.sales_people set owner_id = $1")
        .bind(t.w.rep_b.as_uuid())
        .execute(&t.h.db.admin)
        .await
        .unwrap();
    let b = tab(&t, &t.rep_b).await;
    assert_eq!(b["calls"].as_array().unwrap().len(), 1);
    let (s, _) = t.call(Method::GET, &uri, &t.rep_b, None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    // And rep A no longer sees Anita at all.
    let (s, _) = t
        .call(
            Method::GET,
            &format!("/api/sales/people/{}/calls", t.anita),
            &t.rep_a,
            None,
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn playing_writes_an_audit_event(pool: PgPool) {
    let t = calling(pool).await;
    let id = answered_call(&t, true).await;
    let (s, _) = t
        .call(
            Method::GET,
            &format!("/api/sales/calls/{id}/recording"),
            &t.lead,
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    let (actor, target, kind): (Uuid, Uuid, String) = sqlx::query_as(
        "select actor_user_id, target_id, target_type from app.audit_events \
         where action = 'sales.recording.played'",
    )
    .fetch_one(&t.h.db.admin)
    .await
    .unwrap();
    assert_eq!(
        (actor, target, kind.as_str()),
        (t.w.lead.as_uuid(), id, "sales_call")
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_recording_that_never_arrives_ends_as_none(pool: PgPool) {
    let t = calling(pool).await;
    let id = answered_call(&t, false).await;
    assert_eq!(tab(&t, &t.rep_a).await["calls"][0]["recording"], "waiting");
    // 1, 5, 15 minutes: still on its way.
    for wait in [1, 5, 15] {
        t.later(Duration::minutes(wait)).await;
        assert_eq!(
            tab(&t, &t.rep_a).await["calls"][0]["recording"],
            "waiting",
            "after {wait} more minutes"
        );
    }
    // 60 more minutes: it never came; the job stops trying.
    t.later(Duration::minutes(60)).await;
    assert_eq!(tab(&t, &t.rep_a).await["calls"][0]["recording"], "none");
    let tries = t
        .fake
        .requests()
        .iter()
        .filter(|r| matches!(r, providers::calls::FakeRequest::Recording(_)))
        .count();
    assert_eq!(tries, 5);
    t.later(Duration::hours(3)).await;
    let again = t
        .fake
        .requests()
        .iter()
        .filter(|r| matches!(r, providers::calls::FakeRequest::Recording(_)))
        .count();
    assert_eq!(again, 5);
    let (s, _) = t
        .call(
            Method::GET,
            &format!("/api/sales/calls/{id}/recording"),
            &t.rep_a,
            None,
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_recording_that_comes_late_is_copied(pool: PgPool) {
    let t = calling(pool).await;
    let id = answered_call(&t, false).await;
    t.later(Duration::minutes(1)).await;
    t.fake.script_recording(
        URL,
        Ok(RecordingBytes {
            content_type: "audio/mpeg".into(),
            bytes: AUDIO.to_vec(),
        }),
    );
    t.later(Duration::minutes(5)).await;
    assert!(object_key(&t, id).await.is_some());
    assert_eq!(tab(&t, &t.rep_a).await["calls"][0]["recording"], "ready");
}

/// The live hints rep A got about this call.
async fn call_hints(t: &Calling, call: Uuid) -> i64 {
    sqlx::query_scalar(
        "select count(*) from app.live_events where topic = 'sales_calls' and user_id = $1 and subject_id = $2",
    )
    .bind(t.w.rep_a.as_uuid())
    .bind(call)
    .fetch_one(&t.h.db.admin)
    .await
    .unwrap()
}

/// Wave 2 (browser specs): a Calls tab left open showed "Recording on its way" until a reload,
/// because the copy landing told no one. The rep's tab is now told, with the call's id.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_rep_is_told_when_the_recording_lands(pool: PgPool) {
    let t = calling(pool).await;
    let id = answered_call(&t, false).await;
    let before = call_hints(&t, id).await;
    t.fake.script_recording(
        URL,
        Ok(RecordingBytes {
            content_type: "audio/mpeg".into(),
            bytes: AUDIO.to_vec(),
        }),
    );
    t.later(Duration::minutes(1)).await;
    assert_eq!(tab(&t, &t.rep_a).await["calls"][0]["recording"], "ready");
    assert!(
        call_hints(&t, id).await > before,
        "the rep's Calls tab is told"
    );
}

async fn purge(t: &Calling) {
    sqlx::query(
        "insert into app.sales_jobs (studio_id, kind, payload, idempotency_key, run_after, created_at, updated_at) \
         values ($1, 'calling.purge_recordings', '{}', $2, $3, $3, $3)",
    )
    .bind(t.w.studio.as_uuid())
    .bind(format!("test-purge-{}", Uuid::now_v7()))
    .bind(t.now())
    .execute(&t.h.db.admin)
    .await
    .unwrap();
    t.jobs().await;
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn recordings_older_than_the_setting_are_deleted_and_the_call_stays(pool: PgPool) {
    let t = calling(pool).await;
    let id = answered_call(&t, true).await;
    let key = object_key(&t, id).await.unwrap();
    // Eleven months on: kept.
    t.h.clock.set(t.now() + Duration::days(335));
    purge(&t).await;
    assert!(t.h.storage().object(&key).is_some());
    // Thirteen months on: gone, and the call stays.
    t.h.clock.set(t.now() + Duration::days(60));
    purge(&t).await;
    assert!(t.h.storage().object(&key).is_none());
    assert_eq!(object_key(&t, id).await, None);
    // A year on, the rep signs in again.
    let rep_a = t.h.session_for(t.w.rep_a).await;
    let b = tab(&t, &rep_a).await;
    assert_eq!(b["calls"][0]["id"], id.to_string());
    assert_eq!(b["calls"][0]["recording"], "none");
    assert_eq!(b["calls"][0]["result"], "answered");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_calls_tab_pages(pool: PgPool) {
    let t = calling(pool).await;
    let mut c = t.h.db.admin.acquire().await.unwrap();
    for i in 0..30 {
        db::sales::testing::call(
            &mut c,
            t.anita,
            t.w.rep_a,
            "no_answer",
            t.now() - Duration::minutes(i),
        )
        .await
        .unwrap();
    }
    drop(c);
    let b = tab(&t, &t.rep_a).await;
    assert_eq!(b["calls"].as_array().unwrap().len(), 25);
    let cursor = b["next_cursor"].as_str().unwrap().to_string();
    let (s, b2) = t
        .call(
            Method::GET,
            &format!("/api/sales/people/{}/calls?cursor={cursor}", t.anita),
            &t.rep_a,
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(b2["calls"].as_array().unwrap().len(), 5);
    assert!(b2["next_cursor"].is_null());
    let (s, _) = t
        .call(
            Method::GET,
            &format!("/api/sales/people/{}/calls?cursor=nonsense", t.anita),
            &t.rep_a,
            None,
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
}
