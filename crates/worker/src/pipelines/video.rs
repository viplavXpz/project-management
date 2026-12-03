//! Video pipeline (D14, D15): frame-exact H.264 proxies, a sprite strip and a poster.
//!
//! 1. **Probe** the source with ffprobe ([`ffprobe_args`], [`parse_probe`]): display size
//!    (rotation and pixel aspect applied), the frame rate as a rational number from
//!    `r_frame_rate` cross-checked with `avg_frame_rate` (a disagreement is a VFR source,
//!    converted to CFR and flagged `vfr_source`), frame count, duration, audio, HDR transfer.
//! 2. **The proxy**: the one step of [`video_ladder`] (short edge 1080, or the source's own when
//!    smaller; never upscaling), with D14's frame-exact settings ([`proxy_args`]): CFR at the source rate, `libx264` High `yuv420p`,
//!    no B-frames, a closed GOP of `round(fps/2)` frames, first frame at 0, no edit list, a track
//!    timescale that is a multiple of the frame rate, faststart, BT.709 tags, metadata and
//!    chapters stripped. HDR (PQ/HLG) is tone-mapped (`zscale` + `tonemap=hable`) and flagged
//!    `approximate_colour`.
//! 3. The **frame count** is read back from the proxy (its sample count), so it is the number of frames a player sees, including for sources whose edit list
//!    hides samples.
//! 4. **Sprite** and **poster** are cut from the proxy, whose frame N is source frame N by
//!    construction (cheaper than decoding ProRes or 4K again, and already tone-mapped).
//!
//! Every tool gets what is left of the video budget `15 min + 25 × duration`
//! (`domain::media::tool_timeout`). Input ffmpeg cannot read is `unsupported_codec` (permanent).
//!
//! Every ffmpeg and ffprobe run reads its input with [`INPUT_OPTIONS`] (S-5): only the `file`
//! and `pipe` protocols, the QuickTime/MP4 demuxer named explicitly (the verified sniff says
//! the file is one), and data references (`dref` atoms pointing at other files or URLs)
//! ignored. After the probe the job's scratch reservation grows to what the proxies of a video
//! that long need (W-2).

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use domain::media::{
    Fps, JobKind, Rendition, SpritePlan, poster_frame, sprite_plan, tool_timeout, video_ladder,
};
use serde_json::{Value, json};

use super::{JobCtx, Outcome, PipelineError, Probe, Produced};
use crate::scratch::estimate;
use crate::tools::{self, STDERR_CAP, ToolError, ToolRun};

/// Input options of every ffmpeg and ffprobe run (S-5).
pub const INPUT_OPTIONS: &[&str] = &[
    "-protocol_whitelist",
    "file,pipe",
    "-f",
    "mov",
    "-enable_drefs",
    "0",
];
/// The tallest sprite sheet (JPEG's limit is 65 535 px).
pub const SPRITE_MAX_HEIGHT: u32 = 65_000;

/// Width of the poster JPEG (never wider than the proxy it is cut from).
pub const POSTER_WIDTH: u32 = 1280;
/// The ffprobe run before anything is known about the file.
const PROBE_TIMEOUT: Duration = Duration::from_secs(5 * 60);
/// `avg_frame_rate` differing from `r_frame_rate` by more than this (relative) is VFR.
const VFR_TOLERANCE: f64 = 0.01;
/// Most stderr kept in an error detail.
const DETAIL_CAP: usize = 1024;

/// What ffprobe says about a source.
#[derive(Debug, Clone, PartialEq)]
pub struct VideoProbe {
    /// Display size: rotation and sample aspect ratio applied.
    pub width: u32,
    pub height: u32,
    /// Coded size as stored.
    pub coded_width: u32,
    pub coded_height: u32,
    /// Display rotation in degrees (0, 90, 180, 270); ffmpeg applies it when decoding.
    pub rotation: u32,
    /// The output frame rate (the source's, or the chosen CFR rate for a VFR source).
    pub fps: Fps,
    pub vfr: bool,
    /// `nb_frames` from the container (or a packet count); an estimate until the proxy exists.
    pub frame_count: Option<u64>,
    pub duration_ms: Option<u64>,
    pub has_audio: bool,
    pub has_alpha: bool,
    /// PQ or HLG transfer.
    pub hdr: bool,
    pub transfer: Option<String>,
    pub codec: String,
    pub pix_fmt: Option<String>,
    /// ffprobe's JSON (studio only).
    pub raw: Value,
}

