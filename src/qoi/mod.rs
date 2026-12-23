//! QOI (Quite OK Image) format decoder and encoder (internal).
//!
//! QOI is a fast, lossless image format supporting RGB and RGBA at 8-bit depth.
//! Both encoding and decoding use the forked QOI core in [`rapid_qoi`]
//! (forked from rapid-qoi 0.6.3 with spec fixes for RGBA hash state, index
//! updates after `INDEX`/`RUN`, consecutive `INDEX` avoidance, and resumable
//! partial decode); decoding wraps `decode_range` / `decode_partial` in
//! [`decode::QoiDecodeState`] for bounded-block cancellation and runs that cross
//! row boundaries.

pub(crate) mod decode;
mod encode;
pub(crate) mod rapid_qoi;

use crate::alloc_util::AllocPref;
use crate::decode::DecodeOutput;
use crate::error::{BitmapError, UnsupportedKind};
use crate::limits::{self, Limits};
use crate::pixel::{PixelLayout, packed_byte_view, validate_opaque_alpha};
use alloc::vec::Vec;
use enough::Stop;
use zenpixels::{AlphaMode, ChannelOrder, ColorSpace, PixelFormat, PixelView, SampleType};

/// Encoding configuration for QOI format.
///
/// Accepts 8-bit `RGB`, `BGR`, `BGRX`, `RGBA`, and `BGRA` with sRGB or linear-sRGB transfer.
///
/// Implements [`zencodec::encode::EncoderConfig`].
#[derive(Clone, Debug)]
pub struct QoiEncoderConfig {
    pub(crate) limits: Option<Limits>,
    pub(crate) decode_complexity: Option<zencodec::encode::DecodeComplexity>,
}

impl Default for QoiEncoderConfig {
    fn default() -> Self {
        Self::new()
    }
}

