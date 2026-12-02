//! The stills pipeline (Task 10, D16): argument builders and planning on the host, and the real
//! tools (libvips, OpenImageIO with the ACES CG config) inside the worker image
//! (`--features media-tools`), on the fixtures from `scripts/make-test-media.sh`.

use std::ffi::OsString;
use std::path::Path;

use domain::media::{Rendition, SourceFormat};
use worker::pipelines::image::{
    ExrPrimaries, ExrView, OiioInput, Outputs, StillProbe, exr_primaries, oiio_args, plan_image,
    vips_args,
};

fn strings(args: &[OsString]) -> Vec<String> {
    args.iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect()
}

fn has_pair(args: &[String], a: &str, b: &str) -> bool {
    args.windows(2).any(|w| w[0] == a && w[1] == b)
}

fn probe(format: SourceFormat, width: u32, height: u32) -> StillProbe {
    StillProbe {
        format,
        width,
        height,
        orientation: 1,
        bands: 3,
        interpretation: "srgb".into(),
        has_alpha: false,
    }
}

#[test]
fn plan_by_long_edge() {
    // Landscape, larger than the review size: all three, JPEG.
    let plan = plan_image(&probe(SourceFormat::Jpeg, 6000, 4000), Outputs::Review).unwrap();
    assert_eq!((plan.width, plan.height), (6000, 4000));
    let got: Vec<(Rendition, u32, &str, &str)> = plan
        .outputs
        .iter()
        .map(|o| (o.kind, o.edge, o.file_name.as_str(), o.content_type))
        .collect();
    assert_eq!(
        got,
        vec![
            (Rendition::ImageThumb, 480, "thumb.jpg", "image/jpeg"),
            (Rendition::ImageReview, 2560, "review.jpg", "image/jpeg"),
            (Rendition::ImageFull, 4096, "full.jpg", "image/jpeg"),
        ]
    );

    // Stored 4000x6000 with EXIF orientation 6: upright it is 6000x4000 (Plan 4's normalised
    // coordinates use the upright size).
    let mut rotated = probe(SourceFormat::Jpeg, 4000, 6000);
    rotated.orientation = 6;
    let plan = plan_image(&rotated, Outputs::Review).unwrap();
    assert_eq!((plan.width, plan.height), (6000, 4000));
    // Orientations 2-4 keep the axes.
    rotated.orientation = 3;
    let plan = plan_image(&rotated, Outputs::Review).unwrap();
    assert_eq!((plan.width, plan.height), (4000, 6000));

    // At most the review size: no image_full, never upscaled.
    let plan = plan_image(&probe(SourceFormat::Png, 300, 200), Outputs::Review).unwrap();
    let edges: Vec<(Rendition, u32)> = plan.outputs.iter().map(|o| (o.kind, o.edge)).collect();
    assert_eq!(
        edges,
        vec![(Rendition::ImageThumb, 300), (Rendition::ImageReview, 300)]
    );

    // Alpha: WebP.
    let mut alpha = probe(SourceFormat::Png, 3000, 1000);
    alpha.bands = 4;
    alpha.has_alpha = true;
    let plan = plan_image(&alpha, Outputs::Review).unwrap();
    assert!(plan.has_alpha);
    assert!(
        plan.outputs
            .iter()
            .all(|o| o.content_type == "image/webp" && o.file_name.ends_with(".webp")),
        "{:?}",
        plan.outputs
    );

    // A brief image only gets its thumbnail (D9).
    let plan = plan_image(&probe(SourceFormat::Tiff, 6000, 4000), Outputs::BriefThumb).unwrap();
    let kinds: Vec<Rendition> = plan.outputs.iter().map(|o| o.kind).collect();
    assert_eq!(kinds, vec![Rendition::ImageThumb]);

    // EXR and PSD above 250 megapixels: image_too_large; JPEG of the same size is fine
    // (libvips streams it).
    let err = plan_image(&probe(SourceFormat::Exr, 20_000, 12_501), Outputs::Review).unwrap_err();
    assert_eq!(err.code(), "image_too_large");
    assert!(err.is_permanent());
    let err = plan_image(&probe(SourceFormat::Psd, 20_000, 12_501), Outputs::Review).unwrap_err();
    assert_eq!(err.code(), "image_too_large");
    assert!(plan_image(&probe(SourceFormat::Exr, 20_000, 12_500), Outputs::Review).is_ok());
    assert!(plan_image(&probe(SourceFormat::Jpeg, 20_000, 12_501), Outputs::Review).is_ok());
    // MEDIA-17: but not without limit.
    let err = plan_image(&probe(SourceFormat::Png, 50_000, 50_000), Outputs::Review).unwrap_err();
    assert_eq!(err.code(), "image_too_large");

    // A zero size is not an image.
    let err = plan_image(&probe(SourceFormat::Jpeg, 0, 10), Outputs::Review).unwrap_err();
    assert_eq!(err.code(), "unsupported_codec");
}