/// `ffprobe` arguments: JSON with format and streams (side data included).
pub fn ffprobe_args(src: &Path) -> Vec<OsString> {
    let mut a = os(&[
        "-v",
        "error",
        "-print_format",
        "json",
        "-show_format",
        "-show_streams",
    ]);
    a.extend(os(INPUT_OPTIONS));
    a.push(src.as_os_str().to_owned());
    a
}

/// `ffprobe` arguments that count the video packets (when `nb_frames` is missing).
pub fn count_packets_args(src: &Path) -> Vec<OsString> {
    let mut a = os(&[
        "-v",
        "error",
        "-count_packets",
        "-select_streams",
        "v:0",
        "-show_entries",
        "stream=nb_read_packets,nb_frames",
        "-print_format",
        "json",
    ]);
    a.extend(os(INPUT_OPTIONS));
    a.push(src.as_os_str().to_owned());
    a
}

fn unsupported(detail: impl Into<String>) -> PipelineError {
    PipelineError::Permanent("unsupported_codec", detail.into())
}

/// Parse ffprobe's JSON. No decodable video stream is `unsupported_codec`; a frame rate outside
/// 1-120 fps is `unsupported_frame_rate`.
pub fn parse_probe(text: &str) -> Result<VideoProbe, PipelineError> {
    let raw: Value =
        serde_json::from_str(text).map_err(|e| unsupported(format!("ffprobe output: {e}")))?;
    let streams = raw
        .get("streams")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let is_type = |s: &Value, t: &str| s.get("codec_type").and_then(Value::as_str) == Some(t);
    let video = streams
        .iter()
        .find(|s| {
            is_type(s, "video")
                && s.pointer("/disposition/attached_pic")
                    .and_then(Value::as_i64)
                    .unwrap_or(0)
                    == 0
        })
        .ok_or_else(|| {
            // Audio only (an m4a renamed .mp4, MEDIA-2): a file with nothing to show.
            if streams.iter().any(|s| is_type(s, "audio")) {
                PipelineError::Permanent("no_video_track", "the file has audio but no video".into())
            } else {
                unsupported("no video stream")
            }
        })?;
    let has_audio = streams.iter().any(|s| is_type(s, "audio"));

    let dim = |k: &str| {
        video
            .get(k)
            .and_then(Value::as_u64)
            .and_then(|v| u32::try_from(v).ok())
            .filter(|v| *v > 0)
    };
    let (Some(coded_width), Some(coded_height)) = (dim("width"), dim("height")) else {
        return Err(unsupported("the video stream has no size"));
    };
    let codec = str_field(video, "codec_name").unwrap_or_else(|| "unknown".into());

    // Sample aspect ratio: anamorphic sources are shown (and proxied) with square pixels.
    let mut display_w = coded_width;
    if let Some((n, d)) = str_field(video, "sample_aspect_ratio")
        .as_deref()
        .and_then(|s| rational(s, ':'))
        && n != d
    {
        display_w = u32::try_from(
            (u64::from(coded_width) * u64::from(n) + u64::from(d) / 2) / u64::from(d),
        )
        .unwrap_or(coded_width)
        .max(2);
    }
    let rotation = rotation_of(video);
    let (width, height) = if rotation % 180 == 90 {
        (coded_height, display_w)
    } else {
        (display_w, coded_height)
    };

    let (fps, vfr) = choose_fps(
        str_field(video, "r_frame_rate")
            .as_deref()
            .and_then(|s| rational(s, '/')),
        str_field(video, "avg_frame_rate")
            .as_deref()
            .and_then(|s| rational(s, '/')),
    )?;

    let frame_count = str_field(video, "nb_frames")
        .and_then(|s| s.parse::<u64>().ok())
        .filter(|n| *n > 0);
    let duration_ms = str_field(video, "duration")
        .or_else(|| {
            raw.pointer("/format/duration")
                .and_then(Value::as_str)
                .map(String::from)
        })
        .and_then(|s| s.parse::<f64>().ok())
        .filter(|d| d.is_finite() && *d > 0.0)
        .map(|d| (d * 1000.0).round() as u64)
        .or_else(|| frame_count.map(|n| n * 1000 * u64::from(fps.den()) / u64::from(fps.num())));
    let transfer = str_field(video, "color_transfer");
    let hdr = matches!(transfer.as_deref(), Some("smpte2084" | "arib-std-b67"));
    let pix_fmt = str_field(video, "pix_fmt");
    let has_alpha = pix_fmt.as_deref().is_some_and(pix_fmt_has_alpha);

    Ok(VideoProbe {
        width,
        height,
        coded_width,
        coded_height,
        rotation,
        fps,
        vfr,
        frame_count,
        duration_ms,
        has_audio,
        has_alpha,
        hdr,
        transfer,
        codec,
        pix_fmt,
        raw,
    })
}

