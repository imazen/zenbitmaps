#![cfg(feature = "hdr")]
//! Comprehensive Radiance HDR conformance tests.
//!
//! Tests header parsing, RGBE conversion precision, RLE edge cases,
//! flat (uncompressed) path, roundtrip fidelity, and error conditions.

#[path = "support/pixels.rs"]
mod pixel_fixtures;

use enough::Unstoppable;
use zenbitmaps::*;

fn decode_hdr(
    data: &[u8],
    cfg: &HdrDecoderConfig,
    stop: impl Stop + 'static,
) -> crate::pixel_fixtures::CodecResult<zenpixels::PixelBuf> {
    crate::pixel_fixtures::decode_with(cfg.clone(), data, stop)
}

#[allow(dead_code)]
fn encode_hdr(
    view: zenpixels::PixelView<'_>,
    cfg: &HdrEncoderConfig,
    stop: impl Stop + 'static,
) -> crate::pixel_fixtures::CodecResult<Vec<u8>> {
    crate::pixel_fixtures::encode_with(cfg.clone(), view, stop)
}

/// Build an HDR file with the given pixel data (RGBE quads or RLE-encoded scanlines).
fn build_hdr(width: u32, height: u32, pixel_data: &[u8]) -> Vec<u8> {
    let mut buf = Vec::new();
    buf.extend_from_slice(b"#?RADIANCE\n");
    buf.extend_from_slice(b"FORMAT=32-bit_rle_rgbe\n");
    buf.extend_from_slice(b"\n");
    let res = alloc::format!("-Y {height} +X {width}\n");
    buf.extend_from_slice(res.as_bytes());
    buf.extend_from_slice(pixel_data);
    buf
}

extern crate alloc;

/// Build an HDR file with flat (uncompressed) RGBE data from f32 triples.
fn build_hdr_from_f32(width: u32, height: u32, pixels: &[(f32, f32, f32)]) -> Vec<u8> {
    let rgbe_data: Vec<u8> = pixels
        .iter()
        .flat_map(|&(r, g, b)| f32_to_rgbe(r, g, b))
        .collect();
    build_hdr(width, height, &rgbe_data)
}

/// Convert f32 RGB to RGBE (mirrors the encoder's logic).
fn f32_to_rgbe(r: f32, g: f32, b: f32) -> [u8; 4] {
    let max = r.max(g).max(b);
    if max < 1e-32 {
        return [0, 0, 0, 0];
    }
    let bits = max.to_bits();
    let biased_exp = ((bits >> 23) & 0xFF) as i32;
    let raw_exp = biased_exp - 126;
    let scale_exp = 135i32 - raw_exp;
    if !(1..=254).contains(&scale_exp) {
        if scale_exp < 1 {
            return [255, 255, 255, 255];
        }
        return [0, 0, 0, 0];
    }
    let scale = f32::from_bits((scale_exp as u32) << 23);
    [
        (r * scale) as u8,
        (g * scale) as u8,
        (b * scale) as u8,
        (raw_exp + 128) as u8,
    ]
}

/// Assert two f32 values are within relative tolerance.
fn assert_f32_close(actual: f32, expected: f32, tol: f32, label: &str) {
    if expected.abs() < 1e-6 {
        assert!(actual.abs() < tol, "{label}: expected ~0, got {actual}");
    } else {
        let rel = (actual - expected).abs() / expected.abs();
        assert!(
            rel < tol,
            "{label}: expected {expected}, got {actual} (rel err {rel})"
        );
    }
}

/// Extract f32 from decoded RgbF32 bytes at pixel index.
fn pixel_f32(data: &[u8], idx: usize) -> (f32, f32, f32) {
    let base = idx * 12;
    let r = f32::from_le_bytes([data[base], data[base + 1], data[base + 2], data[base + 3]]);
    let g = f32::from_le_bytes([
        data[base + 4],
        data[base + 5],
        data[base + 6],
        data[base + 7],
    ]);
    let b = f32::from_le_bytes([
        data[base + 8],
        data[base + 9],
        data[base + 10],
        data[base + 11],
    ]);
    (r, g, b)
}

// ══════════════════════════════════════════════════════════════════════
// RGBE precision tests
// ══════════════════════════════════════════════════════════════════════

#[test]
fn every_rgbe_exponent_decodes_exactly() {
    // Width 257 exercises a full scanline and its vector tail. The first
    // mantissas also distinguish flat data from the new-style RLE marker.
    let pixels: Vec<u8> = (0..=255)
        .chain([9])
        .flat_map(|e| [0, 127, 255, e])
        .collect();
    let expected: Vec<u8> = pixels
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|&[r, g, b, e]| {
            let scale = if e == 0 {
                0.0
            } else {
                2.0_f64.powi(i32::from(e) - 136)
            };
            [r, g, b].map(|v| ((f64::from(v) + 0.5) * scale) as f32)
        })
        .flat_map(f32::to_ne_bytes)
        .collect();
    let mut rle = vec![2, 2, 1, 1];
    for channel in 0..4 {
        for chunk in pixels.as_chunks::<4>().0.chunks(128) {
            rle.push(chunk.len() as u8);
            rle.extend(chunk.iter().map(|pixel| pixel[channel]));
        }
    }
    for payload in [&pixels, &rle] {
        let hdr = build_hdr(257, 1, payload);
        let output = decode_hdr(&hdr, &HdrDecoderConfig::new(), Unstoppable).unwrap();
        assert!(
            output.as_view().as_contiguous_bytes().unwrap() == expected,
            "RGBE differs from exact power-of-two scaling"
        );
    }
}

#[test]
fn rgbe_precision_unit_values() {
    // Test common values in [0, 1] range
    let cases: &[(f32, f32, f32)] = &[
        (1.0, 0.0, 0.0),
        (0.0, 1.0, 0.0),
        (0.0, 0.0, 1.0),
        (1.0, 1.0, 1.0),
        (0.5, 0.5, 0.5),
        (0.25, 0.25, 0.25),
    ];
    for &(r, g, b) in cases {
        let hdr = build_hdr_from_f32(1, 1, &[(r, g, b)]);
        let decoded = decode_hdr(&hdr, &HdrDecoderConfig::new(), Unstoppable).unwrap();
        let (dr, dg, db) = pixel_f32(decoded.as_view().as_contiguous_bytes().unwrap(), 0);
        assert_f32_close(dr, r, 0.02, &alloc::format!("R of ({r},{g},{b})"));
        assert_f32_close(dg, g, 0.02, &alloc::format!("G of ({r},{g},{b})"));
        assert_f32_close(db, b, 0.02, &alloc::format!("B of ({r},{g},{b})"));
    }
}

#[test]
fn rgbe_precision_hdr_values() {
    // High dynamic range values (>1.0)
    let cases: &[(f32, f32, f32)] = &[
        (2.0, 1.0, 0.5),
        (10.0, 10.0, 10.0),
        (100.0, 50.0, 25.0),
        (1000.0, 500.0, 250.0),
    ];
    for &(r, g, b) in cases {
        let hdr = build_hdr_from_f32(1, 1, &[(r, g, b)]);
        let decoded = decode_hdr(&hdr, &HdrDecoderConfig::new(), Unstoppable).unwrap();
        let (dr, dg, db) = pixel_f32(decoded.as_view().as_contiguous_bytes().unwrap(), 0);
        assert_f32_close(dr, r, 0.02, &alloc::format!("R of ({r},{g},{b})"));
        assert_f32_close(dg, g, 0.02, &alloc::format!("G of ({r},{g},{b})"));
        assert_f32_close(db, b, 0.02, &alloc::format!("B of ({r},{g},{b})"));
    }
}

