//! Plan 4 Slice D (SD2): review state, turn and rounds in the project summaries, reopen review,
//! the release gate without override and the automatic status through the API.
//! `cargo test -p api --test it review_state::`

use axum::http::{Method, StatusCode};
use db::testing::{MemberStatus, NewComment, NewFile, NewVersion};
use domain::ids::{MilestoneId, ProjectId, UserId};
use domain::planning::MilestoneKind;
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

use crate::common::*;

fn d(month: u32, day: u32) -> chrono::NaiveDate {
    chrono::NaiveDate::from_ymd_opt(2026, month, day).unwrap()
}

struct W {
    h: Harness,
    p1: ProjectId,
    m1: MilestoneId,
    md: MilestoneId,
    slot: Uuid,
    v1: Uuid,
    lena: UserId,
    riya: UserId,
    kiran: UserId,
    asha_s: String,
    lena_s: String,
    riya_s: String,
}

/// P1 (plan confirmed): a review milestone due Sat 5 Dec with one internal review version (one
/// ready image), and the Delivery milestone. The clock is Tue 1 Dec 09:00 UTC.
async fn w(pool: PgPool) -> W {
    let h = harness(pool).await;
    let s = &h.studio;
    let asha = h.admin_user().await;
    let lena = s
        .staff("Lena", "lena@xperie.nz", h.roles.lead)
        .await
        .unwrap();
    let co = s.client_company("Kestrel").await.unwrap();
    let riya = s.client(co, "Riya", "riya@kestrel.com").await.unwrap();
    let kiran = s.client(co, "Kiran", "kiran@kestrel.com").await.unwrap();
    let p1 = s.project(co, "KES-1", "Alpha").await.unwrap();
    sqlx::query(
        "update app.projects set created_at = '2026-11-01T00:00:00Z', plan_status = 'confirmed'",
    )
    .execute(&h.db.admin)
    .await
    .unwrap();
    s.assign(p1, lena).await.unwrap();
    s.member(p1, riya, Some(h.roles.client_lead), MemberStatus::Active)
        .await
        .unwrap();
    s.member(
        p1,
        kiran,
        Some(h.roles.client_reviewer),
        MemberStatus::Active,
    )
    .await
    .unwrap();
    let m1 = s
        .milestone(
            p1,
            1,
            "Layout review",
            MilestoneKind::Review,
            d(11, 28),
            d(12, 5),
        )
        .await
        .unwrap();
    let md = s
        .milestone(
            p1,
            2,
            "Delivery",
            MilestoneKind::Delivery,
            d(12, 6),
            d(12, 12),
        )
        .await
        .unwrap();
    let slot = s.slot(m1, 0, "Hero", lena).await.unwrap();
    let w = W {
        asha_s: h.session_for(asha).await,
        lena_s: h.session_for(lena).await,
        riya_s: h.session_for(riya).await,
        h,
        p1,
        m1,
        md,
        slot,
        v1: Uuid::nil(),
        lena,
        riya,
        kiran,
    };
    let v1 = w.version(m1, 1, Some(slot), "a1.png").await;
    W { v1, ..w }
}

impl W {
    async fn image(&self, name: &str) -> Uuid {
        self.h
            .studio
            .file(NewFile {
                media_kind: "image",
                source_format: "png",
                content_type: "image/png",
                ..NewFile::ready(self.p1, "review", name, self.lena)
            })
            .await
            .unwrap()
    }

    /// An internal review version of `m` with one item.
    async fn version(&self, m: MilestoneId, number: i32, slot: Option<Uuid>, file: &str) -> Uuid {
        let slot = match slot {
            Some(s) => s,
            None => self
                .h
                .studio
                .slot(m, number, &format!("Slot {number}"), self.lena)
                .await
                .unwrap(),
        };
        let file = self.image(file).await;
        self.h
            .studio
            .version(NewVersion {
                items: &[(slot, file)],
                ..NewVersion::internal(m, number, self.lena)
            })
            .await
            .unwrap()
    }

