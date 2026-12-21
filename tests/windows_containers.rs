#![cfg(any(feature = "ico", feature = "dib-png", feature = "dib-jpeg"))]

use zenbitmaps::Unstoppable;
#[cfg(any(feature = "dib-png", feature = "dib-jpeg"))]
use zenbitmaps::{BitmapError, Limits};
use zenpixels::{ColorSpace, PixelBuf};

const P3_BMP: &[u8] = include_bytes!("fixtures/bmp-v5-display-p3.bmp");
#[cfg(any(feature = "ico", feature = "dib-png"))]
const PNG: &[u8] = include_bytes!("fixtures/dib-pillow-display-p3.png");
#[cfg(feature = "dib-jpeg")]
const JPEG: &[u8] = include_bytes!("fixtures/dib-pillow-display-p3.jpg");
#[cfg(any(feature = "ico", feature = "dib-png"))]
const RGBA: [u8; 16] = [
    17, 85, 201, 255, 75, 40, 200, 0, 0, 25, 40, 128, 255, 20, 40, 255,
];

fn assert_display_p3(buf: &PixelBuf) {
    let ColorSpace::Icc { profile, .. } = buf.format().color() else {
        panic!("expected Display P3 ICC, got {:?}", buf.format());
    };
    assert_eq!(profile.as_ref(), &P3_BMP[154..]);
}

#[cfg(feature = "ico")]
mod ico {
    use super::*;
    use zenbitmaps::ico::{Ico, encode};
    use zenpixels::{AlphaMode, PixelFormat, PixelView};

    const DIB_ICO: &[u8] = include_bytes!("fixtures/ico-pillow-bitmap.ico");

    fn ico_with(payload: &[u8]) -> Vec<u8> {
        let mut ico = vec![0, 0, 1, 0, 1, 0, 16, 16, 0, 0, 1, 0, 32, 0];
        ico.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        ico.extend_from_slice(&22_u32.to_le_bytes());
        ico.extend_from_slice(payload);
        ico
    }

    #[test]
    fn png_and_classic_ico_keep_samples_and_color() {
        let bytes = ico_with(PNG);
        let ico = Ico::parse(&bytes).unwrap();
        assert_eq!(ico.entry_count(), 1);
        assert_eq!(ico.dimensions(0).unwrap(), (16, 16));
        let png = ico.decode(0, None, Unstoppable).unwrap();
        assert_eq!(png.row(0), RGBA.repeat(4));
        assert_display_p3(&png);
        let dib = Ico::parse(DIB_ICO)
            .unwrap()
            .decode(0, None, Unstoppable)
            .unwrap();
        assert_eq!(dib.row(0), png.row(0));
        assert_eq!(dib.format().alpha(), AlphaMode::Straight);
    }

    #[test]
    fn all_zero_bitmap_alpha_uses_bottom_up_and_mask() {
        let mut bytes = DIB_ICO.to_vec();
        let xor_start = 22 + 40;
        let mask_start = xor_start + 16 * 16 * 4;
        assert_eq!(bytes.len(), mask_start);
        bytes.resize(mask_start + 16 * 4, 0);
        let length = (bytes.len() - 22) as u32;
        bytes[14..18].copy_from_slice(&length.to_le_bytes());
        for px in bytes[xor_start..mask_start].as_chunks_mut::<4>().0 {
            px[3] = 0;
        }
        bytes[mask_start..].fill(0);
        bytes[mask_start + 15 * 4] = 0b0100_0000;
        let dib = Ico::parse(&bytes)
            .unwrap()
            .decode(0, None, Unstoppable)
            .unwrap();
        assert_eq!(&dib.row(0)[..8], &[17, 85, 201, 255, 75, 40, 200, 0]);
        assert_eq!(&dib.row(15)[..8], &[17, 85, 201, 255, 75, 40, 200, 255]);
    }

