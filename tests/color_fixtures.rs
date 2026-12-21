#![cfg(any(
    feature = "pnm",
    feature = "farbfeld",
    feature = "qoi",
    feature = "tga",
    feature = "hdr"
))]
use enough::Unstoppable;
use zenbitmaps::decode;
use zenpixels::PixelFormat;

#[cfg(feature = "pnm")]
const DEEP_RGBA: [u16; 24] = [
    0, 6406, 65535, 64, 65535, 32800, 6406, 65535, 1473, 2627, 5830, 0, 32735, 47085, 961, 22101,
    58424, 2691, 45227, 64, 8136, 8200, 8264, 8328,
];

#[cfg(feature = "pnm")]
#[test]
fn pam_normalizes_to_the_netpbm_full_range_rgba_words() {
    let expected: Vec<_> = DEEP_RGBA.into_iter().flat_map(u16::to_ne_bytes).collect();
    for file in [
        &include_bytes!("fixtures/p7-rgba-max1023.pam")[..],
        &include_bytes!("fixtures/p7-deep-rgba.pam")[..],
    ] {
        let decoded = decode(file, Unstoppable).unwrap();
        let view = decoded.as_view();
        assert_eq!((view.width(), view.height()), (3, 2));
        assert_eq!(view.format(), &PixelFormat::RGBA16_SRGB);
        assert_eq!(decoded.as_view().as_contiguous_bytes().unwrap(), expected);
    }
}

#[cfg(feature = "pnm")]
#[test]
fn pam_cmyk_is_not_misread_as_rgba() {
    let file =
        b"P7\nWIDTH 1\nHEIGHT 1\nDEPTH 4\nMAXVAL 255\nTUPLTYPE CMYK\nENDHDR\n\x01\x02\x03\x04";
    let error = decode(file, Unstoppable).unwrap_err();
    assert!(matches!(
        error.error(),
        zenbitmaps::BitmapError::UnsupportedVariant(..)
    ));
}

#[cfg(feature = "farbfeld")]
#[cfg(feature = "zencodec")]
#[test]
fn an_exact_color_preference_beats_an_earlier_layout_only_match() {
    use std::borrow::Cow;
    use zencodec::decode::{Decode, DecodeJob, DecoderConfig};

    let file = include_bytes!("fixtures/rgba16-odd.ff");
    let preferred = [PixelFormat::RGBAF32_LINEAR, PixelFormat::RGBA16_SRGB];
    let got = zenbitmaps::FarbfeldDecoderConfig::new()
        .job()
        .decoder(Cow::Borrowed(file), &preferred)
        .unwrap()
        .decode()
        .unwrap();
    assert_eq!(got.pixel_format(), &PixelFormat::RGBA16_SRGB);
}

#[cfg(feature = "pnm")]
#[test]
fn pfm_reads_netpbm_float_words_in_display_order() {
    let expected: [u32; 18] = [
        0, 0x3e808081, 0x3f800000, 0x3c40c0c2, 0x3d50d0d2, 0x3e048485, 0x3e44c4c6, 0x3b808081,
        0x3f7eff00, 0x3f7afafc, 0x3f66e6e8, 0x3f48c8ca, 0x3d909091, 0x3e40c0c2, 0x3f008081,
        0x3f75f5f7, 0x3ec8c8ca, 0x3e48c8ca,
    ];
    let decoded = decode(include_bytes!("fixtures/pfm-asymmetric.pfm"), Unstoppable).unwrap();
    let view = decoded.as_view();
    assert_eq!((view.width(), view.height()), (3, 2));
    assert_eq!(view.format(), &PixelFormat::RGBF32_LINEAR);
    assert_eq!(
        decoded.as_view().as_contiguous_bytes().unwrap(),
        expected.map(u32::to_ne_bytes).as_flattened()
    );
}

#[cfg(feature = "farbfeld")]
#[test]
fn farbfeld_keeps_all_imagemagick_words_including_transparent_rgb() {
    let expected: [u16; 24] = [
        0, 100, 65535, 1, 65535, 32768, 100, 65535, 23, 41, 91, 0, 511, 735, 15, 345, 912, 42, 706,
        1, 127, 128, 129, 130,
    ];
    let decoded = decode(include_bytes!("fixtures/rgba16-odd.ff"), Unstoppable).unwrap();
    assert_eq!((decoded.width(), decoded.height()), (3, 2));
    assert_eq!(decoded.format(), &PixelFormat::RGBA16_SRGB);
    let bytes = expected.map(u16::to_ne_bytes);
    assert_eq!(
        decoded.as_view().as_contiguous_bytes().unwrap(),
        bytes.as_flattened()
    );
    let owned = decoded.into_owned().unwrap();
    assert_eq!(owned.format(), &PixelFormat::RGBA16_SRGB);
    assert_eq!(owned.as_view().row(1), &bytes.as_flattened()[24..]);
}

#[cfg(any(feature = "tga", feature = "qoi"))]
fn assert_odd_rgba(file: &[u8]) {
    let expected = [
        180, 89, 32, 255, 44, 188, 123, 17, 52, 32, 240, 0, 12, 120, 170, 254, 11, 222, 33, 90,
        213, 131, 9, 1,
    ];
    let decoded = decode(file, Unstoppable).unwrap();
    assert_eq!((decoded.width(), decoded.height()), (3, 2));
    assert_eq!(decoded.format(), &PixelFormat::RGBA8_SRGB);
    assert_eq!(decoded.as_view().as_contiguous_bytes().unwrap(), expected);
}

