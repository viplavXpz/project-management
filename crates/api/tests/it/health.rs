use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use api::config::StorageProvider;
use api::error::ApiError;
use api::{AppState, Config, ConfigError, build_app};
use async_trait::async_trait;
use axum::{
    body::Body,
    http::{Request, StatusCode},
    response::IntoResponse,
};
use chrono::{DateTime, TimeZone, Utc};
use domain::clock::FixedClock;
use http_body_util::BodyExt;
use providers::{CaptureEmail, FakeWhatsApp};
use sqlx::PgPool;
use storage::{
    Disposition, MemoryStore, ObjectMeta, ObjectStore, PartInfo, Presigned, StorageError,
};
use tower::ServiceExt;

fn app_with_store(pool: PgPool, storage: Arc<dyn ObjectStore>) -> axum::Router {
    build_app(AppState {
        live: api::live::Hub::new(pool.clone()),
        db: pool,
        config: Arc::new(Config::test_default()),
        clock: Arc::new(FixedClock::new(
            Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap(),
        )),
        email: Arc::new(CaptureEmail::new()),
        whatsapp: Arc::new(FakeWhatsApp::new()),
        google: Arc::new(auth::google::UnconfiguredVerifier),
        storage,
        sales: std::sync::Arc::new(api::sales_deps::SalesDeps::fake()),
        assistant: api::state::AssistantDeps::not_configured(),
    })
}

