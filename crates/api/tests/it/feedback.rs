//! Plan 4 Slice E (E2): the studio feedback board, assignment, status actions and the My work
//! feed. `cargo test -p api --test it feedback::` (the fixture state needs
//! `--features test-endpoints`).

use axum::http::{Method, StatusCode};
use db::testing::{MemberStatus, NewComment, NewFile, NewVersion};
use domain::capability::Cap;
use domain::ids::{ProjectId, UserId};
use domain::planning::MilestoneKind;
use domain::principal::{ProjectScope, Side};
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

use crate::common::*;

struct W {
    h: Harness,
    p1: ProjectId,
    version: Uuid,
    item: Uuid,
    file: Uuid,
    round: Uuid,
    lena: UserId,
    arun: UserId,
    bea: UserId,
    riya: UserId,
    coord: UserId,
    lena_s: String,
    arun_s: String,
    bea_s: String,
    riya_s: String,
    coord_s: String,
    admin_s: String,
}

fn d(day: u32) -> chrono::NaiveDate {
    chrono::NaiveDate::from_ymd_opt(2026, 12, day).unwrap()
}

async fn w(pool: PgPool) -> W {
    let h = harness(pool).await;
    let s = &h.studio;
    let admin = h.admin_user().await;
    let lena = s
        .staff("Lena", "lena@xperie.nz", h.roles.lead)
        .await
        .unwrap();
    let arun = s
        .staff("Arun", "arun@xperie.nz", h.roles.artist)
        .await
        .unwrap();
    let bea = s
        .staff("Bea", "bea@xperie.nz", h.roles.artist)
        .await
        .unwrap();
    // A coordinator who may assign but may not see artist names.
    let coord_role = s
        .role(
            Side::Studio,
            "Coordinator",
            Some(ProjectScope::All),
            &[
                Cap::ProjectView,
                Cap::VersionViewInternal,
                Cap::CommentAssign,
            ],
        )
        .await
        .unwrap();
    let coord = s.staff("Cora", "cora@xperie.nz", coord_role).await.unwrap();
    let co = s.client_company("Kestrel").await.unwrap();
    let riya = s.client(co, "Riya", "riya@kestrel.com").await.unwrap();
    let p1 = s.project(co, "KES-1", "Alpha").await.unwrap();
    for u in [lena, arun, bea] {
        s.assign(p1, u).await.unwrap();
    }
    s.member(p1, riya, Some(h.roles.client_lead), MemberStatus::Active)
        .await
        .unwrap();
    let ms = s
        .milestone(p1, 1, "Layout review", MilestoneKind::Review, d(1), d(9))
        .await
        .unwrap();
    let slot = s.slot(ms, 0, "Hero 16:9", lena).await.unwrap();
    let file = s
        .file(NewFile {
            media_kind: "image",
            source_format: "png",
            content_type: "image/png",
            ..NewFile::ready(p1, "review", "a.png", lena)
        })
        .await
        .unwrap();
    let version = s
        .version(NewVersion {
            shared_as: Some(1),
            items: &[(slot, file)],
            ..NewVersion::internal(ms, 1, lena)
        })
        .await
        .unwrap();
    let item: Uuid = sqlx::query_scalar("select id from app.version_items where version_id = $1")
        .bind(version)
        .fetch_one(&h.db.admin)
        .await
        .unwrap();
    let round = s.round(version, 1, riya, false, None).await.unwrap();
    W {
        lena_s: h.session_for(lena).await,
        arun_s: h.session_for(arun).await,
        bea_s: h.session_for(bea).await,
        riya_s: h.session_for(riya).await,
        coord_s: h.session_for(coord).await,
        admin_s: h.session_for(admin).await,
        h,
        p1,
        version,
        item,
        file,
        round,
        lena,
        arun,
        bea,
        riya,
        coord,
    }
}

impl W {
    async fn call(
        &self,
        m: Method,
        uri: &str,
        s: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let res = self.h.call(m, uri, Some(s), body).await;
        (res.status(), body_json(res).await)
    }

    fn board(&self) -> String {
        format!("/api/projects/{}/feedback", self.p1)
    }

    async fn sent(&self, number: i32) -> Uuid {
        self.h
            .studio
            .comment(NewComment::sent(self.item, self.riya, self.round, number))
            .await
            .unwrap()
    }