fn str_field(v: &Value, k: &str) -> Option<String> {
    v.get(k).and_then(Value::as_str).map(String::from)
}

/// `"a/b"` (or `"a:b"`) with both parts positive.
fn rational(s: &str, sep: char) -> Option<(u32, u32)> {
    let (n, d) = s.split_once(sep)?;
    let n = n.trim().parse::<u32>().ok()?;
    let d = d.trim().parse::<u32>().ok()?;
    (n > 0 && d > 0).then_some((n, d))
}

/// Rotation from the display matrix (or the legacy `rotate` tag), as 0/90/180/270.
fn rotation_of(video: &Value) -> u32 {
    let from_side = video
        .get("side_data_list")
        .and_then(Value::as_array)
        .and_then(|l| {
            l.iter()
                .find_map(|sd| sd.get("rotation").and_then(Value::as_f64))
        });
    let from_tag = video
        .pointer("/tags/rotate")
        .and_then(Value::as_str)
        .and_then(|s| s.parse::<f64>().ok());
    let deg = from_side.or(from_tag).unwrap_or(0.0);
    if !deg.is_finite() {
        return 0;
    }
    let quarter = (deg / 90.0).round() as i64;
    (quarter.rem_euclid(4) * 90) as u32
}

fn pix_fmt_has_alpha(p: &str) -> bool {
    p.starts_with("yuva")
        || p.starts_with("gbrap")
        || p.starts_with("rgba")
        || p.starts_with("bgra")
        || p.starts_with("argb")
        || p.starts_with("abgr")
        || p.starts_with("ya")
}

/// Common frame rates a VFR source is snapped to.
const STANDARD_RATES: &[(u32, u32)] = &[
    (24000, 1001),
    (24, 1),
    (25, 1),
    (30000, 1001),
    (30, 1),
    (48, 1),
    (50, 1),
    (60000, 1001),
    (60, 1),
    (100, 1),
    (120000, 1001),
    (120, 1),
];

fn ratio(r: (u32, u32)) -> f64 {
    f64::from(r.0) / f64::from(r.1)
}

/// The output frame rate and whether the source is VFR.
fn choose_fps(
    r: Option<(u32, u32)>,
    avg: Option<(u32, u32)>,
) -> Result<(Fps, bool), PipelineError> {
    let fps = |(n, d): (u32, u32)| {
        Fps::new(n, d).map_err(|code| {
            PipelineError::Permanent(code, format!("frame rate {n}/{d} is outside 1-120 fps"))
        })
    };
    match (r, avg) {
        (Some(r), Some(a)) => {
            let (rf, af) = (ratio(r), ratio(a));
            if ((rf - af) / af).abs() <= VFR_TOLERANCE {
                // Constant: the exact rational from the stream header.
                fps(r)
                    .or_else(|e| fps(a).map_err(|_| e))
                    .map(|f| (f, false))
            } else if rf >= af && Fps::new(r.0, r.1).is_ok() {
                // VFR (e.g. a phone): CFR at the nominal rate, which covers the fastest part.
                Ok((fps(r)?, true))
            } else {
                Ok((fps(snap(a))?, true))
            }
        }
        (Some(only), None) | (None, Some(only)) => Ok((fps(only)?, false)),
        (None, None) => Err(unsupported("the video stream has no frame rate")),
    }
}

