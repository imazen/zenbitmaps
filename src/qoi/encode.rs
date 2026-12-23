//! QOI encoder.
//!
//! Uses the forked QOI core ([`crate::qoi::rapid_qoi`]) for encoding,
//! chunking copy, swizzle, and encode work into bounded blocks so cooperative
//! cancellation stays well within 20 ms even on wide single-row images.

use alloc::vec::Vec;
use enough::Stop;

use crate::error::{BitmapError, UnsupportedKind};
use crate::pixel::PixelLayout;
use crate::qoi::decode::{CANCEL_BLOCK_PIXELS, END_MARKER};
use crate::qoi::rapid_qoi::{self, QOI_HEADER_SIZE, QOI_MAGIC, QOI_PADDING};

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
                    "cannot encode {layout:?} as QOI (supported: Rgb8, Rgba8, Bgr8, Bgra8, Bgrx8)"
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

    let block_bytes = CANCEL_BLOCK_PIXELS * bpp;
    let qoi_pixels = match layout {
        PixelLayout::Rgb8 | PixelLayout::Rgba8 => None,
        PixelLayout::Bgr8 | PixelLayout::Bgra8 | PixelLayout::Bgrx8 => {
            let mut buf = Vec::new();
            buf.try_reserve_exact(expected)
                .map_err(|_| whereat::at!(BitmapError::OutOfMemory("QOI swizzle buffer".into())))?;
            for chunk in pixels[..expected].chunks(block_bytes) {
                stop.check()
                    .map_err(|r| whereat::at!(BitmapError::from(r)))?;
                let start = buf.len();
                buf.extend_from_slice(chunk);
                let out_chunk = &mut buf[start..];
                match layout {
                    PixelLayout::Bgr8 => crate::swizzle::swap_rb_3(out_chunk),
                    PixelLayout::Bgra8 => crate::swizzle::swap_rb_4(out_chunk),
                    PixelLayout::Bgrx8 => {
                        crate::swizzle::swap_rb_4(out_chunk);
                        for pixel in out_chunk.as_chunks_mut::<4>().0.iter_mut() {
                            pixel[3] = 255;
                        }
                    }
                    _ => unreachable!(),
                }
            }
            Some(buf)
        }
        _ => unreachable!(),
    };

    let colors = rapid_qoi::Colors::from_flags(bpp == 4, linear);
    let qoi = rapid_qoi::Qoi {
        width,
        height,
        colors,
    };
    let max_encoded = qoi
        .encoded_size_limit()
        .ok_or_else(|| whereat::at!(BitmapError::DimensionsTooLarge { width, height }))?;

    let encode_data = qoi_pixels.as_deref().unwrap_or(&pixels[..expected]);
    let used = live_bytes.saturating_add(qoi_pixels.as_ref().map_or(0, Vec::capacity));
    let (alloc_len, capped_max) = if let Some(max) = limits.and_then(|l| l.max_memory_bytes) {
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
        (max_encoded.min(avail), Some(max))
    } else {
        (max_encoded, None)
    };

    let mut output = bytemuck::allocation::try_zeroed_vec(alloc_len)
        .map_err(|_| whereat::at!(BitmapError::OutOfMemory("QOI output buffer".into())))?;
    output[0..4].copy_from_slice(&QOI_MAGIC.to_be_bytes());
    output[4..8].copy_from_slice(&width.to_be_bytes());
    output[8..12].copy_from_slice(&height.to_be_bytes());
    output[12] = bpp as u8;
    output[13] = u8::from(linear);

    let mut out_pos = QOI_HEADER_SIZE;
    let mut index = [[0u8; 4]; 64];
    let mut run = 0usize;
    let num_chunks = encode_data.len().div_ceil(block_bytes);

    let encode_err = |e: rapid_qoi::EncodeError| match (e, capped_max) {
        (rapid_qoi::EncodeError::OutputIsTooSmall, Some(max)) => {
            whereat::at!(BitmapError::LimitExceeded(alloc::format!(
                "QOI encode output exceeds memory limit {max}"
            )))
        }
        (other, _) => whereat::at!(BitmapError::InvalidData(alloc::format!("{other:?}"))),
    };

    if bpp == 4 {
        let mut px_prev = [0u8, 0, 0, 255];
        for (idx, chunk) in encode_data.chunks(block_bytes).enumerate() {
            stop.check()
                .map_err(|r| whereat::at!(BitmapError::from(r)))?;
            let flush = idx + 1 == num_chunks;
            let written = rapid_qoi::Qoi::encode_range::<4>(
                &mut index,
                &mut px_prev,
                &mut run,
                chunk,
                &mut output[out_pos..],
                flush,
            )
            .map_err(encode_err)?;
            out_pos += written;
        }
    } else {
        let mut px_prev = [0u8, 0, 0];
        for (idx, chunk) in encode_data.chunks(block_bytes).enumerate() {
            stop.check()
                .map_err(|r| whereat::at!(BitmapError::from(r)))?;
            let flush = idx + 1 == num_chunks;
            let written = rapid_qoi::Qoi::encode_range::<3>(
                &mut index,
                &mut px_prev,
                &mut run,
                chunk,
                &mut output[out_pos..],
                flush,
            )
            .map_err(encode_err)?;
            out_pos += written;
        }
    }

    if output.len() < out_pos + QOI_PADDING {
        return Err(encode_err(rapid_qoi::EncodeError::OutputIsTooSmall));
    }
    output[out_pos..out_pos + QOI_PADDING].copy_from_slice(&END_MARKER);
    output.truncate(out_pos + QOI_PADDING);
    Ok(output)
}

/// Encode pixels as QOI format.
///
/// Accepts `Rgb8`, `Rgba8`, `Bgr8` (swizzled to RGB), `Bgra8` (swizzled to RGBA),
/// and `Bgrx8` (swizzled to RGBA with opaque alpha).
#[cfg(all(test, feature = "rgb", feature = "imgref"))]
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
