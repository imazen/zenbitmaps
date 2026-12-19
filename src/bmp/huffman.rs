//! OS/2 1-bit bitmaps use T.4 Modified Huffman coding with bitmap palette indices.

use alloc::vec::Vec;

use ccitt::{Align, Coding, Decoder, Encoder, Fault, Options, Params, Polarity, Row};
use enough::Stop;
use whereat::at;

use crate::{BitmapError, Result, error::UnsupportedKind};

pub(crate) fn walk(
    data: &[u8],
    width: u32,
    height: u32,
    mut checkpoint: impl FnMut() -> Result<()>,
    mut row: impl FnMut(Row<'_>) -> Result<()>,
) -> Result<usize> {
    // OS/2 does not specify byte padding. Prefer contiguous MSB-first
    // rows and accept the row-aligned variant when it decodes completely.
    'alignments: for align in [Align::Unaligned, Align::RowStart] {
        let params = params(width, height).with_align(align);
        let limits = ccitt::Limits::for_params(&params).with_working(working_limit(width));
        let options = Options::new(limits);
        let mut decoder =
            Decoder::with_sink(data, &params, &options, None::<Fault>).map_err(fax_error)?;
        loop {
            checkpoint()?;
            let Some(scanline) = decoder.next_row() else {
                break;
            };
            if let Err(error) = row(scanline) {
                // The first interpretation may decode an index the bitmap
                // cannot represent. Retry before reporting a raster error.
                if align == Align::Unaligned && matches!(error.error(), BitmapError::InvalidData(_))
                {
                    continue 'alignments;
                }
                return Err(error);
            }
        }
        let (status, fault) = decoder.finish_with_sink();
        if status.is_complete() && fault.is_none() {
            return Ok(status.read);
        }
    }
    Err(at!(BitmapError::InvalidData(
        "invalid OS/2 Huffman raster".into(),
    )))
}

fn working_limit(width: u32) -> usize {
    (width as usize)
        .saturating_add(8)
        .saturating_mul(16)
        .min(ccitt::Limits::DEFAULT.working)
}

pub(super) fn decode_workspace(width: u32) -> usize {
    working_limit(width) * 3 / 2 + 32 + (width as usize).div_ceil(8)
}

fn params(width: u32, height: u32) -> Params {
    Params::new(Coding::Group3, width, Polarity::BlackIs1)
        .with_rows(height)
        .with_end_of_block(false)
}

pub(crate) fn encode(view: zenpixels::PixelView<'_>, stop: &dyn Stop) -> Result<Vec<u8>> {
    use zenpixels::PixelFormat;
    if view.format() != &PixelFormat::GRAY8_SRGB {
        return Err(at!(BitmapError::UnsupportedVariant(
            UnsupportedKind::Feature,
            "OS/2 Huffman requires bilevel Gray8 sRGB samples".into(),
        )));
    }
    let (width, height) = (view.width(), view.height());
    if width == 0 || height == 0 || width > i32::MAX as u32 || height > i32::MAX as u32 {
        return Err(at!(BitmapError::DimensionsTooLarge { width, height }));
    }
    crate::limits::check_dimensions(width, height, None)?;
    let params = params(width, height).with_end_of_line(true);
    let mut encoder = Encoder::new(&params).map_err(fax_error)?;
    let mut row = crate::alloc_util::alloc_zeroed(
        crate::alloc_util::AllocPref::CodecDefault,
        true,
        (width as usize).div_ceil(8),
    )?;
    let mut out = Vec::new();
    out.try_reserve_exact(86)
        .map_err(|_| at!(BitmapError::OutOfMemory("OS/2 Huffman header".into())))?;
    out.resize(86, 0);
    out[..2].copy_from_slice(b"BM");
    for (offset, value) in [
        (10, 86),
        (14, 64),
        (18, width),
        (22, height),
        (30, 3),
        (46, 2),
    ] {
        out[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }
    out[26..30].copy_from_slice(&[1, 0, 1, 0]);
    out[78..82].copy_from_slice(&[255, 255, 255, 0]);
    for y in (0..height).rev() {
        stop.check()
            .map_err(|reason| at!(BitmapError::from(reason)))?;
        row.fill(0);
        for (x, &pixel) in view.row(y)[..width as usize].iter().enumerate() {
            match pixel {
                0 => row[x / 8] |= 0x80 >> (x % 8),
                255 => {}
                _ => {
                    return Err(at!(BitmapError::InvalidData(
                        "OS/2 Huffman pixels must be black or white".into(),
                    )));
                }
            }
        }
        encoder.push(&row, &mut out).map_err(fax_error)?;
    }
    encoder.finish(&mut out).map_err(fax_error)?;
    let size = u32::try_from(out.len())
        .map_err(|_| at!(BitmapError::DimensionsTooLarge { width, height }))?;
    // OS/2 declares the combined file and info header size here.
    out[2..6].copy_from_slice(&78u32.to_le_bytes());
    out[34..38].copy_from_slice(&(size - 86).to_le_bytes());
    Ok(out)
}

fn fax_error(error: impl core::fmt::Display) -> crate::At<BitmapError> {
    at!(BitmapError::InvalidData(alloc::format!(
        "OS/2 Huffman: {error}"
    )))
}
