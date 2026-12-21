#![cfg(feature = "pnm")]
use enough::Unstoppable;
use zenbitmaps::{PnmEncoderConfig, PnmVariant, decode, encode_pnm};
use zenpixels::{PixelFormat, PixelView};

static GRAY8: PixelFormat = PixelFormat::GRAY8_SRGB;
static GRAY16: PixelFormat = PixelFormat::GRAY16_SRGB;
static RGB8: PixelFormat = PixelFormat::RGB8_SRGB;

const BW: [u8; 20] = [
    0, 255, 255, 0, 255, 0, 255, 255, 0, 99, 255, 0, 0, 255, 0, 255, 255, 0, 255, 99,
];

#[test]
fn pbm_polarity_and_row_padding_are_exact() {
    let pixels = PixelView::new(&BW, 9, 2, 10, &GRAY8).unwrap();
    for (variant, expected) in [
        (
            PnmVariant::PlainPbm,
            &b"P1\n9 2\n1 0 0 1 0 1 0 0 1\n0 1 1 0 1 0 0 1 0\n"[..],
        ),
        (PnmVariant::PackedPbm, &b"P4\n9 2\n\x94\x80\x69\x00"[..]),
    ] {
        let file = encode_pnm(
            pixels.clone(),
            &PnmEncoderConfig::new().with_variant(variant),
            Unstoppable,
        )
        .unwrap();
        assert_eq!(file, expected);
        let decoded = decode(&file, Unstoppable).unwrap();
        assert_eq!(
            decoded.as_view().as_contiguous_bytes().unwrap(),
            [&BW[..9], &BW[10..19]].concat()
        );
    }
}

#[test]
fn plain_gray_and_rgb_keep_integer_depth_and_wrap_lines() {
    for (variant, format, w, channels, magic) in [
        (PnmVariant::PlainPgm, PixelFormat::GRAY8_SRGB, 24, 1, '2'),
        (PnmVariant::PlainPgm, PixelFormat::GRAY16_SRGB, 24, 1, '2'),
        (PnmVariant::PlainPpm, PixelFormat::RGB8_SRGB, 8, 3, '3'),
        (PnmVariant::PlainPpm, PixelFormat::RGB16_SRGB, 8, 3, '3'),
    ] {
        let wide = format.layout().bytes_per_pixel() == channels * 2;
        let narrow: [u8; 24] = std::array::from_fn(|i| (i * 73) as u8);
        let deep: [[u8; 2]; 24] = std::array::from_fn(|i| ((i * 15073) as u16).to_ne_bytes());
        let samples = if wide {
            deep.as_flattened()
        } else {
            narrow.as_slice()
        };
        let maxval = if wide { 65535 } else { 255 };
        let pixels = PixelView::new(samples, w, 1, samples.len(), &format).unwrap();
        let file = encode_pnm(
            pixels,
            &PnmEncoderConfig::new().with_variant(variant),
            Unstoppable,
        )
        .unwrap();
        let text = std::str::from_utf8(&file).unwrap();
        assert!(text.starts_with(&format!("P{magic}\n{w} 1\n{maxval}\n")));
        assert!(text.lines().all(|line| line.len() <= 70));
        assert_eq!(
            decode(&file, Unstoppable)
                .unwrap()
                .as_view()
                .as_contiguous_bytes()
                .unwrap(),
            samples
        );
    }
}

#[test]
fn pbm_accepts_full_scale_u16_and_rejects_non_bilevel_values() {
    for variant in [PnmVariant::PlainPbm, PnmVariant::PackedPbm] {
        let samples = [0, u16::MAX, 0].map(u16::to_ne_bytes);
        let view = PixelView::new(samples.as_flattened(), 3, 1, 6, &GRAY16).unwrap();
        let encoded = encode_pnm(
            view,
            &PnmEncoderConfig::new().with_variant(variant),
            Unstoppable,
        )
        .unwrap();
        assert_eq!(
            decode(&encoded, Unstoppable)
                .unwrap()
                .as_view()
                .as_contiguous_bytes()
                .unwrap(),
            [0, 255, 0]
        );

        let gray = PixelView::new(&[0, 128, 0], 3, 1, 3, &GRAY8).unwrap();
        assert!(
            encode_pnm(
                gray,
                &PnmEncoderConfig::new().with_variant(variant),
                Unstoppable
            )
            .is_err()
        );
        let rgb = PixelView::new(&[0, 0, 0], 1, 1, 3, &RGB8).unwrap();
        assert!(
            encode_pnm(
                rgb,
                &PnmEncoderConfig::new().with_variant(variant),
                Unstoppable
            )
            .is_err()
        );
    }
}

