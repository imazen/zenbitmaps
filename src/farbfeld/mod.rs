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
use crate::decode::{DecodeOutput, buffer_error};
use crate::error::BitmapError;
use crate::limits::{self, Limits};
use crate::pixel::{PixelLayout, packed_byte_view, validate_opaque_alpha};
use alloc::vec::Vec;
use enough::Stop;
use whereat::at;
use zenpixels::{PixelBuf, PixelFormat, PixelView};

/// Encoding configuration for farbfeld format.
///
/// Accepts `RGBA16`, `RGBA8`, `RGB8`, `BGRA8`, `BGRX8`, `BGR8`, and `GRAY8` sRGB views
/// (8-bit samples widen exactly via `v * 257`).
///
/// With the `zencodec` feature enabled, also implements `zencodec::encode::EncoderConfig`.
#[derive(Clone, Debug)]
pub struct FarbfeldEncoderConfig {
    pub(crate) limits: Option<Limits>,
    #[cfg(feature = "zencodec")]
    pub(crate) decode_complexity: Option<zencodec::encode::DecodeComplexity>,
}

impl Default for FarbfeldEncoderConfig {
    fn default() -> Self {
        Self::new()
    }
}

impl FarbfeldEncoderConfig {
    /// Create a new farbfeld encoder config with default settings.
    pub const fn new() -> Self {
        Self {
            limits: None,
            #[cfg(feature = "zencodec")]
            decode_complexity: None,
        }
    }

    /// Set resource limits applied to encoding operations.
    pub fn with_limits(mut self, limits: Limits) -> Self {
        self.limits = Some(limits);
        self
    }

    /// Configured resource limits, if any.
    pub fn limits(&self) -> Option<&Limits> {
        self.limits.as_ref()
    }

    /// Encode tightly packed 8-bit sRGB straight-alpha RGBA bytes (`4 * width * height`).
    ///
    /// Samples widen exactly (`v * 257`) to farbfeld's 16-bit big-endian RGBA output.
    /// Rejects zero dimensions, dimension overflow, short slices, and trailing bytes.
    pub fn encode_rgba8_srgb(
        &self,
        bytes: &[u8],
        width: u32,
        height: u32,
        stop: impl Stop,
    ) -> crate::Result<Vec<u8>> {
        let view = packed_byte_view(bytes, width, height, PixelFormat::RGBA8_SRGB)?;
        encode_with_config(view, self, &stop)
    }

    /// Encode tightly packed 16-bit native-endian sRGB straight-alpha RGBA bytes
    /// (`8 * width * height`, 2-byte aligned).
    ///
    /// Rejects zero dimensions, dimension overflow, short slices, trailing bytes,
    /// and buffers not aligned to `u16`.
    pub fn encode_rgba16_ne_srgb(
        &self,
        bytes: &[u8],
        width: u32,
        height: u32,
        stop: impl Stop,
    ) -> crate::Result<Vec<u8>> {
        let view = packed_byte_view(bytes, width, height, PixelFormat::RGBA16_SRGB)?;
        encode_with_config(view, self, &stop)
    }
}

/// Decoding configuration for farbfeld format.
///
/// With the `zencodec` feature enabled, also implements `zencodec::decode::DecoderConfig`.
#[derive(Clone, Debug)]
pub struct FarbfeldDecoderConfig {
    pub(crate) limits: Option<Limits>,
}

impl Default for FarbfeldDecoderConfig {
    fn default() -> Self {
        Self::new()
    }
}

impl FarbfeldDecoderConfig {
    /// Create a new farbfeld decoder config with default settings.
    pub const fn new() -> Self {
        Self { limits: None }
    }

    /// Set resource limits applied to decoding operations.
    pub fn with_limits(mut self, limits: Limits) -> Self {
        self.limits = Some(limits);
        self
    }

    /// Configured resource limits, if any.
    pub fn limits(&self) -> Option<&Limits> {
        self.limits.as_ref()
    }
}

pub(crate) fn encoded_size(width: u32, height: u32) -> crate::Result<usize> {
    (width as usize)
        .checked_mul(height as usize)
        .and_then(|px| px.checked_mul(8))
        .and_then(|n| n.checked_add(16))
        .ok_or_else(|| at!(BitmapError::DimensionsTooLarge { width, height }))
}

pub(crate) fn encode_with_config(
    pixels: PixelView<'_>,
    config: &FarbfeldEncoderConfig,
    stop: &dyn Stop,
) -> crate::Result<Vec<u8>> {
    validate_opaque_alpha(&pixels, stop)?;
    if let Some(limits) = &config.limits {
        limits.check(pixels.width(), pixels.height())?;
        let exact = encoded_size(pixels.width(), pixels.height())?;
        limits::check_encode_memory(exact, Some(limits))?;
    }
    encode_view(pixels, stop)
}

pub(crate) fn decode_with_config(
    data: &[u8],
    config: &FarbfeldDecoderConfig,
    stop: &dyn Stop,
) -> crate::Result<PixelBuf> {
    decode(data, config.limits.as_ref(), stop)?
        .into_pixel_buf()
        .map_err(buffer_error)
}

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
