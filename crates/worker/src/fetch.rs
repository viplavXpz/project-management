//! Streaming an original from storage into scratch while hashing it (D13, D6).
//!
//! Ranged GETs of 64 MiB, each retried up to 5 times with a 60 s read timeout, written in
//! order to the local file and fed to SHA-256 on the way.

use std::path::Path;
use std::time::Duration;

use sha2::{Digest, Sha256};
use storage::{ObjectStore, StorageError};
use tokio::io::AsyncWriteExt;
use tokio_util::sync::CancellationToken;

pub const CHUNK_BYTES: u64 = 64 * 1024 * 1024;
pub const RETRIES: u32 = 5;
pub const READ_TIMEOUT: Duration = Duration::from_secs(60);

#[derive(Debug, Clone)]
pub struct FetchOptions {
    pub chunk_bytes: u64,
    pub retries: u32,
    pub read_timeout: Duration,
    /// Delay before retry n is `retry_delay × 2^(n-1)`.
    pub retry_delay: Duration,
}

impl Default for FetchOptions {
    fn default() -> Self {
        FetchOptions {
            chunk_bytes: CHUNK_BYTES,
            retries: RETRIES,
            read_timeout: READ_TIMEOUT,
            retry_delay: Duration::from_secs(1),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FetchError {
    /// The object does not exist.
    #[error("the original is missing from storage")]
    Missing,
    /// The object is shorter or longer than the size the upload declared.
    #[error("the original has {got} bytes, expected {expected}")]
    SizeMismatch { expected: u64, got: u64 },
    /// Storage kept failing (after the retries).
    #[error("storage: {0}")]
    Storage(String),
    #[error("local file: {0}")]
    Io(String),
    #[error("cancelled")]
    Cancelled,
}

/// Download `key` (declared `size` bytes) to `to` and return its SHA-256.
pub async fn download_and_hash(
    store: &dyn ObjectStore,
    key: &str,
    size: u64,
    to: &Path,
    cancel: &CancellationToken,
) -> Result<[u8; 32], FetchError> {
    download_and_hash_with(store, key, size, to, cancel, &FetchOptions::default()).await
}

pub async fn download_and_hash_with(
    store: &dyn ObjectStore,
    key: &str,
    size: u64,
    to: &Path,
    cancel: &CancellationToken,
    opts: &FetchOptions,
) -> Result<[u8; 32], FetchError> {
    let io = |e: std::io::Error| FetchError::Io(e.to_string());
    let mut file = tokio::fs::File::create(to).await.map_err(io)?;
    let mut hasher = Sha256::new();
    let chunk = opts.chunk_bytes.max(1);
    let mut offset = 0u64;
    while offset < size {
        let end = (offset + chunk).min(size) - 1;
        let wanted = end - offset + 1;
        let bytes = match get_with_retries(store, key, offset, end, cancel, opts).await {
            Ok(b) => b,
            // The object ends before this range starts.
            Err(FetchError::Storage(msg)) if msg.contains("InvalidRange") => bytes::Bytes::new(),
            Err(e) => return Err(e),
        };
        let got = bytes.len() as u64;
        if got > wanted {
            return Err(FetchError::Storage(format!(
                "range read returned {got} bytes for {wanted}"
            )));
        }
        hasher.update(&bytes);
        file.write_all(&bytes).await.map_err(io)?;
        offset += got;
        if got < wanted {
            // Short read: the object ends before the declared size.
            return Err(FetchError::SizeMismatch {
                expected: size,
                got: offset,
            });
        }
    }
    // Anything after the declared end means the object is larger than declared.
    if let Some(extra) = probe_beyond(store, key, size, cancel, opts).await? {
        return Err(FetchError::SizeMismatch {
            expected: size,
            got: size + extra,
        });
    }
    file.flush().await.map_err(io)?;
    file.sync_all().await.map_err(io)?;
    Ok(hasher.finalize().into())
}

/// Bytes past `size`, if any (one ranged read of a single byte).
async fn probe_beyond(
    store: &dyn ObjectStore,
    key: &str,
    size: u64,
    cancel: &CancellationToken,
    opts: &FetchOptions,
) -> Result<Option<u64>, FetchError> {
    match get_with_retries(store, key, size, size, cancel, opts).await {
        Ok(b) if b.is_empty() => Ok(None),
        Ok(b) => Ok(Some(b.len() as u64)),
        // S3 answers a range past the end with 416 (InvalidRange): nothing beyond.
        Err(FetchError::Storage(msg)) if msg.contains("InvalidRange") => Ok(None),
        Err(e) => Err(e),
    }
}

async fn get_with_retries(
    store: &dyn ObjectStore,
    key: &str,
    start: u64,
    end: u64,
    cancel: &CancellationToken,
    opts: &FetchOptions,
) -> Result<bytes::Bytes, FetchError> {
    let mut attempt = 0u32;
    loop {
        if cancel.is_cancelled() {
            return Err(FetchError::Cancelled);
        }
        let got = tokio::select! {
            r = tokio::time::timeout(opts.read_timeout, store.get_range(key, start, end)) => r,
            _ = cancel.cancelled() => return Err(FetchError::Cancelled),
        };
        let err = match got {
            Ok(Ok(bytes)) => return Ok(bytes),
            Ok(Err(StorageError::NotFound)) => return Err(FetchError::Missing),
            Ok(Err(StorageError::Rejected(m))) => return Err(FetchError::Storage(m)),
            Ok(Err(e)) => e.to_string(),
            Err(_) => "read timed out".to_string(),
        };
        attempt += 1;
        if attempt > opts.retries {
            return Err(FetchError::Storage(err));
        }
        let delay = opts.retry_delay * 2u32.saturating_pow(attempt - 1);
        tokio::select! {
            _ = tokio::time::sleep(delay) => {}
            _ = cancel.cancelled() => return Err(FetchError::Cancelled),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use storage::MemoryStore;

    fn opts() -> FetchOptions {
        FetchOptions {
            chunk_bytes: 7,
            retries: 1,
            read_timeout: Duration::from_secs(5),
            retry_delay: Duration::from_millis(1),
        }
    }

    #[tokio::test]
    async fn chunked_download_hashes_the_whole_object() {
        let store = MemoryStore::new();
        let body: Vec<u8> = (0..100u8).collect();
        store.put_object("k", &body);
        let dir = tempfile::tempdir().unwrap();
        let to = dir.path().join("src");
        let sha = download_and_hash_with(&store, "k", 100, &to, &CancellationToken::new(), &opts())
            .await
            .unwrap();
        let want: [u8; 32] = Sha256::digest(&body).into();
        assert_eq!(sha, want);
        assert_eq!(std::fs::read(&to).unwrap(), body);
    }

    #[tokio::test]
    async fn size_differences_and_missing_objects_are_reported() {
        let store = MemoryStore::new();
        store.put_object("k", &[1u8; 20]);
        let dir = tempfile::tempdir().unwrap();
        let to = dir.path().join("src");
        let c = CancellationToken::new();
        assert_eq!(
            download_and_hash_with(&store, "k", 30, &to, &c, &opts()).await,
            Err(FetchError::SizeMismatch {
                expected: 30,
                got: 20
            })
        );
        assert!(matches!(
            download_and_hash_with(&store, "k", 10, &to, &c, &opts()).await,
            Err(FetchError::SizeMismatch { expected: 10, .. })
        ));
        assert_eq!(
            download_and_hash_with(&store, "nope", 10, &to, &c, &opts()).await,
            Err(FetchError::Missing)
        );
    }
}