/// The nearest common rate within 3 %, else the whole number of frames per second.
fn snap(a: (u32, u32)) -> (u32, u32) {
    let af = ratio(a);
    STANDARD_RATES
        .iter()
        .copied()
        .min_by(|x, y| (ratio(*x) - af).abs().total_cmp(&(ratio(*y) - af).abs()))
        .filter(|s| ((ratio(*s) - af) / af).abs() <= 0.03)
        .unwrap_or(((af.round() as u32).max(1), 1))
}

/// Round to the nearest even number, at least 2.
fn even(x: f64) -> u32 {
    (((x / 2.0).round() as u32) * 2).max(2)
}

/// The proxy's size for a ladder step (`short_edge` from [`video_ladder`]).
pub fn proxy_size(probe: &VideoProbe, short_edge: u32) -> (u32, u32) {
    let (w, h) = (f64::from(probe.width), f64::from(probe.height));
    let s = f64::from(short_edge);
    if probe.width >= probe.height {
        (even(s * w / h), short_edge)
    } else {
        (short_edge, even(s * h / w))
    }
}

/// x264 preset of the one review copy: `veryfast` (small-server S1). The server has two slow
/// vCPUs shared with the site; speed matters more than a few percent of file size, and the
/// settings that keep comments on the exact frame (no B-frames, closed GOP, CFR) are set apart
/// from the preset in [`proxy_args`].
pub fn preset(_short_edge: u32) -> &'static str {
    "veryfast"
}

/// Encoder rate control: (crf, maxrate, bufsize). One setting for every size: crf 21, capped at
/// 5 Mbit/s, which is plenty for a 1080p review copy and keeps playback light on a phone.
fn rate_control(_short_edge: u32) -> (&'static str, &'static str, &'static str) {
    ("21", "5M", "10M")
}

/// The video filter of a proxy: scale (with tone-mapping for HDR), square pixels, 8-bit 4:2:0
/// in BT.709, and timestamps that start at zero.
fn proxy_filter(probe: &VideoProbe, w: u32, h: u32) -> String {
    let scale = if probe.hdr {
        let tin = probe.transfer.as_deref().unwrap_or("smpte2084");
        format!(
            "zscale=w={w}:h={h}:filter=bicubic:tin={tin}:pin=2020:min=2020_ncl:rin=tv:t=linear:npl=100,\
             format=gbrpf32le,zscale=p=709,tonemap=tonemap=hable:desat=0,\
             zscale=t=709:m=709:r=tv"
        )
    } else {
        format!("scale={w}:{h}:flags=bicubic:out_color_matrix=bt709:out_range=tv")
    };
    format!(
        "setpts=PTS-STARTPTS,{scale},setsar=1,format=yuv420p,\
         setparams=color_primaries=bt709:color_trc=bt709:colorspace=bt709:range=tv"
    )
}

/// ffmpeg arguments for one proxy (D14).
pub fn proxy_args(
    probe: &VideoProbe,
    short_edge: u32,
    threads: u32,
    src: &Path,
    out: &Path,
) -> Vec<OsString> {
    let (w, h) = proxy_size(probe, short_edge);
    let fps = probe.fps;
    let gop = fps.gop_frames().to_string();
    let (timescale, _) = fps.track_timescale();
    let (crf, maxrate, bufsize) = rate_control(short_edge);
    let threads = threads.max(1).to_string();
    let rate = format!("{}/{}", fps.num(), fps.den());

    let mut a = os(&[
        "-nostdin",
        "-hide_banner",
        "-loglevel",
        "error",
        "-nostats",
        "-y",
    ]);
    a.extend(os(&["-threads", &threads]));
    a.extend(os(INPUT_OPTIONS));
    a.push("-i".into());
    a.push(src.as_os_str().to_owned());
    a.extend(os(&["-map", "0:v:0"]));
    if probe.has_audio {
        a.extend(os(&["-map", "0:a:0"]));
    }
    a.extend(os(&[
        "-map_metadata",
        "-1",
        "-map_chapters",
        "-1",
        "-sn",
        "-dn",
        "-vf",
        &proxy_filter(probe, w, h),
        "-fps_mode",
        "cfr",
        "-r",
        &rate,
        "-c:v",
        "libx264",
        "-profile:v",
        "high",
        "-pix_fmt",
        "yuv420p",
        "-preset",
        preset(short_edge),
        "-crf",
        crf,
        "-maxrate",
        maxrate,
        "-bufsize",
        bufsize,
        "-bf",
        "0",
        "-g",
        &gop,
        "-keyint_min",
        &gop,
        "-sc_threshold",
        "0",
        "-flags",
        "+cgop",
        "-color_primaries",
        "bt709",
        "-color_trc",
        "bt709",
        "-colorspace",
        "bt709",
        "-color_range",
        "tv",
        "-threads",
        &threads,
    ]));
    if probe.has_audio {
        a.extend(os(&[
            "-af",
            "asetpts=PTS-STARTPTS",
            "-c:a",
            "aac",
            "-b:a",
            "160k",
            "-ac",
            "2",
            "-ar",
            "48000",
        ]));
    } else {
        a.push("-an".into());
    }
    a.extend(os(&[
        "-avoid_negative_ts",
        "make_non_negative",
        "-use_editlist",
        "0",
        "-video_track_timescale",
        &timescale.to_string(),
        "-movflags",
        "+faststart",
        "-max_muxing_queue_size",
        "4096",
        "-f",
        "mp4",
    ]));
    a.push(out.as_os_str().to_owned());
    a
}