#[test]
fn exr_view_args() {
    let src = Path::new("/scratch/jobs/j/source");
    let out = Path::new("/scratch/jobs/j/linear.tif");
    let rgb = OiioInput {
        format: SourceFormat::Exr,
        channels: vec!["R".into(), "G".into(), "B".into(), "Z".into()],
        keep_icc: false,
    };

    let std =
        strings(&oiio_args(src, &rgb, ExrView::Standard, ExrPrimaries::Unknown, out).unwrap());
    assert_eq!(std.first().map(String::as_str), Some("-i:ch=R,G,B"));
    assert!(
        std.contains(&"/scratch/jobs/j/source".to_string()),
        "{std:?}"
    );
    assert!(std.contains(&"--croptofull".to_string()), "{std:?}");
    let cc = std.iter().position(|a| a == "--colorconvert:unpremult=0");
    let cc = cc.unwrap_or_else(|| panic!("no colorconvert in {std:?}"));
    assert_eq!(std[cc + 1], "Linear Rec.709 (sRGB)");
    assert_eq!(std[cc + 2], "sRGB - Texture");
    assert!(
        !std.iter()
            .any(|a| a.contains("ociodisplay") || a == "ACEScg")
    );
    assert!(has_pair(&std, "-d", "uint16"), "{std:?}");
    assert!(
        has_pair(&std, "-o", "/scratch/jobs/j/linear.tif"),
        "{std:?}"
    );
    assert!(
        !std.contains(&"--unpremult".to_string()),
        "no alpha, no unpremult"
    );

    let aces = strings(&oiio_args(src, &rgb, ExrView::AcesSdr, ExrPrimaries::Ap1, out).unwrap());
    assert!(has_pair(&aces, "--iscolorspace", "ACEScg"), "{aces:?}");
    let od = aces.iter().position(|a| a == "--ociodisplay:unpremult=0");
    let od = od.unwrap_or_else(|| panic!("no ociodisplay in {aces:?}"));
    assert_eq!(aces[od + 1], "sRGB - Display");
    assert_eq!(aces[od + 2], "ACES 1.0 - SDR Video");
    assert!(!aces.iter().any(|a| a.starts_with("--colorconvert")));

    // Straight alpha into the TIFF: unpremultiply before the transform, mark it unassociated.
    let rgba = OiioInput {
        channels: vec!["A".into(), "B".into(), "G".into(), "R".into()],
        ..rgb.clone()
    };
    let a = strings(&oiio_args(src, &rgba, ExrView::Standard, ExrPrimaries::Unknown, out).unwrap());
    assert_eq!(a[0], "-i:ch=R,G,B,A");
    let un = a.iter().position(|x| x == "--unpremult").unwrap();
    assert!(
        un < cc_pos(&a),
        "unpremult must come before the colour transform: {a:?}"
    );
    assert!(has_pair(&a, "oiio:UnassociatedAlpha", "1"), "{a:?}");

    // A luminance-only EXR becomes grey RGB.
    let y = OiioInput {
        channels: vec!["Y".into()],
        ..rgb.clone()
    };
    let ya = strings(&oiio_args(src, &y, ExrView::Standard, ExrPrimaries::Unknown, out).unwrap());
    assert_eq!(ya[0], "-i:ch=Y");
    assert!(has_pair(&ya, "--ch", "R=Y,G=Y,B=Y"), "{ya:?}");

    // No RGB or Y in the default layer (only AOVs): permanent unsupported_codec.
    let aov = OiioInput {
        channels: vec!["diffuse.R".into(), "diffuse.G".into(), "diffuse.B".into()],
        ..rgb.clone()
    };
    let err = oiio_args(src, &aov, ExrView::Standard, ExrPrimaries::Unknown, out).unwrap_err();
    assert_eq!(err.code(), "unsupported_codec");

    // PSD: the composite as it is, no view transform; a non-RGB document drops its ICC profile
    // (OpenImageIO converts the pixels to RGB, so the profile would no longer match).
    let psd = OiioInput {
        format: SourceFormat::Psd,
        channels: vec!["R".into(), "G".into(), "B".into()],
        keep_icc: false,
    };
    let p = strings(&oiio_args(src, &psd, ExrView::AcesSdr, ExrPrimaries::Ap1, out).unwrap());
    assert!(
        !p.iter()
            .any(|a| a.contains("colorconvert") || a.contains("ociodisplay"))
    );
    assert!(!p.contains(&"--croptofull".to_string()));
    assert!(has_pair(&p, "--eraseattrib", "ICCProfile"), "{p:?}");
    let keep = OiioInput {
        keep_icc: true,
        ..psd.clone()
    };
    let k = strings(&oiio_args(src, &keep, ExrView::Standard, ExrPrimaries::Unknown, out).unwrap());
    assert!(!k.contains(&"--eraseattrib".to_string()), "{k:?}");
}

