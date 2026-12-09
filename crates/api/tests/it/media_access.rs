//! Task 13: signed media manifests, sharing, watermarks and logged downloads, through the real
//! `xp_app` pool (forced RLS). The object store is a `MemoryStore` behind a recorder, so tests
//! can see what was signed (key, lifetime, content type, disposition) without real storage.
//!
//! The world and the recorder are shared with `briefs`, `finals` and `admin_jobs`.

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use api::{AppState, Config, build_app};
use async_trait::async_trait;
use axum::body::Body;
use axum::http::{Method, Response, StatusCode, header};
use chrono::{DateTime, Utc};
use db::testing::{MemberStatus, NewFile, NewVersion};
use domain::capability::Cap;
use domain::ids::{MilestoneId, ProjectId, UserId};
use domain::planning::MilestoneKind;
use domain::principal::ProjectScope;
use serde_json::{Value, json};
use sqlx::PgPool;
use storage::{Disposition, ObjectMeta, ObjectStore, PartInfo, Presigned, StorageError};
use uuid::Uuid;

use crate::common::*;

// ---------------------------------------------------------------------------------------------
// A recording object store
// ---------------------------------------------------------------------------------------------

/// One presigned GET as the API asked for it.
#[derive(Debug, Clone)]
pub struct SignedGet {
    pub key: String,
    pub ttl: Duration,
    pub content_type: String,
    pub disposition: String,
}

/// A `MemoryStore` that remembers every presigned GET.
#[derive(Default)]
pub struct RecordingStore {
    pub inner: storage::MemoryStore,
    pub gets: Mutex<Vec<SignedGet>>,
}

impl RecordingStore {
    pub fn gets(&self) -> Vec<SignedGet> {
        self.gets.lock().unwrap().clone()
    }

    pub fn clear(&self) {
        self.gets.lock().unwrap().clear();
    }
}

#[async_trait]
impl ObjectStore for RecordingStore {
    async fn create_multipart(&self, key: &str, ct: &str) -> Result<String, StorageError> {
        self.inner.create_multipart(key, ct).await
    }
    async fn presign_part(
        &self,
        key: &str,
        upload_id: &str,
        part: u32,
        content_length: u64,
        ttl: Duration,
        now: DateTime<Utc>,
    ) -> Result<Presigned, StorageError> {
        self.inner
            .presign_part(key, upload_id, part, content_length, ttl, now)
            .await
    }
    async fn list_parts(&self, key: &str, upload_id: &str) -> Result<Vec<PartInfo>, StorageError> {
        self.inner.list_parts(key, upload_id).await
    }
    async fn complete_multipart(
        &self,
        key: &str,
        upload_id: &str,
        parts: &[PartInfo],
    ) -> Result<(), StorageError> {
        self.inner.complete_multipart(key, upload_id, parts).await
    }
    async fn abort_multipart(&self, key: &str, upload_id: &str) -> Result<(), StorageError> {
        self.inner.abort_multipart(key, upload_id).await
    }
    async fn head(&self, key: &str) -> Result<Option<ObjectMeta>, StorageError> {
        self.inner.head(key).await
    }
    async fn presign_get(
        &self,
        key: &str,
        ttl: Duration,
        now: DateTime<Utc>,
        content_type: &str,
        disposition: Disposition,
    ) -> Result<Presigned, StorageError> {
        self.gets.lock().unwrap().push(SignedGet {
            key: key.to_string(),
            ttl,
            content_type: content_type.to_string(),
            disposition: disposition.header_value(),
        });
        self.inner
            .presign_get(key, ttl, now, content_type, disposition)
            .await
    }
    async fn get_range(
        &self,
        key: &str,
        start: u64,
        end_inclusive: u64,
    ) -> Result<bytes::Bytes, StorageError> {
        self.inner.get_range(key, start, end_inclusive).await
    }
    async fn put_file(&self, key: &str, path: &Path, ct: &str) -> Result<(), StorageError> {
        self.inner.put_file(key, path, ct).await
    }
    async fn delete(&self, key: &str) -> Result<(), StorageError> {
        self.inner.delete(key).await
    }
}

// ---------------------------------------------------------------------------------------------
// The world
// ---------------------------------------------------------------------------------------------

