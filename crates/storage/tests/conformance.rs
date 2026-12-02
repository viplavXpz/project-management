//! Conformance suite for `ObjectStore`.
//!
//! The S3 tests run against `STORAGE_*` from the environment (or `.env`), which defaults to the
//! local Garage container: start it with `powershell -File scripts/dev-storage.ps1`
//! (or `sh deploy/garage/init.sh`). The same contract cases also run against `MemoryStore`.
//! Every test works under its own random key prefix and deletes what it wrote.

use std::path::PathBuf;
use std::time::Duration;

use chrono::Utc;
use storage::{
    Disposition, MemoryStore, ObjectStore, PartInfo, S3Config, S3Store, StorageError,
    dev_app_origins, is_local_endpoint,
};

const MIB: usize = 1024 * 1024;

fn env_or(name: &str, default: &str) -> String {
    std::env::var(name)
        .ok()
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| default.to_string())
}

fn s3_config() -> S3Config {
    let _ = dotenvy::dotenv();
    S3Config {
        endpoint: env_or("STORAGE_ENDPOINT", "http://localhost:3900"),
        public_endpoint: env_or("STORAGE_PUBLIC_ENDPOINT", "http://localhost:3900"),
        region: env_or("STORAGE_REGION", "garage"),
        bucket: env_or("STORAGE_BUCKET", "xperienz-dev"),
        access_key_id: env_or("STORAGE_ACCESS_KEY_ID", "GK0000000000000000000000de"),
        secret_access_key: env_or(
            "STORAGE_SECRET_ACCESS_KEY",
            "dededededededededededededededededededededededededededededededede",
        ),
        path_style: env_or("STORAGE_PATH_STYLE", "true") != "false",
    }
}

/// The S3 store, or a panic that says how to start Garage.
async fn s3() -> (S3Store, S3Config) {
    let cfg = s3_config();
    let probe = reqwest::Client::new()
        .get(&cfg.endpoint)
        .timeout(Duration::from_secs(3))
        .send()
        .await;
    if probe.is_err() {
        panic!(
            "object storage at {} is unreachable: start Garage: scripts/dev-storage.ps1",
            cfg.endpoint
        );
    }
    let store = S3Store::new(&cfg).await.expect("S3Store::new");
    (store, cfg)
}

fn prefix() -> String {
    format!("conformance/{}", uuid::Uuid::now_v7())
}

/// Deterministic, position-dependent bytes so a misplaced part shows up in comparisons.
fn pattern(len: usize, seed: u8) -> Vec<u8> {
    (0..len)
        .map(|i| (i as u32).wrapping_mul(31).wrapping_add(seed as u32) as u8)
        .collect()
}

/// How a test "uploads" a part: a browser-like PUT to the presigned URL (S3), or
/// `MemoryStore::accept_part` (the in-memory store's URLs are stand-ins).
enum Backend {
    S3(S3Store, reqwest::Client),
    Memory(MemoryStore),
}

impl Backend {
    fn store(&self) -> &dyn ObjectStore {
        match self {
            Backend::S3(s, _) => s,
            Backend::Memory(m) => m,
        }
    }

    async fn put_part(&self, key: &str, upload_id: &str, part: u32, bytes: Vec<u8>) {
        let presigned = self
            .store()
            .presign_part(
                key,
                upload_id,
                part,
                u64::try_from(bytes.len()).unwrap(),
                Duration::from_secs(600),
                Utc::now(),
            )
            .await
            .expect("presign_part");
        assert_eq!(presigned.method, "PUT");
        match self {
            Backend::S3(_, http) => {
                let res = http
                    .put(&presigned.url)
                    .body(bytes)
                    .send()
                    .await
                    .expect("PUT part");
                assert!(res.status().is_success(), "PUT part: {}", res.status());
                assert!(
                    res.headers().get("etag").is_some(),
                    "part PUT returns an ETag"
                );
            }
            Backend::Memory(m) => {
                assert!(presigned.url.starts_with("memory://"));
                m.accept_part(key, upload_id, part, &bytes);
            }
        }
    }
}

