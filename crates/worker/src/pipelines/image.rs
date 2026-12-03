//! Stills pipeline (D16): JPG, PNG and TIFF through libvips; EXR (tone-mapped through
//! OpenColorIO) and PSD (the embedded composite) through OpenImageIO into a 16-bit TIFF, which
//! libvips then resizes.
//!
//! Steps for one original:
//! 1. EXR and PSD: read the header natively (bounded reads, no pixels) and refuse more than
//!    250 megapixels (`image_too_large`) and a PSD saved without its composite
//!    (`psd_no_composite`) before any tool runs. `oiiotool --info -v` gives the channel list;
//!    `oiiotool` writes the default layer's RGB(A) as a 16-bit TIFF in scratch: EXR through the
//!    file's view transform ([`ExrView`]), cropped to the display window; PSD as composited.
//! 2. `vipsheader -a` on the image libvips will read gives the size, bands, colour
//!    interpretation and EXIF orientation. Width and height are recorded **upright** (after
//!    orientation), because Plan 4's normalised coordinates use them.
//! 3. One `vips thumbnail` per rendition, by long edge (`domain::media::image_outputs`), never
//!    upscaled: EXIF auto-rotate, ICC (or the built-in CMYK profile) to sRGB, all metadata
//!    stripped (`keep=none`: EXIF and XMP can name artists or carry GPS). JPEG q85, or WebP
//!    q85 when the image has alpha.
//!
//! A brief image (D9) gets only `image_thumb` ([`brief_thumbnail`]); a failure there never
//! fails the brief.
//!
//! Memory (W-5): OpenImageIO holds the decoded image in memory, so the EXR/PSD pixel cap is
//! what fits in this container's memory ([`pixel_cap`]: `(memory − 512 MiB) / 24 bytes`, at
//! most 250 MP; about 45 MP in the 1.5 GiB general pool of the small server: an 8K EXR or PSD
//! of 33 MP fits, a 12K one is refused), only one `oiiotool` conversion runs at
//! a time per worker ([`OIIO_GATE`]), with `--threads` from `TOOL_THREADS` and a bounded image
//! cache, and an `oiiotool` killed by the kernel (the OOM killer) or reporting an allocation
//! failure is `image_too_large` (permanent) rather than a crash retried until the dead letter.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::Duration;

use domain::media::{
    IMAGE_THUMB_EDGE, JobKind, MAX_EXR_PSD_PIXELS, MAX_STREAMED_PIXELS, Rendition, SourceFormat,
    image_outputs, tool_timeout,
};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncSeekExt};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::{JobCtx, Outcome, PipelineError, Probe, Produced};
use crate::tools::{self, STDERR_CAP, ToolError, ToolRun};

/// One `oiiotool` conversion at a time per worker process (W-5).
pub static OIIO_GATE: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
/// `oiiotool --cache` in MB: the image cache for the (tiled) input.
pub const OIIO_CACHE_MB: u32 = 512;
/// Memory kept for everything but the decoded image (the worker, libvips, the cache).
const MEMORY_RESERVE: u64 = 512 * 1024 * 1024;
/// Peak bytes per pixel of an `oiiotool` conversion: the float RGBA working image (16) and
/// the 16-bit RGBA output (8).
const OIIO_BYTES_PER_PIXEL: u64 = 24;

/// The EXR/PSD pixel cap for a container with `memory` bytes (`None`: no limit): at most
/// [`MAX_EXR_PSD_PIXELS`], less when the decoded image would not fit.
pub fn pixel_cap(memory: Option<u64>) -> u64 {
    match memory {
        None => MAX_EXR_PSD_PIXELS,
        Some(m) => {
            (m.saturating_sub(MEMORY_RESERVE) / OIIO_BYTES_PER_PIXEL).min(MAX_EXR_PSD_PIXELS)
        }
    }
}

/// The cap in this container ([`tools::memory_limit`]).
pub fn max_exr_psd_pixels() -> u64 {
    pixel_cap(tools::memory_limit())
}

/// `oiiotool`'s global options: threads and the image cache size.
pub fn oiio_global_args(threads: u32) -> Vec<OsString> {
    vec![
        "--threads".into(),
        threads.max(1).to_string().into(),
        "--cache".into(),
        OIIO_CACHE_MB.to_string().into(),
    ]
}

/// JPEG and WebP quality of every rendition.
pub const QUALITY: u32 = 85;
/// Time a brief's thumbnail may take in total. The brief job's own limit is the hashing
/// allowance (`size / 20 MB/s + 5 min`), so the thumbnail gives up well inside it.
pub const BRIEF_THUMB_BUDGET: Duration = Duration::from_secs(4 * 60);
/// Most bytes read to find the end of an EXR header.
const EXR_HEADER_MAX: usize = 1024 * 1024;
/// Most bytes of a PSD's image resources read to find the Version Info block.
const PSD_RESOURCES_MAX: u64 = 16 * 1024 * 1024;
/// Most bytes of tool error output kept in a failure detail.
const DETAIL_MAX: usize = 2048;

// ---------------------------------------------------------------------------------------------
// Plan
// ---------------------------------------------------------------------------------------------

/// The EXR view transform, per file (`files.exr_view`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExrView {
    /// Scene-linear Rec.709 primaries to sRGB, no tone curve ("Standard (no tone curve)").
    Standard,
    /// The file's scene-linear colour space ([`ExrPrimaries`]) through the ACES 1.0 SDR output
    /// transform for an sRGB display (the default, product call d).
    AcesSdr,
}

impl ExrView {
    /// The column value: only `standard` is the standard view; absent or anything else is
    /// ACES (new EXR uploads get `aces_sdr` at begin, files from before get `standard` from
    /// migration 0021).
    pub fn from_key(key: Option<&str>) -> ExrView {
        match key {
            Some("standard") => ExrView::Standard,
            _ => ExrView::AcesSdr,
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            ExrView::Standard => "standard",
            ExrView::AcesSdr => "aces_sdr",
        }
    }
}

