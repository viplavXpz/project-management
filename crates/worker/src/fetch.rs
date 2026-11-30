//! Streaming an original from storage into scratch while hashing it (D13, D6).
//!
//! Ranged GETs of 64 MiB, up to [`PARALLEL_RANGES`] in flight, written in order to the local
//! file (or only hashed, for finals and brief documents, which are never stored in scratch)
//! and fed to SHA-256 on the way. Each range is retried up to 5 times; its timeout is a
//! **stall** limit (60 s plus the range at 256 KiB/s), not a budget for the whole download, so
//! a large original on a slow link finishes as long as it keeps moving (W-3). The download is
//! not part of the job's processing wall clock.

use std::path::Path;
use std::time::Duration;

use futures_util::StreamExt;
use futures_util::stream::FuturesOrdered;
use sha2::{Digest, Sha256};
use storage::{ObjectStore, StorageError};
use tokio::io::AsyncWriteExt;
use tokio_util::sync::CancellationToken;

pub const CHUNK_BYTES: u64 = 64 * 1024 * 1024;
pub const RETRIES: u32 = 5;
pub const READ_TIMEOUT: Duration = Duration::from_secs(60);
/// The slowest transfer a range may have before it counts as stalled.
pub const MIN_BYTES_PER_SEC: u64 = 256 * 1024;
/// Ranges fetched at the same time.
pub const PARALLEL_RANGES: usize = 4;
/// Bytes of the start of the object kept for the type check.
pub const HEAD_BYTES: usize = 64;

#[derive(Debug, Clone)]
pub struct FetchOptions {
    pub chunk_bytes: u64,
    pub retries: u32,
    /// Fixed part of a range's timeout.
    pub read_timeout: Duration,
    /// A range of `n` bytes may take `read_timeout + n / min_bytes_per_sec`.
    pub min_bytes_per_sec: u64,
    pub parallel: usize,
    /// Delay before retry n is `retry_delay × 2^(n-1)`.
    pub retry_delay: Duration,
}

impl Default for FetchOptions {
    fn default() -> Self {
        FetchOptions {
            chunk_bytes: CHUNK_BYTES,
            retries: RETRIES,
            read_timeout: READ_TIMEOUT,
            min_bytes_per_sec: MIN_BYTES_PER_SEC,
            parallel: PARALLEL_RANGES,
            retry_delay: Duration::from_secs(1),
        }
    }
}

impl FetchOptions {
    fn range_timeout(&self, bytes: u64) -> Duration {
        self.read_timeout + Duration::from_secs(bytes / self.min_bytes_per_sec.max(1))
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

/// What a download produced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fetched {
    pub sha256: [u8; 32],
    /// The first [`HEAD_BYTES`] bytes (fewer for a smaller object).
    pub head: Vec<u8>,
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
    fetch(store, key, size, Some(to), cancel, opts)
        .await
        .map(|f| f.sha256)
}

/// Stream `key` (declared `size` bytes), hashing it, into `to` (or nowhere when `None`).
pub async fn fetch(
    store: &dyn ObjectStore,
    key: &str,
    size: u64,
    to: Option<&Path>,
    cancel: &CancellationToken,
    opts: &FetchOptions,
) -> Result<Fetched, FetchError> {
    let io = |e: std::io::Error| FetchError::Io(e.to_string());
    let mut file = match to {
        Some(p) => Some(tokio::fs::File::create(p).await.map_err(io)?),
        None => None,
    };
    let mut hasher = Sha256::new();
    let mut head = Vec::with_capacity(HEAD_BYTES);
    let chunk = opts.chunk_bytes.max(1);
    let ranges: Vec<(u64, u64)> = (0..size.div_ceil(chunk))
        .map(|i| {
            let start = i * chunk;
            (start, (start + chunk).min(size) - 1)
        })
        .collect();
    let mut pending = ranges.into_iter();
    let mut in_flight = FuturesOrdered::new();
    let fetch_range = |(start, end): (u64, u64)| async move {
        let got = match get_with_retries(store, key, start, end, cancel, opts).await {
            Ok(b) => Ok(b),
            // The object ends before this range starts.
            Err(FetchError::Storage(msg)) if msg.contains("InvalidRange") => {
                Ok(bytes::Bytes::new())
            }
            Err(e) => Err(e),
        };
        (start, end, got)
    };
    for r in pending.by_ref().take(opts.parallel.max(1)) {
        in_flight.push_back(fetch_range(r));
    }
    let mut offset = 0u64;
    while let Some((start, end, got)) = in_flight.next().await {
        let bytes = got?;
        debug_assert_eq!(start, offset);
        let wanted = end - start + 1;
        let n = bytes.len() as u64;
        if n > wanted {
            return Err(FetchError::Storage(format!(
                "range read returned {n} bytes for {wanted}"
            )));
        }
        hasher.update(&bytes);
        if head.len() < HEAD_BYTES {
            let take = (HEAD_BYTES - head.len()).min(bytes.len());
            head.extend_from_slice(&bytes[..take]);
        }
        if let Some(f) = file.as_mut() {
            f.write_all(&bytes).await.map_err(io)?;
        }
        offset += n;
        if n < wanted {
            // Short read: the object ends before the declared size.
            return Err(FetchError::SizeMismatch {
                expected: size,
                got: offset,
            });
        }
        if let Some(r) = pending.next() {
            in_flight.push_back(fetch_range(r));
        }
    }
    // Anything after the declared end means the object is larger than declared.
    if let Some(extra) = probe_beyond(store, key, size, cancel, opts).await? {
        return Err(FetchError::SizeMismatch {
            expected: size,
            got: size + extra,
        });
    }
    if let Some(mut f) = file {
        f.flush().await.map_err(io)?;
        f.sync_all().await.map_err(io)?;
    }
    Ok(Fetched {
        sha256: hasher.finalize().into(),
        head,
    })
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
    let timeout = opts.range_timeout(end - start + 1);
    let mut attempt = 0u32;
    loop {
        if cancel.is_cancelled() {
            return Err(FetchError::Cancelled);
        }
        let got = tokio::select! {
            r = tokio::time::timeout(timeout, store.get_range(key, start, end)) => r,
            _ = cancel.cancelled() => return Err(FetchError::Cancelled),
        };
        let err = match got {
            Ok(Ok(bytes)) => return Ok(bytes),
            Ok(Err(StorageError::NotFound)) => return Err(FetchError::Missing),
            Ok(Err(StorageError::Rejected(m))) => return Err(FetchError::Storage(m)),
            Ok(Err(e)) => e.to_string(),
            Err(_) => "read stalled".to_string(),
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
            min_bytes_per_sec: MIN_BYTES_PER_SEC,
            parallel: 3,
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
    async fn hash_only_download_keeps_the_head_and_writes_nothing() {
        let store = MemoryStore::new();
        let body: Vec<u8> = (0..200u8).collect();
        store.put_object("k", &body);
        let got = fetch(&store, "k", 200, None, &CancellationToken::new(), &opts())
            .await
            .unwrap();
        let want: [u8; 32] = Sha256::digest(&body).into();
        assert_eq!(got.sha256, want);
        assert_eq!(got.head, body[..HEAD_BYTES].to_vec());
    }

    #[test]
    fn range_timeout_is_a_stall_limit() {
        let o = FetchOptions::default();
        // A 64 MiB range may take 60 s + 256 s: it must move at about 256 KiB/s on average.
        assert_eq!(o.range_timeout(CHUNK_BYTES), Duration::from_secs(60 + 256));
        assert_eq!(o.range_timeout(1), Duration::from_secs(60));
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
