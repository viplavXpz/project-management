//! [`ObjectStore`] over the S3 API: Backblaze B2 in production, Garage in dev and tests.
//!
//! Checksums are only sent or validated when an operation requires them
//! (`WhenRequired`): B2 and several S3-compatible stores reject the SDK's default CRC32
//! headers, and a presigned part URL must not carry a checksum the browser cannot match.

use std::path::Path;
use std::time::{Duration, SystemTime};

use async_trait::async_trait;
use aws_sdk_s3::Client;
use aws_sdk_s3::config::timeout::TimeoutConfig;
use aws_sdk_s3::config::{
    BehaviorVersion, Credentials, Region, RequestChecksumCalculation, ResponseChecksumValidation,
};
use aws_sdk_s3::error::{DisplayErrorContext, ProvideErrorMetadata, SdkError};
use aws_sdk_s3::presigning::PresigningConfig;
use aws_sdk_s3::primitives::{ByteStream, Length};
use aws_sdk_s3::types::{
    AbortIncompleteMultipartUpload, BucketLifecycleConfiguration, CompletedMultipartUpload,
    CompletedPart, CorsConfiguration, CorsRule, ExpirationStatus, LifecycleRule,
    LifecycleRuleFilter,
};
use bytes::Bytes;
use chrono::{DateTime, Utc};

use crate::{
    Disposition, ObjectMeta, ObjectStore, PUT_FILE_MULTIPART_THRESHOLD, PUT_FILE_PART_SIZE,
    PartInfo, Presigned, StorageError, expires_at,
};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const OPERATION_TIMEOUT: Duration = Duration::from_secs(30);
const COMPLETE_TIMEOUT: Duration = Duration::from_secs(120);
/// Uploading one 16 MiB part (or a whole object up to 64 MiB) from the server.
const UPLOAD_TIMEOUT: Duration = Duration::from_secs(300);
/// Reading the body of one ranged GET (the worker reads 64 MiB chunks).
const RANGE_BODY_TIMEOUT: Duration = Duration::from_secs(120);
/// Unfinished multipart uploads are cancelled by the bucket after this many days (D27).
const ABORT_INCOMPLETE_DAYS: i32 = 8;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct S3Config {
    /// Used for server-side calls (`http://garage:3900` inside Docker in dev).
    pub endpoint: String,
    /// Used to sign URLs for browsers (`http://localhost:3900` in dev; the same as
    /// `endpoint` on B2).
    pub public_endpoint: String,
    pub region: String,
    pub bucket: String,
    pub access_key_id: String,
    pub secret_access_key: String,
    pub path_style: bool,
}

pub struct S3Store {
    /// The server-side endpoint, kept to refuse dev bucket set-up on a remote store.
    endpoint: String,
    internal: Client,
    public: Client,
    bucket: String,
    list_page_size: Option<i32>,
}

fn client(c: &S3Config, endpoint: &str) -> Client {
    let credentials = Credentials::new(
        c.access_key_id.clone(),
        c.secret_access_key.clone(),
        None,
        None,
        "xperienz-storage",
    );
    let config = aws_sdk_s3::Config::builder()
        .behavior_version(BehaviorVersion::latest())
        .region(Region::new(c.region.clone()))
        .endpoint_url(endpoint)
        .credentials_provider(credentials)
        .force_path_style(c.path_style)
        .request_checksum_calculation(RequestChecksumCalculation::WhenRequired)
        .response_checksum_validation(ResponseChecksumValidation::WhenRequired)
        .timeout_config(
            TimeoutConfig::builder()
                .connect_timeout(CONNECT_TIMEOUT)
                .operation_timeout(OPERATION_TIMEOUT)
                .build(),
        )
        .build();
    Client::from_conf(config)
}

fn timeout_override(timeout: Duration) -> aws_sdk_s3::config::Builder {
    aws_sdk_s3::Config::builder().timeout_config(
        TimeoutConfig::builder()
            .connect_timeout(CONNECT_TIMEOUT)
            .operation_timeout(timeout)
            .build(),
    )
}