    #[test]
    fn indexed_bitmap_mask_preserves_untagged_color() {
        use zenpixels::SampleLayout;

        let mut dib = vec![0; 108 + 8 + 16 * 8];
        dib[..4].copy_from_slice(&108_u32.to_le_bytes());
        dib[4..8].copy_from_slice(&16_u32.to_le_bytes());
        dib[8..12].copy_from_slice(&32_u32.to_le_bytes());
        dib[12..16].copy_from_slice(&[1, 0, 1, 0]);
        dib[112..116].copy_from_slice(&[40, 50, 60, 0]);
        dib[116 + 15 * 4] = 0b0100_0000;
        dib[116 + 16 * 4 + 15 * 4] = 0b0100_0000;
        let ico = ico_with(&dib);
        let decoded = Ico::parse(&ico)
            .unwrap()
            .decode(0, None, Unstoppable)
            .unwrap();
        assert_eq!(decoded.format().layout(), SampleLayout::RGBA8);
        assert!(matches!(
            decoded.format().color(),
            ColorSpace::Untagged {
                total_channels: 4,
                ..
            }
        ));
        assert_eq!(&decoded.row(0)[..8], &[0, 0, 0, 255, 60, 50, 40, 0]);
    }

    #[test]
    fn ico_writer_emits_multiple_pngs_without_relabeling_color_or_zero_alpha_rgb() {
        let png = Ico::parse(&ico_with(PNG))
            .unwrap()
            .decode(0, None, Unstoppable)
            .unwrap();
        let format = PixelFormat::RGBA8_SRGB;
        let tiny = PixelView::from_bytes(&RGBA, 4, 1, &format).unwrap();
        let encoded = encode(&[tiny, png.as_view()], Default::default()).unwrap();
        for entry in encoded[6..38].as_chunks::<16>().0 {
            let offset = u32::from_le_bytes(entry[12..16].try_into().unwrap()) as usize;
            assert_eq!(&encoded[offset + 24..offset + 26], &[8, 6]);
        }
        let ico = Ico::parse(&encoded).unwrap();
        assert_eq!(ico.entry_count(), 2);
        assert_eq!(ico.dimensions(0).unwrap(), (4, 1));
        assert_eq!(ico.decode(0, None, Unstoppable).unwrap().row(0), RGBA);
        let decoded = ico.decode(1, None, Unstoppable).unwrap();
        assert_display_p3(&decoded);
        for y in 0..png.height() {
            assert_eq!(decoded.row(y), png.row(y));
        }
    }

    #[test]
    fn directory_rejects_invalid_indices_overlap_truncation_and_dimension_mismatch() {
        let mut bytes = ico_with(PNG);
        assert!(Ico::parse(&bytes[..21]).is_err());
        assert!(
            Ico::parse(&bytes)
                .unwrap()
                .decode(1, None, Unstoppable)
                .is_err()
        );
        bytes[6] = 17;
        assert!(
            Ico::parse(&bytes)
                .unwrap()
                .decode(0, None, Unstoppable)
                .is_err()
        );
        bytes[6] = 16;
        assert!(
            Ico::parse(&bytes[..bytes.len() - 1])
                .unwrap()
                .decode(0, None, Unstoppable)
                .is_err()
        );
        bytes[18] = 6;
        assert!(
            Ico::parse(&bytes)
                .unwrap()
                .decode(0, None, Unstoppable)
                .is_err()
        );
    }
}

#[cfg(any(feature = "dib-png", feature = "dib-jpeg"))]
mod dib {
    use super::*;
    use zenbitmaps::dib::{Compression, compressed_dib_header, decode_dib, wrap_bmp};
    use zenbitmaps::{BmpDecoderConfig, decode_bmp};

    fn check(compression: Compression, payload: &[u8], width: u32) -> PixelBuf {
        let header = compressed_dib_header(compression, payload, None, Unstoppable).unwrap();
        assert_eq!(&header[..4], &40_u32.to_le_bytes());
        assert_eq!(&header[4..8], &width.to_le_bytes());
        assert_eq!(&header[12..16], &[1, 0, 0, 0]);
        assert_eq!(&header[20..24], &(payload.len() as u32).to_le_bytes());
        let bmp = wrap_bmp(compression, payload, None, Unstoppable).unwrap();
        assert_eq!(&bmp[54..], payload);
        let direct = decode_dib(&header, payload, None, Unstoppable).unwrap();
        assert_display_p3(&direct);
        let file = decode_bmp(&bmp, &BmpDecoderConfig::new(), Unstoppable).unwrap();
        assert_eq!(file.format(), direct.format());
        assert_eq!((file.width(), file.height()), (width, direct.height()));
        assert_eq!(file.row(0), direct.row(0));
        assert!(decode_dib(&header, &payload[..payload.len() - 1], None, Unstoppable).is_err());
        let limit = Limits {
            max_pixels: Some(1),
            ..Default::default()
        };
        let err = decode_dib(&header, payload, Some(&limit), Unstoppable).unwrap_err();
        assert!(matches!(err.error(), BitmapError::LimitExceeded(_)));
        direct
    }

