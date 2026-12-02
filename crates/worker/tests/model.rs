//! The GLB pipeline (D17). Host tests check the argument builders and parsers; the tests behind
//! `media-tools` run the real tools inside the worker image on the fixtures from
//! `scripts/make-test-glb.mjs` (`web/tests/fixtures/media/model*.glb`).

use std::ffi::OsString;
use std::path::Path;

use worker::pipelines::PipelineError;
use worker::pipelines::model::{
    MOBILE, WEB, optimize_mobile_args, optimize_web_args, parse_inspect, parse_validator,
    validator_args,
};

fn strs(args: &[OsString]) -> Vec<String> {
    args.iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect()
}

/// The value after `flag` in `args`.
fn after<'a>(args: &'a [String], flag: &str) -> Option<&'a str> {
    args.iter()
        .position(|a| a == flag)
        .and_then(|i| args.get(i + 1))
        .map(String::as_str)
}

fn steps(all: Vec<Vec<OsString>>) -> Vec<Vec<String>> {
    all.iter().map(|s| strs(s)).collect()
}

#[test]
fn web_args_disable_simplify_and_use_uastc_for_colour_slots() {
    let s = steps(optimize_web_args(
        Path::new("/j/source"),
        Path::new("/j"),
        Path::new("/j/model_web.glb"),
        3,
    ));
    let cmds: Vec<&str> = s.iter().map(|a| a[0].as_str()).collect();
    assert_eq!(cmds, ["optimize", "uastc", "etc1s", "meshopt"]);
    // Each step reads the previous one's output; the first reads the original, the last
    // writes the rendition.
    assert_eq!(s[0][1], "/j/source");
    for w in s.windows(2) {
        assert_eq!(w[0][2], w[1][1], "{w:?}");
    }
    assert_eq!(s[3][2], "/j/model_web.glb");

    let opt = &s[0];
    assert_eq!(after(opt, "--simplify"), Some("false"));
    assert_eq!(
        after(opt, "--compress"),
        Some("false"),
        "meshopt comes last"
    );
    assert_eq!(after(opt, "--texture-compress"), Some("false"));
    assert_eq!(after(opt, "--texture-size"), Some("2048"));
    assert!(!opt.iter().any(|a| a == "--simplify-ratio"));

    let uastc = &s[1];
    let slots = after(uastc, "--slots").unwrap();
    for slot in ["baseColorTexture", "normalTexture", "emissiveTexture"] {
        assert!(slots.contains(slot), "{slot} in {slots}");
    }
    assert!(!slots.contains("metallicRoughness") && !slots.contains("occlusion"));
    assert_eq!(after(uastc, "--resize"), Some("2048"));
    assert_eq!(after(uastc, "--jobs"), Some("3"));

    let etc1s = &s[2];
    assert_eq!(after(etc1s, "--slots"), None, "every remaining texture");
    assert_eq!(after(etc1s, "--resize"), Some("2048"));
    assert_eq!(WEB.name, "model_web.glb");
}

#[test]
fn mobile_args_simplify() {
    let s = steps(optimize_mobile_args(
        Path::new("/j/source"),
        Path::new("/j"),
        Path::new("/j/model_mobile.glb"),
        0,
    ));
    let opt = &s[0];
    assert_eq!(after(opt, "--simplify"), Some("true"));
    assert_eq!(after(opt, "--simplify-ratio"), Some("0.5"));
    assert_eq!(after(opt, "--simplify-error"), Some("0.001"));
    assert_eq!(after(opt, "--texture-size"), Some("1024"));
    assert_eq!(after(&s[1], "--slots"), Some("normalTexture"));
    assert_eq!(after(&s[1], "--resize"), Some("1024"));
    assert_eq!(after(&s[1], "--jobs"), Some("1"), "at least one encoder");
    assert_eq!(after(&s[2], "--resize"), Some("1024"));
    assert_eq!(s[3][2], "/j/model_mobile.glb");
    // The two renditions never share scratch files.
    let web = steps(optimize_web_args(
        Path::new("/j/source"),
        Path::new("/j"),
        Path::new("/j/model_web.glb"),
        1,
    ));
    for (m, w) in s.iter().zip(&web).skip(1) {
        assert_ne!(m[1], w[1]);
    }
    assert_eq!(MOBILE.name, "model_mobile.glb");
    assert_eq!(strs(&validator_args(Path::new("/j/source"))), ["/j/source"]);
}

