//! Full BMP image format decoder and basic encoder (internal).
//!
//! Use top-level [`crate::decode_bmp`], [`crate::encode_bmp`], etc.

pub(crate) mod array;
pub(crate) mod color;
pub use color::{BmpCalibration, BmpColorReference};
pub(crate) mod decode;
pub(crate) mod encode;
pub(crate) mod huffman;
pub(crate) mod rle24;
mod utils;
pub(crate) mod variants;

use crate::alloc_util::AllocPref;
use crate::decode::DecodeOutput;
use crate::error::BitmapError;
use crate::limits::Limits;
use crate::pixel::PixelLayout;
use alloc::vec::Vec;
pub use decode::BmpPermissiveness;
use enough::Stop;

/// Metadata extracted from a BMP file header.
///
/// Returned by [`crate::probe_bmp`]. Contains resolution and color table
/// information that is not part of the pixel decode output.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct BmpMetadata {
    /// Image width in pixels.
    pub width: u32,

    /// Image height in pixels.
    pub height: u32,

    /// Pixel layout of the decoded output.
    pub layout: PixelLayout,

    /// Color and sample layout of the decoded output. Supply the complete file
    /// to include an embedded profile that follows the pixels.
    pub pixel_format: zenpixels::PixelFormat,

    /// Horizontal resolution in DPI, derived from `biXPelsPerMeter`.
    ///
    /// `None` if the BMP header did not contain resolution info (OS/2 v1
    /// or the field was zero).
    pub dpi_x: Option<f32>,

    /// Vertical resolution in DPI, derived from `biYPelsPerMeter`.
    ///
    /// `None` if the BMP header did not contain resolution info.
    pub dpi_y: Option<f32>,

    /// Color table entries in BGRA order (up to 256).
    ///
    /// Only present for indexed-color BMPs (1, 2, 4, or 8 bits per pixel).
    /// Each entry is `[B, G, R, A]` where A is typically 0 or 255.
    pub color_table: Option<Vec<[u8; 4]>>,
}

/// Decode BMP data (output in RGB/RGBA byte order).
pub(crate) fn decode<'a>(
    data: &'a [u8],
    limits: Option<&Limits>,
    stop: &dyn Stop,
) -> crate::Result<DecodeOutput<'a>> {
    decode_with_permissiveness(data, limits, BmpPermissiveness::Standard, stop)
}

/// Decode BMP data with a specific permissiveness level.
///
/// Allocations use each site's default fallibility; for the zencodec path that
/// honors [`AllocPreference`](zencodec::AllocPreference), call
/// [`decode_with_permissiveness_and_alloc_pref`].
pub(crate) fn decode_with_permissiveness<'a>(
    data: &'a [u8],
    limits: Option<&Limits>,
    permissiveness: BmpPermissiveness,
    stop: &dyn Stop,
) -> crate::Result<DecodeOutput<'a>> {
    decode_with_permissiveness_and_alloc_pref(
        data,
        limits,
        permissiveness,
        AllocPref::CodecDefault,
        stop,
    )
}

/// Decode BMP data with a specific permissiveness level, honoring an explicit
/// [`AllocPref`] at the output-buffer (and RLE-output) allocations.
pub(crate) fn decode_with_permissiveness_and_alloc_pref<'a>(
    data: &'a [u8],
    limits: Option<&Limits>,
    permissiveness: BmpPermissiveness,
    alloc_pref: AllocPref,
    stop: &dyn Stop,
) -> crate::Result<DecodeOutput<'a>> {
    Ok(decode_with_header_and_alloc_pref(data, limits, permissiveness, alloc_pref, stop)?.0)
}

/// Decode BMP data along with the parsed header metadata.
pub(crate) fn decode_with_header_and_alloc_pref<'a>(
    data: &'a [u8],
    limits: Option<&Limits>,
    permissiveness: BmpPermissiveness,
    alloc_pref: AllocPref,
    stop: &dyn Stop,
) -> crate::Result<(DecodeOutput<'a>, decode::BmpHeader)> {
    // Resolve the pixel-count ceiling up front and parse the header *with* it,
    // so an over-cap header is rejected with a `LimitExceeded("pixel count …")`
    // resource error before the header parser's byte-availability heuristic can
    // mask it as `InvalidData`.
    let max_pixels = effective_max_pixels(limits);
    let header = decode::parse_bmp_header_with_stop(data, max_pixels, stop)?;
    check_limits(
        limits,
        &header,
        header
            .color
            .profile(data, header.layout)
            .map_or(0, <[u8]>::len),
    )?;
    stop.check()
        .map_err(|r| whereat::at!(BitmapError::from(r)))?;
    let (pixels, header) =
        decode::decode_bmp_pixels_with_header(data, permissiveness, max_pixels, alloc_pref, stop)?;
    Ok((
        DecodeOutput::owned(pixels, header.width, header.height, header.layout)
            .with_pixel_format(header.color.format(data, header.layout, header.has_alpha)),
        header,
    ))
}

