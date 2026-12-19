//! TGA (Targa) decoder.
//!
//! From-scratch implementation of the TGA 2.0 specification.
//! Supports uncompressed and RLE-compressed truecolor, grayscale,
//! and color-mapped images at 8, 15, 16, 24, and 32 bits per pixel.

use alloc::vec::Vec;
use enough::Stop;

use crate::alloc_util::{self, AllocPref};
use crate::error::{BitmapError, UnsupportedKind};
use crate::pixel::PixelLayout;

/// Parsed TGA header (18 bytes, little-endian).
#[derive(Clone, Debug)]
#[allow(dead_code)] // x_origin, y_origin are part of the TGA spec
pub(crate) struct TgaHeader {
    pub id_length: u8,
    pub color_map_type: u8,
    pub image_type: u8,
    pub color_map_start: u16,
    pub color_map_length: u16,
    pub color_map_depth: u8,
    pub x_origin: u16,
    pub y_origin: u16,
    pub width: u16,
    pub height: u16,
    pub pixel_depth: u8,
    pub descriptor: u8,
}

impl TgaHeader {
    /// Number of alpha/attribute bits (descriptor bits 0-3).
    pub(crate) fn alpha_bits(&self) -> u8 {
        self.descriptor & 0x0F
    }

    /// Whether the image origin is top-to-bottom (bit 5 of descriptor).
    pub(crate) fn is_top_to_bottom(&self) -> bool {
        self.descriptor & 0x20 != 0
    }

    /// Whether the image origin is right-to-left (bit 4 of descriptor).
    pub(crate) fn is_right_to_left(&self) -> bool {
        self.descriptor & 0x10 != 0
    }

    pub(crate) fn interleave(&self) -> usize {
        1 << (self.descriptor >> 6)
    }

    /// Whether this is an RLE-compressed image type.
    pub(crate) fn is_rle(&self) -> bool {
        matches!(self.image_type, 9..=11)
    }

    /// Bytes per source pixel in the TGA file.
    pub(crate) fn src_bpp(&self) -> usize {
        match self.pixel_depth {
            8 => 1,
            15 | 16 => 2,
            24 => 3,
            32 => 4,
            _ => unreachable!(),
        }
    }

    /// Decoded output layout and channel count.
    pub(crate) fn output_layout(&self) -> (PixelLayout, usize) {
        if self.is_grayscale() {
            if self.pixel_depth == 16 {
                (PixelLayout::GrayAlpha8, 2)
            } else {
                (PixelLayout::Gray8, 1)
            }
        } else if self.pixel_depth == 32
            || (self.is_color_mapped() && self.color_map_depth == 32)
            || self.alpha_bits() > 0
        {
            (PixelLayout::Rgba8, 4)
        } else {
            (PixelLayout::Rgb8, 3)
        }
    }

    /// Offset where pixel data starts (after header, image ID, and optional color map),
    /// and the byte range of the color map if present.
    #[cfg(feature = "zencodec")]
    pub(crate) fn color_map_span(&self) -> crate::Result<(Option<core::ops::Range<usize>>, usize)> {
        let pixel_data_offset = 18 + self.id_length as usize;
        if self.color_map_type == 1 {
            let entry_bytes = match self.color_map_depth {
                15 | 16 => 2,
                24 => 3,
                32 => 4,
                _ => {
                    return Err(whereat::at!(BitmapError::UnsupportedVariant(
                        UnsupportedKind::Feature,
                        alloc::format!(
                            "TGA color_map_depth {} not supported",
                            self.color_map_depth
                        )
                    )));
                }
            };
            let map_size = (self.color_map_length as usize)
                .checked_mul(entry_bytes)
                .ok_or_else(|| {
                    whereat::at!(BitmapError::InvalidHeader("color map size overflow".into()))
                })?;
            let map_end = pixel_data_offset
                .checked_add(map_size)
                .ok_or_else(|| whereat::at!(BitmapError::UnexpectedEof))?;
            Ok((Some(pixel_data_offset..map_end), map_end))
        } else {
            Ok((None, pixel_data_offset))
        }
    }

