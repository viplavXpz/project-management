//! Lane C, Task C2: outgoing calls through the (fake) provider, the calling setup and the
//! provider's callback.

use axum::http::{Method, StatusCode};
use chrono::{DateTime, Duration, Utc};
use db::sales::testing as fx;
use db::sales::testing::SalesWorld;
use domain::ids::UserId;
use domain::sales::ids::SalesPersonId;
use providers::calls::{CallDetails, CallError, FakeCalls, FakeRequest};
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

use crate::common::*;

pub(super) const HOOK_KEY: &str = api::sales_deps::calls::FAKE_WEBHOOK_KEY;

/// A studio with the sales world, rep A set up for calling and ready, and one of rep A's people.
pub(super) struct Calling {
    pub h: Harness,
    pub w: SalesWorld,
    pub fake: FakeCalls,
    pub anita: SalesPersonId,
    pub anita_phone: Uuid,
    pub rep_a: String,
    pub rep_b: String,
    pub lead: String,
}

pub(super) async fn calling(pool: PgPool) -> Calling {
    let h = harness(pool).await;
    let mut c = h.db.admin.acquire().await.unwrap();
    let w = fx::world_in(&h.studio, &mut c, h.roles).await.unwrap();
    let co = fx::company(&mut c, w.studio, Some(w.rep_a), "Brightleaf")
        .await
        .unwrap();
    let anita = fx::person(&mut c, co, "Anita Rao", "UNKNOWN", Some("+919876501234"))
        .await
        .unwrap();
    let anita_phone = phone_of(&mut c, anita).await;
    softphone(&mut c, &w, w.rep_a, "ravi@xperie.nz", true).await;
    drop(c);
    let fake = h.state.sales.calls.fake.clone().expect("the fake provider");
    let rep_a = h.session_for(w.rep_a).await;
    let rep_b = h.session_for(w.rep_b).await;
    let lead = h.session_for(w.lead).await;
    let me = Calling {
        h,
        w,
        fake,
        anita,
        anita_phone,
        rep_a,
        rep_b,
        lead,
    };
    let (s, _) = me.ready(&me.rep_a).await;
    assert_eq!(s, StatusCode::OK);
    me
}

pub(super) async fn phone_of(c: &mut sqlx::PgConnection, p: SalesPersonId) -> Uuid {
    sqlx::query_scalar("select id from app.sales_phones where person_id = $1 and is_main")
        .bind(p.as_uuid())
        .fetch_one(c)
        .await
        .unwrap()
}

/// Set a rep up for calling (as the calling admin would), switched on or not.
pub(super) async fn softphone(
    c: &mut sqlx::PgConnection,
    w: &SalesWorld,
    rep: UserId,
    email: &str,
    enabled: bool,
) {
    let user = email.split('@').next().unwrap();
    sqlx::query(
        "insert into app.sales_softphones (user_id, studio_id, provider_user, sip_id, enabled, updated_at) \
         values ($1, $2, $3, $4, $5, now())",
    )
    .bind(rep.as_uuid())
    .bind(w.studio.as_uuid())
    .bind(email)
    .bind(format!("sip:{user}"))
    .bind(enabled)
    .execute(c)
    .await
    .unwrap();
}

impl Calling {
    pub async fn call(
        &self,
        method: Method,
        uri: &str,
        session: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let res = self.h.call(method, uri, Some(session), body).await;
        let status = res.status();
        (status, body_json(res).await)
    }

    /// The rep's phone tab says it is ready.
    pub async fn ready(&self, session: &str) -> (StatusCode, Value) {
        self.call(
            Method::POST,
            "/api/sales/calling/ready",
            session,
            Some(json!({ "ready": true })),
        )
        .await
    }

    /// Rep A presses Call on Anita's main number; the call's id.
    pub async fn start(&self) -> Uuid {
        let (s, b) = self
            .call(
                Method::POST,
                "/api/sales/calls",
                &self.rep_a,
                Some(json!({ "person_id": self.anita, "phone_id": self.anita_phone })),
            )
            .await;
        assert_eq!(s, StatusCode::CREATED, "{b}");
        b["call_id"].as_str().unwrap().parse().unwrap()
    }

    /// (result, duration, talk, provider call id) of a call.
    pub async fn row(
        &self,
        id: Uuid,
    ) -> (Option<String>, Option<i32>, Option<i32>, Option<String>) {
        sqlx::query_as(
            "select result, duration_s, talk_s, provider_call_id from app.sales_calls where id = $1",
        )
        .bind(id)
        .fetch_one(&self.h.db.admin)
        .await
        .unwrap()
    }

