//! BMP encoder: uncompressed 24-bit and 32-bit BMP.

use crate::error::{BitmapError, UnsupportedKind};
use crate::pixel::PixelLayout;
use alloc::vec::Vec;
use enough::Stop;
use whereat::at;

/// Encode pixels to BMP format.
pub(crate) fn encode_bmp(
    pixels: &[u8],
    width: u32,
    height: u32,
    layout: PixelLayout,
    alpha: bool,
    stop: &dyn Stop,
) -> crate::Result<Vec<u8>> {
    let w = width as usize;
    let h = height as usize;
    let expected = w
        .checked_mul(h)
        .and_then(|wh| wh.checked_mul(layout.bytes_per_pixel()))
        .ok_or_else(|| at!(BitmapError::DimensionsTooLarge { width, height }))?;
    if pixels.len() < expected {
        return Err(at!(BitmapError::BufferTooSmall {
            needed: expected,
            actual: pixels.len(),
        }));
    }

    stop.check().map_err(|r| at!(BitmapError::from(r)))?;

    if layout == PixelLayout::Gray8 && !alpha {
        return encode_8bit_gray(pixels, width, height, w, h, stop);
    }

    if alpha {
        encode_32bit(pixels, width, height, w, h, layout, stop)
    } else {
        encode_24bit(pixels, width, height, w, h, layout, stop)
    }
}

fn encode_24bit(
    pixels: &[u8],
    width: u32,
    height: u32,
    w: usize,
    h: usize,
    layout: PixelLayout,
    stop: &dyn Stop,
) -> crate::Result<Vec<u8>> {
    let row_stride = w
        .checked_mul(3)
        .and_then(|r| r.checked_add(3))
        .map(|r| r & !3)
        .ok_or_else(|| at!(BitmapError::DimensionsTooLarge { width, height }))?;
    let pixel_data_size = row_stride
        .checked_mul(h)
        .ok_or_else(|| at!(BitmapError::DimensionsTooLarge { width, height }))?;
    let file_size = pixel_data_size
        .checked_add(54)
        .ok_or_else(|| at!(BitmapError::DimensionsTooLarge { width, height }))?;

    let mut out = Vec::with_capacity(file_size);
    write_bmp_header(&mut out, file_size, pixel_data_size, width, height, 24);

    if layout == PixelLayout::Rgb8 {
        out.resize(file_size, 0);
        for row in (0..h).rev() {
            if row % 16 == 0 {
                stop.check().map_err(|r| at!(BitmapError::from(r)))?;
            }
            let src_start = row * w * 3;
            let dst_start = 54 + (h - 1 - row) * row_stride;
            crate::swizzle::bgr_to_rgb_into(
                &pixels[src_start..src_start + w * 3],
                &mut out[dst_start..dst_start + w * 3],
            );
        }
        return Ok(out);
    }

    let pad_bytes = row_stride - w * 3;
    let is_bgr_native = matches!(layout, PixelLayout::Bgr8);
    let src_bpp = layout.bytes_per_pixel();
    for row in (0..h).rev() {
        if row % 16 == 0 {
            stop.check().map_err(|r| at!(BitmapError::from(r)))?;
        }
        if is_bgr_native {
            // BGR→BMP24: already in native byte order, direct copy
            let row_start = row * w * src_bpp;
            out.extend_from_slice(&pixels[row_start..row_start + w * 3]);
        } else {
            for col in 0..w {
                let (r, g, b) = get_rgb(pixels, row * w + col, layout)?;
                out.push(b);
                out.push(g);
                out.push(r);
            }
        }
        out.extend(core::iter::repeat_n(0u8, pad_bytes));
    }

    Ok(out)
}

