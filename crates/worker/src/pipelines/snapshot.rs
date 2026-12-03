//! Comment snapshots (Plan 4 Slice C, D30): one studio-only JPEG per sent or recorded comment,
//! for studio lists, My work (Plan 5) and Plan 7 messages. Clients never get them.
//!
//! - **Video:** the exact frame the comment is anchored to, cut from the video's one copy
//!   (`video_1080`, or `video_720` for a small source; the smallest on an old file) and
//!   scaled to 480 px wide. The proxy is copied to scratch and ffmpeg is told to start 24 frames
//!   before the wanted one (an input `-ss` aimed a quarter frame before frame `S`, which keeps
//!   frame `S` and drops the earlier ones), then `select=eq(n,k)` takes the frame `k` places in.
//!   That is the same frame-identity rule the player uses (`round(mediaTime x fps)`).
//! - **Still:** the `image_review` rendition scaled to 480 px wide (libvips).
//! - **3D:** the model rendered from the pin's camera and look by the render service
//!   ([`super::model_render::pin_snapshot`]), on the very `glb_web` rendition the pin was
//!   placed on.
//!
//! A draft or unrecorded logged comment is never snapshotted: `comment_for_snapshot` answers
//! `None` and the job is cancelled; the commit checks again.

use std::ffi::OsString;
use std::path::Path;
use std::time::Duration;

use db::worker_side::CommentForSnapshot;
use domain::ids::{CommentId, ProjectId, StudioId};
use domain::media::{Fps, MediaKind};
use tokio_util::sync::CancellationToken;

use super::image::tool_error;
use super::video::INPUT_OPTIONS;
use super::{PipelineError, RenderCtx, Rendered, model_render};
use crate::fetch::{FetchError, FetchOptions, fetch};
use crate::tools::{self, STDERR_CAP, ToolRun};

/// Snapshots are this wide.
pub const SNAPSHOT_WIDTH: u32 = 480;
/// ... and, for 3D views (16:9), this tall.
pub const SNAPSHOT_HEIGHT: u32 = 270;
/// Frames before the wanted one that ffmpeg starts decoding from.
const LEAD_FRAMES: u64 = 24;
/// JPEG quality scale (ffmpeg `-q:v`, 2 best to 31 worst).
const JPEG_Q: &str = "3";
/// A snapshot tool run may take this long (the job's own limit is 10 minutes).
const TOOL_BUDGET: Duration = Duration::from_secs(90);

/// `s/{studio}/p/{project}/c/{comment}/{run}/snapshot.jpg` (keys never contain user text). Each
/// run has its own `run` id (fix C-1/S-7): a run that loses its lease and queues its object for
/// collection can never name the object of the run that committed.
pub fn snapshot_key(
    studio: StudioId,
    project: ProjectId,
    comment: CommentId,
    run: uuid::Uuid,
) -> String {
    format!("s/{studio}/p/{project}/c/{comment}/{run}/snapshot.jpg")
}

/// Where to start decoding for `frame`: `(S, k)` with `S = frame - 24` (or 0) and `k = frame - S`,
/// the number of frames the filter graph sees before the wanted one.
pub fn frame_seek(frame: u64, _fps: Fps) -> (u64, u32) {
    let start = frame.saturating_sub(LEAD_FRAMES);
    (start, u32::try_from(frame - start).unwrap_or(u32::MAX))
}

fn os(items: &[&str]) -> Vec<OsString> {
    items.iter().map(OsString::from).collect()
}

/// ffmpeg arguments for the snapshot of `frame` of the proxy `src`, 480 px wide.
pub fn video_frame_args(src: &Path, out: &Path, frame: u64, fps: Fps) -> Vec<OsString> {
    let (start, k) = frame_seek(frame, fps);
    // Full-range output named explicitly: after an input seek the first frame arrives without a
    // colour range, and the JPEG encoder refuses limited-range YUV it was not told to convert.
    let filter = format!(
        "select=eq(n\\,{k}),scale={SNAPSHOT_WIDTH}:-2:flags=bicubic:out_range=full,format=yuvj420p,setsar=1"
    );
    let mut a = os(&[
        "-nostdin",
        "-hide_banner",
        "-loglevel",
        "error",
        "-nostats",
        "-y",
    ]);
    a.extend(os(&["-threads", &tools::threads().to_string()]));
    a.extend(os(INPUT_OPTIONS));
    if start > 0 {
        // A quarter frame before frame `start`: the first frame at or after it is frame `start`.
        let at = (start as f64 - 0.25) * f64::from(fps.den()) / f64::from(fps.num());
        a.extend(os(&["-ss", &format!("{at:.6}")]));
    }
    a.push("-i".into());
    a.push(src.as_os_str().to_owned());
    a.extend(os(&[
        "-map",
        "0:v:0",
        "-an",
        "-sn",
        "-dn",
        "-map_metadata",
        "-1",
        "-vf",
        &filter,
        "-fps_mode",
        "passthrough",
        "-frames:v",
        "1",
        "-q:v",
        JPEG_Q,
        "-update",
        "1",
        "-f",
        "image2",
    ]));
    a.push(out.as_os_str().to_owned());
    a
}

/// `vips thumbnail SRC OUT[Q=85,keep=none] 480 --size down --export-profile srgb`: 480 px wide
/// (never enlarged), upright, sRGB, no metadata.
pub fn vips_width_args(src: &Path, out: &Path) -> Vec<OsString> {
    let mut target: OsString = out.into();
    target.push("[Q=85,keep=none]");
    vec![
        "thumbnail".into(),
        src.into(),
        target,
        SNAPSHOT_WIDTH.to_string().into(),
        // Fit the width: the height box is far taller than any picture.
        "--height".into(),
        "100000".into(),
        "--size".into(),
        "down".into(),
        "--export-profile".into(),
        "srgb".into(),
        "--intent".into(),
        "perceptual".into(),
    ]
}