    pub async fn provider_id(&self, id: Uuid) -> String {
        self.row(id).await.3.expect("a provider call id")
    }

    /// The provider's callback, as Exotel posts it.
    pub async fn hook(&self, key: &str, body: Value) -> StatusCode {
        self.h
            .call(
                Method::POST,
                &format!("/api/hooks/calls/exotel?key={key}"),
                None,
                Some(body),
            )
            .await
            .status()
    }

    /// Run every due sales job, again until none is due.
    pub async fn jobs(&self) -> usize {
        let handlers = api::sales_jobs::handlers();
        let mut total = 0;
        for _ in 0..20 {
            let n = api::sales_jobs::run_once(&self.h.state, &handlers, 2).await;
            if n == 0 {
                break;
            }
            total += n;
        }
        total
    }

    /// Move the clock on and run what fell due.
    pub async fn later(&self, by: Duration) -> usize {
        self.h.clock.set(self.now() + by);
        self.jobs().await
    }

    pub fn now(&self) -> DateTime<Utc> {
        use domain::clock::Clock;
        self.h.clock.now()
    }

    pub async fn count(&self, sql: &str) -> i64 {
        sqlx::query_scalar(sql)
            .fetch_one(&self.h.db.admin)
            .await
            .unwrap()
    }

    /// Mark a call ended in the browser and let the result come in.
    pub async fn ends(&self, id: Uuid, details: CallDetails) {
        self.fake
            .set_details(&self.provider_id(id).await, Ok(details));
        let (s, _) = self
            .call(
                Method::POST,
                &format!("/api/sales/calls/{id}/ended"),
                &self.rep_a,
                None,
            )
            .await;
        assert_eq!(s, StatusCode::OK);
        self.jobs().await;
    }
}