/// The primaries an EXR's `chromaticities` header names, as far as the ACES view cares.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExrPrimaries {
    /// Rec.709 / sRGB primaries, D65 white.
    Rec709,
    /// ACES AP1 (ACEScg).
    Ap1,
    /// ACES AP0 (ACES2065-1).
    Ap0,
    /// Rec.2020 primaries (MEDIA-18), D65 white.
    Rec2020,
    /// DCI-P3 primaries with a D65 white (Display P3).
    P3D65,
    /// No `chromaticities`, an unreadable one, or primaries that are none of the above: read as
    /// ACEScg and flagged `assumed_acescg` (owner answer 8).
    Unknown,
}

/// Flag on a file whose EXR had no colour space the ACES view could read, so it was read as
/// ACEScg (studio-only: "No colour space in the file; read as ACEScg").
pub const ASSUMED_ACESCG: &str = "assumed_acescg";

/// Flag on a still whose decoder reported damaged or missing picture data and still made a
/// preview (a JPEG or PNG cut off in the middle, MEDIA-3).
pub const DECODE_ERRORS: &str = "decode_errors";

/// Most a header value may differ from the reference chromaticities and still match.
const CHROMATICITY_TOLERANCE: f64 = 0.005;
/// `red x, red y, green x, green y, blue x, blue y, white x, white y`.
const REC709_CHROMATICITIES: [f64; 8] = [0.64, 0.33, 0.30, 0.60, 0.15, 0.06, 0.3127, 0.3290];
const AP1_CHROMATICITIES: [f64; 8] = [0.713, 0.293, 0.165, 0.830, 0.128, 0.044, 0.32168, 0.33767];
const REC2020_CHROMATICITIES: [f64; 8] = [0.708, 0.292, 0.170, 0.797, 0.131, 0.046, 0.3127, 0.3290];
const P3D65_CHROMATICITIES: [f64; 8] = [0.680, 0.320, 0.265, 0.690, 0.150, 0.060, 0.3127, 0.3290];
const AP0_CHROMATICITIES: [f64; 8] = [0.7347, 0.2653, 0.0, 1.0, 0.0001, -0.0770, 0.32168, 0.33767];

impl ExrPrimaries {
    /// The OCIO colour space (the ACES CG config) the ACES view reads the pixels as.
    pub fn aces_input(self) -> &'static str {
        match self {
            ExrPrimaries::Rec709 => "Linear Rec.709 (sRGB)",
            ExrPrimaries::Ap1 | ExrPrimaries::Unknown => "ACEScg",
            ExrPrimaries::Ap0 => "ACES2065-1",
            ExrPrimaries::Rec2020 => "Linear Rec.2020",
            ExrPrimaries::P3D65 => "Linear P3-D65",
        }
    }
}

/// The primaries from the `chromaticities: rx, ry, gx, gy, bx, by, wx, wy` line of
/// `oiiotool --info -v`: each of the eight values within 0.005 of Rec.709, AP1 or AP0.
/// Absent, garbled (not eight numbers) or other primaries is [`ExrPrimaries::Unknown`].
pub fn exr_primaries(info: &str) -> ExrPrimaries {
    let Some(list) = info
        .lines()
        .find_map(|l| l.trim().strip_prefix("chromaticities:"))
    else {
        return ExrPrimaries::Unknown;
    };
    let values: Option<Vec<f64>> = list
        .split(',')
        .map(|v| v.trim().parse::<f64>().ok().filter(|v| v.is_finite()))
        .collect();
    let Some(values) = values.filter(|v| v.len() == 8) else {
        return ExrPrimaries::Unknown;
    };
    let near = |reference: &[f64; 8]| {
        values
            .iter()
            .zip(reference)
            .all(|(v, r)| (v - r).abs() <= CHROMATICITY_TOLERANCE)
    };
    if near(&REC709_CHROMATICITIES) {
        ExrPrimaries::Rec709
    } else if near(&AP1_CHROMATICITIES) {
        ExrPrimaries::Ap1
    } else if near(&AP0_CHROMATICITIES) {
        ExrPrimaries::Ap0
    } else if near(&REC2020_CHROMATICITIES) {
        ExrPrimaries::Rec2020
    } else if near(&P3D65_CHROMATICITIES) {
        ExrPrimaries::P3D65
    } else {
        ExrPrimaries::Unknown
    }
}

/// Which renditions to make.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outputs {
    /// A review still: thumb, review and (when larger) full (D16).
    Review,
    /// A brief image: the thumbnail only (D9).
    BriefThumb,
}

/// What `vipsheader` says about the image libvips will read (the original, or the TIFF that
/// OpenImageIO wrote for an EXR or PSD).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StillProbe {
    /// The original's format (the 250 MP cap applies to EXR and PSD).
    pub format: SourceFormat,
    /// As stored, before orientation.
    pub width: u32,
    pub height: u32,
    /// EXIF orientation, 1-8 (1 when absent).
    pub orientation: u8,
    pub bands: u32,
    /// libvips' interpretation (`srgb`, `rgb16`, `cmyk`, `b-w`, ...).
    pub interpretation: String,
    pub has_alpha: bool,
}

/// One rendition to make.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedOutput {
    pub kind: Rendition,
    /// Long edge in pixels (never above the original's).
    pub edge: u32,
    /// The object name (`review.jpg`, `thumb.webp`).
    pub file_name: String,
    pub content_type: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImagePlan {
    /// Upright size of the original.
    pub width: u32,
    pub height: u32,
    pub has_alpha: bool,
    pub outputs: Vec<PlannedOutput>,
}

