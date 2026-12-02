//! Provider-agnostic object storage (Plan 3, D3).
//!
//! [`ObjectStore`] is implemented by [`S3Store`] (Backblaze B2 in production, the local Garage
//! container in dev and tests) and by [`MemoryStore`] (the API tests). Browsers get presigned
//! URLs signed against the public endpoint; server-side calls use the internal endpoint.
//! Object keys never contain user text (D4); download names travel only in the
//! `response-content-disposition` of a presigned GET.

mod error;
mod memory;
mod s3;

use std::path::Path;
use std::time::Duration;

use async_trait::async_trait;
use chrono::{DateTime, Utc};

pub use error::StorageError;
pub use memory::MemoryStore;
pub use s3::{S3Config, S3Store, dev_app_origins, is_local_endpoint};

/// `put_file` switches to a multipart upload above this size.
pub const PUT_FILE_MULTIPART_THRESHOLD: u64 = 64 * 1024 * 1024;
/// Part size of a multipart `put_file` (the same 16 MiB as browser uploads, D5).
pub const PUT_FILE_PART_SIZE: u64 = 16 * 1024 * 1024;
/// The smallest part S3 and B2 accept, except for the last part of an upload.
pub const MIN_PART_SIZE: u64 = 5 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObjectMeta {
    pub size: u64,
    pub content_type: Option<String>,
    pub etag: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartInfo {
    pub number: u32,
    pub size: u64,
    pub etag: String,
}

/// A signed URL for a browser. Never log it and never store it in the audit log.
#[derive(Clone, PartialEq, Eq)]
pub struct Presigned {
    pub url: String,
    pub method: &'static str,
    pub expires_at: DateTime<Utc>,
}

impl std::fmt::Debug for Presigned {
    // The URL is a bearer credential, so Debug output (and therefore logs) leaves it out.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Presigned")
            .field("url", &"<redacted>")
            .field("method", &self.method)
            .field("expires_at", &self.expires_at)
            .finish()
    }
}

/// How a presigned GET is presented by the browser.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Disposition {
    Inline,
    /// A download, with an ASCII fallback name and the real UTF-8 name (RFC 6266 / 5987).
    Attachment {
        ascii: String,
        utf8: String,
    },
}

impl Disposition {
    /// The `Content-Disposition` value. Both names are sanitised here: control characters,
    /// quotes and backslashes are dropped, non-ASCII is dropped from the fallback, and the
    /// UTF-8 name is percent-encoded. An empty name becomes `download`.
    pub fn header_value(&self) -> String {
        match self {
            Disposition::Inline => "inline".to_string(),
            Disposition::Attachment { ascii, utf8 } => {
                let fallback = non_empty(
                    ascii
                        .chars()
                        .filter(|c| (' '..='~').contains(c) && *c != '"' && *c != '\\')
                        .collect::<String>()
                        .trim(),
                );
                let full = non_empty(
                    utf8.chars()
                        .filter(|c| !c.is_control())
                        .collect::<String>()
                        .trim(),
                );
                format!(
                    "attachment; filename=\"{fallback}\"; filename*=UTF-8''{}",
                    percent_encode_attr(&full)
                )
            }
        }
    }
}

fn non_empty(s: &str) -> String {
    if s.is_empty() {
        "download".to_string()
    } else {
        s.to_string()
    }
}

/// RFC 5987 `attr-char` is kept; every other byte is percent-encoded.
fn percent_encode_attr(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 3);
    for b in s.bytes() {
        let keep = b.is_ascii_alphanumeric() || b"!#$&+-.^_`|~".contains(&b);
        if keep {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

#[async_trait]
pub trait ObjectStore: Send + Sync {
    /// Starts a multipart upload and returns its upload id.
    async fn create_multipart(&self, key: &str, content_type: &str)
    -> Result<String, StorageError>;
    /// A URL the browser PUTs one part to. `content_length` is signed into the URL (SEC-6): a
    /// PUT of any other length is refused by the store, so a part can never be larger than
    /// the plan said.
    async fn presign_part(
        &self,
        key: &str,
        upload_id: &str,
        part: u32,
        content_length: u64,
        ttl: Duration,
        now: DateTime<Utc>,
    ) -> Result<Presigned, StorageError>;
    /// Every uploaded part in part-number order; follows pagination (> 1000 parts).
    async fn list_parts(&self, key: &str, upload_id: &str) -> Result<Vec<PartInfo>, StorageError>;
    async fn complete_multipart(
        &self,
        key: &str,
        upload_id: &str,
        parts: &[PartInfo],
    ) -> Result<(), StorageError>;
    /// Aborting an upload that does not exist (any more) is Ok.
    async fn abort_multipart(&self, key: &str, upload_id: &str) -> Result<(), StorageError>;
    async fn head(&self, key: &str) -> Result<Option<ObjectMeta>, StorageError>;
    /// A GET URL whose response carries the given content type and disposition.
    async fn presign_get(
        &self,
        key: &str,
        ttl: Duration,
        now: DateTime<Utc>,
        content_type: &str,
        disposition: Disposition,
    ) -> Result<Presigned, StorageError>;
    /// Bytes `start..=end_inclusive` (clamped to the object's end, as S3 does).
    async fn get_range(
        &self,
        key: &str,
        start: u64,
        end_inclusive: u64,
    ) -> Result<bytes::Bytes, StorageError>;
    /// Uploads a local file; multipart above [`PUT_FILE_MULTIPART_THRESHOLD`].
    async fn put_file(
        &self,
        key: &str,
        path: &Path,
        content_type: &str,
    ) -> Result<(), StorageError>;
    /// Deleting a missing object is Ok.
    async fn delete(&self, key: &str) -> Result<(), StorageError>;
}

fn expires_at(now: DateTime<Utc>, ttl: Duration) -> Result<DateTime<Utc>, StorageError> {
    chrono::Duration::from_std(ttl)
        .ok()
        .and_then(|d| now.checked_add_signed(d))
        .ok_or_else(|| StorageError::Rejected("presign ttl out of range".into()))
}
