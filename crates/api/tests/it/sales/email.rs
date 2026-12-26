//! Lane E, Task E2: email from the rep's own mailbox, templates and their files (the brochure is
//! the "Brochure" template's PDF since 17 Dec), replies.

use api::sales_jobs::google::{MAILBOX_CHECK, check_rep, handlers, periodic};
use axum::{
    body::Body,
    http::{Method, Request, StatusCode, header},
};
use chrono::Duration;
use domain::clock::Clock;
use domain::sales::ids::SalesPersonId;
use providers::gmail::{InMail, MailError};
use serde_json::{Value, json};
use sqlx::PgPool;

use super::google_connect::{G, g_harness};
use crate::common::*;

const ANITA: &str = "anita@brightleaf.example";

impl G {
    async fn send(
        &self,
        session: &str,
        person: SalesPersonId,
        body: Value,
        key: Option<&str>,
    ) -> (StatusCode, Value) {
        let mut req = Request::builder()
            .method(Method::POST)
            .uri(format!("/api/sales/email/{person}/send"))
            .header(header::COOKIE, format!("xp_session={session}"))
            .header(header::CONTENT_TYPE, "application/json");
        if let Some(k) = key {
            req = req.header("idempotency-key", k);
        }
        let res = self
            .h
            .send(req.body(Body::from(body.to_string())).unwrap())
            .await;
        (res.status(), body_json(res).await)
    }

    async fn view(&self, session: &str, person: SalesPersonId) -> Value {
        let res = self
            .req(
                Method::GET,
                &format!("/api/sales/email/{person}"),
                session,
                None,
                None,
            )
            .await;
        assert_eq!(res.status(), StatusCode::OK);
        body_json(res).await
    }

    async fn needs_email(&self, person: SalesPersonId) -> bool {
        sqlx::query_scalar::<_, Option<chrono::DateTime<chrono::Utc>>>(
            "select needs_email_at from app.sales_people where id = $1",
        )
        .bind(person.as_uuid())
        .fetch_one(&self.h.db.admin)
        .await
        .unwrap()
        .is_some()
    }

    async fn timeline(&self, person: SalesPersonId) -> Vec<String> {
        sqlx::query_scalar(
            "select summary from app.sales_timeline where person_id = $1 order by at, created_at",
        )
        .bind(person.as_uuid())
        .fetch_all(&self.h.db.admin)
        .await
        .unwrap()
    }

    fn incoming(&self, from: &str, to: &[&str], subject: &str, thread: &str) -> InMail {
        InMail {
            thread_id: thread.into(),
            from_addr: from.into(),
            to: to.iter().map(|s| s.to_string()).collect(),
            subject: subject.into(),
            at: self.h.clock.now() + Duration::minutes(1),
            snippet: format!("{subject} snippet"),
            body_text: "Thanks, sounds good.".into(),
            ..InMail::default()
        }
    }
}