    /// Whether this is a color-mapped image type.
    pub(crate) fn is_color_mapped(&self) -> bool {
        matches!(self.image_type, 1 | 9)
    }

    /// Whether this is a grayscale image type.
    pub(crate) fn is_grayscale(&self) -> bool {
        matches!(self.image_type, 3 | 11)
    }
}

/// Map file-order rows to origin-relative rows in each legacy interleave group.
pub(super) fn origin_row(height: usize, step: usize, mut file_y: usize) -> usize {
    if step == 1 {
        return file_y;
    }
    for group in 0..step.min(height) {
        let count = (height - group).div_ceil(step);
        if file_y < count {
            return group + file_y * step;
        }
        file_y -= count;
    }
    unreachable!("validated TGA row index")
}

/// Parse and validate the 18-byte TGA header.
pub(crate) fn parse_header(data: &[u8]) -> crate::Result<TgaHeader> {
    if data.len() < 18 {
        return Err(whereat::at!(BitmapError::UnexpectedEof));
    }

    let header = TgaHeader {
        id_length: data[0],
        color_map_type: data[1],
        image_type: data[2],
        color_map_start: u16::from_le_bytes([data[3], data[4]]),
        color_map_length: u16::from_le_bytes([data[5], data[6]]),
        color_map_depth: data[7],
        x_origin: u16::from_le_bytes([data[8], data[9]]),
        y_origin: u16::from_le_bytes([data[10], data[11]]),
        width: u16::from_le_bytes([data[12], data[13]]),
        height: u16::from_le_bytes([data[14], data[15]]),
        pixel_depth: data[16],
        descriptor: data[17],
    };

    // Validate image type
    if header.interleave() > 4
        || (header.interleave() != 1 && data.ends_with(super::extension::SIGNATURE))
    {
        return Err(whereat::at!(BitmapError::InvalidHeader(
            "reserved TGA interleave bits".into(),
        )));
    }

    if !matches!(header.image_type, 1 | 2 | 3 | 9 | 10 | 11) {
        return Err(whereat::at!(BitmapError::UnsupportedVariant(
            UnsupportedKind::Type,
            alloc::format!("TGA image type {} is not supported", header.image_type)
        )));
    }

    // Validate dimensions
    if header.width == 0 {
        return Err(whereat::at!(BitmapError::InvalidHeader(
            "TGA width is zero".into()
        )));
    }
    if header.height == 0 {
        return Err(whereat::at!(BitmapError::InvalidHeader(
            "TGA height is zero".into()
        )));
    }

    // Validate color map type
    if header.color_map_type > 1 {
        return Err(whereat::at!(BitmapError::InvalidHeader(alloc::format!(
            "TGA color_map_type {} is invalid (must be 0 or 1)",
            header.color_map_type
        ))));
    }

    // Color-mapped images must have a color map
    if header.is_color_mapped() && header.color_map_type != 1 {
        return Err(whereat::at!(BitmapError::InvalidHeader(
            "TGA color-mapped image must have color_map_type=1".into()
        )));
    }

    // Validate pixel depth
    match header.image_type {
        1 | 9 => {
            if !matches!(header.pixel_depth, 8 | 16) {
                return Err(whereat::at!(BitmapError::UnsupportedVariant(
                    UnsupportedKind::Feature,
                    alloc::format!(
                        "TGA color-mapped pixel_depth {} not supported (expected 8 or 16)",
                        header.pixel_depth
                    )
                )));
            }
            // Palette entry depth
            if !matches!(header.color_map_depth, 15 | 16 | 24 | 32) {
                return Err(whereat::at!(BitmapError::UnsupportedVariant(
                    UnsupportedKind::Feature,
                    alloc::format!(
                        "TGA color_map_depth {} not supported (must be 15, 16, 24, or 32)",
                        header.color_map_depth
                    )
                )));
            }
        }
        2 | 10 => {
            // Truecolor
            if !matches!(header.pixel_depth, 15 | 16 | 24 | 32) {
                return Err(whereat::at!(BitmapError::UnsupportedVariant(
                    UnsupportedKind::Feature,
                    alloc::format!(
                        "TGA truecolor pixel_depth {} not supported (must be 15, 16, 24, or 32)",
                        header.pixel_depth
                    )
                )));
            }
        }
        3 | 11 => {
            if header.pixel_depth != 8 && (header.pixel_depth, header.alpha_bits()) != (16, 8) {
                return Err(whereat::at!(BitmapError::UnsupportedVariant(
                    UnsupportedKind::Feature,
                    alloc::format!(
                        "TGA grayscale pixel_depth {} not supported (expected 8-bit gray or gray plus 8-bit alpha)",
                        header.pixel_depth
                    )
                )));
            }
        }
        _ => unreachable!(), // already validated above
    }

    Ok(header)
}

