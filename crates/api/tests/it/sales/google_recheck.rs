//! 30 Dec: a meeting changed or cancelled in Google Calendar itself is noticed on the lead page
//! (the list reads the event back), and the rep takes Google's time, marks it cancelled, or puts
//! the portal's time back. All against the fake calendar.

use axum::http::{Method, StatusCode};
use chrono::{DateTime, Duration, TimeZone, Utc};
use domain::clock::Clock;
use domain::sales::ids::SalesPersonId;
use serde_json::{Value, json};
use sqlx::PgPool;

use super::google_connect::{G, g_harness};
use crate::common::*;

const ANITA: &str = "anita@brightleaf.example";

/// Tue 5 Jan 2027, 2:00 am in Kolkata: the slip.
fn night() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2027, 1, 4, 20, 30, 0).unwrap()
}

/// The same day, 2:00 pm in Kolkata: what the rep set in Google.
fn afternoon() -> DateTime<Utc> {
    night() + Duration::hours(12)
}

struct B {
    g: G,
    anita: SalesPersonId,
    rep: String,
    meeting: String,
    event: String,
}

/// Ravi (connected) books Anita for [`night`], with the reminders switched on.
async fn booked(pool: PgPool) -> B {
    let g = g_harness(pool).await;
    g.h.clock
        .set(Utc.with_ymd_and_hms(2026, 12, 30, 4, 30, 0).unwrap());
    sqlx::query(
        "update app.sales_wa_templates set active = true where name like 'meeting_reminder%'",
    )
    .execute(&g.h.db.admin)
    .await
    .unwrap();
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    let rep = g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    let res = g
        .req(
            Method::POST,
            "/api/sales/meetings",
            &rep,
            None,
            Some(json!({ "person_id": anita, "at": night(), "minutes": 30 })),
        )
        .await;
    assert_eq!(res.status(), StatusCode::CREATED);
    let meeting = body_json(res).await["id"].as_str().unwrap().to_string();
    let event = g.cal.events()[0].id.clone();
    B {
        g,
        anita,
        rep,
        meeting,
        event,
    }
}

impl B {
    /// The meeting line's list (`recheck=1`), as `session` sees it: its first meeting.
    async fn listed(&self, session: &str) -> Value {
        self.list(session, "&recheck=1").await
    }

    /// The meeting list with `query` added, as `session` sees it: its first meeting.
    async fn list(&self, session: &str, query: &str) -> Value {
        let res = self
            .g
            .req(
                Method::GET,
                &format!("/api/sales/meetings?person_id={}{query}", self.anita),
                session,
                None,
                None,
            )
            .await;
        assert_eq!(res.status(), StatusCode::OK);
        body_json(res).await["meetings"][0].clone()
    }

    async fn take(&self, session: &str, what: &str) -> (StatusCode, Value) {
        let res = self
            .g
            .req(
                Method::POST,
                &format!("/api/sales/meetings/{}/from-google", self.meeting),
                session,
                None,
                Some(json!({ "take": what })),
            )
            .await;
        (res.status(), body_json(res).await)
    }

    fn moved_in_google(&self) {
        self.g.cal.change_in_google(
            &self.event,
            afternoon(),
            afternoon() + Duration::minutes(60),
        );
    }

    async fn summaries(&self) -> Vec<String> {
        sqlx::query_scalar(
            "select summary from app.sales_timeline where person_id = $1 order by at, created_at",
        )
        .bind(self.anita.as_uuid())
        .fetch_all(&self.g.h.db.admin)
        .await
        .unwrap()
    }

    /// The due times of the reminders still to go.
    async fn dues(&self) -> Vec<DateTime<Utc>> {
        sqlx::query_scalar(
            "select due_at from app.sales_meeting_reminders where state = 'pending' order by due_at",
        )
        .fetch_all(&self.g.h.db.admin)
        .await
        .unwrap()
    }

    async fn meeting_row(&self) -> (String, DateTime<Utc>, i32) {
        sqlx::query_as("select state, at, minutes from app.sales_meetings")
            .fetch_one(&self.g.h.db.admin)
            .await
            .unwrap()
    }
}

