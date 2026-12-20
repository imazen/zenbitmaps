#![cfg(any(
    feature = "pnm",
    feature = "farbfeld",
    feature = "bmp",
    feature = "qoi",
    feature = "tga",
    feature = "hdr"
))]
#![cfg(feature = "zencodec")]

use enough::Unstoppable;
#[cfg(feature = "farbfeld")]
use zenbitmaps::FarbfeldEncoderConfig;
#[cfg(feature = "pnm")]
use zenbitmaps::PnmEncoderConfig;
use zencodec::encode::{
    ConflictPolicy, CustomCodecParams, CustomParamsError, DecodeComplexity, DecodeComplexitySet,
    DynEncoderConfig, Effort, EffortError, EncodeDeclaration, EncodeJob, EncodeParams,
    EncodeParamsError, Encoder, EncoderConfig, Fidelity, ParamsRejectionStage,
    ResolutionAdjustment, ResolutionAxis, custom_params_eq, enumerate_dyn_operating_points_with,
    enumerate_operating_points_with, select_dyn_encode_params, select_encode_params,
};
use zencodec::estimate::{ComputeEnvironment, ImageCharacteristics};
use zencodec::{CodecSet, ImageFormat};
use zenpixels::PixelView;

#[derive(Debug, PartialEq)]
struct ForeignParams;

impl CustomCodecParams for ForeignParams {
    fn format(&self) -> ImageFormat {
        ImageFormat::Png
    }

    fn dyn_eq(&self, other: &dyn CustomCodecParams) -> bool {
        custom_params_eq(self, other)
    }
}

fn check_params<C: EncoderConfig>(config: &C, erased: &dyn DynEncoderConfig) {
    let support = config.supported_efforts();
    assert_eq!(support, erased.dyn_supported_efforts());
    assert!(!support.is_supported());
    assert_eq!(config.effort(), None);
    for effort in [
        Effort::fixed(0.0),
        Effort::fixed(2.0),
        Effort::adaptive(0.5),
        Effort::work(1),
        Effort::codec_specific(0),
    ] {
        assert!(matches!(
            config.clone().try_with_effort(effort),
            Err(EffortError::Unsupported)
        ));
        for policy in [ConflictPolicy::Strict, ConflictPolicy::SnapToSupported] {
            let params = EncodeParams::new()
                .with_effort(effort)
                .with_conflict_policy(policy);
            assert!(matches!(
                params.apply(config.clone()),
                Err(EncodeParamsError::Effort(EffortError::Unsupported))
            ));
            assert!(matches!(
                erased.dyn_job_with(&params),
                Err(EncodeParamsError::Effort(EffortError::Unsupported))
            ));
        }
    }
    assert!(matches!(
        config.clone().try_with_effort(Effort::fixed(f32::NAN)),
        Err(EffortError::InvalidValue)
    ));
    for policy in [
        ConflictPolicy::Strict,
        ConflictPolicy::PreferStandard,
        ConflictPolicy::PreferCustom,
        ConflictPolicy::SnapToSupported,
    ] {
        let invalid_alpha = EncodeParams::new()
            .with_alpha_quality(f32::INFINITY)
            .with_conflict_policy(policy);
        assert!(matches!(
            config.check_params(&invalid_alpha),
            Err(EncodeParamsError::InvalidValue {
                axis: ResolutionAxis::AlphaQuality,
                ..
            })
        ));
    }
}

