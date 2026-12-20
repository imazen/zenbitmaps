//! PNM decoder: P1-P7, PFM.
//!
//! P1 (ASCII PBM), P2 (ASCII PGM), P3 (ASCII PPM) — text pixel data.
//! P4 (binary PBM) — bit-packed, 8 pixels per byte, MSB first.
//! P5 (binary PGM), P6 (binary PPM) — raw binary pixel data.
//! P7 (PAM) — arbitrary channels, binary. PFM — float, binary.
//!
//! Credits: Draws from zune-ppm by Caleb Etemesi (MIT/Apache-2.0/Zlib).

use super::PnmHeader;
use crate::alloc_util::{self, AllocPref};
use crate::error::{BitmapError, UnsupportedKind};
use crate::pixel::PixelLayout;
use crate::pnm::PnmFormat;
use alloc::string::String;
use alloc::vec::Vec;
use enough::Stop;

/// Parse header from raw data.
pub(crate) fn parse_header(data: &[u8]) -> crate::Result<PnmHeader> {
    if data.len() < 3 {
        return Err(whereat::at!(BitmapError::UnexpectedEof));
    }

    match &data[..2] {
        b"P5" => parse_p5_p6_header(data, PnmFormat::Pgm),
        b"P6" => parse_p5_p6_header(data, PnmFormat::Ppm),
        b"P7" => parse_p7_header(data),
        b"Pf" | b"PF" => parse_pfm_header(data),
        b"P1" | b"P4" => parse_pbm_header(data),
        b"P2" => parse_p5_p6_header(data, PnmFormat::Pgm),
        b"P3" => parse_p5_p6_header(data, PnmFormat::Ppm),
        _ => Err(whereat::at!(BitmapError::UnrecognizedFormat)),
    }
}

fn parse_p5_p6_header(data: &[u8], format: PnmFormat) -> crate::Result<PnmHeader> {
    let mut pos = 2;

    pos = skip_whitespace_and_comments(data, pos)?;
    let (width, new_pos) = parse_u32(data, pos)?;
    pos = skip_whitespace_and_comments(data, new_pos)?;
    let (height, new_pos) = parse_u32(data, pos)?;
    pos = skip_whitespace_and_comments(data, new_pos)?;
    let (maxval, new_pos) = parse_u32(data, pos)?;

    if width == 0 || height == 0 {
        return Err(whereat::at!(BitmapError::InvalidHeader(
            "width and height must be non-zero".into(),
        )));
    }
    if maxval == 0 || maxval > 65535 {
        return Err(whereat::at!(BitmapError::InvalidHeader(alloc::format!(
            "maxval must be 1-65535, got {maxval}"
        ))));
    }

    if new_pos >= data.len() {
        return Err(whereat::at!(BitmapError::UnexpectedEof));
    }
    let data_offset = new_pos + 1;

    let (depth, layout) = match format {
        PnmFormat::Pgm => {
            if maxval <= 255 {
                (1, PixelLayout::Gray8)
            } else {
                (1, PixelLayout::Gray16)
            }
        }
        PnmFormat::Ppm => (
            3,
            if maxval > 255 {
                PixelLayout::Rgb16
            } else {
                PixelLayout::Rgb8
            },
        ),
        _ => {
            return Err(whereat::at!(BitmapError::UnsupportedVariant(
                UnsupportedKind::Type,
                alloc::format!("unexpected format {:?} in P5/P6 parser", format)
            )));
        }
    };

    Ok(PnmHeader {
        format,
        width,
        height,
        maxval,
        depth,
        layout,
        pfm_scale: 0.0,
        pfm_convention: super::pfm::PfmScaleConvention::default(),
        data_offset,
    })
}