fn validator_json(errors: usize, warnings: usize) -> String {
    let mut messages = Vec::new();
    for i in 0..errors {
        messages.push(serde_json::json!({
            "code": format!("ERROR_{i}"), "message": format!("error number {i}"),
            "severity": 0, "pointer": format!("/accessors/{i}"),
        }));
    }
    for i in 0..warnings {
        messages.push(serde_json::json!({
            "code": format!("WARN_{i}"), "message": format!("warning {i}"), "severity": 1,
        }));
    }
    messages.push(
        serde_json::json!({"code": "IMAGE_NPOT_DIMENSIONS", "message": "npot", "severity": 2}),
    );
    serde_json::json!({
        "mimeType": "model/gltf-binary",
        "validatorVersion": "2.0.0-dev.3.10",
        "issues": {
            "numErrors": errors, "numWarnings": warnings, "numInfos": 1, "numHints": 0,
            "messages": messages, "truncated": false,
        },
        "info": { "generator": "Blender", "totalTriangleCount": 12800 },
    })
    .to_string()
}

#[test]
fn parse_validator_errors() {
    let err = parse_validator(&validator_json(7, 2)).unwrap_err();
    let PipelineError::Permanent(code, detail) = &err else {
        panic!("{err:?}")
    };
    assert_eq!(*code, "model_invalid");
    for i in 0..5 {
        assert!(detail.contains(&format!("ERROR_{i}")), "{detail}");
    }
    assert!(!detail.contains("ERROR_5"), "only the first five: {detail}");
    assert!(detail.contains("/accessors/0"), "{detail}");
    assert!(detail.contains("2 more"), "{detail}");
    assert!(!detail.contains("WARN_"), "{detail}");

    // Warnings are kept, not fatal.
    let ok = parse_validator(&validator_json(0, 3)).unwrap();
    assert_eq!(ok.warnings, 3);
    assert_eq!(ok.warning_messages.len(), 3);
    assert_eq!(ok.warning_messages[0].code, "WARN_0");
    assert_eq!(ok.infos, 1);
    assert_eq!(ok.generator.as_deref(), Some("Blender"));
    assert_eq!(ok.triangles, Some(12800));

    // A report that is not JSON is the tool's fault, not the model's.
    assert!(matches!(
        parse_validator("Segmentation fault"),
        Err(PipelineError::Transient("tool_failed", _))
    ));
}

const INSPECT_CSV: &str = "
 OVERVIEW
 ────────────────────────────────────────────
key,value
version,2.0
generator,glTF-Transform v4.5.1
extensionsUsed,\"EXT_meshopt_compression, KHR_mesh_quantization, KHR_texture_basisu\"

 MESHES
 ────────────────────────────────────────────
#,name,mode,meshPrimitives,glPrimitives,vertices,indices,attributes,instances,size
0,grid,TRIANGLES,1,6400,3282,u16,\"NORMAL:i8_norm, POSITION:i16_norm\",1,81066
1,rope,LINES,1,50,51,u16,POSITION:f32,1,612
2,bolt,TRIANGLES,1,100,60,u16,POSITION:f32,4,900

 TEXTURES
 ────────────────────────────────────────────
#,name,uri,slots,instances,mimeType,compression,resolution,size,gpuSize
0,base,,baseColorTexture,1,image/ktx2,ETC1S,1024x1024,25646,699050.5
1,normal,,normalTexture,1,image/ktx2,UASTC,1024x512,4580,1398128

 ANIMATIONS
 ────────────────────────────────────────────
