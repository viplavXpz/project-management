//! Media rules: the pure decisions about uploaded files, upload parts, frame maths, rendition
//! ladders, version states and the job policy (Plan 3).
//!
//! Nothing here touches storage, the database, the clock or a media tool: callers pass facts, so
//! every rule is unit-tested. The frame maths is shared with the web player through
//! `tests/fixtures/frame_cases.json`, which both test suites read (D29).

use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::ids::{FileId, ProjectId, RenditionId, StudioId};
use crate::planning::MilestoneKind;

macro_rules! key_enum {
    ($(#[$m:meta])* $name:ident { $($variant:ident = $text:literal),+ $(,)? }) => {
        $(#[$m])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, utoipa::ToSchema)]
        #[serde(rename_all = "snake_case")]
        pub enum $name { $($variant),+ }

        impl $name {
            /// The text stored in the database and used in the API.
            pub fn key(self) -> &'static str {
                match self { $($name::$variant => $text),+ }
            }

            pub fn from_key(text: &str) -> Option<Self> {
                match text { $($text => Some($name::$variant),)+ _ => None }
            }

            /// Same as [`Self::key`], named like the planning enums.
            pub fn as_str(self) -> &'static str {
                self.key()
            }

            /// Same as [`Self::from_key`], named like the planning enums.
            pub fn parse(text: &str) -> Option<Self> {
                Self::from_key(text)
            }
        }
    };
}

// ---------------------------------------------------------------------------------------------
// Classification
// ---------------------------------------------------------------------------------------------

key_enum!(
    /// Why a file was uploaded.
    FilePurpose { Review = "review", Final = "final", Brief = "brief" }
);
key_enum!(
    /// What kind of media a file is; decides its pipeline and player.
    MediaKind { Video = "video", Image = "image", Model = "model", Document = "document" }
);
key_enum!(
    /// The container format, from the extension and confirmed by [`sniff`].
    SourceFormat {
        Mp4 = "mp4",
        Mov = "mov",
        Jpeg = "jpeg",
        Png = "png",
        Tiff = "tiff",
        Exr = "exr",
        Psd = "psd",
        Glb = "glb",
        Pdf = "pdf",
        Other = "other",
    }
);

/// 10 GiB, the binding per-file limit of finals (D5): they are only streamed and hashed.
pub const MAX_FILE_BYTES: u64 = 10 * 1024 * 1024 * 1024;
/// 2 GiB, the per-file limit of review originals (small-server S2): video, image and model files
/// that the small server converts.
pub const MAX_REVIEW_FILE_BYTES: u64 = 2 * 1024 * 1024 * 1024;
/// 2 GiB, the per-file limit of briefs (`brief_too_large`, S-6): reference material, not masters.
/// The one place it is defined; the upload route and `classify` both read it.
pub const MAX_BRIEF_FILE_BYTES: u64 = 2 * 1024 * 1024 * 1024;
/// Every upload part except the last is exactly this size (D5).
pub const PART_BYTES: u64 = 16 * 1024 * 1024;
/// At most this many part URLs are presigned per request (D5).
pub const MAX_PARTS_PER_REQUEST: usize = 50;

/// Brief-only extensions that are stored as is: PDF is listed separately; these are Office,
/// archive, CAD and Adobe files. Executables and scripts are deliberately absent.
const BRIEF_OTHER_EXTENSIONS: &[&str] = &[
    // Office and documents
    "doc", "docx", "xls", "xlsx", "ppt", "pptx", "odt", "ods", "odp", "rtf", "csv", "key", "pages",
    "numbers", // Archives
    "zip", "7z", "rar", // CAD and 3D exchange
    "dwg", "dxf", "dwf", "step", "stp", "iges", "igs", "3dm", "skp", "sldprt", "sldasm", "fbx",
    "obj", "usdz", // Adobe
    "ai", "eps", "indd", "idml", "aep", "prproj", "psb", "svg",
];

fn media_extension(ext: &str) -> Option<(SourceFormat, MediaKind)> {
    use MediaKind::*;
    use SourceFormat::*;
    Some(match ext {
        "mp4" | "m4v" => (Mp4, Video),
        "mov" => (Mov, Video),
        "jpg" | "jpeg" => (Jpeg, Image),
        "png" => (Png, Image),
        "tif" | "tiff" => (Tiff, Image),
        "exr" => (Exr, Image),
        "psd" => (Psd, Image),
        "glb" => (Glb, Model),
        _ => return None,
    })
}

/// Decides a file's format and kind from its name and declared size, before any byte is stored.
/// Review originals may be at most 2 GiB (`file_too_large`), finals 10 GiB, briefs 2 GiB
/// (`brief_too_large`).
///
/// Review files and final masters must be video, image or model files; briefs may also be PDF,
/// Office, archive, CAD and Adobe files, which are stored and never processed. Only the last
/// extension counts, so `x.exr.txt` is a text file.
pub fn classify(
    purpose: FilePurpose,
    filename: &str,
    size: u64,
) -> Result<(SourceFormat, MediaKind), &'static str> {
    if size == 0 {
        return Err("empty_file");
    }
    match purpose {
        FilePurpose::Review if size > MAX_REVIEW_FILE_BYTES => return Err("file_too_large"),
        FilePurpose::Final if size > MAX_FILE_BYTES => return Err("file_too_large"),
        FilePurpose::Brief if size > MAX_BRIEF_FILE_BYTES => return Err("brief_too_large"),
        _ => {}
    }
    let ext = match filename.rsplit_once('.') {
        Some((_, ext)) if !ext.is_empty() => ext.to_ascii_lowercase(),
        _ => return Err("unsupported_type"),
    };
    if let Some(found) = media_extension(&ext) {
        return Ok(found);
    }
    if purpose == FilePurpose::Brief {
        if ext == "pdf" {
            return Ok((SourceFormat::Pdf, MediaKind::Document));
        }
        if BRIEF_OTHER_EXTENSIONS.contains(&ext.as_str()) {
            return Ok((SourceFormat::Other, MediaKind::Document));
        }
    }
    Err("unsupported_type")
}

/// Recognises a format from the first bytes of a file. `None` when nothing we check matches.
pub fn sniff(head: &[u8]) -> Option<SourceFormat> {
    let starts = |magic: &[u8]| head.starts_with(magic);
    if head.len() >= 12 && &head[4..8] == b"ftyp" {
        return Some(if &head[8..12] == b"qt  " {
            SourceFormat::Mov
        } else {
            SourceFormat::Mp4
        });
    }
    // Older QuickTime files start with a top-level atom other than `ftyp`.
    if head.len() >= 8
        && matches!(
            &head[4..8],
            b"moov" | b"mdat" | b"wide" | b"free" | b"skip" | b"pnot"
        )
    {
        return Some(SourceFormat::Mov);
    }
    // Fragmented MP4 pieces (MEDIA-1): a file that starts with a segment type or fragment box.
    if head.len() >= 8 && matches!(&head[4..8], b"styp" | b"moof" | b"sidx") {
        return Some(SourceFormat::Mp4);
    }
    if starts(&[0xFF, 0xD8, 0xFF]) {
        Some(SourceFormat::Jpeg)
    } else if starts(&[0x89, b'P', b'N', b'G']) {
        Some(SourceFormat::Png)
    // Classic TIFF and BigTIFF (`+` is version 43), both byte orders.
    } else if starts(b"II*\0") || starts(b"MM\0*") || starts(b"II+\0") || starts(b"MM\0+") {
        Some(SourceFormat::Tiff)
    } else if starts(&[0x76, 0x2F, 0x31, 0x01]) {
        Some(SourceFormat::Exr)
    } else if starts(b"8BPS") {
        Some(SourceFormat::Psd)
    } else if starts(b"glTF") {
        Some(SourceFormat::Glb)
    } else if starts(b"%PDF") {
        Some(SourceFormat::Pdf)
    } else {
        None
    }
}

/// A file we recognise but do not process (a renamed MKV, WebM, AVI, GIF, WebP, ZIP...), by a
/// short name for the message. `None` when the bytes are nothing we know (MEDIA-1: these used to
/// be reported as damaged, which they are not).
pub fn sniff_unsupported(head: &[u8]) -> Option<&'static str> {
    let starts = |magic: &[u8]| head.starts_with(magic);
    if starts(&[0x1A, 0x45, 0xDF, 0xA3]) {
        Some("mkv")
    } else if head.len() >= 12 && starts(b"RIFF") && &head[8..11] == b"AVI" {
        Some("avi")
    } else if head.len() >= 12 && starts(b"RIFF") && &head[8..12] == b"WEBP" {
        Some("webp")
    } else if head.len() >= 12 && starts(b"RIFF") && &head[8..12] == b"WAVE" {
        Some("wav")
    } else if starts(b"GIF87a") || starts(b"GIF89a") {
        Some("gif")
    } else if starts(b"PK\x03\x04") {
        Some("zip")
    } else if starts(b"ID3") {
        Some("mp3")
    } else if starts(b"OggS") {
        Some("ogg")
    } else if starts(b"\x00\x00\x01\xBA") || starts(b"\x00\x00\x01\xB3") {
        Some("mpeg")
    } else if starts(b"FLV\x01") {
        Some("flv")
    } else {
        None
    }
}