    #[cfg(feature = "dib-png")]
    #[test]
    fn png_preserves_non_srgb_samples_and_icc() {
        let decoded = check(Compression::Png, PNG, 16);
        assert_eq!(decoded.row(0), RGBA.repeat(4));
    }

    #[cfg(feature = "dib-jpeg")]
    #[test]
    fn jpeg_preserves_non_srgb_samples_and_icc() {
        let decoded = check(Compression::Jpeg, JPEG, 8);
        assert_eq!((decoded.width(), decoded.height()), (8, 16));
        assert_eq!(decoded.row(0), [96, 136, 185].repeat(8));
    }

    #[cfg(feature = "dib-jpeg")]
    #[test]
    fn jpeg_xyb_is_decoded_to_srgb_without_the_source_icc() {
        use zenjpeg::encoder::{EncoderConfig, PixelLayout, XybSubsampling};

        let jpeg = EncoderConfig::xyb(90, XybSubsampling::Full)
            .encode_bytes(&[96, 136, 184].repeat(64), 8, 8, PixelLayout::Rgb8Srgb)
            .unwrap();
        let header = compressed_dib_header(Compression::Jpeg, &jpeg, None, Unstoppable).unwrap();
        let pixels = decode_dib(&header, &jpeg, None, Unstoppable).unwrap();
        assert_eq!(pixels.format(), &zenpixels::PixelFormat::RGB8_SRGB);
    }

    #[cfg(feature = "dib-jpeg")]
    #[test]
    fn compressed_dib_header_refuses_unsupported_jpeg_frame_types() {
        use zenjpeg::container::MarkerKind;

        let frame = zenjpeg::container::iter(JPEG)
            .find(|marker| matches!(marker.kind, MarkerKind::Sof(_)))
            .unwrap();
        let mut jpeg = JPEG.to_vec();
        jpeg[frame.offset + 1] = 0xc5;
        let error = compressed_dib_header(Compression::Jpeg, &jpeg, None, Unstoppable).unwrap_err();
        assert!(matches!(error.error(), BitmapError::UnsupportedVariant(..)));
    }

    #[cfg(feature = "dib-jpeg")]
    #[test]
    fn jpeg_rejects_an_incomplete_icc_profile() {
        let mut corrupt = JPEG.to_vec();
        let start = corrupt
            .windows(12)
            .position(|part| part == b"ICC_PROFILE\0")
            .unwrap();
        corrupt[start + 13] = 2;
        let header = compressed_dib_header(Compression::Jpeg, &corrupt, None, Unstoppable).unwrap();
        let error = decode_dib(&header, &corrupt, None, Unstoppable).unwrap_err();
        assert!(matches!(error.error(), BitmapError::InvalidData(_)));
    }

    #[cfg(feature = "dib-png")]
    #[test]
    fn compressed_bmp_rejects_overlapping_offsets_and_conflicting_color() {
        let mut bmp = wrap_bmp(Compression::Png, PNG, None, Unstoppable).unwrap();
        bmp[10..14].copy_from_slice(&53_u32.to_le_bytes());
        assert!(decode_bmp(&bmp, &BmpDecoderConfig::new(), Unstoppable).is_err());

        let header = compressed_dib_header(Compression::Png, PNG, None, Unstoppable).unwrap();
        let mut v5 = [0; 124];
        v5[..40].copy_from_slice(&header);
        v5[..4].copy_from_slice(&124_u32.to_le_bytes());
        v5[56..60].copy_from_slice(&0x4d42_4544_u32.to_le_bytes());
        let err = decode_dib(&v5, PNG, None, Unstoppable).unwrap_err();
        assert!(matches!(err.error(), BitmapError::UnsupportedVariant(..)));
    }
}