#[cfg(feature = "zencodec")]
#[test]
fn configured_pnm_variant_streams_the_same_as_standalone_and_one_shot() {
    use zenbitmaps::PnmEncoderConfig;
    use zencodec::encode::{EncodeDeclaration, EncodeJob, Encoder, EncoderConfig, RowEncoder};

    let rgb = [12, 24, 90, 2, 3, 4, 78, 56, 90, 237, 255, 1];
    for (variant, desc, width, stride, bytes) in [
        (
            PnmVariant::PlainPbm,
            PixelFormat::GRAY8_SRGB,
            9,
            10,
            &BW[..],
        ),
        (
            PnmVariant::PlainPgm,
            PixelFormat::GRAY8_SRGB,
            9,
            10,
            &BW[..],
        ),
        (PnmVariant::PlainPpm, PixelFormat::RGB8_SRGB, 2, 6, &rgb[..]),
        (
            PnmVariant::PackedPbm,
            PixelFormat::GRAY8_SRGB,
            9,
            10,
            &BW[..],
        ),
    ] {
        let view = PixelView::new(bytes, width, 2, stride, &desc).unwrap();
        let config = PnmEncoderConfig::new().with_variant(variant);
        let expected = encode_pnm(view.clone(), &config, Unstoppable).unwrap();
        let direct = config
            .clone()
            .job()
            .encoder()
            .unwrap()
            .encode(view)
            .unwrap();
        assert_eq!(direct.data(), expected);
        let declaration = EncodeDeclaration::new(width, 2, desc.clone());
        let mut enc = config.clone().job().row_encoder(&declaration).unwrap();
        assert!(!enc.pending_output().is_empty());
        for row in bytes.chunks_exact(stride) {
            enc.push_rows(PixelView::new(row, width, 1, stride, &desc).unwrap())
                .unwrap();
        }
        assert_eq!(enc.finish().unwrap().data(), expected);

        let wrong = EncodeDeclaration::new(width, 2, PixelFormat::RGBA8_SRGB);
        assert!(config.job().plan_encode(&wrong).is_err());
    }
}

#[cfg(feature = "zencodec")]
#[test]
fn explicit_pnm_variants_enforce_job_limits() {
    use zenbitmaps::PnmEncoderConfig;
    use zencodec::ResourceLimits;
    use zencodec::encode::{EncodeDeclaration, EncodeJob, Encoder, EncoderConfig, RowEncoder};

    let pixels = PixelView::new(&BW, 9, 2, 10, &GRAY8).unwrap();
    let cfg = PnmEncoderConfig::new().with_variant(PnmVariant::PlainPgm);
    let too_wide = ResourceLimits::none().with_max_width(8);
    let err = cfg
        .clone()
        .job()
        .with_limits(too_wide)
        .encoder()
        .unwrap()
        .encode(pixels.clone())
        .unwrap_err();
    assert!(err.to_string().contains("exceeds limit"));
    let decl = EncodeDeclaration::new(9, 2, GRAY8.clone());
    assert!(
        cfg.clone()
            .job()
            .with_limits(too_wide)
            .plan_encode(&decl)
            .is_err()
    );

    let small_output = ResourceLimits::none().with_max_output(12);
    let mut stream = cfg
        .job()
        .with_limits(small_output)
        .row_encoder(&decl)
        .unwrap();
    assert!(stream.push_rows(pixels).is_err());
    assert!(stream.pending_output().is_empty());
}

#[test]
fn pfm_writer_preserves_values_with_both_orders_and_scale_conventions() {
    use zenbitmaps::{PfmByteOrder, PfmOptions, PfmScaleConvention, PnmDecoderConfig, decode_pnm};
    use zenpixels::{PixelFormat, PixelView};

    let bits = [0.125f32, 0.375, 0.625, 0.875].map(f32::to_ne_bytes);
    let format = PixelFormat::GRAYF32_LINEAR;
    let view = PixelView::from_bytes(bits.as_flattened(), 2, 2, &format).unwrap();
    for (order, convention, header, first) in [
        (
            PfmByteOrder::LittleEndian,
            PfmScaleConvention::Multiply,
            &b"Pf\n2 2\n-2.0\n"[..],
            0.3125f32.to_le_bytes(),
        ),
        (
            PfmByteOrder::BigEndian,
            PfmScaleConvention::Netpbm,
            &b"Pf\n2 2\n2.0\n"[..],
            1.25f32.to_be_bytes(),
        ),
    ] {
        let options = PfmOptions::new()
            .with_byte_order(order)
            .with_scale_convention(convention)
            .try_with_scale(2.0)
            .unwrap();
        let encoded = encode_pnm(
            view.clone(),
            &PnmEncoderConfig::new().with_pfm_options(options),
            enough::Unstoppable,
        )
        .unwrap();
        let payload = encoded.strip_prefix(header).unwrap();
        assert_eq!(payload[..4], first);
        let decoded = decode_pnm(
            &encoded,
            &PnmDecoderConfig::new().with_pfm_scale_convention(convention),
            enough::Unstoppable,
        )
        .unwrap();
        assert_eq!(
            decoded.as_view().as_contiguous_bytes().unwrap(),
            bits.as_flattened()
        );
    }
}