/// Parse P1/P4 (PBM) header. PBM has width and height but no maxval.
fn parse_pbm_header(data: &[u8]) -> crate::Result<PnmHeader> {
    let mut pos = 2;

    pos = skip_whitespace_and_comments(data, pos)?;
    let (width, new_pos) = parse_u32(data, pos)?;
    pos = skip_whitespace_and_comments(data, new_pos)?;
    let (height, new_pos) = parse_u32(data, pos)?;

    if width == 0 || height == 0 {
        return Err(whereat::at!(BitmapError::InvalidHeader(
            "width and height must be non-zero".into(),
        )));
    }

    // P1: single whitespace separates header from ASCII data
    // P4: single whitespace byte separates header from binary data
    if new_pos >= data.len() {
        return Err(whereat::at!(BitmapError::UnexpectedEof));
    }
    let data_offset = new_pos + 1;

    Ok(PnmHeader {
        format: PnmFormat::Pbm,
        width,
        height,
        maxval: 1,
        depth: 1,
        layout: PixelLayout::Gray8,
        pfm_scale: 0.0,
        pfm_convention: super::pfm::PfmScaleConvention::default(),
        data_offset,
    })
}

pub(crate) fn parse_pam_info(data: &[u8]) -> crate::Result<super::PamInfo> {
    if data.len() < 3 {
        return Err(whereat::at!(BitmapError::UnexpectedEof));
    }
    if &data[..2] != b"P7" {
        return Err(whereat::at!(BitmapError::UnrecognizedFormat));
    }
    let mut pos = 2;
    pos = skip_whitespace_and_comments(data, pos)?;

    let mut width: Option<u32> = None;
    let mut height: Option<u32> = None;
    let mut depth: Option<u32> = None;
    let mut maxval: Option<u32> = None;
    let mut tuple_type = String::new();

    loop {
        let line_end = data[pos..]
            .iter()
            .position(|&b| b == b'\n')
            .map(|i| pos + i)
            .unwrap_or(data.len());
        let line = core::str::from_utf8(&data[pos..line_end]).map_err(|_| {
            whereat::at!(BitmapError::InvalidHeader("non-UTF8 in PAM header".into()))
        })?;
        let (key, value) = pam_line(line);
        let parse = || {
            value
                .parse()
                .map_err(|_| whereat::at!(BitmapError::InvalidHeader(alloc::format!("bad {key}"))))
        };
        match key {
            "ENDHDR" if value.is_empty() && line_end < data.len() => {
                pos = line_end + 1;
                break;
            }
            "WIDTH" => width = Some(parse()?),
            "HEIGHT" => height = Some(parse()?),
            "DEPTH" => depth = Some(parse()?),
            "MAXVAL" => maxval = Some(parse()?),
            "TUPLTYPE" => {
                if value.is_empty() {
                    return Err(whereat::at!(BitmapError::InvalidHeader(
                        "empty TUPLTYPE".into()
                    )));
                }
                tuple_type
                    .try_reserve(value.len() + 1)
                    .map_err(|_| whereat::at!(BitmapError::OutOfMemory("PAM tuple type".into())))?;
                if !tuple_type.is_empty() {
                    tuple_type.push(' ');
                }
                tuple_type.push_str(value);
            }
            _ => {}
        }

        pos = if line_end < data.len() {
            line_end + 1
        } else {
            data.len()
        };
        if pos >= data.len() {
            return Err(whereat::at!(BitmapError::InvalidHeader(
                "no ENDHDR found".into()
            )));
        }
    }

    let width =
        width.ok_or_else(|| whereat::at!(BitmapError::InvalidHeader("missing WIDTH".into())))?;
    let height =
        height.ok_or_else(|| whereat::at!(BitmapError::InvalidHeader("missing HEIGHT".into())))?;
    let depth =
        depth.ok_or_else(|| whereat::at!(BitmapError::InvalidHeader("missing DEPTH".into())))?;
    let maxval =
        maxval.ok_or_else(|| whereat::at!(BitmapError::InvalidHeader("missing MAXVAL".into())))?;

    if width == 0 || height == 0 {
        return Err(whereat::at!(BitmapError::InvalidHeader(
            "width and height must be non-zero".into(),
        )));
    }
    if depth == 0 {
        return Err(whereat::at!(BitmapError::InvalidHeader(
            "DEPTH must be non-zero".into()
        )));
    }

    if !(1..=65535).contains(&maxval) {
        return Err(whereat::at!(BitmapError::InvalidHeader(alloc::format!(
            "PAM MAXVAL {maxval} must be in 1..=65535"
        ))));
    }
    Ok(super::PamInfo {
        width,
        height,
        depth,
        maxval: maxval as u16,
        tuple_type,
        raster_offset: pos,
    })
}

