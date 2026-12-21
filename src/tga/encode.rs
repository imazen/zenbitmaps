//! TGA (Targa) encoder.
//!
//! Writes raw or run-length encoded grayscale and truecolor TGA.
//! Output uses bottom-left origin (TGA default).

use alloc::vec::Vec;
use enough::Stop;

use crate::error::{BitmapError, UnsupportedKind};
use crate::pixel::PixelLayout;

/// Select how TGA stores its scanlines.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[non_exhaustive]
pub enum TgaCompression {
    /// Store each file-order pixel directly.
    #[default]
    Uncompressed,
    /// Write raw and repeated-pixel packets of at most 128 pixels.
    RunLength,
}

/// Encode pixels to TGA format.
///
/// Accepts `Gray8`, `GrayAlpha8`, `Rgb8`, `Rgba8`, `Bgr8`, `Bgra8` input layouts.
/// Both grayscale layouts encode as type 3. RGB layouts encode as type 2.
/// Output uses bottom-left origin (TGA default convention).
pub(crate) fn encode_tga(
    pixels: &[u8],
    width: u32,
    height: u32,
    layout: PixelLayout,
    compression: TgaCompression,
    stop: &dyn Stop,
) -> crate::Result<Vec<u8>> {
    let w = width as usize;
    let h = height as usize;
    let bpp = layout.bytes_per_pixel();

    let expected = w
        .checked_mul(h)
        .and_then(|wh| wh.checked_mul(bpp))
        .ok_or_else(|| whereat::at!(BitmapError::DimensionsTooLarge { width, height }))?;
    if pixels.len() < expected {
        return Err(whereat::at!(BitmapError::BufferTooSmall {
            needed: expected,
            actual: pixels.len(),
        }));
    }

    // Validate width/height fit in u16
    if width > u16::MAX as u32 || height > u16::MAX as u32 {
        return Err(whereat::at!(BitmapError::DimensionsTooLarge {
            width,
            height
        }));
    }

    // Determine output pixel depth and image type
    let (image_type, out_depth, out_bpp): (u8, u8, usize) = match layout {
        PixelLayout::Gray8 => (3, 8, 1),
        PixelLayout::GrayAlpha8 => (3, 16, 2),
        PixelLayout::Rgb8 | PixelLayout::Bgr8 => (2, 24, 3),
        PixelLayout::Rgba8 | PixelLayout::Bgra8 => (2, 32, 4),
        _ => {
            return Err(whereat::at!(BitmapError::UnsupportedVariant(
                UnsupportedKind::Feature,
                alloc::format!(
                    "cannot encode {:?} as TGA (supported: Gray8, GrayAlpha8, Rgb8, Rgba8, Bgr8, Bgra8)",
                    layout
                )
            )));
        }
    };

    // Output size: 18 header + w * h * out_bpp
    let pixel_bytes = w
        .checked_mul(h)
        .and_then(|wh| wh.checked_mul(out_bpp))
        .ok_or_else(|| whereat::at!(BitmapError::DimensionsTooLarge { width, height }))?;
    let total = pixel_bytes
        .checked_add(18)
        .ok_or_else(|| whereat::at!(BitmapError::DimensionsTooLarge { width, height }))?;

    let rle = compression == TgaCompression::RunLength;
    let mut out = Vec::new();
    let initial = if rle { total.min(64 * 1024) } else { total };
    out.try_reserve_exact(initial)
        .map_err(|_| whereat::at!(BitmapError::OutOfMemory("TGA output allocation".into())))?;

    // Write 18-byte TGA header
    out.push(0); // id_length
    out.push(0); // color_map_type
    out.push(if rle { image_type + 8 } else { image_type });
    out.extend_from_slice(&[0, 0]); // color_map_start
    out.extend_from_slice(&[0, 0]); // color_map_length
    out.push(0); // color_map_depth
    out.extend_from_slice(&[0, 0]); // x_origin
    out.extend_from_slice(&[0, 0]); // y_origin
    out.extend_from_slice(&(width as u16).to_le_bytes());
    out.extend_from_slice(&(height as u16).to_le_bytes());
    out.push(out_depth); // pixel_depth
    let alpha_bits = if layout.default_format().layout().order().has_alpha_slot() {
        8
    } else {
        0
    };
    out.push(alpha_bits); // descriptor: alpha bits, origin=bottom-left (bit 5=0)

    stop.check()
        .map_err(|r| whereat::at!(BitmapError::from(r)))?;

    let mut scratch = Vec::new();
    let swizzle = matches!(layout, PixelLayout::Rgb8 | PixelLayout::Rgba8);
    if rle && swizzle {
        scratch.try_reserve_exact(w * bpp).map_err(|_| {
            whereat::at!(BitmapError::OutOfMemory("TGA scanline allocation".into()))
        })?;
    }
    for (row_index, y) in (0..h).rev().enumerate() {
        if row_index % 16 == 0 {
            stop.check()
                .map_err(|r| whereat::at!(BitmapError::from(r)))?;
        }
        let start = y * w * bpp;
        let row = &pixels[start..start + w * bpp];
        if rle {
            let native = if swizzle {
                scratch.clear();
                scratch.extend_from_slice(row);
                swap_color_channels(&mut scratch, bpp);
                scratch.as_slice()
            } else {
                row
            };
            out.try_reserve(native.len() + w)
                .map_err(|_| whereat::at!(BitmapError::OutOfMemory("TGA RLE allocation".into())))?;
            write_rle_row(native, bpp, &mut out);
        } else {
            let start = out.len();
            out.extend_from_slice(row);
            if swizzle {
                swap_color_channels(&mut out[start..], bpp);
            }
        }
    }

    Ok(out)
}

fn swap_color_channels(row: &mut [u8], bpp: usize) {
    if bpp == 3 {
        crate::swizzle::swap_rb_3(row);
    } else {
        crate::swizzle::swap_rb_4(row);
    }
}

pub(crate) fn rle_row_len(mut row: &[u8], bpp: usize) -> usize {
    let mut len = 0usize;
    while !row.is_empty() {
        let limit = row.len().min(128 * bpp);
        let pixel = &row[..bpp];
        let repeat = row[..limit]
            .chunks_exact(bpp)
            .take_while(|p| *p == pixel)
            .count();
        let consumed = if repeat > 1 {
            len += 1 + bpp;
            repeat * bpp
        } else {
            let mut end = bpp;
            while end < limit {
                let pair_end = end + 2 * bpp;
                if pair_end <= row.len() && row[end..end + bpp] == row[end + bpp..pair_end] {
                    break;
                }
                end += bpp;
            }
            len += 1 + end;
            end
        };
        row = &row[consumed..];
    }
    len
}

pub(crate) fn write_rle_row(mut row: &[u8], bpp: usize, output: &mut Vec<u8>) {
    while !row.is_empty() {
        let limit = row.len().min(128 * bpp);
        let pixel = &row[..bpp];
        let repeat = row[..limit]
            .chunks_exact(bpp)
            .take_while(|p| *p == pixel)
            .count();
        let consumed = if repeat > 1 {
            output.push(0x80 | (repeat - 1) as u8);
            output.extend_from_slice(pixel);
            repeat * bpp
        } else {
            let mut end = bpp;
            while end < limit {
                let pair_end = end + 2 * bpp;
                if pair_end <= row.len() && row[end..end + bpp] == row[end + bpp..pair_end] {
                    break;
                }
                end += bpp;
            }
            output.push((end / bpp - 1) as u8);
            output.extend_from_slice(&row[..end]);
            end
        };
        row = &row[consumed..];
    }
}
