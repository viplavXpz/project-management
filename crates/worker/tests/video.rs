//! The video pipeline (Task 9, D14/D15).
//!
//! Host tests check the pure parts (probe parsing, argument builders). The `media-tools` tests
//! run the real pipeline inside the worker image on the luma-coded fixtures from
//! `scripts/make-test-media.sh` (frame N of a fixture is a flat grey of luma `16 + mod(N*37, 220)`),
//! and check the proxies frame by frame with ffprobe:
//!
//! `docker compose -f deploy/docker-compose.dev.yml run --rm --no-deps worker-test cargo test --locked -p worker --features media-tools --test video`

use std::ffi::OsString;
use std::path::Path;

use domain::media::{Fps, Rendition, video_ladder};
use worker::pipelines::video::{
    VideoProbe, count_packets_args, ffprobe_args, parse_probe, poster_args, proxy_args, proxy_size,
    sprite_args, sprite_manifest, tile_height,
};
use worker::pipelines::{PipelineError, video};

fn sample(name: &str) -> String {
    let p = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/ffprobe")
        .join(name);
    std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}

fn strings(args: &[OsString]) -> Vec<String> {
    args.iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect()
}

/// The value after `flag` (the first occurrence).
fn value_of<'a>(args: &'a [String], flag: &str) -> &'a str {
    let i = args
        .iter()
        .position(|a| a == flag)
        .unwrap_or_else(|| panic!("{flag} missing in {args:?}"));
    &args[i + 1]
}

fn values_of<'a>(args: &'a [String], flag: &str) -> Vec<&'a str> {
    args.windows(2)
        .filter(|w| w[0] == flag)
        .map(|w| w[1].as_str())
        .collect()
}

#[test]
fn a_cut_off_source_is_told_from_a_hidden_frame() {
    // MEDIA-3: 72 of 150 frames is a cut-off upload; an edit list may hide a frame or two.
    assert!(video::source_incomplete(150, 72));
    assert!(video::source_incomplete(3000, 2900));
    assert!(!video::source_incomplete(150, 150));
    assert!(!video::source_incomplete(150, 148));
    assert!(!video::source_incomplete(150, 151));
    assert!(!video::source_incomplete(3000, 2975));
}

#[test]
fn an_odd_sized_source_is_flagged_when_its_proxy_loses_a_pixel() {
    // MEDIA-12: 853x479 is shown as 852x478.
    let mut p = parse_probe(&sample("prores_422hq_mov.json")).unwrap();
    p.width = 853;
    p.height = 479;
    assert!(video::size_rounded(&p, proxy_size(&p, 478)));
    p.width = 854;
    p.height = 480;
    assert!(!video::size_rounded(&p, proxy_size(&p, 480)));
    // Scaled down from 1080p is expected, not rounding.
    p.width = 1921;
    p.height = 1081;
    assert!(!video::size_rounded(&p, proxy_size(&p, 720)));
}

fn landscape(fps: Fps, audio: bool, hdr: bool) -> VideoProbe {
    let mut p = parse_probe(&sample("prores_422hq_mov.json")).unwrap();
    p.fps = fps;
    p.has_audio = audio;
    p.hdr = hdr;
    p.transfer = Some(if hdr { "smpte2084" } else { "bt709" }.into());
    p
}

#[test]
fn probe_parses_prores_mov_sample_json() {
    let p = parse_probe(&sample("prores_422hq_mov.json")).unwrap();
    assert_eq!((p.width, p.height), (1920, 1080));
    assert_eq!((p.coded_width, p.coded_height, p.rotation), (1920, 1080, 0));
    assert_eq!((p.fps.num(), p.fps.den()), (25, 1));
    assert!(!p.vfr);
    assert_eq!(p.frame_count, Some(250));
    assert_eq!(p.duration_ms, Some(10_000));
    assert!(p.has_audio, "pcm audio stream");
    assert!(!p.hdr && !p.has_alpha);
    assert_eq!(p.codec, "prores");
    assert_eq!(p.pix_fmt.as_deref(), Some("yuv422p10le"));
    // The timecode data stream's avg_frame_rate is not mistaken for the video's.
    assert!(p.raw.get("streams").is_some());
}

#[test]
fn probe_parses_rotated_iphone_json() {
    let p = parse_probe(&sample("iphone_rotated_hlg.json")).unwrap();
    // Coded landscape, displayed portrait.
    assert_eq!((p.coded_width, p.coded_height), (1920, 1080));
    assert_eq!(p.rotation, 270);
    assert_eq!((p.width, p.height), (1080, 1920));
    // 29.958 average against a nominal 30: constant within tolerance, the header rate wins.
    assert_eq!((p.fps.num(), p.fps.den()), (30, 1));
    assert!(!p.vfr);
    assert_eq!(p.frame_count, Some(215));
    assert_eq!(p.duration_ms, Some(7170));
    assert!(p.hdr, "HLG is HDR");
    assert_eq!(p.transfer.as_deref(), Some("arib-std-b67"));
    assert!(p.has_audio);
    assert_eq!(p.codec, "hevc");
}