No animations found.
";

#[test]
fn parse_inspect_reads_meshes_textures_and_extensions() {
    let s = parse_inspect(INSPECT_CSV).unwrap();
    assert_eq!(
        s.extensions_used,
        [
            "EXT_meshopt_compression",
            "KHR_mesh_quantization",
            "KHR_texture_basisu"
        ]
    );
    assert_eq!(s.triangles, 6400 + 4 * 100, "lines are not triangles");
    assert_eq!(s.textures.len(), 2);
    assert_eq!(s.textures[1].slots, ["normalTexture"]);
    assert_eq!(s.textures[1].compression, "UASTC");
    assert_eq!(
        (s.textures[1].width, s.textures[1].height),
        (Some(1024), Some(512))
    );
    assert_eq!(s.max_texture_edge(), 1024);
    assert!(matches!(
        parse_inspect("something else entirely"),
        Err(PipelineError::Transient("tool_failed", _))
    ));
}

/// Tests that run the real tools (worker image only).
#[cfg(feature = "media-tools")]
mod tools {
    use std::path::PathBuf;

    use tokio_util::sync::CancellationToken;
    use worker::pipelines::model::{ModelStats, process};
    use worker::pipelines::{Outcome, PipelineError};

    use super::*;

    fn fixture(name: &str) -> PathBuf {
        tools_fixture(name)
    }

    async fn run(name: &str) -> (tempfile::TempDir, Result<Outcome, PipelineError>) {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("source");
        std::fs::copy(fixture(name), &src).unwrap();
        let out = process(&src, dir.path(), &CancellationToken::new()).await;
        (dir, out)
    }

    /// The renditions' statistics, straight from `gltf-transform inspect`.
    async fn inspect(path: &Path) -> ModelStats {
        let out = worker::tools::run(
            worker::tools::ToolRun {
                program: "gltf-transform",
                args: vec![
                    "inspect".into(),
                    path.as_os_str().to_owned(),
                    "--format".into(),
                    "csv".into(),
                ],
                cwd: path.parent().unwrap().to_path_buf(),
                timeout: std::time::Duration::from_secs(120),
                stderr_cap: 4096,
            },
            &CancellationToken::new(),
        )
        .await
        .unwrap();
        parse_inspect(&String::from_utf8_lossy(&out.stdout)).unwrap()
    }

    fn compression_of(s: &ModelStats, slot: &str) -> String {
        s.textures
            .iter()
            .find(|t| t.slots.iter().any(|x| x == slot))
            .map(|t| t.compression.clone())
            .unwrap_or_else(|| panic!("no {slot} texture in {s:?}"))
    }

    fn rendition(o: &Outcome, kind: domain::media::Rendition) -> &worker::pipelines::Produced {
        o.renditions
            .iter()
            .find(|r| r.kind == kind)
            .expect("rendition")
    }

