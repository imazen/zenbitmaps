//! Independent artifact expectations, including the native raster descriptor.
//! Fixture provenance and reference tools are recorded in fixtures/README.md.

use zenbitmaps::Unstoppable;
use zenpixels::PixelFormat;

macro_rules! fixture {
    ($name:literal) => {
        &include_bytes!(concat!("fixtures/variants/", $name))[..]
    };
}

#[cfg(feature = "zencodec")]
fn check_delivery<C: zencodec::decode::DecoderConfig>(
    config: C,
    file: &[u8],
    expected: zenpixels::PixelView<'_>,
) {
    use std::borrow::Cow;
    use zencodec::decode::{Decode, DecodeJob};
    use zencodec_io::{CollectSink, drive_from_slice};

    let expected_bytes = expected.as_contiguous_bytes().unwrap();
    let job = || config.clone().job();
    let preflight = job().output_info(file).unwrap();
    assert_eq!(
        (preflight.width, preflight.height),
        (expected.width(), expected.height())
    );
    assert_eq!(&preflight.native_format, expected.format());

    let image = job()
        .decoder(Cow::Borrowed(file), &[])
        .unwrap()
        .decode()
        .unwrap();
    assert_eq!(image.pixel_format(), expected.format());
    assert_eq!(
        image.pixels().as_contiguous_bytes().unwrap(),
        expected_bytes
    );

    let mut sink = CollectSink::new();
    let info = job()
        .push_decoder(Cow::Borrowed(file), &mut sink, &[])
        .unwrap();
    assert_eq!(&info.native_format, expected.format());
    assert_eq!(sink.bytes(), expected_bytes);

    for chunk in [1, 17, file.len()] {
        let mut decoder = job().dyn_incremental_decoder(&[]).unwrap();
        let mut sink = CollectSink::new();
        let (info, _) = drive_from_slice(&mut *decoder, file, &mut sink, None, chunk).unwrap();
        assert_eq!(&info.native_format, expected.format());
        assert_eq!(sink.bytes(), expected_bytes);
    }
}

#[test]
fn scaled_pfm_netpbm_reference_files() {
    use zenbitmaps::{
        PfmByteOrder, PfmOptions, PfmScaleConvention, decode_pfm_raster, encode_pfm_view,
    };
    let expected = [0.125f32, 0.375, 0.625, 0.875].map(f32::to_ne_bytes);
    for (file, order) in [
        (fixture!("pfm-big-scale2.pfm"), PfmByteOrder::BigEndian),
        (
            fixture!("pfm-little-scale2.pfm"),
            PfmByteOrder::LittleEndian,
        ),
    ] {
        let convention = PfmScaleConvention::Netpbm;
        let image = decode_pfm_raster(file, convention, None, Unstoppable).unwrap();
        assert_eq!((image.width(), image.height()), (2, 2));
        assert_eq!(image.format(), &PixelFormat::GRAYF32_LINEAR);
        assert_eq!(
            image.as_view().as_contiguous_bytes().unwrap(),
            expected.as_flattened()
        );

        let options = PfmOptions::new()
            .with_byte_order(order)
            .with_scale_convention(convention)
            .try_with_scale(2.0)
            .unwrap();
        let encoded = encode_pfm_view(image.as_view(), options, Unstoppable).unwrap();
        // PFM permits equivalent decimal spellings of the scale.
        assert_eq!(&encoded[encoded.len() - 16..], &file[file.len() - 16..]);
        #[cfg(feature = "zencodec")]
        check_delivery(
            zenbitmaps::PnmDecoderConfig::new().with_pfm_scale_convention(convention),
            file,
            image.as_view(),
        );
    }
}

#[test]
fn pfm_refuses_a_scale_that_loses_a_sample() {
    use zenbitmaps::{BitmapError, PfmOptions, encode_pfm_view};
    let format = PixelFormat::GRAYF32_LINEAR;
    let smallest = f32::from_bits(1).to_ne_bytes();
    let view = zenpixels::PixelView::from_bytes(&smallest, 1, 1, &format).unwrap();
    let half_on_wire = PfmOptions::default().try_with_scale(2.0).unwrap();
    assert!(matches!(
        encode_pfm_view(view, half_on_wire, Unstoppable)
            .unwrap_err()
            .error(),
        BitmapError::InvalidData(_)
    ));
    for scale in [0.0, f32::NAN, f32::INFINITY] {
        assert!(PfmOptions::new().try_with_scale(scale).is_err());
    }
}