#[test]
fn probe_edge_cases() {
    let mut v: serde_json::Value =
        serde_json::from_str(&sample("iphone_rotated_hlg.json")).unwrap();
    // A real VFR clip: average far below the nominal rate.
    v["streams"][0]["avg_frame_rate"] = "24/1".into();
    let p = parse_probe(&v.to_string()).unwrap();
    assert!(p.vfr);
    assert_eq!((p.fps.num(), p.fps.den()), (30, 1));
    // Nominal rate unusable (a 1/90000 timebase): the average is snapped to a common rate.
    v["streams"][0]["r_frame_rate"] = "90000/1".into();
    v["streams"][0]["avg_frame_rate"] = "2996/100".into();
    let p = parse_probe(&v.to_string()).unwrap();
    assert!(p.vfr);
    assert_eq!((p.fps.num(), p.fps.den()), (30000, 1001));
    // Over 120 fps constant: permanent.
    v["streams"][0]["r_frame_rate"] = "240/1".into();
    v["streams"][0]["avg_frame_rate"] = "240/1".into();
    assert!(matches!(
        parse_probe(&v.to_string()),
        Err(PipelineError::Permanent("unsupported_frame_rate", _))
    ));
    // Legacy rotate tag, anamorphic pixels.
    let mut v: serde_json::Value = serde_json::from_str(&sample("prores_422hq_mov.json")).unwrap();
    v["streams"][0]["width"] = 1440.into();
    v["streams"][0]["sample_aspect_ratio"] = "4:3".into();
    v["streams"][0]["tags"]["rotate"] = "180".into();
    let p = parse_probe(&v.to_string()).unwrap();
    assert_eq!((p.width, p.height, p.rotation), (1920, 1080, 180));
    // No video stream; not JSON at all.
    let audio_only = r#"{"streams":[{"codec_type":"audio","codec_name":"aac"}],"format":{}}"#;
    // MEDIA-2: audio only says so; it is not an unknown codec.
    assert!(matches!(
        parse_probe(audio_only),
        Err(PipelineError::Permanent("no_video_track", _))
    ));
    assert!(matches!(
        parse_probe(r#"{"streams":[],"format":{}}"#),
        Err(PipelineError::Permanent("unsupported_codec", _))
    ));
    assert!(matches!(
        parse_probe("not json"),
        Err(PipelineError::Permanent("unsupported_codec", _))
    ));
    // An attached cover picture is not the video.
    let cover = r#"{"streams":[{"codec_type":"video","codec_name":"mjpeg","width":600,"height":600,
        "r_frame_rate":"90000/1","avg_frame_rate":"0/0","disposition":{"attached_pic":1}}],"format":{}}"#;
    assert!(matches!(
        parse_probe(cover),
        Err(PipelineError::Permanent("unsupported_codec", _))
    ));
}

#[test]
fn ffprobe_args_are_json_with_streams() {
    let a = strings(&ffprobe_args(Path::new("/scratch/j/source")));
    for f in ["-show_format", "-show_streams"] {
        assert!(a.iter().any(|x| x == f), "{f}");
    }
    assert_eq!(value_of(&a, "-print_format"), "json");
    assert_eq!(a.last().map(String::as_str), Some("/scratch/j/source"));
}

