//! GLB pipeline (D17): validation, then Meshopt + KTX2 web and mobile models.
//!
//! 1. `gltf-validator` (the Khronos validator, wrapped in the worker image) checks the original.
//!    Any error fails the file permanently with `model_invalid`, and the first five messages go
//!    into the detail; warnings are kept in the probe for the studio. A file the validator cannot
//!    read as glTF at all (exit 2) is `model_invalid` as well.
//! 2. Each rendition is four `gltf-transform` steps, every one writing a new file in the job's
//!    directory:
//!    - `optimize` (dedup, flatten, join, weld, prune, ...) with `--compress false` and
//!      `--texture-compress false`: geometry compression and texture encoding come after, so the
//!      PNG/JPEG textures reach KTX-Software un-recompressed;
//!    - `uastc` for the high-quality slots, with `--resize` to the variant's texture size;
//!    - `etc1s` for every other texture (textures already in KTX2 are skipped), resized too;
//!    - `meshopt` last (`EXT_meshopt_compression`), so the geometry is compressed once, at the
//!      end.
//!
//!    `glb_web` keeps the full geometry (`--simplify false`), 2048 px textures, UASTC for
//!    baseColor, normal and emissive. `glb_mobile` is simplified (ratio 0.5, error 0.001), with
//!    1024 px textures and UASTC only for normal maps.
//! 3. `gltf-transform inspect --format csv` gives the statistics (triangles, textures, extensions)
//!    of the original and of both renditions; with the byte sizes they go into the probe and the
//!    renditions' `meta`.
//!
//! Before each rendition's `meshopt` step, `glb-clean` (deploy/worker-tools) rewrites the
//! stage in place without names, `extras`, XMP, generator or copyright (W-6): renditions reach
//! clients, and DCC tools put artist, client and job names there. A GLB larger than
//! [`MAX_MODEL_BYTES`] is `model_too_large` before any tool runs (W-10: the validator and
//! glTF-Transform hold the whole file in memory, and Node cannot read 2 GiB at once).

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use domain::media::{JobKind, Rendition, SourceFormat, tool_timeout};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use super::{JobCtx, Outcome, PipelineError, Probe, Produced};
use crate::tools::{self, STDERR_CAP, ToolError, ToolRun};

/// Content type of the GLB renditions.
pub const GLB_CONTENT_TYPE: &str = "model/gltf-binary";
/// Error messages kept in a `model_invalid` detail.
const ERRORS_REPORTED: usize = 5;
/// Validator warnings kept in the probe.
const WARNINGS_KEPT: usize = 20;
/// Upper bound for the parallel KTX encoders `gltf-transform` starts.
const MAX_KTX_JOBS: usize = 4;
/// Largest GLB the pipeline takes (W-10).
pub const MAX_MODEL_BYTES: u64 = 1024 * 1024 * 1024;
/// More triangles than this exhaust the optimiser's memory (an 11-million-triangle model was
/// killed on its first attempt after 25 minutes, MEDIA-8): refused up front, with the reason.
pub const MAX_MODEL_TRIANGLES: u64 = 6_000_000;

/// `model_too_large` when the validator counted more than [`MAX_MODEL_TRIANGLES`].
pub fn check_triangles(triangles: Option<u64>) -> Result<(), PipelineError> {
    match triangles {
        Some(n) if n > MAX_MODEL_TRIANGLES => Err(PipelineError::Permanent(
            "model_too_large",
            format!("the model has {n} triangles; at most {MAX_MODEL_TRIANGLES} can be prepared"),
        )),
        _ => Ok(()),
    }
}
/// The cleaning tool (deploy/worker-tools/glb-clean.mjs).
pub const CLEAN_PROGRAM: &str = "glb-clean";

/// `glb-clean <file>`: strips names, extras, XMP and the generator, in place.
pub fn clean_args(file: &Path) -> Vec<OsString> {
    vec![file.as_os_str().to_owned()]
}