async fn case_multipart_roundtrip(b: &Backend) {
    let store = b.store();
    let key = format!("{}/original", prefix());
    let parts = [pattern(16 * MIB, 1), pattern(16 * MIB, 2), vec![0xAB]];
    let upload_id = store
        .create_multipart(&key, "video/quicktime")
        .await
        .expect("create");
    for (i, p) in parts.iter().enumerate() {
        b.put_part(&key, &upload_id, i as u32 + 1, p.clone()).await;
    }
    let listed = store.list_parts(&key, &upload_id).await.expect("list");
    assert_eq!(
        listed
            .iter()
            .map(|p| (p.number, p.size))
            .collect::<Vec<_>>(),
        vec![(1, 16 * MIB as u64), (2, 16 * MIB as u64), (3, 1)]
    );
    store
        .complete_multipart(&key, &upload_id, &listed)
        .await
        .expect("complete");
    let meta = store
        .head(&key)
        .await
        .expect("head")
        .expect("object exists");
    assert_eq!(meta.size, 32 * MIB as u64 + 1);
    assert_eq!(meta.content_type.as_deref(), Some("video/quicktime"));
    assert!(meta.etag.is_some());
    // A range across the first part boundary, and the final byte.
    let start = 16 * MIB as u64 - 2;
    let got = store
        .get_range(&key, start, start + 3)
        .await
        .expect("range");
    let mut want = parts[0][16 * MIB - 2..].to_vec();
    want.extend_from_slice(&parts[1][..2]);
    assert_eq!(got.as_ref(), want.as_slice());
    let last = store
        .get_range(&key, 32 * MIB as u64, 32 * MIB as u64)
        .await
        .expect("last byte");
    assert_eq!(last.as_ref(), &[0xAB]);
    store.delete(&key).await.expect("delete");
    assert!(store.head(&key).await.expect("head").is_none());
}

async fn case_list_parts(b: &Backend) {
    let store = b.store();
    let key = format!("{}/original", prefix());
    let upload_id = store
        .create_multipart(&key, "image/png")
        .await
        .expect("create");
    for n in 1..=5u32 {
        b.put_part(&key, &upload_id, n, vec![n as u8; n as usize])
            .await;
    }
    let listed = store.list_parts(&key, &upload_id).await.expect("list");
    assert_eq!(
        listed
            .iter()
            .map(|p| (p.number, p.size))
            .collect::<Vec<_>>(),
        vec![(1, 1), (2, 2), (3, 3), (4, 4), (5, 5)]
    );
    assert!(listed.iter().all(|p| !p.etag.is_empty()));
    store
        .abort_multipart(&key, &upload_id)
        .await
        .expect("abort");
}

async fn case_complete_with_missing_part(b: &Backend) {
    let store = b.store();
    let key = format!("{}/original", prefix());
    let upload_id = store
        .create_multipart(&key, "image/png")
        .await
        .expect("create");
    b.put_part(&key, &upload_id, 1, vec![1; 16]).await;
    let mut parts = store.list_parts(&key, &upload_id).await.expect("list");
    parts.push(PartInfo {
        number: 2,
        size: 16,
        etag: "\"0123456789abcdef0123456789abcdef\"".into(),
    });
    let err = store
        .complete_multipart(&key, &upload_id, &parts)
        .await
        .expect_err("a missing part must fail");
    assert!(matches!(err, StorageError::Rejected(_)), "got {err:?}");
    assert!(store.head(&key).await.expect("head").is_none());
    store
        .abort_multipart(&key, &upload_id)
        .await
        .expect("abort");
}

async fn case_abort_then_list(b: &Backend) {
    let store = b.store();
    let key = format!("{}/original", prefix());
    let upload_id = store
        .create_multipart(&key, "image/png")
        .await
        .expect("create");
    b.put_part(&key, &upload_id, 1, vec![7; 8]).await;
    store
        .abort_multipart(&key, &upload_id)
        .await
        .expect("abort");
    let err = store
        .list_parts(&key, &upload_id)
        .await
        .expect_err("aborted upload");
    assert!(matches!(err, StorageError::NoSuchUpload), "got {err:?}");
    // Aborting again (or an unknown upload) is not an error.
    store
        .abort_multipart(&key, &upload_id)
        .await
        .expect("abort twice");
}