#[test]
fn proxy_args_match_spec() {
    let fps = Fps::new(24000, 1001).unwrap();
    let p = landscape(fps, true, false);
    let a = strings(&proxy_args(
        &p,
        1080,
        6,
        Path::new("/s/source"),
        Path::new("/s/video_1080.mp4"),
    ));
    let has = |f: &str| a.iter().any(|x| x == f);
    // Input and output.
    assert_eq!(value_of(&a, "-i"), "/s/source");
    assert_eq!(a.last().map(String::as_str), Some("/s/video_1080.mp4"));
    // Video encoding.
    assert_eq!(value_of(&a, "-c:v"), "libx264");
    assert_eq!(value_of(&a, "-profile:v"), "high");
    assert_eq!(value_of(&a, "-pix_fmt"), "yuv420p");
    assert_eq!(value_of(&a, "-preset"), "medium");
    assert_eq!(value_of(&a, "-bf"), "0");
    assert_eq!(value_of(&a, "-g"), "12", "round(23.976 / 2)");
    assert_eq!(value_of(&a, "-keyint_min"), "12");
    assert_eq!(value_of(&a, "-sc_threshold"), "0");
    assert_eq!(value_of(&a, "-flags"), "+cgop", "closed GOP");
    // Frame rate: CFR at the exact source rational, timescale a multiple of it.
    assert_eq!(value_of(&a, "-fps_mode"), "cfr");
    assert_eq!(value_of(&a, "-r"), "24000/1001");
    assert_eq!(value_of(&a, "-video_track_timescale"), "24000");
    // Container.
    assert_eq!(
        value_of(&a, "-avoid_negative_ts"),
        "make_non_negative",
        "make_zero would stretch frame 0 by the AAC priming"
    );
    assert_eq!(value_of(&a, "-use_editlist"), "0");
    assert_eq!(value_of(&a, "-movflags"), "+faststart");
    assert_eq!(value_of(&a, "-map_metadata"), "-1");
    assert_eq!(value_of(&a, "-map_chapters"), "-1");
    // Input: the MOV demuxer, local files only, no data references (S-5); output MP4.
    assert_eq!(values_of(&a, "-f"), vec!["mov", "mp4"]);
    assert_eq!(value_of(&a, "-protocol_whitelist"), "file,pipe");
    assert_eq!(value_of(&a, "-enable_drefs"), "0");
    let input = a.iter().position(|x| x == "-i").unwrap();
    assert!(a.iter().position(|x| x == "-protocol_whitelist").unwrap() < input);
    // Colour.
    assert_eq!(value_of(&a, "-color_primaries"), "bt709");
    assert_eq!(value_of(&a, "-color_trc"), "bt709");
    assert_eq!(value_of(&a, "-colorspace"), "bt709");
    // Rate control per step.
    assert_eq!(value_of(&a, "-crf"), "20");
    assert_eq!(value_of(&a, "-maxrate"), "6M");
    assert_eq!(value_of(&a, "-bufsize"), "12M");
    // TOOL_THREADS for decoding and encoding.
    assert_eq!(values_of(&a, "-threads"), vec!["6", "6"]);
    // Audio: AAC 160k stereo 48 kHz.
    assert_eq!(values_of(&a, "-map"), vec!["0:v:0", "0:a:0"]);
    assert_eq!(value_of(&a, "-c:a"), "aac");
    assert_eq!(value_of(&a, "-b:a"), "160k");
    assert_eq!(value_of(&a, "-ac"), "2");
    assert_eq!(value_of(&a, "-ar"), "48000");
    assert!(!has("-an"));
    // Filter: zero-based timestamps, exact size, square pixels, BT.709, 8-bit 4:2:0.
    let vf = value_of(&a, "-vf");
    assert!(vf.starts_with("setpts=PTS-STARTPTS,"), "{vf}");
    assert!(vf.contains("scale=1920:1080:"), "{vf}");
    assert!(vf.contains("out_color_matrix=bt709"), "{vf}");
    assert!(vf.ends_with("setsar=1,format=yuv420p,setparams=color_primaries=bt709:color_trc=bt709:colorspace=bt709:range=tv"), "{vf}");
    assert!(!vf.contains("tonemap"), "{vf}");

    // 720 and 2160 rate control; no audio.
    let p = landscape(Fps::new(25, 1).unwrap(), false, false);
    let a = strings(&proxy_args(&p, 720, 1, Path::new("s"), Path::new("o")));
    assert_eq!(
        (
            value_of(&a, "-crf"),
            value_of(&a, "-maxrate"),
            value_of(&a, "-bufsize")
        ),
        ("21", "3M", "6M")
    );
    assert_eq!(value_of(&a, "-g"), "13", "round(25 / 2) rounds half up");
    assert_eq!(value_of(&a, "-video_track_timescale"), "10000");
    assert!(a.iter().any(|x| x == "-an"));
    assert_eq!(values_of(&a, "-map"), vec!["0:v:0"]);
    assert!(value_of(&a, "-vf").contains("scale=1280:720:"));
    let a = strings(&proxy_args(&p, 2160, 1, Path::new("s"), Path::new("o")));
    assert_eq!(
        (
            value_of(&a, "-crf"),
            value_of(&a, "-maxrate"),
            value_of(&a, "-bufsize")
        ),
        ("21", "20M", "40M")
    );

    // HDR: tone-mapped with zscale + hable, still tagged BT.709.
    let p = landscape(Fps::new(30000, 1001).unwrap(), false, true);
    let a = strings(&proxy_args(&p, 1080, 1, Path::new("s"), Path::new("o")));
    let vf = value_of(&a, "-vf");
    assert!(vf.contains("zscale=w=1920:h=1080"), "{vf}");
    assert!(vf.contains("tin=smpte2084"), "{vf}");
    assert!(vf.contains("tonemap=tonemap=hable"), "{vf}");
    assert!(
        vf.contains("format=yuv420p,setparams=color_primaries=bt709"),
        "{vf}"
    );
    assert_eq!(value_of(&a, "-r"), "30000/1001");
    assert_eq!(value_of(&a, "-video_track_timescale"), "30000");
    assert_eq!(value_of(&a, "-g"), "15");
}

