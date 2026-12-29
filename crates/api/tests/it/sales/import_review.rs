//! Sales CRM lane F: the review queue of an import.

use axum::http::{Method, StatusCode};
use db::sales::testing as fx;
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

use super::imports::{Lane, main_phone, person_text, setup};

/// An import in which four rows wait for the sales lead, one of each kind, and one row is fine.
/// The fourth has an email that is no email and only a landline: it waits for the email, and
/// can never be added (no mobile, the owner, 23 Dec).
struct Raised {
    l: Lane,
    /// Anita Rao, at CB, found by email (the file says Not interested).
    anita: Uuid,
    /// Dev Mehta, found by phone (the file calls the number Zed Quartz's).
    dev: Uuid,
    /// The older and the newer Meera Nair.
    older: Uuid,
    newer: Uuid,
    token: String,
}

const REVIEW_CSV: &str = "KDM Name,Contact No,Email Id,Status,Company name\n\
Anita Rao,98765 00999,anita@review.example,Not interested,Review Co\n\
Zed Quartz,98765 00777,,,\n\
Meera Nair,98765 00888,meera@review.example,,\n\
Landline Person,080 4123 4567,not-an-email,,\n\
Fine Person,98765 00555,fine@review.example,,\n";

async fn existing(
    l: &Lane,
    name: &str,
    status: &str,
    email: Option<&str>,
    phone: Option<&str>,
) -> Uuid {
    let mut c = l.h.db.admin.acquire().await.unwrap();
    let id = fx::person_alone(&mut c, l.w.studio, None, name, status, phone)
        .await
        .unwrap();
    if let Some(e) = email {
        sqlx::query("update app.sales_people set email = $2::citext where id = $1")
            .bind(id.as_uuid())
            .bind(e)
            .execute(&mut *c)
            .await
            .unwrap();
    }
    id.as_uuid()
}

async fn raised(pool: PgPool) -> Raised {
    let l = setup(pool).await;
    let anita = existing(&l, "Anita Rao", "CB", Some("anita@review.example"), None).await;
    let dev = existing(&l, "Dev Mehta", "UNKNOWN", None, Some("+919876500777")).await;
    let older = existing(
        &l,
        "Meera Nair",
        "UNKNOWN",
        Some("meera@review.example"),
        None,
    )
    .await;
    let newer = existing(&l, "Meera Nair", "UNKNOWN", None, Some("+919876500888")).await;
    let v = l
        .import(
            "review.csv",
            REVIEW_CSV.as_bytes().to_vec(),
            "Review list",
            false,
        )
        .await;
    assert_eq!(v["state"], "done", "{v}");
    let token = v["id"].as_str().unwrap().to_string();
    Raised {
        l,
        anita,
        dev,
        older,
        newer,
        token,
    }
}

impl Raised {
    fn uri(&self) -> String {
        format!("/api/sales/imports/{}/review", self.token)
    }

    async fn decide(&self, n: i32, decision: &str) -> (StatusCode, Value) {
        self.l
            .call(
                Method::POST,
                &format!("{}/{n}", self.uri()),
                &self.l.lead,
                Some(json!({ "decision": decision })),
            )
            .await
    }

    async fn view(&self) -> Value {
        self.l
            .get(&format!("/api/sales/imports/{}", self.token), &self.l.lead)
            .await
            .1
    }
}

