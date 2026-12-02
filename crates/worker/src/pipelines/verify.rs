//! Verification of an original (D6): stream it from storage while hashing, compare with the
//! browser's SHA-256 (mismatch: `corrupt`), and check the magic bytes against the declared
//! format.
//!
//! - Content recognised as a **different** known format is `type_mismatch` (a renamed file).
//! - Text (an OBJ or CSV renamed) is `type_mismatch` as well.
//! - Binary content recognised as **nothing** we know is `corrupt` (QA3-10: random bytes
//!   named `.mov` are a damaged file, not a file of another type).
//!
//! Finals and brief documents are only hashed on the way and never written to scratch (W-1):
//! nothing processes their bytes. Everything else lands in `ctx.dir.source()`.

use domain::media::{sniff, sniff_matches};

use super::{JobCtx, PipelineError};
use crate::fetch::{FetchError, FetchOptions, fetch};
use crate::scratch::estimate;

/// Download, hash and sniff the original (into `ctx.dir.source()` when the job processes its
/// bytes). Returns the computed hash.
pub async fn verify(ctx: &JobCtx<'_>) -> Result<[u8; 32], PipelineError> {
    let source = ctx.dir.source();
    let keep = estimate::stores_source(ctx.job.kind, ctx.file.media_kind);
    let got = fetch(
        ctx.store,
        &ctx.file.object_key,
        ctx.file.size_bytes,
        keep.then_some(source.as_path()),
        &ctx.cancel,
        &FetchOptions::default(),
    )
    .await
    .map_err(fetch_error)?;
    if let Some(claimed) = ctx.file.sha256_claimed
        && claimed != got.sha256
    {
        return Err(PipelineError::Permanent(
            "corrupt",
            "the SHA-256 of the stored object differs from the one the browser computed".into(),
        ));
    }
    check_type(ctx.file.source_format, &got.head)?;
    Ok(got.sha256)
}

/// The type check of the first bytes against the declared format.
pub fn check_type(declared: domain::media::SourceFormat, head: &[u8]) -> Result<(), PipelineError> {
    let sniffed = sniff(head);
    if sniff_matches(declared, sniffed) {
        return Ok(());
    }
    Err(match sniffed {
        Some(other) => PipelineError::Permanent(
            "type_mismatch",
            format!(
                "declared {}, content looks like {}",
                declared.key(),
                other.key()
            ),
        ),
        // A format we know by name but do not process (MKV, AVI, GIF...): a file of another
        // type, not a damaged one (MEDIA-1).
        None if domain::media::sniff_unsupported(head).is_some() => PipelineError::Permanent(
            "type_mismatch",
            format!(
                "declared {}, content looks like {}",
                declared.key(),
                domain::media::sniff_unsupported(head).unwrap_or("another type")
            ),
        ),
        // Text (an OBJ, a CSV, a log renamed): a file of another type.
        None if looks_like_text(head) => PipelineError::Permanent(
            "type_mismatch",
            format!("declared {}, content is text", declared.key()),
        ),
        None => PipelineError::Permanent(
            "corrupt",
            format!(
                "declared {}, but the content is not a file of any known type",
                declared.key()
            ),
        ),
    })
}

/// Printable UTF-8 (tabs and line breaks allowed); a cut-off last character is fine.
fn looks_like_text(head: &[u8]) -> bool {
    let text = match std::str::from_utf8(head) {
        Ok(t) => t,
        Err(e) if e.error_len().is_none() => {
            std::str::from_utf8(&head[..e.valid_up_to()]).unwrap_or_default()
        }
        Err(_) => return false,
    };
    !text.is_empty()
        && text
            .chars()
            .all(|c| !c.is_control() || matches!(c, '\n' | '\r' | '\t'))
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

#[cfg(test)]
mod tests {
    use super::*;
    use domain::media::SourceFormat;

    #[test]
    fn unknown_bytes_are_corrupt_and_other_formats_a_mismatch() {
        let random = [0x13u8, 0x37, 0xC0, 0xDE, 0x00, 0x11, 0x22, 0x33, 0x44, 0x55];
        assert_eq!(
            check_type(SourceFormat::Mov, &random).unwrap_err().code(),
            "corrupt"
        );
        assert_eq!(
            check_type(SourceFormat::Mov, b"%PDF-1.7 ...")
                .unwrap_err()
                .code(),
            "type_mismatch"
        );
        assert_eq!(
            check_type(SourceFormat::Glb, b"# cube\nv 0 0 0\nv 1 0 0\nf 1 2 3\n")
                .unwrap_err()
                .code(),
            "type_mismatch",
            "a text file renamed is another type"
        );
        // MEDIA-1: a renamed MKV or AVI is another type, not a damaged file.
        for foreign in [
            &[0x1A, 0x45, 0xDF, 0xA3, 0x9F, 0x42, 0x86, 0x81][..],
            b"RIFF\0\0\0\0AVI LIST",
        ] {
            assert_eq!(
                check_type(SourceFormat::Mp4, foreign).unwrap_err().code(),
                "type_mismatch"
            );
        }
        // BigTIFF and a fragmented MP4 are what they say.
        assert!(check_type(SourceFormat::Tiff, b"II+\0\x08\0\0\0").is_ok());
        assert!(check_type(SourceFormat::Mp4, b"\0\0\0\x18styp msdh\0\0\0\0").is_ok());
        assert!(check_type(SourceFormat::Mov, b"\0\0\0\x18ftypisom\0\0\0\0").is_ok());
        assert!(check_type(SourceFormat::Other, &random).is_ok());
    }
}