#[test]
fn ladder_for_vertical_source() {
    let p = parse_probe(&sample("iphone_rotated_hlg.json")).unwrap();
    // Displayed 1080x1920: the short edge is the width.
    let ladder = video_ladder(p.width, p.height, false);
    assert_eq!(
        ladder,
        vec![(Rendition::Video720, 720), (Rendition::Video1080, 1080)]
    );
    assert_eq!(proxy_size(&p, 720), (720, 1280));
    assert_eq!(proxy_size(&p, 1080), (1080, 1920));
    let a = strings(&proxy_args(&p, 720, 1, Path::new("s"), Path::new("o")));
    assert!(
        value_of(&a, "-vf").contains("w=720:h=1280"),
        "HLG: zscale sizes"
    );
    // No 4K step for a 1080-wide vertical source even with 4K on.
    assert_eq!(video_ladder(p.width, p.height, true).len(), 2);
    // Odd sizes stay even.
    let mut q = p.clone();
    (q.width, q.height) = (1000, 563);
    assert_eq!(proxy_size(&q, 562), (998, 562));
}

#[test]
fn sprite_and_poster_args() {
    let fps = Fps::new(24, 1).unwrap();
    let plan = domain::media::sprite_plan(2 * 3600 * 24, fps);
    assert_eq!(tile_height(&plan, 1920, 1080), 90);
    assert_eq!(tile_height(&plan, 720, 1280), 284);
    // W-15: a very tall source is squeezed so 60 rows stay under the JPEG limit.
    let th = tile_height(&plan, 200, 4000);
    assert!(th * 60 <= video::SPRITE_MAX_HEIGHT, "{th}");
    assert_eq!(th % 2, 0);
    // Every input is read with the safe options (S-5).
    for args in [
        ffprobe_args(Path::new("s")),
        count_packets_args(Path::new("s")),
        poster_args(1, 640, 1, Path::new("s"), Path::new("o.jpg")),
    ] {
        let a = strings(&args);
        assert_eq!(value_of(&a, "-f"), "mov", "{a:?}");
        assert_eq!(value_of(&a, "-enable_drefs"), "0", "{a:?}");
    }
    assert_eq!(video::preset(2160), "fast");
    assert_eq!(video::preset(1080), "medium");

    let a = strings(&sprite_args(
        &plan,
        1920,
        1080,
        4,
        Path::new("p.mp4"),
        Path::new("sprite.jpg"),
    ));
    let vf = value_of(&a, "-vf");
    assert!(
        vf.starts_with(&format!(
            "select='not(mod(n\\,{}))',scale=160:90",
            plan.every_frames
        )),
        "{vf}"
    );
    assert!(vf.ends_with("tile=10x60"), "{vf}");
    assert_eq!(value_of(&a, "-fps_mode"), "passthrough");
    assert_eq!(value_of(&a, "-q:v"), "4");
    assert_eq!(value_of(&a, "-frames:v"), "1");
    let m = sprite_manifest(&plan, 90);
    assert_eq!(m["count"], 600);
    assert_eq!(
        (
            m["columns"].as_u64(),
            m["rows"].as_u64(),
            m["sheets"].as_u64()
        ),
        (Some(10), Some(60), Some(1))
    );
    assert_eq!(m["every_frames"], plan.every_frames);
    assert_eq!(
        (m["tile_width"].as_u64(), m["tile_height"].as_u64()),
        (Some(160), Some(90))
    );

    let a = strings(&poster_args(
        24,
        1280,
        2,
        Path::new("p.mp4"),
        Path::new("poster.jpg"),
    ));
    assert_eq!(
        value_of(&a, "-vf"),
        "select='eq(n\\,24)',scale=1280:-2:flags=bicubic,setsar=1"
    );
    assert_eq!(value_of(&a, "-frames:v"), "1");
    assert_eq!(a.last().map(String::as_str), Some("poster.jpg"));
}

#[cfg(feature = "media-tools")]
mod media {
    //! The real pipeline on the fixtures (inside the worker image).

    use std::path::{Path, PathBuf};
    use std::process::Command;
    use std::time::Instant;

    use chrono::{TimeZone, Utc};
    use db::jobs::Claimed;
    use db::worker_side::FileForJob;
    use domain::clock::FixedClock;
    use domain::ids::{FileId, JobId, ProjectId, StudioId};
    use domain::media::{
        FilePurpose, Fps, JobKind, MediaKind, Rendition, SourceFormat, poster_frame, sprite_plan,
    };
    use storage::MemoryStore;
    use tokio_util::sync::CancellationToken;
    use uuid::Uuid;
    use worker::pipelines::{JobCtx, Outcome, PipelineError, Produced, video};
    use worker::scratch::{JobDir, Scratch};

    fn fixture(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../web/tests/fixtures/media/video")
            .join(name)
    }

    struct Job {
        _tmp: tempfile::TempDir,
        dir: JobDir,
        claimed: Claimed,
        file: FileForJob,
    }

