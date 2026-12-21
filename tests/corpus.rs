//! Test corpus: roundtrip tests with various patterns, sizes, and formats.
#![cfg(any(feature = "pnm", feature = "farbfeld", feature = "bmp"))]
#[path = "support/pixels.rs"]
mod pixel_fixtures;

use enough::Unstoppable;
use zenbitmaps::*;

#[cfg(any(feature = "pnm", feature = "bmp"))]
fn checkerboard(w: usize, h: usize, bpp: usize) -> Vec<u8> {
    let mut pixels = vec![0u8; w * h * bpp];
    for y in 0..h {
        for x in 0..w {
            let off = (y * w + x) * bpp;
            if (x + y) % 2 == 0 {
                for c in 0..bpp {
                    pixels[off + c] = 200 + (c as u8 * 20);
                }
            } else {
                for c in 0..bpp {
                    pixels[off + c] = 10 + (c as u8 * 30);
                }
            }
        }
    }
    pixels
}

#[cfg(any(feature = "pnm", feature = "bmp"))]
fn noise_pattern(w: usize, h: usize, bpp: usize) -> Vec<u8> {
    let mut pixels = vec![0u8; w * h * bpp];
    let mut state: u32 = 0xDEAD_BEEF;
    for p in pixels.iter_mut() {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        *p = state as u8;
    }
    pixels
}

// ── PNM roundtrips ───────────────────────────────────────────────────

#[cfg(feature = "pnm")]
#[test]
fn flat_ppm_roundtrip() {
    let pixels = checkerboard(8, 6, 3);
    let encoded = crate::pixel_fixtures::encode_ppm(
        &pixels,
        8,
        6,
        zenpixels::SampleLayout::RGB8,
        Unstoppable,
    )
    .unwrap();
    let decoded = decode(&encoded, Unstoppable).unwrap();
    assert_eq!(
        decoded.as_view().as_contiguous_bytes().unwrap(),
        &pixels[..]
    );
    assert!(decoded.is_borrowed());
}

#[cfg(feature = "pnm")]
#[test]
fn flat_pgm_roundtrip() {
    let pixels = noise_pattern(16, 12, 1);
    let encoded = crate::pixel_fixtures::encode_pgm(
        &pixels,
        16,
        12,
        zenpixels::SampleLayout::GRAY8,
        Unstoppable,
    )
    .unwrap();
    let decoded = decode(&encoded, Unstoppable).unwrap();
    assert_eq!(
        decoded.as_view().as_contiguous_bytes().unwrap(),
        &pixels[..]
    );
    assert!(decoded.is_borrowed());
}

#[cfg(feature = "pnm")]
#[test]
fn flat_pam_roundtrip_rgba() {
    let pixels = noise_pattern(5, 7, 4);
    let encoded = crate::pixel_fixtures::encode_pam(
        &pixels,
        5,
        7,
        zenpixels::SampleLayout::RGBA8,
        Unstoppable,
    )
    .unwrap();
    let decoded = decode(&encoded, Unstoppable).unwrap();
    assert_eq!(
        decoded.as_view().as_contiguous_bytes().unwrap(),
        &pixels[..]
    );
    assert!(decoded.is_borrowed());
}

#[cfg(feature = "pnm")]
#[test]
fn flat_pam_roundtrip_gray() {
    let pixels = vec![0, 64, 128, 192, 255, 42];
    let encoded = crate::pixel_fixtures::encode_pam(
        &pixels,
        3,
        2,
        zenpixels::SampleLayout::GRAY8,
        Unstoppable,
    )
    .unwrap();
    let decoded = decode(&encoded, Unstoppable).unwrap();
    assert_eq!(
        decoded.as_view().as_contiguous_bytes().unwrap(),
        &pixels[..]
    );
    assert!(decoded.is_borrowed());
}

#[cfg(feature = "pnm")]
#[test]
fn flat_pam_roundtrip_rgb() {
    let pixels = checkerboard(4, 4, 3);
    let encoded = crate::pixel_fixtures::encode_pam(
        &pixels,
        4,
        4,
        zenpixels::SampleLayout::RGB8,
        Unstoppable,
    )
    .unwrap();
    let decoded = decode(&encoded, Unstoppable).unwrap();
    assert_eq!(
        decoded.as_view().as_contiguous_bytes().unwrap(),
        &pixels[..]
    );
    assert!(decoded.is_borrowed());
}

#[cfg(feature = "pnm")]
#[test]
fn flat_pfm_roundtrip_grayf32() {
    let floats: Vec<f32> = (0..12).map(|i| i as f32 / 11.0).collect();
    let pixels: Vec<u8> = floats.iter().flat_map(|f| f.to_le_bytes()).collect();
    let encoded = crate::pixel_fixtures::encode_pfm(
        &pixels,
        4,
        3,
        zenpixels::SampleLayout::GRAYF32,
        Unstoppable,
    )
    .unwrap();
    let decoded = decode(&encoded, Unstoppable).unwrap();
    assert_eq!(decoded.format().layout(), zenpixels::SampleLayout::GRAYF32);
    let out_floats: Vec<f32> = decoded
        .as_view()
        .as_contiguous_bytes()
        .unwrap()
        .as_chunks::<4>()
        .0
        .iter()
        .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect();
    for (i, (a, b)) in floats.iter().zip(out_floats.iter()).enumerate() {
        assert!((a - b).abs() < 1e-6, "PFM mismatch at {i}: {a} vs {b}");
    }
}

#[cfg(feature = "pnm")]
#[test]
fn flat_pfm_roundtrip_rgbf32() {
    let floats: Vec<f32> = (0..24).map(|i| i as f32 / 23.0).collect();
    let pixels: Vec<u8> = floats.iter().flat_map(|f| f.to_le_bytes()).collect();
    let encoded = crate::pixel_fixtures::encode_pfm(
        &pixels,
        4,
        2,
        zenpixels::SampleLayout::RGBF32,
        Unstoppable,
    )
    .unwrap();
    let decoded = decode(&encoded, Unstoppable).unwrap();
    let out_floats: Vec<f32> = decoded
        .as_view()
        .as_contiguous_bytes()
        .unwrap()
        .as_chunks::<4>()
        .0
        .iter()
        .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect();
    for (i, (a, b)) in floats.iter().zip(out_floats.iter()).enumerate() {
        assert!((a - b).abs() < 1e-6, "PFM mismatch at {i}: {a} vs {b}");
    }
}

