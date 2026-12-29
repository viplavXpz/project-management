//! Sales CRM lane F: spreadsheet and Apollo imports (the preview, the job, undo, who may).

use std::sync::Arc;

use api::sales_deps::{SalesDeps, apollo::ApolloDeps};
use api::sales_jobs::{handlers, imports::run_batches, run_once};
use axum::{
    Router,
    body::Body,
    http::{Method, Request, StatusCode, header},
};
use db::sales::testing::{self as fx, SalesWorld};
use domain::clock::Clock;
use domain::sales::ids::SalesPersonId;
use providers::apollo::FakeApollo;
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;
use uuid::Uuid;

use crate::common::*;

/// A studio world with a signed-in sales lead.
pub(crate) struct Lane {
    pub h: Harness,
    pub w: SalesWorld,
    /// The sales lead's session.
    pub lead: String,
    /// The app, with the Apollo of the test (the harness's own by default).
    pub app: Router,
}

pub(crate) async fn setup(pool: PgPool) -> Lane {
    setup_with(pool, |_| {}).await
}

/// [`setup`] with the config changed first.
pub(crate) async fn setup_with(pool: PgPool, tweak: impl FnOnce(&mut api::Config)) -> Lane {
    let h = harness_with(pool, tweak).await;
    let mut c = h.db.admin.acquire().await.unwrap();
    let w = fx::world_in(&h.studio, &mut c, h.roles).await.unwrap();
    drop(c);
    let lead = h.session_for(w.lead).await;
    let app = h.app.clone();
    Lane { h, w, lead, app }
}

impl Lane {
    /// The same studio, with another Apollo behind the app, and behind the jobs (an Apollo
    /// list is read by a job since round 4, 9.6).
    pub(crate) fn with_apollo(mut self, apollo: ApolloDeps) -> Lane {
        let mut state = self.h.state.clone();
        state.sales = Arc::new(SalesDeps {
            apollo: apollo.clone(),
            ..SalesDeps::fake()
        });
        self.app = api::build_app(state);
        self.h.state.sales = Arc::new(SalesDeps {
            apollo,
            ..(*self.h.state.sales).clone()
        });
        self
    }

    pub(crate) async fn send(&self, req: Request<Body>) -> axum::response::Response {
        self.app.clone().oneshot(req).await.unwrap()
    }

    pub(crate) async fn call(
        &self,
        method: Method,
        uri: &str,
        session: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let mut req = Request::builder()
            .method(method)
            .uri(uri)
            .header(header::COOKIE, format!("xp_session={session}"));
        let body = match body {
            Some(b) => {
                req = req.header(header::CONTENT_TYPE, "application/json");
                Body::from(b.to_string())
            }
            None => Body::empty(),
        };
        let res = self.send(req.body(body).unwrap()).await;
        let status = res.status();
        (status, json_or_null(res).await)
    }

    pub(crate) async fn get(&self, uri: &str, session: &str) -> (StatusCode, Value) {
        self.call(Method::GET, uri, session, None).await
    }

    /// Upload a file to the preview.
    pub(crate) async fn upload(
        &self,
        session: &str,
        name: &str,
        bytes: Vec<u8>,
    ) -> (StatusCode, Value) {
        let req = Request::builder()
            .method(Method::POST)
            .uri(format!("/api/sales/imports/preview?file_name={name}"))
            .header(header::COOKIE, format!("xp_session={session}"))
            .header(header::CONTENT_TYPE, "application/octet-stream")
            .body(Body::from(bytes))
            .unwrap();
        let res = self.send(req).await;
        let status = res.status();
        (status, json_or_null(res).await)
    }

    /// Preview an Apollo list: ask, let the job read it, then fetch the preview (round 4, 9.6).
    /// A refusal of the request itself is answered as it is.
    pub(crate) async fn preview_apollo(&self, session: &str, list: &str) -> (StatusCode, Value) {
        let (st, v) = self.start_apollo_preview(session, list).await;
        if st != StatusCode::ACCEPTED {
            return (st, v);
        }
        self.run_jobs().await;
        let token = v["token"].as_str().unwrap().to_string();
        self.get(&format!("/api/sales/imports/{token}/preview"), session)
            .await
    }

    /// Ask for an Apollo list's preview: `202` and its token while the job reads it.
    pub(crate) async fn start_apollo_preview(
        &self,
        session: &str,
        list: &str,
    ) -> (StatusCode, Value) {
        self.call(
            Method::POST,
            "/api/sales/imports/preview",
            session,
            Some(json!({ "apollo_list_id": list })),
        )
        .await
    }

    /// Start a previewed import.
    pub(crate) async fn start(
        &self,
        token: &str,
        list_name: &str,
        keep_without_number: bool,
    ) -> (StatusCode, Value) {
        self.call(
            Method::POST,
            "/api/sales/imports",
            &self.lead,
            Some(json!({
                "token": token,
                "list_name": list_name,
                "keep_without_number": keep_without_number,
                // Every list belongs to one market (22 Dec 2026).
                "market": "india"
            })),
        )
        .await
    }

    /// Run every sales job that is due, until none is.
    pub(crate) async fn run_jobs(&self) {
        while run_once(&self.h.state, &handlers(), 2).await > 0 {}
    }

    /// Upload, start and finish an import; returns the import as the API shows it.
    pub(crate) async fn import(&self, name: &str, bytes: Vec<u8>, list: &str, keep: bool) -> Value {
        let (st, p) = self.upload(&self.lead, name, bytes).await;
        assert_eq!(st, StatusCode::OK, "{p}");
        let token = p["token"].as_str().unwrap().to_string();
        let (st, s) = self.start(&token, list, keep).await;
        assert_eq!(st, StatusCode::ACCEPTED, "{s}");
        self.run_jobs().await;
        let (st, v) = self
            .get(&format!("/api/sales/imports/{token}"), &self.lead)
            .await;
        assert_eq!(st, StatusCode::OK, "{v}");
        v
    }

    /// Start an already previewed import and finish it.
    pub(crate) async fn import_staged(&self, preview: &Value, list: &str) -> Value {
        let token = preview["token"].as_str().unwrap();
        let (st, s) = self.start(token, list, false).await;
        assert_eq!(st, StatusCode::ACCEPTED, "{s}");
        self.run_jobs().await;
        let (_, v) = self
            .get(&format!("/api/sales/imports/{token}"), &self.lead)
            .await;
        v
    }

    pub(crate) async fn count(&self, sql: &str) -> i64 {
        sqlx::query_scalar(sql)
            .fetch_one(&self.h.db.admin)
            .await
            .unwrap()
    }
}

async fn json_or_null(res: axum::response::Response) -> Value {
    let bytes = http_body_util::BodyExt::collect(res.into_body())
        .await
        .unwrap()
        .to_bytes();
    serde_json::from_slice(&bytes).unwrap_or(Value::Null)
}