/// Maps an SDK error to [`StorageError`]. The message names the operation and the S3 error
/// code; it never contains a URL or a credential.
fn map_err<E, R>(op: &str, err: SdkError<E, R>) -> StorageError
where
    E: ProvideErrorMetadata + std::error::Error + 'static,
    R: std::fmt::Debug + HasStatus,
{
    match &err {
        SdkError::ServiceError(service) => {
            let status = service.raw().status_code();
            let code = service.err().code().unwrap_or("");
            match code {
                "NoSuchKey" | "NotFound" => StorageError::NotFound,
                "NoSuchUpload" => StorageError::NoSuchUpload,
                "" if status == 404 => StorageError::NotFound,
                "SlowDown" | "ServiceUnavailable" | "InternalError" | "RequestTimeout" => {
                    StorageError::Unavailable(format!("{op}: {code} ({status})"))
                }
                "NoSuchBucket" => StorageError::Unavailable(format!("{op}: bucket missing")),
                _ if status >= 500 || status == 429 => {
                    StorageError::Unavailable(format!("{op}: {code} ({status})"))
                }
                _ => StorageError::Rejected(format!("{op}: {code} ({status})")),
            }
        }
        SdkError::ConstructionFailure(_) => {
            StorageError::Rejected(format!("{op}: {}", DisplayErrorContext(&err)))
        }
        _ => StorageError::Unavailable(format!("{op}: {}", DisplayErrorContext(&err))),
    }
}

/// The HTTP status of a raw response, for error mapping.
trait HasStatus {
    fn status_code(&self) -> u16;
}

impl HasStatus for aws_sdk_s3::config::http::HttpResponse {
    fn status_code(&self) -> u16 {
        self.status().as_u16()
    }
}

fn presigning(ttl: Duration, now: DateTime<Utc>) -> Result<PresigningConfig, StorageError> {
    PresigningConfig::builder()
        .start_time(SystemTime::from(now))
        .expires_in(ttl)
        .build()
        .map_err(|e| StorageError::Rejected(format!("presign: {e}")))
}

fn part_number(part: u32) -> Result<i32, StorageError> {
    match i32::try_from(part) {
        Ok(n @ 1..=10_000) => Ok(n),
        _ => Err(StorageError::Rejected(format!(
            "part number {part} out of range"
        ))),
    }
}

impl S3Store {
    pub async fn new(c: &S3Config) -> Result<S3Store, StorageError> {
        for (name, value) in [
            ("endpoint", &c.endpoint),
            ("public endpoint", &c.public_endpoint),
            ("region", &c.region),
            ("bucket", &c.bucket),
            ("access key id", &c.access_key_id),
            ("secret access key", &c.secret_access_key),
        ] {
            if value.trim().is_empty() {
                return Err(StorageError::Rejected(format!("storage {name} is empty")));
            }
        }
        for endpoint in [&c.endpoint, &c.public_endpoint] {
            if !(endpoint.starts_with("http://") || endpoint.starts_with("https://")) {
                return Err(StorageError::Rejected(
                    "storage endpoints must start with http:// or https://".into(),
                ));
            }
        }
        Ok(S3Store {
            endpoint: c.endpoint.clone(),
            internal: client(c, &c.endpoint),
            public: client(c, &c.public_endpoint),
            bucket: c.bucket.clone(),
            list_page_size: None,
        })
    }

    /// Test hook: a smaller `ListParts` page so pagination can be exercised with few parts.
    #[doc(hidden)]
    pub fn with_list_parts_page_size(mut self, parts_per_page: i32) -> Self {
        self.list_page_size = Some(parts_per_page.max(1));
        self
    }