impl QoiEncoderConfig {
    /// Create a new QOI encoder config with default settings.
    pub const fn new() -> Self {
        Self {
            limits: None,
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

    /// Encode tightly packed 8-bit sRGB RGB bytes (`3 * width * height`, opaque).
    ///
    /// Rejects zero dimensions, dimension overflow, short slices, and trailing bytes.
    pub fn encode_rgb8_srgb(
        &self,
        bytes: &[u8],
        width: u32,
        height: u32,
        stop: Option<&dyn Stop>,
    ) -> crate::Result<Vec<u8>> {
        let view = packed_byte_view(bytes, width, height, PixelFormat::RGB8_SRGB)?;
        encode_with_config(view, self, stop.unwrap_or(&enough::Unstoppable))
    }

    /// Encode tightly packed 8-bit sRGB straight-alpha RGBA bytes (`4 * width * height`).
    ///
    /// Rejects zero dimensions, dimension overflow, short slices, and trailing bytes.
    pub fn encode_rgba8_srgb(
        &self,
        bytes: &[u8],
        width: u32,
        height: u32,
        stop: Option<&dyn Stop>,
    ) -> crate::Result<Vec<u8>> {
        let view = packed_byte_view(bytes, width, height, PixelFormat::RGBA8_SRGB)?;
        encode_with_config(view, self, stop.unwrap_or(&enough::Unstoppable))
    }
}

/// Decoding configuration for QOI format.
///
/// By default (`strict = true`), decoding requires the 8-byte QOI end marker,
/// exact pixel count, and no trailing bytes. Call [`with_strict(false)`](Self::with_strict)
/// (or set a permissive `zencodec::decode::DecodePolicy` with `strict(false)` on the job)
/// to accept missing end markers or trailing bytes.
///
/// Implements [`zencodec::decode::DecoderConfig`].
#[derive(Clone, Debug)]
pub struct QoiDecoderConfig {
    pub(crate) limits: Option<Limits>,
    pub(crate) strict: bool,
}

impl Default for QoiDecoderConfig {
    fn default() -> Self {
        Self::new()
    }
}

impl QoiDecoderConfig {
    /// Create a new QOI decoder config with strict end-marker validation enabled.
    pub const fn new() -> Self {
        Self {
            limits: None,
            strict: true,
        }
    }

    /// Require a valid 8-byte end marker, exact pixel count, and no trailing bytes.
    ///
    /// Defaults to `true`. Set `false` to accept streams missing the end marker
    /// or carrying trailing data after the last pixel.
    pub const fn with_strict(mut self, strict: bool) -> Self {
        self.strict = strict;
        self
    }

    /// Whether strict end-marker and trailer validation is enabled.
    pub const fn strict(&self) -> bool {
        self.strict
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

pub(crate) fn encode_with_config(
    view: PixelView<'_>,
    config: &QoiEncoderConfig,
    stop: &dyn Stop,
) -> crate::Result<Vec<u8>> {
    validate_opaque_alpha(&view, stop)?;
    if let Some(limits) = &config.limits {
        limits.check(view.width(), view.height())?;
        // Every QOI file is at least the 14-byte header + 8-byte end marker.
        limits::check_encode_memory(22, Some(limits))?;
    }
    let unsupported = || {
        whereat::at!(BitmapError::UnsupportedVariant(
            UnsupportedKind::Feature,
            "QOI requires 8-bit sRGB or linear-sRGB pixels".into(),
        ))
    };
    let format = view.format();
    if !format.packing().is_full() {
        return Err(unsupported());
    }
    let layout = match (format.sample(), format.order(), format.alpha()) {
        (SampleType::U8, ChannelOrder::Rgb, AlphaMode::None) => PixelLayout::Rgb8,
        (SampleType::U8, ChannelOrder::Bgr, AlphaMode::None) => PixelLayout::Bgr8,
        (SampleType::U8, ChannelOrder::Bgrx, AlphaMode::Undefined) => PixelLayout::Bgrx8,
        (SampleType::U8, ChannelOrder::Rgba, AlphaMode::Straight | AlphaMode::Opaque) => {
            PixelLayout::Rgba8
        }
        (SampleType::U8, ChannelOrder::Bgra, AlphaMode::Straight | AlphaMode::Opaque) => {
            PixelLayout::Bgra8
        }
        _ => return Err(unsupported()),
    };
    let color = format.color().clone().with_alpha(AlphaMode::None);
    let linear = if color == ColorSpace::LINEAR_SRGB {
        true
    } else if color == ColorSpace::SRGB {
        false
    } else {
        return Err(unsupported());
    };
    let contiguous_copy = if view.as_contiguous_bytes().is_some() {
        0usize
    } else {
        (view.width() as usize)
            .checked_mul(view.height() as usize)
            .and_then(|px| px.checked_mul(layout.bytes_per_pixel()))
            .ok_or_else(|| {
                whereat::at!(BitmapError::DimensionsTooLarge {
                    width: view.width(),
                    height: view.height(),
                })
            })?
    };
    if let Some(limits) = &config.limits {
        // Swizzled layouts allocate a contiguous RGB/RGBA working copy alongside output.
        let swizzle_buf = match layout {
            PixelLayout::Rgb8 | PixelLayout::Rgba8 => 0usize,
            _ => (view.width() as usize)
                .checked_mul(view.height() as usize)
                .and_then(|px| px.checked_mul(layout.bytes_per_pixel()))
                .ok_or_else(|| {
                    whereat::at!(BitmapError::DimensionsTooLarge {
                        width: view.width(),
                        height: view.height(),
                    })
                })?,
        };
        let min_qoi = if view.width() > 0 && view.height() > 0 {
            23usize
        } else {
            22usize
        };
        limits::check_encode_memory(
            contiguous_copy
                .saturating_add(swizzle_buf)
                .saturating_add(min_qoi),
            Some(limits),
        )?;
    }
    stop.check()
        .map_err(|reason| whereat::at!(BitmapError::from(reason)))?;
    let bytes = copy_view_to_contiguous_stop(&view, stop)?;
    let live_bytes = match &bytes {
        alloc::borrow::Cow::Borrowed(_) => 0,
        alloc::borrow::Cow::Owned(v) => v.capacity(),
    };
    encode_with_limits(
        &bytes,
        view.width(),
        view.height(),
        layout,
        linear,
        live_bytes,
        config.limits.as_ref(),
        stop,
    )
}

/// Borrow contiguous view bytes directly, or copy strided rows into a
/// fallibly allocated buffer in `CANCEL_BLOCK_PIXELS` chunks with cancellation
/// polling so wide/tall padded rasters stay well under the 20 ms limit.
pub(crate) fn copy_view_to_contiguous_stop<'a>(
    view: &'a PixelView<'_>,
    stop: &dyn Stop,
) -> crate::Result<alloc::borrow::Cow<'a, [u8]>> {
    if let Some(bytes) = view.as_contiguous_bytes() {
        return Ok(alloc::borrow::Cow::Borrowed(bytes));
    }
    let bpp = view.format().layout().bytes_per_pixel();
    let w = view.width() as usize;
    let h = view.height() as usize;
    let row_bytes = w.checked_mul(bpp).ok_or_else(|| {
        whereat::at!(BitmapError::DimensionsTooLarge {
            width: view.width(),
            height: view.height(),
        })
    })?;
    let total = row_bytes.checked_mul(h).ok_or_else(|| {
        whereat::at!(BitmapError::DimensionsTooLarge {
            width: view.width(),
            height: view.height(),
        })
    })?;
    let mut out = Vec::new();
    out.try_reserve_exact(total)
        .map_err(|_| whereat::at!(BitmapError::OutOfMemory("QOI contiguous copy".into())))?;
    let block_bytes = decode::CANCEL_BLOCK_PIXELS * bpp;
    let mut pixels_since_check = 0usize;
    for y in 0..h {
        let row = &view.row(y as u32)[..row_bytes];
        for chunk in row.chunks(block_bytes) {
            if pixels_since_check >= decode::CANCEL_BLOCK_PIXELS {
                stop.check()
                    .map_err(|r| whereat::at!(BitmapError::from(r)))?;
                pixels_since_check = 0;
            }
            out.extend_from_slice(chunk);
            pixels_since_check += chunk.len() / bpp;
        }
    }
    Ok(alloc::borrow::Cow::Owned(out))
}

/// Decode QOI data to RGB8 or RGBA8 pixels with strict end-marker validation.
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

/// Decode QOI data, honoring an explicit [`AllocPref`] at the output-buffer
/// allocation.
pub(crate) fn decode_with_alloc_pref<'a>(
    data: &'a [u8],
    limits: Option<&Limits>,
    alloc_pref: AllocPref,
    stop: &dyn Stop,
) -> crate::Result<DecodeOutput<'a>> {
    Ok(decode_with_header_and_alloc_pref(data, limits, alloc_pref, true, stop)?.0)
}

