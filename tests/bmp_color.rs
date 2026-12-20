#![cfg(feature = "bmp")]

use enough::Unstoppable;
use zenpixels::{ColorSpace, PixelFormat, RenderingIntent};

const BMP: &[u8] = include_bytes!("fixtures/bmp-v5-display-p3.bmp");
const PROFILE_START: usize = 154;
const RGB: [u8; 12] = [180, 89, 32, 44, 188, 123, 52, 32, 240, 12, 120, 170];

fn assert_profile(format: &PixelFormat) {
    let ColorSpace::Icc {
        profile, intent, ..
    } = format.color()
    else {
        panic!("expected Display P3 ICC profile, got {:?}", format.color());
    };
    assert_eq!(profile.as_ref(), &BMP[PROFILE_START..]);
    assert_eq!(*intent, RenderingIntent::RelativeColorimetric);
    assert_eq!(format.transfer(), None);
}

#[test]
fn standalone_bmp_view_keeps_the_profile_and_original_samples() {
    let decoded =
        zenbitmaps::decode_bmp(BMP, &zenbitmaps::BmpDecoderConfig::new(), Unstoppable).unwrap();
    let view = decoded.as_view();
    assert_profile(view.format());
    assert_eq!(
        zenbitmaps::bmp::probe(BMP).unwrap().pixel_format,
        *view.format()
    );
    assert_eq!((view.width(), view.height()), (2, 2));
    assert_eq!(view.row(0), &RGB[..6]);
    assert_eq!(view.row(1), &RGB[6..]);
    let owned: zenpixels::PixelBuf = decoded;
    assert_profile(owned.format());
    assert_eq!(owned.as_view().row(0), &RGB[..6]);

    let native = zenbitmaps::bmp::decode_native(BMP, None, Unstoppable).unwrap();
    let view = native.as_view();
    assert_profile(view.format());
    assert_eq!(view.format().layout(), zenpixels::SampleLayout::BGR8);
    assert_eq!(view.row(0), &[32, 89, 180, 123, 188, 44]);
    assert_eq!(view.row(1), &[240, 32, 52, 170, 120, 12]);
}

#[test]
fn unavailable_bmp_color_is_untagged() {
    let mut linked = BMP[..PROFILE_START].to_vec();
    linked.extend_from_slice(b"unavailable.icc\0");
    linked[70..74].copy_from_slice(&0x4C49_4E4Bu32.to_le_bytes());
    linked[130..134].copy_from_slice(&16u32.to_le_bytes());
    let mut overlaps_pixels = BMP.to_vec();
    overlaps_pixels[126..130].copy_from_slice(&124u32.to_le_bytes());
    let mut damaged_profile = BMP.to_vec();
    damaged_profile[PROFILE_START + 36] = 0;
    let mut calibrated = BMP.to_vec();
    calibrated[70..74].fill(0);
    for input in [
        &BMP[..PROFILE_START],
        &linked,
        &overlaps_pixels,
        &damaged_profile,
        &calibrated,
    ] {
        let decoded =
            zenbitmaps::decode_bmp(input, &zenbitmaps::BmpDecoderConfig::new(), Unstoppable)
                .unwrap();
        assert_eq!(decoded.as_view().as_contiguous_bytes().unwrap(), RGB);
        assert!(matches!(
            decoded.format().color(),
            ColorSpace::Untagged { .. }
        ));
    }
}

#[test]
fn rle8_reads_embedded_profile_at_the_end_of_the_compressed_pixels() {
    let pixel_start = 138 + 8;
    let rle = [2, 0, 0, 0, 2, 1, 0, 1];
    let profile_start = pixel_start + rle.len();
    let mut file = BMP[..138].to_vec();
    file[2..6].copy_from_slice(&(BMP.len() as u32).to_le_bytes());
    file[10..14].copy_from_slice(&(pixel_start as u32).to_le_bytes());
    file[28..30].copy_from_slice(&8u16.to_le_bytes());
    file[30..34].copy_from_slice(&1u32.to_le_bytes());
    file[34..38].copy_from_slice(&(rle.len() as u32).to_le_bytes());
    file[46..50].copy_from_slice(&2u32.to_le_bytes());
    file[126..130].copy_from_slice(&((profile_start - 14) as u32).to_le_bytes());
    file.extend_from_slice(&[32, 89, 180, 0, 123, 188, 44, 0]);
    file.extend_from_slice(&rle);
    file.extend_from_slice(&BMP[PROFILE_START..]);
    let expected = [44, 188, 123, 44, 188, 123, 180, 89, 32, 180, 89, 32];
    let decoded =
        zenbitmaps::decode_bmp(&file, &zenbitmaps::BmpDecoderConfig::new(), Unstoppable).unwrap();
    assert_profile(decoded.format());
    assert_eq!(decoded.as_view().as_contiguous_bytes().unwrap(), expected);
    for size in [0u32, 2, 1024] {
        file[34..38].copy_from_slice(&size.to_le_bytes());
        let same = zenbitmaps::decode_bmp(&file, &zenbitmaps::BmpDecoderConfig::new(), Unstoppable)
            .unwrap();
        assert_profile(same.format());
        assert_eq!(same.as_view().as_contiguous_bytes().unwrap(), expected);
    }
}