/// Decode TGA pixel data to RGB8, RGBA8, or Gray8.
pub(crate) fn decode_pixels(
    data: &[u8],
    header: &TgaHeader,
    alloc_pref: AllocPref,
    stop: &dyn Stop,
) -> crate::Result<(Vec<u8>, PixelLayout)> {
    let w = header.width as usize;
    let h = header.height as usize;

    // Skip past header and image ID
    let pixel_data_offset = 18 + header.id_length as usize;

    // Parse color map if present
    let (color_map, color_map_end) = if header.color_map_type == 1 {
        let entry_bytes = match header.color_map_depth {
            15 | 16 => 2,
            24 => 3,
            32 => 4,
            _ => {
                return Err(whereat::at!(BitmapError::UnsupportedVariant(
                    UnsupportedKind::Feature,
                    alloc::format!(
                        "TGA color_map_depth {} not supported",
                        header.color_map_depth
                    )
                )));
            }
        };
        let map_size = (header.color_map_length as usize)
            .checked_mul(entry_bytes)
            .ok_or_else(|| {
                whereat::at!(BitmapError::InvalidHeader("color map size overflow".into()))
            })?;
        let map_start = pixel_data_offset;
        let map_end = map_start
            .checked_add(map_size)
            .ok_or_else(|| whereat::at!(BitmapError::UnexpectedEof))?;
        if data.len() < map_end {
            return Err(whereat::at!(BitmapError::UnexpectedEof));
        }
        (Some(&data[map_start..map_end]), map_end)
    } else {
        (None, pixel_data_offset)
    };

    let pixel_data = data
        .get(color_map_end..)
        .ok_or_else(|| whereat::at!(BitmapError::UnexpectedEof))?;

    let (layout, out_channels) = header.output_layout();

    let pixel_count = w.checked_mul(h).ok_or_else(|| {
        whereat::at!(BitmapError::DimensionsTooLarge {
            width: header.width as u32,
            height: header.height as u32,
        })
    })?;
    let out_size = pixel_count.checked_mul(out_channels).ok_or_else(|| {
        whereat::at!(BitmapError::DimensionsTooLarge {
            width: header.width as u32,
            height: header.height as u32,
        })
    })?;

    let src_bpp = header.src_bpp();
    if !header.is_rle()
        && !header.is_right_to_left()
        && header.interleave() == 1
        && src_bpp == out_channels
        && matches!(header.pixel_depth, 24 | 32)
    {
        let bytes = pixel_data
            .get(..out_size)
            .ok_or_else(|| whereat::at!(BitmapError::UnexpectedEof))?;
        // Gather a display-order strip, then swizzle all its samples at once.
        let row_bytes = w * src_bpp;
        let top_down = header.is_top_to_bottom();
        let mut out = alloc_util::vec_with_capacity(alloc_pref, true, out_size)?;
        for first in (0..h).step_by(16) {
            stop.check()
                .map_err(|reason| whereat::at!(BitmapError::from(reason)))?;
            let start = out.len();
            let end = (first + 16).min(h);
            if top_down {
                out.extend_from_slice(&bytes[first * row_bytes..end * row_bytes]);
            } else {
                let strip = &bytes[(h - end) * row_bytes..(h - first) * row_bytes];
                for row in strip.chunks_exact(row_bytes).rev() {
                    out.extend_from_slice(row);
                }
            }
            if src_bpp == 3 {
                crate::swizzle::swap_rb_3(&mut out[start..]);
            } else {
                crate::swizzle::swap_rb_4(&mut out[start..]);
            }
        }
        return Ok((out, layout));
    }

    // Output buffer sized from the (untrusted) header dimensions → default
    // fallible.
    let mut out = alloc_util::alloc_zeroed(alloc_pref, true, out_size)?;

    if header.is_rle() {
        decode_rle(
            pixel_data,
            &mut out,
            header,
            src_bpp,
            out_channels,
            color_map,
            stop,
        )?;
        if header.interleave() != 1 {
            deinterleave_rows(&mut out, w * out_channels, h, header.interleave(), stop)?;
        }
        if header.is_right_to_left() {
            flip_horizontal(&mut out, w, h, out_channels);
        }
        if !header.is_top_to_bottom() {
            flip_rows(&mut out, w, h, out_channels);
        }
    } else {
        decode_raw(
            pixel_data,
            &mut out,
            header,
            src_bpp,
            out_channels,
            color_map,
            stop,
        )?;
    }

    Ok((out, layout))
}

