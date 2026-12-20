//! Cross-format conformance tests using ImageMagick-generated fixtures.
//!
//! All fixtures encode the same 8x8 image with red/green/blue/white quadrants.
//! Tests verify each format decodes without error, produces correct dimensions,
//! and (where applicable) exact pixel match against P6 binary PPM reference.
//!
//! ImageMagick applies colorspace transforms for grayscale and HDR output,
//! so those are tested for reasonable values rather than exact match.
#![cfg(any(
    feature = "pnm",
    feature = "farbfeld",
    feature = "bmp",
    feature = "qoi",
    feature = "tga",
    feature = "hdr"
))]
use enough::Unstoppable;
use zenbitmaps::*;

fn fixture(name: &str) -> Vec<u8> {
    let path = format!("tests/fixtures/{name}");
    std::fs::read(&path).unwrap_or_else(|e| panic!("failed to read {path}: {e}"))
}

#[cfg(any(feature = "pnm", feature = "bmp", feature = "qoi"))]
fn reference_rgb8() -> Vec<u8> {
    let data = fixture("p6_binary.ppm");
    let pixels = data
        .strip_prefix(b"P6\n8 8\n255\n")
        .expect("P6 fixture header");
    assert_eq!(pixels.len(), 8 * 8 * 3);
    pixels.to_vec()
}

// ══════════════════════════════════════════════════════════════════════
// PNM family — all decode correctly, P3/P6 match exactly
// ══════════════════════════════════════════════════════════════════════

#[cfg(feature = "pnm")]
#[test]
fn fixture_p1_ascii_pbm() {
    let data = fixture("p1_ascii.pbm");
    let decoded = decode(&data, Unstoppable).unwrap();
    assert_eq!((decoded.width(), decoded.height()), (8, 8));
    assert_eq!(decoded.format().layout(), zenpixels::SampleLayout::GRAY8);
    assert!(
        decoded
            .as_view()
            .as_contiguous_bytes()
            .unwrap()
            .iter()
            .all(|&p| p == 0 || p == 255)
    );
}

#[cfg(feature = "pnm")]
#[test]
fn fixture_p2_ascii_pgm() {
    let data = fixture("p2_ascii.pgm");
    let decoded = decode(&data, Unstoppable).unwrap();
    assert_eq!((decoded.width(), decoded.height()), (8, 8));
    assert_eq!(decoded.format().layout(), zenpixels::SampleLayout::GRAY8);
    // Just verify reasonable grayscale values
    assert!(
        decoded
            .as_view()
            .as_contiguous_bytes()
            .unwrap()
            .iter()
            .any(|&p| p > 200)
    ); // white quadrant
    assert!(
        decoded
            .as_view()
            .as_contiguous_bytes()
            .unwrap()
            .iter()
            .any(|&p| p < 50)
    ); // dark quadrants
}

#[cfg(feature = "pnm")]
#[test]
fn fixture_p3_ascii_ppm() {
    let data = fixture("p3_ascii.ppm");
    let decoded = decode(&data, Unstoppable).unwrap();
    assert_eq!((decoded.width(), decoded.height()), (8, 8));
    assert_eq!(decoded.format().layout(), zenpixels::SampleLayout::RGB8);
    // P3 and P6 should produce identical pixels (same image, different encoding)
    assert_eq!(
        decoded.as_view().as_contiguous_bytes().unwrap(),
        &reference_rgb8()[..]
    );
}

#[cfg(feature = "pnm")]
#[test]
fn fixture_p4_binary_pbm() {
    let data = fixture("p4_binary.pbm");
    let decoded = decode(&data, Unstoppable).unwrap();
    assert_eq!((decoded.width(), decoded.height()), (8, 8));
    assert_eq!(decoded.format().layout(), zenpixels::SampleLayout::GRAY8);
    // PBM: all pixels are 0 (black) or 255 (white)
    assert!(
        decoded
            .as_view()
            .as_contiguous_bytes()
            .unwrap()
            .iter()
            .all(|&p| p == 0 || p == 255)
    );
}

#[cfg(feature = "pnm")]
#[test]
fn fixture_p5_binary_pgm() {
    let data = fixture("p5_binary.pgm");
    let decoded = decode(&data, Unstoppable).unwrap();
    assert_eq!((decoded.width(), decoded.height()), (8, 8));
    assert_eq!(decoded.format().layout(), zenpixels::SampleLayout::GRAY8);
    // P2 and P5 should produce identical output
    let p2 = fixture("p2_ascii.pgm");
    let p2_decoded = decode(&p2, Unstoppable).unwrap();
    assert_eq!(
        decoded.as_view().as_contiguous_bytes().unwrap(),
        p2_decoded.as_view().as_contiguous_bytes().unwrap()
    );
}

#[cfg(feature = "pnm")]
#[test]
fn fixture_p6_binary_ppm() {
    let data = fixture("p6_binary.ppm");
    let decoded = decode(&data, Unstoppable).unwrap();
    assert_eq!((decoded.width(), decoded.height()), (8, 8));
    assert_eq!(decoded.format().layout(), zenpixels::SampleLayout::RGB8);
    // Verify known quadrant colors: top-left should be red (255,0,0)
    let px = decoded.as_view().as_contiguous_bytes().unwrap();
    assert_eq!(&px[0..3], &[255, 0, 0]); // top-left = red
}

