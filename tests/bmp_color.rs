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
    let decoded = zenbitmaps::decode_bmp(BMP, Unstoppable).unwrap();
    let view = decoded.as_pixel_view().unwrap();
    assert_profile(view.format());
    assert_eq!(
        zenbitmaps::probe_bmp(BMP).unwrap().pixel_format,
        *view.format()
    );
    assert_eq!((view.width(), view.height()), (2, 2));
    assert_eq!(view.row(0), &RGB[..6]);
    assert_eq!(view.row(1), &RGB[6..]);
    let owned = decoded.into_pixel_buf().unwrap();
    assert_profile(owned.format());
    assert_eq!(owned.as_view().row(0), &RGB[..6]);

    let native = zenbitmaps::decode_bmp_native(BMP, Unstoppable).unwrap();
    let view = native.as_pixel_view().unwrap();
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
        let decoded = zenbitmaps::decode_bmp(input, Unstoppable).unwrap();
        assert_eq!(decoded.pixels(), RGB);
        assert!(matches!(
            decoded.pixel_format().color(),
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
    let decoded = zenbitmaps::decode_bmp(&file, Unstoppable).unwrap();
    assert_profile(&decoded.pixel_format());
    assert_eq!(decoded.pixels(), expected);
    for size in [0u32, 2, 1024] {
        file[34..38].copy_from_slice(&size.to_le_bytes());
        let same = zenbitmaps::decode_bmp(&file, Unstoppable).unwrap();
        assert_profile(&same.pixel_format());
        assert_eq!(same.pixels(), expected);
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
        zenbitmaps::decode_bmp(&file, Unstoppable),
        zenbitmaps::decode_bmp_native(&file, Unstoppable),
    ] {
        let decoded = decoded.unwrap();
        assert_eq!(decoded.pixel_format().alpha(), zenpixels::AlphaMode::Opaque);
        assert!(
            decoded
                .pixels()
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
    let error = zenbitmaps::decode_bmp_with_limits(BMP, &limits, Unstoppable).unwrap_err();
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
    let decoded = zenbitmaps::decode_bmp(&file, Unstoppable).unwrap();
    assert_profile(&decoded.pixel_format());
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