/// Decode uncompressed pixel data.
fn decode_raw(
    pixel_data: &[u8],
    out: &mut [u8],
    header: &TgaHeader,
    src_bpp: usize,
    out_channels: usize,
    color_map: Option<&[u8]>,
    stop: &dyn Stop,
) -> crate::Result<()> {
    let w = header.width as usize;
    let h = header.height as usize;
    let row_bytes = w.checked_mul(src_bpp).ok_or_else(|| {
        whereat::at!(BitmapError::DimensionsTooLarge {
            width: header.width as u32,
            height: header.height as u32,
        })
    })?;

    let total_src_bytes = row_bytes.checked_mul(h).ok_or_else(|| {
        whereat::at!(BitmapError::DimensionsTooLarge {
            width: header.width as u32,
            height: header.height as u32,
        })
    })?;

    if pixel_data.len() < total_src_bytes {
        return Err(whereat::at!(BitmapError::UnexpectedEof));
    }

    let dst_stride = w * out_channels;
    let top_down = header.is_top_to_bottom();
    for (y, src) in pixel_data[..total_src_bytes]
        .chunks_exact(row_bytes)
        .enumerate()
    {
        if y % 16 == 0 {
            stop.check()
                .map_err(|r| whereat::at!(BitmapError::from(r)))?;
        }
        let y = origin_row(h, header.interleave(), y);
        let dst_start = if top_down { y } else { h - 1 - y } * dst_stride;
        decode_raw_row_into(
            src,
            &mut out[dst_start..dst_start + dst_stride],
            header,
            src_bpp,
            out_channels,
            color_map,
        )?;
    }

    Ok(())
}

fn deinterleave_rows(
    pixels: &mut [u8],
    stride: usize,
    height: usize,
    step: usize,
    stop: &dyn Stop,
) -> crate::Result<()> {
    let mut visited = alloc_util::alloc_zeroed(AllocPref::CodecDefault, true, height)?;
    for start in 0..height {
        if visited[start] != 0 {
            continue;
        }
        let mut source = start;
        loop {
            stop.check()
                .map_err(|reason| whereat::at!(BitmapError::from(reason)))?;
            visited[source] = 1;
            let target = origin_row(height, step, source);
            if target == start {
                break;
            }
            let (first, second) = if start < target {
                (start, target)
            } else {
                (target, start)
            };
            let (left, right) = pixels.split_at_mut(second * stride);
            left[first * stride..(first + 1) * stride].swap_with_slice(&mut right[..stride]);
            source = target;
        }
    }
    Ok(())
}