async fn case_put_file(b: &Backend, size: usize, expect_multipart: bool) {
    let store = b.store();
    let key = format!("{}/r/1/proxy.mp4", prefix());
    let path = temp_file(&pattern(size, 9));
    store
        .put_file(&key, &path, "video/mp4")
        .await
        .expect("put_file");
    let _ = std::fs::remove_file(&path);
    let meta = store
        .head(&key)
        .await
        .expect("head")
        .expect("object exists");
    assert_eq!(meta.size, size as u64);
    assert_eq!(meta.content_type.as_deref(), Some("video/mp4"));
    let etag = meta.etag.unwrap_or_default();
    assert_eq!(
        etag.trim_matches('"').contains('-'),
        expect_multipart,
        "multipart objects have an ETag ending in -<parts>: {etag}"
    );
    let tail = store
        .get_range(&key, size as u64 - 4, size as u64 - 1)
        .await
        .expect("tail");
    assert_eq!(tail.as_ref(), &pattern(size, 9)[size - 4..]);
    store.delete(&key).await.expect("delete");
}

async fn case_delete_missing(b: &Backend) {
    let key = format!("{}/never-written", prefix());
    b.store().delete(&key).await.expect("delete missing is Ok");
}

async fn case_head_missing(b: &Backend) {
    let key = format!("{}/never-written", prefix());
    assert!(b.store().head(&key).await.expect("head").is_none());
    let err = b
        .store()
        .get_range(&key, 0, 9)
        .await
        .expect_err("missing object");
    assert!(matches!(err, StorageError::NotFound), "got {err:?}");
}

fn temp_file(bytes: &[u8]) -> PathBuf {
    let path = std::env::temp_dir().join(format!("xp-storage-{}", uuid::Uuid::now_v7()));
    std::fs::write(&path, bytes).expect("write temp file");
    path
}

fn s3_backend(store: S3Store) -> Backend {
    Backend::S3(store, reqwest::Client::new())
}

// ---- S3 (Garage by default) ---------------------------------------------------------------

#[tokio::test]
async fn multipart_roundtrip_three_parts() {
    let (store, _) = s3().await;
    case_multipart_roundtrip(&s3_backend(store)).await;
}

#[tokio::test]
async fn list_parts_paginates() {
    let (store, _) = s3().await;
    // Two parts per page, so five parts take three ListParts calls.
    case_list_parts(&s3_backend(store.with_list_parts_page_size(2))).await;
}

#[tokio::test]
async fn complete_with_missing_part_fails() {
    let (store, _) = s3().await;
    case_complete_with_missing_part(&s3_backend(store)).await;
}

#[tokio::test]
async fn abort_then_list_is_no_such_upload() {
    let (store, _) = s3().await;
    case_abort_then_list(&s3_backend(store)).await;
}

#[tokio::test]
async fn presigned_part_url_expires() {
    let (store, _) = s3().await;
    let key = format!("{}/original", prefix());
    let upload_id = store
        .create_multipart(&key, "image/png")
        .await
        .expect("create");
    let presigned = store
        .presign_part(&key, &upload_id, 1, 4, Duration::from_secs(1), Utc::now())
        .await
        .expect("presign");
    tokio::time::sleep(Duration::from_secs(2)).await;
    let res = reqwest::Client::new()
        .put(&presigned.url)
        .body(vec![1u8; 4])
        .send()
        .await
        .expect("PUT");
    // AWS answers 403 (AccessDenied, "Request has expired"), Backblaze B2 answers 401 and Garage
    // v2.5 answers 400 (InvalidRequest, "Date is too old"). All refuse the PUT, and browser code
    // must treat a 400, 401 or 403 on a presigned URL the same way: sign again.
    let status = res.status().as_u16();
    assert!(
        status == 403 || status == 401 || status == 400,
        "expired URL must be refused: {status}"
    );
    assert!(
        store
            .list_parts(&key, &upload_id)
            .await
            .expect("list")
            .is_empty()
    );
    store
        .abort_multipart(&key, &upload_id)
        .await
        .expect("abort");
}