#[cfg(feature = "ico")]
#[test]
fn ico_classic_entries_keep_mask_samples_and_profile() {
    use zenbitmaps::ico::{Ico, IcoEntry, encode_entries};
    use zenpixels::{PixelFormat, PixelView};

    let input = [
        19, 25, 49, 0, 100, 22, 14, 128, 90, 14, 33, 255, 7, 1, 3, 0, 6, 5, 4, 0, 80, 44, 24, 0,
    ];
    let srgb = PixelFormat::RGBA8_SRGB;
    let view = PixelView::from_bytes(&input, 3, 2, &srgb).unwrap();
    let bytes = encode_entries(&[IcoEntry::Bitmap(view)], Default::default()).unwrap();
    let dib = &bytes[22..];
    assert_eq!(&dib[..4], &40u32.to_le_bytes());
    assert_eq!(&dib[8..12], &4u32.to_le_bytes());
    assert_eq!(&dib[64..72], &[0xe0, 0, 0, 0, 0x80, 0, 0, 0]);
    let decoded = Ico::parse(&bytes)
        .unwrap()
        .decode(0, None, enough::Unstoppable)
        .unwrap();
    assert_eq!(decoded.format(), &srgb);
    assert_eq!(decoded.as_view().as_contiguous_bytes().unwrap(), input);

    let png = include_bytes!("fixtures/dib-pillow-display-p3.png");
    let p3 = zenpng::decode(
        png,
        &zenpng::PngDecodeConfig::strict(),
        &enough::Unstoppable,
    )
    .unwrap()
    .pixels;
    let bytes = encode_entries(&[IcoEntry::Bitmap(p3.as_view())], Default::default()).unwrap();
    assert_eq!(&bytes[22..26], &124u32.to_le_bytes());
    let decoded = Ico::parse(&bytes)
        .unwrap()
        .decode(0, None, enough::Unstoppable)
        .unwrap();
    assert_eq!(decoded.format().color(), p3.format().color());
    assert_eq!(
        decoded.as_view().as_contiguous_bytes().unwrap(),
        p3.as_view().as_contiguous_bytes().unwrap()
    );
}

#[cfg(feature = "ico")]
#[test]
fn ico_indexed_and_wide_bitfield_entries_keep_masks_and_samples() {
    use zenbitmaps::{
        BmpIndexEncoding, Unstoppable,
        ico::{Ico, IcoEntry, encode_entries},
    };
    use zenpixels::{
        BitPacking, ChannelOrder, ColorSpace, PixelFormat, PixelView, SampleLayout, SampleType,
    };

    let gray = PixelFormat::GRAY8_SRGB;
    let rgb = PixelFormat::RGB8_SRGB;
    let indices = [1, 0, 0, 0, 1, 1];
    let opacity = [255, 0, 255, 0, 255, 0];
    let colors = [12, 14, 27, 90, 113, 240];
    let mask = PixelView::from_bytes(&opacity, 3, 2, &gray).unwrap();
    let palette = PixelView::from_bytes(&colors, 2, 1, &rgb).unwrap();
    let index_view = PixelView::from_bytes(&indices, 3, 2, &gray).unwrap();
    let expected: Vec<_> = indices
        .into_iter()
        .zip(opacity)
        .flat_map(|(i, a)| {
            let start = 3 * i as usize;
            [colors[start], colors[start + 1], colors[start + 2], a]
        })
        .collect();
    for encoding in [
        BmpIndexEncoding::Indexed1,
        BmpIndexEncoding::Indexed2,
        BmpIndexEncoding::Indexed4,
        BmpIndexEncoding::Indexed8,
    ] {
        let entry = IcoEntry::Indexed {
            indices: index_view.clone(),
            palette: palette.clone(),
            encoding,
            opacity: Some(mask.clone()),
        };
        let file = encode_entries(&[entry], Default::default()).unwrap();
        let ico = Ico::parse(&file).unwrap();
        let raster = ico.decode(0, None, Unstoppable).unwrap();
        assert_eq!(raster.as_view().as_contiguous_bytes().unwrap(), expected);
    }

    let wide_layout = SampleLayout::new(SampleType::U32, ChannelOrder::Rgba)
        .try_with_packing(BitPacking::Bitfields {
            bits: [10, 10, 10, 2],
            shifts: [20, 10, 0, 30],
        })
        .unwrap();
    let wide = PixelFormat::new(wide_layout, ColorSpace::SRGB_ALPHA).unwrap();
    let values = [1023, 512, 341, 682, 1, 1000];
    let packed = [
        (values[0] << 20) | (values[1] << 10) | values[2],
        (2 << 30) | (values[3] << 20) | (values[4] << 10) | values[5],
    ]
    .map(u32::to_ne_bytes);
    let view = PixelView::from_bytes(packed.as_flattened(), 2, 1, &wide).unwrap();
    let entry = IcoEntry::Bitfields {
        pixels: view,
        opacity: None,
    };
    let ico = encode_entries(&[entry], Default::default()).unwrap();
    assert_eq!(ico[22 + 108 + 8], 0x80);
    let raster = Ico::parse(&ico)
        .unwrap()
        .decode(0, None, Unstoppable)
        .unwrap();
    assert_eq!(raster.format().layout(), SampleLayout::RGBA16);
    let words = raster
        .as_view()
        .as_contiguous_bytes()
        .unwrap()
        .as_chunks::<2>()
        .0;
    let want = [65535u16, 32800, 21845, 0, 43690, 64, 64062, 43690];
    let got: Vec<_> = words.iter().copied().map(u16::from_ne_bytes).collect();
    assert_eq!(got, want);
}