pub(crate) fn pam_line(line: &str) -> (&str, &str) {
    let line = line.trim_ascii();
    line.split_once(|c: char| c.is_ascii_whitespace())
        .map_or((line, ""), |(key, rest)| (key, rest.trim_ascii()))
}

fn parse_p7_header(data: &[u8]) -> crate::Result<PnmHeader> {
    let info = parse_pam_info(data)?;
    let (width, height, depth, maxval) = (
        info.width(),
        info.height(),
        info.depth(),
        u32::from(info.maxval()),
    );
    let tuple = info.tuple_type();
    if matches!(tuple, "BLACKANDWHITE" | "BLACKANDWHITE_ALPHA") && maxval != 1 {
        return Err(whereat::at!(BitmapError::InvalidHeader(
            "PAM black-and-white tuples require MAXVAL 1".into()
        )));
    }

    let layout = match (depth, tuple, maxval > 255) {
        (1, "" | "BLACKANDWHITE" | "GRAYSCALE", false) => PixelLayout::Gray8,
        (1, "" | "GRAYSCALE", true) => PixelLayout::Gray16,
        (2, "BLACKANDWHITE_ALPHA" | "GRAYSCALE_ALPHA", false) => PixelLayout::GrayAlpha8,
        (2, "GRAYSCALE_ALPHA", true) => PixelLayout::GrayAlpha16,
        (3, "" | "RGB", false) => PixelLayout::Rgb8,
        (3, "" | "RGB", true) => PixelLayout::Rgb16,
        (4, "" | "RGB_ALPHA", false) => PixelLayout::Rgba8,
        (4, "" | "RGB_ALPHA", true) => PixelLayout::Rgba16,
        _ => {
            return Err(whereat::at!(BitmapError::UnsupportedVariant(
                UnsupportedKind::Feature,
                alloc::format!("PAM TUPLTYPE={tuple} is unsupported for DEPTH={depth}")
            )));
        }
    };

    Ok(PnmHeader {
        format: PnmFormat::Pam,
        width,
        height,
        maxval,
        depth,
        layout,
        pfm_scale: 0.0,
        pfm_convention: super::pfm::PfmScaleConvention::default(),
        data_offset: info.raster_offset(),
    })
}

fn parse_pfm_header(data: &[u8]) -> crate::Result<PnmHeader> {
    let is_color = data[1] == b'F';
    let mut pos = 2;

    pos = skip_whitespace_and_comments(data, pos)?;
    let (width, new_pos) = parse_u32(data, pos)?;
    pos = skip_whitespace_and_comments(data, new_pos)?;
    let (height, new_pos) = parse_u32(data, pos)?;
    pos = skip_whitespace_and_comments(data, new_pos)?;

    let line_end = data[pos..]
        .iter()
        .position(|&b| b == b'\n')
        .map(|i| pos + i)
        .unwrap_or(data.len());
    let scale_str = core::str::from_utf8(&data[pos..line_end])
        .map_err(|_| whereat::at!(BitmapError::InvalidHeader("non-UTF8 scale".into())))?
        .trim();
    let scale: f32 = scale_str.parse().map_err(|_| {
        whereat::at!(BitmapError::InvalidHeader(alloc::format!(
            "bad scale: {scale_str}"
        )))
    })?;

    // The PFM specification (Pat Hanrahan, "PFM image format") defines the
    // scale as a non-zero finite number whose sign communicates byte order
    // and whose magnitude is a linear scale factor. Reject NaN, +Inf, -Inf,
    // and zero — any of which would corrupt downstream pixel math (NaN
    // poisons subsequent products; ±Inf saturates; zero is meaningless as
    // a scale factor and is excluded by spec).
    if !scale.is_finite() || scale == 0.0 {
        return Err(whereat::at!(BitmapError::InvalidHeader(alloc::format!(
            "PFM scale must be a non-zero finite value, got: {scale_str}"
        ))));
    }

    if width == 0 || height == 0 {
        return Err(whereat::at!(BitmapError::InvalidHeader(
            "width and height must be non-zero".into(),
        )));
    }

    let data_offset = line_end + 1;

    let (depth, layout) = if is_color {
        (3, PixelLayout::RgbF32)
    } else {
        (1, PixelLayout::GrayF32)
    };

    Ok(PnmHeader {
        format: PnmFormat::Pfm,
        width,
        height,
        maxval: 0,
        depth,
        layout,
        pfm_scale: scale,
        pfm_convention: super::pfm::PfmScaleConvention::default(),
        data_offset,
    })
}

