//! Lane E, Task E3: meetings with a Google Meet link on the rep's own calendar.

use axum::http::{Method, StatusCode};
use chrono::{DateTime, TimeZone, Utc};
use domain::sales::ids::SalesPersonId;
use serde_json::{Value, json};
use sqlx::PgPool;

use super::google_connect::{G, g_harness};
use crate::common::*;

const ANITA: &str = "anita@brightleaf.example";

/// Fri 11 Dec 2026, 3:30 pm in Kolkata.
fn at() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 11, 10, 0, 0).unwrap()
}

impl G {
    async fn book(&self, session: &str, body: Value) -> (StatusCode, Value) {
        let res = self
            .req(
                Method::POST,
                "/api/sales/meetings",
                session,
                None,
                Some(body),
            )
            .await;
        (res.status(), body_json(res).await)
    }

    async fn person_row(&self, p: SalesPersonId) -> (String, Option<DateTime<Utc>>) {
        sqlx::query_as("select status, meeting_at from app.sales_people where id = $1")
            .bind(p.as_uuid())
            .fetch_one(&self.h.db.admin)
            .await
            .unwrap()
    }

    async fn summaries(&self, p: SalesPersonId) -> Vec<String> {
        sqlx::query_scalar(
            "select summary from app.sales_timeline where person_id = $1 order by at, created_at",
        )
        .bind(p.as_uuid())
        .fetch_all(&self.h.db.admin)
        .await
        .unwrap()
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn booking_creates_the_event_with_a_meet_link_and_invites_everyone(pool: PgPool) {
    let g = g_harness(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    let s = g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    let (status, m) = g
        .book(
            &s,
            json!({ "person_id": anita, "at": at(), "minutes": 45, "team_user_ids": [g.w.rep_b] }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{m}");
    let events = g.cal.events();
    assert_eq!(events.len(), 1);
    let e = &events[0];
    assert_eq!(e.calendar, "ravi@xperie.nz");
    assert_eq!(e.event.attendees, vec![ANITA, "rina@xperie.nz"]);
    assert_eq!(e.event.start, at());
    assert_eq!((e.event.end - e.event.start).num_minutes(), 45);
    assert_eq!(e.event.time_zone, "Asia/Kolkata");
    assert_eq!(e.updates_sent, 1);
    assert_eq!(m["meet_url"], e.meet_url.as_str());
    assert_eq!(
        m["copy_text"],
        format!(
            "Hi Anita, confirming our call on Fri 11 Dec at 3:30 pm IST. Join here: {}. — Ravi, Xperienz",
            e.meet_url
        )
    );
    // Someone who is not a sales colleague cannot be added.
    let (status, _) = g
        .book(
            &s,
            json!({ "person_id": anita, "at": at(), "minutes": 30, "team_user_ids": [g.w.artist] }),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn booking_sets_ms_and_the_meeting_time(pool: PgPool) {
    let g = g_harness(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    let s = g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    let (status, _) = g
        .book(&s, json!({ "person_id": anita, "at": at(), "minutes": 30 }))
        .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(g.person_row(anita).await, ("MS".to_string(), Some(at())));
    let lines = g.summaries(anita).await;
    assert!(
        lines.contains(&"New lead → Meeting scheduled".to_string()),
        "{lines:?}"
    );
    assert!(
        lines.contains(&"Meeting booked: Fri 11 Dec, 15:30 IST".to_string()),
        "{lines:?}"
    );
    // The person page lists it.
    let res = g
        .req(
            Method::GET,
            &format!("/api/sales/meetings?person_id={anita}"),
            &s,
            None,
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::OK);
    let list = body_json(res).await;
    assert_eq!(list["meetings"].as_array().unwrap().len(), 1);
    assert_eq!(list["meetings"][0]["mine"], true);
    assert_eq!(list["person_time_zone"], "Asia/Kolkata");
}

/// 17 Dec: the meeting's date is asked once. A lead already in a meeting status (set with its
/// date by the outcome) keeps that status and its remarks when the meeting is booked; only the
/// time follows the booking, so the lead and the calendar never disagree.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn booking_a_lead_in_a_meeting_status_keeps_it_and_moves_its_time(pool: PgPool) {
    let g = g_harness(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    let lead = g.h.session_for(g.w.lead).await;
    let res = g
        .req(
            Method::POST,
            "/api/sales/settings/statuses",
            &lead,
            None,
            Some(
                json!({ "short_code": "DEMO", "label": "Demo booked", "lane": "meeting",
                         "needs_follow_up": false, "quick_button": false, "hidden": false }),
            ),
        )
        .await;
    assert_eq!(
        res.status(),
        StatusCode::CREATED,
        "{}",
        body_json(res).await
    );
    let earlier = at() - chrono::Duration::hours(2);
    sqlx::query(
        "update app.sales_people set status = 'DEMO', lane = 'meeting', meeting_at = $2, \
         meeting_remarks = 'Bring the reel' where id = $1",
    )
    .bind(anita.as_uuid())
    .bind(earlier)
    .execute(&g.h.db.admin)
    .await
    .unwrap();
    let s = g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    let (status, m) = g
        .book(&s, json!({ "person_id": anita, "at": at(), "minutes": 30 }))
        .await;
    assert_eq!(status, StatusCode::CREATED, "{m}");
    assert_eq!(g.person_row(anita).await, ("DEMO".to_string(), Some(at())));
    let remarks: Option<String> =
        sqlx::query_scalar("select meeting_remarks from app.sales_people where id = $1")
            .bind(anita.as_uuid())
            .fetch_one(&g.h.db.admin)
            .await
            .unwrap();
    assert_eq!(remarks.as_deref(), Some("Bring the reel"));
    // The calendar event carries them too.
    assert!(
        g.cal.events()[0]
            .event
            .description
            .contains("Bring the reel")
    );
}

/// Review of 17 Dec (2): a second meeting for a person who already has one coming up with the
/// same rep is refused (409 `already_booked`): no second Google event. Moving it is the way.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_second_upcoming_meeting_is_refused(pool: PgPool) {
    let g = g_harness(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    let s = g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    let (status, _) = g
        .book(&s, json!({ "person_id": anita, "at": at(), "minutes": 30 }))
        .await;
    assert_eq!(status, StatusCode::CREATED);
    let later = at() + chrono::Duration::days(1);
    let (status, b) = g
        .book(
            &s,
            json!({ "person_id": anita, "at": later, "minutes": 30 }),
        )
        .await;
    assert_eq!(
        (status, b["code"].clone()),
        (StatusCode::CONFLICT, json!("already_booked")),
        "{b}"
    );
    assert_eq!(g.cal.events().len(), 1);
    assert_eq!(g.person_row(anita).await, ("MS".to_string(), Some(at())));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_person_in_another_zone_sees_both_times(pool: PgPool) {
    let g = g_harness(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    sqlx::query("update app.sales_people set time_zone = 'Asia/Dubai' where id = $1")
        .bind(anita.as_uuid())
        .execute(&g.h.db.admin)
        .await
        .unwrap();
    let s = g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    let (_, m) = g
        .book(&s, json!({ "person_id": anita, "at": at(), "minutes": 30 }))
        .await;
    let text = m["copy_text"].as_str().unwrap();
    assert!(
        text.contains("Fri 11 Dec at 3:30 pm IST (2 pm your time)"),
        "{text}"
    );
    // The event is at the same instant whatever the zones.
    assert_eq!(g.cal.events()[0].event.start, at());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn moving_updates_the_event_and_the_person(pool: PgPool) {
    let g = g_harness(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    let s = g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    let (_, m) = g
        .book(&s, json!({ "person_id": anita, "at": at(), "minutes": 30 }))
        .await;
    let later = at() + chrono::Duration::hours(1);
    let res = g
        .req(
            Method::PATCH,
            &format!("/api/sales/meetings/{}", m["id"].as_str().unwrap()),
            &s,
            None,
            Some(json!({ "at": later, "minutes": 60 })),
        )
        .await;
    assert_eq!(res.status(), StatusCode::OK);
    let moved = body_json(res).await;
    assert_eq!(moved["minutes"], 60);
    let e = &g.cal.events()[0];
    assert_eq!(e.event.start, later);
    assert_eq!((e.event.end - e.event.start).num_minutes(), 60);
    assert_eq!(e.updates_sent, 2);
    assert_eq!(g.person_row(anita).await, ("MS".to_string(), Some(later)));
    assert!(
        g.summaries(anita)
            .await
            .contains(&"Meeting moved to Fri 11 Dec, 16:30 IST".to_string())
    );
    // Only the rep whose calendar holds it can move it.
    let lead = g.h.session_for(g.w.lead).await;
    let res = g
        .req(
            Method::PATCH,
            &format!("/api/sales/meetings/{}", m["id"].as_str().unwrap()),
            &lead,
            None,
            Some(json!({ "minutes": 30 })),
        )
        .await;
    assert_eq!(res.status(), StatusCode::CONFLICT);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn cancelling_cancels_the_event_and_keeps_the_status(pool: PgPool) {
    let g = g_harness(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    let s = g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    let (_, m) = g
        .book(&s, json!({ "person_id": anita, "at": at(), "minutes": 30 }))
        .await;
    let uri = format!("/api/sales/meetings/{}", m["id"].as_str().unwrap());
    let res = g.req(Method::DELETE, &uri, &s, None, None).await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    let e = &g.cal.events()[0];
    assert!(e.cancelled);
    assert_eq!(g.person_row(anita).await.0, "MS");
    assert!(
        g.summaries(anita)
            .await
            .iter()
            .any(|l| l.starts_with("Meeting cancelled"))
    );
    let res = g
        .req(
            Method::GET,
            &format!("/api/sales/meetings?person_id={anita}"),
            &s,
            None,
            None,
        )
        .await;
    assert_eq!(body_json(res).await["meetings"][0]["state"], "cancelled");
    // Twice is refused.
    let res = g.req(Method::DELETE, &uri, &s, None, None).await;
    assert_eq!(res.status(), StatusCode::CONFLICT);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn not_connected_is_refused_and_nothing_changes(pool: PgPool) {
    let g = g_harness(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    let nomail = g.person(g.w.rep_a, "No Mail", None).await;
    let s = g.h.session_for(g.w.rep_a).await;
    let (status, body) = g
        .book(&s, json!({ "person_id": anita, "at": at(), "minutes": 30 }))
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["code"], "not_connected");
    assert_eq!(g.person_row(anita).await, ("UNKNOWN".to_string(), None));
    assert!(g.cal.events().is_empty());
    assert_eq!(g.count("select count(*) from app.sales_meetings").await, 0);
    // A person with no address: refused, unless booked without inviting them.
    let s = g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    let (status, body) = g
        .book(
            &s,
            json!({ "person_id": nomail, "at": at(), "minutes": 30 }),
        )
        .await;
    assert_eq!(
        (status, body["code"].clone()),
        (StatusCode::CONFLICT, json!("no_email"))
    );
    let (status, _) = g
        .book(
            &s,
            json!({ "person_id": nomail, "at": at(), "minutes": 30, "invite_person": false }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED);
    assert!(g.cal.events()[0].event.attendees.is_empty());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn another_reps_person_is_404(pool: PgPool) {
    let g = g_harness(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    let s = g.connected(g.w.rep_b, "rina@xperie.nz").await;
    let (status, _) = g
        .book(&s, json!({ "person_id": anita, "at": at(), "minutes": 30 }))
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let res = g
        .req(
            Method::GET,
            &format!("/api/sales/meetings?person_id={anita}"),
            &s,
            None,
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
    assert!(g.cal.events().is_empty());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_calendar_403_is_calendar_refused_and_nothing_changes(pool: PgPool) {
    let g = g_harness(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    let s = g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    g.cal.refuse_next(403, "accessNotConfigured");
    let (status, body) = g
        .book(&s, json!({ "person_id": anita, "at": at(), "minutes": 30 }))
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["error"], "calendar_refused");
    assert_eq!(g.person_row(anita).await, ("UNKNOWN".to_string(), None));
    assert!(g.cal.events().is_empty());
    assert_eq!(g.count("select count(*) from app.sales_meetings").await, 0);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_calendar_outage_is_503_google_unavailable(pool: PgPool) {
    let g = g_harness(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    let s = g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    g.cal.refuse_next(500, "backendError");
    let (status, body) = g
        .book(&s, json!({ "person_id": anita, "at": at(), "minutes": 30 }))
        .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(body["error"], "google_unavailable");
    assert!(g.cal.events().is_empty());
}
