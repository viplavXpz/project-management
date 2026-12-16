//! Plan 4 review rounds (Slice B writes its tests below the F4 header and leaves the header
//! alone).

// =============================================================================================
// F4 header: the review fixture endpoint (`POST /api/test/review-fixture`, feature
// `test-endpoints`). `cargo test -p api --features test-endpoints --test it rounds::f4_`
// =============================================================================================

#[cfg(feature = "test-endpoints")]
pub(crate) mod f4_support {
    use axum::http::{Method, StatusCode};
    use serde_json::Value;
    use sqlx::PgPool;

    use crate::common::*;

    /// The test database's owner URL: the test endpoints refuse to run without one.
    pub async fn owner_url(pool: &PgPool) -> String {
        let name: String = sqlx::query_scalar("select current_database()::text")
            .fetch_one(pool)
            .await
            .unwrap();
        let _ = dotenvy::dotenv();
        let base = std::env::var("MIGRATOR_DATABASE_URL")
            .or_else(|_| std::env::var("DATABASE_URL"))
            .expect("DATABASE_URL for the test cluster");
        let mut url = url::Url::parse(&base).unwrap();
        url.set_path(&name);
        url.to_string()
    }

    /// `POST /api/test/review-fixture` with `body`: the status and the JSON answer.
    pub async fn review_fixture(h: &Harness, body: Value) -> (StatusCode, Value) {
        let res = h
            .call(Method::POST, "/api/test/review-fixture", None, Some(body))
            .await;
        let status = res.status();
        (status, body_json(res).await)
    }
}