#[tokio::test]
async fn presigned_get_supports_range_and_disposition() {
    let (store, _) = s3().await;
    let key = format!("{}/original", prefix());
    let body = pattern(100, 3);
    let path = temp_file(&body);
    store
        .put_file(&key, &path, "application/octet-stream")
        .await
        .expect("put");
    let _ = std::fs::remove_file(&path);
    let disposition = Disposition::Attachment {
        ascii: "Hero cut v2.mov".into(),
        utf8: "Héro cut v2.mov".into(),
    };
    let expected_disposition = disposition.header_value();
    let now = Utc::now();
    let presigned = store
        .presign_get(
            &key,
            Duration::from_secs(300),
            now,
            "video/quicktime",
            disposition,
        )
        .await
        .expect("presign_get");
    assert_eq!(presigned.method, "GET");
    assert_eq!(presigned.expires_at, now + chrono::Duration::seconds(300));
    let http = reqwest::Client::new();
    let res = http
        .get(&presigned.url)
        .header("range", "bytes=0-9")
        .send()
        .await
        .expect("GET");
    assert_eq!(res.status().as_u16(), 206);
    assert_eq!(res.headers()["content-range"], "bytes 0-9/100");
    let got = res.bytes().await.expect("body");
    assert_eq!(got.as_ref(), &body[..10]);
    // The overrides on a whole-object GET (downloads). Garage v2.5 applies
    // `response-content-*` only to 200 responses, not to 206 (recorded gap; B2 applies them to
    // both). Ranged reads are playback, so writers must store the right Content-Type on the
    // object itself and never rely on the override for ranged requests.
    let res = http.get(&presigned.url).send().await.expect("GET");
    assert_eq!(res.status().as_u16(), 200);
    let h = res.headers().clone();
    assert_eq!(h["content-type"], "video/quicktime");
    assert_eq!(
        h["content-disposition"].to_str().unwrap(),
        expected_disposition
    );
    assert_eq!(res.bytes().await.expect("body").as_ref(), body.as_slice());
    store.delete(&key).await.expect("delete");
}

#[tokio::test]
async fn ranged_get_carries_the_stored_content_type() {
    let (store, _) = s3().await;
    let key = format!("{}/r/1/proxy.mp4", prefix());
    let path = temp_file(&pattern(64, 5));
    store.put_file(&key, &path, "video/mp4").await.expect("put");
    let _ = std::fs::remove_file(&path);
    let presigned = store
        .presign_get(
            &key,
            Duration::from_secs(60),
            Utc::now(),
            "video/mp4",
            Disposition::Inline,
        )
        .await
        .expect("presign_get");
    let res = reqwest::Client::new()
        .get(&presigned.url)
        .header("range", "bytes=8-15")
        .send()
        .await
        .expect("GET");
    assert_eq!(res.status().as_u16(), 206);
    assert_eq!(res.headers()["content-type"], "video/mp4");
    assert_eq!(
        res.bytes().await.expect("body").as_ref(),
        &pattern(64, 5)[8..16]
    );
    store.delete(&key).await.expect("delete");
}

/// The app origin the CORS test checks: `STORAGE_TEST_ORIGIN` (for B2, `https://<APP_HOST>`),
/// default `http://localhost:5173`.
fn test_origin() -> String {
    env_or("STORAGE_TEST_ORIGIN", "http://localhost:5173")
        .trim_end_matches('/')
        .to_string()
}

