#![forbid(unsafe_code)]
#![cfg(all(feature = "zencodec", feature = "bmp", feature = "qoi"))]

use zenbitmaps::{BmpDecoderConfig, BmpEncoderConfig, QoiDecoderConfig, QoiEncoderConfig};
use zencodec::advanced::MetadataFields;
use zencodec::encode::{
    DynEncoderConfig as _, EncodeDeclaration, EncodeJob as _, EncodePolicy, Encoder as _,
    EncoderConfig as _, Fidelity,
};
use zencodec::{
    Cicp, CodecErrorExt as _, CodecSet, ColorEmitPolicy, ImageFormat, Metadata, MetadataPolicy,
    Orientation, UnsupportedOperation,
};
use zenpixels::{PixelFormat, PixelView, Transfer};

fn sample_rgb(w: u32, h: u32) -> Vec<u8> {
    let mut buf = Vec::with_capacity((w * h * 3) as usize);
    for y in 0..h {
        for x in 0..w {
            buf.extend_from_slice(&[x as u8 * 31, y as u8 * 47, ((x + y) * 19) as u8]);
        }
    }
    buf
}

#[test]
fn qoi_and_bmp_pass_testkit_encode_policy_admission() {
    let (w, h) = (5u32, 3u32);
    let data = sample_rgb(w, h);
    let pixels =
        PixelView::new(&data, w, h, w as usize * 3, &zenpixels::formats::RGB8_SRGB).unwrap();

    let none = EncodePolicy::none();
    let balanced = EncodePolicy::none().with_color(ColorEmitPolicy::Balanced);
    let strict_verbatim = EncodePolicy::none()
        .with_color(ColorEmitPolicy::Verbatim)
        .with_strict(true);
    let expected_srgb = Metadata::none().with_cicp(Cicp::SRGB);

    zencodec_testkit::check_encode_policy_admission(
        QoiEncoderConfig::new(),
        QoiDecoderConfig::new(),
        pixels.clone(),
        Metadata::none(),
        none,
        balanced,
        true,
        &expected_srgb,
    )
    .expect("QOI admits ColorEmitPolicy::Balanced");

    zencodec_testkit::check_encode_policy_admission(
        QoiEncoderConfig::new(),
        QoiDecoderConfig::new(),
        pixels.clone(),
        Metadata::none(),
        balanced,
        strict_verbatim,
        false,
        &expected_srgb,
    )
    .expect("QOI rejects strict atomically");

    zencodec_testkit::check_encode_policy_admission(
        BmpEncoderConfig::new(),
        BmpDecoderConfig::new(),
        pixels.clone(),
        Metadata::none(),
        none,
        balanced,
        true,
        &expected_srgb,
    )
    .expect("BMP admits ColorEmitPolicy::Balanced");

    zencodec_testkit::check_encode_policy_admission(
        BmpEncoderConfig::new(),
        BmpDecoderConfig::new(),
        pixels,
        Metadata::none(),
        balanced,
        strict_verbatim,
        false,
        &expected_srgb,
    )
    .expect("BMP rejects strict atomically");
}

