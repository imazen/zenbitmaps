//! Radiance HDR (.hdr / RGBE) decoder.

use alloc::vec::Vec;
use enough::Stop;
use whereat::at;

use crate::alloc_util::{self, AllocPref};
use crate::error::{BitmapError, UnsupportedKind};

/// Parse a Radiance HDR header, returning (width, height, data_offset).
///
/// Validates the magic (`#?RADIANCE` or `#?RGBE`), skips key=value lines,
/// and parses the resolution line (`-Y <height> +X <width>`).
pub(crate) struct HdrHeader {
    pub width: u32,
    pub height: u32,
    pub offset: usize,
    pub exposure: f64,
}

pub(crate) fn parse_header(data: &[u8]) -> crate::Result<HdrHeader> {
    if !data.starts_with(b"#?RADIANCE") && !data.starts_with(b"#?RGBE") {
        return Err(at!(BitmapError::UnrecognizedFormat));
    }

    let mut pos = memchr_newline(data).ok_or_else(|| {
        at!(BitmapError::InvalidHeader(
            "HDR header: no newline found".into()
        ))
    })? + 1;
    let mut format_seen = false;
    let mut exposure = 1.0_f64;
    loop {
        let nl = memchr_newline(&data[pos..]).ok_or_else(|| {
            at!(BitmapError::InvalidHeader(
                "HDR header: missing empty line separator".into()
            ))
        })?;
        let line = &data[pos..pos + nl];
        pos += nl + 1;
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        if line.is_empty() {
            break;
        }
        if let Some(value) = line.strip_prefix(b"FORMAT=") {
            if core::mem::replace(&mut format_seen, true) {
                return Err(at!(BitmapError::InvalidHeader(
                    "duplicate HDR FORMAT".into()
                )));
            }
            if value.trim_ascii() != b"32-bit_rle_rgbe" {
                return Err(at!(BitmapError::UnsupportedVariant(
                    UnsupportedKind::Feature,
                    "HDR format must be RGBE".into()
                )));
            }
        } else if let Some(value) = line.strip_prefix(b"EXPOSURE=") {
            let value = core::str::from_utf8(value)
                .ok()
                .and_then(|text| text.trim().parse::<f64>().ok())
                .filter(|value| *value > 0.0 && value.is_finite());
            exposure *= value
                .ok_or_else(|| at!(BitmapError::InvalidHeader("invalid HDR EXPOSURE".into())))?;
            if exposure <= 0.0 || !exposure.is_finite() {
                return Err(at!(BitmapError::InvalidHeader(
                    "cumulative HDR EXPOSURE out of range".into()
                )));
            }
        } else if let Some(value) = line.strip_prefix(b"PRIMARIES=") {
            if !core::str::from_utf8(value).ok().is_some_and(|text| {
                let mut fields = text.split_ascii_whitespace().map(|v| v.parse::<f32>().ok());
                let srgb = [0.64, 0.33, 0.30, 0.60, 0.15, 0.06];
                fields.by_ref().take(6).eq(srgb.map(Some))
                    && matches!(fields.next(), Some(Some(0.3127 | 0.313)))
                    && fields.eq([Some(0.3290)])
            }) {
                return Err(at!(BitmapError::UnsupportedVariant(
                    UnsupportedKind::Feature,
                    "HDR PRIMARIES must describe BT.709 with D65 white".into()
                )));
            }
        } else if let Some(value) = line.strip_prefix(b"COLORCORR=")
            && !core::str::from_utf8(value).ok().is_some_and(|text| {
                text.split_ascii_whitespace()
                    .map(|v| v.parse::<f32>().ok())
                    .eq([Some(1.0); 3])
            })
        {
            return Err(at!(BitmapError::UnsupportedVariant(
                UnsupportedKind::Feature,
                "non-unit HDR COLORCORR is unsupported".into()
            )));
        }
    }

    // Now parse the resolution line: `-Y <height> +X <width>\n`
    let remaining = &data[pos..];
    let nl = memchr_newline(remaining).ok_or_else(|| {
        at!(BitmapError::InvalidHeader(
            "HDR: missing resolution line".into()
        ))
    })?;
    let res_line = core::str::from_utf8(&remaining[..nl]).map_err(|_| {
        at!(BitmapError::InvalidHeader(
            "HDR: resolution line not UTF-8".into()
        ))
    })?;
    let res_offset = pos + nl + 1; // byte after the resolution line's \n

    let (width, height) = parse_resolution(res_line)?;

    if width == 0 || height == 0 {
        return Err(at!(BitmapError::InvalidHeader(
            "HDR: width or height is zero".into(),
        )));
    }

    Ok(HdrHeader {
        width,
        height,
        offset: res_offset,
        exposure,
    })
}