/// On a local store (Garage) the test sets the bucket's rules itself: the dev origins
/// (`storage::dev_app_origins`, as `scripts/dev-storage.ps1` sets them, so it never narrows them), the
/// test origin and `STORAGE_CORS_ORIGINS` (a local stack's https origin), so the shared dev
/// bucket keeps every origin it had. On a remote store (B2) `ensure_bucket_dev` is refused and
/// the test checks the bucket's existing rules instead.
#[tokio::test]
async fn cors_preflight_allows_app_origin_put_and_get() {
    let (store, cfg) = s3().await;
    let origin = test_origin();
    if is_local_endpoint(&cfg.endpoint) {
        let mut origins = dev_app_origins();
        for extra in env_or("STORAGE_CORS_ORIGINS", "")
            .split(',')
            .map(|o| o.trim().trim_end_matches('/'))
            .chain([origin.as_str()])
        {
            if !extra.is_empty() && !origins.iter().any(|o| o == extra) {
                origins.push(extra.to_string());
            }
        }
        let origins: Vec<&str> = origins.iter().map(String::as_str).collect();
        store
            .ensure_bucket_dev(&origins)
            .await
            .expect("ensure_bucket_dev");
    } else {
        assert!(
            matches!(
                store.ensure_bucket_dev(&[origin.as_str()]).await,
                Err(StorageError::Rejected(m)) if m.contains("is not a local endpoint")
            ),
            "dev bucket set-up is refused on a remote store"
        );
    }
    let key = format!("{}/original", prefix());
    let url = format!(
        "{}/{}/{}",
        cfg.public_endpoint.trim_end_matches('/'),
        cfg.bucket,
        key
    );
    let http = reqwest::Client::new();
    for (method, headers) in [("PUT", "content-type"), ("GET", "range")] {
        let res = http
            .request(reqwest::Method::OPTIONS, &url)
            .header("origin", &origin)
            .header("access-control-request-method", method)
            .header("access-control-request-headers", headers)
            .send()
            .await
            .expect("OPTIONS");
        assert!(
            res.status().is_success(),
            "preflight {method}: {}",
            res.status()
        );
        assert_eq!(
            res.headers()["access-control-allow-origin"],
            origin.as_str()
        );
        let methods = res.headers()["access-control-allow-methods"]
            .to_str()
            .unwrap()
            .to_ascii_uppercase();
        assert!(methods.contains(method), "allowed methods: {methods}");
    }
    let foreign = http
        .request(reqwest::Method::OPTIONS, &url)
        .header("origin", "https://evil.example")
        .header("access-control-request-method", "PUT")
        .send()
        .await
        .expect("OPTIONS");
    // Refused: Garage answers 403 (with `Access-Control-Allow-Origin: *` on the error body, so
    // the check is the status); a store may instead answer 200 without the allow header.
    let foreign_allowed = foreign.status().is_success()
        && foreign
            .headers()
            .get("access-control-allow-origin")
            .is_some_and(|v| v == "https://evil.example" || v == "*");
    assert!(
        !foreign_allowed,
        "a foreign origin is not allowed: {}",
        foreign.status()
    );
    // The browser needs the part ETag, so it must be exposed on the actual response.
    let path = temp_file(b"cors");
    store
        .put_file(&key, &path, "text/plain")
        .await
        .expect("put");
    let _ = std::fs::remove_file(&path);
    let presigned = store
        .presign_get(
            &key,
            Duration::from_secs(60),
            Utc::now(),
            "text/plain",
            Disposition::Inline,
        )
        .await
        .expect("presign_get");
    let res = http
        .get(&presigned.url)
        .header("origin", &origin)
        .send()
        .await
        .expect("GET");
    assert!(res.status().is_success());
    assert_eq!(
        res.headers()["access-control-allow-origin"],
        origin.as_str()
    );
    let exposed = res.headers()["access-control-expose-headers"]
        .to_str()
        .unwrap()
        .to_ascii_lowercase();
    assert!(exposed.contains("etag"), "exposed headers: {exposed}");
    store.delete(&key).await.expect("delete");
}

#[tokio::test]
async fn put_file_large_uses_multipart() {
    let (store, _) = s3().await;
    case_put_file(&s3_backend(store), 64 * MIB + 1, true).await;
}

#[tokio::test]
async fn delete_missing_is_ok() {
    let (store, _) = s3().await;
    case_delete_missing(&s3_backend(store)).await;
}