/// Decode BMP data in native byte order (BGR/BGRA — no channel swizzle).
pub(crate) fn decode_native<'a>(
    data: &'a [u8],
    limits: Option<&Limits>,
    stop: &dyn Stop,
) -> crate::Result<DecodeOutput<'a>> {
    let max_pixels = effective_max_pixels(limits);
    let header = decode::parse_bmp_header_with_stop(data, max_pixels, stop)?;
    check_limits(
        limits,
        &header,
        header
            .color
            .profile(data, header.layout)
            .map_or(0, <[u8]>::len),
    )?;
    stop.check()
        .map_err(|r| whereat::at!(BitmapError::from(r)))?;
    let (pixels, header) = decode::decode_bmp_pixels_native(
        data,
        BmpPermissiveness::Standard,
        max_pixels,
        AllocPref::CodecDefault,
        stop,
    )?;
    Ok(
        DecodeOutput::owned(pixels, header.width, header.height, header.layout)
            .with_pixel_format(header.color.format(data, header.layout, header.has_alpha)),
    )
}

/// Resolve the effective pixel-count ceiling from the caller's [`Limits`].
///
/// Returns the explicit `max_pixels` when set (`Some(u64::MAX)` opts out), or
/// [`crate::limits::DEFAULT_MAX_PIXELS`] when no limit was supplied — matching
/// the default applied by [`crate::limits::check_dimensions`].
fn effective_max_pixels(limits: Option<&Limits>) -> u64 {
    limits
        .and_then(|l| l.max_pixels)
        .unwrap_or(crate::limits::DEFAULT_MAX_PIXELS)
}

pub(crate) fn check_limits(
    limits: Option<&Limits>,
    header: &decode::BmpHeader,
    profile_bytes: usize,
) -> crate::Result<()> {
    let (width, height) = (header.width, header.height);
    crate::limits::check_dimensions(width, height, limits)?;
    let out_bytes = (width as usize)
        .checked_mul(height as usize)
        .and_then(|px| px.checked_mul(header.layout.bytes_per_pixel()))
        .and_then(|bytes| bytes.checked_add(profile_bytes))
        .and_then(|bytes| bytes.checked_add(header.decode_workspace))
        .ok_or_else(|| {
            whereat::at!(BitmapError::OutOfMemory(
                "output size overflows usize".into()
            ))
        })?;
    crate::limits::check_output_size(out_bytes, limits)?;
    Ok(())
}

/// Probe BMP metadata without decoding pixels.
pub(crate) fn probe(data: &[u8]) -> crate::Result<BmpMetadata> {
    // Metadata probe reads dimensions only; it must not reject on the
    // pixel-count cap, so opt out with `u64::MAX`.
    let header = decode::parse_bmp_header(data, u64::MAX)?;

    /// Convert pixels-per-meter to DPI. Returns None if the value is 0.
    fn pels_to_dpi(pels: u32) -> Option<f32> {
        if pels == 0 {
            None
        } else {
            Some(pels as f32 * 0.0254)
        }
    }

    Ok(BmpMetadata {
        width: header.width,
        height: header.height,
        layout: header.layout,
        pixel_format: header.color.format(data, header.layout, header.has_alpha),
        dpi_x: pels_to_dpi(header.x_pels_per_meter),
        dpi_y: pels_to_dpi(header.y_pels_per_meter),
        color_table: header.color_table,
    })
}

/// Encode to BMP.
pub(crate) fn encode(
    pixels: &[u8],
    width: u32,
    height: u32,
    layout: PixelLayout,
    alpha: bool,
    stop: &dyn Stop,
) -> crate::Result<Vec<u8>> {
    encode::encode_bmp(pixels, width, height, layout, alpha, None, stop)
}

#[cfg(test)]
mod tests {
    use super::*;
    use enough::Unstoppable;

