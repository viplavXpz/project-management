//! The 3D render client (Plan 4 Slice C, D30): model posters and pin snapshots.
//!
//! The renderer is a separate container (`deploy/render.Dockerfile`: pinned
//! `chrome-headless-shell` with SwiftShader, running the same viewer core the browser runs). It
//! has no published ports, is on the internal network only, and reads nothing but the shared
//! scratch volume: the worker puts the GLB under its own job directory and sends the **path**,
//! never a URL, so the renderer cannot be asked to fetch anything.
//!
//! `POST {RENDER_URL}/render` takes [`request_json`] and answers the image bytes.
//! `RENDER_URL` defaults to `http://render:8090`. Every failure here is transient: a down
//! renderer is retried, and after the kind's attempts the job goes to the dead letter (Plan 3's
//! admin replay) and the lists show the icon. A render never fails the file it is made for.
//!
//! The HTTP exchange is a few lines over a TCP socket (`Connection: close`, `Content-Length`
//! bodies): the worker has no HTTP client crate and Plan 4 adds none.
//!
//! Fix S-1 (the review gate): the render service mounts only the render scratch volume
//! (`RENDER_SCRATCH_DIR`, `/render-scratch` in compose), never the workers' scratch with the
//! video originals; the worker copies the GLB there into a directory of the job's own
//! ([`RenderDir`]). Every request carries the shared secret `RENDER_SECRET` in
//! `X-Render-Token`; the service refuses a request without it.

use std::path::{Path, PathBuf};
use std::time::Duration;

use db::worker_side::CommentForSnapshot;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

use super::snapshot::{SNAPSHOT_HEIGHT, SNAPSHOT_WIDTH};
use super::{PipelineError, RenderCtx, Rendered};

