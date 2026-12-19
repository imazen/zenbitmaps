//! TGA (Targa) image format decoder and encoder (internal).
//!
//! TGA is a simple raster format supporting truecolor (BGR/BGRA),
//! grayscale, and color-mapped images with optional RLE compression.
//! No external dependencies — implemented from scratch.

pub(crate) mod decode;
mod encode;
pub(crate) mod extension;
pub(crate) mod variants;
pub use encode::TgaCompression;
pub use extension::{TgaDeveloperDirectory, TgaExtension};

use crate::alloc_util::AllocPref;
use crate::decode::DecodeOutput;
use crate::error::BitmapError;
use crate::limits::{self, Limits};
use crate::pixel::PixelLayout;
use alloc::vec::Vec;
use enough::Stop;

/// Decode TGA data to RGB8, RGBA8, or Gray8 pixels.
///
/// Allocations use each site's default fallibility; for the zencodec path that
/// honors [`AllocPreference`](zencodec::AllocPreference), call
/// [`decode_with_alloc_pref`].
pub(crate) fn decode<'a>(
    data: &'a [u8],
    limits: Option<&Limits>,
    stop: &dyn Stop,
) -> crate::Result<DecodeOutput<'a>> {
    decode_with_alloc_pref(data, limits, AllocPref::CodecDefault, stop)
}

/// Decode TGA data, honoring an explicit [`AllocPref`] at the output-buffer
/// allocation.
pub(crate) fn decode_with_alloc_pref<'a>(
    data: &'a [u8],
    limits: Option<&Limits>,
    alloc_pref: AllocPref,
    stop: &dyn Stop,
) -> crate::Result<DecodeOutput<'a>> {
    let header = decode::parse_header(data)?;
    let width = header.width as u32;
    let height = header.height as u32;

    limits::check_dimensions(width, height, limits)?;

    let (_, out_channels) = header.output_layout();
    let out_bytes = (width as usize)
        .checked_mul(height as usize)
        .and_then(|px| px.checked_mul(out_channels))
        .ok_or_else(|| {
            whereat::at!(BitmapError::OutOfMemory(
                "output size overflows usize".into()
            ))
        })?;
    limits::check_output_size(out_bytes, limits)?;

    stop.check()
        .map_err(|r| whereat::at!(BitmapError::from(r)))?;

    let (pixels, layout) = decode::decode_pixels(data, &header, alloc_pref, stop)?;
    Ok(DecodeOutput::owned(pixels, width, height, layout))
}

pub(crate) fn decode_with_extension<'a>(
    data: &'a [u8],
    limits: Option<&Limits>,
    alloc_pref: AllocPref,
    stop: &dyn Stop,
) -> crate::Result<DecodeOutput<'a>> {
    if let Some(extension) = extension::inspect(data)? {
        if data[17] & 0xc0 != 0 {
            decode::parse_header(data)?;
        }
        let decoded =
            decode_with_alloc_pref(&data[..extension.offset()], limits, alloc_pref, stop)?;
        let format = extension.format(decoded.layout)?;
        Ok(decoded.with_pixel_format(format))
    } else {
        decode_with_alloc_pref(data, limits, alloc_pref, stop)
    }
}

/// Encode pixels as TGA.
pub(crate) fn encode(
    pixels: &[u8],
    width: u32,
    height: u32,
    layout: PixelLayout,
    compression: TgaCompression,
    stop: &dyn Stop,
) -> crate::Result<Vec<u8>> {
    encode::encode_tga(pixels, width, height, layout, compression, stop)
}

pub(crate) fn native_layout(format: &zenpixels::PixelFormat) -> Option<PixelLayout> {
    use zenpixels::{ChannelOrder, SampleType};
    Some(match (format.sample(), format.layout().order()) {
        (SampleType::U8, ChannelOrder::Gray) => PixelLayout::Gray8,
        (SampleType::U8, ChannelOrder::GrayAlpha) => PixelLayout::GrayAlpha8,
        (SampleType::U8, ChannelOrder::Rgb) => PixelLayout::Rgb8,
        (SampleType::U8, ChannelOrder::Bgr) => PixelLayout::Bgr8,
        (SampleType::U8, ChannelOrder::Rgba) => PixelLayout::Rgba8,
        (SampleType::U8, ChannelOrder::Bgra) => PixelLayout::Bgra8,
        _ => return None,
    })
}
