//! The client's email rules (owner's decisions, 23 Dec 2026, plan "sales rules" D): Mail brochure
//! and Meeting scheduled need an email on every rep path; an email can ride with the save; the
//! reminder list, "Client won't share an email" and the People filter.

use axum::http::{Method, StatusCode};
use db::sales::testing::{self as fx, SalesWorld};
use domain::ids::UserId;
use domain::sales::ids::SalesPersonId;
use serde_json::{Value, json};
use sqlx::PgPool;

use super::people::{person_of, send, setup};
use crate::common::*;

const FAR: &str = "2027-01-15";
const MEETING: &str = "2027-01-15T06:00:00Z";
const SENTENCE: &str = "Add the client's email first: Mail brochure and Meeting scheduled need it.";

/// A lead of rep A with a number and no email.
async fn lead(h: &Harness, w: &SalesWorld, name: &str, status: &str) -> SalesPersonId {
    person_of(
        h,
        w,
        w.rep_a,
        &format!("{name} Co"),
        name,
        status,
        "+919876501234",
    )
    .await
}

/// A lead of `owner` with no number (a status by hand is then a plain change, no call).
async fn lead_without_number(
    h: &Harness,
    w: &SalesWorld,
    owner: UserId,
    name: &str,
    status: &str,
) -> SalesPersonId {
    let mut c = h.db.admin.acquire().await.unwrap();
    fx::person_alone(&mut c, w.studio, Some(owner), name, status, None)
        .await
        .unwrap()
}

async fn set_email(h: &Harness, p: SalesPersonId, email: Option<&str>, bounced: bool) {
    sqlx::query("update app.sales_people set email = $2, email_bounced = $3 where id = $1")
        .bind(p.as_uuid())
        .bind(email)
        .bind(bounced)
        .execute(&h.db.admin)
        .await
        .unwrap();
}

/// (status, email, calls, timeline entries)
async fn row(h: &Harness, p: SalesPersonId) -> (String, Option<String>, i64, i64) {
    sqlx::query_as(
        "select p.status, p.email::text, \
           (select count(*) from app.sales_calls where person_id = p.id), \
           (select count(*) from app.sales_timeline where person_id = p.id) \
         from app.sales_people p where p.id = $1",
    )
    .bind(p.as_uuid())
    .fetch_one(&h.db.admin)
    .await
    .unwrap()
}

async fn post(h: &Harness, who: UserId, uri: String, body: Value) -> (StatusCode, Value) {
    send(h, who, Method::POST, &uri, Some(body)).await
}

