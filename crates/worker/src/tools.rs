//! Running media tools (ffmpeg, vips, oiiotool, gltf-transform, ktx) as child processes.
//!
//! Every tool runs in its own process group with a cleared environment (only `PATH`, `HOME` and
//! `OCIO` pass through, and `TMPDIR` is the tool's working directory, i.e. the job's scratch
//! directory), at nice 10, with a wall-clock timeout. On a timeout or cancellation the
//! whole process group is killed (Unix), so helper processes a tool spawned die with it, and
//! the child is killed again if the future is dropped. Only the tail of stderr is kept.

use std::ffi::OsString;
use std::path::PathBuf;
use std::process::Stdio;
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
