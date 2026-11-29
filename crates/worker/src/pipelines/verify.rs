//! Verification of an original (D6): stream it into scratch while hashing, compare with the
//! browser's SHA-256 (mismatch: `corrupt`), and check the magic bytes against the declared
//! format (mismatch: `type_mismatch`).

use domain::media::{sniff, sniff_matches};
use tokio::io::AsyncReadExt;

use super::{JobCtx, PipelineError};
use crate::fetch::{FetchError, download_and_hash};

/// Bytes read for the magic-number check.
const HEAD_BYTES: usize = 64;

/// Download, hash and sniff the original into `ctx.dir.source()`. Returns the computed hash.
pub async fn verify(ctx: &JobCtx<'_>) -> Result<[u8; 32], PipelineError> {
    let source = ctx.dir.source();
    let sha = download_and_hash(
        ctx.store,
        &ctx.file.object_key,
        ctx.file.size_bytes,
        &source,
        &ctx.cancel,
    )
    .await
    .map_err(fetch_error)?;
    if let Some(claimed) = ctx.file.sha256_claimed
        && claimed != sha
    {
        return Err(PipelineError::Permanent(
            "corrupt",
            "the SHA-256 of the stored object differs from the one the browser computed".into(),
        ));
    }
    let head = read_head(&source)
        .await
        .map_err(|e| PipelineError::Transient("scratch_io", e.to_string()))?;
    let sniffed = sniff(&head);
    if !sniff_matches(ctx.file.source_format, sniffed) {
        return Err(PipelineError::Permanent(
            "type_mismatch",
            format!(
                "declared {}, content looks like {}",
                ctx.file.source_format.key(),
                sniffed.map_or("nothing known", |f| f.key())
            ),
        ));
    }
    Ok(sha)
}

async fn read_head(path: &std::path::Path) -> std::io::Result<Vec<u8>> {
    let mut f = tokio::fs::File::open(path).await?;
    let mut head = vec![0u8; HEAD_BYTES];
    let mut filled = 0;
    while filled < HEAD_BYTES {
        let n = f.read(&mut head[filled..]).await?;
        if n == 0 {
            break;
        }
        filled += n;
    }
    head.truncate(filled);
    Ok(head)
}

fn fetch_error(e: FetchError) -> PipelineError {
    match e {
        FetchError::SizeMismatch { .. } => PipelineError::Permanent("corrupt", e.to_string()),
        FetchError::Missing => PipelineError::Transient("source_missing", e.to_string()),
        FetchError::Storage(_) => PipelineError::Transient("storage_unavailable", e.to_string()),
        FetchError::Io(_) => PipelineError::Transient("scratch_io", e.to_string()),
        FetchError::Cancelled => PipelineError::Transient("cancelled", String::new()),
    }
}
