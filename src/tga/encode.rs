//! TGA (Targa) encoder.
//!
//! Writes uncompressed TGA (type 2 for RGB/RGBA, type 3 for grayscale).
//! Output uses bottom-left origin (TGA default).

use alloc::vec::Vec;
use enough::Stop;

use crate::error::{BitmapError, UnsupportedKind};
use crate::pixel::PixelLayout;

/// Encode pixels to uncompressed TGA format.
///
/// Accepts `Gray8`, `GrayAlpha8`, `Rgb8`, `Rgba8`, `Bgr8`, `Bgra8` input layouts.
/// Both grayscale layouts encode as type 3. RGB layouts encode as type 2.
/// Output uses bottom-left origin (TGA default convention).
pub(crate) fn encode_tga(
    pixels: &[u8],
    width: u32,
    height: u32,
    layout: PixelLayout,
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

    let mut out = Vec::with_capacity(total);

    // Write 18-byte TGA header
    out.push(0); // id_length
    out.push(0); // color_map_type
    out.push(image_type);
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

    // Write pixel data bottom-to-top (TGA default origin is bottom-left)
    for y_inv in 0..h {
        let y = h - 1 - y_inv;
        if y_inv % 16 == 0 {
            stop.check()
                .map_err(|r| whereat::at!(BitmapError::from(r)))?;
        }
        let row_start = y * w * bpp;

        match layout {
            PixelLayout::Gray8
            | PixelLayout::GrayAlpha8
            | PixelLayout::Bgr8
            | PixelLayout::Bgra8 => {
                out.extend_from_slice(&pixels[row_start..row_start + w * bpp]);
            }
            PixelLayout::Rgb8 => {
                // RGB → BGR
                let start = out.len();
                out.extend_from_slice(&pixels[row_start..row_start + w * 3]);
                crate::swizzle::swap_rb_3(&mut out[start..]);
            }
            PixelLayout::Rgba8 => {
                // RGBA → BGRA
                let start = out.len();
                out.extend_from_slice(&pixels[row_start..row_start + w * 4]);
                crate::swizzle::swap_rb_4(&mut out[start..]);
            }
            _ => unreachable!(), // validated above
        }
    }

    Ok(out)
}