async fn run_tool(
    program: &'static str,
    args: Vec<OsString>,
    work: &Path,
    cancel: &CancellationToken,
) -> Result<Vec<u8>, PipelineError> {
    let run = ToolRun {
        program,
        args,
        cwd: work.to_path_buf(),
        timeout: TOOL_BUDGET,
        stderr_cap: STDERR_CAP,
    };
    tools::run(run, cancel)
        .await
        .map(|o| o.stdout)
        .map_err(tool_error)
}

/// Cut frame `frame` of the proxy at `src` into the JPEG `out`.
pub async fn extract_video_frame(
    src: &Path,
    out: &Path,
    work: &Path,
    frame: u64,
    fps: Fps,
    cancel: &CancellationToken,
) -> Result<(), PipelineError> {
    run_tool(
        "ffmpeg",
        video_frame_args(src, out, frame, fps),
        work,
        cancel,
    )
    .await?;
    check_written(out).await
}

/// Scale the still at `src` to a 480 px wide JPEG `out`.
pub async fn image_thumbnail(
    src: &Path,
    out: &Path,
    work: &Path,
    cancel: &CancellationToken,
) -> Result<(), PipelineError> {
    run_tool("vips", vips_width_args(src, out), work, cancel).await?;
    check_written(out).await
}

async fn check_written(out: &Path) -> Result<(), PipelineError> {
    match tokio::fs::metadata(out).await {
        Ok(m) if m.len() > 0 => Ok(()),
        // ffmpeg exits 0 with no output when the frame is past the end of the proxy.
        _ => Err(PipelineError::Permanent(
            "frame_missing",
            "the proxy has no such frame".into(),
        )),
    }
}

/// The height of the JPEG at `path` (`vipsheader -f height`).
async fn jpeg_height(
    path: &Path,
    work: &Path,
    cancel: &CancellationToken,
) -> Result<u32, PipelineError> {
    let out = run_tool(
        "vipsheader",
        vec!["-f".into(), "height".into(), path.into()],
        work,
        cancel,
    )
    .await?;
    String::from_utf8_lossy(&out)
        .trim()
        .parse()
        .map_err(|_| PipelineError::Transient("tool_failed", "vipsheader gave no height".into()))
}

fn fetch_error(e: FetchError) -> PipelineError {
    match e {
        FetchError::Missing => PipelineError::Transient("source_missing", e.to_string()),
        FetchError::SizeMismatch { .. } | FetchError::Storage(_) => {
            PipelineError::Transient("storage_unavailable", e.to_string())
        }
        FetchError::Io(_) => PipelineError::Transient("scratch_io", e.to_string()),
        FetchError::Cancelled => PipelineError::Transient("cancelled", String::new()),
    }
}

/// Copy the object `key` into scratch at `to`.
pub async fn download(ctx: &RenderCtx<'_>, key: &str, to: &Path) -> Result<(), PipelineError> {
    let meta = ctx
        .store
        .head(key)
        .await
        .map_err(|e| PipelineError::Transient("storage_unavailable", e.to_string()))?
        .ok_or_else(|| PipelineError::Transient("source_missing", format!("{key} is gone")))?;
    ctx.grow_scratch(meta.size.saturating_mul(2))?;
    fetch(
        ctx.store,
        key,
        meta.size,
        Some(to),
        &ctx.cancel,
        &FetchOptions::default(),
    )
    .await
    .map(|_| ())
    .map_err(fetch_error)
}

/// Make the snapshot of `c`.
pub async fn run_snapshot(
    ctx: &RenderCtx<'_>,
    c: &CommentForSnapshot,
) -> Result<Rendered, PipelineError> {
    let dir = ctx.dir.path();
    match c.kind {
        MediaKind::Video => {
            let (Some(frame), Some(fps)) = (c.frame, c.fps) else {
                return Err(PipelineError::Permanent(
                    "frame_missing",
                    "a video comment without a frame".into(),
                ));
            };
            let src = dir.join("proxy.mp4");
            download(ctx, &c.source_key, &src).await?;
            let out = dir.join("snapshot.jpg");
            extract_video_frame(&src, &out, dir, frame, fps, &ctx.cancel).await?;
            let height = jpeg_height(&out, dir, &ctx.cancel).await?;
            Ok(Rendered {
                local: out,
                content_type: "image/jpeg",
                width: SNAPSHOT_WIDTH,
                height,
            })
        }
        MediaKind::Image => {
            let src = dir.join("review");
            download(ctx, &c.source_key, &src).await?;
            let out = dir.join("snapshot.jpg");
            image_thumbnail(&src, &out, dir, &ctx.cancel).await?;
            let height = jpeg_height(&out, dir, &ctx.cancel).await?;
            Ok(Rendered {
                local: out,
                content_type: "image/jpeg",
                width: SNAPSHOT_WIDTH,
                height,
            })
        }
        MediaKind::Model => {
            // The render service reads only the render scratch (fix S-1).
            let (glb, _guard) = model_render::glb_target(ctx)?;
            download(ctx, &c.source_key, &glb).await?;
            model_render::pin_snapshot(ctx, c, &glb).await
        }
        MediaKind::Document => Err(PipelineError::Permanent(
            "unsupported_type",
            "documents have no snapshots".into(),
        )),
    }
}