/// One rendition's settings (D17).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Variant {
    pub kind: Rendition,
    /// The object name (and the scratch file name) of the result.
    pub name: &'static str,
    /// `None`: full geometry. `Some((ratio, error))`: meshoptimizer simplification.
    pub simplify: Option<(&'static str, &'static str)>,
    /// Largest texture edge, in pixels.
    pub texture_size: u32,
    /// Texture slots encoded as UASTC (a glob); the rest become ETC1S.
    pub uastc_slots: &'static str,
}

/// `glb_web`: full geometry, 2048 px textures, UASTC for the colour, normal and emissive slots.
pub const WEB: Variant = Variant {
    kind: Rendition::GlbWeb,
    name: "model_web.glb",
    simplify: None,
    texture_size: 2048,
    uastc_slots: "{baseColorTexture,normalTexture,emissiveTexture}",
};

/// `glb_mobile`: simplified, 1024 px textures, UASTC only for normal maps.
pub const MOBILE: Variant = Variant {
    kind: Rendition::GlbMobile,
    name: "model_mobile.glb",
    simplify: Some(("0.5", "0.001")),
    texture_size: 1024,
    uastc_slots: "normalTexture",
};

fn os(parts: &[&str]) -> Vec<OsString> {
    parts.iter().map(OsString::from).collect()
}

/// `gltf-validator <src>`: prints the JSON report on stdout.
pub fn validator_args(src: &Path) -> Vec<OsString> {
    vec![src.as_os_str().to_owned()]
}

/// `gltf-transform inspect <src> --format csv`.
pub fn inspect_args(src: &Path) -> Vec<OsString> {
    let mut a = os(&["inspect"]);
    a.push(src.as_os_str().to_owned());
    a.extend(os(&["--format", "csv"]));
    a
}

/// The `gltf-transform` invocations for `v`, in order: `src` -> intermediates in `dir` -> `out`.
pub fn optimize_args(
    v: &Variant,
    src: &Path,
    dir: &Path,
    out: &Path,
    jobs: usize,
) -> Vec<Vec<OsString>> {
    let stem = v.kind.key();
    let stage = |n: u32| dir.join(format!("{stem}_stage{n}.glb"));
    let (s1, s2, s3) = (stage(1), stage(2), stage(3));
    let size = v.texture_size.to_string();
    let jobs = jobs.max(1).to_string();
    let step = |cmd: &str, from: &Path, to: &Path, rest: &[&str]| {
        let mut a = os(&[cmd]);
        a.push(from.as_os_str().to_owned());
        a.push(to.as_os_str().to_owned());
        a.extend(os(rest));
        a
    };

    let mut optimize = vec![
        "--compress",
        "false",
        "--texture-compress",
        "false",
        "--texture-size",
        &size,
    ];
    match v.simplify {
        None => optimize.extend(["--simplify", "false"]),
        Some((ratio, error)) => optimize.extend([
            "--simplify",
            "true",
            "--simplify-ratio",
            ratio,
            "--simplify-error",
            error,
        ]),
    }
    vec![
        step("optimize", src, &s1, &optimize),
        step(
            "uastc",
            &s1,
            &s2,
            &["--slots", v.uastc_slots, "--resize", &size, "--jobs", &jobs],
        ),
        step("etc1s", &s2, &s3, &["--resize", &size, "--jobs", &jobs]),
        step("meshopt", &s3, out, &["--level", "high"]),
    ]
}

/// The `glb_web` steps (D17).
pub fn optimize_web_args(src: &Path, dir: &Path, out: &Path, jobs: usize) -> Vec<Vec<OsString>> {
    optimize_args(&WEB, src, dir, out, jobs)
}

/// The `glb_mobile` steps (D17).
pub fn optimize_mobile_args(src: &Path, dir: &Path, out: &Path, jobs: usize) -> Vec<Vec<OsString>> {
    optimize_args(&MOBILE, src, dir, out, jobs)
}