fn instant(v: &Value) -> DateTime<Utc> {
    v.as_str().unwrap().parse().unwrap()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_meeting_moved_in_google_is_flagged_with_googles_time(pool: PgPool) {
    let b = booked(pool).await;
    b.moved_in_google();
    let m = b.listed(&b.rep).await;
    let change = &m["google_change"];
    assert_eq!(change["cancelled"], false, "{m}");
    assert_eq!(instant(&change["at"]), afternoon());
    assert_eq!(change["minutes"], 60);
    // The portal's own time is still the one it booked.
    assert_eq!(instant(&m["at"]), night());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_meeting_google_agrees_with_has_no_flag(pool: PgPool) {
    let b = booked(pool).await;
    let m = b.listed(&b.rep).await;
    assert!(m.get("google_change").is_none(), "{m}");
    assert_eq!(b.g.cal.reads(), 1, "the coming meeting was read back once");
}

/// Review, 30 Dec: only the meeting line asks for the read-back; Book meeting and the status
/// check read the list without asking Google anything. A read is kept a minute.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn google_is_read_only_when_asked_and_at_most_once_a_minute(pool: PgPool) {
    let b = booked(pool).await;
    b.moved_in_google();
    let m = b.list(&b.rep, "").await;
    assert!(m.get("google_change").is_none(), "{m}");
    assert_eq!(b.g.cal.reads(), 0);
    assert_eq!(b.listed(&b.rep).await["google_change"]["minutes"], 60);
    assert_eq!(b.g.cal.reads(), 1);
    // Again within the minute: the kept read, even after another change in Google.
    b.g.cal
        .change_in_google(&b.event, night(), night() + Duration::minutes(30));
    assert_eq!(b.listed(&b.rep).await["google_change"]["minutes"], 60);
    assert_eq!(b.g.cal.reads(), 1);
    // A minute later Google is asked again: now they agree.
    b.g.h.clock.set(b.g.h.clock.now() + Duration::seconds(61));
    assert!(b.listed(&b.rep).await.get("google_change").is_none());
    assert_eq!(b.g.cal.reads(), 2);
}

/// Review, 30 Dec: a rep who connected another Google account since the booking has a calendar
/// that never had the meeting. That is no cancellation: no flag, and Mark cancelled is refused.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_meeting_missing_from_another_accounts_calendar_is_not_cancelled(pool: PgPool) {
    let b = booked(pool).await;
    b.g.cal.cancel_in_google(&b.event);
    sqlx::query("update app.sales_google_connections set email = 'ravi.k@gmail.example'")
        .execute(&b.g.h.db.admin)
        .await
        .unwrap();
    let m = b.listed(&b.rep).await;
    assert!(m.get("google_change").is_none(), "{m}");
    for what in ["cancelled", "time"] {
        let (status, body) = b.take(&b.rep, what).await;
        assert_eq!(status, StatusCode::CONFLICT, "{what}");
        assert_eq!(body["error"], "google_account_changed", "{what}");
    }
    assert_eq!(b.meeting_row().await.0, "booked");
    assert!(!b.dues().await.is_empty(), "its reminders still go");
}