    /// Dev and test only: sets the bucket's CORS for the given app origins (PUT, GET and
    /// HEAD; `content-type` and `range`; `ETag` and the range headers exposed) and a
    /// lifecycle rule that cancels unfinished multipart uploads after 8 days. Production
    /// buckets are configured by hand (D27) or by `scripts/b2-bucket.ps1`; this refuses any
    /// endpoint that is not local ([`is_local_endpoint`]), before any call, so it can never
    /// overwrite a production bucket's rules (Plan 3B D15).
    pub async fn ensure_bucket_dev(&self, app_origins: &[&str]) -> Result<(), StorageError> {
        if !is_local_endpoint(&self.endpoint) {
            return Err(StorageError::Rejected(format!(
                "dev bucket set-up refused: {} is not a local endpoint",
                endpoint_host(&self.endpoint).unwrap_or("the endpoint")
            )));
        }
        self.internal
            .head_bucket()
            .bucket(&self.bucket)
            .send()
            .await
            .map_err(|e| map_err("HeadBucket", e))?;
        let rule = CorsRule::builder()
            .set_allowed_origins(Some(app_origins.iter().map(|o| o.to_string()).collect()))
            .allowed_methods("GET")
            .allowed_methods("HEAD")
            .allowed_methods("PUT")
            .allowed_headers("content-type")
            .allowed_headers("range")
            .expose_headers("ETag")
            .expose_headers("Content-Length")
            .expose_headers("Content-Range")
            .expose_headers("Accept-Ranges")
            .max_age_seconds(3600)
            .build()
            .map_err(|e| StorageError::Rejected(format!("CORS rule: {e}")))?;
        let cors = CorsConfiguration::builder()
            .cors_rules(rule)
            .build()
            .map_err(|e| StorageError::Rejected(format!("CORS configuration: {e}")))?;
        self.internal
            .put_bucket_cors()
            .bucket(&self.bucket)
            .cors_configuration(cors)
            .send()
            .await
            .map_err(|e| map_err("PutBucketCors", e))?;
        let lifecycle_rule = LifecycleRule::builder()
            .id("abort-incomplete-multipart-uploads")
            .status(ExpirationStatus::Enabled)
            .filter(LifecycleRuleFilter::builder().prefix("").build())
            .abort_incomplete_multipart_upload(
                AbortIncompleteMultipartUpload::builder()
                    .days_after_initiation(ABORT_INCOMPLETE_DAYS)
                    .build(),
            )
            .build()
            .map_err(|e| StorageError::Rejected(format!("lifecycle rule: {e}")))?;
        let lifecycle = BucketLifecycleConfiguration::builder()
            .rules(lifecycle_rule)
            .build()
            .map_err(|e| StorageError::Rejected(format!("lifecycle configuration: {e}")))?;
        self.internal
            .put_bucket_lifecycle_configuration()
            .bucket(&self.bucket)
            .lifecycle_configuration(lifecycle)
            .send()
            .await
            .map_err(|e| map_err("PutBucketLifecycleConfiguration", e))?;
        Ok(())
    }

    async fn put_multipart(
        &self,
        key: &str,
        path: &Path,
        size: u64,
        content_type: &str,
    ) -> Result<(), StorageError> {
        let upload_id = self.create_multipart(key, content_type).await?;
        let result = self.upload_parts(key, &upload_id, path, size).await;
        match result {
            Ok(parts) => match self.complete_multipart(key, &upload_id, &parts).await {
                Ok(()) => Ok(()),
                Err(e) => {
                    self.abort_quietly(key, &upload_id).await;
                    Err(e)
                }
            },
            Err(e) => {
                self.abort_quietly(key, &upload_id).await;
                Err(e)
            }
        }
    }

    async fn upload_parts(
        &self,
        key: &str,
        upload_id: &str,
        path: &Path,
        size: u64,
    ) -> Result<Vec<PartInfo>, StorageError> {
        let mut parts = Vec::new();
        let mut offset = 0u64;
        let mut number = 1u32;
        while offset < size {
            let len = PUT_FILE_PART_SIZE.min(size - offset);
            let body = ByteStream::read_from()
                .path(path)
                .offset(offset)
                .length(Length::Exact(len))
                .build()
                .await
                .map_err(|e| StorageError::Rejected(format!("read local file: {e}")))?;
            let out = self
                .internal
                .upload_part()
                .bucket(&self.bucket)
                .key(key)
                .upload_id(upload_id)
                .part_number(part_number(number)?)
                .content_length(len as i64)
                .body(body)
                .customize()
                .config_override(timeout_override(UPLOAD_TIMEOUT))
                .send()
                .await
                .map_err(|e| map_err("UploadPart", e))?;
            parts.push(PartInfo {
                number,
                size: len,
                etag: out.e_tag().unwrap_or_default().to_string(),
            });
            offset += len;
            number += 1;
        }
        Ok(parts)
    }