/// Decode integer data that needs transformation (non-255 maxval or 16-bit).
///
/// The output buffer is sized from the (untrusted) header dimensions →
/// `alloc_pref` with site default `true` (fallible).
pub(crate) fn decode_integer_transform(
    pixel_data: &[u8],
    header: &PnmHeader,
    expected_src: usize,
    alloc_pref: AllocPref,
    stop: &dyn Stop,
) -> crate::Result<Vec<u8>> {
    let w = header.width as usize;
    let depth = header.depth as usize;
    let sample_bytes = if header.maxval > 255 { 2 } else { 1 };
    let band = w
        .saturating_mul(depth)
        .saturating_mul(16)
        .clamp(1, 512 * 1024)
        * sample_bytes;
    let mut out = alloc_util::alloc_zeroed(alloc_pref, true, expected_src)?;
    for (src, dst) in pixel_data[..expected_src]
        .chunks(band)
        .zip(out.chunks_mut(band))
    {
        stop.check()
            .map_err(|r| whereat::at!(BitmapError::from(r)))?;
        decode_integer_row_into(src, header.maxval, dst);
    }
    Ok(out)
}

/// Decode PFM float pixel data.
///
/// The output buffer is sized from the (untrusted) header dimensions →
/// `alloc_pref` with site default `true` (fallible).
pub(crate) fn decode_pfm(
    pixel_data: &[u8],
    header: &PnmHeader,
    alloc_pref: AllocPref,
    stop: &dyn Stop,
) -> crate::Result<Vec<u8>> {
    let w = header.width as usize;
    let h = header.height as usize;
    let depth = header.depth as usize;
    let too_large = || {
        whereat::at!(BitmapError::DimensionsTooLarge {
            width: header.width,
            height: header.height,
        })
    };
    let row_bytes = w.checked_mul(depth * 4).ok_or_else(too_large)?;
    let expected_bytes = row_bytes.checked_mul(h).ok_or_else(too_large)?;
    let pixel_data = pixel_data
        .get(..expected_bytes)
        .ok_or_else(|| whereat::at!(BitmapError::UnexpectedEof))?;
    let mut out = alloc_util::alloc_zeroed(alloc_pref, true, expected_bytes)?;

    // PFM stores rows bottom-to-top
    for ((row, src), dst) in (0..h)
        .rev()
        .zip(pixel_data.rchunks_exact(row_bytes))
        .zip(out.chunks_exact_mut(row_bytes))
    {
        if row % 16 == 0 {
            stop.check()
                .map_err(|r| whereat::at!(BitmapError::from(r)))?;
        }
        decode_pfm_row_into(src, header.pfm_scale, header.pfm_convention, dst);
    }

    Ok(out)
}

/// Decode ASCII PBM (P1): `0` = white (255), `1` = black (0).
///
/// The output buffer is sized from the (untrusted) header dimensions →
/// `alloc_pref` with site default `true` (fallible).
pub(crate) fn decode_ascii_pbm(
    pixel_data: &[u8],
    header: &PnmHeader,
    alloc_pref: AllocPref,
    stop: &dyn Stop,
) -> crate::Result<Vec<u8>> {
    let total = (header.width as usize)
        .checked_mul(header.height as usize)
        .ok_or_else(|| {
            whereat::at!(BitmapError::DimensionsTooLarge {
                width: header.width,
                height: header.height,
            })
        })?;

    let mut out = alloc_util::vec_with_capacity(alloc_pref, true, total)?;
    let mut pos = 0;

    for i in 0..total {
        if i % (header.width as usize * 16) == 0 {
            stop.check()
                .map_err(|r| whereat::at!(BitmapError::from(r)))?;
        }
        // Skip whitespace and comments
        while pos < pixel_data.len() {
            match pixel_data[pos] {
                b' ' | b'\t' | b'\n' | b'\r' => pos += 1,
                b'#' => {
                    while pos < pixel_data.len() && pixel_data[pos] != b'\n' {
                        pos += 1;
                    }
                }
                _ => break,
            }
        }
        if pos >= pixel_data.len() {
            return Err(whereat::at!(BitmapError::UnexpectedEof));
        }
        // PBM: 1 = black (0), 0 = white (255)
        let val = match pixel_data[pos] {
            b'0' => 255,
            b'1' => 0,
            c => {
                return Err(whereat::at!(BitmapError::InvalidData(alloc::format!(
                    "P1: expected '0' or '1', got '{}'",
                    c as char
                ))));
            }
        };
        out.push(val);
        pos += 1;
    }

    Ok(out)
}

