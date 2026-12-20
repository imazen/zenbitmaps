#![cfg(any(
    feature = "pnm",
    feature = "farbfeld",
    feature = "bmp",
    feature = "qoi",
    feature = "tga",
    feature = "hdr",
    feature = "ico"
))]
#![cfg(feature = "zencodec")]
use std::borrow::Cow;
use zencodec::Metadata;
use zencodec::decode::{Decode, DecodeJob, DecodePolicy, DecoderConfig};
use zencodec::encode::{
    AnimationFrameEncoder, EncodeJob, EncodePolicy, Encoder, EncoderConfig, RowEncoder,
};
use zenpixels::{PixelView, formats};

fn check<E, D>(enc: E, dec: D, pixels: PixelView<'_>)
where
    E: EncoderConfig + 'static,
    D: DecoderConfig + 'static,
    <E::Job as EncodeJob>::Enc: Encoder<Error = E::Error> + Send,
    <E::Job as EncodeJob>::RowEnc: RowEncoder + Send,
    <E::Job as EncodeJob>::AnimationFrameEnc: AnimationFrameEncoder,
{
    let bytes = enc
        .clone()
        .job()
        .encoder()
        .unwrap()
        .encode(pixels.clone())
        .unwrap();
    let expected = dec
        .clone()
        .job()
        .decoder(Cow::Borrowed(bytes.data()), &[])
        .unwrap()
        .decode()
        .unwrap()
        .metadata();
    for (policy, accepted) in [
        (EncodePolicy::none(), true),
        (EncodePolicy::none().with_strict(true), false),
    ] {
        zencodec_testkit::check_encode_policy_admission(
            enc.clone(),
            dec.clone(),
            pixels.clone(),
            Metadata::none(),
            EncodePolicy::none(),
            policy,
            accepted,
            &expected,
        )
        .unwrap();
    }
    for (policy, accepted) in [
        (DecodePolicy::none(), true),
        (DecodePolicy::untrusted_minimal(), false),
    ] {
        zencodec_testkit::check_decode_policy_admission(
            dec.clone(),
            bytes.data(),
            DecodePolicy::none(),
            policy,
            accepted,
            &expected,
        )
        .unwrap();
    }
    zencodec_testkit::check_inventory_dispatch(dec.clone(), bytes.data()).unwrap();
    #[cfg(feature = "inventory")]
    zencodec_testkit::check_inventory_input_limit(dec, bytes.data()).unwrap();
}

#[test]
fn all_available_formats_accept_strided_fixtures_and_honor_contracts() {
    use zenbitmaps::*;
    // Poison padding is outside the two RGB pixels in each row.
    #[cfg(any(
        feature = "pnm",
        feature = "farbfeld",
        feature = "bmp",
        feature = "qoi",
        feature = "tga"
    ))]
    let bytes = [1, 2, 3, 4, 5, 6, 255, 255, 255, 7, 8, 9, 10, 11, 12];
    #[cfg(any(
        feature = "pnm",
        feature = "farbfeld",
        feature = "bmp",
        feature = "qoi",
        feature = "tga"
    ))]
    let pixels = || PixelView::new(&bytes, 2, 2, 9, &formats::RGB8_SRGB).unwrap();
    #[cfg(feature = "pnm")]
    check(PnmEncoderConfig::new(), PnmDecoderConfig::new(), pixels());
    #[cfg(feature = "farbfeld")]
    check(
        FarbfeldEncoderConfig::new(),
        FarbfeldDecoderConfig::new(),
        pixels(),
    );
    #[cfg(feature = "bmp")]
    check(BmpEncoderConfig::new(), BmpDecoderConfig::new(), pixels());
    #[cfg(feature = "qoi")]
    check(QoiEncoderConfig::new(), QoiDecoderConfig::new(), pixels());
    #[cfg(feature = "tga")]
    check(TgaEncoderConfig::new(), TgaDecoderConfig::new(), pixels());
    #[cfg(feature = "ico")]
    {
        let rgba = [
            1, 2, 3, 255, 4, 5, 6, 128, 255, 255, 255, 255, 7, 8, 9, 64, 10, 11, 12, 0,
        ];
        check(
            IcoEncoderConfig::new(),
            IcoDecoderConfig::new(),
            PixelView::new(&rgba, 2, 2, 12, &formats::RGBA8_SRGB).unwrap(),
        );
        check(
            IcoEncoderConfig::new().with_entry_format(IcoEntryFormat::Bitmap),
            IcoDecoderConfig::new(),
            PixelView::new(&rgba, 2, 2, 12, &formats::RGBA8_SRGB).unwrap(),
        );
    }
    #[cfg(feature = "hdr")]
    {
        let bytes: Vec<u8> = [
            0.25f32, 0.5, 0.75, 1.0, 0.125, 2.0, 99.0, 99.0, 99.0, 0.5, 0.25, 1.0, 2.0, 4.0, 8.0,
        ]
        .iter()
        .flat_map(|v| v.to_ne_bytes())
        .collect();
        check(
            HdrEncoderConfig::new().with_sample_policy(zenbitmaps::HdrSamplePolicy::Quantize),
            HdrDecoderConfig::new(),
            PixelView::new(&bytes, 2, 2, 36, &formats::RGBF32_LINEAR).unwrap(),
        );
    }
}