    async fn abort_quietly(&self, key: &str, upload_id: &str) {
        if let Err(e) = self.abort_multipart(key, upload_id).await {
            // The bucket lifecycle rule cancels it later; nothing else to do here.
            tracing::warn!(error = %e, "could not abort a failed server-side multipart upload");
        }
    }
}

#[async_trait]
impl ObjectStore for S3Store {
    async fn create_multipart(
        &self,
        key: &str,
        content_type: &str,
    ) -> Result<String, StorageError> {
        let out = self
            .internal
            .create_multipart_upload()
            .bucket(&self.bucket)
            .key(key)
            .content_type(content_type)
            .send()
            .await
            .map_err(|e| map_err("CreateMultipartUpload", e))?;
        out.upload_id()
            .map(str::to_string)
            .ok_or_else(|| StorageError::Unavailable("CreateMultipartUpload: no upload id".into()))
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
        let expires_at = expires_at(now, ttl)?;
        let request = self
            .public
            .upload_part()
            .bucket(&self.bucket)
            .key(key)
            .upload_id(upload_id)
            .part_number(part_number(part)?)
            .content_length(
                i64::try_from(content_length)
                    .map_err(|_| StorageError::Rejected("part length out of range".into()))?,
            )
            .presigned(presigning(ttl, now)?)
            .await
            .map_err(|e| map_err("presign UploadPart", e))?;
        Ok(Presigned {
            url: request.uri().to_string(),
            method: "PUT",
            expires_at,
        })
    }

    async fn list_parts(&self, key: &str, upload_id: &str) -> Result<Vec<PartInfo>, StorageError> {
        let mut parts = Vec::new();
        let mut marker: Option<String> = None;
        loop {
            let out = self
                .internal
                .list_parts()
                .bucket(&self.bucket)
                .key(key)
                .upload_id(upload_id)
                .set_max_parts(self.list_page_size)
                .set_part_number_marker(marker.clone())
                .send()
                .await
                .map_err(|e| map_err("ListParts", e))?;
            for p in out.parts() {
                parts.push(PartInfo {
                    number: u32::try_from(p.part_number().unwrap_or(0)).unwrap_or(0),
                    size: u64::try_from(p.size().unwrap_or(0)).unwrap_or(0),
                    etag: p.e_tag().unwrap_or_default().to_string(),
                });
            }
            if out.is_truncated() != Some(true) {
                break;
            }
            match out.next_part_number_marker() {
                Some(next) if !next.is_empty() && Some(next) != marker.as_deref() => {
                    marker = Some(next.to_string());
                }
                _ => {
                    return Err(StorageError::Unavailable(
                        "ListParts: truncated listing without a new marker".into(),
                    ));
                }
            }
        }
        parts.sort_by_key(|p| p.number);
        Ok(parts)
    }

    async fn complete_multipart(
        &self,
        key: &str,
        upload_id: &str,
        parts: &[PartInfo],
    ) -> Result<(), StorageError> {
        let mut completed = Vec::with_capacity(parts.len());
        for p in parts {
            completed.push(
                CompletedPart::builder()
                    .part_number(part_number(p.number)?)
                    .e_tag(&p.etag)
                    .build(),
            );
        }
        self.internal
            .complete_multipart_upload()
            .bucket(&self.bucket)
            .key(key)
            .upload_id(upload_id)
            .multipart_upload(
                CompletedMultipartUpload::builder()
                    .set_parts(Some(completed))
                    .build(),
            )
            .customize()
            .config_override(timeout_override(COMPLETE_TIMEOUT))
            .send()
            .await
            .map_err(|e| map_err("CompleteMultipartUpload", e))?;
        Ok(())
    }

    async fn abort_multipart(&self, key: &str, upload_id: &str) -> Result<(), StorageError> {
        match self
            .internal
            .abort_multipart_upload()
            .bucket(&self.bucket)
            .key(key)
            .upload_id(upload_id)
            .send()
            .await
            .map_err(|e| map_err("AbortMultipartUpload", e))
        {
            Ok(_) | Err(StorageError::NoSuchUpload) => Ok(()),
            Err(e) => Err(e),
        }
    }

