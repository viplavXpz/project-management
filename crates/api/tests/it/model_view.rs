//! Plan 4 Slice C (C2): the studio's 3D look for clients, snapshot URLs (studio only) and the
//! 3D poster in the manifest, through the real `xp_app` pool.

use axum::http::{Method, StatusCode};
use db::testing::{NewComment, NewFile, NewVersion};
use domain::ids::RenditionId;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::common::*;
use crate::media_access::{MediaWorld, snapshot, world};

struct ModelWorld {
    w: MediaWorld,
    file: Uuid,
    item: Uuid,
    version: Uuid,
    glb_web: Uuid,
    glb_mobile: Uuid,
}

/// A model file with `glb_web` and `glb_mobile` renditions in a new shared version of the
/// review milestone (client version 2).
async fn model_world(pool: sqlx::PgPool) -> ModelWorld {
    let w = world(pool).await;
    let s = &w.h.studio;
    let mut f = NewFile::ready(w.p1, "review", "bottle.glb", w.artist);
    f.media_kind = "model";
    f.source_format = "glb";
    f.content_type = "model/gltf-binary";
    let file = s.file(f).await.unwrap();
    let glb_web = s.rendition(file, "glb_web").await.unwrap();
    let glb_mobile = s.rendition(file, "glb_mobile").await.unwrap();
    let slot = s.slot(w.review_ms, 2, "Bottle", w.lead).await.unwrap();
    let version = s
        .version(NewVersion {
            shared_as: Some(2),
            items: &[(slot, file)],
            ..NewVersion::internal(w.review_ms, 3, w.lead)
        })
        .await
        .unwrap();
    let item: Uuid = sqlx::query_scalar("select id from app.version_items where version_id = $1")
        .bind(version)
        .fetch_one(&s.admin)
        .await
        .unwrap();
    ModelWorld {
        w,
        file,
        item,
        version,
        glb_web,
        glb_mobile,
    }
}

impl ModelWorld {
    fn look_uri(&self) -> String {
        format!("/api/projects/{}/files/{}/model-view", self.w.p1, self.file)
    }

    async fn put_look(&self, session: &str, body: Value) -> StatusCode {
        self.w
            .call(Method::PUT, &self.look_uri(), session, Some(body))
            .await
            .status()
    }