fn refused(st: StatusCode, b: &Value) {
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{b}");
    assert_eq!(b["code"], "email_required", "{b}");
    assert_eq!(b["message"], SENTENCE, "{b}");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_wrap_up_to_mb_or_ms_without_an_email_is_refused_and_nothing_is_saved(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let p = lead(&h, &w, "Anita Rao", "CB").await;
    let before = row(&h, p).await;
    for status in [
        json!({ "code": "MB", "follow_up_on": FAR }),
        json!({ "code": "MS", "meeting_at": MEETING }),
    ] {
        let (st, b) = post(
            &h,
            w.rep_a,
            format!("/api/sales/people/{p}/wrap-up"),
            json!({ "source": "phone", "connected": true, "status": status }),
        )
        .await;
        refused(st, &b);
        assert_eq!(row(&h, p).await, before, "no call, no entry, no status");
    }
    // A meeting's own rule speaks first: no time is that sentence, not the email's.
    let (st, b) = post(
        &h,
        w.rep_a,
        format!("/api/sales/people/{p}/wrap-up"),
        json!({ "source": "phone", "connected": true, "status": { "code": "MS" } }),
    )
    .await;
    assert_eq!(
        (st, b["code"].as_str()),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            Some("meeting_time_required")
        ),
        "{b}"
    );
    // A bounced email is missing too.
    set_email(&h, p, Some("old@anita.example"), true).await;
    let (st, b) = post(
        &h,
        w.rep_a,
        format!("/api/sales/people/{p}/wrap-up"),
        json!({ "source": "phone", "connected": true, "status": { "code": "MB", "follow_up_on": FAR } }),
    )
    .await;
    refused(st, &b);
    // Any other status is never asked for one.
    let (st, b) = post(
        &h,
        w.rep_a,
        format!("/api/sales/people/{p}/wrap-up"),
        json!({ "source": "phone", "connected": true, "status": { "code": "FP", "follow_up_on": FAR } }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_email_typed_in_the_outcome_form_is_saved_with_the_wrap_up(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let p = lead(&h, &w, "Anita Rao", "CB").await;
    set_email(&h, p, Some("old@anita.example"), true).await;
    sqlx::query("update app.sales_people set email_wont_share_at = now() where id = $1")
        .bind(p.as_uuid())
        .execute(&h.db.admin)
        .await
        .unwrap();
    // Not an email: refused, nothing saved.
    let (st, b) = post(
        &h,
        w.rep_a,
        format!("/api/sales/people/{p}/wrap-up"),
        json!({ "source": "phone", "connected": true,
                "status": { "code": "MB", "follow_up_on": FAR, "email": "anita at brightleaf" } }),
    )
    .await;
    assert_eq!(
        (st, b["code"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("invalid_email")),
        "{b}"
    );
    assert!(b["message"].is_string(), "{b}");
    assert_eq!(row(&h, p).await.2, 0, "no call saved");
    let (st, b) = post(
        &h,
        w.rep_a,
        format!("/api/sales/people/{p}/wrap-up"),
        json!({ "source": "phone", "connected": true,
                "status": { "code": "MB", "follow_up_on": FAR, "email": " Anita.Rao@Brightleaf.example " } }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    let (status, email, calls, _) = row(&h, p).await;
    assert_eq!(
        (status.as_str(), email.as_deref(), calls),
        ("MB", Some("anita.rao@brightleaf.example"), 1)
    );
    // As an email edit: marked by hand, not bounced, the "won't share" gone.
    let (bounced, wont, edited): (bool, bool, Vec<String>) = sqlx::query_as(
        "select email_bounced, email_wont_share_at is not null, hand_edited from app.sales_people where id = $1",
    )
    .bind(p.as_uuid())
    .fetch_one(&h.db.admin)
    .await
    .unwrap();
    assert!(!bounced && !wont, "bounced {bounced}, wont {wont}");
    assert!(edited.contains(&"email".to_string()), "{edited:?}");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_status_by_hand_and_the_table_cell_follow_the_same_rule(pool: PgPool) {
    // The table's Status cell and the lead page's "Log an outcome" post the same request.
    let (h, w) = setup(pool).await;
    let with_number = lead(&h, &w, "Anita Rao", "FU").await;
    let no_number = lead_without_number(&h, &w, w.rep_a, "Bharat Das", "FU").await;
    for p in [with_number, no_number] {
        let before = row(&h, p).await;
        let (st, b) = post(
            &h,
            w.rep_a,
            format!("/api/sales/people/{p}/status"),
            json!({ "code": "MS", "meeting_at": MEETING }),
        )
        .await;
        refused(st, &b);
        assert_eq!(row(&h, p).await, before, "{p}");
        let (st, b) = post(
            &h,
            w.rep_a,
            format!("/api/sales/people/{p}/status"),
            json!({ "code": "MS", "meeting_at": MEETING, "email": "client@example.test" }),
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{b}");
        assert_eq!(b["status"], "MS", "{b}");
        assert_eq!(b["email"], "client@example.test", "{b}");
    }
    // With an email on the lead nothing else is needed.
    let p = lead_without_number(&h, &w, w.rep_a, "Chitra Nair", "FU").await;
    set_email(&h, p, Some("chitra@example.test"), false).await;
    let (st, b) = post(
        &h,
        w.rep_a,
        format!("/api/sales/people/{p}/status"),
        json!({ "code": "MB", "follow_up_on": FAR }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    // An opted-out email still counts as one.
    let p = lead_without_number(&h, &w, w.rep_a, "Dev Patel", "FU").await;
    set_email(&h, p, Some("dev@example.test"), false).await;
    sqlx::query("update app.sales_people set email_opt_out = true where id = $1")
        .bind(p.as_uuid())
        .execute(&h.db.admin)
        .await
        .unwrap();
    let (st, b) = post(
        &h,
        w.rep_a,
        format!("/api/sales/people/{p}/status"),
        json!({ "code": "MB", "follow_up_on": FAR }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn bulk_leaves_out_the_leads_without_an_email_and_changes_the_rest(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let has = lead_without_number(&h, &w, w.rep_a, "Anita Rao", "FU").await;
    set_email(&h, has, Some("anita@example.test"), false).await;
    let none = lead_without_number(&h, &w, w.rep_a, "Bharat Das", "FU").await;
    let bounced = lead_without_number(&h, &w, w.rep_a, "Chitra Nair", "FU").await;
    set_email(&h, bounced, Some("chitra@example.test"), true).await;
    let (st, b) = post(
        &h,
        w.rep_a,
        "/api/sales/people/bulk".into(),
        json!({ "ids": [has, none, bounced],
                "change": { "kind": "status", "code": "MB", "follow_up_on": FAR, "email": "x@example.test" } }),
    )
    .await;
    // A bulk change never carries one lead's email: an `email` sent with it is not written.
    assert_eq!(st, StatusCode::OK, "{b}");
    assert_eq!(row(&h, none).await.1, None, "no email written to many");
    check_bulk(&h, &b, has, none, bounced).await;
}

async fn check_bulk(
    h: &Harness,
    b: &Value,
    has: SalesPersonId,
    none: SalesPersonId,
    bounced: SalesPersonId,
) {
    assert_eq!(b["changed"], 1, "{b}");
    let left: Vec<(String, i64)> = b["left_out"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| {
            (
                l["reason"].as_str().unwrap().to_string(),
                l["count"].as_i64().unwrap(),
            )
        })
        .collect();
    assert_eq!(left, [("needs_email".to_string(), 2)], "{b}");
    let msg = b["left_out"][0]["message"].as_str().unwrap();
    assert!(
        msg.contains("have no email (Mail brochure and Meeting scheduled need one)"),
        "{msg}"
    );
    assert_eq!(row(h, has).await.0, "MB");
    assert_eq!(row(h, none).await.0, "FU");
    assert_eq!(row(h, bounced).await.0, "FU");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn changing_an_outcome_to_mb_needs_the_email_and_can_carry_it(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let p = lead(&h, &w, "Anita Rao", "UNKNOWN").await;
    let (st, b) = post(
        &h,
        w.rep_a,
        format!("/api/sales/people/{p}/wrap-up"),
        json!({ "source": "phone", "connected": true, "status": { "code": "CB", "follow_up_on": FAR } }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    let entry: uuid::Uuid = sqlx::query_scalar(
        "select id from app.sales_timeline where person_id = $1 and kind = 'call' order by at desc limit 1",
    )
    .bind(p.as_uuid())
    .fetch_one(&h.db.admin)
    .await
    .unwrap();
    let uri = format!("/api/sales/timeline/{entry}");
    let (st, b) = send(
        &h,
        w.rep_a,
        Method::PATCH,
        &uri,
        Some(json!({ "status": { "code": "MB", "follow_up_on": FAR } })),
    )
    .await;
    refused(st, &b);
    assert_eq!(row(&h, p).await.0, "CB");
    let (st, b) = send(
        &h,
        w.rep_a,
        Method::PATCH,
        &uri,
        Some(json!({ "status": { "code": "MB", "follow_up_on": FAR, "email": "anita@example.test" } })),
    )
    .await;
    assert!(st.is_success(), "{st}: {b}");
    let (status, email, _, _) = row(&h, p).await;
    assert_eq!(
        (status.as_str(), email.as_deref()),
        ("MB", Some("anita@example.test"))
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_import_may_bring_mb_and_ms_without_an_email_and_they_join_the_reminder(pool: PgPool) {
    let l = super::imports::setup(pool).await;
    let csv = "KDM Name,Company name,Contact No,Status,Follow Up Date,Meeting Date,Meeting Time\n\
               Ira Sen,Sen Textiles,98765 00201,MB,15/01/2027,,\n\
               Kabir Shah,Shah Steel,98765 00202,MS,,15/01/2027,11:30\n";
    let v = l
        .import(
            "email_rules.csv",
            csv.as_bytes().to_vec(),
            "Brochure asks",
            false,
        )
        .await;
    assert_eq!(v["state"], "done", "{v}");
    let got: Vec<(String, String, Option<String>)> =
        sqlx::query_as("select name, status, email::text from app.sales_people order by name")
            .fetch_all(&l.h.db.admin)
            .await
            .unwrap();
    assert_eq!(
        got,
        [
            ("Ira Sen".to_string(), "MB".to_string(), None),
            ("Kabir Shah".to_string(), "MS".to_string(), None)
        ],
        "{v}"
    );
    // Given to a rep, they are on the rep's reminder.
    sqlx::query("update app.sales_people set owner_id = $1")
        .bind(l.w.rep_a.as_uuid())
        .execute(&l.h.db.admin)
        .await
        .unwrap();
    let (st, b) = send(
        &l.h,
        l.w.rep_a,
        Method::GET,
        "/api/sales/me/needs-email",
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    assert_eq!(b["total"], 2, "{b}");
    assert_eq!(b["people"][0]["name"], "Kabir Shah", "meetings first: {b}");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_reminder_lists_my_open_leads_with_no_email_and_only_mine(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let cb = lead_without_number(&h, &w, w.rep_a, "Anita Rao", "CB").await;
    let fp = lead_without_number(&h, &w, w.rep_a, "Bharat Das", "FP").await;
    let dc = lead_without_number(&h, &w, w.rep_a, "Chitra Nair", "DC").await;
    let bounced = lead_without_number(&h, &w, w.rep_a, "Dev Patel", "CB").await;
    set_email(&h, bounced, Some("dev@example.test"), true).await;
    // Not reminded: an email on file (opted out or not), a fresh or closed lead, someone else's.
    let has = lead_without_number(&h, &w, w.rep_a, "Esha Menon", "CB").await;
    set_email(&h, has, Some("esha@example.test"), false).await;
    let _fresh = lead_without_number(&h, &w, w.rep_a, "Farah Khan", "FU").await;
    let _closed = lead_without_number(&h, &w, w.rep_a, "Gita Rao", "NI").await;
    let theirs = lead_without_number(&h, &w, w.rep_b, "Hari Iyer", "CB").await;

    let (st, b) = send(&h, w.rep_a, Method::GET, "/api/sales/me/needs-email", None).await;
    assert_eq!(st, StatusCode::OK, "{b}");
    assert_eq!(b["total"], 4, "{b}");
    let mut names: Vec<&str> = b["people"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["name"].as_str().unwrap())
        .collect();
    names.sort();
    assert_eq!(
        names,
        ["Anita Rao", "Bharat Das", "Chitra Nair", "Dev Patel"]
    );
    let anita = b["people"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == json!(cb))
        .unwrap();
    assert_eq!(anita["status"], "CB");
    assert!(anita["status_label"].is_string(), "{anita}");
    let _ = (fp, dc);

    // Rep B sees only their own, and cannot touch rep A's lead.
    let (_, b) = send(&h, w.rep_b, Method::GET, "/api/sales/me/needs-email", None).await;
    assert_eq!(b["total"], 1, "{b}");
    assert_eq!(b["people"][0]["id"], json!(theirs), "{b}");
    let (st, _) = post(
        &h,
        w.rep_b,
        format!("/api/sales/people/{cb}/email"),
        json!({ "email": "x@example.test" }),
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    let (st, _) = post(
        &h,
        w.rep_b,
        format!("/api/sales/people/{cb}/email-wont-share"),
        json!({}),
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    assert_eq!(row(&h, cb).await.1, None);
    // Someone outside sales has no such list.
    let (st, _) = send(&h, w.artist, Method::GET, "/api/sales/me/needs-email", None).await;
    assert_eq!(st, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn adding_an_email_or_wont_share_takes_the_lead_off_the_reminder(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let a = lead_without_number(&h, &w, w.rep_a, "Anita Rao", "CB").await;
    let b_ = lead_without_number(&h, &w, w.rep_a, "Bharat Das", "DC").await;
    let total = async || -> i64 {
        let (_, b) = send(&h, w.rep_a, Method::GET, "/api/sales/me/needs-email", None).await;
        b["total"].as_i64().unwrap()
    };
    assert_eq!(total().await, 2);
    let (st, b) = post(
        &h,
        w.rep_a,
        format!("/api/sales/people/{a}/email"),
        json!({ "email": "nope" }),
    )
    .await;
    assert_eq!(
        (st, b["code"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("invalid_email")),
        "{b}"
    );
    let (st, b) = post(
        &h,
        w.rep_a,
        format!("/api/sales/people/{a}/email"),
        json!({ "email": "Anita@Example.test" }),
    )
    .await;
    assert_eq!(st, StatusCode::NO_CONTENT, "{b}");
    assert_eq!(row(&h, a).await.1.as_deref(), Some("anita@example.test"));
    assert_eq!(total().await, 1);

    let (st, b) = post(
        &h,
        w.rep_a,
        format!("/api/sales/people/{b_}/email-wont-share"),
        json!({}),
    )
    .await;
    assert_eq!(st, StatusCode::NO_CONTENT, "{b}");
    assert_eq!(total().await, 0);
    let entries: Vec<(String, String)> =
        sqlx::query_as("select kind, summary from app.sales_timeline where person_id = $1")
            .bind(b_.as_uuid())
            .fetch_all(&h.db.admin)
            .await
            .unwrap();
    assert_eq!(
        entries,
        [(
            "change".to_string(),
            "Client won't share an email".to_string()
        )]
    );
    // Said again: nothing more is written.
    let (st, _) = post(
        &h,
        w.rep_a,
        format!("/api/sales/people/{b_}/email-wont-share"),
        json!({}),
    )
    .await;
    assert_eq!(st, StatusCode::NO_CONTENT);
    assert_eq!(row(&h, b_).await.3, 1);
    // An email added later clears it.
    let (st, _) = post(
        &h,
        w.rep_a,
        format!("/api/sales/people/{b_}/email"),
        json!({ "email": "bharat@example.test" }),
    )
    .await;
    assert_eq!(st, StatusCode::NO_CONTENT);
    let wont: bool = sqlx::query_scalar(
        "select email_wont_share_at is not null from app.sales_people where id = $1",
    )
    .bind(b_.as_uuid())
    .fetch_one(&h.db.admin)
    .await
    .unwrap();
    assert!(!wont);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn editing_the_email_on_the_lead_page_clears_bounced(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let p = lead_without_number(&h, &w, w.rep_a, "Anita Rao", "CB").await;
    set_email(&h, p, Some("old@example.test"), true).await;
    let (_, d) = send(
        &h,
        w.rep_a,
        Method::GET,
        &format!("/api/sales/people/{p}"),
        None,
    )
    .await;
    let (st, b) = send(
        &h,
        w.rep_a,
        Method::PATCH,
        &format!("/api/sales/people/{p}"),
        Some(json!({ "updated_at": d["updated_at"], "email": "new@example.test" })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    assert_eq!(b["email_bounced"], false, "{b}");
    let (_, l) = send(&h, w.rep_a, Method::GET, "/api/sales/me/needs-email", None).await;
    assert_eq!(l["total"], 0, "{l}");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_people_list_filters_on_needs_email(pool: PgPool) {
    let (h, w) = setup(pool).await;
    lead_without_number(&h, &w, w.rep_a, "Anita Rao", "CB").await;
    let mb = lead_without_number(&h, &w, w.rep_a, "Bharat Das", "MB").await;
    set_email(&h, mb, Some("bharat@example.test"), true).await;
    let has = lead_without_number(&h, &w, w.rep_a, "Chitra Nair", "DC").await;
    set_email(&h, has, Some("chitra@example.test"), false).await;
    lead_without_number(&h, &w, w.rep_a, "Dev Patel", "FU").await;
    let wont = lead_without_number(&h, &w, w.rep_a, "Esha Menon", "FP").await;
    let (st, _) = post(
        &h,
        w.rep_a,
        format!("/api/sales/people/{wont}/email-wont-share"),
        json!({}),
    )
    .await;
    assert_eq!(st, StatusCode::NO_CONTENT);
    let names = async |f: &str| -> Vec<String> {
        let (st, b) = send(
            &h,
            w.rep_a,
            Method::GET,
            &format!("/api/sales/people?limit=100&f={f}"),
            None,
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{b}");
        let mut n: Vec<String> = b["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p["name"].as_str().unwrap().to_string())
            .collect();
        n.sort();
        n
    };
    assert_eq!(names("needs_email:yes").await, ["Anita Rao", "Bharat Das"]);
    assert_eq!(
        names("needs_email:no").await,
        ["Chitra Nair", "Dev Patel", "Esha Menon"]
    );
}

/// (bounced, won't share) of a lead.
async fn flags(h: &Harness, p: SalesPersonId) -> (bool, bool) {
    sqlx::query_as(
        "select email_bounced, email_wont_share_at is not null from app.sales_people where id = $1",
    )
    .bind(p.as_uuid())
    .fetch_one(&h.db.admin)
    .await
    .unwrap()
}

async fn mark_wont_share(h: &Harness, p: SalesPersonId) {
    sqlx::query("update app.sales_people set email_wont_share_at = now() where id = $1")
        .bind(p.as_uuid())
        .execute(&h.db.admin)
        .await
        .unwrap();
}

/// Review of 23 Dec: a rep who types an address confirms it, so the same address that bounced,
/// typed again on the card, is no longer bounced and the lead leaves the card.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_same_bounced_address_typed_on_the_card_is_confirmed(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let p = lead_without_number(&h, &w, w.rep_a, "Anita Rao", "CB").await;
    set_email(&h, p, Some("anita@example.test"), true).await;
    let (_, l) = send(&h, w.rep_a, Method::GET, "/api/sales/me/needs-email", None).await;
    assert_eq!(l["total"], 1, "{l}");
    let (st, b) = post(
        &h,
        w.rep_a,
        format!("/api/sales/people/{p}/email"),
        json!({ "email": "Anita@Example.test" }),
    )
    .await;
    assert_eq!(st, StatusCode::NO_CONTENT, "{b}");
    assert_eq!(flags(&h, p).await, (false, false));
    let (_, l) = send(&h, w.rep_a, Method::GET, "/api/sales/me/needs-email", None).await;
    assert_eq!(l["total"], 0, "{l}");
}

/// The same address, typed again in the outcome form: the wrap-up saves, and the bounce and the
/// "won't share" are gone.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_same_bounced_address_typed_in_the_wrap_up_is_confirmed(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let p = lead(&h, &w, "Anita Rao", "CB").await;
    set_email(&h, p, Some("anita@example.test"), true).await;
    mark_wont_share(&h, p).await;
    let (st, b) = post(
        &h,
        w.rep_a,
        format!("/api/sales/people/{p}/wrap-up"),
        json!({ "source": "phone", "connected": true,
                "status": { "code": "MB", "follow_up_on": FAR, "email": "anita@example.test" } }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    assert_eq!(row(&h, p).await.0, "MB");
    assert_eq!(flags(&h, p).await, (false, false));
}

/// The lead page's inline edit, with the address it already has: confirmed too.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_same_bounced_address_saved_on_the_lead_page_is_confirmed(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let p = lead_without_number(&h, &w, w.rep_a, "Anita Rao", "CB").await;
    set_email(&h, p, Some("anita@example.test"), true).await;
    mark_wont_share(&h, p).await;
    let (_, d) = send(
        &h,
        w.rep_a,
        Method::GET,
        &format!("/api/sales/people/{p}"),
        None,
    )
    .await;
    let (st, b) = send(
        &h,
        w.rep_a,
        Method::PATCH,
        &format!("/api/sales/people/{p}"),
        Some(json!({ "updated_at": d["updated_at"], "email": "anita@example.test" })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    assert_eq!(flags(&h, p).await, (false, false));
    // Another field saved alone leaves a bounce as it is.
    set_email(&h, p, Some("anita@example.test"), true).await;
    let (_, d) = send(
        &h,
        w.rep_a,
        Method::GET,
        &format!("/api/sales/people/{p}"),
        None,
    )
    .await;
    let (st, b) = send(
        &h,
        w.rep_a,
        Method::PATCH,
        &format!("/api/sales/people/{p}"),
        Some(json!({ "updated_at": d["updated_at"], "job_title": "Head of brand" })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    assert!(flags(&h, p).await.0, "still bounced");
}

/// "Won't share" only where the reminder applies: a lead with a working email, or at a status the
/// card does not cover, or closed, answers 409 `not_needed` and nothing is written.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn wont_share_is_refused_where_no_email_is_needed(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let has = lead_without_number(&h, &w, w.rep_a, "Anita Rao", "CB").await;
    set_email(&h, has, Some("anita@example.test"), false).await;
    let unknown = lead_without_number(&h, &w, w.rep_a, "Bharat Das", "UNKNOWN").await;
    for p in [has, unknown] {
        let (st, b) = post(
            &h,
            w.rep_a,
            format!("/api/sales/people/{p}/email-wont-share"),
            json!({}),
        )
        .await;
        assert_eq!(
            (st, b["code"].as_str()),
            (StatusCode::CONFLICT, Some("not_needed")),
            "{b}"
        );
        assert!(b["message"].is_string(), "{b}");
        assert_eq!(row(&h, p).await.3, 0, "no history entry");
        assert!(!flags(&h, p).await.1, "not marked");
    }
    // Where it applies (a bounced address at a call-back), it is taken.
    set_email(&h, has, Some("anita@example.test"), true).await;
    let (st, b) = post(
        &h,
        w.rep_a,
        format!("/api/sales/people/{has}/email-wont-share"),
        json!({}),
    )
    .await;
    assert_eq!(st, StatusCode::NO_CONTENT, "{b}");
    assert_eq!(row(&h, has).await.3, 1);
}