/// Decode RLE-compressed pixel data.
fn decode_rle(
    pixel_data: &[u8],
    out: &mut [u8],
    header: &TgaHeader,
    src_bpp: usize,
    out_channels: usize,
    color_map: Option<&[u8]>,
    stop: &dyn Stop,
) -> crate::Result<()> {
    let w = header.width as usize;
    let h = header.height as usize;
    let total_pixels = w * h;
    let mut src_pos = 0;
    let mut pixel_idx = 0;

    while pixel_idx < total_pixels {
        if pixel_idx % (w * 16) == 0 {
            stop.check()
                .map_err(|r| whereat::at!(BitmapError::from(r)))?;
        }

        if src_pos >= pixel_data.len() {
            return Err(whereat::at!(BitmapError::UnexpectedEof));
        }

        let packet_header = pixel_data[src_pos];
        src_pos += 1;

        let run_count = (packet_header & 0x7F) as usize + 1;
        let is_rle_packet = packet_header & 0x80 != 0;

        if pixel_idx + run_count > total_pixels {
            return Err(whereat::at!(BitmapError::InvalidData(
                "TGA RLE packet exceeds image bounds".into()
            )));
        }

        if is_rle_packet {
            // Run-length packet: one pixel value repeated
            if src_pos + src_bpp > pixel_data.len() {
                return Err(whereat::at!(BitmapError::UnexpectedEof));
            }
            let src = &pixel_data[src_pos..src_pos + src_bpp];
            src_pos += src_bpp;

            // Convert the single pixel once
            let mut converted = [0u8; 4];
            convert_pixel(src, &mut converted[..out_channels], header, color_map)?;

            for _ in 0..run_count {
                let dst_off = pixel_idx * out_channels;
                out[dst_off..dst_off + out_channels].copy_from_slice(&converted[..out_channels]);
                pixel_idx += 1;
            }
        } else {
            // Raw packet: run_count literal pixels
            let needed = run_count
                .checked_mul(src_bpp)
                .ok_or_else(|| whereat::at!(BitmapError::UnexpectedEof))?;
            if src_pos + needed > pixel_data.len() {
                return Err(whereat::at!(BitmapError::UnexpectedEof));
            }

            for _ in 0..run_count {
                let src = &pixel_data[src_pos..src_pos + src_bpp];
                src_pos += src_bpp;
                let dst_off = pixel_idx * out_channels;
                convert_pixel(
                    src,
                    &mut out[dst_off..dst_off + out_channels],
                    header,
                    color_map,
                )?;
                pixel_idx += 1;
            }
        }
    }

    Ok(())
}

/// Convert a single source pixel to the output format.
///
/// Handles BGR→RGB swizzle, 16-bit 5-5-5 expansion, grayscale passthrough,
/// and color map lookup.
fn convert_pixel(
    src: &[u8],
    dst: &mut [u8],
    header: &TgaHeader,
    color_map: Option<&[u8]>,
) -> crate::Result<()> {
    if header.is_color_mapped() {
        let index = match src {
            [lo, hi] => usize::from(u16::from_le_bytes([*lo, *hi])),
            _ => usize::from(src[0]),
        };
        let map = color_map.ok_or_else(|| {
            whereat::at!(BitmapError::InvalidData(
                "color-mapped image has no color map".into()
            ))
        })?;

        let adjusted_index = index
            .checked_sub(header.color_map_start as usize)
            .ok_or_else(|| {
                whereat::at!(BitmapError::InvalidData(alloc::format!(
                    "palette index {index} is below color_map_start {}",
                    header.color_map_start
                )))
            })?;

        let entry_bytes: usize = match header.color_map_depth {
            15 | 16 => 2,
            24 => 3,
            32 => 4,
            _ => unreachable!(),
        };

        let entry_offset = adjusted_index
            .checked_mul(entry_bytes)
            .ok_or_else(|| whereat::at!(BitmapError::UnexpectedEof))?;
        if entry_offset + entry_bytes > map.len() {
            return Err(whereat::at!(BitmapError::InvalidData(alloc::format!(
                "palette index {index} out of range"
            ))));
        }

        let entry = &map[entry_offset..entry_offset + entry_bytes];
        convert_color(entry, dst, header.color_map_depth);
    } else if header.is_grayscale() {
        dst.copy_from_slice(src);
    } else {
        convert_color(src, dst, header.pixel_depth);
    }

    Ok(())
}