    /// A job directory holding `src` as its source.
    fn job(src: &Path, format: SourceFormat, proxy_4k: bool) -> Job {
        let tmp = tempfile::tempdir().unwrap();
        let scratch = Scratch::new(&tmp.path().join("video"), None).unwrap();
        let id = JobId::new();
        let dir = scratch.job_dir(id).unwrap();
        std::fs::copy(src, dir.source()).unwrap();
        let size = std::fs::metadata(src).unwrap().len();
        let file_id = FileId::new();
        Job {
            _tmp: tmp,
            dir,
            claimed: Claimed {
                id,
                kind: JobKind::ProcessVideo,
                payload: serde_json::json!({"file_id": file_id.to_string()}),
                attempt: 1,
                lease_token: Uuid::from_u128(1),
            },
            file: FileForJob {
                id: file_id,
                studio_id: StudioId::new(),
                project_id: ProjectId::new(),
                purpose: FilePurpose::Review,
                media_kind: MediaKind::Video,
                source_format: format,
                object_key: "s/x/original".into(),
                content_type: "video/mp4".into(),
                size_bytes: size,
                sha256_claimed: None,
                status: "processing".into(),
                deleted: false,
                exr_view: None,
                duration_ms: None,
                proxy_4k,
            },
        }
    }

    async fn process(j: &Job) -> Result<Outcome, PipelineError> {
        let store = MemoryStore::new();
        let clock = FixedClock::new(Utc.with_ymd_and_hms(2026, 11, 30, 10, 0, 0).unwrap());
        let ctx = JobCtx {
            job: &j.claimed,
            file: j.file.clone(),
            dir: &j.dir,
            store: &store,
            cancel: CancellationToken::new(),
            clock: &clock,
            scratch: None,
        };
        video::run(&ctx).await
    }

    fn rendition(o: &Outcome, kind: Rendition) -> &Produced {
        o.renditions
            .iter()
            .find(|r| r.kind == kind)
            .unwrap_or_else(|| panic!("no {kind:?} in {:?}", o.renditions))
    }

    fn kinds(o: &Outcome) -> Vec<Rendition> {
        o.renditions.iter().map(|r| r.kind).collect()
    }

