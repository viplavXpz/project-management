//! Plan 4 Slice A2: the comment routes (client drafts, studio comments, logged client feedback,
//! conflict flags, polling) through the real `xp_app` pool and a `MemoryStore`.

use axum::body::Body;
use axum::http::{Method, Request, Response, StatusCode, header};
use chrono::Duration;
use db::testing::{MemberStatus, NewFile, NewVersion};
use domain::ids::{ProjectId, UserId};
use domain::planning::MilestoneKind;
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

use crate::common::*;

fn d(month: u32, day: u32) -> chrono::NaiveDate {
    chrono::NaiveDate::from_ymd_opt(2026, month, day).unwrap()
}

struct World {
    h: Harness,
    admin: String,
    lead: String,
    lead_id: UserId,
    artist: String,
    riya: String,
    riya_id: UserId,
    ravi: String,
    omar: String,
    p1: ProjectId,
    p2: ProjectId,
    /// Older shared version of the review milestone.
    v1: Uuid,
    v1_item: Uuid,
    /// The current review version: a 25 fps, 100-frame video and a still.
    v2: Uuid,
    video: Uuid,
    image: Uuid,
    /// An internal version on the same milestone.
    v3: Uuid,
    v3_item: Uuid,
    /// A sent comment on P2.
    p2_comment: Uuid,
}

async fn video_file(h: &Harness, p: ProjectId, name: &str, by: UserId) -> Uuid {
    let id = h
        .studio
        .file(NewFile::ready(p, "review", name, by))
        .await
        .unwrap();
    sqlx::query("update app.files set fps_num = 25, fps_den = 1, frame_count = 100 where id = $1")
        .bind(id)
        .execute(&h.db.admin)
        .await
        .unwrap();
    id
}

async fn first_item(h: &Harness, version: Uuid) -> Vec<Uuid> {
    sqlx::query_scalar("select id from app.version_items where version_id = $1 order by position")
        .bind(version)
        .fetch_all(&h.db.admin)
        .await
        .unwrap()
}

async fn world(pool: PgPool) -> World {
    let h = harness(pool).await;
    let s = h.studio.clone();
    let admin_id = h.admin_user().await;
    let lead_id = s
        .staff("Lena Lead", "lena@xperie.nz", h.roles.lead)
        .await
        .unwrap();
    let artist_id = s
        .staff("Arjun Artist", "arjun@xperie.nz", h.roles.artist)
        .await
        .unwrap();
    let kestrel = s.client_company("Kestrel").await.unwrap();
    let falcon = s.client_company("Falcon").await.unwrap();
    let riya_id = s.client(kestrel, "Riya", "riya@kestrel.com").await.unwrap();
    let ravi_id = s.client(kestrel, "Ravi", "ravi@kestrel.com").await.unwrap();
    let omar_id = s.client(falcon, "Omar", "omar@falcon.com").await.unwrap();
    let p1 = s.project(kestrel, "KES-1", "Alpha").await.unwrap();
    let p2 = s.project(falcon, "FAL-1", "Beta").await.unwrap();
    for u in [lead_id, artist_id] {
        s.assign(p1, u).await.unwrap();
        s.assign(p2, u).await.unwrap();
    }
    s.member(p1, riya_id, Some(h.roles.client_lead), MemberStatus::Active)
        .await
        .unwrap();
    s.member(
        p1,
        ravi_id,
        Some(h.roles.client_reviewer),
        MemberStatus::Active,
    )
    .await
    .unwrap();
    s.member(p2, omar_id, Some(h.roles.client_lead), MemberStatus::Active)
        .await
        .unwrap();
    let m1 = s
        .milestone(
            p1,
            1,
            "Layout review",
            MilestoneKind::Review,
            d(12, 1),
            d(12, 5),
        )
        .await
        .unwrap();
    let vslot = s.slot(m1, 0, "Hero", lead_id).await.unwrap();
    let islot = s.slot(m1, 1, "Still", lead_id).await.unwrap();
    let f1 = video_file(&h, p1, "v1.mp4", lead_id).await;
    let f2 = video_file(&h, p1, "v2.mp4", lead_id).await;
    let f3 = video_file(&h, p1, "v3.mp4", lead_id).await;
    let mut img = NewFile::ready(p1, "review", "still.png", lead_id);
    img.media_kind = "image";
    img.source_format = "png";
    let still = s.file(img).await.unwrap();
    let v1 = s
        .version(NewVersion {
            shared_as: Some(1),
            items: &[(vslot, f1)],
            ..NewVersion::internal(m1, 1, lead_id)
        })
        .await
        .unwrap();
    let v2 = s
        .version(NewVersion {
            shared_as: Some(2),
            items: &[(vslot, f2), (islot, still)],
            ..NewVersion::internal(m1, 2, lead_id)
        })
        .await
        .unwrap();
    let v3 = s
        .version(NewVersion {
            items: &[(vslot, f3)],
            ..NewVersion::internal(m1, 3, lead_id)
        })
        .await
        .unwrap();
    // P2: a shared version with one sent comment.
    let m2 = s
        .milestone(p2, 1, "Review", MilestoneKind::Review, d(12, 1), d(12, 5))
        .await
        .unwrap();
    let slot2 = s.slot(m2, 0, "Hero", lead_id).await.unwrap();
    let g = video_file(&h, p2, "b.mp4", lead_id).await;
    let w1 = s
        .version(NewVersion {
            shared_as: Some(1),
            items: &[(slot2, g)],
            ..NewVersion::internal(m2, 1, lead_id)
        })
        .await
        .unwrap();
    let round = s.round(w1, 1, omar_id, false, None).await.unwrap();
    let p2_item = first_item(&h, w1).await[0];
    let p2_comment = s
        .comment(db::testing::NewComment::sent(p2_item, omar_id, round, 1))
        .await
        .unwrap();
    let v1_item = first_item(&h, v1).await[0];
    let v2_items = first_item(&h, v2).await;
    let v3_item = first_item(&h, v3).await[0];
    World {
        admin: h.session_for(admin_id).await,
        lead: h.session_for(lead_id).await,
        lead_id,
        artist: h.session_for(artist_id).await,
        riya: h.session_for(riya_id).await,
        riya_id,
        ravi: h.session_for(ravi_id).await,
        omar: h.session_for(omar_id).await,
        h,
        p1,
        p2,
        v1,
        v1_item,
        v2,
        video: v2_items[0],
        image: v2_items[1],
        v3,
        v3_item,
        p2_comment,
    }
}

