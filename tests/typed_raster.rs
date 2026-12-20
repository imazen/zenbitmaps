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
        BitmapError, PnmIntegerOptions, PnmSamplePolicy, PnmVariant, decode_pnm_codes,
        encode_pnm_variant_with_options,
    };

    let src = [0, 100, 255];
    let view = PixelView::from_bytes(&src, 3, 1, &zenpixels::formats::GRAY8_SRGB).unwrap();
    let options = PnmIntegerOptions::new().with_maxval(NonZeroU16::new(15).unwrap());
    for variant in [PnmVariant::PlainPgm, PnmVariant::BinaryPgm, PnmVariant::Pam] {
        let err = encode_pnm_variant_with_options(view.clone(), variant, options, Unstoppable)
            .unwrap_err();
        assert!(matches!(err.error(), BitmapError::Unrepresentable(_)));

        let file = encode_pnm_variant_with_options(
            view.clone(),
            variant,
            options.with_sample_policy(PnmSamplePolicy::Round),
            Unstoppable,
        )
        .unwrap();
        let (codes, maxval) = decode_pnm_codes(&file, None, Unstoppable).unwrap();
        assert_eq!(maxval, 15);
        assert_eq!(codes.row(0), &[0, 6, 15]);

        let exact = [0, 102, 255];
        let exact = PixelView::from_bytes(&exact, 3, 1, &zenpixels::formats::GRAY8_SRGB).unwrap();
        let file = encode_pnm_variant_with_options(exact, variant, options, Unstoppable).unwrap();
        let decoded = zenbitmaps::decode(&file, Unstoppable).unwrap();
        assert_eq!(decoded.as_view().row(0), &[0, 102, 255]);
    }
}

#[cfg(feature = "farbfeld")]
#[test]
fn farbfeld_strided_view_widens_and_preserves_transparent_color() {
    use zenbitmaps::{decode_farbfeld_raster, encode_farbfeld_view};

    let samples = [1, 10, 255, 0, 77, 77, 77, 77, 9, 8, 7, 1];
    let view = PixelView::new(&samples, 1, 2, 8, &zenpixels::formats::RGBA8_SRGB).unwrap();
    let bytes = encode_farbfeld_view(view, Unstoppable).unwrap();
    assert_eq!(
        &bytes[16..],
        &[1, 1, 10, 10, 255, 255, 0, 0, 9, 9, 8, 8, 7, 7, 1, 1]
    );
    let decoded = decode_farbfeld_raster(&bytes, None, Unstoppable).unwrap();
    assert_eq!(decoded.format(), &PixelFormat::RGBA16_SRGB);
    let linear = PixelFormat::RGBA8_SRGB
        .with_transfer(zenpixels::Transfer::Linear)
        .unwrap();
    let view = PixelView::new(&samples, 1, 2, 8, linear).unwrap();
    assert!(encode_farbfeld_view(view, Unstoppable).is_err());
}

#[cfg(feature = "hdr")]
#[test]
fn hdr_quantization_is_explicit_and_never_permits_clipping() {
    use zenbitmaps::{BitmapError, HdrReadOptions, HdrSamplePolicy, HdrWriteOptions};
    use zenbitmaps::{decode_hdr_raster, encode_hdr_view};

    let encode = |samples: [f32; 3], options| {
        let view =
            PixelView::from_samples(&samples, 1, 1, &zenpixels::formats::RGBF32_LINEAR).unwrap();
        encode_hdr_view(view, options, Unstoppable)
    };
    let exact = HdrWriteOptions::new();
    let quantize = exact.with_sample_policy(HdrSamplePolicy::Quantize);
    let samples = [257.0f32, 129.0, 65.0].map(|value| value / 256.0);
    let file = encode(samples, exact).unwrap();
    let image = decode_hdr_raster(&file, HdrReadOptions::new(), None, Unstoppable).unwrap();
    assert_eq!(image.row(0), samples.map(f32::to_ne_bytes).as_flattened());

    let ordinary = [1.0, 0.5, 0.25];
    assert!(matches!(
        encode(ordinary, exact).unwrap_err().error(),
        BitmapError::Unrepresentable(_)
    ));
    assert_eq!(encode(ordinary, quantize).unwrap(), file);
    for invalid in [-0.25, f32::INFINITY, f32::NAN, f32::MAX] {
        assert!(matches!(
            encode([1.0, invalid, 0.0], quantize).unwrap_err().error(),
            BitmapError::Unrepresentable(_)
        ));
    }
}

#[cfg(feature = "pnm")]
#[test]
fn pnm_alpha_discard_and_luma_reduction_are_independent() {
    use zenbitmaps::{
        PnmAlphaPolicy, PnmGrayPolicy, PnmIntegerOptions, PnmVariant,
        encode_pnm_variant_with_options as encode,
    };

    let src = [0, 255, 0, 13];
    let view = PixelView::from_bytes(&src, 1, 1, &zenpixels::formats::RGBA8_SRGB).unwrap();
    let defaults = PnmIntegerOptions::new();
    let discard = defaults.with_alpha_policy(PnmAlphaPolicy::Discard);
    let luma = defaults.with_gray_policy(PnmGrayPolicy::WeightedLuma);
    assert!(encode(view.clone(), PnmVariant::BinaryPgm, discard, Unstoppable).is_err());
    assert!(encode(view.clone(), PnmVariant::BinaryPgm, luma, Unstoppable).is_err());
    assert!(encode(view.clone(), PnmVariant::BinaryPpm, defaults, Unstoppable).is_err());

    let pgm = encode(
        view.clone(),
        PnmVariant::BinaryPgm,
        luma.with_alpha_policy(PnmAlphaPolicy::Discard),
        Unstoppable,
    )
    .unwrap();
    assert!(pgm.ends_with(&[150]));
    let ppm = encode(view.clone(), PnmVariant::BinaryPpm, discard, Unstoppable).unwrap();
    assert!(ppm.ends_with(&src[..3]));
    let pam = encode(view, PnmVariant::Pam, defaults, Unstoppable).unwrap();
    assert!(pam.ends_with(&src));
}

#[cfg(feature = "farbfeld")]
#[test]
fn a_pending_orientation_is_rejected() {
    let samples = [10, 20, 30, 40];
    let view = PixelView::from_bytes(&samples, 1, 1, &zenpixels::formats::RGBA8_SRGB)
        .unwrap()
        .with_orientation(zenpixels::Orientation::Rotate180);
    let error = zenbitmaps::encode_farbfeld_view(view, Unstoppable).unwrap_err();
    assert!(matches!(
        error.error(),
        zenbitmaps::BitmapError::Unrepresentable(_)
    ));
}
