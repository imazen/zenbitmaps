#![cfg(feature = "pnm")]
#[path = "support/pixels.rs"]
mod pixel_fixtures;

use enough::Unstoppable;
use zenbitmaps::decode;
#[cfg(feature = "zencodec")]
use zenpixels::PixelFormat;
use zenpixels::SampleLayout;

#[test]
fn pam_preserves_standard_bilevel_alpha_and_deep_alpha_tuples() {
    let black_and_white = b"P7\nWIDTH 3\nHEIGHT 1\nDEPTH 2\nMAXVAL 1\nTUPLTYPE BLACKANDWHITE_ALPHA\nENDHDR\n\0\0\x01\x01\x01\0";
    let gray_alpha = b"P7\nWIDTH 3\nHEIGHT 1\nDEPTH 2\nMAXVAL 1023\nTUPLTYPE GRAYSCALE_ALPHA\nENDHDR\n\0\x64\x02\0\x03\xff\x03\xff\0\0\0\0";
    let expected_u16 = [6406u16, 32800, 65535, 65535, 0, 0].map(u16::to_ne_bytes);
    for (file, layout, expected, samples) in [
        (
            &black_and_white[..],
            zenpixels::SampleLayout::GRAYA8,
            &[0, 0, 255, 255, 255, 0][..],
            SampleLayout::GRAYA8,
        ),
        (
            &gray_alpha[..],
            zenpixels::SampleLayout::GRAYA16,
            expected_u16.as_flattened(),
            SampleLayout::GRAYA16,
        ),
    ] {
        let decoded = decode(file, Unstoppable).unwrap();
        let format = decoded.format();
        assert_eq!(format.layout(), samples);
        assert_eq!(format.alpha(), zenpixels::AlphaMode::Straight);
        assert_eq!(decoded.as_view().as_contiguous_bytes().unwrap(), expected);

        let encoded = crate::pixel_fixtures::encode_pam(
            decoded.as_view().as_contiguous_bytes().unwrap(),
            3,
            1,
            layout,
            Unstoppable,
        )
        .unwrap();
        assert!(
            encoded
                .windows(b"TUPLTYPE GRAYSCALE_ALPHA".len())
                .any(|bytes| bytes == b"TUPLTYPE GRAYSCALE_ALPHA")
        );
        let roundtrip = decode(&encoded, Unstoppable).unwrap();
        assert_eq!(roundtrip.format(), format);
        assert_eq!(roundtrip.as_view().as_contiguous_bytes().unwrap(), expected);
        #[cfg(feature = "zencodec")]
        {
            use zenbitmaps::PnmEncoderConfig;
            use zencodec::encode::{
                EncodeDeclaration, EncodeJob, Encoder, EncoderConfig, RowEncoder,
            };
            let view = decoded.as_view();
            let job = || PnmEncoderConfig::new().job();
            let direct = job().encoder().unwrap().encode(view.clone()).unwrap();
            let mut stream = job()
                .row_encoder(&EncodeDeclaration::new(3, 1, format.clone()))
                .unwrap();
            stream.push_rows(view).unwrap();
            assert_eq!(stream.finish().unwrap().data(), direct.data());
            check_decode_paths(file, format, expected);
        }
    }
}

#[test]
fn pam_rejects_invalid_maxvals_and_unidentified_two_channel_tuples() {
    for file in [
        &b"P7\nWIDTH 1\nHEIGHT 1\nDEPTH 2\nMAXVAL 0\nTUPLTYPE GRAYSCALE_ALPHA\nENDHDR\n\0\0"[..],
        &b"P7\nWIDTH 1\nHEIGHT 1\nDEPTH 2\nMAXVAL 65536\nTUPLTYPE GRAYSCALE_ALPHA\nENDHDR\n\0\0\0\0"[..],
        &b"P7\nWIDTH 1\nHEIGHT 1\nDEPTH 2\nMAXVAL 255\nTUPLTYPE BLACKANDWHITE_ALPHA\nENDHDR\n\0\0"[..],
        &b"P7\nWIDTH 1\nHEIGHT 1\nDEPTH 2\nMAXVAL 255\nTUPLTYPE NORMAL_XY\nENDHDR\n\0\0"[..],
    ] {
        assert!(decode(file, Unstoppable).is_err());
    }
}