/// A fixture file of `tests/fixtures/sales`.
pub(crate) fn fixture(name: &str) -> Vec<u8> {
    let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/sales")
        .join(name);
    std::fs::read(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}

/// A person by email.
pub(crate) async fn person_id(l: &Lane, email: &str) -> Uuid {
    sqlx::query_scalar("select id from app.sales_people where email = $1::citext")
        .bind(email)
        .fetch_one(&l.h.db.admin)
        .await
        .unwrap_or_else(|e| panic!("{email}: {e}"))
}

/// A column of a person by email.
pub(crate) async fn person_text(l: &Lane, email: &str, column: &str) -> Option<String> {
    sqlx::query_scalar(&format!(
        "select {column}::text from app.sales_people where email = $1::citext"
    ))
    .bind(email)
    .fetch_one(&l.h.db.admin)
    .await
    .unwrap_or_else(|e| panic!("{email}: {e}"))
}

/// The main number of the person with this email.
pub(crate) async fn main_phone(l: &Lane, email: &str) -> String {
    sqlx::query_scalar(
        "select ph.e164 from app.sales_phones ph join app.sales_people p on p.id = ph.person_id \
         where p.email = $1::citext and ph.is_main",
    )
    .bind(email)
    .fetch_one(&l.h.db.admin)
    .await
    .unwrap_or_else(|e| panic!("{email}: {e}"))
}

/// A generated CSV: `n` people with their own number and email.
pub(crate) fn big_csv(n: usize) -> Vec<u8> {
    let mut out = String::from("KDM Name,Contact No,Email Id,Company name\n");
    for i in 0..n {
        out.push_str(&format!(
            "Person {i} Tester,+91 98765 {:05},person{i}@bulk.example,Company {}\n",
            10_000 + i,
            i % 500
        ));
    }
    out.into_bytes()
}

// ------------------------------------------------------------------------------------------
// Preview
// ------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn preview_maps_the_old_sheet_headers_by_itself(pool: PgPool) {
    let l = setup(pool).await;
    let (st, p) = l
        .upload(&l.lead, "old_sheet_30.csv", fixture("old_sheet_30.csv"))
        .await;
    assert_eq!(st, StatusCode::OK, "{p}");
    assert_eq!(p["rows"], 30);
    let cols = p["columns"].as_array().unwrap();
    assert_eq!(cols.len(), 23);
    let target = |h: &str| {
        cols.iter()
            .find(|c| c["header"] == h)
            .unwrap_or_else(|| panic!("{h}"))["target"]
            .clone()
    };
    assert_eq!(target("KDM Name"), "name");
    assert_eq!(target("Contact No"), "phone");
    assert_eq!(target("Corporate Ph no"), "corporate_phone");
    assert_eq!(target("Email Id"), "email");
    assert_eq!(target("SDR Remarks"), "remarks");
    assert_eq!(target("Date"), "lead_date");
    assert_eq!(target("Follow Up Date"), "follow_up_date");
    assert!(
        cols.iter().all(|c| !c["target"].is_null()),
        "every old label is recognised"
    );
    assert_eq!(cols[7]["sample"][0], "Anita Rao");
    assert_eq!(p["suggested_list_name"], "old_sheet_30");
    assert!(p["token"].is_string());
    // Nothing is written to people by a preview.
    assert_eq!(l.count("select count(*) from app.sales_people").await, 0);
    assert_eq!(
        l.count("select count(*) from app.sales_import_rows").await,
        30
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn preview_counts_new_repeats_and_no_number(pool: PgPool) {
    let l = setup(pool).await;
    let (_, p) = l
        .upload(&l.lead, "old_sheet_30.csv", fixture("old_sheet_30.csv"))
        .await;
    // 24 + the callback person + the Dubai person are new; the file lists row 3 twice; two rows
    // have no number and one a number that is no number: no mobile, left out (the owner, 23 Dec).
    assert_eq!(
        p["counts"],
        json!({ "new": 26, "repeats": 1, "no_number": 3, "review": 0, "empty": 0,
                "in_file": 1, "nothing_new": 0, "remembered": 0 })
    );
    // Someone already here by email turns a new row into a repeat.
    let mut c = l.h.db.admin.acquire().await.unwrap();
    fx::person_alone(&mut c, l.w.studio, None, "Anita Rao", "UNKNOWN", None)
        .await
        .unwrap();
    sqlx::query("update app.sales_people set email = 'anita.rao@brightleaf.example'")
        .execute(&mut *c)
        .await
        .unwrap();
    drop(c);
    let (_, p) = l
        .upload(&l.lead, "old_sheet_30.csv", fixture("old_sheet_30.csv"))
        .await;
    assert_eq!(p["counts"]["new"], 25);
    assert_eq!(p["counts"]["repeats"], 2);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_recount_follows_the_mapping_and_the_switch(pool: PgPool) {
    let l = setup(pool).await;
    let (_, p) = l
        .upload(&l.lead, "old_sheet_30.csv", fixture("old_sheet_30.csv"))
        .await;
    let token = p["token"].as_str().unwrap();
    let uri = format!("/api/sales/imports/{token}/recount");
    // The old switch brings nobody in any more: a row with no mobile is always left out.
    let (st, r) = l
        .call(
            Method::POST,
            &uri,
            &l.lead,
            Some(json!({ "keep_without_number": true })),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{r}");
    assert_eq!(r["counts"]["no_number"], 3);
    assert_eq!(r["counts"]["new"], 26);
    // Ignoring the phone columns leaves everyone without a number.
    let mut mapping: Vec<Value> = p["columns"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["target"].clone())
        .collect();
    for (i, c) in p["columns"].as_array().unwrap().iter().enumerate() {
        if c["header"] == "Contact No" || c["header"] == "Corporate Ph no" {
            mapping[i] = Value::Null;
        }
    }
    let (_, r) = l
        .call(
            Method::POST,
            &uri,
            &l.lead,
            Some(json!({ "mapping": mapping, "keep_without_number": false })),
        )
        .await;
    assert_eq!(r["counts"]["new"], 0, "{r}");
    assert_eq!(r["counts"]["no_number"], 30, "{r}");
    // A mapping of the wrong length is refused.
    let (st, _) = l
        .call(
            Method::POST,
            &uri,
            &l.lead,
            Some(json!({ "mapping": [null] })),
        )
        .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    // A mapping with no name column cannot start.
    let (st, e) = l
        .call(
            Method::POST,
            "/api/sales/imports",
            &l.lead,
            Some(json!({ "token": token, "mapping": vec![Value::Null; 23], "market": "india" })),
        )
        .await;
    assert_eq!(
        (st, e["error"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("invalid_mapping"))
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_semicolon_file_with_a_byte_order_mark_and_an_xlsx_are_read(pool: PgPool) {
    let l = setup(pool).await;
    let (st, p) = l
        .upload(&l.lead, "semicolon_bom.csv", fixture("semicolon_bom.csv"))
        .await;
    assert_eq!(st, StatusCode::OK, "{p}");
    assert_eq!(p["rows"], 3);
    let cols = p["columns"].as_array().unwrap();
    assert_eq!(
        cols[0]["header"], "First Name",
        "the byte-order mark is not part of the name"
    );
    assert_eq!(cols[0]["target"], "first_name");
    assert_eq!(cols[3]["target"], "phone");
    assert_eq!(p["counts"]["new"], 3);
    assert!(p["problems"].as_array().unwrap().is_empty(), "{p}");
    let v = l.import_staged(&p, "Semicolons").await;
    assert_eq!(v["created"], 3, "{v}");
    assert_eq!(
        person_text(&l, "sana.khan@semi.example", "name")
            .await
            .as_deref(),
        Some("Sana Khan"),
        "first and last name are joined"
    );

    let (st, p) = l.upload(&l.lead, "sheet.xlsx", fixture("sheet.xlsx")).await;
    assert_eq!(st, StatusCode::OK, "{p}");
    assert_eq!(p["rows"], 3);
    assert_eq!(p["counts"]["new"], 3);
    let v = l.import_staged(&p, "Excel list").await;
    assert_eq!(v["created"], 3, "{v}");
    // A number typed as a number, a date typed as a date, an international number.
    assert_eq!(
        person_text(&l, "xlsx.one@excel.example", "lead_date")
            .await
            .as_deref(),
        Some("2026-11-12")
    );
    assert_eq!(
        main_phone(&l, "xlsx.one@excel.example").await,
        "+919876500401"
    );
    assert_eq!(
        person_text(&l, "xlsx.three@excel.example", "country")
            .await
            .as_deref(),
        Some("AE")
    );
    assert_eq!(
        person_text(&l, "xlsx.three@excel.example", "lead_date")
            .await
            .as_deref(),
        Some("2026-11-12"),
        "12/11/2026 is 12 November"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn files_that_cannot_be_read_are_refused_in_plain_codes(pool: PgPool) {
    let l = setup(pool).await;
    let (st, e) = l.upload(&l.lead, "notes.pdf", b"%PDF".to_vec()).await;
    assert_eq!(
        (st, e["error"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("unsupported_file"))
    );
    let (st, e) = l.upload(&l.lead, "empty.csv", b"\n\n".to_vec()).await;
    assert_eq!(
        (st, e["error"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("empty_file"))
    );
    let (st, e) = l
        .upload(&l.lead, "broken.xlsx", b"this is not a workbook".to_vec())
        .await;
    assert_eq!(
        (st, e["error"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("unreadable_file"))
    );
    // Nothing stays behind from a refused file.
    assert_eq!(
        l.count("select count(*) from app.sales_import_jobs").await,
        0
    );
}

// ------------------------------------------------------------------------------------------
// The run
// ------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_run_creates_unassigned_people_with_the_list_and_a_timeline_entry(pool: PgPool) {
    let l = setup(pool).await;
    let v = l
        .import(
            "old_sheet_30.csv",
            fixture("old_sheet_30.csv"),
            "Autumn sheet",
            false,
        )
        .await;
    assert_eq!(v["state"], "done", "{v}");
    assert_eq!(v["total"], 30);
    assert_eq!(v["done"], 30);
    assert_eq!(v["created"], 26);
    assert_eq!(v["merged"], 1, "the file lists row 3 twice");
    assert_eq!(v["skipped_no_number"], 3);
    assert_eq!(v["review"], 0);
    assert_eq!(v["review_open"], 0);
    assert_eq!(v["list_name"], "Autumn sheet");

    assert_eq!(l.count("select count(*) from app.sales_people").await, 26);
    assert_eq!(
        l.count("select count(*) from app.sales_people where owner_id is null")
            .await,
        26,
        "an import only ever creates unassigned people"
    );
    assert_eq!(
        l.count(
            "select count(*) from app.sales_people p join app.sales_lists l on l.id = p.list_id \
             where l.name = 'Autumn sheet' and l.source = 'sheet'"
        )
        .await,
        26
    );
    assert_eq!(
        l.count(
            "select count(*) from app.sales_timeline t where t.kind = 'import' \
             and t.summary = 'Added from the list Autumn sheet'"
        )
        .await,
        26
    );
    // Seven companies: the six of the sheet and the Dubai hotel group.
    assert_eq!(l.count("select count(*) from app.companies").await, 7);
    // Country and time zone follow the number.
    let a = "anita.rao@brightleaf.example";
    assert_eq!(person_text(&l, a, "country").await.as_deref(), Some("IN"));
    assert_eq!(
        person_text(&l, a, "time_zone").await.as_deref(),
        Some("Asia/Kolkata")
    );
    assert_eq!(
        person_text(&l, a, "lead_date").await.as_deref(),
        Some("2026-11-12")
    );
    let o = "omar@palmcourt.example";
    assert_eq!(person_text(&l, o, "country").await.as_deref(), Some("AE"));
    assert_eq!(
        person_text(&l, o, "time_zone").await.as_deref(),
        Some("Asia/Dubai")
    );
    assert_eq!(
        main_phone(&l, o).await,
        "+971501234567",
        "any valid number in any country is kept"
    );
    // The callback person: status, follow-up date and the sheet's remark as a note.
    let (status, follow_up): (String, Option<chrono::NaiveDate>) = sqlx::query_as(
        "select status, follow_up_on from app.sales_people where name = 'Callback Person'",
    )
    .fetch_one(&l.h.db.admin)
    .await
    .unwrap();
    assert_eq!(status, "CB");
    assert_eq!(follow_up, chrono::NaiveDate::from_ymd_opt(2026, 11, 20));
    assert_eq!(
        l.count(
            "select count(*) from app.sales_timeline where kind = 'note' \
             and summary = 'Asked to ring after the festival'"
        )
        .await,
        1
    );
    // The company's landline is not kept (29 Dec).
    assert_eq!(
        l.count("select count(*) from app.sales_phones where e164 = '+912040001234'")
            .await,
        0
    );
    // The job reports itself as finished.
    assert_eq!(
        l.count(
            "select count(*) from app.sales_jobs where kind = 'imports.run' and status = 'succeeded'"
        )
        .await,
        1
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_repeat_fills_only_empty_fields_and_a_reps_lead_keeps_its_list(pool: PgPool) {
    let l = setup(pool).await;
    let mut c = l.h.db.admin.acquire().await.unwrap();
    let id = fx::person_alone(
        &mut c,
        l.w.studio,
        Some(l.w.rep_a),
        "Anita Rao",
        "UNKNOWN",
        None,
    )
    .await
    .unwrap();
    sqlx::query(
        "update app.sales_people set email = 'anita.rao@brightleaf.example', job_title = 'CEO', \
           list_id = $2 where id = $1",
    )
    .bind(id.as_uuid())
    .bind(l.w.list_cold.as_uuid())
    .execute(&mut *c)
    .await
    .unwrap();
    drop(c);
    let v = l
        .import(
            "old_sheet_30.csv",
            fixture("old_sheet_30.csv"),
            "Autumn sheet",
            false,
        )
        .await;
    assert_eq!(v["state"], "done");
    assert_eq!(v["created"], 25);
    assert_eq!(v["merged"], 2);
    let a = "anita.rao@brightleaf.example";
    assert_eq!(
        person_text(&l, a, "job_title").await.as_deref(),
        Some("CEO"),
        "never overwritten"
    );
    assert_eq!(
        person_text(&l, a, "linkedin_url").await.as_deref(),
        Some("https://linkedin.example/in/anita"),
        "an empty field is filled"
    );
    assert_eq!(
        person_text(&l, a, "owner_id").await,
        Some(l.w.rep_a.to_string()),
        "the owner stays"
    );
    let list: Uuid = sqlx::query_scalar("select list_id from app.sales_people where id = $1")
        .bind(id.as_uuid())
        .fetch_one(&l.h.db.admin)
        .await
        .unwrap();
    assert_eq!(
        list,
        l.w.list_cold.as_uuid(),
        "a lead with a rep keeps its list (owner, 18 Dec)"
    );
    // The number it did not have is now its main number.
    assert_eq!(main_phone(&l, a).await, "+919876500101");
    assert_eq!(
        l.count(
            "select count(*) from app.sales_timeline where kind = 'import' \
             and summary = 'Found again in the list Autumn sheet'"
        )
        .await,
        2,
        "the repeat and the file's own second sighting of row 3"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_person_at_a_known_company_joins_it_and_waits_for_top_up(pool: PgPool) {
    let l = setup(pool).await;
    let mut c = l.h.db.admin.acquire().await.unwrap();
    let co = fx::company(&mut c, l.w.studio, Some(l.w.rep_a), "Brightleaf Appliances")
        .await
        .unwrap();
    sqlx::query("update app.companies set website = 'brightleaf.example' where id = $1")
        .bind(co.as_uuid())
        .execute(&mut *c)
        .await
        .unwrap();
    drop(c);
    let v = l
        .import(
            "old_sheet_30.csv",
            fixture("old_sheet_30.csv"),
            "Autumn sheet",
            false,
        )
        .await;
    assert_eq!(v["created"], 26);
    // "Brightleaf Appliances Pvt Ltd" is the prospect already there: not made twice.
    assert_eq!(
        l.count("select count(*) from app.companies where lower(name) like 'brightleaf%'")
            .await,
        1
    );
    // Four people of the sheet work there (rows 1, 7, 13, 19): they join it, unassigned (15
    // Dec: people, not companies, are handed out; Top up shares them).
    assert_eq!(
        l.count(&format!(
            "select count(*) from app.sales_people where owner_id is null and company_id = '{co}'"
        ))
        .await,
        4
    );
    assert_eq!(
        l.count("select count(*) from app.sales_people where owner_id is null")
            .await,
        26
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_import_row_naming_a_clients_company_makes_a_prospect(pool: PgPool) {
    let l = setup(pool).await;
    let client =
        l.h.studio
            .client_company("Brightleaf Appliances Pvt Ltd")
            .await
            .unwrap();
    let v = l
        .import(
            "old_sheet_30.csv",
            fixture("old_sheet_30.csv"),
            "Autumn sheet",
            false,
        )
        .await;
    assert_eq!(v["created"], 26);
    // A prospect of that name next to the client (a person merges them); nothing failed.
    assert_eq!(
        l.count("select count(*) from app.companies where lower(name) like 'brightleaf%'")
            .await,
        2
    );
    assert_eq!(
        l.count(&format!(
            "select count(*) from app.sales_people where company_id = '{}'",
            client.as_uuid()
        ))
        .await,
        0
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn no_number_rows_are_skipped_by_default(pool: PgPool) {
    let l = setup(pool).await;
    let v = l
        .import(
            "old_sheet_30.csv",
            fixture("old_sheet_30.csv"),
            "Without switch",
            false,
        )
        .await;
    assert_eq!(v["skipped_no_number"], 3);
    assert_eq!(
        l.count("select count(*) from app.sales_people where status = 'NNF'")
            .await,
        0
    );
    assert_eq!(
        l.count("select count(*) from app.sales_people where name like 'Nonumber%'")
            .await,
        0
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_old_switch_brings_nobody_without_a_mobile_in(pool: PgPool) {
    let l = setup(pool).await;
    let v = l
        .import(
            "old_sheet_30.csv",
            fixture("old_sheet_30.csv"),
            "With switch",
            true,
        )
        .await;
    // Asked to keep them as "No number found": left out all the same (the owner, 23 Dec).
    assert_eq!(v["created"], 26);
    assert_eq!(v["skipped_no_number"], 3);
    assert_eq!(
        l.count("select count(*) from app.sales_people where status = 'NNF'")
            .await,
        0
    );
    assert!(
        v["summary"].as_array().unwrap().iter().any(|x| x
            .as_str()
            .unwrap()
            .starts_with("Skipped, no mobile: 3 rows")),
        "{v}"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_same_file_twice_creates_nobody(pool: PgPool) {
    let l = setup(pool).await;
    let first = l
        .import(
            "old_sheet_30.csv",
            fixture("old_sheet_30.csv"),
            "First",
            false,
        )
        .await;
    assert_eq!(first["created"], 26);
    let people = l.count("select count(*) from app.sales_people").await;
    let (_, p) = l
        .upload(&l.lead, "old_sheet_30.csv", fixture("old_sheet_30.csv"))
        .await;
    assert_eq!(p["counts"]["new"], 0, "{p}");
    assert_eq!(p["counts"]["repeats"], 27);
    let second = l.import_staged(&p, "Second").await;
    assert_eq!(second["state"], "done");
    assert_eq!(second["created"], 0, "the second run creates nobody");
    assert_eq!(second["merged"], 27);
    assert_eq!(second["skipped_no_number"], 3);
    assert_eq!(
        l.count("select count(*) from app.sales_people").await,
        people
    );
    assert_eq!(l.count("select count(*) from app.companies").await, 7);
    // They carry the newer list.
    assert_eq!(
        l.count(
            "select count(*) from app.sales_people p join app.sales_lists l on l.id = p.list_id \
             where l.name = 'Second'"
        )
        .await,
        26
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_killed_job_resumes_without_doubles(pool: PgPool) {
    let l = setup(pool).await;
    let (st, p) = l.upload(&l.lead, "bulk.csv", big_csv(450)).await;
    assert_eq!(st, StatusCode::OK, "{p}");
    let token = p["token"].as_str().unwrap().to_string();
    let (st, _) = l.start(&token, "Bulk", false).await;
    assert_eq!(st, StatusCode::ACCEPTED);
    let id: Uuid = token.parse().unwrap();
    let studio = l.w.studio;

    // Two batches are written, then the process dies (nothing else of the job ran).
    let step = run_batches(
        &l.h.state,
        studio,
        id,
        Some(2),
        std::time::Duration::from_secs(60),
    )
    .await
    .unwrap();
    assert!(
        matches!(step, api::sales_jobs::imports::Step::More(400)),
        "{step:?}"
    );
    assert_eq!(l.count("select count(*) from app.sales_people").await, 400);
    let (st, v) = l.get(&format!("/api/sales/imports/{token}"), &l.lead).await;
    assert_eq!(
        (st, v["state"].as_str(), v["done"].as_i64()),
        (StatusCode::OK, Some("running"), Some(400))
    );

    // The queued job is what a restart picks up: it carries on from the last finished batch.
    l.run_jobs().await;
    let (_, v) = l.get(&format!("/api/sales/imports/{token}"), &l.lead).await;
    assert_eq!(v["state"], "done", "{v}");
    assert_eq!(
        (v["done"].as_i64(), v["created"].as_i64()),
        (Some(450), Some(450))
    );
    assert_eq!(l.count("select count(*) from app.sales_people").await, 450);
    assert_eq!(
        l.count("select count(distinct e164) from app.sales_phones where is_main")
            .await,
        450,
        "no number was written twice"
    );
    assert_eq!(
        l.count("select count(*) from app.sales_timeline where kind = 'import'")
            .await,
        450
    );
    // A third run has nothing to do.
    assert_eq!(run_once(&l.h.state, &handlers(), 2).await, 0);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_20000_row_file_is_staged_in_bounded_memory(pool: PgPool) {
    // The upload takes 15-25 s on a CI runner alone and can pass the 30 s request limit while
    // the rest of the suite runs; this test is about memory, not time.
    let l = setup_with(pool, |c| c.request_timeout_secs = 120).await;
    let (st, p) = l.upload(&l.lead, "twenty.csv", big_csv(20_000)).await;
    assert_eq!(st, StatusCode::OK, "{p}");
    assert_eq!(p["rows"], 20_000);
    assert_eq!(p["counts"]["new"], 20_000);
    // Rows were staged in chunks of at most 1,000, each its own transaction: no whole-file
    // vector, and nothing held open for the whole file.
    let (groups, biggest): (i64, i64) = sqlx::query_as(
        "select count(*), max(c) from (select xmin::text, count(*) c \
           from app.sales_import_rows group by 1) g",
    )
    .fetch_one(&l.h.db.admin)
    .await
    .unwrap();
    assert!(groups >= 20, "{groups} transactions");
    assert!(biggest <= 1000, "{biggest} rows in one insert");

    // The job reports progress batch by batch.
    let token = p["token"].as_str().unwrap().to_string();
    let (st, _) = l.start(&token, "Twenty thousand", false).await;
    assert_eq!(st, StatusCode::ACCEPTED);
    let id: Uuid = token.parse().unwrap();
    run_batches(
        &l.h.state,
        l.w.studio,
        id,
        Some(3),
        std::time::Duration::from_secs(120),
    )
    .await
    .unwrap();
    let (_, v) = l.get(&format!("/api/sales/imports/{token}"), &l.lead).await;
    assert_eq!(
        (v["state"].as_str(), v["total"].as_i64(), v["done"].as_i64()),
        (Some("running"), Some(20_000), Some(600))
    );
    assert_eq!(v["created"], 600);
}

// ------------------------------------------------------------------------------------------
// Undo and the people of an import
// ------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn undo_removes_untouched_people_only(pool: PgPool) {
    let l = setup(pool).await;
    let v = l
        .import(
            "old_sheet_30.csv",
            fixture("old_sheet_30.csv"),
            "Autumn sheet",
            false,
        )
        .await;
    let token = v["id"].as_str().unwrap().to_string();
    assert_eq!(v["created"], 26);

    // One person was called, another has a note.
    let called = person_id(&l, "anita.rao@brightleaf.example").await;
    let noted = person_id(&l, "ravi.iyer@northwind-furnishings.example").await;
    let mut c = l.h.db.admin.acquire().await.unwrap();
    fx::call(
        &mut c,
        SalesPersonId(called),
        l.w.rep_a,
        "answered",
        l.h.clock.now(),
    )
    .await
    .unwrap();
    sqlx::query(
        "insert into app.sales_timeline (studio_id, person_id, at, kind, summary) \
         values ($1, $2, $3, 'note', 'Spoke to the owner')",
    )
    .bind(l.w.studio.as_uuid())
    .bind(noted)
    .bind(l.h.clock.now())
    .execute(&mut *c)
    .await
    .unwrap();
    drop(c);

    // The screen can say what an undo would do before it is pressed.
    let (st, v) = l.get(&format!("/api/sales/imports/{token}"), &l.lead).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(v["undo"], json!({ "removable": 24, "kept": 2 }));

    let (st, r) = l
        .call(
            Method::POST,
            &format!("/api/sales/imports/{token}/undo"),
            &l.lead,
            None,
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{r}");
    assert_eq!(
        (r["removed"].as_i64(), r["kept"].as_i64()),
        (Some(24), Some(2))
    );
    assert_eq!(l.count("select count(*) from app.sales_people").await, 2);
    assert_eq!(
        l.count(
            "select count(*) from app.sales_phones ph where not exists \
                 (select 1 from app.sales_people p where p.id = ph.person_id)"
        )
        .await,
        0
    );
    // The companies of the people who stay are kept; the rest go with their people.
    assert_eq!(l.count("select count(*) from app.companies").await, 2);
    let (_, v) = l.get(&format!("/api/sales/imports/{token}"), &l.lead).await;
    assert_eq!(v["state"], "undone");
    // Undone twice is refused, and the audit log has the first.
    let (st, e) = l
        .call(
            Method::POST,
            &format!("/api/sales/imports/{token}/undo"),
            &l.lead,
            None,
        )
        .await;
    assert_eq!(
        (st, e["error"].as_str()),
        (StatusCode::CONFLICT, Some("already_undone"))
    );
    assert_eq!(
        l.count("select count(*) from app.audit_events where action = 'sales.import_undone'")
            .await,
        1
    );
    assert_eq!(
        l.count("select count(*) from app.audit_events where action = 'sales.import_started'")
            .await,
        1
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_import_that_is_still_running_cannot_be_undone(pool: PgPool) {
    let l = setup(pool).await;
    let (_, p) = l.upload(&l.lead, "bulk.csv", big_csv(300)).await;
    let token = p["token"].as_str().unwrap().to_string();
    l.start(&token, "Bulk", false).await;
    let (st, e) = l
        .call(
            Method::POST,
            &format!("/api/sales/imports/{token}/undo"),
            &l.lead,
            None,
        )
        .await;
    assert_eq!(
        (st, e["error"].as_str()),
        (StatusCode::CONFLICT, Some("not_finished"))
    );
    // Started twice: refused.
    let (st, e) = l.start(&token, "Again", false).await;
    assert_eq!(
        (st, e["error"].as_str()),
        (StatusCode::CONFLICT, Some("already_started"))
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_people_of_an_import_are_listed_by_kind(pool: PgPool) {
    let l = setup(pool).await;
    let v = l
        .import(
            "old_sheet_30.csv",
            fixture("old_sheet_30.csv"),
            "Autumn sheet",
            false,
        )
        .await;
    let token = v["id"].as_str().unwrap();
    let (st, page) = l
        .get(
            &format!("/api/sales/imports/{token}/people?kind=created"),
            &l.lead,
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(page["items"].as_array().unwrap().len(), 26);
    assert!(page["next_cursor"].is_null());
    let first = &page["items"][0];
    assert!(first["name"].is_string() && first["status"].is_string());
    assert_eq!(first["assigned"], false);
    let (_, merged) = l
        .get(
            &format!("/api/sales/imports/{token}/people?kind=merged"),
            &l.lead,
        )
        .await;
    // Row 28 is the file's own second sighting of someone this import made: still one of its own.
    assert_eq!(merged["items"].as_array().unwrap().len(), 0);
    // Paged: the cursor is the last person seen.
    let cursor = page["items"][9]["id"].as_str().unwrap();
    let (_, p1) = l
        .get(
            &format!("/api/sales/imports/{token}/people?kind=created&cursor={cursor}"),
            &l.lead,
        )
        .await;
    assert_eq!(p1["items"].as_array().unwrap().len(), 16);
    let (st, _) = l
        .get(
            &format!("/api/sales/imports/{token}/people?kind=bogus"),
            &l.lead,
        )
        .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    // The list of imports names it too.
    let (_, all) = l.get("/api/sales/imports", &l.lead).await;
    assert_eq!(all["items"].as_array().unwrap().len(), 1);
    assert_eq!(all["items"][0]["list_name"], "Autumn sheet");
}

// ------------------------------------------------------------------------------------------
// Who may
// ------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_rep_gets_404_everywhere(pool: PgPool) {
    let l = setup(pool).await;
    let v = l
        .import(
            "old_sheet_30.csv",
            fixture("old_sheet_30.csv"),
            "Autumn sheet",
            false,
        )
        .await;
    let id = v["id"].as_str().unwrap().to_string();
    let rep = l.h.session_for(l.w.rep_a).await;
    let artist = l.h.session_for(l.w.artist).await;
    let list = l.w.list_hot.to_string();
    let calls: Vec<(Method, String, Option<Value>)> = vec![
        (Method::GET, "/api/sales/imports".into(), None),
        (Method::GET, format!("/api/sales/imports/{id}"), None),
        (
            Method::GET,
            format!("/api/sales/imports/{id}/preview"),
            None,
        ),
        (
            Method::POST,
            "/api/sales/imports".into(),
            Some(json!({ "token": id, "keep_without_number": false })),
        ),
        (
            Method::POST,
            format!("/api/sales/imports/{id}/recount"),
            Some(json!({})),
        ),
        (Method::GET, format!("/api/sales/imports/{id}/people"), None),
        (Method::POST, format!("/api/sales/imports/{id}/undo"), None),
        (Method::GET, format!("/api/sales/imports/{id}/review"), None),
        (
            Method::POST,
            format!("/api/sales/imports/{id}/review/close-safe"),
            None,
        ),
        (
            Method::POST,
            format!("/api/sales/imports/{id}/review/27"),
            Some(json!({ "decision": "skip" })),
        ),
        (Method::GET, "/api/sales/imports/apollo/lists".into(), None),
        (
            Method::POST,
            "/api/sales/imports/preview".into(),
            Some(json!({ "apollo_list_id": "x" })),
        ),
        (Method::GET, "/api/sales/lists".into(), None),
        (
            Method::PUT,
            "/api/sales/lists/order".into(),
            Some(json!({ "ids": [list] })),
        ),
        (
            Method::PATCH,
            format!("/api/sales/lists/{list}"),
            Some(json!({ "name": "Renamed" })),
        ),
    ];
    for (m, uri, body) in &calls {
        for (who, s) in [("rep", &rep), ("artist", &artist)] {
            let (st, _) = l.call(m.clone(), uri, s, body.clone()).await;
            assert_eq!(st, StatusCode::NOT_FOUND, "{who} {m} {uri}");
        }
        let (st, _) = l
            .call(m.clone(), uri, "no-such-session", body.clone())
            .await;
        assert_eq!(st, StatusCode::UNAUTHORIZED, "{m} {uri}");
    }
    // A file as a rep.
    let (st, _) = l
        .upload(&rep, "old_sheet_30.csv", fixture("old_sheet_30.csv"))
        .await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    // Nothing happened.
    assert_eq!(l.count("select count(*) from app.sales_people").await, 26);
    assert_eq!(
        l.count("select count(*) from app.sales_import_jobs").await,
        1
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_rep_does_not_see_import_tables_even_in_sql(pool: PgPool) {
    let l = setup(pool).await;
    l.import(
        "old_sheet_30.csv",
        fixture("old_sheet_30.csv"),
        "Autumn sheet",
        false,
    )
    .await;
    for table in [
        "sales_import_jobs",
        "sales_import_rows",
        "sales_people_imports",
        "sales_import_companies",
    ] {
        let sql = format!("select count(*) from app.{table}");
        let rep_sees: i64 = db::tx::with_user(&l.h.db.app, l.w.rep_a, async |c| {
            sqlx::query_scalar(&sql).fetch_one(c).await
        })
        .await
        .unwrap();
        let lead_sees: i64 = db::tx::with_user(&l.h.db.app, l.w.lead, async |c| {
            sqlx::query_scalar(&sql).fetch_one(c).await
        })
        .await
        .unwrap();
        assert_eq!(rep_sees, 0, "{table}");
        assert!(lead_sees > 0, "{table}");
    }
}

// ------------------------------------------------------------------------------------------
// Apollo
// ------------------------------------------------------------------------------------------

pub(crate) fn apollo_contact(i: usize, email: &str, mobile: Option<String>) -> Value {
    let mut c = json!({
        "id": format!("apollo-{i}"),
        "first_name": format!("Contact{i}"),
        "last_name": "Apollo",
        "title": "Buyer",
        "email": email,
        "country": "India",
        "linkedin_url": format!("https://linkedin.example/in/contact{i}"),
        "headline": format!("Buyer at Apollo Co {}", i % 10),
        "organization": {
            "name": format!("Apollo Co {} Pvt Ltd", i % 10),
            "website_url": format!("https://apolloco{}.example", i % 10),
            "phone": "+91 20 4000 9999",
            // The free facts the lead page's brief shows (16 Dec): never the paid ones.
            "linkedin_url": format!("https://linkedin.example/company/apolloco{}", i % 10),
            "founded_year": 2004,
            "city": "Pune", "state": "Maharashtra", "country": "India",
            "naics_codes": ["33522"], "sic_codes": ["3634"],
            "logo_url": "https://logos.example/apolloco.png"
        }
    });
    if let Some(m) = mobile {
        c["mobile_phone"] = json!(m);
    }
    c
}

/// `n` contacts; every fifteenth has no number at all.
pub(crate) fn apollo_list(n: usize, tag: &str) -> Vec<Value> {
    (0..n)
        .map(|i| {
            let none = i % 15 == 14;
            let mobile = (!none).then(|| format!("+91 98760 {:05}", 20_000 + i));
            let mut c = apollo_contact(i, &format!("contact{i}.{tag}@apolloco.example"), mobile);
            if none {
                c["organization"]["phone"] = Value::Null;
            }
            c
        })
        .collect()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn apollo_lists_need_the_key_and_the_capability(pool: PgPool) {
    let l = setup(pool).await;
    // Without a key.
    let l = l.with_apollo(ApolloDeps::not_set_up());
    let (st, e) = l.get("/api/sales/imports/apollo/lists", &l.lead).await;
    assert_eq!(
        (st, e["error"].as_str()),
        (StatusCode::CONFLICT, Some("apollo_not_set_up"))
    );
    let (st, e) = l.preview_apollo(&l.lead, "any").await;
    assert_eq!(
        (st, e["error"].as_str()),
        (StatusCode::CONFLICT, Some("apollo_not_set_up"))
    );
    // With a key (a fake).
    let fake = FakeApollo::new().with_list("l1", "Dev Furniture", apollo_list(3, "a"));
    let l = l.with_apollo(ApolloDeps::with_client(Arc::new(fake.clone())));
    let (st, v) = l.get("/api/sales/imports/apollo/lists", &l.lead).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(
        v["lists"],
        json!([{ "id": "l1", "name": "Dev Furniture", "count": 3 }])
    );
    // Not for a rep.
    let rep = l.h.session_for(l.w.rep_a).await;
    let (st, _) = l.get("/api/sales/imports/apollo/lists", &rep).await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    // A list Apollo does not have.
    let (st, _) = l.preview_apollo(&l.lead, "nope").await;
    assert_eq!(st, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_apollo_import_brings_the_list_in_with_its_apollo_ids(pool: PgPool) {
    let fake = FakeApollo::new().with_list("l1", "Dev Furniture", apollo_list(150, "a"));
    let l = setup(pool)
        .await
        .with_apollo(ApolloDeps::with_client(Arc::new(fake.clone())));
    let (st, p) = l.preview_apollo(&l.lead, "l1").await;
    assert_eq!(st, StatusCode::OK, "{p}");
    assert_eq!(p["rows"], 150);
    assert_eq!(p["suggested_list_name"], "Dev Furniture");
    assert!(p["columns"].as_array().unwrap().is_empty());
    // 10 of the 150 have no number at all.
    assert_eq!(p["counts"]["new"], 140);
    assert_eq!(p["counts"]["no_number"], 10);
    let v = l.import_staged(&p, "Dev Furniture").await;
    assert_eq!(v["state"], "done", "{v}");
    assert_eq!(
        (v["created"].as_i64(), v["skipped_no_number"].as_i64()),
        (Some(140), Some(10))
    );
    assert_eq!(v["source"], "apollo");
    assert_eq!(
        l.count("select count(*) from app.sales_people where apollo_id like 'apollo-%'")
            .await,
        140
    );
    assert_eq!(
        l.count("select count(*) from app.sales_people where data_source = 'Apollo'")
            .await,
        140
    );
    assert_eq!(
        l.count(
            "select count(*) from app.sales_lists where name = 'Dev Furniture' and source = 'apollo'"
        )
        .await,
        1
    );
    // The mobile is the main number.
    assert_eq!(
        main_phone(&l, "contact0.a@apolloco.example").await,
        "+919876020000"
    );
    // The company took Apollo's free facts, its own city among them; the person their headline.
    assert_eq!(
        l.count(
            "select count(*) from app.companies where name like 'Apollo Co %' \
             and founded_year = 2004 and naics_code = '33522' and sic_code = '3634' \
             and linkedin_url like 'https://linkedin.example/company/apolloco%' \
             and location = 'Pune, Maharashtra, India' and country = 'IN'"
        )
        .await,
        10
    );
    assert_eq!(
        l.count(
            "select count(*) from app.sales_people \
             where headline like 'Buyer at Apollo Co %' and data_source = 'Apollo'"
        )
        .await,
        140
    );
    // Two pages were read, and only the reading calls were made: never a reveal or an enrich.
    let calls = fake.calls();
    assert!(
        calls
            .iter()
            .all(|c| c == "lists" || c.starts_with("contacts:l1:")),
        "{calls:?}"
    );
    assert_eq!(
        calls.iter().filter(|c| c.starts_with("contacts:")).count(),
        2,
        "two pages, read once by the preview; the run reads nothing from Apollo"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_second_import_matches_by_apollo_id(pool: PgPool) {
    // The same people, with other emails and numbers: only the Apollo id says who they are.
    let first = FakeApollo::new().with_list("l1", "Round one", apollo_list(40, "a"));
    let l = setup(pool)
        .await
        .with_apollo(ApolloDeps::with_client(Arc::new(first)));
    let (_, p) = l.preview_apollo(&l.lead, "l1").await;
    let v = l.import_staged(&p, "Round one").await;
    assert_eq!(v["created"], 38, "{v}");
    let second_contacts: Vec<Value> = (0..40)
        .map(|i| {
            apollo_contact(
                i,
                &format!("new{i}@elsewhere.example"),
                Some(format!("+91 98761 {:05}", 30_000 + i)),
            )
        })
        .collect();
    let second = FakeApollo::new().with_list("l2", "Round two", second_contacts);
    let l = l.with_apollo(ApolloDeps::with_client(Arc::new(second)));
    // Round 4, 9.7: apollo-1 lost its email and the rep said the client won't share one; the
    // list's email fills it and clears that. apollo-2 keeps its email, and the mark stays.
    sqlx::query(
        "update app.sales_people set email = case when apollo_id = 'apollo-1' then null else email end, \
           email_wont_share_at = now() where apollo_id in ('apollo-1', 'apollo-2')",
    )
    .execute(&l.h.db.admin)
    .await
    .unwrap();
    let (st, p) = l.preview_apollo(&l.lead, "l2").await;
    assert_eq!(st, StatusCode::OK, "{p}");
    assert_eq!(p["counts"]["repeats"], 38, "{p}");
    assert_eq!(
        p["counts"]["new"], 2,
        "the two who had no number are new now"
    );
    let v = l.import_staged(&p, "Round two").await;
    assert_eq!(
        (v["merged"].as_i64(), v["created"].as_i64()),
        (Some(38), Some(2)),
        "{v}"
    );
    assert_eq!(l.count("select count(*) from app.sales_people").await, 40);
    // Empty fields are filled, nothing is overwritten: the first email stays.
    assert_eq!(
        person_text(&l, "contact0.a@apolloco.example", "apollo_id")
            .await
            .as_deref(),
        Some("apollo-0")
    );
    let numbers = l
        .count(
            "select count(*) from app.sales_phones p join app.sales_people x on x.id = p.person_id \
             where x.apollo_id = 'apollo-0'",
        )
        .await;
    assert_eq!(
        numbers, 2,
        "the first mobile and the new mobile: the company's landline is not kept"
    );
    assert_eq!(
        main_phone(&l, "contact0.a@apolloco.example").await,
        "+919876020000",
        "the main number is not replaced"
    );
    let wont: Vec<(String, Option<String>, bool)> = sqlx::query_as(
        "select apollo_id, email::text, email_wont_share_at is not null from app.sales_people \
         where apollo_id in ('apollo-1', 'apollo-2') order by apollo_id",
    )
    .fetch_all(&l.h.db.admin)
    .await
    .unwrap();
    assert_eq!(
        wont,
        vec![
            (
                "apollo-1".into(),
                Some("new1@elsewhere.example".into()),
                false
            ),
            (
                "apollo-2".into(),
                Some("contact2.a@apolloco.example".into()),
                true
            ),
        ]
    );
}

/// Round 4, 9.6: a list of 2,500 contacts (25 pages) is read by a job, not in the request
/// (which has 30 s; with Apollo's pause between pages, about 1,000 contacts). The preview says
/// "still reading" until the job has read it all, and nothing can start before.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_long_apollo_list_is_read_in_the_background(pool: PgPool) {
    let fake = FakeApollo::new().with_list("big", "Big list", apollo_list(2500, "b"));
    let l = setup(pool)
        .await
        .with_apollo(ApolloDeps::with_client(Arc::new(fake.clone())));
    let (st, v) = l.start_apollo_preview(&l.lead, "big").await;
    assert_eq!(st, StatusCode::ACCEPTED, "{v}");
    assert_eq!(v["rows"], 0);
    let token = v["token"].as_str().unwrap().to_string();
    // Only the account's lists were read in the request.
    assert_eq!(fake.calls(), vec!["lists"]);
    let preview_uri = format!("/api/sales/imports/{token}/preview");
    let (st, v) = l.get(&preview_uri, &l.lead).await;
    assert_eq!(
        (st, v["rows"].as_i64()),
        (StatusCode::ACCEPTED, Some(0)),
        "{v}"
    );
    // Not before it is read.
    let (st, e) = l.start(&token, "Big list", false).await;
    assert_eq!(
        (st, e["error"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("not_finished"))
    );
    // A run that stops after 10 pages hands over where it stopped; the next one carries on,
    // and a page staged twice (a run killed after staging it) is not counted twice.
    let step = api::sales_jobs::imports::stage_apollo_pages(
        &l.h.state,
        l.h.studio.id,
        Uuid::parse_str(&token).unwrap(),
        "big",
        api::sales_jobs::imports::StageAt::start(),
        Some(10),
        std::time::Duration::from_secs(600),
    )
    .await
    .unwrap();
    let api::sales_jobs::imports::StageStep::More(at) = step else {
        panic!("{step:?}");
    };
    assert_eq!((at.page, at.n), (11, 1000));
    let (st, v) = l.get(&preview_uri, &l.lead).await;
    assert_eq!(
        (st, v["rows"].as_i64()),
        (StatusCode::ACCEPTED, Some(1000)),
        "{v}"
    );
    let replay = api::sales_jobs::imports::StageAt {
        page: 9,
        n: 800,
        ..at
    };
    let step = api::sales_jobs::imports::stage_apollo_pages(
        &l.h.state,
        l.h.studio.id,
        Uuid::parse_str(&token).unwrap(),
        "big",
        replay,
        Some(2),
        std::time::Duration::from_secs(600),
    )
    .await
    .unwrap();
    assert_eq!(
        step,
        api::sales_jobs::imports::StageStep::More(api::sales_jobs::imports::StageAt {
            page: 11,
            n: 1000,
            ..at
        })
    );
    // The queued job reads the whole list from the start (the run above was a test's own).
    l.run_jobs().await;
    let pages = fake
        .calls()
        .iter()
        .filter(|c| c.starts_with("contacts:big:"))
        .count();
    assert_eq!(pages, 10 + 2 + 25);
    let (st, p) = l.get(&preview_uri, &l.lead).await;
    assert_eq!(st, StatusCode::OK, "{p}");
    assert_eq!(p["rows"], 2500, "{p}");
    assert_eq!(p["suggested_list_name"], "Big list");
    assert_eq!(p["suggested_market"], "india");
    assert_eq!(
        l.count(&format!(
            "select count(*) from app.sales_import_rows where job_id = '{token}'"
        ))
        .await,
        2500
    );
    // A recount keeps it ready, and the import starts.
    let (st, _) = l
        .call(
            Method::POST,
            &format!("/api/sales/imports/{token}/recount"),
            &l.lead,
            Some(json!({})),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    let (st, p2) = l.get(&preview_uri, &l.lead).await;
    assert_eq!(
        (st, p2["rows"].as_i64()),
        (StatusCode::OK, Some(2500)),
        "{p2}"
    );
    let (st, s) = l.start(&token, "Big list", false).await;
    assert_eq!(st, StatusCode::ACCEPTED, "{s}");
}

/// Round 4, 9.6: Apollo failing while the list is read is said on the preview, as the request
/// said it before; the preview never becomes ready.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn apollo_failing_while_reading_is_said_on_the_preview(pool: PgPool) {
    let fake = FakeApollo::new().with_list("l1", "Dev Furniture", apollo_list(30, "a"));
    let l = setup(pool)
        .await
        .with_apollo(ApolloDeps::with_client(Arc::new(fake.clone())));
    let (st, v) = l.start_apollo_preview(&l.lead, "l1").await;
    assert_eq!(st, StatusCode::ACCEPTED, "{v}");
    let token = v["token"].as_str().unwrap().to_string();
    fake.fail_with(providers::apollo::ApolloError::KeyRefused);
    l.run_jobs().await;
    let (st, e) = l
        .get(&format!("/api/sales/imports/{token}/preview"), &l.lead)
        .await;
    assert_eq!(
        (st, e["error"].as_str()),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            Some("apollo_key_cannot_read")
        )
    );
    let (st, _) = l.start(&token, "Dev Furniture", false).await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);
    // A sheet's preview, or no preview, has no such page.
    let (st, _) = l
        .get(
            &format!("/api/sales/imports/{}/preview", Uuid::now_v7()),
            &l.lead,
        )
        .await;
    assert_eq!(st, StatusCode::NOT_FOUND);
}

/// Round 5, 5.1: a second press on the same list while it is read goes on with the same
/// reading (Apollo is not asked again); a reading nobody asks after for 2 minutes stops as
/// `preview_abandoned`, and the next press starts afresh.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_second_press_reuses_the_token_and_a_left_reading_stops(pool: PgPool) {
    let fake = FakeApollo::new().with_list("l1", "Dev Furniture", apollo_list(250, "r"));
    let l = setup(pool)
        .await
        .with_apollo(ApolloDeps::with_client(Arc::new(fake.clone())));
    let (st, a) = l.start_apollo_preview(&l.lead, "l1").await;
    assert_eq!(st, StatusCode::ACCEPTED, "{a}");
    let (st, b) = l.start_apollo_preview(&l.lead, "l1").await;
    assert_eq!(st, StatusCode::ACCEPTED, "{b}");
    assert_eq!(a["token"], b["token"], "the same reading");
    assert_eq!(fake.calls(), vec!["lists"], "Apollo asked once");
    assert_eq!(
        l.count("select count(*) from app.sales_import_jobs where state = 'staged'")
            .await,
        1
    );
    // Asking after it keeps it alive: 90 s later it is still the same reading.
    let first = a["token"].as_str().unwrap().to_string();
    l.h.clock
        .set(l.h.clock.now() + chrono::Duration::seconds(90));
    let (st, _) = l
        .get(&format!("/api/sales/imports/{first}/preview"), &l.lead)
        .await;
    assert_eq!(st, StatusCode::ACCEPTED);
    l.h.clock
        .set(l.h.clock.now() + chrono::Duration::seconds(90));
    let (_, c) = l.start_apollo_preview(&l.lead, "l1").await;
    assert_eq!(c["token"], a["token"]);
    // Nobody asks for 3 minutes (the page was left): the reading stops at its next run.
    l.h.clock
        .set(l.h.clock.now() + chrono::Duration::minutes(3));
    l.run_jobs().await;
    assert!(
        !fake.calls().iter().any(|c| c.starts_with("contacts:")),
        "a left reading reads no page: {:?}",
        fake.calls()
    );
    let (st, e) = l
        .get(&format!("/api/sales/imports/{first}/preview"), &l.lead)
        .await;
    assert_eq!(
        (st, e["error"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("preview_abandoned"))
    );
    // A new press reads the list again, as a new preview.
    let (st, p) = l.preview_apollo(&l.lead, "l1").await;
    assert_eq!(st, StatusCode::OK, "{p}");
    assert_ne!(p["token"], a["token"]);
    assert_eq!(p["rows"], 250);
}

/// Round 5, 5.1 and 5.2: Apollo unavailable on every run ends the preview after the fourth try
/// on the same page (422), never "still reading" for good.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn apollo_unavailable_on_every_run_ends_the_preview(pool: PgPool) {
    let fake = FakeApollo::new().with_list("l1", "Dev Furniture", apollo_list(30, "u"));
    let l = setup(pool)
        .await
        .with_apollo(ApolloDeps::with_client(Arc::new(fake.clone())));
    let (st, v) = l.start_apollo_preview(&l.lead, "l1").await;
    assert_eq!(st, StatusCode::ACCEPTED, "{v}");
    let token = v["token"].as_str().unwrap().to_string();
    let uri = format!("/api/sales/imports/{token}/preview");
    fake.fail_with(providers::apollo::ApolloError::Unavailable("503".into()));
    for _ in 0..4 {
        let (st, v) = l.get(&uri, &l.lead).await;
        assert_eq!(st, StatusCode::ACCEPTED, "{v}");
        l.run_jobs().await;
        // Past the longest wait before the next try (8 minutes).
        l.h.clock
            .set(l.h.clock.now() + chrono::Duration::minutes(10));
    }
    let (st, e) = l.get(&uri, &l.lead).await;
    assert_eq!(
        (st, e["error"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("apollo_unavailable"))
    );
    let tries = fake
        .calls()
        .iter()
        .filter(|c| c.starts_with("contacts:l1:1"))
        .count();
    assert_eq!(tries, 4);
    l.run_jobs().await;
    assert_eq!(
        l.count(
            "select count(*) from app.sales_jobs where kind = 'imports.apollo_stage' \
             and status in ('queued', 'running', 'failed')"
        )
        .await,
        0,
        "nothing left queued"
    );
}

/// An Apollo that fails on one page a set number of times (a passing error), then answers.
struct FlakyPage {
    fake: FakeApollo,
    page: u32,
    left: std::sync::atomic::AtomicUsize,
}

#[async_trait::async_trait]
impl providers::apollo::Apollo for FlakyPage {
    async fn lists(
        &self,
    ) -> Result<Vec<providers::apollo::ApolloList>, providers::apollo::ApolloError> {
        self.fake.lists().await
    }

    async fn contacts(
        &self,
        list_id: &str,
        page: u32,
    ) -> Result<providers::apollo::ApolloPage, providers::apollo::ApolloError> {
        use std::sync::atomic::Ordering;
        let answer = self.fake.contacts(list_id, page).await;
        if page == self.page
            && self
                .left
                .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1))
                .is_ok()
        {
            return Err(providers::apollo::ApolloError::Unavailable("502".into()));
        }
        answer
    }

    async fn bulk_match(
        &self,
        people: &[providers::apollo::MatchDetail],
        webhook_url: Option<&str>,
    ) -> Result<Vec<Option<providers::apollo::MatchedPerson>>, providers::apollo::ApolloError> {
        self.fake.bulk_match(people, webhook_url).await
    }
}

/// Round 5, 5.2: a passing Apollo error part way through a run keeps the pages read before it;
/// the reading carries on later from the page that failed (never from the run's start).
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_passing_apollo_error_keeps_the_pages_read(pool: PgPool) {
    let fake = FakeApollo::new().with_list("l1", "Dev Furniture", apollo_list(450, "p"));
    let l = setup(pool)
        .await
        .with_apollo(ApolloDeps::with_client(Arc::new(FlakyPage {
            fake: fake.clone(),
            page: 3,
            left: std::sync::atomic::AtomicUsize::new(2),
        })));
    let (st, v) = l.start_apollo_preview(&l.lead, "l1").await;
    assert_eq!(st, StatusCode::ACCEPTED, "{v}");
    let token = v["token"].as_str().unwrap().to_string();
    let uri = format!("/api/sales/imports/{token}/preview");
    // Pages 1 and 2 are read, page 3 fails: the two pages stay.
    l.run_jobs().await;
    let (st, v) = l.get(&uri, &l.lead).await;
    assert_eq!(
        (st, v["rows"].as_i64()),
        (StatusCode::ACCEPTED, Some(200)),
        "{v}"
    );
    // Page 3 fails once more (a second try of the same page), then reads.
    for _ in 0..2 {
        l.h.clock
            .set(l.h.clock.now() + chrono::Duration::minutes(3));
        let (st, _) = l.get(&uri, &l.lead).await;
        assert_eq!(st, StatusCode::ACCEPTED);
        l.run_jobs().await;
    }
    let (st, p) = l.get(&uri, &l.lead).await;
    assert_eq!(st, StatusCode::OK, "{p}");
    assert_eq!(p["rows"], 450);
    let pages: Vec<String> = fake
        .calls()
        .into_iter()
        .filter(|c| c.starts_with("contacts:"))
        .collect();
    assert_eq!(
        pages,
        vec![
            "contacts:l1:1",
            "contacts:l1:2",
            "contacts:l1:3",
            "contacts:l1:3",
            "contacts:l1:3",
            "contacts:l1:4",
            "contacts:l1:5"
        ],
        "pages 1 and 2 are read once"
    );
    assert_eq!(
        l.count(&format!(
            "select count(*) from app.sales_import_rows where job_id = '{token}'"
        ))
        .await,
        450
    );
}

/// An Apollo list that never ends: one contact a page, always "more".
struct Endless;

#[async_trait::async_trait]
impl providers::apollo::Apollo for Endless {
    async fn lists(
        &self,
    ) -> Result<Vec<providers::apollo::ApolloList>, providers::apollo::ApolloError> {
        Ok(vec![providers::apollo::ApolloList {
            id: "endless".into(),
            name: "Endless".into(),
            count: 99_999,
        }])
    }

    async fn contacts(
        &self,
        _list_id: &str,
        page: u32,
    ) -> Result<providers::apollo::ApolloPage, providers::apollo::ApolloError> {
        let i = page as usize;
        Ok(providers::apollo::ApolloPage {
            contacts: vec![apollo_contact(
                i,
                &format!("endless{i}@apolloco.example"),
                Some(format!("+91 98760 {:05}", 30_000 + i)),
            )],
            has_more: true,
            total: Some(99_999),
        })
    }

    async fn bulk_match(
        &self,
        _people: &[providers::apollo::MatchDetail],
        _webhook_url: Option<&str>,
    ) -> Result<Vec<Option<providers::apollo::MatchedPerson>>, providers::apollo::ApolloError> {
        Ok(vec![])
    }
}

/// Round 5, 5.1: a list past 500 pages (50,000 contacts) is cut there, and the preview says so
/// instead of cutting it silently.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_list_past_50000_contacts_is_cut_and_the_preview_says_so(pool: PgPool) {
    let l = setup(pool)
        .await
        .with_apollo(ApolloDeps::with_client(Arc::new(Endless)));
    let (st, v) = l.start_apollo_preview(&l.lead, "endless").await;
    assert_eq!(st, StatusCode::ACCEPTED, "{v}");
    let token = v["token"].as_str().unwrap().to_string();
    // Read from page 498 on (as if the earlier pages were read): the last pages, then the cut.
    let step = api::sales_jobs::imports::stage_apollo_pages(
        &l.h.state,
        l.h.studio.id,
        Uuid::parse_str(&token).unwrap(),
        "endless",
        api::sales_jobs::imports::StageAt {
            page: 498,
            ..api::sales_jobs::imports::StageAt::start()
        },
        None,
        std::time::Duration::from_secs(600),
    )
    .await
    .unwrap();
    assert_eq!(step, api::sales_jobs::imports::StageStep::Finished);
    let (st, p) = l
        .get(&format!("/api/sales/imports/{token}/preview"), &l.lead)
        .await;
    assert_eq!(st, StatusCode::OK, "{p}");
    assert_eq!(p["rows"], 3);
    assert!(
        p["problems"][0]
            .as_str()
            .is_some_and(|s| s.contains("longer than 50,000 contacts")),
        "{p}"
    );
    // The queued run from page 1 finds it read and stops.
    l.run_jobs().await;
    let (_, p) = l
        .get(&format!("/api/sales/imports/{token}/preview"), &l.lead)
        .await;
    assert_eq!(p["rows"], 3, "{p}");
}

/// Round 6, 5.4: asking after a reading keeps it going. Asked at +90 s, its job run at +180 s
/// reads on (90 s since the ask); and at the edge, a job run 119 s after the last ask reads on
/// while one run 121 s after stops as `preview_abandoned`.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_reading_that_is_asked_after_is_not_abandoned(pool: PgPool) {
    let fake = FakeApollo::new()
        .with_list("l1", "Kept list", apollo_list(150, "k"))
        .with_list("l2", "Edge list", apollo_list(20, "e"))
        .with_list("l3", "Left list", apollo_list(20, "f"));
    let l = setup(pool)
        .await
        .with_apollo(ApolloDeps::with_client(Arc::new(fake.clone())));
    let later = |s: i64| {
        l.h.clock
            .set(l.h.clock.now() + chrono::Duration::seconds(s))
    };
    let (st, v) = l.start_apollo_preview(&l.lead, "l1").await;
    assert_eq!(st, StatusCode::ACCEPTED, "{v}");
    let uri = format!(
        "/api/sales/imports/{}/preview",
        v["token"].as_str().unwrap()
    );
    later(90);
    let (st, _) = l.get(&uri, &l.lead).await;
    assert_eq!(st, StatusCode::ACCEPTED);
    later(90);
    l.run_jobs().await;
    let (st, p) = l.get(&uri, &l.lead).await;
    assert_eq!(st, StatusCode::OK, "it read on: {p}");
    assert_eq!(p["rows"], 150);

    let (_, v) = l.start_apollo_preview(&l.lead, "l2").await;
    let edge = format!(
        "/api/sales/imports/{}/preview",
        v["token"].as_str().unwrap()
    );
    later(119);
    l.run_jobs().await;
    let (st, p) = l.get(&edge, &l.lead).await;
    assert_eq!(st, StatusCode::OK, "119 s after the ask it reads on: {p}");

    let (_, v) = l.start_apollo_preview(&l.lead, "l3").await;
    let left = format!(
        "/api/sales/imports/{}/preview",
        v["token"].as_str().unwrap()
    );
    later(121);
    l.run_jobs().await;
    let (st, e) = l.get(&left, &l.lead).await;
    assert_eq!(
        (st, e["error"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("preview_abandoned")),
        "121 s after the ask it stops"
    );
}

/// Round 6, 5.3: a reading whose job died at the runner (dead, or gone) says so on the next ask
/// (`apollo_unavailable`) instead of "still reading" for good; a queued job keeps it reading.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_reading_whose_job_died_says_so(pool: PgPool) {
    let fake = FakeApollo::new().with_list("l1", "Dev Furniture", apollo_list(30, "d"));
    let l = setup(pool)
        .await
        .with_apollo(ApolloDeps::with_client(Arc::new(fake.clone())));
    let (st, v) = l.start_apollo_preview(&l.lead, "l1").await;
    assert_eq!(st, StatusCode::ACCEPTED, "{v}");
    let token = v["token"].as_str().unwrap().to_string();
    let uri = format!("/api/sales/imports/{token}/preview");
    l.h.clock
        .set(l.h.clock.now() + chrono::Duration::seconds(20));
    let (st, _) = l.get(&uri, &l.lead).await;
    assert_eq!(st, StatusCode::ACCEPTED, "its job is queued: still reading");
    // The runner gave the job up (a panic or the 5-minute cut on its last attempt).
    sqlx::query(
        "update app.sales_jobs set status = 'dead', attempts = 4, finished_at = now(), \
           last_error = 'timed out after 5 minutes' \
         where kind = 'imports.apollo_stage' and payload ->> 'job_id' = $1",
    )
    .bind(&token)
    .execute(&l.h.db.admin)
    .await
    .unwrap();
    // Within 15 s of the last ask nothing is looked at; after that, the ask finds no job.
    let (st, _) = l.get(&uri, &l.lead).await;
    assert_eq!(st, StatusCode::ACCEPTED);
    l.h.clock
        .set(l.h.clock.now() + chrono::Duration::seconds(20));
    let (st, e) = l.get(&uri, &l.lead).await;
    assert_eq!(
        (st, e["error"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("apollo_unavailable"))
    );
    let (st, _) = l.start(&token, "Dev Furniture", false).await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        !fake.calls().iter().any(|c| c.starts_with("contacts:")),
        "{:?}",
        fake.calls()
    );
}

/// Round 6, 5.3: on a reading's last attempt the job arms a guard; dropped armed (the run
/// panicked, or the runner cut it off), the preview fails at once. Disarmed, nothing changes.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_reading_cut_off_on_its_last_attempt_says_so(pool: PgPool) {
    use api::sales_jobs::imports::FailIfDropped;
    let fake = FakeApollo::new()
        .with_list("l1", "Dev Furniture", apollo_list(30, "c"))
        .with_list("l2", "Other list", apollo_list(30, "o"));
    let l = setup(pool)
        .await
        .with_apollo(ApolloDeps::with_client(Arc::new(fake.clone())));
    let (_, a) = l.start_apollo_preview(&l.lead, "l1").await;
    let (_, b) = l.start_apollo_preview(&l.lead, "l2").await;
    let cut = Uuid::parse_str(a["token"].as_str().unwrap()).unwrap();
    let kept = Uuid::parse_str(b["token"].as_str().unwrap()).unwrap();
    FailIfDropped::new(&l.h.state, l.h.studio.id, kept).disarm();
    drop(FailIfDropped::new(&l.h.state, l.h.studio.id, cut));
    // The guard fails it on a task of its own.
    let error = format!(
        "select count(*) from app.sales_import_jobs where id = '{cut}' \
         and options -> 'apollo_stage' ->> 'error' = 'apollo_unavailable' \
         and options -> 'apollo_stage' ->> 'staging' = 'false'"
    );
    for _ in 0..100 {
        if l.count(&error).await == 1 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    let (st, e) = l
        .get(&format!("/api/sales/imports/{cut}/preview"), &l.lead)
        .await;
    assert_eq!(
        (st, e["error"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("apollo_unavailable"))
    );
    let (st, _) = l
        .get(&format!("/api/sales/imports/{kept}/preview"), &l.lead)
        .await;
    assert_eq!(st, StatusCode::ACCEPTED, "disarmed: still reading");
    // A ready preview is never failed by a late guard.
    l.run_jobs().await;
    drop(FailIfDropped::new(&l.h.state, l.h.studio.id, kept));
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    let (st, p) = l
        .get(&format!("/api/sales/imports/{kept}/preview"), &l.lead)
        .await;
    assert_eq!(st, StatusCode::OK, "{p}");
}

/// Round 6, 5.6: one stray cell far to the right of a sheet (column XFD) is not read, so the row
/// is staged a few cells long; a header row wider than 200 columns is refused.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_far_right_cell_is_not_read_and_a_wide_header_is_refused(pool: PgPool) {
    let l = setup(pool).await;
    let (st, p) = l
        .upload(&l.lead, "far_cell.xlsx", fixture("far_cell.xlsx"))
        .await;
    assert_eq!(st, StatusCode::OK, "{p}");
    assert_eq!(p["rows"], 1);
    assert_eq!(p["columns"].as_array().map(Vec::len), Some(3), "{p}");
    let token = p["token"].as_str().unwrap();
    assert_eq!(
        l.count(&format!(
            "select max(jsonb_array_length(data -> 'cells'))::bigint from app.sales_import_rows \
             where job_id = '{token}'"
        ))
        .await,
        3
    );
    let (st, e) = l
        .upload(&l.lead, "wide_header.xlsx", fixture("wide_header.xlsx"))
        .await;
    assert_eq!(
        (st, e["error"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("too_many_columns"))
    );
    assert_eq!(
        l.count("select count(*) from app.sales_import_jobs").await,
        1,
        "nothing stays behind from the refused file"
    );
}