fn verify<C>(config: C, pixels: PixelView<'_>, fidelity: Option<Fidelity>) -> Vec<u8>
where
    C: EncoderConfig + 'static,
    <C::Job as EncodeJob>::Enc: Send,
    <C::Job as EncodeJob>::RowEnc: Send,
{
    let erased: &dyn DynEncoderConfig = &config;
    check_params(&config, erased);
    let format = pixels.format();
    let image = ImageCharacteristics::new(pixels.width(), pixels.height(), format.clone());
    let decl = EncodeDeclaration::new(pixels.width(), pixels.height(), format.clone());
    let compute = ComputeEnvironment::default();
    let options = config.supported_decode_complexities();
    assert_eq!(options, erased.dyn_supported_decode_complexities());
    assert_eq!(options.len(), 1);
    let option = &options[0];
    assert_eq!(option.tier(), DecodeComplexity::Fastest);
    assert_eq!(option.aliases(), DecodeComplexitySet::ALL);
    assert!(option.decode_cost().unwrap() < 1.0);
    assert_eq!(option.native_level(), None);

    let baseline = config.try_resolve_operating_point(&image).unwrap();
    assert!(baseline.resolved_fingerprint().is_some());
    assert_eq!(baseline.requested_decode_complexity(), None);
    assert_eq!(baseline.effective_fidelity(), fidelity);
    assert_eq!(baseline.effective_effort(), None);
    assert_eq!(baseline.effective_native_effort(), None);
    assert_eq!(baseline.effective_decode_level(), None);
    assert_eq!(baseline.decode_cost(), option.decode_cost());
    assert_eq!(baseline.relative_file_size(), Some(1.0));
    let expected = config
        .clone()
        .job()
        .encoder()
        .unwrap()
        .encode(pixels.clone())
        .unwrap();
    for tier in DecodeComplexitySet::ALL.iter() {
        let configured = config.clone().try_with_decode_complexity(tier).unwrap();
        assert_eq!(configured.decode_complexity(), Some(tier));
        let mut params = EncodeParams::new().with_decode_complexity(tier);
        if let Some(fidelity) = fidelity {
            params = params.with_fidelity(fidelity);
        }
        let point = config
            .try_resolve_operating_point_with(&params, &image)
            .unwrap();
        assert_eq!(
            point,
            erased
                .resolve_operating_point_with(&params, &image)
                .unwrap()
        );
        assert_eq!(point.requested_decode_complexity(), Some(tier));
        assert_eq!(
            point.effective_decode_complexity(),
            DecodeComplexity::Fastest
        );
        assert!(point.is_exact());
        assert!(point.collapses_with(&baseline));
        let replay = point.apply_to_params(&params);
        let typed = replay.apply(config.clone()).unwrap();
        assert_eq!(typed.decode_complexity(), Some(DecodeComplexity::Fastest));
        let output = erased
            .dyn_job_with(&replay)
            .unwrap()
            .encode(pixels.clone())
            .unwrap();
        assert_eq!(output.data(), expected.data());
    }

    let empty = EncodeParams::new();
    let strict_alpha = empty.clone().with_alpha_quality(90.0);
    let strict_hint = empty.clone().with_prefer_streaming(true);
    let point = config
        .try_resolve_operating_point_with(&strict_hint, &image)
        .unwrap();
    assert_eq!(
        point.adjustments()[0].axis(),
        Some(ResolutionAxis::Streaming)
    );
    assert!(matches!(
        erased.resolve_operating_point_with(&strict_alpha, &image),
        Err(EncodeParamsError::UnsupportedKnob {
            axis: ResolutionAxis::AlphaQuality,
            ..
        })
    ));

    for policy in [
        ConflictPolicy::Strict,
        ConflictPolicy::PreferStandard,
        ConflictPolicy::PreferCustom,
        ConflictPolicy::SnapToSupported,
    ] {
        let params = empty
            .clone()
            .with_custom(ForeignParams)
            .with_conflict_policy(policy);
        let typed = config.try_resolve_operating_point_with(&params, &image);
        let erased = erased.resolve_operating_point_with(&params, &image);
        if matches!(
            policy,
            ConflictPolicy::Strict | ConflictPolicy::PreferCustom
        ) {
            for result in [typed, erased] {
                assert!(matches!(
                    result,
                    Err(EncodeParamsError::Custom(
                        CustomParamsError::ForeignType { .. }
                    ))
                ));
            }
        } else {
            let point = typed.unwrap();
            assert_eq!(point, erased.unwrap());
            assert!(matches!(
                point.adjustments(),
                [ResolutionAdjustment::IgnoredForeignCustom { .. }]
            ));
            assert!(point.resolved_custom().is_none());
            assert!(!point.is_exact());
            assert!(point.collapses_with(&baseline));
        }
    }

    let snap_alpha = strict_alpha
        .clone()
        .with_conflict_policy(ConflictPolicy::SnapToSupported);
    let typed =
        enumerate_operating_points_with(&config, &empty, &image, &compute, None, Some(&decl))
            .unwrap();
    let dynamic =
        enumerate_dyn_operating_points_with(erased, &empty, &image, &compute, None, Some(&decl))
            .unwrap();
    assert_eq!((typed.len(), dynamic.len()), (1, 1));
    assert_eq!(
        typed[0].collapsed_pairs(),
        &[(None, DecodeComplexity::Fastest)]
    );
    assert_eq!(typed[0].collapsed_pairs(), dynamic[0].collapsed_pairs());
    assert_eq!(typed[0].operating_point(), dynamic[0].operating_point());
    assert_eq!(typed[0].estimate(), dynamic[0].estimate());
    assert_eq!(
        typed[0].plan().unwrap().unwrap(),
        dynamic[0].plan().unwrap().unwrap()
    );

    let fallbacks = [strict_alpha.clone(), snap_alpha.clone()];
    let typed =
        select_encode_params(&config, &fallbacks, &image, &compute, None, Some(&decl)).unwrap();
    let dynamic =
        select_dyn_encode_params(erased, &fallbacks, &image, &compute, None, Some(&decl)).unwrap();
    assert_eq!((typed.index(), dynamic.index()), (1, 1));
    for rejections in [typed.prior_rejections(), dynamic.prior_rejections()] {
        assert_eq!(rejections.len(), 1);
        assert_eq!(rejections[0].index, 0);
        assert_eq!(rejections[0].stage, ParamsRejectionStage::Apply);
        assert!(matches!(
            rejections[0].encode_params_error(),
            Some(EncodeParamsError::UnsupportedKnob {
                axis: ResolutionAxis::AlphaQuality,
                ..
            })
        ));
    }
    let point = typed.operating_point();
    assert_eq!(point, dynamic.operating_point());
    assert!(matches!(
        point.adjustments(),
        [ResolutionAdjustment::IgnoredUnsupported {
            axis: ResolutionAxis::AlphaQuality,
            ..
        }]
    ));
    assert!(!point.is_exact());
    assert!(point.collapses_with(&baseline));
    let replay = point.apply_to_params(&snap_alpha);
    let set = CodecSet::new().with_encoder(config);
    assert!(
        set.encode_with_params(C::format(), &strict_alpha, pixels.clone())
            .is_err()
    );
    let registered = set
        .encode_with_params(C::format(), &replay, pixels.clone())
        .unwrap();
    let chosen = set
        .encode_job_from(dynamic.configured().unwrap(), Some(&replay))
        .unwrap();
    let mut rows = chosen.into_row_encoder(&decl).unwrap();
    rows.push_rows(pixels).unwrap();
    assert_eq!(rows.finish().unwrap().data(), expected.data());
    assert_eq!(registered.data(), expected.data());
    expected.into_vec()
}

#[cfg(any(
    feature = "pnm",
    feature = "farbfeld",
    feature = "bmp",
    feature = "qoi",
    feature = "tga"
))]
const RGB: [u8; 6] = [12, 34, 56, 78, 90, 123];