    /// Helper: build a minimal 24-bit 1x1 BMP with given resolution fields.
    fn make_bmp_with_resolution(x_pels: u32, y_pels: u32) -> Vec<u8> {
        let mut buf = Vec::new();
        // ── File header (14 bytes) ──
        buf.extend_from_slice(b"BM");
        // File size: 14 (file header) + 40 (DIB header) + 4 (padded row) = 58
        buf.extend_from_slice(&58u32.to_le_bytes());
        buf.extend_from_slice(&[0u8; 4]); // reserved
        buf.extend_from_slice(&54u32.to_le_bytes()); // data offset

        // ── DIB header (BITMAPINFOHEADER, 40 bytes) ──
        buf.extend_from_slice(&40u32.to_le_bytes()); // header size
        buf.extend_from_slice(&1i32.to_le_bytes()); // width
        buf.extend_from_slice(&1i32.to_le_bytes()); // height (positive = bottom-up)
        buf.extend_from_slice(&1u16.to_le_bytes()); // planes
        buf.extend_from_slice(&24u16.to_le_bytes()); // bits per pixel
        buf.extend_from_slice(&0u32.to_le_bytes()); // compression (RGB)
        buf.extend_from_slice(&4u32.to_le_bytes()); // image data size (1 pixel + 1 pad = 4)
        buf.extend_from_slice(&x_pels.to_le_bytes()); // X pixels per meter
        buf.extend_from_slice(&y_pels.to_le_bytes()); // Y pixels per meter
        buf.extend_from_slice(&0u32.to_le_bytes()); // colors used
        buf.extend_from_slice(&0u32.to_le_bytes()); // important colors

        // ── Pixel data: 1 BGR pixel + 1 byte padding ──
        buf.extend_from_slice(&[0xFF, 0x00, 0x00, 0x00]); // blue pixel + pad

        buf
    }

    /// Helper: build a minimal 8-bit indexed 2x1 BMP with a 4-color palette.
    fn make_indexed_bmp() -> Vec<u8> {
        let mut buf = Vec::new();
        let palette_bytes = 4 * 4; // 4 colors, 4 bytes each
        let row_stride = 4; // 2 pixels padded to 4-byte boundary
        let pixel_data_size = row_stride; // 1 row
        let data_offset = 14 + 40 + palette_bytes;
        let file_size = data_offset + pixel_data_size;

        // ── File header (14 bytes) ──
        buf.extend_from_slice(b"BM");
        buf.extend_from_slice(&(file_size as u32).to_le_bytes());
        buf.extend_from_slice(&[0u8; 4]); // reserved
        buf.extend_from_slice(&(data_offset as u32).to_le_bytes());

        // ── DIB header (BITMAPINFOHEADER, 40 bytes) ──
        buf.extend_from_slice(&40u32.to_le_bytes()); // header size
        buf.extend_from_slice(&2i32.to_le_bytes()); // width
        buf.extend_from_slice(&1i32.to_le_bytes()); // height
        buf.extend_from_slice(&1u16.to_le_bytes()); // planes
        buf.extend_from_slice(&8u16.to_le_bytes()); // bits per pixel
        buf.extend_from_slice(&0u32.to_le_bytes()); // compression (RGB)
        buf.extend_from_slice(&(pixel_data_size as u32).to_le_bytes());
        buf.extend_from_slice(&2835u32.to_le_bytes()); // X pixels per meter (~72 DPI)
        buf.extend_from_slice(&2835u32.to_le_bytes()); // Y pixels per meter
        buf.extend_from_slice(&4u32.to_le_bytes()); // colors used
        buf.extend_from_slice(&0u32.to_le_bytes()); // important colors

        // ── Color table (4 entries, BGRA) ──
        buf.extend_from_slice(&[0xFF, 0x00, 0x00, 0x00]); // entry 0: blue
        buf.extend_from_slice(&[0x00, 0xFF, 0x00, 0x00]); // entry 1: green
        buf.extend_from_slice(&[0x00, 0x00, 0xFF, 0x00]); // entry 2: red
        buf.extend_from_slice(&[0xFF, 0xFF, 0xFF, 0x00]); // entry 3: white

        // ── Pixel data: 2 index bytes + 2 padding ──
        buf.extend_from_slice(&[0x00, 0x02, 0x00, 0x00]); // pixel 0=blue, pixel 1=red

        buf
    }

    #[test]
    fn probe_dpi_72() {
        // 2835 pels/meter = 72.009 DPI
        let bmp = make_bmp_with_resolution(2835, 2835);
        let meta = probe(&bmp).unwrap();
        let dpi_x = meta.dpi_x.unwrap();
        let dpi_y = meta.dpi_y.unwrap();
        assert!((dpi_x - 72.0).abs() < 0.1, "expected ~72 DPI, got {dpi_x}");
        assert!((dpi_y - 72.0).abs() < 0.1, "expected ~72 DPI, got {dpi_y}");
        assert_eq!(meta.width, 1);
        assert_eq!(meta.height, 1);
        assert!(meta.color_table.is_none()); // 24-bit, no palette
    }

