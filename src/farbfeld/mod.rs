//! Farbfeld image format decoder and encoder (internal).
//!
//! Farbfeld is a simple lossless format: 8-byte magic ("farbfeld"),
//! width/height as u32 big-endian, then RGBA u16 big-endian pixels.
//!
//! Implementation draws from [zune-farbfeld](https://github.com/etemesi254/zune-image)
//! by Caleb Etemesi (MIT/Apache-2.0/Zlib licensed).

pub(crate) mod decode;
mod encode;
pub(crate) use encode::encode_view;

use crate::alloc_util::AllocPref;
use crate::decode::DecodeOutput;
use crate::error::BitmapError;
use crate::limits::{self, Limits};
use crate::pixel::PixelLayout;
#[cfg(feature = "zencodec")]
use alloc::vec::Vec;
use enough::Stop;
use whereat::at;

/// Decode farbfeld data to RGBA16 pixels (native endian).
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

/// Decode farbfeld data, honoring an explicit [`AllocPref`] at the output-buffer
/// allocation.
pub(crate) fn decode_with_alloc_pref<'a>(
    data: &'a [u8],
    limits: Option<&Limits>,
    alloc_pref: AllocPref,
    stop: &dyn Stop,
) -> crate::Result<DecodeOutput<'a>> {
    let (width, height) = decode::parse_header(data)?;
    limits::check_dimensions(width, height, limits)?;
    let out_bytes = (width as usize)
        .checked_mul(height as usize)
        .and_then(|px| px.checked_mul(8)) // 4 channels × 2 bytes
        .ok_or_else(|| {
            at!(BitmapError::OutOfMemory(
                "output size overflows usize".into()
            ))
        })?;
    limits::check_output_size(out_bytes, limits)?;
    stop.check().map_err(|r| at!(BitmapError::from(r)))?;
    let pixels = decode::decode_pixels(data, width, height, alloc_pref, stop)?;
    Ok(DecodeOutput::owned(
        pixels,
        width,
        height,
        PixelLayout::Rgba16,
    ))
}

/// Append encoded farbfeld rows to `out`, without a header (streaming encode).
#[cfg(feature = "zencodec")]
pub(crate) fn append_rows(
    pixels: &[u8],
    width: u32,
    rows: u32,
    layout: PixelLayout,
    out: &mut alloc::vec::Vec<u8>,
    stop: &dyn Stop,
) -> crate::Result<()> {
    encode::append_rows(pixels, width, rows, layout, out, stop)
}

/// Encode pixels as farbfeld.
#[cfg(feature = "zencodec")]
pub(crate) fn encode(
    pixels: &[u8],
    width: u32,
    height: u32,
    layout: PixelLayout,
    stop: &dyn Stop,
) -> crate::Result<Vec<u8>> {
    encode::encode_farbfeld(pixels, width, height, layout, stop)
}
