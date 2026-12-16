//! QC by a colleague (the team runs itself, Task 6): who may ask, check and withdraw, what ends a
//! request, races against a replaced file, and nothing of it at the client.
//! `cargo test -p api --test it qc::`

use axum::http::{Method, StatusCode};
use chrono::{Duration, NaiveDate};
use db::testing::{NewFile, NewVersion};
use db::versions::{FileRef, ItemInput};
use domain::ids::{FileId, SlotId, UserId, VersionId};
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

use crate::common::*;
use crate::rounds::slice_b::{W, unprocessable, w};

/// The world of the rounds tests and Draft 2, made and uploaded by Arun.
struct T {
    w: W,
    arun: UserId,
    /// Full-time, not on the project.
    mia: UserId,
    mia_s: String,
    v: Uuid,
    item: Uuid,
}

async fn t(pool: PgPool) -> T {
    let w = w(pool).await;
    let arun: Uuid = sqlx::query_scalar("select id from app.users where display_name = 'Arun'")
        .fetch_one(&w.h.db.admin)
        .await
        .unwrap();
    let arun = UserId(arun);
    let mia =
        w.h.studio
            .staff("Mia", "mia@xperie.nz", w.h.roles.artist)
            .await
            .unwrap();
    let (a, b) = (
        file(&w, "a2.png", arun).await,
        file(&w, "b2.png", arun).await,
    );
    let v = version(&w, 2, arun, &[(w.slots[0], a), (w.slots[1], b)]).await;
    let item = sqlx::query_scalar(
        "select id from app.version_items where version_id = $1 order by position limit 1",
    )
    .bind(v)
    .fetch_one(&w.h.db.admin)
    .await
    .unwrap();
    T {
        mia_s: w.h.session_for(mia).await,
        w,
        arun,
        mia,
        v,
        item,
    }
}

async fn file(w: &W, name: &str, by: UserId) -> Uuid {
    w.h.studio
        .file(NewFile {
            media_kind: "image",
            source_format: "png",
            content_type: "image/png",
            ..NewFile::ready(w.p1, "review", name, by)
        })
        .await
        .unwrap()
}

async fn version(w: &W, n: i32, by: UserId, items: &[(Uuid, Uuid)]) -> Uuid {
    w.h.studio
        .version(NewVersion {
            items,
            ..NewVersion::internal(w.ms, n, by)
        })
        .await
        .unwrap()
}