#[cfg(feature = "zencodec")]
#[test]
fn pnm_rgb_transfer_matches_preflight_on_owned_and_incremental_paths() {
    let bytes = b"P6\n2 1\n255\n\x14\x50\x8c\xb4\x28\x64";
    check_decode_paths(bytes, &PixelFormat::RGB8_SRGB, &bytes[bytes.len() - 6..]);
}

#[cfg(feature = "zencodec")]
fn check_decode_paths(file: &[u8], format: &PixelFormat, expected: &[u8]) {
    use std::borrow::Cow;
    use zenbitmaps::PnmDecoderConfig;
    use zencodec::decode::{Decode, DecodeJob, DecoderConfig, DynDecoderConfig};
    use zencodec_io::{CollectSink, drive_from_slice};

    let job = || PnmDecoderConfig::new().job();
    let preflight = job().output_info(file).unwrap();
    assert_eq!(preflight.native_format, *format);

    let concrete = job()
        .decoder(Cow::Borrowed(file), &[])
        .unwrap()
        .decode()
        .unwrap();
    assert_eq!(concrete.pixel_format(), format);
    assert_eq!(concrete.pixels().as_contiguous_bytes().unwrap(), expected);

    let erased = PnmDecoderConfig::new()
        .dyn_job()
        .into_decoder(Cow::Borrowed(file), &[])
        .unwrap()
        .decode()
        .unwrap();
    assert_eq!(erased.pixel_format(), format);
    assert_eq!(erased.pixels().as_contiguous_bytes().unwrap(), expected);

    let mut decoder = job().dyn_incremental_decoder(&[]).unwrap();
    let mut sink = CollectSink::new();
    let (info, _) = drive_from_slice(&mut *decoder, file, &mut sink, None, 9).unwrap();
    assert_eq!(info.native_format, *format);
    assert_eq!(sink.bytes(), expected);

    let mut sink = CollectSink::new();
    let info = job()
        .push_decoder(Cow::Borrowed(file), &mut sink, &[])
        .unwrap();
    assert_eq!(info.native_format, *format);
    assert_eq!(sink.bytes(), expected);
}

#[cfg(feature = "zencodec")]
#[test]
fn pam_expands_gray_alpha_without_losing_color_under_transparency() {
    use std::borrow::Cow;
    use zenbitmaps::PnmDecoderConfig;
    use zencodec::decode::{Decode, DecodeJob, DecoderConfig};
    use zencodec_io::{CollectSink, drive_from_slice};

    let eight = b"P7\nWIDTH 2\nHEIGHT 1\nDEPTH 2\nMAXVAL 255\nTUPLTYPE GRAYSCALE_ALPHA\nENDHDR\n\x45\0\x19\x73";
    let sixteen = b"P7\nWIDTH 2\nHEIGHT 1\nDEPTH 2\nMAXVAL 65535\nTUPLTYPE GRAYSCALE_ALPHA\nENDHDR\n\x45\x23\0\0\x19\x42\x73\x12";
    let rgba16 =
        [0x4523u16, 0x4523, 0x4523, 0, 0x1942, 0x1942, 0x1942, 0x7312].map(u16::to_ne_bytes);
    for (file, format, samples) in [
        (
            &eight[..],
            PixelFormat::BGRA8_SRGB,
            &[0x45, 0x45, 0x45, 0, 0x19, 0x19, 0x19, 0x73][..],
        ),
        (
            &sixteen[..],
            PixelFormat::RGBA16_SRGB,
            rgba16.as_flattened(),
        ),
    ] {
        let preferences = [format.clone()];
        let job = || PnmDecoderConfig::new().job();
        let full = job()
            .decoder(Cow::Borrowed(file), &preferences)
            .unwrap()
            .decode()
            .unwrap();
        assert_eq!(full.pixel_format(), &format);
        assert_eq!(full.pixels().as_contiguous_bytes().unwrap(), samples);

        let mut decoder = job().dyn_incremental_decoder(&preferences).unwrap();
        let mut sink = CollectSink::new();
        let (info, _) = drive_from_slice(&mut *decoder, file, &mut sink, None, 9).unwrap();
        assert_eq!(info.native_format, format);
        assert_eq!(sink.bytes(), samples);
    }
}

