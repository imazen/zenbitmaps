#[cfg(any(feature = "farbfeld", feature = "pnm", feature = "hdr"))]
use zenbitmaps::Unstoppable;
#[cfg(feature = "farbfeld")]
use zenpixels::PixelFormat;
#[cfg(any(feature = "farbfeld", feature = "pnm", feature = "hdr"))]
use zenpixels::PixelView;

#[cfg(feature = "pnm")]
#[test]
fn pnm_maxval_rejects_loss_until_rounding_is_requested() {
    use core::num::NonZeroU16;
    use zenbitmaps::{
        BitmapError, PnmEncoderConfig, PnmIntegerOptions, PnmSamplePolicy, PnmVariant, encode_pnm,
        pnm,
    };

    let src = [0, 100, 255];
    let view = PixelView::from_bytes(&src, 3, 1, &zenpixels::formats::GRAY8_SRGB).unwrap();
    let options = PnmIntegerOptions::new().with_maxval(NonZeroU16::new(15).unwrap());
    for variant in [PnmVariant::PlainPgm, PnmVariant::BinaryPgm, PnmVariant::Pam] {
        let cfg = PnmEncoderConfig::new()
            .with_variant(variant)
            .with_integer_options(options);
        let err = encode_pnm(view.clone(), &cfg, Unstoppable).unwrap_err();
        assert!(matches!(err.error(), BitmapError::Unrepresentable(_)));

        let round_cfg = PnmEncoderConfig::new()
            .with_variant(variant)
            .with_integer_options(options.with_sample_policy(PnmSamplePolicy::Round));
        let file = encode_pnm(view.clone(), &round_cfg, Unstoppable).unwrap();
        let (codes, maxval) = pnm::decode_codes(&file, None, Unstoppable).unwrap();
        assert_eq!(maxval, 15);
        assert_eq!(codes.row(0), &[0, 6, 15]);

        let exact = [0, 102, 255];
        let exact = PixelView::from_bytes(&exact, 3, 1, &zenpixels::formats::GRAY8_SRGB).unwrap();
        let file = encode_pnm(exact, &cfg, Unstoppable).unwrap();
        let decoded = zenbitmaps::decode(&file, Unstoppable).unwrap();
        assert_eq!(decoded.as_view().row(0), &[0, 102, 255]);
    }
}