/// The sprite's tile height for a proxy of `width × height` (tiles are 160 px wide).
/// A tile's height for a `width × height` proxy, clamped so the sheet stays under
/// [`SPRITE_MAX_HEIGHT`] (W-15: a very tall source would otherwise make an image no decoder
/// accepts; such tiles are squeezed instead).
pub fn tile_height(plan: &SpritePlan, width: u32, height: u32) -> u32 {
    let natural = even(f64::from(plan.tile_width) * f64::from(height) / f64::from(width.max(1)));
    let rows = sprite_rows(plan).max(1);
    let cap = (SPRITE_MAX_HEIGHT / rows) & !1;
    natural.min(cap.max(2))
}

/// Rows of the single sprite image: all sheets stacked top to bottom.
pub fn sprite_rows(plan: &SpritePlan) -> u32 {
    if plan.columns == 0 {
        0
    } else {
        plan.count.div_ceil(plan.columns)
    }
}

/// ffmpeg arguments for the sprite (D15): one thumbnail every `every_frames` frames of the
/// proxy `src` (`proxy_w × proxy_h`), tiled `columns` wide into one JPEG.
pub fn sprite_args(
    plan: &SpritePlan,
    proxy_w: u32,
    proxy_h: u32,
    threads: u32,
    src: &Path,
    out: &Path,
) -> Vec<OsString> {
    let th = tile_height(plan, proxy_w, proxy_h);
    let filter = format!(
        "select='not(mod(n\\,{k}))',scale={tw}:{th}:flags=bicubic,setsar=1,tile={c}x{r}",
        k = plan.every_frames.max(1),
        tw = plan.tile_width,
        c = plan.columns.max(1),
        r = sprite_rows(plan).max(1),
    );
    let threads = threads.max(1).to_string();
    let mut a = os(&[
        "-nostdin",
        "-hide_banner",
        "-loglevel",
        "error",
        "-nostats",
        "-y",
    ]);
    a.extend(os(&["-threads", &threads]));
    a.extend(os(INPUT_OPTIONS));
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
        "4",
        "-update",
        "1",
        "-f",
        "image2",
    ]));
    a.push(out.as_os_str().to_owned());
    a
}

/// ffmpeg arguments for the poster: frame `frame` of the proxy `src`, `width` px wide.
pub fn poster_args(frame: u64, width: u32, threads: u32, src: &Path, out: &Path) -> Vec<OsString> {
    let filter = format!("select='eq(n\\,{frame})',scale={width}:-2:flags=bicubic,setsar=1");
    let threads = threads.max(1).to_string();
    let mut a = os(&[
        "-nostdin",
        "-hide_banner",
        "-loglevel",
        "error",
        "-nostats",
        "-y",
    ]);
    a.extend(os(&["-threads", &threads]));
    a.extend(os(INPUT_OPTIONS));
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
        "3",
        "-update",
        "1",
        "-f",
        "image2",
    ]));
    a.push(out.as_os_str().to_owned());
    a
}

fn os(items: &[&str]) -> Vec<OsString> {
    items.iter().map(OsString::from).collect()
}

