#![cfg(feature = "tga")]
//! Comprehensive TGA conformance tests.
//!
//! Tests all TGA image types, pixel depths, origins, RLE edge cases,
//! color maps, and error conditions using synthetic test data.

#[path = "support/pixels.rs"]
mod pixel_fixtures;

use enough::Unstoppable;
use zenbitmaps::*;

fn decode_tga(
    data: &[u8],
    cfg: &TgaDecoderConfig,
    stop: impl Stop + 'static,
) -> crate::pixel_fixtures::CodecResult<zenpixels::PixelBuf> {
    crate::pixel_fixtures::decode_with(cfg.clone(), data, stop)
}

#[allow(dead_code)]
fn encode_tga(
    view: zenpixels::PixelView<'_>,
    cfg: &TgaEncoderConfig,
    stop: impl Stop + 'static,
) -> crate::pixel_fixtures::CodecResult<Vec<u8>> {
    crate::pixel_fixtures::encode_with(cfg.clone(), view, stop)
}

/// Helper: build a minimal TGA file from parts.
#[allow(clippy::too_many_arguments)]
fn build_tga(
    image_type: u8,
    width: u16,
    height: u16,
    pixel_depth: u8,
    descriptor: u8,
    color_map_type: u8,
    color_map_start: u16,
    color_map_length: u16,
    color_map_depth: u8,
    id: &[u8],
    color_map: &[u8],
    pixel_data: &[u8],
) -> Vec<u8> {
    let mut buf = Vec::new();
    buf.push(id.len() as u8);
    buf.push(color_map_type);
    buf.push(image_type);
    buf.extend_from_slice(&color_map_start.to_le_bytes());
    buf.extend_from_slice(&color_map_length.to_le_bytes());
    buf.push(color_map_depth);
    buf.extend_from_slice(&0u16.to_le_bytes()); // x_origin
    buf.extend_from_slice(&0u16.to_le_bytes()); // y_origin
    buf.extend_from_slice(&width.to_le_bytes());
    buf.extend_from_slice(&height.to_le_bytes());
    buf.push(pixel_depth);
    buf.push(descriptor);
    buf.extend_from_slice(id);
    buf.extend_from_slice(color_map);
    buf.extend_from_slice(pixel_data);
    buf
}

/// Helper: build a simple uncompressed TGA.
fn build_simple_tga(
    image_type: u8,
    width: u16,
    height: u16,
    pixel_depth: u8,
    descriptor: u8,
    pixel_data: &[u8],
) -> Vec<u8> {
    build_tga(
        image_type,
        width,
        height,
        pixel_depth,
        descriptor,
        0,
        0,
        0,
        0,
        &[],
        &[],
        pixel_data,
    )
}

// ══════════════════════════════════════════════════════════════════════
// Type 2: Uncompressed true color
// ══════════════════════════════════════════════════════════════════════