#[test]
fn bmp_all_zero_bitfield_masks_produce_opaque_alpha() {
    let mut file = BMP.to_vec();
    file[28..30].copy_from_slice(&32u16.to_le_bytes());
    file[30..34].copy_from_slice(&3u32.to_le_bytes());
    file[138..154].copy_from_slice(&[
        170, 120, 12, 0, 240, 32, 52, 0, 32, 89, 180, 0, 123, 188, 44, 0,
    ]);
    for decoded in [
        zenbitmaps::decode_bmp(&file, &zenbitmaps::BmpDecoderConfig::new(), Unstoppable),
        zenbitmaps::bmp::decode_native(&file, None, Unstoppable),
    ] {
        let decoded = decoded.unwrap();
        assert_eq!(decoded.format().alpha(), zenpixels::AlphaMode::Opaque);
        assert!(
            decoded
                .as_view()
                .as_contiguous_bytes()
                .unwrap()
                .as_chunks::<4>()
                .0
                .iter()
                .all(|pixel| pixel[3] == 255)
        );
    }
    #[cfg(feature = "zencodec")]
    {
        use zencodec::decode::{DecodeJob, DecoderConfig};
        use zencodec_io::{CollectSink, drive_from_slice};
        let mut decoder = zenbitmaps::BmpDecoderConfig::new()
            .job()
            .dyn_incremental_decoder(&[])
            .unwrap();
        let mut sink = CollectSink::new();
        let (info, _) = drive_from_slice(&mut *decoder, &file, &mut sink, None, 768).unwrap();
        assert_eq!(info.native_format.alpha(), zenpixels::AlphaMode::Opaque);
        assert!(
            sink.bytes()
                .as_chunks::<4>()
                .0
                .iter()
                .all(|pixel| pixel[3] == 255)
        );
    }
}

#[test]
fn bmp_profile_counts_toward_the_decode_memory_limit() {
    let limits = zenbitmaps::Limits {
        max_memory_bytes: Some(RGB.len() as u64),
        ..Default::default()
    };
    let error = zenbitmaps::decode_bmp(
        BMP,
        &zenbitmaps::BmpDecoderConfig::new().with_limits(limits),
        Unstoppable,
    )
    .unwrap_err();
    assert!(matches!(
        error.error(),
        zenbitmaps::BitmapError::LimitExceeded(_)
    ));
    #[cfg(feature = "zencodec")]
    {
        use zencodec::decode::{DecodeJob, DecoderConfig};
        let job = zenbitmaps::BmpDecoderConfig::new()
            .job()
            .with_limits(zencodec::ResourceLimits::none().with_max_memory(RGB.len() as u64));
        assert!(job.probe(BMP).is_err());
        assert!(job.output_info(BMP).is_err());
    }
}

#[test]
fn bmp_profile_excludes_container_padding() {
    let mut file = BMP.to_vec();
    file.extend_from_slice(b"pad!");
    let file_len = file.len();
    file[2..6].copy_from_slice(&(file_len as u32).to_le_bytes());
    file[130..134].copy_from_slice(&((file_len - PROFILE_START) as u32).to_le_bytes());
    let decoded =
        zenbitmaps::decode_bmp(&file, &zenbitmaps::BmpDecoderConfig::new(), Unstoppable).unwrap();
    assert_profile(decoded.format());
}