/// Decode binary PBM (P4): 8 pixels per byte, MSB first.
/// 1 = black (0), 0 = white (255). Rows are padded to byte boundaries.
///
/// The output buffer is sized from the (untrusted) header dimensions →
/// `alloc_pref` with site default `true` (fallible).
pub(crate) fn decode_p4_bitpacked(
    pixel_data: &[u8],
    header: &PnmHeader,
    alloc_pref: AllocPref,
    stop: &dyn Stop,
) -> crate::Result<Vec<u8>> {
    let w = header.width as usize;
    let h = header.height as usize;
    let row_bytes = w.div_ceil(8);
    let total_bytes = row_bytes.checked_mul(h).ok_or_else(|| {
        whereat::at!(BitmapError::DimensionsTooLarge {
            width: header.width,
            height: header.height,
        })
    })?;

    if pixel_data.len() < total_bytes {
        return Err(whereat::at!(BitmapError::UnexpectedEof));
    }

    let out_size = w.checked_mul(h).ok_or_else(|| {
        whereat::at!(BitmapError::DimensionsTooLarge {
            width: header.width,
            height: header.height,
        })
    })?;
    let mut out = alloc_util::vec_with_capacity(alloc_pref, true, out_size)?;

    for row in 0..h {
        if row % 16 == 0 {
            stop.check()
                .map_err(|r| whereat::at!(BitmapError::from(r)))?;
        }
        let row_start = row * row_bytes;
        for col in 0..w {
            let byte_idx = row_start + col / 8;
            let bit_idx = 7 - (col % 8); // MSB first
            let bit = (pixel_data[byte_idx] >> bit_idx) & 1;
            // 1 = black (0), 0 = white (255)
            out.push(if bit == 1 { 0 } else { 255 });
        }
    }

    Ok(out)
}