#[test]
fn rgbe_precision_low_values() {
    // Very small values
    let cases: &[(f32, f32, f32)] = &[
        (0.01, 0.01, 0.01),
        (0.001, 0.001, 0.001),
        (0.1, 0.05, 0.025),
    ];
    for &(r, g, b) in cases {
        let hdr = build_hdr_from_f32(1, 1, &[(r, g, b)]);
        let decoded = decode_hdr(&hdr, &HdrDecoderConfig::new(), Unstoppable).unwrap();
        let (dr, dg, db) = pixel_f32(decoded.as_view().as_contiguous_bytes().unwrap(), 0);
        // Lower precision for small values (RGBE has ~1% relative error)
        assert_f32_close(dr, r, 0.05, &alloc::format!("R of ({r},{g},{b})"));
        assert_f32_close(dg, g, 0.05, &alloc::format!("G of ({r},{g},{b})"));
        assert_f32_close(db, b, 0.05, &alloc::format!("B of ({r},{g},{b})"));
    }
}

#[test]
fn rgbe_black_pixel() {
    let hdr = build_hdr_from_f32(1, 1, &[(0.0, 0.0, 0.0)]);
    let decoded = decode_hdr(&hdr, &HdrDecoderConfig::new(), Unstoppable).unwrap();
    let (r, g, b) = pixel_f32(decoded.as_view().as_contiguous_bytes().unwrap(), 0);
    assert_eq!(r, 0.0);
    assert_eq!(g, 0.0);
    assert_eq!(b, 0.0);
}

// ══════════════════════════════════════════════════════════════════════
// Header parsing
// ══════════════════════════════════════════════════════════════════════

#[test]
fn header_radiance_magic() {
    let hdr = build_hdr_from_f32(1, 1, &[(1.0, 1.0, 1.0)]);
    assert!(decode_hdr(&hdr, &HdrDecoderConfig::new(), Unstoppable).is_ok());
}