#[cfg(feature = "zencodec")]
#[test]
fn bmp_profile_reaches_probe_preflight_owned_and_row_delivery() {
    use std::borrow::Cow;
    use zenbitmaps::BmpDecoderConfig;
    use zencodec::decode::{Decode, DecodeJob, DecoderConfig};
    use zencodec_io::{CollectSink, drive_from_slice};

    let cfg = BmpDecoderConfig::new();
    assert!(BmpDecoderConfig::capabilities().icc());
    let probe = cfg.clone().job().probe(BMP).unwrap();
    assert_eq!(
        probe.source_color.icc_profile.as_deref(),
        Some(&BMP[PROFILE_START..])
    );
    assert_eq!(probe.source_color.cicp, None);
    let preflight = cfg.clone().job().output_info(BMP).unwrap();
    assert_profile(&preflight.native_format);

    let preferred = [PixelFormat::RGBA8_SRGB];
    let decoded = cfg
        .clone()
        .job()
        .decoder(Cow::Borrowed(BMP), &preferred)
        .unwrap()
        .decode()
        .unwrap();
    assert_eq!(decoded.pixel_format(), &preflight.native_format);
    assert_eq!(
        decoded.info().source_color.icc_profile,
        probe.source_color.icc_profile
    );
    assert_eq!(decoded.pixels().row(0), &RGB[..6]);
    assert_eq!(decoded.pixels().row(1), &RGB[6..]);

    let mut sink = CollectSink::new();
    let mut incremental = cfg
        .clone()
        .job()
        .dyn_incremental_decoder(&preferred)
        .unwrap();
    let (info, _) = drive_from_slice(&mut *incremental, BMP, &mut sink, None, 17).unwrap();
    assert_eq!(info.native_format, preflight.native_format);
    assert_eq!(sink.bytes(), RGB);
    assert_eq!(
        incremental.info().unwrap().source_color.icc_profile,
        probe.source_color.icc_profile
    );

    let mut sink = CollectSink::new();
    let info = cfg
        .clone()
        .job()
        .push_decoder(Cow::Borrowed(BMP), &mut sink, &preferred)
        .unwrap();
    assert_eq!(info.native_format, preflight.native_format);
    assert_eq!(sink.bytes(), RGB);

    let same_profile = preflight
        .native_format
        .with_layout_adapting_alpha(zenpixels::SampleLayout::RGBA8, zenpixels::AlphaMode::Opaque)
        .unwrap();
    let decoded = cfg
        .job()
        .decoder(Cow::Borrowed(BMP), core::slice::from_ref(&same_profile))
        .unwrap()
        .decode()
        .unwrap();
    assert_eq!(decoded.pixel_format(), &same_profile);
    assert_eq!(
        decoded.pixels().row(0),
        &[180, 89, 32, 255, 44, 188, 123, 255]
    );
}

#[cfg(feature = "zencodec")]
#[test]
fn profile_after_pixels_announces_color_before_rows() {
    use zenbitmaps::BmpDecoderConfig;
    use zencodec::decode::{DecodeJob, DecoderConfig, Event, Input, MetadataUpdate};
    use zencodec_io::CollectSink;

    let mut decoder = BmpDecoderConfig::new()
        .job()
        .dyn_incremental_decoder(&[])
        .unwrap();
    let mut sink = CollectSink::new();
    let total = BMP.len() as u64;
    let prefix = Input::new(0, &BMP[..PROFILE_START]).with_total_len(total);
    assert_eq!(
        decoder.step(prefix, &mut sink, None).unwrap().event,
        Event::Metadata(MetadataUpdate::HeaderReady)
    );
    assert!(sink.pixel_format().is_none());
    let full = Input::new(0, BMP).with_total_len(total);
    assert_eq!(
        decoder.step(full, &mut sink, None).unwrap().event,
        Event::Metadata(MetadataUpdate::ColorReady)
    );
    assert_profile(&sink.pixel_format().unwrap());
    assert!(matches!(
        decoder.step(full, &mut sink, None).unwrap().event,
        Event::Rows { .. }
    ));
}