/// Whether the sniffed bytes agree with the declared format (else `type_mismatch`). MP4 and MOV
/// are the same family and interchangeable; `Other` brief files are not checked.
pub fn sniff_matches(declared: SourceFormat, sniffed: Option<SourceFormat>) -> bool {
    use SourceFormat::*;
    match declared {
        Other => true,
        Mp4 | Mov => matches!(sniffed, Some(Mp4 | Mov)),
        _ => sniffed == Some(declared),
    }
}

// ---------------------------------------------------------------------------------------------
// Upload parts
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PartPlan {
    pub part_bytes: u64,
    pub parts: u32,
}

/// Fixed 16 MiB parts; a 10 GiB file has 640 parts. Never fewer than one part.
pub fn part_plan(size: u64) -> PartPlan {
    let parts = size.div_ceil(PART_BYTES).max(1);
    PartPlan {
        part_bytes: PART_BYTES,
        parts: u32::try_from(parts).unwrap_or(u32::MAX),
    }
}

/// Checks the parts storage lists (`(part_number, size)`, any order) against the plan: every
/// part present once, each but the last exactly `part_bytes`, and the sum equal to `size`.
pub fn check_parts(plan: PartPlan, size: u64, listed: &[(u32, u64)]) -> Result<(), &'static str> {
    let parts = plan.parts as usize;
    let mut seen = vec![None::<u64>; parts];
    let mut extra = false;
    for &(number, bytes) in listed {
        match (number as usize)
            .checked_sub(1)
            .and_then(|i| seen.get_mut(i))
        {
            Some(slot @ None) => *slot = Some(bytes),
            _ => extra = true, // part 0, beyond the plan, or a duplicate
        }
    }
    if seen.iter().any(Option::is_none) {
        return Err("parts_missing");
    }
    if extra {
        return Err("size_mismatch");
    }
    let mut total: u64 = 0;
    for (i, bytes) in seen.iter().flatten().enumerate() {
        if i + 1 < parts && *bytes != plan.part_bytes {
            return Err("size_mismatch");
        }
        total = total.saturating_add(*bytes);
    }
    if total != size {
        return Err("size_mismatch");
    }
    Ok(())
}

/// Checks a batch of part numbers to presign: 1 to 50 distinct numbers within the plan.
pub fn check_part_request(plan: PartPlan, numbers: &[u32]) -> Result<(), &'static str> {
    if numbers.is_empty() || numbers.len() > MAX_PARTS_PER_REQUEST {
        return Err("bad_part_numbers");
    }
    let mut sorted = numbers.to_vec();
    sorted.sort_unstable();
    let in_range = sorted.iter().all(|&n| (1..=plan.parts).contains(&n));
    let distinct = sorted.windows(2).all(|w| w[0] != w[1]);
    if in_range && distinct {
        Ok(())
    } else {
        Err("bad_part_numbers")
    }
}

// ---------------------------------------------------------------------------------------------
// Frame maths
// ---------------------------------------------------------------------------------------------

/// A frame rate as a reduced rational number, 1 to 120 fps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fps {
    num: u32,
    den: u32,
}

fn gcd(mut a: u32, mut b: u32) -> u32 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

impl Fps {
    pub fn new(num: u32, den: u32) -> Result<Fps, &'static str> {
        if num == 0 || den == 0 {
            return Err("unsupported_frame_rate");
        }
        let g = gcd(num, den);
        let (num, den) = (num / g, den / g);
        // 1 <= num/den <= 120, in integers.
        if num < den || u64::from(num) > 120 * u64::from(den) {
            return Err("unsupported_frame_rate");
        }
        Ok(Fps { num, den })
    }

    pub fn num(self) -> u32 {
        self.num
    }

    pub fn den(self) -> u32 {
        self.den
    }

    pub fn as_f64(self) -> f64 {
        f64::from(self.num) / f64::from(self.den)
    }

    /// The frame shown at a player's `mediaTime` (a frame's start time): `round(t × fps)`.
    /// Rounding, not truncation, absorbs iOS reporting times rounded to the millisecond
    /// (at most 0.06 of a frame at 120 fps). Negative or non-finite times are frame 0.
    pub fn frame_from_media_time(self, t: f64) -> u64 {
        let f = t * f64::from(self.num) / f64::from(self.den);
        if f.is_finite() && f > 0.0 {
            f.round() as u64
        } else {
            0
        }
    }

    /// Where to seek to show `frame`: its centre, `(frame + 0.5) / fps`.
    pub fn seek_time(self, frame: u64) -> f64 {
        (frame as f64 + 0.5) * f64::from(self.den) / f64::from(self.num)
    }

    /// The whole frame rate, `round(fps)`, at least 1.
    pub fn rounded(self) -> u32 {
        ((self.num + self.den / 2) / self.den).max(1)
    }

    /// GOP length in frames: `max(1, round(fps / 2))`, about half a second.
    pub fn gop_frames(self) -> u32 {
        let (num, den) = (u64::from(self.num), u64::from(self.den));
        u32::try_from((num + den) / (2 * den))
            .unwrap_or(u32::MAX)
            .max(1)
    }

    /// `(timescale, ticks per frame)`: a timescale of at least 10 000 that is a multiple of the
    /// frame rate, so every frame lasts a whole number of ticks.
    pub fn track_timescale(self) -> (u32, u32) {
        let factor = 10_000u32.div_ceil(self.num);
        // num < 10 000 gives num × factor < 20 000; otherwise factor is 1. den <= num. No overflow.
        (self.num * factor, self.den * factor)
    }
}

// ---------------------------------------------------------------------------------------------
// Renditions
// ---------------------------------------------------------------------------------------------

key_enum!(
    /// A derived file made from an original.
    Rendition {
        Video720 = "video_720",
        Video1080 = "video_1080",
        Video2160 = "video_2160",
        Sprite = "sprite",
        Poster = "poster",
        ImageThumb = "image_thumb",
        ImageReview = "image_review",
        ImageFull = "image_full",
        GlbWeb = "glb_web",
        GlbMobile = "glb_mobile",
        ModelPoster = "model_poster",
    }
);

/// The one review copy of a video (small-server S1): short edge 1080 (so vertical cuts work), or
/// the source's own even short edge when that is smaller. It is stored as `Video1080` when it is
/// 1080 and as `Video720` otherwise, so players need no new kind; files made before keep their
/// 720, 1080 and 2160 copies. Never upscales; edges are even, as yuv420p needs.
pub fn video_ladder(width: u32, height: u32) -> Vec<(Rendition, u32)> {
    let edge = width.min(height).min(1080) & !1;
    match edge {
        0 => Vec::new(),
        1080 => vec![(Rendition::Video1080, 1080)],
        e => vec![(Rendition::Video720, e)],
    }
}

pub const SPRITE_MAX_THUMBS: u32 = 600;
pub const SPRITE_TILE_WIDTH: u32 = 160;
pub const SPRITE_SHEET_COLUMNS: u32 = 10;
pub const SPRITE_SHEET_ROWS: u32 = 10;

/// One thumbnail every `every_frames` frames (starting at frame 0), laid out in sheets of
/// `columns × rows` tiles, `tile_width` px wide.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpritePlan {
    pub every_frames: u32,
    pub count: u32,
    pub columns: u32,
    pub rows: u32,
    pub tile_width: u32,
}

impl SpritePlan {
    /// How many JPEG sheets hold the thumbnails.
    pub fn sheets(&self) -> u32 {
        let per_sheet = self.columns * self.rows;
        if per_sheet == 0 {
            0
        } else {
            self.count.div_ceil(per_sheet)
        }
    }
}

/// One thumbnail per second (`round(fps)` frames), spaced further apart so there are at most 600.
pub fn sprite_plan(frame_count: u64, fps: Fps) -> SpritePlan {
    let base = u64::from(fps.rounded());
    let every = base
        .max(frame_count.div_ceil(u64::from(SPRITE_MAX_THUMBS)))
        .max(1);
    let count = u32::try_from(frame_count.div_ceil(every)).unwrap_or(SPRITE_MAX_THUMBS);
    let columns = count.min(SPRITE_SHEET_COLUMNS);
    let rows = if columns == 0 {
        0
    } else {
        count.div_ceil(columns).min(SPRITE_SHEET_ROWS)
    };
    SpritePlan {
        every_frames: u32::try_from(every).unwrap_or(u32::MAX),
        count,
        columns,
        rows,
        tile_width: SPRITE_TILE_WIDTH,
    }
}

/// The poster is about one second in: frame `min(frame_count − 1, round(fps))`.
pub fn poster_frame(frame_count: u64, fps: Fps) -> u64 {
    frame_count.saturating_sub(1).min(u64::from(fps.rounded()))
}