    #[test]
    fn probe_dpi_300() {
        // 11811 pels/meter ~= 300 DPI
        let bmp = make_bmp_with_resolution(11811, 11811);
        let meta = probe(&bmp).unwrap();
        let dpi_x = meta.dpi_x.unwrap();
        let dpi_y = meta.dpi_y.unwrap();
        assert!(
            (dpi_x - 300.0).abs() < 0.1,
            "expected ~300 DPI, got {dpi_x}"
        );
        assert!(
            (dpi_y - 300.0).abs() < 0.1,
            "expected ~300 DPI, got {dpi_y}"
        );
    }

    #[test]
    fn probe_dpi_zero() {
        let bmp = make_bmp_with_resolution(0, 0);
        let meta = probe(&bmp).unwrap();
        assert_eq!(meta.dpi_x, None);
        assert_eq!(meta.dpi_y, None);
    }

    #[test]
    fn probe_dpi_asymmetric() {
        // 3937 pels/meter ~= 100 DPI, 7874 pels/meter ~= 200 DPI
        let bmp = make_bmp_with_resolution(3937, 7874);
        let meta = probe(&bmp).unwrap();
        let dpi_x = meta.dpi_x.unwrap();
        let dpi_y = meta.dpi_y.unwrap();
        assert!(
            (dpi_x - 100.0).abs() < 0.1,
            "expected ~100 DPI, got {dpi_x}"
        );
        assert!(
            (dpi_y - 200.0).abs() < 0.1,
            "expected ~200 DPI, got {dpi_y}"
        );
    }

    #[test]
    fn probe_color_table() {
        let bmp = make_indexed_bmp();
        let meta = probe(&bmp).unwrap();

        let table = meta.color_table.as_ref().expect("expected color table");
        assert_eq!(table.len(), 4);
        // Entries are BGRA. The BMP decoder forces alpha to 255 for palette entries.
        assert_eq!(table[0], [0xFF, 0x00, 0x00, 0xFF]); // blue
        assert_eq!(table[1], [0x00, 0xFF, 0x00, 0xFF]); // green
        assert_eq!(table[2], [0x00, 0x00, 0xFF, 0xFF]); // red
        assert_eq!(table[3], [0xFF, 0xFF, 0xFF, 0xFF]); // white
    }

    #[test]
    fn probe_no_color_table_for_24bit() {
        let bmp = make_bmp_with_resolution(2835, 2835);
        let meta = probe(&bmp).unwrap();
        assert!(meta.color_table.is_none());
    }

    #[test]
    fn roundtrip_encode_preserves_dpi() {
        // Encode a 1x1 BMP and verify the DPI in the output.
        // The encoder hardcodes 2835 (72 DPI).
        let pixels = [0xFF, 0x00, 0x00]; // one RGB pixel
        let encoded = encode(&pixels, 1, 1, PixelLayout::Rgb8, false, &Unstoppable).unwrap();
        let meta = probe(&encoded).unwrap();
        let dpi_x = meta.dpi_x.unwrap();
        assert!(
            (dpi_x - 72.0).abs() < 0.1,
            "expected ~72 DPI in encoder output, got {dpi_x}"
        );
    }