/// Parse a resolution string like `-Y 600 +X 800`.
fn parse_resolution(s: &str) -> crate::Result<(u32, u32)> {
    let parts: Vec<&str> = s.split_whitespace().collect();
    if parts.len() != 4 {
        return Err(at!(BitmapError::InvalidHeader(alloc::format!(
            "HDR: expected 4 tokens in resolution line, got {}: '{s}'",
            parts.len()
        ))));
    }
    // Standard orientation: -Y height +X width
    if parts[0] == "-Y" && parts[2] == "+X" {
        let height: u32 = parts[1].parse().map_err(|_| {
            at!(BitmapError::InvalidHeader(alloc::format!(
                "HDR: invalid height '{}'",
                parts[1]
            )))
        })?;
        let width: u32 = parts[3].parse().map_err(|_| {
            at!(BitmapError::InvalidHeader(alloc::format!(
                "HDR: invalid width '{}'",
                parts[3]
            )))
        })?;
        Ok((width, height))
    } else {
        Err(at!(BitmapError::UnsupportedVariant(
            UnsupportedKind::Feature,
            alloc::format!("HDR: unsupported orientation '{} {}'", parts[0], parts[2])
        )))
    }
}

/// Decode RGBE pixel data to f32 RGB bytes.
///
/// Returns a `Vec<u8>` containing `width * height * 12` bytes (3 f32 per pixel).
pub(crate) fn decode_pixels(
    data: &[u8],
    header: &HdrHeader,
    alloc_pref: AllocPref,
    stop: &dyn Stop,
) -> crate::Result<Vec<u8>> {
    let HdrHeader {
        width,
        height,
        offset,
        exposure,
    } = *header;
    let w = width as usize;
    let h = height as usize;
    let out_bytes = w
        .checked_mul(h)
        .and_then(|px| px.checked_mul(12)) // 3 channels × 4 bytes per f32
        .ok_or_else(|| at!(BitmapError::DimensionsTooLarge { width, height }))?;

    // Output buffer sized from the (untrusted) header dimensions → default
    // fallible; the scanline buffer is bounded by the row width → default
    // infallible.
    let mut out = alloc_util::alloc_zeroed(alloc_pref, true, out_bytes)?;
    let mut out_pos = 0;
    let mut pos = offset;

    // Scanline buffer for new-style RLE (4 channels × width)
    let mut scanline_buf = alloc_util::alloc_zeroed(alloc_pref, false, w * 4)?;

    for row in 0..h {
        if row % 16 == 0 {
            stop.check().map_err(|r| at!(BitmapError::from(r)))?;
        }
        let row_out = &mut out[out_pos..out_pos + w * 12];
        pos = decode_scanline(data, pos, w, &mut scanline_buf, row_out, exposure)?;
        out_pos += w * 12;
    }

    Ok(out)
}

/// Decode one scanline starting at `data[pos]` into `row_out` (`w * 12`
/// bytes of f32 RGB), returning the position after it. New-style RLE
/// scanlines are decoded through `scanline_buf` (`w * 4` bytes).
///
/// The worst case is [`worst_scanline_bytes`]`(w)` input bytes.
pub(crate) fn decode_scanline(
    data: &[u8],
    pos: usize,
    w: usize,
    scanline_buf: &mut [u8],
    row_out: &mut [u8],
    exposure: f64,
) -> crate::Result<usize> {
    let pos = decode_scanline_samples(data, pos, w, scanline_buf, row_out)?;
    if exposure != 1.0 {
        for bytes in row_out.as_chunks_mut::<4>().0 {
            let value = (f64::from(f32::from_ne_bytes(*bytes)) / exposure) as f32;
            if !value.is_finite() {
                return Err(at!(BitmapError::InvalidData(
                    "HDR sample exceeds f32 after exposure correction".into()
                )));
            }
            *bytes = value.to_ne_bytes();
        }
    }
    Ok(pos)
}