// ── BMP roundtrips ───────────────────────────────────────────────────

#[cfg(feature = "bmp")]
#[test]
fn flat_bmp_roundtrip() {
    let pixels = checkerboard(10, 8, 3);
    let encoded = crate::pixel_fixtures::encode_bmp(
        &pixels,
        10,
        8,
        zenpixels::SampleLayout::RGB8,
        Unstoppable,
    )
    .unwrap();
    let decoded = decode_bmp(&encoded, &BmpDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(
        decoded.as_view().as_contiguous_bytes().unwrap(),
        &pixels[..]
    );
    let _: zenpixels::PixelBuf = decoded;
}

#[cfg(feature = "bmp")]
#[test]
fn flat_bmp_rgba_roundtrip() {
    let pixels = noise_pattern(7, 5, 4);
    let encoded = crate::pixel_fixtures::encode_bmp(
        &pixels,
        7,
        5,
        zenpixels::SampleLayout::RGBA8,
        Unstoppable,
    )
    .unwrap();
    let decoded = decode_bmp(&encoded, &BmpDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(
        decoded.as_view().as_contiguous_bytes().unwrap(),
        &pixels[..]
    );
}

// ── BGR/BGRA/BGRX support ───────────────────────────────────────────

/// Build BGRA pixels: B at [0], G at [1], R at [2], A at [3].
#[cfg(any(feature = "pnm", feature = "bmp"))]
fn bgra_pattern(w: usize, h: usize) -> Vec<u8> {
    let mut pixels = vec![0u8; w * h * 4];
    let mut state: u32 = 0xCAFE_BABE;
    for chunk in pixels.as_chunks_mut::<4>().0 {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        chunk[0] = state as u8; // B
        chunk[1] = (state >> 8) as u8; // G
        chunk[2] = (state >> 16) as u8; // R
        chunk[3] = (state >> 24) as u8; // A
    }
    pixels
}

/// Build BGR pixels: B at [0], G at [1], R at [2].
#[cfg(any(feature = "pnm", feature = "bmp"))]
fn bgr_pattern(w: usize, h: usize) -> Vec<u8> {
    let mut pixels = vec![0u8; w * h * 3];
    let mut state: u32 = 0xBADF00D;
    for chunk in pixels.as_chunks_mut::<3>().0 {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        chunk[0] = state as u8; // B
        chunk[1] = (state >> 8) as u8; // G
        chunk[2] = (state >> 16) as u8; // R
    }
    pixels
}

#[cfg(feature = "pnm")]
#[test]
fn pgm_from_bgr_correct_luminance() {
    // Pure red in BGR: B=0, G=0, R=255
    let bgr_red = vec![0u8, 0, 255];
    let pgm = crate::pixel_fixtures::encode_pgm(
        &bgr_red,
        1,
        1,
        zenpixels::SampleLayout::BGR8,
        Unstoppable,
    )
    .unwrap();
    let decoded = decode(&pgm, Unstoppable).unwrap();
    // Luminance of pure red: 255*299/1000 ≈ 76
    assert_eq!(decoded.as_view().as_contiguous_bytes().unwrap(), &[76]);

    // Pure blue in BGR: B=255, G=0, R=0
    let bgr_blue = vec![255u8, 0, 0];
    let pgm = crate::pixel_fixtures::encode_pgm(
        &bgr_blue,
        1,
        1,
        zenpixels::SampleLayout::BGR8,
        Unstoppable,
    )
    .unwrap();
    let decoded = decode(&pgm, Unstoppable).unwrap();
    // Luminance of pure blue: 255*114/1000 ≈ 29
    assert_eq!(decoded.as_view().as_contiguous_bytes().unwrap(), &[29]);
}

#[cfg(feature = "pnm")]
#[test]
fn pgm_from_bgra_correct_luminance() {
    // Pure red in BGRA: B=0, G=0, R=255, A=255
    let bgra_red = vec![0u8, 0, 255, 255];
    let pgm = crate::pixel_fixtures::encode_pgm(
        &bgra_red,
        1,
        1,
        zenpixels::SampleLayout::BGRA8,
        Unstoppable,
    )
    .unwrap();
    let decoded = decode(&pgm, Unstoppable).unwrap();
    assert_eq!(decoded.as_view().as_contiguous_bytes().unwrap(), &[76]);
}

#[cfg(feature = "pnm")]
#[test]
fn pgm_from_bgrx_correct_luminance() {
    // Pure red in BGRX: B=0, G=0, R=255, X=0
    let bgrx_red = vec![0u8, 0, 255, 0];
    let pgm = crate::pixel_fixtures::encode_pgm(
        &bgrx_red,
        1,
        1,
        zenpixels::SampleLayout::BGRX8,
        Unstoppable,
    )
    .unwrap();
    let decoded = decode(&pgm, Unstoppable).unwrap();
    assert_eq!(decoded.as_view().as_contiguous_bytes().unwrap(), &[76]);
}

#[cfg(feature = "pnm")]
#[test]
fn ppm_from_bgr_roundtrip_via_rgb() {
    let bgr = bgr_pattern(4, 3);
    let ppm =
        crate::pixel_fixtures::encode_ppm(&bgr, 4, 3, zenpixels::SampleLayout::BGR8, Unstoppable)
            .unwrap();
    let decoded = decode(&ppm, Unstoppable).unwrap();
    assert_eq!(decoded.format().layout(), zenpixels::SampleLayout::RGB8);
    // Verify channel swap: BGR[B,G,R] → RGB[R,G,B]
    for i in 0..(4 * 3) {
        let b = bgr[i * 3];
        let g = bgr[i * 3 + 1];
        let r = bgr[i * 3 + 2];
        let off = i * 3;
        assert_eq!(decoded.as_view().as_contiguous_bytes().unwrap()[off], r);
        assert_eq!(decoded.as_view().as_contiguous_bytes().unwrap()[off + 1], g);
        assert_eq!(decoded.as_view().as_contiguous_bytes().unwrap()[off + 2], b);
    }
}

#[cfg(feature = "pnm")]
#[test]
fn ppm_from_bgra_drops_alpha() {
    let bgra = bgra_pattern(3, 2);
    let ppm =
        crate::pixel_fixtures::encode_ppm(&bgra, 3, 2, zenpixels::SampleLayout::BGRA8, Unstoppable)
            .unwrap();
    let decoded = decode(&ppm, Unstoppable).unwrap();
    assert_eq!(decoded.format().layout(), zenpixels::SampleLayout::RGB8);
    for i in 0..(3 * 2) {
        let b = bgra[i * 4];
        let g = bgra[i * 4 + 1];
        let r = bgra[i * 4 + 2];
        let off = i * 3;
        assert_eq!(decoded.as_view().as_contiguous_bytes().unwrap()[off], r);
        assert_eq!(decoded.as_view().as_contiguous_bytes().unwrap()[off + 1], g);
        assert_eq!(decoded.as_view().as_contiguous_bytes().unwrap()[off + 2], b);
    }
}

#[cfg(feature = "bmp")]
#[test]
fn bmp_encode_from_bgra_roundtrip() {
    let bgra = bgra_pattern(5, 4);
    // Encode BGRA → 32-bit BMP, decode back as RGBA
    let encoded =
        crate::pixel_fixtures::encode_bmp(&bgra, 5, 4, zenpixels::SampleLayout::BGRA8, Unstoppable)
            .unwrap();
    let decoded = decode_bmp(&encoded, &BmpDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(decoded.format().layout(), zenpixels::SampleLayout::RGBA8);
    // Verify BGRA→RGBA conversion happened
    for i in 0..(5 * 4) {
        let b = bgra[i * 4];
        let g = bgra[i * 4 + 1];
        let r = bgra[i * 4 + 2];
        let a = bgra[i * 4 + 3];
        let off = i * 4;
        assert_eq!(
            decoded.as_view().as_contiguous_bytes().unwrap()[off],
            r,
            "R mismatch at pixel {i}"
        );
        assert_eq!(
            decoded.as_view().as_contiguous_bytes().unwrap()[off + 1],
            g,
            "G mismatch at pixel {i}"
        );
        assert_eq!(
            decoded.as_view().as_contiguous_bytes().unwrap()[off + 2],
            b,
            "B mismatch at pixel {i}"
        );
        assert_eq!(
            decoded.as_view().as_contiguous_bytes().unwrap()[off + 3],
            a,
            "A mismatch at pixel {i}"
        );
    }
}

#[cfg(feature = "bmp")]
#[test]
fn bmp_native_decode_bgra_roundtrip() {
    let bgra = bgra_pattern(5, 4);
    // Encode BGRA → 32-bit BMP (native fast path), decode as native BGRA
    let encoded =
        crate::pixel_fixtures::encode_bmp(&bgra, 5, 4, zenpixels::SampleLayout::BGRA8, Unstoppable)
            .unwrap();
    let decoded = bmp::decode_native(&encoded, None, Unstoppable).unwrap();
    assert_eq!(decoded.format().layout(), zenpixels::SampleLayout::BGRA8);
    // Should be identical to input — no channel swizzle
    assert_eq!(decoded.as_view().as_contiguous_bytes().unwrap(), &bgra[..]);
}

#[cfg(feature = "bmp")]
#[test]
fn bmp_native_decode_bgr_roundtrip() {
    let bgr = bgr_pattern(6, 3);
    // Encode BGR → 24-bit BMP (native fast path), decode as native BGR
    let encoded =
        crate::pixel_fixtures::encode_bmp(&bgr, 6, 3, zenpixels::SampleLayout::BGR8, Unstoppable)
            .unwrap();
    let decoded = bmp::decode_native(&encoded, None, Unstoppable).unwrap();
    assert_eq!(decoded.format().layout(), zenpixels::SampleLayout::BGR8);
    assert_eq!(decoded.as_view().as_contiguous_bytes().unwrap(), &bgr[..]);
}

#[cfg(feature = "bmp")]
#[test]
fn bmp_encode_from_bgrx_roundtrip() {
    // BGRX: 4th byte is padding (should become 255 in output)
    let bgrx: Vec<u8> = (0..20)
        .flat_map(|i| [i * 10, i * 5, 200 - i * 8, 0u8]) // B, G, R, X=0
        .collect();
    let encoded =
        crate::pixel_fixtures::encode_bmp(&bgrx, 5, 4, zenpixels::SampleLayout::BGRX8, Unstoppable)
            .unwrap();
    let decoded = decode_bmp(&encoded, &BmpDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(decoded.format().layout(), zenpixels::SampleLayout::RGBA8);
    for i in 0..20 {
        let b = bgrx[i * 4];
        let g = bgrx[i * 4 + 1];
        let r = bgrx[i * 4 + 2];
        let off = i * 4;
        assert_eq!(decoded.as_view().as_contiguous_bytes().unwrap()[off], r);
        assert_eq!(decoded.as_view().as_contiguous_bytes().unwrap()[off + 1], g);
        assert_eq!(decoded.as_view().as_contiguous_bytes().unwrap()[off + 2], b);
        assert_eq!(
            decoded.as_view().as_contiguous_bytes().unwrap()[off + 3],
            255,
            "BGRX alpha should be 255"
        );
    }
}

// ── Edge cases ───────────────────────────────────────────────────────

#[cfg(feature = "pnm")]
#[test]
fn single_pixel_ppm() {
    let pixels = vec![42, 100, 200];
    let encoded = crate::pixel_fixtures::encode_ppm(
        &pixels,
        1,
        1,
        zenpixels::SampleLayout::RGB8,
        Unstoppable,
    )
    .unwrap();
    let decoded = decode(&encoded, Unstoppable).unwrap();
    assert_eq!(
        decoded.as_view().as_contiguous_bytes().unwrap(),
        &[42, 100, 200]
    );
    assert!(decoded.is_borrowed());
}

#[cfg(feature = "pnm")]
#[test]
fn single_pixel_pgm() {
    let pixels = vec![128];
    let encoded = crate::pixel_fixtures::encode_pgm(
        &pixels,
        1,
        1,
        zenpixels::SampleLayout::GRAY8,
        Unstoppable,
    )
    .unwrap();
    let decoded = decode(&encoded, Unstoppable).unwrap();
    assert_eq!(decoded.as_view().as_contiguous_bytes().unwrap(), &[128]);
    assert!(decoded.is_borrowed());
}

#[cfg(feature = "bmp")]
#[test]
fn single_pixel_bmp() {
    let pixels = vec![255, 0, 128];
    let encoded = crate::pixel_fixtures::encode_bmp(
        &pixels,
        1,
        1,
        zenpixels::SampleLayout::RGB8,
        Unstoppable,
    )
    .unwrap();
    let decoded = decode_bmp(&encoded, &BmpDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(
        decoded.as_view().as_contiguous_bytes().unwrap(),
        &[255, 0, 128]
    );
}

#[cfg(feature = "pnm")]
#[test]
fn wide_image_ppm() {
    let pixels = noise_pattern(1000, 1, 3);
    let encoded = crate::pixel_fixtures::encode_ppm(
        &pixels,
        1000,
        1,
        zenpixels::SampleLayout::RGB8,
        Unstoppable,
    )
    .unwrap();
    let decoded = decode(&encoded, Unstoppable).unwrap();
    assert_eq!(
        decoded.as_view().as_contiguous_bytes().unwrap(),
        &pixels[..]
    );
    assert!(decoded.is_borrowed());
}

#[cfg(feature = "pnm")]
#[test]
fn tall_image_pgm() {
    let pixels = noise_pattern(1, 1000, 1);
    let encoded = crate::pixel_fixtures::encode_pgm(
        &pixels,
        1,
        1000,
        zenpixels::SampleLayout::GRAY8,
        Unstoppable,
    )
    .unwrap();
    let decoded = decode(&encoded, Unstoppable).unwrap();
    assert_eq!(
        decoded.as_view().as_contiguous_bytes().unwrap(),
        &pixels[..]
    );
    assert!(decoded.is_borrowed());
}

#[cfg(feature = "bmp")]
#[test]
fn bmp_odd_width_padding() {
    let pixels = noise_pattern(3, 3, 3);
    let encoded = crate::pixel_fixtures::encode_bmp(
        &pixels,
        3,
        3,
        zenpixels::SampleLayout::RGB8,
        Unstoppable,
    )
    .unwrap();
    let decoded = decode_bmp(&encoded, &BmpDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(
        decoded.as_view().as_contiguous_bytes().unwrap(),
        &pixels[..]
    );
}

#[cfg(feature = "bmp")]
#[test]
fn bmp_width_1_padding() {
    let pixels = vec![10, 20, 30, 40, 50, 60];
    let encoded = crate::pixel_fixtures::encode_bmp(
        &pixels,
        1,
        2,
        zenpixels::SampleLayout::RGB8,
        Unstoppable,
    )
    .unwrap();
    let decoded = decode_bmp(&encoded, &BmpDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(
        decoded.as_view().as_contiguous_bytes().unwrap(),
        &pixels[..]
    );
}

// ── Limits ───────────────────────────────────────────────────────────

#[cfg(feature = "pnm")]
#[test]
fn limits_max_width() {
    let encoded = crate::pixel_fixtures::encode_ppm(
        &[0u8; 12],
        2,
        2,
        zenpixels::SampleLayout::RGB8,
        Unstoppable,
    )
    .unwrap();
    let limits = Limits {
        max_width: Some(1),
        ..Default::default()
    };
    assert!(decode_with_limits(&encoded, &limits, Unstoppable).is_err());
}

#[cfg(feature = "pnm")]
#[test]
fn limits_max_height() {
    let encoded = crate::pixel_fixtures::encode_ppm(
        &[0u8; 12],
        2,
        2,
        zenpixels::SampleLayout::RGB8,
        Unstoppable,
    )
    .unwrap();
    let limits = Limits {
        max_height: Some(1),
        ..Default::default()
    };
    assert!(decode_with_limits(&encoded, &limits, Unstoppable).is_err());
}

#[cfg(feature = "bmp")]
#[test]
fn limits_max_memory_bmp() {
    let encoded = crate::pixel_fixtures::encode_bmp(
        &[0u8; 12],
        2,
        2,
        zenpixels::SampleLayout::RGB8,
        Unstoppable,
    )
    .unwrap();
    let limits = Limits {
        max_memory_bytes: Some(1),
        ..Default::default()
    };
    assert!(
        decode_bmp(
            &encoded,
            &BmpDecoderConfig::new().with_limits(limits),
            Unstoppable
        )
        .is_err()
    );
}

// ── Farbfeld roundtrips ──────────────────────────────────────────────

#[cfg(feature = "farbfeld")]
#[test]
fn farbfeld_rgba16_roundtrip() {
    // Create RGBA16 pixel data (native endian u16 as bytes)
    let w = 3u32;
    let h = 2u32;
    let mut pixels = Vec::with_capacity(w as usize * h as usize * 8);
    for i in 0..(w * h) {
        let r = (i * 1000) as u16;
        let g = (i * 2000) as u16;
        let b = (i * 3000) as u16;
        let a = 65535u16;
        pixels.extend_from_slice(&r.to_ne_bytes());
        pixels.extend_from_slice(&g.to_ne_bytes());
        pixels.extend_from_slice(&b.to_ne_bytes());
        pixels.extend_from_slice(&a.to_ne_bytes());
    }
    let encoded = crate::pixel_fixtures::encode_farbfeld(
        &pixels,
        w,
        h,
        zenpixels::SampleLayout::RGBA16,
        Unstoppable,
    )
    .unwrap();
    assert_eq!(&encoded[0..8], b"farbfeld");

    let decoded = decode_farbfeld(&encoded, &FarbfeldDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(decoded.format().layout(), zenpixels::SampleLayout::RGBA16);
    assert_eq!(decoded.width(), w);
    assert_eq!(decoded.height(), h);
    assert_eq!(
        decoded.as_view().as_contiguous_bytes().unwrap(),
        &pixels[..]
    );
}

#[cfg(feature = "farbfeld")]
#[test]
fn farbfeld_auto_detect() {
    // Farbfeld should be auto-detected by decode()
    let pixels: Vec<u8> = (0..8)
        .flat_map(|_| {
            let r = 1000u16;
            let g = 2000u16;
            let b = 3000u16;
            let a = 65535u16;
            let mut v = Vec::new();
            v.extend_from_slice(&r.to_ne_bytes());
            v.extend_from_slice(&g.to_ne_bytes());
            v.extend_from_slice(&b.to_ne_bytes());
            v.extend_from_slice(&a.to_ne_bytes());
            v
        })
        .collect();
    let encoded = crate::pixel_fixtures::encode_farbfeld(
        &pixels,
        4,
        2,
        zenpixels::SampleLayout::RGBA16,
        Unstoppable,
    )
    .unwrap();
    let decoded = decode(&encoded, Unstoppable).unwrap();
    assert_eq!(decoded.format().layout(), zenpixels::SampleLayout::RGBA16);
    assert_eq!(
        decoded.as_view().as_contiguous_bytes().unwrap(),
        &pixels[..]
    );
}

#[cfg(feature = "farbfeld")]
#[test]
fn farbfeld_from_rgb8() {
    // Encode RGB8 as farbfeld (expand to RGBA16), verify header
    let pixels = vec![255, 0, 0, 0, 255, 0]; // 2 RGB pixels
    let encoded = crate::pixel_fixtures::encode_farbfeld(
        &pixels,
        2,
        1,
        zenpixels::SampleLayout::RGB8,
        Unstoppable,
    )
    .unwrap();
    assert_eq!(&encoded[0..8], b"farbfeld");
    // Should be 16 header + 2 * 8 = 32 bytes total
    assert_eq!(encoded.len(), 32);

    let decoded = decode_farbfeld(&encoded, &FarbfeldDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(decoded.format().layout(), zenpixels::SampleLayout::RGBA16);
    // Check first pixel: R=65535, G=0, B=0, A=65535
    let r = u16::from_ne_bytes([
        decoded.as_view().as_contiguous_bytes().unwrap()[0],
        decoded.as_view().as_contiguous_bytes().unwrap()[1],
    ]);
    let g = u16::from_ne_bytes([
        decoded.as_view().as_contiguous_bytes().unwrap()[2],
        decoded.as_view().as_contiguous_bytes().unwrap()[3],
    ]);
    let b = u16::from_ne_bytes([
        decoded.as_view().as_contiguous_bytes().unwrap()[4],
        decoded.as_view().as_contiguous_bytes().unwrap()[5],
    ]);
    let a = u16::from_ne_bytes([
        decoded.as_view().as_contiguous_bytes().unwrap()[6],
        decoded.as_view().as_contiguous_bytes().unwrap()[7],
    ]);
    assert_eq!(r, 65535); // 255 * 257
    assert_eq!(g, 0);
    assert_eq!(b, 0);
    assert_eq!(a, 65535);
}

#[cfg(feature = "farbfeld")]
#[test]
fn farbfeld_from_gray8() {
    let pixels = vec![128]; // single gray pixel
    let encoded = crate::pixel_fixtures::encode_farbfeld(
        &pixels,
        1,
        1,
        zenpixels::SampleLayout::GRAY8,
        Unstoppable,
    )
    .unwrap();
    let decoded = decode_farbfeld(&encoded, &FarbfeldDecoderConfig::new(), Unstoppable).unwrap();
    // Gray8 128 → RGBA16: all channels = 128*257 = 32896, alpha=65535
    let r = u16::from_ne_bytes([
        decoded.as_view().as_contiguous_bytes().unwrap()[0],
        decoded.as_view().as_contiguous_bytes().unwrap()[1],
    ]);
    let a = u16::from_ne_bytes([
        decoded.as_view().as_contiguous_bytes().unwrap()[6],
        decoded.as_view().as_contiguous_bytes().unwrap()[7],
    ]);
    assert_eq!(r, 128 * 257);
    assert_eq!(a, 65535);
}

#[cfg(feature = "farbfeld")]
#[test]
fn farbfeld_limits_reject() {
    let pixels: Vec<u8> = vec![0; 4 * 8]; // 4 pixels × 8 bytes
    let encoded = crate::pixel_fixtures::encode_farbfeld(
        &pixels,
        2,
        2,
        zenpixels::SampleLayout::RGBA16,
        Unstoppable,
    )
    .unwrap();
    let limits = Limits {
        max_memory_bytes: Some(1),
        ..Default::default()
    };
    assert!(
        decode_farbfeld(
            &encoded,
            &FarbfeldDecoderConfig::new().with_limits(limits),
            Unstoppable
        )
        .is_err()
    );
}

// ── BMP auto-detection ──────────────────────────────────────────────

#[cfg(feature = "bmp")]
#[test]
fn bmp_auto_detect() {
    let pixels = checkerboard(4, 4, 3);
    let encoded = crate::pixel_fixtures::encode_bmp(
        &pixels,
        4,
        4,
        zenpixels::SampleLayout::RGB8,
        Unstoppable,
    )
    .unwrap();
    // decode() should auto-detect BMP
    let decoded = decode(&encoded, Unstoppable).unwrap();
    assert_eq!(
        decoded.as_view().as_contiguous_bytes().unwrap(),
        &pixels[..]
    );
}

#[cfg(feature = "bmp")]
#[test]
fn bmp_auto_detect_rgba() {
    let pixels = noise_pattern(3, 3, 4);
    let encoded = crate::pixel_fixtures::encode_bmp(
        &pixels,
        3,
        3,
        zenpixels::SampleLayout::RGBA8,
        Unstoppable,
    )
    .unwrap();
    let decoded = decode(&encoded, Unstoppable).unwrap();
    assert_eq!(
        decoded.as_view().as_contiguous_bytes().unwrap(),
        &pixels[..]
    );
}

// ── BMP fixture decoding (tests/bmp-fixtures/) ─────────────────────

#[cfg(feature = "bmp")]
mod bmp_fixtures {
    use enough::Unstoppable;
    use zenbitmaps::*;

    fn fixture(name: &str) -> Vec<u8> {
        let path = format!("{}/tests/bmp-fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
        std::fs::read(&path).unwrap_or_else(|e| panic!("failed to read {path}: {e}"))
    }

    fn assert_fixture(name: &str, expected_layout: zenpixels::SampleLayout) {
        let data = fixture(name);
        let decoded = decode_bmp(&data, &BmpDecoderConfig::new(), Unstoppable)
            .unwrap_or_else(|e| panic!("{name}: decode failed: {e}"));
        assert!(decoded.width() > 0, "{name}: zero width");
        assert!(decoded.height() > 0, "{name}: zero height");
        assert_eq!(
            decoded.format().layout(),
            expected_layout,
            "{name}: layout mismatch"
        );
        let expected_bytes = decoded.width() as usize
            * decoded.height() as usize
            * decoded.format().layout().bytes_per_pixel();
        assert_eq!(
            decoded.as_view().as_contiguous_bytes().unwrap().len(),
            expected_bytes,
            "{name}: pixel buffer size mismatch"
        );
    }

    #[test]
    fn fixture_pal1() {
        assert_fixture("pal1.bmp", zenpixels::SampleLayout::RGB8);
    }

    #[test]
    fn fixture_pal4() {
        assert_fixture("pal4.bmp", zenpixels::SampleLayout::RGB8);
    }

    #[test]
    fn fixture_pal4rle() {
        assert_fixture("pal4rle.bmp", zenpixels::SampleLayout::RGB8);
    }

    #[test]
    fn fixture_pal8() {
        assert_fixture("pal8.bmp", zenpixels::SampleLayout::RGB8);
    }

    #[test]
    fn fixture_pal8rle() {
        assert_fixture("pal8rle.bmp", zenpixels::SampleLayout::RGB8);
    }

    #[test]
    fn fixture_pal8os2() {
        assert_fixture("pal8os2.bmp", zenpixels::SampleLayout::RGB8);
    }

    #[test]
    fn fixture_pal8topdown() {
        assert_fixture("pal8topdown.bmp", zenpixels::SampleLayout::RGB8);
    }

    #[test]
    fn fixture_rgb16() {
        assert_fixture("rgb16.bmp", zenpixels::SampleLayout::RGB8); // 16-bit expands to RGB8
    }

    #[test]
    fn fixture_rgb16_565() {
        assert_fixture("rgb16-565.bmp", zenpixels::SampleLayout::RGB8);
    }

    #[test]
    fn fixture_rgb24() {
        assert_fixture("rgb24.bmp", zenpixels::SampleLayout::RGB8);
    }

    #[test]
    fn fixture_rgb32() {
        assert_fixture("rgb32.bmp", zenpixels::SampleLayout::RGBA8);
    }

    #[test]
    fn fixture_rgba32abf() {
        assert_fixture("rgba32abf.bmp", zenpixels::SampleLayout::RGBA8);
    }

    /// All fixtures must also work through auto-detection.
    #[test]
    fn fixtures_auto_detect() {
        for name in [
            "pal1.bmp",
            "pal4.bmp",
            "pal4rle.bmp",
            "pal8.bmp",
            "pal8rle.bmp",
            "pal8os2.bmp",
            "pal8topdown.bmp",
            "rgb16.bmp",
            "rgb16-565.bmp",
            "rgb24.bmp",
            "rgb32.bmp",
            "rgba32abf.bmp",
        ] {
            let data = fixture(name);
            let decoded = decode(&data, Unstoppable)
                .unwrap_or_else(|e| panic!("{name}: auto-detect decode failed: {e}"));
            assert!(decoded.width() > 0, "{name}: zero width via auto-detect");
        }
    }
}

// ── External files ───────────────────────────────────────────────────

#[cfg(feature = "pnm")]
#[test]
fn decode_external_ppm_if_available() {
    let path_buf = std::path::PathBuf::from(std::env::var("LIBWEBP_DIR").unwrap_or_else(|_| {
        let parent = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap();
        parent.join("libwebp").to_string_lossy().into_owned()
    }))
    .join("examples/test_ref.ppm");
    let path = path_buf.to_str().unwrap();
    if let Ok(data) = std::fs::read(path) {
        let decoded = decode(&data, Unstoppable).unwrap();
        assert!(decoded.width() > 0);
        let reencoded = zenbitmaps::encode_pnm(
            decoded.as_view(),
            &zenbitmaps::PnmEncoderConfig::new().with_variant(zenbitmaps::PnmVariant::BinaryPpm),
            Unstoppable,
        )
        .unwrap();
        let decoded2 = decode(&reencoded, Unstoppable).unwrap();
        assert_eq!(
            decoded.as_view().as_contiguous_bytes().unwrap(),
            decoded2.as_view().as_contiguous_bytes().unwrap()
        );
    }
}

#[cfg(feature = "bmp")]
#[test]
fn decode_external_bmp_if_available() {
    let path_buf = std::path::PathBuf::from(std::env::var("SALZWEG_DIR").unwrap_or_else(|_| {
        let parent = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap();
        parent.join("salzweg").to_string_lossy().into_owned()
    }))
    .join("test-assets/sunflower.bmp");
    let path = path_buf.to_str().unwrap();
    if let Ok(data) = std::fs::read(path) {
        let decoded = decode_bmp(&data, &BmpDecoderConfig::new(), Unstoppable).unwrap();
        assert!(decoded.width() > 0);
        let reencoded =
            encode_bmp(decoded.as_view(), &BmpEncoderConfig::new(), Unstoppable).unwrap();
        let decoded2 = decode_bmp(&reencoded, &BmpDecoderConfig::new(), Unstoppable).unwrap();
        assert_eq!(
            decoded.as_view().as_contiguous_bytes().unwrap(),
            decoded2.as_view().as_contiguous_bytes().unwrap()
        );
    }
}

// ── BMP conformance corpus tests (codec-corpus crate) ────────────────

#[cfg(all(feature = "bmp", not(target_arch = "wasm32")))]
mod bmp_corpus {
    use zenbitmaps::*;

    fn get_corpus(subdir: &str) -> Option<std::path::PathBuf> {
        let corpus = codec_corpus::Corpus::new().ok()?;
        corpus.get(&format!("bmp-conformance/{subdir}")).ok()
    }

    fn bmp_files(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
        let mut files: Vec<_> = std::fs::read_dir(dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e == "bmp"))
            .collect();
        files.sort();
        files
    }

    fn file_name(p: &std::path::Path) -> String {
        p.file_name().unwrap().to_string_lossy().into_owned()
    }

    // ── valid/ ───────────────────────────────────────────────────────

    /// All valid BMP files must decode under Standard (default).
    #[test]
    #[ignore]
    fn valid_standard() {
        let Some(dir) = get_corpus("valid") else {
            eprintln!("Skipping: bmp-conformance corpus not available");
            return;
        };
        let files = bmp_files(&dir);
        assert!(!files.is_empty(), "no BMP files found in valid/");

        let mut failures = Vec::new();
        for path in &files {
            let data = std::fs::read(path).unwrap();
            if let Err(e) = decode_bmp(&data, &BmpDecoderConfig::new(), Unstoppable) {
                failures.push(format!("{}: {e}", file_name(path)));
            }
        }
        assert!(
            failures.is_empty(),
            "valid/ files that failed Standard:\n  {}",
            failures.join("\n  ")
        );
        eprintln!("valid/: {}/{} pass Standard", files.len(), files.len());
    }

    /// All valid BMP files must also decode under Strict.
    #[test]
    #[ignore]
    fn valid_strict() {
        let Some(dir) = get_corpus("valid") else {
            eprintln!("Skipping: bmp-conformance corpus not available");
            return;
        };
        let files = bmp_files(&dir);

        let mut failures = Vec::new();
        for path in &files {
            let data = std::fs::read(path).unwrap();
            if let Err(e) = decode_bmp(
                &data,
                &BmpDecoderConfig::new().with_permissiveness(BmpPermissiveness::Strict),
                Unstoppable,
            ) {
                failures.push(format!("{}: {e}", file_name(path)));
            }
        }
        assert!(
            failures.is_empty(),
            "valid/ files that failed Strict:\n  {}",
            failures.join("\n  ")
        );
        eprintln!("valid/: {}/{} pass Strict", files.len(), files.len());
    }

    /// All valid BMP files must decode under Permissive.
    #[test]
    #[ignore]
    fn valid_permissive() {
        let Some(dir) = get_corpus("valid") else {
            eprintln!("Skipping: bmp-conformance corpus not available");
            return;
        };
        let files = bmp_files(&dir);

        let mut failures = Vec::new();
        for path in &files {
            let data = std::fs::read(path).unwrap();
            if let Err(e) = decode_bmp(
                &data,
                &BmpDecoderConfig::new().with_permissiveness(BmpPermissiveness::Permissive),
                Unstoppable,
            ) {
                failures.push(format!("{}: {e}", file_name(path)));
            }
        }
        assert!(
            failures.is_empty(),
            "valid/ files that failed Permissive:\n  {}",
            failures.join("\n  ")
        );
    }

    // ── non-conformant/ ──────────────────────────────────────────────

    /// Non-conformant files: document which pass/fail under Standard.
    /// Files that deviate from spec but are accepted by many decoders.
    ///
    /// Expected failures (unimplemented compression or structural issues):
    /// - rgb24jpeg.bmp, rgb24png.bmp: BI_JPEG/BI_PNG compression
    /// - rgb24rle24.bmp: non-standard RLE24 compression
    /// - hopper_rle8_row_overflow.bmp: RLE data overflows row boundary
    /// - pal8oversizepal.bmp: palette count (300) exceeds 8-bit max (256)
    #[test]
    #[ignore]
    fn non_conformant_standard() {
        let Some(dir) = get_corpus("non-conformant") else {
            eprintln!("Skipping: bmp-conformance corpus not available");
            return;
        };
        let files = bmp_files(&dir);
        assert!(!files.is_empty());

        // Files that are expected to fail Standard due to unimplemented
        // features or structural violations detected by the new checks.
        let expected_failures: &[&str] = &[
            "hopper_rle8_row_overflow.bmp",
            "pal8oversizepal.bmp",
            "rgb24jpeg.bmp",
            "rgb24png.bmp",
            "rgb24rle24.bmp",
        ];

        let mut unexpected_failures = Vec::new();
        let mut unexpected_passes = Vec::new();
        let mut pass = 0u32;
        let mut fail = 0u32;

        for path in &files {
            let data = std::fs::read(path).unwrap();
            let name = file_name(path);
            let expected_fail = expected_failures.contains(&name.as_str());

            match decode_bmp(&data, &BmpDecoderConfig::new(), Unstoppable) {
                Ok(_) => {
                    pass += 1;
                    if expected_fail {
                        unexpected_passes.push(name);
                    }
                }
                Err(e) => {
                    fail += 1;
                    if !expected_fail {
                        unexpected_failures.push(format!("{name}: {e}"));
                    }
                }
            }
        }

        eprintln!("non-conformant/: {pass} pass, {fail} fail under Standard");

        assert!(
            unexpected_failures.is_empty(),
            "non-conformant/ unexpected Standard failures:\n  {}",
            unexpected_failures.join("\n  ")
        );
        assert!(
            unexpected_passes.is_empty(),
            "non-conformant/ expected-fail files that unexpectedly passed:\n  {}",
            unexpected_passes.join("\n  ")
        );
    }

    /// Permissive should recover more non-conformant files.
    #[test]
    #[ignore]
    fn non_conformant_permissive() {
        let Some(dir) = get_corpus("non-conformant") else {
            eprintln!("Skipping: bmp-conformance corpus not available");
            return;
        };
        let files = bmp_files(&dir);

        // These have fundamental issues (zero bpp, unimplemented compression)
        // that even Permissive can't recover.
        let expected_permissive_failures: &[&str] = &[
            "rgb24jpeg.bmp", // bpp=0 in JPEG-compressed BMP
            "rgb24png.bmp",  // bpp=0 in PNG-compressed BMP
        ];

        let mut unexpected_failures = Vec::new();
        let mut pass = 0u32;
        let mut fail = 0u32;

        for path in &files {
            let data = std::fs::read(path).unwrap();
            let name = file_name(path);
            let expected_fail = expected_permissive_failures.contains(&name.as_str());

            match decode_bmp(
                &data,
                &BmpDecoderConfig::new().with_permissiveness(BmpPermissiveness::Permissive),
                Unstoppable,
            ) {
                Ok(_) => {
                    pass += 1;
                }
                Err(e) => {
                    fail += 1;
                    if !expected_fail {
                        unexpected_failures.push(format!("{name}: {e}"));
                    }
                }
            }
        }

        eprintln!("non-conformant/: {pass} pass, {fail} fail under Permissive");

        assert!(
            unexpected_failures.is_empty(),
            "non-conformant/ unexpected Permissive failures:\n  {}",
            unexpected_failures.join("\n  ")
        );
    }

    // ── invalid/ ─────────────────────────────────────────────────────

    /// Invalid files: Standard should reject most of them.
    /// Only non-critical metadata errors (DPI, file size) are accepted.
    #[test]
    #[ignore]
    fn invalid_standard() {
        let Some(dir) = get_corpus("invalid") else {
            eprintln!("Skipping: bmp-conformance corpus not available");
            return;
        };
        let files = bmp_files(&dir);
        assert!(!files.is_empty());

        // No invalid/ files should pass Standard — all remaining files
        // have errors that affect correct decoding or violate structural
        // requirements that Standard enforces.
        let acceptable_passes: &[&str] = &[];

        let mut unexpected_passes = Vec::new();
        let mut pass = 0u32;
        let mut fail = 0u32;

        for path in &files {
            let data = std::fs::read(path).unwrap();
            let name = file_name(path);

            match decode_bmp(&data, &BmpDecoderConfig::new(), Unstoppable) {
                Ok(_) => {
                    pass += 1;
                    if !acceptable_passes.contains(&name.as_str()) {
                        unexpected_passes.push(name);
                    }
                }
                Err(_) => {
                    fail += 1;
                }
            }
        }

        eprintln!("invalid/: {pass} pass, {fail} fail under Standard");

        assert!(
            unexpected_passes.is_empty(),
            "invalid/ files that unexpectedly passed Standard:\n  {}",
            unexpected_passes.join("\n  ")
        );
    }

    /// Strict should reject ALL invalid files.
    #[test]
    #[ignore]
    fn invalid_strict() {
        let Some(dir) = get_corpus("invalid") else {
            eprintln!("Skipping: bmp-conformance corpus not available");
            return;
        };
        let files = bmp_files(&dir);

        let mut unexpected_passes = Vec::new();

        for path in &files {
            let data = std::fs::read(path).unwrap();
            let name = file_name(path);

            if decode_bmp(
                &data,
                &BmpDecoderConfig::new().with_permissiveness(BmpPermissiveness::Strict),
                Unstoppable,
            )
            .is_ok()
            {
                unexpected_passes.push(name);
            }
        }

        assert!(
            unexpected_passes.is_empty(),
            "invalid/ files that passed Strict (should all fail):\n  {}",
            unexpected_passes.join("\n  ")
        );
        eprintln!(
            "invalid/: 0 pass, {} fail under Strict (all rejected)",
            files.len()
        );
    }

    /// No invalid file should cause a panic under any permissiveness level.
    /// Uses a 64MB memory limit to prevent OOM on pathological files.
    #[test]
    #[ignore]
    fn invalid_no_panics() {
        let Some(dir) = get_corpus("invalid") else {
            eprintln!("Skipping: bmp-conformance corpus not available");
            return;
        };
        let files = bmp_files(&dir);
        let limits = Limits {
            max_memory_bytes: Some(64 * 1024 * 1024),
            ..Default::default()
        };

        let mut panics = Vec::new();
        for path in &files {
            let data = std::fs::read(path).unwrap();
            let name = file_name(path);

            for level in [
                BmpPermissiveness::Strict,
                BmpPermissiveness::Standard,
                BmpPermissiveness::Permissive,
            ] {
                let data = data.clone();
                let limits = limits.clone();
                if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    let _ = decode_bmp(
                        &data,
                        &BmpDecoderConfig::new()
                            .with_permissiveness(level)
                            .with_limits(limits),
                        Unstoppable,
                    );
                }))
                .is_err()
                {
                    panics.push(format!("{name} ({level:?})"));
                }
            }
        }

        assert!(
            panics.is_empty(),
            "invalid/ files that panicked:\n  {}",
            panics.join("\n  ")
        );
    }
}
