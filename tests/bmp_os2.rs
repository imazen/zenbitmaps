#![cfg(feature = "bmp")]

use zenbitmaps::{BmpDecoderConfig, DecoderConfig as _, bmp};
use zenpixels::{PixelFormat, PixelView};

#[test]
fn os2_rle24_reads_both_literal_count_conventions() {
    let pixels = [15, 23, 28, 8, 19, 132, 87, 3, 200];
    let format = PixelFormat::RGB8_SRGB;
    let view = PixelView::from_bytes(&pixels, 3, 1, &format).unwrap();
    let bitmap = bmp::encode_os2_rle24(view, None).unwrap();
    assert_eq!(&bitmap[78..80], &[0, 3]);
    assert_eq!(&bitmap[89..], &[0, 0, 1]);
    for count in [3, 9] {
        let mut file = bitmap.clone();
        file[79] = count;
        let image = BmpDecoderConfig::new().decode(&file).unwrap();
        assert_eq!(image.pixel_format(), &format);
        assert_eq!(image.pixels().row(0), pixels);
        assert!(
            BmpDecoderConfig::new()
                .decode(&file[..file.len() - 1])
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
    let mut file = bmp::encode_os2_rle24(view, None).unwrap();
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
    let image = BmpDecoderConfig::new().decode(&file).unwrap();
    assert_eq!(image.pixels().row(0), pixels.as_flattened());
    assert!(
        BmpDecoderConfig::new()
            .decode(&file[..payload_end - 1])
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
    let file = bmp::encode_os2_rle24(view, None).unwrap();
    assert_eq!(&file[78..82], &[3, 18, 116, 39]);
    let image = BmpDecoderConfig::new().decode(&file).unwrap();
    assert_eq!(
        image.pixels().as_contiguous_bytes().unwrap(),
        pixels.as_flattened()
    );
}

#[test]
fn shortened_os2_header_stops_at_complete_fields() {
    let pixels = [15, 23, 28, 8, 19, 132, 87, 3, 200];
    let format = PixelFormat::RGB8_SRGB;
    let view = PixelView::from_bytes(&pixels, 3, 1, &format).unwrap();
    let full = bmp::encode_os2_rle24(view, None).unwrap();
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
        let image = BmpDecoderConfig::new().decode(&file).unwrap();
        assert_eq!(image.pixels().row(0), pixels);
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
fn os2_huffman_decodes_bilevel_rows_and_honors_limits() {
    // 7x2 OS/2 Huffman 1D BMP (pixels: [0,255,255,0,255,0,255] / [255,0,0,0,0,255,255],
    // encoded with EOL per row, BlackIs1 polarity, palette [white, black]).
    // Row 0: white(0) black(1) white(2) black(1) white(1) black(1) white(1)
    // Row 1: white(1) black(4) white(2)
    let mut file = vec![0u8; 86];
    file[..2].copy_from_slice(b"BM");
    file[2..6].copy_from_slice(&78u32.to_le_bytes());
    file[10..14].copy_from_slice(&86u32.to_le_bytes());
    file[14..18].copy_from_slice(&64u32.to_le_bytes());
    file[18..22].copy_from_slice(&7u32.to_le_bytes());
    file[22..26].copy_from_slice(&2u32.to_le_bytes());
    file[26..30].copy_from_slice(&[1, 0, 1, 0]);
    file[30..34].copy_from_slice(&3u32.to_le_bytes());
    file[46..50].copy_from_slice(&2u32.to_le_bytes());
    file[78..82].copy_from_slice(&[255, 255, 255, 0]);
    // Bottom-up row order: row 1 first, then row 0.
    // Row 1: EOL (000000000001) + W(1)=000111 + B(4)=011 + W(2)=0111
    // Row 0: EOL (000000000001) + W(0)=00110101 + B(1)=010 + W(2)=0111 + B(1)=010 + W(1)=000111 + B(1)=010 + W(1)=000111
    let bits = concat!(
        "000000000001",
        "000111",
        "011",
        "0111",
        "000000000001",
        "00110101",
        "010",
        "0111",
        "010",
        "000111",
        "010",
        "000111",
    );
    let mut payload = Vec::new();
    for chunk in bits.as_bytes().chunks(8) {
        let mut b = 0u8;
        for (i, &c) in chunk.iter().enumerate() {
            if c == b'1' {
                b |= 0x80 >> i;
            }
        }
        payload.push(b);
    }
    file[34..38].copy_from_slice(&(payload.len() as u32).to_le_bytes());
    file.extend_from_slice(&payload);

    let decoded = BmpDecoderConfig::new().decode(&file).unwrap();
    let data = [0, 255, 255, 0, 255, 0, 255, 255, 0, 0, 0, 0, 255, 255];
    let expected: Vec<_> = data.into_iter().flat_map(|value| [value; 3]).collect();
    assert_eq!(decoded.pixels().as_contiguous_bytes().unwrap(), expected);
    #[cfg(feature = "inventory")]
    {
        use zencodec::decode::{DecodeJob, DecoderConfig};
        use zencodec::inventory::Disposition;
        let limits = zenbitmaps::Limits {
            max_memory_bytes: Some(expected.len() as u64),
            ..Default::default()
        };
        assert!(
            BmpDecoderConfig::new()
                .with_limits(limits)
                .decode(&file)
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
    let (width, rows) = (17u32, 3u32);
    let mut file = vec![0u8; 82];
    file[..2].copy_from_slice(b"BM");
    file[2..6].copy_from_slice(&78u32.to_le_bytes());
    file[10..14].copy_from_slice(&82u32.to_le_bytes());
    file[14..18].copy_from_slice(&64u32.to_le_bytes());
    file[18..22].copy_from_slice(&width.to_le_bytes());
    file[22..26].copy_from_slice(&rows.to_le_bytes());
    file[26..30].copy_from_slice(&[1, 0, 1, 0]);
    file[30..34].copy_from_slice(&3u32.to_le_bytes());
    file[46..50].copy_from_slice(&1u32.to_le_bytes());
    file[78..82].copy_from_slice(&[255, 255, 255, 0]);
    // W(17) = 101011 (6 bits), byte-aligned per row with 2 zero pad bits -> 0xAC per row.
    file.extend_from_slice(&[0b1010_1100; 3]);
    let payload_size = (file.len() - 82) as u32;
    file[34..38].copy_from_slice(&payload_size.to_le_bytes());
    let decoded = BmpDecoderConfig::new().decode(&file).unwrap();
    assert_eq!(decoded.pixels().as_contiguous_bytes().unwrap(), [255; 153]);
}

#[test]
fn os2_rle24_with_40_byte_header_dispatches_as_bitmap() {
    let pixels = [15, 23, 28, 8, 19, 132, 87, 3, 200];
    let format = PixelFormat::RGB8_SRGB;
    let view = PixelView::from_bytes(&pixels, 3, 1, &format).unwrap();
    let mut file = bmp::encode_os2_rle24(view, None).unwrap();
    file.drain(54..78);
    let file_len = file.len() as u32;
    file[2..6].copy_from_slice(&file_len.to_le_bytes());
    file[10..14].copy_from_slice(&54u32.to_le_bytes());
    file[14..18].copy_from_slice(&40u32.to_le_bytes());
    let decoded = BmpDecoderConfig::new().decode(&file).unwrap();
    assert_eq!(decoded.pixels().row(0), pixels);
}
