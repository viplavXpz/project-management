//! Lane E, Task E3: meetings with a Google Meet link on the rep's own calendar.

use axum::http::{Method, StatusCode};
use chrono::{DateTime, TimeZone, Utc};
use domain::clock::Clock;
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
/// time follows the booking, so the lead and the calendar never disagree. Round 4 (5.1): the
/// stored remarks are the studio's own notes and never go on the client's invitation.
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
    // The client's invitation does not carry them.
    let agenda = g.cal.events()[0]
        .event
        .description
        .clone()
        .unwrap_or_default();
    assert!(!agenda.contains("Bring the reel"), "{agenda}");
}

/// Round 4 (5.1, priv #1, sec #3): Book mails the client only the remarks typed for this
/// booking. A lead's stored "Meeting remarks" (an imported sheet's note) never go on the
/// invitation, in any status, and a booking without remarks keeps them on the lead.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn booking_never_mails_the_stored_remarks_to_the_client(pool: PgPool) {
    let g = g_harness(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    let bob = g
        .person(g.w.rep_a, "Bob Iyer", Some("bob@kestrel.example"))
        .await;
    for p in [anita, bob] {
        sqlx::query(
            "update app.sales_people \
             set meeting_remarks = 'Budget tight, push the cheaper package' where id = $1",
        )
        .bind(p.as_uuid())
        .execute(&g.h.db.admin)
        .await
        .unwrap();
    }
    let s = g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    let (status, m) = g
        .book(
            &s,
            json!({ "person_id": anita, "at": at(), "minutes": 30, "remarks": "  " }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{m}");
    let (status, m) = g
        .book(
            &s,
            json!({ "person_id": bob, "at": at(), "minutes": 30, "remarks": "Walk through the reel" }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{m}");
    let events = g.cal.events();
    let agenda = |i: usize| events[i].event.description.clone().unwrap_or_default();
    assert!(!agenda(0).contains("Budget"), "{}", agenda(0));
    assert!(!agenda(1).contains("Budget"), "{}", agenda(1));
    assert!(agenda(1).contains("Walk through the reel"), "{}", agenda(1));
    let stored = |p: SalesPersonId| {
        sqlx::query_scalar::<_, Option<String>>(
            "select meeting_remarks from app.sales_people where id = $1",
        )
        .bind(p.as_uuid())
        .fetch_one(&g.h.db.admin)
    };
    // Kept on the lead when none were typed; the typed ones become the lead's remarks.
    assert_eq!(
        stored(anita).await.unwrap().as_deref(),
        Some("Budget tight, push the cheaper package")
    );
    assert_eq!(
        stored(bob).await.unwrap().as_deref(),
        Some("Walk through the reel")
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
    // A person with no address: refused (23 Dec: no booking without the client as a guest).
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
    // An older screen's "book without inviting them" is refused too, not booked without them.
    let (status, body) = g
        .book(
            &s,
            json!({ "person_id": nomail, "at": at(), "minutes": 30, "invite_person": false }),
        )
        .await;
    assert_eq!(
        (status, body["error"].clone()),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            json!("client_must_be_invited")
        ),
        "{body}"
    );
    assert!(g.cal.events().is_empty());
    assert_eq!(g.count("select count(*) from app.sales_meetings").await, 0);
    // `invite_person: true` is still taken.
    let (status, _) = g
        .book(
            &s,
            json!({ "person_id": anita, "at": at(), "minutes": 30, "invite_person": true }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(g.cal.events()[0].event.attendees, vec![ANITA]);
}

impl G {
    /// The person's email, whether it bounced, and the fields edited by hand.
    async fn email_row(&self, p: SalesPersonId) -> (Option<String>, bool, Vec<String>) {
        sqlx::query_as(
            "select email::text, email_bounced, hand_edited from app.sales_people where id = $1",
        )
        .bind(p.as_uuid())
        .fetch_one(&self.h.db.admin)
        .await
        .unwrap()
    }
}

/// 23 Dec: with no email on file the booking window asks for one; it is saved to the lead (as an
/// edit by hand) and the client is invited, in one request.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_email_sent_with_the_booking_is_saved_and_invited(pool: PgPool) {
    let g = g_harness(pool).await;
    let nomail = g.person(g.w.rep_a, "Kiran Shah", None).await;
    let s = g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    // Not an address: refused before anything happens.
    let (status, body) = g
        .book(
            &s,
            json!({ "person_id": nomail, "at": at(), "minutes": 30, "email": "kiran at shah" }),
        )
        .await;
    assert_eq!(
        (status, body["error"].clone()),
        (StatusCode::UNPROCESSABLE_ENTITY, json!("invalid_email"))
    );
    assert!(g.cal.events().is_empty());
    let (status, m) = g
        .book(
            &s,
            json!({ "person_id": nomail, "at": at(), "minutes": 30,
                    "team_user_ids": [g.w.rep_b], "email": " Kiran@Shah.Example " }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{m}");
    assert_eq!(
        g.cal.events()[0].event.attendees,
        vec!["kiran@shah.example", "rina@xperie.nz"]
    );
    let (email, bounced, edited) = g.email_row(nomail).await;
    assert_eq!(email.as_deref(), Some("kiran@shah.example"));
    assert!(!bounced);
    assert!(edited.contains(&"email".to_string()), "{edited:?}");
    // The payload names the guests: the client with their address, the organizer, the team.
    assert_eq!(
        m["attendees"],
        json!(["kiran@shah.example", "rina@xperie.nz"])
    );
    assert_eq!(
        m["guests"],
        json!([
            { "name": "Ravi Rep", "email": "ravi@xperie.nz", "role": "organizer" },
            { "name": "Kiran Shah", "email": "kiran@shah.example", "role": "client" },
            { "name": "Rina Rep", "email": "rina@xperie.nz", "role": "team" },
        ])
    );
    // The meetings list has them too, and the lead's address for the booking window.
    let res = g
        .req(
            Method::GET,
            &format!("/api/sales/meetings?person_id={nomail}"),
            &s,
            None,
            None,
        )
        .await;
    let list = body_json(res).await;
    assert_eq!(list["person_name"], "Kiran Shah");
    assert_eq!(list["person_email"], "kiran@shah.example");
    assert_eq!(list["meetings"][0]["guests"], m["guests"]);
}

/// A bounced address counts as missing: the booking asks for another, and a new one clears the
/// bounce. An address that differs from one on file is refused (the window shows the one there).
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_bounced_email_counts_as_missing(pool: PgPool) {
    let g = g_harness(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    let s = g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    let (status, body) = g
        .book(
            &s,
            json!({ "person_id": anita, "at": at(), "minutes": 30, "email": "other@brightleaf.example" }),
        )
        .await;
    assert_eq!(
        (status, body["code"].clone()),
        (StatusCode::CONFLICT, json!("has_email"))
    );
    sqlx::query("update app.sales_people set email_bounced = true where id = $1")
        .bind(anita.as_uuid())
        .execute(&g.h.db.admin)
        .await
        .unwrap();
    let res = g
        .req(
            Method::GET,
            &format!("/api/sales/meetings?person_id={anita}"),
            &s,
            None,
            None,
        )
        .await;
    assert_eq!(body_json(res).await["person_email"], json!(null));
    let (status, body) = g
        .book(&s, json!({ "person_id": anita, "at": at(), "minutes": 30 }))
        .await;
    assert_eq!(
        (status, body["code"].clone()),
        (StatusCode::CONFLICT, json!("no_email"))
    );
    let (status, m) = g
        .book(
            &s,
            json!({ "person_id": anita, "at": at(), "minutes": 30, "email": "anita.rao@brightleaf.example" }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{m}");
    assert_eq!(
        g.cal.events()[0].event.attendees,
        vec!["anita.rao@brightleaf.example"]
    );
    let (email, bounced, _) = g.email_row(anita).await;
    assert_eq!(email.as_deref(), Some("anita.rao@brightleaf.example"));
    assert!(!bounced);
}

/// 23 Dec: moving a meeting invites the client when they were not a guest (booked before the
/// rule, with no email) and now have an address; Google sends them the invitation.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn moving_adds_the_client_once_they_have_an_email(pool: PgPool) {
    let g = g_harness(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    let s = g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    let (_, m) = g
        .book(
            &s,
            json!({ "person_id": anita, "at": at(), "minutes": 30, "team_user_ids": [g.w.rep_b] }),
        )
        .await;
    let id = m["id"].as_str().unwrap().to_string();
    // As an old booking without the client: only the colleague on it, and no email on file.
    sqlx::query("update app.sales_meetings set attendees = '[\"rina@xperie.nz\"]' where id = $1")
        .bind(uuid::Uuid::parse_str(&id).unwrap())
        .execute(&g.h.db.admin)
        .await
        .unwrap();
    sqlx::query("update app.sales_people set email = null where id = $1")
        .bind(anita.as_uuid())
        .execute(&g.h.db.admin)
        .await
        .unwrap();
    let later = at() + chrono::Duration::hours(1);
    let move_to = |when: DateTime<Utc>| {
        let (g, s, id) = (&g, &s, &id);
        async move {
            let res = g
                .req(
                    Method::PATCH,
                    &format!("/api/sales/meetings/{id}"),
                    s,
                    None,
                    Some(json!({ "at": when })),
                )
                .await;
            assert_eq!(res.status(), StatusCode::OK);
            body_json(res).await
        }
    };
    // Still no email: the guests stay as they were.
    let moved = move_to(later).await;
    assert_eq!(moved["attendees"], json!(["rina@xperie.nz"]));
    // The rep adds the address on the lead page; the next move invites the client.
    let res = g
        .req(
            Method::GET,
            &format!("/api/sales/people/{anita}"),
            &s,
            None,
            None,
        )
        .await;
    let updated_at = body_json(res).await["updated_at"].clone();
    let res = g
        .req(
            Method::PATCH,
            &format!("/api/sales/people/{anita}"),
            &s,
            None,
            Some(json!({ "updated_at": updated_at, "email": "anita.new@brightleaf.example" })),
        )
        .await;
    assert_eq!(res.status(), StatusCode::OK, "{}", body_json(res).await);
    let later = later + chrono::Duration::hours(1);
    let moved = move_to(later).await;
    assert_eq!(
        moved["attendees"],
        json!(["anita.new@brightleaf.example", "rina@xperie.nz"])
    );
    assert_eq!(moved["guests"][1]["role"], "client");
    assert_eq!(moved["guests"][1]["email"], "anita.new@brightleaf.example");
    let e = &g.cal.events()[0];
    assert_eq!(
        e.event.attendees,
        vec!["anita.new@brightleaf.example", "rina@xperie.nz"]
    );
    assert_eq!(e.updates_sent, 3);
    // Kept: the list reads the same guests back.
    let stored: serde_json::Value =
        sqlx::query_scalar("select attendees from app.sales_meetings where id = $1")
            .bind(uuid::Uuid::parse_str(&id).unwrap())
            .fetch_one(&g.h.db.admin)
            .await
            .unwrap();
    assert_eq!(stored, moved["attendees"]);
    // A third move adds nobody twice.
    let moved = move_to(later + chrono::Duration::hours(1)).await;
    assert_eq!(moved["attendees"].as_array().unwrap().len(), 2);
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

/// Round 4 (5.5, int #4): a Calendar rate limit sent as a 403 is "busy, try again in a few
/// minutes", never "ask an Admin to switch on Google Calendar"; nothing is left behind.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_calendar_rate_limit_is_busy_and_nothing_changes(pool: PgPool) {
    let g = g_harness(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    let s = g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    for reason in ["rateLimitExceeded", "userRateLimitExceeded"] {
        g.cal.refuse_next(403, reason);
        let (status, body) = g
            .book(&s, json!({ "person_id": anita, "at": at(), "minutes": 30 }))
            .await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
        assert_eq!(body["error"], "calendar_busy");
        assert_eq!(g.count("select count(*) from app.sales_meetings").await, 0);
    }
    assert!(g.cal.events().is_empty());
    assert_eq!(g.person_row(anita).await, ("UNKNOWN".to_string(), None));
    // A plain 429 says the same.
    g.cal.refuse_next(429, "rateLimitExceeded");
    let (_, body) = g
        .book(&s, json!({ "person_id": anita, "at": at(), "minutes": 30 }))
        .await;
    assert_eq!(body["error"], "calendar_busy");
    // Then it books.
    let (status, m) = g
        .book(&s, json!({ "person_id": anita, "at": at(), "minutes": 30 }))
        .await;
    assert_eq!(status, StatusCode::CREATED, "{m}");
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

impl G {
    async fn move_meeting(&self, s: &str, id: &str, when: DateTime<Utc>) -> Value {
        let res = self
            .req(
                Method::PATCH,
                &format!("/api/sales/meetings/{id}"),
                s,
                None,
                Some(json!({ "at": when })),
            )
            .await;
        assert_eq!(res.status(), StatusCode::OK);
        body_json(res).await
    }

    async fn stored_attendees(&self, id: &str) -> Value {
        sqlx::query_scalar("select attendees from app.sales_meetings where id = $1")
            .bind(uuid::Uuid::parse_str(id).unwrap())
            .fetch_one(&self.h.db.admin)
            .await
            .unwrap()
    }

    async fn meeting_list(&self, s: &str, p: SalesPersonId) -> Value {
        let res = self
            .req(
                Method::GET,
                &format!("/api/sales/meetings?person_id={p}"),
                s,
                None,
                None,
            )
            .await;
        body_json(res).await
    }

    async fn set_person(&self, p: SalesPersonId, sql: &str) {
        sqlx::query(&format!("update app.sales_people set {sql} where id = $1"))
            .bind(p.as_uuid())
            .execute(&self.h.db.admin)
            .await
            .unwrap();
    }
}

/// Review of 23 Dec: the bounced address typed again in the booking window is the rep confirming
/// it: the booking goes, the client is invited, and the address is no longer bounced.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_same_bounced_address_typed_in_the_booking_is_confirmed(pool: PgPool) {
    let g = g_harness(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    g.set_person(anita, "email_bounced = true").await;
    let s = g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    let (status, m) = g
        .book(
            &s,
            json!({ "person_id": anita, "at": at(), "minutes": 30, "email": ANITA.to_uppercase() }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{m}");
    assert_eq!(g.cal.events()[0].event.attendees, vec![ANITA]);
    let (email, bounced, _) = g.email_row(anita).await;
    assert_eq!(email.as_deref(), Some(ANITA));
    assert!(!bounced, "confirmed by the rep");
}

/// A lead who opted out of email (or asked not to be contacted): the booking window is told up
/// front, and the booking is refused even with an address typed.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_opted_out_lead_is_flagged_and_cannot_be_booked(pool: PgPool) {
    let g = g_harness(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", None).await;
    let s = g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    assert_eq!(g.meeting_list(&s, anita).await["person_opted_out"], false);
    for flag in ["email_opt_out", "do_not_contact"] {
        g.set_person(
            anita,
            "email_opt_out = false, do_not_contact = false, email = null",
        )
        .await;
        g.set_person(anita, &format!("{flag} = true")).await;
        assert_eq!(
            g.meeting_list(&s, anita).await["person_opted_out"],
            true,
            "{flag}"
        );
        let (status, body) = g
            .book(
                &s,
                json!({ "person_id": anita, "at": at(), "minutes": 30, "email": "anita@x.example" }),
            )
            .await;
        assert_eq!(
            (status, body["code"].clone()),
            (StatusCode::CONFLICT, json!("opted_out")),
            "{flag}"
        );
        // Nothing saved: not the address, not a meeting.
        assert_eq!(g.email_row(anita).await.0, None, "{flag}");
    }
    assert!(g.cal.events().is_empty());
}

/// Moving a meeting after the client's address changed: the old address leaves the guests and the
/// new one is invited; the colleagues stay.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn moving_replaces_the_clients_old_address(pool: PgPool) {
    let g = g_harness(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    let s = g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    let (_, m) = g
        .book(
            &s,
            json!({ "person_id": anita, "at": at(), "minutes": 30, "team_user_ids": [g.w.rep_b] }),
        )
        .await;
    let id = m["id"].as_str().unwrap().to_string();
    assert_eq!(m["attendees"], json!([ANITA, "rina@xperie.nz"]));
    // The old address bounced; the rep typed a new one.
    g.set_person(
        anita,
        "email = 'anita.rao@brightleaf.example', email_bounced = false",
    )
    .await;
    let moved = g
        .move_meeting(&s, &id, at() + chrono::Duration::hours(1))
        .await;
    let want = json!(["anita.rao@brightleaf.example", "rina@xperie.nz"]);
    assert_eq!(moved["attendees"], want);
    assert_eq!(
        g.cal.events()[0].event.attendees,
        vec!["anita.rao@brightleaf.example", "rina@xperie.nz"]
    );
    assert_eq!(g.stored_attendees(&id).await, want);
    // Bounced with no new address: the guests stay as they were.
    g.set_person(anita, "email_bounced = true").await;
    let moved = g
        .move_meeting(&s, &id, at() + chrono::Duration::hours(2))
        .await;
    assert_eq!(moved["attendees"], want);
}

/// With no event on Google's side (none kept, or deleted there), a move keeps the guests as they
/// were: no invitation was sent, so none is claimed.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn moving_without_a_calendar_event_keeps_the_guests(pool: PgPool) {
    let g = g_harness(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    let s = g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    let (_, m) = g
        .book(&s, json!({ "person_id": anita, "at": at(), "minutes": 30 }))
        .await;
    let id = m["id"].as_str().unwrap().to_string();
    let uid = uuid::Uuid::parse_str(&id).unwrap();
    g.set_person(anita, "email = 'anita.new@brightleaf.example'")
        .await;
    for (n, event) in [(1, Some("gone-from-google")), (2, None)] {
        sqlx::query("update app.sales_meetings set calendar_event_id = $2 where id = $1")
            .bind(uid)
            .bind(event)
            .execute(&g.h.db.admin)
            .await
            .unwrap();
        let moved = g
            .move_meeting(&s, &id, at() + chrono::Duration::hours(n))
            .await;
        assert_eq!(moved["attendees"], json!([ANITA]), "{event:?}");
        assert_eq!(g.stored_attendees(&id).await, json!([ANITA]), "{event:?}");
        // The time still moves.
        assert_eq!(
            g.person_row(anita).await.1,
            Some(at() + chrono::Duration::hours(n))
        );
    }
    assert_eq!(
        g.cal.events()[0].updates_sent,
        1,
        "Google was never updated"
    );
}

/// Round 2 (5.5): moving sends Google's update to every guest, the client too. A lead who asked
/// not to be contacted, or not to be emailed, is never sent one: the move is refused
/// (`409 opted_out`) and Google is not asked. Cancelling stays allowed.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn moving_a_meeting_never_emails_a_lead_who_opted_out(pool: PgPool) {
    let g = g_harness(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    let s = g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    let (_, m) = g
        .book(&s, json!({ "person_id": anita, "at": at(), "minutes": 30 }))
        .await;
    let id = m["id"].as_str().unwrap().to_string();
    for flag in ["email_opt_out", "do_not_contact"] {
        g.set_person(anita, "email_opt_out = false, do_not_contact = false")
            .await;
        g.set_person(anita, &format!("{flag} = true")).await;
        let res = g
            .req(
                Method::PATCH,
                &format!("/api/sales/meetings/{id}"),
                &s,
                None,
                Some(json!({ "at": at() + chrono::Duration::hours(1) })),
            )
            .await;
        assert_eq!(res.status(), StatusCode::CONFLICT, "{flag}");
        assert_eq!(body_json(res).await["code"], "opted_out", "{flag}");
        assert_eq!(
            g.cal.events()[0].updates_sent,
            1,
            "{flag}: Google not asked"
        );
        assert_eq!(g.cal.events()[0].event.start, at(), "{flag}");
    }
    let res = g
        .req(
            Method::DELETE,
            &format!("/api/sales/meetings/{id}"),
            &s,
            None,
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
}

/// Round 2 (5.6): the agenda written at booking stays on the invitation when the meeting moves.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn moving_keeps_the_agenda_on_the_invitation(pool: PgPool) {
    let g = g_harness(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    let s = g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    let (status, m) = g
        .book(
            &s,
            json!({ "person_id": anita, "at": at(), "minutes": 30, "remarks": "Walk through the product film plan" }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{m}");
    assert!(
        g.cal.events()[0]
            .event
            .description
            .as_deref()
            .unwrap_or_default()
            .contains("Walk through the product film plan")
    );
    g.move_meeting(
        &s,
        m["id"].as_str().unwrap(),
        at() + chrono::Duration::hours(1),
    )
    .await;
    let e = &g.cal.events()[0];
    assert_eq!(e.updates_sent, 2);
    let agenda = e.event.description.clone().unwrap_or_default();
    assert!(
        agenda.contains("Walk through the product film plan"),
        "{agenda}"
    );
}

/// Round 3 (5.4): the lead's "Remarks" are the studio's own notes. Changed after the booking
/// (any status save with a meeting time writes them), a move never mails them to the client:
/// the change leaves the agenda out, so Google keeps the one sent at booking.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn moving_never_mails_the_current_remarks_to_the_client(pool: PgPool) {
    let g = g_harness(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    let s = g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    let (status, m) = g
        .book(
            &s,
            json!({ "person_id": anita, "at": at(), "minutes": 30, "remarks": "Product film plan" }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{m}");
    g.set_person(
        anita,
        "meeting_remarks = 'Budget is tight, push the cheaper package'",
    )
    .await;
    let moved = g
        .move_meeting(
            &s,
            m["id"].as_str().unwrap(),
            at() + chrono::Duration::hours(1),
        )
        .await;
    assert_eq!(moved["invitation_sent"], true);
    let e = &g.cal.events()[0];
    assert_eq!(e.updates_sent, 2);
    let agenda = e.event.description.clone().unwrap_or_default();
    assert!(!agenda.contains("Budget"), "{agenda}");
    assert!(agenda.contains("Product film plan"), "{agenda}");
}

impl G {
    /// The meeting rows: (state, confirmed).
    async fn meeting_rows(&self) -> Vec<(String, bool)> {
        sqlx::query_as(
            "select state, confirmed_at is not null from app.sales_meetings order by created_at",
        )
        .fetch_all(&self.h.db.admin)
        .await
        .unwrap()
    }

    async fn reminder_rows(&self) -> i64 {
        self.count("select count(*) from app.sales_meeting_reminders")
            .await
    }

    /// The lead page's booked meeting (`meeting_id`).
    async fn booked_meeting(&self, s: &str, p: SalesPersonId) -> Value {
        let res = self
            .req(
                Method::GET,
                &format!("/api/sales/people/{p}"),
                s,
                None,
                None,
            )
            .await;
        assert_eq!(res.status(), StatusCode::OK);
        body_json(res).await["meeting_id"].clone()
    }

    /// Book's pre-check holds the lead; the sweep and the schedule read every meeting.
    async fn sweep_reminders(&self) {
        let now = self.h.clock.now();
        let studio = self.w.studio;
        db::sales::with_system(&self.h.state.db, studio, async |c| {
            db::sales::reminders::sweep(c, studio, now).await?;
            db::sales::reminders::sync_all(c, studio, now).await
        })
        .await
        .unwrap();
    }
}

/// Round 3 (5.2, tc #11): a booking whose answer from Google never came is no meeting. The sweep
/// and the schedule give it no reminders, the lead page shows no booked meeting (so Book is
/// offered), the list says it is not confirmed, and Move is refused. Book again confirms it once:
/// then it is a meeting like any other.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_booking_google_never_confirmed_is_not_a_meeting(pool: PgPool) {
    let g = g_harness(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    let s = g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    g.cal.lose_next_answer();
    let body = json!({ "person_id": anita, "at": at(), "minutes": 30 });
    let (status, out) = g.book(&s, body.clone()).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{out}");
    assert_eq!(g.meeting_rows().await, vec![("booked".to_string(), false)]);
    g.sweep_reminders().await;
    assert_eq!(g.reminder_rows().await, 0, "no reminder for a reservation");
    assert!(g.booked_meeting(&s, anita).await.is_null());
    let list = g.meeting_list(&s, anita).await;
    assert_eq!(list["meetings"][0]["confirmed"], false, "{list}");
    let id = list["meetings"][0]["id"].as_str().unwrap().to_string();
    let res = g
        .req(
            Method::PATCH,
            &format!("/api/sales/meetings/{id}"),
            &s,
            None,
            Some(json!({ "at": at() + chrono::Duration::hours(1) })),
        )
        .await;
    assert_eq!(res.status(), StatusCode::CONFLICT);
    assert_eq!(body_json(res).await["code"], "not_confirmed");
    assert_eq!(g.cal.events()[0].updates_sent, 1, "Google not asked");
    // Book again: confirmed, once.
    let (status, m) = g.book(&s, body).await;
    assert_eq!(status, StatusCode::CREATED, "{m}");
    assert_eq!(m["confirmed"], true);
    assert_eq!(g.meeting_rows().await, vec![("booked".to_string(), true)]);
    assert_eq!(g.booked_meeting(&s, anita).await, json!(id));
}

/// Round 3 (5.2): a reminder that was not sent (its entry on the lead's history is a meeting
/// entry too) never makes Book read a reservation as booked: Book again still takes it up.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_reminders_entry_never_reads_as_a_booking(pool: PgPool) {
    let g = g_harness(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    let s = g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    g.cal.lose_next_answer();
    let body = json!({ "person_id": anita, "at": at(), "minutes": 30 });
    let (status, _) = g.book(&s, body.clone()).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    sqlx::query(
        "insert into app.sales_timeline (studio_id, person_id, at, kind, summary, data, ref_id) \
         select m.studio_id, m.person_id, now(), 'meeting', \
                'Meeting reminder not sent by email (no email)', \
                jsonb_build_object('meeting_id', m.id, 'reminder', true, 'skipped', true), m.id \
         from app.sales_meetings m",
    )
    .execute(&g.h.db.admin)
    .await
    .unwrap();
    let (status, m) = g.book(&s, body).await;
    assert_eq!(status, StatusCode::CREATED, "{m}");
    assert_eq!(g.cal.events().len(), 1);
}

/// Round 3 (5.3): two presses of Book at once make one event and one booking, written once; the
/// second never deletes the first's booking nor cancels the shared event. Round 4 (5.3): the
/// second never takes up the first's reservation while the first is asking Google (it waits:
/// `409 request_in_progress`), so the client gets one invitation and no "Updated invitation".
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn two_presses_of_book_at_once_book_once(pool: PgPool) {
    let g = g_harness(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    let s = g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    let body = json!({ "person_id": anita, "at": at(), "minutes": 30 });
    let ((a, ma), (b, mb)) = tokio::join!(g.book(&s, body.clone()), g.book(&s, body.clone()));
    let codes = [a, b];
    assert!(codes.contains(&StatusCode::CREATED), "{ma} {mb}");
    for (code, out) in [(a, &ma), (b, &mb)] {
        assert!(
            code == StatusCode::CREATED
                || (code == StatusCode::CONFLICT
                    && (out["code"] == "already_booked" || out["code"] == "request_in_progress")),
            "{code} {out}"
        );
    }
    let events = g.cal.events();
    assert_eq!(events.len(), 1, "{events:?}");
    assert!(!events[0].cancelled);
    assert_eq!(events[0].updates_sent, 1, "one invitation, no update");
    assert_eq!(g.meeting_rows().await, vec![("booked".to_string(), true)]);
    let booked = g
        .summaries(anita)
        .await
        .into_iter()
        .filter(|l| l.starts_with("Meeting booked"))
        .count();
    assert_eq!(booked, 1);
}

/// Round 2 (5.9): Google made the event but its answer never came. The booking was reserved first
/// with our own event id, so Book again gets Google's conflict and takes up that event: one event,
/// one invitation, one meeting, and the portal can cancel it.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn booking_again_after_a_lost_answer_never_makes_a_second_event(pool: PgPool) {
    let g = g_harness(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    let s = g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    g.cal.lose_next_answer();
    let body = json!({ "person_id": anita, "at": at(), "minutes": 30 });
    let (status, out) = g.book(&s, body.clone()).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{out}");
    assert_eq!(g.cal.events().len(), 1, "Google made it");
    assert_eq!(g.count("select count(*) from app.sales_meetings").await, 1);
    assert_eq!(g.person_row(anita).await, ("UNKNOWN".to_string(), None));
    let (status, m) = g.book(&s, body).await;
    assert_eq!(status, StatusCode::CREATED, "{m}");
    let events = g.cal.events();
    assert_eq!(events.len(), 1, "no second event: {events:?}");
    assert!(!events[0].cancelled);
    assert_eq!(m["meet_url"], events[0].meet_url.as_str());
    assert_eq!(g.count("select count(*) from app.sales_meetings").await, 1);
    let event_id: Option<String> =
        sqlx::query_scalar("select calendar_event_id from app.sales_meetings")
            .fetch_one(&g.h.db.admin)
            .await
            .unwrap();
    assert_eq!(event_id.as_deref(), Some(events[0].id.as_str()));
    // The same booking pressed again: no "Updated invitation" (round 4, 5.3).
    assert_eq!(events[0].updates_sent, 1, "{events:?}");
    assert_eq!(g.person_row(anita).await, ("MS".to_string(), Some(at())));
    let booked = g
        .summaries(anita)
        .await
        .into_iter()
        .filter(|l| l.starts_with("Meeting booked"))
        .count();
    assert_eq!(booked, 1);
    // A booking that was not made at all (Google refused it) leaves nothing behind.
    let res = g
        .req(
            Method::DELETE,
            &format!("/api/sales/meetings/{}", m["id"].as_str().unwrap()),
            &s,
            None,
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    assert!(g.cal.events()[0].cancelled, "the portal can cancel it");
    g.cal.refuse_next(403, "accessNotConfigured");
    let (status, _) = g
        .book(
            &s,
            json!({ "person_id": anita, "at": at() + chrono::Duration::days(1), "minutes": 30 }),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(
        g.count("select count(*) from app.sales_meetings where state = 'booked'")
            .await,
        0
    );
}

/// Migration 0146's backfill (round 3, 5.2), run again on rows as the release before left them
/// (no `confirmed_at`): a meeting with a Meet link, or with its "Meeting booked" entry, is
/// confirmed; a reservation Google never answered stays unconfirmed. Running it twice changes
/// nothing.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_backfill_confirms_only_meetings_google_confirmed(pool: PgPool) {
    let g = g_harness(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    let bob = g
        .person(g.w.rep_a, "Bob Iyer", Some("bob@kestrel.example"))
        .await;
    let s = g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    let (status, a) = g
        .book(&s, json!({ "person_id": anita, "at": at(), "minutes": 30 }))
        .await;
    assert_eq!(status, StatusCode::CREATED, "{a}");
    g.cal.lose_next_answer();
    let (status, _) = g
        .book(&s, json!({ "person_id": bob, "at": at(), "minutes": 30 }))
        .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    // A cancelled meeting from long ago, with its Meet link and no history entry.
    let old: uuid::Uuid = sqlx::query_scalar(
        "insert into app.sales_meetings (studio_id, person_id, rep_id, at, minutes, meet_url, \
           state, created_at) \
         select studio_id, id, $2, now() - interval '30 days', 30, 'https://meet.google.com/old', \
           'cancelled', now() - interval '40 days' from app.sales_people where id = $1 \
         returning id",
    )
    .bind(anita.as_uuid())
    .bind(g.w.rep_a.as_uuid())
    .fetch_one(&g.h.db.admin)
    .await
    .unwrap();
    // As the release before left them: nothing confirmed, and the booking's Meet link lost (only
    // its "Meeting booked" entry says it was booked).
    sqlx::query("update app.sales_meetings set confirmed_at = null")
        .execute(&g.h.db.admin)
        .await
        .unwrap();
    let a_id = uuid::Uuid::parse_str(a["id"].as_str().unwrap()).unwrap();
    sqlx::query("update app.sales_meetings set meet_url = null where id = $1")
        .bind(a_id)
        .execute(&g.h.db.admin)
        .await
        .unwrap();
    let backfill = include_str!("../../../../db/migrations/0146_meeting_confirmed.sql");
    for _ in 0..2 {
        sqlx::raw_sql(backfill)
            .execute(&g.h.db.admin)
            .await
            .unwrap();
    }
    let confirmed_of = |p: SalesPersonId| {
        sqlx::query_scalar::<_, bool>(
            "select confirmed_at is not null from app.sales_meetings \
             where person_id = $1 and id <> $2",
        )
        .bind(p.as_uuid())
        .bind(old)
        .fetch_one(&g.h.db.admin)
    };
    assert!(
        confirmed_of(anita).await.unwrap(),
        "the booking is confirmed"
    );
    assert!(!confirmed_of(bob).await.unwrap(), "the reservation is not");
    let old_confirmed: bool =
        sqlx::query_scalar("select confirmed_at is not null from app.sales_meetings where id = $1")
            .bind(old)
            .fetch_one(&g.h.db.admin)
            .await
            .unwrap();
    assert!(old_confirmed, "a Meet link means Google confirmed it");
}

impl G {
    /// Run `sql` as the release runs it (it sets its own role), then put the connection back.
    async fn run_release_sql(&self, sql: &str) {
        let mut c = self.h.db.admin.acquire().await.unwrap();
        sqlx::raw_sql(sql).execute(&mut *c).await.unwrap();
        sqlx::raw_sql("reset role; reset lock_timeout")
            .execute(&mut *c)
            .await
            .unwrap();
    }

    async fn confirmed_at(&self, id: uuid::Uuid) -> Option<DateTime<Utc>> {
        sqlx::query_scalar("select confirmed_at from app.sales_meetings where id = $1")
            .bind(id)
            .fetch_one(&self.h.db.admin)
            .await
            .unwrap()
    }
}

const CONFIRM_MEETINGS: &str = include_str!("../../../../../deploy/sql/confirm-meetings.sql");
const BACKFILL_0146: &str = include_str!("../../../../db/migrations/0146_meeting_confirmed.sql");

/// Round 4 (5.2, tc #11): the backfill confirms a meeting at its "Meeting booked" entry's time
/// first, else when it was made; the migration and the release's own copy agree, and a second
/// run changes nothing.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_backfill_takes_the_entrys_time_then_the_creation_time(pool: PgPool) {
    let g = g_harness(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    let bob = g
        .person(g.w.rep_a, "Bob Iyer", Some("bob@kestrel.example"))
        .await;
    let s = g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    let (status, a) = g
        .book(&s, json!({ "person_id": anita, "at": at(), "minutes": 30 }))
        .await;
    assert_eq!(status, StatusCode::CREATED, "{a}");
    let a_id = uuid::Uuid::parse_str(a["id"].as_str().unwrap()).unwrap();
    let entry = Utc.with_ymd_and_hms(2026, 12, 1, 9, 0, 0).unwrap();
    let made = Utc.with_ymd_and_hms(2026, 11, 30, 9, 0, 0).unwrap();
    sqlx::query(
        "update app.sales_timeline set at = $2 where ref_id = $1 and summary like 'Meeting booked%'",
    )
    .bind(a_id)
    .bind(entry)
    .execute(&g.h.db.admin)
    .await
    .unwrap();
    // Bob's meeting: a Meet link, no entry.
    let b_id: uuid::Uuid = sqlx::query_scalar(
        "insert into app.sales_meetings (studio_id, person_id, rep_id, at, minutes, meet_url, \
           calendar_event_id, state, created_at) \
         select studio_id, id, $2, $3, 30, 'https://meet.google.com/bob', 'evbob', 'booked', $4 \
         from app.sales_people where id = $1 returning id",
    )
    .bind(bob.as_uuid())
    .bind(g.w.rep_a.as_uuid())
    .bind(at())
    .bind(made)
    .fetch_one(&g.h.db.admin)
    .await
    .unwrap();
    for (sql, name) in [(BACKFILL_0146, "0146"), (CONFIRM_MEETINGS, "release")] {
        sqlx::query("update app.sales_meetings set confirmed_at = null")
            .execute(&g.h.db.admin)
            .await
            .unwrap();
        g.run_release_sql(sql).await;
        assert_eq!(g.confirmed_at(a_id).await, Some(entry), "{name}");
        assert_eq!(g.confirmed_at(b_id).await, Some(made), "{name}");
        // Again: nothing changes.
        g.run_release_sql(sql).await;
        assert_eq!(g.confirmed_at(a_id).await, Some(entry), "{name}");
        assert_eq!(g.confirmed_at(b_id).await, Some(made), "{name}");
    }
}

/// Round 4 (5.2, tc #2): a rep books during the release, after 0146 and before the new api
/// serves. The release before saves the Meet link and "Meeting booked", but no `confirmed_at`.
/// The release's confirm-meetings.sql confirms it, and the reminders come back.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_meeting_booked_by_the_release_before_is_confirmed_by_the_release(pool: PgPool) {
    let g = g_harness(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    let s = g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    let (status, a) = g
        .book(&s, json!({ "person_id": anita, "at": at(), "minutes": 30 }))
        .await;
    assert_eq!(status, StatusCode::CREATED, "{a}");
    // As the release before left it: its Meet link and "Meeting booked", no confirmation, and
    // (the new release's reminders job dropped them) no reminders.
    sqlx::query("update app.sales_meetings set confirmed_at = null")
        .execute(&g.h.db.admin)
        .await
        .unwrap();
    sqlx::query("delete from app.sales_meeting_reminders")
        .execute(&g.h.db.admin)
        .await
        .unwrap();
    g.sweep_reminders().await;
    assert_eq!(g.reminder_rows().await, 0, "unconfirmed: no reminders");
    assert!(g.booked_meeting(&s, anita).await.is_null());
    g.run_release_sql(CONFIRM_MEETINGS).await;
    assert_eq!(g.meeting_rows().await, vec![("booked".to_string(), true)]);
    g.sweep_reminders().await;
    assert!(g.reminder_rows().await > 0, "its reminders are back");
    assert_eq!(
        g.booked_meeting(&s, anita).await,
        json!(a["id"].as_str().unwrap())
    );
}

/// Round 4 (5.3, data #7, int #3): press 1 holds a reservation past the hold (it is taken for
/// gone) and press 2 takes it up. Press 1's Google call then fails with a 429: it takes back
/// nothing, because the reservation is no longer as it wrote it. Press 2 books it: one event, one
/// meeting, confirmed.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_failed_press_never_takes_back_a_booking_another_press_took_up(pool: PgPool) {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    let g = g_harness(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    let s = g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    let (gate1, gate2) = (
        Arc::new(tokio::sync::Notify::new()),
        Arc::new(tokio::sync::Notify::new()),
    );
    g.cal.hold_creates(vec![gate1.clone(), gate2.clone()]);
    let body = json!({ "person_id": anita, "at": at(), "minutes": 30 });
    let later =
        json!({ "person_id": anita, "at": at() + chrono::Duration::hours(1), "minutes": 30 });
    let first_done = AtomicBool::new(false);
    // Every spin is bounded, so a regression fails the test instead of hanging the suite.
    let wait_for = async |held: u32| {
        tokio::time::timeout(std::time::Duration::from_secs(10), async {
            while g.cal.held_creates() < held {
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("the press reached Google in time");
    };
    let first = async {
        let out = g.book(&s, body.clone()).await;
        first_done.store(true, Ordering::SeqCst);
        out
    };
    let second = async {
        wait_for(1).await;
        // Within the hold, a second press waits for the first.
        let (status, out) = g.book(&s, later.clone()).await;
        assert_eq!(
            (status, out["code"].clone()),
            (StatusCode::CONFLICT, json!("request_in_progress")),
            "{out}"
        );
        // Past it, the first is taken for gone: the second takes the reservation up.
        g.h.clock
            .set(g.h.clock.now() + chrono::Duration::seconds(61));
        let driver = async {
            wait_for(2).await;
            g.cal.refuse_next(429, "rateLimitExceeded");
            gate1.notify_one();
            tokio::time::timeout(std::time::Duration::from_secs(10), async {
                while !first_done.load(Ordering::SeqCst) {
                    tokio::time::sleep(std::time::Duration::from_millis(10)).await;
                }
            })
            .await
            .expect("the first press answered in time");
            gate2.notify_one();
        };
        let (out, ()) = tokio::join!(g.book(&s, later.clone()), driver);
        out
    };
    let ((s1, b1), (s2, b2)) = tokio::join!(first, second);
    assert_eq!(s1, StatusCode::SERVICE_UNAVAILABLE, "{b1}");
    assert_eq!(b1["error"], "calendar_busy");
    assert_eq!(s2, StatusCode::CREATED, "{b2}");
    let events = g.cal.events();
    assert_eq!(events.len(), 1, "{events:?}");
    assert!(!events[0].cancelled);
    assert_eq!(events[0].event.start, at() + chrono::Duration::hours(1));
    assert_eq!(g.meeting_rows().await, vec![("booked".to_string(), true)]);
    assert_eq!(b2["meet_url"], events[0].meet_url.as_str());
}

/// Round 4 (5.3): the same booking pressed again after a lost answer, at a new time, tells the
/// guests the new time once; at the same time it tells nobody.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn booking_again_at_a_new_time_updates_the_invitation_once(pool: PgPool) {
    let g = g_harness(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    let s = g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    g.cal.lose_next_answer();
    let (status, _) = g
        .book(&s, json!({ "person_id": anita, "at": at(), "minutes": 30 }))
        .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    // Pressed again at once: the lost answer let go of the reservation.
    let later = at() + chrono::Duration::hours(2);
    let (status, m) = g
        .book(
            &s,
            json!({ "person_id": anita, "at": later, "minutes": 30 }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{m}");
    let e = &g.cal.events()[0];
    assert_eq!(e.updates_sent, 2, "the new time went to the guests");
    assert_eq!(e.event.start, later);
    assert_eq!(g.person_row(anita).await, ("MS".to_string(), Some(later)));
}

// ---------------------------------------------------------------------------------------------
// Round 5, area 3: Calendar's daily limit; a 401 refreshes once and books.
// ---------------------------------------------------------------------------------------------

/// Round 5 (3.8): Calendar's daily limit for the project is its own refusal ("try again
/// tomorrow"), never "busy, try again in a few minutes"; nothing is left behind, and an Admin is
/// told once. Round 6 (3.4): only `dailyLimitExceeded` is the project's.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_calendar_daily_limit_is_its_own_refusal_and_tells_an_admin(pool: PgPool) {
    let g = g_harness(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    let s = g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    for (status, reason) in [(403, "dailyLimitExceeded"), (429, "dailyLimitExceeded")] {
        g.cal.refuse_next(status, reason);
        let (code, body) = g
            .book(&s, json!({ "person_id": anita, "at": at(), "minutes": 30 }))
            .await;
        assert_eq!(code, StatusCode::SERVICE_UNAVAILABLE, "{body}");
        assert_eq!(body["error"], "calendar_limit", "{reason}");
        assert_eq!(g.count("select count(*) from app.sales_meetings").await, 0);
    }
    assert!(g.cal.events().is_empty());
    assert_eq!(g.person_row(anita).await, ("UNKNOWN".to_string(), None));
    assert_eq!(
        g.count(
            "select count(*) from app.notify_outbox where source = 'alert' \
             and data ->> 'dedupe_key' = 'calendar_limit'"
        )
        .await,
        1,
        "one alert, not one a press"
    );
    // Then it books.
    let (code, m) = g
        .book(&s, json!({ "person_id": anita, "at": at(), "minutes": 30 }))
        .await;
    assert_eq!(code, StatusCode::CREATED, "{m}");
}

/// Round 5 (3.7): Calendar refusing a booking with a `401` refreshes the token once and books
/// (our own event id keeps it to one event); the connection stays connected.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_401_on_book_refreshes_once_and_books(pool: PgPool) {
    let g = g_harness(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    let s = g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    g.cal.refuse_next(401, "authError");
    let (code, m) = g
        .book(&s, json!({ "person_id": anita, "at": at(), "minutes": 30 }))
        .await;
    assert_eq!(code, StatusCode::CREATED, "{m}");
    assert_eq!(g.oauth.refreshes(), 1);
    assert_eq!(g.cal.events().len(), 1);
    let state: String = sqlx::query_scalar("select state from app.sales_google_connections")
        .fetch_one(&g.h.db.admin)
        .await
        .unwrap();
    assert_eq!(state, "connected");
}

// ---------------------------------------------------------------------------------------------
// Round 6, area 3: one rep's Calendar usage limits; a booking spends a due call-back.
// ---------------------------------------------------------------------------------------------

/// Round 6 (3.4): Calendar's `quotaExceeded` is the rep's own account's usage limits, not the
/// project's quota: the rep is told it lifts within a day and a colleague can book; an Admin is
/// told naming the rep, once per rep (a second rep is told too); no project alert.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_reps_calendar_usage_limits_are_theirs_and_name_them(pool: PgPool) {
    let g = g_harness(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    let bina = g
        .person(g.w.rep_b, "Bina Shah", Some("bina@brightleaf.example"))
        .await;
    let ravi = g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    let rina = g.connected(g.w.rep_b, "rina@xperie.nz").await;
    for status in [403, 429] {
        g.cal.refuse_next(status, "quotaExceeded");
        let (code, body) = g
            .book(
                &ravi,
                json!({ "person_id": anita, "at": at(), "minutes": 30 }),
            )
            .await;
        assert_eq!(code, StatusCode::SERVICE_UNAVAILABLE, "{body}");
        assert_eq!(body["error"], "calendar_account_limit", "{body}");
        assert!(
            body["message"]
                .as_str()
                .is_some_and(|m| m.contains("within a day")),
            "{body}"
        );
        assert_eq!(g.count("select count(*) from app.sales_meetings").await, 0);
    }
    assert_eq!(g.person_row(anita).await, ("UNKNOWN".to_string(), None));
    let raised = alerts_of(&g).await;
    assert_eq!(raised.len(), 1, "one alert, not one a press: {raised:?}");
    assert_eq!(raised[0].0, format!("calendar_limit:{}", g.w.rep_a));
    assert!(raised[0].1.contains("Ravi Rep"), "{}", raised[0].1);
    assert!(
        !raised[0].1.contains(ANITA),
        "no lead address: {}",
        raised[0].1
    );
    // Another rep hitting their own limits is told too.
    g.cal.refuse_next(403, "quotaExceeded");
    let (code, _) = g
        .book(
            &rina,
            json!({ "person_id": bina, "at": at(), "minutes": 30 }),
        )
        .await;
    assert_eq!(code, StatusCode::SERVICE_UNAVAILABLE);
    let raised = alerts_of(&g).await;
    assert_eq!(raised.len(), 2, "{raised:?}");
    assert_eq!(raised[1].0, format!("calendar_limit:{}", g.w.rep_b));
    // Then it books.
    let (code, m) = g
        .book(
            &ravi,
            json!({ "person_id": anita, "at": at(), "minutes": 30 }),
        )
        .await;
    assert_eq!(code, StatusCode::CREATED, "{m}");
}

async fn alerts_of(g: &G) -> Vec<(String, String)> {
    sqlx::query_as(
        "select data ->> 'dedupe_key', data ->> 'detail' from app.notify_outbox \
         where source = 'alert' order by created_at, id",
    )
    .fetch_all(&g.h.db.admin)
    .await
    .unwrap()
}

async fn next_action(g: &G, p: SalesPersonId) -> (Option<chrono::NaiveDate>, Option<String>) {
    sqlx::query_as("select follow_up_on, follow_up_action from app.sales_people where id = $1")
        .bind(p.as_uuid())
        .fetch_one(&g.h.db.admin)
        .await
        .unwrap()
}

/// Round 6 (3.8), round 7 (1.1, B22): booking a lead into Meeting scheduled sets its next action
/// to the call after the meeting (the lead's day after it), whatever it was, so a due or overdue
/// call-back never keeps the booked lead at the top of Priority. On a lead already at Meeting
/// scheduled the booking still spends a call due today or earlier, and keeps one ahead.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_booking_sets_the_call_after_the_meeting(pool: PgPool) {
    let g = g_harness(pool).await;
    let s = g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    // The harness's today in India is 1 Dec 2026; every meeting here is on Fri 11 Dec in India.
    let after = chrono::NaiveDate::from_ymd_opt(2026, 12, 12).unwrap();
    let cases = [
        ("Due Today", "CB", "2026-12-01", "call", Some(after)),
        ("Late Lead", "CB", "2026-11-28", "call", Some(after)),
        ("Ahead Lead", "CB", "2026-12-02", "call", Some(after)),
        ("Mail Lead", "CB", "2026-12-01", "email", Some(after)),
        // Already at MS (set by hand with its date): a due call is spent, one ahead stays.
        ("Ms Due", "MS", "2026-11-30", "call", None),
        (
            "Ms Ahead",
            "MS",
            "2026-12-05",
            "call",
            chrono::NaiveDate::from_ymd_opt(2026, 12, 5),
        ),
    ];
    for (i, (name, status, on, action, want)) in cases.into_iter().enumerate() {
        let email = format!("lead{i}@brightleaf.example");
        let p = g.person(g.w.rep_a, name, Some(&email)).await;
        sqlx::query(&format!(
            "update app.sales_people set status = '{status}', \
             lane = case when '{status}' = 'MS' then 'meeting' else 'working' end, \
             meeting_at = case when '{status}' = 'MS' then $2 end, \
             follow_up_on = date '{on}', follow_up_action = '{action}' where id = $1"
        ))
        .bind(p.as_uuid())
        .bind(at())
        .execute(&g.h.db.admin)
        .await
        .unwrap();
        let when = at() + chrono::Duration::hours(i as i64 % 4);
        let (code, m) = g
            .book(&s, json!({ "person_id": p, "at": when, "minutes": 30 }))
            .await;
        assert_eq!(code, StatusCode::CREATED, "{name}: {m}");
        assert_eq!(
            g.person_row(p).await,
            ("MS".to_string(), Some(when)),
            "{name}"
        );
        let (on_after, action_after) = next_action(&g, p).await;
        assert_eq!(on_after, want, "{name}");
        if want.is_some() {
            assert_eq!(action_after.as_deref(), Some("call"), "{name}");
        }
    }
}

/// Round 7 (1.5): the meeting codes in a rep's email read in the lead's zone, as the automatic
/// reminder does, and outside India the time names its zone; an India lead reads as before.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn meeting_codes_in_a_reps_email_read_in_the_leads_zone(pool: PgPool) {
    let g = g_harness(pool).await;
    let s = g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    let lead = g.h.session_for(g.w.lead).await;
    let res = g
        .req(
            Method::PUT,
            "/api/sales/email/templates",
            &lead,
            None,
            Some(json!({ "templates": [{
                "name": "When",
                "subject": "Our meeting",
                "body": "{{meeting_date}}|{{meeting_time}}|{{meeting_day}}"
            }] })),
        )
        .await;
    assert_eq!(res.status(), StatusCode::OK);
    // 09:30 UTC on Mon 21 Dec: 3:00 pm in India, 4:30 am in New York.
    let cases = [
        (
            "New York Lead",
            Some("America/New_York"),
            "Mon 21 Dec|4:30 am EST|Monday, 21 December",
        ),
        ("India Lead", None, "Mon 21 Dec|3:00 pm|Monday, 21 December"),
    ];
    for (i, (name, zone, want)) in cases.into_iter().enumerate() {
        let p = g
            .person(
                g.w.rep_a,
                name,
                Some(&format!("lead{i}@brightleaf.example")),
            )
            .await;
        sqlx::query(
            "update app.sales_people set time_zone = $2, \
             meeting_at = '2026-12-21T09:30:00Z' where id = $1",
        )
        .bind(p.as_uuid())
        .bind(zone)
        .execute(&g.h.db.admin)
        .await
        .unwrap();
        let res = g
            .req(
                Method::GET,
                &format!("/api/sales/email/{p}"),
                &s,
                None,
                None,
            )
            .await;
        assert_eq!(res.status(), StatusCode::OK);
        let v = body_json(res).await;
        let body = v["templates"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["name"] == "When")
            .unwrap()["body"]
            .clone();
        assert_eq!(body, want, "{name}");
    }
}

/// The rep's calls in December, as My numbers counts them.
async fn rep_calls(g: &G) -> i64 {
    db::tx::with_user(&g.h.db.app, g.w.rep_a, async |c| {
        sqlx::query_scalar(
            "select count(*) from app.sales_rep_calls($1, $2, '2026-11-01', '2026-12-31')",
        )
        .bind(g.w.studio.as_uuid())
        .bind(g.w.rep_a.as_uuid())
        .fetch_one(c)
        .await
    })
    .await
    .unwrap()
}

/// Whether the lead's latest status entry is marked as no call.
async fn status_entry_no_call(g: &G, p: SalesPersonId) -> bool {
    sqlx::query_scalar(
        "select data ? 'no_call' from app.sales_timeline where person_id = $1 and kind = 'status' \
         order by at desc, created_at desc limit 1",
    )
    .bind(p.as_uuid())
    .fetch_one(&g.h.db.admin)
    .await
    .unwrap()
}

/// Round 7 (1.7): a booking with no call behind it writes a status entry My numbers does not
/// count as an answered call logged by hand; a booking straight after a call leaves that call
/// as the one count.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_booking_with_no_call_is_no_call_in_my_numbers(pool: PgPool) {
    let g = g_harness(pool).await;
    let s = g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    assert_eq!(rep_calls(&g).await, 0);
    let (code, m) = g
        .book(&s, json!({ "person_id": anita, "at": at(), "minutes": 30 }))
        .await;
    assert_eq!(code, StatusCode::CREATED, "{m}");
    assert!(status_entry_no_call(&g, anita).await);
    assert_eq!(rep_calls(&g).await, 0, "no call, no count");
    // Booked ten minutes after a call: the call is the one count, and the entry is about it.
    let bina = g
        .person(g.w.rep_a, "Bina Shah", Some("bina@brightleaf.example"))
        .await;
    let mut c = g.h.db.admin.acquire().await.unwrap();
    db::sales::testing::call(
        &mut c,
        bina,
        g.w.rep_a,
        "answered",
        g.h.clock.now() - chrono::Duration::minutes(10),
    )
    .await
    .unwrap();
    drop(c);
    let (code, m) = g
        .book(
            &s,
            json!({ "person_id": bina, "at": at() + chrono::Duration::hours(2), "minutes": 30 }),
        )
        .await;
    assert_eq!(code, StatusCode::CREATED, "{m}");
    assert!(!status_entry_no_call(&g, bina).await);
    assert_eq!(rep_calls(&g).await, 1);
}

impl G {
    /// Log outcome on the lead page (`POST /api/sales/people/{id}/status`), as the rep.
    async fn log_outcome(
        &self,
        session: &str,
        p: SalesPersonId,
        body: Value,
    ) -> (StatusCode, Value) {
        let res = self
            .req(
                Method::POST,
                &format!("/api/sales/people/{p}/status"),
                session,
                None,
                Some(body),
            )
            .await;
        let status = res.status();
        (status, body_json(res).await)
    }

    /// The names in one section of the rep's Today ("due" is Priority); none when it is absent.
    async fn today_names(&self, session: &str, key: &str) -> Vec<String> {
        let res = self
            .req(Method::GET, "/api/sales/today", session, None, None)
            .await;
        assert_eq!(res.status(), StatusCode::OK);
        let body = body_json(res).await;
        body["sections"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|s| s["key"] == key)
            .flat_map(|s| s["items"].as_array().unwrap().clone())
            .map(|i| i["name"].as_str().unwrap().to_string())
            .collect()
    }

    async fn set_lead(&self, p: SalesPersonId, set: &str) {
        sqlx::query(&format!("update app.sales_people set {set} where id = $1"))
            .bind(p.as_uuid())
            .execute(&self.h.db.admin)
            .await
            .unwrap();
    }
}

fn dec(d: u32) -> chrono::NaiveDate {
    chrono::NaiveDate::from_ymd_opt(2026, 12, d).unwrap()
}

/// Round 7 (1.1, B22): a lead at Call back with an overdue call, moved to Meeting scheduled from
/// Log outcome (the only way with no calendar connected), gets the call after the meeting as its
/// next action: it is not in Priority until the day after the meeting, then it is.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn ms_from_log_outcome_waits_for_the_day_after_the_meeting(pool: PgPool) {
    let g = g_harness(pool).await;
    let s = g.h.session_for(g.w.rep_a).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    // The harness's today in India is 1 Dec 2026: a call-back due on 28 Nov is 3 days late.
    g.set_lead(
        anita,
        "status = 'CB', follow_up_on = '2026-11-28', follow_up_action = 'call'",
    )
    .await;
    assert!(
        g.today_names(&s, "due")
            .await
            .contains(&"Anita Rao".to_string())
    );
    let (code, body) = g
        .log_outcome(
            &s,
            anita,
            json!({ "code": "MS", "meeting_at": at(), "log_outcome": true }),
        )
        .await;
    assert!(code.is_success(), "{body}");
    assert_eq!(g.person_row(anita).await, ("MS".to_string(), Some(at())));
    // The meeting is on Fri 11 Dec in India: the call to log how it went is on Sat 12 Dec.
    assert_eq!(
        next_action(&g, anita).await,
        (Some(dec(12)), Some("call".to_string()))
    );
    assert!(
        !g.today_names(&s, "due")
            .await
            .contains(&"Anita Rao".to_string())
    );
    // From the day after the meeting it is in Priority (Mon 14 Dec, a working day).
    g.h.clock
        .set(Utc.with_ymd_and_hms(2026, 12, 14, 5, 0, 0).unwrap());
    assert!(
        g.today_names(&s, "due")
            .await
            .contains(&"Anita Rao".to_string())
    );
}

/// Round 7 (1.1): a next action the rep keeps survives the move to Meeting scheduled only when it
/// is after today and before the meeting; a re-save at Meeting scheduled changes nothing.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_kept_next_action_before_the_meeting_survives_the_move_to_ms(pool: PgPool) {
    let g = g_harness(pool).await;
    let s = g.h.session_for(g.w.rep_a).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    g.set_lead(
        anita,
        "status = 'CB', follow_up_on = '2026-12-05', follow_up_action = 'email'",
    )
    .await;
    let (code, body) = g
        .log_outcome(
            &s,
            anita,
            json!({ "code": "MS", "meeting_at": at(), "keep_next_action": true, "log_outcome": true }),
        )
        .await;
    assert!(code.is_success(), "{body}");
    assert_eq!(
        next_action(&g, anita).await,
        (Some(dec(5)), Some("email".to_string()))
    );
    // Saved again at MS (another remark, the same meeting): nothing moves.
    let (code, body) = g
        .log_outcome(&s, anita, json!({ "code": "MS", "meeting_at": at() }))
        .await;
    assert!(code.is_success(), "{body}");
    assert_eq!(
        next_action(&g, anita).await,
        (Some(dec(5)), Some("email".to_string()))
    );
}

/// Round 7 (1.1): an answered call to a status with no follow-up (Find other KDM, Discovery call
/// done with no closer) spends a call that was due yesterday: that call was this one.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_answered_outcome_with_no_follow_up_spends_the_due_call(pool: PgPool) {
    let g = g_harness(pool).await;
    let s = g.h.session_for(g.w.rep_a).await;
    for (i, code) in ["FOK", "DC"].into_iter().enumerate() {
        let p = g
            .person(
                g.w.rep_a,
                &format!("Lead {code}"),
                Some(&format!("l{i}@brightleaf.example")),
            )
            .await;
        g.set_lead(
            p,
            "status = 'CB', follow_up_on = '2026-11-30', follow_up_action = 'call'",
        )
        .await;
        let (status, body) = g
            .log_outcome(&s, p, json!({ "code": code, "log_outcome": true }))
            .await;
        assert!(status.is_success(), "{code}: {body}");
        assert_eq!(next_action(&g, p).await, (None, None), "{code}");
    }
    // A call still ahead is kept.
    let p = g
        .person(g.w.rep_a, "Lead Ahead", Some("ahead@brightleaf.example"))
        .await;
    g.set_lead(
        p,
        "status = 'FP', follow_up_on = '2026-12-04', follow_up_action = 'call'",
    )
    .await;
    let (status, body) = g
        .log_outcome(&s, p, json!({ "code": "FOK", "log_outcome": true }))
        .await;
    assert!(status.is_success(), "{body}");
    assert_eq!(
        next_action(&g, p).await,
        (Some(dec(4)), Some("call".to_string()))
    );
}

/// Round 7 (1.2, B22): with a meeting booked for 15:30, Meeting scheduled saved again with a
/// retyped "03:30" (or with no time) keeps the booked time; a move after an old mismatch still
/// reaches the lead; `{{meeting_time}}` reads the booking.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_lead_follows_its_booked_meeting(pool: PgPool) {
    let g = g_harness(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    let s = g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    let (code, m) = g
        .book(&s, json!({ "person_id": anita, "at": at(), "minutes": 30 }))
        .await;
    assert_eq!(code, StatusCode::CREATED, "{m}");
    // 03:30 the same day in India, typed for 15:30.
    let slip = at() - chrono::Duration::hours(12);
    let (code, body) = g
        .log_outcome(
            &s,
            anita,
            json!({ "code": "MS", "meeting_at": slip, "log_outcome": true }),
        )
        .await;
    assert!(code.is_success(), "{body}");
    assert_eq!(
        g.person_row(anita).await.1,
        Some(at()),
        "the booked time stays"
    );
    let (code, body) = g.log_outcome(&s, anita, json!({ "code": "MS" })).await;
    assert!(code.is_success(), "no time needed with a booking: {body}");
    assert_eq!(g.person_row(anita).await.1, Some(at()));

    // As the live rows were before round 7: the lead's time differs from its booking.
    g.set_lead(anita, &format!("meeting_at = '{}'", slip.to_rfc3339()))
        .await;
    // The email codes read the booking, not the lead's own time.
    let lead = g.h.session_for(g.w.lead).await;
    let res = g
        .req(
            Method::PUT,
            "/api/sales/email/templates",
            &lead,
            None,
            Some(
                json!({ "templates": [{ "name": "When", "subject": "Our meeting",
                                         "body": "{{meeting_date}} {{meeting_time}}" }] }),
            ),
        )
        .await;
    assert_eq!(res.status(), StatusCode::OK);
    let res = g
        .req(
            Method::GET,
            &format!("/api/sales/email/{anita}"),
            &s,
            None,
            None,
        )
        .await;
    let v = body_json(res).await;
    let body = v["templates"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "When")
        .unwrap()["body"]
        .clone();
    assert_eq!(body, "Fri 11 Dec 3:30 pm");
    // A move still syncs the lead (it matched on equal times before).
    let later = at() + chrono::Duration::hours(1);
    let res = g
        .req(
            Method::PATCH,
            &format!("/api/sales/meetings/{}", m["id"].as_str().unwrap()),
            &s,
            None,
            Some(json!({ "at": later })),
        )
        .await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(g.person_row(anita).await.1, Some(later));
}

/// Round 7 (1.1): moving a booked meeting to another day carries the call that logs how it went.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn moving_the_meeting_moves_the_call_after_it(pool: PgPool) {
    let g = g_harness(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    let s = g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    let (code, m) = g
        .book(&s, json!({ "person_id": anita, "at": at(), "minutes": 30 }))
        .await;
    assert_eq!(code, StatusCode::CREATED, "{m}");
    assert_eq!(
        next_action(&g, anita).await,
        (Some(dec(12)), Some("call".to_string()))
    );
    let res = g
        .req(
            Method::PATCH,
            &format!("/api/sales/meetings/{}", m["id"].as_str().unwrap()),
            &s,
            None,
            Some(json!({ "at": at() + chrono::Duration::days(3) })),
        )
        .await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(
        next_action(&g, anita).await,
        (Some(dec(15)), Some("call".to_string()))
    );
}

const CLEANUP_0149: &str =
    include_str!("../../../../db/migrations/0149_meeting_scheduled_cleanup.sql");
const MEETING_SCHEDULED: &str = include_str!("../../../../../deploy/sql/meeting-scheduled.sql");

impl G {
    /// Run a clean-up file on one connection and read what it said (`xp.meeting_scheduled`).
    async fn cleanup_said(&self, sql: &str) -> String {
        let mut c = self.h.db.admin.acquire().await.unwrap();
        sqlx::raw_sql(sql).execute(&mut *c).await.unwrap();
        let said: String = sqlx::query_scalar("select current_setting('xp.meeting_scheduled')")
            .fetch_one(&mut *c)
            .await
            .unwrap();
        sqlx::raw_sql("reset role; reset lock_timeout")
            .execute(&mut *c)
            .await
            .unwrap();
        said
    }
}

/// The text between the "body" lines of `sql`.
fn cleanup_body(sql: &str) -> &str {
    let start = sql.find("-- body: start").expect("a body start");
    let end = sql.find("-- body: end").expect("a body end");
    &sql[start..end]
}

/// Round 7 (1.4): the release's copy runs the migration's own clean-up, word for word.
#[test]
fn the_release_copy_of_0149_is_the_migrations_own() {
    assert_eq!(cleanup_body(MEETING_SCHEDULED), cleanup_body(CLEANUP_0149));
}

/// Round 7 (1.4, B22): migration 0149 on rows written before it. (a) a lead whose time differs
/// from its booking takes the booking's; (b) a lead whose overdue next action dates from before
/// its move to MS gets the call after the meeting; a lead whose meeting has passed, and a night-
/// time meeting with no booking, are left alone. A second run (the release's own copy) changes
/// nothing. The database's own clock is used here: 0149 reads `now()`.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_0149_cleanup_fixes_live_meeting_scheduled_rows_once(pool: PgPool) {
    let g = g_harness(pool).await;
    let db = &g.h.db.admin;
    let (a, b, passed, night) = (
        g.person(g.w.rep_a, "Lead Booked", Some("a@brightleaf.example"))
            .await,
        g.person(g.w.rep_a, "Lead Overdue", Some("b@brightleaf.example"))
            .await,
        g.person(g.w.rep_a, "Lead Passed", Some("c@brightleaf.example"))
            .await,
        g.person(g.w.rep_a, "Lead Night", Some("d@brightleaf.example"))
            .await,
    );
    // India's day now, and a 15:30 India meeting ten days on.
    let ten = "((now() at time zone 'Asia/Kolkata')::date + 10 + time '15:30') at time zone 'Asia/Kolkata'";
    let today = "(now() at time zone 'Asia/Kolkata')::date";
    // (a) Booked for 15:30, the lead says 03:30 (an AM/PM slip).
    g.set_lead(
        a,
        &format!(
            "status = 'MS', lane = 'meeting', meeting_at = {ten} - interval '12 hours', \
                  follow_up_on = {today} + 11, follow_up_action = 'call'"
        ),
    )
    .await;
    sqlx::query(&format!(
        "insert into app.sales_meetings (studio_id, person_id, rep_id, at, minutes, created_at, \
           confirmed_at) select studio_id, id, $2, {ten}, 30, now(), now() \
         from app.sales_people where id = $1"
    ))
    .bind(a.as_uuid())
    .bind(g.w.rep_a.as_uuid())
    .execute(db)
    .await
    .unwrap();
    // (b) Moved to MS yesterday with its call-back of three days ago left on it.
    g.set_lead(
        b,
        &format!(
            "status = 'MS', lane = 'meeting', meeting_at = {ten}, \
                  follow_up_on = {today} - 3, follow_up_action = 'call', waiting_for = 'Budget'"
        ),
    )
    .await;
    // Passed: the meeting was two days ago (at 15:30 on the lead's clock, so the night count
    // never depends on when the test runs) and its next action is due (log how it went).
    g.set_lead(
        passed,
        &format!(
            "status = 'MS', lane = 'meeting', \
                  meeting_at = ({today} - 2 + time '15:30') at time zone 'Asia/Kolkata', \
                  follow_up_on = {today} - 3, follow_up_action = 'call'"
        ),
    )
    .await;
    // Night: no booking, at 03:00 on the lead's clock, its next action ahead.
    g.set_lead(
        night,
        &format!(
            "status = 'MS', lane = 'meeting', \
                  meeting_at = ({today} + 5 + time '03:00') at time zone 'Asia/Kolkata', \
                  follow_up_on = {today} + 6, follow_up_action = 'call'"
        ),
    )
    .await;
    for p in [b, passed] {
        sqlx::query(
            "insert into app.sales_timeline (studio_id, person_id, at, actor_id, kind, summary, data) \
             select studio_id, id, now() - interval '1 day', null, 'status', \
               'Call back → Meeting scheduled', '{\"from\": \"CB\", \"to\": \"MS\"}' \
             from app.sales_people where id = $1",
        )
        .bind(p.as_uuid())
        .execute(db)
        .await
        .unwrap();
    }
    let state = |p: SalesPersonId| {
        sqlx::query_as::<
            _,
            (
                Option<DateTime<Utc>>,
                Option<chrono::NaiveDate>,
                Option<String>,
                Option<String>,
            ),
        >(
            "select meeting_at, follow_up_on, follow_up_action, waiting_for \
             from app.sales_people where id = $1",
        )
        .bind(p.as_uuid())
        .fetch_one(db)
    };
    let (passed_before, night_before) = (state(passed).await.unwrap(), state(night).await.unwrap());
    assert_eq!(
        g.cleanup_said(CLEANUP_0149).await,
        "1 meeting times set from the booking, 1 next actions moved after the meeting, \
         1 night-time meetings with no booking to check by hand"
    );
    // (a) The booking's time, and one entry for it.
    let booked: DateTime<Utc> = sqlx::query_scalar(&format!("select {ten}"))
        .fetch_one(db)
        .await
        .unwrap();
    assert_eq!(state(a).await.unwrap().0, Some(booked));
    // (b) The call on the day after the meeting, nothing waited for.
    let after: chrono::NaiveDate = sqlx::query_scalar(&format!("select {today} + 11"))
        .fetch_one(db)
        .await
        .unwrap();
    assert_eq!(
        state(b).await.unwrap(),
        (Some(booked), Some(after), Some("call".to_string()), None)
    );
    // Left alone.
    assert_eq!(state(passed).await.unwrap(), passed_before);
    assert_eq!(state(night).await.unwrap(), night_before);
    let rules: Vec<(uuid::Uuid, String, String)> = sqlx::query_as(
        "select person_id, kind, data ->> 'rule' from app.sales_timeline \
         where data ? 'rule' order by kind",
    )
    .fetch_all(db)
    .await
    .unwrap();
    assert_eq!(
        rules,
        vec![
            (
                a.as_uuid(),
                "meeting".to_string(),
                "meeting_time_from_booking".to_string()
            ),
            (
                b.as_uuid(),
                "next_action".to_string(),
                "ms_next_action".to_string()
            ),
        ]
    );
    // The release's copy runs it again: nothing to change, and the calendar is untouched.
    assert_eq!(
        g.cleanup_said(MEETING_SCHEDULED).await,
        "0 meeting times set from the booking, 0 next actions moved after the meeting, \
         1 night-time meetings with no booking to check by hand"
    );
    assert_eq!(
        g.count("select count(*) from app.sales_timeline where data ? 'rule'")
            .await,
        2
    );
    assert_eq!(g.count("select count(*) from app.sales_meetings").await, 1);
    assert!(g.cal.events().is_empty(), "no calendar call");
}

const MS_OVERDUE: &str = include_str!("../../../../../deploy/sql/ms-overdue-next-actions.sql");

impl G {
    /// Run deploy/sql/ms-overdue-next-actions.sql on one connection and read its last line.
    async fn ms_overdue_said(&self) -> String {
        let mut c = self.h.db.admin.acquire().await.unwrap();
        sqlx::raw_sql(MS_OVERDUE).execute(&mut *c).await.unwrap();
        let said: String = sqlx::query_scalar("select current_setting('xp.ms_overdue')")
            .fetch_one(&mut *c)
            .await
            .unwrap();
        sqlx::raw_sql("reset role; reset lock_timeout")
            .execute(&mut *c)
            .await
            .unwrap();
        said
    }
}

/// 28 Dec: the overdue next actions 0149 skipped. The live case: a booking ahead, Mail brochure
/// with a next action two days on, then moved to MS the day before by the old api, which kept it.
/// The next action is dated after the move's day (0149 leaves it), and it is due: it becomes the
/// call after the meeting. A next action the rep set after the move, and a passed meeting, are
/// left alone. A second run changes nothing. Every time is pinned to an hour on the lead's clock
/// (India), so nothing depends on when the test runs; the database's clock is the file's.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_ms_overdue_fix_moves_next_actions_set_before_the_move_once(pool: PgPool) {
    let g = g_harness(pool).await;
    let db = &g.h.db.admin;
    let (live, later, passed) = (
        g.person(g.w.rep_a, "Lead Live", Some("a@brightleaf.example"))
            .await,
        g.person(g.w.rep_a, "Lead Later", Some("b@brightleaf.example"))
            .await,
        g.person(g.w.rep_a, "Lead Passed", Some("c@brightleaf.example"))
            .await,
    );
    let today = "(now() at time zone 'Asia/Kolkata')::date";
    let at = |day: &str, time: &str| {
        format!("(({today} {day}) + time '{time}') at time zone 'Asia/Kolkata'")
    };
    let ten = at("+ 10", "15:30");
    let gone = at("- 2", "15:30");
    // Each lead's next action is today's (due, and dated after a move yesterday or before).
    for (p, meeting) in [(live, &ten), (later, &ten), (passed, &gone)] {
        g.set_lead(
            p,
            &format!(
                "status = 'MS', lane = 'meeting', meeting_at = {meeting}, \
                 follow_up_on = {today}, follow_up_time = '11:00', follow_up_action = 'call', \
                 waiting_for = 'Brochure reply'"
            ),
        )
        .await;
        sqlx::query(&format!(
            "insert into app.sales_meetings (studio_id, person_id, rep_id, at, minutes, \
               created_at, confirmed_at) \
             select studio_id, id, $2, {meeting}, 30, {c}, {c} \
             from app.sales_people where id = $1",
            c = at("- 4", "10:00")
        ))
        .bind(p.as_uuid())
        .bind(g.w.rep_a.as_uuid())
        .execute(db)
        .await
        .unwrap();
    }
    let rep = g.w.rep_a.as_uuid();
    let entry = |p: SalesPersonId, when: String, kind: &'static str, data: String| {
        let sql = format!(
            "insert into app.sales_timeline (studio_id, person_id, at, actor_id, kind, summary, \
               data) \
             select studio_id, id, {when}, $2, '{kind}', 'Seeded', {data} \
             from app.sales_people where id = $1"
        );
        async move {
            sqlx::query(&sql)
                .bind(p.as_uuid())
                .bind(rep)
                .execute(db)
                .await
                .unwrap();
        }
    };
    let status = |from: &str, to: &str| {
        format!(
            "jsonb_build_object('from', '{from}', 'to', '{to}', 'follow_up_on', {today}, \
             'follow_up_action', 'call')"
        )
    };
    // Live: Mail brochure two days ago with today's next action; a call moved it to MS yesterday
    // and kept it.
    entry(live, at("- 2", "11:00"), "status", status("CB", "MB")).await;
    entry(live, at("- 1", "11:00"), "call", status("MB", "MS")).await;
    // Later: moved yesterday, then the rep set today's next action an hour after the move.
    entry(later, at("- 2", "11:00"), "status", status("CB", "MB")).await;
    entry(later, at("- 1", "11:00"), "call", status("MB", "MS")).await;
    entry(
        later,
        at("- 1", "12:00"),
        "next_action",
        format!(
            "jsonb_build_object('to', jsonb_build_object('on', {today}, 'time', '11:00', \
             'action', 'call', 'waiting_for', 'Brochure reply'))"
        ),
    )
    .await;
    // Passed: moved before its meeting two days ago, the next action set before the move.
    entry(passed, at("- 4", "11:00"), "status", status("CB", "MB")).await;
    entry(passed, at("- 3", "11:00"), "call", status("MB", "MS")).await;
    let state = |p: SalesPersonId| {
        sqlx::query_as::<
            _,
            (
                Option<chrono::NaiveDate>,
                Option<chrono::NaiveTime>,
                Option<String>,
                Option<String>,
            ),
        >(
            "select follow_up_on, follow_up_time, follow_up_action, waiting_for \
             from app.sales_people where id = $1",
        )
        .bind(p.as_uuid())
        .fetch_one(db)
    };
    let (later_before, passed_before) = (state(later).await.unwrap(), state(passed).await.unwrap());
    // 0149's clean-up skips all three (the live one is dated a day after its move).
    assert_eq!(
        g.cleanup_said(MEETING_SCHEDULED).await,
        "0 meeting times set from the booking, 0 next actions moved after the meeting, \
         0 night-time meetings with no booking to check by hand"
    );
    assert_eq!(
        g.ms_overdue_said().await,
        "1 overdue next actions moved after the meeting"
    );
    let (today_d, after): (chrono::NaiveDate, chrono::NaiveDate) =
        sqlx::query_as(&format!("select {today}, {today} + 11"))
            .fetch_one(db)
            .await
            .unwrap();
    assert_eq!(
        state(live).await.unwrap(),
        (Some(after), None, Some("call".to_string()), None)
    );
    assert_eq!(state(later).await.unwrap(), later_before);
    assert_eq!(state(passed).await.unwrap(), passed_before);
    let rules: Vec<(uuid::Uuid, String, Option<uuid::Uuid>, Value)> = sqlx::query_as(
        "select person_id, kind, actor_id, data from app.sales_timeline where data ? 'rule'",
    )
    .fetch_all(db)
    .await
    .unwrap();
    assert_eq!(rules.len(), 1, "{rules:?}");
    let (p, kind, actor, data) = &rules[0];
    assert_eq!(
        (*p, kind.as_str(), *actor),
        (live.as_uuid(), "next_action", None)
    );
    assert_eq!(data["rule"], "ms_overdue_next_action");
    assert_eq!(data["reason"], "ms_overdue_next_action");
    assert_eq!(data["no_call"], true);
    assert_eq!(data["follow_up_on"], json!(after));
    assert_eq!(data["was_follow_up_on"], json!(today_d));
    // A second run: nothing to change.
    assert_eq!(
        g.ms_overdue_said().await,
        "0 overdue next actions moved after the meeting"
    );
    assert_eq!(
        g.count("select count(*) from app.sales_timeline where data ? 'rule'")
            .await,
        1
    );
    assert_eq!(g.count("select count(*) from app.sales_meetings").await, 3);
    assert!(g.cal.events().is_empty(), "no calendar call");
}

// ---------------------------------------------------------------------------------------------
// The owner's invite (27 Dec): its title, the guests shown, extra guests and the client's email
// corrected in the window.
// ---------------------------------------------------------------------------------------------

impl G {
    async fn patch_meeting(&self, s: &str, id: &str, body: Value) -> (StatusCode, Value) {
        let res = self
            .req(
                Method::PATCH,
                &format!("/api/sales/meetings/{id}"),
                s,
                None,
                Some(body),
            )
            .await;
        (res.status(), body_json(res).await)
    }

    async fn set_company_name(&self, p: SalesPersonId, name: &str) {
        sqlx::query(
            "update app.companies set name = $2 \
             where id = (select company_id from app.sales_people where id = $1)",
        )
        .bind(p.as_uuid())
        .bind(name)
        .execute(&self.h.db.admin)
        .await
        .unwrap();
    }
}

/// The title is `Xplorazzi - {Company} | {KDM} ({Designation})` on create, on Book again after a
/// lost answer, and on every move; the description stays as it was.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_invite_is_titled_for_the_company_and_the_kdm(pool: PgPool) {
    let g = g_harness(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    g.set_person(anita, "job_title = 'Head of Marketing'").await;
    g.set_company_name(anita, "Brightleaf").await;
    let s = g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    let (status, m) = g
        .book(&s, json!({ "person_id": anita, "at": at(), "minutes": 30 }))
        .await;
    assert_eq!(status, StatusCode::CREATED, "{m}");
    let e = &g.cal.events()[0];
    assert_eq!(
        e.event.summary,
        "Xplorazzi - Brightleaf | Anita Rao (Head of Marketing)"
    );
    assert_eq!(
        e.event.description.as_deref(),
        Some("Call with Anita Rao, Brightleaf.\nBooked by Ravi Rep (ravi@xperie.nz)")
    );
    let id = m["id"].as_str().unwrap().to_string();
    // No designation: no brackets, on the next move.
    g.set_person(anita, "job_title = '  '").await;
    g.move_meeting(&s, &id, at() + chrono::Duration::hours(1))
        .await;
    let e = &g.cal.events()[0];
    assert_eq!(e.event.summary, "Xplorazzi - Brightleaf | Anita Rao");
    assert_eq!(
        e.event.description.as_deref(),
        Some("Call with Anita Rao, Brightleaf.\nBooked by Ravi Rep (ravi@xperie.nz)"),
        "the agenda stays"
    );
    // No company: the KDM first.
    g.set_person(anita, "job_title = 'CMO', company_id = null")
        .await;
    g.move_meeting(&s, &id, at() + chrono::Duration::hours(2))
        .await;
    assert_eq!(
        g.cal.events()[0].event.summary,
        "Xplorazzi - Anita Rao (CMO)"
    );
    g.set_person(anita, "job_title = null").await;
    g.move_meeting(&s, &id, at() + chrono::Duration::hours(3))
        .await;
    assert_eq!(g.cal.events()[0].event.summary, "Xplorazzi - Anita Rao");
}

/// Book again after Google's answer was lost carries the same title.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn booking_again_keeps_the_invite_title(pool: PgPool) {
    let g = g_harness(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    g.set_person(anita, "job_title = 'CEO'").await;
    let s = g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    g.cal.lose_next_answer();
    let body = json!({ "person_id": anita, "at": at(), "minutes": 30 });
    let (status, _) = g.book(&s, body.clone()).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    let (status, m) = g.book(&s, body).await;
    assert_eq!(status, StatusCode::CREATED, "{m}");
    let events = g.cal.events();
    assert_eq!(events.len(), 1);
    assert_eq!(
        events[0].event.summary,
        "Xplorazzi - Anita Rao Co | Anita Rao (CEO)"
    );
}

/// The booking window lists everyone with their address: the team with emails, and the caller
/// as the organizer on their Google account.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_meetings_list_names_the_team_and_the_organizer_with_emails(pool: PgPool) {
    let g = g_harness(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    let s = g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    let list = g.meeting_list(&s, anita).await;
    assert_eq!(
        list["organizer"],
        json!({ "id": g.w.rep_a, "name": "Ravi Rep", "email": "ravi@xperie.nz" })
    );
    let rina = list["team"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["id"] == json!(g.w.rep_b))
        .cloned()
        .unwrap();
    assert_eq!(rina["email"], "rina@xperie.nz");
    assert!(
        list["team"]
            .as_array()
            .unwrap()
            .iter()
            .all(|m| m["id"] != json!(g.w.rep_a)),
        "the caller is the organizer, not a colleague to tick"
    );
}

/// Extra guests on Book: checked, lower-cased, each once, never the organizer or someone
/// already invited; shown as `guest`, never as the client.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn extra_guests_are_invited_with_the_booking(pool: PgPool) {
    let g = g_harness(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    let s = g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    let (status, m) = g
        .book(
            &s,
            json!({ "person_id": anita, "at": at(), "minutes": 30, "team_user_ids": [g.w.rep_b],
                    "guests": [" CFO@Brightleaf.example ", "cfo@brightleaf.example", "Ravi@Xperie.nz",
                               ANITA.to_uppercase(), "rina@xperie.nz", "ops@brightleaf.example", ""] }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{m}");
    let want = vec![
        ANITA,
        "rina@xperie.nz",
        "cfo@brightleaf.example",
        "ops@brightleaf.example",
    ];
    assert_eq!(g.cal.events()[0].event.attendees, want);
    assert_eq!(m["attendees"], json!(want));
    assert_eq!(
        m["guests"],
        json!([
            { "name": "Ravi Rep", "email": "ravi@xperie.nz", "role": "organizer" },
            { "name": "Anita Rao", "email": ANITA, "role": "client" },
            { "name": "Rina Rep", "email": "rina@xperie.nz", "role": "team" },
            { "name": "cfo@brightleaf.example", "email": "cfo@brightleaf.example", "role": "guest" },
            { "name": "ops@brightleaf.example", "email": "ops@brightleaf.example", "role": "guest" },
        ])
    );
    let id = m["id"].as_str().unwrap();
    assert_eq!(g.stored_attendees(id).await, json!(want));
    assert_eq!(
        g.meeting_list(&s, anita).await["meetings"][0]["guests"],
        m["guests"]
    );
}

/// A bad address or too many extra guests are refused before anything happens.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn extra_guests_are_validated(pool: PgPool) {
    let g = g_harness(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    let s = g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    let (status, body) = g
        .book(
            &s,
            json!({ "person_id": anita, "at": at(), "minutes": 30, "guests": ["cfo at brightleaf"] }),
        )
        .await;
    assert_eq!(
        (status, body["error"].clone()),
        (StatusCode::UNPROCESSABLE_ENTITY, json!("invalid_guest"))
    );
    let many: Vec<String> = (0..21).map(|i| format!("g{i}@x.example")).collect();
    let (status, body) = g
        .book(
            &s,
            json!({ "person_id": anita, "at": at(), "minutes": 30, "guests": many }),
        )
        .await;
    assert_eq!(
        (status, body["error"].clone()),
        (StatusCode::UNPROCESSABLE_ENTITY, json!("too_many_guests"))
    );
    assert!(g.cal.events().is_empty());
    assert_eq!(g.count("select count(*) from app.sales_meetings").await, 0);
    // Twenty is the limit, not over it.
    let twenty: Vec<String> = (0..20).map(|i| format!("g{i}@x.example")).collect();
    let (status, m) = g
        .book(
            &s,
            json!({ "person_id": anita, "at": at(), "minutes": 30, "guests": twenty }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{m}");
    assert_eq!(g.cal.events()[0].event.attendees.len(), 21);
    // Edit guests checks the same way.
    let id = m["id"].as_str().unwrap();
    let (status, body) = g
        .patch_meeting(&s, id, json!({ "guests": ["not an address"] }))
        .await;
    assert_eq!(
        (status, body["error"].clone()),
        (StatusCode::UNPROCESSABLE_ENTITY, json!("invalid_guest"))
    );
    let many: Vec<String> = (0..21).map(|i| format!("h{i}@x.example")).collect();
    let (status, body) = g.patch_meeting(&s, id, json!({ "guests": many })).await;
    assert_eq!(
        (status, body["error"].clone()),
        (StatusCode::UNPROCESSABLE_ENTITY, json!("too_many_guests"))
    );
    let (status, body) = g
        .patch_meeting(&s, id, json!({ "team_user_ids": [g.w.artist] }))
        .await;
    assert_eq!(
        (status, body["error"].clone()),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            json!("unknown_team_member")
        )
    );
    assert_eq!(g.cal.events()[0].updates_sent, 1, "Google not asked");
}

/// Move keeps the extra guests (they were dropped before), and an old client address is still
/// replaced by the new one.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn moving_keeps_the_extra_guests(pool: PgPool) {
    let g = g_harness(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    let s = g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    let (_, m) = g
        .book(
            &s,
            json!({ "person_id": anita, "at": at(), "minutes": 30, "team_user_ids": [g.w.rep_b],
                    "guests": ["cfo@brightleaf.example"] }),
        )
        .await;
    let id = m["id"].as_str().unwrap().to_string();
    let moved = g
        .move_meeting(&s, &id, at() + chrono::Duration::hours(1))
        .await;
    let want = json!([ANITA, "rina@xperie.nz", "cfo@brightleaf.example"]);
    assert_eq!(moved["attendees"], want);
    assert_eq!(moved["guests"][3]["role"], "guest");
    assert_eq!(g.stored_attendees(&id).await, want);
    // The client's address changed on the lead page: the new one replaces it; the extra stays.
    g.set_person(anita, "email = 'anita.rao@brightleaf.example'")
        .await;
    let moved = g
        .move_meeting(&s, &id, at() + chrono::Duration::hours(2))
        .await;
    let want = json!([
        "anita.rao@brightleaf.example",
        "rina@xperie.nz",
        "cfo@brightleaf.example"
    ]);
    assert_eq!(moved["attendees"], want);
    assert_eq!(
        g.cal.events()[0].event.attendees,
        vec![
            "anita.rao@brightleaf.example",
            "rina@xperie.nz",
            "cfo@brightleaf.example"
        ]
    );
    assert_eq!(moved["guests"][1]["role"], "client");
    assert_eq!(moved["guests"][1]["email"], "anita.rao@brightleaf.example");
}

/// Edit guests on a booked meeting: extras added and removed, colleagues changed; Google tells
/// everyone (`sendUpdates=all`); the client stays; the history says who changed.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn edit_guests_patches_the_invitation(pool: PgPool) {
    let g = g_harness(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    let s = g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    let (_, m) = g
        .book(
            &s,
            json!({ "person_id": anita, "at": at(), "minutes": 30, "team_user_ids": [g.w.rep_b],
                    "guests": ["cfo@brightleaf.example"] }),
        )
        .await;
    let id = m["id"].as_str().unwrap().to_string();
    let (status, out) = g
        .patch_meeting(
            &s,
            &id,
            json!({ "team_user_ids": [], "guests": ["ops@brightleaf.example", "Ravi@xperie.nz"] }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{out}");
    assert_eq!(out["invitation_sent"], true);
    let want = json!([ANITA, "ops@brightleaf.example"]);
    assert_eq!(out["attendees"], want);
    let e = &g.cal.events()[0];
    assert_eq!(e.event.attendees, vec![ANITA, "ops@brightleaf.example"]);
    assert_eq!(e.updates_sent, 2, "Google told everyone");
    assert_eq!(e.event.start, at(), "the time stays");
    assert_eq!(g.stored_attendees(&id).await, want);
    let lines = g.summaries(anita).await;
    assert!(
        lines.contains(
            &"Meeting guests changed: added ops@brightleaf.example; removed rina@xperie.nz, cfo@brightleaf.example"
                .to_string()
        ),
        "{lines:?}"
    );
    assert!(
        !lines.iter().any(|l| l.starts_with("Meeting moved")),
        "{lines:?}"
    );
    // `guests: []` removes every extra; the client always stays.
    let (status, out) = g.patch_meeting(&s, &id, json!({ "guests": [] })).await;
    assert_eq!(status, StatusCode::OK, "{out}");
    assert_eq!(out["attendees"], json!([ANITA]));
    // Opted out: Edit guests would email them too, so it is refused.
    g.set_person(anita, "email_opt_out = true").await;
    let (status, out) = g
        .patch_meeting(&s, &id, json!({ "guests": ["x@y.example"] }))
        .await;
    assert_eq!(
        (status, out["code"].clone()),
        (StatusCode::CONFLICT, json!("opted_out"))
    );
}

/// The client's email corrected in the booking window: invited, saved to the lead, and logged on
/// its history. Without `update_email` a different address is still refused.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_clients_email_corrected_in_the_window_is_saved_and_logged(pool: PgPool) {
    let g = g_harness(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    let s = g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    let (status, body) = g
        .book(
            &s,
            json!({ "person_id": anita, "at": at(), "minutes": 30, "email": "anita.rao@brightleaf.example" }),
        )
        .await;
    assert_eq!(
        (status, body["code"].clone()),
        (StatusCode::CONFLICT, json!("has_email"))
    );
    let (status, m) = g
        .book(
            &s,
            json!({ "person_id": anita, "at": at(), "minutes": 30,
                    "email": " Anita.Rao@Brightleaf.example ", "update_email": true }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{m}");
    assert_eq!(
        g.cal.events()[0].event.attendees,
        vec!["anita.rao@brightleaf.example"]
    );
    let (email, bounced, edited) = g.email_row(anita).await;
    assert_eq!(email.as_deref(), Some("anita.rao@brightleaf.example"));
    assert!(!bounced);
    assert!(edited.contains(&"email".to_string()), "{edited:?}");
    let lines = g.summaries(anita).await;
    assert!(
        lines.contains(&format!(
            "Email changed from {ANITA} to anita.rao@brightleaf.example for the meeting invite"
        )),
        "{lines:?}"
    );
    let kind: String = sqlx::query_scalar(
        "select kind from app.sales_timeline where person_id = $1 and data ->> 'field' = 'email'",
    )
    .bind(anita.as_uuid())
    .fetch_one(&g.h.db.admin)
    .await
    .unwrap();
    assert_eq!(kind, "change");
    // The same address again changes nothing and logs nothing more.
    let id = m["id"].as_str().unwrap().to_string();
    let (status, _) = g
        .patch_meeting(
            &s,
            &id,
            json!({ "email": "anita.rao@brightleaf.example", "update_email": true }),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        g.count("select count(*) from app.sales_timeline where data ->> 'field' = 'email'")
            .await,
        1
    );
}

/// Edit guests corrects the client's email on a booked meeting: the new address replaces the old
/// on the invitation, the lead keeps it, and the history says so.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn edit_guests_corrects_the_clients_email(pool: PgPool) {
    let g = g_harness(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    let s = g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    let (_, m) = g
        .book(
            &s,
            json!({ "person_id": anita, "at": at(), "minutes": 30, "guests": ["cfo@brightleaf.example"] }),
        )
        .await;
    let id = m["id"].as_str().unwrap().to_string();
    let (status, out) = g
        .patch_meeting(&s, &id, json!({ "email": "anita.rao@brightleaf.example" }))
        .await;
    assert_eq!(
        (status, out["code"].clone()),
        (StatusCode::CONFLICT, json!("has_email"))
    );
    let (status, out) = g
        .patch_meeting(
            &s,
            &id,
            json!({ "email": "anita.rao@brightleaf.example", "update_email": true }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{out}");
    let want = json!(["anita.rao@brightleaf.example", "cfo@brightleaf.example"]);
    assert_eq!(out["attendees"], want);
    assert_eq!(out["guests"][1]["role"], "client");
    assert_eq!(out["guests"][1]["email"], "anita.rao@brightleaf.example");
    assert_eq!(
        g.cal.events()[0].event.attendees,
        vec!["anita.rao@brightleaf.example", "cfo@brightleaf.example"]
    );
    assert_eq!(
        g.email_row(anita).await.0.as_deref(),
        Some("anita.rao@brightleaf.example")
    );
    let lines = g.summaries(anita).await;
    assert!(
        lines.contains(&format!(
            "Email changed from {ANITA} to anita.rao@brightleaf.example for the meeting invite"
        )),
        "{lines:?}"
    );
    assert!(
        lines.contains(&format!(
            "Meeting guests changed: added anita.rao@brightleaf.example; removed {ANITA}"
        )),
        "{lines:?}"
    );
    // A bad address is refused before anything happens.
    let (status, out) = g
        .patch_meeting(&s, &id, json!({ "email": "anita at brightleaf" }))
        .await;
    assert_eq!(
        (status, out["error"].clone()),
        (StatusCode::UNPROCESSABLE_ENTITY, json!("invalid_email"))
    );
}

/// The lead's rows: whose calendar holds each meeting and who booked it.
async fn holders(g: &G, p: SalesPersonId) -> Vec<(uuid::Uuid, Option<uuid::Uuid>)> {
    sqlx::query_as(
        "select rep_id, booked_by from app.sales_meetings where person_id = $1 order by at",
    )
    .bind(p.as_uuid())
    .fetch_all(&g.h.db.admin)
    .await
    .unwrap()
}

/// 29 Dec: the rep who books is on the guest list, first, as organizer and accepted, and the
/// description says who booked.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_rep_who_books_is_on_the_guest_list_first(pool: PgPool) {
    let g = g_harness(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    let s = g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    let (status, m) = g
        .book(
            &s,
            json!({ "person_id": anita, "at": at(), "minutes": 30, "team_user_ids": [g.w.rep_b] }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{m}");
    let ev = g.cal.events()[0].event.clone();
    assert_eq!(
        providers::gcal::event_body(&ev, true)["attendees"],
        json!([
            { "email": "ravi@xperie.nz", "organizer": true, "responseStatus": "accepted" },
            { "email": ANITA },
            { "email": "rina@xperie.nz" },
        ])
    );
    let description = ev.description.unwrap();
    assert!(
        description.contains("Booked by Ravi Rep (ravi@xperie.nz)"),
        "{description}"
    );
    assert_eq!(m["guests"][0]["role"], "organizer");
    assert_eq!(m["on_my_calendar"], true);
    assert!(m.get("owner_not_connected").is_none(), "{m}");
    // The stored guests stay those invited: the organizer is not one of them.
    assert_eq!(m["attendees"], json!([ANITA, "rina@xperie.nz"]));
    // A move keeps them first on Google's event.
    let id = m["id"].as_str().unwrap().to_string();
    g.move_meeting(&s, &id, at() + chrono::Duration::hours(1))
        .await;
    assert_eq!(
        g.cal.events()[0].event.organizer.as_deref(),
        Some("ravi@xperie.nz")
    );
}

/// 29 Dec: someone who sees everyone's leads books for a rep on the rep's calendar, and later
/// moves and cancels go through that calendar.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_sales_lead_books_on_the_lead_owners_calendar(pool: PgPool) {
    let g = g_harness(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    let ravi = g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    // The sales lead needs no Google connection of their own.
    let lead = g.h.session_for(g.w.lead).await;
    let list = g.meeting_list(&lead, anita).await;
    assert_eq!(list["for_rep"], true, "{list}");
    assert_eq!(list["organizer"]["name"], "Ravi Rep");
    let (status, m) = g
        .book(
            &lead,
            json!({ "person_id": anita, "at": at(), "minutes": 30 }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{m}");
    let e = g.cal.events()[0].clone();
    assert_eq!(e.calendar, "ravi@xperie.nz");
    assert_eq!(e.event.guest_list(), vec!["ravi@xperie.nz", ANITA]);
    let description = e.event.description.unwrap();
    assert!(
        description.contains("Booked by Lata Lead (lata@xperie.nz)"),
        "{description}"
    );
    assert_eq!(m["rep_id"], json!(g.w.rep_a));
    assert_eq!(m["mine"], true);
    assert_eq!(m["on_my_calendar"], false);
    assert_eq!(
        holders(&g, anita).await,
        vec![(g.w.rep_a.as_uuid(), Some(g.w.lead.as_uuid()))]
    );
    // The rep cannot book a second one, and may change this one.
    let (status, again) = g
        .book(
            &ravi,
            json!({ "person_id": anita, "at": at(), "minutes": 30 }),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{again}");
    assert_eq!(again["code"], "already_booked");
    assert_eq!(
        g.meeting_list(&ravi, anita).await["meetings"][0]["mine"],
        true
    );
    let id = m["id"].as_str().unwrap().to_string();
    let later = at() + chrono::Duration::hours(2);
    let moved = g.move_meeting(&lead, &id, later).await;
    assert_eq!(moved["invitation_sent"], true, "{moved}");
    assert_eq!(g.cal.events()[0].event.start, later);
    let res = g
        .req(
            Method::DELETE,
            &format!("/api/sales/meetings/{id}"),
            &lead,
            None,
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    assert!(g.cal.events()[0].cancelled);
}

/// 29 Dec: the lead owner's Google isn't connected (or no longer works): the event goes on the
/// booker's calendar and the answer says so.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_unconnected_owner_falls_back_to_the_bookers_calendar(pool: PgPool) {
    let g = g_harness(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    let lead = g.connected(g.w.lead, "lata@xperie.nz").await;
    let list = g.meeting_list(&lead, anita).await;
    assert_eq!(list["for_rep"], false, "{list}");
    let (status, m) = g
        .book(
            &lead,
            json!({ "person_id": anita, "at": at(), "minutes": 30 }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{m}");
    assert_eq!(m["owner_not_connected"], "Ravi Rep");
    assert_eq!(m["on_my_calendar"], true);
    let e = g.cal.events()[0].clone();
    assert_eq!(e.calendar, "lata@xperie.nz");
    assert_eq!(e.event.organizer.as_deref(), Some("lata@xperie.nz"));
    assert_eq!(
        holders(&g, anita).await,
        vec![(g.w.lead.as_uuid(), Some(g.w.lead.as_uuid()))]
    );
}