#[test]
fn pam_reference_sequence_with_interleaved_and_wide_frames() {
    use zenbitmaps::decode_pam_next_codes;
    let mut remaining = fixture!("pam-wide-sequence.pam");
    let (info, codes) = decode_pam_next_codes(&mut remaining, None, Unstoppable)
        .unwrap()
        .unwrap();
    assert_eq!(
        (info.width(), info.height(), info.depth(), info.maxval()),
        (2, 2, 257, 4095)
    );
    assert_eq!(info.tuple_type(), "SPECTRAL");
    assert_eq!((codes.width(), codes.height()), (514, 2));
    let words = codes
        .as_view()
        .as_contiguous_bytes()
        .unwrap()
        .as_chunks::<2>()
        .0;
    for (index, &word) in words.iter().enumerate() {
        assert_eq!(u16::from_ne_bytes(word), ((index * 253) % 4096) as u16);
    }
    let (info, codes) = decode_pam_next_codes(&mut remaining, None, Unstoppable)
        .unwrap()
        .unwrap();
    assert_eq!((info.width(), info.height(), info.depth()), (1, 1, 1));
    assert_eq!(codes.row(0), 0x1234u16.to_ne_bytes());
    assert!(
        decode_pam_next_codes(&mut remaining, None, Unstoppable)
            .unwrap()
            .is_none()
    );
}

#[cfg(feature = "zencodec")]
#[test]
fn farbfeld_reference_words_in_every_delivery_mode() {
    use zenbitmaps::FarbfeldDecoderConfig;
    use zenpixels::{PixelFormat, PixelView};
    let file = include_bytes!("fixtures/rgba16-odd.ff");
    // The independent ImageMagick readback of the same synthetic image.
    let words = [
        0u16, 100, 65535, 1, 65535, 32768, 100, 65535, 23, 41, 91, 0, 511, 735, 15, 345, 912, 42,
        706, 1, 127, 128, 129, 130,
    ]
    .map(u16::to_ne_bytes);
    let format = PixelFormat::RGBA16_SRGB;
    let view = PixelView::from_bytes(words.as_flattened(), 3, 2, &format).unwrap();
    check_delivery(FarbfeldDecoderConfig::new(), file, view);
}

#[cfg(feature = "qoi")]
#[test]
fn qoi_reference_opcodes_and_transfer() {
    use zenbitmaps::decode_qoi_strict;
    use zenpixels::Transfer;
    let expected = [
        [17, 33, 65, 123],
        [30, 60, 90, 123],
        [29, 61, 90, 123],
        [32, 65, 96, 123],
        [32, 65, 96, 123],
        [32, 65, 96, 123],
        [32, 65, 96, 123],
        [17, 33, 65, 123],
        [1, 2, 3, 0],
    ];
    for (file, transfer) in [
        (fixture!("qoi-opcodes-0.qoi"), Transfer::Srgb),
        (fixture!("qoi-opcodes-1.qoi"), Transfer::Linear),
    ] {
        let image = decode_qoi_strict(file, None, Unstoppable).unwrap();
        assert_eq!((image.width, image.height), (3, 3));
        assert_eq!(image.pixel_format().transfer(), Some(transfer));
        assert_eq!(
            image
                .as_pixel_view()
                .unwrap()
                .as_contiguous_bytes()
                .unwrap(),
            expected.as_flattened()
        );
        for end in 0..file.len() {
            assert!(
                decode_qoi_strict(&file[..end], None, Unstoppable).is_err(),
                "accepted prefix {end}"
            );
        }
        #[cfg(feature = "zencodec")]
        check_delivery(
            zenbitmaps::QoiDecoderConfig::new(),
            file,
            image.as_pixel_view().unwrap(),
        );
    }
}