/// One validator message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidatorMessage {
    pub code: String,
    pub message: String,
    pub pointer: Option<String>,
}

impl ValidatorMessage {
    fn line(&self) -> String {
        match &self.pointer {
            Some(p) => format!("{} at {}: {}", self.code, p, self.message),
            None => format!("{}: {}", self.code, self.message),
        }
    }
}

/// An accepted validation report (no errors).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ModelReport {
    pub validator_version: Option<String>,
    pub generator: Option<String>,
    pub warnings: u64,
    pub infos: u64,
    /// The first warnings (at most 20).
    pub warning_messages: Vec<ValidatorMessage>,
    pub triangles: Option<u64>,
}

impl ModelReport {
    pub fn to_json(&self) -> Value {
        json!({
            "validator_version": self.validator_version,
            "generator": self.generator,
            "warnings": self.warnings,
            "infos": self.infos,
            "warning_messages": self.warning_messages.iter().map(|m| json!({
                "code": m.code, "message": m.message, "pointer": m.pointer,
            })).collect::<Vec<_>>(),
        })
    }
}

/// Read the validator's JSON report: errors -> `Permanent("model_invalid")` with the first five
/// messages; otherwise the warnings and a few facts for the studio.
pub fn parse_validator(json: &str) -> Result<ModelReport, PipelineError> {
    let v: Value = serde_json::from_str(json).map_err(|e| {
        PipelineError::Transient("tool_failed", format!("unreadable validator report: {e}"))
    })?;
    let issues = &v["issues"];
    let messages: Vec<(u64, ValidatorMessage)> = issues["messages"]
        .as_array()
        .map(|a| {
            a.iter()
                .map(|m| {
                    (
                        m["severity"].as_u64().unwrap_or(0),
                        ValidatorMessage {
                            code: m["code"].as_str().unwrap_or("UNKNOWN").to_string(),
                            message: m["message"].as_str().unwrap_or("").to_string(),
                            pointer: m["pointer"].as_str().map(str::to_string),
                        },
                    )
                })
                .collect()
        })
        .unwrap_or_default();
    let count = |key: &str, severity: u64| {
        issues[key]
            .as_u64()
            .unwrap_or_else(|| messages.iter().filter(|(s, _)| *s == severity).count() as u64)
    };
    let errors = count("numErrors", 0);
    if errors > 0 {
        let first: Vec<String> = messages
            .iter()
            .filter(|(s, _)| *s == 0)
            .take(ERRORS_REPORTED)
            .map(|(_, m)| m.line())
            .collect();
        let more = errors.saturating_sub(first.len() as u64);
        let mut detail = format!("{errors} validation error(s): {}", first.join("; "));
        if more > 0 {
            detail.push_str(&format!("; and {more} more"));
        }
        return Err(PipelineError::Permanent("model_invalid", detail));
    }
    Ok(ModelReport {
        validator_version: v["validatorVersion"].as_str().map(str::to_string),
        generator: v["info"]["generator"].as_str().map(str::to_string),
        warnings: count("numWarnings", 1),
        infos: count("numInfos", 2),
        warning_messages: messages
            .iter()
            .filter(|(s, _)| *s == 1)
            .take(WARNINGS_KEPT)
            .map(|(_, m)| m.clone())
            .collect(),
        triangles: v["info"]["totalTriangleCount"].as_u64(),
    })
}

/// A texture as `gltf-transform inspect` reports it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextureStat {
    pub name: String,
    pub slots: Vec<String>,
    pub mime_type: String,
    /// `UASTC`, `ETC1S` or empty for PNG/JPEG.
    pub compression: String,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub bytes: Option<u64>,
}

/// What `gltf-transform inspect` says about a model.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ModelStats {
    pub extensions_used: Vec<String>,
    /// Triangles over all meshes (`glPrimitives` of the `TRIANGLES` primitives).
    pub triangles: u64,
    pub vertices: u64,
    pub textures: Vec<TextureStat>,
}