/// Decode QOI data along with its parsed header metadata.
pub(crate) fn decode_with_header_and_alloc_pref<'a>(
    data: &'a [u8],
    limits: Option<&Limits>,
    alloc_pref: AllocPref,
    strict: bool,
    stop: &dyn Stop,
) -> crate::Result<(DecodeOutput<'a>, decode::QoiHeaderInfo)> {
    let hdr = decode::parse_header(data)?;
    let (width, height, has_alpha) = (hdr.width, hdr.height, hdr.has_alpha);
    limits::check_dimensions(width, height, limits)?;
    let channels: usize = if has_alpha { 4 } else { 3 };
    let out_bytes = (width as usize)
        .checked_mul(height as usize)
        .and_then(|px| px.checked_mul(channels))
        .ok_or_else(|| {
            whereat::at!(BitmapError::OutOfMemory(
                "output size overflows usize".into()
            ))
        })?;
    limits::check_output_size(out_bytes, limits)?;
    stop.check()
        .map_err(|r| whereat::at!(BitmapError::from(r)))?;
    let pixels = decode::decode_pixels(data, width, height, has_alpha, alloc_pref, strict, stop)?;
    let layout = if has_alpha {
        PixelLayout::Rgba8
    } else {
        PixelLayout::Rgb8
    };
    let decoded = DecodeOutput::owned(pixels, width, height, layout);
    let decoded = if hdr.is_linear {
        decoded.with_pixel_format(hdr.pixel_format())
    } else {
        decoded
    };
    Ok((decoded, hdr))
}

/// Encode pixels as QOI while enforcing `limits.max_memory_bytes` before every allocation.
#[allow(clippy::too_many_arguments)]
pub(crate) fn encode_with_limits(
    pixels: &[u8],
    width: u32,
    height: u32,
    layout: PixelLayout,
    linear: bool,
    live_bytes: usize,
    limits: Option<&Limits>,
    stop: &dyn Stop,
) -> crate::Result<Vec<u8>> {
    encode::encode_qoi_with_limits(
        pixels, width, height, layout, linear, live_bytes, limits, stop,
    )
}

/// Encode pixels as QOI.
#[cfg(all(test, feature = "rgb", feature = "imgref"))]
pub(crate) fn encode(
    pixels: &[u8],
    width: u32,
    height: u32,
    layout: PixelLayout,
    linear: bool,
    stop: &dyn Stop,
) -> crate::Result<Vec<u8>> {
    encode::encode_qoi(pixels, width, height, layout, linear, stop)
}