/// A meeting booked before the organizer was recorded: missing counts as cancelled only while
/// the connection is no newer than the booking.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_older_booking_is_judged_by_when_google_was_connected(pool: PgPool) {
    let b = booked(pool).await;
    b.g.cal.cancel_in_google(&b.event);
    sqlx::query("update app.sales_timeline set data = data - 'organizer'")
        .execute(&b.g.h.db.admin)
        .await
        .unwrap();
    sqlx::query("update app.sales_meetings set created_at = $1")
        .bind(Utc.with_ymd_and_hms(2026, 12, 29, 0, 0, 0).unwrap())
        .execute(&b.g.h.db.admin)
        .await
        .unwrap();
    // Connected after the booking: not known to be the same account.
    sqlx::query("update app.sales_google_connections set connected_at = $1")
        .bind(Utc.with_ymd_and_hms(2026, 12, 29, 12, 0, 0).unwrap())
        .execute(&b.g.h.db.admin)
        .await
        .unwrap();
    assert!(b.listed(&b.rep).await.get("google_change").is_none());
    let (status, body) = b.take(&b.rep, "cancelled").await;
    assert_eq!(
        (status, body["error"].clone()),
        (StatusCode::CONFLICT, json!("google_account_changed"))
    );
    // Connected before it: the meeting's own calendar, so it was cancelled there.
    sqlx::query("update app.sales_google_connections set connected_at = $1")
        .bind(Utc.with_ymd_and_hms(2026, 12, 28, 0, 0, 0).unwrap())
        .execute(&b.g.h.db.admin)
        .await
        .unwrap();
    b.g.h.clock.set(b.g.h.clock.now() + Duration::seconds(61));
    assert_eq!(b.listed(&b.rep).await["google_change"]["cancelled"], true);
    let (status, _) = b.take(&b.rep, "cancelled").await;
    assert_eq!(status, StatusCode::NO_CONTENT);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_meeting_cancelled_in_google_is_flagged_and_marked_cancelled_here(pool: PgPool) {
    let b = booked(pool).await;
    b.g.cal.cancel_in_google(&b.event);
    let m = b.listed(&b.rep).await;
    assert_eq!(m["google_change"]["cancelled"], true, "{m}");
    assert!(m["google_change"].get("at").is_none());
    // Google's time cannot be taken for a meeting cancelled there.
    let (status, body) = b.take(&b.rep, "time").await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["error"], "google_cancelled");
    let sent = b.g.cal.events()[0].updates_sent;
    let (status, _) = b.take(&b.rep, "cancelled").await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(b.meeting_row().await.0, "cancelled");
    assert!(b.dues().await.is_empty(), "its reminders are cancelled");
    // Google was not asked to cancel it again (nobody is told twice).
    assert_eq!(b.g.cal.events()[0].updates_sent, sent);
    assert!(
        b.summaries()
            .await
            .iter()
            .any(|l| l.starts_with("Meeting cancelled in Google ("))
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn when_google_cannot_be_read_the_list_answers_without_a_flag(pool: PgPool) {
    let b = booked(pool).await;
    b.moved_in_google();
    b.g.cal.fail_reads(true);
    let m = b.listed(&b.rep).await;
    assert!(m.get("google_change").is_none(), "{m}");
    assert_eq!(instant(&m["at"]), night());
    // Taking Google's time reads it again, and says Google did not answer.
    let (status, _) = b.take(&b.rep, "time").await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(b.meeting_row().await.1, night());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn using_the_google_time_moves_the_meeting_here_and_writes_nothing_to_google(pool: PgPool) {
    let b = booked(pool).await;
    let before = b.dues().await;
    assert!(
        before.contains(&(night() - Duration::hours(1))),
        "{before:?}"
    );
    b.moved_in_google();
    // Still on, so it is not marked cancelled.
    let (status, body) = b.take(&b.rep, "cancelled").await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["error"], "google_not_cancelled");
    let (status, out) = b.take(&b.rep, "time").await;
    assert_eq!(status, StatusCode::OK, "{out}");
    assert_eq!(instant(&out["at"]), afternoon());
    assert_eq!(out["minutes"], 60);
    assert_eq!(
        b.meeting_row().await,
        ("booked".to_string(), afternoon(), 60)
    );
    // The lead's meeting time follows.
    let meeting_at: Option<DateTime<Utc>> =
        sqlx::query_scalar("select meeting_at from app.sales_people where id = $1")
            .bind(b.anita.as_uuid())
            .fetch_one(&b.g.h.db.admin)
            .await
            .unwrap();
    assert_eq!(meeting_at, Some(afternoon()));
    // The reminders are for the new time.
    let after = b.dues().await;
    assert!(
        after.contains(&(afternoon() - Duration::hours(1))),
        "{after:?}"
    );
    assert!(
        !after.contains(&(night() - Duration::hours(1))),
        "{after:?}"
    );
    // Google already had it: no change sent, nobody told.
    let e = &b.g.cal.events()[0];
    assert_eq!((e.updates_sent, e.quiet_changes), (1, 0));
    assert_eq!(e.event.start, afternoon());
    let lines = b.summaries().await;
    assert!(
        lines
            .iter()
            .any(|l| l.starts_with("Meeting moved to ") && l.ends_with("(changed in Google)")),
        "{lines:?}"
    );
    // Now they agree.
    assert!(b.listed(&b.rep).await.get("google_change").is_none());
    let (status, body) = b.take(&b.rep, "time").await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["error"], "google_unchanged");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn putting_the_portal_time_back_writes_it_to_google(pool: PgPool) {
    let b = booked(pool).await;
    b.moved_in_google();
    let res =
        b.g.req(
            Method::PATCH,
            &format!("/api/sales/meetings/{}", b.meeting),
            &b.rep,
            None,
            Some(json!({ "at": night(), "minutes": 30 })),
        )
        .await;
    assert_eq!(res.status(), StatusCode::OK);
    let e = &b.g.cal.events()[0];
    assert_eq!(e.event.start, night());
    assert_eq!((e.event.end - e.event.start).num_minutes(), 30);
    assert_eq!(e.updates_sent, 2, "Google told the guests");
    assert!(b.listed(&b.rep).await.get("google_change").is_none());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn only_who_may_move_it_sees_the_flag_or_takes_googles_time(pool: PgPool) {
    let b = booked(pool).await;
    b.moved_in_google();
    // The sales lead sees the meeting, may not move it: no read-back, no flag, refused.
    let lead = b.g.h.session_for(b.g.w.lead).await;
    let reads = b.g.cal.reads();
    let m = b.listed(&lead).await;
    assert!(m.get("google_change").is_none(), "{m}");
    assert_eq!(b.g.cal.reads(), reads);
    let (status, body) = b.take(&lead, "time").await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["error"], "not_your_calendar");
    // Another rep does not see the lead at all.
    let rina = b.g.h.session_for(b.g.w.rep_b).await;
    let (status, _) = b.take(&rina, "time").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(b.meeting_row().await.1, night());
    // Anything but `time` or `cancelled` is a bad request.
    let (status, _) = b.take(&b.rep, "both").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}