#[test]
fn type2_24bit_1x1() {
    // Single BGR pixel → RGB
    let data = build_simple_tga(2, 1, 1, 24, 0x20, &[0, 128, 255]); // BGR
    let decoded = decode_tga(&data, &TgaDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(decoded.width(), 1);
    assert_eq!(decoded.height(), 1);
    assert_eq!(decoded.format().layout(), zenpixels::SampleLayout::RGB8);
    assert_eq!(
        decoded.as_view().as_contiguous_bytes().unwrap(),
        &[255, 128, 0]
    ); // RGB
}

#[test]
fn type2_24bit_2x2_bottom_origin() {
    // Bottom-left origin (descriptor bit5 = 0): rows stored bottom-to-top
    // Row 0 (bottom) = red, Row 1 (top) = blue
    let mut pixels = Vec::new();
    pixels.extend_from_slice(&[0, 0, 255, 0, 0, 255]); // bottom row: 2x red BGR
    pixels.extend_from_slice(&[255, 0, 0, 255, 0, 0]); // top row: 2x blue BGR
    let data = build_simple_tga(2, 2, 2, 24, 0, &pixels); // bit5=0 → bottom origin
    let decoded = decode_tga(&data, &TgaDecoderConfig::new(), Unstoppable).unwrap();
    // After flip: top row should be blue, bottom should be red
    let p = decoded.as_view().as_contiguous_bytes().unwrap();
    assert_eq!(&p[0..3], &[0, 0, 255]); // first output pixel: blue (was bottom→flipped to top)
    assert_eq!(&p[6..9], &[255, 0, 0]); // third pixel: red
}

#[test]
fn type2_24bit_2x2_top_origin() {
    // Top-left origin (descriptor bit5 = 1): rows stored top-to-bottom (no flip)
    let mut pixels = Vec::new();
    pixels.extend_from_slice(&[0, 0, 255, 0, 0, 255]); // top row: 2x red BGR
    pixels.extend_from_slice(&[255, 0, 0, 255, 0, 0]); // bottom row: 2x blue BGR
    let data = build_simple_tga(2, 2, 2, 24, 0x20, &pixels); // bit5=1 → top origin
    let decoded = decode_tga(&data, &TgaDecoderConfig::new(), Unstoppable).unwrap();
    let p = decoded.as_view().as_contiguous_bytes().unwrap();
    assert_eq!(&p[0..3], &[255, 0, 0]); // top row = red (as stored)
    assert_eq!(&p[6..9], &[0, 0, 255]); // bottom row = blue (as stored)
}

#[test]
fn type2_32bit_rgba() {
    // BGRA pixel with alpha
    let data = build_simple_tga(2, 1, 1, 32, 0x28, &[50, 100, 200, 128]); // BGRA, bit5=1, alpha_bits=8
    let decoded = decode_tga(&data, &TgaDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(decoded.format().layout(), zenpixels::SampleLayout::RGBA8);
    assert_eq!(
        decoded.as_view().as_contiguous_bytes().unwrap(),
        &[200, 100, 50, 128]
    ); // RGBA
}

#[test]
fn type2_32bit_2x2() {
    let pixels: Vec<u8> = vec![
        10, 20, 30, 255, 40, 50, 60, 200, // row 0
        70, 80, 90, 128, 100, 110, 120, 64, // row 1
    ];
    let data = build_simple_tga(2, 2, 2, 32, 0x28, &pixels); // top origin + 8 alpha bits
    let decoded = decode_tga(&data, &TgaDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(decoded.format().layout(), zenpixels::SampleLayout::RGBA8);
    // First pixel: BGRA(10,20,30,255) → RGBA(30,20,10,255)
    assert_eq!(
        &decoded.as_view().as_contiguous_bytes().unwrap()[0..4],
        &[30, 20, 10, 255]
    );
}

#[test]
fn left_origin_truecolor_keeps_strip_tails_and_cancellation() {
    use core::sync::atomic::{AtomicUsize, Ordering};

    struct StopAtTail(AtomicUsize);
    impl enough::Stop for StopAtTail {
        fn check(&self) -> core::result::Result<(), enough::StopReason> {
            if self.0.fetch_add(1, Ordering::Relaxed) == 3 {
                Err(enough::StopReason::Cancelled)
            } else {
                Ok(())
            }
        }
    }

    let (width, height) = (17, 33);
    let pixels: Vec<_> = (0..width * height)
        .map(|i| [i as u8, (i * 3) as u8, (i * 7) as u8, (i * 11) as u8])
        .collect();
    for (channels, alpha) in [(3, 0), (4, 8)] {
        let wire: Vec<_> = pixels
            .iter()
            .flat_map(|&[r, g, b, a]| [b, g, r, a].into_iter().take(channels))
            .collect();
        let expected: Vec<_> = pixels
            .iter()
            .flat_map(|p| &p[..channels])
            .copied()
            .collect();
        let bottom_up: Vec<_> = wire
            .chunks_exact(width as usize * channels)
            .rev()
            .flatten()
            .copied()
            .collect();
        for (descriptor, wire) in [(0x20 | alpha, &wire), (alpha, &bottom_up)] {
            let file = build_simple_tga(2, width, height, (channels * 8) as u8, descriptor, wire);
            assert_eq!(
                decode_tga(&file, &TgaDecoderConfig::new(), Unstoppable)
                    .unwrap()
                    .as_view()
                    .as_contiguous_bytes()
                    .unwrap(),
                expected
            );
            let error = decode_tga(
                &file,
                &TgaDecoderConfig::new(),
                StopAtTail(AtomicUsize::new(0)),
            )
            .unwrap_err();
            assert!(matches!(
                crate::pixel_fixtures::bitmap_error(&error),
                Some(BitmapError::Cancelled(_))
            ));
        }
    }
}

#[test]
fn type2_16bit_555() {
    // 16-bit 5-5-5 pixel: R=31, G=0, B=0 → all red
    // Bit layout: 0RRRRRGGGGGBBBBB, little-endian
    // R=31, G=0, B=0 → 0_11111_00000_00000 = 0x7C00
    let pixel = 0x7C00u16.to_le_bytes();
    let data = build_simple_tga(2, 1, 1, 16, 0x20, &pixel);
    let decoded = decode_tga(&data, &TgaDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(decoded.format().layout(), zenpixels::SampleLayout::RGB8);
    // R should be 255 (31 * 255 / 31), G=0, B=0
    assert_eq!(decoded.as_view().as_contiguous_bytes().unwrap()[0], 255);
    assert_eq!(decoded.as_view().as_contiguous_bytes().unwrap()[1], 0);
    assert_eq!(decoded.as_view().as_contiguous_bytes().unwrap()[2], 0);
}

#[test]
fn type2_16bit_green() {
    // G=31, R=0, B=0 → 0_00000_11111_00000 = 0x03E0
    let pixel = 0x03E0u16.to_le_bytes();
    let data = build_simple_tga(2, 1, 1, 16, 0x20, &pixel);
    let decoded = decode_tga(&data, &TgaDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(decoded.as_view().as_contiguous_bytes().unwrap()[0], 0);
    assert_eq!(decoded.as_view().as_contiguous_bytes().unwrap()[1], 255);
    assert_eq!(decoded.as_view().as_contiguous_bytes().unwrap()[2], 0);
}

#[test]
fn type2_16bit_blue() {
    // B=31, R=0, G=0 → 0_00000_00000_11111 = 0x001F
    let pixel = 0x001Fu16.to_le_bytes();
    let data = build_simple_tga(2, 1, 1, 16, 0x20, &pixel);
    let decoded = decode_tga(&data, &TgaDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(decoded.as_view().as_contiguous_bytes().unwrap()[0], 0);
    assert_eq!(decoded.as_view().as_contiguous_bytes().unwrap()[1], 0);
    assert_eq!(decoded.as_view().as_contiguous_bytes().unwrap()[2], 255);
}

#[test]
fn type2_15bit() {
    // 15-bit is treated identically to 16-bit
    let pixel = 0x7C00u16.to_le_bytes();
    let data = build_simple_tga(2, 1, 1, 15, 0x20, &pixel);
    let decoded = decode_tga(&data, &TgaDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(decoded.as_view().as_contiguous_bytes().unwrap()[0], 255);
}

// ══════════════════════════════════════════════════════════════════════
// Type 3: Uncompressed grayscale
// ══════════════════════════════════════════════════════════════════════

#[test]
fn type3_gray_1x1() {
    let data = build_simple_tga(3, 1, 1, 8, 0x20, &[128]);
    let decoded = decode_tga(&data, &TgaDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(decoded.format().layout(), zenpixels::SampleLayout::GRAY8);
    assert_eq!(decoded.as_view().as_contiguous_bytes().unwrap(), &[128]);
}

#[test]
fn type3_gray_3x2() {
    let pixels = [0, 64, 128, 192, 255, 32];
    let data = build_simple_tga(3, 3, 2, 8, 0x20, &pixels);
    let decoded = decode_tga(&data, &TgaDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(decoded.width(), 3);
    assert_eq!(decoded.height(), 2);
    assert_eq!(decoded.as_view().as_contiguous_bytes().unwrap(), &pixels);
}

#[test]
fn type3_gray_bottom_origin() {
    // bottom-left origin: row 0 (stored first) is bottom row
    let pixels = [10, 20, 30, 40]; // row0=bottom, row1=top
    let data = build_simple_tga(3, 2, 2, 8, 0, &pixels); // bit5=0
    let decoded = decode_tga(&data, &TgaDecoderConfig::new(), Unstoppable).unwrap();
    // After flip: output row 0 should be what was stored as row 1
    assert_eq!(
        decoded.as_view().as_contiguous_bytes().unwrap(),
        &[30, 40, 10, 20]
    );
}

// ══════════════════════════════════════════════════════════════════════
// Type 10: RLE true color
// ══════════════════════════════════════════════════════════════════════

#[test]
fn type10_rle_single_run() {
    // 2x1 image, one RLE packet: repeat 2 pixels of blue (BGR)
    let pixel_data = [0x81, 255, 0, 0]; // packet: run of 2, value = (255, 0, 0) BGR = blue
    let data = build_simple_tga(10, 2, 1, 24, 0x20, &pixel_data);
    let decoded = decode_tga(&data, &TgaDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(
        decoded.as_view().as_contiguous_bytes().unwrap(),
        &[0, 0, 255, 0, 0, 255]
    ); // 2x blue RGB
}

#[test]
fn type10_rle_single_literal() {
    // 2x1 image, one raw packet: 2 distinct pixels
    let pixel_data = [0x01, 0, 0, 255, 0, 255, 0]; // raw 2: red BGR, green BGR
    let data = build_simple_tga(10, 2, 1, 24, 0x20, &pixel_data);
    let decoded = decode_tga(&data, &TgaDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(
        decoded.as_view().as_contiguous_bytes().unwrap(),
        &[255, 0, 0, 0, 255, 0]
    ); // red RGB, green RGB
}

#[test]
fn type10_rle_mixed_packets() {
    // 4x1: run of 2 red + raw 2 (green, blue)
    let mut pixel_data = Vec::new();
    pixel_data.push(0x81); // run of 2
    pixel_data.extend_from_slice(&[0, 0, 255]); // red BGR
    pixel_data.push(0x01); // raw 2
    pixel_data.extend_from_slice(&[0, 255, 0]); // green BGR
    pixel_data.extend_from_slice(&[255, 0, 0]); // blue BGR
    let data = build_simple_tga(10, 4, 1, 24, 0x20, &pixel_data);
    let decoded = decode_tga(&data, &TgaDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(
        decoded.as_view().as_contiguous_bytes().unwrap(),
        &[255, 0, 0, 255, 0, 0, 0, 255, 0, 0, 0, 255]
    );
}

#[test]
fn type10_rle_32bit() {
    // RLE with alpha
    let pixel_data = [0x80, 50, 100, 200, 128]; // run of 1, BGRA
    let data = build_simple_tga(10, 1, 1, 32, 0x28, &pixel_data);
    let decoded = decode_tga(&data, &TgaDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(decoded.format().layout(), zenpixels::SampleLayout::RGBA8);
    assert_eq!(
        decoded.as_view().as_contiguous_bytes().unwrap(),
        &[200, 100, 50, 128]
    ); // RGBA
}

#[test]
fn type10_rle_max_run() {
    // Maximum run length: 128 pixels (packet header = 0xFF)
    let pixel_data = [0xFF, 0, 0, 255]; // run of 128, red BGR
    // 128x1 image
    let data = build_simple_tga(10, 128, 1, 24, 0x20, &pixel_data);
    let decoded = decode_tga(&data, &TgaDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(decoded.width(), 128);
    for chunk in decoded
        .as_view()
        .as_contiguous_bytes()
        .unwrap()
        .as_chunks::<3>()
        .0
    {
        assert_eq!(chunk, &[255, 0, 0]);
    }
}

// ══════════════════════════════════════════════════════════════════════
// Type 11: RLE grayscale
// ══════════════════════════════════════════════════════════════════════

#[test]
fn type11_rle_gray() {
    // 3x1, run of 3 gray(200)
    let pixel_data = [0x82, 200]; // run of 3
    let data = build_simple_tga(11, 3, 1, 8, 0x20, &pixel_data);
    let decoded = decode_tga(&data, &TgaDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(decoded.format().layout(), zenpixels::SampleLayout::GRAY8);
    assert_eq!(
        decoded.as_view().as_contiguous_bytes().unwrap(),
        &[200, 200, 200]
    );
}

#[test]
fn type11_rle_gray_mixed() {
    // 4x1: run of 2 (val=100) + literal of 2 (val=50, val=75)
    let pixel_data = [0x81, 100, 0x01, 50, 75];
    let data = build_simple_tga(11, 4, 1, 8, 0x20, &pixel_data);
    let decoded = decode_tga(&data, &TgaDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(
        decoded.as_view().as_contiguous_bytes().unwrap(),
        &[100, 100, 50, 75]
    );
}

// ══════════════════════════════════════════════════════════════════════
// Type 1: Uncompressed color-mapped
// ══════════════════════════════════════════════════════════════════════

#[test]
fn type1_colormapped_24bit() {
    // 2-entry palette (24-bit BGR), 2x1 image
    let color_map = [255, 0, 0, 0, 255, 0]; // entry 0: blue BGR, entry 1: green BGR
    let indices = [0, 1];
    let data = build_tga(1, 2, 1, 8, 0x20, 1, 0, 2, 24, &[], &color_map, &indices);
    let decoded = decode_tga(&data, &TgaDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(decoded.format().layout(), zenpixels::SampleLayout::RGB8);
    assert_eq!(
        decoded.as_view().as_contiguous_bytes().unwrap(),
        &[0, 0, 255, 0, 255, 0]
    ); // blue RGB, green RGB
}

#[test]
fn type1_colormapped_32bit() {
    // 1-entry palette (32-bit BGRA), 1x1 image
    let color_map = [10, 20, 30, 200]; // BGRA
    let indices = [0];
    let data = build_tga(1, 1, 1, 8, 0x28, 1, 0, 1, 32, &[], &color_map, &indices);
    let decoded = decode_tga(&data, &TgaDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(decoded.format().layout(), zenpixels::SampleLayout::RGBA8);
    assert_eq!(
        decoded.as_view().as_contiguous_bytes().unwrap(),
        &[30, 20, 10, 200]
    ); // RGBA
}

#[test]
fn type1_colormapped_16bit() {
    // 16-bit palette entries
    let r_pixel = 0x7C00u16; // R=31, G=0, B=0
    let g_pixel = 0x03E0u16; // G=31
    let color_map: Vec<u8> = r_pixel
        .to_le_bytes()
        .iter()
        .chain(g_pixel.to_le_bytes().iter())
        .copied()
        .collect();
    let indices = [0, 1];
    let data = build_tga(1, 2, 1, 8, 0x20, 1, 0, 2, 16, &[], &color_map, &indices);
    let decoded = decode_tga(&data, &TgaDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(
        &decoded.as_view().as_contiguous_bytes().unwrap()[0..3],
        &[255, 0, 0]
    ); // red
    assert_eq!(
        &decoded.as_view().as_contiguous_bytes().unwrap()[3..6],
        &[0, 255, 0]
    ); // green
}

#[test]
fn type1_colormapped_with_offset() {
    // Color map starts at index 10 — indices reference 10, 11
    let color_map = [0, 0, 255, 255, 0, 0]; // entry 10: red BGR, entry 11: blue BGR
    let indices = [10, 11];
    let data = build_tga(1, 2, 1, 8, 0x20, 1, 10, 2, 24, &[], &color_map, &indices);
    let decoded = decode_tga(&data, &TgaDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(
        decoded.as_view().as_contiguous_bytes().unwrap(),
        &[255, 0, 0, 0, 0, 255]
    );
}

// ══════════════════════════════════════════════════════════════════════
// Type 9: RLE color-mapped
// ══════════════════════════════════════════════════════════════════════

#[test]
fn type9_rle_colormapped() {
    // 2-entry palette, 3x1 image: run of 3 (index 1)
    let color_map = [0, 0, 255, 0, 255, 0]; // entry 0: red BGR, entry 1: green BGR
    let pixel_data = [0x82, 1]; // run of 3, index 1
    let data = build_tga(9, 3, 1, 8, 0x20, 1, 0, 2, 24, &[], &color_map, &pixel_data);
    let decoded = decode_tga(&data, &TgaDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(
        decoded.as_view().as_contiguous_bytes().unwrap(),
        &[0, 255, 0, 0, 255, 0, 0, 255, 0]
    );
}

// ══════════════════════════════════════════════════════════════════════
// Image origin handling
// ══════════════════════════════════════════════════════════════════════

#[test]
fn right_to_left_origin() {
    // 3x1 image, right-to-left (descriptor bit4 = 1), top origin (bit5 = 1)
    let pixels = [0, 0, 255, 0, 255, 0, 255, 0, 0]; // BGR: blue, green, red
    let data = build_simple_tga(2, 3, 1, 24, 0x30, &pixels); // 0x30 = bit4 + bit5
    let decoded = decode_tga(&data, &TgaDecoderConfig::new(), Unstoppable).unwrap();
    // After right-to-left flip: red, green, blue
    assert_eq!(
        decoded.as_view().as_contiguous_bytes().unwrap(),
        &[0, 0, 255, 0, 255, 0, 255, 0, 0]
    );
}

#[test]
fn bottom_right_origin() {
    // 2x2, bottom-right (bit4=1, bit5=0): need both horizontal and vertical flip
    // Stored order (bottom-right origin): pixel (1,1), (0,1), (1,0), (0,0)
    let pixels = [
        10, 20, 30, 40, 50, 60, // bottom row, right-to-left
        70, 80, 90, 100, 110, 120, // top row, right-to-left
    ];
    let data = build_simple_tga(2, 2, 2, 24, 0x10, &pixels); // bit4=1, bit5=0
    let decoded = decode_tga(&data, &TgaDecoderConfig::new(), Unstoppable).unwrap();
    // After vertical flip: top row comes from data bottom row
    // After horizontal flip: pixels reversed within each row
    // Expected: top-left origin reading order
    let p = decoded.as_view().as_contiguous_bytes().unwrap();
    // Top row (originally bottom row [70,80,90, 100,110,120]), flipped horizontally
    assert_eq!(&p[0..3], &[120, 110, 100]); // was rightmost pixel
    assert_eq!(&p[3..6], &[90, 80, 70]); // was leftmost pixel
}

// ══════════════════════════════════════════════════════════════════════
// Image ID field
// ══════════════════════════════════════════════════════════════════════

#[test]
fn with_image_id() {
    // 32-byte image ID field should be skipped
    let id = b"This is a TGA image identifier!!"; // 32 bytes
    let pixels = [0, 255, 0]; // green BGR
    let data = build_tga(2, 1, 1, 24, 0x20, 0, 0, 0, 0, id, &[], &pixels);
    let decoded = decode_tga(&data, &TgaDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(
        decoded.as_view().as_contiguous_bytes().unwrap(),
        &[0, 255, 0]
    ); // green RGB
}

#[test]
fn with_max_image_id() {
    // Maximum image ID: 255 bytes
    let id = vec![b'X'; 255];
    let pixels = [128];
    let data = build_tga(3, 1, 1, 8, 0x20, 0, 0, 0, 0, &id, &[], &pixels);
    let decoded = decode_tga(&data, &TgaDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(decoded.as_view().as_contiguous_bytes().unwrap(), &[128]);
}

// ══════════════════════════════════════════════════════════════════════
// Encode→Decode roundtrip for all layouts
// ══════════════════════════════════════════════════════════════════════

#[test]
fn roundtrip_rgb8_10x10() {
    let pixels: Vec<u8> = (0..10 * 10)
        .flat_map(|i| {
            [
                (i * 7 % 256) as u8,
                (i * 13 % 256) as u8,
                (i * 19 % 256) as u8,
            ]
        })
        .collect();
    let encoded = crate::pixel_fixtures::encode_tga(
        &pixels,
        10,
        10,
        zenpixels::SampleLayout::RGB8,
        Unstoppable,
    )
    .unwrap();
    let decoded = decode_tga(&encoded, &TgaDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(
        decoded.as_view().as_contiguous_bytes().unwrap(),
        &pixels[..]
    );
}

#[test]
fn roundtrip_rgba8_large() {
    let pixels: Vec<u8> = (0..50 * 30)
        .flat_map(|i| {
            [
                (i % 256) as u8,
                ((i * 3) % 256) as u8,
                ((i * 7) % 256) as u8,
                if i == 0 { 200 } else { 255 },
            ]
        })
        .collect();
    let encoded = crate::pixel_fixtures::encode_tga(
        &pixels,
        50,
        30,
        zenpixels::SampleLayout::RGBA8,
        Unstoppable,
    )
    .unwrap();
    let decoded = decode_tga(&encoded, &TgaDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(
        decoded.as_view().as_contiguous_bytes().unwrap(),
        &pixels[..]
    );
}

#[test]
fn roundtrip_gray8_wide() {
    let pixels: Vec<u8> = (0..200).map(|i| (i % 256) as u8).collect();
    let encoded = crate::pixel_fixtures::encode_tga(
        &pixels,
        200,
        1,
        zenpixels::SampleLayout::GRAY8,
        Unstoppable,
    )
    .unwrap();
    let decoded = decode_tga(&encoded, &TgaDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(
        decoded.as_view().as_contiguous_bytes().unwrap(),
        &pixels[..]
    );
}

// ══════════════════════════════════════════════════════════════════════
// Error conditions
// ══════════════════════════════════════════════════════════════════════

#[test]
fn invalid_image_type_0() {
    let data = build_simple_tga(0, 1, 1, 24, 0x20, &[0, 0, 0]);
    assert!(decode_tga(&data, &TgaDecoderConfig::new(), Unstoppable).is_err());
}

#[test]
fn invalid_image_type_4() {
    let data = build_simple_tga(4, 1, 1, 24, 0x20, &[0, 0, 0]);
    assert!(decode_tga(&data, &TgaDecoderConfig::new(), Unstoppable).is_err());
}

#[test]
fn invalid_color_map_type_2() {
    let mut data = build_simple_tga(2, 1, 1, 24, 0x20, &[0, 0, 0]);
    data[1] = 2; // invalid color_map_type
    assert!(decode_tga(&data, &TgaDecoderConfig::new(), Unstoppable).is_err());
}

#[test]
fn colormapped_without_colormap() {
    // Type 1 with color_map_type=0
    let mut data = build_simple_tga(2, 1, 1, 24, 0x20, &[0, 0, 0]);
    data[2] = 1; // change to color-mapped
    data[1] = 0; // no color map
    assert!(decode_tga(&data, &TgaDecoderConfig::new(), Unstoppable).is_err());
}

#[test]
fn zero_width() {
    let data = build_simple_tga(2, 0, 1, 24, 0x20, &[]);
    assert!(decode_tga(&data, &TgaDecoderConfig::new(), Unstoppable).is_err());
}

#[test]
fn zero_height() {
    let data = build_simple_tga(2, 1, 0, 24, 0x20, &[]);
    assert!(decode_tga(&data, &TgaDecoderConfig::new(), Unstoppable).is_err());
}

#[test]
fn invalid_pixel_depth() {
    let data = build_simple_tga(2, 1, 1, 12, 0x20, &[0, 0, 0]);
    assert!(decode_tga(&data, &TgaDecoderConfig::new(), Unstoppable).is_err());
}

#[test]
fn truncated_pixel_data() {
    // 2x2 24-bit needs 12 bytes of pixel data, provide only 6
    let data = build_simple_tga(2, 2, 2, 24, 0x20, &[0; 6]);
    assert!(decode_tga(&data, &TgaDecoderConfig::new(), Unstoppable).is_err());
}

#[test]
fn rle_packet_exceeds_bounds() {
    // 1x1 image but RLE packet says run of 5
    let pixel_data = [0x84, 0, 0, 255]; // run of 5, but image is only 1 pixel
    let data = build_simple_tga(10, 1, 1, 24, 0x20, &pixel_data);
    assert!(decode_tga(&data, &TgaDecoderConfig::new(), Unstoppable).is_err());
}

#[test]
fn rle_truncated_run_value() {
    // RLE header says run, but no pixel value follows
    let pixel_data = [0x80]; // run of 1, but no pixel data
    let data = build_simple_tga(10, 1, 1, 24, 0x20, &pixel_data);
    assert!(decode_tga(&data, &TgaDecoderConfig::new(), Unstoppable).is_err());
}

#[test]
fn palette_index_out_of_range() {
    // Palette has 2 entries, but pixel references index 5
    let color_map = [0, 0, 255, 255, 0, 0]; // 2 entries
    let indices = [5]; // out of range
    let data = build_tga(1, 1, 1, 8, 0x20, 1, 0, 2, 24, &[], &color_map, &indices);
    assert!(decode_tga(&data, &TgaDecoderConfig::new(), Unstoppable).is_err());
}

// ══════════════════════════════════════════════════════════════════════
// Limits
// ══════════════════════════════════════════════════════════════════════

#[test]
fn limits_max_width_tga() {
    let pixels = vec![0u8; 100 * 3];
    let encoded = crate::pixel_fixtures::encode_tga(
        &pixels,
        100,
        1,
        zenpixels::SampleLayout::RGB8,
        Unstoppable,
    )
    .unwrap();
    let limits = Limits {
        max_width: Some(50),
        ..Default::default()
    };
    assert!(
        decode_tga(
            &encoded,
            &TgaDecoderConfig::new().with_limits(limits),
            Unstoppable
        )
        .is_err()
    );
}

#[test]
fn limits_max_memory_tga() {
    let pixels = vec![0u8; 10 * 10 * 3];
    let encoded = crate::pixel_fixtures::encode_tga(
        &pixels,
        10,
        10,
        zenpixels::SampleLayout::RGB8,
        Unstoppable,
    )
    .unwrap();
    let limits = Limits {
        max_memory_bytes: Some(10),
        ..Default::default()
    };
    assert!(
        decode_tga(
            &encoded,
            &TgaDecoderConfig::new().with_limits(limits),
            Unstoppable
        )
        .is_err()
    );
}

// ══════════════════════════════════════════════════════════════════════
// Cancellation
// ══════════════════════════════════════════════════════════════════════

#[test]
fn cancellation_decode_tga() {
    struct AlreadyStopped;
    impl enough::Stop for AlreadyStopped {
        fn check(&self) -> core::result::Result<(), enough::StopReason> {
            Err(enough::StopReason::Cancelled)
        }
    }

    let pixels: Vec<u8> = (0..10 * 32).flat_map(|i| [(i % 256) as u8, 0, 0]).collect();
    let encoded = crate::pixel_fixtures::encode_tga(
        &pixels,
        10,
        32,
        zenpixels::SampleLayout::RGB8,
        Unstoppable,
    )
    .unwrap();
    let err = decode_tga(&encoded, &TgaDecoderConfig::new(), AlreadyStopped).unwrap_err();
    assert!(matches!(
        crate::pixel_fixtures::bitmap_error(&err),
        Some(BitmapError::Cancelled(_))
    ));
}

#[test]
fn cancellation_encode_tga() {
    struct AlreadyStopped;
    impl enough::Stop for AlreadyStopped {
        fn check(&self) -> core::result::Result<(), enough::StopReason> {
            Err(enough::StopReason::Cancelled)
        }
    }

    let pixels = vec![0u8; 10 * 32 * 3];
    let err = crate::pixel_fixtures::encode_tga(
        &pixels,
        10,
        32,
        zenpixels::SampleLayout::RGB8,
        AlreadyStopped,
    )
    .unwrap_err();
    assert!(matches!(
        crate::pixel_fixtures::bitmap_error(&err),
        Some(BitmapError::Cancelled(_))
    ));
}

#[test]
fn grayscale_alpha_roundtrips_native_samples_in_raw_and_rle() {
    let pixels = [190, 1, 23, 128, 84, 0, 84, 0];
    let raw = crate::pixel_fixtures::encode_tga(
        &pixels,
        2,
        2,
        zenpixels::SampleLayout::GRAYA8,
        Unstoppable,
    )
    .unwrap();
    assert_eq!((raw[2], raw[16], raw[17]), (3, 16, 8));
    assert_eq!(&raw[18..], &[84, 0, 84, 0, 190, 1, 23, 128]);
    let rle = build_simple_tga(11, 2, 2, 16, 0x28, &[1, 190, 1, 23, 128, 0x81, 84, 0]);
    for file in [raw, rle] {
        assert_eq!(detect_format(&file), Some(ImageFormat::Tga));
        let decoded = decode(&file, Unstoppable).unwrap();
        assert_eq!(decoded.format().layout(), zenpixels::SampleLayout::GRAYA8);
        assert_eq!(decoded.format(), &zenpixels::PixelFormat::GRAYA8_SRGB);
        assert_eq!(decoded.as_view().as_contiguous_bytes().unwrap(), pixels);
        assert_tga_variant_decode_paths(&file, decoded.as_view());
    }
    {
        use zencodec::encode::{EncodeDeclaration, EncodeJob, Encoder, EncoderConfig, RowEncoder};
        let format = zenpixels::PixelFormat::GRAYA8_SRGB;
        let view = zenpixels::PixelView::new(&pixels, 2, 2, 4, &format).unwrap();
        let job = || TgaEncoderConfig::new().job();
        let one = job().encoder().unwrap().encode(view.clone()).unwrap();
        let mut rows = job()
            .row_encoder(&EncodeDeclaration::new(2, 2, format.clone()))
            .unwrap();
        rows.push_rows(view).unwrap();
        assert_eq!(rows.finish().unwrap().data(), one.data());
        assert_eq!(
            decode_tga(one.data(), &TgaDecoderConfig::new(), Unstoppable)
                .unwrap()
                .as_view()
                .as_contiguous_bytes()
                .unwrap(),
            pixels
        );
    }
}

#[test]
fn tga_uses_full_16_bit_palette_indices_and_nonzero_palette_base() {
    let palette = [12, 34, 56, 78, 80, 91, 100, 110];
    let first = 0x102u16;
    let second = 0x103u16;
    let low = first.to_le_bytes();
    let high = second.to_le_bytes();
    let raw = [low, high, high].concat();
    let rle = [&[0][..], &low, &[0x81], &high].concat();
    for (kind, pixels) in [(1, raw), (9, rle)] {
        let file = build_tga(
            kind,
            3,
            1,
            16,
            0x28,
            1,
            first,
            2,
            32,
            &[],
            &palette,
            &pixels,
        );
        assert_eq!(detect_format(&file), Some(ImageFormat::Tga));
        let decoded = decode_tga(&file, &TgaDecoderConfig::new(), Unstoppable).unwrap();
        assert_eq!(decoded.format().layout(), zenpixels::SampleLayout::RGBA8);
        assert_eq!(
            decoded.as_view().as_contiguous_bytes().unwrap(),
            [56, 34, 12, 78, 100, 91, 80, 110, 100, 91, 80, 110]
        );
        assert_tga_variant_decode_paths(&file, decoded.as_view());
    }
}

fn assert_tga_variant_decode_paths(file: &[u8], expected: zenpixels::PixelView<'_>) {
    use std::borrow::Cow;
    use zencodec::decode::{Decode, DecodeJob, DecoderConfig, StreamingDecode};
    use zencodec_io::{CollectSink, drive_from_slice};

    let job = || TgaDecoderConfig::new().job();
    assert_eq!(
        job().output_info(file).unwrap().native_format,
        *expected.format()
    );
    let decoded = job()
        .decoder(Cow::Borrowed(file), &[])
        .unwrap()
        .decode()
        .unwrap();
    assert_eq!(decoded.pixel_format(), expected.format());
    assert_eq!(
        decoded.pixels().as_contiguous_bytes().unwrap(),
        expected.as_contiguous_bytes().unwrap()
    );

    let mut pull = job().streaming_decoder(Cow::Borrowed(file), &[]).unwrap();
    let mut pixels = Vec::new();
    while let Some((_, row)) = pull.next_batch().unwrap() {
        assert_eq!(row.format(), expected.format());
        pixels.extend_from_slice(row.as_contiguous_bytes().unwrap());
    }
    assert_eq!(pixels, expected.as_contiguous_bytes().unwrap());

    let mut inc = job().dyn_incremental_decoder(&[]).unwrap();
    let mut sink = CollectSink::new();
    let (info, _) = drive_from_slice(&mut *inc, file, &mut sink, None, 7).unwrap();
    assert_eq!(&info.native_format, expected.format());
    assert_eq!(sink.bytes(), expected.as_contiguous_bytes().unwrap());
}

#[test]
fn tga_rle_writer_stops_packets_at_rows_and_128_pixels() {
    let first: Vec<u8> = (0..129).map(|index| index as u8).collect();
    let samples = [first.as_slice(), &[73; 129]].concat();
    let format = zenpixels::PixelFormat::GRAY8_SRGB;
    let view = zenpixels::PixelView::new(&samples, 129, 2, 129, &format).unwrap();
    let encoded = encode_tga(
        view,
        &TgaEncoderConfig::new().with_compression(TgaCompression::RunLength),
        Unstoppable,
    )
    .unwrap();
    assert_eq!((encoded[2], encoded[16]), (11, 8));
    let body = &encoded[18..];
    // Bottom-up order, starting with 128 repeated gray samples then one singleton.
    assert_eq!(&body[..4], &[0xff, 73, 0, 73]);
    assert_eq!(body[4], 127);
    assert_eq!(&body[5..133], &first[..128]);
    assert_eq!(&body[133..], &[0, 128]);
    assert_eq!(
        decode_tga(&encoded, &TgaDecoderConfig::new(), Unstoppable)
            .unwrap()
            .as_view()
            .as_contiguous_bytes()
            .unwrap(),
        samples
    );
    let alternating = [10, 20, 20, 30];
    let mixed = zenpixels::PixelView::new(&alternating, 4, 1, 4, &format).unwrap();
    let encoded = encode_tga(
        mixed,
        &TgaEncoderConfig::new().with_compression(TgaCompression::RunLength),
        Unstoppable,
    )
    .unwrap();
    assert_eq!(&encoded[18..], &[0, 10, 0x81, 20, 0, 30]);
}

#[test]
fn tga_rle_writer_preserves_rgb_under_zero_alpha_and_native_bgra() {
    let rgba = [11, 31, 97, 0, 11, 31, 97, 0, 45, 81, 181, 50, 0, 0, 0, 127];
    let bgra = [97, 31, 11, 0, 97, 31, 11, 0, 181, 81, 45, 50, 0, 0, 0, 127];
    let mut files = Vec::new();
    for (bytes, format) in [
        (rgba, zenpixels::PixelFormat::RGBA8_SRGB),
        (bgra, zenpixels::PixelFormat::BGRA8_SRGB),
    ] {
        let view = zenpixels::PixelView::new(&bytes, 3, 1, 16, &format).unwrap();
        let raw = encode_tga(
            view.clone(),
            &TgaEncoderConfig::new().with_compression(TgaCompression::Uncompressed),
            Unstoppable,
        )
        .unwrap();
        let encoded = encode_tga(
            view,
            &TgaEncoderConfig::new().with_compression(TgaCompression::RunLength),
            Unstoppable,
        )
        .unwrap();
        assert_eq!((raw[2], encoded[2]), (2, 10));
        assert_eq!(
            decode_tga(&encoded, &TgaDecoderConfig::new(), Unstoppable)
                .unwrap()
                .as_view()
                .as_contiguous_bytes()
                .unwrap(),
            &rgba[..12]
        );
        assert_eq!(
            decode_tga(&raw, &TgaDecoderConfig::new(), Unstoppable)
                .unwrap()
                .as_view()
                .as_contiguous_bytes()
                .unwrap(),
            &rgba[..12]
        );
        files.push(encoded);
    }
    assert_eq!(files[0], files[1]);
    let rgb_format = zenpixels::PixelFormat::RGB8_SRGB;
    let bgr_format = zenpixels::PixelFormat::BGR8_SRGB;
    let p3_format = zenpixels::PixelFormat::RGB8_DISPLAY_P3;
    let rgb = zenpixels::PixelView::new(&[11, 31, 97], 1, 1, 3, &rgb_format).unwrap();
    let bgr = zenpixels::PixelView::new(&[97, 31, 11], 1, 1, 3, &bgr_format).unwrap();
    let p3 = zenpixels::PixelView::new(&[11, 31, 97], 1, 1, 3, &p3_format).unwrap();
    let rle_cfg = TgaEncoderConfig::new().with_compression(TgaCompression::RunLength);
    assert_eq!(
        encode_tga(rgb, &rle_cfg, Unstoppable).unwrap(),
        encode_tga(bgr, &rle_cfg, Unstoppable).unwrap()
    );
    assert!(encode_tga(p3, &rle_cfg, Unstoppable).is_err());
}

#[test]
fn tga_rle_configuration_agrees_in_the_row_and_one_shot_encoders() {
    use zencodec::encode::{EncodeDeclaration, EncodeJob, Encoder, EncoderConfig, RowEncoder};
    use zencodec::estimate::ImageCharacteristics;
    let rgba = [11, 31, 97, 0, 11, 31, 97, 0, 45, 81, 181, 50, 0, 0, 0, 127];
    let format = zenpixels::PixelFormat::RGBA8_SRGB;
    let pixels = zenpixels::PixelView::new(&rgba, 2, 2, 8, &format).unwrap();
    let rle = TgaEncoderConfig::new().with_compression(TgaCompression::RunLength);
    let expected = encode_tga(pixels.clone(), &rle, Unstoppable).unwrap();
    let raw = TgaEncoderConfig::new();
    let characteristics = ImageCharacteristics::new(2, 2, format.clone());
    assert_ne!(
        raw.try_resolve_operating_point(&characteristics)
            .unwrap()
            .resolved_fingerprint(),
        rle.try_resolve_operating_point(&characteristics)
            .unwrap()
            .resolved_fingerprint()
    );
    let direct = rle
        .clone()
        .job()
        .encoder()
        .unwrap()
        .encode(pixels.clone())
        .unwrap();
    assert_eq!(direct.data(), expected);
    let mut stream = rle
        .job()
        .row_encoder(&EncodeDeclaration::new(2, 2, format.clone()))
        .unwrap();
    for row in rgba.as_chunks::<8>().0 {
        stream
            .push_rows(zenpixels::PixelView::new(row, 2, 1, 8, &format).unwrap())
            .unwrap();
    }
    assert_eq!(stream.finish().unwrap().data(), expected);
}

fn tga_v2_rgba_fixture() -> Vec<u8> {
    let pixels = [12u8, 30, 80, 128, 0, 0, 0, 0, 9, 10, 11, 255];
    let mut file = crate::pixel_fixtures::encode_tga(
        &pixels,
        3,
        1,
        zenpixels::SampleLayout::RGBA8,
        Unstoppable,
    )
    .unwrap();
    let offset = file.len() as u32;
    let mut extension = [0u8; 495];
    extension[..2].copy_from_slice(&495u16.to_le_bytes());
    extension[474..478].copy_from_slice(&[4, 0, 3, 0]);
    extension[478..482].copy_from_slice(&[22, 0, 10, 0]);
    extension[494] = 4;
    file.extend_from_slice(&extension);
    file.extend_from_slice(&offset.to_le_bytes());
    file.extend_from_slice(&[0; 4]);
    file.extend_from_slice(b"TRUEVISION-XFILE.\0");
    file
}

#[test]
fn tga_extension_reports_gamma_ratio_and_alpha_association() {
    use zenpixels::{AlphaMode, Gamma, Primaries, Transfer};

    let file = tga_v2_rgba_fixture();
    let extension = zenbitmaps::tga::inspect_extension(&file).unwrap().unwrap();
    assert_eq!(extension.gamma(), Some((22, 10)));
    assert_eq!(extension.pixel_aspect_ratio(), Some((4, 3)));
    assert_eq!(extension.attributes_type(), 4);
    let pixels = decode_tga(&file, &TgaDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(
        pixels.format().transfer(),
        Some(Transfer::Gamma(Gamma::new(2.2).unwrap()))
    );
    assert_eq!(
        pixels.format().color().primaries(),
        Some(Primaries::Unknown)
    );
    assert_eq!(pixels.format().alpha(), AlphaMode::Premultiplied);
    assert_eq!(
        pixels.as_view().row(0),
        &[12, 30, 80, 128, 0, 0, 0, 0, 9, 10, 11, 255]
    );
}

#[test]
fn tga_extension_without_gamma_retains_srgb_and_reports_opaque_storage() {
    use zencodec::decode::{DecodeJob, DecoderConfig};
    let mut file = tga_v2_rgba_fixture();
    let extension = file.len() - 26 - 495;
    file[extension + 478..extension + 482].fill(0);
    file[extension + 494] = 0;
    let job = zenbitmaps::TgaDecoderConfig::new()
        .with_extension_color(true)
        .job();
    let info = job.probe(&file).unwrap();
    assert_eq!(info.source_color.cicp, Some(zencodec::Cicp::SRGB));
    assert_eq!(info.source_color.channel_count, Some(3));
    assert!(!info.has_alpha);
    #[cfg(feature = "inventory")]
    {
        use zencodec::inventory::{Disposition, PartTag};
        let inventory = job.inventory(&file).unwrap();
        assert!(inventory.parts().iter().any(|part| {
            matches!(part.tag(), PartTag::Name(name) if name == "extension-area")
                && part.disposition() == Disposition::Structure
        }));
        file[extension] = 1;
        assert!(job.probe(&file).is_err());
        assert!(job.inventory(&file).unwrap().parts().iter().any(|part| {
            matches!(part.tag(), PartTag::Name(name) if name == "footer")
                && part.disposition() == Disposition::Malformed
        }));
    }
}

#[test]
fn tga_extension_color_matches_in_preflight_pull_and_incremental_paths() {
    use std::borrow::Cow;
    use zencodec::decode::{Decode, DecodeJob, DecoderConfig, StreamingDecode};
    use zencodec_io::{CollectSink, drive_from_slice};

    let file = tga_v2_rgba_fixture();
    let expected = decode_tga(&file, &TgaDecoderConfig::new(), Unstoppable).unwrap();
    let job = || {
        zenbitmaps::TgaDecoderConfig::new()
            .with_extension_color(true)
            .job()
    };
    assert_eq!(
        job().output_info(&file).unwrap().native_format,
        *expected.format()
    );
    let full = job()
        .decoder(Cow::Borrowed(&file), &[])
        .unwrap()
        .decode()
        .unwrap();
    assert_eq!(full.pixel_format(), expected.format());
    let mut rows = job().streaming_decoder(Cow::Borrowed(&file), &[]).unwrap();
    let row = rows.next_batch().unwrap().unwrap().1;
    assert_eq!(row.format(), expected.format());
    assert_eq!(row.row(0), expected.as_view().row(0));
    let mut incremental = job().dyn_incremental_decoder(&[]).unwrap();
    let mut sink = CollectSink::new();
    let (info, _) = drive_from_slice(&mut *incremental, &file, &mut sink, None, 5).unwrap();
    assert_eq!(&info.native_format, expected.format());
    assert_eq!(sink.bytes(), expected.as_view().row(0));
}

#[test]
fn tga_writer_handles_packed_rgb_and_all_origins() {
    use zenbitmaps::tga::{TgaOrigin, TgaWriteOptions, encode_with_options};
    use zenpixels::{
        BitPacking, ChannelOrder, ColorSpace, PixelFormat, PixelView, SampleLayout, SampleType,
    };

    let packing = BitPacking::Bitfields {
        bits: [5, 5, 5, 0],
        shifts: [10, 5, 0, 0],
    };
    let layout = SampleLayout::new(SampleType::U16, ChannelOrder::Rgb)
        .try_with_packing(packing)
        .unwrap();
    let format = PixelFormat::new(layout, ColorSpace::SRGB).unwrap();
    let words = [0x7c00u16, 0x03e0, 0x001f, 0x7fff].map(u16::to_ne_bytes);
    let view = PixelView::from_bytes(words.as_flattened(), 2, 2, &format).unwrap();
    for origin in [
        TgaOrigin::TopLeft,
        TgaOrigin::TopRight,
        TgaOrigin::BottomLeft,
        TgaOrigin::BottomRight,
    ] {
        for compression in [
            zenbitmaps::TgaCompression::Uncompressed,
            zenbitmaps::TgaCompression::RunLength,
        ] {
            let bytes = encode_with_options(
                view.clone(),
                TgaWriteOptions::new()
                    .with_origin(origin)
                    .with_compression(compression),
                Unstoppable,
            )
            .unwrap();
            assert_eq!(bytes[16], 15);
            let decoded = decode_tga(&bytes, &TgaDecoderConfig::new(), Unstoppable).unwrap();
            assert_eq!(
                decoded.as_view().as_contiguous_bytes().unwrap(),
                &[255, 0, 0, 0, 255, 0, 0, 0, 255, 255, 255, 255]
            );
        }
    }
}

#[test]
fn tga_writer_accepts_16_bit_indices_with_nonzero_palette_origin() {
    use zenbitmaps::tga::{TgaCompression, TgaOrigin, TgaWriteOptions, encode_indexed};
    use zenpixels::{
        AlphaMode, ChannelOrder, ColorSpace, PixelFormat, PixelView, SampleLayout, SampleType,
    };
    let index_format = PixelFormat::new(
        SampleLayout::new(SampleType::U16, ChannelOrder::Generic(1)),
        ColorSpace::untagged(1, AlphaMode::None),
    )
    .unwrap();
    let raw = [257u16, 256, 257, 256, 256, 257].map(u16::to_ne_bytes);
    let indices = PixelView::from_bytes(raw.as_flattened(), 3, 2, &index_format).unwrap();
    let rgb = PixelFormat::RGB8_SRGB;
    let colors = [31, 71, 87, 101, 140, 160];
    let palette = PixelView::from_bytes(&colors, 2, 1, &rgb).unwrap();
    let options = TgaWriteOptions::new()
        .with_origin(TgaOrigin::TopRight)
        .with_compression(TgaCompression::RunLength);
    let bytes = encode_indexed(indices, palette, 256, options, Unstoppable).unwrap();
    let decoded = decode_tga(&bytes, &TgaDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(
        decoded.as_view().as_contiguous_bytes().unwrap(),
        &[
            101, 140, 160, 31, 71, 87, 101, 140, 160, 31, 71, 87, 31, 71, 87, 101, 140, 160
        ]
    );
}

#[test]
fn tga_aspect_only_extension_preserves_default_color() {
    use zenbitmaps::tga::{TgaWriteOptions, encode_with_options, inspect_extension};
    use zenpixels::{PixelFormat, PixelView};

    let format = PixelFormat::RGBA8_SRGB;
    let pixels = [87, 75, 13, 117, 67, 98, 113, 0];
    let view = PixelView::from_bytes(&pixels, 2, 1, &format).unwrap();
    let options = TgaWriteOptions::new().with_pixel_aspect_ratio(4, 3);
    let bytes = encode_with_options(view, options, Unstoppable).unwrap();
    let extension = inspect_extension(&bytes).unwrap().unwrap();
    assert_eq!(extension.gamma(), None);
    assert_eq!(extension.pixel_aspect_ratio(), Some((4, 3)));
    let decoded = decode_tga(&bytes, &TgaDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(decoded.format(), &format);
    assert_eq!(decoded.as_view().row(0), pixels);
}

#[test]
fn tga_ancillary_fields_preserve_offsets_and_payloads() {
    use zenbitmaps::tga::{
        TgaMetadata, TgaWriteOptions, encode_with_options, inspect_developer, inspect_extension,
    };
    use zenpixels::{PixelFormat, PixelView};

    let data = [19, 25, 49, 100, 22, 14, 90, 14, 33, 7, 1, 3];
    let format = PixelFormat::RGB8_SRGB;
    let view = PixelView::from_bytes(&data, 2, 2, &format).unwrap();
    let stamp = PixelView::from_bytes(&data[..3], 1, 1, &format).unwrap();
    let developer: [(u16, &[u8]); 2] = [(42, b"data"), (256, b"")];
    let correction = [0x37; 2048];
    let metadata = TgaMetadata::new()
        .with_author("Bitmap Test")
        .with_color_correction(&correction)
        .with_scanline_table(true)
        .with_postage_stamp(&stamp)
        .with_developer_entries(&developer);
    let bytes = encode_with_options(
        view,
        TgaWriteOptions::new().with_metadata(metadata),
        Unstoppable,
    )
    .unwrap();

    let extension = inspect_extension(&bytes).unwrap().unwrap();
    assert_eq!(extension.author(), b"Bitmap Test");
    assert_eq!(
        extension.color_correction_table().unwrap(),
        Some(&correction)
    );
    assert_eq!(
        extension.postage_stamp().unwrap().unwrap(),
        &[1, 1, 49, 25, 19]
    );
    let lines = extension.scanline_table().unwrap().unwrap();
    assert_eq!(lines.len(), 2);
    assert_eq!(u32::from_le_bytes(lines[0]), 18);
    assert_eq!(u32::from_le_bytes(lines[1]), 24);

    let directory = inspect_developer(&bytes).unwrap().unwrap();
    assert_eq!(directory.len(), 2);
    assert_eq!(directory.entry(0).unwrap(), developer[0]);
    assert_eq!(directory.entry(1).unwrap(), developer[1]);
    assert!(directory.entry(2).is_err());

    let mut malformed = bytes.clone();
    let footer = malformed.len() - 26;
    let directory = u32::from_le_bytes(*malformed[footer + 4..].first_chunk().unwrap()) as usize;
    malformed[directory + 4..directory + 8].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(
        inspect_developer(&malformed)
            .unwrap()
            .unwrap()
            .entry(0)
            .is_err()
    );
}

#[test]
fn tga_legacy_interleave_reorders_uneven_scanline_groups() {
    use zenbitmaps::tga::{
        TgaCompression, TgaInterleave, TgaOrigin, TgaWriteOptions, encode_with_options,
    };
    use zenpixels::{PixelFormat, PixelView};

    let pixels: Vec<u8> = (0..7u8)
        .flat_map(|y| (0..3).flat_map(move |x| [y * 20 + x * 7, y * 13 + x * 9, y * 31 + x * 6]))
        .collect();
    let format = PixelFormat::RGB8_SRGB;
    let view = PixelView::from_bytes(&pixels, 3, 7, &format).unwrap();
    for (interleave, descriptor, second_y) in [
        (TgaInterleave::TwoWay, 0x40, 2),
        (TgaInterleave::FourWay, 0x80, 4),
    ] {
        for compression in [TgaCompression::Uncompressed, TgaCompression::RunLength] {
            for origin in [TgaOrigin::TopLeft, TgaOrigin::BottomRight] {
                let options = TgaWriteOptions::new()
                    .with_interleave(interleave)
                    .with_compression(compression)
                    .with_origin(origin);
                let file = encode_with_options(view.clone(), options, Unstoppable).unwrap();
                assert_eq!(file[17] & 0xc0, descriptor);
                if compression == TgaCompression::Uncompressed && origin == TgaOrigin::TopLeft {
                    assert_eq!(file[27], pixels[second_y * 9 + 2]);
                }
                let decoded = decode_tga(&file, &TgaDecoderConfig::new(), Unstoppable).unwrap();
                assert_eq!(decoded.as_view().as_contiguous_bytes().unwrap(), pixels);
                assert!(
                    encode_with_options(view.clone(), options.with_extension(true), Unstoppable)
                        .is_err()
                );
                assert_tga_interleave_codec_paths(&file, &pixels);
            }
        }
    }
}

fn assert_tga_interleave_codec_paths(file: &[u8], expected: &[u8]) {
    use std::borrow::Cow;
    use zenbitmaps::TgaDecoderConfig;
    use zencodec::decode::{DecodeJob, DecoderConfig, StreamingDecode};
    use zencodec_io::{CollectSink, drive_from_slice};

    let job = || TgaDecoderConfig::new().job();
    let mut streaming = job().streaming_decoder(Cow::Borrowed(file), &[]).unwrap();
    let mut rows = Vec::new();
    while let Some((_, row)) = streaming.next_batch().unwrap() {
        rows.extend_from_slice(row.as_contiguous_bytes().unwrap());
    }
    assert_eq!(rows, expected);
    let mut incremental = job().dyn_incremental_decoder(&[]).unwrap();
    let mut sink = CollectSink::new();
    drive_from_slice(&mut *incremental, file, &mut sink, None, 5).unwrap();
    assert_eq!(sink.bytes(), expected);
}
