//! Radiance HDR (.hdr / RGBE) image format decoder and encoder (internal).
//!
//! Radiance HDR stores high dynamic range images using RGBE encoding
//! or XYZE (shared exponent). Output is native-endian linear RGB or CIE XYZ f32.

pub(crate) mod decode;
pub(crate) mod encode;

use crate::alloc_util::AllocPref;
use crate::decode::DecodeOutput;
use crate::error::BitmapError;
use crate::limits::{self, Limits};
use crate::pixel::PixelLayout;
use alloc::vec::Vec;
use enough::Stop;
use whereat::at;

/// Decode Radiance RGBE or XYZE data to native RGB or XYZ f32 pixels.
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

/// Decode Radiance HDR data, honoring an explicit [`AllocPref`] at the
/// output-buffer allocation.
pub(crate) fn decode_with_alloc_pref<'a>(
    data: &'a [u8],
    limits: Option<&Limits>,
    alloc_pref: AllocPref,
    stop: &dyn Stop,
) -> crate::Result<DecodeOutput<'a>> {
    let header = decode::parse_header(data)?;
    let pixels = decode_with_header(data, &header, limits, alloc_pref, stop)?;
    let decoded = DecodeOutput::owned(pixels, header.width, header.height, header.layout());
    Ok(if header.primaries.is_some() {
        decoded.with_pixel_format(header.pixel_format())
    } else {
        decoded
    })
}

pub(crate) fn decode_with_header(
    data: &[u8],
    header: &decode::HdrHeader,
    limits: Option<&Limits>,
    alloc_pref: AllocPref,
    stop: &dyn Stop,
) -> crate::Result<Vec<u8>> {
    let (width, height) = (header.width, header.height);
    limits::check_dimensions(width, height, limits)?;
    let out_bytes = (width as usize)
        .checked_mul(height as usize)
        .and_then(|px| px.checked_mul(12)) // 3 channels × 4 bytes per f32
        .ok_or_else(|| {
            at!(BitmapError::OutOfMemory(
                "output size overflows usize".into()
            ))
        })?;
    limits::check_output_size(out_bytes, limits)?;
    stop.check().map_err(|r| at!(BitmapError::from(r)))?;
    decode::decode_pixels(data, header, alloc_pref, stop)
}

/// Encode pixels as Radiance RGBE or XYZE with new-style RLE.
pub(crate) fn encode(
    pixels: &[u8],
    width: u32,
    height: u32,
    layout: PixelLayout,
    stop: &dyn Stop,
) -> crate::Result<Vec<u8>> {
    encode::encode_hdr(
        pixels,
        width,
        height,
        encode::HdrSamples::from_raw_layout(layout)?,
        None,
        stop,
    )
}