#[cfg(any(
    feature = "pnm",
    feature = "farbfeld",
    feature = "bmp",
    feature = "qoi",
    feature = "tga"
))]
fn verify_rgb<C>(config: C, magic: &[u8])
where
    C: EncoderConfig + 'static,
    <C::Job as EncodeJob>::Enc: Send,
    <C::Job as EncodeJob>::RowEnc: Send,
{
    let pixels = PixelView::new(&RGB, 2, 1, 6, &zenpixels::formats::RGB8_SRGB).unwrap();
    let encoded = verify(config, pixels, Some(Fidelity::Lossless));
    assert!(encoded.starts_with(magic));
    let decoded = zenbitmaps::decode(&encoded, Unstoppable).unwrap();
    let expected = if C::format() == ImageFormat::Farbfeld {
        let (rgb_pixels, _) = RGB.as_chunks::<3>();
        rgb_pixels
            .iter()
            .flat_map(|rgb| [rgb[0], rgb[1], rgb[2], 255])
            .flat_map(|v| (u16::from(v) * 257).to_ne_bytes())
            .collect::<Vec<_>>()
    } else {
        RGB.to_vec()
    };
    assert_eq!(decoded.as_view().as_contiguous_bytes().unwrap(), expected);
}

#[cfg(feature = "pnm")]
#[test]
fn pnm_operating_points() {
    verify_rgb(PnmEncoderConfig::new(), b"P6\n");
}