/// Product call (d): the ACES view is the default. Only an explicit `standard` keeps the old
/// view (existing files get it from migration 0021); absent or unknown is ACES.
#[test]
fn exr_view_defaults_to_aces() {
    assert_eq!(ExrView::from_key(None), ExrView::AcesSdr);
    assert_eq!(ExrView::from_key(Some("standard")), ExrView::Standard);
    assert_eq!(ExrView::from_key(Some("aces_sdr")), ExrView::AcesSdr);
    assert_eq!(ExrView::from_key(Some("")), ExrView::AcesSdr);
    assert_eq!(ExrView::from_key(Some("Standard")), ExrView::AcesSdr);
    assert_eq!(ExrView::AcesSdr.key(), "aces_sdr");
    assert_eq!(ExrView::Standard.key(), "standard");
}

#[test]
fn exr_primaries_from_info_lines() {
    let info = |chroma: &str| {
        format!(
            "Reading source
source :   32 x   24, 3 channel, half openexr
                 channel list: R, G, B
    compression: \"zip\"
{chroma}                 Software: \"oiiotool --attrib chromaticities 0.64,0.33\"
                 oiio:ColorSpace: \"Linear\"
"
        )
    };
    // Rec.709 / sRGB primaries, D65.
    let rec709 = info(
        "    chromaticities: 0.64, 0.33, 0.3, 0.6, 0.15, 0.06, 0.3127, 0.329
",
    );
    assert_eq!(exr_primaries(&rec709), ExrPrimaries::Rec709);
    // AP1 (ACEScg), as OpenImageIO prints it.
    let ap1 = info(
        "    chromaticities: 0.713, 0.293, 0.165, 0.83, 0.128, 0.044, 0.32168, 0.33767
",
    );
    assert_eq!(exr_primaries(&ap1), ExrPrimaries::Ap1);
    // AP0 (ACES2065-1), written with float noise within the 0.005 tolerance.
    let ap0 = info(
        "    chromaticities: 0.7347, 0.2653, 0.0, 1.0, 0.0001, -0.077, 0.32168, 0.33767
",
    );
    assert_eq!(exr_primaries(&ap0), ExrPrimaries::Ap0);
    // MEDIA-18: Rec.2020 and Display P3 are read as what they are, not as ACEScg.
    let rec2020 = info(
        "    chromaticities: 0.708, 0.292, 0.17, 0.797, 0.131, 0.046, 0.3127, 0.329
",
    );
    assert_eq!(exr_primaries(&rec2020), ExrPrimaries::Rec2020);
    let p3 = info(
        "    chromaticities: 0.68, 0.32, 0.265, 0.69, 0.15, 0.06, 0.3127, 0.329
",
    );
    assert_eq!(exr_primaries(&p3), ExrPrimaries::P3D65);
    let ap0_noisy = info(
        "    chromaticities: 0.7330, 0.2660, 0.0031, 0.9970, 0.0001, -0.0769, 0.3217, 0.3377
",
    );
    assert_eq!(exr_primaries(&ap0_noisy), ExrPrimaries::Ap0);
    // Absent: unknown (the Software line naming the attribute does not count).
    assert_eq!(exr_primaries(&info("")), ExrPrimaries::Unknown);
    assert_eq!(exr_primaries(""), ExrPrimaries::Unknown);
    // Garbled: too few values, not numbers, or primaries that are none of the three.
    for bad in [
        "    chromaticities: 0.64, 0.33, 0.3
",
        "    chromaticities: 0.64, 0.33, 0.3, 0.6, 0.15, 0.06, 0.3127, 0.329, 0.1
",
        "    chromaticities: a, b, c, d, e, f, g, h
",
        "    chromaticities: 0.64, 0.33, 0.3, 0.6, 0.15, 0.06, 0.3127, NaN
",
        "    chromaticities:
",
        // Just outside the tolerance of Rec.709.
        "    chromaticities: 0.646, 0.33, 0.3, 0.6, 0.15, 0.06, 0.3127, 0.329
",
        // Primaries of some other space (a wide Adobe-like triangle).
        "    chromaticities: 0.64, 0.33, 0.21, 0.71, 0.15, 0.06, 0.3127, 0.329
",
    ] {
        assert_eq!(exr_primaries(&info(bad)), ExrPrimaries::Unknown, "{bad}");
    }
}

