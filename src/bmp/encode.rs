//! BMP encoder: uncompressed 24-bit and 32-bit BMP.

use super::color::{CS_EMBEDDED, EmbeddedProfile};
use crate::error::{BitmapError, UnsupportedKind};
use crate::pixel::PixelLayout;
use alloc::vec::Vec;
use enough::Stop;
use whereat::at;

pub(crate) const V5_PIXEL_OFFSET: u32 = 14 + 124;

/// Encode pixels to BMP format.
pub(crate) fn encode_bmp(
    pixels: &[u8],
    width: u32,
    height: u32,
    layout: PixelLayout,
    alpha: bool,
    profile: Option<EmbeddedProfile<'_>>,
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

    if layout == PixelLayout::Gray8 && !alpha && profile.is_none() {
        return encode_8bit_gray(pixels, width, height, w, h, stop);
    }

    if alpha {
        encode_32bit(pixels, width, height, layout, profile, stop)
    } else {
        encode_24bit(pixels, width, height, layout, profile, stop)
    }
}

/// Exact encoded BMP file size in bytes for a view admitted by `encode_view`.
pub(crate) fn estimate_encoded_bytes(
    width: u32,
    height: u32,
    format: &zenpixels::PixelFormat,
    options: super::variants::BmpRasterOptions,
) -> crate::Result<usize> {
    use zenpixels::{ColorSpace, PixelFormat};

    let w = width as usize;
    let h = height as usize;
    let (header_plus_palette, bpp, profile_len) = if format == &PixelFormat::GRAY8_SRGB {
        let pal = if options.gray_encoding == super::variants::BmpGrayEncoding::Implicit {
            0usize
        } else {
            256 * 4
        };
        (14 + 40 + pal, 1usize, 0usize)
    } else {
        let bpp = format.layout().bytes_per_pixel();
        let (hdr, prof) = match format.color() {
            ColorSpace::Icc { profile, .. } => (14 + 124, profile.len()),
            _ if bpp == 4 => (14 + 108, 0),
            _ => (14 + 40, 0),
        };
        (hdr, bpp, prof)
    };
    let active = w
        .checked_mul(bpp)
        .ok_or_else(|| at!(BitmapError::DimensionsTooLarge { width, height }))?;
    let stride = active
        .checked_add(3)
        .map(|n| n & !3)
        .ok_or_else(|| at!(BitmapError::DimensionsTooLarge { width, height }))?;
    let pixels = stride
        .checked_mul(h)
        .ok_or_else(|| at!(BitmapError::DimensionsTooLarge { width, height }))?;
    header_plus_palette
        .checked_add(pixels)
        .and_then(|n| n.checked_add(profile_len))
        .ok_or_else(|| at!(BitmapError::DimensionsTooLarge { width, height }))
}