impl ModelStats {
    pub fn max_texture_edge(&self) -> u32 {
        self.textures
            .iter()
            .map(|t| t.width.unwrap_or(0).max(t.height.unwrap_or(0)))
            .max()
            .unwrap_or(0)
    }

    pub fn to_json(&self, bytes: u64) -> Value {
        json!({
            "triangles": self.triangles,
            "vertices": self.vertices,
            "bytes": bytes,
            "texture_count": self.textures.len(),
            "max_texture_edge": self.max_texture_edge(),
            "extensions_used": self.extensions_used,
            "textures": self.textures.iter().map(|t| json!({
                "slots": t.slots,
                "mime_type": t.mime_type,
                "compression": t.compression,
                "width": t.width,
                "height": t.height,
                "bytes": t.bytes,
            })).collect::<Vec<_>>(),
        })
    }
}

/// Split one CSV line (double-quoted fields may hold commas; `""` is a quote).
fn csv_fields(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match (c, quoted) {
            ('"', true) if chars.peek() == Some(&'"') => {
                cur.push('"');
                chars.next();
            }
            ('"', _) => quoted = !quoted,
            (',', false) => out.push(std::mem::take(&mut cur)),
            _ => cur.push(c),
        }
    }
    out.push(cur);
    out
}

fn list(field: &str) -> Vec<String> {
    field
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

/// Read `gltf-transform inspect --format csv`: sections named by an upper-case title line, each
/// a header row and data rows.
pub fn parse_inspect(text: &str) -> Result<ModelStats, PipelineError> {
    let mut stats = ModelStats::default();
    let mut section = String::new();
    let mut header: Option<Vec<String>> = None;
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('─') {
            continue;
        }
        if !line.contains(',')
            && line
                .chars()
                .all(|c| c.is_ascii_uppercase() || c.is_ascii_whitespace())
        {
            section = line.to_string();
            header = None;
            continue;
        }
        let fields = csv_fields(line);
        let Some(h) = &header else {
            header = Some(fields);
            continue;
        };
        let get = |name: &str| {
            h.iter()
                .position(|c| c == name)
                .and_then(|i| fields.get(i))
                .map(String::as_str)
                .unwrap_or("")
        };
        let num = |name: &str| get(name).trim().parse::<f64>().ok().map(|n| n as u64);
        match section.as_str() {
            "OVERVIEW" if get("key") == "extensionsUsed" => {
                stats.extensions_used = list(get("value"));
            }
            "MESHES" => {
                let instances = num("instances").unwrap_or(1).max(1);
                if get("mode") == "TRIANGLES" {
                    stats.triangles += num("glPrimitives").unwrap_or(0) * instances;
                }
                stats.vertices += num("vertices").unwrap_or(0);
            }
            "TEXTURES" => {
                let (width, height) = get("resolution")
                    .split_once('x')
                    .map(|(w, h)| (w.trim().parse().ok(), h.trim().parse().ok()))
                    .unwrap_or((None, None));
                stats.textures.push(TextureStat {
                    name: get("name").to_string(),
                    slots: list(get("slots")),
                    mime_type: get("mimeType").to_string(),
                    compression: get("compression").to_string(),
                    width,
                    height,
                    bytes: num("size"),
                });
            }
            _ => {}
        }
    }
    if !text.contains("MESHES") {
        return Err(PipelineError::Transient(
            "tool_failed",
            "gltf-transform inspect printed no mesh table".into(),
        ));
    }
    Ok(stats)
}

/// Parallel KTX encoders: `TOOL_THREADS` (the CPUs this container may use), at most four.
fn ktx_jobs() -> usize {
    usize::try_from(tools::threads())
        .unwrap_or(1)
        .clamp(1, MAX_KTX_JOBS)
}

/// The wall clock shared by every tool of one job (GLB: 20 min in all).
struct Deadline(Instant);