pub const IMAGE_THUMB_EDGE: u32 = 480;
pub const IMAGE_REVIEW_EDGE: u32 = 2560;
pub const IMAGE_FULL_EDGE: u32 = 4096;
/// EXR and PSD above this many pixels fail with `image_too_large` (D16).
pub const MAX_EXR_PSD_PIXELS: u64 = 250_000_000;
/// JPEG, PNG and TIFF are decoded as a stream, so they may be larger than an EXR or PSD (which
/// libraries hold whole in memory), but not without limit (MEDIA-17): one gigapixel.
pub const MAX_STREAMED_PIXELS: u64 = 1_000_000_000;

/// Still renditions by long edge, never upscaled; `image_full` only when the original is larger
/// than the review size.
pub fn image_outputs(width: u32, height: u32) -> Vec<(Rendition, u32)> {
    let long = width.max(height);
    let mut out = vec![
        (Rendition::ImageThumb, long.min(IMAGE_THUMB_EDGE)),
        (Rendition::ImageReview, long.min(IMAGE_REVIEW_EDGE)),
    ];
    if long > IMAGE_REVIEW_EDGE {
        out.push((Rendition::ImageFull, long.min(IMAGE_FULL_EDGE)));
    }
    out
}

// ---------------------------------------------------------------------------------------------
// Versions and watermarks
// ---------------------------------------------------------------------------------------------

key_enum!(
    /// A review version is shared for review; a final version holds masters and is released.
    VersionKind { Review = "review", Final = "final" }
);
key_enum!(
    /// A version either follows the project's watermark setting or switches it off.
    WatermarkMode { Inherit = "inherit", Off = "off" }
);

/// What the version rules need to know. `deleted` versions are 404s to the caller before any
/// rule runs; it is carried so callers can pass one struct around.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VersionFacts {
    pub kind: VersionKind,
    pub milestone_kind: MilestoneKind,
    pub ever_shared: bool,
    pub shared_now: bool,
    /// Released to the client now (`released_at is not null`).
    pub released: bool,
    /// Released at least once; stays true after a withdrawal (D11).
    pub ever_released: bool,
    /// Released once and withdrawn since (not released now).
    pub withdrawn: bool,
    pub deleted: bool,
    pub items_total: usize,
    pub items_ready: usize,
    pub project_archived: bool,
}

fn has_ready_files(v: &VersionFacts) -> Result<(), &'static str> {
    if v.items_total == 0 {
        Err("empty_version")
    } else if v.items_ready < v.items_total {
        Err("files_not_ready")
    } else {
        Ok(())
    }
}

/// Share a review version with the client (again, after an unshare, is fine).
pub fn can_share(v: &VersionFacts) -> Result<(), &'static str> {
    if v.project_archived {
        return Err("project_archived");
    }
    if v.kind == VersionKind::Final {
        return Err("final_not_shareable");
    }
    if v.milestone_kind == MilestoneKind::Internal {
        return Err("internal_milestone");
    }
    if v.shared_now {
        return Err("already_shared");
    }
    has_ready_files(v)
}

pub fn can_unshare(v: &VersionFacts) -> Result<(), &'static str> {
    if v.shared_now {
        Ok(())
    } else {
        Err("not_shared")
    }
}

/// Items are editable until the version is first shared or released, and never again (a
/// withdrawal does not unfreeze them).
pub fn can_edit_items(v: &VersionFacts) -> Result<(), &'static str> {
    if v.project_archived {
        Err("project_archived")
    } else if v.ever_shared || v.ever_released {
        Err("version_frozen")
    } else {
        Ok(())
    }
}

/// A version the client ever saw is history and cannot be deleted, only unshared or withdrawn.
pub fn can_delete(v: &VersionFacts) -> Result<(), &'static str> {
    if v.project_archived {
        Err("project_archived")
    } else if v.ever_shared || v.ever_released {
        Err("version_shared")
    } else {
        Ok(())
    }
}

/// Release a final version's masters to the client. A withdrawn version may be released again
/// (D11); only a version released now is `already_released`.
pub fn can_release(v: &VersionFacts) -> Result<(), &'static str> {
    if v.project_archived {
        return Err("project_archived");
    }
    if v.kind != VersionKind::Final {
        return Err("not_final");
    }
    if v.milestone_kind != MilestoneKind::Delivery {
        return Err("not_delivery_milestone");
    }
    if v.released {
        return Err("already_released");
    }
    has_ready_files(v)
}

/// Withdraw a released final from the client (D11). Allowed on archived projects, like
/// unsharing: taking something back from a client is always possible.
pub fn can_withdraw(v: &VersionFacts) -> Result<(), &'static str> {
    if v.kind != VersionKind::Final {
        Err("not_final")
    } else if !v.released {
        Err("not_released")
    } else {
        Ok(())
    }
}

/// The most characters a withdrawal reason may have, after trimming.
pub const MAX_WITHDRAW_REASON: usize = 300;

/// The reason the client reads for a withdrawal: 1–300 characters after trimming, with no
/// control characters except newline (like the agreement note, gate C-9).
pub fn validate_withdraw_reason(raw: &str) -> Result<String, &'static str> {
    let reason = crate::text::normalise_newlines(raw);
    let reason = reason.trim();
    if reason.is_empty() {
        Err("withdraw_reason_required")
    } else if reason.chars().count() > MAX_WITHDRAW_REASON {
        Err("withdraw_reason_too_long")
    } else if !reason.chars().all(crate::text::multiline_char_ok) {
        Err("withdraw_bad_characters")
    } else {
        Ok(reason.to_string())
    }
}

/// Whether review media shows the overlay. A version can only switch it off, never on.
pub fn watermark_on(project_enabled: bool, mode: WatermarkMode) -> bool {
    project_enabled && mode == WatermarkMode::Inherit
}

// ---------------------------------------------------------------------------------------------
// Jobs
// ---------------------------------------------------------------------------------------------

key_enum!(
    JobKind {
        ProcessVideo = "process_video",
        ProcessImage = "process_image",
        ProcessModel = "process_model",
        ProcessFinal = "process_final",
        ProcessBrief = "process_brief",
        RenderModelPoster = "render_model_poster",
        CommentSnapshot = "comment_snapshot",
        ExpireUploads = "expire_uploads",
        GcObjects = "gc_objects",
        // Plan 8 H3: a decision-history PDF, printed by the render service (D6).
        DecisionExportPdf = "decision_export_pdf",
    }
);
key_enum!(
    /// `video` runs one heavy job per container; everything else is `general`.
    Pool { Video = "video", General = "general" }
);

impl JobKind {
    pub fn pool(self) -> Pool {
        match self {
            JobKind::ProcessVideo => Pool::Video,
            _ => Pool::General,
        }
    }

    /// Attempts before a transient failure goes to `dead`.
    pub fn max_attempts(self) -> u32 {
        match self {
            JobKind::ProcessVideo | JobKind::ProcessModel | JobKind::RenderModelPoster => 3,
            JobKind::ProcessImage | JobKind::CommentSnapshot => 4,
            JobKind::ProcessFinal | JobKind::ProcessBrief => 5,
            JobKind::ExpireUploads | JobKind::GcObjects => 10,
            // Plan 8 H3: the first run and two retries.
            JobKind::DecisionExportPdf => 3,
        }
    }
}

/// The one pipeline job a newly uploaded file gets. Finals and briefs have their own jobs
/// (hash check, probe, a thumbnail for brief images); a review document cannot exist.
pub fn pipeline_job(purpose: FilePurpose, kind: MediaKind) -> Option<JobKind> {
    match (purpose, kind) {
        (FilePurpose::Review, MediaKind::Video) => Some(JobKind::ProcessVideo),
        (FilePurpose::Review, MediaKind::Image) => Some(JobKind::ProcessImage),
        (FilePurpose::Review, MediaKind::Model) => Some(JobKind::ProcessModel),
        (FilePurpose::Review, MediaKind::Document) => None,
        (FilePurpose::Final, _) => Some(JobKind::ProcessFinal),
        (FilePurpose::Brief, _) => Some(JobKind::ProcessBrief),
    }
}

/// Queue priority of a file's processing job (lower runs first). The video pool runs one job
/// at a time, so a 12-minute clip would hold every short one behind it for as long as it takes
/// (MEDIA-4): the smaller the video, the sooner it runs; first come first served within a
/// class. The general pool also runs one job at a time (small-server M6): what a person waits
/// for comes first (comment snapshots and decision PDFs), then finals, briefs, images, and 3D
/// models last. Maintenance keeps the default.
pub fn job_priority(kind: JobKind, size: u64) -> i16 {
    const MIB: u64 = 1024 * 1024;
    match kind {
        JobKind::ProcessVideo => match size {
            0..=200_000_000 => 90,
            200_000_001..=1_000_000_000 => 100,
            s if s <= 4 * 1024 * MIB => 110,
            _ => 120,
        },
        JobKind::CommentSnapshot | JobKind::DecisionExportPdf => 60,
        JobKind::ProcessFinal => 80,
        JobKind::ProcessBrief => 85,
        JobKind::ProcessModel | JobKind::RenderModelPoster => 110,
        _ => 100,
    }
}