    #[test]
    fn strict_size_check_overflow_rejected_without_panic() {
        fn make_strict_overflow_bmp(width: u32, height: i32, bpp: u16, image_size: u32) -> Vec<u8> {
            let mut buf = Vec::with_capacity(54);
            buf.extend_from_slice(b"BM");
            buf.extend_from_slice(&54u32.to_le_bytes()); // file size matches actual len
            buf.extend_from_slice(&[0u8; 4]); // reserved
            buf.extend_from_slice(&54u32.to_le_bytes()); // data offset
            buf.extend_from_slice(&40u32.to_le_bytes()); // BITMAPINFOHEADER
            buf.extend_from_slice(&width.to_le_bytes());
            buf.extend_from_slice(&height.to_le_bytes());
            buf.extend_from_slice(&1u16.to_le_bytes()); // planes
            buf.extend_from_slice(&bpp.to_le_bytes());
            buf.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB
            buf.extend_from_slice(&image_size.to_le_bytes());
            buf.extend_from_slice(&0u32.to_le_bytes()); // x_pels_per_meter
            buf.extend_from_slice(&0u32.to_le_bytes()); // y_pels_per_meter
            buf.extend_from_slice(&0u32.to_le_bytes()); // colors_used
            buf.extend_from_slice(&0u32.to_le_bytes()); // important_colors
            assert_eq!(buf.len(), 54);
            buf
        }

        // Regression for #27: width = 0x7C0020, large height, bpp = 1 in Strict mode
        // overflows 32-bit usize multiplication if unchecked.
        for height in [0x7FFF_FFFFi32, i32::MIN] {
            let bmp = make_strict_overflow_bmp(0x7C0020, height, 1, 1);
            // Public decode path must reject cleanly (never panic).
            assert!(
                decode_with_permissiveness(&bmp, None, BmpPermissiveness::Strict, &Unstoppable)
                    .is_err()
            );
            // Direct Strict header decode (e.g. inventory trace / opt-out max_pixels)
            // reaches the Strict size check and must return InvalidHeader without panicking.
            let err = decode::decode_bmp_pixels_with_header(
                &bmp,
                BmpPermissiveness::Strict,
                u64::MAX,
                AllocPref::CodecDefault,
                &Unstoppable,
            )
            .unwrap_err();
            assert!(
                matches!(err.error(), BitmapError::InvalidHeader(_)),
                "expected InvalidHeader for height {height}, got {err:?}"
            );
        }

        // Also overflow 64-bit u64 multiplication (row_bytes * abs_height).
        let bmp64 = make_strict_overflow_bmp(u32::MAX, i32::MAX, 32, 1);
        assert!(
            decode_with_permissiveness(&bmp64, None, BmpPermissiveness::Strict, &Unstoppable)
                .is_err()
        );
        let err64 = decode::decode_bmp_pixels_with_header(
            &bmp64,
            BmpPermissiveness::Strict,
            u64::MAX,
            AllocPref::CodecDefault,
            &Unstoppable,
        )
        .unwrap_err();
        assert!(
            matches!(err64.error(), BitmapError::InvalidHeader(_)),
            "expected InvalidHeader for u64 overflow, got {err64:?}"
        );
    }

    #[test]
    fn os2_short_palette_uses_declared_offset() {
        // Regression for #25: OS/2 12-byte header, 8 bpp, 4x1, bfOffBits = 38 (4-entry palette).
        let mut bmp = Vec::new();
        bmp.extend_from_slice(b"BM");
        bmp.extend_from_slice(&0u32.to_le_bytes()); // file size
        bmp.extend_from_slice(&[0u8; 4]); // reserved
        bmp.extend_from_slice(&38u32.to_le_bytes()); // bfOffBits = 14 + 12 + 4*3

        // OS/2 BITMAPCOREHEADER (12 bytes)
        bmp.extend_from_slice(&12u32.to_le_bytes());
        bmp.extend_from_slice(&4u16.to_le_bytes()); // width
        bmp.extend_from_slice(&1u16.to_le_bytes()); // height
        bmp.extend_from_slice(&1u16.to_le_bytes()); // planes
        bmp.extend_from_slice(&8u16.to_le_bytes()); // bpp

        // 4-entry 3-byte BGR palette at bytes 26..38
        bmp.extend_from_slice(&[
            255, 0, 0, // 0: blue
            0, 255, 0, // 1: green
            0, 0, 255, // 2: red
            255, 255, 255, // 3: white
        ]);
        // Pixel indices at bytes 38..42, followed by padding up to 900 bytes
        bmp.extend_from_slice(&[0, 1, 2, 3]);
        bmp.resize(900, 0x11);
        bmp[794..798].copy_from_slice(&[3, 3, 3, 3]);

        let meta = probe(&bmp).unwrap();
        let table = meta.color_table.as_ref().expect("expected color table");
        assert_eq!(table.len(), 4);

        let decoded = decode(&bmp, None, &Unstoppable).unwrap();
        assert_eq!(decoded.width, 4);
        assert_eq!(decoded.height, 1);
        assert_eq!(decoded.layout, PixelLayout::Rgb8);
        assert_eq!(
            decoded.pixels(),
            &[
                0, 0, 255, // blue
                0, 255, 0, // green
                255, 0, 0, // red
                255, 255, 255, // white
            ]
        );

        // An index >= 4 is out of range for the 4-entry palette under Standard mode.
        let mut bad = bmp.clone();
        bad[38] = 4;
        assert!(decode(&bad, None, &Unstoppable).is_err());
    }
}