/// Upright size, the cap and the renditions for a probed image.
pub fn plan_image(probe: &StillProbe, outputs: Outputs) -> Result<ImagePlan, PipelineError> {
    if probe.width == 0 || probe.height == 0 {
        return Err(PipelineError::Permanent(
            "unsupported_codec",
            format!("the image is {}x{} pixels", probe.width, probe.height),
        ));
    }
    if matches!(probe.format, SourceFormat::Exr | SourceFormat::Psd) {
        check_pixels(u64::from(probe.width), u64::from(probe.height))?;
    } else {
        // MEDIA-17: JPEG, PNG and TIFF are decoded as a stream, but a 50 000 x 50 000 picture
        // still costs minutes and gigabytes of scratch: one gigapixel is the ceiling.
        check_pixels_against(
            u64::from(probe.width),
            u64::from(probe.height),
            MAX_STREAMED_PIXELS,
        )?;
    }
    // Orientations 5-8 turn the picture a quarter, so the axes swap.
    let (width, height) = if (5..=8).contains(&probe.orientation) {
        (probe.height, probe.width)
    } else {
        (probe.width, probe.height)
    };
    let (ext, content_type) = if probe.has_alpha {
        ("webp", "image/webp")
    } else {
        ("jpg", "image/jpeg")
    };
    let ladder = match outputs {
        Outputs::Review => image_outputs(width, height),
        Outputs::BriefThumb => vec![(
            Rendition::ImageThumb,
            width.max(height).min(IMAGE_THUMB_EDGE),
        )],
    };
    let outputs = ladder
        .into_iter()
        .map(|(kind, edge)| PlannedOutput {
            kind,
            edge,
            file_name: format!("{}.{ext}", output_stem(kind)),
            content_type,
        })
        .collect();
    Ok(ImagePlan {
        width,
        height,
        has_alpha: probe.has_alpha,
        outputs,
    })
}

fn output_stem(kind: Rendition) -> &'static str {
    match kind {
        Rendition::ImageThumb => "thumb",
        Rendition::ImageReview => "review",
        Rendition::ImageFull => "full",
        _ => "image",
    }
}

/// `image_too_large` above the pixel cap of this container ([`max_exr_psd_pixels`]).
fn check_pixels(width: u64, height: u64) -> Result<(), PipelineError> {
    check_pixels_against(width, height, max_exr_psd_pixels())
}

pub fn check_pixels_against(width: u64, height: u64, cap: u64) -> Result<(), PipelineError> {
    let pixels = width.saturating_mul(height);
    if pixels > cap {
        return Err(PipelineError::Permanent(
            "image_too_large",
            format!(
                "{width}x{height} is {} megapixels; images may have at most {} here",
                pixels / 1_000_000,
                cap / 1_000_000
            ),
        ));
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Tool arguments and parsers
// ---------------------------------------------------------------------------------------------

/// `vipsheader -a SRC`: every header field, one `name: value` per line.
pub fn vipsheader_args(src: &Path) -> Vec<OsString> {
    vec!["-a".into(), src.into()]
}

/// Read the fields of `vipsheader -a` that planning needs.
pub fn parse_vipsheader(text: &str, format: SourceFormat) -> Result<StillProbe, PipelineError> {
    let field = |key: &str| {
        text.lines().find_map(|l| {
            l.strip_prefix(key)
                .and_then(|r| r.strip_prefix(": "))
                .map(str::trim)
        })
    };
    let number = |key: &str| -> Result<u32, PipelineError> {
        field(key)
            .and_then(|v| v.parse::<u32>().ok())
            .ok_or_else(|| {
                PipelineError::Permanent("unsupported_codec", format!("vipsheader gave no {key}"))
            })
    };
    let width = number("width")?;
    let height = number("height")?;
    let bands = number("bands")?;
    let interpretation = field("interpretation").unwrap_or("").to_string();
    let orientation = field("orientation")
        .and_then(|v| v.split_whitespace().next())
        .and_then(|v| v.parse::<u8>().ok())
        .filter(|o| (1..=8).contains(o))
        .unwrap_or(1);
    // libvips' own rule (vips_image_hasalpha).
    let cmyk = interpretation == "cmyk";
    let has_alpha = bands == 2 || (bands == 4 && !cmyk) || (bands == 5 && cmyk);
    Ok(StillProbe {
        format,
        width,
        height,
        orientation,
        bands,
        interpretation,
        has_alpha,
    })
}

/// `vips thumbnail SRC OUT[Q=85,keep=none] EDGE --height EDGE --size down --export-profile srgb`:
/// fits the long edge into `edge` without upscaling, auto-rotates by EXIF orientation,
/// converts an embedded profile (or the built-in CMYK one) to sRGB and keeps no metadata.
/// The output format follows `out`'s extension.
pub fn vips_args(src: &Path, out: &Path, edge: u32) -> Vec<OsString> {
    let mut target: OsString = out.into();
    target.push(format!("[Q={QUALITY},keep=none]"));
    vec![
        "thumbnail".into(),
        src.into(),
        target,
        edge.to_string().into(),
        "--height".into(),
        edge.to_string().into(),
        "--size".into(),
        "down".into(),
        "--export-profile".into(),
        "srgb".into(),
        "--intent".into(),
        "perceptual".into(),
    ]
}

/// `oiiotool --info -v SRC`.
pub fn oiio_info_args(src: &Path) -> Vec<OsString> {
    vec!["--info".into(), "-v".into(), src.into()]
}

/// The channel names from `oiiotool --info -v` (`channel list: R, G, B, A`).
pub fn parse_oiio_channels(text: &str) -> Result<Vec<String>, PipelineError> {
    text.lines()
        .find_map(|l| l.trim().strip_prefix("channel list:"))
        .map(|list| {
            list.split(',')
                .map(|c| c.trim().to_string())
                .filter(|c| !c.is_empty())
                .collect::<Vec<_>>()
        })
        .filter(|c| !c.is_empty())
        .ok_or_else(|| {
            PipelineError::Permanent("unsupported_codec", "oiiotool reported no channels".into())
        })
}

/// What `oiiotool` needs to know about an EXR or PSD.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OiioInput {
    pub format: SourceFormat,
    /// The channel list of the first subimage.
    pub channels: Vec<String>,
    /// Keep an embedded ICC profile (an RGB PSD); otherwise it is erased.
    pub keep_icc: bool,
}

/// `oiiotool` from an EXR or PSD to a 16-bit TIFF:
/// - only the default layer's `R,G,B(,A)` (or `Y` as grey) is read (`-i:ch=`), so AOVs never
///   load; no such channels is `unsupported_codec`;
/// - alpha is unpremultiplied first and marked unassociated (libvips treats alpha as straight);
/// - EXR: cropped to the display window, then `Standard`: "Linear Rec.709 (sRGB)" to
///   "sRGB - Texture" (whatever `primaries` says, as before), or `AcesSdr`: the colour space
///   `primaries` names ([`ExrPrimaries::aces_input`]; ACEScg when unknown) through display
///   "sRGB - Display", view "ACES 1.0 - SDR Video" (the ACES CG config for OCIO 2.1 in
///   `$OCIO`);
/// - PSD: the composite as it is (only the first subimage is read).
pub fn oiio_args(
    src: &Path,
    input: &OiioInput,
    view: ExrView,
    primaries: ExrPrimaries,
    out: &Path,
) -> Result<Vec<OsString>, PipelineError> {
    let has = |c: &str| input.channels.iter().any(|x| x == c);
    let alpha = has("A");
    let (read, rename) = if has("R") && has("G") && has("B") {
        ("R,G,B", None)
    } else if has("Y") {
        ("Y", Some("R=Y,G=Y,B=Y"))
    } else {
        return Err(PipelineError::Permanent(
            "unsupported_codec",
            format!(
                "no R, G, B or Y channels in the default layer (has {})",
                input.channels.join(", ")
            ),
        ));
    };
    let read = if alpha {
        format!("{read},A")
    } else {
        read.to_string()
    };
    let mut a: Vec<OsString> = vec![format!("-i:ch={read}").into(), src.into()];
    if let Some(rename) = rename {
        let rename = if alpha {
            format!("{rename},A")
        } else {
            rename.to_string()
        };
        a.extend(["--ch".into(), rename.into()]);
    }
    if alpha {
        a.push("--unpremult".into());
    }
    if input.format == SourceFormat::Exr {
        a.push("--croptofull".into());
        match view {
            ExrView::Standard => a.extend([
                "--colorconvert:unpremult=0".into(),
                "Linear Rec.709 (sRGB)".into(),
                "sRGB - Texture".into(),
            ]),
            ExrView::AcesSdr => a.extend([
                "--iscolorspace".into(),
                primaries.aces_input().into(),
                "--ociodisplay:unpremult=0".into(),
                "sRGB - Display".into(),
                "ACES 1.0 - SDR Video".into(),
            ]),
        }
    }
    if !input.keep_icc {
        a.extend(["--eraseattrib".into(), "ICCProfile".into()]);
    }
    if alpha {
        a.extend([
            "--attrib".into(),
            "oiio:UnassociatedAlpha".into(),
            "1".into(),
        ]);
    }
    a.extend([
        "-d".into(),
        "uint16".into(),
        "--compression".into(),
        "zip".into(),
        "-o".into(),
        out.into(),
    ]);
    Ok(a)
}

// ---------------------------------------------------------------------------------------------
// Native headers (EXR, PSD): sizes and flags without decoding pixels
// ---------------------------------------------------------------------------------------------

/// The parts of an EXR header the cap needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExrHeader {
    pub data: (u64, u64),
    pub display: (u64, u64),
    pub deep: bool,
}

