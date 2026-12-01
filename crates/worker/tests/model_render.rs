//! Plan 4 Slice C: the 3D render client (posters and pin snapshots). The host tests check the
//! request the render service gets and how failures are classified, against a stub service; the
//! tests behind `media-tools` run in the worker image against the real render service (set
//! `RENDER_URL`, e.g. `http://render:8090`; they are skipped when it is not set).

use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use worker::pipelines::PipelineError;
use worker::pipelines::model_render::{
    Format, LookReq, PinReq, RenderRequest, ViewReq, pin_request, post_render, request_json,
};

fn request() -> RenderRequest {
    RenderRequest {
        glb_path: "/scratch/general/job1/model_web.glb".into(),
        width: 960,
        height: 540,
        format: Format::Png,
        view: None,
        look: None,
        pin: None,
    }
}

#[test]
fn poster_request_has_only_the_model_and_the_size() {
    let v = request_json(&request());
    assert_eq!(
        v,
        json!({
            "glb_path": "/scratch/general/job1/model_web.glb",
            "width": 960, "height": 540, "format": "png"
        })
    );
}

#[test]
fn pin_request_carries_the_camera_the_look_and_the_badge() {
    let mut r = request();
    r.width = 480;
    r.height = 270;
    r.format = Format::Jpeg;
    r.view = Some(ViewReq {
        eye: [0.0, 1.0, 3.0],
        target: [0.0, 0.0, 0.0],
        fov: 40.0,
    });
    r.look = Some(LookReq {
        mode: "clay".into(),
        lighting: "softbox".into(),
        exposure: 1.5,
    });
    r.pin = Some(PinReq {
        number: Some(12),
        mesh_path: "Bottle/Cap".into(),
        local_point: [0.1, 0.2, 0.3],
        target: [0.0, 0.0, 0.0],
    });
    let v = request_json(&r);
    assert_eq!(v["format"], "jpeg");
    assert_eq!(v["view"]["eye"], json!([0.0, 1.0, 3.0]));
    assert_eq!(v["view"]["fov"], 40.0);
    assert_eq!(v["look"]["lighting"], "softbox");
    assert_eq!(v["pin"]["number"], 12);
    assert_eq!(v["pin"]["mesh_path"], "Bottle/Cap");
}

/// Fix S-1: the GLB the renderer reads lives in the render scratch directory (the only one the
/// render service mounts), in a directory of the job's own that is removed when it is done.
#[test]
fn glbs_for_the_renderer_go_to_the_render_scratch_only() {
    let root = tempfile::tempdir().unwrap();
    let job = uuid::Uuid::now_v7();
    let path;
    {
        let dir = worker::pipelines::model_render::RenderDir::create(root.path(), job).unwrap();
        path = dir.glb();
        assert!(path.starts_with(root.path()), "{path:?}");
        assert!(path.parent().unwrap().is_dir());
        assert_eq!(path.file_name().unwrap(), "model.glb");
    }
    assert!(
        !path.parent().unwrap().exists(),
        "the job's render directory is removed"
    );
}

/// Fix C-8: a pin snapshot's badge carries the comment's number.
#[test]
fn pin_snapshot_badge_has_the_comment_number() {
    let pin = json!({
        "rendition_id": "00000000-0000-0000-0000-000000000001", "mesh_path": "Bottle/Cap",
        "face_index": 12, "local_point": [0.1, 0.2, 0.3], "normal": [0.0, 1.0, 0.0],
        "eye": [0.0, 1.0, 3.0], "target": [0.0, 0.0, 0.0], "fov": 40.0,
        "render_mode": "shaded", "lighting": "studio", "exposure": 1.0, "approximate": false
    });
    let r = pin_request(
        std::path::Path::new("/render-scratch/j/model.glb"),
        &pin,
        Some(7),
    )
    .unwrap();
    assert_eq!(request_json(&r)["pin"]["number"], 7);
}