pub(crate) fn encode_view(
    view: zenpixels::PixelView<'_>,
    options: super::variants::BmpRasterOptions,
    stop: &dyn Stop,
) -> crate::Result<Vec<u8>> {
    use zenpixels::{AlphaMode, ColorSpace, PixelFormat, PixelView, SampleLayout};

    const GRAY_PALETTE: [u8; 768] = {
        let mut palette = [0; 768];
        let mut index = 0;
        while index < 768 {
            palette[index] = (index / 3) as u8;
            index += 1;
        }
        palette
    };
    let format = view.format();
    let (width, height) = (view.width(), view.height());
    if width == 0 || height == 0 {
        return Err(at!(BitmapError::DimensionsTooLarge { width, height }));
    }
    if format == &PixelFormat::GRAY8_SRGB {
        if options.gray_encoding == super::variants::BmpGrayEncoding::Implicit {
            let stride = (width as usize)
                .checked_add(3)
                .map(|n| n & !3)
                .ok_or_else(|| at!(BitmapError::DimensionsTooLarge { width, height }))?;
            stop.check().map_err(|r| at!(BitmapError::from(r)))?;
            let (mut output, pixel_end) = start_bmp(width, height, stride, 8, None, false)?;
            options.write_raster_fields(&mut output, height)?;
            let offset = output.len();
            output.resize(pixel_end, 0);
            for (file_row, row) in output[offset..].chunks_exact_mut(stride).enumerate() {
                stop.check().map_err(|r| at!(BitmapError::from(r)))?;
                row[..width as usize]
                    .copy_from_slice(view.row(options.source_y(file_row as u32, height)));
            }
            return Ok(output);
        }
        let palette = PixelFormat::RGB8_SRGB;
        let palette = PixelView::from_bytes(&GRAY_PALETTE, 256, 1, &palette)
            .expect("the grayscale table contains 256 RGB entries");
        return super::variants::encode_indexed(
            view,
            palette,
            super::variants::BmpIndexEncoding::Indexed8,
            options,
            stop,
        );
    }
    let unsupported = || {
        at!(BitmapError::UnsupportedVariant(
            UnsupportedKind::Feature,
            "BMP requires RGB8 or straight RGBA8 with sRGB or an RGB ICC profile".into()
        ))
    };
    let padding = format == &PixelFormat::BGRX8_SRGB;
    let (bpp, swap) = match (format.layout(), format.alpha()) {
        (SampleLayout::RGB8, AlphaMode::None) => (3, true),
        (SampleLayout::BGR8, AlphaMode::None) => (3, false),
        (SampleLayout::RGBA8, AlphaMode::Straight | AlphaMode::Opaque) => (4, true),
        (SampleLayout::BGRA8, AlphaMode::Straight | AlphaMode::Opaque) => (4, false),
        _ if padding => (4, false),
        _ => return Err(unsupported()),
    };
    let profile = match format.color() {
        ColorSpace::Icc {
            profile, intent, ..
        } => Some(EmbeddedProfile::new(profile, *intent).ok_or_else(unsupported)?),
        ColorSpace::Rgb {
            primaries: zenpixels::Primaries::Bt709,
            transfer: zenpixels::Transfer::Srgb,
            range: zenpixels::SignalRange::Full,
            diffuse_white: None,
            ..
        } => None,
        _ if padding => None,
        _ => return Err(unsupported()),
    };
    stop.check()
        .map_err(|reason| at!(BitmapError::from(reason)))?;
    let active = (width as usize)
        .checked_mul(bpp)
        .ok_or_else(|| at!(BitmapError::DimensionsTooLarge { width, height }))?;
    let stride = active
        .checked_add(3)
        .map(|n| n & !3)
        .ok_or_else(|| at!(BitmapError::DimensionsTooLarge { width, height }))?;
    let (mut output, pixel_end) =
        start_bmp(width, height, stride, (bpp * 8) as u16, profile, bpp == 4)?;
    options.write_raster_fields(&mut output, height)?;
    let offset = output.len();
    output.resize(pixel_end, 0);
    for (file_row, row) in output[offset..].chunks_exact_mut(stride).enumerate() {
        stop.check()
            .map_err(|reason| at!(BitmapError::from(reason)))?;
        let src = &view.row(options.source_y(file_row as u32, height))[..active];
        let dst = &mut row[..active];
        match (swap, bpp) {
            (true, 3) => crate::swizzle::bgr_to_rgb_into(src, dst),
            (true, 4) => crate::swizzle::swap_rb_4_into(src, dst),
            _ if padding => {
                dst.copy_from_slice(src);
                crate::swizzle::fill_alpha_4(dst);
            }
            _ => dst.copy_from_slice(src),
        }
    }
    finish_bmp(output, pixel_end, profile, stop)
}