fn choices(item: &Value) -> Vec<&str> {
    item["choices"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c.as_str().unwrap())
        .collect()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn each_review_reason_is_raised_by_its_case(pool: PgPool) {
    let r = raised(pool).await;
    let v = r.view().await;
    assert_eq!(
        (v["created"].as_i64(), v["review"].as_i64()),
        (Some(1), Some(4)),
        "{v}"
    );
    assert_eq!(v["review_open"], 4);

    let (st, page) = r.l.get(&r.uri(), &r.l.lead).await;
    assert_eq!(st, StatusCode::OK, "{page}");
    let items = page["items"].as_array().unwrap();
    let reasons: Vec<&str> = items
        .iter()
        .map(|i| i["reason"].as_str().unwrap())
        .collect();
    assert_eq!(
        reasons,
        [
            "status_would_change",
            "name_differs_on_phone_match",
            "matches_two_people",
            "bad_email"
        ]
    );
    let ns: Vec<i64> = items.iter().map(|i| i["n"].as_i64().unwrap()).collect();
    assert_eq!(
        ns,
        [2, 3, 4, 5],
        "the row's number in the file; the header is row 1"
    );
    assert!(
        items
            .iter()
            .all(|i| !i["reason_words"].as_str().unwrap().is_empty())
    );

    // The incoming data and the people it might be, both sides.
    let status = &items[0];
    assert_eq!(status["incoming"]["name"], "Anita Rao");
    assert_eq!(status["incoming"]["status"], "NI");
    assert_eq!(status["matches"].as_array().unwrap().len(), 1);
    assert_eq!(status["matches"][0]["id"], r.anita.to_string());
    assert_eq!(status["matches"][0]["status"], "CB");
    assert_eq!(choices(status), ["merge", "create", "skip"]);

    let name = &items[1];
    assert_eq!(name["incoming"]["name"], "Zed Quartz");
    assert_eq!(name["matches"][0]["id"], r.dev.to_string());
    assert_eq!(name["matches"][0]["name"], "Dev Mehta");

    let two = &items[2];
    let ids: Vec<&str> = two["matches"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["id"].as_str().unwrap())
        .collect();
    assert_eq!(
        ids,
        [r.older.to_string(), r.newer.to_string()],
        "oldest first"
    );
    assert_eq!(choices(two), ["merge", "create", "mark_repeat", "skip"]);

    let bad = &items[3];
    assert_eq!(bad["incoming"]["raw_email"], "not-an-email");
    assert!(bad["matches"].as_array().unwrap().is_empty());
    assert_eq!(choices(bad), ["create", "skip"]);

    // Nothing waiting was written.
    assert_eq!(
        r.l.count("select count(*) from app.sales_people where name = 'Zed Quartz'")
            .await,
        0
    );
    // The page after the last row is empty.
    let (_, none) = r.l.get(&format!("{}?cursor=5", r.uri()), &r.l.lead).await;
    assert!(none["items"].as_array().unwrap().is_empty());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn merge_create_and_skip_each_do_what_they_say(pool: PgPool) {
    let r = raised(pool).await;

    // Merge: the file's status is taken, the empty fields are filled, the list is stamped.
    let (st, d) = r.decide(2, "merge").await;
    assert_eq!(st, StatusCode::OK, "{d}");
    assert_eq!(d["outcome"], "merged");
    assert_eq!(d["person_id"], r.anita.to_string());
    assert_eq!(
        person_text(&r.l, "anita@review.example", "status")
            .await
            .as_deref(),
        Some("NI")
    );
    assert_eq!(
        main_phone(&r.l, "anita@review.example").await,
        "+919876500999"
    );
    assert_eq!(
        r.l.count(&format!(
            "select count(*) from app.sales_people p join app.sales_lists l on l.id = p.list_id \
             where p.id = '{}' and l.name = 'Review list'",
            r.anita
        ))
        .await,
        1
    );
    assert_eq!(
        r.l.count(&format!(
            "select count(*) from app.sales_timeline where person_id = '{}' and kind = 'status'",
            r.anita
        ))
        .await,
        1,
        "the status change is on the timeline"
    );

    // Create: a new person, though the number was Dev Mehta's. Dev is untouched.
    let (st, d) = r.decide(3, "create").await;
    assert_eq!(st, StatusCode::OK, "{d}");
    assert_eq!(d["outcome"], "created");
    let zed = d["person_id"].as_str().unwrap().to_string();
    assert_ne!(zed, r.dev.to_string());
    assert_eq!(
        r.l.count(
            "select count(*) from app.sales_people where name = 'Zed Quartz' and owner_id is null"
        )
        .await,
        1
    );
    assert_eq!(
        r.l.count(&format!(
            "select count(*) from app.sales_people where id = '{}' and name = 'Dev Mehta' and list_id is null",
            r.dev
        ))
        .await,
        1
    );

    // Skip: nothing is written.
    let before = r.l.count("select count(*) from app.sales_people").await;
    let (st, d) = r.decide(4, "skip").await;
    assert_eq!(
        (st, d["outcome"].as_str()),
        (StatusCode::OK, Some("skipped"))
    );
    assert_eq!(
        r.l.count("select count(*) from app.sales_people").await,
        before
    );

    // Only a landline: it cannot be added (the owner, 23 Dec), and still waits.
    let (st, e) = r.decide(5, "create").await;
    assert_eq!(
        (st, e["error"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("no_mobile"))
    );
    assert_eq!(
        r.l.count("select count(*) from app.sales_people where name = 'Landline Person'")
            .await,
        0
    );
    let (st, _) = r.decide(5, "skip").await;
    assert_eq!(st, StatusCode::OK);

    let v = r.view().await;
    assert_eq!(v["review_open"], 0);
    // Fine Person, then the one created and one merged by decision; two skipped.
    assert_eq!(
        (v["created"].as_i64(), v["merged"].as_i64()),
        (Some(2), Some(1)),
        "{v}"
    );
    assert_eq!(v["skipped_other"], 2);
    // The people the decisions made are the import's people (so an undo reaches them).
    let (_, created) =
        r.l.get(&format!("/api/sales/imports/{}/people", r.token), &r.l.lead)
            .await;
    assert_eq!(created["items"].as_array().unwrap().len(), 2);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn mark_repeat_sets_re_on_the_newer_person(pool: PgPool) {
    let r = raised(pool).await;
    // Only a row that fits two people offers it.
    let (st, e) = r.decide(2, "mark_repeat").await;
    assert_eq!(
        (st, e["error"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("not_allowed"))
    );
    let (st, d) = r.decide(4, "mark_repeat").await;
    assert_eq!(st, StatusCode::OK, "{d}");
    assert_eq!(d["person_id"], r.older.to_string(), "merged into the older");
    let status = |id: Uuid| {
        let l = &r.l;
        async move {
            sqlx::query_scalar::<_, String>("select status from app.sales_people where id = $1")
                .bind(id)
                .fetch_one(&l.h.db.admin)
                .await
                .unwrap()
        }
    };
    assert_eq!(status(r.newer).await, "RE");
    assert_eq!(status(r.older).await, "UNKNOWN");
    assert_eq!(
        r.l.count(&format!(
            "select count(*) from app.sales_people p join app.sales_lists l on l.id = p.list_id \
             where p.id = '{}' and l.name = 'Review list'",
            r.older
        ))
        .await,
        1,
        "the older one is stamped with the list"
    );
    assert_eq!(
        r.l.count(&format!(
            "select count(*) from app.sales_timeline where person_id = '{}' and kind = 'status' \
             and data ?& array['no_call', 'import']",
            r.newer
        ))
        .await,
        1,
        "the RE is the file's, no call (round 7, 3.3)"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_decided_row_cannot_be_decided_again(pool: PgPool) {
    let r = raised(pool).await;
    let (st, _) = r.decide(4, "skip").await;
    assert_eq!(st, StatusCode::OK);
    let (st, e) = r.decide(4, "create").await;
    assert_eq!(
        (st, e["error"].as_str()),
        (StatusCode::CONFLICT, Some("already_decided"))
    );
    // A row that was never in the queue is not found; one that was not doubtful was decided.
    let (st, _) = r.decide(99, "skip").await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    let (st, e) = r.decide(6, "skip").await;
    assert_eq!(
        (st, e["error"].as_str()),
        (StatusCode::CONFLICT, Some("already_decided"))
    );
    // A row of nobody known has nobody to merge into.
    let (st, e) = r.decide(5, "merge").await;
    assert_eq!(
        (st, e["error"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("not_allowed"))
    );
    // Still waiting after a refusal.
    let (_, page) = r.l.get(&r.uri(), &r.l.lead).await;
    let ns: Vec<i64> = page["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["n"].as_i64().unwrap())
        .collect();
    assert_eq!(ns, [2, 3, 5]);
    // A rep decides nothing.
    let rep = r.l.h.session_for(r.l.w.rep_a).await;
    let (st, _) =
        r.l.call(
            Method::POST,
            &format!("{}/2", r.uri()),
            &rep,
            Some(json!({ "decision": "merge" })),
        )
        .await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    // An unknown decision is a bad request, not a guess.
    let (st, _) =
        r.l.call(
            Method::POST,
            &format!("{}/2", r.uri()),
            &r.l.lead,
            Some(json!({ "decision": "delete" })),
        )
        .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
}

/// "Merge" taking the file's status, on a lead the row gives only the company's number (review, 23 Dec):
/// the status is written first and the numbers settled after, so the lead ends NNF, not open at
/// the file's status with no number to call.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_merge_that_takes_the_files_status_still_closes_a_lead_with_no_mobile(pool: PgPool) {
    let l = setup(pool).await;
    let ravi = existing(&l, "Ravi Office", "FU", Some("ravi@review.example"), None).await;
    let v = l
        .import(
            "office.csv",
            b"KDM Name,Corporate Ph no,Email Id,Status,Company name\n\
Ravi Office,98765 00999,ravi@review.example,No response,\n"
                .to_vec(),
            "Office list",
            false,
        )
        .await;
    assert_eq!(v["review_open"], 1, "{v}");
    let token = v["id"].as_str().unwrap().to_string();
    let (st, d) = l
        .call(
            Method::POST,
            &format!("/api/sales/imports/{token}/review/2"),
            &l.lead,
            Some(json!({ "decision": "merge" })),
        )
        .await;
    assert_eq!(
        (st, d["outcome"].as_str()),
        (StatusCode::OK, Some("merged")),
        "{d}"
    );
    let (status, lane, why): (String, String, Option<String>) =
        sqlx::query_as("select status, lane, lost_reason from app.sales_people where id = $1")
            .bind(ravi)
            .fetch_one(&l.h.db.admin)
            .await
            .unwrap();
    assert_eq!(
        (status.as_str(), lane.as_str(), why.as_deref()),
        ("NNF", "closed", Some("No mobile number to call"))
    );
    // The file's status, then the close: the history says both, in that order.
    let tos: Vec<Option<String>> = sqlx::query_scalar(
        "select data ->> 'to' from app.sales_timeline where person_id = $1 and kind = 'status' \
         order by at, id",
    )
    .bind(ravi)
    .fetch_all(&l.h.db.admin)
    .await
    .unwrap();
    assert_eq!(tos, vec![Some("NR".into()), Some("NNF".into())]);
}

/// Round 7, 3.3 (sdr #8): "Merge" taking the file's status (here a meeting booked) is the file's,
/// not a call or a booking by the sales lead who merged it: the entry is marked `no_call` and
/// `import`, and their My numbers and the team numbers count no call and no meeting.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_merge_that_takes_the_files_meeting_counts_no_call_or_meeting_for_the_importer(
    pool: PgPool,
) {
    let l = setup(pool).await;
    let kabir = existing(
        &l,
        "Kabir Shah",
        "CB",
        Some("kabir@review.example"),
        Some("+919876500202"),
    )
    .await;
    let v = l
        .import(
            "meeting.csv",
            b"KDM Name,Contact No,Email Id,Status,Meeting Date,Meeting Time,Company name\n\
Kabir Shah,98765 00202,kabir@review.example,Meeting scheduled,15/01/2027,11:30,\n"
                .to_vec(),
            "Meeting list",
            false,
        )
        .await;
    assert_eq!(v["review_open"], 1, "{v}");
    let token = v["id"].as_str().unwrap().to_string();
    let (st, d) = l
        .call(
            Method::POST,
            &format!("/api/sales/imports/{token}/review/2"),
            &l.lead,
            Some(json!({ "decision": "merge" })),
        )
        .await;
    assert_eq!(
        (st, d["outcome"].as_str()),
        (StatusCode::OK, Some("merged")),
        "{d}"
    );
    let status: String = sqlx::query_scalar("select status from app.sales_people where id = $1")
        .bind(kabir)
        .fetch_one(&l.h.db.admin)
        .await
        .unwrap();
    assert_eq!(status, "MS");
    assert_eq!(
        l.count(&format!(
            "select count(*) from app.sales_timeline where person_id = '{kabir}' \
             and kind = 'status' and data ->> 'to' = 'MS' and data ?& array['no_call', 'import']"
        ))
        .await,
        1
    );
    // The harness clock is 1 Dec: the merge is today's.
    let (st, m) = l
        .get(
            "/api/sales/numbers/rep?from=2026-12-01&to=2026-12-01",
            &l.lead,
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{m}");
    assert_eq!(
        (
            &m["report"]["dials"],
            &m["period"]["totals"]["calls"],
            &m["period"]["results"]["meetings_booked"]
        ),
        (&json!(0), &json!(0), &json!(0)),
        "{m}"
    );
    let (st, t) = l
        .get(
            "/api/sales/numbers?by=rep&from=2026-12-01&to=2026-12-01",
            &l.lead,
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{t}");
    assert_eq!(t["totals"]["meetings"], 0, "{t}");
}