#[cfg(feature = "test-endpoints")]
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn f4_review_fixture_shared_state_reads_back(pool: sqlx::PgPool) {
    use axum::http::{Method, StatusCode};
    use serde_json::json;
    use uuid::Uuid;

    use crate::common::*;
    use f4_support::*;

    let url = owner_url(&pool).await;
    let h = harness_with(pool.clone(), |c| c.migrator_database_url = url).await;
    let (status, body) = review_fixture(
        &h,
        json!({"state": "shared", "kind": "video", "items": 2, "round_limit": 0,
               "send_mode": "client_lead_only"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let id = |v: &serde_json::Value| -> Uuid { serde_json::from_value(v.clone()).unwrap() };
    let (project, version) = (id(&body["project_id"]), id(&body["version_id"]));
    assert_eq!(body["state"], "shared");
    assert_eq!(body["client_number"], 1);
    assert_eq!(body["items"].as_array().unwrap().len(), 2);
    assert_eq!(body["artists"].as_array().unwrap().len(), 2);
    for who in ["lead", "client_lead", "reviewer"] {
        assert!(body[who]["email"].is_string(), "{who}: {body}");
    }

    // What was written: a shared review version of a review milestone, two ready items, the
    // project settings, and the people on the project.
    let (kind, visibility, items, ready): (String, String, i64, i64) = sqlx::query_as(
        "select m.kind, v.visibility, \
                (select count(*) from app.version_items where version_id = v.id), \
                (select count(*) from app.version_items vi join app.files f on f.id = vi.file_id \
                 where vi.version_id = v.id and f.status = 'ready' and f.media_kind = 'video') \
         from app.versions v join app.milestones m on m.id = v.milestone_id where v.id = $1",
    )
    .bind(version)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        (kind.as_str(), visibility.as_str(), items, ready),
        ("review", "shared", 2, 2)
    );
    let (limit, mode): (i32, String) =
        sqlx::query_as("select round_limit, feedback_send_mode from app.projects where id = $1")
            .bind(project)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!((limit, mode.as_str()), (0, "client_lead_only"));

    // The client lead signs in and sees the shared version in the API.
    let client = h
        .session_for(domain::ids::UserId(id(&body["client_lead"]["user_id"])))
        .await;
    let res = h
        .call(
            Method::GET,
            &format!("/api/projects/{project}/versions"),
            Some(&client),
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::OK);
    let list = body_json(res).await;
    assert!(
        list.to_string().contains(&version.to_string()),
        "the client sees the shared version: {list}"
    );

    // No client login: nobody at the client.
    let (status, body) = review_fixture(
        &h,
        json!({"state": "shared", "kind": "image", "no_client_login": true}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(
        body["client_lead"].is_null() && body["reviewer"].is_null(),
        "{body}"
    );
    let clients: i64 = sqlx::query_scalar(
        "select count(*) from app.project_members where project_id = $1 and role_id is not null",
    )
    .bind(id(&body["project_id"]))
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(clients, 0);
}

#[cfg(feature = "test-endpoints")]
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn f4_unbuilt_state_is_422(pool: sqlx::PgPool) {
    use axum::http::StatusCode;
    use serde_json::json;

    use crate::common::*;
    use f4_support::*;

    let url = owner_url(&pool).await;
    let h = harness_with(pool, |c| c.migrator_database_url = url).await;
    // Every slice has built its states now (A `drafts`, `logged`; B `sent`, `addressed`,
    // `approved`, `extra_pending`, `recorded`; C `model_pinned`; D `overdue`, `final_released`;
    // E `assigned`): only unknown states and fixtures are refused.
    let (status, body) = review_fixture(&h, json!({"state": "nonsense"})).await;
    assert_eq!(
        (status, body),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            json!({"error": "unknown_state"})
        )
    );
    let (status, body) = review_fixture(&h, json!({"state": "shared", "kind": "pdf"})).await;
    assert_eq!(
        (status, body),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            json!({"error": "unknown_fixture"})
        )
    );
}

// =============================================================================================
// Slice B (B2): send, approve, record, rounds, requests, addresses, verdicts.
// `cargo test -p api --test it rounds::`
// =============================================================================================

pub(crate) mod slice_b {
    use axum::http::{Method, StatusCode};
    use db::testing::{MemberStatus, NewComment, NewFile, NewVersion};
    use domain::capability::Cap;
    use domain::ids::{MilestoneId, ProjectId, UserId};
    use domain::planning::MilestoneKind;
    use domain::principal::Side;
    use serde_json::{Value, json};
    use sqlx::PgPool;
    use uuid::Uuid;

    use crate::common::*;

    pub(crate) struct W {
        pub h: Harness,
        pub p1: ProjectId,
        pub ms: MilestoneId,
        pub v1: Uuid,
        pub items: [Uuid; 2],
        pub slots: [Uuid; 2],
        pub files: [Uuid; 2],
        pub lena: UserId,
        pub riya: UserId,
        pub kiran: UserId,
        pub asha_s: String,
        pub lena_s: String,
        pub arun_s: String,
        pub riya_s: String,
        pub kiran_s: String,
        pub sender_s: String,
    }

    fn d(day: u32) -> chrono::NaiveDate {
        chrono::NaiveDate::from_ymd_opt(2026, 12, day).unwrap()
    }

    pub(crate) async fn w(pool: PgPool) -> W {
        let h = harness(pool).await;
        let s = &h.studio;
        let asha = h.admin_user().await;
        let lena = s
            .staff("Lena", "lena@xperie.nz", h.roles.lead)
            .await
            .unwrap();
        let arun = s
            .staff("Arun", "arun@xperie.nz", h.roles.artist)
            .await
            .unwrap();
        let co = s.client_company("Kestrel").await.unwrap();
        let riya = s.client(co, "Riya", "riya@kestrel.com").await.unwrap();
        let kiran = s.client(co, "Kiran", "kiran@kestrel.com").await.unwrap();
        let sender = s.client(co, "Sam", "sam@kestrel.com").await.unwrap();
        let send_only = s
            .role(
                Side::Client,
                "Sender",
                None,
                &[Cap::ProjectView, Cap::VersionViewShared, Cap::FeedbackSend],
            )
            .await
            .unwrap();
        let p1 = s.project(co, "KES-1", "Alpha").await.unwrap();
        sqlx::query("update app.projects set created_at = '2026-11-01T00:00:00Z'")
            .execute(&h.db.admin)
            .await
            .unwrap();
        s.assign(p1, lena).await.unwrap();
        s.assign(p1, arun).await.unwrap();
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
        s.member(p1, sender, Some(send_only), MemberStatus::Active)
            .await
            .unwrap();
        let ms = s
            .milestone(p1, 1, "Layout review", MilestoneKind::Review, d(1), d(5))
            .await
            .unwrap();
        let slots = [
            s.slot(ms, 0, "Hero 16:9", lena).await.unwrap(),
            s.slot(ms, 1, "Hero 9:16", lena).await.unwrap(),
        ];
        let mut files = [Uuid::nil(); 2];
        for (i, name) in ["a.png", "b.png"].iter().enumerate() {
            files[i] = s
                .file(NewFile {
                    media_kind: "image",
                    source_format: "png",
                    content_type: "image/png",
                    ..NewFile::ready(p1, "review", name, lena)
                })
                .await
                .unwrap();
        }
        let v1 = s
            .version(NewVersion {
                shared_as: Some(1),
                items: &[(slots[0], files[0]), (slots[1], files[1])],
                ..NewVersion::internal(ms, 1, lena)
            })
            .await
            .unwrap();
        let items: Vec<Uuid> = sqlx::query_scalar(
            "select id from app.version_items where version_id = $1 order by position",
        )
        .bind(v1)
        .fetch_all(&h.db.admin)
        .await
        .unwrap();
        W {
            asha_s: h.session_for(asha).await,
            lena_s: h.session_for(lena).await,
            arun_s: h.session_for(arun).await,
            riya_s: h.session_for(riya).await,
            kiran_s: h.session_for(kiran).await,
            sender_s: h.session_for(sender).await,
            h,
            p1,
            ms,
            v1,
            items: [items[0], items[1]],
            slots,
            files,
            lena,
            riya,
            kiran,
        }
    }

    impl W {
        pub async fn call(
            &self,
            m: Method,
            uri: &str,
            s: &str,
            body: Option<Value>,
        ) -> (StatusCode, Value) {
            let res = self.h.call(m, uri, Some(s), body).await;
            (res.status(), body_json(res).await)
        }
        pub fn v(&self, tail: &str) -> String {
            format!("/api/projects/{}/versions/{}/{tail}", self.p1, self.v1)
        }
        pub fn vv(&self, v: Uuid, tail: &str) -> String {
            format!("/api/projects/{}/versions/{v}/{tail}", self.p1)
        }
        pub fn rounds(&self) -> String {
            format!("/api/projects/{}/rounds", self.p1)
        }
        pub async fn draft(&self, item: Uuid, author: UserId) -> Uuid {
            self.h
                .studio
                .comment(NewComment::draft(item, author))
                .await
                .unwrap()
        }
        pub async fn logged(&self, item: Uuid) -> Uuid {
            self.h
                .studio
                .logged_comment(item, self.lena, "From the call")
                .await
                .unwrap()
        }
        pub async fn panel_of(&self, s: &str, v: Uuid) -> Value {
            let (status, body) = self.call(Method::GET, &self.vv(v, "round"), s, None).await;
            assert_eq!(status, StatusCode::OK, "{body}");
            body
        }
        pub async fn panel(&self, s: &str) -> Value {
            self.panel_of(s, self.v1).await
        }
        /// Send what the panel shows.
        pub async fn send_on(&self, s: &str, v: Uuid, approve: &[Uuid]) -> (StatusCode, Value) {
            let p = self.panel_of(s, v).await;
            self.call(
                Method::POST,
                &self.vv(v, "send-feedback"),
                s,
                Some(json!({
                    "drafts": p["drafts"], "verdicts": p["verdicts"], "approve_items": approve,
                })),
            )
            .await
        }
        pub async fn send(&self, s: &str, approve: &[Uuid]) -> (StatusCode, Value) {
            self.send_on(s, self.v1, approve).await
        }
        pub async fn record(&self, s: &str, approve: &[Uuid]) -> (StatusCode, Value) {
            let p = self.panel(&self.lena_s).await;
            self.call(
                Method::POST,
                &self.v("record-feedback"),
                s,
                Some(json!({
                    "logged": p["logged"], "checkable": p["checkable"], "verdicts": [],
                    "approve_items": approve, "agreed": agreed(),
                })),
            )
            .await
        }
        pub async fn n(&self, sql: &str) -> i64 {
            sqlx::query_scalar(sql)
                .fetch_one(&self.h.db.admin)
                .await
                .unwrap()
        }
        pub async fn status_of(&self, comment: Uuid) -> String {
            sqlx::query_scalar("select status from app.comments where id = $1")
                .bind(comment)
                .fetch_one(&self.h.db.admin)
                .await
                .unwrap()
        }
        /// The studio starts on what was sent: a Lead takes the latest sent comment.
        pub async fn start_work(&self) {
            let c: Uuid = sqlx::query_scalar(
                "select id from app.comments where round_id is not null and status = 'open' \
                 order by number desc limit 1",
            )
            .fetch_one(&self.h.db.admin)
            .await
            .unwrap();
            let (status, body) = self
                .call(
                    Method::PUT,
                    &format!("/api/projects/{}/comments/{c}/assignee", self.p1),
                    &self.lena_s,
                    Some(json!({ "user_id": self.lena })),
                )
                .await;
            assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
        }
        /// V2 of the milestone with the same files (not shared).
        pub async fn v2(&self) -> Uuid {
            self.h
                .studio
                .version(NewVersion {
                    items: &[
                        (self.slots[0], self.files[0]),
                        (self.slots[1], self.files[1]),
                    ],
                    ..NewVersion::internal(self.ms, 2, self.lena)
                })
                .await
                .unwrap()
        }
    }

    pub(crate) fn agreed() -> Value {
        json!({ "via": "call", "agreed_on": "2026-12-01", "note": "Agreed on the review call." })
    }

    pub(crate) fn keys(v: &Value, out: &mut Vec<String>) {
        match v {
            Value::Object(m) => {
                for (k, v) in m {
                    out.push(k.clone());
                    keys(v, out);
                }
            }
            Value::Array(a) => a.iter().for_each(|v| keys(v, out)),
            _ => {}
        }
    }

    pub(crate) fn unprocessable(code: &str) -> (StatusCode, Value) {
        (StatusCode::UNPROCESSABLE_ENTITY, json!({ "error": code }))
    }

    #[sqlx::test(migrator = "db::MIGRATOR")]
    async fn send_flow_and_counts_for_both_audiences(pool: PgPool) {
        let w = w(pool).await;
        w.draft(w.items[0], w.kiran).await;
        w.draft(w.items[1], w.riya).await;
        let p = w.panel(&w.riya_s).await;
        assert_eq!(
            p["round_next"],
            json!({"number": 1, "limit": 3, "extra": false})
        );
        assert_eq!(p["drafts"].as_array().unwrap().len(), 2);
        assert_eq!(p["state"], "with_client");
        let (status, body) = w.send(&w.riya_s, &[]).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["number"], 1);
        assert_eq!(body["extra"], false);
        assert_eq!(body["rounds_used"], 1);
        assert_eq!(body["milestone_done"], false);
        for s in [&w.riya_s, &w.lena_s] {
            let p = w.panel(s).await;
            assert_eq!(p["round_next"]["number"], 2, "{p}");
            assert_eq!(p["state"], "with_studio");
            let (_, rounds) = w.call(Method::GET, &w.rounds(), s, None).await;
            assert_eq!(rounds.as_array().unwrap().len(), 1);
            assert_eq!(rounds[0]["comment_count"], 2);
            assert_eq!(rounds[0]["counted"], true);
        }
        assert_eq!(
            w.send(&w.riya_s, &[]).await,
            unprocessable("nothing_to_send")
        );
    }

    #[sqlx::test(migrator = "db::MIGRATOR")]
    async fn send_conflict_returns_current_lists(pool: PgPool) {
        let w = w(pool).await;
        let a = w.draft(w.items[0], w.kiran).await;
        let (status, body) = w
            .call(
                Method::POST,
                &w.v("send-feedback"),
                &w.riya_s,
                Some(json!({"drafts": [], "verdicts": []})),
            )
            .await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(
            body,
            json!({"error": "batch_changed", "drafts": [a], "verdicts": []})
        );
        assert_eq!(w.n("select count(*) from app.rounds").await, 0);
    }

    #[sqlx::test(migrator = "db::MIGRATOR")]
    async fn extra_round_flow_approve_and_decline(pool: PgPool) {
        let w = w(pool).await;
        sqlx::query("update app.projects set round_limit = 0")
            .execute(&w.h.db.admin)
            .await
            .unwrap();
        w.draft(w.items[0], w.kiran).await;
        assert_eq!(w.panel(&w.kiran_s).await["round_next"]["extra"], true);
        // UX review 12.2: asking for a round beyond the agreed ones is the client lead's; the
        // reviewer who wrote the comment cannot send it as an extra round.
        assert_eq!(
            w.send(&w.kiran_s, &[]).await,
            unprocessable("extra_round_needs_lead")
        );
        let (status, body) = w.send(&w.riya_s, &[]).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["extra"], true);
        let studio = w.panel(&w.lena_s).await;
        assert_eq!(studio["extra_pending"], true);
        let request = studio["request_id"].as_str().unwrap().to_string();
        let (_, reqs) = w
            .call(
                Method::GET,
                &format!("/api/projects/{}/requests", w.p1),
                &w.riya_s,
                None,
            )
            .await;
        assert_eq!(reqs[0]["kind"], "extra_round");
        assert_eq!(reqs[0]["decider_side"], "studio");
        assert!(reqs[0].get("round_id").is_none(), "{reqs}");
        let uri = format!("/api/projects/{}/requests/{request}/decide", w.p1);
        // The client cannot decide; a decline needs a reason.
        let (status, _) = w
            .call(
                Method::POST,
                &uri,
                &w.riya_s,
                Some(json!({"decision": "approve"})),
            )
            .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert_eq!(
            w.call(
                Method::POST,
                &uri,
                &w.lena_s,
                Some(json!({"decision": "decline"}))
            )
            .await,
            unprocessable("note_required")
        );
        let (status, _) = w
            .call(
                Method::POST,
                &uri,
                &w.lena_s,
                Some(json!({"decision": "decline", "note": "Out of scope"})),
            )
            .await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        assert_eq!(
            w.call(
                Method::POST,
                &uri,
                &w.lena_s,
                Some(json!({"decision": "approve"}))
            )
            .await,
            (StatusCode::CONFLICT, json!({"error": "already_decided"}))
        );
        let (_, rounds) = w.call(Method::GET, &w.rounds(), &w.riya_s, None).await;
        assert_eq!(rounds[0]["counted"], false);
        assert_eq!(rounds[0]["extra_status"], "declined");
        assert_eq!(
            rounds[0]["not_counted_reason"],
            "Extra round not accepted: Out of scope"
        );
        // A second extra round, accepted: it counts.
        w.draft(w.items[1], w.kiran).await;
        assert_eq!(w.send(&w.riya_s, &[]).await.0, StatusCode::OK);
        let request = w.panel(&w.lena_s).await["request_id"]
            .as_str()
            .unwrap()
            .to_string();
        let (status, _) = w
            .call(
                Method::POST,
                &format!("/api/projects/{}/requests/{request}/decide", w.p1),
                &w.lena_s,
                Some(json!({"decision": "approve"})),
            )
            .await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        let (_, rounds) = w.call(Method::GET, &w.rounds(), &w.lena_s, None).await;
        assert_eq!(rounds[1]["counted"], true);
        assert_eq!(rounds[1]["extra_status"], "approved");
    }

    #[sqlx::test(migrator = "db::MIGRATOR")]
    async fn reviewer_any_member_sends_and_sends_extra_lead_only_cannot(pool: PgPool) {
        let w = w(pool).await;
        sqlx::query("update app.projects set round_limit = 1")
            .execute(&w.h.db.admin)
            .await
            .unwrap();
        // UX review 12.2: "Anyone at the client" lets the reviewer send her own comments, but
        // asking for a round beyond the agreed ones stays with the client lead.
        assert_eq!(
            w.panel(&w.kiran_s).await["powers"],
            json!({"comment": true, "send": true, "approve": false, "request_extra": false})
        );
        w.draft(w.items[0], w.kiran).await;
        assert_eq!(w.send(&w.kiran_s, &[]).await.0, StatusCode::OK);
        // Owner answer 1 (2 Dec 2026): only once the studio started is the next send a new round.
        w.start_work().await;
        w.draft(w.items[0], w.kiran).await;
        assert_eq!(
            w.send(&w.kiran_s, &[]).await,
            unprocessable("extra_round_needs_lead")
        );
        let (status, body) = w.send(&w.riya_s, &[]).await;
        assert_eq!(
            (status, body["extra"].clone()),
            (StatusCode::OK, json!(true))
        );
        // Only client leads: the reviewer comments only; a send-only custom role cannot send
        // an extra round; the client lead can.
        sqlx::query("update app.projects set feedback_send_mode = 'client_lead_only'")
            .execute(&w.h.db.admin)
            .await
            .unwrap();
        assert_eq!(
            w.panel(&w.kiran_s).await["powers"],
            json!({"comment": true, "send": false, "approve": false, "request_extra": false})
        );
        w.draft(w.items[1], w.kiran).await;
        assert_eq!(w.send(&w.kiran_s, &[]).await, unprocessable("cannot_send"));
        // UX review 12.2: a send-only role sends nobody's comments but its own (it writes none).
        assert_eq!(
            w.send(&w.sender_s, &[]).await,
            unprocessable("not_your_comments")
        );
        // CLIENT-8: not while the first extra round waits; once the studio answered, she can.
        assert_eq!(
            w.send(&w.riya_s, &[]).await,
            unprocessable("extra_round_waiting")
        );
        let request = w.panel(&w.lena_s).await["request_id"]
            .as_str()
            .unwrap()
            .to_string();
        let (status, _) = w
            .call(
                Method::POST,
                &format!("/api/projects/{}/requests/{request}/decide", w.p1),
                &w.lena_s,
                Some(json!({"decision": "approve"})),
            )
            .await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        assert_eq!(w.send(&w.riya_s, &[]).await.0, StatusCode::OK);
    }

    #[sqlx::test(migrator = "db::MIGRATOR")]
    async fn approve_completes_and_milestone_done_visible(pool: PgPool) {
        let w = w(pool).await;
        // The reviewer cannot approve, nor can the studio: identical 404s.
        for s in [&w.kiran_s, &w.lena_s] {
            let (status, _) = w.call(Method::POST, &w.v("approve"), s, None).await;
            assert_eq!(status, StatusCode::NOT_FOUND);
        }
        w.draft(w.items[0], w.kiran).await;
        assert_eq!(
            w.call(Method::POST, &w.v("approve"), &w.riya_s, None).await,
            unprocessable("pending_comments")
        );
        w.send(&w.riya_s, &[]).await;
        assert_eq!(
            w.call(Method::POST, &w.v("approve"), &w.riya_s, None).await,
            (StatusCode::OK, json!({"milestone_done": true}))
        );
        let status: String = sqlx::query_scalar("select status from app.milestones where id = $1")
            .bind(w.ms.as_uuid())
            .fetch_one(&w.h.db.admin)
            .await
            .unwrap();
        assert_eq!(status, "done");
        let p = w.panel(&w.riya_s).await;
        assert_eq!(p["state"], "approved");
        assert_eq!(p["approved"]["on"], "2026-12-01");
        assert_eq!(
            w.call(Method::POST, &w.v("approve"), &w.riya_s, None).await,
            unprocessable("review_approved")
        );
    }

    #[sqlx::test(migrator = "db::MIGRATOR")]
    async fn round_keys_per_audience(pool: PgPool) {
        let w = w(pool).await;
        w.draft(w.items[0], w.kiran).await;
        w.send(&w.riya_s, &[]).await;
        w.logged(w.items[1]).await;
        let (status, body) = w.record(&w.lena_s, &[]).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let (_, client) = w.call(Method::GET, &w.rounds(), &w.riya_s, None).await;
        let mut k = Vec::new();
        keys(&client, &mut k);
        for banned in [
            "recorded_by",
            "version_number",
            "extra_request_id",
            "user_id",
            "sent_by_side",
        ] {
            assert!(
                !k.contains(&banned.to_string()),
                "client round has {banned}: {client}"
            );
        }
        assert!(!client.to_string().contains("Lena"), "{client}");
        assert_eq!(
            client[0]["sent_by"],
            json!({"side": "client", "name": "Riya"})
        );
        assert_eq!(client[1]["sent_by"], json!({"side": "studio"}));
        let (_, studio) = w.call(Method::GET, &w.rounds(), &w.lena_s, None).await;
        assert_eq!(studio[1]["sent_by_side"], "studio");
        assert_eq!(studio[1]["on_behalf"]["recorded_by"]["name"], "Lena");
        // The client panel has no studio fields; the studio panel no draft marks.
        let mut k = Vec::new();
        keys(&w.panel(&w.riya_s).await, &mut k);
        for banned in [
            "logged",
            "client_started",
            "may_record",
            "request_id",
            "checkable",
        ] {
            assert!(!k.contains(&banned.to_string()), "{banned}");
        }
        let mut k = Vec::new();
        keys(&w.panel(&w.lena_s).await, &mut k);
        for banned in ["drafts", "verdicts", "powers"] {
            assert!(!k.contains(&banned.to_string()), "{banned}");
        }
    }

    #[sqlx::test(migrator = "db::MIGRATOR")]
    async fn preview_cannot_send_approve_or_record(pool: PgPool) {
        let w = w(pool).await;
        w.draft(w.items[0], w.kiran).await;
        w.logged(w.items[1]).await;
        let audits = w
            .n("select count(*) from app.audit_events where action not like 'preview.%'")
            .await;
        for target in [w.riya, w.lena] {
            let res =
                w.h.call(
                    Method::POST,
                    &format!("/api/admin/preview/{target}"),
                    Some(&w.asha_s),
                    None,
                )
                .await;
            assert_eq!(res.status(), StatusCode::NO_CONTENT);
            let preview = cookie_value(&set_cookies(&res), "xp_session").unwrap();
            // A preview of the client never sees the draft batch.
            if target == w.riya {
                let p = w.panel(&preview).await;
                assert_eq!(p["drafts"], json!([]));
                assert_eq!(p["powers"]["send"], false);
            }
            let read_only = (StatusCode::FORBIDDEN, json!({"error": "preview_read_only"}));
            for (tail, body) in [
                ("send-feedback", json!({"drafts": [], "verdicts": []})),
                ("approve", json!({})),
                ("record-feedback", json!({"logged": [], "agreed": agreed()})),
                ("record-approval", json!({"agreed": agreed()})),
            ] {
                assert_eq!(
                    w.call(Method::POST, &w.v(tail), &preview, Some(body)).await,
                    read_only,
                    "{tail}"
                );
            }
        }
        assert_eq!(w.n("select count(*) from app.rounds").await, 0);
        assert_eq!(
            w.n("select count(*) from app.audit_events where action not like 'preview.%'")
                .await,
            audits
        );
    }

    #[sqlx::test(migrator = "db::MIGRATOR")]
    async fn record_feedback_and_approval_need_the_capability(pool: PgPool) {
        let w = w(pool).await;
        w.logged(w.items[0]).await;
        let custom =
            w.h.studio
                .role(
                    Side::Studio,
                    "Producer",
                    Some(domain::principal::ProjectScope::All),
                    &[
                        Cap::ProjectView,
                        Cap::VersionViewShared,
                        Cap::VersionViewInternal,
                    ],
                )
                .await
                .unwrap();
        let producer =
            w.h.studio
                .staff("Pat", "pat@xperie.nz", custom)
                .await
                .unwrap();
        let producer_s = w.h.session_for(producer).await;
        // Another project's id through the same route: the bytes every refusal must match.
        let other = format!(
            "/api/projects/{}/versions/{}/record-feedback",
            Uuid::now_v7(),
            w.v1
        );
        let baseline = w
            .call(
                Method::POST,
                &other,
                &w.lena_s,
                Some(json!({"agreed": agreed()})),
            )
            .await;
        assert_eq!(baseline.0, StatusCode::NOT_FOUND);
        for s in [&w.arun_s, &w.riya_s, &producer_s] {
            for tail in ["record-feedback", "record-approval"] {
                let got = w
                    .call(
                        Method::POST,
                        &w.v(tail),
                        s,
                        Some(json!({"logged": [], "agreed": agreed()})),
                    )
                    .await;
                assert_eq!(got, baseline, "{tail}");
            }
        }
        assert_eq!(w.n("select count(*) from app.on_behalf_records").await, 0);
    }

    #[sqlx::test(migrator = "db::MIGRATOR")]
    async fn client_round_history_says_on_your_behalf(pool: PgPool) {
        let w = w(pool).await;
        w.logged(w.items[0]).await;
        let (status, body) = w.record(&w.lena_s, &[]).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let (_, rounds) = w.call(Method::GET, &w.rounds(), &w.riya_s, None).await;
        assert_eq!(rounds[0]["sent_by"], json!({"side": "studio"}));
        assert_eq!(
            rounds[0]["on_behalf"],
            json!({"via": "call", "agreed_on": "2026-12-01", "note": "Agreed on the review call."})
        );
        let (_, history) = w
            .call(
                Method::GET,
                &format!("/api/projects/{}/history", w.p1),
                &w.riya_s,
                None,
            )
            .await;
        assert_eq!(history[0]["kind"], "feedback_sent");
        assert_eq!(history[0]["by"], json!({"side": "studio"}));
        assert_eq!(history[0]["on_behalf"]["via"], "call");
        assert_eq!(history[0]["facts"]["round"], 1);
        let mut k = Vec::new();
        keys(&rounds, &mut k);
        keys(&history, &mut k);
        assert!(!k.contains(&"recorded_by".to_string()));
        let text = format!("{rounds}{history}");
        assert!(
            !text.contains("Lena") && !text.contains(&w.lena.to_string()),
            "{text}"
        );
    }

    #[sqlx::test(migrator = "db::MIGRATOR")]
    async fn review_without_client_login_end_to_end(pool: PgPool) {
        let w = w(pool).await;
        sqlx::query("delete from app.project_members where role_id is not null")
            .execute(&w.h.db.admin)
            .await
            .unwrap();
        let p = w.panel(&w.lena_s).await;
        assert_eq!(
            (
                p["nobody_can_send"].clone(),
                p["nobody_can_approve"].clone()
            ),
            (json!(true), json!(true))
        );
        // Log, record the round.
        let logged = w.logged(w.items[0]).await;
        let (status, body) = w.record(&w.lena_s, &[]).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        // Address it in V2 and share.
        let v2 = w.v2().await;
        let (status, view) = w
            .call(Method::GET, &w.vv(v2, "addresses"), &w.lena_s, None)
            .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(view["editable"], true);
        assert_eq!(view["candidates"][0]["comment_id"], json!(logged));
        let (status, body) = w
            .call(
                Method::PUT,
                &w.vv(v2, &format!("addresses/{logged}")),
                &w.lena_s,
                None,
            )
            .await;
        assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
        let (status, body) = w.h.share(&w.vv(v2, "share"), &w.lena_s).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let (_, view) = w
            .call(Method::GET, &w.vv(v2, "addresses"), &w.lena_s, None)
            .await;
        assert_eq!(
            (view["editable"].clone(), view["reason"].clone()),
            (json!(false), json!("version_frozen"))
        );
        // Record the approval of V2.
        let (status, body) = w
            .call(
                Method::POST,
                &w.vv(v2, "record-approval"),
                &w.lena_s,
                Some(json!({"agreed": agreed()})),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["milestone_done"], true);
        assert_eq!(w.status_of(logged).await, "verified");
        assert_eq!(
            w.call(
                Method::POST,
                &w.vv(v2, "record-approval"),
                &w.lena_s,
                Some(json!({"agreed": agreed()})),
            )
            .await,
            unprocessable("review_approved")
        );
    }

    #[sqlx::test(migrator = "db::MIGRATOR")]
    async fn round_panel_powers_and_signals(pool: PgPool) {
        let w = w(pool).await;
        assert_eq!(
            w.panel(&w.riya_s).await["powers"],
            json!({"comment": true, "send": true, "approve": true, "request_extra": true})
        );
        let s = w.panel(&w.lena_s).await;
        assert_eq!(s["may_record"], true);
        assert_eq!(s["client_started"], false);
        assert_eq!(s["nobody_can_send"], false);
        assert_eq!(s["nobody_can_approve"], false);
        assert_eq!(w.panel(&w.arun_s).await["may_record"], false);
        // A draft is invisible to the studio, but it is the one bit of D24 (no count, no
        // content; app.client_review_started, migration 0023).
        w.draft(w.items[0], w.kiran).await;
        assert_eq!(w.panel(&w.lena_s).await["client_started"], true);
        w.send(&w.riya_s, &[]).await;
        assert_eq!(w.panel(&w.lena_s).await["client_started"], true);
        // Only client leads, and no feedback.send holder left at the client.
        sqlx::query("update app.projects set feedback_send_mode = 'client_lead_only'")
            .execute(&w.h.db.admin)
            .await
            .unwrap();
        sqlx::query("delete from app.project_members where role_id is not null and user_id <> $1")
            .bind(w.kiran.as_uuid())
            .execute(&w.h.db.admin)
            .await
            .unwrap();
        let s = w.panel(&w.lena_s).await;
        assert_eq!(
            (
                s["nobody_can_send"].clone(),
                s["nobody_can_approve"].clone()
            ),
            (json!(true), json!(true))
        );
    }

    /// D16: the client checks each change on the version that made it, so that version's
    /// comment list carries the earlier comments it addressed ("changed in Version 2"), and the
    /// round panel counts the ones still waiting ("8 of 9 changes made").
    #[sqlx::test(migrator = "db::MIGRATOR")]
    async fn next_version_lists_the_changes_it_made(pool: PgPool) {
        let w = w(pool).await;
        let done = w.draft(w.items[0], w.kiran).await;
        let waiting = w.draft(w.items[0], w.kiran).await;
        w.send(&w.riya_s, &[]).await;
        let v2 = w.v2().await;
        let tick = w.vv(v2, &format!("addresses/{done}"));
        assert_eq!(
            w.call(Method::PUT, &tick, &w.lena_s, None).await.0,
            StatusCode::NO_CONTENT
        );
        assert_eq!(
            w.h.share(&w.vv(v2, "share"), &w.lena_s).await.0,
            StatusCode::OK
        );
        let (status, list) = w
            .call(Method::GET, &w.vv(v2, "comments"), &w.riya_s, None)
            .await;
        assert_eq!(status, StatusCode::OK, "{list}");
        let rows = list["comments"].as_array().unwrap();
        assert_eq!(rows.len(), 1, "only the addressed one: {list}");
        assert_eq!(rows[0]["id"], json!(done));
        assert_eq!(rows[0]["status"], json!("changed"));
        assert_eq!(rows[0]["addressed_in_client_number"], json!(2));
        let panel = w.panel_of(&w.riya_s, v2).await;
        assert_eq!(panel["addressed_total"], json!(1));
        assert_eq!(panel["carried_open"], json!(1), "{waiting} is still open");
        // The other version's list is unchanged: both comments sit on V1.
        let (_, first) = w
            .call(Method::GET, &w.vv(w.v1, "comments"), &w.riya_s, None)
            .await;
        assert_eq!(first["comments"].as_array().unwrap().len(), 2);
    }

    /// An item approved on one version stays approved on the next: the panel names it, so
    /// the send and record dialogs offer no approve box for it (spec section 5).
    #[sqlx::test(migrator = "db::MIGRATOR")]
    async fn panel_names_carried_over_approved_items(pool: PgPool) {
        let w = w(pool).await;
        let _ = w.draft(w.items[1], w.kiran).await;
        assert_eq!(w.panel(&w.riya_s).await["approved_items"], json!([]));
        let (status, sent) = w.send(&w.riya_s, &[w.items[0]]).await;
        assert_eq!(status, StatusCode::OK, "{sent}");
        assert_eq!(
            w.panel(&w.riya_s).await["approved_items"],
            json!([w.items[0]])
        );
        assert_eq!(
            w.panel(&w.lena_s).await["approved_items"],
            json!([w.items[0]])
        );
        let v2 = w.v2().await;
        let carried: Uuid = sqlx::query_scalar(
            "select id from app.version_items where version_id = $1 and slot_id = $2",
        )
        .bind(v2)
        .bind(w.slots[0])
        .fetch_one(&w.h.db.admin)
        .await
        .unwrap();
        assert_eq!(
            w.panel_of(&w.lena_s, v2).await["approved_items"],
            json!([carried])
        );
    }

    #[sqlx::test(migrator = "db::MIGRATOR")]
    async fn verdict_and_reopen_on_addressed_only(pool: PgPool) {
        let w = w(pool).await;
        let open = w.draft(w.items[0], w.kiran).await;
        w.send(&w.riya_s, &[]).await;
        let verdict_uri = format!("/api/projects/{}/comments/{open}/verdict", w.p1);
        assert_eq!(
            w.call(
                Method::PUT,
                &verdict_uri,
                &w.riya_s,
                Some(json!({"verified": true}))
            )
            .await,
            unprocessable("not_addressed")
        );
        // V2 addresses it. An artist without the comment assigned may not tick it.
        let v2 = w.v2().await;
        let tick = w.vv(v2, &format!("addresses/{open}"));
        assert_eq!(
            w.call(Method::PUT, &tick, &w.arun_s, None).await.0,
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            w.call(Method::PUT, &tick, &w.lena_s, None).await.0,
            StatusCode::NO_CONTENT
        );
        assert_eq!(
            w.h.share(&w.vv(v2, "share"), &w.lena_s).await.0,
            StatusCode::OK
        );
        assert_eq!(
            w.call(
                Method::PUT,
                &verdict_uri,
                &w.kiran_s,
                Some(json!({"verified": true}))
            )
            .await
            .0,
            StatusCode::NO_CONTENT
        );
        // The studio cannot give verdicts.
        assert_eq!(
            w.call(
                Method::PUT,
                &verdict_uri,
                &w.lena_s,
                Some(json!({"verified": true}))
            )
            .await
            .0,
            StatusCode::NOT_FOUND
        );
        assert_eq!(w.panel_of(&w.riya_s, v2).await["verdicts"], json!([open]));
        // "Still needs work": a draft on the same slot of V2.
        let item_of = |slot: Uuid| {
            let w = &w;
            async move {
                sqlx::query_scalar::<_, Uuid>(
                    "select id from app.version_items where version_id = $1 and slot_id = $2",
                )
                .bind(v2)
                .bind(slot)
                .fetch_one(&w.h.db.admin)
                .await
                .unwrap()
            }
        };
        let (same, other) = (item_of(w.slots[0]).await, item_of(w.slots[1]).await);
        let reopen = format!("/api/projects/{}/comments/{open}/reopen", w.p1);
        let (status, body) = w
            .call(
                Method::POST,
                &reopen,
                &w.kiran_s,
                Some(json!({
                    "item_id": same, "body": "Still too light",
                    "anchor": {"kind": "point", "x": 0.4, "y": 0.5},
                })),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
        assert_eq!(
            w.call(
                Method::POST,
                &reopen,
                &w.kiran_s,
                Some(json!({"item_id": other, "body": "x", "anchor": {"kind": "whole"}})),
            )
            .await,
            unprocessable("item_not_in_version")
        );
        assert_eq!(
            w.call(
                Method::POST,
                &reopen,
                &w.kiran_s,
                Some(json!({
                    "item_id": same, "body": "x",
                    "anchor": {"kind": "rect", "x": 0.9, "y": 0.9, "w": 0.5, "h": 0.5},
                })),
            )
            .await,
            unprocessable("bad_anchor")
        );
        // The reopen cleared the "looks good" check; sending reopens the original.
        assert_eq!(w.panel_of(&w.riya_s, v2).await["verdicts"], json!([]));
        let (status, sent) = w.send_on(&w.riya_s, v2, &[]).await;
        assert_eq!(status, StatusCode::OK, "{sent}");
        assert_eq!(w.status_of(open).await, "reopened");
    }

    #[sqlx::test(migrator = "db::MIGRATOR")]
    async fn not_counted_route(pool: PgPool) {
        let w = w(pool).await;
        w.draft(w.items[0], w.kiran).await;
        let (_, sent) = w.send(&w.riya_s, &[]).await;
        let uri = format!(
            "/api/projects/{}/rounds/{}/not-counted",
            w.p1,
            sent["round_id"].as_str().unwrap()
        );
        assert_eq!(
            w.call(Method::POST, &uri, &w.arun_s, Some(json!({"reason": "x"})))
                .await
                .0,
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            w.call(
                Method::POST,
                &uri,
                &w.lena_s,
                Some(json!({"reason": "Tiny"}))
            )
            .await
            .0,
            StatusCode::NO_CONTENT
        );
        assert_eq!(
            w.call(
                Method::POST,
                &uri,
                &w.lena_s,
                Some(json!({"reason": "Tiny"}))
            )
            .await,
            unprocessable("already_not_counted")
        );
        assert_eq!(w.panel(&w.riya_s).await["round_next"]["number"], 1);
    }

    /// S-2 (fix round A): the reason a Lead gives for "not counted" is internal; the client's
    /// round carries a reason only for a declined extra round (the decline note it was told).
    #[sqlx::test(migrator = "db::MIGRATOR")]
    async fn client_rounds_carry_only_the_decline_reason(pool: PgPool) {
        let w = w(pool).await;
        w.draft(w.items[0], w.kiran).await;
        let (status, body) = w.send(&w.riya_s, &[]).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let (_, rounds) = w.call(Method::GET, &w.rounds(), &w.lena_s, None).await;
        let rid = rounds[0]["id"].as_str().unwrap().to_string();
        let (status, _) = w
            .call(
                Method::POST,
                &format!("/api/projects/{}/rounds/{rid}/not-counted", w.p1),
                &w.lena_s,
                Some(json!({"reason": "Our mistake, internal note"})),
            )
            .await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        let (_, studio) = w.call(Method::GET, &w.rounds(), &w.lena_s, None).await;
        assert_eq!(
            studio[0]["not_counted_reason"],
            "Our mistake, internal note"
        );
        let (_, client) = w.call(Method::GET, &w.rounds(), &w.riya_s, None).await;
        assert_eq!(client[0]["counted"], false);
        assert!(client[0].get("not_counted_reason").is_none(), "{client}");
        assert!(!client.to_string().contains("internal note"));
    }

    /// C-5 (fix round A): a send that would complete the review while sending comments is
    /// refused with its own code.
    #[sqlx::test(migrator = "db::MIGRATOR")]
    async fn send_completing_with_comments_is_422(pool: PgPool) {
        let w = w(pool).await;
        w.draft(w.items[0], w.kiran).await;
        assert_eq!(
            w.send(&w.riya_s, &w.items).await,
            unprocessable("send_comments_first")
        );
    }

    /// P-2 (fix round A): the studio records an answer of item approvals only (no logged
    /// comment): 200 without a round.
    #[sqlx::test(migrator = "db::MIGRATOR")]
    async fn record_feedback_without_comments_records_the_answer(pool: PgPool) {
        let w = w(pool).await;
        let (status, body) = w.record(&w.lena_s, &[w.items[0]]).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert!(body.get("round_id").is_none(), "{body}");
        assert_eq!(w.n("select count(*) from app.approvals").await, 1);
        assert_eq!(
            w.record(&w.lena_s, &[]).await,
            unprocessable("nothing_to_record")
        );
    }
}

#[cfg(feature = "test-endpoints")]
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn fixture_states_round_family_read_back(pool: sqlx::PgPool) {
    use axum::http::StatusCode;
    use serde_json::json;

    use crate::common::*;
    use f4_support::*;

    let url = owner_url(&pool).await;
    let h = harness_with(pool.clone(), |c| c.migrator_database_url = url).await;
    let count = |sql: &'static str, id: serde_json::Value| {
        let pool = pool.clone();
        async move {
            let id: uuid::Uuid = serde_json::from_value(id).unwrap();
            sqlx::query_scalar::<_, i64>(sql)
                .bind(id)
                .fetch_one(&pool)
                .await
                .unwrap()
        }
    };
    let (status, body) =
        review_fixture(&h, json!({"state": "sent", "kind": "image", "items": 2})).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["comment_ids"].as_array().unwrap().len(), 3);
    assert_eq!(
        count(
            "select count(*) from app.comments where round_id = $1 and status = 'open'",
            body["round_id"].clone()
        )
        .await,
        3
    );
    let (status, body) = review_fixture(
        &h,
        json!({"state": "addressed", "kind": "image", "items": 3}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        count(
            "select count(*) from app.comments where addressed_in_version_id = $1 \
             and status = 'addressed'",
            body["next_version_id"].clone()
        )
        .await,
        8
    );
    let (status, body) = review_fixture(&h, json!({"state": "approved", "kind": "image"})).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["milestone_done"], true);
    let (status, body) = review_fixture(
        &h,
        json!({"state": "approved", "kind": "image", "no_client_login": true}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, body) =
        review_fixture(&h, json!({"state": "extra_pending", "kind": "image"})).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        count(
            "select count(*) from app.approval_requests where id = $1 and status = 'pending'",
            body["request_id"].clone()
        )
        .await,
        1
    );
    let (status, body) = review_fixture(
        &h,
        json!({"state": "recorded", "kind": "image", "no_client_login": true}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        count(
            "select count(*) from app.rounds where id = $1 and on_behalf_id is not null",
            body["round_id"].clone()
        )
        .await,
        1
    );
}