#[cfg(feature = "inventory")]
#[test]
fn inventory_marks_the_embedded_profile_as_delivered_metadata() {
    use zenbitmaps::BmpDecoderConfig;
    use zencodec::decode::{DecodeJob, DecoderConfig};
    use zencodec::inventory::{Disposition, MetadataKind};

    let inventory = BmpDecoderConfig::new().job().inventory(BMP).unwrap();
    let profile = inventory
        .parts()
        .iter()
        .find(|part| part.disposition() == Disposition::Metadata(MetadataKind::Icc))
        .unwrap();
    assert_eq!(profile.range(), PROFILE_START as u64..BMP.len() as u64);
}

#[cfg(feature = "zencodec")]
#[test]
fn bmp_write_keeps_the_active_profile_through_one_shot_and_rows() {
    use zenbitmaps::BmpEncoderConfig;
    use zencodec::encode::{
        EncodeDeclaration, EncodeJob, EncodePolicy, Encoder, EncoderConfig, RowEncoder,
    };

    let image =
        zenbitmaps::decode_bmp(BMP, &zenbitmaps::BmpDecoderConfig::new(), Unstoppable).unwrap();
    let job = || {
        BmpEncoderConfig::new()
            .job()
            .try_with_policy(EncodePolicy::none().with_color(zencodec::ColorEmitPolicy::Balanced))
            .unwrap()
    };
    let native = zenbitmaps::bmp::decode_native(BMP, None, Unstoppable).unwrap();
    for (image, intent, code) in [
        (&image, RenderingIntent::RelativeColorimetric, 2u32),
        (&native, RenderingIntent::Perceptual, 4),
        (&native, RenderingIntent::Saturation, 1),
        (&image, RenderingIntent::AbsoluteColorimetric, 8),
    ] {
        let color = ColorSpace::icc(
            BMP[PROFILE_START..].into(),
            3,
            zenpixels::AlphaMode::None,
            intent,
        );
        let format = PixelFormat::new(image.format().layout(), color).unwrap();
        let decl = EncodeDeclaration::new(image.width(), image.height(), format.clone());
        let view = zenpixels::PixelView::new(
            image.as_view().as_contiguous_bytes().unwrap(),
            image.width(),
            image.height(),
            6,
            &format,
        )
        .unwrap();
        let encoded = job().encoder().unwrap().encode(view.clone()).unwrap();
        let mut rows = job().row_encoder(&decl).unwrap();
        rows.push_rows(view).unwrap();
        assert_eq!(rows.finish().unwrap().data(), encoded.data());
        assert_eq!(&encoded.data()[122..126], &code.to_le_bytes());
        let decoded = zenbitmaps::decode_bmp(
            encoded.data(),
            &zenbitmaps::BmpDecoderConfig::new(),
            Unstoppable,
        )
        .unwrap();
        assert_eq!(decoded.format().color(), format.color());
        assert_eq!(decoded.as_view().as_contiguous_bytes().unwrap(), RGB);
    }
}

#[cfg(feature = "zencodec")]
#[test]
fn bmp_profiled_bgra_writes_v5_alpha_masks_and_keeps_hidden_rgb() {
    use zenbitmaps::BmpEncoderConfig;
    use zencodec::encode::{EncodeDeclaration, EncodeJob, Encoder, EncoderConfig, RowEncoder};
    use zenpixels::{AlphaMode, PixelView, SampleLayout};

    let source =
        zenbitmaps::decode_bmp(BMP, &zenbitmaps::BmpDecoderConfig::new(), Unstoppable).unwrap();
    let color = source
        .format()
        .color()
        .clone()
        .with_alpha(AlphaMode::Straight);
    let format = PixelFormat::new(SampleLayout::BGRA8, color).unwrap();
    let bgra = [56, 34, 12, 0, 34, 90, 78, 128, 123, 222, 111, 255];
    let rgba = [12, 34, 56, 0, 78, 90, 34, 128, 111, 222, 123, 255];
    let view = PixelView::new(&bgra, 3, 1, 12, &format).unwrap();
    let job = || BmpEncoderConfig::new().job();
    let decl = EncodeDeclaration::new(3, 1, format.clone());

    assert!(BmpEncoderConfig::capabilities().icc());
    assert!(job().plan_encode(&decl).is_ok());
    let encoded = job().encoder().unwrap().encode(view.clone()).unwrap();
    let bytes = encoded.data();
    let field = |offset| u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap());
    assert_eq!(field(2) as usize, bytes.len());
    assert_eq!(field(10), 138);
    assert_eq!(field(14), 124);
    assert_eq!(field(30), 3);
    assert_eq!(field(66), 0xff00_0000);
    assert_eq!(field(126) + 14, 150);
    assert_eq!(&bytes[150..], &BMP[PROFILE_START..]);
    assert_eq!(&bytes[138..150], &bgra);

    let mut row_encoder = job().row_encoder(&decl).unwrap();
    row_encoder.push_rows(view).unwrap();
    assert_eq!(row_encoder.finish().unwrap().data(), bytes);
    let decoded =
        zenbitmaps::decode_bmp(bytes, &zenbitmaps::BmpDecoderConfig::new(), Unstoppable).unwrap();
    assert_profile(decoded.format());
    assert_eq!(decoded.format().alpha(), AlphaMode::Straight);
    assert_eq!(decoded.as_view().as_contiguous_bytes().unwrap(), rgba);
}

