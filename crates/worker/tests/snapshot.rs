//! Plan 4 Slice C: comment snapshots (D30). The host tests check the argument builders and the
//! keys; the tests behind `media-tools` run ffmpeg and libvips in the worker image on the luma
//! fixtures (frame N of `luma_*` is a flat grey of luma `16 + mod(N*37, 220)`).

use std::ffi::OsString;
use std::path::Path;

use domain::media::Fps;
use worker::pipelines::snapshot::{SNAPSHOT_WIDTH, frame_seek, snapshot_key, video_frame_args};

fn strings(args: &[OsString]) -> Vec<String> {
    args.iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect()
}

fn value_of<'a>(args: &'a [String], flag: &str) -> &'a str {
    let i = args
        .iter()
        .position(|a| a == flag)
        .unwrap_or_else(|| panic!("{flag} in {args:?}"));
    &args[i + 1]
}

#[test]
fn snapshot_key_is_per_comment_and_never_user_text() {
    let studio = domain::ids::StudioId::new();
    let project = domain::ids::ProjectId::new();
    let comment = domain::ids::CommentId::new();
    let run = uuid::Uuid::now_v7();
    assert_eq!(
        snapshot_key(studio, project, comment, run),
        format!("s/{studio}/p/{project}/c/{comment}/{run}/snapshot.jpg")
    );
}

/// Fix C-1/S-7: every run writes its own object, so a run that lost its lease (and queues its
/// object for collection) can never name the object the live snapshot row points at.
#[test]
fn every_snapshot_run_has_its_own_key() {
    let studio = domain::ids::StudioId::new();
    let project = domain::ids::ProjectId::new();
    let comment = domain::ids::CommentId::new();
    let a = snapshot_key(studio, project, comment, uuid::Uuid::now_v7());
    let b = snapshot_key(studio, project, comment, uuid::Uuid::now_v7());
    assert_ne!(a, b);
}

#[test]
fn frame_seek_lands_on_the_frame_and_counts_from_it() {
    let fps = Fps::new(24, 1).unwrap();
    // Early frames are read from the start.
    assert_eq!(frame_seek(5, fps), (0, 5));
    // Later ones seek to just before frame N-24 and count from it.
    let (start, k) = frame_seek(47, fps);
    assert_eq!((start, k), (23, 24));
    // NTSC: the seek time is S * den / num (a little before it, so that frame S is kept).
    let ntsc = Fps::new(30000, 1001).unwrap();
    let (s, k) = frame_seek(100, ntsc);
    assert_eq!(s + u64::from(k), 100);
}

#[test]
fn video_frame_args_select_the_exact_frame_at_480_wide() {
    let fps = Fps::new(24, 1).unwrap();
    let args = strings(&video_frame_args(
        Path::new("/j/proxy.mp4"),
        Path::new("/j/s.jpg"),
        47,
        fps,
    ));
    // The seek is an input option (before -i): frames before it are never decoded into the graph.
    let ss = args.iter().position(|a| a == "-ss").unwrap();
    let i = args.iter().position(|a| a == "-i").unwrap();
    assert!(ss < i);
    let seek: f64 = args[ss + 1].parse().unwrap();
    assert!(
        seek < 23.0 / 24.0 && seek > 22.0 / 24.0,
        "just before frame 23: {seek}"
    );
    let vf = value_of(&args, "-vf");
    assert!(vf.contains("select=eq(n\\,24)"), "{vf}");
    assert!(vf.contains(&format!("scale={SNAPSHOT_WIDTH}:-2")), "{vf}");
    assert_eq!(value_of(&args, "-frames:v"), "1");
    assert_eq!(args.last().unwrap(), "/j/s.jpg");
    // Frame 0 needs no seek.
    let first = strings(&video_frame_args(
        Path::new("/j/p.mp4"),
        Path::new("/j/s.jpg"),
        0,
        fps,
    ));
    assert!(!first.iter().any(|a| a == "-ss"));
    assert!(value_of(&first, "-vf").contains("select=eq(n\\,0)"));
}

#[cfg(feature = "media-tools")]
mod tools {
    use super::*;
    use std::process::Command;
    use tokio_util::sync::CancellationToken;
    use worker::pipelines::snapshot::{extract_video_frame, image_thumbnail};

    fn fixture(name: &str) -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../web/tests/fixtures/media/video")
            .join(name)
    }

    /// Average luma of the JPEG, 0-255.
    fn mean_luma(path: &Path) -> f64 {
        let out = Command::new("vips")
            .args(["avg", path.to_str().unwrap()])
            .output()
            .unwrap();
        // `vips avg` of the colour image averages all bands; a flat grey has three equal ones.
        String::from_utf8_lossy(&out.stdout).trim().parse().unwrap()
    }

    #[tokio::test]
    async fn video_snapshot_is_exact_frame() {
        let dir = tempfile::tempdir().unwrap();
        let src = fixture("luma_23976_bframes.mp4");
        let fps = Fps::new(24000, 1001).unwrap();
        for n in [0u64, 30, 46] {
            let out = dir.path().join(format!("s{n}.jpg"));
            extract_video_frame(&src, &out, dir.path(), n, fps, &CancellationToken::new())
                .await
                .unwrap_or_else(|e| panic!("frame {n}: {e:?}"));
            // Limited-range luma 16 + m, as full-range JPEG grey: m * 255 / 219.
            let want = ((((n * 37) % 220) as f64) * 255.0 / 219.0).min(255.0);
            let got = mean_luma(&out);
            assert!(
                (got - want).abs() <= 3.0,
                "frame {n}: luma {got}, want {want}"
            );
        }
    }

    #[tokio::test]
    async fn image_snapshot_is_480_wide() {
        let dir = tempfile::tempdir().unwrap();
        let src = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../web/tests/fixtures/media/renditions/image/image_review.jpg");
        let out = dir.path().join("s.jpg");
        image_thumbnail(&src, &out, dir.path(), &CancellationToken::new())
            .await
            .unwrap();
        let w = Command::new("vipsheader")
            .args(["-f", "width", out.to_str().unwrap()])
            .output()
            .unwrap();
        let w: u32 = String::from_utf8_lossy(&w.stdout).trim().parse().unwrap();
        assert!(
            (SNAPSHOT_WIDTH - 2..=SNAPSHOT_WIDTH).contains(&w),
            "width {w}"
        );
    }
}