/// Threads per tool: `TOOL_THREADS` (1-256), else the CPUs available. Same rule as
/// `Config::tool_threads`, read here because pipelines get no configuration.
pub fn tool_threads() -> u32 {
    tools::threads()
}

/// The tail of `s`, at most [`DETAIL_CAP`] bytes, on a character boundary.
fn tail(s: &str) -> String {
    let s = s.trim();
    if s.len() <= DETAIL_CAP {
        return s.to_string();
    }
    let mut start = s.len() - DETAIL_CAP;
    while !s.is_char_boundary(start) {
        start += 1;
    }
    s[start..].to_string()
}

/// How a failed tool run is classified. A tool that exits with an error on input it was given
/// cannot read it (`unsupported_codec`, permanent), unless the disk was full.
fn tool_error(step: &str, e: ToolError) -> PipelineError {
    match e {
        ToolError::Spawn { program, message } => {
            PipelineError::Transient("tool_unavailable", format!("{program}: {message}"))
        }
        ToolError::Timeout {
            program,
            stderr_tail,
        } => PipelineError::Transient(
            "processing_timeout",
            format!("{step}: {program} timed out; {}", tail(&stderr_tail)),
        ),
        ToolError::Cancelled { .. } => PipelineError::Transient("cancelled", String::new()),
        ToolError::NonZero {
            program,
            code,
            stderr_tail,
        } => {
            let detail = format!(
                "{step}: {program} exited with {code:?}: {}",
                tail(&stderr_tail)
            );
            if stderr_tail.contains("No space left on device") {
                PipelineError::Transient("scratch_io", detail)
            } else if tools::resources_exhausted(&stderr_tail) {
                PipelineError::Transient("tool_resources", detail)
            } else if code.is_none() {
                // Killed by a signal (out of memory, for example): may work next time.
                PipelineError::Transient("tool_crashed", detail)
            } else if tools::input_truncated(&stderr_tail) {
                // A file with no index or cut short: damaged, not an unknown codec (MEDIA-2).
                PipelineError::Permanent("incomplete_file", detail)
            } else {
                PipelineError::Permanent("unsupported_codec", detail)
            }
        }
    }
}

/// The remaining budget of the whole pipeline, or `processing_timeout` when it is spent.
fn remaining(deadline: Instant, step: &str) -> Result<Duration, PipelineError> {
    deadline
        .checked_duration_since(Instant::now())
        .filter(|d| !d.is_zero())
        .ok_or_else(|| {
            PipelineError::Transient("processing_timeout", format!("no time left for {step}"))
        })
}

async fn tool(
    ctx: &JobCtx<'_>,
    program: &'static str,
    args: Vec<OsString>,
    timeout: Duration,
    step: &str,
) -> Result<Vec<u8>, PipelineError> {
    tool_full(ctx, program, args, timeout, step)
        .await
        .map(|o| o.stdout)
}

/// As [`tool`], keeping what the tool printed on stderr (a decoder that coped with damaged
/// data still says so, MEDIA-3).
async fn tool_full(
    ctx: &JobCtx<'_>,
    program: &'static str,
    args: Vec<OsString>,
    timeout: Duration,
    step: &str,
) -> Result<tools::ToolOutput, PipelineError> {
    let run = ToolRun {
        program,
        args,
        cwd: ctx.dir.path().to_path_buf(),
        timeout,
        stderr_cap: STDERR_CAP,
    };
    tools::run(run, &ctx.cancel)
        .await
        .map_err(|e| tool_error(step, e))
}

/// The number of video samples in an MP4 written by [`proxy_args`] (no edit list: every sample
/// is shown).
async fn proxy_frames(
    ctx: &JobCtx<'_>,
    path: &Path,
    deadline: Instant,
) -> Result<u64, PipelineError> {
    let timeout = remaining(deadline, "proxy probe")?.min(PROBE_TIMEOUT);
    let out = tool(
        ctx,
        "ffprobe",
        count_packets_args(path),
        timeout,
        "proxy probe",
    )
    .await?;
    let v: Value = serde_json::from_slice(&out)
        .map_err(|e| PipelineError::Transient("proxy_invalid", format!("ffprobe output: {e}")))?;
    let field = |k: &str| {
        v.pointer(&format!("/streams/0/{k}"))
            .and_then(Value::as_str)
            .and_then(|s| s.parse::<u64>().ok())
    };
    field("nb_read_packets")
        .or_else(|| field("nb_frames"))
        .filter(|n| *n > 0)
        .ok_or_else(|| PipelineError::Transient("proxy_invalid", "the proxy has no frames".into()))
}