pub struct MediaWorld {
    pub h: Harness,
    pub rec: Arc<RecordingStore>,
    pub admin_s: String,
    pub lead: UserId,
    pub lead_s: String,
    /// Artist assigned to P1 (has `files.view_internal`, no `version.share`).
    pub artist: UserId,
    pub artist_s: String,
    /// Studio "Viewer": project.view + version.view_internal only, all projects.
    pub viewer_s: String,
    /// Riya: Client lead on P1.
    pub client: UserId,
    pub client_s: String,
    /// Omar: Client reviewer on P2 only.
    pub other_client_s: String,
    pub p1: ProjectId,
    pub p2: ProjectId,
    pub review_ms: MilestoneId,
    pub delivery_ms: MilestoneId,
    pub slot: Uuid,
    /// Review file in the shared version V1 (client version 1), with renditions.
    pub shared_file: Uuid,
    /// Review file only in the internal version V2.
    pub internal_file: Uuid,
    /// Review file of P2, in a shared version there.
    pub p2_file: Uuid,
    /// A soft-deleted review file of P1.
    pub deleted_file: Uuid,
    pub shared_version: Uuid,
    pub internal_version: Uuid,
}

fn d(y: i32, m: u32, day: u32) -> chrono::NaiveDate {
    chrono::NaiveDate::from_ymd_opt(y, m, day).unwrap()
}

pub async fn world(pool: PgPool) -> MediaWorld {
    let mut h = harness(pool).await;
    let rec = Arc::new(RecordingStore::default());
    let state = AppState {
        db: h.db.app.clone(),
        live: api::live::Hub::new(h.db.app.clone()),
        config: Arc::new(Config::test_default()),
        clock: h.clock.clone(),
        email: Arc::new(h.email.clone()),
        whatsapp: Arc::new(h.wa.clone()),
        google: h.google.clone(),
        storage: rec.clone(),
        sales: std::sync::Arc::new(api::sales_deps::SalesDeps::fake()),
        assistant: api::state::AssistantDeps::not_configured(),
    };
    h.app = build_app(state);

    let s = h.studio.clone();
    let admin = h.admin_user().await;
    let lead = s
        .staff("Lena", "lena@xperie.nz", h.roles.lead)
        .await
        .unwrap();
    let artist = s
        .staff("Arjun", "arjun@xperie.nz", h.roles.artist)
        .await
        .unwrap();
    let viewer_role = s
        .role(
            domain::principal::Side::Studio,
            "Viewer",
            Some(ProjectScope::All),
            &[Cap::ProjectView, Cap::VersionViewInternal],
        )
        .await
        .unwrap();
    let viewer = s.staff("Vik", "vik@xperie.nz", viewer_role).await.unwrap();

    let company = s.client_company("Kestrel Films").await.unwrap();
    let client = s.client(company, "Riya", "riya@kestrel.com").await.unwrap();
    let other_client = s.client(company, "Omar", "omar@kestrel.com").await.unwrap();
    let p1 = s.project(company, "KES-1", "Spring launch").await.unwrap();
    let p2 = s.project(company, "KES-2", "Other").await.unwrap();
    s.member(p1, client, Some(h.roles.client_lead), MemberStatus::Active)
        .await
        .unwrap();
    s.member(
        p2,
        other_client,
        Some(h.roles.client_reviewer),
        MemberStatus::Active,
    )
    .await
    .unwrap();
    s.assign(p1, artist).await.unwrap();

    let review_ms = s
        .milestone(
            p1,
            1,
            "First look",
            MilestoneKind::Review,
            d(2026, 12, 1),
            d(2026, 12, 10),
        )
        .await
        .unwrap();
    let delivery_ms = s
        .milestone(
            p1,
            2,
            "Delivery",
            MilestoneKind::Delivery,
            d(2026, 12, 11),
            d(2026, 12, 20),
        )
        .await
        .unwrap();
    let p2_ms = s
        .milestone(
            p2,
            1,
            "First look",
            MilestoneKind::Review,
            d(2026, 12, 1),
            d(2026, 12, 10),
        )
        .await
        .unwrap();

    let slot = s.slot(review_ms, 1, "Hero 16:9", lead).await.unwrap();
    let shared_file = s
        .file(NewFile::ready(p1, "review", "hero_arjun_v3.mp4", artist))
        .await
        .unwrap();
    let internal_file = s
        .file(NewFile::ready(
            p1,
            "review",
            "hero_arjun_v4_wip.mp4",
            artist,
        ))
        .await
        .unwrap();
    let mut deleted = NewFile::ready(p1, "review", "old_take.mp4", artist);
    deleted.deleted_at = Some(t0());
    let deleted_file = s.file(deleted).await.unwrap();
    for kind in ["video_720", "poster", "sprite"] {
        s.rendition(shared_file, kind).await.unwrap();
        s.rendition(internal_file, kind).await.unwrap();
    }
    sqlx::query(
        "update app.renditions set content_type = case kind when 'video_720' then 'video/mp4' \
         else 'image/jpeg' end, \
         meta = case kind when 'sprite' then '{\"every_frames\":24,\"tile_width\":160, \
         \"tile_height\":90,\"columns\":10,\"rows\":10,\"count\":3}'::jsonb else meta end",
    )
    .execute(&s.admin)
    .await
    .unwrap();
    let shared_version = s
        .version(NewVersion {
            shared_as: Some(1),
            items: &[(slot, shared_file)],
            ..NewVersion::internal(review_ms, 1, lead)
        })
        .await
        .unwrap();
    let internal_version = s
        .version(NewVersion {
            items: &[(slot, internal_file)],
            ..NewVersion::internal(review_ms, 2, lead)
        })
        .await
        .unwrap();

    let p2_slot = s.slot(p2_ms, 1, "Hero", lead).await.unwrap();
    let p2_file = s
        .file(NewFile::ready(p2, "review", "p2_cut.mp4", lead))
        .await
        .unwrap();
    s.rendition(p2_file, "video_720").await.unwrap();
    s.version(NewVersion {
        shared_as: Some(1),
        items: &[(p2_slot, p2_file)],
        ..NewVersion::internal(p2_ms, 1, lead)
    })
    .await
    .unwrap();

    let admin_s = h.session_for(admin).await;
    let lead_s = h.session_for(lead).await;
    let artist_s = h.session_for(artist).await;
    let viewer_s = h.session_for(viewer).await;
    let client_s = h.session_for(client).await;
    let other_client_s = h.session_for(other_client).await;
    MediaWorld {
        h,
        rec,
        admin_s,
        lead,
        lead_s,
        artist,
        artist_s,
        viewer_s,
        client,
        client_s,
        other_client_s,
        p1,
        p2,
        review_ms,
        delivery_ms,
        slot,
        shared_file,
        internal_file,
        p2_file,
        deleted_file,
        shared_version,
        internal_version,
    }
}

