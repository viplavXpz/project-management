//! Running media tools (ffmpeg, vips, oiiotool, gltf-transform, ktx) as child processes.
//!
//! Every tool runs in its own process group with a cleared environment (only `PATH`, `HOME` and
//! `OCIO` pass through, and `TMPDIR` is the tool's working directory, i.e. the job's scratch
//! directory), at nice 10, with a wall-clock timeout. On a timeout or cancellation the
//! whole process group is killed (Unix), so helper processes a tool spawned die with it, and
//! the child is killed again if the future is dropped. Only the tail of stderr is kept.
//!
//! Thread limits (W-8, O-9): [`threads`] (`TOOL_THREADS`, else the CPUs this process may use)
//! is passed to ffmpeg (`-threads`), oiiotool (`--threads`) and the KTX encoders (`--jobs`) by
//! their pipelines, and to libvips and OpenMP through `VIPS_CONCURRENCY` and `OMP_NUM_THREADS`
//! here, so a container's `cpus` limit is not oversubscribed by thread pools sized to the
//! host. A tool that could not get a thread or process (`EAGAIN`, the pids limit) failed for
//! lack of resources, not because of the file ([`resources_exhausted`]): that is transient.

use std::ffi::OsString;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::OnceLock;
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::process::Command;
use tokio_util::sync::CancellationToken;

/// The default stderr tail kept for error reports.
pub const STDERR_CAP: usize = 64 * 1024;
/// Most stdout bytes kept (ffprobe JSON and the like); the rest is drained and dropped.
pub const STDOUT_CAP: usize = 32 * 1024 * 1024;
/// Environment variables a tool may see.
const PASS_ENV: &[&str] = &["PATH", "HOME", "OCIO"];

static THREADS: OnceLock<u32> = OnceLock::new();

/// Set the thread count for every tool (from `Config::tool_threads`); the first call wins.
pub fn configure_threads(n: u32) {
    let _ = THREADS.set(n.clamp(1, 256));
}

/// Threads per tool: the configured count, else `TOOL_THREADS`, else the CPUs available.
pub fn threads() -> u32 {
    *THREADS.get_or_init(|| {
        std::env::var("TOOL_THREADS")
            .ok()
            .and_then(|v| v.trim().parse::<u64>().ok())
            .map(|n| u32::try_from(n.clamp(1, 256)).unwrap_or(1))
            .unwrap_or_else(|| {
                std::thread::available_parallelism()
                    .map(|n| u32::try_from(n.get()).unwrap_or(1))
                    .unwrap_or(1)
            })
    })
}

/// Whether a tool's error output says it ran out of threads, processes or memory to map
/// (`EAGAIN`): a resource limit of the container, so worth retrying.
pub fn resources_exhausted(stderr: &str) -> bool {
    stderr.contains("Resource temporarily unavailable")
        || stderr.contains("pthread_create")
        || stderr.contains("EAGAIN")
}

/// Whether a tool's error output says the input ends too early (a cut-off upload or copy, MEDIA-2):
/// ffmpeg's `moov atom not found`, libvips' `premature end`, libpng and libtiff read errors.
pub fn input_truncated(stderr: &str) -> bool {
    let s = stderr.to_ascii_lowercase();
    [
        "moov atom not found",
        "partial file",
        "premature end",
        "unexpected end of file",
        "unexpected eof",
        "truncated",
        "not enough image data",
        "end of file",
        "end of stream",
        "failed to read scanline",
        "failed to read tile",
        "read error",
    ]
    .iter()
    .any(|m| s.contains(m))
}

/// Whether a tool that still succeeded reported damaged picture data (MEDIA-3): libvips warns
/// `error in tile`, `premature end of JPEG image` and `pngload: invalid scanline filter`, ffmpeg's decoders report errors while
/// decoding, missing references or invalid data.
pub fn decode_damage(stderr: &str) -> bool {
    let s = stderr.to_ascii_lowercase();
    input_truncated(&s)
        || [
            "error in tile",
            "error while decoding",
            "invalid data found",
            "corrupt",
            "concealing",
            "invalid nal",
            "missing reference picture",
            "non-existing pps",
            "decode_slice_header error",
            "no frame!",
            // libpng (through libvips): the pixel stream is damaged. Metadata warnings (iCCP,
            // tEXt, bKGD, gAMA, tIME, sBIT ...) are not listed on purpose: the picture is fine.
            "invalid scanline filter",
            "stream too short",
            // zlib inside PNG and TIFF.
            "incorrect data check",
            "incorrect header check",
            "invalid distance",
            "invalid block type",
            "invalid stored block",
            "invalid code lengths",
            "invalid literal",
            "invalid bit length",
            // libtiff.
            "decoding error",
            "not yet in table",
            "buffer overrun",
        ]
        .iter()
        .any(|m| s.contains(m))
}

/// Whether a tool's error output says it ran out of memory.
pub fn out_of_memory(stderr: &str) -> bool {
    stderr.contains("bad_alloc")
        || stderr.contains("Out of memory")
        || stderr.contains("out of memory")
        || stderr.contains("Cannot allocate memory")
}

