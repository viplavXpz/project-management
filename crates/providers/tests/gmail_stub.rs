//! The real Gmail client's history reading, against a local stub of `/history` (round 2, 5.13).
//! Nothing here talks to Google.

use std::sync::{Arc, Mutex};

use axum::{
    Json, Router,
    extract::{RawQuery, State},
    routing::get,
};
use providers::gmail::{HttpGmail, MAX_HISTORY_PAGES, Mailbox};
use serde_json::{Value, json};

#[derive(Clone, Default)]
struct Seen(Arc<Mutex<Vec<String>>>);

/// A stub answering `/history` with `pages(page_token)`; every query is kept.
async fn stub(pages: fn(Option<&str>) -> Value) -> (String, Seen) {
    let seen = Seen::default();
    let app = Router::new()
        .route(
            "/history",
            get(
                move |State(seen): State<Seen>, RawQuery(q): RawQuery| async move {
                    let q = q.unwrap_or_default();
                    seen.0.lock().unwrap().push(q.clone());
                    let token = q
                        .split('&')
                        .find_map(|kv| kv.strip_prefix("pageToken="))
                        .map(str::to_string);
                    Json(pages(token.as_deref()))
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

fn gmail(base: &str) -> HttpGmail {
    HttpGmail::with_base(base, base).unwrap()
}

fn added(id: &str) -> Value {
    json!({ "message": { "id": id, "threadId": "t1" } })
}

/// One record holding three messages, over two pages: the marks only move past a record once
/// its last message is handled. A label taken off (DRAFT, SPAM, TRASH) lists the message again;
/// UNREAD does not; a message listed twice is read once.
#[tokio::test]
async fn resume_marks_follow_records_over_two_pages() {
    let (base, seen) = stub(|token| match token {
        None => json!({
            "historyId": "110",
            "nextPageToken": "p2",
            "history": [
                { "id": "101", "messagesAdded": [added("m1"), added("m2"), added("m3")] }
            ]
        }),
        Some(_) => json!({
            "historyId": "110",
            "history": [
                { "id": "102", "labelsRemoved": [
                    { "message": { "id": "m9" }, "labelIds": ["UNREAD"] },
                    { "message": { "id": "m4" }, "labelIds": ["SPAM"] }
                ] },
                { "id": "103", "messagesAdded": [added("m1")] },
                { "id": "104", "labelsRemoved": [
                    { "message": { "id": "m5" }, "labelIds": ["DRAFT"] }
                ] }
            ]
        }),
    })
    .await;
    let c = gmail(&base)
        .changes_since("test-token", "100")
        .await
        .unwrap();
    assert_eq!(c.message_ids, vec!["m1", "m2", "m3", "m4", "m5"]);
    assert_eq!(c.resume_marks, vec!["100", "100", "101", "102", "104"]);
    assert_eq!(c.history_id, "110");
    let asked = seen.0.lock().unwrap().clone();
    assert_eq!(asked.len(), 2);
    for q in &asked {
        assert!(q.contains("startHistoryId=100"), "{q}");
        assert!(q.contains("historyTypes=messageAdded"), "{q}");
        assert!(q.contains("historyTypes=labelRemoved"), "{q}");
    }
    assert!(!asked[0].contains("pageToken"));
    assert!(asked[1].contains("pageToken=p2"));
}

/// Round 2 (5.4): with pages still to read after the last one a check reads, the new marker is
/// the last record read, never the mailbox's latest (which would skip everything between).
#[tokio::test]
async fn pages_left_over_resume_from_the_last_record_read() {
    let (base, seen) = stub(|token| {
        let n: u64 = token.and_then(|t| t.parse().ok()).unwrap_or(0);
        json!({
            "historyId": "999999",
            "nextPageToken": (n + 1).to_string(),
            "history": [
                { "id": (1000 + n).to_string(), "messagesAdded": [added(&format!("m{n}"))] }
            ]
        })
    })
    .await;
    let c = gmail(&base)
        .changes_since("test-token", "900")
        .await
        .unwrap();
    assert_eq!(seen.0.lock().unwrap().len(), MAX_HISTORY_PAGES);
    assert_eq!(c.message_ids.len(), MAX_HISTORY_PAGES);
    let last = (1000 + MAX_HISTORY_PAGES as u64 - 1).to_string();
    assert_eq!(c.history_id, last);
    assert_eq!(c.resume_marks.last(), Some(&last));
}

/// A stub answering `/messages/{id}` with `answer(id)`: a status and a JSON body; every query is
/// kept.
async fn message_stub(answer: fn(&str) -> (u16, Value)) -> (String, Seen) {
    use axum::extract::Path;
    use axum::http::StatusCode;
    let seen = Seen::default();
    let app =
        Router::new()
            .route(
                "/messages/{id}",
                get(
                    move |State(seen): State<Seen>,
                          Path(id): Path<String>,
                          RawQuery(q): RawQuery| async move {
                        seen.0.lock().unwrap().push(q.unwrap_or_default());
                        let (status, body) = answer(&id);
                        (StatusCode::from_u16(status).unwrap(), Json(body))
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

fn a_message(id: &str) -> Value {
    json!({
        "id": id, "threadId": "t1", "labelIds": ["INBOX"], "snippet": "", "internalDate": "1765447200000",
        "payload": { "mimeType": "text/plain", "headers": [
            { "name": "From", "value": "Anita Rao <anita@brightleaf.example>" },
            { "name": "Subject", "value": "Re: Films" }
        ] }
    })
}

/// Round 3 (5.1): Gmail answers a rate limit with a 403 too. That is "too many requests" (tried
/// again, and surely nothing was done), never "refused for good"; a 403 for a missing scope stays
/// a refusal of the mailbox, not of the message. The headers of a message are read with
/// `format=metadata`.
#[tokio::test]
async fn a_rate_limit_403_is_tried_again_and_headers_are_metadata() {
    use providers::gmail::MailError;
    let (base, seen) = message_stub(|id| match id {
        "busy" => (
            403,
            json!({ "error": { "code": 403, "message": "User-rate limit exceeded",
                "errors": [{ "domain": "usageLimits", "reason": "userRateLimitExceeded" }] } }),
        ),
        "scope" => (
            403,
            json!({ "error": { "code": 403, "status": "PERMISSION_DENIED",
                "errors": [{ "reason": "insufficientPermissions" }] } }),
        ),
        "bad" => (400, json!({ "error": { "code": 400 } })),
        other => (200, a_message(other)),
    })
    .await;
    let g = gmail(&base);
    let busy = g.message("test-token", "busy").await.unwrap_err();
    assert_eq!(busy, MailError::Unavailable("status 429".into()));
    assert!(busy.surely_not_done());
    assert!(!busy.refused_for_good());
    let scope = g.message("test-token", "scope").await.unwrap_err();
    assert_eq!(scope, MailError::Rejected("status 403".into()));
    assert!(
        !scope.refused_for_good(),
        "the mailbox's trouble, not the message's"
    );
    let bad = g.message("test-token", "bad").await.unwrap_err();
    assert!(bad.refused_for_good());
    let h = g.message_headers("test-token", "m7").await.unwrap();
    assert_eq!(h.from_addr, "anita@brightleaf.example");
    assert_eq!(h.subject, "Re: Films");
    let asked = seen.0.lock().unwrap().clone();
    let last = asked.last().unwrap();
    assert!(last.contains("format=metadata"), "{last}");
    assert!(last.contains("metadataHeaders=Subject"), "{last}");
}