impl MediaWorld {
    pub async fn call(
        &self,
        method: Method,
        uri: &str,
        s: &str,
        body: Option<Value>,
    ) -> Response<Body> {
        self.h.call(method, uri, Some(s), body).await
    }

    pub async fn get_json(&self, uri: &str, s: &str) -> (StatusCode, Value) {
        let res = self.call(Method::GET, uri, s, None).await;
        let status = res.status();
        (status, body_json(res).await)
    }

    pub fn manifest_uri(&self, project: ProjectId, file: Uuid) -> String {
        format!("/api/projects/{project}/files/{file}/media")
    }

    pub fn download_uri(&self, project: ProjectId, file: Uuid) -> String {
        format!("/api/projects/{project}/files/{file}/download")
    }

    /// `(action, data)` of every audit entry with this action, oldest first.
    pub async fn audit(&self, action: &str) -> Vec<Value> {
        sqlx::query_scalar("select data from app.audit_events where action = $1 order by id")
            .bind(action)
            .fetch_all(&self.h.db.admin)
            .await
            .unwrap()
    }

    pub async fn audit_count(&self) -> i64 {
        sqlx::query_scalar(
            "select count(*) from app.audit_events where action not like 'preview.%'",
        )
        .fetch_one(&self.h.db.admin)
        .await
        .unwrap()
    }

    /// A ready review file in a new internal version on the review milestone (next number).
    pub async fn internal_version_with(&self, number: i32, status: &str) -> (Uuid, Uuid) {
        let mut f = NewFile::ready(self.p1, "review", "take.mp4", self.artist);
        f.status = status;
        let file = self.h.studio.file(f).await.unwrap();
        self.h.studio.rendition(file, "video_720").await.unwrap();
        let version = self
            .h
            .studio
            .version(NewVersion {
                items: &[(self.slot, file)],
                ..NewVersion::internal(self.review_ms, number, self.lead)
            })
            .await
            .unwrap();
        (version, file)
    }

    /// Start a preview of `target` from the Admin's session; the cookie header for it.
    pub async fn preview_cookie(&self, target: UserId) -> String {
        let res = self
            .h
            .call(
                Method::POST,
                &format!("/api/admin/preview/{target}"),
                Some(&self.admin_s),
                None,
            )
            .await;
        assert_eq!(res.status(), StatusCode::NO_CONTENT, "preview must start");
        let cookies = set_cookies(&res);
        let token = cookie_value(&cookies, "xp_session").unwrap();
        let admin = cookie_value(&cookies, "xp_session_admin").unwrap();
        format!("xp_session={token}; xp_session_admin={admin}")
    }