#[cfg(feature = "zencodec")]
#[test]
fn bmp_rejects_a_malformed_profile_and_a_policy_that_would_drop_it() {
    use zenbitmaps::BmpEncoderConfig;
    use zencodec::color::{CicpEmission, ColorEmitFields};
    use zencodec::encode::{EncodeDeclaration, EncodeJob, EncodePolicy, Encoder, EncoderConfig};
    use zencodec::{CodecErrorExt, ColorEmitPolicy, IccRetention, UnsupportedOperation};
    use zenpixels::{AlphaMode, PixelView, SampleLayout};

    let source =
        zenbitmaps::decode_bmp(BMP, &zenbitmaps::BmpDecoderConfig::new(), Unstoppable).unwrap();
    let mut invalid_pcs = BMP[PROFILE_START..].to_vec();
    invalid_pcs[20..24].copy_from_slice(b"RGB ");
    let color = ColorSpace::icc(
        invalid_pcs.into(),
        3,
        AlphaMode::None,
        RenderingIntent::Perceptual,
    );
    let malformed = PixelFormat::new(SampleLayout::RGB8, color).unwrap();
    let drop = EncodePolicy::none().with_color(ColorEmitPolicy::Custom(ColorEmitFields::new(
        IccRetention::Drop,
        CicpEmission::Never,
    )));
    for (format, policy) in [
        (malformed, EncodePolicy::none()),
        (source.format().clone(), drop),
    ] {
        let decl = EncodeDeclaration::new(2, 2, format.clone());
        let view = PixelView::new(&RGB, 2, 2, 6, &format).unwrap();
        let job = || {
            BmpEncoderConfig::new()
                .job()
                .try_with_policy(policy)
                .unwrap()
        };
        assert!(job().plan_encode(&decl).is_err());
        let err = job().encoder().unwrap().encode(view).unwrap_err();
        assert_eq!(
            err.unsupported_operation(),
            Some(&UnsupportedOperation::PixelFormat)
        );
    }
}

#[cfg(feature = "zencodec")]
#[test]
fn bmp_checked_icc_retention_requires_the_same_active_pixel_profile() {
    use zenbitmaps::BmpEncoderConfig;
    use zencodec::encode::{EncodeDeclaration, EncodeJob, Encoder, EncoderConfig, RowEncoder};
    use zencodec::{CodecErrorExt, Metadata, MetadataPolicy, ResourceLimits, UnsupportedOperation};
    use zenpixels::PixelView;

    let source =
        zenbitmaps::decode_bmp(BMP, &zenbitmaps::BmpDecoderConfig::new(), Unstoppable).unwrap();
    let format = source.format().clone();
    let profile = &BMP[PROFILE_START..];
    let metadata = Metadata::none().with_icc(profile);
    let job = || {
        BmpEncoderConfig::new()
            .job()
            .try_with_metadata_policy(metadata.clone(), MetadataPolicy::Web)
            .unwrap()
    };
    let decl = EncodeDeclaration::new(2, 2, format.clone());
    let view = PixelView::new(&RGB, 2, 2, 6, &format).unwrap();
    let encoded = job().encoder().unwrap().encode(view.clone()).unwrap();
    assert!(encoded.data().ends_with(profile));
    let mut rows = job().row_encoder(&decl).unwrap();
    rows.push_rows(view.clone()).unwrap();
    assert_eq!(rows.finish().unwrap().data(), encoded.data());

    let srgb_format = PixelFormat::RGB8_SRGB;
    let srgb = PixelView::new(&RGB, 2, 2, 6, &srgb_format).unwrap();
    let error = job().encoder().unwrap().encode(srgb).unwrap_err();
    assert_eq!(
        error.unsupported_operation(),
        Some(&UnsupportedOperation::MetadataRetention)
    );
    let mut srgb_metadata = Metadata::none();
    srgb_metadata.cicp = Some(zencodec::Cicp::SRGB);
    let conflicting = BmpEncoderConfig::new()
        .job()
        .try_with_metadata_policy(srgb_metadata, MetadataPolicy::PreserveExact)
        .unwrap();
    assert!(conflicting.plan_encode(&decl).is_err());
    let capped = || {
        job().with_limits(ResourceLimits::none().with_max_memory(encoded.data().len() as u64 - 1))
    };
    assert!(capped().plan_encode(&decl).is_err());
    assert!(capped().encoder().unwrap().encode(view).is_err());
}