/// Parse the (first part's) EXR header from the start of the file.
pub fn parse_exr_header(b: &[u8]) -> Result<ExrHeader, &'static str> {
    if b.len() < 8 || b[..4] != [0x76, 0x2f, 0x31, 0x01] {
        return Err("not an OpenEXR file");
    }
    let flags = u32::from_le_bytes([b[4], b[5], b[6], b[7]]);
    let deep = flags & 0x800 != 0;
    let mut at = 8;
    let mut data = None;
    let mut display = None;
    loop {
        let name = cstr(b, &mut at)?;
        if name.is_empty() {
            break;
        }
        let ty = cstr(b, &mut at)?;
        let size = b
            .get(at..at + 4)
            .map(|s| i32::from_le_bytes([s[0], s[1], s[2], s[3]]))
            .ok_or("truncated header")?;
        at += 4;
        let size = usize::try_from(size).map_err(|_| "bad attribute size")?;
        let value = b.get(at..at + size).ok_or("truncated header")?;
        at += size;
        if ty == b"box2i" && size == 16 {
            let v = |i: usize| {
                i64::from(i32::from_le_bytes([
                    value[i * 4],
                    value[i * 4 + 1],
                    value[i * 4 + 2],
                    value[i * 4 + 3],
                ]))
            };
            let (x0, y0, x1, y1) = (v(0), v(1), v(2), v(3));
            if x1 < x0 || y1 < y0 {
                return Err("empty window");
            }
            let size = ((x1 - x0 + 1) as u64, (y1 - y0 + 1) as u64);
            match name {
                b"dataWindow" => data = Some(size),
                b"displayWindow" => display = Some(size),
                _ => {}
            }
        }
    }
    let data = data.ok_or("no dataWindow")?;
    Ok(ExrHeader {
        data,
        display: display.unwrap_or(data),
        deep,
    })
}

fn cstr<'a>(b: &'a [u8], at: &mut usize) -> Result<&'a [u8], &'static str> {
    let rest = b.get(*at..).ok_or("truncated header")?;
    let end = rest
        .iter()
        .take(256)
        .position(|&c| c == 0)
        .ok_or("truncated header")?;
    *at += end + 1;
    Ok(&rest[..end])
}

/// The parts of a PSD header the pipeline needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PsdHeader {
    pub width: u64,
    pub height: u64,
    pub channels: u16,
    pub depth: u16,
    /// 1 grey, 3 RGB, 4 CMYK, 9 Lab, ...
    pub mode: u16,
    /// False when the Version Info resource says the composite is not real (saved without
    /// Maximize Compatibility). True when the resource is absent (older writers always store
    /// a composite).
    pub has_composite: bool,
}

pub const PSD_MODE_RGB: u16 = 3;

/// Parse the 26-byte PSD file header plus its image resources section.
pub fn parse_psd(header: &[u8], resources: &[u8]) -> Result<PsdHeader, &'static str> {
    if header.len() < 26 || &header[..4] != b"8BPS" {
        return Err("not a PSD file");
    }
    let be16 = |i: usize| u16::from_be_bytes([header[i], header[i + 1]]);
    let be32 = |i: usize| {
        u64::from(u32::from_be_bytes([
            header[i],
            header[i + 1],
            header[i + 2],
            header[i + 3],
        ]))
    };
    if !matches!(be16(4), 1 | 2) {
        return Err("unknown PSD version");
    }
    let mut has_composite = true;
    let mut at = 0;
    // Blocks: "8BIM", id (2), Pascal name padded to even, size (4), data padded to even.
    while at + 12 <= resources.len() && &resources[at..at + 4] == b"8BIM" {
        let id = u16::from_be_bytes([resources[at + 4], resources[at + 5]]);
        let name_len = usize::from(resources[at + 6]);
        let mut p = at + 6 + (1 + name_len).next_multiple_of(2);
        let Some(size) = resources.get(p..p + 4) else {
            break;
        };
        let size = u32::from_be_bytes([size[0], size[1], size[2], size[3]]) as usize;
        p += 4;
        // Version Info: version (4), hasRealMergedData (1), ...
        if id == 1057
            && let Some(&merged) = resources.get(p + 4)
            && size >= 5
        {
            has_composite = merged != 0;
        }
        at = p + size.next_multiple_of(2);
    }
    Ok(PsdHeader {
        width: be32(18),
        height: be32(14),
        channels: be16(12),
        depth: be16(22),
        mode: be16(24),
        has_composite,
    })
}

