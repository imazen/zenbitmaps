//! OS/2 24-bit RLE. Literal packet counts in existing files can be pixels
//! or bytes. The byte form is documented in IBM's Presentation Manager
//! reference, and BMPSuite and Deark interoperate with the pixel form.

use whereat::at;

use crate::{BitmapError, Result};

pub(crate) fn payload(data: &[u8], pixel_start: usize, info_size: u32) -> Result<&[u8]> {
    let truncated = || at!(BitmapError::UnexpectedEof);
    let pixels = data.get(pixel_start..).ok_or_else(truncated)?;
    if info_size >= 24 {
        let size = data
            .get(34..)
            .and_then(<[u8]>::first_chunk)
            .copied()
            .map(u32::from_le_bytes)
            .ok_or_else(truncated)?;
        if size != 0 {
            return pixels.get(..size as usize).ok_or_else(truncated);
        }
    }
    Ok(pixels)
}

pub(super) fn decode(
    data: &[u8],
    width: usize,
    height: usize,
    pixels: &mut [u8],
    checkpoint: impl FnMut() -> Result<()>,
) -> Result<()> {
    let mut checkpoint = checkpoint;
    let (count_bytes, _) = validate(data, width, height, &mut checkpoint)?;
    walk(
        data,
        width,
        height,
        count_bytes,
        checkpoint,
        |x, y, count, bgr, repeated| {
            let start = (y * width + x) * 3;
            let row = &mut pixels[start..start + count * 3];
            let colors = bgr.as_chunks::<3>().0;
            for (i, rgb) in row.as_chunks_mut::<3>().0.iter_mut().enumerate() {
                let [b, g, r] = colors[if repeated { 0 } else { i }];
                *rgb = [r, g, b];
            }
        },
    )?;
    Ok(())
}

pub(crate) fn validate(
    data: &[u8],
    width: usize,
    height: usize,
    mut checkpoint: impl FnMut() -> Result<()>,
) -> Result<(bool, usize)> {
    let no_pixels = |_, _, _, _: &[u8], _| {};
    let pixel_result = match walk(data, width, height, false, &mut checkpoint, no_pixels) {
        Ok(end) if end == data.len() => return Ok((false, end)),
        Err(error) if matches!(error.error(), BitmapError::Cancelled(_)) => return Err(error),
        result => result,
    };
    // A wrong literal count can land on an incidental end marker inside a
    // pixel. Prefer a parse that reaches the end of the compressed payload.
    match walk(data, width, height, true, checkpoint, no_pixels) {
        Ok(end) if end == data.len() || pixel_result.is_err() => Ok((true, end)),
        Err(error) if matches!(error.error(), BitmapError::Cancelled(_)) => Err(error),
        _ => pixel_result.map(|end| (false, end)),
    }
}

fn walk(
    data: &[u8],
    width: usize,
    height: usize,
    count_bytes: bool,
    mut checkpoint: impl FnMut() -> Result<()>,
    mut write: impl FnMut(usize, usize, usize, &[u8], bool),
) -> Result<usize> {
    let truncated = || at!(BitmapError::UnexpectedEof);
    let bad = || at!(BitmapError::InvalidData("invalid OS/2 RLE24 packet".into()));
    let mut rest = data;
    let (mut x, mut rows) = (0usize, 0usize);
    let mut packets = 0usize;
    loop {
        if packets.is_multiple_of(1024) {
            checkpoint()?;
        }
        packets += 1;
        let (&[run, code], after_code) = rest.split_first_chunk::<2>().ok_or_else(truncated)?;
        if run == 0 {
            rest = after_code;
            match code {
                1 => return Ok(data.len() - rest.len()),
                _ if rows >= height => return Err(bad()),
                0 => {
                    x = 0;
                    rows += 1;
                    continue;
                }
                2 => {
                    let (&[dx, dy], tail) = rest.split_first_chunk::<2>().ok_or_else(truncated)?;
                    if usize::from(dx) > width - x || usize::from(dy) >= height - rows {
                        return Err(bad());
                    }
                    x += usize::from(dx);
                    rows += usize::from(dy);
                    rest = tail;
                    continue;
                }
                _ => {}
            }
        } else {
            // In encoded mode the second byte is the blue sample.
            rest = &rest[1..];
        }
        let (count, byte_len, repeated) = if run != 0 {
            (usize::from(run), 3, true)
        } else if count_bytes {
            let bytes = usize::from(code);
            if !bytes.is_multiple_of(3) {
                return Err(bad());
            }
            (bytes / 3, bytes, false)
        } else {
            (usize::from(code), usize::from(code) * 3, false)
        };
        if rows >= height || count > width - x {
            return Err(bad());
        }
        let stored_len = byte_len + usize::from(!repeated && byte_len % 2 != 0);
        let (color_bytes, tail) = rest.split_at_checked(stored_len).ok_or_else(truncated)?;
        write(
            x,
            height - 1 - rows,
            count,
            &color_bytes[..byte_len],
            repeated,
        );
        rest = tail;
        x += count;
    }
}