#[cfg(feature = "inventory")]
#[test]
fn pam_inventory_accounts_for_both_bytes_of_each_deep_sample() {
    use zenbitmaps::PnmDecoderConfig;
    use zencodec::ResourceLimits;
    use zencodec::decode::{DecodeJob, DecoderConfig};

    let file = b"P7\nWIDTH 1\nHEIGHT 1\nDEPTH 2\nMAXVAL 65535\nTUPLTYPE GRAYSCALE_ALPHA\nENDHDR\n\x45\x23\0\0";
    let inventory = PnmDecoderConfig::new()
        .job()
        .with_limits(ResourceLimits::none().with_max_memory(3))
        .inventory(file)
        .unwrap();
    assert!(inventory.parts().iter().any(|part| {
        part.detail()
            .is_some_and(|detail| detail.contains("output size 4 bytes exceeds memory limit 3"))
    }));
}

#[test]
fn pam_header_whitespace_is_shared_by_display_and_code_decoders() {
    let data =
        b"P7\nWIDTH\t2\nHEIGHT\t1\nDEPTH\t1\nMAXVAL\t255\nTUPLTYPE\tGRAYSCALE\nENDHDR\n\x45\x83";
    let info = zenbitmaps::pnm::inspect_pam(data).unwrap();
    assert_eq!(info.tuple_type(), "GRAYSCALE");
    assert_eq!(
        decode(data, Unstoppable)
            .unwrap()
            .as_view()
            .as_contiguous_bytes()
            .unwrap(),
        &[0x45, 0x83]
    );
    let (codes_info, codes) = zenbitmaps::pnm::decode_pam_codes(data, None, Unstoppable).unwrap();
    assert_eq!(codes_info, info);
    assert_eq!(codes.as_view().row(0), &[0x45, 0x83]);
}

#[test]
fn pam_named_tuple_keeps_exact_codes_and_joins_tuple_lines() {
    use zenpixels::{ChannelOrder, ColorSpace};

    let data = b"P7\nWIDTH 1\nHEIGHT 1\nDEPTH 5\nMAXVAL 1023\nTUPLTYPE\tMULTI SPECTRAL\nTUPLTYPE calibrated v2\nENDHDR\n\x00\0\x00\x64\x01\x01\x02\0\x03\xff";
    let (info, codes) = zenbitmaps::pnm::decode_pam_codes(data, None, Unstoppable).unwrap();
    assert_eq!(info.depth(), 5);
    assert_eq!(info.maxval(), 1023);
    assert_eq!(info.tuple_type(), "MULTI SPECTRAL calibrated v2");
    assert_eq!(info.raster_offset(), data.len() - 10);
    assert_eq!(codes.format().order(), ChannelOrder::Generic(5));
    assert!(matches!(
        codes.format().color(),
        ColorSpace::Untagged { .. }
    ));
    assert_eq!(
        codes.as_view().row(0),
        [0u16, 100, 257, 512, 1023]
            .map(u16::to_ne_bytes)
            .as_flattened(),
    );
    let encoded = zenbitmaps::pnm::encode_pam_codes(
        codes.as_view(),
        info.maxval(),
        info.tuple_type(),
        Unstoppable,
    )
    .unwrap();
    let (encoded_info, encoded_codes) =
        zenbitmaps::pnm::decode_pam_codes(&encoded, None, Unstoppable).unwrap();
    assert_eq!(encoded_info.tuple_type(), info.tuple_type());
    assert_eq!(encoded_codes.as_view().row(0), codes.as_view().row(0));
    assert_eq!(
        &encoded[encoded_info.raster_offset()..],
        &data[info.raster_offset()..]
    );
    assert!(
        zenbitmaps::pnm::encode_pam_codes(codes.as_view(), 1022, info.tuple_type(), Unstoppable)
            .is_err()
    );
    assert!(zenbitmaps::pnm::decode_pam_codes(&data[..data.len() - 1], None, Unstoppable).is_err());
}