/// A one-shot stub of the render service: answers the first request with `status` and `body`
/// and sends the request it read to the channel.
async fn stub(status: u16, body: Vec<u8>) -> (String, tokio::sync::oneshot::Receiver<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let (tx, rx) = tokio::sync::oneshot::channel();
    tokio::spawn(async move {
        let (mut sock, _) = listener.accept().await.unwrap();
        let mut seen = Vec::new();
        let mut buf = [0u8; 4096];
        loop {
            let n = sock.read(&mut buf).await.unwrap();
            seen.extend_from_slice(&buf[..n]);
            let text = String::from_utf8_lossy(&seen).to_string();
            if let Some(i) = text.find("\r\n\r\n") {
                let len: usize = text[..i]
                    .lines()
                    .find_map(|l| {
                        l.to_ascii_lowercase()
                            .strip_prefix("content-length:")
                            .map(|v| v.trim().parse().unwrap())
                    })
                    .unwrap_or(0);
                if seen.len() >= i + 4 + len {
                    break;
                }
            }
            if n == 0 {
                break;
            }
        }
        let _ = tx.send(String::from_utf8_lossy(&seen).to_string());
        let head = format!(
            "HTTP/1.1 {status} X\r\nContent-Type: image/png\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        );
        sock.write_all(head.as_bytes()).await.unwrap();
        sock.write_all(&body).await.unwrap();
        sock.shutdown().await.ok();
    });
    (format!("http://{addr}"), rx)
}

#[tokio::test]
async fn render_posts_json_and_returns_the_image() {
    let (url, seen) = stub(200, vec![0x89, b'P', b'N', b'G', 1, 2, 3]).await;
    let got = post_render(
        &url,
        &request_json(&request()),
        Duration::from_secs(5),
        "s3cret-token",
    )
    .await
    .unwrap();
    assert_eq!(got, vec![0x89, b'P', b'N', b'G', 1, 2, 3]);
    let req = seen.await.unwrap();
    assert!(req.starts_with("POST /render HTTP/1.1\r\n"), "{req}");
    // Fix S-1: the shared secret rides on every request.
    assert!(
        req.contains("\r\nX-Render-Token: s3cret-token\r\n"),
        "{req}"
    );
    let body: Value = serde_json::from_str(req.split("\r\n\r\n").nth(1).unwrap()).unwrap();
    assert_eq!(body["glb_path"], "/scratch/general/job1/model_web.glb");
}

#[tokio::test]
async fn renderer_down_is_transient() {
    // Nothing listens on this port.
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    drop(l);
    let err = post_render(
        &format!("http://{addr}"),
        &json!({}),
        Duration::from_secs(2),
        "t",
    )
    .await
    .unwrap_err();
    assert_eq!(err.code(), "renderer_down");
    assert!(
        !err.is_permanent(),
        "a down renderer is retried, never permanent"
    );
}

#[tokio::test]
async fn a_failing_render_is_transient_and_never_fails_the_file() {
    for status in [500u16, 422, 503] {
        let (url, _seen) = stub(status, b"boom".to_vec()).await;
        let err = post_render(&url, &json!({}), Duration::from_secs(5), "t")
            .await
            .unwrap_err();
        assert!(
            matches!(err, PipelineError::Transient(..)),
            "{status}: {err:?}"
        );
        assert_eq!(err.code(), "render_failed");
    }
}

#[tokio::test]
async fn a_silent_renderer_times_out_as_transient() {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    tokio::spawn(async move {
        let (_sock, _) = l.accept().await.unwrap();
        tokio::time::sleep(Duration::from_secs(5)).await;
    });
    let err = post_render(
        &format!("http://{addr}"),
        &json!({}),
        Duration::from_millis(200),
        "t",
    )
    .await
    .unwrap_err();
    assert_eq!(err.code(), "renderer_down");
}

#[test]
fn the_render_url_defaults_to_the_internal_service() {
    // `RENDER_URL` unset: the compose service name, on the internal network only.
    if std::env::var_os("RENDER_URL").is_none() {
        assert_eq!(
            worker::pipelines::model_render::render_url(),
            "http://render:8090"
        );
    }
}

#[cfg(feature = "media-tools")]
mod service {
    //! Against the real render service (headless Chromium, SwiftShader).
    use super::*;
    use std::path::Path;

    fn glb() -> std::path::PathBuf {
        // The fixture is copied into the render scratch volume (the only one the service sees), as the worker does.
        let src =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../web/tests/fixtures/media/model.glb");
        let dir = std::env::var("RENDER_SCRATCH_DIR").unwrap_or_else(|_| "/render-scratch".into());
        let dir = Path::new(&dir).join("render-tests");
        std::fs::create_dir_all(&dir).unwrap();
        let to = dir.join("model.glb");
        std::fs::copy(src, &to).unwrap();
        to
    }

    fn secret() -> String {
        std::env::var("RENDER_SECRET").unwrap_or_default()
    }

    fn url() -> Option<String> {
        std::env::var("RENDER_URL").ok()
    }

    /// Mean and variance of the grey levels of a decoded image.
    fn stats(bytes: &[u8]) -> (f64, f64) {
        let img = image_stats::decode(bytes);
        let n = img.len() as f64;
        let mean = img.iter().map(|v| f64::from(*v)).sum::<f64>() / n;
        let var = img
            .iter()
            .map(|v| (f64::from(*v) - mean).powi(2))
            .sum::<f64>()
            / n;
        (mean, var)
    }

    #[tokio::test]
    async fn poster_is_non_blank_and_deterministic() {
        let Some(url) = url() else { return };
        let mut r = request();
        r.glb_path = glb().to_string_lossy().into_owned();
        let a = post_render(&url, &request_json(&r), Duration::from_secs(90), &secret())
            .await
            .unwrap();
        let b = post_render(&url, &request_json(&r), Duration::from_secs(90), &secret())
            .await
            .unwrap();
        assert_eq!(a, b, "two renders of the same model are byte-identical");
        let (_, var) = stats(&a);
        assert!(
            var > 50.0,
            "the poster is not a blank frame (variance {var})"
        );
    }

    #[tokio::test]
    async fn pin_snapshot_uses_pin_camera() {
        let Some(url) = url() else { return };
        let mut poster = request();
        poster.glb_path = glb().to_string_lossy().into_owned();
        let default = post_render(
            &url,
            &request_json(&poster),
            Duration::from_secs(90),
            &secret(),
        )
        .await
        .unwrap();
        let mut pinned = poster.clone();
        pinned.view = Some(ViewReq {
            eye: [2.0, 0.2, 0.5],
            target: [0.0, 0.0, 0.0],
            fov: 30.0,
        });
        pinned.pin = Some(PinReq {
            number: Some(7),
            mesh_path: String::new(),
            local_point: [0.0, 0.0, 0.0],
            target: [0.0, 0.0, 0.0],
        });
        let shot = post_render(
            &url,
            &request_json(&pinned),
            Duration::from_secs(90),
            &secret(),
        )
        .await
        .unwrap();
        assert_ne!(default, shot, "the pin's camera, not the default framing");
    }
}

#[cfg(feature = "media-tools")]
mod image_stats {
    /// Grey levels of a PNG or JPEG, decoded with `vips` through a temporary file.
    pub fn decode(bytes: &[u8]) -> Vec<u8> {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("in.img");
        std::fs::write(&src, bytes).unwrap();
        let out = dir.path().join("out.pgm");
        let status = std::process::Command::new("vips")
            .args([
                "colourspace",
                src.to_str().unwrap(),
                out.to_str().unwrap(),
                "b-w",
            ])
            .status()
            .unwrap();
        assert!(status.success());
        let data = std::fs::read(&out).unwrap();
        // A binary PGM: "P5\nW H\n255\n" then the pixels.
        let mut newlines = 0;
        let mut at = 0;
        while newlines < 3 {
            if data[at] == b'\n' {
                newlines += 1;
            }
            at += 1;
        }
        data[at..].to_vec()
    }
}