#[cfg(feature = "dib-png")]
#[test]
fn compressed_dib_v5_preserves_outer_icc_on_untagged_png() {
    use zenbitmaps::{
        BmpDecoderConfig, decode_bmp,
        dib::{Compression, compressed_dib_header, decode_dib, wrap_bmp_with_profile},
    };
    use zenpixels::{ColorSpace, RenderingIntent};

    const PROFILE_BMP: &[u8] = include_bytes!("fixtures/bmp-v5-display-p3.bmp");
    let profile = &PROFILE_BMP[154..];
    let mut untagged = PNG[..8].to_vec();
    let mut chunks = &PNG[8..];
    while let Some((header, _)) = chunks.split_first_chunk::<8>() {
        let size = u32::from_be_bytes(*header.first_chunk().unwrap()) as usize + 12;
        let (chunk, rest) = chunks.split_at(size);
        if !matches!(
            &header[4..],
            b"iCCP" | b"gAMA" | b"cHRM" | b"sRGB" | b"cICP"
        ) {
            untagged.extend_from_slice(chunk);
        }
        chunks = rest;
    }
    let mut v5 = vec![0; 124];
    let header = compressed_dib_header(Compression::Png, &untagged, None, Unstoppable).unwrap();
    v5[..40].copy_from_slice(&header);
    v5[..4].copy_from_slice(&124u32.to_le_bytes());
    v5[56..60].copy_from_slice(&0x4d42_4544_u32.to_le_bytes());
    v5[108..112].copy_from_slice(&2u32.to_le_bytes());
    v5[112..116].copy_from_slice(&124u32.to_le_bytes());
    v5[116..120].copy_from_slice(&(profile.len() as u32).to_le_bytes());
    v5.extend_from_slice(profile);

    let decoded = decode_dib(&v5, &untagged, None, Unstoppable).unwrap();
    let ColorSpace::Icc {
        profile: actual,
        intent,
        ..
    } = decoded.format().color()
    else {
        panic!("outer profile was lost");
    };
    assert_eq!(actual.as_ref(), profile);
    assert_eq!(*intent, RenderingIntent::RelativeColorimetric);
    assert_eq!(decoded.row(0), RGBA.repeat(4));
    let mut padded = v5.clone();
    padded.extend_from_slice(&[0, 0]);
    padded[116..120].copy_from_slice(&((profile.len() + 2) as u32).to_le_bytes());
    let padded = decode_dib(&padded, &untagged, None, Unstoppable).unwrap();
    assert_eq!(padded.format(), decoded.format());
    assert_eq!(padded.row(0), decoded.row(0));

    let mut file = wrap_bmp_with_profile(
        Compression::Png,
        &untagged,
        profile,
        RenderingIntent::RelativeColorimetric,
        None,
        Unstoppable,
    )
    .unwrap();
    assert_eq!(&file[22..26], &16i32.to_le_bytes());
    assert_eq!(&file[138..138 + untagged.len()], &untagged);
    assert!(file.ends_with(profile));
    let packed = decode_bmp(&file, &BmpDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(packed.format(), decoded.format());
    assert_eq!(packed.row(0), decoded.row(0));
    file[126..130].copy_from_slice(&124u32.to_le_bytes());
    assert!(decode_bmp(&file, &BmpDecoderConfig::new(), Unstoppable).is_err());

    v5[20..24].copy_from_slice(&(PNG.len() as u32).to_le_bytes());
    v5[124 + 67] ^= 1;
    assert!(decode_dib(&v5, PNG, None, Unstoppable).is_err());
}

#[cfg(feature = "dib-jpeg")]
#[test]
fn compressed_dib_v5_preserves_outer_icc_on_jpeg() {
    use zenbitmaps::dib::{Compression, wrap_bmp_with_profile};
    use zenbitmaps::{BmpDecoderConfig, decode_bmp};
    use zenjpeg::container::MarkerKind;
    use zenpixels::{ColorSpace, RenderingIntent};

    let marker = zenjpeg::container::iter(JPEG)
        .find(|marker| {
            matches!(marker.kind, MarkerKind::App(2))
                && marker.payload.starts_with(b"ICC_PROFILE\0")
        })
        .unwrap();
    let mut untagged = JPEG.to_vec();
    untagged.drain(marker.offset..marker.offset + marker.payload.len() + 4);
    let profile = &include_bytes!("fixtures/bmp-v5-display-p3.bmp")[154..];
    let wrapped = wrap_bmp_with_profile(
        Compression::Jpeg,
        &untagged,
        profile,
        RenderingIntent::RelativeColorimetric,
        None,
        Unstoppable,
    )
    .unwrap();
    let decoded = decode_bmp(&wrapped, &BmpDecoderConfig::new(), Unstoppable).unwrap();
    let ColorSpace::Icc {
        profile: actual, ..
    } = decoded.format().color()
    else {
        panic!("outer profile was lost");
    };
    assert_eq!(actual.as_ref(), profile);
    assert_eq!(decoded.row(0), [96, 136, 185].repeat(8));
    assert!(
        wrap_bmp_with_profile(
            Compression::Jpeg,
            JPEG,
            profile,
            RenderingIntent::RelativeColorimetric,
            None,
            Unstoppable,
        )
        .is_err()
    );
}

#[cfg(feature = "dib-png")]
#[test]
fn compressed_dib_resolves_linked_and_calibrated_color() {
    use zenbitmaps::bmp::{
        BmpCalibration, BmpColorReference, decode_resolving_color, inspect_color_reference,
    };
    use zenbitmaps::dib::{
        Compression, decode_dib_resolving_color, inspect_dib_color_reference,
        wrap_bmp_with_color_reference,
    };
    use zenbitmaps::{BmpDecoderConfig, decode_bmp};

    let mut untagged = PNG[..8].to_vec();
    let mut chunks = &PNG[8..];
    while let Some((header, _)) = chunks.split_first_chunk::<8>() {
        let size = u32::from_be_bytes(*header.first_chunk().unwrap()) as usize + 12;
        let (chunk, rest) = chunks.split_at(size);
        if !matches!(
            &header[4..],
            b"iCCP" | b"gAMA" | b"cHRM" | b"sRGB" | b"cICP"
        ) {
            untagged.extend_from_slice(chunk);
        }
        chunks = rest;
    }
    let profile = &include_bytes!("fixtures/bmp-v5-display-p3.bmp")[154..];
    let calibration = BmpCalibration::new(
        [
            [687194768, 354334802, 32212254],
            [322122547, 644245094, 107374182],
            [161061274, 64424509, 848256041],
        ],
        [144179, 117965, 163840],
    );
    for reference in [
        BmpColorReference::Calibrated(calibration),
        BmpColorReference::Calibrated(calibration.with_intent(2)),
        BmpColorReference::Linked {
            name: b"Display P3.icc",
            intent: 2,
        },
    ] {
        let file = wrap_bmp_with_color_reference(
            Compression::Png,
            &untagged,
            reference,
            None,
            Unstoppable,
        )
        .unwrap();
        assert!(decode_bmp(&file, &BmpDecoderConfig::new(), Unstoppable).is_err());
        assert_eq!(
            inspect_dib_color_reference(&file[14..]).unwrap(),
            Some(reference)
        );
        assert_eq!(
            inspect_color_reference(&file, Unstoppable).unwrap(),
            Some(reference)
        );
        let decoded = decode_resolving_color(&file, None, Unstoppable, |actual| {
            assert_eq!(actual, reference);
            Ok(Some(profile.into()))
        })
        .unwrap();
        let direct =
            decode_dib_resolving_color(&file[14..], &untagged, None, Unstoppable, |actual| {
                assert_eq!(actual, reference);
                Ok(Some(profile.into()))
            })
            .unwrap();
        assert_eq!(decoded.format(), direct.format());
        assert_eq!(decoded.row(0), RGBA.repeat(4));
        assert_eq!(decoded.row(0), direct.row(0));
    }
}