    fn run_tool(program: &str, args: &[&str]) -> String {
        let out = Command::new(program).args(args).output().unwrap();
        assert!(
            out.status.success(),
            "{program} {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    }

    fn ffprobe_json(args: &[&str], path: &Path) -> serde_json::Value {
        let mut a = vec!["-v", "error", "-print_format", "json"];
        a.extend_from_slice(args);
        a.push(path.to_str().unwrap());
        serde_json::from_str(&run_tool("ffprobe", &a)).unwrap()
    }

    /// Average luma of every decoded frame, in decode order (8-bit scale).
    fn luma(path: &Path) -> Vec<f64> {
        let graph = format!(
            "movie={},format=yuv420p,signalstats",
            path.to_str().unwrap()
        );
        let out = run_tool(
            "ffprobe",
            &[
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                &graph,
                "-show_entries",
                "frame_tags=lavfi.signalstats.YAVG",
                "-of",
                "csv=p=0",
            ],
        );
        out.lines()
            .filter(|l| !l.trim().is_empty())
            .map(|l| l.split(',').next().unwrap().trim().parse::<f64>().unwrap())
            .collect()
    }

    /// Top-level box types of an MP4, plus every box type inside `moov` (recursively).
    fn boxes(path: &Path) -> (Vec<String>, Vec<String>) {
        fn walk(buf: &[u8], into: &mut Vec<String>, depth: usize) {
            const CONTAINERS: &[&[u8]] = &[
                b"moov", b"trak", b"edts", b"mdia", b"minf", b"stbl", b"udta", b"mvex", b"dinf",
            ];
            let mut i = 0;
            while i + 8 <= buf.len() {
                let mut size = u32::from_be_bytes(buf[i..i + 4].try_into().unwrap()) as usize;
                let kind = &buf[i + 4..i + 8];
                let mut header = 8;
                if size == 1 {
                    size = u64::from_be_bytes(buf[i + 8..i + 16].try_into().unwrap()) as usize;
                    header = 16;
                } else if size == 0 {
                    size = buf.len() - i;
                }
                if size < header || i + size > buf.len() {
                    break;
                }
                into.push(String::from_utf8_lossy(kind).into_owned());
                if depth > 0 && CONTAINERS.contains(&kind) {
                    walk(&buf[i + header..i + size], into, depth - 1);
                }
                i += size;
            }
        }
        let buf = std::fs::read(path).unwrap();
        let mut top = Vec::new();
        walk(&buf, &mut top, 0);
        // Find moov again and walk inside it.
        let mut inner = Vec::new();
        let mut i = 0;
        while i + 8 <= buf.len() {
            let size = u32::from_be_bytes(buf[i..i + 4].try_into().unwrap()) as usize;
            if &buf[i + 4..i + 8] == b"moov" {
                walk(&buf[i + 8..i + size], &mut inner, 8);
            }
            if size < 8 {
                break;
            }
            i += size;
        }
        (top, inner)
    }

    fn fixtures() -> Vec<(&'static str, SourceFormat, (u32, u32))> {
        vec![
            ("luma_23976_bframes.mp4", SourceFormat::Mp4, (24000, 1001)),
            ("luma_25_prores.mov", SourceFormat::Mov, (25, 1)),
            ("luma_2997_editlist.mov", SourceFormat::Mov, (30000, 1001)),
            ("vertical_9x16_24.mp4", SourceFormat::Mp4, (24, 1)),
        ]
    }

    #[tokio::test]
    async fn proxy_frames_match_source_frames() {
        for (name, format, _) in fixtures() {
            let src = fixture(name);
            let j = job(&src, format, false);
            let o = process(&j)
                .await
                .unwrap_or_else(|e| panic!("{name}: {e:?}"));
            let proxy = rendition(&o, Rendition::Video720);
            let want = luma(&src);
            let got = luma(&proxy.local);
            assert_eq!(got.len(), want.len(), "{name}: frame count");
            assert_eq!(o.probe.frame_count, Some(want.len() as u64), "{name}");
            assert_eq!(proxy.meta["frame_count"], want.len() as u64, "{name}");
            let last = want.len() - 1;
            for n in [0, 1, 2, last / 2, last] {
                assert!(
                    (got[n] - want[n]).abs() <= 3.0,
                    "{name}: frame {n}: proxy luma {} vs source {}",
                    got[n],
                    want[n]
                );
            }
            // And every other frame too: no duplicate or dropped frame anywhere.
            for (n, (g, w)) in got.iter().zip(&want).enumerate() {
                assert!((g - w).abs() <= 3.0, "{name}: frame {n}: {g} vs {w}");
            }
        }
    }

    #[tokio::test]
    async fn proxy_structure_is_frame_exact() {
        let mut cases = fixtures();
        cases.push(("rotated_90.mp4", SourceFormat::Mp4, (24000, 1001)));
        for (name, format, (num, den)) in cases {
            let src = fixture(name);
            if name == "luma_2997_editlist.mov" {
                let (_, inner) = boxes(&src);
                assert!(
                    inner.iter().any(|b| b == "elst"),
                    "the fixture has an edit list"
                );
            }
            let j = job(&src, format, false);
            let o = process(&j)
                .await
                .unwrap_or_else(|e| panic!("{name}: {e:?}"));
            let fps = Fps::new(num, den).unwrap();
            assert_eq!(o.probe.fps, Some(fps), "{name}");
            assert!(o.probe.flags.is_empty(), "{name}: {:?}", o.probe.flags);
            let proxy = rendition(&o, Rendition::Video720);
            let p = &proxy.local;

            let s = ffprobe_json(&["-show_streams", "-select_streams", "v:0"], p);
            let v = &s["streams"][0];
            assert_eq!(v["codec_name"], "h264", "{name}");
            assert_eq!(v["profile"], "High", "{name}");
            assert_eq!(v["pix_fmt"], "yuv420p", "{name}");
            assert_eq!(v["has_b_frames"], 0, "{name}");
            assert_eq!(v["r_frame_rate"], format!("{num}/{den}"), "{name}");
            assert_eq!(v["avg_frame_rate"], format!("{num}/{den}"), "{name}");
            let (timescale, _) = fps.track_timescale();
            assert_eq!(v["time_base"], format!("1/{timescale}"), "{name}");
            assert_eq!(v["color_transfer"], "bt709", "{name}");
            assert_eq!(v["color_primaries"], "bt709", "{name}");
            assert!(
                v.get("side_data_list").is_none(),
                "{name}: no display matrix: {v}"
            );
            let (w, h) = (v["width"].as_u64().unwrap(), v["height"].as_u64().unwrap());
            assert_eq!(
                (Some(w as u32), Some(h as u32)),
                (proxy.width, proxy.height),
                "{name}"
            );
            if name.starts_with("vertical") || name.starts_with("rotated") {
                assert_eq!((w, h), (180, 320), "{name}: displayed portrait");
            } else {
                assert_eq!((w, h), (320, 180), "{name}");
            }

            // Packets: the first at 0, constant duration, key frames at most a GOP apart.
            let pk = ffprobe_json(
                &[
                    "-select_streams",
                    "v:0",
                    "-show_entries",
                    "packet=pts,duration,flags",
                ],
                p,
            );
            let packets = pk["packets"].as_array().unwrap();
            assert_eq!(packets[0]["pts"], 0, "{name}: first frame at zero");
            let gop = u64::from(fps.gop_frames());
            let mut since_key = 0u64;
            let mut pts: Vec<i64> = Vec::new();
            for (i, pkt) in packets.iter().enumerate() {
                let key = pkt["flags"].as_str().unwrap().starts_with('K');
                if i == 0 {
                    assert!(key, "{name}: starts with a key frame");
                }
                if key {
                    since_key = 0;
                } else {
                    since_key += 1;
                    assert!(
                        since_key < gop,
                        "{name}: packet {i} is {since_key} frames after a key frame (gop {gop})"
                    );
                }
                pts.push(pkt["pts"].as_i64().unwrap());
            }
            let (_, ticks) = fps.track_timescale();
            for (i, w) in pts.windows(2).enumerate() {
                assert_eq!(
                    w[1] - w[0],
                    i64::from(ticks),
                    "{name}: frame {i} lasts one frame"
                );
            }

            // Boxes: moov before mdat, no edit list.
            let (top, inner) = boxes(p);
            let moov = top.iter().position(|b| b == "moov").unwrap();
            let mdat = top.iter().position(|b| b == "mdat").unwrap();
            assert!(moov < mdat, "{name}: faststart: {top:?}");
            assert!(
                !inner.iter().any(|b| b == "elst"),
                "{name}: no edit list: {inner:?}"
            );
            // Metadata stripped.
            let f = ffprobe_json(&["-show_format"], p);
            let tags = f["format"]["tags"].as_object().cloned().unwrap_or_default();
            assert!(
                tags.keys().all(|k| [
                    "major_brand",
                    "minor_version",
                    "compatible_brands",
                    "encoder"
                ]
                .contains(&k.as_str())),
                "{name}: {tags:?}"
            );
        }

        // Audio: AAC stereo 48 kHz from a mono 44.1 kHz source.
        let j = job(&fixture("luma_23976_bframes.mp4"), SourceFormat::Mp4, false);
        let o = process(&j).await.unwrap();
        let a = ffprobe_json(
            &["-show_streams", "-select_streams", "a:0"],
            &rendition(&o, Rendition::Video720).local,
        );
        let a = &a["streams"][0];
        assert_eq!(a["codec_name"], "aac");
        assert_eq!(a["channels"], 2);
        assert_eq!(a["sample_rate"], "48000");
    }

    #[tokio::test]
    async fn sprite_manifest_matches_sheets() {
        let j = job(&fixture("luma_25_prores.mov"), SourceFormat::Mov, false);
        let o = process(&j).await.unwrap();
        let frames = o.probe.frame_count.unwrap();
        let fps = Fps::new(25, 1).unwrap();
        let plan = sprite_plan(frames, fps);
        let sprite = rendition(&o, Rendition::Sprite);
        assert_eq!(sprite.content_type, "image/jpeg");
        let m = &sprite.meta;
        assert_eq!(m["every_frames"], plan.every_frames);
        assert_eq!(m["count"], plan.count);
        assert_eq!(m["columns"], plan.columns);
        assert_eq!(m["tile_width"], 160);
        assert_eq!(m["tile_height"], 90);
        assert_eq!(m["sheets"], 1);
        let rows = m["rows"].as_u64().unwrap();
        assert_eq!(rows, u64::from(plan.count.div_ceil(plan.columns)));
        let s = ffprobe_json(&["-show_streams"], &sprite.local);
        let (w, h) = (
            s["streams"][0]["width"].as_u64().unwrap(),
            s["streams"][0]["height"].as_u64().unwrap(),
        );
        assert_eq!(w, u64::from(plan.columns) * 160);
        assert_eq!(h, rows * 90);
        assert_eq!(
            (sprite.width, sprite.height),
            (Some(w as u32), Some(h as u32))
        );
        // Tile i shows frame i × every_frames: compare the luma of tile 1 with that frame.
        let crop = format!(
            "movie={},crop=160:90:160:0,format=yuv420p,signalstats",
            sprite.local.to_str().unwrap()
        );
        let tile = run_tool(
            "ffprobe",
            &[
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                &crop,
                "-show_entries",
                "frame_tags=lavfi.signalstats.YAVG",
                "-of",
                "csv=p=0",
            ],
        );
        let tile: f64 = tile.split(',').next().unwrap().trim().parse().unwrap();
        let want = luma(&fixture("luma_25_prores.mov"))[plan.every_frames as usize];
        // JPEG is full range: convert the studio-range source luma before comparing.
        let want_full = (want - 16.0) * 255.0 / 219.0;
        assert!(
            (tile - want).abs() <= 4.0 || (tile - want_full).abs() <= 4.0,
            "tile 1 luma {tile} vs frame {} luma {want}",
            plan.every_frames
        );

        let poster = rendition(&o, Rendition::Poster);
        assert_eq!(poster.meta["frame"], poster_frame(frames, fps));
        let s = ffprobe_json(&["-show_streams"], &poster.local);
        // The poster is never wider than the proxy (320 px here).
        assert_eq!(s["streams"][0]["width"], 320);
        assert_eq!(poster.width, Some(320));
        assert_eq!(poster.height, Some(180));
        assert_eq!(
            kinds(&o),
            vec![Rendition::Video720, Rendition::Sprite, Rendition::Poster]
        );
    }

    #[tokio::test]
    async fn hdr_source_flagged_approximate_colour() {
        let j = job(&fixture("hdr_pq_25.mp4"), SourceFormat::Mp4, false);
        let o = process(&j).await.unwrap();
        assert_eq!(o.probe.flags, vec!["approximate_colour".to_string()]);
        let s = ffprobe_json(
            &["-show_streams", "-select_streams", "v:0"],
            &rendition(&o, Rendition::Video720).local,
        );
        let v = &s["streams"][0];
        assert_eq!(v["color_transfer"], "bt709");
        assert_eq!(v["pix_fmt"], "yuv420p");
        assert_eq!(o.probe.frame_count, Some(25));
    }

    #[tokio::test]
    async fn garbage_file_is_incomplete_not_unsupported() {
        let tmp = tempfile::tempdir().unwrap();
        let noise: Vec<u8> = (0..200_000u32)
            .map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8)
            .collect();
        // Noise: ffprobe finds no index (`moov`) in it, so it is a damaged file, not an unknown
        // codec (MEDIA-2).
        let junk = tmp.path().join("junk.mp4");
        std::fs::write(&junk, &noise).unwrap();
        let j = job(&junk, SourceFormat::Mp4, false);
        match process(&j).await {
            Err(PipelineError::Permanent("incomplete_file", _)) => {}
            other => panic!("{other:?}"),
        }
        // An MP4 header followed by noise has no index (`moov`): a damaged or cut-short file, not
        // an unknown codec (MEDIA-2).
        let cut = tmp.path().join("cut.mp4");
        let mut bytes = b"\0\0\0\x18ftypmp42".to_vec();
        bytes.extend(&noise);
        std::fs::write(&cut, &bytes).unwrap();
        let j = job(&cut, SourceFormat::Mp4, false);
        match process(&j).await {
            Err(PipelineError::Permanent("incomplete_file", _)) => {}
            other => panic!("{other:?}"),
        }
        // An audio-only file is not a video either.
        let audio = tmp.path().join("tone.mp4");
        run_tool(
            "ffmpeg",
            &[
                "-nostdin",
                "-loglevel",
                "error",
                "-f",
                "lavfi",
                "-i",
                "sine=d=1",
                "-c:a",
                "aac",
                audio.to_str().unwrap(),
            ],
        );
        let j = job(&audio, SourceFormat::Mp4, false);
        assert!(matches!(
            process(&j).await,
            Err(PipelineError::Permanent("no_video_track", _))
        ));
    }

    /// A lavfi source rendered to a file in `dir`.
    fn generated(dir: &Path, name: &str, size: &str, rate: &str, secs: u32) -> PathBuf {
        let out = dir.join(name);
        run_tool(
            "ffmpeg",
            &[
                "-nostdin",
                "-loglevel",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                &format!("testsrc2=s={size}:r={rate}:d={secs}"),
                "-c:v",
                "libx264",
                "-preset",
                "ultrafast",
                "-crf",
                "30",
                "-pix_fmt",
                "yuv420p",
                out.to_str().unwrap(),
            ],
        );
        out
    }

    #[tokio::test]
    async fn ladder_respects_project_4k() {
        let tmp = tempfile::tempdir().unwrap();
        let uhd = generated(tmp.path(), "uhd.mp4", "3840x2160", "25", 1);
        let j = job(&uhd, SourceFormat::Mp4, false);
        let o = process(&j).await.unwrap();
        assert_eq!(
            kinds(&o),
            vec![
                Rendition::Video720,
                Rendition::Video1080,
                Rendition::Sprite,
                Rendition::Poster
            ]
        );
        assert_eq!(rendition(&o, Rendition::Video1080).width, Some(1920));
        let poster = rendition(&o, Rendition::Poster);
        assert_eq!((poster.width, poster.height), (Some(1280), Some(720)));

        let j = job(&uhd, SourceFormat::Mp4, true);
        let o = process(&j).await.unwrap();
        assert_eq!(
            kinds(&o),
            vec![
                Rendition::Video720,
                Rendition::Video1080,
                Rendition::Video2160,
                Rendition::Sprite,
                Rendition::Poster
            ]
        );
        let top = rendition(&o, Rendition::Video2160);
        assert_eq!((top.width, top.height), (Some(3840), Some(2160)));
        let s = ffprobe_json(&["-show_streams", "-select_streams", "v:0"], &top.local);
        assert_eq!(s["streams"][0]["height"], 2160);
        // Every step has the same frames.
        for r in o
            .renditions
            .iter()
            .filter(|r| r.content_type == "video/mp4")
        {
            assert_eq!(r.meta["frame_count"], 25, "{:?}", r.kind);
        }

        // A small source is never upscaled: one step at its own short edge.
        let small = generated(tmp.path(), "small.mp4", "640x360", "25", 1);
        let o = process(&job(&small, SourceFormat::Mp4, true))
            .await
            .unwrap();
        let p = rendition(&o, Rendition::Video720);
        assert_eq!((p.width, p.height), (Some(640), Some(360)));
    }

    /// The 1080p encode time of a 10 s source (recorded in the Task 9 commit).
    #[tokio::test]
    async fn encode_time_1080p_10s() {
        let tmp = tempfile::tempdir().unwrap();
        let src = generated(tmp.path(), "hd.mp4", "1920x1080", "25", 10);
        let j = job(&src, SourceFormat::Mp4, false);
        let started = Instant::now();
        let o = process(&j).await.unwrap();
        let took = started.elapsed();
        assert_eq!(o.probe.frame_count, Some(250));
        eprintln!(
            "TIMING: 10 s 1920x1080 25 fps -> 720 + 1080 proxies, sprite, poster in {:.1} s (TOOL_THREADS {})",
            took.as_secs_f64(),
            video::tool_threads()
        );
    }
}