#[cfg(feature = "farbfeld")]
#[test]
fn farbfeld_operating_points() {
    verify_rgb(FarbfeldEncoderConfig::new(), b"farbfeld");
}

#[cfg(feature = "bmp")]
#[test]
fn bmp_operating_points() {
    verify_rgb(zenbitmaps::BmpEncoderConfig::new(), b"BM");
}

#[cfg(feature = "qoi")]
#[test]
fn qoi_operating_points() {
    verify_rgb(zenbitmaps::QoiEncoderConfig::new(), b"qoif");
}

#[cfg(feature = "tga")]
#[test]
fn tga_operating_points() {
    verify_rgb(zenbitmaps::TgaEncoderConfig::new(), &[0, 0, 2]);
}

#[cfg(feature = "hdr")]
#[test]
fn hdr_operating_points() {
    let config = zenbitmaps::HdrEncoderConfig::new();
    assert!(EncoderConfig::check_fidelity_target(&config, Fidelity::Lossless).is_err());
    let rgb = [128.5f32 / 256.0, 64.5 / 256.0, 32.5 / 256.0];
    for width in [2, 8] {
        let bytes: Vec<u8> = rgb
            .repeat(width)
            .into_iter()
            .flat_map(f32::to_ne_bytes)
            .collect();
        let pixels = PixelView::new(
            &bytes,
            width as u32,
            1,
            width * 12,
            &zenpixels::formats::RGBF32_LINEAR,
        )
        .unwrap();
        let encoded = verify(config.clone(), pixels, None);
        assert!(encoded.starts_with(b"#?RADIANCE\n"));
        let decoded = zenbitmaps::decode(&encoded, Unstoppable).unwrap();
        assert_eq!(decoded.as_view().as_contiguous_bytes().unwrap(), bytes);
    }
}

#[test]
fn bitmap_format_fingerprints_are_distinct() {
    let configs: &[&dyn DynEncoderConfig] = &[
        #[cfg(feature = "pnm")]
        &PnmEncoderConfig::new(),
        #[cfg(feature = "farbfeld")]
        &FarbfeldEncoderConfig::new(),
        #[cfg(feature = "bmp")]
        &zenbitmaps::BmpEncoderConfig::new(),
        #[cfg(feature = "qoi")]
        &zenbitmaps::QoiEncoderConfig::new(),
        #[cfg(feature = "tga")]
        &zenbitmaps::TgaEncoderConfig::new(),
        #[cfg(feature = "hdr")]
        &zenbitmaps::HdrEncoderConfig::new(),
    ];
    let image = ImageCharacteristics::new(2, 1, zenpixels::formats::RGB8_SRGB.clone());
    let mut fingerprints = std::collections::BTreeSet::new();
    for config in configs {
        let point = config
            .resolve_operating_point_with(&EncodeParams::new(), &image)
            .unwrap();
        assert!(fingerprints.insert(point.resolved_fingerprint().unwrap()));
    }
}