#[test]
fn aces_args_follow_the_primaries() {
    let src = Path::new("/scratch/jobs/j/source");
    let out = Path::new("/scratch/jobs/j/linear.tif");
    let rgb = OiioInput {
        format: SourceFormat::Exr,
        channels: vec!["R".into(), "G".into(), "B".into()],
        keep_icc: false,
    };
    for (primaries, input) in [
        (ExrPrimaries::Rec709, "Linear Rec.709 (sRGB)"),
        (ExrPrimaries::Ap1, "ACEScg"),
        (ExrPrimaries::Ap0, "ACES2065-1"),
        (ExrPrimaries::Rec2020, "Linear Rec.2020"),
        (ExrPrimaries::P3D65, "Linear P3-D65"),
        (ExrPrimaries::Unknown, "ACEScg"),
    ] {
        let a = strings(&oiio_args(src, &rgb, ExrView::AcesSdr, primaries, out).unwrap());
        let is = a.iter().position(|x| x == "--iscolorspace");
        let is = is.unwrap_or_else(|| panic!("no iscolorspace in {a:?}"));
        assert_eq!(a[is + 1], input, "{primaries:?}: {a:?}");
        assert_eq!(a[is + 2], "--ociodisplay:unpremult=0", "{a:?}");
        assert_eq!(a[is + 3], "sRGB - Display");
        assert_eq!(a[is + 4], "ACES 1.0 - SDR Video");
        assert_eq!(
            a.iter().filter(|x| *x == "--iscolorspace").count(),
            1,
            "{a:?}"
        );
        assert!(!a.iter().any(|x| x.starts_with("--colorconvert")), "{a:?}");
        // Cropped to the display window before the transform.
        let crop = a.iter().position(|x| x == "--croptofull").unwrap();
        assert!(crop < is, "{a:?}");
    }
    // The primaries the input colour space names.
    assert_eq!(ExrPrimaries::Rec709.aces_input(), "Linear Rec.709 (sRGB)");
    assert_eq!(ExrPrimaries::Unknown.aces_input(), "ACEScg");
}

#[test]
fn standard_args_unchanged() {
    let src = Path::new("/scratch/jobs/j/source");
    let out = Path::new("/scratch/jobs/j/linear.tif");
    let rgb = OiioInput {
        format: SourceFormat::Exr,
        channels: vec!["R".into(), "G".into(), "B".into()],
        keep_icc: false,
    };
    let expected: Vec<String> = [
        "-i:ch=R,G,B",
        "/scratch/jobs/j/source",
        "--croptofull",
        "--colorconvert:unpremult=0",
        "Linear Rec.709 (sRGB)",
        "sRGB - Texture",
        "--eraseattrib",
        "ICCProfile",
        "-d",
        "uint16",
        "--compression",
        "zip",
        "-o",
        "/scratch/jobs/j/linear.tif",
    ]
    .into_iter()
    .map(String::from)
    .collect();
    // Whatever the file says, the Standard view reads it as Linear Rec.709, as before.
    for primaries in [
        ExrPrimaries::Rec709,
        ExrPrimaries::Ap1,
        ExrPrimaries::Ap0,
        ExrPrimaries::Unknown,
    ] {
        let a = strings(&oiio_args(src, &rgb, ExrView::Standard, primaries, out).unwrap());
        assert_eq!(a, expected, "{primaries:?}");
    }
}

fn cc_pos(args: &[String]) -> usize {
    args.iter()
        .position(|a| a.starts_with("--colorconvert") || a.starts_with("--ociodisplay"))
        .unwrap()
}

#[test]
fn vips_args_strip_metadata_and_export_srgb() {
    let a = strings(&vips_args(
        Path::new("/s/source"),
        Path::new("/s/review.webp"),
        2560,
    ));
    assert_eq!(a[0], "thumbnail");
    assert_eq!(a[1], "/s/source");
    assert_eq!(a[2], "/s/review.webp[Q=85,keep=none]");
    assert_eq!(a[3], "2560");
    assert!(has_pair(&a, "--height", "2560"), "{a:?}");
    assert!(has_pair(&a, "--size", "down"), "never upscale: {a:?}");
    assert!(has_pair(&a, "--export-profile", "srgb"), "{a:?}");
}

#[cfg(feature = "media-tools")]
mod media {
    use std::path::{Path, PathBuf};
    use std::time::Duration;

    use domain::media::{Rendition, SourceFormat};
    use tokio_util::sync::CancellationToken;
    use worker::pipelines::image::{ExrView, Outputs, process};
    use worker::pipelines::{Outcome, PipelineError, Produced};

