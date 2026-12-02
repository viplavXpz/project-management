//! In-memory [`ObjectStore`] for the API tests (D23). Presigned URLs are `memory://` stand-ins;
//! a test "uploads" a part with [`MemoryStore::accept_part`]. It enforces the same rules as S3
//! where the API depends on them: parts in order, ETags matching, the 5 MiB minimum for every
//! part but the last, `NoSuchUpload` after complete or abort.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use async_trait::async_trait;
use bytes::Bytes;
use chrono::{DateTime, Utc};
use sha2::{Digest, Sha256};

use crate::{
    Disposition, MIN_PART_SIZE, ObjectMeta, ObjectStore, PUT_FILE_MULTIPART_THRESHOLD,
    PUT_FILE_PART_SIZE, PartInfo, Presigned, StorageError, expires_at,
};

#[derive(Clone)]
struct Object {
    bytes: Vec<u8>,
    content_type: String,
    etag: String,
}

struct Upload {
    key: String,
    content_type: String,
    parts: BTreeMap<u32, (Vec<u8>, String)>,
}

#[derive(Default)]
struct State {
    objects: HashMap<String, Object>,
    uploads: HashMap<String, Upload>,
    next_upload: u64,
}

#[derive(Default)]
pub struct MemoryStore {
    state: Mutex<State>,
}

fn etag_of(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let hex: String = digest.iter().take(16).map(|b| format!("{b:02x}")).collect();
    format!("\"{hex}\"")
}

fn multipart_etag(part_etags: &[&str]) -> String {
    let joined = part_etags.concat();
    let single = etag_of(joined.as_bytes());
    format!("\"{}-{}\"", single.trim_matches('"'), part_etags.len())
}

impl MemoryStore {
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        // A panic in another test thread must not poison every later call.
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Test helper: stores a part as if the browser had PUT it to the presigned URL.
    ///
    /// # Panics
    /// When the upload does not exist or belongs to another key (a broken test).
    pub fn accept_part(&self, key: &str, upload_id: &str, part: u32, bytes: &[u8]) {
        let mut state = self.lock();
        let upload = state
            .uploads
            .get_mut(upload_id)
            .filter(|u| u.key == key)
            .unwrap_or_else(|| panic!("accept_part: no upload {upload_id} for key {key}"));
        upload.parts.insert(part, (bytes.to_vec(), etag_of(bytes)));
    }

    /// Test helper: stores a whole object directly.
    pub fn put_object(&self, key: &str, bytes: &[u8]) {
        self.insert(
            key,
            bytes.to_vec(),
            "application/octet-stream",
            etag_of(bytes),
        );
    }

    /// Test helper: the bytes of an object, if it exists.
    pub fn object(&self, key: &str) -> Option<Vec<u8>> {
        self.lock().objects.get(key).map(|o| o.bytes.clone())
    }

    fn insert(&self, key: &str, bytes: Vec<u8>, content_type: &str, etag: String) {
        self.lock().objects.insert(
            key.to_string(),
            Object {
                bytes,
                content_type: content_type.to_string(),
                etag,
            },
        );
    }
}

fn memory_url(key: &str, query: &str) -> String {
    format!("memory://{key}?{query}")
}

#[async_trait]
impl ObjectStore for MemoryStore {
    async fn create_multipart(
        &self,
        key: &str,
        content_type: &str,
    ) -> Result<String, StorageError> {
        let mut state = self.lock();
        state.next_upload += 1;
        let id = format!("mem-upload-{}", state.next_upload);
        state.uploads.insert(
            id.clone(),
            Upload {
                key: key.to_string(),
                content_type: content_type.to_string(),
                parts: BTreeMap::new(),
            },
        );
        Ok(id)
    }

    async fn presign_part(
        &self,
        key: &str,
        upload_id: &str,
        part: u32,
        _content_length: u64,
        ttl: Duration,
        now: DateTime<Utc>,
    ) -> Result<Presigned, StorageError> {
        let expires_at = expires_at(now, ttl)?;
        Ok(Presigned {
            url: memory_url(
                key,
                &format!(
                    "uploadId={upload_id}&partNumber={part}&expires={}",
                    expires_at.timestamp()
                ),
            ),
            method: "PUT",
            expires_at,
        })
    }