#[test]
fn bmp_keeps_calibrated_endpoints_and_resolves_linked_profiles_explicitly() {
    use zenbitmaps::bmp::{
        BmpCalibration, BmpColorReference, decode_resolving_color, encode_color_reference,
        inspect_color_reference,
    };
    use zenpixels::PixelView;

    let format = PixelFormat::RGB8_SRGB;
    let pixels = PixelView::from_bytes(&RGB, 2, 2, &format).unwrap();
    let calibration = BmpCalibration::new(
        [
            [687194768, 354334802, 32212254],
            [322122547, 644245094, 107374182],
            [161061274, 64424509, 848256041],
        ],
        [144179, 117965, 163840],
    );
    for calibration in [calibration, calibration.with_intent(2)] {
        let reference = BmpColorReference::Calibrated(calibration);
        let file = encode_color_reference(pixels.clone(), reference, Unstoppable).unwrap();
        assert_eq!(
            inspect_color_reference(&file, Unstoppable).unwrap(),
            Some(reference)
        );
        assert_eq!(
            zenbitmaps::decode_bmp(&file, &zenbitmaps::BmpDecoderConfig::new(), Unstoppable)
                .unwrap()
                .as_view()
                .as_contiguous_bytes()
                .unwrap(),
            RGB
        );
    }
    let reference = BmpColorReference::Linked {
        name: b"Display P3.icc",
        intent: 2,
    };
    let linked = encode_color_reference(pixels, reference, Unstoppable).unwrap();
    assert_eq!(
        inspect_color_reference(&linked, Unstoppable).unwrap(),
        Some(reference)
    );
    let typed = decode_resolving_color(&linked, None, Unstoppable, |actual| {
        assert_eq!(actual, reference);
        Ok(Some((&BMP[PROFILE_START..]).into()))
    })
    .unwrap();
    assert_profile(typed.format());
    assert_eq!(typed.as_view().as_contiguous_bytes().unwrap(), RGB);
    assert!(
        decode_resolving_color(&linked, None, Unstoppable, |_| Ok(Some(
            (&[1u8, 2][..]).into()
        )))
        .is_err()
    );
}

#[test]
fn bmp_indexed_writer_roundtrips_padded_rows_and_palette_order() {
    use zenbitmaps::bmp::{BmpIndexEncoding, BmpRasterOptions, encode_indexed};
    use zenpixels::{PixelFormat, PixelView};

    let i = [0, 1, 0, 1, 1, 0, 1, 0, 0, 1];
    let data = [12, 34, 56, 78, 90, 123];
    let gray = PixelFormat::GRAY8_SRGB;
    let rgb = PixelFormat::RGB8_SRGB;
    let indices = PixelView::from_bytes(&i, 5, 2, &gray).unwrap();
    let palette = PixelView::from_bytes(&data, 2, 1, &rgb).unwrap();
    let expected: Vec<u8> = i
        .iter()
        .flat_map(|&n| data[3 * n as usize..3 * (n as usize + 1)].iter().copied())
        .collect();
    for encoding in [
        BmpIndexEncoding::Indexed1,
        BmpIndexEncoding::Indexed2,
        BmpIndexEncoding::Indexed4,
        BmpIndexEncoding::Indexed8,
        BmpIndexEncoding::Rle4,
        BmpIndexEncoding::Rle8,
    ] {
        let top_down = matches!(
            encoding,
            BmpIndexEncoding::Indexed2 | BmpIndexEncoding::Indexed8
        );
        let options = BmpRasterOptions::new()
            .with_top_down(top_down)
            .with_pels_per_meter(1234, 4321);
        let file = encode_indexed(
            indices.clone(),
            palette.clone(),
            encoding,
            options,
            Unstoppable,
        )
        .unwrap();
        assert_eq!(&file[38..42], &1234u32.to_le_bytes());
        assert_eq!(&file[42..46], &4321u32.to_le_bytes());
        let decoded =
            zenbitmaps::decode_bmp(&file, &zenbitmaps::BmpDecoderConfig::new(), Unstoppable)
                .unwrap();
        assert_eq!(decoded.format(), &rgb);
        assert_eq!(decoded.as_view().as_contiguous_bytes().unwrap(), expected);
    }
}