/// The render service's own limit per request is 180 s (one slow CPU); this leaves room to
/// connect and read.
pub const RENDER_TIMEOUT: Duration = Duration::from_secs(195);
/// The poster's size: 16:9, client-visible under the watermark.
pub const POSTER_WIDTH: u32 = 960;
pub const POSTER_HEIGHT: u32 = 540;
/// The largest image the worker will accept back.
const MAX_IMAGE_BYTES: usize = 32 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Png,
    Jpeg,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ViewReq {
    pub eye: [f64; 3],
    pub target: [f64; 3],
    pub fov: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LookReq {
    /// `shaded` | `clay` | `wireframe`.
    pub mode: String,
    /// `studio` | `softbox` | `daylight`.
    pub lighting: String,
    pub exposure: f64,
}

/// The badge of a pin snapshot: drawn on the model at the pin's point.
#[derive(Debug, Clone, PartialEq)]
pub struct PinReq {
    /// The comment's number, when known (the worker may not read it: the badge is then a dot).
    pub number: Option<i32>,
    pub mesh_path: String,
    pub local_point: [f64; 3],
    pub target: [f64; 3],
}

#[derive(Debug, Clone, PartialEq)]
pub struct RenderRequest {
    /// A path under the shared scratch volume.
    pub glb_path: String,
    pub width: u32,
    pub height: u32,
    pub format: Format,
    /// The camera; the viewer's default framing when absent (the poster).
    pub view: Option<ViewReq>,
    pub look: Option<LookReq>,
    pub pin: Option<PinReq>,
}

/// The JSON the render service takes; absent parts are left out.
pub fn request_json(r: &RenderRequest) -> Value {
    let mut v = json!({
        "glb_path": r.glb_path,
        "width": r.width,
        "height": r.height,
        "format": match r.format { Format::Png => "png", Format::Jpeg => "jpeg" },
    });
    let o = v.as_object_mut().expect("an object");
    if let Some(view) = &r.view {
        o.insert(
            "view".into(),
            json!({ "eye": view.eye, "target": view.target, "fov": view.fov }),
        );
    }
    if let Some(look) = &r.look {
        o.insert(
            "look".into(),
            json!({ "mode": look.mode, "lighting": look.lighting, "exposure": look.exposure }),
        );
    }
    if let Some(pin) = &r.pin {
        o.insert(
            "pin".into(),
            json!({
                "number": pin.number, "mesh_path": pin.mesh_path,
                "local_point": pin.local_point, "target": pin.target,
            }),
        );
    }
    v
}

/// Where the render service listens (`RENDER_URL`).
pub fn render_url() -> String {
    std::env::var("RENDER_URL")
        .ok()
        .filter(|u| !u.trim().is_empty())
        .unwrap_or_else(|| "http://render:8090".to_string())
}

/// The shared secret of the render service (`RENDER_SECRET`; empty when unset, which the
/// service refuses).
pub fn render_secret() -> String {
    std::env::var("RENDER_SECRET").unwrap_or_default()
}

/// The render scratch directory (`RENDER_SCRATCH_DIR`): the only directory the render service
/// can read. Unset (host tests, a worker without a renderer): the job's own scratch directory.
pub fn render_scratch_dir() -> Option<PathBuf> {
    std::env::var_os("RENDER_SCRATCH_DIR")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

/// A job's directory under the render scratch root, removed (with what it holds) when dropped.
#[derive(Debug)]
pub struct RenderDir {
    path: PathBuf,
}

impl RenderDir {
    /// `{root}/{job}`, created now (a leftover of an earlier run of the job is emptied).
    pub fn create(root: &Path, job: uuid::Uuid) -> std::io::Result<RenderDir> {
        let path = root.join(job.to_string());
        if path.exists() {
            std::fs::remove_dir_all(&path)?;
        }
        std::fs::create_dir_all(&path)?;
        Ok(RenderDir { path })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Where the model the renderer reads is copied.
    pub fn glb(&self) -> PathBuf {
        self.path.join("model.glb")
    }
}

impl Drop for RenderDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

/// Where a job copies the GLB the renderer reads: its own directory in the render scratch (kept
/// alive by the returned guard until the render is done), or, without `RENDER_SCRATCH_DIR`, its
/// job directory.
pub fn glb_target(ctx: &RenderCtx<'_>) -> Result<(PathBuf, Option<RenderDir>), PipelineError> {
    match render_scratch_dir() {
        Some(root) => {
            let dir = RenderDir::create(&root, ctx.job.id.as_uuid())
                .map_err(|e| PipelineError::Transient("scratch_io", e.to_string()))?;
            Ok((dir.glb(), Some(dir)))
        }
        None => Ok((ctx.dir.path().join("model.glb"), None)),
    }
}

fn down(detail: impl Into<String>) -> PipelineError {
    PipelineError::Transient("renderer_down", detail.into())
}

fn failed(detail: impl Into<String>) -> PipelineError {
    PipelineError::Transient("render_failed", detail.into())
}

/// `host:port` of an `http://host:port[/]` URL.
fn host_port(url: &str) -> Result<String, PipelineError> {
    let rest = url
        .strip_prefix("http://")
        .ok_or_else(|| failed(format!("RENDER_URL must be http://host:port, got {url:?}")))?;
    let authority = rest.split('/').next().unwrap_or(rest);
    if authority.is_empty() {
        return Err(failed("RENDER_URL has no host"));
    }
    Ok(if authority.contains(':') {
        authority.to_string()
    } else {
        format!("{authority}:80")
    })
}

/// POST `body` to `{url}/render` and return the response body (the image) of a `200`.
/// Unreachable, silent or disconnected: `renderer_down`. Any other answer: `render_failed`.
pub async fn post_render(
    url: &str,
    body: &Value,
    timeout: Duration,
    secret: &str,
) -> Result<Vec<u8>, PipelineError> {
    post_to(url, "/render", body, timeout, secret, MAX_IMAGE_BYTES).await
}

/// POST `body` to `{url}{path}` of the render service (with the shared secret) and return the
/// response body of a `200`, at most `max_bytes`. Plan 8 H3 uses it for `/pdf`. Failures as
/// [`post_render`].
pub async fn post_to(
    url: &str,
    path: &str,
    body: &Value,
    timeout: Duration,
    secret: &str,
    max_bytes: usize,
) -> Result<Vec<u8>, PipelineError> {
    let addr = host_port(url)?;
    let payload = body.to_string();
    if secret.contains(['\r', '\n']) {
        return Err(failed("RENDER_SECRET must be one line"));
    }
    let exchange = async {
        let mut sock = TcpStream::connect(&addr)
            .await
            .map_err(|e| down(format!("{addr}: {e}")))?;
        let head = format!(
            "POST {path} HTTP/1.1\r\nHost: {addr}\r\nContent-Type: application/json\r\n\
             X-Render-Token: {secret}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            payload.len()
        );
        sock.write_all(head.as_bytes())
            .await
            .map_err(|e| down(e.to_string()))?;
        sock.write_all(payload.as_bytes())
            .await
            .map_err(|e| down(e.to_string()))?;
        let mut raw = Vec::new();
        let mut chunk = [0u8; 64 * 1024];
        loop {
            let n = sock
                .read(&mut chunk)
                .await
                .map_err(|e| down(e.to_string()))?;
            if n == 0 {
                break;
            }
            raw.extend_from_slice(&chunk[..n]);
            if raw.len() > max_bytes + 8192 {
                return Err(failed(format!(
                    "the renderer sent more than {} MiB",
                    max_bytes / (1024 * 1024)
                )));
            }
        }
        Ok::<_, PipelineError>(raw)
    };
    let raw = tokio::time::timeout(timeout, exchange)
        .await
        .map_err(|_| down(format!("no answer from {addr} in {} s", timeout.as_secs())))??;
    let split = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or_else(|| down("the renderer hung up before answering"))?;
    let head = String::from_utf8_lossy(&raw[..split]);
    let status: u16 = head
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| failed("the renderer's answer has no status"))?;
    let data = raw[split + 4..].to_vec();
    if status != 200 {
        let text = String::from_utf8_lossy(&data);
        let text: String = text.chars().take(300).collect();
        return Err(failed(format!("the renderer answered {status}: {text}")));
    }
    if data.is_empty() {
        return Err(failed("the renderer sent no image"));
    }
    Ok(data)
}

/// Render `req` through the service and keep the image under `out`.
async fn render_to(
    ctx: &RenderCtx<'_>,
    req: &RenderRequest,
    out: &Path,
) -> Result<(), PipelineError> {
    let url = render_url();
    let body = request_json(req);
    let secret = render_secret();
    let image = tokio::select! {
        r = post_render(&url, &body, RENDER_TIMEOUT, &secret) => r?,
        _ = ctx.cancel.cancelled() => {
            return Err(PipelineError::Transient("cancelled", String::new()));
        }
    };
    tokio::fs::write(out, image)
        .await
        .map_err(|e| PipelineError::Transient("scratch_io", e.to_string()))
}

fn pin_f64(v: &Value, key: &str) -> Option<[f64; 3]> {
    let a = v.get(key)?.as_array()?;
    if a.len() != 3 {
        return None;
    }
    Some([a[0].as_f64()?, a[1].as_f64()?, a[2].as_f64()?])
}

/// The request a pin snapshot is rendered with: the pin's camera, the look it was placed under
/// and its badge with the comment's `number` (fix C-8). `None` for a pin whose stored fields
/// cannot be read (never for a validated one).
pub fn pin_request(glb_path: &Path, pin: &Value, number: Option<i32>) -> Option<RenderRequest> {
    let look = LookReq {
        mode: pin.get("render_mode")?.as_str()?.to_string(),
        lighting: pin.get("lighting")?.as_str()?.to_string(),
        exposure: pin.get("exposure")?.as_f64()?,
    };
    Some(RenderRequest {
        glb_path: glb_path.to_string_lossy().into_owned(),
        width: SNAPSHOT_WIDTH,
        height: SNAPSHOT_HEIGHT,
        format: Format::Jpeg,
        view: Some(ViewReq {
            eye: pin_f64(pin, "eye")?,
            target: pin_f64(pin, "target")?,
            fov: pin.get("fov")?.as_f64()?,
        }),
        look: Some(look),
        pin: Some(PinReq {
            number,
            mesh_path: pin.get("mesh_path")?.as_str()?.to_string(),
            local_point: pin_f64(pin, "local_point")?,
            target: pin_f64(pin, "target")?,
        }),
    })
}

/// The poster of a model: the viewer's default framing, shaded, studio lighting, 960x540 PNG.
pub async fn run_poster(ctx: &RenderCtx<'_>, glb_local: &Path) -> Result<Rendered, PipelineError> {
    let req = RenderRequest {
        glb_path: glb_local.to_string_lossy().into_owned(),
        width: POSTER_WIDTH,
        height: POSTER_HEIGHT,
        format: Format::Png,
        view: None,
        look: None,
        pin: None,
    };
    let out = ctx.dir.path().join("poster.png");
    render_to(ctx, &req, &out).await?;
    Ok(Rendered {
        local: out,
        content_type: "image/png",
        width: POSTER_WIDTH,
        height: POSTER_HEIGHT,
    })
}

/// The 3D snapshot of a pin comment, from the pin's own camera and look.
pub async fn pin_snapshot(
    ctx: &RenderCtx<'_>,
    c: &CommentForSnapshot,
    glb_local: &Path,
) -> Result<Rendered, PipelineError> {
    let out = ctx.dir.path().join("snapshot.jpg");
    let req = match c
        .pin
        .as_ref()
        .and_then(|p| pin_request(glb_local, p, c.number))
    {
        Some(r) => r,
        // A comment on the model without a pin: the model as the poster shows it.
        None => RenderRequest {
            glb_path: glb_local.to_string_lossy().into_owned(),
            width: SNAPSHOT_WIDTH,
            height: SNAPSHOT_HEIGHT,
            format: Format::Jpeg,
            view: None,
            look: None,
            pin: None,
        },
    };
    render_to(ctx, &req, &out).await?;
    Ok(Rendered {
        local: out,
        content_type: "image/jpeg",
        width: SNAPSHOT_WIDTH,
        height: SNAPSHOT_HEIGHT,
    })
}