    async fn list_parts(&self, key: &str, upload_id: &str) -> Result<Vec<PartInfo>, StorageError> {
        let state = self.lock();
        let upload = state
            .uploads
            .get(upload_id)
            .filter(|u| u.key == key)
            .ok_or(StorageError::NoSuchUpload)?;
        Ok(upload
            .parts
            .iter()
            .map(|(n, (bytes, etag))| PartInfo {
                number: *n,
                size: bytes.len() as u64,
                etag: etag.clone(),
            })
            .collect())
    }

    async fn complete_multipart(
        &self,
        key: &str,
        upload_id: &str,
        parts: &[PartInfo],
    ) -> Result<(), StorageError> {
        let mut state = self.lock();
        let upload = state
            .uploads
            .get(upload_id)
            .filter(|u| u.key == key)
            .ok_or(StorageError::NoSuchUpload)?;
        if parts.is_empty() {
            return Err(StorageError::Rejected("MalformedXML: no parts".into()));
        }
        if parts.windows(2).any(|w| w[0].number >= w[1].number) {
            return Err(StorageError::Rejected("InvalidPartOrder".into()));
        }
        let mut bytes = Vec::new();
        let mut etags = Vec::with_capacity(parts.len());
        for (i, p) in parts.iter().enumerate() {
            let (data, etag) = upload
                .parts
                .get(&p.number)
                .filter(|(_, etag)| etag.trim_matches('"') == p.etag.trim_matches('"'))
                .ok_or_else(|| StorageError::Rejected(format!("InvalidPart: {}", p.number)))?;
            if i + 1 < parts.len() && (data.len() as u64) < MIN_PART_SIZE {
                return Err(StorageError::Rejected(format!(
                    "EntityTooSmall: part {}",
                    p.number
                )));
            }
            bytes.extend_from_slice(data);
            etags.push(etag.as_str());
        }
        let etag = multipart_etag(&etags);
        let content_type = upload.content_type.clone();
        state.uploads.remove(upload_id);
        state.objects.insert(
            key.to_string(),
            Object {
                bytes,
                content_type,
                etag,
            },
        );
        Ok(())
    }

    async fn abort_multipart(&self, key: &str, upload_id: &str) -> Result<(), StorageError> {
        let mut state = self.lock();
        if state.uploads.get(upload_id).is_some_and(|u| u.key == key) {
            state.uploads.remove(upload_id);
        }
        Ok(())
    }

    async fn head(&self, key: &str) -> Result<Option<ObjectMeta>, StorageError> {
        Ok(self.lock().objects.get(key).map(|o| ObjectMeta {
            size: o.bytes.len() as u64,
            content_type: Some(o.content_type.clone()),
            etag: Some(o.etag.clone()),
        }))
    }

    async fn presign_get(
        &self,
        key: &str,
        ttl: Duration,
        now: DateTime<Utc>,
        _content_type: &str,
        _disposition: Disposition,
    ) -> Result<Presigned, StorageError> {
        let expires_at = expires_at(now, ttl)?;
        Ok(Presigned {
            url: memory_url(key, &format!("expires={}", expires_at.timestamp())),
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
        let state = self.lock();
        let object = state.objects.get(key).ok_or(StorageError::NotFound)?;
        let len = object.bytes.len() as u64;
        if start > end_inclusive || start >= len {
            return Err(StorageError::Rejected("InvalidRange".into()));
        }
        let end = end_inclusive.min(len - 1);
        Ok(Bytes::copy_from_slice(
            &object.bytes[start as usize..=end as usize],
        ))
    }

    async fn put_file(
        &self,
        key: &str,
        path: &Path,
        content_type: &str,
    ) -> Result<(), StorageError> {
        let bytes = tokio::fs::read(path)
            .await
            .map_err(|e| StorageError::Rejected(format!("read local file: {e}")))?;
        let size = bytes.len() as u64;
        let etag = if size > PUT_FILE_MULTIPART_THRESHOLD {
            let part_etags: Vec<String> = bytes
                .chunks(PUT_FILE_PART_SIZE as usize)
                .map(etag_of)
                .collect();
            multipart_etag(&part_etags.iter().map(String::as_str).collect::<Vec<_>>())
        } else {
            etag_of(&bytes)
        };
        self.insert(key, bytes, content_type, etag);
        Ok(())
    }

    async fn delete(&self, key: &str) -> Result<(), StorageError> {
        self.lock().objects.remove(key);
        Ok(())
    }
}