#[test]
fn qoi_and_bmp_enforce_checked_metadata_policy() {
    let discard_all = MetadataPolicy::Custom(MetadataFields::DISCARD_ALL);

    let retained_cases = [
        (
            "EXIF under Web",
            Metadata::none().with_exif(b"II*\0\x08\0\0\0\0\0\0\0".as_slice()),
            MetadataPolicy::Web,
        ),
        (
            "non-sRGB ICC under Web",
            Metadata::none().with_icc(b"opaque-non-srgb-icc-profile".as_slice()),
            MetadataPolicy::Web,
        ),
        (
            "XMP under PreserveExact",
            Metadata::none().with_xmp(b"<x:xmpmeta/>".as_slice()),
            MetadataPolicy::PreserveExact,
        ),
        (
            "CICP under Web",
            Metadata::none().with_cicp(Cicp::DISPLAY_P3),
            MetadataPolicy::Web,
        ),
        (
            "orientation under Web",
            Metadata::none().with_orientation(Orientation::Rotate90),
            MetadataPolicy::Web,
        ),
    ];

    for (label, meta, policy) in &retained_cases {
        for name in ["qoi", "bmp"] {
            let mut job = match name {
                "qoi" => QoiEncoderConfig::new().dyn_job(),
                _ => BmpEncoderConfig::new().dyn_job(),
            };
            // Empty metadata is always accepted.
            job.try_set_metadata_policy(Metadata::none(), *policy)
                .unwrap_or_else(|e| panic!("{name} should accept empty metadata ({label}): {e}"));
            // Retained field must refuse with MetadataRetention.
            let err = job
                .try_set_metadata_policy(meta.clone(), *policy)
                .expect_err(&format!("{name} must refuse {label}"));
            assert_eq!(
                err.unsupported_operation(),
                Some(&UnsupportedOperation::MetadataRetention),
                "{name} ({label}) lost MetadataRetention error: {err}"
            );
            // Explicit discard-all accepts the same metadata.
            job.try_set_metadata_policy(meta.clone(), discard_all)
                .unwrap_or_else(|e| panic!("{name} should accept DISCARD_ALL ({label}): {e}"));
        }
    }
}

#[test]
fn checked_color_policy_rejects_unrepresentable_pixels() {
    let (w, h) = (4u32, 2u32);
    let data = sample_rgb(w, h);
    let balanced = EncodePolicy::none().with_color(ColorEmitPolicy::Balanced);

    let non_srgb_formats = [
        PixelFormat::RGB8_DISPLAY_P3,
        PixelFormat::RGB8_SRGB
            .with_transfer(Transfer::Linear)
            .unwrap(),
    ];

    for fmt in &non_srgb_formats {
        let pixels = PixelView::new(&data, w, h, w as usize * 3, fmt).unwrap();
        let decl = EncodeDeclaration::new(w, h, fmt.clone());

        if fmt == &PixelFormat::RGB8_DISPLAY_P3 {
            // QOI one-shot + row encoder
            let qoi_err = QoiEncoderConfig::new()
                .job()
                .try_with_policy(balanced)
                .unwrap()
                .encoder()
                .unwrap()
                .encode(pixels.clone())
                .expect_err("QOI checked encode must reject Display P3");
            assert_eq!(
                qoi_err.unsupported_operation(),
                Some(&UnsupportedOperation::PixelFormat)
            );
            let qoi_row_err = QoiEncoderConfig::new()
                .job()
                .try_with_policy(balanced)
                .unwrap()
                .row_encoder(&decl)
                .err()
                .expect("QOI checked row_encoder must reject Display P3");
            assert_eq!(
                qoi_row_err.unsupported_operation(),
                Some(&UnsupportedOperation::PixelFormat)
            );
        }

        // BMP one-shot + row encoder
        let bmp_err = BmpEncoderConfig::new()
            .job()
            .try_with_policy(balanced)
            .unwrap()
            .encoder()
            .unwrap()
            .encode(pixels)
            .expect_err("BMP checked encode must reject non-sRGB");
        assert_eq!(
            bmp_err.unsupported_operation(),
            Some(&UnsupportedOperation::PixelFormat)
        );
        let bmp_row_err = BmpEncoderConfig::new()
            .job()
            .try_with_policy(balanced)
            .unwrap()
            .row_encoder(&decl)
            .err()
            .expect("BMP checked row_encoder must reject non-sRGB");
        assert_eq!(
            bmp_row_err.unsupported_operation(),
            Some(&UnsupportedOperation::PixelFormat)
        );
    }
}