impl Deadline {
    fn remaining(&self) -> Result<Duration, PipelineError> {
        self.0
            .checked_duration_since(Instant::now())
            .filter(|d| !d.is_zero())
            .ok_or_else(|| {
                PipelineError::Transient("processing_timeout", "model tools ran out of time".into())
            })
    }
}

async fn tool(
    program: &'static str,
    args: Vec<OsString>,
    dir: &Path,
    deadline: &Deadline,
    cancel: &CancellationToken,
) -> Result<tools::ToolOutput, ToolError> {
    let timeout = deadline.remaining().unwrap_or(Duration::ZERO);
    tools::run(
        ToolRun {
            program,
            args,
            cwd: dir.to_path_buf(),
            timeout,
            stderr_cap: STDERR_CAP,
        },
        cancel,
    )
    .await
}

/// A tool failure that is not about the model's content.
fn tool_error(step: &str, e: ToolError) -> PipelineError {
    match e {
        ToolError::Timeout { program, .. } => PipelineError::Transient(
            "processing_timeout",
            format!("{program} ({step}) timed out"),
        ),
        ToolError::Cancelled { .. } => PipelineError::Transient("cancelled", String::new()),
        ToolError::Spawn { program, message } => PipelineError::Transient(
            "tool_failed",
            format!("{program} ({step}) could not start: {message}"),
        ),
        ToolError::NonZero {
            program,
            code,
            stderr_tail,
        } if tools::resources_exhausted(&stderr_tail) => PipelineError::Transient(
            "tool_resources",
            format!(
                "{program} ({step}) could not get threads ({code:?}): {}",
                tail(&stderr_tail)
            ),
        ),
        // Out of memory (killed by the kernel, or Node's heap limit): the model is too heavy,
        // and a retry runs out the same way (MEDIA-8).
        ToolError::NonZero {
            program,
            code,
            stderr_tail,
        } if code.is_none() || tools::out_of_memory(&stderr_tail) => PipelineError::Permanent(
            "model_too_large",
            format!(
                "{program} ({step}) ran out of memory ({code:?}): {}",
                tail(&stderr_tail)
            ),
        ),
        ToolError::NonZero {
            program,
            code,
            stderr_tail,
        } => PipelineError::Transient(
            "tool_failed",
            format!(
                "{program} ({step}) exited with {code:?}: {}",
                tail(&stderr_tail)
            ),
        ),
    }
}

/// The last few hundred characters of a tool's stderr, on one line.
fn tail(s: &str) -> String {
    let s = s.trim();
    let start = s.char_indices().rev().nth(399).map(|(i, _)| i).unwrap_or(0);
    s[start..].replace('\n', " | ")
}

/// Validate `src`: `model_invalid` on errors or when the validator cannot read it as glTF.
async fn validate(
    src: &Path,
    dir: &Path,
    deadline: &Deadline,
    cancel: &CancellationToken,
) -> Result<ModelReport, PipelineError> {
    deadline.remaining()?;
    match tool("gltf-validator", validator_args(src), dir, deadline, cancel).await {
        Ok(out) => parse_validator(&String::from_utf8_lossy(&out.stdout)),
        // The wrapper's "cannot read this as glTF" (or usage) exit.
        Err(ToolError::NonZero {
            code: Some(2),
            stderr_tail,
            ..
        }) => Err(PipelineError::Permanent(
            "model_invalid",
            format!("not a readable glTF file: {}", tail(&stderr_tail)),
        )),
        Err(e) => Err(tool_error("validate", e)),
    }
}

async fn inspect(
    file: &Path,
    dir: &Path,
    deadline: &Deadline,
    cancel: &CancellationToken,
) -> Result<ModelStats, PipelineError> {
    deadline.remaining()?;
    let out = tool("gltf-transform", inspect_args(file), dir, deadline, cancel)
        .await
        .map_err(|e| tool_error("inspect", e))?;
    parse_inspect(&String::from_utf8_lossy(&out.stdout))
}