#[tokio::test]
async fn head_missing_is_none() {
    let (store, _) = s3().await;
    case_head_missing(&s3_backend(store)).await;
}

// ---- In-memory store: the same contract ---------------------------------------------------

#[tokio::test]
async fn memory_store_matches_contract() {
    let b = Backend::Memory(MemoryStore::new());
    case_multipart_roundtrip(&b).await;
    case_list_parts(&b).await;
    case_complete_with_missing_part(&b).await;
    case_abort_then_list(&b).await;
    case_put_file(&b, 1000, false).await;
    case_put_file(&b, 64 * MIB + 1, true).await;
    case_delete_missing(&b).await;
    case_head_missing(&b).await;

    // Test helpers used by the API tests.
    let Backend::Memory(m) = &b else {
        unreachable!()
    };
    m.put_object("a/b", b"hello");
    assert_eq!(m.object("a/b").as_deref(), Some(&b"hello"[..]));
    let meta = m.head("a/b").await.expect("head").expect("exists");
    assert_eq!(meta.size, 5);
    let now = Utc::now();
    let url = m
        .presign_get(
            "a/b",
            Duration::from_secs(60),
            now,
            "text/plain",
            Disposition::Inline,
        )
        .await
        .expect("presign_get");
    assert!(url.url.starts_with("memory://"));
    assert_eq!(url.expires_at, now + chrono::Duration::seconds(60));
    assert_eq!(
        m.get_range("a/b", 1, 3).await.expect("range").as_ref(),
        b"ell"
    );
}

// ---- Content-Disposition encoding (RFC 6266 / RFC 5987) -----------------------------------

#[test]
fn disposition_header_encodes_rfc6266() {
    assert_eq!(Disposition::Inline.header_value(), "inline");
    let d = Disposition::Attachment {
        ascii: "Hero \"cut\"\\v2\r\n.mov".into(),
        utf8: "Héro cut 100%.mov".into(),
    };
    assert_eq!(
        d.header_value(),
        "attachment; filename=\"Hero cutv2.mov\"; filename*=UTF-8''H%C3%A9ro%20cut%20100%25.mov"
    );
    // Non-ASCII in the ASCII fallback is dropped; an empty fallback becomes "download".
    let d = Disposition::Attachment {
        ascii: "émoji".into(),
        utf8: "日本.png".into(),
    };
    assert_eq!(
        d.header_value(),
        "attachment; filename=\"moji\"; filename*=UTF-8''%E6%97%A5%E6%9C%AC.png"
    );
    let d = Disposition::Attachment {
        ascii: "".into(),
        utf8: "".into(),
    };
    assert_eq!(
        d.header_value(),
        "attachment; filename=\"download\"; filename*=UTF-8''download"
    );
}

/// SEC-6: the part length is signed, so a PUT of another length is refused and the one of the
/// planned length goes through.
#[tokio::test]
async fn presigned_part_url_fixes_the_length() {
    let (store, _) = s3().await;
    let key = format!("{}/original", prefix());
    let upload_id = store
        .create_multipart(&key, "image/png")
        .await
        .expect("create");
    let presigned = store
        .presign_part(&key, &upload_id, 1, 8, Duration::from_secs(600), Utc::now())
        .await
        .expect("presign");
    let http = reqwest::Client::new();
    let too_long = http
        .put(&presigned.url)
        .body(vec![1u8; 4096])
        .send()
        .await
        .expect("PUT");
    assert!(
        too_long.status().is_client_error(),
        "a longer part must be refused, got {}",
        too_long.status()
    );
    let exact = http
        .put(&presigned.url)
        .body(vec![1u8; 8])
        .send()
        .await
        .expect("PUT");
    assert!(exact.status().is_success(), "{}", exact.status());
    let parts = store.list_parts(&key, &upload_id).await.expect("list");
    assert_eq!(parts.len(), 1);
    assert_eq!(parts[0].size, 8);
    store
        .abort_multipart(&key, &upload_id)
        .await
        .expect("abort");
}