fn decode_scanline_samples(
    data: &[u8],
    mut pos: usize,
    w: usize,
    scanline_buf: &mut [u8],
    row_out: &mut [u8],
) -> crate::Result<usize> {
    if pos + 4 > data.len() {
        return Err(at!(BitmapError::UnexpectedEof));
    }

    // Check for new-style RLE marker
    if (8..=0x7FFF).contains(&w) && data[pos] == 2 && data[pos + 1] == 2 && data[pos + 2] < 128 {
        // New-style RLE scanline
        let encoded_width = ((data[pos + 2] as usize) << 8) | (data[pos + 3] as usize);
        if encoded_width != w {
            return Err(at!(BitmapError::InvalidData(alloc::format!(
                "HDR RLE: scanline width mismatch (expected {w}, got {encoded_width})"
            ))));
        }
        pos += 4;

        // Decode 4 channel runs (R, G, B, E)
        for ch in 0..4 {
            let mut col = 0;
            while col < w {
                if pos >= data.len() {
                    return Err(at!(BitmapError::UnexpectedEof));
                }
                let code = data[pos];
                pos += 1;

                if code > 128 {
                    // Run: (code - 128) copies of next byte
                    let count = (code - 128) as usize;
                    if col + count > w {
                        return Err(at!(BitmapError::InvalidData(
                            "HDR RLE: run overflows scanline".into(),
                        )));
                    }
                    if pos >= data.len() {
                        return Err(at!(BitmapError::UnexpectedEof));
                    }
                    let val = data[pos];
                    pos += 1;
                    for i in 0..count {
                        scanline_buf[(col + i) * 4 + ch] = val;
                    }
                    col += count;
                } else {
                    // Literal: `code` distinct values
                    let count = code as usize;
                    if count == 0 {
                        return Err(at!(BitmapError::InvalidData(
                            "HDR RLE: zero-length literal run".into(),
                        )));
                    }
                    if col + count > w {
                        return Err(at!(BitmapError::InvalidData(
                            "HDR RLE: literal overflows scanline".into(),
                        )));
                    }
                    if pos + count > data.len() {
                        return Err(at!(BitmapError::UnexpectedEof));
                    }
                    for i in 0..count {
                        scanline_buf[(col + i) * 4 + ch] = data[pos + i];
                    }
                    pos += count;
                    col += count;
                }
            }
        }

        // Convert RGBE to f32 and write directly into output
        rgbe_deinterleaved_to_f32(&scanline_buf[..w * 4], w, row_out);
    } else {
        // Uncompressed: read flat RGBE quads
        let needed = w * 4;
        if pos + needed > data.len() {
            return Err(at!(BitmapError::UnexpectedEof));
        }
        rgbe_scanline_to_f32(&data[pos..pos + needed], row_out);
        pos += needed;
    }
    Ok(pos)
}

#[cfg(feature = "zencodec")]
/// The most input bytes one scanline of width `w` can take: a new-style RLE
/// marker plus four channels of single-pixel runs (2 bytes per pixel each),
/// which exceeds a flat RGBE scanline (`4 * w`).
pub(crate) fn worst_scanline_bytes(w: usize) -> usize {
    w.saturating_mul(8)
        .saturating_add(4)
        .max(w.saturating_mul(4))
}

/// Convert RGBE (4 bytes) to 3×f32 linear RGB.
///
/// Uses bit manipulation to compute `2^(e - 136)` without libm or unsafe.
pub(crate) fn rgbe_to_f32(r: u8, g: u8, b: u8, e: u8) -> (f32, f32, f32) {
    if e == 0 {
        return (0.0, 0.0, 0.0);
    }
    // ldexp(1.0, e - 128 - 8) = 2^(e - 136)
    // Construct the float via bit manipulation of the IEEE 754 exponent field.
    let exp_bits = ((e as u32).wrapping_add(127).wrapping_sub(136)) << 23;
    let scale = f32::from_bits(exp_bits);
    (
        (r as f32 + 0.5) * scale,
        (g as f32 + 0.5) * scale,
        (b as f32 + 0.5) * scale,
    )
}

/// Batch convert RGBE scanline to f32 RGB, writing directly into output buffer.
///
/// `rgbe` is interleaved [R,G,B,E, R,G,B,E, ...] data (4 bytes per pixel).
/// `out` must be exactly `pixel_count * 12` bytes. Writes 3×f32 per pixel.
#[inline]
pub(crate) fn rgbe_scanline_to_f32(rgbe: &[u8], out: &mut [u8]) {
    debug_assert_eq!(rgbe.len() % 4, 0);
    let pixel_count = rgbe.len() / 4;
    debug_assert_eq!(out.len(), pixel_count * 12);

    let mut out_pos = 0;
    for px in rgbe.as_chunks::<4>().0.iter() {
        let (rf, gf, bf) = rgbe_to_f32(px[0], px[1], px[2], px[3]);
        out[out_pos..out_pos + 4].copy_from_slice(&rf.to_ne_bytes());
        out[out_pos + 4..out_pos + 8].copy_from_slice(&gf.to_ne_bytes());
        out[out_pos + 8..out_pos + 12].copy_from_slice(&bf.to_ne_bytes());
        out_pos += 12;
    }
}