    pub async fn send_cookie(
        &self,
        method: Method,
        uri: &str,
        cookie: &str,
        body: Option<Value>,
    ) -> Response<Body> {
        let mut req = axum::http::Request::builder()
            .method(method)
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
}

/// Status, headers (without set-cookie and date) and body, for byte-identical comparisons.
pub async fn snapshot(res: Response<Body>) -> (StatusCode, Vec<(String, String)>, Vec<u8>) {
    use http_body_util::BodyExt;
    let status = res.status();
    let mut headers: Vec<(String, String)> = res
        .headers()
        .iter()
        .filter(|(k, _)| *k != header::SET_COOKIE && *k != header::DATE)
        .map(|(k, v)| (k.to_string(), v.to_str().unwrap_or("").to_string()))
        .collect();
    headers.sort();
    let body = res.into_body().collect().await.unwrap().to_bytes().to_vec();
    (status, headers, body)
}

/// Every object key anywhere in `v`.
pub fn all_keys(v: &Value, out: &mut Vec<String>) {
    match v {
        Value::Object(map) => {
            for (k, child) in map {
                out.push(k.clone());
                all_keys(child, out);
            }
        }
        Value::Array(items) => items.iter().for_each(|i| all_keys(i, out)),
        _ => {}
    }
}

pub const CLIENT_FORBIDDEN_KEYS: &[&str] = &[
    "status",
    "failure_code",
    "flags",
    "original_name",
    "probe_summary",
    "probe",
    "can_download_original",
    "number",
    "created_by",
    "uploaded_by",
    "uploader_id",
    "sha256",
    "object_key",
];

pub fn assert_no_internal_keys(v: &Value) {
    let mut keys = Vec::new();
    all_keys(v, &mut keys);
    for bad in CLIENT_FORBIDDEN_KEYS {
        assert!(
            !keys.iter().any(|k| k == bad),
            "client JSON has `{bad}`: {v}"
        );
    }
}

// ---------------------------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn client_manifest_and_version_keys_have_no_internal_fields(pool: PgPool) {
    let w = world(pool).await;
    let (status, m) = w
        .get_json(&w.manifest_uri(w.p1, w.shared_file), &w.client_s)
        .await;
    assert_eq!(status, StatusCode::OK, "{m}");
    assert_no_internal_keys(&m);
    assert_eq!(m["file_id"], json!(w.shared_file));
    assert_eq!(m["media_kind"], "video");
    assert!(!m["sources"].as_array().unwrap().is_empty());
    assert!(m["poster"]["url"].is_string());
    assert!(m["watermark"]["enabled"].is_boolean());
    let text = m.to_string();
    assert!(
        !text.contains("hero_arjun"),
        "no original file name: {text}"
    );
    assert!(!text.contains("Arjun"), "no artist name: {text}");

    // The client's delivery and brief lists have the client shape too.
    let (status, delivery) = w
        .get_json(&format!("/api/projects/{}/delivery", w.p1), &w.client_s)
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_no_internal_keys(&delivery);
    let (status, brief) = w
        .get_json(&format!("/api/projects/{}/brief", w.p1), &w.client_s)
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_no_internal_keys(&brief);