/// Delay before retry `attempt` (1-based): 30 s, 2 min, 10 min, 30 min, then 2 h, scaled by
/// `0.8 + 0.4 × jitter` (±20 %). `jitter` is clamped to 0..1; NaN counts as no jitter.
pub fn backoff(attempt: u32, jitter: f64) -> Duration {
    let base: u64 = match attempt {
        0 | 1 => 30,
        2 => 120,
        3 => 600,
        4 => 1800,
        _ => 7200,
    };
    let jitter = if jitter.is_nan() {
        0.5
    } else {
        jitter.clamp(0.0, 1.0)
    };
    Duration::from_secs_f64(base as f64 * (0.8 + 0.4 * jitter))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailureClass {
    Transient,
    Permanent,
}

/// Permanent failures stop at once and are shown to the studio; anything else is retried.
/// (`processing_timeout` is transient here; the worker makes a repeat permanent.)
pub fn failure_class(code: &str) -> FailureClass {
    match code {
        "corrupt"
        | "type_mismatch"
        | "unsupported_codec"
        | "image_too_large"
        | "psd_no_composite"
        | "model_invalid"
        | "size_mismatch"
        // MEDIA-2: a cut-off file and a file with nothing to show are the file's fault.
        | "incomplete_file"
        | "no_video_track"
        | "unsupported_frame_rate" => FailureClass::Permanent,
        _ => FailureClass::Transient,
    }
}

const MINUTE: u64 = 60;
/// Hashing speed assumed for timeouts: 20 MB/s.
const HASH_BYTES_PER_SEC: u64 = 20_000_000;

fn hash_timeout(size: u64) -> Duration {
    Duration::from_secs(size.div_ceil(HASH_BYTES_PER_SEC) + 5 * MINUTE)
}

/// Wall-clock limit for one job's tool run (after which its process group is killed).
///
/// Video: `15 min + 25 × duration` (a slow vCPU with a 4K ProRes source; small-server S1); before
/// the duration is known, the hashing allowance (at least 15 min). Images (EXR and PSD too) and
/// GLB 60 min. Finals and briefs are hash-bound: `size / 20 MB/s + 5 min`. Maintenance 10 min.
pub fn tool_timeout(
    kind: JobKind,
    // Kept for callers; since small-server S1 every image format gets the same hour.
    _format: SourceFormat,
    size: u64,
    duration_ms: Option<u64>,
) -> Duration {
    match kind {
        JobKind::ProcessVideo => match duration_ms {
            Some(ms) => {
                Duration::from_secs(15 * MINUTE) + Duration::from_millis(ms.saturating_mul(25))
            }
            None => hash_timeout(size).max(Duration::from_secs(15 * MINUTE)),
        },
        JobKind::ProcessImage | JobKind::ProcessModel | JobKind::RenderModelPoster => {
            Duration::from_secs(60 * MINUTE)
        }
        // Plan 4 D30: one frame, one image or one 3D view. The render service's own limit is 180 s
        // per request on the one slow CPU and the worker waits 195 s for it, so the job (fetch,
        // frame, render, upload) gets more than that.
        JobKind::CommentSnapshot => Duration::from_secs(10 * MINUTE),
        JobKind::ProcessFinal | JobKind::ProcessBrief => hash_timeout(size),
        JobKind::ExpireUploads | JobKind::GcObjects => Duration::from_secs(10 * MINUTE),
        // Plan 8 H3: the whole job (fetch, print at most 180 s, upload).
        JobKind::DecisionExportPdf => Duration::from_secs(8 * MINUTE),
    }
}

// ---------------------------------------------------------------------------------------------
// Object keys and download names
// ---------------------------------------------------------------------------------------------

/// `s/{studio}/p/{project}/f/{file}/original`. Keys never contain user text (D4).
pub fn object_key_original(studio: StudioId, project: ProjectId, file: FileId) -> String {
    format!("s/{studio}/p/{project}/f/{file}/original")
}

/// `s/{studio}/p/{project}/f/{file}/r/{rendition}/{name}`. `name` is chosen by the worker
/// (`proxy.mp4`, `sheet_0.jpg`); it is still reduced to `[A-Za-z0-9._-]` so no caller can put
/// a slash or user text into a key.
pub fn object_key_rendition(
    studio: StudioId,
    project: ProjectId,
    file: FileId,
    rendition: RenditionId,
    name: &str,
) -> String {
    let mut safe: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '_'
            }
        })
        .collect();
    if safe.is_empty() || safe.chars().all(|c| c == '.') {
        safe = "_".into();
    }
    format!("s/{studio}/p/{project}/f/{file}/r/{rendition}/{safe}")
}

const DOWNLOAD_NAME_MAX_CHARS: usize = 120;

/// Characters that draw nothing but change how a name reads or sorts: zero-width and
/// bidirectional controls (U+202E reverses what follows, MEDIA-10), line and paragraph
/// separators, the byte order mark.
fn is_invisible_format(c: char) -> bool {
    matches!(c,
        '\u{00AD}' | '\u{061C}' | '\u{180E}' | '\u{FEFF}'
        | '\u{200B}'..='\u{200F}'
        | '\u{2028}'..='\u{202E}'
        | '\u{2060}'..='\u{2064}'
        | '\u{2066}'..='\u{206F}'
        | '\u{FFF9}'..='\u{FFFB}')
}

fn clean_name_part(text: &str) -> String {
    let kept: String = text
        .chars()
        .filter(|c| {
            !c.is_control()
                && !is_invisible_format(*c)
                && !matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
        })
        .collect();
    kept.trim_matches(|c: char| c == '.' || c.is_whitespace())
        .to_string()
}

/// RFC 5987 `attr-char`: everything else is percent-encoded.
fn is_attr_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b"!#$&+-.^_`|~".contains(&b)
}