pub(crate) fn encode(
    view: zenpixels::PixelView<'_>,
    stop: &dyn enough::Stop,
) -> Result<alloc::vec::Vec<u8>> {
    use zenpixels::PixelFormat;

    let swizzle = match view.format() {
        format if format == &PixelFormat::RGB8_SRGB => true,
        format if format == &PixelFormat::BGR8_SRGB => false,
        _ => {
            return Err(at!(BitmapError::InvalidData(
                "OS/2 RLE24 requires sRGB RGB8 or BGR8".into(),
            )));
        }
    };
    let (width, height) = (view.width(), view.height());
    let too_large = || at!(BitmapError::DimensionsTooLarge { width, height });
    if width == 0 || height == 0 || width > i32::MAX as u32 || height > i32::MAX as u32 {
        return Err(too_large());
    }
    let active = (width as usize).checked_mul(3).ok_or_else(too_large)?;
    let wire_row_max = (width as usize)
        .checked_mul(4)
        .and_then(|bytes| bytes.checked_add(2))
        .ok_or_else(too_large)?;
    let mut out = alloc::vec::Vec::new();
    out.try_reserve_exact(78)
        .map_err(|_| at!(BitmapError::OutOfMemory("OS/2 RLE24 output".into())))?;
    out.resize(78, 0);
    out[..2].copy_from_slice(b"BM");
    for (offset, value) in [
        (10, 78),
        (14, 64),
        (18, width),
        (22, height),
        (30, 4),
        (38, 2835),
        (42, 2835),
    ] {
        out[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }
    out[26..30].copy_from_slice(&[1, 0, 24, 0]);
    let wire_color = |[r, g, b]: [u8; 3]| if swizzle { [b, g, r] } else { [r, g, b] };
    for y in (0..height).rev() {
        stop.check()
            .map_err(|reason| at!(BitmapError::from(reason)))?;
        out.try_reserve(wire_row_max)
            .map_err(|_| at!(BitmapError::OutOfMemory("OS/2 RLE24 output".into())))?;
        for (index, mut chunk) in view.row(y)[..active]
            .as_chunks::<3>()
            .0
            .chunks(255)
            .enumerate()
        {
            if index.is_multiple_of(64) {
                stop.check()
                    .map_err(|reason| at!(BitmapError::from(reason)))?;
            }
            let run_len = chunk.iter().take_while(|color| **color == chunk[0]).count();
            if run_len >= 3 {
                out.push(run_len as u8);
                out.extend_from_slice(&wire_color(chunk[0]));
                chunk = &chunk[run_len..];
            }
            if chunk.len() >= 3 {
                out.extend_from_slice(&[0, chunk.len() as u8]);
                for &color in chunk {
                    out.extend_from_slice(&wire_color(color));
                }
                if !chunk.len().is_multiple_of(2) {
                    out.push(0);
                }
            } else {
                for &color in chunk {
                    out.push(1);
                    out.extend_from_slice(&wire_color(color));
                }
            }
        }
        out.extend_from_slice(&[0, u8::from(y == 0)]);
    }
    let file_len = u32::try_from(out.len()).map_err(|_| too_large())?;
    out[2..6].copy_from_slice(&file_len.to_le_bytes());
    out[34..38].copy_from_slice(&(file_len - 78).to_le_bytes());
    Ok(out)
}