impl World {
    async fn call(
        &self,
        m: Method,
        uri: &str,
        who: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let res = self.h.call(m, uri, Some(who), body).await;
        let status = res.status();
        (status, body_json(res).await)
    }

    async fn raw(&self, m: Method, uri: &str, cookie: &str, body: Option<Value>) -> Response<Body> {
        let mut req = Request::builder()
            .method(m)
            .uri(uri)
            .header(header::COOKIE, cookie);
        let body = match body {
            Some(b) => {
                req = req.header(header::CONTENT_TYPE, "application/json");
                Body::from(b.to_string())
            }
            None => Body::empty(),
        };
        self.h.send(req.body(body).unwrap()).await
    }

    fn comments_uri(&self, version: Uuid) -> String {
        format!("/api/projects/{}/versions/{version}/comments", self.p1)
    }

    async fn draft(&self, who: &str, item: Uuid, body: &str, anchor: Value) -> Uuid {
        let (status, res) = self
            .call(
                Method::POST,
                &self.comments_uri(self.v2),
                who,
                Some(json!({"item_id": item, "body": body, "anchor": anchor})),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "{res}");
        serde_json::from_value(res["id"].clone()).unwrap()
    }

    async fn list(&self, who: &str, version: Uuid, since: Option<&str>) -> Value {
        let uri = match since {
            Some(s) => format!("{}?since={s}", self.comments_uri(version)),
            None => self.comments_uri(version),
        };
        let res = self.h.call(Method::GET, &uri, Some(who), None).await;
        assert_eq!(res.status(), StatusCode::OK);
        assert_eq!(
            res.headers().get(header::CACHE_CONTROL).unwrap(),
            "no-store"
        );
        body_json(res).await
    }

    /// The cookie header of an Admin previewing `target`.
    async fn preview(&self, target: UserId) -> String {
        let res = self
            .raw(
                Method::POST,
                &format!("/api/admin/preview/{target}"),
                &format!("xp_session={}", self.admin),
                None,
            )
            .await;
        assert_eq!(res.status(), StatusCode::NO_CONTENT, "preview must start");
        let cookies = set_cookies(&res);
        let token = cookie_value(&cookies, "xp_session").unwrap();
        let admin = cookie_value(&cookies, "xp_session_admin").unwrap();
        format!("xp_session={token}; xp_session_admin={admin}")
    }
}