#[cfg(feature = "farbfeld")]
#[test]
fn farbfeld_strided_view_widens_and_preserves_transparent_color() {
    use zenbitmaps::{
        FarbfeldDecoderConfig, FarbfeldEncoderConfig, decode_farbfeld, encode_farbfeld,
    };

    let samples = [1, 10, 255, 0, 77, 77, 77, 77, 9, 8, 7, 1];
    let view = PixelView::new(&samples, 1, 2, 8, &zenpixels::formats::RGBA8_SRGB).unwrap();
    let bytes = encode_farbfeld(view, &FarbfeldEncoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(
        &bytes[16..],
        &[1, 1, 10, 10, 255, 255, 0, 0, 9, 9, 8, 8, 7, 7, 1, 1]
    );
    let decoded = decode_farbfeld(&bytes, &FarbfeldDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(decoded.format(), &PixelFormat::RGBA16_SRGB);
    let linear = PixelFormat::RGBA8_SRGB
        .with_transfer(zenpixels::Transfer::Linear)
        .unwrap();
    let view = PixelView::new(&samples, 1, 2, 8, linear).unwrap();
    assert!(encode_farbfeld(view, &FarbfeldEncoderConfig::new(), Unstoppable).is_err());
}

#[cfg(feature = "hdr")]
#[test]
fn hdr_quantization_is_explicit_and_never_permits_clipping() {
    use zenbitmaps::{
        BitmapError, HdrDecoderConfig, HdrEncoderConfig, HdrSamplePolicy, decode_hdr, encode_hdr,
    };

    let encode = |samples: [f32; 3], cfg: &HdrEncoderConfig| {
        let view =
            PixelView::from_samples(&samples, 1, 1, &zenpixels::formats::RGBF32_LINEAR).unwrap();
        encode_hdr(view, cfg, Unstoppable)
    };
    let exact = HdrEncoderConfig::new();
    let quantize = HdrEncoderConfig::new().with_sample_policy(HdrSamplePolicy::Quantize);
    let samples = [257.0f32, 129.0, 65.0].map(|value| value / 256.0);
    let file = encode(samples, &exact).unwrap();
    let image = decode_hdr(&file, &HdrDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(image.row(0), samples.map(f32::to_ne_bytes).as_flattened());

    let ordinary = [1.0, 0.5, 0.25];
    assert!(matches!(
        encode(ordinary, &exact).unwrap_err().error(),
        BitmapError::Unrepresentable(_)
    ));
    assert_eq!(encode(ordinary, &quantize).unwrap(), file);
    for invalid in [-0.25, f32::INFINITY, f32::NAN, f32::MAX] {
        assert!(matches!(
            encode([1.0, invalid, 0.0], &quantize).unwrap_err().error(),
            BitmapError::Unrepresentable(_)
        ));
    }
}

#[cfg(feature = "pnm")]
#[test]
fn pnm_alpha_discard_and_luma_reduction_are_independent() {
    use zenbitmaps::{
        PnmAlphaPolicy, PnmEncoderConfig, PnmGrayPolicy, PnmIntegerOptions, PnmVariant, encode_pnm,
    };

    let src = [0, 255, 0, 13];
    let view = PixelView::from_bytes(&src, 1, 1, &zenpixels::formats::RGBA8_SRGB).unwrap();
    let defaults = PnmIntegerOptions::new();
    let discard = defaults.with_alpha_policy(PnmAlphaPolicy::Discard);
    let luma = defaults.with_gray_policy(PnmGrayPolicy::WeightedLuma);
    let enc = |v: PixelView<'_>, variant, options| {
        encode_pnm(
            v,
            &PnmEncoderConfig::new()
                .with_variant(variant)
                .with_integer_options(options),
            Unstoppable,
        )
    };
    assert!(enc(view.clone(), PnmVariant::BinaryPgm, discard).is_err());
    assert!(enc(view.clone(), PnmVariant::BinaryPgm, luma).is_err());
    assert!(enc(view.clone(), PnmVariant::BinaryPpm, defaults).is_err());

    let pgm = enc(
        view.clone(),
        PnmVariant::BinaryPgm,
        luma.with_alpha_policy(PnmAlphaPolicy::Discard),
    )
    .unwrap();
    assert!(pgm.ends_with(&[150]));
    let ppm = enc(view.clone(), PnmVariant::BinaryPpm, discard).unwrap();
    assert!(ppm.ends_with(&src[..3]));
    let pam = enc(view, PnmVariant::Pam, defaults).unwrap();
    assert!(pam.ends_with(&src));
}

#[cfg(feature = "farbfeld")]
#[test]
fn a_pending_orientation_is_rejected() {
    let samples = [10, 20, 30, 40];
    let view = PixelView::from_bytes(&samples, 1, 1, &zenpixels::formats::RGBA8_SRGB)
        .unwrap()
        .with_orientation(zenpixels::Orientation::Rotate180);
    let error =
        zenbitmaps::encode_farbfeld(view, &zenbitmaps::FarbfeldEncoderConfig::new(), Unstoppable)
            .unwrap_err();
    assert!(matches!(
        error.error(),
        zenbitmaps::BitmapError::Unrepresentable(_)
    ));
}

#[cfg(feature = "hdr")]
#[test]
fn hdr_exact_uses_serialized_exposure_and_colorcorr_decimals() {
    use zenbitmaps::{
        BitmapError, HdrDecoderConfig, HdrEncoderConfig, HdrReadOptions, HdrSamplePolicy,
        decode_hdr, encode_hdr,
    };

    // f32 0.002 formats as "0.002", which parses as a different f64 than f64::from(0.002f32).
    // Exact mode must match the decoder's parsed f64 arithmetic and reject this 1-ULP shift.
    let v = f32::from_bits(0x43faf9ff);
    let samples = [v, v, v];
    let view = PixelView::from_samples(&samples, 1, 1, &zenpixels::formats::RGBF32_LINEAR).unwrap();
    let exp_cfg = HdrEncoderConfig::new().with_exposure(0.002);
    let err = encode_hdr(view.clone(), &exp_cfg, Unstoppable).unwrap_err();
    assert!(
        matches!(err.error(), BitmapError::Unrepresentable(_)),
        "expected Unrepresentable for 1-ULP exposure drift, got {err}"
    );
    // Quantize mode succeeds and decodes deterministically to 0x43fafa00.
    let quantized = encode_hdr(
        view.clone(),
        &exp_cfg
            .clone()
            .with_sample_policy(HdrSamplePolicy::Quantize),
        Unstoppable,
    )
    .unwrap();
    let decoded = decode_hdr(&quantized, &HdrDecoderConfig::new(), Unstoppable).unwrap();
    let expected = [f32::from_bits(0x43fafa00); 3];
    assert_eq!(
        decoded.row(0),
        expected.map(f32::to_ne_bytes).as_flattened()
    );

    // Exact same check for COLORCORR independently.
    let corr_cfg = HdrEncoderConfig::new().with_color_correction([0.002, 0.002, 0.002]);
    let err = encode_hdr(view.clone(), &corr_cfg, Unstoppable).unwrap_err();
    assert!(
        matches!(err.error(), BitmapError::Unrepresentable(_)),
        "expected Unrepresentable for 1-ULP COLORCORR drift, got {err}"
    );

    // A sample whose actual parsed-f64 readback IS bit-identical passes Exact mode and round-trips.
    let exact_view =
        PixelView::from_samples(&expected, 1, 1, &zenpixels::formats::RGBF32_LINEAR).unwrap();
    let exact_file = encode_hdr(exact_view, &exp_cfg, Unstoppable).unwrap();
    let exact_decoded = decode_hdr(&exact_file, &HdrDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(
        exact_decoded.row(0),
        expected.map(f32::to_ne_bytes).as_flattened()
    );

    // XYZE with exposure + COLORCORR: any file accepted in Exact mode must round-trip bit-identically.
    let primaries = zenpixels::Primaries::Bt709.to_custom().unwrap();
    let xyze_fmt = zenpixels::PixelFormat::new(
        zenpixels::SampleLayout::XYZF32,
        zenpixels::ColorSpace::xyz(
            zenpixels::WhitePoint::E,
            zenpixels::AlphaMode::None,
            zenpixels::DiffuseWhite::new(1.0),
        ),
    )
    .unwrap();
    let xyz_read_cfg = HdrDecoderConfig::new()
        .with_read_options(HdrReadOptions::new().with_rgb_primaries(primaries));
    let xyz_exact_cfg = HdrEncoderConfig::new()
        .with_exposure(0.5)
        .with_color_correction([0.002, 0.003, 0.004])
        .with_xyze_rgb_primaries(primaries);
    let xyz_quant = encode_hdr(
        PixelView::from_samples(&[0.5f32, 0.5, 0.5], 1, 1, &xyze_fmt).unwrap(),
        &xyz_exact_cfg
            .clone()
            .with_sample_policy(HdrSamplePolicy::Quantize),
        Unstoppable,
    )
    .unwrap();
    let xyz_decoded = decode_hdr(&xyz_quant, &xyz_read_cfg, Unstoppable).unwrap();
    if let Ok(reencoded) = encode_hdr(xyz_decoded.as_view(), &xyz_exact_cfg, Unstoppable) {
        let roundtripped = decode_hdr(&reencoded, &xyz_read_cfg, Unstoppable).unwrap();
        assert_eq!(roundtripped.row(0), xyz_decoded.row(0));
    }
}

#[cfg(all(feature = "pnm", feature = "zencodec"))]
#[test]
fn buffered_pfm_row_encoder_rejects_pending_orientation() {
    use zencodec::encode::{
        EncodeDeclaration, EncodeJob as _, EncoderConfig as _, RowEncoder as _,
    };

    let samples = [0.25f32, 0.75];
    let oriented = PixelView::from_samples(&samples, 2, 1, &zenpixels::formats::GRAYF32_LINEAR)
        .unwrap()
        .with_orientation(zenpixels::Orientation::Rotate180);
    let decl = EncodeDeclaration::new(2, 1, zenpixels::formats::GRAYF32_LINEAR.clone());
    let mut enc = zenbitmaps::PnmEncoderConfig::new()
        .job()
        .row_encoder(&decl)
        .unwrap();
    assert!(
        enc.push_rows(oriented).is_err(),
        "buffered PFM row encoder must reject pending orientation"
    );
    assert!(
        enc.finish().is_err(),
        "finish must remain failed after rejected oriented strip"
    );
}