fn encode_24bit(
    pixels: &[u8],
    width: u32,
    height: u32,
    layout: PixelLayout,
    profile: Option<EmbeddedProfile<'_>>,
    stop: &dyn Stop,
) -> crate::Result<Vec<u8>> {
    let w = width as usize;
    let h = height as usize;
    let row_stride = w
        .checked_mul(3)
        .and_then(|r| r.checked_add(3))
        .map(|r| r & !3)
        .ok_or_else(|| at!(BitmapError::DimensionsTooLarge { width, height }))?;
    let (mut out, pixel_end) = start_bmp(width, height, row_stride, 24, profile, false)?;

    if matches!(
        layout,
        PixelLayout::Rgb8
            | PixelLayout::Rgba8
            | PixelLayout::Bgra8
            | PixelLayout::Bgrx8
            | PixelLayout::Gray8
    ) {
        let data_offset = out.len();
        out.resize(pixel_end, 0);
        let src_bpp = layout.bytes_per_pixel();
        let src_row_bytes = w * src_bpp;
        let dst_row_bytes = w * 3;
        for row in (0..h).rev() {
            if row % 16 == 0 {
                stop.check().map_err(|r| at!(BitmapError::from(r)))?;
            }
            let src = &pixels[row * src_row_bytes..(row + 1) * src_row_bytes];
            let dst_start = data_offset + (h - 1 - row) * row_stride;
            let dst = &mut out[dst_start..dst_start + dst_row_bytes];
            match layout {
                PixelLayout::Rgb8 => crate::swizzle::bgr_to_rgb_into(src, dst),
                // BMP 24-bit stores BGR: RGBA->BGR swaps R↔B and drops alpha;
                // BGRA/BGRX->BGR keeps B,G,R and drops byte 3.
                PixelLayout::Rgba8 => crate::swizzle::bgra_to_rgb_into(src, dst),
                PixelLayout::Bgra8 | PixelLayout::Bgrx8 => {
                    crate::swizzle::rgba_to_rgb_into(src, dst);
                }
                PixelLayout::Gray8 => crate::swizzle::gray_to_rgb_into(src, dst),
                _ => unreachable!(),
            }
        }
        return finish_bmp(out, pixel_end, profile, stop);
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

    finish_bmp(out, pixel_end, profile, stop)
}

fn encode_32bit(
    pixels: &[u8],
    width: u32,
    height: u32,
    layout: PixelLayout,
    profile: Option<EmbeddedProfile<'_>>,
    stop: &dyn Stop,
) -> crate::Result<Vec<u8>> {
    let h = height as usize;
    let row_stride = (width as usize)
        .checked_mul(4)
        .ok_or_else(|| at!(BitmapError::DimensionsTooLarge { width, height }))?;
    let (mut out, pixel_end) = start_bmp(width, height, row_stride, 32, profile, false)?;

    let w = width as usize;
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
        return finish_bmp(out, pixel_end, profile, stop);
    }

    if matches!(layout, PixelLayout::Bgra8 | PixelLayout::Bgrx8) {
        let force_opaque = layout == PixelLayout::Bgrx8;
        for row in (0..h).rev() {
            if row % 16 == 0 {
                stop.check().map_err(|r| at!(BitmapError::from(r)))?;
            }
            let row_start = row * row_stride;
            let out_start = out.len();
            out.extend_from_slice(&pixels[row_start..row_start + row_stride]);
            if force_opaque {
                crate::swizzle::fill_alpha_4(&mut out[out_start..]);
            }
        }
        return finish_bmp(out, pixel_end, profile, stop);
    }

    for row in (0..h).rev() {
        if row % 16 == 0 {
            stop.check().map_err(|r| at!(BitmapError::from(r)))?;
        }
        for col in 0..w {
            let (r, g, b, a) = get_rgba(pixels, row * w + col, layout)?;
            out.push(b);
            out.push(g);
            out.push(r);
            out.push(a);
        }
    }

    finish_bmp(out, pixel_end, profile, stop)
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

fn start_bmp(
    width: u32,
    height: u32,
    row_stride: usize,
    bpp: u16,
    profile: Option<EmbeddedProfile<'_>>,
    declare_alpha: bool,
) -> crate::Result<(Vec<u8>, usize)> {
    let too_large = || at!(BitmapError::DimensionsTooLarge { width, height });
    let signed_width = i32::try_from(width).map_err(|_| too_large())?;
    let signed_height = i32::try_from(height).map_err(|_| too_large())?;
    let data_offset = if profile.is_some() {
        V5_PIXEL_OFFSET
    } else if declare_alpha {
        14 + 108
    } else {
        14 + 40
    };
    let dib_size = data_offset - 14;
    let pixel_data_size = row_stride
        .checked_mul(height as usize)
        .and_then(|len| u32::try_from(len).ok())
        .ok_or_else(too_large)?;
    let pixel_end = data_offset
        .checked_add(pixel_data_size)
        .ok_or_else(too_large)?;
    let profile_len = profile.map_or(0, |profile| profile.bytes.len() as u32);
    let file_size = pixel_end.checked_add(profile_len).ok_or_else(too_large)?;
    let bitfields = (profile.is_some() || declare_alpha) && bpp == 32;
    let mut out = Vec::new();
    out.try_reserve_exact(file_size as usize)
        .map_err(|_| at!(BitmapError::OutOfMemory("BMP output allocation".into())))?;

    out.extend_from_slice(b"BM");
    out.extend_from_slice(&file_size.to_le_bytes());
    out.extend_from_slice(&[0u8; 4]);
    out.extend_from_slice(&data_offset.to_le_bytes());

    out.extend_from_slice(&dib_size.to_le_bytes());
    out.extend_from_slice(&signed_width.to_le_bytes());
    out.extend_from_slice(&signed_height.to_le_bytes()); // positive = bottom-up
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&bpp.to_le_bytes());
    let compression: u32 = if bitfields { 3 } else { 0 };
    out.extend_from_slice(&compression.to_le_bytes());
    out.extend_from_slice(&pixel_data_size.to_le_bytes());
    out.extend_from_slice(&2835u32.to_le_bytes()); // 72 DPI
    out.extend_from_slice(&2835u32.to_le_bytes());
    out.extend_from_slice(&[0u8; 8]); // colors used / important colors

    if dib_size >= 108 {
        let masks = if bitfields {
            [0x00ff_0000u32, 0x0000_ff00, 0x0000_00ff, 0xff00_0000]
        } else {
            [0; 4]
        };
        for mask in masks {
            out.extend_from_slice(&mask.to_le_bytes());
        }
        let color_type = if profile.is_some() {
            CS_EMBEDDED
        } else {
            0x7352_4742
        };
        out.extend_from_slice(&color_type.to_le_bytes());
        out.extend_from_slice(&[0u8; 48]); // calibrated RGB endpoints and gamma
    }
    if let Some(profile) = profile {
        out.extend_from_slice(&profile.intent.to_le_bytes());
        out.extend_from_slice(&(pixel_end - 14).to_le_bytes()); // DIB-relative
        out.extend_from_slice(&profile_len.to_le_bytes());
        out.extend_from_slice(&[0u8; 4]); // reserved
    }
    debug_assert_eq!(out.len(), data_offset as usize);
    Ok((out, pixel_end as usize))
}