#[cfg(feature = "hdr")]
#[test]
fn radiance_reference_legacy_repeat_and_corrected_xyz() {
    use zenbitmaps::{HdrReadOptions, decode_hdr_raster};
    let options = HdrReadOptions::new();
    let file = fixture!("hdr-legacy-repeat.hdr");
    let image = decode_hdr_raster(file, options, None, Unstoppable).unwrap();
    let expected = [0x3f80_8000u32, 0x3f01_0000, 0x3e82_0000].map(u32::to_ne_bytes);
    assert_eq!(image.format(), &PixelFormat::RGBF32_LINEAR);
    assert_eq!((image.width(), image.height()), (257, 1));
    for pixel in image.row(0).as_chunks::<12>().0 {
        assert_eq!(pixel, expected.as_flattened());
    }
    #[cfg(feature = "zencodec")]
    check_delivery(zenbitmaps::HdrDecoderConfig::new(), file, image.as_view());

    let file = fixture!("hdr-xyze-p3.hdr");
    let xyz = decode_hdr_raster(file, options, None, Unstoppable).unwrap();
    let expected = [1106430326u32, 1104366613, 1074764331].map(u32::to_ne_bytes);
    assert_eq!(xyz.format().layout(), zenpixels::SampleLayout::XYZF32);
    assert_eq!((xyz.width(), xyz.height()), (1, 1));
    assert_eq!(xyz.row(0), expected.as_flattened());
    #[cfg(feature = "zencodec")]
    check_delivery(zenbitmaps::HdrDecoderConfig::new(), file, xyz.as_view());
}

#[cfg(feature = "tga")]
#[test]
fn tga_reference_interleave_wide_indices_and_extension_color() {
    use zenbitmaps::decode_tga_raster;
    let interleaved: Vec<u8> = (0..7u8)
        .flat_map(|y| (0..3).flat_map(move |x| [y * 20 + x * 7, y * 13 + x * 9, y * 31 + x * 6]))
        .collect();
    for (file, width, height, expected) in [
        (
            fixture!("tga-interleave2-raw.tga"),
            3,
            7,
            interleaved.as_slice(),
        ),
        (
            fixture!("tga-interleave4-rle.tga"),
            3,
            7,
            interleaved.as_slice(),
        ),
        (
            fixture!("tga-indexed16.tga"),
            3,
            2,
            &[
                101, 140, 160, 31, 71, 87, 101, 140, 160, 31, 71, 87, 31, 71, 87, 101, 140, 160,
            ],
        ),
    ] {
        let image = decode_tga_raster(file, None, Unstoppable).unwrap();
        assert_eq!((image.width(), image.height()), (width, height));
        assert_eq!(image.format(), &PixelFormat::RGB8_SRGB);
        assert_eq!(image.as_view().as_contiguous_bytes().unwrap(), expected);
        #[cfg(feature = "zencodec")]
        check_delivery(zenbitmaps::TgaDecoderConfig::new(), file, image.as_view());
    }
    let file = fixture!("tga-associated.tga");
    let image = decode_tga_raster(file, None, Unstoppable).unwrap();
    assert_eq!(image.format().alpha(), zenpixels::AlphaMode::Premultiplied);
    assert_eq!(image.row(0), &[12, 30, 80, 128, 0, 0, 0, 0, 9, 10, 11, 255]);
    let ext = zenbitmaps::inspect_tga_extension(file).unwrap().unwrap();
    let (num, den) = ext.gamma().unwrap();
    let output = zenbitmaps::encode_tga_with_options(
        image.as_view(),
        zenbitmaps::TgaWriteOptions::new()
            .with_gamma(num, den)
            .with_pixel_aspect_ratio(4, 3),
        Unstoppable,
    )
    .unwrap();
    let ext = zenbitmaps::inspect_tga_extension(&output).unwrap().unwrap();
    assert_eq!(
        (ext.gamma(), ext.pixel_aspect_ratio(), ext.attributes_type()),
        (Some((num, den)), Some((4, 3)), 4)
    );
    assert_eq!(
        decode_tga_raster(&output, None, Unstoppable)
            .unwrap()
            .row(0),
        image.row(0)
    );
    #[cfg(feature = "zencodec")]
    check_delivery(
        zenbitmaps::TgaDecoderConfig::new().with_extension_color(true),
        file,
        image.as_view(),
    );
}