async fn read_exr_header(path: &Path) -> std::io::Result<Vec<u8>> {
    let mut f = tokio::fs::File::open(path).await?;
    let mut buf = Vec::new();
    (&mut f)
        .take(EXR_HEADER_MAX as u64)
        .read_to_end(&mut buf)
        .await?;
    Ok(buf)
}

/// The PSD header and (at most [`PSD_RESOURCES_MAX`] of) its image resources.
async fn read_psd(path: &Path) -> std::io::Result<(Vec<u8>, Vec<u8>)> {
    let mut f = tokio::fs::File::open(path).await?;
    let mut header = vec![0u8; 26];
    f.read_exact(&mut header).await?;
    let colour_len = f.read_u32().await?;
    f.seek(std::io::SeekFrom::Current(i64::from(colour_len)))
        .await?;
    let res_len = f.read_u32().await?;
    let mut resources = Vec::new();
    (&mut f)
        .take(u64::from(res_len).min(PSD_RESOURCES_MAX))
        .read_to_end(&mut resources)
        .await?;
    Ok((header, resources))
}

// ---------------------------------------------------------------------------------------------
// Running
// ---------------------------------------------------------------------------------------------

/// The stills pipeline for a review file.
pub async fn run(ctx: &JobCtx<'_>) -> Result<Outcome, PipelineError> {
    let budget = tool_timeout(
        JobKind::ProcessImage,
        ctx.file.source_format,
        ctx.file.size_bytes,
        None,
    );
    process(
        &ctx.dir.source(),
        ctx.dir.path(),
        ctx.file.source_format,
        ExrView::from_key(ctx.file.exr_view.as_deref()),
        Outputs::Review,
        budget,
        &ctx.cancel,
    )
    .await
}

/// The thumbnail of a brief image (D9). A brief is stored as uploaded whatever happens here:
/// when the thumbnail cannot be made the outcome has no rendition and the flag
/// `thumbnail_failed` (studio-only detail in the probe). Only cancellation is passed on, so the
/// runner releases or retries the job.
pub async fn brief_thumbnail(ctx: &JobCtx<'_>) -> Result<Outcome, PipelineError> {
    let got = process(
        &ctx.dir.source(),
        ctx.dir.path(),
        ctx.file.source_format,
        ExrView::from_key(ctx.file.exr_view.as_deref()),
        Outputs::BriefThumb,
        BRIEF_THUMB_BUDGET,
        &ctx.cancel,
    )
    .await;
    degrade_brief(got, ctx.cancel.is_cancelled())
}

/// A brief's thumbnail result: failures become "no thumbnail", except cancellation.
pub fn degrade_brief(
    got: Result<Outcome, PipelineError>,
    cancelled: bool,
) -> Result<Outcome, PipelineError> {
    match got {
        Ok(o) => Ok(o),
        Err(e) if cancelled || e.code() == "cancelled" => Err(e),
        Err(e) => Ok(Outcome {
            probe: Probe {
                flags: vec!["thumbnail_failed".into()],
                raw: json!({ "thumbnail_error": e.code() }),
                ..Probe::default()
            },
            renditions: Vec::new(),
        }),
    }
}

/// Make the renditions of the still at `src` in `work`, all tools together within `budget`.
pub async fn process(
    src: &Path,
    work: &Path,
    format: SourceFormat,
    view: ExrView,
    outputs: Outputs,
    budget: Duration,
    cancel: &CancellationToken,
) -> Result<Outcome, PipelineError> {
    let tools = Tools {
        work,
        deadline: Instant::now() + budget,
        cancel,
    };
    let mut raw = serde_json::Map::new();
    let mut flags = Vec::new();
    // EXR and PSD: OpenImageIO first, into a TIFF that libvips reads.
    let vips_src: PathBuf = match format {
        SourceFormat::Jpeg | SourceFormat::Png | SourceFormat::Tiff => src.to_path_buf(),
        SourceFormat::Exr | SourceFormat::Psd => {
            let keep_icc = native_checks(src, format, &mut raw).await?;
            let global = oiio_global_args(tools::threads());
            let mut info_args = global.clone();
            info_args.extend(oiio_info_args(src));
            let info = tools.run("oiiotool", info_args).await?;
            let info = String::from_utf8_lossy(&info);
            let channels = parse_oiio_channels(&info)?;
            raw.insert("channels".into(), json!(channels));
            let primaries = exr_primaries(&info);
            if format == SourceFormat::Exr {
                raw.insert("exr_view".into(), json!(view.key()));
                let input = match view {
                    ExrView::Standard => "Linear Rec.709 (sRGB)",
                    ExrView::AcesSdr => primaries.aces_input(),
                };
                raw.insert("input_colorspace".into(), json!(input));
                if view == ExrView::AcesSdr && primaries == ExrPrimaries::Unknown {
                    flags.push(ASSUMED_ACESCG.to_string());
                }
            }
            let input = OiioInput {
                format,
                channels,
                keep_icc,
            };
            let mid = work.join("intermediate.tif");
            let mut args = global;
            args.extend(oiio_args(src, &input, view, primaries, &mid)?);
            // One conversion at a time: each may hold the whole decoded image in memory.
            let _permit = tokio::select! {
                p = OIIO_GATE.acquire() => p.map_err(|e| {
                    PipelineError::Transient("cancelled", e.to_string())
                })?,
                _ = cancel.cancelled() => {
                    return Err(PipelineError::Transient("cancelled", String::new()));
                }
            };
            tools.run("oiiotool", args).await?;
            mid
        }
        other => {
            return Err(PipelineError::Permanent(
                "unsupported_type",
                format!("{} is not a still format", other.key()),
            ));
        }
    };

    let header = tools.run("vipsheader", vipsheader_args(&vips_src)).await?;
    let probe = parse_vipsheader(&String::from_utf8_lossy(&header), format)?;
    let plan = plan_image(&probe, outputs)?;
    raw.insert(
        "tool".into(),
        json!(if vips_src == src {
            "vips"
        } else {
            "oiiotool+vips"
        }),
    );
    raw.insert("bands".into(), json!(probe.bands));
    raw.insert("interpretation".into(), json!(probe.interpretation));
    raw.insert("orientation".into(), json!(probe.orientation));

    let mut renditions = Vec::with_capacity(plan.outputs.len());
    for o in &plan.outputs {
        let out = work.join(&o.file_name);
        let made_by = tools
            .run_full("vips", vips_args(&vips_src, &out, o.edge))
            .await?;
        if tools::decode_damage(&made_by.stderr_tail) && !flags.iter().any(|f| f == DECODE_ERRORS) {
            flags.push(DECODE_ERRORS.to_string());
        }
        let h = tools.run("vipsheader", vipsheader_args(&out)).await?;
        let made = parse_vipsheader(&String::from_utf8_lossy(&h), format)?;
        renditions.push(Produced {
            kind: o.kind,
            local: out,
            content_type: o.content_type,
            width: Some(made.width),
            height: Some(made.height),
            meta: json!({
                "format": if plan.has_alpha { "webp" } else { "jpeg" },
                "quality": QUALITY,
                "edge": o.edge,
            }),
        });
    }
    if vips_src != src {
        // The intermediate can be large; the job directory goes anyway, but free it now.
        let _ = tokio::fs::remove_file(&vips_src).await;
    }
    Ok(Outcome {
        probe: Probe {
            width: Some(plan.width),
            height: Some(plan.height),
            has_alpha: Some(plan.has_alpha),
            flags,
            raw: Value::Object(raw),
            ..Probe::default()
        },
        renditions,
    })
}