#[test]
fn wide_pam_tuples_use_exact_single_channel_rows() {
    use zenbitmaps::pnm::{decode_pam_codes, encode_pam_code_rows};

    let mut data =
        b"P7\nWIDTH 2\nHEIGHT 2\nDEPTH 257\nMAXVAL 4095\nTUPLTYPE SPECTRAL\nENDHDR\n".to_vec();
    let codes: Vec<u16> = (0..1028).map(|i| (i * 253) as u16 % 4096).collect();
    for &value in &codes {
        data.extend_from_slice(&value.to_be_bytes());
    }
    let (info, buffer) = decode_pam_codes(&data, None, Unstoppable).unwrap();
    assert_eq!((info.width(), info.height(), info.depth()), (2, 2, 257));
    let view = buffer.as_view();
    assert_eq!((view.width(), view.height()), (514, 2));
    for y in 0..2 {
        for (&bytes, &code) in view
            .row(y)
            .as_chunks::<2>()
            .0
            .iter()
            .zip(&codes[y as usize * 514..])
        {
            assert_eq!(u16::from_ne_bytes(bytes), code);
        }
    }
    assert_eq!(
        encode_pam_code_rows(
            view.clone(),
            info.depth(),
            info.maxval(),
            info.tuple_type(),
            Unstoppable
        )
        .unwrap(),
        data
    );
    assert!(encode_pam_code_rows(view, 256, 4095, "SPECTRAL", Unstoppable).is_err());
}

#[test]
fn arbitrary_pam_sequence_keeps_exact_codes_and_advances_by_frame() {
    use zenbitmaps::pnm::decode_pam_next_codes;

    let first = b"P7\nWIDTH 1\nHEIGHT 1\nDEPTH 3\nMAXVAL 200\nTUPLTYPE SENSOR TRIPLET\nENDHDR\n\x0a\x20\x0d";
    let second = b"P7\nWIDTH 1\nHEIGHT 1\nDEPTH 1\nMAXVAL 65535\nTUPLTYPE SCALAR\nENDHDR\n\x12\x34";
    let sequence = [first.as_slice(), second.as_slice()].concat();
    let mut cursor = sequence.as_slice();
    let (info, pixels) = decode_pam_next_codes(&mut cursor, None, Unstoppable)
        .unwrap()
        .unwrap();
    assert_eq!(info.tuple_type(), "SENSOR TRIPLET");
    assert_eq!(pixels.row(0), [10, 32, 13]);
    assert_eq!(cursor, second);
    let (_, pixels) = decode_pam_next_codes(&mut cursor, None, Unstoppable)
        .unwrap()
        .unwrap();
    assert_eq!(pixels.row(0), 0x1234u16.to_ne_bytes());
    assert!(
        decode_pam_next_codes(&mut cursor, None, Unstoppable)
            .unwrap()
            .is_none()
    );

    let mut truncated = &second[..second.len() - 1];
    assert!(decode_pam_next_codes(&mut truncated, None, Unstoppable).is_err());
    assert_eq!(truncated, &second[..second.len() - 1]);
}