fn ids(list: &Value) -> Vec<Uuid> {
    list["comments"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| serde_json::from_value(c["id"].clone()).unwrap())
        .collect()
}

async fn raw_bytes(res: Response<Body>) -> (StatusCode, Vec<u8>) {
    let status = res.status();
    (
        status,
        res.into_body().collect().await.unwrap().to_bytes().to_vec(),
    )
}

/// Every key anywhere in `v`.
fn keys(v: &Value, out: &mut Vec<String>) {
    match v {
        Value::Object(m) => {
            for (k, x) in m {
                out.push(k.clone());
                keys(x, out);
            }
        }
        Value::Array(a) => a.iter().for_each(|x| keys(x, out)),
        _ => {}
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn studio_never_receives_drafts(pool: PgPool) {
    let w = world(pool).await;
    let draft = w
        .draft(
            &w.ravi,
            w.image,
            "Darker",
            json!({"kind": "point", "x": 0.4, "y": 0.3}),
        )
        .await;
    // The client team sees it.
    assert_eq!(ids(&w.list(&w.riya, w.v2, None).await), vec![draft]);
    for studio in [&w.lead, &w.artist] {
        let list = w.list(studio, w.v2, None).await;
        assert!(ids(&list).is_empty(), "no draft reaches the studio: {list}");
        assert!(!list.to_string().contains(&draft.to_string()));
        let (a, body_a) = raw_bytes(
            w.h.call(
                Method::GET,
                &format!("/api/projects/{}/comments/{draft}", w.p1),
                Some(studio),
                None,
            )
            .await,
        )
        .await;
        let (_unknown_status, body_b) = raw_bytes(
            w.h.call(
                Method::GET,
                &format!("/api/projects/{}/comments/{}", w.p1, Uuid::now_v7()),
                Some(studio),
                None,
            )
            .await,
        )
        .await;
        assert_eq!(
            (a, &body_a),
            (StatusCode::NOT_FOUND, &body_b),
            "identical 404"
        );
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn preview_as_client_hides_drafts(pool: PgPool) {
    let w = world(pool).await;
    let draft = w
        .draft(&w.ravi, w.image, "Half-finished", json!({"kind": "whole"}))
        .await;
    // A sent comment the preview may read.
    let round =
        w.h.studio
            .round(w.v2, 1, w.riya_id, false, None)
            .await
            .unwrap();
    let sent =
        w.h.studio
            .comment(db::testing::NewComment::sent(w.image, w.riya_id, round, 1))
            .await
            .unwrap();
    let res = w
        .call(
            Method::PUT,
            &format!("/api/projects/{}/comments/{draft}/held-back", w.p1),
            &w.riya,
            Some(json!({"held": true})),
        )
        .await;
    assert_eq!(res.0, StatusCode::NO_CONTENT, "{}", res.1);
    let cookie = w.preview(w.riya_id).await;
    let res = w
        .raw(Method::GET, &w.comments_uri(w.v2), &cookie, None)
        .await;
    assert_eq!(res.status(), StatusCode::OK);
    let list = body_json(res).await;
    assert_eq!(
        ids(&list),
        vec![sent],
        "the preview reads sent comments only: {list}"
    );
    assert!(!list.to_string().contains("held_back_by_name"));
    assert!(!list.to_string().contains(&draft.to_string()));
    assert_eq!(list["may_hold_back"], false);
    assert_eq!(list["composer"]["allowed"], false);
    // Polling: the deleted-draft tombstones are not shown either.
    let res = w
        .raw(
            Method::GET,
            &format!("/api/projects/{}/comments/{draft}", w.p1),
            &cookie,
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn client_comment_keys_have_no_internal_fields(pool: PgPool) {
    let w = world(pool).await;
    w.draft(
        &w.ravi,
        w.video,
        "Darker",
        json!({"kind": "rect", "x": 0.1, "y": 0.1, "w": 0.2, "h": 0.2, "frame": 3}),
    )
    .await;
    // A sent comment assigned to the artist, with a snapshot, and a logged-then-recorded one.
    let ob_round =
        w.h.studio
            .round(
                w.v2,
                1,
                w.lead_id,
                false,
                Some(db::testing::Recorded::call(d(12, 2), w.lead_id)),
            )
            .await
            .unwrap();
    let logged =
        w.h.studio
            .comment(db::testing::NewComment {
                logged_by: Some(w.lead_id),
                ..db::testing::NewComment::sent(w.image, w.lead_id, ob_round, 1)
            })
            .await
            .unwrap();
    sqlx::query(
        "insert into app.comment_assignments (comment_id, studio_id, project_id, assignee_id, \
         assigned_by, assigned_at) select id, studio_id, project_id, $2, $2, now() \
         from app.comments where id = $1",
    )
    .bind(logged)
    .bind(w.lead_id.as_uuid())
    .execute(&w.h.db.admin)
    .await
    .unwrap();
    for who in [&w.riya, &w.ravi] {
        let list = w.list(who, w.v2, None).await;
        assert_eq!(list["comments"].as_array().unwrap().len(), 2, "{list}");
        let mut k = Vec::new();
        keys(&list, &mut k);
        for banned in [
            "assignee",
            "round_id",
            "sent_by",
            "has_snapshot",
            "version_number",
            "logged_by",
            "recorded_by",
            "author",
            "file_id",
        ] {
            assert!(!k.iter().any(|x| x == banned), "{banned} in {list}");
        }
        assert!(!list.to_string().contains("Lena"), "no studio name: {list}");
        let recorded = list["comments"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["id"] == json!(logged))
            .unwrap();
        assert_eq!(recorded["author_name"], "the studio");
        assert_eq!(recorded["logged"]["via"], "call");
        assert_eq!(recorded["logged"]["agreed_on"], "2026-12-02");
    }
    // The studio shape names the logger.
    let studio = w.list(&w.lead, w.v2, None).await;
    let row = studio["comments"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == json!(logged))
        .unwrap();
    assert_eq!(row["logged_by"]["name"], "Lena Lead");
    assert_eq!(row["assignee"]["name"], "Lena Lead");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn forged_comment_ids_are_identical_404s(pool: PgPool) {
    let w = world(pool).await;
    let draft = w
        .draft(&w.ravi, w.image, "Gone soon", json!({"kind": "whole"}))
        .await;
    let (s, _) = w
        .call(
            Method::DELETE,
            &format!("/api/projects/{}/comments/{draft}", w.p1),
            &w.ravi,
            None,
        )
        .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let studio_comment = {
        let (s, res) = w
            .call(
                Method::POST,
                &w.comments_uri(w.v2),
                &w.lead,
                Some(json!({"item_id": w.image, "body": "Internal", "anchor": {"kind": "whole"}})),
            )
            .await;
        assert_eq!(s, StatusCode::CREATED, "{res}");
        res["id"].as_str().unwrap().to_string()
    };
    let logged = {
        let (s, res) = w
            .call(
                Method::POST,
                &format!("/api/projects/{}/versions/{}/logged-comments", w.p1, w.v2),
                &w.lead,
                Some(json!({"item_id": w.image, "body": "From the call", "anchor": {"kind": "whole"}})),
            )
            .await;
        assert_eq!(s, StatusCode::CREATED, "{res}");
        res["id"].as_str().unwrap().to_string()
    };
    let unknown = Uuid::now_v7().to_string();
    let (_, reference) = raw_bytes(
        w.h.call(
            Method::GET,
            &format!("/api/projects/{}/comments/{unknown}", w.p1),
            Some(&w.riya),
            None,
        )
        .await,
    )
    .await;
    for id in [
        w.p2_comment.to_string(),
        studio_comment.clone(),
        logged.clone(),
        draft.to_string(),
        unknown.clone(),
    ] {
        for m in [Method::GET, Method::PATCH, Method::DELETE] {
            let body = (m == Method::PATCH).then(|| json!({"body": "x"}));
            let (status, bytes) = raw_bytes(
                w.h.call(
                    m.clone(),
                    &format!("/api/projects/{}/comments/{id}", w.p1),
                    Some(&w.riya),
                    body,
                )
                .await,
            )
            .await;
            assert_eq!(status, StatusCode::NOT_FOUND, "{m} {id}");
            assert_eq!(bytes, reference, "{m} {id}: identical bytes");
        }
    }
    // Another project's version through P1's path, and P1's version for P2's client.
    let (s, _) = w
        .call(
            Method::GET,
            &format!("/api/projects/{}/versions/{}/comments", w.p2, w.v2),
            &w.omar,
            None,
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _) = w
        .call(Method::GET, &w.comments_uri(w.v2), &w.omar, None)
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    // An internal version's comments for a client.
    let (s, _) = w
        .call(Method::GET, &w.comments_uri(w.v3), &w.riya, None)
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let _ = (w.v3_item, w.p2);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn server_copies_fps_from_file(pool: PgPool) {
    let w = world(pool).await;
    let id = w
        .draft(
            &w.riya,
            w.video,
            "Frame 12",
            json!({"kind": "point", "x": 0.5, "y": 0.5, "frame": 12, "fps": {"num": 30000, "den": 1001},
                   "fps_num": 60, "fps_den": 1}),
        )
        .await;
    let (num, den): (i32, i32) =
        sqlx::query_as("select fps_num, fps_den from app.comments where id = $1")
            .bind(id)
            .fetch_one(&w.h.db.admin)
            .await
            .unwrap();
    assert_eq!((num, den), (25, 1));
    let list = w.list(&w.riya, w.v2, None).await;
    assert_eq!(
        list["comments"][0]["anchor"]["fps"],
        json!({"num": 25, "den": 1})
    );
    assert_eq!(list["comments"][0]["anchor"]["frame"], 12);
    // A frame out of range is refused.
    let (s, res) = w
        .call(
            Method::POST,
            &w.comments_uri(w.v2),
            &w.riya,
            Some(
                json!({"item_id": w.video, "body": "x", "anchor": {"kind": "whole", "frame": 100}}),
            ),
        )
        .await;
    assert_eq!(
        (s, res),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            json!({"error": "frame_out_of_range"})
        )
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn reviewer_in_lead_only_mode_can_comment_not_hold_back(pool: PgPool) {
    let w = world(pool).await;
    sqlx::query("update app.projects set feedback_send_mode = 'client_lead_only' where id = $1")
        .bind(w.p1.as_uuid())
        .execute(&w.h.db.admin)
        .await
        .unwrap();
    let mine = w
        .draft(&w.riya, w.image, "Lead's", json!({"kind": "whole"}))
        .await;
    let theirs = w
        .draft(&w.ravi, w.image, "Reviewer's", json!({"kind": "whole"}))
        .await;
    let list = w.list(&w.ravi, w.v2, None).await;
    assert_eq!(list["composer"]["allowed"], true);
    assert_eq!(list["may_hold_back"], false);
    let (s, _) = w
        .call(
            Method::PUT,
            &format!("/api/projects/{}/comments/{mine}/held-back", w.p1),
            &w.ravi,
            Some(json!({"held": true})),
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    // The lead may.
    assert_eq!(w.list(&w.riya, w.v2, None).await["may_hold_back"], true);
    let (s, _) = w
        .call(
            Method::PUT,
            &format!("/api/projects/{}/comments/{theirs}/held-back", w.p1),
            &w.riya,
            Some(json!({"held": true})),
        )
        .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let list = w.list(&w.ravi, w.v2, None).await;
    let row = list["comments"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == json!(theirs))
        .unwrap();
    assert_eq!(row["held_back_by_name"], "Riya");
    assert_eq!(row["status"], "draft");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn poll_since_returns_only_changes(pool: PgPool) {
    let w = world(pool).await;
    let a = w
        .draft(&w.riya, w.image, "A", json!({"kind": "whole"}))
        .await;
    let b = w
        .draft(&w.ravi, w.image, "B", json!({"kind": "whole"}))
        .await;
    w.h.clock.set(t0() + Duration::minutes(5));
    let first = w.list(&w.riya, w.v2, None).await;
    assert_eq!(first["full"], true);
    assert_eq!(ids(&first).len(), 2);
    let cursor = first["cursor"].as_str().unwrap().to_string();
    let none = w.list(&w.riya, w.v2, Some(&cursor)).await;
    assert_eq!(none["full"], false);
    assert!(ids(&none).is_empty(), "{none}");
    assert_eq!(none["removed"], json!([]));

    // Changes: B deleted by its author, A edited, C added.
    let (s, _) = w
        .call(
            Method::DELETE,
            &format!("/api/projects/{}/comments/{b}", w.p1),
            &w.ravi,
            None,
        )
        .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (s, _) = w
        .call(
            Method::PATCH,
            &format!("/api/projects/{}/comments/{a}", w.p1),
            &w.riya,
            Some(json!({"body": "A edited"})),
        )
        .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let c = w
        .draft(&w.ravi, w.image, "C", json!({"kind": "whole"}))
        .await;
    w.h.clock.set(t0() + Duration::minutes(10));
    let next = w.list(&w.riya, w.v2, Some(&cursor)).await;
    let mut got = ids(&next);
    got.sort();
    let mut want = vec![a, c];
    want.sort();
    assert_eq!(got, want);
    assert_eq!(next["removed"], json!([b]));
    let cursor2 = next["cursor"].as_str().unwrap();
    let after = w.list(&w.riya, w.v2, Some(cursor2)).await;
    assert!(
        ids(&after).is_empty() && after["removed"] == json!([]),
        "{after}"
    );
    // A garbled cursor is a 400.
    let res =
        w.h.call(
            Method::GET,
            &format!("{}?since=nonsense", w.comments_uri(w.v2)),
            Some(&w.riya),
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn preview_cannot_write_comments(pool: PgPool) {
    let w = world(pool).await;
    let draft = w
        .draft(&w.riya, w.image, "Mine", json!({"kind": "whole"}))
        .await;
    let before: i64 = sqlx::query_scalar(
        "select count(*) from app.audit_events where action not like 'preview.%'",
    )
    .fetch_one(&w.h.db.admin)
    .await
    .unwrap();
    for target in [w.riya_id, w.lead_id] {
        let cookie = w.preview(target).await;
        let p = w.p1;
        let writes: Vec<(Method, String, Value)> = vec![
            (
                Method::POST,
                w.comments_uri(w.v2),
                json!({"item_id": w.image, "body": "x", "anchor": {"kind": "whole"}}),
            ),
            (
                Method::PATCH,
                format!("/api/projects/{p}/comments/{draft}"),
                json!({"body": "y"}),
            ),
            (
                Method::DELETE,
                format!("/api/projects/{p}/comments/{draft}"),
                Value::Null,
            ),
            (
                Method::PUT,
                format!("/api/projects/{p}/comments/{draft}/held-back"),
                json!({"held": true}),
            ),
            (
                Method::POST,
                format!("/api/projects/{p}/versions/{}/logged-comments", w.v2),
                json!({"item_id": w.image, "body": "x", "anchor": {"kind": "whole"}}),
            ),
            (
                Method::POST,
                format!("/api/projects/{p}/conflicts"),
                json!({"a": draft, "b": Uuid::now_v7()}),
            ),
        ];
        for (m, uri, body) in writes {
            let body = (!body.is_null()).then_some(body);
            let res = w.raw(m.clone(), &uri, &cookie, body).await;
            assert_eq!(res.status(), StatusCode::FORBIDDEN, "{m} {uri}");
            assert_eq!(body_json(res).await, json!({"error": "preview_read_only"}));
        }
    }
    let after: i64 = sqlx::query_scalar(
        "select count(*) from app.audit_events where action not like 'preview.%'",
    )
    .fetch_one(&w.h.db.admin)
    .await
    .unwrap();
    assert_eq!(before, after);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn archived_project_refuses_comments(pool: PgPool) {
    let w = world(pool).await;
    let draft = w
        .draft(&w.riya, w.image, "Before", json!({"kind": "whole"}))
        .await;
    sqlx::query("update app.projects set archived_at = now() where id = $1")
        .bind(w.p1.as_uuid())
        .execute(&w.h.db.admin)
        .await
        .unwrap();
    for who in [&w.riya, &w.lead] {
        let (s, res) = w
            .call(
                Method::POST,
                &w.comments_uri(w.v2),
                who,
                Some(json!({"item_id": w.image, "body": "After", "anchor": {"kind": "whole"}})),
            )
            .await;
        assert_eq!(
            (s, res),
            (
                StatusCode::UNPROCESSABLE_ENTITY,
                json!({"error": "project_archived"})
            )
        );
    }
    let (s, res) = w
        .call(
            Method::PATCH,
            &format!("/api/projects/{}/comments/{draft}", w.p1),
            &w.riya,
            Some(json!({"body": "Edit"})),
        )
        .await;
    assert_eq!(
        (s, res),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            json!({"error": "project_archived"})
        )
    );
    // Reading still works, and says why the composer is closed.
    let list = w.list(&w.riya, w.v2, None).await;
    assert_eq!(ids(&list), vec![draft]);
    assert_eq!(
        list["composer"],
        json!({"allowed": false, "reason": "project_archived"})
    );
    let studio = w.list(&w.lead, w.v2, None).await;
    assert_eq!(
        studio["composer"],
        json!({"allowed": false, "reason": "project_archived"})
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn logged_comments_need_the_record_capability(pool: PgPool) {
    let w = world(pool).await;
    let uri = format!("/api/projects/{}/versions/{}/logged-comments", w.p1, w.v2);
    let body = json!({"item_id": w.video, "body": "From the call", "anchor": {"kind": "point", "x": 0.2, "y": 0.2, "frame": 5}});
    let (_, reference) = raw_bytes(
        w.h.call(
            Method::POST,
            &format!(
                "/api/projects/{}/versions/{}/logged-comments",
                w.p1,
                Uuid::now_v7()
            ),
            Some(&w.lead),
            Some(body.clone()),
        )
        .await,
    )
    .await;
    for who in [&w.artist, &w.riya, &w.ravi] {
        let (s, bytes) = raw_bytes(
            w.h.call(Method::POST, &uri, Some(who), Some(body.clone()))
                .await,
        )
        .await;
        assert_eq!((s, &bytes), (StatusCode::NOT_FOUND, &reference));
    }
    let (s, res) = w.call(Method::POST, &uri, &w.lead, Some(body)).await;
    assert_eq!(s, StatusCode::CREATED, "{res}");
    let id = res["id"].as_str().unwrap();
    // The artist sees it (studio data) but may not change it; the Lead may.
    let list = w.list(&w.artist, w.v2, None).await;
    assert_eq!(list["comments"][0]["status"], "logged");
    assert_eq!(list["may_log"], false);
    assert_eq!(w.list(&w.lead, w.v2, None).await["may_log"], true);
    let one = format!("{uri}/{id}");
    let (s, _) = w
        .call(Method::PATCH, &one, &w.artist, Some(json!({"body": "x"})))
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _) = w
        .call(
            Method::PATCH,
            &one,
            &w.lead,
            Some(json!({"body": "From the call, edited"})),
        )
        .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    // Through another version's path: 404.
    let (s, _) = w
        .call(
            Method::DELETE,
            &format!(
                "/api/projects/{}/versions/{}/logged-comments/{id}",
                w.p1, w.v1
            ),
            &w.lead,
            None,
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    // Clients never see it.
    assert!(ids(&w.list(&w.riya, w.v2, None).await).is_empty());
    let (s, _) = w.call(Method::DELETE, &one, &w.lead, None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    assert!(ids(&w.list(&w.lead, w.v2, None).await).is_empty());
    let _ = w.v1_item;
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn older_version_composer_points_to_current(pool: PgPool) {
    let w = world(pool).await;
    let list = w.list(&w.riya, w.v1, None).await;
    assert_eq!(
        list["composer"],
        json!({"allowed": false, "reason": "not_current_review"})
    );
    assert_eq!(
        list["current_version"],
        json!({"id": w.v2, "client_number": 2})
    );
    let (s, res) = w
        .call(
            Method::POST,
            &w.comments_uri(w.v1),
            &w.riya,
            Some(json!({"item_id": w.v1_item, "body": "Old", "anchor": {"kind": "whole", "frame": 1}})),
        )
        .await;
    assert_eq!(
        (s, res),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            json!({"error": "not_current_review"})
        )
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn conflict_flags_through_the_api(pool: PgPool) {
    let w = world(pool).await;
    let a = w
        .draft(&w.riya, w.image, "Darker", json!({"kind": "whole"}))
        .await;
    let b = w
        .draft(&w.ravi, w.image, "Lighter", json!({"kind": "whole"}))
        .await;
    let uri = format!("/api/projects/{}/conflicts", w.p1);
    let (s, res) = w
        .call(
            Method::POST,
            &uri,
            &w.ravi,
            Some(json!({"a": a, "b": b, "note": "These disagree"})),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{res}");
    let flag = res["id"].as_str().unwrap().to_string();
    let (s, res) = w
        .call(Method::POST, &uri, &w.riya, Some(json!({"a": b, "b": a})))
        .await;
    assert_eq!(
        (s, res),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            json!({"error": "already_flagged"})
        )
    );
    let list = w.list(&w.riya, w.v2, None).await;
    assert_eq!(list["conflicts"].as_array().unwrap().len(), 1);
    assert_eq!(list["conflicts"][0]["note"], "These disagree");
    assert_eq!(list["conflicts"][0]["mine"], false);
    assert!(
        w.list(&w.lead, w.v2, None).await["conflicts"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    // A client sender (any-member mode: the lead) clears it.
    let (s, _) = w
        .call(Method::DELETE, &format!("{uri}/{flag}"), &w.riya, None)
        .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    assert!(
        w.list(&w.ravi, w.v2, None).await["conflicts"]
            .as_array()
            .unwrap()
            .is_empty()
    );
}

#[cfg(feature = "test-endpoints")]
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn fixture_states_drafts_and_logged_read_back(pool: PgPool) {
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
    let h = harness_with(pool, |c| c.migrator_database_url = url.to_string()).await;
    let fixture = async |body: Value| {
        let res = h
            .call(Method::POST, "/api/test/review-fixture", None, Some(body))
            .await;
        let status = res.status();
        (status, body_json(res).await)
    };
    let (s, body) = fixture(json!({"state": "drafts", "kind": "video"})).await;
    assert_eq!(s, StatusCode::OK, "{body}");
    let project = body["project_id"].as_str().unwrap();
    let version = body["version_id"].as_str().unwrap();
    let client = h
        .session_for(UserId(
            serde_json::from_value(body["reviewer"]["user_id"].clone()).unwrap(),
        ))
        .await;
    let res = h
        .call(
            Method::GET,
            &format!("/api/projects/{project}/versions/{version}/comments"),
            Some(&client),
            None,
        )
        .await;
    let list = body_json(res).await;
    assert_eq!(list["comments"].as_array().unwrap().len(), 3, "{list}");
    let held = list["comments"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["held_back_by_name"].is_string())
        .count();
    assert_eq!(held, 1);
    assert_eq!(body["held_back"], body["drafts"][2]);
    let lead = h
        .session_for(UserId(
            serde_json::from_value(body["lead"]["user_id"].clone()).unwrap(),
        ))
        .await;
    let res = h
        .call(
            Method::GET,
            &format!("/api/projects/{project}/versions/{version}/comments"),
            Some(&lead),
            None,
        )
        .await;
    assert!(
        body_json(res).await["comments"]
            .as_array()
            .unwrap()
            .is_empty()
    );

    let (s, body) =
        fixture(json!({"state": "logged", "kind": "image", "no_client_login": true})).await;
    assert_eq!(s, StatusCode::OK, "{body}");
    assert_eq!(body["logged"].as_array().unwrap().len(), 2);
    let project = body["project_id"].as_str().unwrap();
    let version = body["version_id"].as_str().unwrap();
    let lead = h
        .session_for(UserId(
            serde_json::from_value(body["lead"]["user_id"].clone()).unwrap(),
        ))
        .await;
    let res = h
        .call(
            Method::GET,
            &format!("/api/projects/{project}/versions/{version}/comments"),
            Some(&lead),
            None,
        )
        .await;
    let list = body_json(res).await;
    let statuses: Vec<&str> = list["comments"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["status"].as_str().unwrap())
        .collect();
    assert_eq!(statuses, vec!["logged", "logged"]);
    let (s, body) = fixture(json!({"state": "drafts", "no_client_login": true})).await;
    assert_eq!(
        (s, body),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            json!({"error": "fixture_needs_client"})
        )
    );
}

/// S-3 (fix round A): a preview of a client never reads a client conflict flag on a comment it
/// is not shown (a draft); the client itself does.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn preview_drops_conflict_flags_on_drafts(pool: PgPool) {
    let w = world(pool).await;
    let draft = w
        .draft(&w.ravi, w.image, "Half-finished", json!({"kind": "whole"}))
        .await;
    let round =
        w.h.studio
            .round(w.v2, 1, w.riya_id, false, None)
            .await
            .unwrap();
    let sent =
        w.h.studio
            .comment(db::testing::NewComment::sent(w.image, w.riya_id, round, 1))
            .await
            .unwrap();
    let (a, b) = if draft < sent {
        (draft, sent)
    } else {
        (sent, draft)
    };
    sqlx::query(
        "insert into app.conflict_flags (studio_id, project_id, milestone_id, comment_a, \
         comment_b, side, flagged_by, created_at) \
         select c.studio_id, c.project_id, c.milestone_id, $1, $2, 'client', $3, now() \
         from app.comments c where c.id = $1",
    )
    .bind(a)
    .bind(b)
    .bind(w.riya_id.as_uuid())
    .execute(&w.h.db.admin)
    .await
    .unwrap();
    let mine = w.list(&w.riya, w.v2, None).await;
    assert_eq!(mine["conflicts"].as_array().unwrap().len(), 1, "{mine}");
    let cookie = w.preview(w.riya_id).await;
    let res = w
        .raw(Method::GET, &w.comments_uri(w.v2), &cookie, None)
        .await;
    assert_eq!(res.status(), StatusCode::OK);
    let list = body_json(res).await;
    assert_eq!(list["conflicts"], json!([]), "{list}");
    assert!(!list.to_string().contains(&draft.to_string()));
}
