//! A sales rep's whole working day, end to end through the API (owner, 22 Dec 2026: "nothing
//! should break in that at all"). Each test walks a day as the reps were taught it: the 6 am
//! hand-out, Today, the lead page (a call through the browser or an outcome logged by hand), the
//! Activity box, Book meeting, My numbers, and the days after. Fake providers, the harness clock.
//!
//! The rules (owner-confirmed, 22 Dec):
//! - fresh leads at 06:00 in the rep's zone on working days, up to the target, never to someone
//!   away, the sales manager or an Admin who takes leads; opening Today tops up, never past the
//!   day's target; a lead worked today counts, called or not;
//! - an outcome set by hand is a call from the rep's phone (NR and NC unanswered and a try),
//!   except within 30 minutes of a call on record, with no number, an answered status picked
//!   again, or a bulk change;
//! - DC hands the lead to the closer; the rep keeps the credit and reads it, read only;
//! - My numbers counts calls by outcome, the hand-logged ones included.

use axum::http::{Method, StatusCode};
use chrono::{DateTime, NaiveDate, Utc};
use db::sales::testing::{self as fx, SalesWorld};
use domain::ids::UserId;
use domain::sales::ids::SalesPersonId;
use providers::calls::CallDetails;
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

use super::calls::{completed, phone_of, softphone};
use super::google_connect::{G, g_harness};
use super::retry::{ist, send};
use super::today::{item, names, totals};
use super::topup::{run_jobs, set_day};
use crate::common::*;

/// Monday 21 December 2026, a working day; then Tuesday and Wednesday.
const MON: (i32, u32, u32) = (2026, 12, 21);
const TUE: (i32, u32, u32) = (2026, 12, 22);
const WED: (i32, u32, u32) = (2026, 12, 23);

// ---------------------------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------------------------

/// Every due sales job, until none is left (no recurring job is added).
async fn run_due(h: &Harness) {
    let handlers = api::sales_jobs::handlers();
    for _ in 0..50 {
        if api::sales_jobs::run_once(&h.state, &handlers, 4).await == 0 {
            break;
        }
    }
}

/// The clock at `t`.
fn at(h: &Harness, t: DateTime<Utc>) {
    h.clock.set(t);
}

/// `n` unassigned fresh leads (FU) on the hot list, each at a company of their own with a main
/// number and an email, lead dates in order (so Today and the hand-out take them in order).
async fn fresh_pool(h: &Harness, w: &SalesWorld, n: usize, prefix: &str, base: u32) {
    let mut c = h.db.admin.acquire().await.unwrap();
    for i in 0..n {
        let co = fx::company(&mut c, w.studio, None, &format!("{prefix} Co {i:02}"))
            .await
            .unwrap();
        let phone = format!("+9198{:08}", base + i as u32);
        let p = fx::person(&mut c, co, &format!("{prefix} {i:02}"), "FU", Some(&phone))
            .await
            .unwrap();
        sqlx::query(
            "update app.sales_people set list_id = $2, lead_date = date '2026-11-01' + $3, \
             email = $4 where id = $1",
        )
        .bind(p.as_uuid())
        .bind(w.list_hot.as_uuid())
        .bind(i32::try_from(i).unwrap())
        .bind(format!("{}.{i}@lead.example", prefix.to_lowercase()))
        .execute(&mut *c)
        .await
        .unwrap();
    }
}

/// A lead of `owner`'s at a company of their own, with a main number.
async fn lead_of(
    h: &Harness,
    w: &SalesWorld,
    owner: UserId,
    name: &str,
    phone: &str,
) -> SalesPersonId {
    let mut c = h.db.admin.acquire().await.unwrap();
    let co = fx::company(&mut c, w.studio, Some(owner), &format!("{name} Co"))
        .await
        .unwrap();
    let p = fx::person(&mut c, co, name, "FU", Some(phone))
        .await
        .unwrap();
    sqlx::query("update app.sales_people set email = $2 where id = $1")
        .bind(p.as_uuid())
        .bind(format!(
            "{}@lead.example",
            name.to_lowercase().replace(' ', ".")
        ))
        .execute(&mut *c)
        .await
        .unwrap();
    p
}

async fn owned(h: &Harness, rep: UserId) -> i64 {
    sqlx::query_scalar("select count(*) from app.sales_people where owner_id = $1")
        .bind(rep.as_uuid())
        .fetch_one(&h.db.admin)
        .await
        .unwrap()
}

async fn today(h: &Harness, rep: UserId) -> Value {
    let (st, b) = send(h, Method::GET, "/api/sales/today", rep, None).await;
    assert_eq!(st, StatusCode::OK, "{b}");
    b
}

/// The ids on Today, in walking order.
fn walk(today: &Value) -> Vec<Uuid> {
    today["sections"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|s| s["items"].as_array().unwrap())
        .map(|i| i["person_id"].as_str().unwrap().parse().unwrap())
        .collect()
}