    fn fixture(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../web/tests/fixtures/media")
            .join(name)
    }

    async fn run(
        name: &str,
        format: SourceFormat,
        view: ExrView,
        outputs: Outputs,
    ) -> (tempfile::TempDir, Result<Outcome, PipelineError>) {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("source");
        std::fs::copy(fixture(name), &src).unwrap();
        let got = process(
            &src,
            dir.path(),
            format,
            view,
            outputs,
            Duration::from_secs(120),
            &CancellationToken::new(),
        )
        .await;
        (dir, got)
    }

    fn rendition(o: &Outcome, kind: Rendition) -> &Produced {
        o.renditions
            .iter()
            .find(|r| r.kind == kind)
            .unwrap_or_else(|| panic!("no {kind:?} in {:?}", o.renditions))
    }

    fn header(path: &Path) -> String {
        let out = std::process::Command::new("vipsheader")
            .arg("-a")
            .arg(path)
            .output()
            .unwrap();
        assert!(out.status.success(), "vipsheader {}", path.display());
        String::from_utf8_lossy(&out.stdout).into_owned()
    }

    fn field(header: &str, key: &str) -> Option<String> {
        header.lines().find_map(|l| {
            l.strip_prefix(key)
                .and_then(|r| r.strip_prefix(": "))
                .map(|v| v.trim().to_string())
        })
    }

    fn pixel(path: &Path, x: u32, y: u32) -> Vec<u32> {
        let out = std::process::Command::new("vips")
            .arg("getpoint")
            .arg(path)
            .arg(x.to_string())
            .arg(y.to_string())
            .output()
            .unwrap();
        assert!(out.status.success(), "getpoint {}", path.display());
        String::from_utf8_lossy(&out.stdout)
            .split_whitespace()
            .map(|v| v.parse::<f64>().unwrap().round() as u32)
            .collect()
    }

    fn near(got: &[u32], want: &[u32], tol: u32) -> bool {
        got.len() == want.len() && got.iter().zip(want).all(|(g, w)| g.abs_diff(*w) <= tol)
    }

    #[tokio::test]
    async fn jpeg_with_exif_rotation_is_upright_and_stripped() {
        let source = header(&fixture("still-exif-rotated.jpg"));
        assert_eq!(
            field(&source, "orientation").as_deref(),
            Some("6"),
            "fixture"
        );
        assert!(source.contains("GPSLatitudeRef"), "fixture has GPS");

        let (_dir, got) = run(
            "still-exif-rotated.jpg",
            SourceFormat::Jpeg,
            ExrView::Standard,
            Outputs::Review,
        )
        .await;
        let o = got.unwrap();
        // Stored 64x32; upright 32x64.
        assert_eq!((o.probe.width, o.probe.height), (Some(32), Some(64)));
        assert_eq!(o.probe.has_alpha, Some(false));
        let kinds: Vec<Rendition> = o.renditions.iter().map(|r| r.kind).collect();
        assert_eq!(kinds, vec![Rendition::ImageThumb, Rendition::ImageReview]);
        for r in &o.renditions {
            assert_eq!(r.content_type, "image/jpeg");
            assert_eq!((r.width, r.height), (Some(32), Some(64)), "{:?}", r.kind);
            let h = header(&r.local);
            assert_eq!(
                (field(&h, "width"), field(&h, "height")),
                (Some("32".into()), Some("64".into()))
            );
            assert!(!h.contains("exif-"), "EXIF left in {:?}: {h}", r.kind);
            assert!(field(&h, "orientation").is_none(), "{h}");
            let bytes = std::fs::read(&r.local).unwrap();
            for needle in [
                &b"Exif"[..],
                b"GPS",
                b"Fixture Artist",
                b"http://ns.adobe.com/xap",
            ] {
                assert!(
                    !bytes.windows(needle.len()).any(|w| w == needle),
                    "{:?} still carries {:?}",
                    r.kind,
                    String::from_utf8_lossy(needle)
                );
            }
            // Displayed upright: the stored left half (red) is now on top, blue below.
            assert!(
                near(&pixel(&r.local, 16, 8), &[255, 0, 0], 40),
                "{:?}",
                pixel(&r.local, 16, 8)
            );
            assert!(
                near(&pixel(&r.local, 16, 56), &[0, 0, 255], 40),
                "{:?}",
                pixel(&r.local, 16, 56)
            );
        }
        // The original keeps its metadata (renditions only are stripped).
        assert!(header(&fixture("still-exif-rotated.jpg")).contains("exif-ifd0-Artist"));
    }