#[test]
fn bmp_bitfield_writer_preserves_words_and_writes_masks() {
    use zenbitmaps::bmp::{BmpRasterOptions, encode_bitfields};
    use zenpixels::{ColorSpace, PixelFormat, PixelView, SampleLayout};

    let words = [0xf800u16, 0x07e0, 0x001f].map(u16::to_ne_bytes);
    let format = PixelFormat::new(SampleLayout::RGB565, ColorSpace::SRGB).unwrap();
    let pixels = PixelView::from_bytes(words.as_flattened(), 3, 1, &format).unwrap();
    let file = encode_bitfields(pixels, BmpRasterOptions::new(), Unstoppable).unwrap();
    let masks = file[54..66]
        .as_chunks::<4>()
        .0
        .iter()
        .map(|&mask| u32::from_le_bytes(mask))
        .collect::<Vec<_>>();
    assert_eq!(masks, [0xf800, 0x07e0, 0x001f]);
    let decoded =
        zenbitmaps::decode_bmp(&file, &zenbitmaps::BmpDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(
        decoded.as_view().as_contiguous_bytes().unwrap(),
        &[255, 0, 0, 0, 255, 0, 0, 0, 255]
    );
}

#[test]
fn bmp_typed_view_writes_rgba_orientation_and_density() {
    use zenbitmaps::{BmpDecoderConfig, BmpEncoderConfig, decode_bmp, encode_bmp};
    use zenpixels::PixelView;

    let rgba = [19, 25, 49, 0, 100, 22, 14, 128, 90, 14, 33, 255, 7, 1, 3, 0];
    let native = [
        49, 25, 19, 0, 14, 22, 100, 128, 77, 77, 77, 33, 14, 90, 255, 3, 1, 7, 0, 88, 88, 88,
    ];
    let bgra = PixelFormat::BGRA8_SRGB;
    let view = PixelView::new(&native, 2, 2, 11, &bgra).unwrap();
    for top_down in [false, true] {
        let cfg = BmpEncoderConfig::new()
            .with_top_down(top_down)
            .with_pels_per_meter(1200, 2400);
        let file = encode_bmp(view.clone(), &cfg, Unstoppable).unwrap();
        assert_eq!(&file[14..18], &108u32.to_le_bytes());
        assert_eq!(
            &file[22..26],
            &(if top_down { -2i32 } else { 2 }).to_le_bytes()
        );
        assert_eq!(&file[38..42], &1200u32.to_le_bytes());
        assert_eq!(&file[42..46], &2400u32.to_le_bytes());
        let output = decode_bmp(&file, &BmpDecoderConfig::new(), Unstoppable).unwrap();
        assert_eq!(output.format(), &PixelFormat::RGBA8_SRGB);
        assert_eq!(output.as_view().as_contiguous_bytes().unwrap(), rgba);
    }
}

#[test]
fn bmp_typed_view_retains_icc_through_top_down_rgb() {
    use zenbitmaps::{BmpDecoderConfig, BmpEncoderConfig, decode_bmp, encode_bmp};

    let original = decode_bmp(BMP, &BmpDecoderConfig::new(), Unstoppable).unwrap();
    let bytes = encode_bmp(
        original.as_view(),
        &BmpEncoderConfig::new().with_top_down(true),
        Unstoppable,
    )
    .unwrap();
    let decoded = decode_bmp(&bytes, &BmpDecoderConfig::new(), Unstoppable).unwrap();
    assert_profile(decoded.format());
    assert_eq!(decoded.as_view().as_contiguous_bytes().unwrap(), RGB);
}