pub async fn run(ctx: &JobCtx<'_>) -> Result<Outcome, PipelineError> {
    let src = ctx.dir.source();
    let threads = tool_threads();

    // 1. Probe.
    let out = tool(ctx, "ffprobe", ffprobe_args(&src), PROBE_TIMEOUT, "probe").await?;
    let text = String::from_utf8_lossy(&out);
    let mut probe = parse_probe(&text)?;
    let ladder = video_ladder(probe.width, probe.height);
    if ladder.is_empty() {
        return Err(unsupported(format!(
            "video size {}x{}",
            probe.width, probe.height
        )));
    }
    // The proxies of a video this long must fit in scratch too (W-2).
    if let Some(ms) = probe.duration_ms {
        ctx.grow_scratch(
            ctx.file
                .size_bytes
                .saturating_add(estimate::video_outputs(ms))
                .saturating_add(estimate::MARGIN),
        )?;
    }
    // What the container says it holds, before any packet count of ours.
    let declared_frames = probe.frame_count;

    let budget = tool_timeout(
        JobKind::ProcessVideo,
        ctx.file.source_format,
        ctx.file.size_bytes,
        probe.duration_ms,
    );
    let deadline = Instant::now() + budget;
    if probe.frame_count.is_none() {
        let timeout = remaining(deadline, "packet count")?;
        let out = tool(
            ctx,
            "ffprobe",
            count_packets_args(&src),
            timeout,
            "packet count",
        )
        .await?;
        let v: Value = serde_json::from_slice(&out).unwrap_or(Value::Null);
        probe.frame_count = v
            .pointer("/streams/0/nb_read_packets")
            .and_then(Value::as_str)
            .and_then(|s| s.parse::<u64>().ok())
            .filter(|n| *n > 0);
    }

    // 2. The proxy (one step; the loop keeps the frame-count cross-check should a step return).
    let mut renditions = Vec::with_capacity(ladder.len() + 2);
    let mut top: Option<(PathBuf, u32, u32)> = None;
    let mut frame_count: Option<u64> = None;
    let (timescale, ticks) = probe.fps.track_timescale();
    let mut damaged = false;
    for (kind, short_edge) in &ladder {
        let path = ctx.dir.path().join(format!("{}.mp4", kind.key()));
        let timeout = remaining(deadline, kind.key())?;
        let made = tool_full(
            ctx,
            "ffmpeg",
            proxy_args(&probe, *short_edge, threads, &src, &path),
            timeout,
            kind.key(),
        )
        .await?;
        damaged |= tools::decode_damage(&made.stderr_tail);
        let frames = proxy_frames(ctx, &path, deadline).await?;
        match frame_count {
            None => frame_count = Some(frames),
            Some(n) if n != frames => {
                return Err(PipelineError::Transient(
                    "proxy_frame_mismatch",
                    format!("{} has {frames} frames, the smaller proxy {n}", kind.key()),
                ));
            }
            Some(_) => {}
        }
        let (w, h) = proxy_size(&probe, *short_edge);
        renditions.push(Produced {
            kind: *kind,
            local: path.clone(),
            content_type: "video/mp4",
            width: Some(w),
            height: Some(h),
            meta: json!({
                "fps": {"num": probe.fps.num(), "den": probe.fps.den()},
                "frame_count": frames,
                "timescale": timescale,
                "ticks_per_frame": ticks,
                "gop_frames": probe.fps.gop_frames(),
                "has_audio": probe.has_audio,
            }),
        });
        top = Some((path, w, h));
    }
    let (Some((top_path, top_w, top_h)), Some(frame_count)) = (top, frame_count) else {
        return Err(unsupported("no proxy was produced"));
    };

    // 3. Sprite strip.
    let plan = sprite_plan(frame_count, probe.fps);
    let sprite = ctx.dir.path().join("sprite.jpg");
    let timeout = remaining(deadline, "sprite")?;
    tool(
        ctx,
        "ffmpeg",
        sprite_args(&plan, top_w, top_h, threads, &top_path, &sprite),
        timeout,
        "sprite",
    )
    .await?;
    let th = tile_height(&plan, top_w, top_h);
    let rows = sprite_rows(&plan);
    renditions.push(Produced {
        kind: Rendition::Sprite,
        local: sprite,
        content_type: "image/jpeg",
        width: Some(plan.tile_width * plan.columns),
        height: Some(th * rows),
        meta: sprite_manifest(&plan, th),
    });

    // 4. Poster.
    let frame = poster_frame(frame_count, probe.fps);
    let poster_w = POSTER_WIDTH.min(top_w) & !1;
    let poster = ctx.dir.path().join("poster.jpg");
    let timeout = remaining(deadline, "poster")?;
    tool(
        ctx,
        "ffmpeg",
        poster_args(frame, poster_w, threads, &top_path, &poster),
        timeout,
        "poster",
    )
    .await?;
    renditions.push(Produced {
        kind: Rendition::Poster,
        local: poster,
        content_type: "image/jpeg",
        width: Some(poster_w),
        height: Some(even(
            f64::from(poster_w) * f64::from(top_h) / f64::from(top_w),
        )),
        meta: json!({ "frame": frame }),
    });

    let mut flags = Vec::new();
    // MEDIA-3: a source that decodes with errors, or that has fewer frames than its index says
    // (an upload cut off after the index), still gets a preview, with a flag.
    if damaged {
        flags.push("decode_errors".to_string());
    }
    if declared_frames.is_some_and(|d| source_incomplete(d, frame_count)) {
        flags.push("source_incomplete".to_string());
    }
    // MEDIA-12: yuv420p needs even sizes, so an odd source is shown one pixel smaller.
    if let Some((_, edge)) = ladder.first()
        && size_rounded(&probe, proxy_size(&probe, *edge))
    {
        flags.push("size_rounded".to_string());
    }
    if probe.vfr {
        flags.push("vfr_source".to_string());
    }
    if probe.hdr {
        flags.push("approximate_colour".to_string());
    }
    let mut raw = probe.raw.clone();
    if let Value::Object(m) = &mut raw {
        m.insert(
            "xp".into(),
            json!({
                "source_frames_declared": probe.frame_count,
                "rotation": probe.rotation,
                "codec": probe.codec,
            }),
        );
    }
    Ok(Outcome {
        probe: Probe {
            width: Some(probe.width),
            height: Some(probe.height),
            fps: Some(probe.fps),
            frame_count: Some(frame_count),
            duration_ms: Some(
                frame_count * 1000 * u64::from(probe.fps.den()) / u64::from(probe.fps.num()),
            ),
            has_alpha: Some(probe.has_alpha),
            flags,
            raw,
        },
        renditions,
    })
}