#[cfg(feature = "zencodec")]
#[test]
fn pfm_with_scale_matches_one_shot_and_buffered_rows() {
    use zenbitmaps::{
        PfmByteOrder, PfmOptions, PfmScaleConvention, PnmDecoderConfig, PnmEncoderConfig,
    };
    use zencodec::decode::{DecodeJob, DecoderConfig};
    use zencodec::encode::{EncodeDeclaration, EncodeJob, Encoder, EncoderConfig, RowEncoder};
    use zencodec_io::{CollectSink, drive_from_slice};
    use zenpixels::{PixelFormat, PixelView};

    let data = [0.125f32, 0.375, 0.625, 0.875].map(f32::to_ne_bytes);
    let format = PixelFormat::GRAYF32_LINEAR;
    let view = PixelView::from_bytes(data.as_flattened(), 2, 2, &format).unwrap();
    let options = PfmOptions::new()
        .with_byte_order(PfmByteOrder::BigEndian)
        .with_scale_convention(PfmScaleConvention::Netpbm)
        .try_with_scale(2.0)
        .unwrap();
    let job = || PnmEncoderConfig::new().with_pfm_options(options).job();
    let direct = job().encoder().unwrap().encode(view.clone()).unwrap();
    let mut rows = job()
        .row_encoder(&EncodeDeclaration::new(2, 2, format.clone()))
        .unwrap();
    rows.push_rows(view).unwrap();
    assert_eq!(rows.finish().unwrap().data(), direct.data());
    let mut incremental = PnmDecoderConfig::new()
        .with_pfm_scale_convention(PfmScaleConvention::Netpbm)
        .job()
        .dyn_incremental_decoder(&[])
        .unwrap();
    let mut sink = CollectSink::new();
    let (info, _) = drive_from_slice(&mut *incremental, direct.data(), &mut sink, None, 5).unwrap();
    assert_eq!(info.native_format, format);
    assert_eq!(sink.bytes(), data.as_flattened());
}

#[test]
fn netpbm_keeps_wire_codes_and_explicit_transfer() {
    use zenbitmaps::{
        PnmDecoderConfig, PnmIntegerOptions, PnmSamplePolicy, PnmTransfer, decode_pnm, pnm,
    };
    use zenpixels::{PixelFormat, PixelView, Transfer};
    let src = [0u16, 16384, 32768, 65535].map(u16::to_ne_bytes);
    let format = PixelFormat::GRAY16_SRGB
        .with_transfer(Transfer::Bt709)
        .unwrap();
    let view = PixelView::from_bytes(src.as_flattened(), 2, 2, &format).unwrap();
    let options = PnmIntegerOptions::new()
        .with_maxval(core::num::NonZeroU16::new(1023).unwrap())
        .with_sample_policy(PnmSamplePolicy::Round)
        .with_transfer(PnmTransfer::Bt709);
    for variant in [PnmVariant::PlainPgm, PnmVariant::BinaryPgm, PnmVariant::Pam] {
        let bytes = encode_pnm(
            view.clone(),
            &PnmEncoderConfig::new()
                .with_variant(variant)
                .with_integer_options(options),
            enough::Unstoppable,
        )
        .unwrap();
        let (codes, maxval) = pnm::decode_codes(&bytes, None, enough::Unstoppable).unwrap();
        assert_eq!(maxval, 1023);
        let expected = [0u16, 256, 512, 1023].map(u16::to_ne_bytes);
        assert_eq!(
            codes.as_view().as_contiguous_bytes().unwrap(),
            expected.as_flattened()
        );
        let raster = decode_pnm(
            &bytes,
            &PnmDecoderConfig::new().with_integer_transfer(PnmTransfer::Bt709),
            enough::Unstoppable,
        )
        .unwrap();
        assert_eq!(raster.format().transfer(), Some(Transfer::Bt709));
    }
    let (pbm, maxval) = pnm::decode_codes(b"P4\n3 1\n\xa0", None, enough::Unstoppable).unwrap();
    assert_eq!(maxval, 1);
    assert_eq!(pbm.as_view().row(0), &[1, 0, 1]);
}

#[test]
fn binary_pnm_sequence_stops_at_pixel_whitespace() {
    use zenbitmaps::pnm::{append_frame, decode_next};
    use zenbitmaps::{PnmDecoderConfig, PnmEncoderConfig};
    use zenpixels::{PixelFormat, PixelView};

    let format = PixelFormat::GRAY8_SRGB;
    let first = PixelView::from_bytes(&[35, 10], 2, 1, &format).unwrap();
    let second = PixelView::from_bytes(&[128], 1, 1, &format).unwrap();
    let enc_cfg = PnmEncoderConfig::new().with_variant(PnmVariant::BinaryPgm);
    let dec_cfg = PnmDecoderConfig::new();
    let mut file = Vec::new();
    for view in [first, second] {
        append_frame(&mut file, view, &enc_cfg, enough::Unstoppable).unwrap();
    }
    let (first, rest) = decode_next(&file, &dec_cfg, enough::Unstoppable)
        .unwrap()
        .unwrap();
    assert_eq!(first.as_view().row(0), [35, 10]);
    assert_eq!(rest, b"P5\n1 1\n255\n\x80");
    let (second, rest) = decode_next(rest, &dec_cfg, enough::Unstoppable)
        .unwrap()
        .unwrap();
    assert_eq!(second.as_view().row(0), [128]);
    assert!(rest.is_empty());
}