#[cfg(feature = "qoi")]
#[test]
fn qoi_keeps_the_imagemagick_and_ffmpeg_rgba_samples() {
    assert_odd_rgba(include_bytes!("fixtures/rgba8-odd.qoi"));
}

#[cfg(feature = "qoi")]
#[test]
fn qoi_linear_header_changes_color_interpretation_without_changing_samples() {
    let file = include_bytes!("fixtures/rgba8-odd.qoi");
    let mut linear = file.to_vec();
    linear[13] = 1;
    let decoded = decode(&linear, Unstoppable).unwrap();
    assert_eq!(
        decoded.as_view().as_contiguous_bytes().unwrap(),
        decode(file, Unstoppable)
            .unwrap()
            .as_view()
            .as_contiguous_bytes()
            .unwrap()
    );
    let view = decoded.as_view();
    assert_eq!(view.format().transfer(), Some(zenpixels::Transfer::Linear));
}

#[cfg(feature = "qoi")]
#[test]
fn qoi_hash_state_keeps_alpha_and_indexes_run_and_index_pixels() {
    for (channels, chunks, expected) in [
        (
            3,
            &b"\xff\x03\x04\x05\x06\xfe\x5a\x5b\x5c\x02"[..],
            &[3, 4, 5, 90, 91, 92, 3, 4, 5][..],
        ),
        (
            4,
            &b"\xc0\xfe\x01\x02\x03\x35"[..],
            &[0, 0, 0, 255, 1, 2, 3, 255, 0, 0, 0, 255][..],
        ),
        (
            4,
            &b"\xff\x03\x00\x00\x05\x01\x00"[..],
            &[3, 0, 0, 5, 0, 0, 0, 0, 0, 0, 0, 0][..],
        ),
    ] {
        let mut file = b"qoif\0\0\0\x01\0\0\0\x03".to_vec();
        file.extend_from_slice(&[channels, 0]);
        file.extend_from_slice(chunks);
        file.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 1]);
        let output =
            zenbitmaps::decode_qoi(&file, &zenbitmaps::QoiDecoderConfig::new(), Unstoppable)
                .unwrap();
        assert_eq!(output.as_view().as_contiguous_bytes().unwrap(), expected);

        #[cfg(feature = "zencodec")]
        {
            use std::borrow::Cow;
            use zencodec::decode::{Decode, DecodeJob, DecoderConfig, StreamingDecode};
            use zencodec_io::{CollectSink, drive_from_slice};
            let job = || zenbitmaps::QoiDecoderConfig::new().job();
            let whole = job()
                .decoder(Cow::Borrowed(&file), &[])
                .unwrap()
                .decode()
                .unwrap();
            assert_eq!(whole.pixels().as_contiguous_bytes().unwrap(), expected);
            let mut pull = job().streaming_decoder(Cow::Borrowed(&file), &[]).unwrap();
            let mut pixels = Vec::new();
            while let Some((_, view)) = pull.next_batch().unwrap() {
                pixels.extend_from_slice(view.as_contiguous_bytes().unwrap());
            }
            assert_eq!(pixels, expected);

            let mut incremental = job().dyn_incremental_decoder(&[]).unwrap();
            let mut sink = CollectSink::new();
            drive_from_slice(&mut *incremental, &file, &mut sink, None, 1).unwrap();
            assert_eq!(sink.bytes(), expected);
        }
    }
}

#[cfg(feature = "tga")]
#[test]
fn tga_right_origin_delivers_the_ffmpeg_rgba_samples() {
    assert_odd_rgba(include_bytes!("fixtures/rgba8-right-origin.tga"));
}

#[cfg(feature = "hdr")]
#[test]
fn hdr_preserves_linear_midpoints_after_exposure_correction() {
    let expected = [
        0.05078125f32,
        0.05859375,
        0.06640625,
        8.03125,
        2.03125,
        4.03125,
        0.0,
        0.0,
        0.0,
    ];
    let decoded = decode(include_bytes!("fixtures/hdr-exponents.hdr"), Unstoppable).unwrap();
    assert_eq!((decoded.width(), decoded.height()), (3, 1));
    assert_eq!(decoded.format(), &PixelFormat::RGBF32_LINEAR);
    assert_eq!(
        decoded.as_view().as_contiguous_bytes().unwrap(),
        expected.map(f32::to_ne_bytes).as_flattened()
    );
}

#[test]
fn tga_detection_accepts_grayscale_alpha_and_wide_palette_indices() {
    use zenbitmaps::{ImageFormat, detect_format};
    let mut header = [0u8; 18];
    header[2] = 3;
    header[12] = 1;
    header[14] = 1;
    header[16] = 16;
    header[17] = 0x28;
    assert_eq!(detect_format(&header), Some(ImageFormat::Tga));

    header[1] = 1;
    header[2] = 1;
    header[3..5].copy_from_slice(&258u16.to_le_bytes());
    header[5] = 1;
    header[7] = 32;
    assert_eq!(detect_format(&header), Some(ImageFormat::Tga));
}