/// Decode ASCII PGM/PPM (P2/P3): whitespace-separated decimal values.
/// Normalizes samples to the full U8 or U16 range.
///
/// The output buffer is sized from the (untrusted) header dimensions →
/// `alloc_pref` with site default `true` (fallible).
pub(crate) fn decode_ascii_samples(
    pixel_data: &[u8],
    header: &PnmHeader,
    alloc_pref: AllocPref,
    stop: &dyn Stop,
) -> crate::Result<Vec<u8>> {
    let w = header.width as usize;
    let h = header.height as usize;
    let depth = header.depth as usize;
    let total = w
        .checked_mul(h)
        .and_then(|wh| wh.checked_mul(depth))
        .ok_or_else(|| {
            whereat::at!(BitmapError::DimensionsTooLarge {
                width: header.width,
                height: header.height,
            })
        })?;

    // ASCII and binary integer PNM share the same full-range representation.
    let layout_is_16bit = header.maxval > 255;
    let bytes_per_sample = if layout_is_16bit { 2 } else { 1 };
    let scale8 = (!layout_is_16bit && header.maxval != 255).then(|| 255.0 / header.maxval as f32);

    let mut out =
        alloc_util::vec_with_capacity(alloc_pref, true, total.saturating_mul(bytes_per_sample))?;
    let mut pos = 0;

    for i in 0..total {
        if i % (w * depth * 16) == 0 {
            stop.check()
                .map_err(|r| whereat::at!(BitmapError::from(r)))?;
        }
        // Skip whitespace and comments
        while pos < pixel_data.len() {
            match pixel_data[pos] {
                b' ' | b'\t' | b'\n' | b'\r' => pos += 1,
                b'#' => {
                    while pos < pixel_data.len() && pixel_data[pos] != b'\n' {
                        pos += 1;
                    }
                }
                _ => break,
            }
        }
        // Parse decimal number
        let start = pos;
        while pos < pixel_data.len() && pixel_data[pos].is_ascii_digit() {
            pos += 1;
        }
        if pos == start {
            return Err(whereat::at!(BitmapError::UnexpectedEof));
        }
        let s = core::str::from_utf8(&pixel_data[start..pos])
            .map_err(|_| whereat::at!(BitmapError::InvalidData("non-UTF8 in ASCII PNM".into())))?;
        let val: u32 = s.parse().map_err(|_| {
            whereat::at!(BitmapError::InvalidData(alloc::format!(
                "bad sample value: {s}"
            )))
        })?;

        // Clamp out-of-range samples (a malformed ASCII value may exceed maxval).
        let val = val.min(header.maxval);
        if layout_is_16bit {
            out.extend_from_slice(&normalize_u16(val, header.maxval).to_ne_bytes());
        } else if let Some(s) = scale8 {
            // Normalize a narrow source to the U8 target range.
            out.push((val as f32 * s + 0.5) as u8);
        } else {
            out.push(val as u8);
        }
    }

    Ok(out)
}

fn skip_whitespace_and_comments(data: &[u8], mut pos: usize) -> crate::Result<usize> {
    loop {
        if pos >= data.len() {
            return Err(whereat::at!(BitmapError::UnexpectedEof));
        }
        match data[pos] {
            b' ' | b'\t' | b'\n' | b'\r' => pos += 1,
            b'#' => {
                while pos < data.len() && data[pos] != b'\n' {
                    pos += 1;
                }
                if pos < data.len() {
                    pos += 1;
                }
            }
            _ => return Ok(pos),
        }
    }
}

fn parse_u32(data: &[u8], pos: usize) -> crate::Result<(u32, usize)> {
    let mut end = pos;
    // Limit to 10 digits (u32::MAX = 4294967295, 10 digits)
    let max_end = core::cmp::min(pos + 11, data.len());
    while end < max_end && data[end].is_ascii_digit() {
        end += 1;
    }
    if end == pos {
        return Err(whereat::at!(BitmapError::InvalidHeader(
            "expected number".into()
        )));
    }
    let s = core::str::from_utf8(&data[pos..end])
        .map_err(|_| whereat::at!(BitmapError::InvalidHeader("non-UTF8 number".into())))?;
    let val: u32 = s.parse().map_err(|_| {
        whereat::at!(BitmapError::InvalidHeader(alloc::format!(
            "number too large: {s}"
        )))
    })?;
    Ok((val, end))
}

/// Exact nearest-integer normalization. The largest product and rounding
/// increment fit in u32 for the validated PNM MAXVAL range 1..=65535.
pub(crate) fn normalize_u16(value: u32, maxval: u32) -> u16 {
    ((value.min(maxval) * 65535 + maxval / 2) / maxval) as u16
}

/// Decode one binary PBM (P4) row (`w.div_ceil(8)` bytes) directly into `dst` (`w` bytes).
#[cfg(feature = "zencodec")]
pub(crate) fn decode_p4_row_into(src_row: &[u8], w: usize, dst: &mut [u8]) {
    for (col, out) in dst.iter_mut().enumerate().take(w) {
        let byte_idx = col / 8;
        let bit_idx = 7 - (col % 8);
        let bit = (src_row[byte_idx] >> bit_idx) & 1;
        *out = if bit == 1 { 0 } else { 255 };
    }
}

/// Normalize an eight-bit file code using the same rounding as the reader.
pub(crate) fn normalize_u8(code: u8, maxval: u32) -> u8 {
    (f32::from(code) * (255.0 / maxval as f32) + 0.5) as u8
}