    #[tokio::test]
    async fn png_alpha_gives_webp_with_alpha() {
        let (_dir, got) = run(
            "still-alpha.png",
            SourceFormat::Png,
            ExrView::Standard,
            Outputs::Review,
        )
        .await;
        let o = got.unwrap();
        assert_eq!(o.probe.has_alpha, Some(true));
        assert_eq!((o.probe.width, o.probe.height), (Some(48), Some(40)));
        let r = rendition(&o, Rendition::ImageReview);
        assert_eq!(r.content_type, "image/webp");
        assert!(r.local.to_string_lossy().ends_with("review.webp"));
        let h = header(&r.local);
        assert_eq!(field(&h, "vips-loader").as_deref(), Some("webpload"));
        assert_eq!(field(&h, "bands").as_deref(), Some("4"));
        // Opaque green on the left, transparent on the right.
        assert!(
            near(&pixel(&r.local, 5, 5), &[0, 255, 0, 255], 8),
            "{:?}",
            pixel(&r.local, 5, 5)
        );
        assert_eq!(pixel(&r.local, 40, 5)[3], 0);
        assert_eq!(
            rendition(&o, Rendition::ImageThumb).content_type,
            "image/webp"
        );
    }

    #[tokio::test]
    async fn tiff_16bit_to_srgb_8bit() {
        let source = header(&fixture("still-16bit.tif"));
        assert_eq!(
            field(&source, "format").as_deref(),
            Some("ushort"),
            "fixture"
        );
        let (_dir, got) = run(
            "still-16bit.tif",
            SourceFormat::Tiff,
            ExrView::Standard,
            Outputs::Review,
        )
        .await;
        let o = got.unwrap();
        let r = rendition(&o, Rendition::ImageReview);
        let h = header(&r.local);
        assert_eq!(field(&h, "format").as_deref(), Some("uchar"));
        assert_eq!(field(&h, "interpretation").as_deref(), Some("srgb"));
        assert_eq!(field(&h, "bands").as_deref(), Some("3"));
        // 16-bit 6553,13107,52428 (0.1, 0.2, 0.8) scales to about 26, 51, 204.
        assert!(
            near(&pixel(&r.local, 0, 15), &[26, 51, 204], 12),
            "{:?}",
            pixel(&r.local, 0, 15)
        );
    }

    /// Product call (d): a file with no view (a new upload, or one the column misses) renders
    /// through the ACES view, deterministically, and differently from Standard.
    #[tokio::test]
    async fn exr_default_is_aces_and_deterministic() {
        let default = ExrView::from_key(None);
        let mut outputs = Vec::new();
        for view in [default, ExrView::Standard, default, ExrView::AcesSdr] {
            let (_dir, got) = run("still.exr", SourceFormat::Exr, view, Outputs::Review).await;
            let o = got.unwrap();
            assert_eq!((o.probe.width, o.probe.height), (Some(32), Some(24)));
            assert_eq!(o.probe.has_alpha, Some(false));
            assert_eq!(o.probe.raw["exr_view"], view.key());
            let r = rendition(&o, Rendition::ImageReview);
            assert_eq!(r.content_type, "image/jpeg");
            let h = header(&r.local);
            assert_eq!(field(&h, "format").as_deref(), Some("uchar"));
            outputs.push(std::fs::read(&r.local).unwrap());
        }
        assert_eq!(default, ExrView::AcesSdr);
        assert_ne!(outputs[0], outputs[1], "the ACES view must look different");
        assert_eq!(
            outputs[0], outputs[2],
            "the same input and view must give the same bytes"
        );
        assert_eq!(outputs[0], outputs[3], "the default is the ACES view");
    }