fn encode_32bit(
    pixels: &[u8],
    width: u32,
    height: u32,
    w: usize,
    h: usize,
    layout: PixelLayout,
    stop: &dyn Stop,
) -> crate::Result<Vec<u8>> {
    let row_stride = w
        .checked_mul(4)
        .ok_or_else(|| at!(BitmapError::DimensionsTooLarge { width, height }))?;
    let pixel_data_size = row_stride
        .checked_mul(h)
        .ok_or_else(|| at!(BitmapError::DimensionsTooLarge { width, height }))?;
    let file_size = pixel_data_size
        .checked_add(54)
        .ok_or_else(|| at!(BitmapError::DimensionsTooLarge { width, height }))?;

    let mut out = Vec::with_capacity(file_size);
    write_bmp_header(&mut out, file_size, pixel_data_size, width, height, 32);

    if layout == PixelLayout::Rgba8 {
        for row in (0..h).rev() {
            if row % 16 == 0 {
                stop.check().map_err(|r| at!(BitmapError::from(r)))?;
            }
            let start = out.len();
            out.resize(start + row_stride, 0);
            crate::swizzle::swap_rb_4_into(
                &pixels[row * row_stride..(row + 1) * row_stride],
                &mut out[start..],
            );
        }
        return Ok(out);
    }

    // Only Bgra8 can use the direct copy fast path. Bgrx8 must go through
    // get_rgba() which forces the padding byte to 255 (opaque).
    let is_bgra_native = matches!(layout, PixelLayout::Bgra8);
    for row in (0..h).rev() {
        if row % 16 == 0 {
            stop.check().map_err(|r| at!(BitmapError::from(r)))?;
        }
        if is_bgra_native {
            // BGRA/BGRX→BMP32: already in native byte order, direct copy
            let row_start = row * w * 4;
            out.extend_from_slice(&pixels[row_start..row_start + w * 4]);
        } else {
            for col in 0..w {
                let (r, g, b, a) = get_rgba(pixels, row * w + col, layout)?;
                out.push(b);
                out.push(g);
                out.push(r);
                out.push(a);
            }
        }
    }

    Ok(out)
}

fn encode_8bit_gray(
    pixels: &[u8],
    width: u32,
    height: u32,
    w: usize,
    h: usize,
    stop: &dyn Stop,
) -> crate::Result<Vec<u8>> {
    // Row stride for 8bpp must be a multiple of 4 bytes
    let row_stride = w
        .checked_add(3)
        .map(|r| r & !3)
        .ok_or_else(|| at!(BitmapError::DimensionsTooLarge { width, height }))?;
    let pixel_data_size = row_stride
        .checked_mul(h)
        .ok_or_else(|| at!(BitmapError::DimensionsTooLarge { width, height }))?;
    // No palette: data_offset = 14 (file header) + 40 (DIB header) = 54
    // The decoder recognizes 8bpp with no palette space as Gray8.
    let data_offset: usize = 54;
    let file_size = pixel_data_size
        .checked_add(data_offset)
        .ok_or_else(|| at!(BitmapError::DimensionsTooLarge { width, height }))?;

    let mut out = Vec::with_capacity(file_size);

    // File header (14 bytes)
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&(file_size as u32).to_le_bytes());
    out.extend_from_slice(&[0u8; 4]); // reserved
    out.extend_from_slice(&(data_offset as u32).to_le_bytes());

    // DIB header (BITMAPINFOHEADER, 40 bytes)
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(width as i32).to_le_bytes());
    out.extend_from_slice(&(height as i32).to_le_bytes()); // positive = bottom-up
    out.extend_from_slice(&1u16.to_le_bytes()); // planes
    out.extend_from_slice(&8u16.to_le_bytes()); // bits per pixel
    out.extend_from_slice(&0u32.to_le_bytes()); // compression
    out.extend_from_slice(&(pixel_data_size as u32).to_le_bytes());
    out.extend_from_slice(&2835u32.to_le_bytes()); // h resolution (72 DPI)
    out.extend_from_slice(&2835u32.to_le_bytes()); // v resolution
    out.extend_from_slice(&0u32.to_le_bytes()); // colors used
    out.extend_from_slice(&0u32.to_le_bytes()); // important colors

    // Pixel data: 1 byte per pixel, bottom-up, padded rows
    let pad_bytes = row_stride - w;
    for row in (0..h).rev() {
        if row % 16 == 0 {
            stop.check().map_err(|r| at!(BitmapError::from(r)))?;
        }
        let row_start = row * w;
        out.extend_from_slice(&pixels[row_start..row_start + w]);
        out.extend(core::iter::repeat_n(0u8, pad_bytes));
    }

    Ok(out)
}