/// This container's memory limit: `WORKER_MEMORY_BYTES`, else the cgroup's (v2, then v1).
/// `None` when there is no limit.
pub fn memory_limit() -> Option<u64> {
    if let Some(n) = std::env::var("WORKER_MEMORY_BYTES")
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .filter(|n| *n > 0)
    {
        return Some(n);
    }
    for path in [
        "/sys/fs/cgroup/memory.max",
        "/sys/fs/cgroup/memory/memory.limit_in_bytes",
    ] {
        if let Ok(text) = std::fs::read_to_string(path) {
            // "max" (v2) or a huge number (v1) means unlimited.
            if let Ok(n) = text.trim().parse::<u64>()
                && n < (1 << 60)
            {
                return Some(n);
            }
            return None;
        }
    }
    None
}

/// One tool invocation.
#[derive(Debug, Clone)]
pub struct ToolRun {
    pub program: &'static str,
    pub args: Vec<OsString>,
    pub cwd: PathBuf,
    pub timeout: Duration,
    /// Bytes of stderr kept (the end of it).
    pub stderr_cap: usize,
}

#[derive(Debug, Clone)]
pub struct ToolOutput {
    pub stdout: Vec<u8>,
    pub stderr_tail: String,
}

#[derive(Debug, Clone, thiserror::Error)]
pub enum ToolError {
    #[error("{program} could not be started: {message}")]
    Spawn {
        program: &'static str,
        message: String,
    },
    #[error("{program} timed out")]
    Timeout {
        program: &'static str,
        stderr_tail: String,
    },
    #[error("{program} exited with {code:?}")]
    NonZero {
        program: &'static str,
        code: Option<i32>,
        stderr_tail: String,
    },
    #[error("{program} was cancelled")]
    Cancelled { program: &'static str },
}

/// Run `t` to completion, or until its timeout or `cancel` fires.
pub async fn run(t: ToolRun, cancel: &CancellationToken) -> Result<ToolOutput, ToolError> {
    let program = t.program;
    let mut cmd = Command::new(program);
    cmd.args(&t.args)
        .current_dir(&t.cwd)
        .env_clear()
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    for key in PASS_ENV {
        if let Some(v) = std::env::var_os(key) {
            cmd.env(key, v);
        }
    }
    // Temporary files go to the job's directory on the scratch volume, never to the small
    // /tmp of the read-only container.
    cmd.env("TMPDIR", &t.cwd);
    let n = threads().to_string();
    cmd.env("VIPS_CONCURRENCY", &n);
    cmd.env("OMP_NUM_THREADS", &n);

    #[cfg(unix)]
    unix::prepare(&mut cmd);

    let mut child = cmd.spawn().map_err(|e| ToolError::Spawn {
        program,
        message: e.to_string(),
    })?;
    let pid = child.id();
    // Kills the whole group if this future is dropped before the tool ends (kill_on_drop
    // only reaches the direct child).
    let mut guard = GroupGuard { pid, armed: true };
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let out_task = tokio::spawn(read_capped(stdout, STDOUT_CAP, false));
    let err_task = tokio::spawn(read_capped(stderr, t.stderr_cap.max(1), true));

    enum End {
        Exited(std::io::Result<std::process::ExitStatus>),
        Timeout,
        Cancelled,
    }
    let end = tokio::select! {
        status = child.wait() => End::Exited(status),
        _ = tokio::time::sleep(t.timeout) => End::Timeout,
        _ = cancel.cancelled() => End::Cancelled,
    };
    if !matches!(end, End::Exited(_)) {
        // Before the child is reaped, so the group id cannot have been reused yet.
        kill_group(pid);
        let _ = child.start_kill();
        let _ = child.wait().await;
    }
    guard.armed = false;
    // The pipes close once every process of the group is gone; do not wait forever anyway.
    let stdout = join_capped(out_task).await;
    let stderr_tail = String::from_utf8_lossy(&join_capped(err_task).await).into_owned();

    match end {
        End::Timeout => Err(ToolError::Timeout {
            program,
            stderr_tail,
        }),
        End::Cancelled => Err(ToolError::Cancelled { program }),
        End::Exited(Err(e)) => Err(ToolError::Spawn {
            program,
            message: e.to_string(),
        }),
        End::Exited(Ok(status)) if status.success() => Ok(ToolOutput {
            stdout,
            stderr_tail,
        }),
        End::Exited(Ok(status)) => Err(ToolError::NonZero {
            program,
            code: status.code(),
            stderr_tail,
        }),
    }
}

struct GroupGuard {
    pid: Option<u32>,
    armed: bool,
}

impl Drop for GroupGuard {
    fn drop(&mut self) {
        if self.armed {
            kill_group(self.pid);
        }
    }
}

async fn join_capped(task: tokio::task::JoinHandle<Vec<u8>>) -> Vec<u8> {
    match tokio::time::timeout(Duration::from_secs(2), task).await {
        Ok(Ok(bytes)) => bytes,
        _ => Vec::new(),
    }
}

/// Read `r` to its end, keeping at most `cap` bytes: the first ones, or the last ones when
/// `keep_tail`.
async fn read_capped<R: AsyncRead + Unpin>(r: Option<R>, cap: usize, keep_tail: bool) -> Vec<u8> {
    let Some(mut r) = r else {
        return Vec::new();
    };
    let mut kept = Vec::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        match r.read(&mut buf).await {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                kept.extend_from_slice(&buf[..n]);
                if kept.len() > cap {
                    if keep_tail {
                        let cut = kept.len() - cap;
                        kept.drain(..cut);
                    } else {
                        kept.truncate(cap);
                    }
                }
            }
        }
    }
    kept
}