    #[tokio::test]
    async fn glb_web_is_meshopt_and_ktx2() {
        let (_dir, out) = run("model.glb").await;
        let out = out.unwrap();
        let web = rendition(&out, domain::media::Rendition::GlbWeb);
        assert_eq!(web.content_type, "model/gltf-binary");
        assert_eq!(web.local.file_name().unwrap(), "model_web.glb");
        let s = inspect(&web.local).await;
        for ext in ["EXT_meshopt_compression", "KHR_texture_basisu"] {
            assert!(s.extensions_used.iter().any(|e| e == ext), "{ext} in {s:?}");
        }
        assert_eq!(s.textures.len(), 3, "{s:?}");
        assert!(
            s.textures.iter().all(|t| t.mime_type == "image/ktx2"),
            "{s:?}"
        );
        assert!(s.max_texture_edge() <= 2048, "{s:?}");
        assert_eq!(
            s.max_texture_edge(),
            2048,
            "the 2560 px baseColor is scaled down"
        );
        assert_eq!(compression_of(&s, "baseColorTexture"), "UASTC");
        assert_eq!(compression_of(&s, "normalTexture"), "UASTC");
        assert_eq!(compression_of(&s, "metallicRoughnessTexture"), "ETC1S");
        // The statistics are recorded for the studio.
        assert_eq!(web.meta["triangles"], s.triangles);
        assert_eq!(web.meta["max_texture_edge"], 2048);
        assert_eq!(
            web.meta["bytes"],
            std::fs::metadata(&web.local).unwrap().len()
        );
        assert_eq!(
            web.meta["source_bytes"],
            std::fs::metadata(fixture("model.glb")).unwrap().len()
        );
        let model = &out.probe.raw["model"];
        assert_eq!(model["source"]["triangles"], 12800);
        assert_eq!(model["source"]["max_texture_edge"], 2560);
        assert_eq!(model["validator"]["warnings"], 1, "{model}");
        assert_eq!(model["renditions"]["glb_web"]["triangles"], s.triangles);
        // Only the two renditions remain in scratch besides the original.
        let mut left: Vec<String> = std::fs::read_dir(_dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        left.sort();
        assert_eq!(left, ["model_mobile.glb", "model_web.glb", "source"]);
    }

    #[tokio::test]
    async fn glb_mobile_has_fewer_triangles_and_1k_textures() {
        let (_dir, out) = run("model.glb").await;
        let out = out.unwrap();
        let web = inspect(&rendition(&out, domain::media::Rendition::GlbWeb).local).await;
        let mobile = rendition(&out, domain::media::Rendition::GlbMobile);
        let m = inspect(&mobile.local).await;
        assert!(
            m.triangles < web.triangles,
            "{} < {}",
            m.triangles,
            web.triangles
        );
        assert!(m.triangles > 0);
        assert_eq!(m.max_texture_edge(), 1024, "{m:?}");
        assert!(m.textures.iter().all(|t| t.mime_type == "image/ktx2"));
        assert_eq!(compression_of(&m, "normalTexture"), "UASTC");
        assert_eq!(compression_of(&m, "baseColorTexture"), "ETC1S");
        assert_eq!(compression_of(&m, "metallicRoughnessTexture"), "ETC1S");
        assert!(
            m.extensions_used
                .iter()
                .any(|e| e == "EXT_meshopt_compression")
        );
        assert_eq!(mobile.meta["triangles"], m.triangles);
    }

    /// The JSON chunk of a GLB.
    fn glb_json(path: &Path) -> serde_json::Value {
        let b = std::fs::read(path).unwrap();
        assert_eq!(&b[..4], b"glTF");
        let len = u32::from_le_bytes([b[12], b[13], b[14], b[15]]) as usize;
        assert_eq!(&b[16..20], b"JSON");
        serde_json::from_slice(&b[20..20 + len]).unwrap()
    }

    #[tokio::test]
    async fn renditions_carry_no_names_extras_or_generator() {
        // The fixture names its node "grid" and its generator "xperienz make-test-glb".
        let before = glb_json(&fixture("model.glb"));
        assert!(before.to_string().contains("grid"), "fixture changed?");
        let (_dir, out) = run("model.glb").await;
        let out = out.unwrap();
        for r in &out.renditions {
            let json = glb_json(&r.local);
            let text = json.to_string();
            assert!(!text.contains("grid"), "{text}");
            assert!(!text.contains("make-test-glb"), "{text}");
            assert!(!text.contains("\"extras\""), "{text}");
            assert!(!text.contains("KHR_xmp_json_ld"), "{text}");
            assert!(json["asset"].get("copyright").is_none());
            for node in json["nodes"].as_array().unwrap() {
                let name = node["name"].as_str().unwrap_or("node_");
                assert!(name.starts_with("node_"), "{name}");
            }
        }
    }

    #[tokio::test]
    async fn web_keeps_triangle_count_within_1_percent() {
        let (_dir, out) = run("model.glb").await;
        let out = out.unwrap();
        let web = inspect(&rendition(&out, domain::media::Rendition::GlbWeb).local).await;
        let source = 12800f64;
        let diff = (web.triangles as f64 - source).abs() / source;
        assert!(
            diff <= 0.01,
            "web has {} triangles, source 12800",
            web.triangles
        );
    }

    #[tokio::test]
    async fn invalid_glb_is_model_invalid() {
        let (_dir, out) = run("model_invalid.glb").await;
        match out {
            Err(PipelineError::Permanent("model_invalid", detail)) => {
                assert!(detail.contains("ACCESSOR_TOO_LONG"), "{detail}");
            }
            other => panic!("{other:?}"),
        }
        // Bytes the validator cannot read as glTF at all (its exit 2).
        let (_dir, out) = run("model_obj.glb").await;
        assert!(
            matches!(out, Err(PipelineError::Permanent("model_invalid", _))),
            "{out:?}"
        );
    }
}

/// The real pipeline behind the job runner, against the test database (worker image only).
#[cfg(feature = "media-tools")]
mod end_to_end {
    use std::sync::Arc;