#[cfg(any(
    feature = "pnm",
    feature = "farbfeld",
    feature = "bmp",
    feature = "qoi",
    feature = "tga"
))]
fn refuse_format<C: EncoderConfig>(cfg: C, format: zenpixels::PixelFormat, bytes: &[u8])
where
    <C::Job as EncodeJob>::Enc: Encoder<Error = C::Error> + Send,
{
    let view = PixelView::new(bytes, 1, 1, bytes.len(), &format).unwrap();
    let declaration = zencodec::encode::EncodeDeclaration::new(1, 1, format.clone());
    assert!(
        cfg.clone().job().plan_encode(&declaration).is_err(),
        "{format:?}"
    );
    assert!(
        cfg.clone().job().row_encoder(&declaration).is_err(),
        "{format:?}"
    );
    assert!(cfg.encode(view).is_err(), "{format:?}");
}

#[cfg(any(
    feature = "pnm",
    feature = "farbfeld",
    feature = "bmp",
    feature = "qoi",
    feature = "tga"
))]
#[test]
fn adapters_refuse_unrepresentable_packing_color_and_alpha() {
    #[cfg(feature = "farbfeld")]
    use zenpixels::Transfer;
    use zenpixels::{AlphaMode, PixelFormat};
    #[cfg(feature = "pnm")]
    use zenpixels::{BitPacking, ColorSpace, SampleLayout};
    #[cfg(feature = "pnm")]
    let packed = SampleLayout::RGB16
        .try_with_packing(BitPacking::U10_LSB)
        .unwrap();
    #[cfg(feature = "pnm")]
    let format = PixelFormat::new(packed, ColorSpace::SRGB).unwrap();
    #[cfg(feature = "pnm")]
    refuse_format(
        zenbitmaps::PnmEncoderConfig::new(),
        format,
        bytemuck::cast_slice(&[1023u16, 512, 0]),
    );
    #[cfg(feature = "pnm")]
    refuse_format(
        zenbitmaps::PnmEncoderConfig::new(),
        PixelFormat::RGBAF32_LINEAR,
        bytemuck::cast_slice(&[0.25f32, 0.5, 0.75, 0.5]),
    );
    let p = || {
        PixelFormat::RGBA8_SRGB
            .with_alpha(AlphaMode::Premultiplied)
            .unwrap()
    };
    #[cfg(feature = "pnm")]
    refuse_format(zenbitmaps::PnmEncoderConfig::new(), p(), &[64, 0, 0, 128]);
    #[cfg(feature = "farbfeld")]
    refuse_format(
        zenbitmaps::FarbfeldEncoderConfig::new(),
        p(),
        &[64, 0, 0, 128],
    );
    #[cfg(feature = "bmp")]
    refuse_format(zenbitmaps::BmpEncoderConfig::new(), p(), &[64, 0, 0, 128]);
    #[cfg(feature = "qoi")]
    refuse_format(zenbitmaps::QoiEncoderConfig::new(), p(), &[64, 0, 0, 128]);
    #[cfg(feature = "tga")]
    refuse_format(zenbitmaps::TgaEncoderConfig::new(), p(), &[64, 0, 0, 128]);
    #[cfg(feature = "ico")]
    refuse_format(zenbitmaps::IcoEncoderConfig::new(), p(), &[64, 0, 0, 128]);

    #[cfg(feature = "farbfeld")]
    let linear = PixelFormat::RGB8_SRGB
        .with_transfer(Transfer::Linear)
        .unwrap();
    #[cfg(feature = "farbfeld")]
    refuse_format(
        zenbitmaps::FarbfeldEncoderConfig::new(),
        linear,
        &[20, 80, 140],
    );
}

#[cfg(feature = "pnm")]
#[test]
fn pnm_bgra_keeps_alpha_and_failed_rows_cannot_finish() {
    use zencodec::encode::EncodeDeclaration;
    use zenpixels::PixelFormat;
    let cfg = zenbitmaps::PnmEncoderConfig::new();
    let format = PixelFormat::BGRA8_SRGB;
    let pixels = || PixelView::new(&[140, 80, 20, 42], 1, 1, 4, &format).unwrap();
    let decl = EncodeDeclaration::new(1, 1, format.clone());
    let whole = cfg.clone().encode(pixels()).unwrap();
    let mut rows = cfg.clone().job().row_encoder(&decl).unwrap();
    rows.push_rows(pixels()).unwrap();
    assert_eq!(rows.finish().unwrap().data(), whole.data());
    let raw = zenbitmaps::decode(whole.data(), enough::Unstoppable).unwrap();
    assert_eq!(
        raw.as_view().as_contiguous_bytes().unwrap(),
        &[20, 80, 140, 42]
    );

    let mut rows = cfg.job().row_encoder(&decl).unwrap();
    rows.push_rows(pixels()).unwrap();
    assert!(rows.push_rows(pixels()).is_err());
    assert!(rows.pending_output().is_empty());
    assert!(rows.finish().is_err());
}

#[cfg(feature = "farbfeld")]
#[test]
fn unverified_opaque_storage_cannot_create_transparency() {
    use zenpixels::{AlphaMode, PixelFormat};
    let cfg = zenbitmaps::FarbfeldEncoderConfig::new();
    let format = PixelFormat::RGBA8_SRGB
        .with_alpha(AlphaMode::Opaque)
        .unwrap();
    let view = PixelView::new(&[20, 80, 140, 127], 1, 1, 4, &format).unwrap();
    assert!(cfg.clone().encode(view.clone()).is_err());
    let declaration = zencodec::encode::EncodeDeclaration::new(1, 1, format.clone());
    let mut row = cfg.clone().job().row_encoder(&declaration).unwrap();
    assert!(row.push_rows(view).is_err());
    assert!(row.finish().is_err());
    let view = PixelView::new(&[20, 80, 140, 255], 1, 1, 4, &format).unwrap();
    assert!(cfg.encode(view).is_ok());
}