#[cfg(feature = "tga")]
#[test]
fn tga_deark_reference_auxiliary_records() {
    let file = fixture!("tga-metadata.tga");
    let ext = zenbitmaps::inspect_tga_extension(file).unwrap().unwrap();
    assert_eq!(ext.author(), b"Bitmap Test");
    assert_eq!(
        ext.color_correction_table().unwrap().unwrap(),
        &[0x37; 2048]
    );
    assert_eq!(ext.postage_stamp().unwrap().unwrap(), &[1, 1, 49, 25, 19]);
    assert_eq!(
        ext.scanline_table().unwrap().unwrap(),
        [18u32, 24].map(u32::to_le_bytes)
    );
    let entries = zenbitmaps::inspect_tga_developer(file).unwrap().unwrap();
    assert_eq!(entries.len(), 2);
    assert_eq!(entries.entry(0).unwrap(), (42, b"data".as_slice()));
    assert_eq!(entries.entry(1).unwrap(), (256, b"".as_slice()));
    let image = zenbitmaps::decode_tga_raster(file, None, Unstoppable).unwrap();
    assert_eq!(
        image.as_view().as_contiguous_bytes().unwrap(),
        &[19, 25, 49, 100, 22, 14, 90, 14, 33, 7, 1, 3]
    );
    let copied = zenbitmaps::encode_tga_with_options(
        image.as_view(),
        zenbitmaps::TgaWriteOptions::new()
            .with_metadata(zenbitmaps::TgaMetadata::new().with_records_from(ext)),
        Unstoppable,
    )
    .unwrap();
    let copied = zenbitmaps::inspect_tga_extension(&copied).unwrap().unwrap();
    // Text and software fields are copied, while file offsets are regenerated.
    assert_eq!(&copied.bytes()[2..474], &ext.bytes()[2..474]);
}

#[cfg(feature = "bmp")]
#[test]
fn os2_reference_rle24_huffman_and_array() {
    use zenbitmaps::{BmpArray, decode_bmp_raster};
    let rgb = [
        15, 23, 28, 8, 19, 132, 87, 3, 200, 10, 11, 12, 20, 21, 22, 30, 31, 32, 40, 41, 42, 1, 0,
        52, 60, 61, 62,
    ];
    for file in [
        fixture!("os2-rle24-byte.bmp"),
        fixture!("os2-rle24-pixel.bmp"),
    ] {
        let image = decode_bmp_raster(file, None, Unstoppable).unwrap();
        assert_eq!(image.as_view().as_contiguous_bytes().unwrap(), rgb);
        #[cfg(feature = "zencodec")]
        check_delivery(zenbitmaps::BmpDecoderConfig::new(), file, image.as_view());
    }

    let file = fixture!("os2-rle24-delta.bmp");
    let image = decode_bmp_raster(file, None, Unstoppable).unwrap();
    assert_eq!(image.row(0), [0, 0, 0, 10, 20, 40, 10, 20, 40, 10, 20, 40]);
    assert_eq!(image.row(1), [0; 12]);
    assert_eq!(
        image.row(2),
        [15, 60, 90, 15, 60, 90, 15, 60, 90, 15, 60, 90]
    );

    let file = fixture!("os2-huffman.bmp");
    let image = decode_bmp_raster(file, None, Unstoppable).unwrap();
    assert_eq!((image.width(), image.height()), (19, 13));
    for y in 0..image.height() {
        for (x, pixel) in image.row(y).as_chunks::<3>().0.iter().enumerate() {
            let level = if (x as u32 * 3 + y * 2) % 7 < 4 {
                255
            } else {
                0
            };
            assert_eq!(*pixel, [level; 3]);
        }
    }
    #[cfg(feature = "zencodec")]
    check_delivery(zenbitmaps::BmpDecoderConfig::new(), file, image.as_view());

    let array = BmpArray::parse(fixture!("os2-short-palette-array.bmp"), Unstoppable).unwrap();
    assert_eq!(array.entries().len(), 2);
    for (index, rgb) in [[10, 20, 30, 40, 50, 60], [40, 50, 60, 10, 20, 30]]
        .into_iter()
        .enumerate()
    {
        assert_eq!(array.decode(index, None, Unstoppable).unwrap().row(0), rgb);
    }
}

