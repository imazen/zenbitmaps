//! Radiance HDR (.hdr / RGBE) decoder.

use alloc::vec::Vec;
use enough::Stop;
use whereat::at;
use zenpixels::{
    AlphaMode, ColorSpace, CustomPrimaries, PixelFormat, Primaries, SampleLayout, SignalRange,
    Transfer,
};

use crate::alloc_util::{self, AllocPref};
use crate::error::{BitmapError, UnsupportedKind};

/// RGB primaries to use when a Radiance header does not declare them.
#[derive(Clone, Copy, Debug, Default)]
pub struct HdrReadOptions {
    rgb_primaries: Option<CustomPrimaries>,
}

impl HdrReadOptions {
    /// Preserve the library's default RGBE interpretation.
    pub const fn new() -> Self {
        Self {
            rgb_primaries: None,
        }
    }

    /// Interpret untagged RGBE and locate the RGB frame of XYZE COLORCORR.
    pub const fn with_rgb_primaries(mut self, primaries: CustomPrimaries) -> Self {
        self.rgb_primaries = Some(primaries);
        self
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Correction {
    Components([f64; 3]),
    Xyz([[f64; 3]; 3]),
}

// Radiance XYZE uses the equal-energy white point and Sharp chromatic
// adaptation. RGB correction is diagonal only in the originating RGB frame.
const XYZ_TO_SHARP: [[f64; 3]; 3] = [
    [1.2694, -0.0988, -0.1706],
    [-0.8364, 1.8006, 0.0357],
    [0.0297, -0.0315, 1.0018],
];

pub(super) fn xyz_correction(
    primaries: CustomPrimaries,
    factors: [f64; 3],
) -> crate::Result<[[f64; 3]; 3]> {
    let invalid = || {
        at!(BitmapError::InvalidHeader(
            "invalid XYZE RGB correction matrix".into()
        ))
    };
    let rgb_to_native_xyz = primaries.rgb_to_xyz_f64().ok_or_else(invalid)?;
    let (x, y) = primaries.white_point().xy();
    let (x, y) = (f64::from(x), f64::from(y));
    let neutral = f64::from(1.0f32 / 3.0);
    let rgb_to_xyz = if x == neutral && y == neutral {
        rgb_to_native_xyz
    } else {
        let source = [x / y, 1.0, (1.0 - x - y) / y];
        let response = XYZ_TO_SHARP.map(|row| dot(row, source));
        let neutral_response = XYZ_TO_SHARP.map(|row| dot(row, [1.0; 3]));
        let scale = core::array::from_fn(|i| neutral_response[i] / response[i]);
        let from_sharp = invert(XYZ_TO_SHARP).ok_or_else(invalid)?;
        let adapt = combine(from_sharp, scale, XYZ_TO_SHARP);
        combine(adapt, [1.0; 3], rgb_to_native_xyz)
    };
    let xyz_to_rgb = invert(rgb_to_xyz).ok_or_else(invalid)?;
    let corrected = combine(rgb_to_xyz, factors, xyz_to_rgb);
    if corrected.iter().flatten().all(|value| value.is_finite()) {
        Ok(corrected)
    } else {
        Err(invalid())
    }
}

fn invert(matrix: [[f64; 3]; 3]) -> Option<[[f64; 3]; 3]> {
    let cofactors: [[f64; 3]; 3] = core::array::from_fn(|i| {
        core::array::from_fn(|j| {
            let a = (i + 1) % 3;
            let b = (i + 2) % 3;
            let c = (j + 1) % 3;
            let d = (j + 2) % 3;
            matrix[a][c] * matrix[b][d] - matrix[a][d] * matrix[b][c]
        })
    });
    let det = dot(matrix[0], cofactors[0]);
    (det != 0.0 && det.is_finite())
        .then(|| core::array::from_fn(|i| core::array::from_fn(|j| cofactors[j][i] / det)))
}

fn combine(left: [[f64; 3]; 3], scale: [f64; 3], right: [[f64; 3]; 3]) -> [[f64; 3]; 3] {
    left.map(|row| {
        let row = core::array::from_fn(|i| row[i] * scale[i]);
        core::array::from_fn(|j| dot(row, right.map(|r| r[j])))
    })
}

fn dot([x, y, z]: [f64; 3], [a, b, c]: [f64; 3]) -> f64 {
    x * a + y * b + z * c
}

pub(super) fn apply_xyz(matrix: &[[f64; 3]; 3], value: [f64; 3]) -> [f32; 3] {
    matrix.map(|row| dot(row, value) as f32)
}

/// Parse a Radiance HDR header, returning (width, height, data_offset).
///
/// Validates the magic (`#?RADIANCE` or `#?RGBE`), skips key=value lines,
/// and parses the resolution line (`-Y <height> +X <width>`).
#[derive(Clone, Copy)]
pub(crate) struct HdrHeader {
    pub width: u32,
    pub height: u32,
    pub offset: usize,
    pub correction: Option<Correction>,
    pub primaries: Option<CustomPrimaries>,
    pub orientation: Orientation,
    pub xyze: bool,
}

impl HdrHeader {
    pub(crate) fn layout(self) -> crate::PixelLayout {
        if self.xyze {
            crate::PixelLayout::XyzF32
        } else {
            crate::PixelLayout::RgbF32
        }
    }

    pub(crate) fn pixel_format(self) -> PixelFormat {
        if let Some(primaries) = self.primaries {
            PixelFormat::new(
                SampleLayout::RGBF32,
                ColorSpace::rgb_custom(
                    primaries,
                    Transfer::Linear,
                    SignalRange::Full,
                    AlphaMode::None,
                    None,
                ),
            )
            .expect("validated RGB primaries fit a linear RGB raster")
        } else {
            self.layout().default_format()
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Orientation {
    columns: bool,
    pub reverse_x: bool,
    reverse_y: bool,
}

impl Orientation {
    pub(crate) fn scanline_shape(self, width: u32, height: u32) -> (u32, u32) {
        if self.columns {
            (height, width)
        } else {
            (width, height)
        }
    }

    #[cfg(feature = "zencodec")]
    pub(crate) fn streams_top_down(self) -> bool {
        !self.columns && !self.reverse_y
    }
}

pub(crate) fn parse_header(data: &[u8]) -> crate::Result<HdrHeader> {
    parse_header_with_options(data, HdrReadOptions::new())
}

pub(crate) fn parse_header_with_options(
    data: &[u8],
    options: HdrReadOptions,
) -> crate::Result<HdrHeader> {
    if !data.starts_with(b"#?RADIANCE") && !data.starts_with(b"#?RGBE") {
        return Err(at!(BitmapError::UnrecognizedFormat));
    }

    let mut pos = memchr_newline(data).ok_or_else(|| {
        at!(BitmapError::InvalidHeader(
            "HDR header: no newline found".into()
        ))
    })? + 1;
    let mut xyze = None;
    let mut primaries = None;
    let mut exposure = 1.0_f64;
    let mut color_correction = [1.0_f64; 3];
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
            if xyze.is_some() {
                return Err(at!(BitmapError::InvalidHeader(
                    "duplicate HDR FORMAT".into()
                )));
            }
            xyze = Some(match value.trim_ascii() {
                b"32-bit_rle_rgbe" => false,
                b"32-bit_rle_xyze" => true,
                _ => {
                    return Err(at!(BitmapError::UnsupportedVariant(
                        UnsupportedKind::Feature,
                        "unsupported Radiance FORMAT".into(),
                    )));
                }
            });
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
            primaries = Some(value);
        } else if let Some(value) = line.strip_prefix(b"COLORCORR=") {
            let factors: [f64; 3] = float_fields(value)
                .ok_or_else(|| at!(BitmapError::InvalidHeader("invalid HDR COLORCORR".into())))?;
            for (total, factor) in color_correction.iter_mut().zip(factors) {
                *total *= factor;
                if !total.is_finite() || *total <= 0.0 || factor <= 0.0 {
                    return Err(at!(BitmapError::InvalidHeader(
                        "HDR COLORCORR out of range".into()
                    )));
                }
            }
        }
    }

    let xyze = xyze.unwrap_or(false);
    let declared_primaries = primaries.map(parse_primaries).transpose()?.flatten();
    let rgb_primaries = if primaries.is_some() {
        declared_primaries.or_else(|| Primaries::Bt709.to_custom())
    } else {
        options.rgb_primaries
    };
    let primaries = if xyze {
        None
    } else if primaries.is_some() {
        declared_primaries
    } else {
        rgb_primaries
    };
    let factors = color_correction.map(|component| component * exposure);
    if factors
        .iter()
        .any(|&value| !value.is_finite() || value <= 0.0)
    {
        return Err(at!(BitmapError::InvalidHeader(
            "HDR cumulative correction out of range".into()
        )));
    }
    let correction = if xyze && color_correction != [1.0; 3] {
        let rgb = rgb_primaries.ok_or_else(|| {
            at!(BitmapError::UnsupportedVariant(
                UnsupportedKind::Feature,
                "XYZE COLORCORR requires the original RGB primaries".into()
            ))
        })?;
        Some(Correction::Xyz(xyz_correction(
            rgb,
            factors.map(f64::recip),
        )?))
    } else {
        (factors != [1.0; 3]).then_some(Correction::Components(factors))
    };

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

    let (width, height, orientation) = parse_resolution(res_line)?;

    if width == 0 || height == 0 {
        return Err(at!(BitmapError::InvalidHeader(
            "HDR: width or height is zero".into(),
        )));
    }

    Ok(HdrHeader {
        width,
        height,
        offset: res_offset,
        correction,
        primaries,
        orientation,
        xyze,
    })
}

fn float_fields<T: core::str::FromStr + Default + Copy, const N: usize>(
    value: &[u8],
) -> Option<[T; N]> {
    let mut fields = core::str::from_utf8(value).ok()?.split_ascii_whitespace();
    let mut values = [T::default(); N];
    for dst in &mut values {
        *dst = fields.next()?.parse().ok()?;
    }
    fields.next().is_none().then_some(values)
}

fn parse_primaries(value: &[u8]) -> crate::Result<Option<CustomPrimaries>> {
    let invalid = || at!(BitmapError::InvalidHeader("invalid HDR PRIMARIES".into()));
    let [rx, ry, gx, gy, bx, by, wx, wy] = float_fields(value).ok_or_else(invalid)?;
    if [rx, ry, gx, gy, bx, by] == [0.64, 0.33, 0.30, 0.60, 0.15, 0.06]
        && wx == 0.3127
        && wy == 0.329
    {
        return Ok(None);
    }
    CustomPrimaries::new((rx, ry), (gx, gy), (bx, by), (wx, wy))
        .map(Some)
        .ok_or_else(invalid)
}

/// Resolve the file's major/minor axes into display dimensions and direction.
fn parse_resolution(s: &str) -> crate::Result<(u32, u32, Orientation)> {
    let mut fields = s.split_ascii_whitespace();
    let bad_resolution = || {
        at!(BitmapError::InvalidHeader(alloc::format!(
            "HDR: invalid resolution line '{s}'"
        )))
    };
    let parse_axis = |fields: &mut core::str::SplitAsciiWhitespace<'_>| {
        let (x_axis, reversed) = match fields.next() {
            Some("+X") => (true, false),
            Some("-X") => (true, true),
            Some("-Y") => (false, false),
            Some("+Y") => (false, true),
            _ => return Err(bad_resolution()),
        };
        let length: u32 = fields
            .next()
            .and_then(|value| value.parse().ok())
            .ok_or_else(bad_resolution)?;
        Ok((x_axis, reversed, length))
    };
    let (columns, major_reversed, major) = parse_axis(&mut fields)?;
    let (minor_is_x, minor_reversed, minor) = parse_axis(&mut fields)?;
    if columns == minor_is_x || fields.next().is_some() {
        return Err(bad_resolution());
    }
    let (width, height, reverse_x, reverse_y) = if columns {
        (major, minor, major_reversed, minor_reversed)
    } else {
        (minor, major, minor_reversed, major_reversed)
    };
    Ok((
        width,
        height,
        Orientation {
            columns,
            reverse_x,
            reverse_y,
        },
    ))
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
        correction,
        orientation,
        ..
    } = *header;
    let w = width as usize;
    let h = height as usize;
    let out_bytes = w
        .checked_mul(h)
        .and_then(|px| px.checked_mul(12)) // 3 channels × 4 bytes per f32
        .ok_or_else(|| at!(BitmapError::DimensionsTooLarge { width, height }))?;

    let (line_len, line_count) = orientation.scanline_shape(width, height);
    let (line_len, line_count) = (line_len as usize, line_count as usize);
    let mut out = alloc_util::alloc_zeroed(alloc_pref, true, out_bytes)?;
    let mut pos = offset;
    let mut scanline_buf = alloc_util::alloc_zeroed(alloc_pref, false, line_len * 4)?;

    if orientation.columns {
        let mut column = alloc_util::alloc_zeroed(alloc_pref, true, line_len * 12)?;
        for x in 0..line_count {
            stop.check().map_err(|r| at!(BitmapError::from(r)))?;
            pos = decode_scanline(
                data,
                pos,
                line_len,
                &mut scanline_buf,
                &mut column,
                correction.as_ref(),
                stop,
            )?;
            let x = orient(x, w, orientation.reverse_x);
            for (y, sample) in column.as_chunks::<12>().0.iter().enumerate() {
                if y % 16384 == 0 {
                    stop.check().map_err(|r| at!(BitmapError::from(r)))?;
                }
                let y = orient(y, h, orientation.reverse_y);
                let start = (y * w + x) * 12;
                out[start..start + 12].copy_from_slice(sample);
            }
        }
    } else {
        for row in 0..line_count {
            if row % 16 == 0 {
                stop.check().map_err(|r| at!(BitmapError::from(r)))?;
            }
            let start = orient(row, h, orientation.reverse_y) * w * 12;
            let row_out = &mut out[start..start + w * 12];
            pos = decode_scanline(
                data,
                pos,
                w,
                &mut scanline_buf,
                row_out,
                correction.as_ref(),
                stop,
            )?;
            if orientation.reverse_x {
                row_out.as_chunks_mut::<12>().0.reverse();
            }
        }
    }

    Ok(out)
}

fn orient(index: usize, length: usize, reverse: bool) -> usize {
    if reverse { length - 1 - index } else { index }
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
    correction: Option<&Correction>,
    stop: &dyn Stop,
) -> crate::Result<usize> {
    let pos = decode_scanline_samples(data, pos, w, scanline_buf, row_out, stop)?;
    if let Some(Correction::Components(correction)) = correction {
        for pixel in row_out.as_chunks_mut::<12>().0 {
            for (sample, factor) in pixel.as_chunks_mut::<4>().0.iter_mut().zip(correction) {
                let value = (f64::from(f32::from_ne_bytes(*sample)) / factor) as f32;
                if !value.is_finite() {
                    return Err(at!(BitmapError::InvalidData(
                        "HDR sample exceeds f32 after color or exposure correction".into()
                    )));
                }
                *sample = value.to_ne_bytes();
            }
        }
    } else if let Some(Correction::Xyz(matrix)) = correction {
        for block in row_out.as_chunks_mut::<12>().0.chunks_mut(4096) {
            stop.check()
                .map_err(|reason| at!(BitmapError::from(reason)))?;
            for pixel in block {
                let input = pixel.as_chunks::<4>().0;
                let value = core::array::from_fn(|i| f64::from(f32::from_ne_bytes(input[i])));
                let converted = apply_xyz(matrix, value);
                if converted.iter().any(|v| !v.is_finite()) {
                    return Err(at!(BitmapError::InvalidData(
                        "HDR XYZ sample exceeds f32 after color correction".into()
                    )));
                }
                *pixel = bytemuck::cast(converted);
            }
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
    stop: &dyn Stop,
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
        let scanline = scanline_buf[..w * 4].as_chunks_mut::<4>().0;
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
                    for pixel in &mut scanline[col..col + count] {
                        pixel[ch] = val;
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
                    for (pixel, &val) in scanline[col..col + count]
                        .iter_mut()
                        .zip(&data[pos..pos + count])
                    {
                        pixel[ch] = val;
                    }
                    pos += count;
                    col += count;
                }
            }
        }

        // Convert RGBE to f32 and write directly into output
        rgbe_scanline_to_f32(&scanline_buf[..w * 4], row_out);
    } else {
        let scratch = &mut scanline_buf[..w * 4];
        let (bytes, expanded) = flat_or_old_scanline(
            &data[pos..],
            w,
            Some(scratch.as_chunks_mut::<4>().0),
            || stop.check(),
        )?;
        let samples = if expanded {
            scratch
        } else {
            &data[pos..pos + bytes]
        };
        rgbe_scanline_to_f32(samples, row_out);
        pos += bytes;
    }
    Ok(pos)
}