/// Whether the proxy has clearly fewer frames than the source declares (MEDIA-3: a 150-frame
/// MP4 cut off at frame 72). An edit list may hide a frame or two, so a small shortfall (the
/// larger of two frames and one percent) is not a cut-off.
pub fn source_incomplete(declared: u64, shown: u64) -> bool {
    declared > shown && declared - shown > (declared / 100).max(2)
}

/// Whether the smallest proxy, made from a source that is no taller than the first step (so
/// it is not scaled down), is not the size of the source: the source has an odd side
/// (MEDIA-12).
pub fn size_rounded(probe: &VideoProbe, proxy: (u32, u32)) -> bool {
    probe.width.min(probe.height) <= 720 && proxy != (probe.width, probe.height)
}

/// The manifest stored on the sprite rendition (D15). All sheets are one JPEG, stacked top to
/// bottom, so `sheets` is 1 and `rows` counts every row: thumbnail `i` (frame
/// `i × every_frames`) is at column `i % columns`, row `i / columns`.
pub fn sprite_manifest(plan: &SpritePlan, tile_height: u32) -> Value {
    json!({
        "every_frames": plan.every_frames,
        "tile_width": plan.tile_width,
        "tile_height": tile_height,
        "columns": plan.columns,
        "rows": sprite_rows(plan),
        "count": plan.count,
        "sheets": 1,
    })
}