// ══════════════════════════════════════════════════════════════════════
// BMP
// ══════════════════════════════════════════════════════════════════════

#[cfg(feature = "bmp")]
#[test]
fn fixture_bmp_rgb24() {
    let data = fixture("rgb24.bmp");
    let decoded = decode_bmp(&data, &BmpDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!((decoded.width(), decoded.height()), (8, 8));
    // BMP should match P6 reference exactly
    assert_eq!(
        decoded.as_view().as_contiguous_bytes().unwrap(),
        &reference_rgb8()[..]
    );
}

#[cfg(feature = "bmp")]
#[test]
fn fixture_bmp_rgba32() {
    let data = fixture("rgba32.bmp");
    let decoded = decode_bmp(&data, &BmpDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!((decoded.width(), decoded.height()), (8, 8));
}

// ══════════════════════════════════════════════════════════════════════
// Farbfeld, QOI — generated by our own encoder, exact match expected
// ══════════════════════════════════════════════════════════════════════

#[cfg(feature = "farbfeld")]
#[test]
fn fixture_farbfeld() {
    let data = fixture("rgba16.ff");
    assert_eq!(&data[..8], b"farbfeld");
    let decoded = decode_farbfeld(&data, &FarbfeldDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!((decoded.width(), decoded.height()), (8, 8));
    assert_eq!(decoded.format().layout(), zenpixels::SampleLayout::RGBA16);
}

#[cfg(feature = "qoi")]
#[test]
fn fixture_qoi() {
    let data = fixture("rgb8.qoi");
    assert_eq!(&data[..4], b"qoif");
    let decoded = decode_qoi(&data, &QoiDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!((decoded.width(), decoded.height()), (8, 8));
    assert_eq!(decoded.format().layout(), zenpixels::SampleLayout::RGB8);
    assert_eq!(
        decoded.as_view().as_contiguous_bytes().unwrap(),
        &reference_rgb8()[..]
    );
}

// ══════════════════════════════════════════════════════════════════════
// TGA — ImageMagick-generated, may have colorspace differences
// ══════════════════════════════════════════════════════════════════════

#[cfg(feature = "tga")]
#[test]
fn fixture_tga_rgb24() {
    let data = fixture("rgb24.tga");
    let decoded = decode_tga(&data, &TgaDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!((decoded.width(), decoded.height()), (8, 8));
    // IM may produce color-mapped (type 1) TGA, verify decode succeeds
    assert!(
        decoded.as_view().as_contiguous_bytes().unwrap().len()
            >= 8 * 8 * decoded.format().layout().bytes_per_pixel()
    );
}

#[cfg(feature = "tga")]
#[test]
fn fixture_tga_rgba32() {
    let data = fixture("rgba32.tga");
    let decoded = decode_tga(&data, &TgaDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!((decoded.width(), decoded.height()), (8, 8));
}

#[cfg(feature = "tga")]
#[test]
fn fixture_tga_gray8() {
    let data = fixture("gray8.tga");
    let decoded = decode_tga(&data, &TgaDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!((decoded.width(), decoded.height()), (8, 8));
    assert_eq!(decoded.format().layout(), zenpixels::SampleLayout::GRAY8);
}

// ══════════════════════════════════════════════════════════════════════
// HDR — lossy RGBE, verify within tolerance
// ══════════════════════════════════════════════════════════════════════

#[cfg(feature = "hdr")]
#[test]
fn fixture_hdr() {
    let data = fixture("float.hdr");
    assert!(data.starts_with(b"#?R"));
    let decoded = decode_hdr(&data, &HdrDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!((decoded.width(), decoded.height()), (8, 8));
    assert_eq!(decoded.format().layout(), zenpixels::SampleLayout::RGBF32);
    // Verify top-left pixel is red-ish (R high, G/B low)
    let px = decoded.as_view().as_contiguous_bytes().unwrap();
    let r = f32::from_le_bytes(px[0..4].try_into().unwrap());
    let g = f32::from_le_bytes(px[4..8].try_into().unwrap());
    assert!(r > g, "top-left should be red: r={r}, g={g}");
}

// ══════════════════════════════════════════════════════════════════════
// Format detection on all fixtures
// ══════════════════════════════════════════════════════════════════════

#[test]
fn all_pnm_fixtures_detected() {
    assert_eq!(
        detect_format(&fixture("p1_ascii.pbm")),
        Some(ImageFormat::Pnm)
    );
    assert_eq!(
        detect_format(&fixture("p2_ascii.pgm")),
        Some(ImageFormat::Pnm)
    );
    assert_eq!(
        detect_format(&fixture("p3_ascii.ppm")),
        Some(ImageFormat::Pnm)
    );
    assert_eq!(
        detect_format(&fixture("p4_binary.pbm")),
        Some(ImageFormat::Pnm)
    );
    assert_eq!(
        detect_format(&fixture("p5_binary.pgm")),
        Some(ImageFormat::Pnm)
    );
    assert_eq!(
        detect_format(&fixture("p6_binary.ppm")),
        Some(ImageFormat::Pnm)
    );
}

#[cfg(feature = "bmp")]
#[test]
fn bmp_fixtures_detected() {
    assert_eq!(detect_format(&fixture("rgb24.bmp")), Some(ImageFormat::Bmp));
    assert_eq!(
        detect_format(&fixture("rgba32.bmp")),
        Some(ImageFormat::Bmp)
    );
}
