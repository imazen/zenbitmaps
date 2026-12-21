//! QOI encoder.
//!
//! Uses the vendored QOI core ([`crate::qoi::rapid_qoi`]) for encoding.

use alloc::vec::Vec;
use enough::Stop;

use crate::error::{BitmapError, UnsupportedKind};
use crate::pixel::PixelLayout;
use crate::qoi::rapid_qoi;

/// Encode pixels as QOI format while enforcing `limits.max_memory_bytes`
/// against live buffers (`live_bytes` already held by caller + any swizzle
/// buffer + output `Vec` capacity) before every allocation.
#[allow(clippy::too_many_arguments)]
pub(crate) fn encode_qoi_with_limits(
    pixels: &[u8],
    width: u32,
    height: u32,
    layout: PixelLayout,
    linear: bool,
    live_bytes: usize,
    limits: Option<&crate::Limits>,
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

    stop.check()
        .map_err(|r| whereat::at!(BitmapError::from(r)))?;

    let swizzle_bytes = match layout {
        PixelLayout::Rgb8 | PixelLayout::Rgba8 => 0,
        PixelLayout::Bgr8 | PixelLayout::Bgra8 | PixelLayout::Bgrx8 => expected,
        _ => {
            return Err(whereat::at!(BitmapError::UnsupportedVariant(
                UnsupportedKind::Feature,
                alloc::format!(
                    "cannot encode {layout:?} as QOI (supported: Rgb8, Rgba8, Bgr8, Bgra8)"
                )
            )));
        }
    };
    // Any non-empty QOI file is at least 14-byte header + 1-byte op + 8-byte trailer = 23 bytes.
    let min_qoi = if w > 0 && h > 0 { 23usize } else { 22usize };
    crate::limits::check_encode_memory(
        live_bytes
            .saturating_add(swizzle_bytes)
            .saturating_add(min_qoi),
        limits,
    )?;

    let qoi_pixels = match layout {
        PixelLayout::Rgb8 | PixelLayout::Rgba8 => None,
        PixelLayout::Bgr8 => {
            stop.check()
                .map_err(|r| whereat::at!(BitmapError::from(r)))?;
            let mut rgb = Vec::new();
            rgb.try_reserve_exact(expected)
                .map_err(|_| whereat::at!(BitmapError::OutOfMemory("QOI swizzle buffer".into())))?;
            rgb.extend_from_slice(&pixels[..expected]);
            crate::swizzle::swap_rb_3(&mut rgb);
            Some(rgb)
        }
        PixelLayout::Bgra8 => {
            stop.check()
                .map_err(|r| whereat::at!(BitmapError::from(r)))?;
            let mut rgba = Vec::new();
            rgba.try_reserve_exact(expected)
                .map_err(|_| whereat::at!(BitmapError::OutOfMemory("QOI swizzle buffer".into())))?;
            rgba.extend_from_slice(&pixels[..expected]);
            crate::swizzle::swap_rb_4(&mut rgba);
            Some(rgba)
        }
        PixelLayout::Bgrx8 => {
            stop.check()
                .map_err(|r| whereat::at!(BitmapError::from(r)))?;
            let mut rgba = Vec::new();
            rgba.try_reserve_exact(expected)
                .map_err(|_| whereat::at!(BitmapError::OutOfMemory("QOI swizzle buffer".into())))?;
            rgba.extend_from_slice(&pixels[..expected]);
            crate::swizzle::swap_rb_4(&mut rgba);
            for pixel in rgba.as_chunks_mut::<4>().0.iter_mut() {
                pixel[3] = 255;
            }
            Some(rgba)
        }
        _ => unreachable!(),
    };

    let colors = rapid_qoi::Colors::from_flags(bpp == 4, linear);
    let qoi = rapid_qoi::Qoi {
        width,
        height,
        colors,
    };

    let encode_data = qoi_pixels.as_deref().unwrap_or(&pixels[..expected]);
    let used = live_bytes.saturating_add(qoi_pixels.as_ref().map_or(0, Vec::capacity));
    if let Some(max) = limits.and_then(|l| l.max_memory_bytes) {
        let Some(avail_u64) = max.checked_sub(used as u64) else {
            return Err(whereat::at!(BitmapError::LimitExceeded(alloc::format!(
                "encode memory {used} bytes exceeds memory limit {max}"
            ))));
        };
        if avail_u64 < min_qoi as u64 {
            return Err(whereat::at!(BitmapError::LimitExceeded(alloc::format!(
                "encode memory {} bytes exceeds memory limit {max}",
                (used as u64).saturating_add(min_qoi as u64)
            ))));
        }
        let avail = usize::try_from(avail_u64).unwrap_or(usize::MAX);
        let alloc_len = qoi.encoded_size_limit().min(avail);
        let mut output = bytemuck::allocation::try_zeroed_vec(alloc_len)
            .map_err(|_| whereat::at!(BitmapError::OutOfMemory("QOI output buffer".into())))?;
        match qoi.encode(encode_data, &mut output) {
            Ok(size) => {
                output.truncate(size);
                Ok(output)
            }
            Err(rapid_qoi::EncodeError::OutputIsTooSmall) => {
                Err(whereat::at!(BitmapError::LimitExceeded(alloc::format!(
                    "QOI encode output exceeds memory limit {max}"
                ))))
            }
            Err(e) => Err(whereat::at!(BitmapError::InvalidData(alloc::format!(
                "{e:?}"
            )))),
        }
    } else {
        qoi.encode_alloc(encode_data)
            .map_err(|e| whereat::at!(BitmapError::InvalidData(alloc::format!("{e:?}"))))
    }
}

/// Encode pixels as QOI format.
///
/// Accepts `Rgb8`, `Rgba8`, `Bgr8` (swizzled to RGB), `Bgra8` (swizzled to RGBA).
#[cfg(test)]
pub(crate) fn encode_qoi(
    pixels: &[u8],
    width: u32,
    height: u32,
    layout: PixelLayout,
    linear: bool,
    stop: &dyn Stop,
) -> crate::Result<Vec<u8>> {
    encode_qoi_with_limits(pixels, width, height, layout, linear, 0, None, stop)
}