#[cfg(feature = "bmp")]
#[test]
fn windows_bitmap_reference_profiles_and_bitfields() {
    use zenbitmaps::{BmpColorReference, decode_bmp_raster, inspect_bmp_color_reference};
    let calibrated = fixture!("bmp-calibrated-v4.bmp");
    let Some(BmpColorReference::Calibrated(fields)) =
        inspect_bmp_color_reference(calibrated, Unstoppable).unwrap()
    else {
        panic!("missing calibration")
    };
    assert_eq!(fields.gamma(), [144179, 117965, 163840]);
    assert_eq!(
        fields.endpoints(),
        [
            [687194768, 354334802, 32212254],
            [322122547, 644245094, 107374182],
            [161061274, 64424509, 848256041]
        ]
    );
    let linked = fixture!("bmp-linked-v5.bmp");
    assert_eq!(
        inspect_bmp_color_reference(linked, Unstoppable).unwrap(),
        Some(BmpColorReference::Linked {
            name: b"Display P3.icc",
            intent: 2
        })
    );
    for file in [calibrated, linked] {
        let image = decode_bmp_raster(file, None, Unstoppable).unwrap();
        assert_eq!(image.format().transfer(), None);
        assert_eq!(
            image.as_view().as_contiguous_bytes().unwrap(),
            &[180, 89, 32, 44, 188, 123, 52, 32, 240, 12, 120, 170]
        );
    }
    let file = fixture!("bmp-rgb565.bmp");
    let image = decode_bmp_raster(file, None, Unstoppable).unwrap();
    assert_eq!(image.row(0), [255, 0, 0, 0, 255, 0, 0, 0, 255]);
    #[cfg(feature = "zencodec")]
    check_delivery(zenbitmaps::BmpDecoderConfig::new(), file, image.as_view());
}

#[cfg(feature = "bmp")]
#[test]
fn bmp_gray_view_matches_reference_palette_and_top_down_rows() {
    use zenbitmaps::{BmpRasterOptions, encode_bmp_view};
    let format = PixelFormat::GRAY8_SRGB;
    let samples = [4, 128, 255, 99, 16, 1];
    let view = zenpixels::PixelView::from_bytes(&samples, 3, 2, &format).unwrap();
    let density = BmpRasterOptions::new().with_top_down(true);
    let file = encode_bmp_view(view, density, Unstoppable).unwrap();
    assert_eq!(file, fixture!("bmp-gray-top-down.bmp"));
}

#[cfg(feature = "ico")]
#[test]
fn windows_icon_reference_rle_and_wide_masks() {
    use zenbitmaps::ico::Ico;
    let file = fixture!("ico-rle8-and-mask.ico");
    let icon = Ico::parse(file).unwrap();
    let image = icon.decode(0, None, Unstoppable).unwrap();
    assert_eq!(
        image.row(0),
        [15, 110, 190, 255, 90, 60, 40, 0, 90, 60, 40, 255]
    );
    assert_eq!(
        image.row(1),
        [90, 60, 40, 0, 15, 110, 190, 255, 15, 110, 190, 255]
    );
    for end in 0..file.len() {
        assert!(
            Ico::parse(&file[..end])
                .and_then(|ico| ico.decode(0, None, Unstoppable))
                .is_err()
        );
    }
    let file = fixture!("ico-rgb10a2.ico");
    let image = Ico::parse(file)
        .unwrap()
        .decode(0, None, Unstoppable)
        .unwrap();
    let expected = [65535u16, 32800, 21845, 0, 43690, 64, 64062, 43690].map(u16::to_ne_bytes);
    assert_eq!(image.format().layout(), zenpixels::SampleLayout::RGBA16);
    assert_eq!(image.row(0), expected.as_flattened());
}

