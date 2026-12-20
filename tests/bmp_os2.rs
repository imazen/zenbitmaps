#![cfg(feature = "bmp")]

use zenbitmaps::{BmpDecoderConfig, Unstoppable, bmp, decode_bmp};
use zenpixels::{PixelFormat, PixelView};

#[test]
fn os2_rle24_reads_both_literal_count_conventions() {
    let pixels = [15, 23, 28, 8, 19, 132, 87, 3, 200];
    let format = PixelFormat::RGB8_SRGB;
    let view = PixelView::from_bytes(&pixels, 3, 1, &format).unwrap();
    let bitmap = bmp::encode_os2_rle24(view, Unstoppable).unwrap();
    assert_eq!(&bitmap[78..80], &[0, 3]);
    assert_eq!(&bitmap[89..], &[0, 0, 1]);
    for count in [3, 9] {
        let mut file = bitmap.clone();
        file[79] = count;
        let image = decode_bmp(&file, &BmpDecoderConfig::new(), Unstoppable).unwrap();
        assert_eq!(image.format(), &format);
        assert_eq!(image.as_view().row(0), pixels);
        assert!(
            decode_bmp(
                &file[..file.len() - 1],
                &BmpDecoderConfig::new(),
                Unstoppable
            )
            .is_err()
        );
    }
}