async fn file_size(path: &Path) -> Result<u64, PipelineError> {
    tokio::fs::metadata(path)
        .await
        .map(|m| m.len())
        .map_err(|e| PipelineError::Transient("scratch_io", format!("{}: {e}", path.display())))
}

/// Build one rendition; intermediates are removed as soon as the next step has read them.
async fn build(
    v: &Variant,
    src: &Path,
    dir: &Path,
    deadline: &Deadline,
    cancel: &CancellationToken,
) -> Result<(PathBuf, ModelStats, u64), PipelineError> {
    let out = dir.join(v.name);
    for args in optimize_args(v, src, dir, &out, ktx_jobs()) {
        deadline.remaining()?;
        let step = args
            .first()
            .map(|a| a.to_string_lossy().into_owned())
            .unwrap_or_default();
        let input = args.get(1).map(PathBuf::from);
        if step == "meshopt"
            && let Some(stage) = &input
        {
            // The last stage before compression: names and metadata go (W-6).
            deadline.remaining()?;
            tool(CLEAN_PROGRAM, clean_args(stage), dir, deadline, cancel)
                .await
                .map_err(|e| tool_error(&format!("{} clean", v.kind.key()), e))?;
        }
        tool("gltf-transform", args, dir, deadline, cancel)
            .await
            .map_err(|e| tool_error(&format!("{} {step}", v.kind.key()), e))?;
        // The previous stage is read; free its scratch space (never the original).
        if let Some(p) = input.filter(|p| p != src) {
            let _ = tokio::fs::remove_file(p).await;
        }
    }
    let stats = inspect(&out, dir, deadline, cancel).await?;
    let bytes = file_size(&out).await?;
    Ok((out, stats, bytes))
}

/// Validate and optimise the GLB at `src`, writing the renditions into `dir`.
pub async fn process(
    src: &Path,
    dir: &Path,
    cancel: &CancellationToken,
) -> Result<Outcome, PipelineError> {
    let limit = tool_timeout(JobKind::ProcessModel, SourceFormat::Glb, 0, None, 0);
    let deadline = Deadline(Instant::now() + limit);
    let bytes = file_size(src).await?;
    if bytes > MAX_MODEL_BYTES {
        return Err(PipelineError::Permanent(
            "model_too_large",
            format!("the GLB has {bytes} bytes; at most {MAX_MODEL_BYTES} can be prepared"),
        ));
    }

    let report = validate(src, dir, &deadline, cancel).await?;
    check_triangles(report.triangles)?;
    let source = inspect(src, dir, &deadline, cancel).await?;
    let source_bytes = file_size(src).await?;

    let mut renditions = Vec::with_capacity(2);
    let mut outputs = serde_json::Map::new();
    for v in [WEB, MOBILE] {
        let (local, stats, bytes) = build(&v, src, dir, &deadline, cancel).await?;
        let mut meta = stats.to_json(bytes);
        if let Some(m) = meta.as_object_mut() {
            m.insert("source_bytes".into(), json!(source_bytes));
            m.insert("source_triangles".into(), json!(source.triangles));
        }
        outputs.insert(v.kind.key().to_string(), meta.clone());
        renditions.push(Produced {
            kind: v.kind,
            local,
            content_type: GLB_CONTENT_TYPE,
            width: None,
            height: None,
            meta,
        });
    }

    let probe = Probe {
        raw: json!({
            "model": {
                "validator": report.to_json(),
                "source": source.to_json(source_bytes),
                "renditions": outputs,
            }
        }),
        ..Probe::default()
    };
    Ok(Outcome { probe, renditions })
}

pub async fn run(ctx: &JobCtx<'_>) -> Result<Outcome, PipelineError> {
    process(&ctx.dir.source(), ctx.dir.path(), &ctx.cancel).await
}