impl T {
    async fn ask(&self, s: &str, checker: UserId) -> (StatusCode, Value) {
        self.ask_of(s, self.v, json!({ "checker": checker })).await
    }
    async fn ask_of(&self, s: &str, v: Uuid, body: Value) -> (StatusCode, Value) {
        let uri = self.w.vv(v, "qc");
        self.w.call(Method::POST, &uri, s, Some(body)).await
    }
    /// Arun asks `checker` about `v`; the request.
    async fn asked_of(&self, v: Uuid, checker: UserId) -> Uuid {
        let (status, body) = self
            .ask_of(&self.w.arun_s, v, json!({ "checker": checker }))
            .await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
        assert_eq!(body["state"], "asked");
        body["id"].as_str().unwrap().parse().unwrap()
    }
    async fn asked(&self, checker: UserId) -> Uuid {
        self.asked_of(self.v, checker).await
    }
    async fn answer(&self, s: &str, q: Uuid, passed: bool) -> (StatusCode, Value) {
        let uri = self.w.vv(self.v, &format!("qc/{q}/answer"));
        self.w
            .call(Method::POST, &uri, s, Some(json!({ "passed": passed })))
            .await
    }
    async fn withdraw(&self, s: &str, q: Uuid) -> (StatusCode, Value) {
        let uri = self.w.vv(self.v, &format!("qc/{q}/withdraw"));
        self.w.call(Method::POST, &uri, s, None).await
    }
    async fn comment_on(&self, s: &str, item: Uuid) {
        let uri = self.w.vv(self.v, "comments");
        let body = json!({
            "item_id": item, "body": "Edge of the label flickers.", "anchor": { "kind": "whole" },
        });
        let (status, body) = self.w.call(Method::POST, &uri, s, Some(body)).await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
    }
    /// The version's item in `slot` now.
    async fn item_in(&self, slot: Uuid) -> (Uuid, Uuid) {
        sqlx::query_as(
            "select id, file_id from app.version_items where version_id = $1 and slot_id = $2",
        )
        .bind(self.v)
        .bind(slot)
        .fetch_one(&self.w.h.db.admin)
        .await
        .unwrap()
    }
    /// The `qc` of the version as Lena reads it.
    async fn qc(&self) -> Value {
        let uri = format!("/api/projects/{}/versions/{}", self.w.p1, self.v);
        let (status, body) = self.w.call(Method::GET, &uri, &self.w.lena_s, None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body["qc"].clone()
    }
    /// The state of request `q` in the database.
    async fn state(&self, q: Uuid) -> String {
        sqlx::query_scalar("select state from app.qc_requests where id = $1")
            .bind(q)
            .fetch_one(&self.w.h.db.admin)
            .await
            .unwrap()
    }
    /// `may_ask_qc` of `v` as `s` reads it.
    async fn may_ask(&self, s: &str, v: Uuid) -> Value {
        let uri = format!("/api/projects/{}/versions/{v}", self.w.p1);
        let (status, body) = self.w.call(Method::GET, &uri, s, None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body["may_ask_qc"].clone()
    }
    /// The drafts of My work.
    async fn drafts(&self, s: &str) -> Vec<Value> {
        let (status, body) = self.w.call(Method::GET, "/api/me/work", s, None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body["drafts"].as_array().unwrap().clone()
    }
    async fn passed(&self) -> bool {
        db::tx::with_user(&self.w.h.db.app, self.w.lena, async |c| {
            db::qc::passed(c, VersionId(self.v)).await
        })
        .await
        .unwrap()
    }
    async fn put(&self, slot: Uuid, f: Uuid) -> StatusCode {
        let uri = self.w.vv(self.v, &format!("items/{slot}"));
        let body = json!({ "file_id": f });
        self.w
            .call(Method::PUT, &uri, &self.w.arun_s, Some(body))
            .await
            .0
    }
    /// Another file of Arun's in `slot`.
    async fn replace(&self, slot: Uuid, name: &str) {
        let f = file(&self.w, name, self.arun).await;
        assert_eq!(self.put(slot, f).await, StatusCode::OK);
    }
    async fn member(&self, who: UserId) -> Option<String> {
        sqlx::query_scalar(
            "select status from app.project_members where project_id = $1 and user_id = $2",
        )
        .bind(self.w.p1.as_uuid())
        .bind(who.as_uuid())
        .fetch_optional(&self.w.h.db.admin)
        .await
        .unwrap()
    }
    async fn people(&self, s: &str, tail: &str) -> Vec<Value> {
        let uri = format!("/api/projects/{}/colleagues?for=qc{tail}", self.w.p1);
        let (status, body) = self.w.call(Method::GET, &uri, s, None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body.as_array().unwrap().clone()
    }
    async fn checks(&self, s: &str) -> Vec<Value> {
        let (status, body) = self.w.call(Method::GET, "/api/me/work", s, None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body["checks"].as_array().unwrap().clone()
    }
    fn tick(&self, secs: i64) {
        let now = domain::clock::Clock::now(&*self.w.h.clock);
        self.w.h.clock.set(now + Duration::seconds(secs));
    }
    async fn audits(&self, action: &str) -> i64 {
        let sql = format!(
            "select count(*) from app.audit_events where action = '{action}' and project_id = '{}'",
            self.w.p1
        );
        self.w.n(&sql).await
    }
    /// Until a request waits for a lock another transaction holds.
    async fn wait_for_a_waiter(&self) {
        let sql = "select count(*) from pg_stat_activity \
                   where datname = current_database() and wait_event_type = 'Lock'";
        for _ in 0..200 {
            if self.w.n(sql).await > 0 {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        panic!("nobody waits");
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_colleague_from_outside_checks_and_leaves(pool: PgPool) {
    let t = t(pool).await;
    assert_eq!(t.qc().await, Value::Null);
    let body = json!({ "checker": t.mia, "look_at": "  The label in shot 3 " });
    let (status, body) = t.ask_of(&t.w.arun_s, t.v, body).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let q: Uuid = body["id"].as_str().unwrap().parse().unwrap();
    let qc = t.qc().await;
    assert_eq!(qc["state"], "asked");
    assert_eq!(qc["checker"], "Mia");
    assert_eq!(qc["checker_is_me"], false);
    assert_eq!(qc["asked_by"], "Arun");
    assert_eq!(qc["look_at"], "The label in shot 3");
    assert_eq!(qc["answered_at"], Value::Null);
    assert!(qc["asked_at"].is_string());
    assert!(!t.passed().await);

    // Her My work, and the version itself.
    assert_eq!(t.member(t.mia).await.as_deref(), Some("active"));
    let mine = t.checks(&t.mia_s).await;
    assert_eq!(mine.len(), 1, "{mine:?}");
    assert_eq!(mine[0]["request_id"], json!(q));
    assert_eq!(mine[0]["draft"], 2);
    assert_eq!(mine[0]["milestone_name"], "Layout review");
    assert_eq!(mine[0]["asked_by"], "Arun");
    assert_eq!(mine[0]["look_at"], "The label in shot 3");
    let link = format!("/projects/{}/versions/{}", t.w.p1, t.v);
    assert_eq!(mine[0]["link"], link);
    assert!(t.checks(&t.w.arun_s).await.is_empty());

    // "Needs work" wants a comment of hers, made since.
    let no = unprocessable("comment_needed");
    assert_eq!(t.answer(&t.mia_s, q, false).await, no);
    t.comment_on(&t.w.arun_s, t.item).await;
    assert_eq!(t.answer(&t.mia_s, q, false).await, no, "somebody else's");
    t.tick(60);
    t.comment_on(&t.mia_s, t.item).await;
    t.tick(60);
    let (status, body) = t.answer(&t.mia_s, q, false).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["state"], "needs_work");
    assert!(body["answered_at"].is_string());

    // Her part is done: the access ends with it.
    assert_eq!(t.member(t.mia).await.as_deref(), Some("removed"));
    assert!(t.checks(&t.mia_s).await.is_empty());
    let uri = format!("/api/projects/{}", t.w.p1);
    let (status, _) = t.w.call(Method::GET, &uri, &t.mia_s, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(t.qc().await["state"], "needs_work");
    assert!(!t.passed().await);

    // A comment from before the new request is no answer to it.
    t.tick(60);
    let q = t.asked(t.mia).await;
    assert_eq!(t.answer(&t.mia_s, q, false).await, no);
    let (status, body) = t.answer(&t.mia_s, q, true).await;
    assert_eq!((status, &body["state"]), (StatusCode::OK, &json!("passed")));
    assert!(t.passed().await);
    assert_eq!(t.audits("qc.requested").await, 2);
    assert_eq!(t.audits("qc.answered").await, 2);
    // What to look at is in one place only.
    let copies = "select count(*) from app.audit_events where data::text like '%shot 3%'";
    assert_eq!(t.w.n(copies).await, 0);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn what_is_refused(pool: PgPool) {
    let t = t(pool).await;
    let a = &t.w.arun_s;
    let body = json!({ "checker": t.mia });
    // Shared once: frozen.
    assert_eq!(
        t.ask_of(&t.w.lena_s, t.w.v1, body.clone()).await,
        unprocessable("version_frozen")
    );
    // Nothing in it, or still being made ready.
    let empty = version(&t.w, 3, t.arun, &[]).await;
    assert_eq!(
        t.ask_of(a, empty, body.clone()).await,
        unprocessable("empty_version")
    );
    let make = async |status: &str| {
        sqlx::query("update app.files set status = $1 where original_name = 'a2.png'")
            .bind(status)
            .execute(&t.w.h.db.admin)
            .await
            .unwrap();
    };
    make("processing").await;
    assert_eq!(t.ask(a, t.mia).await, unprocessable("files_not_ready"));
    make("ready").await;
    // Their own work, whoever asks.
    assert_eq!(t.ask(a, t.arun).await, unprocessable("own_work"));
    assert_eq!(t.ask(&t.w.lena_s, t.arun).await, unprocessable("own_work"));
    // Nobody who may be picked: a client, a stranger, oneself.
    for who in [t.w.riya, UserId(Uuid::now_v7())] {
        assert_eq!(t.ask(a, who).await, unprocessable("not_available"));
    }
    assert_eq!(
        t.ask(&t.w.lena_s, t.w.lena).await,
        unprocessable("not_available")
    );
    // Somebody who could not open it or write a comment.
    let s = &t.w.h.studio;
    let blind = s
        .role(
            domain::principal::Side::Studio,
            "Blind",
            Some(domain::principal::ProjectScope::Assigned),
            &[domain::capability::Cap::ProjectView],
        )
        .await
        .unwrap();
    let bo = s.staff("Bo", "bo@xperie.nz", blind).await.unwrap();
    assert_eq!(t.ask(a, bo).await, unprocessable("not_available"));
    let list = json!(t.people(a, "").await).to_string();
    assert!(!list.contains(&bo.to_string()) && list.contains(&t.mia.to_string()));
    // Too much to look at.
    let long = json!({ "checker": t.mia, "look_at": "x".repeat(301) });
    assert_eq!(
        t.ask_of(a, t.v, long).await,
        unprocessable("look_at_too_long")
    );
    assert_eq!(t.member(t.mia).await, None, "nothing was written");
    assert_eq!(t.w.n("select count(*) from app.qc_requests").await, 0);

    // One open request.
    let q = t.asked(t.w.lena).await;
    assert_eq!(t.ask(a, t.mia).await, unprocessable("qc_open"));
    // The same answer twice is the same answer; the other one comes too late.
    assert_eq!(t.answer(&t.w.lena_s, q, true).await.0, StatusCode::OK);
    assert_eq!(t.answer(&t.w.lena_s, q, true).await.0, StatusCode::OK);
    assert_eq!(t.audits("qc.answered").await, 1);
    let changed = unprocessable("qc_changed");
    assert_eq!(t.answer(&t.w.lena_s, q, false).await, changed);
    assert_eq!(t.withdraw(a, q).await, changed);
    // An archived project.
    sqlx::query("update app.projects set archived_at = now()")
        .execute(&t.w.h.db.admin)
        .await
        .unwrap();
    assert_eq!(t.ask(a, t.mia).await, unprocessable("project_archived"));
    assert_eq!(t.state(q).await, "passed", "an answer stays");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn who_may_ask_answer_and_withdraw(pool: PgPool) {
    let t = t(pool).await;
    let s = &t.w.h.studio;
    // On the project, with the same role as Arun, but nothing of this version is theirs.
    let omar = s
        .staff("Omar", "omar@xperie.nz", t.w.h.roles.artist)
        .await
        .unwrap();
    s.assign(t.w.p1, omar).await.unwrap();
    let omar_s = t.w.h.session_for(omar).await;
    let gone = StatusCode::NOT_FOUND;
    for who in [&omar_s, &t.mia_s, &t.w.riya_s, &t.w.kiran_s] {
        assert_eq!(t.ask(who, t.w.lena).await.0, gone);
    }
    // Who uploaded one of its files may, and who holds version.share.
    sqlx::query("update app.files set uploaded_by = $1 where original_name = 'b2.png'")
        .bind(omar.as_uuid())
        .execute(&t.w.h.db.admin)
        .await
        .unwrap();
    assert_eq!(t.ask(&omar_s, t.arun).await, unprocessable("own_work"));
    assert_eq!(t.ask(&t.w.arun_s, omar).await, unprocessable("own_work"));
    let (status, body) = t.ask(&omar_s, t.mia).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let q: Uuid = body["id"].as_str().unwrap().parse().unwrap();

    // Only the checker answers; not the Lead, not the asker.
    for who in [&t.w.lena_s, &t.w.arun_s, &omar_s, &t.w.asha_s, &t.w.riya_s] {
        assert_eq!(t.answer(who, q, true).await.0, gone);
    }
    // Whoever may ask may withdraw; the checker is no such person.
    for who in [&t.mia_s, &t.w.riya_s] {
        assert_eq!(t.withdraw(who, q).await.0, gone);
    }
    assert_eq!(t.withdraw(&t.w.arun_s, q).await.0, StatusCode::OK);
    assert_eq!(t.state(q).await, "withdrawn");
    assert_eq!(t.member(t.mia).await.as_deref(), Some("removed"));
    assert_eq!(t.withdraw(&t.w.arun_s, q).await.0, StatusCode::OK, "again");
    assert_eq!(t.audits("qc.withdrawn").await, 1);
    assert_eq!(t.ask(&t.w.lena_s, t.mia).await.0, StatusCode::CREATED);
    // A request of another version, or an unknown one.
    let other = t.w.vv(t.w.v1, &format!("qc/{q}/withdraw"));
    let (status, _) = t.w.call(Method::POST, &other, &t.w.lena_s, None).await;
    assert_eq!(status, gone);
    assert_eq!(t.withdraw(&t.w.lena_s, Uuid::now_v7()).await.0, gone);
}

/// The picker leaves out whose work it is and starts with who checked last.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_last_checker_is_suggested_first(pool: PgPool) {
    let t = t(pool).await;
    let of = format!("&version={}", t.v);
    let names = |l: &[Value]| -> Vec<String> {
        l.iter()
            .map(|p| p["name"].as_str().unwrap().to_string())
            .collect()
    };
    let has_arun = |l: &[Value]| names(l).contains(&"Arun".to_string());
    assert!(!has_arun(&t.people(&t.w.lena_s, &of).await));
    assert!(has_arun(&t.people(&t.w.lena_s, "").await));
    // Mia is busy to the end of the week and still comes first once she was the last one.
    let day = |m, n| NaiveDate::from_ymd_opt(2026, m, n).unwrap();
    let kind = domain::planning::MilestoneKind::Internal;
    let elsewhere =
        t.w.h
            .studio
            .project(
                t.w.h.studio.client_company("Orrin").await.unwrap(),
                "ORR-1",
                "Orrin One",
            )
            .await
            .unwrap();
    let busy =
        t.w.h
            .studio
            .milestone(elsewhere, 1, "Other", kind, day(11, 1), day(12, 31))
            .await
            .unwrap();
    sqlx::query(
        "insert into app.milestone_assignees (studio_id, project_id, milestone_id, user_id) \
         select studio_id, project_id, id, $2 from app.milestones where id = $1",
    )
    .bind(busy.as_uuid())
    .bind(t.mia.as_uuid())
    .execute(&t.w.h.db.admin)
    .await
    .unwrap();
    let l = t.people(&t.w.arun_s, &of).await;
    assert_ne!(names(&l)[0], "Mia");
    assert!(l.iter().all(|p| p["checked_last"] == false));
    let q = t.asked(t.mia).await;
    assert_eq!(t.answer(&t.mia_s, q, true).await.0, StatusCode::OK);
    t.tick(60);
    // A request taken back says nothing about who checks.
    let q = t.asked(t.w.lena).await;
    assert_eq!(t.withdraw(&t.w.arun_s, q).await.0, StatusCode::OK);
    let l = t.people(&t.w.arun_s, &of).await;
    assert_eq!(names(&l)[0], "Mia", "{l:?}");
    assert_eq!(l[0]["checked_last"], true);
    assert_eq!(l[0]["suggested"], true);
    assert_eq!(l.iter().filter(|p| p["checked_last"] == true).count(), 1);
    // Pass on is as it was.
    let uri = format!("/api/projects/{}/colleagues?for=hand_over", t.w.p1);
    let (_, l) = t.w.call(Method::GET, &uri, &t.w.arun_s, None).await;
    assert_ne!(l[0]["name"], "Mia");
    // A version that is not there.
    let uri = format!(
        "/api/projects/{}/colleagues?for=qc&version={}",
        t.w.p1,
        Uuid::now_v7()
    );
    let (status, _) = t.w.call(Method::GET, &uri, &t.w.arun_s, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

// ---------------------------------------------------------------------------------------------
// What ends a request
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_changed_version_counts_as_not_checked(pool: PgPool) {
    let t = t(pool).await;
    let (s0, s1) = (t.w.slots[0], t.w.slots[1]);
    // An open request: a replaced file ends it, and the guest's access with it.
    let q = t.asked(t.mia).await;
    t.replace(s0, "c.png").await;
    assert_eq!(t.state(q).await, "reset");
    assert_eq!(t.qc().await["state"], "reset");
    assert_eq!(t.member(t.mia).await.as_deref(), Some("removed"));
    assert_eq!(t.audits("qc.reset").await, 1);
    assert_eq!(t.answer(&t.mia_s, q, true).await.0, StatusCode::NOT_FOUND);

    // A passed one: replaced, taken out, put in again. Once each.
    let items = t.w.vv(t.v, "items");
    for step in 0..3 {
        t.tick(60);
        let q = t.asked(t.w.lena).await;
        assert_eq!(t.answer(&t.w.lena_s, q, true).await.0, StatusCode::OK);
        assert!(t.passed().await);
        match step {
            0 => {
                // The same file again, and another order, change nothing.
                let (f0, f1) = (t.item_in(s0).await.1, t.item_in(s1).await.1);
                assert_eq!(t.put(s0, f0).await, StatusCode::OK);
                let body = json!({ "items": [{ "slot_id": s1, "file_id": f1 },
                                              { "slot_id": s0, "file_id": f0 }] });
                let (status, body) = t.w.call(Method::PUT, &items, &t.w.arun_s, Some(body)).await;
                assert_eq!(status, StatusCode::OK, "{body}");
                assert!(t.passed().await);
                t.replace(s0, "d.png").await;
            }
            1 => {
                let uri = format!("{items}/{s1}");
                let (status, _) = t.w.call(Method::DELETE, &uri, &t.w.arun_s, None).await;
                assert_eq!(status, StatusCode::OK);
            }
            _ => t.replace(s1, "e.png").await,
        }
        assert_eq!(t.state(q).await, "reset", "step {step}");
        assert!(!t.passed().await);
        assert_eq!(t.audits("qc.reset").await, 2 + step);
    }
    // "Needs work" was said of the files that were there: with a new one it is over (I3), and the
    // checker, who answered already, is told nothing.
    t.tick(60);
    let q = t.asked(t.w.lena).await;
    t.comment_on(&t.w.lena_s, t.item_in(s0).await.0).await;
    assert_eq!(t.answer(&t.w.lena_s, q, false).await.0, StatusCode::OK);
    t.replace(s1, "g.png").await;
    assert_eq!(t.state(q).await, "reset");
    assert_eq!(t.qc().await["state"], "reset");
    assert_eq!(t.audits("qc.reset").await, 5);
    // Any writer: the rule is the database's.
    t.tick(60);
    let q = t.asked(t.mia).await;
    let f = file(&t.w, "h.png", t.arun).await;
    sqlx::query("update app.version_items set file_id = $1 where version_id = $2 and slot_id = $3")
        .bind(f)
        .bind(t.v)
        .bind(s1)
        .execute(&t.w.h.db.admin)
        .await
        .unwrap();
    assert_eq!(t.state(q).await, "reset");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn deleted_shared_or_archived_ends_an_open_request(pool: PgPool) {
    let t = t(pool).await;
    // Shared meanwhile.
    let q = t.asked(t.mia).await;
    let uri = t.w.vv(t.v, "share");
    let (status, body) = t.w.h.share(&uri, &t.w.lena_s).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(t.state(q).await, "reset");
    assert_eq!(t.member(t.mia).await.as_deref(), Some("removed"));
    assert_eq!(
        t.ask(&t.w.arun_s, t.mia).await,
        unprocessable("version_frozen")
    );

    // Deleted.
    let f = file(&t.w, "c.png", t.arun).await;
    let v3 = version(&t.w, 3, t.arun, &[(t.w.slots[0], f)]).await;
    let q = t.asked_of(v3, t.mia).await;
    let uri = format!("/api/projects/{}/versions/{v3}", t.w.p1);
    let (status, _) = t.w.call(Method::DELETE, &uri, &t.w.arun_s, None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(t.state(q).await, "reset");
    assert_eq!(t.member(t.mia).await.as_deref(), Some("removed"));

    // Archived.
    let v4 = version(&t.w, 4, t.arun, &[(t.w.slots[0], f)]).await;
    let q = t.asked_of(v4, t.mia).await;
    let uri = format!("/api/projects/{}/archive", t.w.p1);
    let (status, body) = t.w.call(Method::POST, &uri, &t.w.asha_s, None).await;
    assert!(status.is_success(), "{status} {body}");
    assert_eq!(t.state(q).await, "reset");
    assert_eq!(t.member(t.mia).await.as_deref(), Some("removed"));
    assert!(t.checks(&t.mia_s).await.is_empty());
    assert_eq!(t.audits("qc.reset").await, 3);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_checker_who_leaves_withdraws_the_request(pool: PgPool) {
    let t = t(pool).await;
    let s = &t.w.h.studio;
    let withdrawn = "select count(*) from app.audit_events where action = 'qc.withdrawn' \
                     and data ->> 'reason' = 'checker_left'";
    // Deactivated.
    let q = t.asked(t.mia).await;
    let uri = format!("/api/admin/users/{}", t.mia);
    let body = json!({ "status": "deactivated" });
    let (status, body) = t.w.call(Method::PATCH, &uri, &t.w.asha_s, Some(body)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(t.state(q).await, "withdrawn");
    assert_eq!(t.w.n(withdrawn).await, 1);

    // Taken off the project.
    let omar = s
        .staff("Omar", "omar@xperie.nz", t.w.h.roles.artist)
        .await
        .unwrap();
    s.assign(t.w.p1, omar).await.unwrap();
    let q = t.asked(omar).await;
    db::tx::with_user(&t.w.h.db.app, t.w.lena, async |c| {
        db::project_people::remove_studio_member(c, t.w.p1, omar, t.w.lena, t0()).await
    })
    .await
    .unwrap();
    assert_eq!(t.state(q).await, "withdrawn");
    assert_eq!(t.w.n(withdrawn).await, 2);

    // Someone who reaches every project is not gone when a membership of theirs ends.
    let q = t.asked(t.w.lena).await;
    sqlx::query("update app.project_members set status = 'removed' where user_id = $1")
        .bind(t.w.lena.as_uuid())
        .execute(&t.w.h.db.admin)
        .await
        .unwrap();
    assert_eq!(t.state(q).await, "asked");
    assert_eq!(t.withdraw(&t.w.arun_s, q).await.0, StatusCode::OK);

    // A freelancer whose last day went by: the notifier's morning scan finds it.
    let day = |n| NaiveDate::from_ymd_opt(2026, 12, n).unwrap();
    let fon = s
        .freelancer("Fon", "fon@mail.com", t.w.h.roles.artist, day(2))
        .await
        .unwrap();
    s.assign(t.w.p1, fon).await.unwrap();
    let q = t.asked(fon).await;
    let sweep = async |at: chrono::DateTime<chrono::Utc>| -> i32 {
        sqlx::query_scalar("select app.end_stranded_qc($1)")
            .bind(at)
            .fetch_one(&t.w.h.db.admin)
            .await
            .unwrap()
    };
    assert_eq!(sweep(t0()).await, 0);
    assert_eq!(t.state(q).await, "asked");
    assert_eq!(sweep(t0() + Duration::days(2)).await, 1);
    assert_eq!(t.state(q).await, "withdrawn");
    assert_eq!(t.w.n(withdrawn).await, 3);
}

/// The users trigger alone: somebody who reaches every project is on none, so no membership ends
/// with the deactivation. What it writes has the writer's time, not the server's.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_deactivated_lead_gives_the_request_back(pool: PgPool) {
    let t = t(pool).await;
    let h = &t.w.h;
    let uma = h
        .studio
        .staff("Uma", "uma@xperie.nz", h.roles.lead)
        .await
        .unwrap();
    let q = t.asked(uma).await;
    assert_eq!(t.member(uma).await, None);
    t.tick(600);
    let uri = format!("/api/admin/users/{uma}");
    let body = json!({ "status": "deactivated" });
    let (status, body) = t.w.call(Method::PATCH, &uri, &t.w.asha_s, Some(body)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(t.state(q).await, "withdrawn");
    let at: chrono::DateTime<chrono::Utc> =
        sqlx::query_scalar("select answered_at from app.qc_requests where id = $1")
            .bind(q)
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    assert_eq!(at, domain::clock::Clock::now(&*h.clock));
}

/// A checker whose new role can no longer check gives the request back at once; one whose role
/// itself was narrowed, with the morning scan.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_checker_who_can_no_longer_check_gives_it_back(pool: PgPool) {
    use domain::capability::Cap;
    use domain::principal::{ProjectScope, Side};
    let t = t(pool).await;
    let s = &t.w.h.studio;
    let caps = [
        Cap::ProjectView,
        Cap::VersionViewInternal,
        Cap::CommentCreate,
    ];
    let role = async |name: &str, caps: &[Cap]| {
        s.role(Side::Studio, name, Some(ProjectScope::Assigned), caps)
            .await
            .unwrap()
    };
    let checks = role("Checks", &caps).await;
    let looks = role("Looks", &caps[..2]).await;
    let omar = s.staff("Omar", "omar@xperie.nz", checks).await.unwrap();
    s.assign(t.w.p1, omar).await.unwrap();
    let q = t.asked(omar).await;
    let uri = format!("/api/admin/users/{omar}");
    let patch = async |role: domain::ids::RoleId| {
        let body = json!({ "role_id": role });
        let (status, body) = t.w.call(Method::PATCH, &uri, &t.w.asha_s, Some(body)).await;
        assert_eq!(status, StatusCode::OK, "{body}");
    };
    patch(looks).await;
    assert_eq!(t.state(q).await, "withdrawn");
    patch(checks).await;
    let q = t.asked(omar).await;
    patch(checks).await;
    assert_eq!(t.state(q).await, "asked");
    s.set_role_caps(checks, &caps[..2]).await.unwrap();
    let ended: i32 = sqlx::query_scalar("select app.end_stranded_qc($1)")
        .bind(t0())
        .fetch_one(&t.w.h.db.admin)
        .await
        .unwrap();
    assert_eq!((ended, t.state(q).await.as_str()), (1, "withdrawn"));
}

/// The same request again is the same request (a retry after a lost answer); another one is not.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn asking_again_the_same_changes_nothing(pool: PgPool) {
    let t = t(pool).await;
    let a = &t.w.arun_s;
    let body = json!({ "checker": t.mia, "look_at": "The label" });
    let (first, one) = t.ask_of(a, t.v, body.clone()).await;
    assert_eq!(first, StatusCode::CREATED, "{one}");
    t.tick(5);
    let (again, two) = t.ask_of(a, t.v, body.clone()).await;
    assert_eq!(again, StatusCode::CREATED, "{two}");
    assert_eq!(one, two);
    assert_eq!(t.audits("qc.requested").await, 1);
    let open = unprocessable("qc_open");
    assert_eq!(t.ask(a, t.mia).await, open, "other words");
    assert_eq!(t.ask(a, t.w.lena).await, open, "another checker");
    assert_eq!(
        t.ask_of(&t.w.lena_s, t.v, body).await,
        open,
        "another asker"
    );
}

/// Passed, asked once more, and the version shared meanwhile: the files are those that passed.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_request_that_fell_away_does_not_hide_a_pass(pool: PgPool) {
    let t = t(pool).await;
    let q = t.asked(t.w.lena).await;
    assert_eq!(t.answer(&t.w.lena_s, q, true).await.0, StatusCode::OK);
    t.tick(60);
    let q2 = t.asked(t.mia).await;
    assert!(!t.passed().await, "an open question counts");
    sqlx::query(
        "update app.versions set visibility = 'shared', ever_shared = true, client_number = 9, \
         shared_at = now(), shared_by = created_by where id = $1",
    )
    .bind(t.v)
    .execute(&t.w.h.db.admin)
    .await
    .unwrap();
    assert_eq!(t.state(q2).await, "reset");
    assert!(t.passed().await);
    assert_eq!(t.qc().await["state"], "passed");
}

/// A guest who passed their last comment on keeps the minute of its Undo, also when a QC request
/// ends meanwhile, answered or not.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_guest_checker_keeps_the_undo_of_a_hand_over(pool: PgPool) {
    let t = t(pool).await;
    t.comment_on(&t.w.arun_s, t.item).await;
    for answered in [true, false] {
        let q = t.asked(t.mia).await;
        sqlx::query(
            "insert into app.comment_assignments (comment_id, studio_id, project_id, assignee_id, \
             assigned_by, assigned_at, passed_from) \
             select id, studio_id, project_id, $1, $2, $3, $2 from app.comments \
             where project_id = $4 and deleted_at is null limit 1 \
             on conflict (comment_id) do update set assignee_id = excluded.assignee_id, \
             assigned_at = excluded.assigned_at, passed_from = excluded.passed_from",
        )
        .bind(t.arun.as_uuid())
        .bind(t.mia.as_uuid())
        .bind(domain::clock::Clock::now(&*t.w.h.clock))
        .bind(t.w.p1.as_uuid())
        .execute(&t.w.h.db.admin)
        .await
        .unwrap();
        assert_eq!(
            t.w.n("select count(*) from app.comment_assignments where passed_from is not null")
                .await,
            1
        );
        t.tick(10);
        if answered {
            assert_eq!(t.answer(&t.mia_s, q, true).await.0, StatusCode::OK);
        } else {
            t.replace(t.w.slots[1], "b3.png").await;
            assert_eq!(t.state(q).await, "reset");
        }
        assert_eq!(t.member(t.mia).await.as_deref(), Some("active"));
        t.tick(60);
        let now = domain::clock::Clock::now(&*t.w.h.clock);
        let mut tx = t.w.h.db.app.begin().await.unwrap();
        let n = db::hand_over::release_spent_guests(&mut tx, now)
            .await
            .unwrap();
        tx.commit().await.unwrap();
        assert_eq!(n, 1, "then it ends");
    }
}

/// Final review O6: whoever ends a person's access waits for the projects they uploaded files to as
/// well, as for those they have work on.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_deactivation_waits_for_the_projects_of_their_files(pool: PgPool) {
    let t = t(pool).await;
    let asha: Uuid = sqlx::query_scalar(
        "select m.user_id from app.studio_memberships m join app.roles r on r.id = m.role_id          where r.builtin_key = 'admin' limit 1",
    )
    .fetch_one(&t.w.h.db.admin)
    .await
    .unwrap();
    let ended = async || {
        db::tx::with_user(&t.w.h.db.app, UserId(asha), async |c| {
            sqlx::query("select set_config('lock_timeout', '300ms', true)")
                .execute(&mut *c)
                .await?;
            db::users::deactivate(c, t.mia, t0()).await
        })
        .await
    };
    file(&t.w, "m.png", t.mia).await;
    let mut holder = t.w.h.db.admin.begin().await.unwrap();
    sqlx::query("select 1 from app.projects where id = $1 for no key update")
        .bind(t.w.p1.as_uuid())
        .execute(&mut *holder)
        .await
        .unwrap();
    assert!(ended().await.is_err(), "it waits for the project");
    holder.rollback().await.unwrap();
    assert!(ended().await.unwrap());
}

/// `may_ask_qc` (I2): whoever may ask and take a request back, while the files may still change.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_version_says_who_may_ask(pool: PgPool) {
    let t = t(pool).await;
    assert_eq!(t.may_ask(&t.w.arun_s, t.v).await, true, "made it");
    assert_eq!(t.may_ask(&t.w.lena_s, t.v).await, true, "shares any");
    t.w.h.studio.assign(t.w.p1, t.mia).await.unwrap();
    assert_eq!(t.may_ask(&t.mia_s, t.v).await, false, "another artist");
    let theirs = file(&t.w, "m.png", t.mia).await;
    let with_hers = version(&t.w, 3, t.arun, &[(t.w.slots[0], theirs)]).await;
    assert_eq!(t.may_ask(&t.mia_s, with_hers).await, true, "uploaded to it");
    // A preview sees what the person sees, and offers nothing.
    let uri = format!("/api/admin/preview/{}", t.arun);
    let res =
        t.w.h
            .call(Method::POST, &uri, Some(&t.w.asha_s), None)
            .await;
    let cookies = set_cookies(&res);
    let [token, admin] =
        ["xp_session", "xp_session_admin"].map(|n| cookie_value(&cookies, n).unwrap());
    let req = axum::http::Request::builder()
        .uri(format!("/api/projects/{}/versions/{}", t.w.p1, t.v))
        .header(
            axum::http::header::COOKIE,
            format!("xp_session={token}; xp_session_admin={admin}"),
        )
        .body(axum::body::Body::empty())
        .unwrap();
    let res = t.w.h.send(req).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(body_json(res).await["may_ask_qc"], false);
    // Archived, and once the client had it.
    for (on, off) in [
        (
            "update app.projects set archived_at = now() where id = $1",
            "update app.projects set archived_at = null where id = $1",
        ),
        (
            "update app.versions set visibility = 'shared', ever_shared = true, client_number = 9, \n             shared_at = now(), shared_by = created_by where project_id = $1 and id = \n             (select max(id::text)::uuid from app.versions where project_id = $1 and number = 2)",
            "select $1",
        ),
    ] {
        for (sql, may) in [(on, false), (off, off != "select $1")] {
            sqlx::query(sql)
                .bind(t.w.p1.as_uuid())
                .execute(&t.w.h.db.admin)
                .await
                .unwrap();
            assert_eq!(t.may_ask(&t.w.arun_s, t.v).await, may, "{sql}");
        }
    }
}

/// My work has the drafts that came back from QC (I6): for who made them and for who may share
/// them, until they are changed, shared, or a newer draft is there.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn my_work_lists_the_drafts_that_came_back(pool: PgPool) {
    let t = t(pool).await;
    let h = &t.w.h;
    assert!(t.drafts(&t.w.arun_s).await.is_empty(), "nobody was asked");
    let q = t.asked(t.mia).await;
    assert!(t.drafts(&t.w.arun_s).await.is_empty(), "still with Mia");
    t.comment_on(&t.mia_s, t.item).await;
    assert_eq!(t.answer(&t.mia_s, q, false).await.0, StatusCode::OK);
    let rows = t.drafts(&t.w.arun_s).await;
    assert_eq!(rows.len(), 1, "{rows:?}");
    let r = &rows[0];
    assert_eq!(r["project"]["id"], json!(t.w.p1));
    assert_eq!(r["milestone"]["id"], json!(t.w.ms));
    assert_eq!(r["version_id"], json!(t.v));
    assert_eq!(r["draft"], 2);
    assert_eq!(r["state"], "needs_work");
    assert_eq!(r["made_by_me"], true);
    assert_eq!(r["may_share"], true);
    assert!(["Mia", "Studio"].contains(&r["checker"].as_str().unwrap()));
    assert_eq!(
        r["link"],
        json!(format!("/projects/{}/versions/{}", t.w.p1, t.v))
    );
    // The Lead may share it too; Mia, whose access ended with the check, has nothing.
    assert_eq!(t.drafts(&t.w.lena_s).await.len(), 1);
    assert_eq!(t.drafts(&t.w.lena_s).await[0]["checker"], "Mia");
    assert!(t.drafts(&t.mia_s).await.is_empty());
    // Other files: the answer is over.
    t.replace(t.w.slots[1], "n.png").await;
    assert!(t.drafts(&t.w.arun_s).await.is_empty());

    // A freelancer's passed draft: for them, and for the artist who may share it (R1).
    let ends = NaiveDate::from_ymd_opt(2026, 12, 31).unwrap();
    let fon = h
        .studio
        .freelancer("Fon", "fon@mail.com", h.roles.freelancer, ends)
        .await
        .unwrap();
    h.studio.assign(t.w.p1, fon).await.unwrap();
    let fon_s = h.session_for(fon).await;
    let f = file(&t.w, "f.png", fon).await;
    let v = version(&t.w, 3, fon, &[(t.w.slots[0], f)]).await;
    let (status, q) = t.ask_of(&fon_s, v, json!({ "checker": t.arun })).await;
    assert_eq!(status, StatusCode::CREATED, "{q}");
    let uri =
        t.w.vv(v, &format!("qc/{}/answer", q["id"].as_str().unwrap()));
    let body = json!({ "passed": true });
    assert_eq!(
        t.w.call(Method::POST, &uri, &t.w.arun_s, Some(body))
            .await
            .0,
        StatusCode::OK
    );
    // UX 10.4: the colleague who passed it is not told it is theirs to share; the maker sees it,
    // and the Lead, who may share it, has it.
    for (s, mine, may) in [(&fon_s, true, false), (&t.w.lena_s, false, true)] {
        let rows: Vec<Value> = t
            .drafts(s)
            .await
            .into_iter()
            .filter(|r| r["version_id"] == json!(v))
            .collect();
        assert_eq!(rows.len(), 1, "{rows:?}");
        assert_eq!(rows[0]["state"], "passed");
        assert_eq!(rows[0]["made_by_me"], mine);
        assert_eq!(rows[0]["may_share"], may);
    }
    assert!(t.drafts(&t.w.arun_s).await.is_empty(), "the checker");
    // Its share waits: nothing to do.
    let uri = t.w.vv(v, "share");
    let (status, body) = t.w.call(Method::POST, &uri, &t.w.arun_s, None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(t.drafts(&t.w.arun_s).await.is_empty());
    t.w.call(Method::DELETE, &uri, &t.w.arun_s, None).await;
    // Taken back, it waits to be shared again: on the Lead's list (UX 10.4: not the checker's).
    assert!(t.drafts(&t.w.arun_s).await.is_empty());
    let lenas = t.drafts(&t.w.lena_s).await;
    assert_eq!(
        lenas.iter().filter(|r| r["version_id"] == json!(v)).count(),
        1,
        "{lenas:?}"
    );
    // A newer draft takes its place.
    version(&t.w, 4, t.arun, &[]).await;
    assert!(t.drafts(&t.w.arun_s).await.is_empty());
}

/// A freelancer may ask for QC of their own draft; a preview of them asks and answers nothing.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_freelancer_asks_and_a_preview_does_not(pool: PgPool) {
    let t = t(pool).await;
    let ends = NaiveDate::from_ymd_opt(2026, 12, 31).unwrap();
    let h = &t.w.h;
    let fon = h
        .studio
        .freelancer("Fon", "fon@mail.com", h.roles.freelancer, ends)
        .await
        .unwrap();
    h.studio.assign(t.w.p1, fon).await.unwrap();
    let fon_s = h.session_for(fon).await;
    let f = file(&t.w, "f.png", fon).await;
    let v = version(&t.w, 3, fon, &[(t.w.slots[0], f)]).await;
    let mia = json!({ "checker": t.mia });
    // Only people of the project (D7).
    let got = t.ask_of(&fon_s, v, mia.clone()).await;
    assert_eq!(got, unprocessable("not_available"));
    // A preview of them by the Admin changes nothing.
    let uri = format!("/api/admin/preview/{fon}");
    let res = h.call(Method::POST, &uri, Some(&t.w.asha_s), None).await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    let cookies = set_cookies(&res);
    let [token, admin] =
        ["xp_session", "xp_session_admin"].map(|n| cookie_value(&cookies, n).unwrap());
    let req = axum::http::Request::builder()
        .method(Method::POST)
        .uri(t.w.vv(v, "qc"))
        .header(
            axum::http::header::COOKIE,
            format!("xp_session={token}; xp_session_admin={admin}"),
        )
        .header(axum::http::header::CONTENT_TYPE, "application/json")
        .body(axum::body::Body::from(
            json!({ "checker": t.arun }).to_string(),
        ))
        .unwrap();
    assert_eq!(h.send(req).await.status(), StatusCode::FORBIDDEN);
    assert_eq!(t.w.n("select count(*) from app.qc_requests").await, 0);
    let (status, body) = t.ask_of(&fon_s, v, json!({ "checker": t.arun })).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
}

// ---------------------------------------------------------------------------------------------
// Races (Review Focus 4)
// ---------------------------------------------------------------------------------------------

/// The file is replaced first; "Passed" waits for the project and then finds it changed.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn replaced_before_passed_is_not_checked(pool: PgPool) {
    let t = t(pool).await;
    let q = t.asked(t.w.lena).await;
    let f = file(&t.w, "c.png", t.arun).await;
    let (go, wait) = tokio::sync::oneshot::channel();
    let mut go = Some(go);
    let replace = db::tx::with_user(&t.w.h.db.app, t.arun, async |c| {
        let item = ItemInput {
            slot: SlotId(t.w.slots[0]),
            file: FileRef::Uploaded(FileId(f)),
        };
        let out = db::versions::put_item(c, t.w.p1, VersionId(t.v), item, t.arun, t0()).await?;
        assert_eq!(out, db::versions::Outcome::Done(()));
        go.take().unwrap().send(()).unwrap();
        t.wait_for_a_waiter().await;
        Ok::<_, sqlx::Error>(())
    });
    let pass = async {
        wait.await.unwrap();
        t.answer(&t.w.lena_s, q, true).await
    };
    let (replaced, answer) = tokio::join!(replace, pass);
    replaced.unwrap();
    assert_eq!(answer, unprocessable("qc_changed"));
    assert_eq!(t.state(q).await, "reset");
    assert!(!t.passed().await);
}

/// "Passed" first; the replacement waits and then takes the pass away.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn passed_before_replaced_is_taken_away(pool: PgPool) {
    let t = t(pool).await;
    let q = t.asked(t.w.lena).await;
    let f = file(&t.w, "c.png", t.arun).await;
    let (go, wait) = tokio::sync::oneshot::channel();
    let mut go = Some(go);
    let pass = db::tx::with_user(&t.w.h.db.app, t.w.lena, async |c| {
        let (v, q) = (VersionId(t.v), domain::ids::QcRequestId(q));
        let out = db::qc::answer(c, t.w.p1, v, q, true, t.w.lena, t0()).await?;
        assert!(matches!(out, db::versions::Outcome::Done(_)), "{out:?}");
        go.take().unwrap().send(()).unwrap();
        t.wait_for_a_waiter().await;
        Ok::<_, sqlx::Error>(())
    });
    let replace = async {
        wait.await.unwrap();
        t.put(t.w.slots[0], f).await
    };
    let (passed, replaced) = tokio::join!(pass, replace);
    passed.unwrap();
    assert_eq!(replaced, StatusCode::OK);
    assert_eq!(t.state(q).await, "reset");
    assert!(!t.passed().await);
    assert_eq!(t.audits("qc.answered").await, 1);
    assert_eq!(t.audits("qc.reset").await, 1);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn two_requests_at_once_have_one_winner(pool: PgPool) {
    let t = t(pool).await;
    let (a, b) = tokio::join!(t.ask(&t.w.arun_s, t.mia), t.ask(&t.w.lena_s, t.mia));
    let mut got = [a, b];
    got.sort_by_key(|r| r.0);
    assert_eq!(got[0].0, StatusCode::CREATED);
    assert_eq!(got[1], unprocessable("qc_open"));
    assert_eq!(t.w.n("select count(*) from app.qc_requests").await, 1);
}

// ---------------------------------------------------------------------------------------------
// Nothing at the client
// ---------------------------------------------------------------------------------------------

/// In every state a request can have: what a client reads, the hints their pages get and the
/// decision history (what the exports are made of) are byte for byte what they were.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn qc_never_reaches_a_client(pool: PgPool) {
    let t = t(pool).await;
    let reads = async || {
        let mut all = Vec::new();
        let p = format!("/api/projects/{}", t.w.p1);
        for s in [&t.w.riya_s, &t.w.kiran_s] {
            for uri in [
                "/api/me/home".to_string(),
                "/api/me".to_string(),
                "/api/me/notices".to_string(),
                "/api/projects".to_string(),
                p.clone(),
                format!("{p}/versions"),
                format!("{p}/versions/{}", t.w.v1),
                format!("{p}/versions/{}", t.v),
                format!("{p}/progress"),
                format!("{p}/history"),
                t.w.v("comments"),
                t.w.v("round"),
                t.w.vv(t.v, "comments"),
                t.w.vv(t.v, "round"),
                t.w.rounds(),
                format!("{p}/colleagues?for=qc"),
                "/api/me/work".to_string(),
            ] {
                let (status, body) = t.w.call(Method::GET, &uri, s, None).await;
                all.push(format!("{uri} {} {body}", status.as_u16()));
            }
        }
        all
    };
    let before = reads().await;
    let found: Vec<&String> = before.iter().filter(|r| !r.contains(" 200 ")).collect();
    // The draft, the colleagues and My work: a client has none of them.
    assert_eq!(found.len(), 10, "{found:#?}");
    assert!(before.iter().all(|b| !b.contains("\"qc\"")));
    let client_hints = "select count(*) from app.live_events \
         where audience in ('client', 'both') \
            or user_id in (select id from app.users where side = 'client')";
    let hints = t.w.n(client_hints).await;
    let same = async |what: &str| {
        assert_eq!(reads().await, before, "{what}");
        assert_eq!(t.w.n(client_hints).await, hints, "{what}");
        let history = t.w.n("select count(*) from app.project_history").await;
        assert_eq!(history, 0, "{what}");
    };

    let q = t.asked(t.mia).await;
    same("asked").await;
    t.comment_on(&t.mia_s, t.item).await;
    assert_eq!(t.answer(&t.mia_s, q, false).await.0, StatusCode::OK);
    same("needs_work").await;
    let q = t.asked(t.w.lena).await;
    assert_eq!(t.withdraw(&t.w.arun_s, q).await.0, StatusCode::OK);
    same("withdrawn").await;
    let q = t.asked(t.w.lena).await;
    assert_eq!(t.answer(&t.w.lena_s, q, true).await.0, StatusCode::OK);
    same("passed").await;
    t.replace(t.w.slots[1], "c.png").await;
    assert_eq!(t.state(q).await, "reset");
    same("reset").await;

    // The table itself answers a client nothing.
    let seen: i64 = db::tx::with_user(&t.w.h.db.app, t.w.riya, async |c| {
        sqlx::query_scalar("select count(*) from app.qc_requests")
            .fetch_one(c)
            .await
    })
    .await
    .unwrap();
    assert_eq!(seen, 0);
    // The studio's pages hear, and the checker's My work.
    for (who, topic) in [("studio", "versions"), ("user", "work")] {
        let sql = format!(
            "select count(*) from app.live_events where audience = '{who}' and topic = '{topic}'"
        );
        assert!(t.w.n(&sql).await >= 1, "{who} {topic}");
    }
    // A share with a pass says no more to the client than one without.
    t.tick(60);
    let q = t.asked(t.w.lena).await;
    assert_eq!(t.answer(&t.w.lena_s, q, true).await.0, StatusCode::OK);
    let uri = t.w.vv(t.v, "share");
    let (status, body) = t.w.h.share(&uri, &t.w.lena_s).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    for r in reads().await {
        for word in ["\"qc\"", "Arun", "Mia", "Lena", "checker", "flickers"] {
            // The studio's contact is the client's to know.
            assert!(word == "Lena" || !r.contains(word), "{word}: {r}");
        }
    }
    assert_eq!(
        t.state(q).await,
        "passed",
        "the pass stays with the version"
    );
}

// ---------------------------------------------------------------------------------------------
// Privacy
// ---------------------------------------------------------------------------------------------

/// What someone was asked to look at is free text: exported to its writer, gone with them, and
/// without the name of anybody else who is forgotten.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn erasure_and_export_cover_what_to_look_at(pool: PgPool) {
    let t = t(pool).await;
    for (who, name) in [(t.arun, "Arun Prakash"), (t.mia, "Mia Moss")] {
        sqlx::query("update app.users set display_name = $2 where id = $1")
            .bind(who.as_uuid())
            .bind(name)
            .execute(&t.w.h.db.admin)
            .await
            .unwrap();
    }
    let ask = async |s: &str, checker: UserId, text: &str| -> Uuid {
        let body = json!({ "checker": checker, "look_at": text });
        let (status, body) = t.ask_of(s, t.v, body).await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
        body["id"].as_str().unwrap().parse().unwrap()
    };
    let q1 = ask(&t.w.arun_s, t.mia, "My secret reason").await;
    assert_eq!(t.withdraw(&t.w.arun_s, q1).await.0, StatusCode::OK);
    t.tick(60);
    let q2 = ask(&t.w.lena_s, t.mia, "Arun Prakash did shot 3").await;

    let export = async |who: UserId| {
        let uri = format!("/api/admin/people/{who}/data-export");
        let (status, body) = t.w.call(Method::GET, &uri, &t.w.asha_s, None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body["sections"]["qc_requests"].clone()
    };
    let mine = export(t.arun).await;
    assert_eq!(mine.as_array().unwrap().len(), 1);
    assert_eq!(mine[0]["look_at"], "My secret reason");
    assert_eq!(mine[0]["as"], "asked");
    let hers = export(t.mia).await;
    assert_eq!(hers.as_array().unwrap().len(), 2);
    assert!(!hers.to_string().contains("secret"), "another's text");

    // What the notifier made of it: one message that waits, one that is with the provider; and a
    // notice whose outbox row was pruned.
    for (n, status) in ["queued", "sending"].into_iter().enumerate() {
        sqlx::query(
            "insert into app.notify_sends (studio_id, outbox_id, event, user_id, channel, \
             idempotency_key, status, send_after, payload, lease_token, lease_expires_at) \
             select studio_id, id, 'qc_requested', $1, 'email', 'k' || $2, $3, now(), \
                    jsonb_build_object('body', 'My secret reason'), \
                    case when $3 = 'sending' then gen_random_uuid() end, \
                    case when $3 = 'sending' then now() end \
             from app.notify_outbox where action = 'qc.requested' and subject_id = $4",
        )
        .bind(t.mia.as_uuid())
        .bind(n.to_string())
        .bind(status)
        .bind(q1)
        .execute(&t.w.h.db.admin)
        .await
        .unwrap();
    }
    sqlx::query(
        "insert into app.notifications (studio_id, user_id, event, category, project_id, title, \
         body, created_at) select studio_id, checker_id, 'qc_requested', 'my_work', project_id, \
         'Check it', 'Look at: My secret reason', asked_at from app.qc_requests where id = $1",
    )
    .bind(q1)
    .execute(&t.w.h.db.admin)
    .await
    .unwrap();
    let copies = "select (select count(*) from app.notify_sends where payload::text like '%secret%') \
         + (select count(*) from app.notifications where body like '%secret%') \
         + (select count(*) from app.notify_outbox where data::text like '%secret%') \
         + (select count(*) from app.audit_events where data::text like '%secret%') \
         + (select count(*) from app.qc_requests where look_at like '%secret%')";
    assert_eq!(t.w.n(copies).await, 4, "two sends, a notice, the request");
    let uri = format!("/api/admin/people/{}/erase", t.arun);
    let body = json!({ "confirm_name": "Arun Prakash", "reason": "Asked by email",
                       "redact_notes": [] });
    let (status, body) = t.w.call(Method::POST, &uri, &t.w.asha_s, Some(body)).await;
    assert!(status.is_success(), "{status} {body}");
    assert_eq!(t.w.n(copies).await, 0);
    let text = async |q: Uuid| -> String {
        sqlx::query_scalar("select look_at from app.qc_requests where id = $1")
            .bind(q)
            .fetch_one(&t.w.h.db.admin)
            .await
            .unwrap()
    };
    assert!(text(q1).await.starts_with("[Removed at the person"));
    assert_eq!(text(q2).await, "Former studio member did shot 3");
}