#[cfg(unix)]
fn kill_group(pid: Option<u32>) {
    if let Some(pid) = pid.and_then(|p| i32::try_from(p).ok()) {
        unix::kill_group(pid);
    }
}

#[cfg(not(unix))]
fn kill_group(_pid: Option<u32>) {}

#[cfg(unix)]
mod unix {
    use tokio::process::Command;

    pub(super) fn prepare(cmd: &mut Command) {
        // Its own process group (pgid = its pid), so the group can be killed as a whole.
        cmd.process_group(0);
        // SAFETY: the closure runs in the forked child before exec and only calls `nice`,
        // which is async-signal-safe; it touches no memory of the parent.
        unsafe {
            cmd.pre_exec(|| {
                libc::nice(10);
                Ok(())
            });
        }
    }

    pub(super) fn kill_group(pgid: i32) {
        if pgid <= 1 {
            return;
        }
        // SAFETY: plain syscall with a negative pid (a process group); no memory is shared.
        unsafe {
            libc::kill(-pgid, libc::SIGKILL);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn real_tool_messages_are_told_apart() {
        // MEDIA-2: what ffprobe says about an MP4 with no index, and libvips about cut stills.
        assert!(input_truncated(
            "[mov,mp4,m4a,3gp,3g2,mj2 @ 0x5] moov atom not found\n/fx/t.mp4: Invalid data found when processing input"
        ));
        assert!(input_truncated(
            "(vips:34): VIPS-WARNING **: VipsJpeg: premature end of JPEG image"
        ));
        // FIN-B: what libvips says about a cut-off PNG (seen through the real worker image).
        assert!(input_truncated("pngload: end of stream"));
        assert!(!input_truncated("Unknown encoder 'libx265'"));
        // MEDIA-3: warnings of a run that still succeeded.
        assert!(decode_damage(
            "(vips:27): VIPS-WARNING **: 03:58:57.914: error in tile 0 x 0"
        ));
        assert!(decode_damage(
            "[h264 @ 0x1] error while decoding MB 10 20, bytestream -5"
        ));
        assert!(!decode_damage(""));
        assert!(!decode_damage(
            "deprecated pixel format used, make sure you did set range correctly"
        ));
    }

    /// Retest MEDIA-3: what libvips, libpng, zlib, libtiff and libjpeg really print (seen in the
    /// worker tool image, vips 8.16.1) for a file whose pixel data is damaged but which still
    /// decodes, and the warnings about metadata that must stay unflagged.
    #[test]
    fn decode_damage_knows_the_warnings_of_damaged_pixels() {
        for damaged in [
            // PNG with bytes overwritten mid-file, or its IDAT stream cut short.
            "(vips:89): VIPS-WARNING **: 10:11:32.232: pngload: invalid scanline filter",
            "(vips:145): VIPS-WARNING **: 10:11:32.550: pngload: IDAT stream too short",
            "(vips:131): VIPS-WARNING **: 10:11:32.470: pngload: end of stream",
            "pngload: IDAT: incorrect data check",
            "pngload: IDAT: invalid distance too far back",
            "pngload: IDAT: invalid block type",
            // TIFF.
            "ZIPDecode: Decoding error at scanline 128",
            "LZWDecode: Corrupted LZW table at scanline 12",
            "source input: Using code not yet in table",
            "(vips:237): VIPS-WARNING **: Discarding 113 bytes to avoid buffer overrun",
            "(vips:195): VIPS-WARNING **: error in tile 0 x 128",
            // JPEG.
            "(vips:159): VIPS-WARNING **: VipsJpeg: Corrupt JPEG data: premature end of data segment",
        ] {
            assert!(decode_damage(damaged), "{damaged}");
        }
        for harmless in [
            "pngload: iCCP: known incorrect sRGB profile",
            "pngload: iCCP: profile 'x': 'RGB ': RGB color space not permitted on grayscale PNG",
            "pngload: tEXt: invalid keyword",
            "pngload: bKGD: invalid index",
            "pngload: gAMA: invalid",
            "pngload: tIME: invalid time",
            "pngload: sBIT: invalid",
            "pngload: Interlace handling should be turned on when using png_read_image",
            "TIFFReadDirectory: Warning, Unknown field with tag 33550 (0x830e) encountered.",
            "TIFFFieldWithTag: unknown tag 700",
            "exif: ignoring bad tag 0x9000",
            "VipsJpeg: Unsupported marker type 0xfe",
            "(vips:1): VIPS-WARNING **: profile mismatch, assuming sRGB",
        ] {
            assert!(!decode_damage(harmless), "{harmless}");
        }
    }
}