/// EXR and PSD header checks before any tool runs: the 250 MP cap, deep EXR, a PSD without a
/// composite. Returns whether an embedded ICC profile may be kept (an RGB PSD).
async fn native_checks(
    src: &Path,
    format: SourceFormat,
    raw: &mut serde_json::Map<String, Value>,
) -> Result<bool, PipelineError> {
    let bad = |e: &str| PipelineError::Permanent("unsupported_codec", e.to_string());
    let io = |e: std::io::Error| match e.kind() {
        std::io::ErrorKind::UnexpectedEof => {
            PipelineError::Permanent("incomplete_file", "the header is truncated".into())
        }
        _ => PipelineError::Transient("scratch_io", e.to_string()),
    };
    if format == SourceFormat::Exr {
        let bytes = read_exr_header(src).await.map_err(io)?;
        let h = parse_exr_header(&bytes).map_err(bad)?;
        check_pixels(h.data.0, h.data.1)?;
        check_pixels(h.display.0, h.display.1)?;
        if h.deep {
            return Err(bad("deep EXR files have no flat image to show"));
        }
        raw.insert("data_window".into(), json!([h.data.0, h.data.1]));
        raw.insert("display_window".into(), json!([h.display.0, h.display.1]));
        Ok(false)
    } else {
        let (header, resources) = read_psd(src).await.map_err(io)?;
        let h = parse_psd(&header, &resources).map_err(bad)?;
        check_pixels(h.width, h.height)?;
        if !h.has_composite {
            return Err(PipelineError::Permanent(
                "psd_no_composite",
                "the PSD has no composite image; save it with Maximize Compatibility".into(),
            ));
        }
        raw.insert("psd_mode".into(), json!(h.mode));
        raw.insert("psd_depth".into(), json!(h.depth));
        raw.insert("psd_channels".into(), json!(h.channels));
        Ok(h.mode == PSD_MODE_RGB)
    }
}

/// Runs tools in the job directory against one shared deadline.
struct Tools<'a> {
    work: &'a Path,
    deadline: Instant,
    cancel: &'a CancellationToken,
}

impl Tools<'_> {
    async fn run(
        &self,
        program: &'static str,
        args: Vec<OsString>,
    ) -> Result<Vec<u8>, PipelineError> {
        self.run_full(program, args).await.map(|o| o.stdout)
    }

    /// As [`Tools::run`], keeping stderr: libvips warns about cut or damaged pictures and
    /// still succeeds (MEDIA-3).
    async fn run_full(
        &self,
        program: &'static str,
        args: Vec<OsString>,
    ) -> Result<tools::ToolOutput, PipelineError> {
        let left = self.deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(PipelineError::Transient(
                "processing_timeout",
                format!("no time left for {program}"),
            ));
        }
        let run = ToolRun {
            program,
            args,
            cwd: self.work.to_path_buf(),
            timeout: left,
            stderr_cap: STDERR_CAP,
        };
        tools::run(run, self.cancel).await.map_err(tool_error)
    }
}