    /// The fixture has no `chromaticities`: the ACES view reads it as ACEScg and says so to the
    /// studio (`assumed_acescg`). The Standard view never raises the flag.
    #[tokio::test]
    async fn exr_without_chromaticities_is_flagged_assumed_acescg() {
        let (_dir, got) = run(
            "still.exr",
            SourceFormat::Exr,
            ExrView::AcesSdr,
            Outputs::Review,
        )
        .await;
        let o = got.unwrap();
        assert_eq!(o.probe.flags, ["assumed_acescg"]);
        assert_eq!(o.probe.raw["input_colorspace"], "ACEScg");
        let aces_bytes = std::fs::read(&rendition(&o, Rendition::ImageReview).local).unwrap();

        let (_dir, got) = run(
            "still.exr",
            SourceFormat::Exr,
            ExrView::Standard,
            Outputs::Review,
        )
        .await;
        let o = got.unwrap();
        assert!(o.probe.flags.is_empty(), "{:?}", o.probe.flags);
        assert_eq!(o.probe.raw["input_colorspace"], "Linear Rec.709 (sRGB)");

        // The same pixels tagged with primaries: read from the file, no flag. AP1 is what the
        // assumption reads, so the picture is the same; Rec.709 and AP0 differ from it.
        let mut by_primaries = Vec::new();
        for (chroma, input) in [
            (
                "0.713,0.293,0.165,0.830,0.128,0.044,0.32168,0.33767",
                "ACEScg",
            ),
            (
                "0.64,0.33,0.30,0.60,0.15,0.06,0.3127,0.3290",
                "Linear Rec.709 (sRGB)",
            ),
            (
                "0.7347,0.2653,0.0,1.0,0.0001,-0.077,0.32168,0.33767",
                "ACES2065-1",
            ),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let src = dir.path().join("source");
            let made = std::process::Command::new("oiiotool")
                .arg(fixture("still.exr"))
                .arg("--attrib:type=float[8]")
                .arg("chromaticities")
                .arg(chroma)
                .arg("-o")
                .arg(dir.path().join("tagged.exr"))
                .status()
                .unwrap();
            assert!(made.success());
            std::fs::rename(dir.path().join("tagged.exr"), &src).unwrap();
            let o = process(
                &src,
                dir.path(),
                SourceFormat::Exr,
                ExrView::AcesSdr,
                Outputs::Review,
                Duration::from_secs(120),
                &CancellationToken::new(),
            )
            .await
            .unwrap();
            assert!(o.probe.flags.is_empty(), "{input}: {:?}", o.probe.flags);
            assert_eq!(o.probe.raw["input_colorspace"], input);
            by_primaries.push(std::fs::read(&rendition(&o, Rendition::ImageReview).local).unwrap());
        }
        assert_eq!(
            by_primaries[0], aces_bytes,
            "AP1 is what the assumption reads"
        );
        assert_ne!(
            by_primaries[1], aces_bytes,
            "Rec.709 primaries are converted"
        );
        assert_ne!(by_primaries[2], aces_bytes, "AP0 primaries are converted");
    }

    #[tokio::test]
    async fn exr_alpha_is_straight_webp() {
        let (_dir, got) = run(
            "still-alpha.exr",
            SourceFormat::Exr,
            ExrView::Standard,
            Outputs::Review,
        )
        .await;
        let o = got.unwrap();
        assert_eq!(o.probe.has_alpha, Some(true));
        let r = rendition(&o, Rendition::ImageReview);
        assert_eq!(r.content_type, "image/webp");
        // Stored premultiplied (0.5, 0, 0, 0.5): straight red at half alpha.
        let left = pixel(&r.local, 2, 8);
        assert!(near(&left, &[255, 0, 0, 128], 10), "{left:?}");
    }

    #[tokio::test]
    async fn psd_composite_flattened() {
        let (_dir, got) = run(
            "still-composite.psd",
            SourceFormat::Psd,
            ExrView::Standard,
            Outputs::Review,
        )
        .await;
        let o = got.unwrap();
        assert_eq!((o.probe.width, o.probe.height), (Some(16), Some(12)));
        let r = rendition(&o, Rendition::ImageReview);
        assert_eq!(r.content_type, "image/jpeg");
        assert!(
            near(&pixel(&r.local, 8, 6), &[200, 40, 40], 12),
            "{:?}",
            pixel(&r.local, 8, 6)
        );
    }

    #[tokio::test]
    async fn psd_without_composite_fails_permanent() {
        let (_dir, got) = run(
            "still-no-composite.psd",
            SourceFormat::Psd,
            ExrView::Standard,
            Outputs::Review,
        )
        .await;
        let err = got.unwrap_err();
        assert_eq!(err.code(), "psd_no_composite");
        assert!(err.is_permanent());
        assert!(
            err.detail().contains("Maximize Compatibility"),
            "{}",
            err.detail()
        );
    }

