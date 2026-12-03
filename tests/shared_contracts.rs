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
    let bytes = [1, 2, 3, 4, 5, 6, 255, 255, 255, 7, 8, 9, 10, 11, 12];
    let pixels = || PixelView::new(&bytes, 2, 2, 9, &formats::RGB8_SRGB).unwrap();
    check(PnmEncoderConfig::new(), PnmDecoderConfig::new(), pixels());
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
    #[cfg(feature = "hdr")]
    {
        let bytes: Vec<u8> = [
            0.25f32, 0.5, 0.75, 1.0, 0.125, 2.0, 99.0, 99.0, 99.0, 0.5, 0.25, 1.0, 2.0, 4.0, 8.0,
        ]
        .iter()
        .flat_map(|v| v.to_ne_bytes())
        .collect();
        check(
            HdrEncoderConfig::new(),
            HdrDecoderConfig::new(),
            PixelView::new(&bytes, 2, 2, 36, &formats::RGBF32_LINEAR).unwrap(),
        );
    }
}