/// Convert a BGR/BGRA/16-bit color value to RGB/RGBA.
fn convert_color(src: &[u8], dst: &mut [u8], depth: u8) {
    match depth {
        15 | 16 => {
            // 5-5-5 packed: bit layout ARRRRRGG GGGBBBBB (little-endian stored as low, high)
            let val = u16::from_le_bytes([src[0], src[1]]);
            let r5 = ((val >> 10) & 0x1F) as u8;
            let g5 = ((val >> 5) & 0x1F) as u8;
            let b5 = (val & 0x1F) as u8;
            // Scale 5-bit to 8-bit: val * 255 / 31
            dst[0] = ((r5 as u16 * 255 + 15) / 31) as u8;
            dst[1] = ((g5 as u16 * 255 + 15) / 31) as u8;
            dst[2] = ((b5 as u16 * 255 + 15) / 31) as u8;
            if dst.len() >= 4 {
                // Alpha from bit 15 (only meaningful for 16-bit with alpha)
                dst[3] = if val & 0x8000 != 0 { 255 } else { 0 };
            }
        }
        24 => {
            // BGR → RGB
            dst[0] = src[2];
            dst[1] = src[1];
            dst[2] = src[0];
        }
        32 => {
            // BGRA → RGBA
            dst[0] = src[2];
            dst[1] = src[1];
            dst[2] = src[0];
            if dst.len() >= 4 {
                dst[3] = src[3];
            }
        }
        _ => unreachable!(),
    }
}

/// Flip all rows vertically (bottom-to-top ↔ top-to-bottom).
fn flip_rows(buf: &mut [u8], w: usize, h: usize, channels: usize) {
    let row_bytes = w * channels;
    let mut top = 0;
    let mut bot = (h - 1) * row_bytes;
    while top < bot {
        // Swap rows by byte range
        for i in 0..row_bytes {
            buf.swap(top + i, bot + i);
        }
        top += row_bytes;
        bot -= row_bytes;
    }
}

/// Flip a single row horizontally in place (right-to-left → left-to-right).
pub(crate) fn flip_horizontal_row(row: &mut [u8], w: usize, channels: usize) {
    let mut left = 0;
    let mut right = w.saturating_sub(1) * channels;
    while left < right {
        for c in 0..channels {
            row.swap(left + c, right + c);
        }
        left += channels;
        right -= channels;
    }
}

/// Decode one uncompressed TGA row (`w * src_bpp` bytes) directly into `dst_row`
/// (`w * out_channels` bytes), applying horizontal flip if `header.is_right_to_left()`.
pub(crate) fn decode_raw_row_into(
    src_row: &[u8],
    dst_row: &mut [u8],
    header: &TgaHeader,
    src_bpp: usize,
    out_channels: usize,
    color_map: Option<&[u8]>,
) -> crate::Result<()> {
    let w = header.width as usize;
    if header.is_grayscale() {
        let bytes = w * out_channels;
        dst_row[..bytes].copy_from_slice(&src_row[..bytes]);
    } else if !header.is_color_mapped()
        && src_bpp == out_channels
        && matches!(header.pixel_depth, 24 | 32)
    {
        if out_channels == 3 {
            crate::swizzle::bgr_to_rgb_into(&src_row[..w * 3], &mut dst_row[..w * 3]);
        } else {
            crate::swizzle::swap_rb_4_into(&src_row[..w * 4], &mut dst_row[..w * 4]);
        }
    } else {
        for x in 0..w {
            let src = &src_row[x * src_bpp..(x + 1) * src_bpp];
            let dst = &mut dst_row[x * out_channels..(x + 1) * out_channels];
            convert_pixel(src, dst, header, color_map)?;
        }
    }
    if header.is_right_to_left() {
        flip_horizontal_row(&mut dst_row[..w * out_channels], w, out_channels);
    }
    Ok(())
}

/// Stateful row-by-row TGA RLE decoder (supports packets crossing scanline
/// boundaries, zero allocations per row/strip).
#[cfg(feature = "zencodec")]
pub(crate) struct TgaRleRowDecoder {
    pending_rle_count: usize,
    pending_rle_pixel: [u8; 4],
    pending_raw_count: usize,
    pixels_emitted: usize,
    total_pixels: usize,
}