/// A tool that ran and refused the input: the file cannot be shown (`unsupported_codec`,
/// permanent). Running out of memory is `image_too_large` (permanent): an `oiiotool` killed by
/// a signal (the OOM killer; a timeout or cancellation is reported separately) or any tool
/// reporting an allocation failure. Running out of threads or processes (`EAGAIN`), other
/// crashes, timeouts and a missing tool may pass (transient).
pub fn tool_error(e: ToolError) -> PipelineError {
    match e {
        ToolError::NonZero {
            program,
            code,
            stderr_tail,
        } if tools::out_of_memory(&stderr_tail) || (program == "oiiotool" && code.is_none()) => {
            PipelineError::Permanent(
                "image_too_large",
                format!(
                    "{program} ran out of memory ({code:?}): {}",
                    tail(&stderr_tail)
                ),
            )
        }
        ToolError::NonZero {
            program,
            code,
            stderr_tail,
        } if tools::resources_exhausted(&stderr_tail) => PipelineError::Transient(
            "tool_resources",
            format!(
                "{program} could not get threads ({code:?}): {}",
                tail(&stderr_tail)
            ),
        ),
        ToolError::NonZero {
            program,
            code: Some(code),
            stderr_tail,
        } if tools::input_truncated(&stderr_tail) => PipelineError::Permanent(
            "incomplete_file",
            format!("{program} exited with {code}: {}", tail(&stderr_tail)),
        ),
        ToolError::NonZero {
            program,
            code: Some(code),
            stderr_tail,
        } => PipelineError::Permanent(
            "unsupported_codec",
            format!("{program} exited with {code}: {}", tail(&stderr_tail)),
        ),
        ToolError::NonZero {
            program,
            code: None,
            stderr_tail,
        } => PipelineError::Transient(
            "tool_crashed",
            format!("{program} was killed: {}", tail(&stderr_tail)),
        ),
        ToolError::Timeout {
            program,
            stderr_tail,
        } => PipelineError::Transient(
            "processing_timeout",
            format!("{program} timed out: {}", tail(&stderr_tail)),
        ),
        ToolError::Cancelled { .. } => PipelineError::Transient("cancelled", String::new()),
        ToolError::Spawn { program, message } => PipelineError::Transient(
            "tool_unavailable",
            format!("{program} could not start: {message}"),
        ),
    }
}