/// Batch convert deinterleaved RGBE channels to f32 RGB.
///
/// `scanline_buf` is channel-interleaved [R0,G0,B0,E0, R1,G1,B1,E1, ...] (4 bytes per pixel).
/// `out` must be exactly `pixel_count * 12` bytes.
#[inline]
pub(crate) fn rgbe_deinterleaved_to_f32(scanline_buf: &[u8], width: usize, out: &mut [u8]) {
    debug_assert_eq!(scanline_buf.len(), width * 4);
    debug_assert_eq!(out.len(), width * 12);

    let mut out_pos = 0;
    for px in 0..width {
        let base = px * 4;
        let (rf, gf, bf) = rgbe_to_f32(
            scanline_buf[base],
            scanline_buf[base + 1],
            scanline_buf[base + 2],
            scanline_buf[base + 3],
        );
        out[out_pos..out_pos + 4].copy_from_slice(&rf.to_ne_bytes());
        out[out_pos + 4..out_pos + 8].copy_from_slice(&gf.to_ne_bytes());
        out[out_pos + 8..out_pos + 12].copy_from_slice(&bf.to_ne_bytes());
        out_pos += 12;
    }
}

/// Find the position of the first `\n` in `data`, or `None`.
fn memchr_newline(data: &[u8]) -> Option<usize> {
    data.iter().position(|&b| b == b'\n')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rgbe_to_f32_zero_exponent() {
        let (r, g, b) = rgbe_to_f32(128, 128, 128, 0);
        assert_eq!(r, 0.0);
        assert_eq!(g, 0.0);
        assert_eq!(b, 0.0);
    }

    #[test]
    fn rgbe_to_f32_known_value() {
        // e=128+8=136 → scale = 2^0 = 1.0
        // With mantissa 128: (128+0.5)*1.0 = 128.5
        let (r, _g, _b) = rgbe_to_f32(128, 0, 0, 136);
        assert!((r - 128.5).abs() < 0.01);
    }

    #[test]
    fn rgbe_to_f32_unit_range() {
        // e=128 → scale = 2^(128-136) = 2^(-8) = 1/256
        // With mantissa 128: (128+0.5)/256 ≈ 0.502
        let (r, _g, _b) = rgbe_to_f32(128, 0, 0, 128);
        assert!((r - 0.502).abs() < 0.01, "got {r}");
    }

    #[test]
    fn parse_resolution_standard() {
        let (w, h) = parse_resolution("-Y 600 +X 800").unwrap();
        assert_eq!(w, 800);
        assert_eq!(h, 600);
    }

    #[test]
    fn parse_resolution_bad() {
        assert!(parse_resolution("+Y 600 +X 800").is_err());
        assert!(parse_resolution("-Y abc +X 800").is_err());
        assert!(parse_resolution("-Y 600").is_err());
    }

    #[test]
    fn parse_header_minimal() {
        let mut hdr = Vec::new();
        hdr.extend_from_slice(b"#?RADIANCE\n");
        hdr.extend_from_slice(b"FORMAT=32-bit_rle_rgbe\n");
        hdr.extend_from_slice(b"\n");
        hdr.extend_from_slice(b"-Y 2 +X 3\n");
        let HdrHeader {
            width: w,
            height: h,
            offset,
            ..
        } = parse_header(&hdr).unwrap();
        assert_eq!(w, 3);
        assert_eq!(h, 2);
        assert_eq!(offset, hdr.len());
    }

    #[test]
    fn parse_header_rgbe_magic() {
        let mut hdr = Vec::new();
        hdr.extend_from_slice(b"#?RGBE\n");
        hdr.extend_from_slice(b"\n");
        hdr.extend_from_slice(b"-Y 1 +X 1\n");
        let HdrHeader {
            width: w,
            height: h,
            ..
        } = parse_header(&hdr).unwrap();
        assert_eq!(w, 1);
        assert_eq!(h, 1);
    }
}