    async fn head(&self, key: &str) -> Result<Option<ObjectMeta>, StorageError> {
        match self
            .internal
            .head_object()
            .bucket(&self.bucket)
            .key(key)
            .send()
            .await
        {
            Ok(out) => Ok(Some(ObjectMeta {
                size: u64::try_from(out.content_length().unwrap_or(0)).unwrap_or(0),
                content_type: out.content_type().map(str::to_string),
                etag: out.e_tag().map(str::to_string),
            })),
            Err(e) => match map_err("HeadObject", e) {
                StorageError::NotFound => Ok(None),
                other => Err(other),
            },
        }
    }

    async fn presign_get(
        &self,
        key: &str,
        ttl: Duration,
        now: DateTime<Utc>,
        content_type: &str,
        disposition: Disposition,
    ) -> Result<Presigned, StorageError> {
        let expires_at = expires_at(now, ttl)?;
        let request = self
            .public
            .get_object()
            .bucket(&self.bucket)
            .key(key)
            .response_content_type(content_type)
            .response_content_disposition(disposition.header_value())
            .presigned(presigning(ttl, now)?)
            .await
            .map_err(|e| map_err("presign GetObject", e))?;
        Ok(Presigned {
            url: request.uri().to_string(),
            method: "GET",
            expires_at,
        })
    }

    async fn get_range(
        &self,
        key: &str,
        start: u64,
        end_inclusive: u64,
    ) -> Result<Bytes, StorageError> {
        if start > end_inclusive {
            return Err(StorageError::Rejected("InvalidRange".into()));
        }
        let out = self
            .internal
            .get_object()
            .bucket(&self.bucket)
            .key(key)
            .range(format!("bytes={start}-{end_inclusive}"))
            .send()
            .await
            .map_err(|e| map_err("GetObject", e))?;
        let body = tokio::time::timeout(RANGE_BODY_TIMEOUT, out.body.collect())
            .await
            .map_err(|_| StorageError::Unavailable("GetObject: body read timed out".into()))?
            .map_err(|e| StorageError::Unavailable(format!("GetObject body: {e}")))?;
        Ok(body.into_bytes())
    }

    async fn put_file(
        &self,
        key: &str,
        path: &Path,
        content_type: &str,
    ) -> Result<(), StorageError> {
        let size = tokio::fs::metadata(path)
            .await
            .map_err(|e| StorageError::Rejected(format!("read local file: {e}")))?
            .len();
        if size > PUT_FILE_MULTIPART_THRESHOLD {
            return self.put_multipart(key, path, size, content_type).await;
        }
        let body = ByteStream::from_path(path)
            .await
            .map_err(|e| StorageError::Rejected(format!("read local file: {e}")))?;
        self.internal
            .put_object()
            .bucket(&self.bucket)
            .key(key)
            .content_type(content_type)
            .content_length(size as i64)
            .body(body)
            .customize()
            .config_override(timeout_override(UPLOAD_TIMEOUT))
            .send()
            .await
            .map_err(|e| map_err("PutObject", e))?;
        Ok(())
    }

    async fn delete(&self, key: &str) -> Result<(), StorageError> {
        match self
            .internal
            .delete_object()
            .bucket(&self.bucket)
            .key(key)
            .send()
            .await
            .map_err(|e| map_err("DeleteObject", e))
        {
            Ok(_) | Err(StorageError::NotFound) => Ok(()),
            Err(e) => Err(e),
        }
    }
}

/// The app origins the local dev bucket allows (CORS), set by `scripts/dev-storage.ps1`,
/// `deploy/garage/init.sh` (through the `dev_bucket` example) and the conformance suite: the dev
/// and browser-test web servers 5173–5176 and the production-build preview 4173, each at the
/// browser-test port offsets 0, 200, 400, 600 and 800 (`E2E_PORT_OFFSET`, `web/tests/e2e/stack.ts`),
/// so up to five checkouts can run their browser suites at once.
pub fn dev_app_origins() -> Vec<String> {
    [0_u16, 200, 400, 600, 800, 1400, 1600, 1800]
        .iter()
        .flat_map(|offset| {
            [5173_u16, 5174, 5175, 5176, 4173]
                .into_iter()
                .map(move |port| format!("http://localhost:{}", port + offset))
        })
        .collect()
}