/// A safe download filename for `Content-Disposition`, from the stored original name.
///
/// Returns `(ascii fallback, RFC 5987 value)`: use them as `filename="{0}"; filename*={1}`.
/// The RFC 5987 value includes its `UTF-8''` prefix. Control characters and `/ \ : * ? " < > |`
/// are removed, leading and trailing dots and spaces trimmed, and the whole name (with the
/// extension) is at most 120 characters. The fallback replaces non-ASCII and `%` with `_`.
pub fn download_name(base: &str, ext: &str) -> (String, String) {
    let ext = clean_name_part(ext);
    let mut base = clean_name_part(base);
    if base.is_empty() {
        base = "download".into();
    }
    let ext_chars = if ext.is_empty() {
        0
    } else {
        ext.chars().count() + 1
    };
    let room = DOWNLOAD_NAME_MAX_CHARS.saturating_sub(ext_chars).max(1);
    let base: String = base.chars().take(room).collect();
    let base = base.trim_end_matches(|c: char| c == '.' || c.is_whitespace());
    let full: String = if ext.is_empty() {
        base.to_string()
    } else {
        let ext: String = ext.chars().take(DOWNLOAD_NAME_MAX_CHARS - 1).collect();
        format!("{base}.{ext}")
    };
    let ascii: String = full
        .chars()
        .map(|c| if c.is_ascii() && c != '%' { c } else { '_' })
        .collect();
    let mut encoded = String::from("UTF-8''");
    for b in full.bytes() {
        if is_attr_char(b) {
            encoded.push(char::from(b));
        } else {
            encoded.push_str(&format!("%{b:02X}"));
        }
    }
    (ascii, encoded)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::{FileId, ProjectId, RenditionId, StudioId};
    use crate::planning::MilestoneKind;
    use std::time::Duration;
    use uuid::Uuid;

    const GIB: u64 = 1024 * 1024 * 1024;
    const MIB: u64 = 1024 * 1024;

    #[test]
    fn classify_table() {
        use FilePurpose::*;
        let ok = [
            ("a.mp4", SourceFormat::Mp4, MediaKind::Video),
            ("a.MOV", SourceFormat::Mov, MediaKind::Video),
            ("a.mov", SourceFormat::Mov, MediaKind::Video),
            ("a.jpg", SourceFormat::Jpeg, MediaKind::Image),
            ("a.JPEG", SourceFormat::Jpeg, MediaKind::Image),
            ("a.png", SourceFormat::Png, MediaKind::Image),
            ("a.tif", SourceFormat::Tiff, MediaKind::Image),
            ("a.tiff", SourceFormat::Tiff, MediaKind::Image),
            ("a.exr", SourceFormat::Exr, MediaKind::Image),
            ("a.Psd", SourceFormat::Psd, MediaKind::Image),
            ("hero v2.final.glb", SourceFormat::Glb, MediaKind::Model),
        ];
        for purpose in [Review, Final, Brief] {
            for (name, format, kind) in ok {
                assert_eq!(
                    classify(purpose, name, 1),
                    Ok((format, kind)),
                    "{purpose:?} {name}"
                );
            }
            assert_eq!(classify(purpose, "x.exr.txt", 10), Err("unsupported_type"));
            assert_eq!(
                classify(purpose, "noextension", 10),
                Err("unsupported_type")
            );
            assert_eq!(
                classify(purpose, "trailingdot.", 10),
                Err("unsupported_type")
            );
            assert_eq!(classify(purpose, "a.mp4", 0), Err("empty_file"));
        }
        // Review originals: 2 GiB. Finals: 10 GiB. Briefs: 2 GiB, in their own words.
        assert_eq!(MAX_REVIEW_FILE_BYTES, 2_147_483_648);
        for name in [
            "a.mp4", "a.mov", "a.jpg", "a.exr", "a.psd", "a.tiff", "a.glb",
        ] {
            assert!(
                classify(Review, name, MAX_REVIEW_FILE_BYTES).is_ok(),
                "{name}"
            );
            assert_eq!(
                classify(Review, name, MAX_REVIEW_FILE_BYTES + 1),
                Err("file_too_large"),
                "{name}"
            );
            assert!(classify(Final, name, MAX_FILE_BYTES).is_ok(), "{name}");
            assert_eq!(
                classify(Final, name, MAX_FILE_BYTES + 1),
                Err("file_too_large")
            );
        }
        assert!(classify(Review, "a.mp4", 1).is_ok());
        assert!(classify(Brief, "a.pdf", MAX_BRIEF_FILE_BYTES).is_ok());
        assert_eq!(
            classify(Brief, "a.pdf", MAX_BRIEF_FILE_BYTES + 1),
            Err("brief_too_large")
        );
        assert_eq!(MAX_FILE_BYTES, 10_737_418_240);
        // Briefs: PDF, Office, ZIP, CAD and Adobe files are stored, not processed.
        assert_eq!(
            classify(Brief, "brief.pdf", 5),
            Ok((SourceFormat::Pdf, MediaKind::Document))
        );
        for name in [
            "refs.zip",
            "plan.DWG",
            "notes.docx",
            "deck.pptx",
            "sheet.xlsx",
            "logo.ai",
            "layout.indd",
            "part.step",
        ] {
            assert_eq!(
                classify(Brief, name, 5),
                Ok((SourceFormat::Other, MediaKind::Document)),
                "{name}"
            );
        }
        for purpose in [Review, Final] {
            for name in ["brief.pdf", "refs.zip", "plan.dwg", "notes.docx"] {
                assert_eq!(
                    classify(purpose, name, 5),
                    Err("unsupported_type"),
                    "{purpose:?} {name}"
                );
            }
        }
        assert_eq!(classify(Brief, "run.exe", 5), Err("unsupported_type"));
    }

    #[test]
    fn sniff_table() {
        let mut mp4 = vec![0, 0, 0, 0x20];
        mp4.extend_from_slice(b"ftypisom\0\0\x02\0");
        let mut mov = vec![0, 0, 0, 0x14];
        mov.extend_from_slice(b"ftypqt  \0\0\x02\0");
        let mut old_mov = vec![0, 0, 0, 0x08];
        old_mov.extend_from_slice(b"wide\0\0\0\0");
        let cases: [(&[u8], Option<SourceFormat>); 12] = [
            (&mp4, Some(SourceFormat::Mp4)),
            (&mov, Some(SourceFormat::Mov)),
            (&old_mov, Some(SourceFormat::Mov)),
            (&[0xFF, 0xD8, 0xFF, 0xE0, 0, 0x10], Some(SourceFormat::Jpeg)),
            (
                &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A],
                Some(SourceFormat::Png),
            ),
            (b"II*\0\x08\0\0\0", Some(SourceFormat::Tiff)),
            (b"MM\0*\0\0\0\x08", Some(SourceFormat::Tiff)),
            (
                &[0x76, 0x2F, 0x31, 0x01, 2, 0, 0, 0],
                Some(SourceFormat::Exr),
            ),
            (b"8BPS\0\x01\0\0", Some(SourceFormat::Psd)),
            (b"glTF\x02\0\0\0", Some(SourceFormat::Glb)),
            (b"%PDF-1.7\n", Some(SourceFormat::Pdf)),
            (b"PK\x03\x04\x14\0", None),
        ];
        for (head, want) in cases {
            assert_eq!(sniff(head), want, "{head:?}");
        }
        // Short input never matches.
        for short in [&b""[..], b"\xFF\xD8", b"8BP", b"\0\0\0\x20ftyp"] {
            assert_eq!(sniff(short), None, "{short:?}");
        }

        assert!(sniff_matches(SourceFormat::Mp4, Some(SourceFormat::Mov)));
        assert!(sniff_matches(SourceFormat::Mov, Some(SourceFormat::Mp4)));
        assert!(sniff_matches(SourceFormat::Exr, Some(SourceFormat::Exr)));
        assert!(!sniff_matches(SourceFormat::Jpeg, Some(SourceFormat::Png)));
        assert!(!sniff_matches(SourceFormat::Glb, None));
        assert!(!sniff_matches(SourceFormat::Pdf, None));
        // Unprocessed brief files have no magic we check.
        assert!(sniff_matches(SourceFormat::Other, None));
        assert!(sniff_matches(SourceFormat::Other, Some(SourceFormat::Pdf)));
    }

    #[test]
    fn part_plan_and_check() {
        assert_eq!(PART_BYTES, 16 * MIB);
        assert_eq!(
            part_plan(1),
            PartPlan {
                part_bytes: PART_BYTES,
                parts: 1
            }
        );
        assert_eq!(part_plan(16 * MIB).parts, 1);
        assert_eq!(part_plan(16 * MIB + 1).parts, 2);
        assert_eq!(part_plan(10 * GIB).parts, 640);

        let size = 40 * MIB;
        let plan = part_plan(size);
        assert_eq!(plan.parts, 3);
        let good = [(1, 16 * MIB), (2, 16 * MIB), (3, 8 * MIB)];
        assert_eq!(check_parts(plan, size, &good), Ok(()));
        // Any order is fine.
        assert_eq!(
            check_parts(plan, size, &[good[2], good[0], good[1]]),
            Ok(())
        );
        assert_eq!(check_parts(plan, size, &good[..2]), Err("parts_missing"));
        assert_eq!(
            check_parts(plan, size, &[good[0], good[2]]),
            Err("parts_missing")
        );
        assert_eq!(check_parts(plan, size, &[]), Err("parts_missing"));
        // A short middle part.
        assert_eq!(
            check_parts(plan, size, &[(1, 16 * MIB), (2, 15 * MIB), (3, 9 * MIB)]),
            Err("size_mismatch")
        );
        // A wrong total (last part too long or short).
        assert_eq!(
            check_parts(
                plan,
                size,
                &[(1, 16 * MIB), (2, 16 * MIB), (3, 8 * MIB + 1)]
            ),
            Err("size_mismatch")
        );
        assert_eq!(
            check_parts(
                plan,
                size,
                &[(1, 16 * MIB), (2, 16 * MIB), (3, 8 * MIB - 1)]
            ),
            Err("size_mismatch")
        );
        // An extra part beyond the plan, or a duplicate.
        assert_eq!(
            check_parts(plan, size, &[good[0], good[1], good[2], (4, 1)]),
            Err("size_mismatch")
        );
        assert_eq!(
            check_parts(plan, size, &[good[0], good[1], good[2], good[2]]),
            Err("size_mismatch")
        );
        // A one-part file.
        assert_eq!(check_parts(part_plan(5), 5, &[(1, 5)]), Ok(()));
        assert_eq!(
            check_parts(part_plan(5), 5, &[(1, 4)]),
            Err("size_mismatch")
        );

        let big = part_plan(10 * GIB);
        assert_eq!(check_part_request(big, &[1]), Ok(()));
        assert_eq!(
            check_part_request(big, &(1..=50).collect::<Vec<_>>()),
            Ok(())
        );
        assert_eq!(check_part_request(big, &[640]), Ok(()));
        assert_eq!(check_part_request(big, &[0]), Err("bad_part_numbers"));
        assert_eq!(check_part_request(big, &[641]), Err("bad_part_numbers"));
        assert_eq!(
            check_part_request(big, &(1..=51).collect::<Vec<_>>()),
            Err("bad_part_numbers")
        );
        assert_eq!(check_part_request(big, &[3, 4, 3]), Err("bad_part_numbers"));
        assert_eq!(check_part_request(big, &[]), Err("bad_part_numbers"));
    }

    #[derive(serde::Deserialize)]
    struct FrameFile {
        cases: Vec<FrameCase>,
    }
    #[derive(serde::Deserialize)]
    struct FrameCase {
        num: u32,
        den: u32,
        gop_frames: u32,
        timescale: u32,
        ticks_per_frame: u32,
        frames: Vec<FramePoint>,
    }
    #[derive(serde::Deserialize)]
    struct FramePoint {
        frame: u64,
        start: f64,
        start_ms: f64,
        seek: f64,
    }

    #[test]
    fn frame_maths_from_shared_fixture() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/frame_cases.json"
        );
        let text = std::fs::read_to_string(path).expect("fixture");
        let file: FrameFile = serde_json::from_str(&text).expect("fixture json");
        let rates: Vec<(u32, u32)> = file.cases.iter().map(|c| (c.num, c.den)).collect();
        for want in [
            (24, 1),
            (25, 1),
            (30000, 1001),
            (24000, 1001),
            (60000, 1001),
            (50, 1),
        ] {
            assert!(rates.contains(&want), "fixture lacks {want:?}");
        }
        for case in &file.cases {
            let fps = Fps::new(case.num, case.den).expect("valid fps");
            assert_eq!((fps.num(), fps.den()), (case.num, case.den));
            assert_eq!(
                fps.gop_frames(),
                case.gop_frames,
                "gop {}/{}",
                case.num,
                case.den
            );
            assert_eq!(
                fps.track_timescale(),
                (case.timescale, case.ticks_per_frame),
                "timescale {}/{}",
                case.num,
                case.den
            );
            // Each frame lasts exactly `ticks_per_frame` ticks: timescale / ticks == num / den.
            assert_eq!(
                u64::from(case.timescale) * u64::from(case.den),
                u64::from(case.ticks_per_frame) * u64::from(case.num)
            );
            assert!(case.timescale >= 10_000);
            for p in &case.frames {
                assert_eq!(
                    fps.frame_from_media_time(p.start),
                    p.frame,
                    "{}/{} exact {}",
                    case.num,
                    case.den,
                    p.frame
                );
                assert_eq!(
                    fps.frame_from_media_time(p.start_ms),
                    p.frame,
                    "{}/{} ms {}",
                    case.num,
                    case.den,
                    p.frame
                );
                assert!(
                    (fps.seek_time(p.frame) - p.seek).abs() < 1e-9,
                    "{}/{} seek {}",
                    case.num,
                    case.den,
                    p.frame
                );
                // A seek lands strictly inside the frame it names.
                let t = fps.seek_time(p.frame);
                assert!(t > p.start && t < p.start + 1.0 / fps.as_f64());
            }
        }
    }

    #[test]
    fn fps_validation() {
        let f = Fps::new(48000, 2002).unwrap();
        assert_eq!((f.num(), f.den()), (24000, 1001));
        assert!((f.as_f64() - 23.976).abs() < 0.001);
        assert_eq!(Fps::new(0, 1).err(), Some("unsupported_frame_rate"));
        assert_eq!(Fps::new(1, 0).err(), Some("unsupported_frame_rate"));
        assert_eq!(Fps::new(121, 1).err(), Some("unsupported_frame_rate"));
        assert_eq!(Fps::new(1, 2).err(), Some("unsupported_frame_rate"));
        assert!(Fps::new(120, 1).is_ok());
        assert!(Fps::new(1, 1).is_ok());
        let f = Fps::new(25, 1).unwrap();
        assert_eq!(f.frame_from_media_time(-1.0), 0);
        assert_eq!(f.frame_from_media_time(f64::NAN), 0);
    }

    #[test]
    fn ladder_table() {
        use Rendition::*;
        // One copy only (small-server S1): short edge 1080, or the source's own even edge.
        assert_eq!(video_ladder(1920, 1080), vec![(Video1080, 1080)]);
        assert_eq!(video_ladder(1080, 1920), vec![(Video1080, 1080)]);
        assert_eq!(video_ladder(3840, 2160), vec![(Video1080, 1080)]);
        assert_eq!(video_ladder(2160, 3840), vec![(Video1080, 1080)]);
        assert_eq!(video_ladder(2560, 1440), vec![(Video1080, 1080)]);
        assert_eq!(video_ladder(1280, 720), vec![(Video720, 720)]);
        assert_eq!(video_ladder(640, 360), vec![(Video720, 360)]);
        assert_eq!(video_ladder(1600, 900), vec![(Video720, 900)]);
        // Odd short edges round down to even (yuv420p), never up.
        assert_eq!(video_ladder(641, 361), vec![(Video720, 360)]);
        assert_eq!(video_ladder(1919, 1079), vec![(Video720, 1078)]);
        assert!(video_ladder(100, 1).is_empty());
        for (w, h) in [
            (320, 240),
            (1919, 1079),
            (4096, 2160),
            (7680, 4320),
            (100, 3000),
        ] {
            let l = video_ladder(w, h);
            assert_eq!(l.len(), 1, "{w}x{h}");
            assert!(l[0].1 <= w.min(h), "upscaled {w}x{h}");
            assert_eq!(l[0].1 % 2, 0);
        }
        assert_eq!(Video720.key(), "video_720");
        assert_eq!(Rendition::from_key("glb_mobile"), Some(GlbMobile));
        // Old files keep their 2160 copy.
        assert_eq!(Rendition::from_key("video_2160"), Some(Video2160));
    }

    #[test]
    fn sprite_plan_caps_at_600() {
        let fps24 = Fps::new(24, 1).unwrap();
        let p = sprite_plan(240, fps24);
        assert_eq!((p.every_frames, p.count, p.tile_width), (24, 10, 160));
        assert_eq!((p.columns, p.rows), (10, 1));
        assert_eq!(p.sheets(), 1);

        let two_hours = 2 * 3600 * 24;
        let p = sprite_plan(two_hours, fps24);
        assert!(p.count <= 600, "{}", p.count);
        assert!(p.every_frames > 24);
        assert!(u64::from(p.every_frames) * u64::from(p.count) >= two_hours);
        assert_eq!((p.columns, p.rows), (10, 10));
        assert_eq!(p.sheets(), p.count.div_ceil(100));

        let p = sprite_plan(10 * 30, Fps::new(30000, 1001).unwrap());
        assert_eq!((p.every_frames, p.count), (30, 10));
        let p = sprite_plan(1, fps24);
        assert_eq!((p.count, p.columns, p.rows), (1, 1, 1));

        assert_eq!(poster_frame(240, fps24), 24);
        assert_eq!(poster_frame(10, fps24), 9);
        assert_eq!(poster_frame(1, fps24), 0);
        assert_eq!(poster_frame(0, fps24), 0);
        assert_eq!(poster_frame(1000, Fps::new(30000, 1001).unwrap()), 30);
    }

    #[test]
    fn image_outputs_table() {
        use Rendition::*;
        assert_eq!(
            image_outputs(6000, 4000),
            vec![(ImageThumb, 480), (ImageReview, 2560), (ImageFull, 4096)]
        );
        assert_eq!(
            image_outputs(3000, 4000),
            vec![(ImageThumb, 480), (ImageReview, 2560), (ImageFull, 4000)]
        );
        assert_eq!(
            image_outputs(2560, 1440),
            vec![(ImageThumb, 480), (ImageReview, 2560)]
        );
        assert_eq!(
            image_outputs(1920, 1080),
            vec![(ImageThumb, 480), (ImageReview, 1920)]
        );
        assert_eq!(
            image_outputs(300, 200),
            vec![(ImageThumb, 300), (ImageReview, 300)]
        );
        assert_eq!(MAX_EXR_PSD_PIXELS, 250_000_000);
    }

    fn shareable() -> VersionFacts {
        VersionFacts {
            kind: VersionKind::Review,
            milestone_kind: MilestoneKind::Review,
            ever_shared: false,
            shared_now: false,
            released: false,
            ever_released: false,
            withdrawn: false,
            deleted: false,
            items_total: 2,
            items_ready: 2,
            project_archived: false,
        }
    }

    fn releasable() -> VersionFacts {
        VersionFacts {
            kind: VersionKind::Final,
            milestone_kind: MilestoneKind::Delivery,
            ..shareable()
        }
    }

    #[test]
    fn version_rules_table() {
        let v = shareable();
        assert_eq!(can_share(&v), Ok(()));
        assert_eq!(
            can_share(&VersionFacts {
                project_archived: true,
                ..v
            }),
            Err("project_archived")
        );
        assert_eq!(can_share(&releasable()), Err("final_not_shareable"));
        assert_eq!(
            can_share(&VersionFacts {
                milestone_kind: MilestoneKind::Internal,
                ..v
            }),
            Err("internal_milestone")
        );
        assert_eq!(
            can_share(&VersionFacts {
                items_total: 0,
                items_ready: 0,
                ..v
            }),
            Err("empty_version")
        );
        assert_eq!(
            can_share(&VersionFacts {
                items_ready: 1,
                ..v
            }),
            Err("files_not_ready")
        );
        assert_eq!(
            can_share(&VersionFacts {
                ever_shared: true,
                shared_now: true,
                ..v
            }),
            Err("already_shared")
        );
        // Re-sharing after an unshare is allowed (client_number is kept).
        assert_eq!(
            can_share(&VersionFacts {
                ever_shared: true,
                ..v
            }),
            Ok(())
        );
        // Delivery milestones can hold review versions too.
        assert_eq!(
            can_share(&VersionFacts {
                milestone_kind: MilestoneKind::Delivery,
                ..v
            }),
            Ok(())
        );

        assert_eq!(can_unshare(&v), Err("not_shared"));
        assert_eq!(
            can_unshare(&VersionFacts {
                ever_shared: true,
                shared_now: true,
                ..v
            }),
            Ok(())
        );

        assert_eq!(can_edit_items(&v), Ok(()));
        assert_eq!(
            can_edit_items(&VersionFacts {
                ever_shared: true,
                ..v
            }),
            Err("version_frozen")
        );
        assert_eq!(
            can_edit_items(&VersionFacts {
                released: true,
                ever_released: true,
                ..releasable()
            }),
            Err("version_frozen")
        );
        assert_eq!(
            can_edit_items(&VersionFacts {
                project_archived: true,
                ..v
            }),
            Err("project_archived")
        );

        assert_eq!(can_delete(&v), Ok(()));
        assert_eq!(
            can_delete(&VersionFacts {
                ever_shared: true,
                ..v
            }),
            Err("version_shared")
        );
        assert_eq!(
            can_delete(&VersionFacts {
                released: true,
                ever_released: true,
                ..releasable()
            }),
            Err("version_shared")
        );
        assert_eq!(
            can_delete(&VersionFacts {
                project_archived: true,
                ..v
            }),
            Err("project_archived")
        );

        let f = releasable();
        assert_eq!(can_release(&f), Ok(()));
        assert_eq!(can_release(&v), Err("not_final"));
        assert_eq!(
            can_release(&VersionFacts {
                milestone_kind: MilestoneKind::Review,
                ..f
            }),
            Err("not_delivery_milestone")
        );
        assert_eq!(
            can_release(&VersionFacts {
                items_total: 0,
                items_ready: 0,
                ..f
            }),
            Err("empty_version")
        );
        assert_eq!(
            can_release(&VersionFacts {
                items_ready: 0,
                ..f
            }),
            Err("files_not_ready")
        );
        assert_eq!(
            can_release(&VersionFacts {
                released: true,
                ever_released: true,
                ..f
            }),
            Err("already_released")
        );
        assert_eq!(
            can_release(&VersionFacts {
                project_archived: true,
                ..f
            }),
            Err("project_archived")
        );

        // Released now: withdrawable, not releasable again.
        let released = VersionFacts {
            released: true,
            ever_released: true,
            ..f
        };
        assert_eq!(can_withdraw(&released), Ok(()));
        assert_eq!(can_release(&released), Err("already_released"));
        assert_eq!(can_edit_items(&released), Err("version_frozen"));
        assert_eq!(can_delete(&released), Err("version_shared"));
        // Withdrawal is allowed on archived projects, like unsharing (D11).
        assert_eq!(
            can_withdraw(&VersionFacts {
                project_archived: true,
                ..released
            }),
            Ok(())
        );

        // A withdrawn final: ever released, not released now. It stays frozen and
        // undeletable, can be released again, and cannot be withdrawn twice.
        let withdrawn = VersionFacts {
            released: false,
            ever_released: true,
            withdrawn: true,
            ..f
        };
        assert_eq!(can_edit_items(&withdrawn), Err("version_frozen"));
        assert_eq!(can_delete(&withdrawn), Err("version_shared"));
        assert_eq!(can_release(&withdrawn), Ok(()));
        assert_eq!(can_withdraw(&withdrawn), Err("not_released"));

        // A final never released.
        assert_eq!(can_withdraw(&f), Err("not_released"));
        // A review version.
        assert_eq!(can_withdraw(&v), Err("not_final"));
        assert_eq!(
            can_withdraw(&VersionFacts {
                ever_shared: true,
                shared_now: true,
                ..v
            }),
            Err("not_final")
        );
    }

    #[test]
    fn withdraw_reason_rules() {
        assert_eq!(MAX_WITHDRAW_REASON, 300);
        assert_eq!(
            validate_withdraw_reason(""),
            Err("withdraw_reason_required")
        );
        assert_eq!(
            validate_withdraw_reason(
                "  
 "
            ),
            Err("withdraw_reason_required")
        );
        assert_eq!(
            validate_withdraw_reason("  Wrong grade on shot 3.  "),
            Ok("Wrong grade on shot 3.".to_string())
        );
        let max = "é".repeat(300);
        assert_eq!(
            validate_withdraw_reason(&format!(" {max} ")),
            Ok(max.clone())
        );
        assert_eq!(
            validate_withdraw_reason(&format!("{max}x")),
            Err("withdraw_reason_too_long")
        );
        // Gate C-9: no control characters except newline (the client reads it verbatim).
        for bad in [
            "Wrong\u{202e}grade",
            "Wrong\u{0}grade",
            "Wrong\u{1b}[31mgrade",
        ] {
            assert_eq!(
                validate_withdraw_reason(bad),
                Err("withdraw_bad_characters"),
                "{bad:?}"
            );
        }
        assert_eq!(
            validate_withdraw_reason("Wrong grade.\nA new master follows."),
            Ok("Wrong grade.\nA new master follows.".to_string())
        );
    }

    #[test]
    fn watermark_rules() {
        assert!(watermark_on(true, WatermarkMode::Inherit));
        assert!(!watermark_on(true, WatermarkMode::Off));
        assert!(!watermark_on(false, WatermarkMode::Inherit));
        assert!(!watermark_on(false, WatermarkMode::Off));
    }

    #[test]
    fn job_policy_table() {
        use JobKind::*;
        let all = [
            ProcessVideo,
            ProcessImage,
            ProcessModel,
            ProcessFinal,
            ProcessBrief,
            RenderModelPoster,
            ExpireUploads,
            GcObjects,
        ];
        for k in all {
            assert_eq!(JobKind::from_key(k.key()), Some(k));
        }
        assert_eq!(ProcessVideo.key(), "process_video");
        assert_eq!(GcObjects.key(), "gc_objects");
        assert_eq!(JobKind::from_key("nope"), None);

        assert_eq!(ProcessVideo.pool(), Pool::Video);
        for k in &all[1..] {
            assert_eq!(k.pool(), Pool::General, "{k:?}");
        }
        let attempts: Vec<u32> = all.iter().map(|k| k.max_attempts()).collect();
        assert_eq!(attempts, vec![3, 4, 3, 5, 5, 3, 10, 10]);

        use FilePurpose as P;
        use MediaKind as M;
        assert_eq!(pipeline_job(P::Review, M::Video), Some(ProcessVideo));
        assert_eq!(pipeline_job(P::Review, M::Image), Some(ProcessImage));
        assert_eq!(pipeline_job(P::Review, M::Model), Some(ProcessModel));
        assert_eq!(pipeline_job(P::Review, M::Document), None);
        for m in [M::Video, M::Image, M::Model] {
            assert_eq!(pipeline_job(P::Final, m), Some(ProcessFinal));
        }
        for m in [M::Video, M::Image, M::Model, M::Document] {
            assert_eq!(pipeline_job(P::Brief, m), Some(ProcessBrief));
        }

        let bands = [30u64, 120, 600, 1800, 7200, 7200, 7200];
        for (i, base) in bands.iter().enumerate() {
            let attempt = i as u32 + 1;
            let lo = backoff(attempt, 0.0).as_secs_f64();
            let mid = backoff(attempt, 0.5).as_secs_f64();
            let hi = backoff(attempt, 1.0).as_secs_f64();
            let b = *base as f64;
            assert!((lo - b * 0.8).abs() < 1e-6, "attempt {attempt} lo {lo}");
            assert!((mid - b).abs() < 1e-6, "attempt {attempt} mid {mid}");
            assert!((hi - b * 1.2).abs() < 1e-6, "attempt {attempt} hi {hi}");
        }
        assert_eq!(backoff(0, 0.5), Duration::from_secs(30));
        assert_eq!(backoff(1, 7.0), backoff(1, 1.0));
        assert_eq!(backoff(1, f64::NAN), Duration::from_secs(30));

        for code in [
            "corrupt",
            "type_mismatch",
            "unsupported_codec",
            "image_too_large",
            "psd_no_composite",
            "model_invalid",
            "size_mismatch",
            "unsupported_frame_rate",
        ] {
            assert_eq!(failure_class(code), FailureClass::Permanent, "{code}");
        }
        for code in [
            "storage_unavailable",
            "processing_timeout",
            "tool_crashed",
            "",
        ] {
            assert_eq!(failure_class(code), FailureClass::Transient, "{code}");
        }
    }

    #[test]
    fn job_kind_comment_snapshot_policy() {
        // Plan 4 D30: one snapshot job per sent comment, on the general pool, four attempts,
        // with the usual failure classes.
        let k = JobKind::CommentSnapshot;
        assert_eq!(k.key(), "comment_snapshot");
        assert_eq!(JobKind::from_key("comment_snapshot"), Some(k));
        assert_eq!(k.pool(), Pool::General);
        assert_eq!(k.max_attempts(), 4);
        assert_eq!(
            failure_class("storage_unavailable"),
            FailureClass::Transient
        );
        assert_eq!(
            tool_timeout(k, SourceFormat::Mp4, 1_000_000_000, Some(60_000)),
            Duration::from_secs(10 * 60)
        );
    }

    #[test]
    fn tool_timeout_grows_with_duration() {
        use JobKind::*;
        let min = |m: u64| Duration::from_secs(m * 60);
        let gb = 1_000_000_000;
        // 15 min + 25 x duration (small-server S1).
        assert_eq!(
            tool_timeout(ProcessVideo, SourceFormat::Mov, gb, Some(60_000)),
            min(15) + Duration::from_secs(25 * 60)
        );
        let short = tool_timeout(ProcessVideo, SourceFormat::Mp4, gb, Some(10_000));
        let long = tool_timeout(ProcessVideo, SourceFormat::Mp4, gb, Some(600_000));
        assert!(short < long);
        assert_eq!(short, min(15) + Duration::from_secs(250));
        // Unknown duration: at least the hashing allowance.
        assert!(
            tool_timeout(ProcessVideo, SourceFormat::Mp4, 10 * GIB, None)
                >= tool_timeout(ProcessFinal, SourceFormat::Mp4, 10 * GIB, None)
        );
        // Images, EXR, PSD and GLB: an hour.
        for f in [
            SourceFormat::Jpeg,
            SourceFormat::Png,
            SourceFormat::Tiff,
            SourceFormat::Exr,
            SourceFormat::Psd,
        ] {
            assert_eq!(tool_timeout(ProcessImage, f, gb, None), min(60), "{f:?}");
        }
        assert_eq!(
            tool_timeout(ProcessModel, SourceFormat::Glb, gb, None),
            min(60)
        );
        // Hash: size / 20 MB/s + 5 min.
        assert_eq!(
            tool_timeout(ProcessFinal, SourceFormat::Mov, 20_000_000 * 60, None),
            min(6)
        );
        assert_eq!(
            tool_timeout(ProcessBrief, SourceFormat::Other, 1, None),
            min(5) + Duration::from_secs(1)
        );
    }

    #[test]
    fn decision_export_pdf_policy() {
        // Plan 8 H3 (D6): general pool, the first run and two retries, 3 minutes for the job.
        let k = JobKind::DecisionExportPdf;
        assert_eq!(JobKind::from_key("decision_export_pdf"), Some(k));
        assert_eq!(k.pool(), Pool::General);
        assert_eq!(k.max_attempts(), 3);
        assert_eq!(
            tool_timeout(k, SourceFormat::Other, 0, None),
            Duration::from_secs(8 * 60)
        );
    }

    fn is_uuid(s: &str) -> bool {
        s.len() == 36
            && s.chars().all(|c| matches!(c, '0'..='9' | 'a'..='f' | '-'))
            && Uuid::parse_str(s).is_ok()
    }

    #[test]
    fn keys_contain_no_user_text() {
        let nasty = [
            "../../etc/passwd",
            "a b.mov",
            "東京.exr",
            "x\ny",
            "%2e%2e/",
            "",
            ".",
            "..",
            "a/b\\c?d#e",
            "Résumé final.psd",
        ];
        for _ in 0..50 {
            let (s, p, f, r) = (
                StudioId::new(),
                ProjectId::new(),
                FileId::new(),
                RenditionId::new(),
            );
            let key = object_key_original(s, p, f);
            let parts: Vec<&str> = key.split('/').collect();
            assert_eq!(parts.len(), 7, "{key}");
            assert_eq!(
                (parts[0], parts[2], parts[4], parts[6]),
                ("s", "p", "f", "original")
            );
            assert!(
                is_uuid(parts[1]) && is_uuid(parts[3]) && is_uuid(parts[5]),
                "{key}"
            );
            assert_eq!(key, format!("s/{s}/p/{p}/f/{f}/original"));

            for name in nasty {
                let key = object_key_rendition(s, p, f, r, name);
                let parts: Vec<&str> = key.split('/').collect();
                assert_eq!(parts.len(), 9, "{key}");
                assert_eq!(
                    (parts[0], parts[2], parts[4], parts[6]),
                    ("s", "p", "f", "r")
                );
                assert!(
                    is_uuid(parts[1])
                        && is_uuid(parts[3])
                        && is_uuid(parts[5])
                        && is_uuid(parts[7])
                );
                let last = parts[8];
                assert!(!last.is_empty() && last != "." && last != "..", "{key}");
                assert!(
                    last.chars()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-')),
                    "{key}"
                );
            }
            assert!(object_key_rendition(s, p, f, r, "proxy_720.mp4").ends_with("/proxy_720.mp4"));
        }
    }

    #[test]
    fn download_name_sanitises() {
        let (ascii, utf8) = download_name("../a\nb", "mov");
        assert_eq!(ascii, "ab.mov");
        assert_eq!(utf8, "UTF-8''ab.mov");
        let (ascii, _) = download_name("../a\nb.mov", "");
        assert!(
            !ascii.contains('/') && !ascii.chars().any(char::is_control),
            "{ascii}"
        );

        let (ascii, _) = download_name("a/b\\c:d*e?f\"g<h>i|j\u{7f}k\tl", "exr");
        assert_eq!(ascii, "abcdefghijkl.exr");

        let (ascii, utf8) = download_name("Résumé 東京", "psd");
        assert!(ascii.is_ascii() && ascii.ends_with(".psd"), "{ascii}");
        assert!(!ascii.contains('%') && !ascii.contains('"'));
        assert_eq!(utf8, "UTF-8''R%C3%A9sum%C3%A9%20%E6%9D%B1%E4%BA%AC.psd");

        let (ascii, _) = download_name("100% done", "mp4");
        assert!(!ascii.contains('%'), "{ascii}");

        let long: String = "é".repeat(300);
        let (ascii, utf8) = download_name(&long, "mov");
        assert!(ascii.chars().count() <= 120 && ascii.ends_with(".mov"));
        let decoded_len =
            utf8.trim_start_matches("UTF-8''").matches("%C3%A9").count() + ".mov".len();
        assert!(decoded_len <= 120);

        let (ascii, utf8) = download_name("", "");
        assert_eq!(ascii, "download");
        assert_eq!(utf8, "UTF-8''download");
        let (ascii, _) = download_name("...", "glb");
        assert_eq!(ascii, "download.glb");
    }

    #[test]
    fn download_name_drops_bidi_and_invisible_controls() {
        // MEDIA-10: U+202E would make "gpj.exe" read as "exe.jpg" in a file manager.
        let (ascii, encoded) = download_name("report\u{202E}gpj", "mp4");
        assert_eq!(ascii, "reportgpj.mp4");
        assert!(!encoded.contains("%E2%80%AE"), "{encoded}");
        let (ascii, _) = download_name("a\u{200B}b\u{FEFF}c\u{2066}d\u{2029}e", "png");
        assert_eq!(ascii, "abcde.png");
        // Ordinary non-ASCII text stays.
        let (_, encoded) = download_name("Café", "mov");
        assert!(encoded.contains("Caf%C3%A9"));
    }

    #[test]
    fn sniff_knows_bigtiff_and_fragmented_mp4_and_names_foreign_files() {
        // MEDIA-1.
        assert_eq!(sniff(b"II+\0\x08\0\x08\0"), Some(SourceFormat::Tiff));
        assert_eq!(sniff(b"MM\0+\0\x08\0\0"), Some(SourceFormat::Tiff));
        let mut styp = vec![0, 0, 0, 0x18];
        styp.extend_from_slice(b"styp msdh\0\0\0\0");
        assert_eq!(sniff(&styp), Some(SourceFormat::Mp4));
        let mkv = [0x1A, 0x45, 0xDF, 0xA3, 0x9F, 0x42, 0x86, 0x81];
        assert_eq!(sniff(&mkv), None);
        assert_eq!(sniff_unsupported(&mkv), Some("mkv"));
        assert_eq!(sniff_unsupported(b"RIFF\0\0\0\0AVI LIST"), Some("avi"));
        assert_eq!(sniff_unsupported(b"RIFF\0\0\0\0WEBPVP8 "), Some("webp"));
        assert_eq!(sniff_unsupported(b"GIF89a\x01\0"), Some("gif"));
        assert_eq!(sniff_unsupported(&[0x13, 0x37, 0xC0, 0xDE]), None);
    }

    #[test]
    fn cut_off_and_trackless_files_are_the_files_fault() {
        assert_eq!(failure_class("incomplete_file"), FailureClass::Permanent);
        assert_eq!(failure_class("no_video_track"), FailureClass::Permanent);
    }

    #[test]
    fn small_videos_go_before_big_ones() {
        // MEDIA-4.
        assert!(
            job_priority(JobKind::ProcessVideo, 50_000_000)
                < job_priority(JobKind::ProcessVideo, 3_000_000_000)
        );
        assert!(
            job_priority(JobKind::ProcessVideo, 3_000_000_000)
                < job_priority(JobKind::ProcessVideo, 9_000_000_000)
        );
        assert_eq!(job_priority(JobKind::ProcessImage, 9_000_000_000), 100);
        assert_eq!(job_priority(JobKind::ProcessVideo, 500_000_000), 100);
    }

    #[test]
    fn the_general_pool_runs_quick_things_first() {
        // Small-server M6: one general worker, one job at a time. The comments people wait for
        // come first (snapshots, decision PDFs), then finals, then images, then 3D models.
        use JobKind::*;
        let p = |k| job_priority(k, 1_000_000);
        assert!(p(CommentSnapshot) < p(ProcessFinal));
        assert!(p(DecisionExportPdf) < p(ProcessFinal));
        assert!(p(ProcessFinal) < p(ProcessImage));
        assert!(p(ProcessImage) < p(ProcessModel));
        assert!(p(ProcessImage) < p(RenderModelPoster));
    }
}