#[test]
fn header_rgbe_magic() {
    let mut buf = Vec::new();
    buf.extend_from_slice(b"#?RGBE\n");
    buf.extend_from_slice(b"FORMAT=32-bit_rle_rgbe\n");
    buf.extend_from_slice(b"\n");
    buf.extend_from_slice(b"-Y 1 +X 1\n");
    buf.extend_from_slice(&f32_to_rgbe(0.5, 0.5, 0.5));
    let decoded = decode_hdr(&buf, &HdrDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(decoded.width(), 1);
    assert_eq!(decoded.height(), 1);
}

#[test]
fn header_with_extra_fields() {
    let mut buf = Vec::new();
    buf.extend_from_slice(b"#?RADIANCE\n");
    buf.extend_from_slice(b"FORMAT=32-bit_rle_rgbe\n");
    buf.extend_from_slice(b"EXPOSURE=1.0\n");
    buf.extend_from_slice(b"SOFTWARE=test\n");
    buf.extend_from_slice(b"# This is a comment line\n");
    buf.extend_from_slice(b"PRIMARIES=0.640 0.330 0.300 0.600 0.150 0.060 0.313 0.329\n");
    buf.extend_from_slice(b"\n");
    buf.extend_from_slice(b"-Y 1 +X 2\n");
    buf.extend_from_slice(&f32_to_rgbe(1.0, 0.0, 0.0));
    buf.extend_from_slice(&f32_to_rgbe(0.0, 1.0, 0.0));
    let decoded = decode_hdr(&buf, &HdrDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(decoded.width(), 2);
    assert_eq!(decoded.height(), 1);
}

#[test]
fn header_wrong_magic() {
    let buf = b"#?UNKNOWN\nFORMAT=32-bit_rle_rgbe\n\n-Y 1 +X 1\n\x00\x00\x00\x00";
    assert!(decode_hdr(buf, &HdrDecoderConfig::new(), Unstoppable).is_err());
}

#[test]
fn header_missing_resolution() {
    let buf = b"#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n";
    assert!(decode_hdr(buf, &HdrDecoderConfig::new(), Unstoppable).is_err());
}

#[test]
fn header_bad_resolution_format() {
    let mut buf = Vec::new();
    buf.extend_from_slice(b"#?RADIANCE\n\n");
    buf.extend_from_slice(b"+Y 1 -Y 1\n"); // repeated axis
    buf.extend_from_slice(&[0; 4]);
    assert!(decode_hdr(&buf, &HdrDecoderConfig::new(), Unstoppable).is_err());
}

#[test]
fn header_non_numeric_dimensions() {
    let mut buf = Vec::new();
    buf.extend_from_slice(b"#?RADIANCE\n\n");
    buf.extend_from_slice(b"-Y abc +X 10\n");
    assert!(decode_hdr(&buf, &HdrDecoderConfig::new(), Unstoppable).is_err());
}

// ══════════════════════════════════════════════════════════════════════
// Flat (uncompressed) path — width < 8
// ══════════════════════════════════════════════════════════════════════

#[test]
fn flat_1x1() {
    let hdr = build_hdr_from_f32(1, 1, &[(0.75, 0.5, 0.25)]);
    let decoded = decode_hdr(&hdr, &HdrDecoderConfig::new(), Unstoppable).unwrap();
    let (r, g, b) = pixel_f32(decoded.as_view().as_contiguous_bytes().unwrap(), 0);
    assert_f32_close(r, 0.75, 0.02, "R");
    assert_f32_close(g, 0.5, 0.02, "G");
    assert_f32_close(b, 0.25, 0.02, "B");
}

#[test]
fn flat_3x2() {
    // 3 pixels wide → uses flat path (width < 8)
    let pixels = [
        (1.0, 0.0, 0.0),
        (0.0, 1.0, 0.0),
        (0.0, 0.0, 1.0),
        (0.5, 0.5, 0.5),
        (2.0, 2.0, 2.0),
        (0.0, 0.0, 0.0),
    ];
    let hdr = build_hdr_from_f32(3, 2, &pixels);
    let decoded = decode_hdr(&hdr, &HdrDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(decoded.width(), 3);
    assert_eq!(decoded.height(), 2);
    for (i, &(er, eg, eb)) in pixels.iter().enumerate() {
        let (r, g, b) = pixel_f32(decoded.as_view().as_contiguous_bytes().unwrap(), i);
        assert_f32_close(r, er, 0.02, &alloc::format!("px{i} R"));
        assert_f32_close(g, eg, 0.02, &alloc::format!("px{i} G"));
        assert_f32_close(b, eb, 0.02, &alloc::format!("px{i} B"));
    }
}

#[test]
fn flat_7x1() {
    // 7 pixels → flat path (< 8)
    let pixels: Vec<(f32, f32, f32)> = (0..7).map(|i| (i as f32 * 0.1, 0.5, 1.0)).collect();
    let hdr = build_hdr_from_f32(7, 1, &pixels);
    let decoded = decode_hdr(&hdr, &HdrDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(decoded.width(), 7);
}

// ══════════════════════════════════════════════════════════════════════
// New-style RLE path — encode/decode roundtrip
// ══════════════════════════════════════════════════════════════════════

#[test]
fn rle_roundtrip_8x1() {
    // 8 pixels wide → triggers RLE path
    let pixels: Vec<u8> = (0..8)
        .flat_map(|i| {
            let v = (i as f32) * 0.1 + 0.1;
            v.to_le_bytes()
                .iter()
                .chain(v.to_le_bytes().iter())
                .chain((v * 0.5).to_le_bytes().iter())
                .copied()
                .collect::<Vec<u8>>()
        })
        .collect();
    let encoded = crate::pixel_fixtures::encode_hdr(
        &pixels,
        8,
        1,
        zenpixels::SampleLayout::RGBF32,
        Unstoppable,
    )
    .unwrap();
    let decoded = decode_hdr(&encoded, &HdrDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(decoded.width(), 8);
    // Verify each pixel is close
    for i in 0..8 {
        let (r, _g, _b) = pixel_f32(decoded.as_view().as_contiguous_bytes().unwrap(), i);
        let expected = (i as f32) * 0.1 + 0.1;
        assert_f32_close(r, expected, 0.03, &alloc::format!("px{i}"));
    }
}

#[test]
fn rle_roundtrip_uniform_scanline() {
    // All pixels identical → should compress to runs
    let v = 1.0f32;
    let pixels: Vec<u8> = (0..16)
        .flat_map(|_| {
            let mut p = Vec::new();
            p.extend_from_slice(&v.to_le_bytes());
            p.extend_from_slice(&v.to_le_bytes());
            p.extend_from_slice(&v.to_le_bytes());
            p
        })
        .collect();
    let encoded = crate::pixel_fixtures::encode_hdr(
        &pixels,
        16,
        1,
        zenpixels::SampleLayout::RGBF32,
        Unstoppable,
    )
    .unwrap();
    let decoded = decode_hdr(&encoded, &HdrDecoderConfig::new(), Unstoppable).unwrap();
    for i in 0..16 {
        let (r, g, b) = pixel_f32(decoded.as_view().as_contiguous_bytes().unwrap(), i);
        assert_f32_close(r, 1.0, 0.02, &alloc::format!("px{i} R"));
        assert_f32_close(g, 1.0, 0.02, &alloc::format!("px{i} G"));
        assert_f32_close(b, 1.0, 0.02, &alloc::format!("px{i} B"));
    }
}

#[test]
fn rle_roundtrip_varied_scanline() {
    // All distinct values → should encode as literals
    let pixels: Vec<u8> = (0..10)
        .flat_map(|i| {
            let r = (i as f32 + 1.0) * 0.1;
            let g = (i as f32 + 1.0) * 0.2;
            let b = (i as f32 + 1.0) * 0.05;
            let mut p = Vec::new();
            p.extend_from_slice(&r.to_le_bytes());
            p.extend_from_slice(&g.to_le_bytes());
            p.extend_from_slice(&b.to_le_bytes());
            p
        })
        .collect();
    let encoded = crate::pixel_fixtures::encode_hdr(
        &pixels,
        10,
        1,
        zenpixels::SampleLayout::RGBF32,
        Unstoppable,
    )
    .unwrap();
    let decoded = decode_hdr(&encoded, &HdrDecoderConfig::new(), Unstoppable).unwrap();
    for i in 0..10 {
        let (r, g, b) = pixel_f32(decoded.as_view().as_contiguous_bytes().unwrap(), i);
        let er = (i as f32 + 1.0) * 0.1;
        let eg = (i as f32 + 1.0) * 0.2;
        let eb = (i as f32 + 1.0) * 0.05;
        assert_f32_close(r, er, 0.03, &alloc::format!("px{i} R"));
        assert_f32_close(g, eg, 0.03, &alloc::format!("px{i} G"));
        assert_f32_close(b, eb, 0.03, &alloc::format!("px{i} B"));
    }
}

#[test]
fn rle_roundtrip_multi_row() {
    // Multi-row: 10x5
    let pixels: Vec<u8> = (0..50)
        .flat_map(|i| {
            let v = (i as f32) * 0.02 + 0.1;
            let mut p = Vec::new();
            p.extend_from_slice(&v.to_le_bytes());
            p.extend_from_slice(&(v * 0.5).to_le_bytes());
            p.extend_from_slice(&(v * 0.25).to_le_bytes());
            p
        })
        .collect();
    let encoded = crate::pixel_fixtures::encode_hdr(
        &pixels,
        10,
        5,
        zenpixels::SampleLayout::RGBF32,
        Unstoppable,
    )
    .unwrap();
    let decoded = decode_hdr(&encoded, &HdrDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(decoded.width(), 10);
    assert_eq!(decoded.height(), 5);
    // Spot check a few pixels
    let (r, _, _) = pixel_f32(decoded.as_view().as_contiguous_bytes().unwrap(), 0);
    assert_f32_close(r, 0.1, 0.03, "first pixel");
    let (r, _, _) = pixel_f32(decoded.as_view().as_contiguous_bytes().unwrap(), 49);
    let expected = 49.0 * 0.02 + 0.1;
    assert_f32_close(r, expected, 0.03, "last pixel");
}

#[test]
fn rle_roundtrip_large() {
    // 100x50 — exercises multi-row RLE and cancellation boundary (row%16)
    let pixels: Vec<u8> = (0..5000)
        .flat_map(|i| {
            let v = ((i % 256) as f32) / 255.0;
            let mut p = Vec::new();
            p.extend_from_slice(&v.to_le_bytes());
            p.extend_from_slice(&v.to_le_bytes());
            p.extend_from_slice(&v.to_le_bytes());
            p
        })
        .collect();
    let encoded = crate::pixel_fixtures::encode_hdr(
        &pixels,
        100,
        50,
        zenpixels::SampleLayout::RGBF32,
        Unstoppable,
    )
    .unwrap();
    let decoded = decode_hdr(&encoded, &HdrDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(decoded.width(), 100);
    assert_eq!(decoded.height(), 50);
    // Verify the encoded file starts with the right header
    assert!(encoded.starts_with(b"#?RADIANCE\n"));
}

// ══════════════════════════════════════════════════════════════════════
// RLE edge cases (hand-crafted encoded data)
// ══════════════════════════════════════════════════════════════════════

#[test]
fn rle_all_runs() {
    // 8x1, all same RGBE value → single run per channel
    let rgbe = f32_to_rgbe(1.0, 0.5, 0.25);
    let mut pixel_data = Vec::new();
    // RLE marker
    pixel_data.extend_from_slice(&[2, 2, 0, 8]); // width=8
    // Each channel: run of 8 identical values
    for &val in &rgbe {
        pixel_data.push(128 + 8); // run of 8
        pixel_data.push(val);
    }
    let hdr = build_hdr(8, 1, &pixel_data);
    let decoded = decode_hdr(&hdr, &HdrDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(decoded.width(), 8);
    for i in 0..8 {
        let (r, g, b) = pixel_f32(decoded.as_view().as_contiguous_bytes().unwrap(), i);
        assert_f32_close(r, 1.0, 0.02, &alloc::format!("px{i} R"));
        assert_f32_close(g, 0.5, 0.02, &alloc::format!("px{i} G"));
        assert_f32_close(b, 0.25, 0.02, &alloc::format!("px{i} B"));
    }
}

#[test]
fn rle_all_literals() {
    // 8x1, all distinct RGBE values → literal runs
    let rgbe_vals: Vec<[u8; 4]> = (0..8)
        .map(|i| f32_to_rgbe((i as f32 + 1.0) * 0.1, 0.5, 0.5))
        .collect();
    let mut pixel_data = Vec::new();
    pixel_data.extend_from_slice(&[2, 2, 0, 8]); // RLE marker, width=8
    for ch in 0..4 {
        pixel_data.push(8); // literal of 8
        for v in &rgbe_vals {
            pixel_data.push(v[ch]);
        }
    }
    let hdr = build_hdr(8, 1, &pixel_data);
    let decoded = decode_hdr(&hdr, &HdrDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(decoded.width(), 8);
}

#[test]
fn rle_mixed_runs_and_literals() {
    // 10x1: 4 identical + 6 varied → run of 4 + literal of 6
    let same = f32_to_rgbe(1.0, 1.0, 1.0);
    let varied: Vec<[u8; 4]> = (0..6)
        .map(|i| f32_to_rgbe((i as f32 + 1.0) * 0.1, 0.5, 0.3))
        .collect();

    let mut pixel_data = Vec::new();
    pixel_data.extend_from_slice(&[2, 2, 0, 10]); // RLE marker, width=10
    for ch in 0..4 {
        // Run of 4
        pixel_data.push(128 + 4);
        pixel_data.push(same[ch]);
        // Literal of 6
        pixel_data.push(6);
        for v in &varied {
            pixel_data.push(v[ch]);
        }
    }
    let hdr = build_hdr(10, 1, &pixel_data);
    let decoded = decode_hdr(&hdr, &HdrDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(decoded.width(), 10);
    // First 4 pixels should be ~(1, 1, 1)
    for i in 0..4 {
        let (r, g, b) = pixel_f32(decoded.as_view().as_contiguous_bytes().unwrap(), i);
        assert_f32_close(r, 1.0, 0.02, &alloc::format!("run px{i} R"));
        assert_f32_close(g, 1.0, 0.02, &alloc::format!("run px{i} G"));
        assert_f32_close(b, 1.0, 0.02, &alloc::format!("run px{i} B"));
    }
}

// ══════════════════════════════════════════════════════════════════════
// RLE error conditions
// ══════════════════════════════════════════════════════════════════════

#[test]
fn rle_run_overflows_scanline() {
    // width=8, but channel run says 10
    let mut pixel_data = Vec::new();
    pixel_data.extend_from_slice(&[2, 2, 0, 8]); // width=8
    pixel_data.push(128 + 10); // run of 10 > 8
    pixel_data.push(42);
    let hdr = build_hdr(8, 1, &pixel_data);
    assert!(decode_hdr(&hdr, &HdrDecoderConfig::new(), Unstoppable).is_err());
}

#[test]
fn rle_literal_overflows_scanline() {
    // width=8, but literal says 10
    let mut pixel_data = Vec::new();
    pixel_data.extend_from_slice(&[2, 2, 0, 8]); // width=8
    pixel_data.push(10); // literal of 10 > 8
    pixel_data.extend_from_slice(&[0; 10]);
    let hdr = build_hdr(8, 1, &pixel_data);
    assert!(decode_hdr(&hdr, &HdrDecoderConfig::new(), Unstoppable).is_err());
}

#[test]
fn rle_width_mismatch() {
    // Header says width=8 but RLE marker says width=10
    let mut pixel_data = Vec::new();
    pixel_data.extend_from_slice(&[2, 2, 0, 10]); // marker says width=10
    let hdr = build_hdr(8, 1, &pixel_data); // header says width=8
    assert!(decode_hdr(&hdr, &HdrDecoderConfig::new(), Unstoppable).is_err());
}

#[test]
fn rle_truncated_data() {
    let mut pixel_data = Vec::new();
    pixel_data.extend_from_slice(&[2, 2, 0, 8]); // RLE marker
    pixel_data.push(128 + 8); // run of 8
    // Missing the value byte
    let hdr = build_hdr(8, 1, &pixel_data);
    assert!(decode_hdr(&hdr, &HdrDecoderConfig::new(), Unstoppable).is_err());
}

#[test]
fn rle_zero_length_literal() {
    // Literal count of 0 is invalid
    let mut pixel_data = Vec::new();
    pixel_data.extend_from_slice(&[2, 2, 0, 8]);
    pixel_data.push(0); // literal of 0 — invalid
    let hdr = build_hdr(8, 1, &pixel_data);
    assert!(decode_hdr(&hdr, &HdrDecoderConfig::new(), Unstoppable).is_err());
}

// ══════════════════════════════════════════════════════════════════════
// Encode from Rgb8
// ══════════════════════════════════════════════════════════════════════

#[test]
fn encode_rgb8_roundtrip() {
    let pixels = vec![255u8, 0, 0, 0, 255, 0, 0, 0, 255];
    let encoded = crate::pixel_fixtures::encode_hdr(
        &pixels,
        3,
        1,
        zenpixels::SampleLayout::RGB8,
        Unstoppable,
    )
    .unwrap();
    let decoded = decode_hdr(&encoded, &HdrDecoderConfig::new(), Unstoppable).unwrap();
    let (r, g, b) = pixel_f32(decoded.as_view().as_contiguous_bytes().unwrap(), 0);
    assert_f32_close(r, 1.0, 0.02, "red R");
    assert_f32_close(g, 0.0, 0.02, "red G");
    assert_f32_close(b, 0.0, 0.02, "red B");
    let (r, g, _b) = pixel_f32(decoded.as_view().as_contiguous_bytes().unwrap(), 1);
    assert_f32_close(r, 0.0, 0.02, "green R");
    assert_f32_close(g, 1.0, 0.02, "green G");
}

#[test]
fn encode_rgb8_black() {
    let pixels = vec![0u8, 0, 0];
    let encoded = crate::pixel_fixtures::encode_hdr(
        &pixels,
        1,
        1,
        zenpixels::SampleLayout::RGB8,
        Unstoppable,
    )
    .unwrap();
    let decoded = decode_hdr(&encoded, &HdrDecoderConfig::new(), Unstoppable).unwrap();
    let (r, g, b) = pixel_f32(decoded.as_view().as_contiguous_bytes().unwrap(), 0);
    assert_eq!(r, 0.0);
    assert_eq!(g, 0.0);
    assert_eq!(b, 0.0);
}

// ══════════════════════════════════════════════════════════════════════
// Limits and cancellation
// ══════════════════════════════════════════════════════════════════════

#[test]
fn limits_max_width_hdr() {
    let hdr = build_hdr_from_f32(100, 1, &vec![(1.0, 1.0, 1.0); 100]);
    let limits = Limits {
        max_width: Some(50),
        ..Default::default()
    };
    assert!(
        decode_hdr(
            &hdr,
            &HdrDecoderConfig::new().with_limits(limits),
            Unstoppable
        )
        .is_err()
    );
}

#[test]
fn limits_max_height_hdr() {
    let hdr = build_hdr_from_f32(1, 100, &vec![(1.0, 1.0, 1.0); 100]);
    let limits = Limits {
        max_height: Some(50),
        ..Default::default()
    };
    assert!(
        decode_hdr(
            &hdr,
            &HdrDecoderConfig::new().with_limits(limits),
            Unstoppable
        )
        .is_err()
    );
}

#[test]
fn limits_max_memory_hdr() {
    let hdr = build_hdr_from_f32(3, 3, &[(1.0, 1.0, 1.0); 9]);
    let limits = Limits {
        max_memory_bytes: Some(10), // 9 pixels * 12 bytes = 108, way over 10
        ..Default::default()
    };
    assert!(
        decode_hdr(
            &hdr,
            &HdrDecoderConfig::new().with_limits(limits),
            Unstoppable
        )
        .is_err()
    );
}

#[test]
fn cancellation_decode_hdr() {
    struct AlreadyStopped;
    impl enough::Stop for AlreadyStopped {
        fn check(&self) -> core::result::Result<(), enough::StopReason> {
            Err(enough::StopReason::Cancelled)
        }
    }

    let hdr = build_hdr_from_f32(1, 32, &vec![(1.0, 0.5, 0.25); 32]);
    let err = decode_hdr(&hdr, &HdrDecoderConfig::new(), AlreadyStopped).unwrap_err();
    assert!(matches!(
        crate::pixel_fixtures::bitmap_error(&err),
        Some(BitmapError::Cancelled(_))
    ));
}

#[test]
fn cancellation_encode_hdr() {
    struct AlreadyStopped;
    impl enough::Stop for AlreadyStopped {
        fn check(&self) -> core::result::Result<(), enough::StopReason> {
            Err(enough::StopReason::Cancelled)
        }
    }

    let pixels: Vec<u8> = (0..32)
        .flat_map(|_| {
            let mut p = Vec::new();
            p.extend_from_slice(&1.0f32.to_le_bytes());
            p.extend_from_slice(&0.5f32.to_le_bytes());
            p.extend_from_slice(&0.25f32.to_le_bytes());
            p
        })
        .collect();
    let err = crate::pixel_fixtures::encode_hdr(
        &pixels,
        1,
        32,
        zenpixels::SampleLayout::RGBF32,
        AlreadyStopped,
    )
    .unwrap_err();
    assert!(matches!(
        crate::pixel_fixtures::bitmap_error(&err),
        Some(BitmapError::Cancelled(_))
    ));
}

// ══════════════════════════════════════════════════════════════════════
// Unsupported formats
// ══════════════════════════════════════════════════════════════════════

#[test]
fn encode_unsupported_gray8() {
    let result =
        crate::pixel_fixtures::encode_hdr(&[0], 1, 1, zenpixels::SampleLayout::GRAY8, Unstoppable);
    #[cfg(not(feature = "convert"))]
    {
        let err = result.unwrap_err();
        assert!(matches!(
            crate::pixel_fixtures::bitmap_error(&err),
            Some(BitmapError::UnsupportedOperation(
                zencodec::UnsupportedOperation::PixelFormat
            ))
        ));
        assert!(err.to_string().contains("convert"));
    }
    #[cfg(feature = "convert")]
    {
        assert!(
            result.is_ok(),
            "GRAY8 losslessly widens to RGB8 under convert"
        );
    }
}

#[test]
fn encode_unsupported_rgba8() {
    let err = crate::pixel_fixtures::encode_hdr(
        &[0; 4],
        1,
        1,
        zenpixels::SampleLayout::RGBA8,
        Unstoppable,
    )
    .unwrap_err();
    assert!(matches!(
        crate::pixel_fixtures::bitmap_error(&err),
        Some(BitmapError::UnsupportedOperation(
            zencodec::UnsupportedOperation::PixelFormat
        ))
    ));
}

#[test]
fn encode_buffer_too_small() {
    // Claim 2x2 RgbF32 (48 bytes) but only provide 12
    let err = crate::pixel_fixtures::encode_hdr(
        &[0; 12],
        2,
        2,
        zenpixels::SampleLayout::RGBF32,
        Unstoppable,
    )
    .unwrap_err();
    assert!(matches!(
        crate::pixel_fixtures::bitmap_error(&err),
        Some(BitmapError::BufferTooSmall { .. })
    ));
}

const XYZE: &[u8] = b"#?RADIANCE\nFORMAT=32-bit_rle_xyze\n\n-Y 1 +X 1\n\x80\x40\x20\x81";

#[test]
fn xyz_samples_are_not_decoded_as_rgb() {
    use zenpixels::{AlphaMode, ColorSpace, DiffuseWhite, SampleLayout, WhitePoint};

    let decoded = decode_hdr(XYZE, &HdrDecoderConfig::new(), Unstoppable).unwrap();
    let format = decoded.format();
    assert_eq!(decoded.format().layout(), zenpixels::SampleLayout::XYZF32);
    assert_eq!(format.layout(), SampleLayout::XYZF32);
    assert_eq!(
        format.color(),
        &ColorSpace::xyz(WhitePoint::E, AlphaMode::None, DiffuseWhite::new(1.0))
    );
    let expected = [257.0f32 / 256.0, 129.0 / 256.0, 65.0 / 256.0].map(f32::to_ne_bytes);
    assert_eq!(
        decoded.as_view().as_contiguous_bytes().unwrap(),
        expected.as_flattened()
    );

    let file = encode_hdr(decoded.as_view(), &HdrEncoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(file, XYZE);
    let exposed = [
        &b"#?RADIANCE\nEXPOSURE=2\nFORMAT=32-bit_rle_xyze\n\n-Y 1 +X 1\n"[..],
        &XYZE[XYZE.len() - 4..],
    ]
    .concat();
    let exposed = decode_hdr(&exposed, &HdrDecoderConfig::new(), Unstoppable).unwrap();
    let expected = expected.map(|sample| (f32::from_ne_bytes(sample) / 2.0).to_ne_bytes());
    assert_eq!(
        exposed.as_view().as_contiguous_bytes().unwrap(),
        expected.as_flattened()
    );
    assert_eq!(exposed.format(), format);
}

#[test]
fn unsupported_hdr_color_format_is_rejected() {
    let file = b"#?RADIANCE\nFORMAT=32-bit_rle_cmyk\n\n-Y 1 +X 1\n\x80\x40\x20\x81";
    let error = decode_hdr(file, &HdrDecoderConfig::new(), Unstoppable).unwrap_err();
    assert!(matches!(
        crate::pixel_fixtures::bitmap_error(&error),
        Some(BitmapError::UnsupportedVariant(..))
    ));
}

#[test]
fn zencodec_xyze_retains_xyz_through_preflight_decode_and_encode() {
    use std::borrow::Cow;
    use zencodec::decode::{Decode, DecodeJob, DecoderConfig, StreamingDecode};
    use zencodec::encode::{EncodeDeclaration, EncodeJob, Encoder, EncoderConfig, RowEncoder};
    use zencodec_io::{CollectSink, drive_from_slice};

    let native = decode_hdr(XYZE, &HdrDecoderConfig::new(), Unstoppable).unwrap();
    let format = native.format().clone();
    let job = || HdrDecoderConfig::new().job();
    assert_eq!(job().output_info(XYZE).unwrap().native_format, format);
    let decoded = job()
        .decoder(Cow::Borrowed(XYZE), &[])
        .unwrap()
        .decode()
        .unwrap();
    assert_eq!(decoded.pixel_format(), &format);
    assert!(decoded.info().source_color.cicp.is_none());

    let mut pull = job().streaming_decoder(Cow::Borrowed(XYZE), &[]).unwrap();
    let (_, row) = pull.next_batch().unwrap().unwrap();
    assert_eq!(row.format(), &format);
    assert_eq!(
        row.as_contiguous_bytes().unwrap(),
        native.as_view().as_contiguous_bytes().unwrap()
    );
    let mut incremental = job().dyn_incremental_decoder(&[]).unwrap();
    let mut sink = CollectSink::new();
    let (info, _) = drive_from_slice(&mut *incremental, XYZE, &mut sink, None, 7).unwrap();
    assert_eq!(info.native_format, format);
    assert_eq!(
        sink.bytes(),
        native.as_view().as_contiguous_bytes().unwrap()
    );

    let view = native.as_view();
    let enc = || HdrEncoderConfig::new().job();
    let output = enc().encoder().unwrap().encode(view.clone()).unwrap();
    assert_eq!(output.data(), XYZE);
    let mut rows = enc()
        .row_encoder(&EncodeDeclaration::new(1, 1, format))
        .unwrap();
    rows.push_rows(view).unwrap();
    assert_eq!(rows.finish().unwrap().data(), XYZE);
}

#[test]
fn every_resolution_order_decodes_to_identical_display_samples() {
    let canonical = [
        [128, 16, 8, 129],
        [16, 128, 8, 129],
        [16, 8, 128, 129],
        [64, 8, 16, 130],
        [8, 64, 16, 130],
        [8, 16, 64, 130],
    ];
    let standard = build_hdr(3, 2, canonical.as_flattened());
    let expected = decode_hdr(&standard, &HdrDecoderConfig::new(), Unstoppable).unwrap();
    for (resolution, order) in [
        ("-Y 2 +X 3", [0, 1, 2, 3, 4, 5]),
        ("-Y 2 -X 3", [2, 1, 0, 5, 4, 3]),
        ("+Y 2 +X 3", [3, 4, 5, 0, 1, 2]),
        ("+Y 2 -X 3", [5, 4, 3, 2, 1, 0]),
        ("+X 3 -Y 2", [0, 3, 1, 4, 2, 5]),
        ("+X 3 +Y 2", [3, 0, 4, 1, 5, 2]),
        ("-X 3 -Y 2", [2, 5, 1, 4, 0, 3]),
        ("-X 3 +Y 2", [5, 2, 4, 1, 3, 0]),
    ] {
        let file = [
            alloc::format!("#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n{resolution}\n").as_bytes(),
            order.map(|i| canonical[i]).as_flattened(),
        ]
        .concat();
        let decoded = decode_hdr(&file, &HdrDecoderConfig::new(), Unstoppable).unwrap();
        assert_eq!((decoded.width(), decoded.height()), (3, 2), "{resolution}");
        assert_eq!(
            decoded.as_view().as_contiguous_bytes().unwrap(),
            expected.as_view().as_contiguous_bytes().unwrap(),
            "{resolution}"
        );
        assert_hdr_decoder_paths(&file, expected.as_view().as_contiguous_bytes().unwrap());
    }
}

#[test]
fn column_rle_uses_height_as_the_encoded_scanline_length() {
    let mut file = b"#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n+X 2 -Y 9\n".to_vec();
    for x in 0..2 {
        file.extend_from_slice(&[2, 2, 0, 9, 137, 128 + x, 9]);
        file.extend(20..29);
        file.extend_from_slice(&[137, 0, 137, 129]);
    }
    let mut raw = Vec::new();
    for y in 20..29 {
        for x in 0..2 {
            raw.extend_from_slice(&[128 + x, y, 0, 129]);
        }
    }
    let standard = build_hdr(2, 9, &raw);
    let expected = decode_hdr(&standard, &HdrDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(
        decode_hdr(&file, &HdrDecoderConfig::new(), Unstoppable)
            .unwrap()
            .as_view()
            .as_contiguous_bytes()
            .unwrap(),
        expected.as_view().as_contiguous_bytes().unwrap()
    );
    assert_hdr_decoder_paths(&file, expected.as_view().as_contiguous_bytes().unwrap());
    #[cfg(feature = "inventory")]
    {
        use zencodec::decode::{DecodeJob, DecoderConfig};
        let inv = HdrDecoderConfig::new().job().inventory(&file).unwrap();
        use zencodec::inventory::Disposition;
        assert!(
            inv.parts()
                .iter()
                .any(|p| p.disposition() == Disposition::ImageData)
        );
        assert!(
            !inv.parts()
                .iter()
                .any(|p| p.disposition() == Disposition::Malformed)
        );
    }
}

fn assert_hdr_decoder_paths(file: &[u8], expected: &[u8]) {
    use std::borrow::Cow;
    use zencodec::decode::{Decode, DecodeJob, DecoderConfig, StreamingDecode};
    use zencodec_io::{CollectSink, drive_from_slice};

    let job = || HdrDecoderConfig::new().job();
    let one = job()
        .decoder(Cow::Borrowed(file), &[])
        .unwrap()
        .decode()
        .unwrap();
    assert_eq!(one.pixels().as_contiguous_bytes().unwrap(), expected);

    let mut streaming = job().streaming_decoder(Cow::Borrowed(file), &[]).unwrap();
    let mut display_order = Vec::new();
    while let Some((y, row)) = streaming.next_batch().unwrap() {
        assert_eq!(y as usize * row.width() as usize * 12, display_order.len());
        display_order.extend_from_slice(row.as_contiguous_bytes().unwrap());
    }
    assert_eq!(display_order, expected);

    let mut decoder = job().dyn_incremental_decoder(&[]).unwrap();
    let mut sink = CollectSink::new();
    drive_from_slice(&mut *decoder, file, &mut sink, None, 7).unwrap();
    assert_eq!(sink.bytes(), expected);
}

const CORRECTED_P3: &[u8] = b"#?RADIANCE\nFORMAT=32-bit_rle_rgbe\nPRIMARIES=0.68 0.32 0.265 0.69 0.15 0.06 0.3127 0.329\nEXPOSURE=2\nCOLORCORR=2 4 8\nCOLORCORR=1 0.5 2\n\n-Y 1 +X 1\n\x80\x40\x20\x81";

#[test]
fn rgbe_preserves_custom_primaries_and_reverses_color_correction() {
    use zenpixels::{AlphaMode, ColorSpace, CustomPrimaries, SignalRange, Transfer};
    let primaries =
        CustomPrimaries::new((0.68, 0.32), (0.265, 0.69), (0.15, 0.06), (0.3127, 0.329)).unwrap();
    let decoded = decode_hdr(CORRECTED_P3, &HdrDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(
        decoded.format().color(),
        &ColorSpace::rgb_custom(
            primaries,
            Transfer::Linear,
            SignalRange::Full,
            AlphaMode::None,
            None
        ),
    );
    assert_eq!(decoded.format().layout(), zenpixels::SampleLayout::RGBF32);
    let expected = [257.0f32 / 1024.0, 129.0 / 1024.0, 65.0 / 8192.0].map(f32::to_ne_bytes);
    assert_eq!(
        decoded.as_view().as_contiguous_bytes().unwrap(),
        expected.as_flattened()
    );
}

#[test]
fn hdr_rejects_invalid_primaries_and_color_correction() {
    for header in [
        "FORMAT=32-bit_rle_rgbe\nPRIMARIES=0.4 0.5\n",
        "FORMAT=32-bit_rle_rgbe\nPRIMARIES=0.4 0.5 0.4 0.5 0.4 0.5 0.3 0.3\n",
        "FORMAT=32-bit_rle_rgbe\nCOLORCORR=2 1\n",
        "FORMAT=32-bit_rle_rgbe\nCOLORCORR=1 -1 1\n",
        "FORMAT=32-bit_rle_rgbe\nEXPOSURE=1e300\nCOLORCORR=1 1e300 1\n",
        "FORMAT=32-bit_rle_xyze\nCOLORCORR=1 2 1\n",
        "FORMAT=32-bit_rle_xyze\nPRIMARIES=0.4 0.5\n",
    ] {
        let file = [
            format!("#?RADIANCE\n{header}\n-Y 1 +X 1\n").as_bytes(),
            &[128, 64, 32, 129],
        ]
        .concat();
        assert!(decode_hdr(&file, &HdrDecoderConfig::new(), Unstoppable).is_err());
    }
}

#[test]
fn zencodec_keeps_custom_rgbe_color_through_every_path() {
    use std::borrow::Cow;
    use zencodec::decode::{Decode, DecodeJob, DecoderConfig, StreamingDecode};
    use zencodec::encode::{EncodeDeclaration, EncodeJob, Encoder, EncoderConfig, RowEncoder};
    use zencodec_io::{CollectSink, drive_from_slice};

    let native = decode_hdr(CORRECTED_P3, &HdrDecoderConfig::new(), Unstoppable).unwrap();
    let format = native.format().clone();
    let job = || HdrDecoderConfig::new().job();
    assert_eq!(
        job().output_info(CORRECTED_P3).unwrap().native_format,
        format
    );
    let full = job()
        .decoder(Cow::Borrowed(CORRECTED_P3), &[])
        .unwrap()
        .decode()
        .unwrap();
    assert_eq!(full.pixel_format(), &format);
    assert_eq!(
        full.pixels().as_contiguous_bytes().unwrap(),
        native.as_view().as_contiguous_bytes().unwrap()
    );
    assert!(full.info().source_color.cicp.is_none());

    let mut stream = job()
        .streaming_decoder(Cow::Borrowed(CORRECTED_P3), &[])
        .unwrap();
    let (_, row) = stream.next_batch().unwrap().unwrap();
    assert_eq!(row.format(), &format);
    assert_eq!(
        row.as_contiguous_bytes().unwrap(),
        native.as_view().as_contiguous_bytes().unwrap()
    );

    let mut inc = job().dyn_incremental_decoder(&[]).unwrap();
    let mut sink = CollectSink::new();
    let (info, _) = drive_from_slice(&mut *inc, CORRECTED_P3, &mut sink, None, 7).unwrap();
    assert_eq!(info.native_format, format);
    assert_eq!(
        sink.bytes(),
        native.as_view().as_contiguous_bytes().unwrap()
    );

    // Use sample values already on the RGBE grid for an exact encode test.
    let edge = [257.0f32 / 256.0, 129.0 / 256.0, 65.0 / 256.0].map(f32::to_ne_bytes);
    let view = zenpixels::PixelView::new(edge.as_flattened(), 1, 1, 12, &format).unwrap();
    let job = || HdrEncoderConfig::new().job();
    let output = job().encoder().unwrap().encode(view.clone()).unwrap();
    let mut rows = job()
        .row_encoder(&EncodeDeclaration::new(1, 1, format.clone()))
        .unwrap();
    rows.push_rows(view).unwrap();
    assert_eq!(rows.finish().unwrap().data(), output.data());
    let decoded = decode_hdr(output.data(), &HdrDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(decoded.format(), &format);
    assert_eq!(
        decoded.as_view().as_contiguous_bytes().unwrap(),
        edge.as_flattened()
    );
}

#[test]
fn rgbe_keeps_declared_rounded_white_point() {
    use zenpixels::ColorSpace;

    let file = b"#?RADIANCE\nFORMAT=32-bit_rle_rgbe\nPRIMARIES=0.64 0.33 0.30 0.60 0.15 0.06 0.313 0.329\n\n-Y 1 +X 1\n\x80\x40\x20\x81";
    let image = decode_hdr(file, &HdrDecoderConfig::new(), Unstoppable).unwrap();
    let format = image.format();
    let ColorSpace::RgbCustom { primaries, .. } = format.color() else {
        panic!("expected the declared white point")
    };
    assert_eq!(primaries.white_point().xy(), (0.313, 0.329));
}

// Radiance 6.0.4 pvalue -h -H -o -df returns this triple for every pixel.
const REPEATED_RGBE: [f32; 3] = [257.0 / 256.0, 129.0 / 256.0, 65.0 / 256.0];

#[test]
fn legacy_rgbe_expands_repeat_digits_and_rejects_overruns() {
    let short =
        b"#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y 1 +X 3\n\x80\x40\x20\x81\x01\x01\x01\x02";
    let wide = b"#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y 1 +X 257\n\x80\x40\x20\x81\x01\x01\x01\0\x01\x01\x01\x01";
    for (width, file) in [(3, &short[..]), (257, &wide[..])] {
        let expected = REPEATED_RGBE.map(f32::to_ne_bytes);
        let decoded = decode_hdr(file, &HdrDecoderConfig::new(), Unstoppable).unwrap();
        assert_eq!(decoded.width(), width);
        assert_eq!(
            decoded.as_view().as_contiguous_bytes().unwrap(),
            expected.as_flattened().repeat(width as usize)
        );
        assert!(
            decode_hdr(
                &file[..file.len() - 1],
                &HdrDecoderConfig::new(),
                Unstoppable
            )
            .is_err()
        );
    }
    let mut overflow = short.to_vec();
    *overflow.last_mut().unwrap() = 3;
    assert!(decode_hdr(&overflow, &HdrDecoderConfig::new(), Unstoppable).is_err());
    let mut no_literal = short.to_vec();
    let first = no_literal.len() - 8;
    no_literal[first..first + 4].copy_from_slice(&[1, 1, 1, 1]);
    assert!(decode_hdr(&no_literal, &HdrDecoderConfig::new(), Unstoppable).is_err());
}

#[test]
fn legacy_rgbe_matches_pull_push_and_inventory() {
    use std::borrow::Cow;
    use zencodec::decode::{DecodeJob, DecoderConfig, StreamingDecode};
    use zencodec_io::{CollectSink, drive_from_slice};

    let row = [128, 64, 32, 129, 1, 1, 1, 2];
    let mut file = b"#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y 2 +X 3\n".to_vec();
    let start = file.len();
    file.extend_from_slice(&row.repeat(2));
    let pixels = REPEATED_RGBE.map(f32::to_ne_bytes).as_flattened().repeat(6);
    let job = || zenbitmaps::HdrDecoderConfig::new().job();
    let mut pull = job().streaming_decoder(Cow::Borrowed(&file), &[]).unwrap();
    for expected in pixels.as_chunks::<36>().0 {
        assert_eq!(pull.next_batch().unwrap().unwrap().1.row(0), expected);
    }
    assert!(pull.next_batch().unwrap().is_none());

    let mut decoder = job().dyn_incremental_decoder(&[]).unwrap();
    let mut sink = CollectSink::new();
    drive_from_slice(&mut *decoder, &file, &mut sink, None, 3).unwrap();
    assert_eq!(sink.bytes(), pixels);

    #[cfg(feature = "inventory")]
    {
        let inv = job().inventory(&file).unwrap();
        assert!(inv.parts().iter().any(|part| {
            part.range() == (start as u64..file.len() as u64)
                && part.disposition() == zencodec::inventory::Disposition::ImageData
        }));
    }
    #[cfg(not(feature = "inventory"))]
    let _ = start;
}

#[test]
fn configured_hdr_writer_preserves_samples_in_both_file_orders() {
    use zenbitmaps::{HdrCompression, HdrEncoderConfig, HdrSamplePolicy};
    use zenpixels::{PixelFormat, PixelView};

    let samples: Vec<[u8; 4]> = (0..9 * 8)
        .flat_map(|pixel| [32.0 + pixel as f32 * 0.25, 16.0, 8.0].map(f32::to_ne_bytes))
        .collect();
    let format = PixelFormat::RGBF32_LINEAR;
    let view = PixelView::from_bytes(samples.as_flattened(), 9, 8, &format).unwrap();
    let base = HdrEncoderConfig::new().with_sample_policy(HdrSamplePolicy::Quantize);
    let default = encode_hdr(view.clone(), &base, Unstoppable).unwrap();
    let expected = decode_hdr(&default, &HdrDecoderConfig::new(), Unstoppable).unwrap();
    for column_major in [false, true] {
        for reverse_x in [false, true] {
            for reverse_y in [false, true] {
                for compression in [HdrCompression::Flat, HdrCompression::RunLength] {
                    let config = base
                        .clone()
                        .with_column_major(column_major)
                        .with_reverse_x(reverse_x)
                        .with_reverse_y(reverse_y)
                        .with_compression(compression)
                        .with_exposure(2.0)
                        .with_color_correction([0.5; 3])
                        .with_view("-vtv -vh 60 -vv 40")
                        .with_pixel_aspect_ratio(1.25);
                    let file = encode_hdr(view.clone(), &config, Unstoppable).unwrap();
                    let decoded = decode_hdr(&file, &HdrDecoderConfig::new(), Unstoppable).unwrap();
                    assert_eq!(
                        decoded.as_view().as_contiguous_bytes().unwrap(),
                        expected.as_view().as_contiguous_bytes().unwrap()
                    );
                    assert!(file.windows(15).any(|bytes| bytes == b"PIXASPECT=1.25\n"));
                }
            }
        }
    }
}

#[test]
fn xyze_reverses_color_correction_in_the_original_rgb_basis() {
    use zenpixels::{CustomPrimaries, SampleLayout};
    let data = b"#?RADIANCE\nEXPOSURE=2\nCOLORCORR=2 4 8\nCOLORCORR=1 0.5 2\nEXPOSURE=0.0055866\nFORMAT=32-bit_rle_xyze\n\n-Y 1 +X 1\n\xb8\x9bC\x80";
    let p3 =
        CustomPrimaries::new((0.68, 0.32), (0.265, 0.69), (0.15, 0.06), (0.3127, 0.329)).unwrap();
    let read_options = HdrReadOptions::new().with_rgb_primaries(p3);
    let decoded = decode_hdr(
        data,
        &HdrDecoderConfig::new().with_read_options(read_options),
        Unstoppable,
    )
    .unwrap();
    assert_eq!(decoded.format().layout(), SampleLayout::XYZF32);
    // Independent double-precision matrix evaluation, rounded once to f32.
    let samples = [1106430326, 1104366613, 1074764331].map(u32::to_ne_bytes);
    assert_eq!(decoded.as_view().row(0), samples.as_flattened());
    assert!(decode_hdr(data, &HdrDecoderConfig::new(), Unstoppable).is_err());

    let enc_cfg = HdrEncoderConfig::new()
        .with_sample_policy(zenbitmaps::HdrSamplePolicy::Quantize)
        .with_xyze_rgb_primaries(p3)
        .with_exposure(2.0)
        .with_color_correction([2.0, 2.0, 16.0]);
    let encoded = encode_hdr(decoded.as_view(), &enc_cfg, Unstoppable).unwrap();
    assert!(encoded.windows(10).any(|bytes| bytes == b"PRIMARIES="));
    assert_eq!(encoded[encoded.len() - 4..], [129, 108, 47, 136]);
    assert!(decode_hdr(&encoded, &HdrDecoderConfig::new(), Unstoppable).is_ok());

    {
        use std::borrow::Cow;
        use zencodec::decode::{Decode, DecodeJob, DecoderConfig, StreamingDecode};
        use zencodec_io::{CollectSink, drive_from_slice};
        let job = || {
            HdrDecoderConfig::new()
                .with_read_options(read_options)
                .job()
        };
        let info = job().output_info(data).unwrap();
        assert_eq!(&info.native_format, decoded.format());
        let full = job()
            .decoder(Cow::Borrowed(data), &[])
            .unwrap()
            .decode()
            .unwrap();
        assert_eq!(full.pixels().row(0), samples.as_flattened());
        let mut stream = job().streaming_decoder(Cow::Borrowed(data), &[]).unwrap();
        let row = stream.next_batch().unwrap().unwrap().1;
        assert_eq!(row.row(0), samples.as_flattened());
        let mut incremental = job().dyn_incremental_decoder(&[]).unwrap();
        let mut sink = CollectSink::new();
        drive_from_slice(&mut *incremental, data, &mut sink, None, 5).unwrap();
        assert_eq!(sink.bytes(), samples.as_flattened());
    }
}

#[test]
fn rgb_primaries_override_is_only_used_for_untagged_radiance() {
    use zenpixels::CustomPrimaries;
    let rgb = CustomPrimaries::new(
        (0.640, 0.330),
        (0.290, 0.600),
        (0.150, 0.060),
        (1.0 / 3.0, 1.0 / 3.0),
    )
    .unwrap();
    let untagged = build_hdr(1, 1, &[128, 64, 32, 128]);
    let base = decode_hdr(&untagged, &HdrDecoderConfig::new(), Unstoppable).unwrap();
    let configured = decode_hdr(
        &untagged,
        &HdrDecoderConfig::new().with_read_options(HdrReadOptions::new().with_rgb_primaries(rgb)),
        Unstoppable,
    )
    .unwrap();
    assert_eq!(configured.format().color().custom_primaries(), Some(&rgb));
    assert_eq!(base.as_view().row(0), configured.as_view().row(0));
}

#[test]
fn bt709_hdr_options_keep_canonical_color_and_incremental_header_errors() {
    use zencodec::decode::{DecodeJob, DecoderConfig, Input};
    use zencodec_io::CollectSink;
    use zenpixels::{PixelFormat, Primaries};
    let options = HdrReadOptions::new().with_rgb_primaries(Primaries::Bt709.to_custom().unwrap());
    let config = HdrDecoderConfig::new().with_read_options(options);
    let data = b"#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y 1 +X 1\n\x80\x40\x20\x80";
    let info = config.clone().job().probe(data).unwrap();
    assert_eq!(
        info.source_color.cicp,
        Some(zencodec::Cicp::new(1, 8, 0, true))
    );
    assert_eq!(
        config
            .clone()
            .job()
            .output_info(data)
            .unwrap()
            .native_format,
        PixelFormat::RGBF32_LINEAR
    );
    let mut decoder = config.job().dyn_incremental_decoder(&[]).unwrap();
    let invalid = b"#?RADIANCE\nCOLORCORR=0 1 1\n";
    let mut sink = CollectSink::new();
    assert!(
        decoder
            .step(Input::new(0, invalid), &mut sink, None)
            .is_err()
    );
}