/// True when `url`'s host is a local development store (`localhost`, `127.0.0.1`, `[::1]`,
/// `garage` or `host.docker.internal`). Only such endpoints may have their bucket settings
/// rewritten by [`S3Store::ensure_bucket_dev`]; a production bucket (B2) never.
pub fn is_local_endpoint(url: &str) -> bool {
    endpoint_host(url).is_some_and(|host| {
        [
            "localhost",
            "127.0.0.1",
            "[::1]",
            "garage",
            "host.docker.internal",
        ]
        .iter()
        .any(|local| host.eq_ignore_ascii_case(local))
    })
}

/// The host of an `http(s)://` URL (an IPv6 host keeps its brackets), or `None` when the URL
/// has another scheme, carries user info or has no host. Never contains a path or query.
fn endpoint_host(url: &str) -> Option<&str> {
    let scheme_len = if url.len() >= 8 && url[..8].eq_ignore_ascii_case("https://") {
        8
    } else if url.len() >= 7 && url[..7].eq_ignore_ascii_case("http://") {
        7
    } else {
        return None;
    };
    let rest = &url[scheme_len..];
    let authority = &rest[..rest.find(['/', '?', '#']).unwrap_or(rest.len())];
    if authority.contains('@') {
        return None;
    }
    let host = if authority.starts_with('[') {
        &authority[..=authority.find(']')?]
    } else {
        &authority[..authority.find(':').unwrap_or(authority.len())]
    };
    (!host.is_empty()).then_some(host)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(endpoint: &str) -> S3Config {
        S3Config {
            endpoint: endpoint.into(),
            public_endpoint: endpoint.into(),
            region: "us-west-004".into(),
            bucket: "some-bucket".into(),
            access_key_id: "fake-key-id".into(),
            secret_access_key: "fake-secret".into(),
            path_style: false,
        }
    }

    #[test]
    fn is_local_endpoint_table() {
        for (url, local) in [
            ("http://localhost:3900", true),
            ("http://LOCALHOST:3900/", true),
            ("http://127.0.0.1:3900", true),
            ("http://[::1]:3900", true),
            ("http://[::1]", true),
            ("http://garage:3900", true),
            ("http://host.docker.internal:3900", true),
            ("https://localhost", true),
            ("http://localhost", true),
            ("https://s3.us-west-004.backblazeb2.com", false),
            ("https://s3.us-west-004.backblazeb2.com/", false),
            ("http://localhost.evil.example:3900", false),
            ("http://garage.example.com", false),
            ("http://evil.example/localhost", false),
            ("http://localhost@evil.example", false),
            ("http://127.0.0.2:3900", false),
            ("http://[::2]:3900", false),
            ("ftp://localhost", false),
            ("localhost:3900", false),
            ("", false),
        ] {
            assert_eq!(is_local_endpoint(url), local, "{url:?}");
        }
    }

    #[tokio::test]
    async fn ensure_bucket_dev_refuses_remote_endpoints() {
        let store = S3Store::new(&config("https://s3.us-west-004.backblazeb2.com"))
            .await
            .expect("store");
        let err = store
            .ensure_bucket_dev(&["http://localhost:5173"])
            .await
            .expect_err("a remote endpoint is refused");
        assert_eq!(
            err,
            StorageError::Rejected(
                "dev bucket set-up refused: s3.us-west-004.backblazeb2.com is not a local endpoint"
                    .into()
            )
        );
    }

    /// The bucket allows every web port the browser tests use at the documented
    /// `E2E_PORT_OFFSET`s (web/tests/e2e/stack.ts), and nothing on another host.
    #[test]
    fn dev_app_origins_cover_every_documented_test_port() {
        let origins = dev_app_origins();
        for offset in [0, 200, 400, 600, 800, 1400, 1600, 1800] {
            for port in [5173, 5174, 5175, 5176, 4173] {
                let origin = format!("http://localhost:{}", port + offset);
                assert!(origins.contains(&origin), "{origin} missing");
            }
        }
        assert_eq!(origins.len(), 40);
        assert!(origins.iter().all(|o| o.starts_with("http://localhost:")));
    }
}