#[test]
fn os2_rle24_uses_full_payload_when_both_literal_counts_parse() {
    let pixels = [
        [15, 23, 28],
        [8, 19, 132],
        [87, 3, 200],
        [10, 11, 12],
        [20, 21, 22],
        [30, 31, 32],
        [40, 41, 42],
        [1, 0, 52],
        [60, 61, 62],
    ];
    let format = PixelFormat::RGB8_SRGB;
    let view = PixelView::from_bytes(pixels.as_flattened(), 9, 1, &format).unwrap();
    let mut file = bmp::encode_os2_rle24(view, Unstoppable).unwrap();
    file.truncate(78);
    file.extend_from_slice(&[0, 9, 28, 23, 15, 132, 19, 8, 200, 3, 87, 0]);
    for &[r, g, b] in &pixels[3..] {
        file.extend_from_slice(&[1, b, g, r]);
    }
    file.extend_from_slice(&[0, 1]);
    let payload_end = file.len();
    let payload_len = (payload_end - 78) as u32;
    file[34..38].copy_from_slice(&payload_len.to_le_bytes());
    file.extend_from_slice(&[10, 20, 30, 40]);
    let file_len = file.len() as u32;
    file[2..6].copy_from_slice(&file_len.to_le_bytes());

    // Interpreting the count as pixels would mistake the fifth run's green
    // and red values for an end marker, six bytes before the real marker.
    let image = decode_bmp(&file, &BmpDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(image.as_view().row(0), pixels.as_flattened());
    assert!(
        decode_bmp(
            &file[..payload_end - 1],
            &BmpDecoderConfig::new(),
            Unstoppable
        )
        .is_err()
    );
    #[cfg(feature = "inventory")]
    {
        use zencodec::decode::{DecodeJob, DecoderConfig};
        use zencodec::inventory::Disposition;
        let inventory = zenbitmaps::BmpDecoderConfig::new()
            .job()
            .inventory(&file)
            .unwrap();
        let raster = inventory
            .parts()
            .iter()
            .find(|part| part.disposition() == Disposition::ImageData)
            .unwrap();
        assert_eq!(raster.range(), 78..payload_end as u64);
    }
}

#[test]
fn os2_rle24_keeps_uneven_rows_and_repeat_orientation() {
    let pixels = [
        [1, 21, 30],
        [12, 25, 77],
        [4, 5, 30],
        [5, 29, 87],
        [57, 136, 58],
        [39, 116, 18],
        [39, 116, 18],
        [39, 116, 18],
        [16, 1, 3],
        [6, 4, 3],
    ];
    let format = PixelFormat::RGB8_SRGB;
    let view = PixelView::from_bytes(pixels.as_flattened(), 5, 2, &format).unwrap();
    let file = bmp::encode_os2_rle24(view, Unstoppable).unwrap();
    assert_eq!(&file[78..82], &[3, 18, 116, 39]);
    let image = decode_bmp(&file, &BmpDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(
        image.as_view().as_contiguous_bytes().unwrap(),
        pixels.as_flattened()
    );
}

#[test]
fn shortened_os2_header_stops_at_complete_fields() {
    let pixels = [15, 23, 28, 8, 19, 132, 87, 3, 200];
    let format = PixelFormat::RGB8_SRGB;
    let view = PixelView::from_bytes(&pixels, 3, 1, &format).unwrap();
    let full = bmp::encode_os2_rle24(view, Unstoppable).unwrap();
    for size in [
        16usize, 20, 24, 28, 32, 36, 40, 42, 44, 46, 48, 52, 56, 60, 64,
    ] {
        let mut file = full[..14 + size].to_vec();
        file.extend_from_slice(&[28, 23, 15, 132, 19, 8, 200, 3, 87, 0, 0, 0]);
        let file_len = file.len() as u32;
        file[2..6].copy_from_slice(&file_len.to_le_bytes());
        file[10..14].copy_from_slice(&((14 + size) as u32).to_le_bytes());
        file[14..18].copy_from_slice(&(size as u32).to_le_bytes());
        if size >= 20 {
            file[30..34].fill(0);
        }
        if size >= 24 {
            file[34..38].copy_from_slice(&12u32.to_le_bytes());
        }
        let info = bmp::probe(&file).unwrap();
        assert_eq!((info.width, info.height), (3, 1));
        assert_eq!(info.dpi_x.is_some(), size >= 28);
        assert_eq!(info.dpi_y.is_some(), size >= 32);
        let image = decode_bmp(&file, &BmpDecoderConfig::new(), Unstoppable).unwrap();
        assert_eq!(image.as_view().row(0), pixels);
        #[cfg(feature = "zencodec")]
        {
            use zencodec::decode::{DecodeJob, DecoderConfig};
            use zencodec_io::{CollectSink, drive_from_slice};
            let mut decoder = zenbitmaps::BmpDecoderConfig::new()
                .job()
                .dyn_incremental_decoder(&[])
                .unwrap();
            let mut sink = CollectSink::new();
            drive_from_slice(&mut *decoder, &file, &mut sink, None, 5).unwrap();
            assert_eq!(sink.bytes(), pixels, "header size {size}");
        }
    }
}

#[test]
fn os2_huffman_roundtrips_bilevel_rows() {
    let data = [0, 255, 255, 0, 255, 0, 255, 255, 0, 0, 0, 0, 255, 255];
    let format = PixelFormat::GRAY8_SRGB;
    let view = PixelView::from_bytes(&data, 7, 2, &format).unwrap();
    let file = bmp::encode_os2_huffman(view, Unstoppable).unwrap();
    assert_eq!(&file[30..34], &[3, 0, 0, 0]);
    let decoded = decode_bmp(&file, &BmpDecoderConfig::new(), Unstoppable).unwrap();
    let expected: Vec<_> = data.into_iter().flat_map(|value| [value; 3]).collect();
    assert_eq!(decoded.as_view().as_contiguous_bytes().unwrap(), expected);
    #[cfg(feature = "inventory")]
    {
        use zencodec::decode::{DecodeJob, DecoderConfig};
        use zencodec::inventory::Disposition;
        let limits = zenbitmaps::Limits {
            max_memory_bytes: Some(expected.len() as u64),
            ..Default::default()
        };
        assert!(
            decode_bmp(
                &file,
                &BmpDecoderConfig::new().with_limits(limits),
                Unstoppable
            )
            .is_err()
        );
        let inventory = zenbitmaps::BmpDecoderConfig::new()
            .job()
            .with_limits(zencodec::ResourceLimits::none().with_max_memory(expected.len() as u64))
            .inventory(&file)
            .unwrap();
        assert!(inventory.parts().iter().any(|part| {
            part.disposition() == Disposition::Skipped
                && part
                    .detail()
                    .is_some_and(|detail| detail.contains("job's limits"))
        }));
    }
}

#[test]
fn os2_huffman_row_alignment_with_a_single_palette_color() {
    use ccitt::{Align, Coding, Encoder, Params, Polarity};
    let (width, rows) = (17, 3);
    let pixels = [255u8; 51];
    let format = PixelFormat::GRAY8_SRGB;
    let view = PixelView::from_bytes(&pixels, width, rows, &format).unwrap();
    let mut file = bmp::encode_os2_huffman(view, Unstoppable).unwrap();
    file.truncate(82);
    file[10..14].copy_from_slice(&82u32.to_le_bytes());
    file[46..50].copy_from_slice(&1u32.to_le_bytes());
    let params = Params::new(Coding::Group3, width, Polarity::BlackIs1)
        .with_rows(rows)
        .with_end_of_block(false)
        .with_align(Align::RowStart);
    let mut encoder = Encoder::new(&params).unwrap();
    for _ in 0..rows {
        encoder.push(&[0; 3], &mut file).unwrap();
    }
    encoder.finish(&mut file).unwrap();
    let payload_size = (file.len() - 82) as u32;
    file[34..38].copy_from_slice(&payload_size.to_le_bytes());
    let decoded = decode_bmp(&file, &BmpDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(decoded.as_view().as_contiguous_bytes().unwrap(), [255; 153]);
}

#[test]
fn os2_rle24_with_40_byte_header_dispatches_as_bitmap() {
    let pixels = [15, 23, 28, 8, 19, 132, 87, 3, 200];
    let format = PixelFormat::RGB8_SRGB;
    let view = PixelView::from_bytes(&pixels, 3, 1, &format).unwrap();
    let mut file = bmp::encode_os2_rle24(view, Unstoppable).unwrap();
    file.drain(54..78);
    let file_len = file.len() as u32;
    file[2..6].copy_from_slice(&file_len.to_le_bytes());
    file[10..14].copy_from_slice(&54u32.to_le_bytes());
    file[14..18].copy_from_slice(&40u32.to_le_bytes());
    let decoded = decode_bmp(&file, &BmpDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(decoded.as_view().row(0), pixels);
}