    async fn assign(&self, s: &str, c: Uuid, to: Option<UserId>) -> (StatusCode, Value) {
        self.call(
            Method::PUT,
            &format!("/api/projects/{}/comments/{c}/assignee", self.p1),
            s,
            Some(json!({ "user_id": to })),
        )
        .await
    }

    async fn status(&self, s: &str, c: Uuid, body: Value) -> (StatusCode, Value) {
        self.call(
            Method::POST,
            &format!("/api/projects/{}/comments/{c}/status", self.p1),
            s,
            Some(body),
        )
        .await
    }

    async fn extra_pending(&self) {
        sqlx::query("update app.rounds set extra = true where id = $1")
            .bind(self.round)
            .execute(&self.h.db.admin)
            .await
            .unwrap();
        self.h
            .studio
            .extra_request(self.round, self.riya)
            .await
            .unwrap();
    }

    async fn preview(&self, target: UserId) -> String {
        let res = self
            .h
            .send(
                axum::http::Request::builder()
                    .method(Method::POST)
                    .uri(format!("/api/admin/preview/{target}"))
                    .header(
                        axum::http::header::COOKIE,
                        format!("xp_session={}", self.admin_s),
                    )
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await;
        assert_eq!(res.status(), StatusCode::NO_CONTENT);
        let cookies = set_cookies(&res);
        format!(
            "xp_session={}; xp_session_admin={}",
            cookie_value(&cookies, "xp_session").unwrap(),
            cookie_value(&cookies, "xp_session_admin").unwrap()
        )
    }
}

fn ids(list: &Value) -> Vec<String> {
    list["comments"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["id"].as_str().unwrap().to_string())
        .collect()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn board_is_studio_only_and_has_no_drafts(pool: PgPool) {
    let w = w(pool).await;
    let a = w.sent(1).await;
    // A draft never reaches the studio.
    let draft =
        w.h.studio
            .comment(NewComment::draft(w.item, w.riya))
            .await
            .unwrap();
    let (status, body) = w.call(Method::GET, &w.board(), &w.lena_s, None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let got = ids(&body);
    assert!(got.contains(&a.to_string()) && !got.contains(&draft.to_string()));
    assert!(body["rounds"].as_array().unwrap().len() == 1, "{body}");
    assert!(body["requests"].as_array().unwrap().is_empty(), "{body}");
    // A client and a preview of a client get the same 404 as an unknown project.
    let (cs, cb) = w.call(Method::GET, &w.board(), &w.riya_s, None).await;
    let unknown = format!("/api/projects/{}/feedback", Uuid::now_v7());
    let (us, ub) = w.call(Method::GET, &unknown, &w.lena_s, None).await;
    assert_eq!((cs, &cb), (StatusCode::NOT_FOUND, &ub));
    assert_eq!(us, StatusCode::NOT_FOUND);
    let cookie = w.preview(w.riya).await;
    let res = w.h.get(&w.board(), Some(&cookie)).await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
    assert_eq!(body_json(res).await, ub);
    // Filters.
    w.sent(2).await;
    w.assign(&w.lena_s, a, Some(w.arun)).await;
    let (_, mine) = w
        .call(
            Method::GET,
            &format!("{}?assignee={}", w.board(), w.arun),
            &w.lena_s,
            None,
        )
        .await;
    assert_eq!(ids(&mine), vec![a.to_string()]);
    let (_, by_status) = w
        .call(
            Method::GET,
            &format!("{}?status=in_progress", w.board()),
            &w.lena_s,
            None,
        )
        .await;
    assert!(ids(&by_status).is_empty());
    let (bad, _) = w
        .call(
            Method::GET,
            &format!("{}?status=nonsense", w.board()),
            &w.lena_s,
            None,
        )
        .await;
    assert_eq!(bad, StatusCode::BAD_REQUEST);
    // The board lists an open extra-round request next to the rounds.
    w.extra_pending().await;
    let (_, body) = w.call(Method::GET, &w.board(), &w.lena_s, None).await;
    let reqs = body["requests"].as_array().unwrap();
    assert_eq!(reqs.len(), 1, "{body}");
    assert_eq!(reqs[0]["kind"], "extra_round");
    assert!(
        reqs[0]["label"]
            .as_str()
            .unwrap()
            .starts_with("Extra round 1")
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn assign_names_need_capability(pool: PgPool) {
    let w = w(pool).await;
    let c = w.sent(1).await;
    let list = format!("/api/projects/{}/assignable", w.p1);
    // The Lead sees names.
    let (status, body) = w.call(Method::GET, &list, &w.lena_s, None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let names: Vec<&str> = body
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["name"].as_str().unwrap())
        .collect();
    assert!(names.contains(&"Arun") && names.contains(&"Bea"), "{body}");
    // The coordinator may assign but may not read names: the list is refused (404) ...
    let (status, _) = w.call(Method::GET, &list, &w.coord_s, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    // ... yet assigning by id works and the board answers "Studio" with no id.
    let (status, body) = w.assign(&w.coord_s, c, Some(w.arun)).await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
    let (_, board) = w.call(Method::GET, &w.board(), &w.coord_s, None).await;
    let row = &board["comments"][0];
    assert_eq!(row["assignee"]["name"], "Studio", "{board}");
    assert!(row["assignee"].get("user_id").is_none(), "{board}");
    let (_, board) = w.call(Method::GET, &w.board(), &w.lena_s, None).await;
    assert_eq!(board["comments"][0]["assignee"]["name"], "Arun");
    // Not on the project: refused with a code.
    let outsider =
        w.h.studio
            .staff("Omar", "omar@xperie.nz", w.h.roles.artist)
            .await
            .unwrap();
    let (status, body) = w.assign(&w.lena_s, c, Some(outsider)).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body, json!({"error": "not_on_project"}));
    // Unassign.
    let (status, _) = w.assign(&w.lena_s, c, None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let _ = w.coord;
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn resolve_own_only_for_assignee(pool: PgPool) {
    let w = w(pool).await;
    let c = w.sent(1).await;
    w.assign(&w.lena_s, c, Some(w.arun)).await;
    // An artist cannot assign.
    let (status, _) = w.assign(&w.arun_s, c, Some(w.arun)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    // Bea holds resolve_own but is not the assignee: the uniform 404.
    let (status, body) = w.status(&w.bea_s, c, json!({"action": "start"})).await;
    assert_eq!(
        (status, body),
        (StatusCode::NOT_FOUND, json!({"error": "not_found"}))
    );
    // Arun is.
    let (status, body) = w.status(&w.arun_s, c, json!({"action": "start"})).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["status"], "in_progress");
    // Not changing needs a reason; the Lead (resolve_any) may act on any comment.
    let (status, body) = w
        .status(&w.arun_s, c, json!({"action": "not_changing"}))
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body, json!({"error": "reason_required"}));
    let (status, body) = w
        .status(
            &w.lena_s,
            c,
            json!({"action": "not_changing", "reason": "Brand rule"}),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (_, board) = w.call(Method::GET, &w.board(), &w.lena_s, None).await;
    assert_eq!(board["comments"][0]["not_changing_reason"], "Brand rule");
    // Anything but the four actions is a 400.
    let (status, _) = w.status(&w.lena_s, c, json!({"action": "explode"})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    // A client cannot.
    let (status, _) = w.status(&w.riya_s, c, json!({"action": "start"})).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn status_refused_while_extra_pending(pool: PgPool) {
    let w = w(pool).await;
    let c = w.sent(1).await;
    w.extra_pending().await;
    let (status, body) = w.status(&w.lena_s, c, json!({"action": "start"})).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body, json!({"error": "extra_round_pending"}));
    let (status, body) = w.assign(&w.lena_s, c, Some(w.arun)).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body, json!({"error": "extra_round_pending"}));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn me_fixes_lists_deep_links(pool: PgPool) {
    let w = w(pool).await;
    let (c1, c2) = (w.sent(1).await, w.sent(2).await);
    w.assign(&w.lena_s, c1, Some(w.arun)).await;
    w.assign(&w.lena_s, c2, Some(w.bea)).await;
    let (status, body) = w.call(Method::GET, "/api/me/fixes", &w.arun_s, None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let rows = body.as_array().unwrap();
    assert_eq!(rows.len(), 1, "{body}");
    assert_eq!(rows[0]["comment_id"], c1.to_string());
    assert_eq!(rows[0]["number"], 1);
    assert_eq!(rows[0]["status"], "open");
    assert_eq!(rows[0]["project_name"], "Alpha");
    assert_eq!(
        rows[0]["link"],
        format!(
            "/projects/{}/versions/{}?item={}&comment={c1}",
            w.p1, w.version, w.file
        )
    );
    // The Lead holds no assignment: an empty feed. A client is refused.
    let (_, lead) = w.call(Method::GET, "/api/me/fixes", &w.lena_s, None).await;
    assert_eq!(lead, json!([]));
    let (status, _) = w.call(Method::GET, "/api/me/fixes", &w.riya_s, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let _ = w.lena;
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn preview_cannot_assign_or_change_status(pool: PgPool) {
    let w = w(pool).await;
    let c = w.sent(1).await;
    for target in [w.lena, w.riya] {
        let cookie = w.preview(target).await;
        for (m, uri, body) in [
            (
                Method::PUT,
                format!("/api/projects/{}/comments/{c}/assignee", w.p1),
                json!({"user_id": w.arun}),
            ),
            (
                Method::POST,
                format!("/api/projects/{}/comments/{c}/status", w.p1),
                json!({"action": "start"}),
            ),
        ] {
            let req = axum::http::Request::builder()
                .method(m)
                .uri(uri)
                .header(axum::http::header::COOKIE, &cookie)
                .header(axum::http::header::CONTENT_TYPE, "application/json")
                .body(axum::body::Body::from(body.to_string()))
                .unwrap();
            let res = w.h.send(req).await;
            assert_eq!(res.status(), StatusCode::FORBIDDEN);
            assert_eq!(body_json(res).await, json!({"error": "preview_read_only"}));
        }
    }
    let n: i64 = sqlx::query_scalar("select count(*) from app.comment_assignments")
        .fetch_one(&w.h.db.admin)
        .await
        .unwrap();
    assert_eq!(n, 0);
}

#[cfg(feature = "test-endpoints")]
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn fixture_state_assigned_reads_back(pool: PgPool) {
    use crate::rounds::f4_support::*;

    let url = owner_url(&pool).await;
    let h = harness_with(pool.clone(), |c| c.migrator_database_url = url).await;
    let (status, body) = review_fixture(
        &h,
        json!({"state": "assigned", "kind": "image", "items": 2}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let ids = body["comment_ids"].as_array().unwrap();
    assert_eq!(ids.len(), 4);
    let artists: Vec<Uuid> = body["artists"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| serde_json::from_value(a["user_id"].clone()).unwrap())
        .collect();
    let rows: Vec<(Uuid, i64)> = sqlx::query_as(
        "select assignee_id, count(*) from app.comment_assignments \
         where project_id = $1 group by 1 order by 1",
    )
    .bind(serde_json::from_value::<Uuid>(body["project_id"].clone()).unwrap())
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(rows.len(), 2, "two artists hold the comments: {rows:?}");
    for (a, _) in &rows {
        assert!(artists.contains(a));
    }
    assert_eq!(rows.iter().map(|r| r.1).sum::<i64>(), 4);
}

/// FUZZ-13: the assignee route names `user_id`; `{}` or a misspelt field must not take the
/// comment back, `null` does.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn assignee_needs_the_field(pool: PgPool) {
    let w = w(pool).await;
    let c = w.sent(1).await;
    let (st, _) = w.assign(&w.lena_s, c, Some(w.arun)).await;
    assert_eq!(st, StatusCode::NO_CONTENT);
    for body in [json!({}), json!({"usr_id": null})] {
        let (st, _) = w
            .call(
                Method::PUT,
                &format!("/api/projects/{}/comments/{c}/assignee", w.p1),
                &w.lena_s,
                Some(body.clone()),
            )
            .await;
        assert_eq!(st, StatusCode::BAD_REQUEST, "{body}");
        let n: i64 = sqlx::query_scalar(
            "select count(*) from app.comment_assignments where comment_id = $1",
        )
        .bind(c)
        .fetch_one(&w.h.db.admin)
        .await
        .unwrap();
        assert_eq!(n, 1, "{body}");
    }
    let (st, _) = w.assign(&w.lena_s, c, None).await;
    assert_eq!(st, StatusCode::NO_CONTENT);
}