/// Log an outcome by hand (the lead page's Log outcome, or a status picked in a table cell).
async fn by_hand(h: &Harness, who: UserId, p: SalesPersonId, body: Value) {
    let (st, b) = send(
        h,
        Method::POST,
        &format!("/api/sales/people/{p}/status"),
        who,
        Some(body),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
}

async fn note(h: &Harness, who: UserId, p: SalesPersonId, text: &str) {
    let (st, b) = send(
        h,
        Method::POST,
        &format!("/api/sales/people/{p}/notes"),
        who,
        Some(json!({ "text": text })),
    )
    .await;
    assert!(st.is_success(), "{b}");
}

/// Press Call on the lead's main number in the browser; the call rings, ends (answered or not)
/// and the provider's record comes in. The call's id.
async fn portal_call(h: &Harness, rep: UserId, p: SalesPersonId, answered: bool) -> Uuid {
    let (st, b) = send(
        h,
        Method::POST,
        "/api/sales/calling/ready",
        rep,
        Some(json!({ "ready": true })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    let phone = {
        let mut c = h.db.admin.acquire().await.unwrap();
        phone_of(&mut c, p).await
    };
    let (st, b) = send(
        h,
        Method::POST,
        "/api/sales/calls",
        rep,
        Some(json!({ "person_id": p, "phone_id": phone })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{b}");
    let id: Uuid = b["call_id"].as_str().unwrap().parse().unwrap();
    let sid: String =
        sqlx::query_scalar("select provider_call_id from app.sales_calls where id = $1")
            .bind(id)
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    let details = if answered {
        completed(40)
    } else {
        CallDetails {
            status: "no-answer".into(),
            duration_s: Some(20),
            talk_s: Some(0),
            ..Default::default()
        }
    };
    h.state
        .sales
        .calls
        .fake
        .clone()
        .expect("the fake calls provider")
        .set_details(&sid, Ok(details));
    let (st, b) = send(
        h,
        Method::POST,
        &format!("/api/sales/calls/{id}/ended"),
        rep,
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    run_due(h).await;
    let result: Option<String> =
        sqlx::query_scalar("select result from app.sales_calls where id = $1")
            .bind(id)
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    assert_eq!(
        result.as_deref(),
        Some(if answered { "answered" } else { "no_answer" })
    );
    id
}

/// Save the outcome form after a browser call ("Save and next"); the wrap-up's answer.
async fn wrap(h: &Harness, rep: UserId, p: SalesPersonId, body: Value) -> Value {
    let (st, b) = send(
        h,
        Method::POST,
        &format!("/api/sales/people/{p}/wrap-up"),
        rep,
        Some(body),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    b
}

/// Book a meeting from the lead page; its id.
async fn book(g: &G, session: &str, p: SalesPersonId, when: DateTime<Utc>) -> String {
    let res = g
        .req(
            Method::POST,
            "/api/sales/meetings",
            session,
            None,
            Some(json!({ "person_id": p, "at": when, "minutes": 30 })),
        )
        .await;
    let status = res.status();
    let b = body_json(res).await;
    assert_eq!(status, StatusCode::CREATED, "{b}");
    b["id"].as_str().unwrap().to_string()
}

/// Send the Brochure template from the Activity box, filled for the lead as the page shows it.
async fn brochure(g: &G, session: &str, p: SalesPersonId) {
    let res = g
        .req(
            Method::GET,
            &format!("/api/sales/email/{p}"),
            session,
            None,
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::OK);
    let v = body_json(res).await;
    let t = v["templates"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "Brochure")
        .unwrap_or_else(|| panic!("no Brochure template: {v}"))
        .clone();
    assert_eq!(t["empty_tokens"], json!([]), "{t}");
    let res = g
        .req(
            Method::POST,
            &format!("/api/sales/email/{p}/send"),
            session,
            None,
            Some(json!({ "subject": t["subject"], "body": t["body"], "template_id": t["id"] })),
        )
        .await;
    let status = res.status();
    let b = body_json(res).await;
    assert_eq!(status, StatusCode::CREATED, "{b}");
}

/// The rep's end-of-day report for `day` (as My numbers shows it).
async fn report(h: &Harness, rep: UserId, day: &str) -> Value {
    let (st, b) = send(
        h,
        Method::GET,
        &format!("/api/sales/numbers/rep?day={day}"),
        rep,
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    b["report"].clone()
}

/// The count on one status line of a report.
fn line(report: &Value, code: &str) -> i64 {
    report["statuses"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["code"] == code)
        .unwrap_or_else(|| panic!("no line {code}: {report}"))["count"]
        .as_i64()
        .unwrap()
}

/// Every status line that is not 0, as (code, count).
fn lines(report: &Value) -> Vec<(String, i64)> {
    report["statuses"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|s| s["count"] != 0)
        .map(|s| {
            (
                s["code"].as_str().unwrap().to_string(),
                s["count"].as_i64().unwrap(),
            )
        })
        .collect()
}

/// The calls on record for a lead: (source, result).
async fn calls_of(h: &Harness, p: SalesPersonId) -> Vec<(String, String)> {
    sqlx::query_as(
        "select source, coalesce(result, '') from app.sales_calls where person_id = $1 \
         order by started_at",
    )
    .bind(p.as_uuid())
    .fetch_all(&h.db.admin)
    .await
    .unwrap()
}

/// (status, tries, next try, parked, owner)
type LeadRow = (String, i32, Option<DateTime<Utc>>, bool, Option<Uuid>);

async fn lead_row(h: &Harness, p: SalesPersonId) -> LeadRow {
    sqlx::query_as(
        "select status, tries, next_try_at, parked_at is not null, owner_id \
         from app.sales_people where id = $1",
    )
    .bind(p.as_uuid())
    .fetch_one(&h.db.admin)
    .await
    .unwrap()
}

fn kolkata_day(t: DateTime<Utc>) -> NaiveDate {
    t.with_timezone(&chrono_tz::Asia::Kolkata).date_naive()
}

/// The sales manager makes `closer` the one who takes leads after the discovery call.
async fn set_closer(h: &Harness, w: &SalesWorld, closer: UserId) {
    let (st, b) = send(
        h,
        Method::PUT,
        "/api/sales/settings/follow-ups",
        w.lead,
        Some(json!({
            "later_today_hours": 3,
            "whatsapp_template": "cgi_call_followup",
            "closer_id": closer
        })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
}

/// A studio with the sales world, rep A on a day of six fresh leads (rep B takes none), set up
/// for browser calling, with Google connected; twelve fresh leads in the pool. Rep A's session.
async fn day_world(pool: PgPool) -> (G, String) {
    let g = g_harness(pool).await;
    at(&g.h, ist(MON, 6, 0));
    set_day(&g.h, &g.w, g.w.rep_a, json!({ "target": 6 })).await;
    set_day(&g.h, &g.w, g.w.rep_b, json!({ "target": 0 })).await;
    {
        let mut c = g.h.db.admin.acquire().await.unwrap();
        softphone(&mut c, &g.w, g.w.rep_a, "ravi@xperie.nz", true).await;
    }
    fresh_pool(&g.h, &g.w, 12, "Lead", 76_500_000).await;
    let s = g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    (g, s)
}

/// How a day's outcomes are saved.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Way {
    /// Call through the browser, then the outcome form.
    Portal,
    /// Called from the rep's own phone; the outcome logged by hand.
    ByHand,
}

/// A whole day for rep A, every outcome saved `way`; the same expectations either way.
async fn whole_day(pool: PgPool, way: Way) {
    let (g, s) = day_world(pool).await;
    let (h, w) = (&g.h, &g.w);
    let rep = w.rep_a;

    // 06:05: the morning hand-out gives six; nobody else gets any.
    at(h, ist(MON, 6, 5));
    run_jobs(h).await;
    assert_eq!(owned(h, rep).await, 6);
    for other in [w.rep_b, w.lead, w.admin] {
        assert_eq!(owned(h, other).await, 0);
    }
    at(h, ist(MON, 9, 55));
    let start = today(h, rep).await;
    assert_eq!(totals(&start), [0, 0, 0, 0, 6], "{start}");
    assert_eq!(start["called_today"], 0);
    let ids: Vec<SalesPersonId> = walk(&start).into_iter().map(SalesPersonId).collect();
    let name_of = |i: usize| -> String {
        names(&start, "fresh")[i].clone() // the walk is the fresh section here
    };
    assert_eq!(
        names(&start, "fresh"),
        (0..6).map(|i| format!("Lead {i:02}")).collect::<Vec<_>>()
    );
    let meeting = ist((2026, 12, 24), 15, 0);
    // (code, answered, body of the status)
    let plan: [(&str, bool, Value); 6] = [
        ("NI", true, json!({ "code": "NI" })),
        ("NR", false, json!({ "code": "NR" })),
        ("NC", false, json!({ "code": "NC" })),
        (
            "CB",
            true,
            json!({ "code": "CB", "follow_up_on": "2026-12-22", "follow_up_action": "call" }),
        ),
        (
            "MB",
            true,
            json!({ "code": "MB", "follow_up_on": "2026-12-23" }),
        ),
        ("MS", true, json!({ "code": "MS", "meeting_at": meeting })),
    ];
    for (i, (code, answered, status)) in plan.iter().enumerate() {
        let p = ids[i];
        at(h, ist(MON, 10, 10 * i as u32));
        // Open the lead: it is the one Today walks to.
        let (st, page) = send(h, Method::GET, &format!("/api/sales/people/{p}"), rep, None).await;
        assert_eq!(
            (st, page["read_only"].clone()),
            (StatusCode::OK, json!(false))
        );
        match way {
            Way::Portal => {
                let call = portal_call(h, rep, p, *answered).await;
                if *code == "MS" {
                    book(&g, &s, p, meeting).await;
                }
                let mut body = json!({ "call_id": call, "source": "browser",
                                       "connected": answered, "remark": format!("Outcome {code}") });
                // NR after an unanswered call is the default; NC is picked.
                if *code != "NR" {
                    body["status"] = status.clone();
                }
                let r = wrap(h, rep, p, body).await;
                // Save and next: the next lead of Today, and none after the last.
                let next = ids.get(i + 1).map(|n| json!(n)).unwrap_or(Value::Null);
                assert_eq!(r["next_person_id"], next, "{code}: {r}");
            }
            Way::ByHand => {
                if *code == "MS" {
                    book(&g, &s, p, meeting).await;
                }
                by_hand(h, rep, p, status.clone()).await;
                note(h, rep, p, &format!("Outcome {code}")).await;
            }
        }
        // The Activity box: a note and a WhatsApp on the call-back, the brochure on MB.
        if *code == "CB" {
            note(h, rep, p, "Wants the reel first").await;
            let (st, b) = send(
                h,
                Method::POST,
                &format!("/api/sales/whatsapp/{p}/send"),
                rep,
                Some(json!({ "template": "intro" })),
            )
            .await;
            assert_eq!(st, StatusCode::CREATED, "{b}");
        }
        if *code == "MB" {
            brochure(&g, &s, p).await;
        }
        // Today shrinks by one each time, and nothing else lands on it today.
        let now = today(h, rep).await;
        assert_eq!(
            totals(&now),
            [0, 0, 0, 0, 5 - i as i64],
            "after {code}: {now}"
        );
        assert!(
            !walk(&now).contains(&p.as_uuid()),
            "{code} is still on Today"
        );
        assert_eq!(now["called_today"], i as i64 + 1, "{code}");
        // One call on record for each lead, from where it was made.
        let source = if way == Way::Portal {
            "browser"
        } else {
            "phone"
        };
        let result = if *answered { "answered" } else { "no_answer" };
        assert_eq!(
            calls_of(h, p).await,
            [(source.to_string(), result.to_string())],
            "{code}"
        );
    }

    // Where each lead stands.
    let status_of = async |i: usize| lead_row(h, ids[i]).await;
    assert_eq!(status_of(0).await.0, "NI");
    let (code, tries, next, parked, _) = status_of(1).await;
    assert_eq!((code.as_str(), tries, parked), ("NR", 1, false));
    assert_eq!(
        next.map(kolkata_day),
        NaiveDate::from_ymd_opt(2026, 12, 23),
        "{}: two working days on",
        name_of(1)
    );
    // Not contactable is closed (round 5, 1.4): nothing left to try.
    let (code, tries, next, parked, _) = status_of(2).await;
    assert_eq!((code.as_str(), tries, next, parked), ("NC", 0, None, false));
    let (code, tries, next, _, _) = status_of(3).await;
    assert_eq!((code.as_str(), tries, next), ("CB", 0, None));
    assert_eq!(status_of(4).await.0, "MB");
    let ms: (String, Option<DateTime<Utc>>) =
        sqlx::query_as("select status, meeting_at from app.sales_people where id = $1")
            .bind(ids[5].as_uuid())
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    assert_eq!(ms, ("MS".to_string(), Some(meeting)));
    // The brochure went to the MB lead only, from the rep's own Gmail; the WhatsApp went too.
    let mails = g.mail.sent();
    assert_eq!(mails.len(), 1, "{mails:?}");
    assert_eq!(mails[0].1.to, ["lead.4@lead.example"]);
    assert_eq!(mails[0].1.from_addr, "ravi@xperie.nz");
    assert!(mails[0].1.subject.starts_with("Xperienz brochure for"));
    assert_eq!(h.wa.named_templates().len(), 1);

    // Opening Today with an empty list asks for more: six were worked, so none is given.
    at(h, ist(MON, 12, 0));
    assert_eq!(totals(&today(h, rep).await), [0, 0, 0, 0, 0]);
    let (st, _) = send(h, Method::POST, "/api/sales/today/top-up", rep, None).await;
    assert_eq!(st, StatusCode::ACCEPTED);
    run_due(h).await;
    assert_eq!(owned(h, rep).await, 6, "no refill once all are worked");

    // My numbers: six dialled, four answered, one line for each outcome.
    let r = report(h, rep, "2026-12-21").await;
    assert_eq!(
        (r["dials"].as_i64(), r["connected"].as_i64()),
        (Some(6), Some(4)),
        "{r}"
    );
    assert_eq!(r["unsaved"], 0);
    let mut got = lines(&r);
    got.sort();
    let mut want: Vec<(String, i64)> = ["CB", "MB", "MS", "NC", "NI", "NR"]
        .iter()
        .map(|c| (c.to_string(), 1))
        .collect();
    want.sort();
    assert_eq!(got, want, "{r}");
    let sum: i64 = got.iter().map(|(_, n)| n).sum::<i64>() + r["unsaved"].as_i64().unwrap();
    assert_eq!(sum, 6, "the lines add up to the calls");

    // Tuesday: the morning hand-out counts the call-back that is due, and gives five.
    at(h, ist(TUE, 6, 5));
    run_jobs(h).await;
    assert_eq!(owned(h, rep).await, 11);
    at(h, ist(TUE, 10, 0));
    let tue = today(h, rep).await;
    assert_eq!(names(&tue, "due"), [name_of(3)], "{tue}");
    assert_eq!(
        totals(&tue),
        [0, 1, 0, 0, 5],
        "no retry before its day: {tue}"
    );
    // Wednesday: the no-answer is back to try again (the Not contactable lead is closed); the
    // brochure follow-up is due.
    at(h, ist(WED, 10, 0));
    let wed = today(h, rep).await;
    assert_eq!(names(&wed, "retry"), [name_of(1)], "{wed}");
    assert_eq!(item(&wed, &name_of(1))["reason"], "attempt 2 of 5");
    let due = names(&wed, "due");
    assert!(
        due.contains(&name_of(3)) && due.contains(&name_of(4)),
        "{wed}"
    );
}

// ---------------------------------------------------------------------------------------------
// (a) and (b): a whole day
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_day_of_calls_through_the_portal(pool: PgPool) {
    whole_day(pool, Way::Portal).await;
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_same_day_with_every_outcome_logged_by_hand(pool: PgPool) {
    whole_day(pool, Way::ByHand).await;
}

// ---------------------------------------------------------------------------------------------
// (c) A mixed day
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_mixed_day_records_each_call_once_and_no_call_that_was_not(pool: PgPool) {
    let (g, _) = day_world(pool).await;
    let (h, w) = (&g.h, &g.w);
    let rep = w.rep_a;
    let p1 = lead_of(h, w, rep, "Asha One", "+919811100001").await;
    let p2 = lead_of(h, w, rep, "Bina Two", "+919811100002").await;
    let p3 = lead_of(h, w, rep, "Chet Three", "+919811100003").await;
    let p4 = lead_of(h, w, rep, "Dev Four", "+919811100004").await;
    let p5 = lead_of(h, w, rep, "Esha Five", "+919811100005").await;
    let p6 = lead_of(h, w, rep, "Farah Six", "+919811100006").await;
    sqlx::query("update app.sales_phones set valid = false where person_id = $1")
        .bind(p4.as_uuid())
        .execute(&h.db.admin)
        .await
        .unwrap();

    // A browser call nobody answers, then NC picked by hand ten minutes on: one call, and the lead
    // is closed (Not contactable is closed: round 5, 1.4), so no try or retry is left.
    at(h, ist(MON, 10, 0));
    let call = portal_call(h, rep, p1, false).await;
    wrap(
        h,
        rep,
        p1,
        json!({ "call_id": call, "source": "browser", "connected": false }),
    )
    .await;
    at(h, ist(MON, 10, 10));
    by_hand(h, rep, p1, json!({ "code": "NC" })).await;
    assert_eq!(calls_of(h, p1).await.len(), 1);
    let (code, tries, next, parked, _) = lead_row(h, p1).await;
    assert_eq!(
        (code.as_str(), tries, next.is_some(), parked),
        ("NC", 0, false, false)
    );

    // CB by hand, then CB again two hours on to move the date: one call; the date moves.
    at(h, ist(MON, 10, 20));
    by_hand(
        h,
        rep,
        p2,
        json!({ "code": "CB", "follow_up_on": "2026-12-22", "follow_up_time": "15:30",
                "follow_up_action": "whatsapp", "waiting_for": "A reply to my email" }),
    )
    .await;
    // The call's history entry keeps the whole next action, so Change on it fills it all in
    // again (review, 22 Dec: the time, the action and what we wait for were lost).
    let data: Value = sqlx::query_scalar(
        "select data from app.sales_timeline where person_id = $1 and kind = 'call'",
    )
    .bind(p2.as_uuid())
    .fetch_one(&h.db.admin)
    .await
    .unwrap();
    assert_eq!(
        (
            &data["follow_up_on"],
            &data["follow_up_time"],
            &data["follow_up_action"],
            &data["waiting_for"]
        ),
        (
            &json!("2026-12-22"),
            &json!("15:30:00"),
            &json!("whatsapp"),
            &json!("A reply to my email")
        ),
        "{data}"
    );
    at(h, ist(MON, 12, 20));
    by_hand(
        h,
        rep,
        p2,
        json!({ "code": "CB", "follow_up_on": "2026-12-24" }),
    )
    .await;
    assert_eq!(calls_of(h, p2).await, [("phone".into(), "answered".into())]);
    let on: Option<NaiveDate> =
        sqlx::query_scalar("select follow_up_on from app.sales_people where id = $1")
            .bind(p2.as_uuid())
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    assert_eq!(on, NaiveDate::from_ymd_opt(2026, 12, 24));

    // NR by hand, and NR again after another try that afternoon: two calls, two tries.
    at(h, ist(MON, 10, 30));
    by_hand(h, rep, p3, json!({ "code": "NR" })).await;
    let first_next = lead_row(h, p3).await.2;
    at(h, ist(MON, 15, 0));
    by_hand(h, rep, p3, json!({ "code": "NR" })).await;
    assert_eq!(
        calls_of(h, p3).await,
        [
            ("phone".into(), "no_answer".into()),
            ("phone".into(), "no_answer".into())
        ]
    );
    let (_, tries, next, parked, _) = lead_row(h, p3).await;
    assert_eq!((tries, parked), (2, false));
    // The next try follows the rule from the second miss (the other half of the day).
    assert!(
        next.is_some() && next != first_next,
        "{next:?} after {first_next:?}"
    );

    // No valid number: the status changes, no call is made up.
    at(h, ist(MON, 10, 40));
    by_hand(h, rep, p4, json!({ "code": "NI" })).await;
    assert_eq!(lead_row(h, p4).await.0, "NI");
    assert!(calls_of(h, p4).await.is_empty());

    // A bulk change: no calls.
    at(h, ist(MON, 11, 0));
    let (st, b) = send(
        h,
        Method::POST,
        "/api/sales/people/bulk",
        rep,
        Some(json!({ "ids": [p5, p6], "change": { "kind": "status", "code": "NI" } })),
    )
    .await;
    assert_eq!(
        (st, b["changed"].clone()),
        (StatusCode::OK, json!(2)),
        "{b}"
    );
    assert!(calls_of(h, p5).await.is_empty() && calls_of(h, p6).await.is_empty());

    // Today counts the three called; My numbers counts the four calls and nothing else.
    at(h, ist(MON, 18, 0));
    assert_eq!(today(h, rep).await["called_today"], 3);
    let r = report(h, rep, "2026-12-21").await;
    assert_eq!(
        (r["dials"].as_i64(), r["connected"].as_i64()),
        (Some(4), Some(1)),
        "only real calls are counted: {r}"
    );
    let mut got = lines(&r);
    got.sort();
    assert_eq!(got, [("CB".into(), 1), ("NR".into(), 3)], "{r}");
    assert_eq!(line(&r, "NI"), 0);
}

// ---------------------------------------------------------------------------------------------
// (d) DC: the hand-off to the closer
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn dc_hands_the_lead_to_the_closer_and_the_rep_keeps_a_read_only_view_and_the_credit(
    pool: PgPool,
) {
    let (g, s) = day_world(pool).await;
    let (h, w) = (&g.h, &g.w);
    let rep = w.rep_a;
    set_closer(h, w, w.lead).await;
    let p = lead_of(h, w, rep, "Anita Rao", "+919876501234").await;
    // Set DC by the sales manager on another of rep A's leads: it goes the same way.
    let q = lead_of(h, w, rep, "Rohan Shah", "+919876501299").await;

    // Monday: the rep calls from their phone, books the meeting and logs MS.
    at(h, ist(MON, 10, 0));
    let meeting = ist(TUE, 15, 0);
    book(&g, &s, p, meeting).await;
    by_hand(h, rep, p, json!({ "code": "MS", "meeting_at": meeting })).await;
    assert_eq!(calls_of(h, p).await, [("phone".into(), "answered".into())]);
    // Tuesday after the meeting: DC.
    at(h, ist(TUE, 16, 0));
    by_hand(h, rep, p, json!({ "code": "DC" })).await;
    by_hand(h, w.lead, q, json!({ "code": "DC" })).await;
    run_due(h).await;

    for lead in [p, q] {
        let owner_sdr: (Option<Uuid>, Option<Uuid>) =
            sqlx::query_as("select owner_id, sdr_id from app.sales_people where id = $1")
                .bind(lead.as_uuid())
                .fetch_one(&h.db.admin)
                .await
                .unwrap();
        assert_eq!(
            owner_sdr,
            (Some(w.lead.as_uuid()), Some(rep.as_uuid())),
            "the closer holds it; the rep booked it"
        );
    }
    // Not in the rep's list or Today; in Booked by me, read only.
    let (_, list) = send(h, Method::GET, "/api/sales/people", rep, None).await;
    assert_eq!(list["items"], json!([]), "{list}");
    assert!(!walk(&today(h, rep).await).contains(&p.as_uuid()));
    let (st, mine) = send(
        h,
        Method::GET,
        "/api/sales/people?booked_by_me=true",
        rep,
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{mine}");
    assert_eq!(mine["total"], 2, "{mine}");
    assert!(
        mine["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|i| i["read_only"] == true)
    );
    let one = format!("/api/sales/people/{p}");
    let (st, d) = send(h, Method::GET, &one, rep, None).await;
    assert_eq!(
        (st, d["read_only"].clone()),
        (StatusCode::OK, json!(true)),
        "{d}"
    );
    assert_eq!(d["status"], "DC");
    let (st, _) = send(h, Method::GET, &format!("{one}/timeline"), rep, None).await;
    assert_eq!(st, StatusCode::OK);
    // The other rep sees nothing of it.
    let (st, _) = send(h, Method::GET, &one, w.rep_b, None).await;
    assert_eq!(st, StatusCode::NOT_FOUND);

    // Every write is refused to the rep.
    refused_writes(&g, rep, p, &s).await;
    let (st, b) = send(
        h,
        Method::POST,
        "/api/sales/people/bulk",
        rep,
        Some(json!({ "ids": [p], "change": { "kind": "status", "code": "NI" } })),
    )
    .await;
    assert_eq!(
        (st, b["changed"].clone()),
        (StatusCode::OK, json!(0)),
        "{b}"
    );
    assert_eq!(lead_row(h, p).await.0, "DC");

    // The rep's numbers keep the meeting and the discovery call.
    let mon = report(h, rep, "2026-12-21").await;
    assert_eq!(
        (mon["dials"].as_i64(), line(&mon, "MS")),
        (Some(1), 1),
        "{mon}"
    );
    let tue = report(h, rep, "2026-12-22").await;
    assert_eq!(
        (tue["dials"].as_i64(), line(&tue, "DC")),
        (Some(1), 1),
        "{tue}"
    );
}

/// Every route that changes, calls or messages a lead answers `who` 404 for `p`.
async fn refused_writes(g: &G, who: UserId, p: SalesPersonId, session: &str) {
    let h = &g.h;
    let one = format!("/api/sales/people/{p}");
    let phone = {
        let mut c = h.db.admin.acquire().await.unwrap();
        phone_of(&mut c, p).await
    };
    let (st, _) = send(
        h,
        Method::POST,
        "/api/sales/calling/ready",
        who,
        Some(json!({ "ready": true })),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let (_, d) = send(h, Method::GET, &one, g.w.lead, None).await;
    for (method, uri, body) in [
        (
            Method::PATCH,
            one.clone(),
            json!({ "name": "Changed", "updated_at": d["updated_at"] }),
        ),
        (
            Method::PATCH,
            one.clone(),
            json!({ "updated_at": d["updated_at"], "follow_up_on": "2030-01-10",
                    "follow_up_action": "call" }),
        ),
        (
            Method::POST,
            format!("{one}/status"),
            json!({ "code": "NI" }),
        ),
        (
            Method::POST,
            format!("{one}/notes"),
            json!({ "text": "Hello" }),
        ),
        (
            Method::POST,
            format!("{one}/wrap-up"),
            json!({ "source": "phone", "connected": true, "status": { "code": "CB", "follow_up_on": "2030-01-10" } }),
        ),
        (
            Method::POST,
            format!("{one}/phones"),
            json!({ "raw": "+919876500000" }),
        ),
        (
            Method::POST,
            format!("/api/sales/whatsapp/{p}/send"),
            json!({ "template": "intro" }),
        ),
        (
            Method::POST,
            format!("/api/sales/email/{p}/send"),
            json!({ "subject": "Hi", "body": "Hello" }),
        ),
        (
            Method::POST,
            "/api/sales/calls".to_string(),
            json!({ "person_id": p, "phone_id": phone }),
        ),
        (
            Method::POST,
            "/api/sales/meetings".to_string(),
            json!({ "person_id": p, "at": ist((2026, 12, 30), 15, 0), "minutes": 30 }),
        ),
    ] {
        let res = g.req(method.clone(), &uri, session, None, Some(body)).await;
        let st = res.status();
        let b = body_json(res).await;
        assert_eq!(st, StatusCode::NOT_FOUND, "{method} {uri}: {b}");
    }
}

// ---------------------------------------------------------------------------------------------
// (e) Limits of the hand-out
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_days_fresh_leads_never_pass_the_target_whatever_the_manager_moves(pool: PgPool) {
    let (g, _) = day_world(pool).await;
    let (h, w) = (&g.h, &g.w);
    let rep = w.rep_a;
    set_day(h, w, rep, json!({ "target": 4 })).await;
    at(h, ist(MON, 6, 5));
    run_jobs(h).await;
    let mine: Vec<Uuid> = sqlx::query_scalar(
        "select id from app.sales_people where owner_id = $1 order by lead_date",
    )
    .bind(rep.as_uuid())
    .fetch_all(&h.db.admin)
    .await
    .unwrap();
    assert_eq!(mine.len(), 4);
    // The manager takes two back.
    at(h, ist(MON, 9, 0));
    let (st, b) = send(
        h,
        Method::POST,
        "/api/sales/people/bulk",
        w.lead,
        Some(json!({ "ids": [mine[0], mine[1]], "change": { "kind": "owner", "user_id": null } })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    assert_eq!(owned(h, rep).await, 2);
    // The rep opens Today: the day's four are given already.
    at(h, ist(MON, 9, 30));
    let (st, _) = send(h, Method::POST, "/api/sales/today/top-up", rep, None).await;
    assert_eq!(st, StatusCode::ACCEPTED);
    run_due(h).await;
    assert_eq!(owned(h, rep).await, 2);
    // The manager shares the two out again; the rep works all four by hand.
    let (st, b) = send(
        h,
        Method::POST,
        "/api/sales/people/bulk",
        w.lead,
        Some(json!({ "ids": [mine[0], mine[1]], "change": { "kind": "owner", "user_id": rep } })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    at(h, ist(MON, 11, 0));
    for p in &mine {
        by_hand(h, rep, SalesPersonId(*p), json!({ "code": "NI" })).await;
    }
    at(h, ist(MON, 11, 30));
    let (st, _) = send(h, Method::POST, "/api/sales/today/top-up", rep, None).await;
    assert_eq!(st, StatusCode::ACCEPTED);
    run_due(h).await;
    assert_eq!(owned(h, rep).await, 4, "never past the day's four");
    let given: i32 = sqlx::query_scalar(
        "select given from app.sales_topups where rep_id = $1 and day = '2026-12-21'",
    )
    .bind(rep.as_uuid())
    .fetch_one(&h.db.admin)
    .await
    .unwrap();
    assert_eq!(given, 4);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_lead_worked_without_a_call_and_still_on_today_counts_once(pool: PgPool) {
    let g = g_harness(pool).await;
    let (h, w) = (&g.h, &g.w);
    let rep = w.rep_a;
    set_day(h, w, rep, json!({ "target": 4 })).await;
    set_day(h, w, w.rep_b, json!({ "target": 0 })).await;
    // Only two fresh leads at 6 am.
    fresh_pool(h, w, 2, "Early", 76_600_000).await;
    at(h, ist(MON, 6, 5));
    run_jobs(h).await;
    assert_eq!(owned(h, rep).await, 2);
    // The rep reads them and writes a note on each, calling neither: both stay on Today.
    at(h, ist(MON, 10, 0));
    let mine: Vec<Uuid> = walk(&today(h, rep).await);
    for p in &mine {
        note(h, rep, SalesPersonId(*p), "Checked their website").await;
    }
    assert_eq!(totals(&today(h, rep).await), [0, 0, 0, 0, 2]);
    // New leads arrive; opening Today tops up to the target: two more, not none.
    fresh_pool(h, w, 5, "Later", 76_700_000).await;
    at(h, ist(MON, 11, 0));
    let (st, _) = send(h, Method::POST, "/api/sales/today/top-up", rep, None).await;
    assert_eq!(st, StatusCode::ACCEPTED);
    run_due(h).await;
    assert_eq!(
        owned(h, rep).await,
        4,
        "two on Today, worked or not, are two toward the target"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn nobody_away_no_manager_no_admin_and_no_day_off_gets_the_6_am_hand_out(pool: PgPool) {
    let (g, _) = day_world(pool).await;
    let (h, w) = (&g.h, &g.w);
    set_day(h, w, w.rep_b, json!({ "target": 3 })).await;
    // Rep A is away on Tuesday; the Admin takes leads.
    sqlx::query(
        "insert into app.sales_rep_settings (studio_id, user_id, key, value) \
         values ($1, $2, 'day.away', '[{\"from\": \"2026-12-22\", \"to\": \"2026-12-22\"}]')",
    )
    .bind(w.studio.as_uuid())
    .bind(w.rep_a.as_uuid())
    .execute(&h.db.admin)
    .await
    .unwrap();
    let (st, b) = send(
        h,
        Method::PUT,
        &format!("/api/sales/team/{}/takes-leads", w.admin),
        w.lead,
        Some(json!({ "on": true })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    let everyone = [w.rep_a, w.rep_b, w.lead, w.admin];
    let counts = async || {
        let mut out = Vec::new();
        for u in everyone {
            out.push(owned(h, u).await);
        }
        out
    };
    at(h, ist(TUE, 6, 5));
    run_jobs(h).await;
    assert_eq!(counts().await, [0, 3, 0, 0]);
    // Saturday: nobody works.
    at(h, ist((2026, 12, 26), 6, 5));
    run_jobs(h).await;
    assert_eq!(counts().await, [0, 3, 0, 0]);
    // Before 6 on Monday nothing; at 6 rep A (back) and rep B, never the manager or the Admin.
    at(h, ist((2026, 12, 28), 5, 55));
    run_jobs(h).await;
    assert_eq!(counts().await, [0, 3, 0, 0]);
    at(h, ist((2026, 12, 28), 6, 5));
    run_jobs(h).await;
    assert_eq!(
        counts().await,
        [6, 3, 0, 0],
        "rep B's three are still on Today"
    );
    // Asking from Today: not the manager, and not the Admin either.
    for who in [w.lead, w.admin] {
        let (st, _) = send(h, Method::POST, "/api/sales/today/top-up", who, None).await;
        assert_eq!(st, StatusCode::NOT_FOUND);
    }
}

// ---------------------------------------------------------------------------------------------
// (f) Five tries, then a colleague
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn five_no_answers_logged_by_hand_pass_the_lead_to_a_colleague(pool: PgPool) {
    let (g, _) = day_world(pool).await;
    let (h, w) = (&g.h, &g.w);
    let rep = w.rep_a;
    set_day(h, w, rep, json!({ "target": 1 })).await;
    at(h, ist(MON, 6, 5));
    run_jobs(h).await;
    let p: Uuid = sqlx::query_scalar("select id from app.sales_people where owner_id = $1")
        .bind(rep.as_uuid())
        .fetch_one(&h.db.admin)
        .await
        .unwrap();
    let p = SalesPersonId(p);
    let name = "Lead 00";

    // Try 1 on Monday; then NR again each time Today brings it back (the same status: each is
    // another call and another try).
    at(h, ist(MON, 10, 0));
    by_hand(h, rep, p, json!({ "code": "NR" })).await;
    for n in 2..=5 {
        let (code, tries, next, parked, _) = lead_row(h, p).await;
        assert_eq!((code.as_str(), tries, parked), ("NR", n - 1, false));
        let next = next.expect("a next try");
        // Not on Today the day before; in Try again on the day.
        at(h, next - chrono::Duration::days(1));
        assert!(
            !walk(&today(h, rep).await).contains(&p.as_uuid()),
            "try {n}"
        );
        at(h, next);
        let t = today(h, rep).await;
        assert_eq!(names(&t, "retry"), [name], "try {n}: {t}");
        assert_eq!(item(&t, name)["reason"], format!("attempt {n} of 5"));
        by_hand(h, rep, p, json!({ "code": "NR" })).await;
    }
    assert_eq!(calls_of(h, p).await.len(), 5);
    let (_, tries, next, parked, owner) = lead_row(h, p).await;
    assert_eq!((tries, next, parked), (5, None, true));
    assert_eq!(owner, Some(rep.as_uuid()), "parked until the job runs");
    run_due(h).await;

    // Rep B has it now, fresh for them, and finds it in Try again on their next working day.
    let (_, tries, next, parked, owner) = lead_row(h, p).await;
    assert_eq!((owner, tries, parked), (Some(w.rep_b.as_uuid()), 0, false));
    let owners: Vec<String> = sqlx::query_scalar(
        "select summary from app.sales_timeline where person_id = $1 and kind = 'owner' \
         order by at, created_at",
    )
    .bind(p.as_uuid())
    .fetch_all(&h.db.admin)
    .await
    .unwrap();
    assert_eq!(
        owners,
        [
            "Shared out for today",
            "No answer 5 times; moved from Ravi Rep to Rina Rep"
        ]
    );
    let (st, _) = send(h, Method::GET, &format!("/api/sales/people/{p}"), rep, None).await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    at(h, next.expect("rep B's try") + chrono::Duration::hours(10));
    let t = today(h, w.rep_b).await;
    assert_eq!(names(&t, "retry"), [name], "{t}");
    assert_eq!(item(&t, name)["reason"], "attempt 1 of 5");
}

// ---------------------------------------------------------------------------------------------
// (g) Book meeting: reminders to the lead only
// ---------------------------------------------------------------------------------------------

/// (key, channel, due, state, reason) of a meeting's reminders, soonest first.
async fn reminders(
    h: &Harness,
    meeting: &str,
) -> Vec<(String, String, DateTime<Utc>, String, Option<String>)> {
    sqlx::query_as(
        "select reminder_key, channel, due_at, state, reason from app.sales_meeting_reminders \
         where meeting_id = $1::uuid order by due_at, channel",
    )
    .bind(meeting)
    .fetch_all(&h.db.admin)
    .await
    .unwrap()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_booked_meeting_reminds_the_lead_only_and_follows_the_meeting(pool: PgPool) {
    let (g, s) = day_world(pool).await;
    let (h, w) = (&g.h, &g.w);
    let rep = w.rep_a;
    let p = lead_of(h, w, rep, "Anita Rao", "+919876501234").await;
    let opted_out = lead_of(h, w, rep, "Rohan Shah", "+919876501299").await;

    // Booked on Monday at 10:30 for Thursday at 3 pm: three days before (Monday 10:00) has passed.
    at(h, ist(MON, 10, 30));
    let thu = ist((2026, 12, 24), 15, 0);
    let m = book(&g, &s, p, thu).await;
    let keys: Vec<(String, String)> = reminders(h, &m)
        .await
        .into_iter()
        .map(|r| (r.0, r.1))
        .collect();
    assert_eq!(
        keys,
        [
            ("on-the-day".into(), "email".into()),
            ("on-the-day".into(), "whatsapp".into()),
            ("shortly-before".into(), "email".into()),
            ("shortly-before".into(), "whatsapp".into()),
        ]
    );
    // Moved to Friday: its reminders move with it, and three days before (Tuesday 10:00) is
    // ahead again, so it is back.
    let fri = ist((2026, 12, 25), 15, 0);
    let res = g
        .req(
            Method::PATCH,
            &format!("/api/sales/meetings/{m}"),
            &s,
            None,
            Some(json!({ "at": fri })),
        )
        .await;
    assert_eq!(res.status(), StatusCode::OK);
    let dues: Vec<DateTime<Utc>> = reminders(h, &m).await.into_iter().map(|r| r.2).collect();
    assert_eq!(
        dues,
        [
            ist(TUE, 10, 0),
            ist(TUE, 10, 0),
            ist((2026, 12, 25), 9, 0),
            ist((2026, 12, 25), 9, 0),
            ist((2026, 12, 25), 14, 0),
            ist((2026, 12, 25), 14, 0)
        ]
    );
    let other = book(&g, &s, opted_out, ist((2026, 12, 25), 16, 0)).await;
    // That lead opts out of email and WhatsApp after the booking (a booking itself is refused
    // to an email opt-out: the invitation is an email).
    sqlx::query(
        "update app.sales_people set email_opt_out = true, whatsapp_opt_out = true where id = $1",
    )
    .bind(opted_out.as_uuid())
    .execute(&h.db.admin)
    .await
    .unwrap();

    // Tuesday 10:00: one email, to the lead only, from the rep's Gmail; WhatsApp waits for
    // Meta's approval; nothing to the opted-out lead.
    let mails_before = g.mail.sent().len();
    at(h, ist(TUE, 10, 0));
    run_due(h).await;
    let sent: Vec<_> = g.mail.sent().into_iter().skip(mails_before).collect();
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert_eq!(sent[0].1.to, ["anita.rao@lead.example"]);
    assert_eq!(sent[0].1.from_addr, "ravi@xperie.nz");
    assert!(h.wa.named_templates().is_empty());
    // Thursday morning, the old time: nothing. Friday 9:00: the day's one.
    at(h, ist((2026, 12, 24), 9, 0));
    run_due(h).await;
    assert_eq!(g.mail.sent().len(), mails_before + 1);
    at(h, ist((2026, 12, 25), 9, 0));
    run_due(h).await;
    assert_eq!(g.mail.sent().len(), mails_before + 2);
    assert!(h.wa.named_templates().is_empty());
    let states: Vec<(String, String)> = reminders(h, &other)
        .await
        .into_iter()
        .filter(|r| r.0 != "shortly-before")
        .map(|r| (r.1, r.3))
        .collect();
    assert_eq!(
        states,
        [
            ("email".into(), "skipped".into()),
            ("whatsapp".into(), "skipped".into()),
            ("email".into(), "skipped".into()),
            ("whatsapp".into(), "skipped".into())
        ]
    );
    // Cancelled before the hour: the last reminders are cancelled and never go.
    let res = g
        .req(
            Method::DELETE,
            &format!("/api/sales/meetings/{m}"),
            &s,
            None,
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    at(h, ist((2026, 12, 25), 14, 0));
    run_due(h).await;
    assert_eq!(g.mail.sent().len(), mails_before + 2);
    let last: Vec<String> = reminders(h, &m)
        .await
        .into_iter()
        .filter(|r| r.0 == "shortly-before")
        .map(|r| r.3)
        .collect();
    assert_eq!(last, ["cancelled", "cancelled"]);
    // Nobody in the studio was sent a reminder: every reminder email went to a lead.
    assert!(
        g.mail
            .sent()
            .iter()
            .all(|(_, m)| m.to.iter().all(|a| a.ends_with("@lead.example"))),
        "{:?}",
        g.mail.sent()
    );
}

// ---------------------------------------------------------------------------------------------
// (h) Another rep's leads
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_rep_never_sees_or_touches_another_reps_lead(pool: PgPool) {
    let (g, s) = day_world(pool).await;
    let (h, w) = (&g.h, &g.w);
    let theirs = lead_of(h, w, w.rep_b, "Rina Lead", "+919811199999").await;
    at(h, ist(MON, 10, 0));
    // Reads: absent.
    let one = format!("/api/sales/people/{theirs}");
    for uri in [
        one.clone(),
        format!("{one}/timeline"),
        format!("{one}/calls"),
        format!("/api/sales/whatsapp/{theirs}"),
        format!("/api/sales/email/{theirs}"),
        format!("/api/sales/meetings?person_id={theirs}"),
    ] {
        let (st, b) = send(h, Method::GET, &uri, w.rep_a, None).await;
        assert_eq!(st, StatusCode::NOT_FOUND, "{uri}: {b}");
    }
    let (_, list) = send(h, Method::GET, "/api/sales/people?q=Rina", w.rep_a, None).await;
    assert_eq!(list["items"], json!([]), "{list}");
    assert!(!walk(&today(h, w.rep_a).await).contains(&theirs.as_uuid()));
    // Writes: absent too, and a bulk change leaves it out.
    refused_writes(&g, w.rep_a, theirs, &s).await;
    let (st, b) = send(
        h,
        Method::POST,
        "/api/sales/people/bulk",
        w.rep_a,
        Some(json!({ "ids": [theirs], "change": { "kind": "status", "code": "NI" } })),
    )
    .await;
    assert_eq!(
        (st, b["changed"].clone()),
        (StatusCode::OK, json!(0)),
        "{b}"
    );
    assert_eq!(lead_row(h, theirs).await.0, "FU");
    assert!(calls_of(h, theirs).await.is_empty());

    // Booked by rep B and handed to the closer: in rep B's Booked by me, never in rep A's.
    set_closer(h, w, w.lead).await;
    by_hand(h, w.rep_b, theirs, json!({ "code": "DC" })).await;
    run_due(h).await;
    let (_, a) = send(
        h,
        Method::GET,
        "/api/sales/people?booked_by_me=true",
        w.rep_a,
        None,
    )
    .await;
    assert_eq!(a["items"], json!([]), "{a}");
    let (_, b) = send(
        h,
        Method::GET,
        "/api/sales/people?booked_by_me=true",
        w.rep_b,
        None,
    )
    .await;
    assert_eq!(b["total"], 1, "{b}");
    let (st, _) = send(h, Method::GET, &one, w.rep_a, None).await;
    assert_eq!(st, StatusCode::NOT_FOUND);
}
