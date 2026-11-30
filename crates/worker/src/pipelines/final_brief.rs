//! Final masters and brief files (D8, D9): stored as uploaded, so after verification (hash and
//! type, done by `run_pipeline`) there is nothing to produce, except that a brief image gets a
//! thumbnail (D9, `image_thumb` from the stills pipeline). The thumbnail is best effort: when it
//! cannot be made the brief is still ready, flagged `thumbnail_failed`.

use domain::media::{JobKind, MediaKind};

use super::{JobCtx, Outcome, PipelineError, image};

pub async fn run(ctx: &JobCtx<'_>) -> Result<Outcome, PipelineError> {
    if wants_thumbnail(ctx.job.kind, ctx.file.media_kind) {
        return image::brief_thumbnail(ctx).await;
    }
    Ok(Outcome::default())
}

/// Only brief images get a thumbnail; final masters are delivered as they are.
pub fn wants_thumbnail(kind: JobKind, media: MediaKind) -> bool {
    kind == JobKind::ProcessBrief && media == MediaKind::Image
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_brief_images_get_a_thumbnail() {
        assert!(wants_thumbnail(JobKind::ProcessBrief, MediaKind::Image));
        assert!(!wants_thumbnail(JobKind::ProcessBrief, MediaKind::Document));
        assert!(!wants_thumbnail(JobKind::ProcessBrief, MediaKind::Video));
        assert!(!wants_thumbnail(JobKind::ProcessFinal, MediaKind::Image));
    }
}