fn hello() -> Value {
    json!({ "subject": "Films for Brightleaf", "body": "Hi Anita,\nHere is our reel." })
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn send_goes_from_the_reps_own_address_and_is_stored(pool: PgPool) {
    let g = g_harness(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    let s = g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    let (status, body) = g.send(&s, anita, hello(), None).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["to"], ANITA);
    let sent = g.mail.sent();
    assert_eq!(sent.len(), 1);
    let (mailbox, mail) = &sent[0];
    assert_eq!(mailbox, "ravi@xperie.nz");
    assert_eq!(mail.from_addr, "ravi@xperie.nz");
    assert_eq!(mail.from_name, "Ravi Rep");
    assert_eq!(mail.to, vec![ANITA]);
    assert_eq!(mail.subject, "Films for Brightleaf");
    let v = g.view(&s, anita).await;
    assert_eq!(v["can_send"], true);
    let threads = v["threads"].as_array().unwrap();
    assert_eq!(threads.len(), 1);
    assert_eq!(threads[0]["mine"], true);
    assert_eq!(threads[0]["messages"][0]["direction"], "out");
    assert_eq!(
        g.timeline(anita).await,
        vec!["Email sent: Films for Brightleaf"]
    );
    // A reply in the same thread goes into the Gmail thread.
    let thread_id = body["thread_id"].as_str().unwrap();
    let (status, _) = g
        .send(
            &s,
            anita,
            json!({ "subject": "Re: Films", "body": "One more thing.", "thread_id": thread_id }),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::CREATED);
    let gmail_thread: String =
        sqlx::query_scalar("select gmail_thread_id from app.sales_email_threads")
            .fetch_one(&g.h.db.admin)
            .await
            .unwrap();
    assert_eq!(g.mail.sent()[1].1.thread_id, Some(gmail_thread));
    assert_eq!(
        g.count("select count(*) from app.sales_email_threads")
            .await,
        1
    );
    // Another rep cannot see the person's email at all.
    let other = g.h.session_for(g.w.rep_b).await;
    let res = g
        .req(
            Method::GET,
            &format!("/api/sales/email/{anita}"),
            &other,
            None,
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
    let (status, _) = g.send(&other, anita, hello(), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_reply_in_the_thread_is_picked_up_and_raises_the_inbox(pool: PgPool) {
    let g = g_harness(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    let s = g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    // The first check after Connect (no marker yet) reads the last 14 days.
    check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    let (_, body) = g.send(&s, anita, hello(), None).await;
    let gmail_thread = g.mail.sent()[0].1.thread_id.clone();
    assert!(gmail_thread.is_none());
    let thread_of_sent: String =
        sqlx::query_scalar("select gmail_thread_id from app.sales_email_threads")
            .fetch_one(&g.h.db.admin)
            .await
            .unwrap();
    g.mail.deliver(
        "ravi@xperie.nz",
        g.incoming(
            ANITA,
            &["ravi@xperie.nz"],
            "Re: Films for Brightleaf",
            &thread_of_sent,
        ),
    );
    let done = check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    assert_eq!(done.kept, 1, "{done:?}");
    assert!(g.needs_email(anita).await);
    let v = g.view(&s, anita).await;
    let threads = v["threads"].as_array().unwrap();
    assert_eq!(threads.len(), 1, "the reply joins the thread");
    assert_eq!(threads[0]["id"], body["thread_id"]);
    let msgs = threads[0]["messages"].as_array().unwrap();
    assert_eq!(msgs.len(), 2);
    assert_eq!(msgs[1]["direction"], "in");
    assert!(
        g.timeline(anita)
            .await
            .contains(&"Email reply: Re: Films for Brightleaf".to_string())
    );
    // Checking again keeps nothing twice.
    assert_eq!(
        check_rep(&g.h.state, g.w.studio, g.w.rep_a)
            .await
            .unwrap()
            .kept,
        0
    );
    // Answering (after reading it) clears the Inbox flag.
    g.h.clock.set(g.h.clock.now() + Duration::minutes(2));
    let (status, _) = g.send(&s, anita, hello(), None).await;
    assert_eq!(status, StatusCode::CREATED);
    assert!(!g.needs_email(anita).await);
    // The job runs it too: the periodic check is registered every 3 minutes.
    assert_eq!(periodic()[0].kind, MAILBOX_CHECK);
    assert_eq!(periodic()[0].every, Duration::minutes(3));
    api::sales_jobs::ensure_periodic(&g.h.state, &periodic(), g.h.clock.now())
        .await
        .unwrap();
    g.mail.deliver(
        "ravi@xperie.nz",
        g.incoming(ANITA, &["ravi@xperie.nz"], "Another", ""),
    );
    let ran = api::sales_jobs::run_once(&g.h.state, &handlers(), 4).await;
    assert!(ran >= 1);
    assert!(g.needs_email(anita).await);
}

/// Audit of 23 Dec (A6): a reply the rep only started in Gmail (a saved draft, which Gmail lists
/// as an added message from the rep to the lead) is not "Email sent" and leaves the lead waiting
/// in the Inbox; nor does the rep's own mail in the trash or spam count. The reply really sent
/// does.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_draft_is_not_email_sent_and_the_lead_keeps_waiting(pool: PgPool) {
    let g = g_harness(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    g.mail.deliver(
        "ravi@xperie.nz",
        g.incoming(ANITA, &["ravi@xperie.nz"], "Question", "t-q"),
    );
    assert_eq!(
        check_rep(&g.h.state, g.w.studio, g.w.rep_a)
            .await
            .unwrap()
            .kept,
        1
    );
    assert!(g.needs_email(anita).await);
    g.h.clock.set(g.h.clock.now() + Duration::minutes(5));
    let mine = |labels: &[&str]| InMail {
        labels: labels.iter().map(|l| l.to_string()).collect(),
        ..g.incoming("ravi@xperie.nz", &[ANITA], "Re: Question", "t-q")
    };
    // Started and saved twice (each autosave is a new message), binned once, spam once.
    g.mail.deliver("ravi@xperie.nz", mine(&["DRAFT"]));
    g.mail.deliver("ravi@xperie.nz", mine(&["DRAFT"]));
    g.mail.deliver("ravi@xperie.nz", mine(&["TRASH"]));
    g.mail.deliver("ravi@xperie.nz", mine(&["SPAM"]));
    let done = check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    assert_eq!(done.kept, 0, "{done:?}");
    assert!(
        g.needs_email(anita).await,
        "the lead still waits for an answer"
    );
    assert!(
        !g.timeline(anita)
            .await
            .iter()
            .any(|e| e.starts_with("Email sent")),
        "a draft is never Email sent"
    );
    assert_eq!(
        g.count("select count(*) from app.sales_email_messages")
            .await,
        1
    );
    // Sent for real: kept, and the wait is over.
    g.mail.deliver("ravi@xperie.nz", mine(&["SENT"]));
    let done = check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    assert_eq!(done.kept, 1, "{done:?}");
    assert!(!g.needs_email(anita).await);
    assert!(
        g.timeline(anita)
            .await
            .contains(&"Email sent: Re: Question".to_string())
    );
}

async fn preview(g: &G, person: SalesPersonId) -> Option<String> {
    sqlx::query_scalar("select needs_preview from app.sales_people where id = $1")
        .bind(person.as_uuid())
        .fetch_one(&g.h.db.admin)
        .await
        .unwrap()
}

/// Round 2 (5.1): a lead's reply Gmail put in spam (or the trash) is still a reply: kept, in the
/// Inbox, its preview saying where it is. "Not spam" later (a label change) reads it once only.
/// It was lost for good: skipped as spam, and the history marker moved past it.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_leads_reply_in_spam_is_kept_and_says_where_it_is(pool: PgPool) {
    let g = g_harness(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    let (spam, _) = g.mail.deliver(
        "ravi@xperie.nz",
        InMail {
            labels: vec!["SPAM".into(), "UNREAD".into()],
            ..g.incoming(ANITA, &["ravi@xperie.nz"], "Re: Films", "t-s")
        },
    );
    let done = check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    assert_eq!(done.kept, 1, "{done:?}");
    assert!(g.needs_email(anita).await);
    assert_eq!(
        preview(&g, anita).await.as_deref(),
        Some("(In your spam folder) Re: Films snippet")
    );
    assert!(
        g.timeline(anita)
            .await
            .contains(&"Email reply: Re: Films".to_string())
    );
    // Round 3 (5.5): its history entry says it was in spam.
    let in_spam: Option<String> = sqlx::query_scalar(
        "select data ->> 'in_spam' from app.sales_timeline \
         where person_id = $1 and summary = 'Email reply: Re: Films'",
    )
    .bind(anita.as_uuid())
    .fetch_one(&g.h.db.admin)
    .await
    .unwrap();
    assert_eq!(in_spam.as_deref(), Some("true"));
    // Marked "Not spam" in Gmail: read again, kept once.
    g.mail.relabel("ravi@xperie.nz", &spam, &["INBOX"]);
    let again = check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    assert_eq!(again.kept, 0, "{again:?}");
    assert_eq!(
        g.count("select count(*) from app.sales_email_messages")
            .await,
        1
    );
    // One in the trash says so too.
    g.mail.deliver(
        "ravi@xperie.nz",
        InMail {
            labels: vec!["TRASH".into()],
            ..g.incoming(ANITA, &["ravi@xperie.nz"], "Re: Films again", "t-s")
        },
    );
    check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    assert_eq!(
        preview(&g, anita).await.as_deref(),
        Some("(In your trash) Re: Films again snippet")
    );
}

/// Round 2 (5.2): Gmail web saves a reply as a draft first; sending it takes DRAFT off the same
/// message, which history shows as a label change. It is read then: "Email sent", and the lead
/// no longer waits.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_draft_sent_from_gmail_web_is_email_sent(pool: PgPool) {
    let g = g_harness(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    g.mail.deliver(
        "ravi@xperie.nz",
        g.incoming(ANITA, &["ravi@xperie.nz"], "Question", "t-d"),
    );
    check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    assert!(g.needs_email(anita).await);
    g.h.clock.set(g.h.clock.now() + Duration::minutes(5));
    let (draft, _) = g.mail.deliver(
        "ravi@xperie.nz",
        InMail {
            labels: vec!["DRAFT".into()],
            ..g.incoming("ravi@xperie.nz", &[ANITA], "Re: Question", "t-d")
        },
    );
    assert_eq!(
        check_rep(&g.h.state, g.w.studio, g.w.rep_a)
            .await
            .unwrap()
            .kept,
        0
    );
    g.mail.relabel("ravi@xperie.nz", &draft, &["SENT"]);
    let done = check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    assert_eq!(done.kept, 1, "{done:?}");
    assert!(!g.needs_email(anita).await);
    assert!(
        g.timeline(anita)
            .await
            .contains(&"Email sent: Re: Question".to_string())
    );
}

/// Round 2 (5.3): a message the database cannot store (a NUL in its text) stopped the rep's mail
/// check for ever. It is skipped and counted; the mail after it is read, and the next check goes
/// on from there.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn one_message_the_database_refuses_never_stops_the_check(pool: PgPool) {
    let g = g_harness(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    g.mail.deliver(
        "ravi@xperie.nz",
        InMail {
            body_text: "Hello\0 there".into(),
            snippet: "Hello\0 there".into(),
            ..g.incoming(ANITA, &["ravi@xperie.nz"], "Broken", "t-b")
        },
    );
    g.mail.deliver(
        "ravi@xperie.nz",
        g.incoming(ANITA, &["ravi@xperie.nz"], "Fine", "t-f"),
    );
    let done = check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    assert_eq!((done.kept, done.refused), (1, 1), "{done:?}");
    assert!(
        g.timeline(anita)
            .await
            .contains(&"Email reply: Fine".to_string())
    );
    let next = check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    assert_eq!((next.kept, next.refused), (0, 0), "{next:?}");
}

/// Round 3 (5.1): Gmail refusing one message for a reason that is not the message's own (a 403:
/// a missing scope, or a rate limit Google answers with 403) never skips it for good. The check
/// stops there, keeps what it read before, and the next check reads it and the rest.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_403_on_one_message_is_read_on_the_next_check(pool: PgPool) {
    let g = g_harness(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    g.mail.deliver(
        "ravi@xperie.nz",
        g.incoming(ANITA, &["ravi@xperie.nz"], "First", "t-1"),
    );
    let (second, _) = g.mail.deliver(
        "ravi@xperie.nz",
        g.incoming(ANITA, &["ravi@xperie.nz"], "Second", "t-2"),
    );
    g.mail.deliver(
        "ravi@xperie.nz",
        g.incoming(ANITA, &["ravi@xperie.nz"], "Third", "t-3"),
    );
    g.mail
        .fail_reads(&second, MailError::Rejected("status 403".into()), 1);
    assert!(
        check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.is_err(),
        "the check stops at the message it could not read"
    );
    let lines = g.timeline(anita).await;
    assert!(
        lines.contains(&"Email reply: First".to_string()),
        "{lines:?}"
    );
    assert!(
        !lines
            .iter()
            .any(|l| l.contains("Second") || l.contains("Third"))
    );
    let next = check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    assert_eq!((next.kept, next.refused), (2, 0), "{next:?}");
    let lines = g.timeline(anita).await;
    for want in ["Email reply: Second", "Email reply: Third"] {
        assert!(lines.contains(&want.to_string()), "{want}: {lines:?}");
    }
    // A rate limit is asked again after a short wait in the same check.
    let (busy, _) = g.mail.deliver(
        "ravi@xperie.nz",
        g.incoming(ANITA, &["ravi@xperie.nz"], "Fourth", "t-4"),
    );
    g.mail
        .fail_reads(&busy, MailError::Unavailable("status 429".into()), 1);
    let done = check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    assert_eq!((done.kept, done.refused), (1, 0), "{done:?}");
    assert_eq!(g.mail.reads().iter().filter(|r| **r == busy).count(), 2);
}

/// Round 3 (5.1): a lead's reply Gmail will never give whole is not lost without a trace: its
/// sender and subject are kept with "Could not be read: open Gmail", the Inbox is raised, and an
/// Admin is told (no address in the alert). The check reads on.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_reply_gmail_will_not_give_leaves_a_trace_and_an_alert(pool: PgPool) {
    use api::sales_jobs::google::UNREADABLE_PREVIEW;
    let g = g_harness(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    let (bad, _) = g.mail.deliver(
        "ravi@xperie.nz",
        g.incoming(ANITA, &["ravi@xperie.nz"], "Re: Films", "t-u"),
    );
    g.mail.deliver(
        "ravi@xperie.nz",
        g.incoming(ANITA, &["ravi@xperie.nz"], "Fine", "t-f"),
    );
    g.mail.fail_reads(
        &bad,
        MailError::Rejected("unreadable message".into()),
        u32::MAX,
    );
    let done = check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    assert_eq!((done.kept, done.refused), (1, 1), "{done:?}");
    let lines = g.timeline(anita).await;
    assert!(
        lines.contains(&"Email reply: Re: Films".to_string()),
        "{lines:?}"
    );
    assert!(
        lines.contains(&"Email reply: Fine".to_string()),
        "{lines:?}"
    );
    assert!(g.needs_email(anita).await);
    let snippet: String = sqlx::query_scalar(
        "select snippet from app.sales_email_messages where gmail_message_id = $1",
    )
    .bind(&bad)
    .fetch_one(&g.h.db.admin)
    .await
    .unwrap();
    assert_eq!(snippet, UNREADABLE_PREVIEW);
    assert_eq!(
        g.count(
            "select count(*) from app.notify_outbox where source = 'alert' \
             and action = 'queue_stuck'"
        )
        .await,
        1
    );
    let detail: String = sqlx::query_scalar(
        "select data ->> 'detail' from app.notify_outbox where source = 'alert'",
    )
    .fetch_one(&g.h.db.admin)
    .await
    .unwrap();
    assert!(!detail.contains(ANITA), "no address in an alert: {detail}");
    // Kept once: the next check has nothing to do.
    let next = check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    assert_eq!((next.kept, next.refused), (0, 0), "{next:?}");
}

/// Round 2 (5.3): a connected rep whose mailbox has not been checked for an hour raises one Admin
/// alert (not again within 6 hours); a rep checked lately raises none. Email settings show when
/// it was last checked.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_mailbox_not_checked_for_an_hour_raises_an_alert(pool: PgPool) {
    use api::sales_jobs::google::{LATE_AFTER_MINUTES, alert_late_checks};
    let g = g_harness(pool).await;
    let s = g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    let res = g
        .req(Method::GET, "/api/sales/google", &s, None, None)
        .await;
    assert!(body_json(res).await["checked_at"].is_null());
    check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    let checked = g.h.clock.now();
    let res = g
        .req(Method::GET, "/api/sales/google", &s, None, None)
        .await;
    let v = body_json(res).await;
    assert!(v["checked_at"].is_string(), "{v}");
    let now = checked + Duration::minutes(LATE_AFTER_MINUTES - 1);
    assert_eq!(
        alert_late_checks(&g.h.state, g.w.studio, now)
            .await
            .unwrap(),
        0
    );
    let late = checked + Duration::minutes(LATE_AFTER_MINUTES + 1);
    assert_eq!(
        alert_late_checks(&g.h.state, g.w.studio, late)
            .await
            .unwrap(),
        1
    );
    assert_eq!(
        alert_late_checks(&g.h.state, g.w.studio, late + Duration::minutes(3))
            .await
            .unwrap(),
        0,
        "one alert, not one every run"
    );
    assert_eq!(
        g.count(
            "select count(*) from app.notify_outbox where source = 'alert' \
             and action = 'queue_stuck'"
        )
        .await,
        1
    );
    let detail: String = sqlx::query_scalar(
        "select data ->> 'detail' from app.notify_outbox where source = 'alert'",
    )
    .fetch_one(&g.h.db.admin)
    .await
    .unwrap();
    assert!(
        !detail.contains("ravi@"),
        "no address in an alert: {detail}"
    );
}

/// Audit of 23 Dec (A15): a large backlog (after an outage or a reconnect) is read in parts:
/// one check reads at most `MAX_MESSAGES_PER_CHECK` messages and saves where it got to, and the
/// next reads on from there, so the mailbox catches up and nothing is lost or read twice.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_large_backlog_is_read_in_parts_and_nothing_is_lost(pool: PgPool) {
    use api::sales_jobs::google::MAX_MESSAGES_PER_CHECK;
    let g = g_harness(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    let marker = || async {
        sqlx::query_scalar::<_, Option<String>>(
            "select history_id from app.sales_google_connections",
        )
        .fetch_one(&g.h.db.admin)
        .await
        .unwrap()
        .unwrap()
        .parse::<u64>()
        .unwrap()
    };
    let start = marker().await;
    // Newsletters first, then Anita's reply at the very end.
    for i in 0..MAX_MESSAGES_PER_CHECK + 10 {
        g.mail.deliver(
            "ravi@xperie.nz",
            g.incoming(
                &format!("news{i}@shop.example"),
                &["ravi@xperie.nz"],
                "Sale",
                "",
            ),
        );
    }
    g.mail.deliver(
        "ravi@xperie.nz",
        g.incoming(ANITA, &["ravi@xperie.nz"], "Re: Films", ""),
    );
    let first = check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    assert_eq!(first.kept, 0, "stopped before Anita's reply");
    assert_eq!(
        marker().await,
        start + MAX_MESSAGES_PER_CHECK as u64,
        "the marker is where the check got to"
    );
    let second = check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    assert_eq!(second.kept, 1, "the next check reads on and finds it");
    assert!(g.needs_email(anita).await);
    assert_eq!(
        marker().await,
        start + MAX_MESSAGES_PER_CHECK as u64 + 11,
        "caught up"
    );
    assert_eq!(
        check_rep(&g.h.state, g.w.studio, g.w.rep_a)
            .await
            .unwrap()
            .kept,
        0
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn mail_with_no_known_person_is_never_stored(pool: PgPool) {
    let g = g_harness(pool).await;
    g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    let before = g
        .count("select count(*) from app.sales_email_messages")
        .await;
    let entries = g.count("select count(*) from app.sales_timeline").await;
    g.mail.deliver(
        "ravi@xperie.nz",
        g.incoming("boss@xperie.nz", &["ravi@xperie.nz"], "Payroll", ""),
    );
    g.mail.deliver(
        "ravi@xperie.nz",
        g.incoming("news@shop.example", &["ravi@xperie.nz"], "Sale", ""),
    );
    let done = check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    assert_eq!(done.kept, 0);
    assert_eq!(
        g.count("select count(*) from app.sales_email_messages")
            .await,
        before
    );
    assert_eq!(
        g.count("select count(*) from app.sales_email_threads")
            .await,
        0
    );
    assert_eq!(
        g.count("select count(*) from app.sales_timeline").await,
        entries
    );
    // Nothing of those messages anywhere in the database's text.
    assert_eq!(
        g.count(
            "select count(*) from app.sales_timeline where summary like '%Payroll%' or summary like '%Sale%'"
        )
        .await,
        0
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn another_reps_lead_in_my_mailbox_is_not_stored_for_me(pool: PgPool) {
    let g = g_harness(pool).await;
    // Bina is rep B's lead; she writes to rep A.
    let bina = g
        .person(g.w.rep_b, "Bina Shah", Some("bina@other.example"))
        .await;
    g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    g.mail.deliver(
        "ravi@xperie.nz",
        g.incoming("bina@other.example", &["ravi@xperie.nz"], "Hello Ravi", ""),
    );
    let done = check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    assert_eq!(done.kept, 0);
    assert_eq!(
        g.count("select count(*) from app.sales_email_messages")
            .await,
        0
    );
    assert!(!g.needs_email(bina).await);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_thread_with_a_colleague_keeps_only_the_leads_messages(pool: PgPool) {
    let g = g_harness(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    // Anita writes with a colleague cc'd; then the colleague and Ravi talk alone.
    let mut m = g.incoming(ANITA, &["ravi@xperie.nz"], "Brief", "tx");
    m.cc = vec!["lata@xperie.nz".into()];
    g.mail.deliver("ravi@xperie.nz", m);
    g.mail.deliver(
        "ravi@xperie.nz",
        g.incoming("lata@xperie.nz", &["ravi@xperie.nz"], "Re: Brief", "tx"),
    );
    check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    let v = g.view(&g.h.session_for(g.w.rep_a).await, anita).await;
    let msgs = v["threads"][0]["messages"].as_array().unwrap();
    assert_eq!(msgs.len(), 1);
    assert_eq!(msgs[0]["from"], ANITA);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_bounce_blocks_further_sending(pool: PgPool) {
    let g = g_harness(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    let s = g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    let (status, _) = g.send(&s, anita, hello(), None).await;
    assert_eq!(status, StatusCode::CREATED);
    // Gmail threads its bounce with the message sent (round 4, 6.3: only a bounce of our own
    // mail counts).
    let sent_thread: String =
        sqlx::query_scalar("select gmail_thread_id from app.sales_email_threads")
            .fetch_one(&g.h.db.admin)
            .await
            .unwrap();
    let mut bounce = g.incoming(
        "mailer-daemon@googlemail.com",
        &["ravi@xperie.nz"],
        "Delivery Status Notification (Failure)",
        &sent_thread,
    );
    bounce.body_text = format!(
        "Address not found\nYour message wasn't delivered to {ANITA} because the address \
         couldn't be found."
    );
    g.mail.deliver("ravi@xperie.nz", bounce);
    let done = check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    assert_eq!(done.bounces, 1);
    assert!(
        g.timeline(anita)
            .await
            .contains(&"Email bounced".to_string())
    );
    let (status, body) = g.send(&s, anita, hello(), None).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["code"], "bounced");
    let v = g.view(&s, anita).await;
    assert_eq!(v["can_send"], false);
    assert_eq!(v["why_not"], "bounced");
    assert_eq!(g.mail.sent().len(), 1);
}

/// Round 3 (5.5): a "bounce" Gmail put in spam may be forged to stop the rep emailing a lead: it
/// is not acted on, and the lead can still be emailed.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_bounce_in_spam_is_not_acted_on(pool: PgPool) {
    let g = g_harness(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    let s = g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    let (status, _) = g.send(&s, anita, hello(), None).await;
    assert_eq!(status, StatusCode::CREATED);
    let mut bounce = g.incoming(
        "mailer-daemon@googlemail.com",
        &["ravi@xperie.nz"],
        "Delivery Status Notification (Failure)",
        "",
    );
    bounce.body_text = format!(
        "Address not found\nYour message wasn't delivered to {ANITA} because the address \
         couldn't be found."
    );
    bounce.labels = vec!["SPAM".into()];
    g.mail.deliver("ravi@xperie.nz", bounce);
    let done = check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    assert_eq!(done.bounces, 0, "{done:?}");
    assert!(
        !g.timeline(anita)
            .await
            .contains(&"Email bounced".to_string())
    );
    let (status, body) = g.send(&s, anita, hello(), None).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_opted_out_person_cannot_be_emailed(pool: PgPool) {
    let g = g_harness(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    let nomail = g.person(g.w.rep_a, "No Mail", None).await;
    let s = g.h.session_for(g.w.rep_a).await;
    // Not connected yet.
    let (status, body) = g.send(&s, anita, hello(), None).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["code"], "not_connected");
    let s = g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    let (status, body) = g.send(&s, nomail, hello(), None).await;
    assert_eq!(
        (status, body["code"].clone()),
        (StatusCode::CONFLICT, json!("no_email"))
    );
    sqlx::query("update app.sales_people set email_opt_out = true where id = $1")
        .bind(anita.as_uuid())
        .execute(&g.h.db.admin)
        .await
        .unwrap();
    let (status, body) = g.send(&s, anita, hello(), None).await;
    assert_eq!(
        (status, body["code"].clone()),
        (StatusCode::CONFLICT, json!("opted_out"))
    );
    assert_eq!(g.view(&s, anita).await["why_not"], "opted_out");
    assert!(g.mail.sent().is_empty());
}

/// The id of the template named `name`, as the sales lead lists them.
pub(crate) async fn template_id(g: &G, name: &str) -> String {
    let lead = g.h.session_for(g.w.lead).await;
    let res = g
        .req(Method::GET, "/api/sales/email/templates", &lead, None, None)
        .await;
    assert_eq!(res.status(), StatusCode::OK);
    body_json(res)
        .await
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == name)
        .unwrap_or_else(|| panic!("the template {name}"))["id"]
        .as_str()
        .unwrap()
        .to_string()
}

/// Add a file to a template as `session`: the status and the answer.
pub(crate) async fn add_file(
    g: &G,
    session: &str,
    template: &str,
    file_name: &str,
    bytes: Vec<u8>,
) -> (StatusCode, Value) {
    let req = Request::builder()
        .method(Method::POST)
        .uri(format!(
            "/api/sales/email/templates/{template}/files?file_name={}",
            file_name.replace(' ', "%20")
        ))
        .header(header::COOKIE, format!("xp_session={session}"))
        .header(header::CONTENT_TYPE, "application/octet-stream")
        .body(Body::from(bytes))
        .unwrap();
    let res = g.h.send(req).await;
    (res.status(), body_json(res).await)
}

/// The "Brochure" template with its PDF, added by the sales lead: (template id, file id).
pub(crate) async fn brochure_with_pdf(g: &G) -> (String, String) {
    let id = template_id(g, "Brochure").await;
    let lead = g.h.session_for(g.w.lead).await;
    let (status, t) = add_file(
        g,
        &lead,
        &id,
        "Xperienz brochure.pdf",
        b"%PDF-1.4 brochure".to_vec(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{t}");
    assert_eq!(t["files"][0]["file_name"], "Xperienz brochure.pdf");
    assert_eq!(t["files"][0]["content_type"], "application/pdf");
    let file = t["files"][0]["id"].as_str().unwrap().to_string();
    (id, file)
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_template_sends_with_its_files_and_one_can_stay_behind(pool: PgPool) {
    let g = g_harness(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    let s = g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    // Every studio starts with the "Brochure" email template, with no file yet.
    let v = g.view(&s, anita).await;
    let t = v["templates"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "Brochure")
        .unwrap()
        .clone();
    assert_eq!(t["subject"], "Xperienz brochure for Anita Rao Co");
    assert!(t["body"].as_str().unwrap().starts_with("Hi Anita,"));
    assert_eq!(t["files"], json!([]));
    assert!(t.get("kind").is_none());
    // A rep cannot add files; the lead can.
    let (status, _) = add_file(
        &g,
        &s,
        t["id"].as_str().unwrap(),
        "a.pdf",
        b"%PDF-1".to_vec(),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (id, pdf) = brochure_with_pdf(&g).await;
    let lead = g.h.session_for(g.w.lead).await;
    let (status, t) = add_file(&g, &lead, &id, "Rates.xlsx", b"PK\x03\x04sheet".to_vec()).await;
    assert_eq!(status, StatusCode::OK, "{t}");
    let xlsx = t["files"][1]["id"].as_str().unwrap().to_string();
    // The composer sees both, in the order they were added.
    let v = g.view(&s, anita).await;
    let t = v["templates"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["id"] == id.as_str())
        .unwrap()
        .clone();
    let names: Vec<&str> = t["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["file_name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["Xperienz brochure.pdf", "Rates.xlsx"]);

    // Sent from the template: both files go.
    let body = json!({ "subject": t["subject"], "body": t["body"], "template_id": id });
    let (status, sent) = g.send(&s, anita, body, None).await;
    assert_eq!(status, StatusCode::CREATED, "{sent}");
    let (_, mail) = &g.mail.sent()[0];
    assert_eq!(mail.subject, "Xperienz brochure for Anita Rao Co");
    assert!(mail.body_text.contains("Ravi Rep"));
    let files: Vec<(&str, &str, &[u8])> = mail
        .attachments
        .iter()
        .map(|a| {
            (
                a.file_name.as_str(),
                a.content_type.as_str(),
                a.data.as_slice(),
            )
        })
        .collect();
    assert_eq!(
        files,
        [
            (
                "Xperienz brochure.pdf",
                "application/pdf",
                &b"%PDF-1.4 brochure"[..]
            ),
            (
                "Rates.xlsx",
                "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
                &b"PK\x03\x04sheet"[..]
            )
        ]
    );
    // The thread says it had files.
    let v = g.view(&s, anita).await;
    assert_eq!(v["threads"][0]["messages"][0]["has_attachments"], true);

    // The rep took the sheet off for this one: only the PDF goes.
    let body = json!({ "subject": "Brochure", "body": "Here it is.", "template_id": id,
                       "attachment_ids": [pdf] });
    let (status, _) = g.send(&s, anita, body, None).await;
    assert_eq!(status, StatusCode::CREATED);
    let (_, mail) = &g.mail.sent()[1];
    assert_eq!(mail.attachments.len(), 1);
    assert_eq!(mail.attachments[0].file_name, "Xperienz brochure.pdf");
    // Every file taken off: none go.
    let body = json!({ "subject": "Brochure", "body": "Text only.", "template_id": id,
                       "attachment_ids": [] });
    assert_eq!(g.send(&s, anita, body, None).await.0, StatusCode::CREATED);
    assert!(g.mail.sent()[2].1.attachments.is_empty());
    // A file of no template, or files without a template, are refused; nothing goes.
    let body = json!({ "subject": "x", "body": "y", "template_id": id,
                       "attachment_ids": [uuid::Uuid::now_v7()] });
    let (status, b) = g.send(&s, anita, body, None).await;
    assert_eq!(
        (status, b["error"].clone()),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            json!("unknown_attachment")
        )
    );
    let body = json!({ "subject": "x", "body": "y", "attachment_ids": [xlsx] });
    let (status, _) = g.send(&s, anita, body, None).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(g.mail.sent().len(), 3);

    // The timeline says what was sent; the status is left alone.
    assert_eq!(
        g.timeline(anita).await,
        vec![
            "Email sent: Xperienz brochure for Anita Rao Co",
            "Email sent: Brochure",
            "Email sent: Brochure"
        ]
    );
    let files: serde_json::Value = sqlx::query_scalar(
        "select data -> 'files' from app.sales_timeline where person_id = $1 order by at, created_at limit 1",
    )
    .bind(anita.as_uuid())
    .fetch_one(&g.h.db.admin)
    .await
    .unwrap();
    assert_eq!(files, json!(["Xperienz brochure.pdf", "Rates.xlsx"]));
    let status: String = sqlx::query_scalar("select status from app.sales_people where id = $1")
        .bind(anita.as_uuid())
        .fetch_one(&g.h.db.admin)
        .await
        .unwrap();
    assert_eq!(status, "UNKNOWN");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn template_files_are_checked_opened_and_removed(pool: PgPool) {
    let g = g_harness(pool).await;
    let lead = g.h.session_for(g.w.lead).await;
    let rep = g.h.session_for(g.w.rep_a).await;
    let id = template_id(&g, "Brochure").await;
    // Only a PDF, an office document or a picture, known by its name and its first bytes.
    for (name, bytes) in [
        ("setup.exe", b"MZ\x90\x00".to_vec()),
        ("Brochure.pdf", b"<html>not a pdf".to_vec()),
        ("Brochure", b"%PDF-1.4".to_vec()),
    ] {
        let (status, b) = add_file(&g, &lead, &id, name, bytes).await;
        assert_eq!(
            (status, b["error"].clone()),
            (StatusCode::UNPROCESSABLE_ENTITY, json!("unsupported_file")),
            "{name}"
        );
    }
    // 18 MB together at most (Gmail's 25 MB, a third more once encoded).
    let mut big = b"%PDF-1.4".to_vec();
    big.resize(10 * 1024 * 1024, b'x');
    assert_eq!(
        add_file(&g, &lead, &id, "one.pdf", big.clone()).await.0,
        StatusCode::OK
    );
    let (status, b) = add_file(&g, &lead, &id, "two.pdf", big).await;
    assert_eq!(
        (status, b["code"].clone()),
        (StatusCode::PAYLOAD_TOO_LARGE, json!("files_too_large"))
    );
    // One file at most 15 MB.
    let mut huge = b"%PDF-1.4".to_vec();
    huge.resize(16 * 1024 * 1024, b'x');
    assert_eq!(
        add_file(&g, &lead, &id, "huge.pdf", huge).await.0,
        StatusCode::PAYLOAD_TOO_LARGE
    );
    let (_, t) = add_file(&g, &lead, &id, "pic.png", b"\x89PNG\r\n\x1a\nrest".to_vec()).await;
    let files = t["files"].as_array().unwrap().clone();
    assert_eq!(files.len(), 2);
    let one = files[0]["id"].as_str().unwrap().to_string();
    // Any sales user opens a file (a short-lived link); a file of another template is not found.
    let res = g
        .req(
            Method::GET,
            &format!("/api/sales/email/templates/{id}/files/{one}"),
            &rep,
            None,
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::TEMPORARY_REDIRECT);
    let other = uuid::Uuid::now_v7();
    let res = g
        .req(
            Method::GET,
            &format!("/api/sales/email/templates/{other}/files/{one}"),
            &rep,
            None,
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
    // A rep cannot remove one; the lead can, and the file is gone.
    let uri = format!("/api/sales/email/templates/{id}/files/{one}");
    assert_eq!(
        g.req(Method::DELETE, &uri, &rep, None, None).await.status(),
        StatusCode::NOT_FOUND
    );
    let res = g.req(Method::DELETE, &uri, &lead, None, None).await;
    assert_eq!(res.status(), StatusCode::OK);
    let t = body_json(res).await;
    let left: Vec<&str> = t["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["file_name"].as_str().unwrap())
        .collect();
    assert_eq!(left, ["pic.png"]);
    assert_eq!(
        g.count(&format!(
            "select count(*) from app.sales_attachments where id = '{one}'"
        ))
        .await,
        0
    );
    assert_eq!(
        g.req(Method::DELETE, &uri, &lead, None, None)
            .await
            .status(),
        StatusCode::NOT_FOUND
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn templates_are_kept_by_the_lead_and_unknown_tokens_reported(pool: PgPool) {
    let g = g_harness(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    let lead = g.h.session_for(g.w.lead).await;
    let res = g
        .req(
            Method::PUT,
            "/api/sales/email/templates",
            &lead,
            None,
            Some(json!({ "templates": [{
                "name": "Intro",
                "subject": "Films for {{company}}",
                "body": "Hi {{first_name|there}}, {{deal_size}}"
            }]})),
        )
        .await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(body_json(res).await.as_array().unwrap().len(), 3);
    let rep = g.h.session_for(g.w.rep_a).await;
    let v = g.view(&rep, anita).await;
    let intro = v["templates"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "Intro")
        .unwrap()
        .clone();
    assert_eq!(intro["subject"], "Films for Anita Rao Co");
    assert_eq!(intro["body"], "Hi Anita, {{deal_size}}");
    assert_eq!(intro["unknown_tokens"], json!(["deal_size"]));
    // A rep cannot change templates.
    let res = g
        .req(
            Method::PUT,
            "/api/sales/email/templates",
            &rep,
            None,
            Some(json!({ "templates": [] })),
        )
        .await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
}

/// Round 2 (5.7): the mailbox check kept the sent mail before the send was recorded (a slow
/// answer from Gmail). The send still succeeds, the timeline has one entry (the rep's), and the
/// next action moves on.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_send_the_mailbox_check_kept_first_is_still_a_success(pool: PgPool) {
    let g = g_harness(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    let s = g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    // Gmail's answer waits for the gate, which opens only once the mailbox check has kept the
    // mail (round 3, 5.7: the order was set by sleeps, and a slow runner could swap it).
    let gate = std::sync::Arc::new(tokio::sync::Notify::new());
    g.mail.hold_answers(Some(gate.clone()));
    let mailbox_first = async {
        while g.mail.sent().is_empty() {
            tokio::task::yield_now().await;
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        // In the mailbox now, the answer held at the gate.
        let done = check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
        assert_eq!(done.kept, 1, "the mailbox check kept it first: {done:?}");
        gate.notify_one();
    };
    let ((status, body), ()) = tokio::join!(g.send(&s, anita, hello(), None), mailbox_first);
    g.mail.hold_answers(None);
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(
        g.count("select count(*) from app.sales_email_messages")
            .await,
        1
    );
    let sent: Vec<String> = g
        .timeline(anita)
        .await
        .into_iter()
        .filter(|e| e.starts_with("Email sent"))
        .collect();
    assert_eq!(sent, vec!["Email sent: Films for Brightleaf"]);
    let actor: Option<uuid::Uuid> = sqlx::query_scalar(
        "select actor_id from app.sales_timeline where person_id = $1 and kind = 'email'",
    )
    .bind(anita.as_uuid())
    .fetch_one(&g.h.db.admin)
    .await
    .unwrap();
    assert_eq!(actor, Some(g.w.rep_a.as_uuid()));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_same_idempotency_key_sends_once(pool: PgPool) {
    let g = g_harness(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    let s = g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    let (a, first) = g.send(&s, anita, hello(), Some("k-1")).await;
    let (b, second) = g.send(&s, anita, hello(), Some("k-1")).await;
    assert_eq!((a, b), (StatusCode::CREATED, StatusCode::CREATED));
    assert_eq!(first, second);
    assert_eq!(g.mail.sent().len(), 1);
    assert_eq!(
        g.count("select count(*) from app.sales_email_messages")
            .await,
        1
    );
    // A failed send frees its key.
    g.mail.fail_sends(true);
    let (status, _) = g.send(&s, anita, hello(), Some("k-2")).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    g.mail.fail_sends(false);
    let (status, _) = g.send(&s, anita, hello(), Some("k-2")).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(g.mail.sent().len(), 2);
}

/// Round 4 (5.4, int #2): Gmail took the email but its answer never came (a timeout after it
/// sent). The rep is told it may have gone, the history says "may not have been sent" (never "not
/// sent"), and the send stays held: neither a retry nor a second Send mails the lead again. The
/// mailbox check then finds the Sent copy.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_send_gmail_may_have_done_is_never_sent_again(pool: PgPool) {
    let g = g_harness(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    let s = g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    g.mail.lose_send_answers(true);
    let (status, body) = g.send(&s, anita, hello(), Some("k-1")).await;
    g.mail.lose_send_answers(false);
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
    assert_eq!(body["error"], "may_have_sent");
    assert!(
        body["message"]
            .as_str()
            .unwrap()
            .starts_with("Gmail didn't answer, so it may have gone"),
        "{body}"
    );
    assert_eq!(g.mail.sent().len(), 1);
    let lines = g.timeline(anita).await;
    assert!(
        lines.contains(
            &"Email may not have been sent: Films for Brightleaf (Gmail didn't answer, so it may \
              have gone. Check the conversation before sending again)"
                .to_string()
        ),
        "{lines:?}"
    );
    assert!(
        !lines.iter().any(|l| l.starts_with("Email not sent")),
        "{lines:?}"
    );
    // The same key, and a new one: both wait, and nothing goes again.
    for key in ["k-1", "k-2"] {
        let (status, body) = g.send(&s, anita, hello(), Some(key)).await;
        assert_eq!(
            (status, body["error"].clone()),
            (StatusCode::CONFLICT, json!("request_in_progress")),
            "{key}: {body}"
        );
    }
    assert_eq!(g.mail.sent().len(), 1, "the lead got it once");
    // The mailbox check keeps the Sent copy.
    let done = check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    assert_eq!(done.kept, 1, "{done:?}");
    assert_eq!(
        g.count("select count(*) from app.sales_email_messages")
            .await,
        1
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_expired_history_marker_falls_back_to_a_bounded_search(pool: PgPool) {
    let g = g_harness(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    let first = check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    assert!(first.fell_back, "no marker yet: the first check searches");
    let marker: Option<String> =
        sqlx::query_scalar("select history_id from app.sales_google_connections")
            .fetch_one(&g.h.db.admin)
            .await
            .unwrap();
    assert!(marker.is_some());
    // The rep is away; Google forgets the marker; Anita writes meanwhile.
    g.mail.deliver(
        "ravi@xperie.nz",
        g.incoming(ANITA, &["ravi@xperie.nz"], "While you were away", ""),
    );
    g.mail.expire_history("ravi@xperie.nz");
    let done = check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    assert!(done.fell_back);
    assert_eq!(done.kept, 1);
    assert!(g.needs_email(anita).await);
    let searches = g.mail.searches();
    let last = searches.last().unwrap();
    // A lead's reply in spam or the trash is found too (round 2, 5.1); drafts never.
    assert!(
        last.starts_with("newer_than:14d in:anywhere -in:draft ("),
        "{last}"
    );
    assert!(last.contains(&format!("from:{ANITA} OR to:{ANITA}")));
    // 120 known people: searched 50 at a time.
    for i in 0..119 {
        g.person(
            g.w.rep_a,
            &format!("P{i}"),
            Some(&format!("p{i}@lead.example")),
        )
        .await;
    }
    g.mail.expire_history("ravi@xperie.nz");
    let n = g.mail.searches().len();
    check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    assert_eq!(g.mail.searches().len() - n, 3);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn needs_reconnect_stops_the_check_and_says_so_on_send(pool: PgPool) {
    let g = g_harness(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    let s = g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    // Google revokes access (an admin action): the next call is refused.
    g.mail.revoke_access("ravi@xperie.nz");
    g.oauth.kill_grant("ravi@xperie.nz");
    let done = check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    assert_eq!(done.kept, 0);
    let state: String = sqlx::query_scalar("select state from app.sales_google_connections")
        .fetch_one(&g.h.db.admin)
        .await
        .unwrap();
    assert_eq!(state, "needs_reconnect");
    // The check now skips the rep without calling Google.
    let searches = g.mail.searches().len();
    assert_eq!(
        check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap(),
        Default::default()
    );
    assert_eq!(g.mail.searches().len(), searches);
    // Sending says so; nothing is lost (the thread and its messages stay).
    let (status, body) = g.send(&s, anita, hello(), None).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["code"], "needs_reconnect");
    let v = g.view(&s, anita).await;
    assert_eq!(v["why_not"], "needs_reconnect");
    assert_eq!(v["google"]["state"], "needs_reconnect");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn mailbox_check_skips_a_rep_whose_role_was_taken(pool: PgPool) {
    let g = g_harness(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    // Ravi moves to a studio job: his leads go to Rina, and Admin gives him a studio role (one
    // role per person: the sales role goes).
    for table in ["sales_people"] {
        sqlx::query(&format!(
            "update app.{table} set owner_id = $2 where owner_id = $1"
        ))
        .bind(g.w.rep_a.as_uuid())
        .bind(g.w.rep_b.as_uuid())
        .execute(&g.h.db.admin)
        .await
        .unwrap();
    }
    let admin = g.h.session_for(g.w.admin).await;
    let artist = crate::common::builtin_artist(&g.h).await;
    let res = g
        .req(
            Method::PATCH,
            &format!("/api/admin/users/{}", g.w.rep_a),
            &admin,
            None,
            Some(json!({ "role_id": artist })),
        )
        .await;
    assert_eq!(res.status(), StatusCode::OK);
    g.mail.deliver(
        "ravi@xperie.nz",
        g.incoming(ANITA, &["ravi@xperie.nz"], "Still there?", ""),
    );
    // His mailbox is no longer read: not listed, and a direct check keeps nothing.
    let studio = g.w.studio;
    let listed = db::sales::with_system(&g.h.db.app, studio, async |c| {
        db::sales::google::connections::connected_users(c).await
    })
    .await
    .unwrap();
    assert!(!listed.contains(&g.w.rep_a), "{listed:?}");
    let done = check_rep(&g.h.state, studio, g.w.rep_a).await.unwrap();
    assert_eq!(done.kept, 0);
    assert!(!g.needs_email(anita).await);
    // The grant is revoked at Google and forgotten.
    while api::sales_jobs::run_once(&g.h.state, &api::sales_jobs::handlers(), 4).await > 0 {}
    assert_eq!(g.oauth.revoked(), vec!["fake-refresh.ravi@xperie.nz"]);
    assert_eq!(
        g.count("select count(*) from app.sales_google_connections")
            .await,
        0
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn mailbox_check_skips_a_deactivated_rep(pool: PgPool) {
    let g = g_harness(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    sqlx::query(
        "update app.users set status = 'deactivated', deactivated_at = now() where id = $1",
    )
    .bind(g.w.rep_a.as_uuid())
    .execute(&g.h.db.admin)
    .await
    .unwrap();
    g.mail.deliver(
        "ravi@xperie.nz",
        g.incoming(ANITA, &["ravi@xperie.nz"], "Hello?", ""),
    );
    let studio = g.w.studio;
    let listed = db::sales::with_system(&g.h.db.app, studio, async |c| {
        db::sales::google::connections::connected_users(c).await
    })
    .await
    .unwrap();
    assert!(listed.is_empty(), "{listed:?}");
    let done = check_rep(&g.h.state, studio, g.w.rep_a).await.unwrap();
    assert_eq!(done.kept, 0);
    assert!(!g.needs_email(anita).await);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_reply_from_beyond_the_2000_most_recent_people_is_kept(pool: PgPool) {
    let g = g_harness(pool).await;
    // Ravi owns 2,001 people with addresses; lead 2001 is the least recently active.
    sqlx::query(
        "insert into app.sales_people (studio_id, owner_id, name, email, last_activity_at) \
         select $1, $2, 'Lead ' || i, 'lead' || i || '@example.com', now() - i * interval '1 hour' \
         from generate_series(1, 2001) i",
    )
    .bind(g.w.studio.as_uuid())
    .bind(g.w.rep_a.as_uuid())
    .execute(&g.h.db.admin)
    .await
    .unwrap();
    let oldest: uuid::Uuid =
        sqlx::query_scalar("select id from app.sales_people where email = 'lead2001@example.com'")
            .fetch_one(&g.h.db.admin)
            .await
            .unwrap();
    let oldest = SalesPersonId(oldest);
    g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    g.mail.deliver(
        "ravi@xperie.nz",
        g.incoming(
            "Lead2001@Example.com",
            &["ravi@xperie.nz"],
            "Back from leave",
            "",
        ),
    );
    let done = check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    assert_eq!(done.kept, 1, "{done:?}");
    assert!(g.needs_email(oldest).await);
}

/// Review of 17 Dec: "Email the brochure" sends nothing without the PDF, so the lead page names
/// the Brochure template only once it has a file, and the one with the PDF when two match.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_lead_page_names_the_brochure_template_only_with_its_pdf(pool: PgPool) {
    let g = g_harness(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    let s = g.h.session_for(g.w.rep_a).await;
    let uri = format!("/api/sales/people/{anita}");
    let detail_of = async || {
        let res = g.req(Method::GET, &uri, &s, None, None).await;
        assert_eq!(res.status(), StatusCode::OK);
        body_json(res).await
    };
    // Every studio has "Brochure", but with no PDF there is nothing to send.
    let detail = detail_of().await;
    assert!(detail["brochure_template_id"].is_null(), "{detail}");
    assert!(detail.get("brochure_ready").is_none());
    // Another switched-on template matching the name, with the PDF: that one, whatever the ids.
    let lead = g.h.session_for(g.w.lead).await;
    let res = g
        .req(
            Method::PUT,
            "/api/sales/email/templates",
            &lead,
            None,
            Some(json!({ "templates": [
            { "name": "brochure ", "subject": "S", "body": "B", "active": true }
        ] })),
        )
        .await;
    assert_eq!(res.status(), StatusCode::OK);
    let other = template_id(&g, "brochure").await;
    let (status, _) = add_file(&g, &lead, &other, "Reel.pdf", b"%PDF-1.4 reel".to_vec()).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(detail_of().await["brochure_template_id"], other.as_str());
    // The PDF on "Brochure" too: still one answer, the same on every read.
    let (id, _) = brochure_with_pdf(&g).await;
    let first = detail_of().await["brochure_template_id"].clone();
    assert!(first == json!(id) || first == json!(other), "{first}");
    assert_eq!(detail_of().await["brochure_template_id"], first);
    // Switched off: no "Email the brochure" from that one.
    for t in [&id, &other] {
        let name = if *t == id { "Brochure" } else { "brochure" };
        let res = g
            .req(
                Method::PUT,
                "/api/sales/email/templates",
                &lead,
                None,
                Some(json!({ "templates": [
                { "id": t, "name": name, "subject": "S", "body": "B", "active": false }
            ] })),
            )
            .await;
        assert_eq!(res.status(), StatusCode::OK);
    }
    assert!(detail_of().await["brochure_template_id"].is_null());
}

/// Review of 17 Dec (1): a large send can outlast the request time limit. The email must not be
/// lost or sent twice: the answer says it is still going (202), it is recorded once Gmail
/// answers, and another Send meanwhile is refused.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_send_past_the_time_limit_is_kept_and_not_sent_twice(pool: PgPool) {
    let g = super::google_connect::g_harness_with(pool, |c| c.request_timeout_secs = 4).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    let s = g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    g.mail.delay_sends(Some(std::time::Duration::from_secs(6)));
    let (status, body) = g.send(&s, anita, hello(), Some("k-slow")).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{body}");
    assert_eq!(body["state"], "sending");
    // A second Send (a new key) while it goes: refused, nothing more sent.
    g.mail.delay_sends(None);
    let (status, body) = g.send(&s, anita, hello(), Some("k-again")).await;
    assert_eq!(
        (status, body["code"].clone()),
        (StatusCode::CONFLICT, json!("request_in_progress"))
    );
    // Gmail answers: the email is on the timeline, once.
    let mut lines = Vec::new();
    for _ in 0..60 {
        lines = g.timeline(anita).await;
        if !lines.is_empty() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
    }
    assert_eq!(lines, vec!["Email sent: Films for Brightleaf"]);
    assert_eq!(g.mail.sent().len(), 1);
    // The same key again: the first answer, not a second email.
    let (status, body) = g.send(&s, anita, hello(), Some("k-slow")).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(g.mail.sent().len(), 1);
}

/// Review of 17 Dec (1): the person, the connection and a replay are checked before a byte of
/// the template's files is read.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_files_are_read_only_after_the_checks(pool: PgPool) {
    let g = g_harness(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    let s = g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    let (id, _) = brochure_with_pdf(&g).await;
    let body = json!({ "subject": "Brochure", "body": "Here it is.", "template_id": id });
    let (status, first) = g.send(&s, anita, body.clone(), Some("k-1")).await;
    assert_eq!(status, StatusCode::CREATED, "{first}");
    // The file's bytes go missing from the store.
    let key: String = sqlx::query_scalar(
        "select a.object_key from app.sales_attachments a \
         join app.sales_email_template_files f on f.attachment_id = a.id",
    )
    .fetch_one(&g.h.db.admin)
    .await
    .unwrap();
    g.h.state.storage.delete(&key).await.unwrap();
    // A replay answers the first answer without reading them.
    let (status, again) = g.send(&s, anita, body.clone(), Some("k-1")).await;
    assert_eq!((status, &again), (StatusCode::CREATED, &first));
    // A person who cannot be emailed is refused for that, not for the missing bytes.
    sqlx::query("update app.sales_people set email_opt_out = true where id = $1")
        .bind(anita.as_uuid())
        .execute(&g.h.db.admin)
        .await
        .unwrap();
    let (status, b) = g.send(&s, anita, body, Some("k-2")).await;
    assert_eq!(
        (status, b["code"].clone()),
        (StatusCode::CONFLICT, json!("opted_out"))
    );
    assert_eq!(g.mail.sent().len(), 1);
}

/// Review of 17 Dec (6): Gmail refusing an email as too large is the files' size, said as such
/// (422 `files_too_large`), not "Google did not answer"; the key is free for a smaller try.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn gmail_refusing_a_large_email_is_files_too_large(pool: PgPool) {
    let g = g_harness(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    let s = g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    g.mail.refuse_large(true);
    let (status, b) = g.send(&s, anita, hello(), Some("k-big")).await;
    assert_eq!(
        (status, b["error"].clone()),
        (StatusCode::UNPROCESSABLE_ENTITY, json!("files_too_large")),
        "{b}"
    );
    g.mail.refuse_large(false);
    let (status, _) = g.send(&s, anita, hello(), Some("k-big")).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(g.mail.sent().len(), 1);
}

/// Review of 17 Dec (7): an email with files says so in the brief's "Sent" line.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_email_with_files_names_them_in_the_brief(pool: PgPool) {
    let g = g_harness(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    let s = g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    let (id, _) = brochure_with_pdf(&g).await;
    let body = json!({ "subject": "Our brochure", "body": "Here it is.", "template_id": id });
    assert_eq!(g.send(&s, anita, body, None).await.0, StatusCode::CREATED);
    let res = g
        .req(
            Method::GET,
            &format!("/api/sales/people/{anita}"),
            &s,
            None,
            None,
        )
        .await;
    let detail = body_json(res).await;
    assert_eq!(
        detail["sent"][0]["what"], "Email · Xperienz brochure.pdf",
        "{detail}"
    );
    assert_eq!(detail["sent"][0]["files"], json!(["Xperienz brochure.pdf"]));
}

/// Review of 17 Dec (8): two uploads at once cannot pass a template's limit together.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn two_uploads_at_once_cannot_pass_the_limit_together(pool: PgPool) {
    let g = g_harness(pool).await;
    let lead = g.h.session_for(g.w.lead).await;
    let id = template_id(&g, "Brochure").await;
    let mut nine = b"%PDF-1.4".to_vec();
    // 9.5 MiB each: either fits alone, the two together do not.
    nine.resize(9 * 1024 * 1024 + 512 * 1024, b'x');
    let (a, b) = tokio::join!(
        add_file(&g, &lead, &id, "one.pdf", nine.clone()),
        add_file(&g, &lead, &id, "two.pdf", nine)
    );
    let mut codes = [a.0, b.0];
    codes.sort();
    assert_eq!(
        codes,
        [StatusCode::OK, StatusCode::PAYLOAD_TOO_LARGE],
        "{} / {}",
        a.1,
        b.1
    );
    assert_eq!(
        g.count("select count(*) from app.sales_email_template_files")
            .await,
        1
    );
}

// ---- CRM feedback, 14 Dec: the follow-up template and a due Email next action ----

async fn email_action(g: &G, p: SalesPersonId, on: &str) {
    sqlx::query(&format!(
        "update app.sales_people set status = 'CB', follow_up_on = date '{on}', \
         follow_up_action = 'email', waiting_for = 'A reply to my email' where id = $1"
    ))
    .bind(p.as_uuid())
    .execute(&g.h.db.admin)
    .await
    .unwrap();
}

async fn action_of(g: &G, p: SalesPersonId) -> Option<String> {
    sqlx::query_scalar("select follow_up_action from app.sales_people where id = $1")
        .bind(p.as_uuid())
        .fetch_one(&g.h.db.admin)
        .await
        .unwrap()
}

/// Audit 23 Dec: sending the email a due next action asked for used to clear the date, and the
/// lead fell off Today for good. It now comes back two working days on, as a call, waiting for
/// the reply, with a line on its history.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn sending_from_a_due_email_action_moves_it_two_working_days_on(pool: PgPool) {
    let g = g_harness(pool).await;
    // Tue 8 Dec 2026, 10:00 in India.
    g.h.clock.set(super::retry::ist((2026, 12, 8), 10, 0));
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    let s = g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    email_action(&g, anita, "2026-12-07").await;
    let (status, body) = g.send(&s, anita, hello(), None).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["next_action_cleared"], true);
    let left: (
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
    ) = sqlx::query_as(
        "select follow_up_on::text, follow_up_time::text, follow_up_action, waiting_for \
         from app.sales_people where id = $1",
    )
    .bind(anita.as_uuid())
    .fetch_one(&g.h.db.admin)
    .await
    .unwrap();
    assert_eq!(
        left,
        (
            Some("2026-12-10".into()),
            None,
            None,
            Some("A reply to my email".into())
        )
    );
    let line: String = sqlx::query_scalar(
        "select summary from app.sales_timeline where person_id = $1 and kind = 'next_action'",
    )
    .bind(anita.as_uuid())
    .fetch_one(&g.h.db.admin)
    .await
    .unwrap();
    assert!(line.starts_with("Next action: Call on "), "{line}");
    assert!(line.ends_with("waiting for a reply to my email"), "{line}");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_email_before_the_day_leaves_the_action(pool: PgPool) {
    let g = g_harness(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    let s = g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    email_action(&g, anita, "2099-01-06").await;
    let (status, body) = g.send(&s, anita, hello(), None).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["next_action_cleared"], false);
    assert_eq!(action_of(&g, anita).await.as_deref(), Some("email"));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_second_follow_up_template_unticks_the_first(pool: PgPool) {
    let g = g_harness(pool).await;
    let lead = g.h.session_for(g.w.lead).await;
    let res = g
        .req(Method::PUT, "/api/sales/email/templates", &lead, None, Some(json!({ "templates": [
            { "name": "Follow-up one", "subject": "Hi", "body": "One", "active": true, "for_follow_ups": true },
            { "name": "Follow-up two", "subject": "Hi", "body": "Two", "active": true }
        ] })))
        .await;
    assert_eq!(res.status(), StatusCode::OK);
    let all = body_json(res).await;
    let id_two = all
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "Follow-up two")
        .unwrap()["id"]
        .clone();
    let res = g
        .req(Method::PUT, "/api/sales/email/templates", &lead, None, Some(json!({ "templates": [
            { "id": id_two, "name": "Follow-up two", "subject": "Hi", "body": "Two", "active": true, "for_follow_ups": true }
        ] })))
        .await;
    assert_eq!(res.status(), StatusCode::OK);
    let all = body_json(res).await;
    let ticked: Vec<&str> = all
        .as_array()
        .unwrap()
        .iter()
        .filter(|t| t["for_follow_ups"] == true)
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert_eq!(ticked, ["Follow-up two"]);
}

// ---------------------------------------------------------------------------------------------
// Merge codes (18 Dec): fifteen codes, and a send stopped when one has nothing to fill it.
// ---------------------------------------------------------------------------------------------

/// The studio's templates, replaced by `templates` (as the sales lead does in settings).
async fn put_templates(g: &G, templates: Value) {
    let lead = g.h.session_for(g.w.lead).await;
    let res = g
        .req(
            Method::PUT,
            "/api/sales/email/templates",
            &lead,
            None,
            Some(json!({ "templates": templates })),
        )
        .await;
    assert_eq!(res.status(), StatusCode::OK);
}

fn template_named(view: &Value, name: &str) -> Value {
    view["templates"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == name)
        .unwrap()
        .clone()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn every_merge_code_is_filled_and_an_empty_one_stops_the_send(pool: PgPool) {
    let g = g_harness(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    let s = g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    // The rep's own details.
    let res = g
        .req(
            Method::PUT,
            "/api/sales/email/profile",
            &s,
            None,
            Some(json!({ "job_title": "Sales lead", "phone": "98765 43210" })),
        )
        .await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(body_json(res).await["phone"], "+91 98765 43210");
    // The lead's: a job title, a place, a follow-up day and a meeting (09:30 UTC is 3:00 pm in India).
    sqlx::query(
        "update app.sales_people set job_title = 'Head of Marketing', location = 'Pune', \
         status = 'CB', follow_up_on = '2026-12-18', meeting_at = '2026-12-21T09:30:00Z' \
         where id = $1",
    )
    .bind(anita.as_uuid())
    .execute(&g.h.db.admin)
    .await
    .unwrap();
    sqlx::query(
        "update app.companies set website = 'brightleaf.example' \
         where id = (select company_id from app.sales_people where id = $1)",
    )
    .bind(anita.as_uuid())
    .execute(&g.h.db.admin)
    .await
    .unwrap();
    // The booked (and confirmed) meeting ahead gives the link.
    sqlx::query(
        "insert into app.sales_meetings (studio_id, person_id, rep_id, at, minutes, meet_url, \
           created_at, confirmed_at) \
         select studio_id, id, $2, '2030-01-01T09:30:00Z', 30, 'https://meet.google.com/abc', \
           now(), now() \
         from app.sales_people where id = $1",
    )
    .bind(anita.as_uuid())
    .bind(g.w.rep_a.as_uuid())
    .execute(&g.h.db.admin)
    .await
    .unwrap();
    put_templates(
        &g,
        json!([
            { "name": "Everything",
              "subject": "{{full_name}} at {{company}}",
              "body": "{{first_name}}|{{last_name}}|{{designation}}|{{company_website}}|{{location}}|{{status}}|\
                       {{follow_up_date}}|{{meeting_date}}|{{meeting_time}}|{{rep_name}}|{{rep_job_title}}|\
                       {{rep_email}}|{{rep_phone}}|{{meeting_day}}|{{meet_link}}" },
            { "name": "Gaps",
              "subject": "Hello",
              "body": "Hi {{first_name}}, {{ company_website }} {{location|your city}}" }
        ]),
    )
    .await;
    let v = g.view(&s, anita).await;
    let all = template_named(&v, "Everything");
    assert_eq!(all["subject"], "Anita Rao at Anita Rao Co");
    assert_eq!(
        all["body"],
        "Anita|Rao|Head of Marketing|brightleaf.example|Pune|Call back|Fri 18 Dec|Mon 21 Dec|\
         3:00 pm|Ravi Rep|Sales lead|ravi@xperie.nz|+91 98765 43210|\
         Monday, 21 December|https://meet.google.com/abc"
    );
    assert_eq!(all["empty_tokens"], json!([]));
    assert_eq!(v["empty_fields"], json!([]));
    let (status, body) = g
        .send(
            &s,
            anita,
            json!({ "subject": all["subject"], "body": all["body"] }),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    // Taking the website away: the page says so, and the server refuses a send that needs it.
    sqlx::query("update app.companies set website = null")
        .execute(&g.h.db.admin)
        .await
        .unwrap();
    let v = g.view(&s, anita).await;
    let codes: Vec<&str> = v["empty_fields"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["code"].as_str().unwrap())
        .collect();
    assert_eq!(codes, vec!["company_website"]);
    assert_eq!(
        v["empty_fields"][0]["message"],
        "Website is empty for this lead. Fill it in or add a fallback like {{company_website|your website}}."
    );
    let gaps = template_named(&v, "Gaps");
    assert_eq!(gaps["empty_tokens"], json!(["company_website"]));
    assert_eq!(gaps["body"], "Hi Anita, {{ company_website }} Pune");
    let sent_before = g.mail.sent().len();
    let (status, body) = g
        .send(
            &s,
            anita,
            json!({ "subject": gaps["subject"], "body": gaps["body"] }),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(body["error"], "empty_merge_field");
    assert_eq!(body["field"], "company_website");
    assert_eq!(body["label"], "Website");
    assert_eq!(g.mail.sent().len(), sent_before);
    // A code typed by hand in the box counts too, in the subject as well.
    let (status, body) = g
        .send(
            &s,
            anita,
            json!({ "subject": "{{rep_job_title}} {{company_website}}", "body": "Hi" }),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(body["field"], "company_website");
    // With a fallback (even a blank one) it goes, filled.
    let (status, body) = g
        .send(
            &s,
            anita,
            json!({ "subject": "Hello {{company_website|your website}}", "body": "Hi {{last_name}} {{company_website|}}!" }),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let sent = g.mail.sent();
    let mail = &sent.last().unwrap().1;
    assert_eq!(mail.subject, "Hello your website");
    assert_eq!(mail.body_text, "Hi Rao !");
    // A code the tool does not know is not this check's business: it goes as written.
    let (status, _) = g
        .send(
            &s,
            anita,
            json!({ "subject": "Deal", "body": "Size {{deal_size}}" }),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::CREATED);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_bad_link_stops_the_send_and_a_good_one_goes(pool: PgPool) {
    let g = g_harness(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    let s = g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    for body in [
        "[x](javascript:alert(1))",
        "See our [portfolio]()",
        "[](https://xperie.nz)",
        // A code the tool does not know stays as written, so it is no address.
        "[our site]({{website}})",
    ] {
        let (status, answer) = g
            .send(&s, anita, json!({ "subject": "Hi", "body": body }), None)
            .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}: {answer}");
        assert_eq!(answer["error"], "invalid_link");
        assert!(answer["message"].as_str().unwrap().contains("link"));
    }
    assert!(g.mail.sent().is_empty());
    let (status, answer) = g
        .send(
            &s,
            anita,
            json!({ "subject": "Hi", "body": "See our [portfolio](https://xperie.nz/{{first_name}})" }),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{answer}");
    assert_eq!(
        g.mail.sent()[0].1.body_text,
        "See our [portfolio](https://xperie.nz/Anita)"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_rep_sets_only_their_own_job_title_and_phone(pool: PgPool) {
    let g = g_harness(pool).await;
    let a = g.h.session_for(g.w.rep_a).await;
    let b = g.h.session_for(g.w.rep_b).await;
    let put = |s: &str, body: Value| {
        let s = s.to_string();
        let g = &g;
        async move {
            g.req(
                Method::PUT,
                "/api/sales/email/profile",
                &s,
                None,
                Some(body),
            )
            .await
        }
    };
    let res = put(
        &a,
        json!({ "job_title": " Sales   lead ", "phone": "+44 20 7946 0958" }),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    let out = body_json(res).await;
    assert_eq!(out["job_title"], "Sales lead");
    assert_eq!(out["phone"], "+44 20 7946 0958");
    let stored: Value = sqlx::query_scalar(
        "select value from app.sales_rep_settings where user_id = $1 and key = 'email.profile'",
    )
    .bind(g.w.rep_a.as_uuid())
    .fetch_one(&g.h.db.admin)
    .await
    .unwrap();
    assert_eq!(stored["phone"], "+442079460958");
    // Another rep's own profile is their own: nothing of A's shows for B.
    let res = g
        .req(Method::GET, "/api/sales/email/profile", &b, None, None)
        .await;
    assert_eq!(
        body_json(res).await,
        json!({ "job_title": null, "phone": null })
    );
    // Bad input is refused with the field, and nothing is changed.
    let res = put(&a, json!({ "job_title": "Sales lead", "phone": "12345" })).await;
    assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body_json(res).await["error"], "invalid_phone");
    let res = put(&a, json!({ "job_title": "Sales\nlead" })).await;
    assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body_json(res).await["error"], "invalid_job_title");
    let res = g
        .req(Method::GET, "/api/sales/email/profile", &a, None, None)
        .await;
    assert_eq!(body_json(res).await["phone"], "+44 20 7946 0958");
    // Empty clears both.
    let res = put(&a, json!({})).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(
        body_json(res).await,
        json!({ "job_title": null, "phone": null })
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_template_of_the_other_market_is_not_sent(pool: PgPool) {
    let g = g_harness(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    let s = g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    let id = template_id(&g, "Brochure").await;
    // Anita is an International lead; the template is India's only.
    sqlx::query("update app.sales_people set market = 'international' where id = $1")
        .bind(anita.as_uuid())
        .execute(&g.h.db.admin)
        .await
        .unwrap();
    sqlx::query("update app.sales_email_templates set market = 'india' where name = 'Brochure'")
        .execute(&g.h.db.admin)
        .await
        .unwrap();
    let body = json!({ "subject": "Brochure", "body": "Here it is.", "template_id": id });
    let (status, b) = g.send(&s, anita, body.clone(), None).await;
    assert_eq!(
        (status, &b["error"]),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            &json!("template_not_for_market")
        ),
        "{b}"
    );
    assert!(g.mail.sent().is_empty());
    // Marked for both: it goes.
    sqlx::query("update app.sales_email_templates set market = 'both' where name = 'Brochure'")
        .execute(&g.h.db.admin)
        .await
        .unwrap();
    let (status, b) = g.send(&s, anita, body, None).await;
    assert_eq!(status, StatusCode::CREATED, "{b}");
}

// ---------------------------------------------------------------------------------------------
// Round 5, area 3: a Gmail outage never skips a reply; the stuck message in the fallback search;
// the refused-mail alert on every exit; the check's deadline; Gmail's Message-ID of a sent mail.
// ---------------------------------------------------------------------------------------------

async fn stuck_row(g: &G) -> (Option<String>, i32) {
    sqlx::query_as("select stuck_message_id, stuck_count from app.sales_google_connections")
        .fetch_one(&g.h.db.admin)
        .await
        .unwrap()
}

async fn alerts_like(g: &G, key: &str) -> i64 {
    sqlx::query_scalar(
        "select count(*) from app.notify_outbox where source = 'alert' \
         and data ->> 'dedupe_key' like $1",
    )
    .bind(format!("{key}%"))
    .fetch_one(&g.h.db.admin)
    .await
    .unwrap()
}

/// Five checks stopped at `bad` within minutes (none of them skips it); the fifth reads on past
/// it (round 6, 3.1).
async fn stopped_five_times(g: &G, bad: &str) {
    use api::sales_jobs::google::STUCK_AFTER_CHECKS;
    for n in 1..STUCK_AFTER_CHECKS {
        assert!(
            check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.is_err(),
            "check {n} stops at the message"
        );
        assert_eq!(stuck_row(g).await, (Some(bad.to_string()), n));
    }
    let past = check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    assert_eq!(past.refused, 0, "{past:?}");
    assert_eq!(
        stuck_row(g).await,
        (Some(bad.to_string()), STUCK_AFTER_CHECKS)
    );
}

/// Round 5 (3.1), round 6 (3.1): Gmail failing both the full read and the headers read of a
/// lead's reply (an outage) never skips it within the day: five checks stop there, then the
/// check reads on past it (the rep's later mail is read) and asks for it again each check. Once
/// the headers can be read, the reply's trace is kept and it is forgotten.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_gmail_outage_skips_no_leads_reply_within_the_day(pool: PgPool) {
    use api::sales_jobs::google::{STUCK_AFTER_CHECKS, STUCK_AFTER_MINUTES, UNREADABLE_PREVIEW};
    let g = g_harness(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    let (bad, _) = g.mail.deliver(
        "ravi@xperie.nz",
        g.incoming(ANITA, &["ravi@xperie.nz"], "Re: Films", "t-o"),
    );
    g.mail.deliver(
        "ravi@xperie.nz",
        g.incoming(ANITA, &["ravi@xperie.nz"], "After", "t-a"),
    );
    let outage = MailError::Unavailable("status 503".into());
    g.mail.fail_reads(&bad, outage.clone(), u32::MAX);
    g.mail.fail_header_reads(&bad, outage, u32::MAX);
    stopped_five_times(&g, &bad).await;
    let lines = g.timeline(anita).await;
    assert!(
        lines.contains(&"Email reply: After".to_string()),
        "{lines:?}"
    );
    assert!(!lines.iter().any(|l| l.contains("Films")), "{lines:?}");
    // Long past the two hours, but the headers still fail: still not skipped, still asked for.
    g.h.clock
        .set(g.h.clock.now() + Duration::minutes(STUCK_AFTER_MINUTES + 1));
    let done = check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    assert_eq!((done.refused, done.skipped_unread), (0, 0), "{done:?}");
    assert_eq!(
        stuck_row(&g).await,
        (Some(bad.clone()), STUCK_AFTER_CHECKS + 1)
    );
    assert!(!g.timeline(anita).await.iter().any(|l| l.contains("Films")));
    assert_eq!(alerts_like(&g, "mail_refused:").await, 0);
    assert_eq!(alerts_like(&g, "mail_skipped_unread:").await, 0);
    // The later mail is read, so nobody is told the mailbox is not being read.
    assert_eq!(alerts_like(&g, "mail_check_late:").await, 0);
    let now = g.h.clock.now();
    assert_eq!(
        api::sales_jobs::google::alert_late_checks(&g.h.state, g.w.studio, now)
            .await
            .unwrap(),
        0
    );
    // The headers come back: the reply keeps its trace, and it is forgotten.
    g.mail.fail_header_reads(&bad, MailError::NotFound, 0);
    let done = check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    assert_eq!(
        (done.kept, done.refused, done.skipped_unread),
        (0, 1, 0),
        "{done:?}"
    );
    let lines = g.timeline(anita).await;
    assert!(
        lines.contains(&"Email reply: Re: Films".to_string()),
        "{lines:?}"
    );
    let snippet: String = sqlx::query_scalar(
        "select snippet from app.sales_email_messages where gmail_message_id = $1",
    )
    .bind(&bad)
    .fetch_one(&g.h.db.admin)
    .await
    .unwrap();
    assert_eq!(snippet, UNREADABLE_PREVIEW);
    assert_eq!(alerts_like(&g, "mail_refused:").await, 1);
    assert_eq!(stuck_row(&g).await, (None, 0));
}

/// Round 6 (3.1): a message Gmail will give neither whole nor its headers is never held for good:
/// past a day it is skipped unread, and an Admin is told, naming the rep.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_message_both_reads_refuse_for_a_day_is_skipped_unread(pool: PgPool) {
    use api::sales_jobs::google::STUCK_GIVE_UP_MINUTES;
    let g = g_harness(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    let (bad, _) = g.mail.deliver(
        "ravi@xperie.nz",
        g.incoming(ANITA, &["ravi@xperie.nz"], "Re: Films", "t-d"),
    );
    let broken = MailError::Unavailable("status 500".into());
    g.mail.fail_reads(&bad, broken.clone(), u32::MAX);
    g.mail.fail_header_reads(&bad, broken, u32::MAX);
    stopped_five_times(&g, &bad).await;
    // Just short of a day: held.
    g.h.clock
        .set(g.h.clock.now() + Duration::minutes(STUCK_GIVE_UP_MINUTES - 1));
    let held = check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    assert_eq!(held.refused, 0, "{held:?}");
    assert_eq!(stuck_row(&g).await.0, Some(bad.clone()));
    // A day on: skipped unread.
    g.h.clock.set(g.h.clock.now() + Duration::minutes(2));
    let done = check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    assert_eq!((done.refused, done.skipped_unread), (1, 1), "{done:?}");
    assert_eq!(stuck_row(&g).await, (None, 0));
    assert_eq!(alerts_like(&g, "mail_skipped_unread:").await, 1);
    assert!(!g.timeline(anita).await.iter().any(|l| l.contains("Films")));
    // Forgotten: not asked for again.
    let reads = g.mail.reads().len();
    let next = check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    assert_eq!((next.kept, next.refused), (0, 0), "{next:?}");
    assert_eq!(g.mail.reads().len(), reads);
}

/// Round 6 (3.1): a `403` on the headers that is not a rate limit is the same every time: the
/// message is skipped unread at two hours, not held for a day as for a passing outage.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_permanent_403_on_the_headers_is_gone_not_a_pause(pool: PgPool) {
    use api::sales_jobs::google::STUCK_AFTER_MINUTES;
    let g = g_harness(pool).await;
    g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    let (bad, _) = g.mail.deliver(
        "ravi@xperie.nz",
        g.incoming(ANITA, &["ravi@xperie.nz"], "Re: Films", "t-f"),
    );
    g.mail
        .fail_reads(&bad, MailError::Unavailable("status 500".into()), u32::MAX);
    g.mail
        .fail_header_reads(&bad, MailError::Rejected("status 403".into()), u32::MAX);
    stopped_five_times(&g, &bad).await;
    g.h.clock
        .set(g.h.clock.now() + Duration::minutes(STUCK_AFTER_MINUTES + 1));
    let done = check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    assert_eq!((done.refused, done.skipped_unread), (1, 1), "{done:?}");
    assert_eq!(stuck_row(&g).await, (None, 0));
    assert_eq!(alerts_like(&g, "mail_skipped_unread:").await, 1);
}

/// Round 6 (3.1): while one message is stuck, a later reply is read: the check reads past it and
/// asks for it by id at the start of each check. A second message Gmail refuses meanwhile stops
/// the check, but never takes the first one's place (which would lose it).
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_later_reply_is_read_while_one_message_is_stuck(pool: PgPool) {
    use api::sales_jobs::google::STUCK_AFTER_CHECKS;
    let g = g_harness(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    let (bad, _) = g.mail.deliver(
        "ravi@xperie.nz",
        g.incoming(ANITA, &["ravi@xperie.nz"], "Re: Films", "t-s"),
    );
    g.mail
        .fail_reads(&bad, MailError::Unavailable("status 500".into()), u32::MAX);
    stopped_five_times(&g, &bad).await;
    g.mail.deliver(
        "ravi@xperie.nz",
        g.incoming(ANITA, &["ravi@xperie.nz"], "Later", "t-l"),
    );
    let asked = g.mail.reads().iter().filter(|r| **r == bad).count();
    let done = check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    assert_eq!((done.kept, done.refused), (1, 0), "{done:?}");
    assert!(
        g.timeline(anita)
            .await
            .contains(&"Email reply: Later".to_string())
    );
    assert_eq!(
        g.mail.reads().iter().filter(|r| **r == bad).count(),
        asked + 1,
        "asked for by id"
    );
    assert_eq!(
        stuck_row(&g).await,
        (Some(bad.clone()), STUCK_AFTER_CHECKS + 1)
    );
    // Another message Gmail refuses: the check stops there, the first stays held.
    let (other, _) = g.mail.deliver(
        "ravi@xperie.nz",
        g.incoming(ANITA, &["ravi@xperie.nz"], "Other", "t-x"),
    );
    g.mail
        .fail_reads(&other, MailError::Unavailable("status 500".into()), 1);
    assert!(check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.is_err());
    assert_eq!(
        stuck_row(&g).await,
        (Some(bad.clone()), STUCK_AFTER_CHECKS + 2)
    );
    // The stuck message reads again: kept, forgotten, and the other is read too.
    g.mail.fail_reads(&bad, MailError::NotFound, 0);
    let done = check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    assert_eq!(done.kept, 2, "{done:?}");
    let lines = g.timeline(anita).await;
    for want in ["Email reply: Re: Films", "Email reply: Other"] {
        assert!(lines.contains(&want.to_string()), "{want}: {lines:?}");
    }
    assert_eq!(stuck_row(&g).await, (None, 0));
}

/// Round 7 (4.2): a second message Gmail refuses while one is held no longer stops the rep's mail
/// for up to a day. Once the held one is two hours old (its headers fail too) it is skipped unread
/// and an Admin is told; the new one is counted in its place, read past after five checks, and
/// the mail after it is read.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_second_refused_message_while_one_is_held_stops_the_mail_two_hours_at_most(pool: PgPool) {
    use api::sales_jobs::google::{STUCK_AFTER_CHECKS, STUCK_AFTER_MINUTES};
    let g = g_harness(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    let (held, _) = g.mail.deliver(
        "ravi@xperie.nz",
        g.incoming(ANITA, &["ravi@xperie.nz"], "Re: Films", "t-h"),
    );
    let outage = MailError::Unavailable("status 503".into());
    g.mail.fail_reads(&held, outage.clone(), u32::MAX);
    g.mail.fail_header_reads(&held, outage.clone(), u32::MAX);
    stopped_five_times(&g, &held).await;
    g.h.clock
        .set(g.h.clock.now() + Duration::minutes(STUCK_AFTER_MINUTES + 1));
    // Still held: its headers fail too.
    check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    assert_eq!(stuck_row(&g).await.0, Some(held.clone()));
    // A second message Gmail refuses, and mail after it.
    let (second, _) = g.mail.deliver(
        "ravi@xperie.nz",
        g.incoming(ANITA, &["ravi@xperie.nz"], "Second", "t-2"),
    );
    g.mail.fail_reads(&second, outage, u32::MAX);
    g.mail.deliver(
        "ravi@xperie.nz",
        g.incoming(ANITA, &["ravi@xperie.nz"], "After", "t-a"),
    );
    assert!(check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.is_err());
    // The held one is skipped unread (told), the second counted in its place.
    assert_eq!(stuck_row(&g).await, (Some(second.clone()), 1));
    assert_eq!(alerts_like(&g, "mail_skipped_unread:").await, 1);
    for n in 2..STUCK_AFTER_CHECKS {
        assert!(check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.is_err());
        assert_eq!(stuck_row(&g).await, (Some(second.clone()), n), "check {n}");
    }
    // Minutes later, not a day: the mail after it is read.
    check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    assert!(
        g.timeline(anita)
            .await
            .contains(&"Email reply: After".to_string())
    );
    assert_eq!(
        stuck_row(&g).await,
        (Some(second.clone()), STUCK_AFTER_CHECKS)
    );
    // The skip alert says since when to look in Gmail, not "the last few hours".
    let detail: String = sqlx::query_scalar(
        "select data ->> 'detail' from app.notify_outbox where source = 'alert' \
         and data ->> 'dedupe_key' like 'mail_skipped_unread:%'",
    )
    .fetch_one(&g.h.db.admin)
    .await
    .unwrap();
    assert!(detail.contains("leads' replies since "), "{detail}");
    assert!(!detail.contains("last few hours"), "{detail}");
}

/// Round 7 (4.3): past the check's deadline the held message is not asked for (nor its headers):
/// it stays held, its count unchanged, and the next check asks for it again.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_check_out_of_time_does_not_ask_for_the_held_message(pool: PgPool) {
    use api::sales_jobs::google::{STUCK_AFTER_CHECKS, STUCK_AFTER_MINUTES, check_rep_by};
    let g = g_harness(pool).await;
    g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    let (held, _) = g.mail.deliver(
        "ravi@xperie.nz",
        g.incoming(ANITA, &["ravi@xperie.nz"], "Re: Films", "t-h"),
    );
    let outage = MailError::Unavailable("status 503".into());
    g.mail.fail_reads(&held, outage.clone(), u32::MAX);
    g.mail.fail_header_reads(&held, outage, u32::MAX);
    stopped_five_times(&g, &held).await;
    g.h.clock
        .set(g.h.clock.now() + Duration::minutes(STUCK_AFTER_MINUTES + 1));
    let (reads, headers) = (g.mail.reads().len(), g.mail.header_reads().len());
    let late = check_rep_by(&g.h.state, g.w.studio, g.w.rep_a, std::time::Instant::now())
        .await
        .unwrap();
    assert_eq!((late.refused, late.skipped_unread), (0, 0), "{late:?}");
    assert_eq!(
        g.mail.reads().len(),
        reads,
        "not asked for past the deadline"
    );
    assert_eq!(g.mail.header_reads().len(), headers);
    assert_eq!(
        stuck_row(&g).await,
        (Some(held.clone()), STUCK_AFTER_CHECKS)
    );
    // In time: asked for again (and its headers), still held.
    check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    assert_eq!(g.mail.reads().len(), reads + 1);
    assert_eq!(g.mail.header_reads().len(), headers + 1);
    assert_eq!(
        stuck_row(&g).await,
        (Some(held.clone()), STUCK_AFTER_CHECKS + 1)
    );
}

/// Round 7 (4.4): a message held for half an hour tells an Admin once, naming the rep and since
/// when to look in Gmail; later checks, hours on, do not tell again.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_message_held_half_an_hour_is_told_once(pool: PgPool) {
    use api::sales_jobs::google::HELD_ALERT_MINUTES;
    let g = g_harness(pool).await;
    g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    let (held, _) = g.mail.deliver(
        "ravi@xperie.nz",
        g.incoming(ANITA, &["ravi@xperie.nz"], "Re: Films", "t-h"),
    );
    let outage = MailError::Unavailable("status 503".into());
    g.mail.fail_reads(&held, outage.clone(), u32::MAX);
    g.mail.fail_header_reads(&held, outage, u32::MAX);
    stopped_five_times(&g, &held).await;
    assert_eq!(alerts_like(&g, "mail_held:").await, 0, "not yet");
    let start = g.h.clock.now();
    for minutes in [HELD_ALERT_MINUTES + 1, 90, 7 * 60, 13 * 60, 20 * 60] {
        g.h.clock.set(start + Duration::minutes(minutes));
        check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
        assert_eq!(alerts_like(&g, "mail_held:").await, 1, "at {minutes} min");
    }
    let detail: String = sqlx::query_scalar(
        "select data ->> 'detail' from app.notify_outbox where source = 'alert' \
         and data ->> 'dedupe_key' like 'mail_held:%'",
    )
    .fetch_one(&g.h.db.admin)
    .await
    .unwrap();
    assert!(detail.contains("Ravi Rep's Gmail"), "{detail}");
    assert!(detail.contains("leads' replies since "), "{detail}");
    assert!(!detail.contains(ANITA), "no lead address: {detail}");
}

async fn checked_at(g: &G) -> Option<chrono::DateTime<chrono::Utc>> {
    sqlx::query_scalar("select checked_at from app.sales_google_connections")
        .fetch_one(&g.h.db.admin)
        .await
        .unwrap()
}

/// Round 6 (3.2): a check that stops at a message Gmail refuses keeps what it read before, but
/// does not say the mailbox was checked: after an hour of that, the late-check alert speaks.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_check_that_stops_part_way_does_not_say_checked(pool: PgPool) {
    use api::sales_jobs::google::{LATE_AFTER_MINUTES, alert_late_checks};
    let g = g_harness(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    let first = checked_at(&g).await;
    assert!(first.is_some());
    // Two messages in one go: the first is read, the second stops the check.
    g.mail.deliver(
        "ravi@xperie.nz",
        g.incoming(ANITA, &["ravi@xperie.nz"], "First", "t-1"),
    );
    let (bad, _) = g.mail.deliver(
        "ravi@xperie.nz",
        g.incoming(ANITA, &["ravi@xperie.nz"], "Second", "t-2"),
    );
    g.mail
        .fail_reads(&bad, MailError::Unavailable("status 500".into()), 3);
    for _ in 0..3 {
        g.h.clock.set(g.h.clock.now() + Duration::minutes(25));
        assert!(check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.is_err());
        assert_eq!(checked_at(&g).await, first, "not stamped part way");
    }
    assert!(
        g.timeline(anita)
            .await
            .contains(&"Email reply: First".to_string())
    );
    let now = g.h.clock.now();
    assert!(now - first.unwrap() > Duration::minutes(LATE_AFTER_MINUTES));
    assert_eq!(
        alert_late_checks(&g.h.state, g.w.studio, now)
            .await
            .unwrap(),
        1
    );
    // Gmail gives it again: the check finishes and says so.
    let done = check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    assert_eq!(done.kept, 1, "{done:?}");
    assert_eq!(checked_at(&g).await, Some(now));
}

/// Round 6 (3.3): what is kept already is asked once per check, on an index: a fallback search
/// over mail the portal has reads none of it again.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_search_over_kept_mail_reads_none_of_it_again(pool: PgPool) {
    let g = g_harness(pool).await;
    g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    for (i, subject) in ["One", "Two", "Three"].iter().enumerate() {
        g.mail.deliver(
            "ravi@xperie.nz",
            g.incoming(ANITA, &["ravi@xperie.nz"], subject, &format!("t-{i}")),
        );
    }
    let done = check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    assert_eq!(done.kept, 3, "{done:?}");
    g.mail.expire_history("ravi@xperie.nz");
    let reads = g.mail.reads().len();
    let again = check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    assert!(again.fell_back, "{again:?}");
    assert_eq!(again.kept, 0, "{again:?}");
    assert_eq!(g.mail.reads().len(), reads, "nothing read again");
    let indexed = g
        .count(
            "select count(*) from pg_indexes where schemaname = 'app' \
             and indexname = 'sales_email_messages_gmail_idx'",
        )
        .await;
    assert_eq!(indexed, 1);
}

/// Round 5 (3.1): a rate limit on the headers read is asked again after a short wait, as the
/// full read is: the reply Gmail will never give whole keeps its trace in the same check.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_rate_limit_on_the_headers_read_is_asked_again(pool: PgPool) {
    let g = g_harness(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    let (bad, _) = g.mail.deliver(
        "ravi@xperie.nz",
        g.incoming(ANITA, &["ravi@xperie.nz"], "Re: Films", "t-r"),
    );
    g.mail.fail_reads(
        &bad,
        MailError::Rejected("unreadable message".into()),
        u32::MAX,
    );
    g.mail
        .fail_header_reads(&bad, MailError::Unavailable("status 429".into()), 1);
    let done = check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    assert_eq!(
        (done.kept, done.refused, done.skipped_unread),
        (0, 1, 0),
        "{done:?}"
    );
    assert_eq!(
        g.mail.header_reads().iter().filter(|r| **r == bad).count(),
        2
    );
    assert!(
        g.timeline(anita)
            .await
            .contains(&"Email reply: Re: Films".to_string())
    );
}

/// Round 5 (3.1): a message whose headers Gmail refuses for good is skipped with no trace, and
/// the Admin alert says so plainly, naming the rep (never the lead), not "it shows in the Inbox".
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn mail_skipped_with_no_trace_says_so_and_names_the_rep(pool: PgPool) {
    let g = g_harness(pool).await;
    g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    let (bad, _) = g.mail.deliver(
        "ravi@xperie.nz",
        g.incoming(ANITA, &["ravi@xperie.nz"], "Re: Films", "t-g"),
    );
    g.mail.fail_reads(&bad, MailError::TooLarge, u32::MAX);
    g.mail
        .fail_header_reads(&bad, MailError::Rejected("status 400".into()), u32::MAX);
    let done = check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    assert_eq!((done.refused, done.skipped_unread), (1, 1), "{done:?}");
    assert_eq!(alerts_like(&g, "mail_refused:").await, 0);
    let detail: String = sqlx::query_scalar(
        "select data ->> 'detail' from app.notify_outbox where source = 'alert' \
         and data ->> 'dedupe_key' like 'mail_skipped_unread:%'",
    )
    .fetch_one(&g.h.db.admin)
    .await
    .unwrap();
    assert!(detail.contains("Ravi Rep"), "{detail}");
    assert!(detail.contains("skipped unread"), "{detail}");
    // Not the words for a kept trace.
    assert!(
        !detail.contains(api::sales_jobs::google::UNREADABLE_PREVIEW),
        "{detail}"
    );
    assert!(!detail.contains(ANITA), "no lead address: {detail}");
}

/// Round 5 (3.2): in the fallback search (an expired marker), another message read before the
/// stuck one no longer resets the count, so the stuck message is still skipped in time and the
/// check reads on.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn in_the_fallback_search_the_stuck_count_still_grows(pool: PgPool) {
    use api::sales_jobs::google::{STUCK_AFTER_CHECKS, STUCK_AFTER_MINUTES};
    let g = g_harness(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    // Listed first and read without trouble every time (gone from Gmail: nothing to keep).
    let (gone, _) = g.mail.deliver(
        "ravi@xperie.nz",
        g.incoming(ANITA, &["ravi@xperie.nz"], "Gone", "t-g"),
    );
    g.mail.fail_reads(&gone, MailError::NotFound, u32::MAX);
    let (bad, _) = g.mail.deliver(
        "ravi@xperie.nz",
        g.incoming(ANITA, &["ravi@xperie.nz"], "Re: Films", "t-s"),
    );
    g.mail
        .fail_reads(&bad, MailError::Unavailable("status 500".into()), u32::MAX);
    g.mail.expire_history("ravi@xperie.nz");
    for n in 1..STUCK_AFTER_CHECKS {
        assert!(check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.is_err());
        assert_eq!(stuck_row(&g).await, (Some(bad.clone()), n), "check {n}");
    }
    g.h.clock
        .set(g.h.clock.now() + Duration::minutes(STUCK_AFTER_MINUTES + 1));
    let done = check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    assert!(done.fell_back, "{done:?}");
    assert_eq!(done.refused, 1, "{done:?}");
    assert!(
        g.timeline(anita)
            .await
            .contains(&"Email reply: Re: Films".to_string())
    );
    assert_eq!(stuck_row(&g).await, (None, 0));
}

/// Round 5 (3.3): mail skipped before the check stops at a later message still raises the
/// refused-mail alert.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_refused_mail_alert_is_raised_when_the_check_then_stops(pool: PgPool) {
    let g = g_harness(pool).await;
    g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    let (bad, _) = g.mail.deliver(
        "ravi@xperie.nz",
        g.incoming(ANITA, &["ravi@xperie.nz"], "Re: Films", "t-u"),
    );
    let (later, _) = g.mail.deliver(
        "ravi@xperie.nz",
        g.incoming(ANITA, &["ravi@xperie.nz"], "Later", "t-l"),
    );
    g.mail.fail_reads(
        &bad,
        MailError::Rejected("unreadable message".into()),
        u32::MAX,
    );
    g.mail
        .fail_reads(&later, MailError::Rejected("status 403".into()), 1);
    assert!(check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.is_err());
    assert_eq!(alerts_like(&g, "mail_refused:").await, 1);
}

/// Round 5 (3.4): a check past its deadline reads no new message, keeps what it had, and the
/// next check reads it all.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_check_out_of_time_keeps_its_place(pool: PgPool) {
    use api::sales_jobs::google::check_rep_by;
    let g = g_harness(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    for (i, subject) in ["One", "Two"].iter().enumerate() {
        g.mail.deliver(
            "ravi@xperie.nz",
            g.incoming(ANITA, &["ravi@xperie.nz"], subject, &format!("t-{i}")),
        );
    }
    let reads = g.mail.reads().len();
    let stamped = checked_at(&g).await;
    g.h.clock.set(g.h.clock.now() + Duration::minutes(5));
    let late = check_rep_by(&g.h.state, g.w.studio, g.w.rep_a, std::time::Instant::now())
        .await
        .unwrap();
    assert_eq!(late.kept, 0, "{late:?}");
    assert_eq!(
        g.mail.reads().len(),
        reads,
        "nothing read past the deadline"
    );
    // Round 6 (3.2): it read nothing, so it does not say the mailbox was checked.
    assert_eq!(checked_at(&g).await, stamped);
    let done = check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    assert_eq!(done.kept, 2, "{done:?}");
    let lines = g.timeline(anita).await;
    for want in ["Email reply: One", "Email reply: Two"] {
        assert!(lines.contains(&want.to_string()), "{want}: {lines:?}");
    }
    assert_eq!(checked_at(&g).await, Some(g.h.clock.now()));
    // Round 6 (3.2): the fallback search asks for nothing past the deadline either.
    g.mail.expire_history("ravi@xperie.nz");
    let searches = g.mail.searches().len();
    let late = check_rep_by(&g.h.state, g.w.studio, g.w.rep_a, std::time::Instant::now())
        .await
        .unwrap();
    assert!(late.fell_back, "{late:?}");
    assert_eq!(
        g.mail.searches().len(),
        searches,
        "no search past the deadline"
    );
}

/// Round 5 (3.6): an email sent from the portal keeps the Message-ID Gmail gave it, so another
/// domain's bounce in a new thread that quotes it counts (the rep stops emailing a dead address).
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_sent_email_keeps_its_message_id_so_its_bounce_counts(pool: PgPool) {
    let g = g_harness(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    let s = g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    let (status, body) = g.send(&s, anita, hello(), None).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let (gmail_id, rfc): (String, Option<String>) = sqlx::query_as(
        "select gmail_message_id, rfc_message_id from app.sales_email_messages \
         where direction = 'out'",
    )
    .fetch_one(&g.h.db.admin)
    .await
    .unwrap();
    assert_eq!(rfc, Some(format!("<{gmail_id}@fake.mail>")));
    let mut ndr = g.incoming(
        "postmaster@brightleaf.example",
        &["ravi@xperie.nz"],
        "Undeliverable: Films for Brightleaf",
        "t-ndr",
    );
    ndr.body_text = format!("Delivery has failed to these recipients: {ANITA}");
    ndr.failed_recipients = vec![ANITA.into()];
    ndr.is_report = true;
    ndr.delivery_status = "Action: failed\nStatus: 5.1.1".into();
    ndr.references = vec![format!("<{gmail_id}@fake.mail>")];
    g.mail.deliver("ravi@xperie.nz", ndr);
    let done = check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    assert_eq!(done.bounces, 1, "{done:?}");
    let bounced: bool =
        sqlx::query_scalar("select email_bounced from app.sales_people where id = $1")
            .bind(anita.as_uuid())
            .fetch_one(&g.h.db.admin)
            .await
            .unwrap();
    assert!(bounced);
}