/// A finished record: completed with `talk` seconds of talk.
pub(super) fn completed(talk: i32) -> CallDetails {
    CallDetails {
        status: "completed".into(),
        duration_s: Some(29),
        talk_s: Some(talk),
        leg1_status: Some("completed".into()),
        leg2_status: Some("completed".into()),
        end: Some("2026-12-01 14:31:00".into()),
        raw: json!({ "Status": "completed" }),
        ..Default::default()
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_ready_rep_starts_a_call_and_a_row_exists(pool: PgPool) {
    let t = calling(pool).await;
    let id = t.start().await;
    type Row = (Uuid, String, String, String, String, String);
    let (rep, dir, source, number, provider, sid): Row = sqlx::query_as(
        "select rep_id, direction, source, number_e164, provider, provider_call_id \
         from app.sales_calls where id = $1",
    )
    .bind(id)
    .fetch_one(&t.h.db.admin)
    .await
    .unwrap();
    assert_eq!(rep, t.w.rep_a.as_uuid());
    assert_eq!(
        (
            dir.as_str(),
            source.as_str(),
            number.as_str(),
            provider.as_str()
        ),
        ("out", "browser", "+919876501234", "exotel")
    );
    assert_eq!(sid, "fake-1");
    assert_eq!(t.fake.starts(), 1);
    match &t.fake.requests()[0] {
        FakeRequest::Start(s) => {
            assert_eq!(s.rep_user, "ravi@xperie.nz");
            assert_eq!(s.to_e164, "+919876501234");
            assert_eq!(s.our_call_id, id.to_string());
        }
        other => panic!("{other:?}"),
    }
    let (s, b) = t
        .call(
            Method::GET,
            &format!("/api/sales/calls/{id}"),
            &t.rep_a,
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(b["state"], "ringing");
    assert_eq!(b["person_id"], t.anita.to_string());
    assert_eq!(b["direction"], "out");
    assert_eq!(b["wrapped_up"], false);
    assert!(b["result"].is_null());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn only_a_calling_admin_can_provision_or_switch_a_rep_on(pool: PgPool) {
    let t = calling(pool).await;
    let rep_b = t.w.rep_b;
    let provision = format!("/api/sales/calling/users/{rep_b}/provision");
    let switch = format!("/api/sales/calling/users/{rep_b}");
    // A rep: the setup does not exist for them.
    for (m, uri, body) in [
        (Method::GET, "/api/sales/calling/users".to_string(), None),
        (Method::POST, provision.clone(), None),
        (
            Method::PUT,
            switch.clone(),
            Some(json!({ "enabled": true })),
        ),
        (Method::GET, "/api/sales/settings/calling".to_string(), None),
    ] {
        let (s, _) = t.call(m.clone(), &uri, &t.rep_a, body).await;
        assert_eq!(s, StatusCode::NOT_FOUND, "{m} {uri}");
    }
    // The sales lead holds sales.calling_admin.
    let (s, b) = t.call(Method::POST, &provision, &t.lead, None).await;
    assert_eq!(s, StatusCode::OK, "{b}");
    assert_eq!(b["provisioned"], true);
    assert_eq!(b["enabled"], false);
    let (s, b) = t
        .call(
            Method::PUT,
            &switch,
            &t.lead,
            Some(json!({ "enabled": true, "mobile": "+919812345678" })),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{b}");
    assert_eq!(b["enabled"], true);
    assert_eq!(b["mobile"], "+919812345678");
    let (s, b) = t
        .call(Method::GET, "/api/sales/calling/users", &t.lead, None)
        .await;
    assert_eq!(s, StatusCode::OK);
    let rows = b.as_array().unwrap();
    let rina = rows
        .iter()
        .find(|r| r["user_id"] == rep_b.to_string())
        .unwrap();
    assert_eq!(
        (rina["enabled"].clone(), rina["provisioned"].clone()),
        (json!(true), json!(true))
    );
    let ravi = rows
        .iter()
        .find(|r| r["user_id"] == t.w.rep_a.to_string())
        .unwrap();
    assert_eq!(ravi["enabled"], true);
    // A mobile that is not a number is refused.
    let (s, _) = t
        .call(
            Method::PUT,
            &switch,
            &t.lead,
            Some(json!({ "enabled": true, "mobile": "call me" })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    // Each change wrote an audit event.
    let n = t
        .count(
            "select count(*) from app.audit_events where action in \
             ('sales.calling_user_provisioned', 'sales.calling_user_changed')",
        )
        .await;
    assert_eq!(n, 2);
    // Settings: defaults, then a change (audited as a settings change).
    let (s, b) = t
        .call(Method::GET, "/api/sales/settings/calling", &t.lead, None)
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(
        b,
        json!({ "countries": ["+91"], "abroad": false, "retention_months": 12,
                "ring": { "owner_seconds": 20, "other_seconds": 15, "others": 3 },
                "missing_on_server": [] })
    );
    let next = json!({ "countries": ["+91", "+971"], "retention_months": 6,
                       "ring": { "owner_seconds": 25, "other_seconds": 10, "others": 2 } });
    let (s, b) = t
        .call(
            Method::PUT,
            "/api/sales/settings/calling",
            &t.lead,
            Some(next.clone()),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{b}");
    let mut answer = next.clone();
    answer["missing_on_server"] = json!([]);
    // Calling abroad stays off when not sent (22 Dec 2026).
    answer["abroad"] = json!(false);
    assert_eq!(b, answer);
    assert!(
        t.count("select count(*) from app.audit_events where action = 'sales.settings_changed'")
            .await
            >= 1
    );
    let (s, _) = t
        .call(
            Method::PUT,
            "/api/sales/settings/calling",
            &t.lead,
            Some(json!({ "countries": ["India"], "retention_months": 6,
                         "ring": { "owner_seconds": 25, "other_seconds": 10, "others": 2 } })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_refused_set_up_says_why(pool: PgPool) {
    let t = calling(pool).await;
    t.fake.script_provision(Err(CallError::Refused(
        "Exotel refused: the account is a trial.".into(),
    )));
    let (s, b) = t
        .call(
            Method::POST,
            &format!("/api/sales/calling/users/{}/provision", t.w.rep_b),
            &t.lead,
            None,
        )
        .await;
    assert_eq!(s, StatusCode::BAD_GATEWAY);
    assert_eq!(b["code"], "provider_refused");
    assert_eq!(b["message"], "Exotel refused: the account is a trial.");
}

/// The user ids Exotel was asked to set up, in order.
fn asked(fake: &FakeCalls) -> Vec<String> {
    fake.requests()
        .into_iter()
        .filter_map(|r| match r {
            FakeRequest::Provision { email, .. } => Some(email),
            _ => None,
        })
        .collect()
}

/// The stored Exotel user and SIP id of `user`.
async fn stored(t: &Calling, user: UserId) -> (Option<String>, Option<String>) {
    sqlx::query_as("select provider_user, sip_id from app.sales_softphones where user_id = $1")
        .bind(user.as_uuid())
        .fetch_one(&t.h.db.admin)
        .await
        .unwrap()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_stale_exotel_user_is_set_up_again_under_the_calls_address(pool: PgPool) {
    let t = calling(pool).await;
    let uri = format!("/api/sales/calling/users/{}/provision", t.w.rep_b);
    // A live mapping: the rep's own address, asked once.
    let (s, b) = t.call(Method::POST, &uri, &t.lead, None).await;
    assert_eq!(s, StatusCode::OK, "{b}");
    let own = asked(&t.fake).pop().unwrap();
    assert_eq!(stored(&t, t.w.rep_b).await.0.as_deref(), Some(own.as_str()));
    assert_eq!(asked(&t.fake).len(), 1);
    // Exotel's user behind that address is deleted: the alias is used and kept.
    t.fake.script_provision(Err(CallError::StaleUser));
    let (s, b) = t.call(Method::POST, &uri, &t.lead, None).await;
    assert_eq!(s, StatusCode::OK, "{b}");
    let (local, domain) = own.split_once('@').unwrap();
    let alias = format!("{local}+calls@{domain}");
    assert_eq!(asked(&t.fake)[1..], [own.clone(), alias.clone()]);
    assert_eq!(
        stored(&t, t.w.rep_b).await,
        (Some(alias.clone()), Some(format!("sip:{local}+calls")))
    );
    // The alias is stale too: refused with the reason, asked once, nothing changed.
    t.fake.script_provision(Err(CallError::StaleUser));
    let (s, b) = t.call(Method::POST, &uri, &t.lead, None).await;
    assert_eq!(s, StatusCode::BAD_GATEWAY, "{b}");
    assert_eq!(b["code"], "provider_refused");
    assert!(
        b["message"].as_str().unwrap().contains("deleted at Exotel"),
        "{b}"
    );
    assert_eq!(asked(&t.fake).len(), 4);
    assert_eq!(stored(&t, t.w.rep_b).await.0, Some(alias));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_stale_alias_on_the_first_retry_is_refused(pool: PgPool) {
    let t = calling(pool).await;
    t.fake.script_provision(Err(CallError::StaleUser));
    t.fake.script_provision(Err(CallError::StaleUser));
    let (s, b) = t
        .call(
            Method::POST,
            &format!("/api/sales/calling/users/{}/provision", t.w.rep_b),
            &t.lead,
            None,
        )
        .await;
    assert_eq!(s, StatusCode::BAD_GATEWAY, "{b}");
    assert!(
        b["message"].as_str().unwrap().contains("deleted at Exotel"),
        "{b}"
    );
    assert_eq!(asked(&t.fake).len(), 2);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn every_why_not_answers_409_with_its_code(pool: PgPool) {
    let t = calling(pool).await;
    let mut c = t.h.db.admin.acquire().await.unwrap();
    let co = fx::company(&mut c, t.w.studio, Some(t.w.rep_a), "Lumen Audio")
        .await
        .unwrap();
    let dnc = fx::person(&mut c, co, "Rohan Shah", "UNKNOWN", Some("+919876501235"))
        .await
        .unwrap();
    sqlx::query("update app.sales_people set do_not_contact = true where id = $1")
        .bind(dnc.as_uuid())
        .execute(&mut *c)
        .await
        .unwrap();
    let bad = fx::person(&mut c, co, "Priya Nair", "UNKNOWN", Some("+919876501236"))
        .await
        .unwrap();
    sqlx::query("update app.sales_phones set valid = false where person_id = $1")
        .bind(bad.as_uuid())
        .execute(&mut *c)
        .await
        .unwrap();
    let dubai = fx::person(&mut c, co, "Sana Iqbal", "UNKNOWN", Some("+971501234567"))
        .await
        .unwrap();
    let other = fx::person(&mut c, co, "Vikram Bose", "UNKNOWN", Some("+919876501237"))
        .await
        .unwrap();
    let (dnc_ph, bad_ph, dubai_ph, other_ph) = (
        phone_of(&mut c, dnc).await,
        phone_of(&mut c, bad).await,
        phone_of(&mut c, dubai).await,
        phone_of(&mut c, other).await,
    );
    softphone(&mut c, &t.w, t.w.rep_b, "rina@xperie.nz", false).await;
    let rinas = fx::company(&mut c, t.w.studio, Some(t.w.rep_b), "Nord Home")
        .await
        .unwrap();
    let karan = fx::person(
        &mut c,
        rinas,
        "Karan Mehta",
        "UNKNOWN",
        Some("+919876501238"),
    )
    .await
    .unwrap();
    let karan_ph = phone_of(&mut c, karan).await;
    drop(c);
    let press = async |session: &str, person: SalesPersonId, phone: Uuid| {
        t.call(
            Method::POST,
            "/api/sales/calls",
            session,
            Some(json!({ "person_id": person, "phone_id": phone })),
        )
        .await
    };
    for (person, phone, code) in [
        (dnc, dnc_ph, "do_not_contact"),
        (bad, bad_ph, "invalid_number"),
        (dubai, dubai_ph, "country_not_enabled"),
    ] {
        let (s, b) = press(&t.rep_a, person, phone).await;
        assert_eq!(s, StatusCode::CONFLICT, "{code}: {b}");
        assert_eq!(b["code"], code);
        assert!(b["message"].as_str().unwrap().ends_with('.'));
    }
    // Anita is not rep B's (404); rep B's own person: calling is off for rep B.
    let (s, _) = press(&t.rep_b, t.anita, t.anita_phone).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _) = press(&t.rep_a, t.anita, karan_ph).await;
    assert_eq!(s, StatusCode::NOT_FOUND, "a phone of another person");
    let (s, b) = press(&t.rep_b, karan, karan_ph).await;
    assert_eq!(
        (s, b["code"].clone()),
        (StatusCode::CONFLICT, json!("calling_off"))
    );
    // A call in progress.
    let first = t.start().await;
    let (s, b) = press(&t.rep_a, other, other_ph).await;
    assert_eq!(
        (s, b["code"].clone()),
        (StatusCode::CONFLICT, json!("call_in_progress"))
    );
    // It ends: now its wrap-up waits, except "Call again" to Anita.
    t.ends(first, completed(0)).await;
    assert_eq!(t.row(first).await.0.as_deref(), Some("no_answer"));
    t.h.clock.set(t.now() + Duration::seconds(30));
    let (s, b) = press(&t.rep_a, other, other_ph).await;
    assert_eq!(
        (s, b["code"].clone()),
        (StatusCode::CONFLICT, json!("wrap_up_pending"))
    );
    let again = t.start().await;
    assert_ne!(again, first);
    t.ends(again, completed(0)).await;
    // The provider refuses: a plain message, and no call row is left behind.
    t.h.clock.set(t.now() + Duration::seconds(30));
    let before = t.count("select count(*) from app.sales_calls").await;
    t.fake.script_start(Err(CallError::Refused(
        "Exotel refused the call: the account is not fully activated.".into(),
    )));
    let (s, b) = press(&t.rep_a, t.anita, t.anita_phone).await;
    assert_eq!(s, StatusCode::BAD_GATEWAY);
    assert_eq!(b["code"], "provider_refused");
    assert_eq!(
        b["message"],
        "Exotel refused the call: the account is not fully activated."
    );
    assert_eq!(
        t.count("select count(*) from app.sales_calls").await,
        before
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_second_click_within_ten_seconds_is_the_same_call(pool: PgPool) {
    let t = calling(pool).await;
    let body = json!({ "person_id": t.anita, "phone_id": t.anita_phone });
    let (a, b) = tokio::join!(
        t.call(
            Method::POST,
            "/api/sales/calls",
            &t.rep_a,
            Some(body.clone())
        ),
        t.call(
            Method::POST,
            "/api/sales/calls",
            &t.rep_a,
            Some(body.clone())
        ),
    );
    assert_eq!(a.0, StatusCode::CREATED, "{}", a.1);
    assert_eq!(b.0, StatusCode::CREATED, "{}", b.1);
    assert_eq!(a.1["call_id"], b.1["call_id"]);
    t.h.clock.set(t.now() + Duration::seconds(9));
    let (s, c) = t
        .call(
            Method::POST,
            "/api/sales/calls",
            &t.rep_a,
            Some(body.clone()),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED);
    assert_eq!(c["call_id"], a.1["call_id"]);
    assert_eq!(t.fake.starts(), 1, "one ring");
    assert_eq!(t.count("select count(*) from app.sales_calls").await, 1);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_result_arrives_without_the_browser(pool: PgPool) {
    let t = calling(pool).await;
    let id = t.start().await;
    let sid = t.provider_id(id).await;
    t.fake.set_details(&sid, Ok(completed(14)));
    // The rep closed the tab: no /ended. Exotel's callback alone finishes the call.
    assert_eq!(
        t.hook(HOOK_KEY, json!({ "CallSid": sid, "Status": "completed" }))
            .await,
        StatusCode::OK
    );
    assert_eq!(
        t.count("select count(*) from app.sales_call_events").await,
        1
    );
    t.jobs().await;
    let (result, duration, talk, _) = t.row(id).await;
    assert_eq!(result.as_deref(), Some("answered"));
    assert_eq!((duration, talk), (Some(29), Some(14)));
    // It waits as "1 call to wrap up" at the next sign-in.
    let (s, b) = t
        .call(
            Method::GET,
            "/api/sales/calls/pending-wrap-up",
            &t.rep_a,
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(b.as_array().unwrap().len(), 1);
    assert_eq!(b[0]["id"], id.to_string());
    assert_eq!(b[0]["result"], "answered");
    assert_eq!(b[0]["state"], "ended");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_safety_check_finds_the_result_when_nothing_else_comes(pool: PgPool) {
    let t = calling(pool).await;
    let id = t.start().await;
    let sid = t.provider_id(id).await;
    // Still talking at the first check: it looks again later, without giving up.
    t.fake.set_details(
        &sid,
        Ok(CallDetails {
            status: "in-progress".into(),
            ..Default::default()
        }),
    );
    t.later(Duration::minutes(1)).await;
    assert_eq!(t.row(id).await.0, None);
    t.later(Duration::minutes(30)).await;
    assert_eq!(t.row(id).await.0, None);
    t.fake.set_details(&sid, Ok(completed(40)));
    t.later(Duration::minutes(3)).await;
    assert_eq!(t.row(id).await.0.as_deref(), Some("answered"));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_call_with_no_record_ends_failed_after_the_retries(pool: PgPool) {
    let t = calling(pool).await;
    let id = t.start().await;
    let (s, _) = t
        .call(
            Method::POST,
            &format!("/api/sales/calls/{id}/ended"),
            &t.rep_a,
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    // 10 s, 30 s, 2 min, 10 min: then it is a failed call.
    for step in [0, 10, 30, 120] {
        t.later(Duration::seconds(step)).await;
        assert_eq!(t.row(id).await.0, None, "after {step} s");
    }
    t.later(Duration::minutes(10)).await;
    assert_eq!(t.row(id).await.0.as_deref(), Some("failed"));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_late_or_repeated_callback_changes_nothing(pool: PgPool) {
    let t = calling(pool).await;
    // A callback for a call we do not know yet (it came before the start answer) is kept.
    assert_eq!(
        t.hook(
            HOOK_KEY,
            json!({ "CallSid": "fake-1", "Status": "ringing" })
        )
        .await,
        StatusCode::OK
    );
    let id = t.start().await;
    let sid = t.provider_id(id).await;
    assert_eq!(sid, "fake-1");
    t.fake.set_details(&sid, Ok(completed(14)));
    t.hook(HOOK_KEY, json!({ "CallSid": sid, "Status": "completed" }))
        .await;
    t.jobs().await;
    assert_eq!(t.row(id).await.0.as_deref(), Some("answered"));
    // Later, Exotel's record says something else, and the callback comes twice more.
    t.fake.set_details(
        &sid,
        Ok(CallDetails {
            status: "no-answer".into(),
            duration_s: Some(3),
            talk_s: Some(0),
            ..Default::default()
        }),
    );
    for _ in 0..2 {
        assert_eq!(
            t.hook(HOOK_KEY, json!({ "CallSid": sid, "Status": "no-answer" }))
                .await,
            StatusCode::OK
        );
    }
    t.later(Duration::minutes(15)).await;
    let (result, duration, talk, _) = t.row(id).await;
    assert_eq!(result.as_deref(), Some("answered"));
    assert_eq!((duration, talk), (Some(29), Some(14)));
    assert_eq!(t.count("select count(*) from app.sales_calls").await, 1);
    // A form-encoded callback is read too.
    let res =
        t.h.send(
            axum::http::Request::post(format!("/api/hooks/calls/exotel?key={HOOK_KEY}"))
                .header("content-type", "application/x-www-form-urlencoded")
                .body(axum::body::Body::from(format!(
                    "CallSid={sid}&Status=completed"
                )))
                .unwrap(),
        )
        .await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(
        t.count("select count(*) from app.sales_call_events where provider_call_id = 'fake-1'")
            .await,
        5
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_wrong_key_is_404_and_stores_nothing(pool: PgPool) {
    let t = calling(pool).await;
    for key in ["nope", "", "test-calls-ke", "test-calls-keyy"] {
        assert_eq!(
            t.hook(key, json!({ "CallSid": "fake-1" })).await,
            StatusCode::NOT_FOUND,
            "{key:?}"
        );
    }
    let res =
        t.h.call(
            Method::POST,
            "/api/hooks/calls/exotel",
            None,
            Some(json!({})),
        )
        .await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
    let res =
        t.h.call(
            Method::GET,
            "/api/hooks/calls/exotel/route?key=nope&CallSid=x&CallFrom=09876501234",
            None,
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
    assert_eq!(
        t.count("select count(*) from app.sales_call_events").await,
        0
    );
    assert_eq!(t.count("select count(*) from app.sales_jobs").await, 0);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn config_returns_the_login_only_to_its_owner(pool: PgPool) {
    let t = calling(pool).await;
    let (s, b) = t
        .call(Method::GET, "/api/sales/calling/config", &t.rep_a, None)
        .await;
    assert_eq!(s, StatusCode::OK, "{b}");
    assert_eq!(b["enabled"], true);
    assert_eq!(b["login"]["user_name"], "ravi");
    assert_eq!(b["login"]["secret"], "fake-secret");
    assert_eq!(b["countries"], json!(["+91"]));
    // Read from the provider for the signed-in rep only.
    assert!(
        t.fake
            .requests()
            .contains(&FakeRequest::Login("ravi@xperie.nz".into()))
    );
    // Rep B and the lead have no calling: off, never a 404 (the web asks only when `calling_on`).
    for who in [&t.rep_b, &t.lead] {
        let (s, b) = t
            .call(Method::GET, "/api/sales/calling/config", who, None)
            .await;
        assert_eq!(s, StatusCode::OK, "{b}");
        assert_eq!(b["enabled"], false);
        assert!(b["login"].is_null(), "{b}");
    }
    // Someone with no sales role has no sales area at all (and `calling_on` false: the web
    // never asks).
    let artist = t.h.session_for(t.w.artist).await;
    let (s, _) = t
        .call(Method::GET, "/api/sales/calling/config", &artist, None)
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (_, me) = t.call(Method::GET, "/api/me", &artist, None).await;
    assert_eq!(me["calling_on"], false);
    // Switched off: no login any more, and the phone cannot say it is ready.
    let (s, _) = t
        .call(
            Method::PUT,
            &format!("/api/sales/calling/users/{}", t.w.rep_a),
            &t.lead,
            Some(json!({ "enabled": false })),
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    let (s, b) = t
        .call(Method::GET, "/api/sales/calling/config", &t.rep_a, None)
        .await;
    assert_eq!((s, b["enabled"].as_bool()), (StatusCode::OK, Some(false)));
    assert!(b["login"].is_null());
    let (s, _) = t.ready(&t.rep_a).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn another_reps_call_is_404(pool: PgPool) {
    let t = calling(pool).await;
    let id = t.start().await;
    for (m, uri) in [
        (Method::GET, format!("/api/sales/calls/{id}")),
        (Method::POST, format!("/api/sales/calls/{id}/ended")),
        (Method::GET, format!("/api/sales/calls/{id}/caller")),
        (Method::GET, format!("/api/sales/calls/{id}/recording")),
        (Method::GET, format!("/api/sales/calls/{}", Uuid::now_v7())),
    ] {
        let (s, _) = t.call(m.clone(), &uri, &t.rep_b, None).await;
        assert_eq!(s, StatusCode::NOT_FOUND, "{m} {uri}");
    }
    assert_eq!(
        t.count(
            "select count(*) from app.sales_jobs \
             where kind = 'calling.sync_result' and payload->>'why' = 'ended'"
        )
        .await,
        0
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn pending_wrap_up_lists_finished_unwrapped_calls(pool: PgPool) {
    let t = calling(pool).await;
    let id = t.start().await;
    // Not finished yet: nothing waits.
    let (s, b) = t
        .call(
            Method::GET,
            "/api/sales/calls/pending-wrap-up",
            &t.rep_a,
            None,
        )
        .await;
    assert_eq!((s, b), (StatusCode::OK, json!([])));
    t.fake
        .set_details(&t.provider_id(id).await, Ok(completed(0)));
    let (s, b) = t
        .call(
            Method::POST,
            &format!("/api/sales/calls/{id}/ended"),
            &t.rep_a,
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(b["id"], id.to_string());
    // The start's own check, plus the browser's hang-up: now and again in 30 s.
    assert_eq!(
        t.count("select count(*) from app.sales_jobs where kind = 'calling.sync_result'")
            .await,
        3
    );
    t.jobs().await;
    let (_, b) = t
        .call(
            Method::GET,
            "/api/sales/calls/pending-wrap-up",
            &t.rep_a,
            None,
        )
        .await;
    assert_eq!(b.as_array().unwrap().len(), 1);
    assert_eq!(b[0]["result"], "no_answer");
    assert_eq!(b[0]["person_id"], t.anita.to_string());
    // Rep B sees none of it.
    let (_, b) = t
        .call(
            Method::GET,
            "/api/sales/calls/pending-wrap-up",
            &t.rep_b,
            None,
        )
        .await;
    assert_eq!(b, json!([]));
    // Wrapped up (lane A's wrap-up marks it): no longer pending.
    sqlx::query("update app.sales_calls set wrapped_up_at = now() where id = $1")
        .bind(id)
        .execute(&t.h.db.admin)
        .await
        .unwrap();
    let (_, b) = t
        .call(
            Method::GET,
            "/api/sales/calls/pending-wrap-up",
            &t.rep_a,
            None,
        )
        .await;
    assert_eq!(b, json!([]));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn calling_back_clears_the_missed_call_in_the_inbox(pool: PgPool) {
    let t = calling(pool).await;
    sqlx::query(
        "update app.sales_people set needs_call_at = $2, needs_call_last_at = $2 where id = $1",
    )
    .bind(t.anita.as_uuid())
    .bind(t.now() - Duration::hours(1))
    .execute(&t.h.db.admin)
    .await
    .unwrap();
    t.start().await;
    let waiting: Option<DateTime<Utc>> =
        sqlx::query_scalar("select needs_call_at from app.sales_people where id = $1")
            .bind(t.anita.as_uuid())
            .fetch_one(&t.h.db.admin)
            .await
            .unwrap();
    assert_eq!(waiting, None);
}

/// The lane's own tables under row-level security (the shared zero-rows check cannot seed them):
/// no context and a studio artist see nothing; a rep sees their own softphone and their own
/// call's state, never a colleague's; the provider's callbacks are for the system context only.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_lane_tables_keep_to_their_owners(pool: PgPool) {
    let t = calling(pool).await;
    let mut c = t.h.db.admin.acquire().await.unwrap();
    softphone(&mut c, &t.w, t.w.rep_b, "rina@xperie.nz", true).await;
    drop(c);
    let id = t.start().await;
    let sid = t.provider_id(id).await;
    t.hook(HOOK_KEY, json!({ "CallSid": sid })).await;
    t.ends(id, completed(14)).await;
    let tables = ["sales_softphones", "sales_call_events", "sales_call_state"];
    for table in tables {
        let stored: i64 = t.count(&format!("select count(*) from app.{table}")).await;
        assert!(stored > 0, "{table}: seeded");
        let seen: i64 = sqlx::query_scalar(&format!("select count(*) from app.{table}"))
            .fetch_one(&t.h.db.app)
            .await
            .unwrap();
        assert_eq!(seen, 0, "{table}: visible without a context");
    }
    let count = async |who: UserId, table: &str| -> i64 {
        db::tx::with_user(&t.h.db.app, who, async |c| {
            sqlx::query_scalar(&format!("select count(*) from app.{table}"))
                .fetch_one(c)
                .await
        })
        .await
        .unwrap()
    };
    for table in tables {
        assert_eq!(count(t.w.artist, table).await, 0, "artist: {table}");
    }
    assert_eq!(count(t.w.rep_a, "sales_softphones").await, 1);
    assert_eq!(count(t.w.rep_b, "sales_softphones").await, 1);
    assert_eq!(count(t.w.lead, "sales_softphones").await, 2);
    assert_eq!(count(t.w.rep_a, "sales_call_state").await, 1);
    assert_eq!(count(t.w.rep_b, "sales_call_state").await, 0);
    for who in [t.w.rep_a, t.w.lead] {
        assert_eq!(count(who, "sales_call_events").await, 0);
    }
    // A rep cannot switch calling on for themself, nor mark a colleague's phone ready.
    let wrote = db::tx::with_user(&t.h.db.app, t.w.rep_b, async |c| {
        sqlx::query("update app.sales_softphones set enabled = true, ready_until = now()")
            .execute(c)
            .await
            .map(|r| r.rows_affected())
    })
    .await
    .unwrap();
    assert_eq!(wrote, 0);
}