/// Decode one binary integer PNM row (maxval != 255 or 16-bit) directly into `dst`.
pub(crate) fn decode_integer_row_into(src_row: &[u8], maxval: u32, dst: &mut [u8]) {
    if maxval == 65535 {
        crate::swizzle::copy_be16(src_row, dst);
    } else if maxval <= 255 {
        let scale = 255.0 / maxval as f32;
        for (d, &b) in dst.iter_mut().zip(src_row.iter()) {
            *d = (b as f32 * scale + 0.5) as u8;
        }
    } else {
        for (d, pair) in dst
            .as_chunks_mut::<2>()
            .0
            .iter_mut()
            .zip(src_row.as_chunks::<2>().0.iter())
        {
            let value = u16::from_be_bytes(*pair) as u32;
            *d = normalize_u16(value, maxval).to_ne_bytes();
        }
    }
}

/// Decode a packed PFM row into native-endian F32 samples.
pub(crate) fn decode_pfm_row_into(
    src_row: &[u8],
    pfm_scale: f32,
    convention: super::pfm::PfmScaleConvention,
    dst: &mut [u8],
) {
    let scale = pfm_scale.abs();
    let native = pfm_scale.is_sign_negative() == cfg!(target_endian = "little");
    if scale == 1.0 && native {
        dst.copy_from_slice(src_row);
        return;
    }
    let src = src_row.as_chunks::<4>().0;
    let dst = dst.as_chunks_mut::<4>().0;
    if scale == 1.0 {
        for (src, dst) in src.iter().zip(dst) {
            *dst = u32::from_ne_bytes(*src).swap_bytes().to_ne_bytes();
        }
        return;
    }
    let apply = |sample: f32| match convention {
        super::pfm::PfmScaleConvention::Multiply => sample * scale,
        super::pfm::PfmScaleConvention::Netpbm => sample / scale,
    };
    if native {
        for (src, dst) in src.iter().zip(dst) {
            *dst = apply(f32::from_ne_bytes(*src)).to_ne_bytes();
        }
    } else {
        for (src, dst) in src.iter().zip(dst) {
            *dst = apply(f32::from_bits(u32::from_ne_bytes(*src).swap_bytes())).to_ne_bytes();
        }
    }
}