#[cfg(feature = "zencodec")]
impl TgaRleRowDecoder {
    pub(crate) fn new(width: u32, height: u32) -> crate::Result<Self> {
        let total_pixels = (width as usize)
            .checked_mul(height as usize)
            .ok_or_else(|| whereat::at!(BitmapError::DimensionsTooLarge { width, height }))?;
        Ok(Self {
            pending_rle_count: 0,
            pending_rle_pixel: [0u8; 4],
            pending_raw_count: 0,
            pixels_emitted: 0,
            total_pixels,
        })
    }

    /// Decode one full scanline (`header.width` pixels) from `src` directly into
    /// `dst_row`, returning the number of bytes consumed from `src`.
    ///
    /// Completing one row never needs more than `header.width * (1 + src_bpp)` bytes.
    pub(crate) fn decode_row_into(
        &mut self,
        src: &[u8],
        dst_row: &mut [u8],
        header: &TgaHeader,
        src_bpp: usize,
        out_channels: usize,
        color_map: Option<&[u8]>,
    ) -> crate::Result<usize> {
        let w = header.width as usize;
        let mut src_pos = 0usize;
        let mut x = 0usize;

        while x < w {
            if self.pending_rle_count > 0 {
                let take = self.pending_rle_count.min(w - x);
                let px = &self.pending_rle_pixel[..out_channels];
                for i in 0..take {
                    let off = (x + i) * out_channels;
                    dst_row[off..off + out_channels].copy_from_slice(px);
                }
                self.pending_rle_count -= take;
                x += take;
                continue;
            }
            if self.pending_raw_count > 0 {
                let take = self.pending_raw_count.min(w - x);
                let needed = take * src_bpp;
                if src_pos + needed > src.len() {
                    return Err(whereat::at!(BitmapError::UnexpectedEof));
                }
                for i in 0..take {
                    let s = &src[src_pos..src_pos + src_bpp];
                    src_pos += src_bpp;
                    let off = (x + i) * out_channels;
                    convert_pixel(s, &mut dst_row[off..off + out_channels], header, color_map)?;
                }
                self.pending_raw_count -= take;
                x += take;
                continue;
            }

            if src_pos >= src.len() {
                return Err(whereat::at!(BitmapError::UnexpectedEof));
            }
            let packet_header = src[src_pos];
            src_pos += 1;

            let run_count = (packet_header & 0x7F) as usize + 1;
            let is_rle_packet = packet_header & 0x80 != 0;

            if self.pixels_emitted + run_count > self.total_pixels {
                return Err(whereat::at!(BitmapError::InvalidData(
                    "TGA RLE packet exceeds image bounds".into()
                )));
            }
            self.pixels_emitted += run_count;

            if is_rle_packet {
                if src_pos + src_bpp > src.len() {
                    return Err(whereat::at!(BitmapError::UnexpectedEof));
                }
                let s = &src[src_pos..src_pos + src_bpp];
                src_pos += src_bpp;
                let mut converted = [0u8; 4];
                convert_pixel(s, &mut converted[..out_channels], header, color_map)?;
                self.pending_rle_pixel = converted;
                self.pending_rle_count = run_count;
            } else {
                self.pending_raw_count = run_count;
            }
        }

        if header.is_right_to_left() {
            flip_horizontal_row(&mut dst_row[..w * out_channels], w, out_channels);
        }
        Ok(src_pos)
    }
}

/// Flip each row horizontally (right-to-left → left-to-right).
fn flip_horizontal(buf: &mut [u8], w: usize, h: usize, channels: usize) {
    let row_bytes = w * channels;
    for y in 0..h {
        let row_start = y * row_bytes;
        let mut left = 0;
        let mut right = (w - 1) * channels;
        while left < right {
            for c in 0..channels {
                buf.swap(row_start + left + c, row_start + right + c);
            }
            left += channels;
            right -= channels;
        }
    }
}