    /// A sent pin comment of the client with its snapshot row; returns the comment id.
    async fn sent_comment_with_snapshot(&self) -> Uuid {
        let s = &self.w.h.studio;
        let round = s
            .round(self.version, 1, self.w.client, false, None)
            .await
            .unwrap();
        let c = s
            .comment(NewComment::sent(self.item, self.w.client, round, 1))
            .await
            .unwrap();
        sqlx::query(
            "insert into app.comment_snapshots (comment_id, studio_id, project_id, object_key, \
             content_type, width, height, created_at) \
             select c.id, c.studio_id, c.project_id, 's/x/p/y/c/' || c.id || '/snapshot.jpg', \
             'image/jpeg', 480, 270, now() from app.comments c where c.id = $1",
        )
        .bind(c)
        .execute(&s.admin)
        .await
        .unwrap();
        c
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn studio_look_is_in_both_manifests(pool: sqlx::PgPool) {
    let m = model_world(pool).await;
    // Defaults first: `studio` lighting, exposure 1.
    let (_, studio) =
        m.w.get_json(&m.w.manifest_uri(m.w.p1, m.file), &m.w.lead_s)
            .await;
    assert_eq!(
        studio["model_view"],
        json!({"lighting": "studio", "exposure": 1.0})
    );

    let status = m
        .put_look(
            &m.w.lead_s,
            json!({"lighting": "softbox", "exposure": 1.75}),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let want = json!({"lighting": "softbox", "exposure": 1.75});
    let (_, studio) =
        m.w.get_json(&m.w.manifest_uri(m.w.p1, m.file), &m.w.lead_s)
            .await;
    let (code, client) =
        m.w.get_json(&m.w.manifest_uri(m.w.p1, m.file), &m.w.client_s)
            .await;
    assert_eq!(code, StatusCode::OK);
    assert_eq!(studio["model_view"], want);
    assert_eq!(client["model_view"], want);
    // The `glb_web` source names its rendition (a pin is placed on it); other sources do not.
    let sources = client["sources"].as_array().unwrap();
    let web = sources
        .iter()
        .find(|s| s["rendition"] == "glb_web")
        .unwrap();
    assert_eq!(web["rendition_id"], json!(m.glb_web));
    assert!(
        sources
            .iter()
            .filter(|s| s["rendition"] != "glb_web")
            .all(|s| s.get("rendition_id").is_none())
    );
    // Other media kinds carry no look.
    let (_, video) =
        m.w.get_json(&m.w.manifest_uri(m.w.p1, m.w.shared_file), &m.w.client_s)
            .await;
    assert!(video.get("model_view").is_none());

    // Audited with before and after values.
    let rows = m.w.audit("model_view.changed").await;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["before"]["lighting"], "studio");
    assert_eq!(rows[0]["after"]["lighting"], "softbox");
    assert_eq!(rows[0]["after"]["exposure"], 1.75);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn model_view_needs_upload_cap(pool: sqlx::PgPool) {
    let m = model_world(pool).await;
    let body = json!({"lighting": "daylight", "exposure": 2.0});
    // A studio viewer without `version.upload`, and the client: the identical 404.
    let unknown = format!(
        "/api/projects/{}/files/{}/model-view",
        m.w.p1,
        Uuid::now_v7()
    );
    let missing = snapshot(
        m.w.call(Method::PUT, &unknown, &m.w.lead_s, Some(body.clone()))
            .await,
    )
    .await;
    for session in [&m.w.viewer_s, &m.w.client_s, &m.w.other_client_s] {
        let got = snapshot(
            m.w.call(Method::PUT, &m.look_uri(), session, Some(body.clone()))
                .await,
        )
        .await;
        assert_eq!(got, missing, "refused like a file that does not exist");
    }
    // Nothing changed.
    let (_, client) =
        m.w.get_json(&m.w.manifest_uri(m.w.p1, m.file), &m.w.client_s)
            .await;
    assert_eq!(client["model_view"]["lighting"], "studio");
    // An artist with `version.upload` may.
    assert_eq!(
        m.put_look(&m.w.artist_s, body.clone()).await,
        StatusCode::NO_CONTENT
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn model_view_validates_input(pool: sqlx::PgPool) {
    let m = model_world(pool).await;
    for body in [
        json!({"lighting": "disco", "exposure": 1.0}),
        json!({"lighting": "studio", "exposure": 0.0}),
        json!({"lighting": "studio", "exposure": 4.5}),
        json!({"lighting": "studio"}),
    ] {
        let status = m.put_look(&m.w.lead_s, body.clone()).await;
        assert!(
            status == StatusCode::UNPROCESSABLE_ENTITY || status == StatusCode::BAD_REQUEST,
            "{body}: {status}"
        );
    }
    let res =
        m.w.call(
            Method::PUT,
            &m.look_uri(),
            &m.w.lead_s,
            Some(json!({"lighting": "studio", "exposure": 9.0})),
        )
        .await;
    assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body_json(res).await["error"], "bad_exposure");
    // Only a model has a look: a video file is refused.
    let uri = format!(
        "/api/projects/{}/files/{}/model-view",
        m.w.p1, m.w.shared_file
    );
    let res =
        m.w.call(
            Method::PUT,
            &uri,
            &m.w.lead_s,
            Some(json!({"lighting": "studio", "exposure": 1.0})),
        )
        .await;
    assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body_json(res).await["error"], "not_a_model");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn snapshot_url_is_studio_only(pool: sqlx::PgPool) {
    let m = model_world(pool).await;
    let comment = m.sent_comment_with_snapshot().await;
    let uri = format!("/api/projects/{}/comments/{comment}/snapshot", m.w.p1);

    // The studio gets a 1 h inline URL.
    m.w.rec.clear();
    let (code, body) = m.w.get_json(&uri, &m.w.lead_s).await;
    assert_eq!(code, StatusCode::OK, "{body}");
    assert!(body["url"].as_str().is_some_and(|u| !u.is_empty()));
    assert!(body["expires_at"].is_string());
    let gets = m.w.rec.gets();
    assert_eq!(gets.len(), 1);
    assert_eq!(gets[0].ttl.as_secs(), 3600);
    assert_eq!(gets[0].disposition, "inline");
    assert_eq!(gets[0].content_type, "image/jpeg");

    // A client, a client in preview, and a comment that does not exist all answer the same.
    let unknown = format!(
        "/api/projects/{}/comments/{}/snapshot",
        m.w.p1,
        Uuid::now_v7()
    );
    let expected = snapshot(m.w.call(Method::GET, &unknown, &m.w.client_s, None).await).await;
    assert_eq!(expected.0, StatusCode::NOT_FOUND);
    m.w.rec.clear();
    let client = snapshot(m.w.call(Method::GET, &uri, &m.w.client_s, None).await).await;
    assert_eq!(client, expected);
    let cookie = m.w.preview_cookie(m.w.client).await;
    let preview = snapshot(m.w.send_cookie(Method::GET, &uri, &cookie, None).await).await;
    assert_eq!(preview, expected);
    assert!(m.w.rec.gets().is_empty(), "nothing was signed for them");
    // Another project's client likewise.
    let other = snapshot(m.w.call(Method::GET, &uri, &m.w.other_client_s, None).await).await;
    assert_eq!(other, expected);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn snapshot_url_is_404_until_the_worker_made_one(pool: sqlx::PgPool) {
    let m = model_world(pool).await;
    let comment = m.sent_comment_with_snapshot().await;
    sqlx::query("delete from app.comment_snapshots")
        .execute(&m.w.h.studio.admin)
        .await
        .unwrap();
    let uri = format!("/api/projects/{}/comments/{comment}/snapshot", m.w.p1);
    let (code, _) = m.w.get_json(&uri, &m.w.lead_s).await;
    assert_eq!(code, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn pin_on_mobile_rendition_is_refused(pool: sqlx::PgPool) {
    use db::review_core::file_facts;
    use db::tx::with_user;
    use domain::ids::VersionItemId;
    use domain::review::{AnchorInput, Lighting, Mark, Pin, RenderMode, validate_anchor};

    let m = model_world(pool).await;
    // The facts a comment is validated against list `glb_web` renditions only.
    let (_, _, facts) = with_user(&m.w.h.db.app, m.w.lead, async |c| {
        file_facts(c, VersionItemId(m.item)).await
    })
    .await
    .unwrap()
    .expect("item visible");
    assert_eq!(facts.glb_web, vec![RenditionId(m.glb_web)]);
    let pin = |rendition: Uuid| Pin {
        rendition_id: RenditionId(rendition),
        mesh_path: "Bottle/Cap".into(),
        face_index: Some(3),
        local_point: [0.0, 0.1, 0.2],
        normal: Some([0.0, 1.0, 0.0]),
        eye: [0.0, 1.0, 3.0],
        target: [0.0, 0.0, 0.0],
        fov: 40.0,
        render_mode: RenderMode::Shaded,
        lighting: Lighting::Studio,
        exposure: 1.0,
        approximate: false,
    };
    let input = |p: Pin| AnchorInput {
        mark: Mark::Pin(p),
        frame: None,
        range: None,
    };
    assert!(validate_anchor(&facts, &input(pin(m.glb_web))).is_ok());
    assert_eq!(
        validate_anchor(&facts, &input(pin(m.glb_mobile))).unwrap_err(),
        "unknown_rendition"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn poster_in_manifest_when_ready(pool: sqlx::PgPool) {
    let m = model_world(pool).await;
    let uri = m.w.manifest_uri(m.w.p1, m.file);
    for session in [&m.w.lead_s, &m.w.client_s] {
        let (_, body) = m.w.get_json(&uri, session).await;
        assert!(
            body.get("poster").is_none(),
            "no poster before it is rendered"
        );
    }
    m.w.h
        .studio
        .rendition(m.file, "model_poster")
        .await
        .unwrap();
    sqlx::query("update app.renditions set content_type = 'image/png' where kind = 'model_poster'")
        .execute(&m.w.h.studio.admin)
        .await
        .unwrap();
    m.w.rec.clear();
    for session in [&m.w.lead_s, &m.w.client_s] {
        let (_, body) = m.w.get_json(&uri, session).await;
        assert!(
            body["poster"]["url"]
                .as_str()
                .is_some_and(|u| !u.is_empty()),
            "{body}"
        );
    }
    assert!(m.w.rec.gets().iter().any(|g| g.content_type == "image/png"));
}

#[cfg(feature = "test-endpoints")]
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn fixture_model_pinned_reads_back(pool: sqlx::PgPool) {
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
    // Not a model: refused with its reason.
    let (s, body) = fixture(json!({"state": "model_pinned", "kind": "video"})).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(body["error"], "model_pinned_needs_kind_model");

    let (s, body) = fixture(json!({"state": "model_pinned", "kind": "model"})).await;
    assert_eq!(s, StatusCode::OK, "{body}");
    let comment = body["pin_comment"].as_str().unwrap();
    let project = body["project_id"].as_str().unwrap();
    let version = body["version_id"].as_str().unwrap();
    // The client reads its sent pin comment with the pin on the glb_web rendition.
    let client = h
        .session_for(
            serde_json::from_value::<domain::ids::UserId>(body["client_lead"]["user_id"].clone())
                .unwrap(),
        )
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
    let found = list["comments"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == comment)
        .unwrap_or_else(|| panic!("{list}"));
    assert_eq!(found["anchor"]["kind"], "pin");
    assert_eq!(
        found["anchor"]["pin"]["rendition_id"],
        body["glb_web_rendition"]
    );
    assert_eq!(found["number"], 1);
    // Its snapshot job is queued, once.
    let queued: i64 = sqlx::query_scalar(
        "select count(*) from app.jobs where kind = 'comment_snapshot' and idempotency_key = $1",
    )
    .bind(format!("snapshot:{comment}"))
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(queued, 1);
}