    // The studio manifest has the studio fields.
    let (status, m) = w
        .get_json(&w.manifest_uri(w.p1, w.shared_file), &w.lead_s)
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(m["original_name"], "hero_arjun_v3.mp4");
    assert_eq!(m["status"], "ready");
    assert_eq!(m["can_download_original"], true);
    let cache = w
        .call(
            Method::GET,
            &w.manifest_uri(w.p1, w.shared_file),
            &w.client_s,
            None,
        )
        .await;
    assert_eq!(cache.headers()[header::CACHE_CONTROL], "no-store");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn client_cannot_download_review_files(pool: PgPool) {
    let w = world(pool).await;
    let shared = snapshot(
        w.call(
            Method::POST,
            &w.download_uri(w.p1, w.shared_file),
            &w.client_s,
            None,
        )
        .await,
    )
    .await;
    let unknown = snapshot(
        w.call(
            Method::POST,
            &w.download_uri(w.p1, Uuid::now_v7()),
            &w.client_s,
            None,
        )
        .await,
    )
    .await;
    assert_eq!(shared.0, StatusCode::NOT_FOUND);
    assert_eq!(
        shared, unknown,
        "a shared review file is an identical 404 for a client"
    );
    assert!(w.rec.gets().is_empty(), "nothing was signed");
    assert!(w.audit("file.downloaded").await.is_empty());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn forged_ids_are_identical_404s(pool: PgPool) {
    let w = world(pool).await;
    let unknown = snapshot(
        w.call(
            Method::GET,
            &w.manifest_uri(w.p1, Uuid::now_v7()),
            &w.client_s,
            None,
        )
        .await,
    )
    .await;
    assert_eq!(unknown.0, StatusCode::NOT_FOUND);
    for (label, uri, session) in [
        (
            "P2's file via P1",
            w.manifest_uri(w.p1, w.p2_file),
            &w.client_s,
        ),
        (
            "internal file for a client",
            w.manifest_uri(w.p1, w.internal_file),
            &w.client_s,
        ),
        (
            "deleted file",
            w.manifest_uri(w.p1, w.deleted_file),
            &w.client_s,
        ),
        (
            "deleted file (studio)",
            w.manifest_uri(w.p1, w.deleted_file),
            &w.lead_s,
        ),
        (
            "P2 file via P1 (studio)",
            w.manifest_uri(w.p1, w.p2_file),
            &w.lead_s,
        ),
        (
            "unassigned project (artist)",
            w.manifest_uri(w.p2, w.p2_file),
            &w.artist_s,
        ),
        (
            "other client's project",
            w.manifest_uri(w.p1, w.shared_file),
            &w.other_client_s,
        ),
        (
            "not a uuid",
            format!("/api/projects/{}/files/nope/media", w.p1),
            &w.client_s,
        ),
        (
            "internal download for a client",
            w.download_uri(w.p1, w.internal_file),
            &w.client_s,
        ),
    ] {
        let method = if uri.ends_with("/download") {
            Method::POST
        } else {
            Method::GET
        };
        let got = snapshot(w.call(method, &uri, session, None).await).await;
        assert_eq!(got, unknown, "{label}");
    }
    assert!(w.rec.gets().is_empty(), "nothing was signed for a 404");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn manifest_urls_expire_in_one_hour_from_clock(pool: PgPool) {
    let w = world(pool).await;
    let (status, m) = w
        .get_json(&w.manifest_uri(w.p1, w.shared_file), &w.client_s)
        .await;
    assert_eq!(status, StatusCode::OK);
    let expected =
        (t0() + chrono::Duration::hours(1)).to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    assert_eq!(m["expires_at"], expected);
    let gets = w.rec.gets();
    assert!(
        gets.len() >= 3,
        "sources, poster and sprite are signed: {gets:?}"
    );
    for g in &gets {
        assert_eq!(g.ttl, Duration::from_secs(3600));
        assert_eq!(g.disposition, "inline");
        assert!(
            !g.key.ends_with("/original"),
            "playback never signs the original"
        );
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn watermark_lines_are_the_session_user_and_off_switch_works(pool: PgPool) {
    let w = world(pool).await;
    let uri = w.manifest_uri(w.p1, w.shared_file);
    let (_, m) = w.get_json(&uri, &w.client_s).await;
    assert_eq!(m["watermark"]["enabled"], true);
    assert_eq!(
        m["watermark"]["lines"],
        json!(["Riya", "riya@kestrel.com", "Kestrel Films: Spring launch"])
    );
    assert!(m["watermark"].get("previewing_as").is_none());
    let (_, m) = w.get_json(&uri, &w.lead_s).await;
    assert_eq!(
        m["watermark"]["lines"][0], "Lena",
        "the studio is watermarked too"
    );

    let project_wm = format!("/api/projects/{}/watermark", w.p1);
    let version_wm = format!(
        "/api/projects/{}/versions/{}/watermark",
        w.p1, w.shared_version
    );
    // The artist lacks watermark.manage.
    let res = w
        .call(
            Method::PUT,
            &project_wm,
            &w.artist_s,
            Some(json!({"enabled": false})),
        )
        .await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);

    let res = w
        .call(
            Method::PUT,
            &project_wm,
            &w.lead_s,
            Some(json!({"enabled": false})),
        )
        .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    let (_, m) = w.get_json(&uri, &w.client_s).await;
    assert_eq!(m["watermark"]["enabled"], false);

    let res = w
        .call(
            Method::PUT,
            &project_wm,
            &w.lead_s,
            Some(json!({"enabled": true})),
        )
        .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    let res = w
        .call(
            Method::PUT,
            &version_wm,
            &w.lead_s,
            Some(json!({"mode": "off"})),
        )
        .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    let (_, m) = w.get_json(&uri, &w.client_s).await;
    assert_eq!(m["watermark"]["enabled"], false, "version off");
    let res = w
        .call(
            Method::PUT,
            &version_wm,
            &w.lead_s,
            Some(json!({"mode": "inherit"})),
        )
        .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    let (_, m) = w.get_json(&uri, &w.client_s).await;
    assert_eq!(
        m["watermark"]["enabled"], true,
        "inherit follows the project"
    );

    let res = w
        .call(
            Method::PUT,
            &version_wm,
            &w.lead_s,
            Some(json!({"mode": "loud"})),
        )
        .await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);

    let changes = w.audit("watermark.changed").await;
    assert_eq!(changes.len(), 4, "{changes:?}");
    assert_eq!(changes[0]["before"]["watermark_enabled"], true);
    assert_eq!(changes[0]["after"]["watermark_enabled"], false);
    assert_eq!(changes[2]["after"]["watermark_mode"], "off");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn preview_watermark_names_the_real_viewer(pool: PgPool) {
    let w = world(pool).await;
    let cookie = w.preview_cookie(w.client).await;
    let res = w
        .send_cookie(
            Method::GET,
            &w.manifest_uri(w.p1, w.shared_file),
            &cookie,
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::OK);
    let m = body_json(res).await;
    assert_no_internal_keys(&m);
    assert_eq!(m["watermark"]["lines"][0], "Asha");
    assert_eq!(m["watermark"]["lines"][1], "asha@xperie.nz");
    assert_eq!(m["watermark"]["previewing_as"], "Riya");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn share_unshare_flow_and_audit(pool: PgPool) {
    let w = world(pool).await;
    let (version, file) = w.internal_version_with(3, "ready").await;
    let base = format!("/api/projects/{}/versions/{version}", w.p1);

    // Before sharing the client cannot reach it.
    let (status, _) = w.get_json(&w.manifest_uri(w.p1, file), &w.client_s).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    // Where the Lead shares, the artist cannot (`share_queue` has the whole table).
    sqlx::query("update app.projects set share_by = 'lead'")
        .execute(&w.h.db.admin)
        .await
        .unwrap();
    let res = w
        .call(Method::POST, &format!("{base}/share"), &w.artist_s, None)
        .await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);

    let (status, body) = w.h.share(&format!("{base}/share"), &w.lead_s).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, json!({"client_number": 2}));
    let (status, _) = w.get_json(&w.manifest_uri(w.p1, file), &w.client_s).await;
    assert_eq!(status, StatusCode::OK);

    let res = w
        .call(Method::POST, &format!("{base}/share"), &w.lead_s, None)
        .await;
    assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body_json(res).await["error"], "already_shared");

    let res = w
        .call(Method::POST, &format!("{base}/unshare"), &w.lead_s, None)
        .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    let (status, _) = w.get_json(&w.manifest_uri(w.p1, file), &w.client_s).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let res = w
        .call(Method::POST, &format!("{base}/unshare"), &w.lead_s, None)
        .await;
    assert_eq!(body_json(res).await["error"], "not_shared");

    // Sharing again keeps the client number.
    let (_, body) = w.h.share(&format!("{base}/share"), &w.lead_s).await;
    assert_eq!(body, json!({"client_number": 2}));

    let shared = w.audit("version.shared").await;
    assert_eq!(shared.len(), 2);
    assert_eq!(shared[0]["before"]["visibility"], "internal");
    assert_eq!(shared[0]["after"]["client_number"], 2);
    let unshared = w.audit("version.unshared").await;
    assert_eq!(unshared.len(), 1);
    assert_eq!(unshared[0]["after"]["visibility"], "internal");

    // An unknown version and another project's path are 404s.
    let res = w
        .call(
            Method::POST,
            &format!("/api/projects/{}/versions/{version}/share", w.p2),
            &w.lead_s,
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn share_refused_until_files_ready(pool: PgPool) {
    let w = world(pool).await;
    let (version, file) = w.internal_version_with(3, "processing").await;
    let uri = format!("/api/projects/{}/versions/{version}/share", w.p1);
    let res = w.call(Method::POST, &uri, &w.lead_s, None).await;
    assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body_json(res).await["error"], "files_not_ready");

    // The studio manifest of a processing file has its status and no sources.
    let (status, m) = w.get_json(&w.manifest_uri(w.p1, file), &w.lead_s).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(m["status"], "processing");
    assert_eq!(m["sources"], json!([]));

    let empty =
        w.h.studio
            .version(NewVersion::internal(w.review_ms, 4, w.lead))
            .await
            .unwrap();
    let res = w
        .call(
            Method::POST,
            &format!("/api/projects/{}/versions/{empty}/share", w.p1),
            &w.lead_s,
            None,
        )
        .await;
    assert_eq!(body_json(res).await["error"], "empty_version");
    assert!(w.audit("version.shared").await.is_empty());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn preview_cannot_write_or_download_media(pool: PgPool) {
    let w = world(pool).await;
    let cookie = w.preview_cookie(w.lead).await;
    let before = w.audit_count().await;
    let v = w.internal_version;
    for (method, uri, body) in [
        (
            Method::POST,
            format!("/api/projects/{}/versions/{v}/share", w.p1),
            None,
        ),
        (
            Method::POST,
            format!(
                "/api/projects/{}/versions/{}/unshare",
                w.p1, w.shared_version
            ),
            None,
        ),
        (
            Method::POST,
            format!("/api/projects/{}/versions/{v}/release", w.p1),
            None,
        ),
        (
            Method::PUT,
            format!("/api/projects/{}/watermark", w.p1),
            Some(json!({"enabled": false})),
        ),
        (
            Method::PUT,
            format!("/api/projects/{}/versions/{v}/watermark", w.p1),
            Some(json!({"mode": "off"})),
        ),
        (
            Method::PUT,
            format!("/api/projects/{}/media-settings", w.p1),
            Some(json!({"proxy_4k": true})),
        ),
        (Method::POST, w.download_uri(w.p1, w.shared_file), None),
        (
            Method::POST,
            format!("/api/projects/{}/uploads", w.p1),
            Some(json!({"purpose": "review", "filename": "a.mp4", "size": 10})),
        ),
    ] {
        let res = w.send_cookie(method.clone(), &uri, &cookie, body).await;
        assert_eq!(res.status(), StatusCode::FORBIDDEN, "{method} {uri}");
        assert_eq!(body_json(res).await["error"], "preview_read_only");
    }
    assert_eq!(w.audit_count().await, before, "no audit rows");
    assert!(w.rec.gets().is_empty(), "no URL was signed");
    // Viewing still works.
    let res = w
        .send_cookie(
            Method::GET,
            &w.manifest_uri(w.p1, w.shared_file),
            &cookie,
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::OK);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn download_is_audited_without_url(pool: PgPool) {
    let w = world(pool).await;
    let res = w
        .call(
            Method::POST,
            &w.download_uri(w.p1, w.shared_file),
            &w.lead_s,
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::OK);
    let body = body_json(res).await;
    let url = body["url"].as_str().unwrap().to_string();
    let expected =
        (t0() + chrono::Duration::minutes(5)).to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    assert_eq!(body["expires_at"], expected);

    let gets = w.rec.gets();
    assert_eq!(gets.len(), 1);
    assert!(gets[0].key.ends_with("/original"));
    assert_eq!(gets[0].ttl, Duration::from_secs(300));
    assert_eq!(gets[0].content_type, "video/mp4");
    assert!(
        gets[0].disposition.starts_with("attachment;")
            && gets[0].disposition.contains("hero_arjun_v3.mp4"),
        "{}",
        gets[0].disposition
    );

    let logged = w.audit("file.downloaded").await;
    assert_eq!(logged.len(), 1);
    assert_eq!(logged[0]["file_id"], json!(w.shared_file));
    assert_eq!(logged[0]["purpose"], "review");
    let all: Vec<String> = sqlx::query_scalar(
        "select data::text || coalesce(target_id::text, '') from app.audit_events",
    )
    .fetch_all(&w.h.db.admin)
    .await
    .unwrap();
    for row in all {
        assert!(
            !row.contains(&url) && !row.contains("memory://"),
            "no URL in the audit: {row}"
        );
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn studio_original_download_needs_files_view_internal(pool: PgPool) {
    let w = world(pool).await;
    let unknown = snapshot(
        w.call(
            Method::POST,
            &w.download_uri(w.p1, Uuid::now_v7()),
            &w.viewer_s,
            None,
        )
        .await,
    )
    .await;
    let res = snapshot(
        w.call(
            Method::POST,
            &w.download_uri(w.p1, w.shared_file),
            &w.viewer_s,
            None,
        )
        .await,
    )
    .await;
    assert_eq!(res, unknown, "without files.view_internal: the uniform 404");
    let (status, m) = w
        .get_json(&w.manifest_uri(w.p1, w.shared_file), &w.viewer_s)
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(m["can_download_original"], false);

    let (_, m) = w
        .get_json(&w.manifest_uri(w.p1, w.shared_file), &w.artist_s)
        .await;
    assert_eq!(m["can_download_original"], true);
    let res = w
        .call(
            Method::POST,
            &w.download_uri(w.p1, w.internal_file),
            &w.artist_s,
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(w.audit("file.downloaded").await.len(), 1);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn media_settings_need_project_edit_and_are_audited(pool: PgPool) {
    let w = world(pool).await;
    let uri = format!("/api/projects/{}/media-settings", w.p1);
    let res = w
        .call(
            Method::PUT,
            &uri,
            &w.artist_s,
            Some(json!({"proxy_4k": true})),
        )
        .await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
    let res = w
        .call(
            Method::PUT,
            &uri,
            &w.lead_s,
            Some(json!({"proxy_4k": true})),
        )
        .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    let on: bool = sqlx::query_scalar("select proxy_4k from app.projects where id = $1")
        .bind(w.p1.as_uuid())
        .fetch_one(&w.h.db.admin)
        .await
        .unwrap();
    assert!(on);
    let changes = w.audit("project.media_settings_changed").await;
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0]["before"]["proxy_4k"], false);
    assert_eq!(changes[0]["after"]["proxy_4k"], true);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn archived_project_refuses_shares_and_watermark_changes_but_allows_unshare_and_viewing(
    pool: PgPool,
) {
    let w = world(pool).await;
    let (version, _) = w.internal_version_with(3, "ready").await;
    sqlx::query("update app.projects set archived_at = now() where id = $1")
        .bind(w.p1.as_uuid())
        .execute(&w.h.db.admin)
        .await
        .unwrap();
    let res = w
        .call(
            Method::POST,
            &format!("/api/projects/{}/versions/{version}/share", w.p1),
            &w.lead_s,
            None,
        )
        .await;
    assert_eq!(body_json(res).await["error"], "project_archived");
    let res = w
        .call(
            Method::PUT,
            &format!("/api/projects/{}/media-settings", w.p1),
            &w.lead_s,
            Some(json!({"proxy_4k": true})),
        )
        .await;
    assert_eq!(body_json(res).await["error"], "project_archived");
    let res = w
        .call(
            Method::PUT,
            &format!("/api/projects/{}/watermark", w.p1),
            &w.lead_s,
            Some(json!({"enabled": false})),
        )
        .await;
    // Gate 3 (B-9): an archived project changes nothing, its watermark included.
    assert_eq!(body_json(res).await["error"], "project_archived");
    let res = w
        .call(
            Method::POST,
            &format!(
                "/api/projects/{}/versions/{}/unshare",
                w.p1, w.shared_version
            ),
            &w.lead_s,
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    let (status, _) = w
        .get_json(&w.manifest_uri(w.p1, w.internal_file), &w.lead_s)
        .await;
    assert_eq!(status, StatusCode::OK);
    let res = w
        .call(
            Method::POST,
            &w.download_uri(w.p1, w.internal_file),
            &w.lead_s,
            None,
        )
        .await;
    assert_eq!(
        res.status(),
        StatusCode::OK,
        "downloads still work when archived"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn studio_internal_review_has_the_client_watermark(pool: PgPool) {
    // Plan 3B D12 (product call b): internal studio review carries the same overlay as the
    // client's, built the same way from the viewer's own name, contact and the project label.
    let w = world(pool).await;
    let label = "Kestrel Films: Spring launch";
    // A client on the shared version, an artist on the same file and on an internal version.
    let (_, client) = w
        .get_json(&w.manifest_uri(w.p1, w.shared_file), &w.client_s)
        .await;
    let (_, artist_shared) = w
        .get_json(&w.manifest_uri(w.p1, w.shared_file), &w.artist_s)
        .await;
    let (status, artist_internal) = w
        .get_json(&w.manifest_uri(w.p1, w.internal_file), &w.artist_s)
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        client["watermark"],
        json!({"enabled": true, "lines": ["Riya", "riya@kestrel.com", label]})
    );
    let artist_mark = json!({"enabled": true, "lines": ["Arjun", "arjun@xperie.nz", label]});
    assert_eq!(artist_shared["watermark"], artist_mark);
    assert_eq!(
        artist_internal["watermark"], artist_mark,
        "an internal version is watermarked like a shared one"
    );

    // A version set to `off` switches it off for everyone who sees that version.
    let off = |v: Uuid| {
        (
            format!("/api/projects/{}/versions/{v}/watermark", w.p1),
            json!({"mode": "off"}),
        )
    };
    for v in [w.shared_version, w.internal_version] {
        let (uri, body) = off(v);
        let res = w.call(Method::PUT, &uri, &w.lead_s, Some(body)).await;
        assert_eq!(res.status(), StatusCode::NO_CONTENT);
    }
    for (file, s) in [
        (w.shared_file, &w.client_s),
        (w.shared_file, &w.artist_s),
        (w.internal_file, &w.artist_s),
    ] {
        let (_, m) = w.get_json(&w.manifest_uri(w.p1, file), s).await;
        assert_eq!(m["watermark"]["enabled"], false, "{m}");
    }
}