    use chrono::{DateTime, TimeZone, Utc};
    use db::testing::{NewFile, TestDb};
    use domain::capability::studio_offerable_caps;
    use domain::clock::{Clock, FixedClock};
    use domain::media::Pool;
    use domain::principal::{ProjectScope, Side};
    use sha2::{Digest, Sha256};
    use sqlx::PgPool;
    use storage::{MemoryStore, ObjectStore};
    use tokio_util::sync::CancellationToken;
    use worker::pipelines::MediaProcessor;
    use worker::runner::{Report, Runner, RunnerOptions};
    use worker::scratch::Scratch;

    fn t0() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 11, 30, 10, 0, 0).unwrap()
    }

    struct World {
        db: TestDb,
        runner: Arc<Runner>,
        store: Arc<MemoryStore>,
        _scratch: tempfile::TempDir,
        file: uuid::Uuid,
    }

    /// An uploaded GLB review file holding `bytes` and its queued `process_model` job.
    async fn world(pool: PgPool, bytes: &[u8]) -> World {
        let db = TestDb::new(pool).await.unwrap();
        let s = db.studio("Xperienz").await.unwrap();
        let role = s
            .role(
                Side::Studio,
                "Lead",
                Some(ProjectScope::All),
                &studio_offerable_caps(),
            )
            .await
            .unwrap();
        let lead = s.staff("Lena", "lena@xperie.nz", role).await.unwrap();
        let company = s.client_company("Kestrel").await.unwrap();
        let project = s.project(company, "KES-1", "Alpha").await.unwrap();
        let file = s
            .file(NewFile {
                media_kind: "model",
                source_format: "glb",
                content_type: "model/gltf-binary",
                status: "uploaded",
                size_bytes: bytes.len() as i64,
                ..NewFile::ready(project, "review", "hero.glb", lead)
            })
            .await
            .unwrap();
        let sha: [u8; 32] = Sha256::digest(bytes).into();
        let key: String = sqlx::query_scalar(
            "update app.files set sha256_claimed = $2, ready_at = null where id = $1 \
             returning object_key",
        )
        .bind(file)
        .bind(sha.as_slice())
        .fetch_one(&db.admin)
        .await
        .unwrap();
        let store = Arc::new(MemoryStore::new());
        store.put_object(&key, bytes);
        sqlx::query(
            "insert into app.jobs (studio_id, kind, payload, idempotency_key, run_after, \
             max_attempts) values ($1, 'process_model', $2, $3, $4, 3)",
        )
        .bind(s.id.as_uuid())
        .bind(serde_json::json!({ "file_id": file }))
        .bind(format!("process:{file}:1"))
        .bind(t0())
        .execute(&db.admin)
        .await
        .unwrap();

        let scratch_dir = tempfile::tempdir().unwrap();
        let scratch = Scratch::new(&scratch_dir.path().join("general"), None).unwrap();
        let dyn_store: Arc<dyn ObjectStore> = store.clone();
        let clock: Arc<dyn Clock> = Arc::new(FixedClock::new(t0()));
        let runner = Arc::new(Runner::new(
            db.worker_pool().await.unwrap(),
            dyn_store,
            Arc::new(scratch),
            clock,
            Arc::new(MediaProcessor),
            RunnerOptions::for_pool(Pool::General, "test-worker"),
            CancellationToken::new(),
        ));
        World {
            db,
            runner,
            store,
            _scratch: scratch_dir,
            file,
        }
    }

    impl World {
        async fn status(&self) -> (String, Option<String>) {
            sqlx::query_as("select status, failure_code from app.files where id = $1")
                .bind(self.file)
                .fetch_one(&self.db.admin)
                .await
                .unwrap()
        }
    }

    #[sqlx::test(migrator = "db::MIGRATOR")]
    async fn obj_renamed_glb_is_type_mismatch(pool: PgPool) {
        let obj = std::fs::read(super::tools_fixture("model_obj.glb")).unwrap();
        let w = world(pool, &obj).await;
        let report = w.runner.run_once().await.unwrap();
        assert!(
            matches!(
                report,
                Some(Report::Failed {
                    code: "type_mismatch",
                    ..
                })
            ),
            "{report:?}"
        );
        assert_eq!(
            w.status().await,
            ("failed".into(), Some("type_mismatch".into()))
        );
    }

    #[sqlx::test(migrator = "db::MIGRATOR")]
    async fn model_job_commits_web_and_mobile_renditions(pool: PgPool) {
        let glb = std::fs::read(super::tools_fixture("model.glb")).unwrap();
        let w = world(pool, &glb).await;
        let report = w.runner.run_once().await.unwrap();
        assert!(matches!(report, Some(Report::Committed)), "{report:?}");
        assert_eq!(w.status().await.0, "ready");
        let rows: Vec<(String, String, String, serde_json::Value)> = sqlx::query_as(
            "select kind, object_key, content_type, meta from app.renditions \
             where file_id = $1 and superseded_at is null order by kind",
        )
        .bind(w.file)
        .fetch_all(&w.db.admin)
        .await
        .unwrap();
        let kinds: Vec<&str> = rows.iter().map(|r| r.0.as_str()).collect();
        assert_eq!(kinds, ["glb_mobile", "glb_web"]);
        for (_, key, ct, meta) in &rows {
            assert_eq!(ct, "model/gltf-binary");
            let obj = w.store.object(key).expect("uploaded");
            assert_eq!(&obj[..4], b"glTF");
            assert_eq!(meta["bytes"], obj.len() as u64);
            assert!(meta["triangles"].as_u64().unwrap() > 0);
        }
        assert!(rows[0].1.ends_with("/model_mobile.glb") && rows[1].1.ends_with("/model_web.glb"));
        let probe: serde_json::Value =
            sqlx::query_scalar("select probe from app.files where id = $1")
                .bind(w.file)
                .fetch_one(&w.db.admin)
                .await
                .unwrap();
        assert_eq!(probe["model"]["source"]["triangles"], 12800, "{probe}");
    }
}

#[cfg(feature = "media-tools")]
fn tools_fixture(name: &str) -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../web/tests/fixtures/media")
        .join(name)
}

#[test]
fn a_model_with_too_many_triangles_is_refused_up_front() {
    // MEDIA-8: 11 million triangles ran out of memory after 25 minutes; now it is said at once.
    use worker::pipelines::model::{MAX_MODEL_TRIANGLES, check_triangles};
    let err = check_triangles(Some(11_000_000)).unwrap_err();
    assert_eq!(err.code(), "model_too_large");
    assert!(err.is_permanent());
    assert!(check_triangles(Some(MAX_MODEL_TRIANGLES)).is_ok());
    assert!(check_triangles(Some(2_000_000)).is_ok());
    assert!(check_triangles(None).is_ok());
}