fn write_bmp_header(
    out: &mut Vec<u8>,
    file_size: usize,
    pixel_data_size: usize,
    width: u32,
    height: u32,
    bpp: u16,
) {
    // File header (14 bytes)
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&(file_size as u32).to_le_bytes());
    out.extend_from_slice(&[0u8; 4]); // reserved
    out.extend_from_slice(&54u32.to_le_bytes()); // data offset

    // DIB header (BITMAPINFOHEADER, 40 bytes)
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(width as i32).to_le_bytes());
    out.extend_from_slice(&(height as i32).to_le_bytes()); // positive = bottom-up
    out.extend_from_slice(&1u16.to_le_bytes()); // planes
    out.extend_from_slice(&bpp.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes()); // compression
    out.extend_from_slice(&(pixel_data_size as u32).to_le_bytes());
    out.extend_from_slice(&2835u32.to_le_bytes()); // h resolution (72 DPI)
    out.extend_from_slice(&2835u32.to_le_bytes()); // v resolution
    out.extend_from_slice(&0u32.to_le_bytes()); // colors used
    out.extend_from_slice(&0u32.to_le_bytes()); // important colors
}

fn get_rgb(pixels: &[u8], idx: usize, layout: PixelLayout) -> crate::Result<(u8, u8, u8)> {
    Ok(match layout {
        PixelLayout::Rgb8 => {
            let off = idx * 3;
            (pixels[off], pixels[off + 1], pixels[off + 2])
        }
        PixelLayout::Bgr8 => {
            let off = idx * 3;
            (pixels[off + 2], pixels[off + 1], pixels[off])
        }
        PixelLayout::Rgba8 => {
            let off = idx * 4;
            (pixels[off], pixels[off + 1], pixels[off + 2])
        }
        PixelLayout::Bgra8 | PixelLayout::Bgrx8 => {
            let off = idx * 4;
            (pixels[off + 2], pixels[off + 1], pixels[off])
        }
        PixelLayout::Gray8 => {
            let g = pixels[idx];
            (g, g, g)
        }
        _ => {
            return Err(at!(BitmapError::UnsupportedVariant(
                UnsupportedKind::Feature,
                alloc::format!("cannot get RGB from {:?}", layout)
            )));
        }
    })
}

fn get_rgba(pixels: &[u8], idx: usize, layout: PixelLayout) -> crate::Result<(u8, u8, u8, u8)> {
    Ok(match layout {
        PixelLayout::Rgba8 => {
            let off = idx * 4;
            (
                pixels[off],
                pixels[off + 1],
                pixels[off + 2],
                pixels[off + 3],
            )
        }
        PixelLayout::Bgra8 => {
            let off = idx * 4;
            (
                pixels[off + 2],
                pixels[off + 1],
                pixels[off],
                pixels[off + 3],
            )
        }
        PixelLayout::Bgrx8 => {
            let off = idx * 4;
            (pixels[off + 2], pixels[off + 1], pixels[off], 255)
        }
        PixelLayout::Rgb8 => {
            let off = idx * 3;
            (pixels[off], pixels[off + 1], pixels[off + 2], 255)
        }
        PixelLayout::Bgr8 => {
            let off = idx * 3;
            (pixels[off + 2], pixels[off + 1], pixels[off], 255)
        }
        PixelLayout::Gray8 => {
            let g = pixels[idx];
            (g, g, g, 255)
        }
        _ => {
            return Err(at!(BitmapError::UnsupportedVariant(
                UnsupportedKind::Feature,
                alloc::format!("cannot get RGBA from {:?}", layout)
            )));
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rgb8_rows_match_pixelwise_bmp_with_padding() {
        for width in 1..=65u32 {
            for height in [1u32, 3, 17] {
                let pixels: Vec<u8> = (0..width as usize * height as usize * 3)
                    .map(|i| (i.wrapping_mul(37) ^ (i >> 5)) as u8)
                    .collect();
                let actual = encode_bmp(
                    &pixels,
                    width,
                    height,
                    PixelLayout::Rgb8,
                    false,
                    &enough::Unstoppable,
                )
                .unwrap();
                let stride = (width as usize * 3 + 3) & !3;
                let size = stride * height as usize;
                let mut expected = Vec::new();
                write_bmp_header(&mut expected, size + 54, size, width, height, 24);
                for row in (0..height as usize).rev() {
                    for col in 0..width as usize {
                        let offset = (row * width as usize + col) * 3;
                        expected.extend_from_slice(&[
                            pixels[offset + 2],
                            pixels[offset + 1],
                            pixels[offset],
                        ]);
                    }
                    expected.extend(core::iter::repeat_n(0, stride - width as usize * 3));
                }
                assert_eq!(actual, expected, "{width}x{height}");
            }
        }
    }
}