/// The last [`DETAIL_MAX`] bytes of a tool's stderr, on a character boundary.
fn tail(s: &str) -> &str {
    let s = s.trim();
    if s.len() <= DETAIL_MAX {
        return s;
    }
    let mut cut = s.len() - DETAIL_MAX;
    while !s.is_char_boundary(cut) {
        cut += 1;
    }
    &s[cut..]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vipsheader_fields_and_alpha_rule() {
        let text = "source: 64x32 uchar, 3 bands, srgb, jpegload\nwidth: 64\nheight: 32\n\
                    bands: 3\nformat: uchar\ninterpretation: srgb\norientation: 6\n";
        let p = parse_vipsheader(text, SourceFormat::Jpeg).unwrap();
        assert_eq!(
            (p.width, p.height, p.orientation, p.has_alpha),
            (64, 32, 6, false)
        );
        let cmyk = "width: 2\nheight: 2\nbands: 4\ninterpretation: cmyk\n";
        assert!(
            !parse_vipsheader(cmyk, SourceFormat::Jpeg)
                .unwrap()
                .has_alpha
        );
        let rgba = "width: 2\nheight: 2\nbands: 4\ninterpretation: srgb\n";
        assert!(parse_vipsheader(rgba, SourceFormat::Png).unwrap().has_alpha);
        let ga = "width: 2\nheight: 2\nbands: 2\ninterpretation: b-w\n";
        assert!(parse_vipsheader(ga, SourceFormat::Png).unwrap().has_alpha);
        let err = parse_vipsheader("bands: 3\n", SourceFormat::Png).unwrap_err();
        assert_eq!(err.code(), "unsupported_codec");
        // An orientation outside 1-8 counts as none.
        let odd = "width: 2\nheight: 3\nbands: 3\norientation: 9\n";
        assert_eq!(
            parse_vipsheader(odd, SourceFormat::Jpeg)
                .unwrap()
                .orientation,
            1
        );
    }

    #[test]
    fn oiio_channel_list() {
        let text = "Reading source\nsource :   32 x   24, 4 channel, half openexr\n    \
                    channel list: R, G, B, A\n    compression: \"zip\"\n";
        assert_eq!(parse_oiio_channels(text).unwrap(), ["R", "G", "B", "A"]);
        assert_eq!(
            parse_oiio_channels("nothing").unwrap_err().code(),
            "unsupported_codec"
        );
    }

    fn exr(attrs: &[(&str, &str, Vec<u8>)], flags: u32) -> Vec<u8> {
        let mut b = vec![0x76, 0x2f, 0x31, 0x01];
        b.extend((2 | flags).to_le_bytes());
        for (name, ty, value) in attrs {
            b.extend(name.as_bytes());
            b.push(0);
            b.extend(ty.as_bytes());
            b.push(0);
            b.extend((value.len() as i32).to_le_bytes());
            b.extend(value);
        }
        b.push(0);
        b
    }

    fn box2i(x0: i32, y0: i32, x1: i32, y1: i32) -> Vec<u8> {
        [x0, y0, x1, y1]
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect()
    }

    #[test]
    fn exr_header_windows() {
        let b = exr(
            &[
                (
                    "channels",
                    "chlist",
                    vec![b'R', 0, 1, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 0],
                ),
                ("dataWindow", "box2i", box2i(-10, -10, 1929, 1089)),
                ("displayWindow", "box2i", box2i(0, 0, 1919, 1079)),
            ],
            0,
        );
        let h = parse_exr_header(&b).unwrap();
        assert_eq!(h.data, (1940, 1100));
        assert_eq!(h.display, (1920, 1080));
        assert!(!h.deep);
        let deep = exr(&[("dataWindow", "box2i", box2i(0, 0, 1, 1))], 0x800);
        assert!(parse_exr_header(&deep).unwrap().deep);
        assert!(parse_exr_header(b"\x76\x2f\x31\x01\x02\0\0\0dataWin").is_err());
        assert!(parse_exr_header(b"GIF89a").is_err());
        let inverted = exr(&[("dataWindow", "box2i", box2i(5, 5, 1, 1))], 0);
        assert!(parse_exr_header(&inverted).is_err());
    }

    fn psd_header(w: u32, h: u32, mode: u16) -> Vec<u8> {
        let mut b = b"8BPS".to_vec();
        b.extend(1u16.to_be_bytes());
        b.extend([0; 6]);
        b.extend(3u16.to_be_bytes());
        b.extend(h.to_be_bytes());
        b.extend(w.to_be_bytes());
        b.extend(8u16.to_be_bytes());
        b.extend(mode.to_be_bytes());
        b
    }

    fn resource(id: u16, name: &[u8], data: &[u8]) -> Vec<u8> {
        let mut b = b"8BIM".to_vec();
        b.extend(id.to_be_bytes());
        b.push(name.len() as u8);
        b.extend(name);
        if (1 + name.len()) % 2 == 1 {
            b.push(0);
        }
        b.extend((data.len() as u32).to_be_bytes());
        b.extend(data);
        if data.len() % 2 == 1 {
            b.push(0);
        }
        b
    }

    #[test]
    fn psd_composite_flag() {
        let head = psd_header(300, 200, 3);
        let version = |merged: u8| {
            let mut d = 1u32.to_be_bytes().to_vec();
            d.push(merged);
            d.extend([0; 12]);
            d
        };
        // Another block first (odd name and data lengths exercise the padding).
        let mut res = resource(1005, b"abc", &[1, 2, 3]);
        res.extend(resource(1057, b"", &version(0)));
        let h = parse_psd(&head, &res).unwrap();
        assert_eq!((h.width, h.height, h.mode), (300, 200, 3));
        assert!(!h.has_composite);
        let res = resource(1057, b"", &version(1));
        assert!(parse_psd(&head, &res).unwrap().has_composite);
        // No Version Info: assume a composite.
        assert!(parse_psd(&head, &[]).unwrap().has_composite);
        assert!(parse_psd(b"8BPX", &[]).is_err());
    }

    #[test]
    fn brief_failures_degrade_but_cancellation_passes() {
        let o = degrade_brief(
            Err(PipelineError::Permanent("psd_no_composite", "x".into())),
            false,
        )
        .unwrap();
        assert!(o.renditions.is_empty());
        assert_eq!(o.probe.flags, ["thumbnail_failed"]);
        assert_eq!(o.probe.raw["thumbnail_error"], "psd_no_composite");
        let o = degrade_brief(
            Err(PipelineError::Transient("processing_timeout", "x".into())),
            false,
        )
        .unwrap();
        assert!(o.renditions.is_empty());
        let e = degrade_brief(
            Err(PipelineError::Transient("cancelled", String::new())),
            false,
        );
        assert_eq!(e.unwrap_err().code(), "cancelled");
        let e = degrade_brief(
            Err(PipelineError::Transient(
                "processing_timeout",
                String::new(),
            )),
            true,
        );
        assert!(e.is_err());
    }

    #[test]
    fn tool_errors_are_classified() {
        let e = tool_error(ToolError::NonZero {
            program: "vips",
            code: Some(1),
            stderr_tail: "not a known file format".into(),
        });
        assert!(e.is_permanent());
        assert_eq!(e.code(), "unsupported_codec");
        // MEDIA-2: a cut-off still says so, instead of "unknown codec".
        let cut = tool_error(ToolError::NonZero {
            program: "vips",
            code: Some(1),
            stderr_tail: "VipsJpeg: premature end of JPEG image".into(),
        });
        assert_eq!(cut.code(), "incomplete_file");
        assert!(cut.is_permanent());
        let killed = tool_error(ToolError::NonZero {
            program: "vips",
            code: None,
            stderr_tail: String::new(),
        });
        assert!(!killed.is_permanent());
        assert_eq!(
            tool_error(ToolError::Timeout {
                program: "oiiotool",
                stderr_tail: String::new()
            })
            .code(),
            "processing_timeout"
        );
        let long = "é".repeat(DETAIL_MAX);
        assert!(tail(&long).len() <= DETAIL_MAX);
    }

    #[test]
    fn memory_errors_are_image_too_large_and_eagain_transient() {
        let oom = tool_error(ToolError::NonZero {
            program: "oiiotool",
            code: None,
            stderr_tail: String::new(),
        });
        assert_eq!(oom.code(), "image_too_large");
        assert!(oom.is_permanent());
        let alloc = tool_error(ToolError::NonZero {
            program: "vips",
            code: Some(1),
            stderr_tail: "vips: out of memory".into(),
        });
        assert_eq!(alloc.code(), "image_too_large");
        assert!(alloc.is_permanent());
        let eagain = tool_error(ToolError::NonZero {
            program: "vips",
            code: Some(1),
            stderr_tail: "pthread_create: Resource temporarily unavailable".into(),
        });
        assert_eq!(eagain.code(), "tool_resources");
        assert!(!eagain.is_permanent());
    }

    #[test]
    fn pixel_cap_fits_the_memory() {
        let gib = 1024 * 1024 * 1024;
        assert_eq!(pixel_cap(None), MAX_EXR_PSD_PIXELS);
        assert_eq!(pixel_cap(Some(64 * gib)), MAX_EXR_PSD_PIXELS);
        let three = pixel_cap(Some(3 * gib));
        assert!((100_000_000..120_000_000).contains(&three), "{three}");
        assert!(check_pixels_against(10_000, 10_000, three).is_ok());
        assert_eq!(
            check_pixels_against(15_000, 10_000, three)
                .unwrap_err()
                .code(),
            "image_too_large"
        );
        assert_eq!(
            oiio_global_args(3),
            ["--threads", "3", "--cache", "512"]
                .map(OsString::from)
                .to_vec()
        );
    }

    #[test]
    fn the_small_server_pool_takes_an_8k_exr_and_refuses_a_12k_one() {
        // Small-server S2: the general worker has 1.5 GiB.
        let cap = pixel_cap(Some(1536 * 1024 * 1024));
        assert!((44_000_000..45_000_000).contains(&cap), "{cap}");
        assert!(check_pixels_against(7_680, 4_320, cap).is_ok(), "8K");
        assert!(check_pixels_against(6_144, 3_240, cap).is_ok(), "6K");
        let err = check_pixels_against(12_288, 6_480, cap).unwrap_err();
        assert_eq!(err.code(), "image_too_large");
        assert!(err.is_permanent());
    }

    #[test]
    fn every_still_format_has_a_pixel_cap() {
        // MEDIA-17: a 50 000 x 50 000 PNG, JPEG or TIFF is refused like a huge EXR.
        for format in [SourceFormat::Png, SourceFormat::Jpeg, SourceFormat::Tiff] {
            let probe = StillProbe {
                format,
                width: 50_000,
                height: 50_000,
                orientation: 1,
                bands: 3,
                interpretation: "srgb".into(),
                has_alpha: false,
            };
            let err = plan_image(&probe, Outputs::Review).unwrap_err();
            assert_eq!(err.code(), "image_too_large", "{format:?}");
            let ok = StillProbe {
                width: 8_000,
                height: 6_000,
                ..probe
            };
            assert!(plan_image(&ok, Outputs::Review).is_ok());
        }
    }
}