    async fn call(
        &self,
        m: Method,
        uri: &str,
        s: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let res = self.h.call(m, uri, Some(s), body).await;
        let status = res.status();
        let bytes = http_body_util::BodyExt::collect(res.into_body())
            .await
            .unwrap()
            .to_bytes();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    fn v(&self, v: Uuid, tail: &str) -> String {
        format!("/api/projects/{}/versions/{v}/{tail}", self.p1)
    }

    async fn ok(&self, m: Method, uri: &str, s: &str, body: Option<Value>) -> Value {
        let (status, body) = self.call(m, uri, s, body).await;
        assert!(status.is_success(), "{uri}: {status} {body}");
        body
    }

    async fn share(&self, v: Uuid) {
        let (status, body) = self.h.share(&self.v(v, "share"), &self.lena_s).await;
        assert!(status.is_success(), "{status} {body}");
    }

    async fn project(&self, s: &str) -> Value {
        self.ok(Method::GET, &format!("/api/projects/{}", self.p1), s, None)
            .await
    }

    async fn review(&self, s: &str) -> Value {
        self.ok(
            Method::GET,
            &format!("/api/projects/{}/review", self.p1),
            s,
            None,
        )
        .await
    }

    async fn milestone_review(&self, s: &str, m: MilestoneId) -> Value {
        let r = self.review(s).await;
        r["milestones"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["milestone_id"] == json!(m))
            .cloned()
            .unwrap()
    }

    /// The client lead sends what the panel shows.
    async fn send(&self, v: Uuid) -> Value {
        let p = self
            .ok(Method::GET, &self.v(v, "round"), &self.riya_s, None)
            .await;
        self.ok(
            Method::POST,
            &self.v(v, "send-feedback"),
            &self.riya_s,
            Some(json!({"drafts": p["drafts"], "verdicts": p["verdicts"], "approve_items": []})),
        )
        .await
    }

    async fn item_of(&self, v: Uuid) -> Uuid {
        sqlx::query_scalar("select id from app.version_items where version_id = $1")
            .bind(v)
            .fetch_one(&self.h.db.admin)
            .await
            .unwrap()
    }

    /// A final on the Delivery milestone with one ready master.
    async fn ready_final(&self) -> Uuid {
        let master = self
            .h
            .studio
            .file(NewFile::ready(self.p1, "final", "master.mov", self.lena))
            .await
            .unwrap();
        let slot = self
            .h
            .studio
            .slot(self.md, 9, "Master", self.lena)
            .await
            .unwrap();
        self.h
            .studio
            .version(NewVersion {
                kind: "final",
                items: &[(slot, master)],
                ..NewVersion::internal(self.md, 50, self.lena)
            })
            .await
            .unwrap()
    }

    async fn n(&self, sql: &str) -> i64 {
        sqlx::query_scalar(sql)
            .fetch_one(&self.h.db.admin)
            .await
            .unwrap()
    }
}

fn keys(v: &Value) -> Vec<String> {
    let mut out = Vec::new();
    fn walk(v: &Value, out: &mut Vec<String>) {
        match v {
            Value::Object(m) => {
                for (k, x) in m {
                    out.push(k.clone());
                    walk(x, out);
                }
            }
            Value::Array(a) => a.iter().for_each(|x| walk(x, out)),
            _ => {}
        }
    }
    walk(v, &mut out);
    out
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn turn_follows_the_review(pool: PgPool) {
    let w = w(pool).await;
    sqlx::query("update app.projects set round_limit = 1")
        .execute(&w.h.db.admin)
        .await
        .unwrap();
    let p = w.project(&w.lena_s).await;
    assert_eq!(p["turn"], "studio");
    assert!(p.get("turn_due_on").is_none(), "{p}");

    // Share: the client's turn, due Sat 5 Dec (the milestone's own due date is later than the
    // next working day); the milestone is In progress.
    w.share(w.v1).await;
    for s in [&w.lena_s, &w.riya_s] {
        let p = w.project(s).await;
        assert_eq!(
            (p["turn"].clone(), p["stage"].clone()),
            (json!("client"), json!("with_client"))
        );
        assert_eq!(p["turn_due_on"], "2026-12-05");
    }
    let m = w.milestone_review(&w.lena_s, w.m1).await;
    assert_eq!(
        (
            m["state"].clone(),
            m["milestone_status"].clone(),
            m["feedback_due_on"].clone()
        ),
        (
            json!("with_client"),
            json!("in_progress"),
            json!("2026-12-05")
        )
    );

    // A send: the studio's turn.
    w.h.studio
        .comment(NewComment::draft(w.item_of(w.v1).await, w.kiran))
        .await
        .unwrap();
    w.send(w.v1).await;
    let p = w.project(&w.lena_s).await;
    assert_eq!(p["turn"], "studio");
    assert_eq!(p["rounds_used"], 1);
    assert_eq!(
        w.milestone_review(&w.lena_s, w.m1).await["state"],
        "with_studio"
    );

    // The next version: the client's again. A send past the limit waits for a Lead: studio.
    let v2 = w.version(w.m1, 2, Some(w.slot), "a2.png").await;
    w.share(v2).await;
    assert_eq!(w.project(&w.lena_s).await["turn"], "client");
    w.h.studio
        .comment(NewComment::draft(w.item_of(v2).await, w.kiran))
        .await
        .unwrap();
    w.send(v2).await;
    assert_eq!(w.project(&w.lena_s).await["turn"], "studio");
    let m = w.milestone_review(&w.lena_s, w.m1).await;
    assert_eq!(m["state"], "extra_pending");
    assert!(m["extra_request_id"].is_string(), "{m}");

    // The client approves: the milestone is Done in the same transaction; still the studio's.
    w.ok(
        Method::POST,
        &w.v(v2, "approve"),
        &w.riya_s,
        Some(json!({})),
    )
    .await;
    let m = w.milestone_review(&w.riya_s, w.m1).await;
    assert_eq!(
        (
            m["state"].clone(),
            m["milestone_status"].clone(),
            m["approved_on"].clone()
        ),
        (json!("approved"), json!("done"), json!("2026-12-01"))
    );
    assert_eq!(w.project(&w.lena_s).await["turn"], "studio");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn client_overdue_days_studio_only(pool: PgPool) {
    let w = w(pool).await;
    w.share(w.v1).await;
    w.h.studio.set_feedback_due(w.v1, d(11, 28)).await.unwrap();

    let studio = w.project(&w.lena_s).await;
    assert_eq!(studio["client_overdue_days"], 3);
    assert_eq!(
        studio["health"], "on_track",
        "the client's lateness is not the studio's"
    );
    let m = w.milestone_review(&w.lena_s, w.m1).await;
    assert_eq!(m["client_overdue_days"], 3);
    let counters = w
        .ok(Method::GET, "/api/projects/counters", &w.lena_s, None)
        .await;
    assert_eq!(counters["client_overdue"], 1);
    let list = w.ok(Method::GET, "/api/projects", &w.lena_s, None).await;
    assert_eq!(list[0]["client_overdue_days"], 3);

    // Clients read when it was due, never how late, in no response.
    let client = w.project(&w.riya_s).await;
    assert_eq!(client["turn_due_on"], "2026-11-28");
    assert!(
        client.get("health").is_none() && client.get("late").is_none(),
        "{client}"
    );
    for body in [
        client,
        w.ok(Method::GET, "/api/projects", &w.riya_s, None).await,
        w.review(&w.riya_s).await,
    ] {
        let k = keys(&body);
        assert!(!k.iter().any(|k| k == "client_overdue_days"), "{body}");
        assert!(
            !k.iter()
                .any(|k| k == "reopen_reason" || k == "logged_count"),
            "{body}"
        );
    }
    let (status, _) = w
        .call(Method::GET, "/api/projects/counters", &w.riya_s, None)
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn rounds_used_in_summaries_matches_rules(pool: PgPool) {
    let w = w(pool).await;
    sqlx::query("update app.projects set round_limit = 0")
        .execute(&w.h.db.admin)
        .await
        .unwrap();
    w.share(w.v1).await;
    let s = &w.h.studio;
    // Counted; not counted (studio's call); an extra round approved; one declined; a round
    // logged and recorded by the studio (it counts, D38).
    s.round(w.v1, 1, w.riya, false, None).await.unwrap();
    let r2 = s.round(w.v1, 2, w.riya, false, None).await.unwrap();
    let r3 = s.round(w.v1, 3, w.riya, true, None).await.unwrap();
    let r4 = s.round(w.v1, 4, w.riya, true, None).await.unwrap();
    s.round(
        w.v1,
        5,
        w.lena,
        false,
        Some(db::testing::Recorded::call(d(11, 30), w.lena)),
    )
    .await
    .unwrap();
    let q3 = s.extra_request(r3, w.riya).await.unwrap();
    let q4 = s.extra_request(r4, w.riya).await.unwrap();
    sqlx::query(
        "update app.rounds set counted = false, not_counted_reason = 'Our mistake', \
         not_counted_by = $2, not_counted_at = now() where id = $1",
    )
    .bind(r2)
    .bind(w.lena.as_uuid())
    .execute(&w.h.db.admin)
    .await
    .unwrap();
    sqlx::query(
        "update app.approval_requests set status = 'approved', decided_by = $2, \
         decided_at = now() where id = $1",
    )
    .bind(q3)
    .bind(w.lena.as_uuid())
    .execute(&w.h.db.admin)
    .await
    .unwrap();
    sqlx::query(
        "update app.approval_requests set status = 'declined', decided_by = $2, \
         decided_at = now(), decision_note = 'Not this time' where id = $1",
    )
    .bind(q4)
    .bind(w.lena.as_uuid())
    .execute(&w.h.db.admin)
    .await
    .unwrap();
    sqlx::query(
        "update app.rounds set counted = false, not_counted_reason = 'Extra round not accepted', \
         not_counted_by = $2, not_counted_at = now() where id = $1",
    )
    .bind(r4)
    .bind(w.lena.as_uuid())
    .execute(&w.h.db.admin)
    .await
    .unwrap();

    for s in [&w.lena_s, &w.riya_s] {
        let p = w.project(s).await;
        assert_eq!(
            (p["rounds_used"].clone(), p["extra_rounds"].clone()),
            (json!(3), json!(1)),
            "{p}"
        );
        let list = w.ok(Method::GET, "/api/projects", s, None).await;
        assert_eq!(list[0]["rounds_used"], 3);
        assert_eq!(list[0]["extra_rounds"], 1);
    }
    // Limit 0: the next send is an extra round.
    let r = w.review(&w.riya_s).await;
    assert_eq!(
        r["round_next"],
        json!({"number": 4, "limit": 0, "extra": true})
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn nobody_can_send_warning(pool: PgPool) {
    let w = w(pool).await;
    let r = w.review(&w.lena_s).await;
    assert_eq!(
        (
            r["nobody_can_send"].clone(),
            r["nobody_can_approve"].clone()
        ),
        (json!(false), json!(false))
    );
    sqlx::query("update app.project_members set status = 'removed' where role_id is not null")
        .execute(&w.h.db.admin)
        .await
        .unwrap();
    let r = w.review(&w.lena_s).await;
    assert_eq!(
        (
            r["nobody_can_send"].clone(),
            r["nobody_can_approve"].clone()
        ),
        (json!(true), json!(true))
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn review_state_drafts_count_zero_for_studio(pool: PgPool) {
    let w = w(pool).await;
    w.share(w.v1).await;
    w.h.studio
        .comment(NewComment::draft(w.item_of(w.v1).await, w.kiran))
        .await
        .unwrap();
    let client = w.milestone_review(&w.riya_s, w.m1).await;
    assert_eq!(client["drafts"], 1);
    let studio = w.milestone_review(&w.lena_s, w.m1).await;
    assert!(studio.get("drafts").is_none(), "{studio}");
    // The one bit the studio gets.
    assert_eq!(studio["client_started"], true);
    let r = w.review(&w.riya_s).await;
    assert_eq!(r["powers"]["send"], true);
    assert!(r.get("nobody_can_send").is_none(), "{r}");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn archived_flag_in_client_shape(pool: PgPool) {
    let w = w(pool).await;
    assert_eq!(w.project(&w.riya_s).await["archived"], false);
    w.ok(
        Method::POST,
        &format!("/api/projects/{}/archive", w.p1),
        &w.lena_s,
        None,
    )
    .await;
    assert_eq!(w.project(&w.riya_s).await["archived"], true);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn release_refusals_name_the_final_review(pool: PgPool) {
    let w = w(pool).await;
    let fin = w.ready_final().await;
    let release = w.v(fin, "release");
    let (status, body) = w.call(Method::POST, &release, &w.lena_s, None).await;
    assert_eq!(
        (status, body),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            json!({"error": "no_final_review"})
        )
    );
    w.share(w.v1).await;
    let (status, body) = w.call(Method::POST, &release, &w.lena_s, None).await;
    assert_eq!(
        (status, body),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            json!({"error": "not_approved", "final_review": {
                "milestone_id": w.m1, "milestone_name": "Layout review",
                "version_id": w.v1, "client_number": 1,
            }})
        )
    );
    // Recorded for the client (there is no override): then it releases and delivers.
    w.ok(
        Method::POST,
        &w.v(w.v1, "record-approval"),
        &w.lena_s,
        Some(json!({"agreed": {"via": "call", "agreed_on": "2026-12-01",
                               "note": "Riya approved it on the call."}})),
    )
    .await;
    let (status, _) = w.call(Method::POST, &release, &w.lena_s, None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let p = w.project(&w.riya_s).await;
    assert_eq!(p["stage"], "delivered");
    let m = w.milestone_review(&w.riya_s, w.m1).await;
    assert_eq!(m["approved_on_behalf"]["via"], "call");
    assert!(m["approved_on_behalf"].get("recorded_by").is_none(), "{m}");
    let m = w.milestone_review(&w.lena_s, w.m1).await;
    assert!(m["approved_on_behalf"]["recorded_by"].is_object(), "{m}");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn manual_status_route_refused_for_review_milestones(pool: PgPool) {
    let w = w(pool).await;
    let uri = format!("/api/projects/{}/milestones/{}/status", w.p1, w.m1);
    let (status, body) = w
        .call(
            Method::PUT,
            &uri,
            &w.lena_s,
            Some(json!({"status": "done"})),
        )
        .await;
    assert_eq!(
        (status, body),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            json!({"error": "review_status_automatic"})
        )
    );
    let uri = format!("/api/projects/{}/milestones/{}/status", w.p1, w.md);
    let (status, _) = w
        .call(
            Method::PUT,
            &uri,
            &w.lena_s,
            Some(json!({"status": "in_progress"})),
        )
        .await;
    assert_eq!(
        status,
        StatusCode::NO_CONTENT,
        "a Delivery milestone keeps its manual status"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn reopen_review_route(pool: PgPool) {
    let w = w(pool).await;
    let uri = format!("/api/projects/{}/milestones/{}/review/reopen", w.p1, w.m1);
    w.share(w.v1).await;
    let (status, body) = w
        .call(
            Method::POST,
            &uri,
            &w.lena_s,
            Some(json!({"reason": "Again"})),
        )
        .await;
    assert_eq!(
        (status, body),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            json!({"error": "review_not_complete"})
        )
    );
    w.ok(
        Method::POST,
        &w.v(w.v1, "approve"),
        &w.riya_s,
        Some(json!({})),
    )
    .await;
    // Clients cannot reopen (404 like anything they may not do here).
    let (status, _) = w
        .call(
            Method::POST,
            &uri,
            &w.riya_s,
            Some(json!({"reason": "Again"})),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, body) = w
        .call(Method::POST, &uri, &w.lena_s, Some(json!({"reason": " "})))
        .await;
    assert_eq!(body, json!({"error": "note_required"}), "{status}");
    let (status, _) = w
        .call(
            Method::POST,
            &uri,
            &w.lena_s,
            Some(json!({"reason": "One more pass on the logo."})),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let m = w.milestone_review(&w.lena_s, w.m1).await;
    assert_eq!(m["milestone_status"], "in_progress");
    assert_eq!(m["reopen_reason"], "One more pass on the logo.");
    // P-8 / C-6 (fix round A): both sides read the review as reopened (not Approved), and it
    // is the client's turn again.
    assert_eq!(m["reopened"], true, "{m}");
    assert_eq!(m["state"], "with_client", "{m}");
    let c = w.milestone_review(&w.riya_s, w.m1).await;
    assert_eq!(c["reopened"], true, "{c}");
    assert_eq!(c["state"], "with_client", "{c}");
    assert_eq!(c["reopen_reason"], "One more pass on the logo.", "{c}");
    assert!(c["reopened_at"].is_string(), "{c}");
    let history = w
        .ok(
            Method::GET,
            &format!("/api/projects/{}/history", w.p1),
            &w.riya_s,
            None,
        )
        .await;
    assert!(history.to_string().contains("review_reopened"), "{history}");
    // The client reads the reason in the history, as with a withdrawal reason.
    assert!(
        history.to_string().contains("One more pass on the logo."),
        "{history}"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn preview_cannot_reopen_or_release(pool: PgPool) {
    let w = w(pool).await;
    w.share(w.v1).await;
    w.ok(
        Method::POST,
        &w.v(w.v1, "approve"),
        &w.riya_s,
        Some(json!({})),
    )
    .await;
    let fin = w.ready_final().await;
    let audits = w
        .n("select count(*) from app.audit_events where action not like 'preview.%'")
        .await;
    let res =
        w.h.call(
            Method::POST,
            &format!("/api/admin/preview/{}", w.lena),
            Some(&w.asha_s),
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    let preview = cookie_value(&set_cookies(&res), "xp_session").unwrap();
    let read_only = (StatusCode::FORBIDDEN, json!({"error": "preview_read_only"}));
    let reopen = format!("/api/projects/{}/milestones/{}/review/reopen", w.p1, w.m1);
    assert_eq!(
        w.call(
            Method::POST,
            &reopen,
            &preview,
            Some(json!({"reason": "x"}))
        )
        .await,
        read_only
    );
    assert_eq!(
        w.call(Method::POST, &w.v(fin, "release"), &preview, None)
            .await,
        read_only
    );
    assert_eq!(
        w.n("select count(*) from app.audit_events where action not like 'preview.%'")
            .await,
        audits
    );
    // A preview of the client reads the review without drafts.
    w.h.studio
        .comment(NewComment::draft(w.item_of(w.v1).await, w.kiran))
        .await
        .unwrap();
    let res =
        w.h.call(
            Method::POST,
            &format!("/api/admin/preview/{}", w.riya),
            Some(&w.asha_s),
            None,
        )
        .await;
    let preview = cookie_value(&set_cookies(&res), "xp_session").unwrap();
    let m = w.milestone_review(&preview, w.m1).await;
    assert_eq!(m["drafts"], 0);
}

#[cfg(feature = "test-endpoints")]
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn fixture_states_overdue_and_final_released(pool: PgPool) {
    let name: String = sqlx::query_scalar("select current_database()::text")
        .fetch_one(&pool)
        .await
        .unwrap();
    let _ = dotenvy::dotenv();
    let base = std::env::var("MIGRATOR_DATABASE_URL")
        .or_else(|_| std::env::var("DATABASE_URL"))
        .unwrap();
    let mut url = url::Url::parse(&base).unwrap();
    url.set_path(&name);
    let h = harness_with(pool.clone(), |c| c.migrator_database_url = url.to_string()).await;
    let fixture = async |body: Value| {
        let res = h
            .call(Method::POST, "/api/test/review-fixture", None, Some(body))
            .await;
        let status = res.status();
        (status, body_json(res).await)
    };
    let id = |v: &Value| -> Uuid { serde_json::from_value(v.clone()).unwrap() };

    let (status, body) = fixture(json!({"state": "overdue", "kind": "image"})).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    // 1 Dec less two days is a Sunday: the fixture takes the Friday before.
    assert_eq!(body["feedback_due_on"], "2026-11-27");
    let lead = h.session_for(UserId(id(&body["lead"]["user_id"]))).await;
    let res = h
        .call(
            Method::GET,
            &format!("/api/projects/{}", id(&body["project_id"])),
            Some(&lead),
            None,
        )
        .await;
    let p = body_json(res).await;
    assert_eq!(p["client_overdue_days"], 4, "{p}");

    // A final waiting for the review's approval: the release names the review.
    let (status, body) = fixture(json!({"state": "final_ready", "kind": "image"})).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let lead = h.session_for(UserId(id(&body["lead"]["user_id"]))).await;
    let res = h
        .call(
            Method::POST,
            &format!(
                "/api/projects/{}/versions/{}/release",
                id(&body["project_id"]),
                id(&body["final_version_id"])
            ),
            Some(&lead),
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY);
    let refused = body_json(res).await;
    assert_eq!(refused["error"], "not_approved");
    assert_eq!(refused["final_review"]["version_id"], body["version_id"]);

    for no_login in [false, true] {
        let (status, body) = fixture(
            json!({"state": "final_released", "kind": "image", "no_client_login": no_login}),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let released: bool =
            sqlx::query_scalar("select released_at is not null from app.versions where id = $1")
                .bind(id(&body["final_version_id"]))
                .fetch_one(&pool)
                .await
                .unwrap();
        assert!(released);
        let status: String = sqlx::query_scalar("select status from app.milestones where id = $1")
            .bind(id(&body["delivery_milestone_id"]))
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(status, "done");
    }
}