/// Decode exact integer P1 through P6 codes, including PBM wire polarity.
pub(crate) fn decode_netpbm_codes(
    data: &[u8],
    limits: Option<&crate::Limits>,
    stop: &dyn Stop,
) -> crate::Result<(zenpixels::PixelBuf, u16)> {
    use whereat::at;
    use zenpixels::{
        AlphaMode, ChannelOrder, ColorSpace, PixelBuf, PixelFormat, SampleLayout, SampleType,
    };

    let header = parse_header(data)?;
    let (width, height, depth) = (header.width, header.height, header.depth);
    if !matches!(
        header.format,
        PnmFormat::Pbm | PnmFormat::Pgm | PnmFormat::Ppm
    ) {
        return Err(at!(BitmapError::UnsupportedVariant(
            UnsupportedKind::Type,
            "expected P1 through P6".into()
        )));
    }
    crate::limits::check_dimensions(width, height, limits)?;
    let wide = header.maxval > 255;
    let sample = if wide {
        SampleType::U16
    } else {
        SampleType::U8
    };
    let format = PixelFormat::new(
        SampleLayout::new(sample, ChannelOrder::Generic(depth as u8)),
        ColorSpace::untagged(depth as u8, AlphaMode::None),
    )
    .map_err(|error| at!(BitmapError::InvalidData(alloc::format!("{error}"))))?;
    let samples = (width as usize)
        .checked_mul(height as usize)
        .and_then(|n| n.checked_mul(depth as usize))
        .ok_or_else(|| at!(BitmapError::DimensionsTooLarge { width, height }))?;
    let bytes = samples
        .checked_mul(sample.byte_size())
        .ok_or_else(|| at!(BitmapError::DimensionsTooLarge { width, height }))?;
    crate::limits::check_output_size(bytes, limits)?;
    stop.check()
        .map_err(|reason| at!(BitmapError::from(reason)))?;
    let raster = &data[header.data_offset..];
    let mut out = Vec::new();
    out.try_reserve_exact(bytes)
        .map_err(|_| at!(BitmapError::OutOfMemory("Netpbm source codes".into())))?;
    let maxval = header.maxval;
    let mut push = |code| {
        if code > maxval {
            return Err(at!(BitmapError::InvalidData(
                "Netpbm sample exceeds MAXVAL".into()
            )));
        }
        if wide {
            out.extend_from_slice(&(code as u16).to_ne_bytes());
        } else {
            out.push(code as u8);
        }
        Ok(())
    };
    match data[1] {
        b'1'..=b'3' => {
            let mut pos = 0;
            for i in 0..samples {
                if i % 16_384 == 0 {
                    stop.check()
                        .map_err(|reason| at!(BitmapError::from(reason)))?;
                }
                pos = skip_whitespace_and_comments(raster, pos)?;
                let code;
                if data[1] == b'1' {
                    code = match raster.get(pos) {
                        Some(b'0') => 0,
                        Some(b'1') => 1,
                        Some(_) => {
                            return Err(at!(BitmapError::InvalidData("invalid PBM bit".into())));
                        }
                        None => return Err(at!(BitmapError::UnexpectedEof)),
                    };
                    pos += 1;
                } else {
                    (code, pos) = parse_u32(raster, pos)?;
                }
                push(code)?;
            }
        }
        b'4' => {
            let stride = (width as usize).div_ceil(8);
            for y in 0..height as usize {
                stop.check()
                    .map_err(|reason| at!(BitmapError::from(reason)))?;
                let row = raster
                    .get(y * stride..(y + 1) * stride)
                    .ok_or_else(|| at!(BitmapError::UnexpectedEof))?;
                for x in 0..width as usize {
                    out.push((row[x / 8] >> (7 - x % 8)) & 1);
                }
            }
        }
        _ => {
            let raster = raster
                .get(..bytes)
                .ok_or_else(|| at!(BitmapError::UnexpectedEof))?;
            for block in raster.chunks(16_384) {
                stop.check()
                    .map_err(|reason| at!(BitmapError::from(reason)))?;
                if wide {
                    for &code in block.as_chunks::<2>().0 {
                        push(u16::from_be_bytes(code) as u32)?;
                    }
                } else {
                    for &code in block {
                        push(u32::from(code))?;
                    }
                }
            }
        }
    }
    let pixels =
        PixelBuf::from_bytes(out, width, height, format).map_err(crate::decode::buffer_error)?;
    Ok((pixels, maxval as u16))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pfm_header_with_scale(scale_text: &str) -> Vec<u8> {
        // Minimal PF (color) header: "PF\n2 2\n<scale>\n"
        let mut v = Vec::new();
        v.extend_from_slice(b"PF\n2 2\n");
        v.extend_from_slice(scale_text.as_bytes());
        v.push(b'\n');
        v
    }

    fn assert_pfm_invalid(scale_text: &str) {
        let data = pfm_header_with_scale(scale_text);
        match parse_pfm_header(&data) {
            Ok(_) => panic!("expected InvalidHeader for scale {scale_text:?}"),
            Err(e) => match e.error() {
                BitmapError::InvalidHeader(_) => {}
                _ => panic!("expected InvalidHeader for scale {scale_text:?}, got {e}"),
            },
        }
    }

    #[test]
    fn pfm_rejects_nan_scale() {
        assert_pfm_invalid("NaN");
        assert_pfm_invalid("nan");
    }

    #[test]
    fn pfm_rejects_inf_scale() {
        for s in ["inf", "Infinity", "-inf", "-Infinity"] {
            assert_pfm_invalid(s);
        }
    }

    #[test]
    fn pfm_rejects_zero_scale() {
        for s in ["0", "0.0", "-0", "-0.0"] {
            assert_pfm_invalid(s);
        }
    }

    #[test]
    fn pfm_accepts_normal_scale() {
        let data = pfm_header_with_scale("-1.0");
        let h = match parse_pfm_header(&data) {
            Ok(h) => h,
            Err(e) => panic!("expected valid PFM header, got {e}"),
        };
        assert_eq!(h.width, 2);
        assert_eq!(h.height, 2);
        assert_eq!(h.pfm_scale, -1.0);
    }
}