    /// A copy of `still.exr` whose header claims 20000x12501 pixels (just over 250 MP). The
    /// pixel data is not there, so any tool that tried to decode it would fail: the check
    /// must come from the header alone.
    #[tokio::test]
    async fn oversized_exr_is_image_too_large() {
        let mut bytes = std::fs::read(fixture("still.exr")).unwrap();
        for attr in [&b"dataWindow\0box2i\0"[..], b"displayWindow\0box2i\0"] {
            let at = bytes
                .windows(attr.len())
                .position(|w| w == attr)
                .expect("attribute in the fixture")
                + attr.len()
                + 4;
            let window = [0i32, 0, 19_999, 12_500];
            for (i, v) in window.iter().enumerate() {
                bytes[at + i * 4..at + i * 4 + 4].copy_from_slice(&v.to_le_bytes());
            }
        }
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("source");
        std::fs::write(&src, &bytes).unwrap();
        let err = process(
            &src,
            dir.path(),
            SourceFormat::Exr,
            ExrView::Standard,
            Outputs::Review,
            Duration::from_secs(120),
            &CancellationToken::new(),
        )
        .await
        .unwrap_err();
        assert_eq!(err.code(), "image_too_large", "{err:?}");
        assert!(err.is_permanent());
        // Nothing was written beside the source.
        let names: Vec<String> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, vec!["source".to_string()]);
    }

    #[tokio::test]
    async fn cmyk_jpeg_converted_to_srgb() {
        let source = header(&fixture("still-cmyk.jpg"));
        assert_eq!(
            field(&source, "interpretation").as_deref(),
            Some("cmyk"),
            "fixture"
        );
        assert!(
            field(&source, "icc-profile-data").is_none(),
            "fixture has no profile"
        );
        let (_dir, got) = run(
            "still-cmyk.jpg",
            SourceFormat::Jpeg,
            ExrView::Standard,
            Outputs::Review,
        )
        .await;
        let o = got.unwrap();
        // Four bands, but CMYK: no alpha, so JPEG.
        assert_eq!(o.probe.has_alpha, Some(false));
        let r = rendition(&o, Rendition::ImageReview);
        assert_eq!(r.content_type, "image/jpeg");
        let h = header(&r.local);
        assert_eq!(field(&h, "interpretation").as_deref(), Some("srgb"));
        assert_eq!(field(&h, "bands").as_deref(), Some("3"));
        let p = pixel(&r.local, 16, 12);
        assert!(p[0] > 180 && p[1] < 80 && p[2] < 80, "red stays red: {p:?}");
    }

    #[tokio::test]
    async fn brief_image_gets_thumbnail_only() {
        let (_dir, got) = run(
            "still-exif-rotated.jpg",
            SourceFormat::Jpeg,
            ExrView::Standard,
            Outputs::BriefThumb,
        )
        .await;
        let o = got.unwrap();
        let kinds: Vec<Rendition> = o.renditions.iter().map(|r| r.kind).collect();
        assert_eq!(kinds, vec![Rendition::ImageThumb]);
        assert!(!header(&o.renditions[0].local).contains("exif-"));
    }

    #[tokio::test]
    async fn garbage_still_is_unsupported_codec() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("source");
        // Starts like a PNG (the type sniff passed), then nothing decodable.
        let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
        bytes.extend(std::iter::repeat_n(0x5a, 4096));
        std::fs::write(&src, &bytes).unwrap();
        let err = process(
            &src,
            dir.path(),
            SourceFormat::Png,
            ExrView::Standard,
            Outputs::Review,
            Duration::from_secs(60),
            &CancellationToken::new(),
        )
        .await
        .unwrap_err();
        assert_eq!(err.code(), "unsupported_codec", "{err:?}");
        assert!(err.is_permanent());
    }

    /// Retest MEDIA-3: a PNG whose pixel data is overwritten mid-file still decodes (libvips only
    /// warns "invalid scanline filter"), so it is made, but flagged `decode_errors`. A clean copy
    /// of the same picture carries no flag.
    #[tokio::test]
    async fn png_with_damaged_pixels_is_flagged_and_a_clean_one_is_not() {
        let dir = tempfile::tempdir().unwrap();
        let clean = dir.path().join("clean.png");
        let made = std::process::Command::new("vips")
            .args(["gaussnoise"])
            .arg(&clean)
            .args(["400", "300", "--sigma", "60", "--mean", "128"])
            .status()
            .unwrap();
        assert!(made.success());
        let run_on = async |bytes: &[u8], name: &str| {
            let sub = dir.path().join(name);
            std::fs::create_dir_all(&sub).unwrap();
            let src = sub.join("source");
            std::fs::write(&src, bytes).unwrap();
            process(
                &src,
                &sub,
                SourceFormat::Png,
                ExrView::Standard,
                Outputs::Review,
                Duration::from_secs(120),
                &CancellationToken::new(),
            )
            .await
            .unwrap()
        };
        let good = std::fs::read(&clean).unwrap();
        assert!(
            !run_on(&good, "good")
                .await
                .probe
                .flags
                .iter()
                .any(|f| f == "decode_errors")
        );
        let mut bad = good.clone();
        let mid = bad.len() / 2;
        let mut x: u32 = 12345;
        for b in &mut bad[mid..mid + 300] {
            x = x.wrapping_mul(1_103_515_245).wrapping_add(12345);
            *b = (x >> 16) as u8;
        }
        let o = run_on(&bad, "bad").await;
        assert!(
            o.probe.flags.iter().any(|f| f == "decode_errors"),
            "{:?}",
            o.probe.flags
        );
    }
}