async fn get_json(app: axum::Router, uri: &str) -> (StatusCode, String) {
    let res = app
        .oneshot(Request::get(uri).body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (status, String::from_utf8(bytes.to_vec()).unwrap())
}

#[sqlx::test]
async fn health_reports_db_ok(pool: PgPool) {
    let app = app_with_store(pool, Arc::new(MemoryStore::new()));
    let (status, body) = get_json(app, "/api/health").await;
    assert_eq!(status, StatusCode::OK);
    let body: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(body, serde_json::json!({"status": "ok", "db": "ok"}));
}

/// The detail every failing call carries: a stand-in for a URL or credential that must
/// never reach a response body.
const DETAIL: &str = "head: https://s3.example.com/bucket?X-Amz-Signature=deadbeef";

/// A store that is down: every call fails (or, with `hang`, never answers).
#[derive(Default)]
struct DownStore {
    hang: bool,
    /// How many `HEAD`s it was asked for.
    heads: std::sync::atomic::AtomicUsize,
}

impl DownStore {
    async fn fail<T>(&self) -> Result<T, StorageError> {
        if self.hang {
            tokio::time::sleep(Duration::from_secs(3600)).await;
        }
        Err(StorageError::Unavailable(DETAIL.into()))
    }
}

#[async_trait]
impl ObjectStore for DownStore {
    async fn create_multipart(&self, _: &str, _: &str) -> Result<String, StorageError> {
        self.fail().await
    }
    async fn presign_part(
        &self,
        _: &str,
        _: &str,
        _: u32,
        _: u64,
        _: Duration,
        _: DateTime<Utc>,
    ) -> Result<Presigned, StorageError> {
        self.fail().await
    }
    async fn list_parts(&self, _: &str, _: &str) -> Result<Vec<PartInfo>, StorageError> {
        self.fail().await
    }
    async fn complete_multipart(
        &self,
        _: &str,
        _: &str,
        _: &[PartInfo],
    ) -> Result<(), StorageError> {
        self.fail().await
    }
    async fn abort_multipart(&self, _: &str, _: &str) -> Result<(), StorageError> {
        self.fail().await
    }
    async fn head(&self, _: &str) -> Result<Option<ObjectMeta>, StorageError> {
        self.heads.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.fail().await
    }
    async fn presign_get(
        &self,
        _: &str,
        _: Duration,
        _: DateTime<Utc>,
        _: &str,
        _: Disposition,
    ) -> Result<Presigned, StorageError> {
        self.fail().await
    }
    async fn get_range(&self, _: &str, _: u64, _: u64) -> Result<bytes::Bytes, StorageError> {
        self.fail().await
    }
    async fn put_file(&self, _: &str, _: &Path, _: &str) -> Result<(), StorageError> {
        self.fail().await
    }
    async fn delete(&self, _: &str) -> Result<(), StorageError> {
        self.fail().await
    }
}

#[sqlx::test]
async fn ready_reports_db_and_storage_ok(pool: PgPool) {
    let app = app_with_store(pool, Arc::new(MemoryStore::new()));
    let (status, body) = get_json(app, "/api/health/ready").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let body: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(
        body,
        serde_json::json!({"status": "ok", "db": "ok", "storage": "ok"})
    );
}

#[sqlx::test]
async fn ready_reports_storage_down(pool: PgPool) {
    // The liveness check stays storage-independent.
    let app = app_with_store(pool.clone(), Arc::new(DownStore::default()));
    let (status, _) = get_json(app.clone(), "/api/health").await;
    assert_eq!(status, StatusCode::OK);

    let (status, body) = get_json(app, "/api/health/ready").await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    let json: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(
        json,
        serde_json::json!({"status": "unavailable", "db": "ok", "storage": "unavailable"})
    );
    assert!(!body.contains("X-Amz"), "{body}");
}

#[sqlx::test]
async fn ready_gives_up_on_a_hanging_store(pool: PgPool) {
    let app = app_with_store(
        pool,
        Arc::new(DownStore {
            hang: true,
            ..Default::default()
        }),
    );
    let started = std::time::Instant::now();
    let (status, body) = get_json(app, "/api/health/ready").await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
    assert!(body.contains(r#""storage":"unavailable""#), "{body}");
    let took = started.elapsed();
    assert!(
        took >= Duration::from_millis(3900) && took < Duration::from_secs(5),
        "OPS-17: the storage probe waits about 4 s (a 2 s limit flapped on a slow object store) and ends before the watchdog gives up at 5 s, took {took:?}"
    );
}

/// SEC-7: the public readiness check probes the object store (a billable `HEAD`) and the
/// database at most once per 5 s, however often it is asked.
#[sqlx::test]
async fn ready_probes_at_most_once_per_interval(pool: PgPool) {
    let store = Arc::new(DownStore::default());
    let app = app_with_store(pool, store.clone());
    for _ in 0..5 {
        let (status, body) = get_json(app.clone(), "/api/health/ready").await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
        assert!(body.contains(r#""storage":"unavailable""#), "{body}");
    }
    assert_eq!(store.heads.load(std::sync::atomic::Ordering::SeqCst), 1);
}

#[tokio::test]
async fn storage_errors_never_leak_detail() {
    for e in [
        StorageError::Unavailable(DETAIL.into()),
        StorageError::Rejected(DETAIL.into()),
        StorageError::NoSuchUpload,
    ] {
        let res = ApiError::from(e.clone()).into_response();
        assert_eq!(res.status(), StatusCode::SERVICE_UNAVAILABLE, "{e:?}");
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        assert_eq!(&bytes[..], br#"{"error":"storage_unavailable"}"#, "{e:?}");
    }
    // A missing object is the uniform not-found.
    let res = ApiError::from(StorageError::NotFound).into_response();
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    assert_eq!(&bytes[..], br#"{"error":"not_found"}"#);
}

// ---------------------------------------------------------------------------------------------
// Configuration
// ---------------------------------------------------------------------------------------------

const STORAGE_VARS: [(&str, &str); 7] = [
    ("STORAGE_ENDPOINT", "http://garage:3900"),
    ("STORAGE_PUBLIC_ENDPOINT", "http://localhost:3900"),
    ("STORAGE_REGION", "garage"),
    ("STORAGE_BUCKET", "xperienz-dev"),
    ("STORAGE_ACCESS_KEY_ID", "GK-test-key"),
    ("STORAGE_SECRET_ACCESS_KEY", "storage-secret-value"),
    ("STORAGE_PATH_STYLE", "true"),
];

/// A valid local configuration with S3 storage, plus `extra` (an empty value means unset,
/// `None` removes the variable).
fn config(extra: &[(&'static str, Option<&'static str>)]) -> Result<Config, ConfigError> {
    let mut vars: HashMap<&str, &str> = HashMap::from([
        ("APP_DATABASE_URL", "postgres://unused"),
        ("APP_ORIGIN", "http://localhost:5173"),
        ("OTP_HMAC_SECRET", "test-secret-test-secret-test-secret-00"),
    ]);
    vars.extend(STORAGE_VARS);
    for (k, v) in extra {
        match v {
            Some(v) => vars.insert(k, v),
            None => vars.remove(k),
        };
    }
    Config::from_lookup(|k| vars.get(k).map(|v| v.to_string()))
}

#[test]
fn config_requires_storage_values() {
    let c = config(&[]).expect("complete storage settings are valid");
    assert_eq!(c.storage_provider, StorageProvider::S3);
    let s3 = c.s3_config();
    assert_eq!(s3.endpoint, "http://garage:3900");
    assert_eq!(s3.public_endpoint, "http://localhost:3900");
    assert_eq!(s3.region, "garage");
    assert_eq!(s3.bucket, "xperienz-dev");
    assert_eq!(s3.access_key_id, "GK-test-key");
    assert_eq!(s3.secret_access_key, "storage-secret-value");
    assert!(s3.path_style);
    // The secret stays out of Debug output.
    assert!(!format!("{c:?}").contains("storage-secret-value"));

    // S3 is the default provider: every value is required, and empty or blank is missing.
    for (name, _) in STORAGE_VARS
        .iter()
        .filter(|(n, _)| *n != "STORAGE_PATH_STYLE")
    {
        for absent in [None, Some(""), Some("  ")] {
            let r = config(&[(name, absent)]);
            assert!(
                matches!(r, Err(ConfigError::Missing(n)) if n == *name),
                "{name}={absent:?}: {r:?}"
            );
        }
    }
    // Values are trimmed; path style defaults to true and can be switched off.
    let c = config(&[
        ("STORAGE_PROVIDER", Some(" s3 ")),
        ("STORAGE_BUCKET", Some(" xperienz-dev\r")),
        ("STORAGE_PATH_STYLE", None),
    ])
    .unwrap();
    assert_eq!(c.s3_config().bucket, "xperienz-dev");
    assert!(c.s3_config().path_style);
    let c = config(&[("STORAGE_PATH_STYLE", Some("false"))]).unwrap();
    assert!(!c.s3_config().path_style);
    // Malformed values are refused with the variable's name.
    for (name, bad) in [
        ("STORAGE_PROVIDER", "b2"),
        ("STORAGE_PATH_STYLE", "yes"),
        ("STORAGE_ENDPOINT", "garage:3900"),
        ("STORAGE_PUBLIC_ENDPOINT", "ftp://localhost:3900"),
    ] {
        let r = config(&[(name, Some(bad))]);
        assert!(
            matches!(r, Err(ConfigError::Invalid(n, _)) if n == name),
            "{name}={bad}: {r:?}"
        );
    }
    // The memory provider needs none of them.
    let mut none: Vec<(&'static str, Option<&'static str>)> =
        STORAGE_VARS.iter().map(|(n, _)| (*n, None)).collect();
    none.push(("STORAGE_PROVIDER", Some("memory")));
    let c = config(&none).unwrap();
    assert_eq!(c.storage_provider, StorageProvider::Memory);
}

#[test]
fn memory_storage_refused_on_public_origin() {
    let memory = Some("memory");
    let public = [
        ("APP_ORIGIN", Some("https://portal.xperie.nz")),
        ("ALLOW_FAKE_PROVIDERS", Some("1")),
    ];
    // Memory storage loses every upload on restart: never on a public origin, and the
    // fake-provider opt-in does not change that.
    let r = config(&[public[0], public[1], ("STORAGE_PROVIDER", memory)]);
    assert!(
        matches!(r, Err(ConfigError::Invalid("STORAGE_PROVIDER", _))),
        "{r:?}"
    );
    // Not on a plain-http non-local origin either.
    let r = config(&[
        ("APP_ORIGIN", Some("http://portal.xperie.nz")),
        ("STORAGE_PROVIDER", memory),
    ]);
    assert!(
        matches!(r, Err(ConfigError::Invalid("STORAGE_PROVIDER", _))),
        "{r:?}"
    );
    // S3 on the public origin is fine (with an https public endpoint for the browser) ...
    let r = config(&[
        public[0],
        public[1],
        (
            "STORAGE_PUBLIC_ENDPOINT",
            Some("https://s3.eu-central-003.backblazeb2.com"),
        ),
    ]);
    assert!(r.is_ok(), "{r:?}");
    // ... but an http public endpoint would be blocked as mixed content on an https page.
    let r = config(&[public[0], public[1]]);
    assert!(
        matches!(r, Err(ConfigError::Invalid("STORAGE_PUBLIC_ENDPOINT", _))),
        "{r:?}"
    );
    // Local origins may use memory storage.
    for origin in [
        "http://localhost:5173",
        "https://localhost:8443",
        "http://127.0.0.1:8080",
    ] {
        let r = config(&[("APP_ORIGIN", Some(origin)), ("STORAGE_PROVIDER", memory)]);
        assert!(r.is_ok(), "{origin}: {r:?}");
    }
    // Tests run on memory storage.
    assert_eq!(
        Config::test_default().storage_provider,
        StorageProvider::Memory
    );
}