fn finish_bmp(
    mut out: Vec<u8>,
    pixel_end: usize,
    profile: Option<EmbeddedProfile<'_>>,
    stop: &dyn Stop,
) -> crate::Result<Vec<u8>> {
    debug_assert_eq!(out.len(), pixel_end);
    if let Some(profile) = profile {
        for chunk in profile.bytes.chunks(64 * 1024) {
            stop.check().map_err(|r| at!(BitmapError::from(r)))?;
            out.extend_from_slice(chunk);
        }
    }
    Ok(out)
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

pub(crate) fn encode_color_reference(
    view: zenpixels::PixelView<'_>,
    reference: super::color::BmpColorReference<'_>,
    stop: &dyn Stop,
) -> crate::Result<Vec<u8>> {
    use super::color::{BmpColorReference, CS_LINKED, MAX_ICC_BYTES};
    use zenpixels::{AlphaMode, SampleLayout};

    let reject = || {
        at!(BitmapError::UnsupportedVariant(
            UnsupportedKind::Feature,
            "BMP color-reference encoding requires RGB8 or straight RGBA8".into(),
        ))
    };
    let layout = match (view.format().layout(), view.format().alpha()) {
        (SampleLayout::RGB8, AlphaMode::None) => PixelLayout::Rgb8,
        (SampleLayout::BGR8, AlphaMode::None) => PixelLayout::Bgr8,
        (SampleLayout::RGBA8, AlphaMode::Straight) => PixelLayout::Rgba8,
        (SampleLayout::BGRA8, AlphaMode::Straight) => PixelLayout::Bgra8,
        _ => return Err(reject()),
    };
    let alpha = layout.bytes_per_pixel() == 4;
    let width = view.width();
    let height = view.height();
    let (dib_size, profile_size) = match reference {
        BmpColorReference::Calibrated(calibration) => (
            if calibration.intent().is_some() {
                124
            } else {
                108
            },
            0,
        ),
        BmpColorReference::Linked { name, .. } => {
            if name.is_empty() || name.contains(&0) || name.len() >= MAX_ICC_BYTES {
                return Err(at!(BitmapError::InvalidHeader(
                    "invalid linked BMP profile name".into()
                )));
            }
            (124, name.len() + 1)
        }
    };
    stop.check()
        .map_err(|reason| at!(BitmapError::from(reason)))?;
    let bytes = view
        .to_contiguous_bytes()
        .map_err(crate::decode::buffer_error)?;
    let mut file = encode_bmp(&bytes, width, height, layout, alpha, None, stop)?;
    let extra = dib_size - 40;
    let raster_end = file
        .len()
        .checked_add(extra)
        .ok_or_else(|| at!(BitmapError::DimensionsTooLarge { width, height }))?;
    let file_len = raster_end
        .checked_add(profile_size)
        .and_then(|size| u32::try_from(size).ok())
        .ok_or_else(|| at!(BitmapError::DimensionsTooLarge { width, height }))?;
    file.try_reserve_exact(extra + profile_size)
        .map_err(|_| at!(BitmapError::OutOfMemory("BMP color extension".into())))?;
    let old_len = file.len();
    file.resize(file_len as usize, 0);
    file.copy_within(54..old_len, 54 + extra);
    file[54..54 + extra].fill(0);
    file[2..6].copy_from_slice(&file_len.to_le_bytes());
    file[10..14].copy_from_slice(&((14 + dib_size) as u32).to_le_bytes());
    file[14..18].copy_from_slice(&(dib_size as u32).to_le_bytes());
    if alpha {
        file[30..34].copy_from_slice(&3_u32.to_le_bytes());
        for (field, mask) in file[54..70].as_chunks_mut::<4>().0.iter_mut().zip([
            0x00ff_0000u32,
            0x0000_ff00,
            0x0000_00ff,
            0xff00_0000,
        ]) {
            *field = mask.to_le_bytes();
        }
    }
    match reference {
        BmpColorReference::Calibrated(calibration) => {
            for (field, value) in file[74..110]
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .zip(calibration.endpoints().into_iter().flatten())
            {
                *field = value.to_le_bytes();
            }
            for (field, value) in file[110..122]
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .zip(calibration.gamma())
            {
                *field = value.to_le_bytes();
            }
            if let Some(intent) = calibration.intent() {
                file[122..126].copy_from_slice(&intent.to_le_bytes());
            }
        }
        BmpColorReference::Linked { name, intent } => {
            file[70..74].copy_from_slice(&CS_LINKED.to_le_bytes());
            file[122..126].copy_from_slice(&intent.to_le_bytes());
            file[126..130].copy_from_slice(&((raster_end - 14) as u32).to_le_bytes());
            file[130..134].copy_from_slice(&(profile_size as u32).to_le_bytes());
            file[raster_end..raster_end + name.len()].copy_from_slice(name);
        }
    }
    stop.check()
        .map_err(|reason| at!(BitmapError::from(reason)))?;
    Ok(file)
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
                    None,
                    &enough::Unstoppable,
                )
                .unwrap();
                let stride = (width as usize * 3 + 3) & !3;
                let size = stride * height as usize;
                let mut expected = alloc::vec![0; 54];
                expected[..2].copy_from_slice(b"BM");
                expected[2..6].copy_from_slice(&((size + 54) as u32).to_le_bytes());
                expected[10..14].copy_from_slice(&54u32.to_le_bytes());
                expected[14..18].copy_from_slice(&40u32.to_le_bytes());
                expected[18..22].copy_from_slice(&width.to_le_bytes());
                expected[22..26].copy_from_slice(&height.to_le_bytes());
                expected[26..30].copy_from_slice(&[1, 0, 24, 0]);
                expected[34..38].copy_from_slice(&(size as u32).to_le_bytes());
                expected[38..42].copy_from_slice(&2835u32.to_le_bytes());
                expected[42..46].copy_from_slice(&2835u32.to_le_bytes());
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