#[test]
fn codec_set_transcode_qoi_and_bmp_exact_pixels() {
    let (w, h) = (5u32, 3u32);
    let data = sample_rgb(w, h);
    let pixels =
        PixelView::new(&data, w, h, w as usize * 3, &zenpixels::formats::RGB8_SRGB).unwrap();

    let codecs = CodecSet::new()
        .with_decoder(QoiDecoderConfig::new())
        .with_decoder(BmpDecoderConfig::new())
        .with_encoder(QoiEncoderConfig::new())
        .with_encoder(BmpEncoderConfig::new());

    let qoi_bytes = QoiEncoderConfig::new().encode(pixels.clone()).unwrap();
    let bmp_bytes = BmpEncoderConfig::new().encode(pixels.clone()).unwrap();

    for (src_name, src, target) in [
        ("QOI->QOI", qoi_bytes.data(), ImageFormat::Qoi),
        ("BMP->QOI", bmp_bytes.data(), ImageFormat::Qoi),
        ("QOI->BMP", qoi_bytes.data(), ImageFormat::Bmp),
    ] {
        let out = codecs
            .transcode(
                src,
                target,
                Fidelity::Lossless,
                MetadataPolicy::Web,
                ColorEmitPolicy::Balanced,
            )
            .unwrap_or_else(|e| panic!("{src_name} transcode failed: {e}"));
        let decoded = codecs.decode(out.data()).unwrap();
        assert_eq!((decoded.width(), decoded.height()), (w, h));
        for y in 0..h {
            assert_eq!(decoded.pixels().row(y), pixels.row(y), "{src_name} row {y}");
        }
    }
}

#[test]
fn all_formats_enforce_checked_metadata_policy() {
    use zenbitmaps::*;

    let discard_all = MetadataPolicy::Custom(MetadataFields::DISCARD_ALL);
    let retained_cases = [
        (
            "EXIF under Web",
            Metadata::none().with_exif(b"II*\0\x08\0\0\0\0\0\0\0".as_slice()),
            MetadataPolicy::Web,
        ),
        (
            "XMP under PreserveExact",
            Metadata::none().with_xmp(b"<x:xmpmeta/>".as_slice()),
            MetadataPolicy::PreserveExact,
        ),
        (
            "orientation under Web",
            Metadata::none().with_orientation(Orientation::Rotate90),
            MetadataPolicy::Web,
        ),
    ];

    type JobFactory = Box<dyn Fn() -> Box<dyn zencodec::encode::DynEncodeJob>>;
    let mut jobs: Vec<(&str, JobFactory)> = Vec::new();
    #[cfg(feature = "pnm")]
    jobs.push(("pnm", Box::new(|| PnmEncoderConfig::new().dyn_job())));
    #[cfg(feature = "farbfeld")]
    jobs.push((
        "farbfeld",
        Box::new(|| FarbfeldEncoderConfig::new().dyn_job()),
    ));
    jobs.push(("bmp", Box::new(|| BmpEncoderConfig::new().dyn_job())));
    jobs.push(("qoi", Box::new(|| QoiEncoderConfig::new().dyn_job())));
    #[cfg(feature = "tga")]
    jobs.push(("tga", Box::new(|| TgaEncoderConfig::new().dyn_job())));
    #[cfg(feature = "hdr")]
    jobs.push(("hdr", Box::new(|| HdrEncoderConfig::new().dyn_job())));
    #[cfg(feature = "ico")]
    jobs.push(("ico", Box::new(|| IcoEncoderConfig::new().dyn_job())));

    for (name, make_job) in &jobs {
        for (label, meta, policy) in &retained_cases {
            let mut job = make_job();
            job.try_set_metadata_policy(Metadata::none(), *policy)
                .unwrap_or_else(|e| panic!("{name} should accept empty metadata ({label}): {e}"));
            let err = job
                .try_set_metadata_policy(meta.clone(), *policy)
                .expect_err(&format!("{name} must refuse {label}"));
            assert_eq!(
                err.unsupported_operation(),
                Some(&UnsupportedOperation::MetadataRetention),
                "{name} ({label}) lost MetadataRetention error: {err}"
            );
            job.try_set_metadata_policy(meta.clone(), discard_all)
                .unwrap_or_else(|e| panic!("{name} should accept DISCARD_ALL ({label}): {e}"));
        }
    }
}