#[cfg(feature = "ico")]
#[test]
fn windows_rgb24_icon_writer_keeps_native_bgr_and_binary_opacity() {
    use zenbitmaps::ico::{Ico, IcoEntry, encode_entries};
    use zenpixels::PixelView;

    let rgb = PixelFormat::BGR8_SRGB;
    let bgr = [
        45, 30, 15, 9, 6, 3, 77, 55, 22, 51, 33, 17, 63, 42, 21, 20, 12, 4,
    ];
    let view = PixelView::from_bytes(&bgr, 3, 2, &rgb).unwrap();
    let gray = PixelFormat::GRAY8_SRGB;
    let opacity = PixelView::from_bytes(&[255, 0, 255, 0, 255, 255], 3, 2, &gray).unwrap();
    let icon = encode_entries(
        &[IcoEntry::Rgb24 {
            pixels: view,
            opacity: Some(opacity),
        }],
        Default::default(),
    )
    .unwrap();
    // A three-pixel XOR row takes 9 bytes plus 3 padding bytes. Mask
    // rows have a separate four-byte stride and are stored bottom-up.
    let payload = &icon[22..];
    assert_eq!(&payload[40..49], &bgr[9..]);
    assert_eq!(&payload[52..61], &bgr[..9]);
    assert_eq!(&payload[64..], &[0x80, 0, 0, 0, 0x40, 0, 0, 0]);
    let image = Ico::parse(&icon)
        .unwrap()
        .decode(0, None, Unstoppable)
        .unwrap();
    assert_eq!(image.row(0), [15, 30, 45, 255, 3, 6, 9, 0, 22, 55, 77, 255]);
    assert_eq!(
        image.row(1),
        [17, 33, 51, 0, 21, 42, 63, 255, 4, 12, 20, 255]
    );
}

#[cfg(feature = "dib-png")]
#[test]
fn compressed_dib_reference_icc_and_linked_profile() {
    use zenbitmaps::{BmpColorReference, decode_bmp_raster, decode_bmp_resolving_color};
    use zenpixels::ColorSpace;
    let file = fixture!("dib-png-padded-icc.bmp");
    let image = decode_bmp_raster(file, None, Unstoppable).unwrap();
    let linked = decode_bmp_resolving_color(
        fixture!("dib-png-linked.bmp"),
        None,
        Unstoppable,
        |reference| {
            assert_eq!(
                reference,
                BmpColorReference::Linked {
                    name: b"Display P3.icc",
                    intent: 2
                }
            );
            Ok(Some(
                include_bytes!("fixtures/bmp-v5-display-p3.bmp")[154..].into(),
            ))
        },
    )
    .unwrap();
    for image in [image, linked] {
        assert_eq!((image.width(), image.height()), (16, 16));
        let ColorSpace::Icc { profile, .. } = image.format().color() else {
            panic!("lost DIB ICC")
        };
        assert_eq!(
            profile.as_ref(),
            &include_bytes!("fixtures/bmp-v5-display-p3.bmp")[154..]
        );
        for row in 0..16 {
            assert_eq!(
                image.row(row),
                [
                    17, 85, 201, 255, 75, 40, 200, 0, 0, 25, 40, 128, 255, 20, 40, 255
                ]
                .repeat(4)
            );
        }
    }
}

#[cfg(feature = "dib-jpeg")]
#[test]
fn progressive_grayscale_jpeg_in_a_bitmap_container() {
    use zenbitmaps::{
        decode_bmp_raster,
        dib::{Compression, wrap_bmp},
    };
    let file = fixture!("dib-gray-progressive.jpg");
    let wrapped = wrap_bmp(Compression::Jpeg, file, None, Unstoppable).unwrap();
    assert_eq!(&wrapped[54..], file);
    let image = decode_bmp_raster(&wrapped, None, Unstoppable).unwrap();
    assert_eq!((image.width(), image.height()), (17, 9));
    assert_eq!(image.format(), &PixelFormat::GRAY8_SRGB);
    for y in 0..9 {
        assert_eq!(
            image.row(y),
            [
                17, 17, 17, 17, 17, 17, 17, 17, 103, 103, 103, 103, 103, 103, 103, 103, 230
            ]
        );
    }
    let limits = zenbitmaps::Limits {
        max_width: Some(16),
        ..Default::default()
    };
    assert!(matches!(
        decode_bmp_raster(&wrapped, Some(&limits), Unstoppable)
            .unwrap_err()
            .error(),
        zenbitmaps::BitmapError::LimitExceeded(_)
    ));
}