/// Old Radiance scanlines interleave literal quads and repeats of the last
/// literal. Successive repeat quads contribute higher bytes of the count.
/// Flat rows can still feed the conversion kernel directly from the input.
pub(crate) fn flat_or_old_scanline(
    data: &[u8],
    width: usize,
    mut scratch: Option<&mut [[u8; 4]]>,
    mut check: impl FnMut() -> Result<(), enough::StopReason>,
) -> crate::Result<(usize, bool)> {
    let max_bytes = width.checked_mul(4).ok_or_else(|| {
        at!(BitmapError::InvalidData(
            "HDR scanline size overflow".into()
        ))
    })?;
    // A repeat count uses no more words than the number of pixels it represents.
    let words = data[..data.len().min(max_bytes)].as_chunks::<4>().0;
    let mut start = words.len();
    for (i, block) in words.chunks(16_384).enumerate() {
        if i != 0 {
            check().map_err(|reason| at!(BitmapError::from(reason)))?;
        }
        if let Some(first) = block.iter().position(|quad| quad.starts_with(&[1, 1, 1])) {
            start = i * 16_384 + first;
            break;
        }
    }
    if start == width {
        return Ok((max_bytes, false));
    }
    if start == words.len() {
        return Err(at!(BitmapError::UnexpectedEof));
    }
    if start == 0 {
        return Err(at!(BitmapError::InvalidData(
            "HDR repeat precedes first literal".into()
        )));
    }
    let mut previous = words[start - 1];
    if let Some(out) = scratch.as_deref_mut() {
        out[..start].copy_from_slice(&words[..start]);
    }
    let mut col = start;
    let mut shift = 0;
    for (i, &quad) in words[start..].iter().enumerate() {
        if i % 16_384 == 0 {
            check().map_err(|reason| at!(BitmapError::from(reason)))?;
        }
        let count = if let [1, 1, 1, byte] = quad {
            let count = u32::from(byte).checked_shl(shift).ok_or_else(|| {
                at!(BitmapError::InvalidData(
                    "HDR repeat count is too wide".into()
                ))
            })?;
            shift += 8;
            count as usize
        } else {
            previous = quad;
            shift = 0;
            1
        };
        if count > width - col {
            return Err(at!(BitmapError::InvalidData(
                "HDR repeat overflows scanline".into()
            )));
        }
        if let Some(out) = scratch.as_deref_mut() {
            for block in out[col..col + count].chunks_mut(16_384) {
                if count > 16_384 {
                    check().map_err(|reason| at!(BitmapError::from(reason)))?;
                }
                block.fill(previous);
            }
        }
        col += count;
        if col == width {
            return Ok(((start + i + 1) * 4, true));
        }
    }
    Err(at!(BitmapError::UnexpectedEof))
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

// 2^(e - 136) for each nonzero exponent. Exponents 1 through 9
// are subnormal, with bit weights starting at 2^-149.
static RGBE_SCALE: [f32; 256] = {
    let mut scales = [0.0; 256];
    let mut e = 1;
    while e < scales.len() {
        let bits = if e < 10 {
            1 << (e + 13)
        } else {
            ((e as u32) - 9) << 23
        };
        scales[e] = f32::from_bits(bits);
        e += 1;
    }
    scales
};

/// Convert RGBE (4 bytes) to 3×f32 linear RGB.
pub(crate) fn rgbe_to_f32(r: u8, g: u8, b: u8, e: u8) -> (f32, f32, f32) {
    let scale = RGBE_SCALE[e as usize];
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

    for (&[r, g, b, e], dst) in rgbe
        .as_chunks::<4>()
        .0
        .iter()
        .zip(out.as_chunks_mut::<12>().0)
    {
        let (r, g, b) = rgbe_to_f32(r, g, b, e);
        *dst = bytemuck::cast([r, g, b]);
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
        let (w, h, _) = parse_resolution("-Y 600 +X 800").unwrap();
        assert_eq!(w, 800);
        assert_eq!(h, 600);
    }

    #[test]
    fn parse_resolution_bad() {
        assert!(parse_resolution("+Y 600 -Y 800").is_err());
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
