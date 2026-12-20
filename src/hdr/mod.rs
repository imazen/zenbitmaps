//! Radiance HDR (.hdr / RGBE) image format decoder and encoder (internal).
//!
//! Radiance HDR stores high dynamic range images using RGBE encoding
//! or XYZE (shared exponent). Output is native-endian linear RGB or CIE XYZ f32.

pub(crate) mod decode;
pub(crate) mod encode;

use crate::alloc_util::AllocPref;
use crate::decode::{DecodeOutput, buffer_error};
use crate::error::BitmapError;
use crate::limits::{self, Limits};
use crate::pixel::packed_byte_view;
use alloc::{string::String, vec::Vec};
use enough::Stop;
use whereat::at;
use zenpixels::{CustomPrimaries, PixelBuf, PixelFormat, PixelView};

pub use decode::HdrReadOptions;
pub use encode::{HdrCompression, HdrSamplePolicy, HdrWriteOptions};

/// Encoding configuration for Radiance HDR (RGBE or XYZE).
///
/// Accepts linear RGB F32, photometric XYZ F32, linear RGB8, or sRGB RGB8
/// (linearized during encoding). By default [`HdrSamplePolicy::Exact`] rejects
/// samples that would change under RGBE/XYZE shared-exponent quantization; call
/// [`with_sample_policy(HdrSamplePolicy::Quantize)`](Self::with_sample_policy)
/// to opt into shared-exponent quantization.
///
/// With the `zencodec` feature enabled, also implements `zencodec::encode::EncoderConfig`.
#[derive(Clone, Debug)]
pub struct HdrEncoderConfig {
    pub(crate) compression: HdrCompression,
    pub(crate) sample_policy: HdrSamplePolicy,
    pub(crate) column_major: bool,
    pub(crate) reverse_x: bool,
    pub(crate) reverse_y: bool,
    pub(crate) view: Option<String>,
    pub(crate) aspect: Option<f32>,
    pub(crate) exposure: f32,
    pub(crate) color_correction: [f32; 3],
    pub(crate) xyze_rgb_primaries: Option<CustomPrimaries>,
    pub(crate) limits: Option<Limits>,
    #[cfg(feature = "zencodec")]
    pub(crate) decode_complexity: Option<zencodec::encode::DecodeComplexity>,
}

impl Default for HdrEncoderConfig {
    fn default() -> Self {
        Self::new()
    }
}

impl HdrEncoderConfig {
    /// Create a new HDR encoder config with default top-down auto-RLE and exact sample validation.
    pub const fn new() -> Self {
        Self {
            compression: HdrCompression::Auto,
            sample_policy: HdrSamplePolicy::Exact,
            column_major: false,
            reverse_x: false,
            reverse_y: false,
            view: None,
            aspect: None,
            exposure: 1.0,
            color_correction: [1.0; 3],
            xyze_rgb_primaries: None,
            limits: None,
            #[cfg(feature = "zencodec")]
            decode_complexity: None,
        }
    }

    /// Select flat or scanline-RLE file storage.
    pub const fn with_compression(mut self, compression: HdrCompression) -> Self {
        self.compression = compression;
        self
    }

    /// Configured scanline compression mode.
    pub const fn compression(&self) -> HdrCompression {
        self.compression
    }

    /// Select whether to allow shared-exponent quantization of the input samples.
    pub const fn with_sample_policy(mut self, sample_policy: HdrSamplePolicy) -> Self {
        self.sample_policy = sample_policy;
        self
    }

    /// Configured sample quantization policy.
    pub const fn sample_policy(&self) -> HdrSamplePolicy {
        self.sample_policy
    }

    /// Store columns as scanlines. Source coordinates remain top-left.
    pub const fn with_column_major(mut self, column_major: bool) -> Self {
        self.column_major = column_major;
        self
    }

    /// Whether scanlines are stored column-major.
    pub const fn column_major(&self) -> bool {
        self.column_major
    }

    /// Reverse file order along the horizontal axis.
    pub const fn with_reverse_x(mut self, reverse: bool) -> Self {
        self.reverse_x = reverse;
        self
    }

    /// Whether horizontal order is reversed on disk.
    pub const fn reverse_x(&self) -> bool {
        self.reverse_x
    }

    /// Reverse file order along the vertical axis.
    pub const fn with_reverse_y(mut self, reverse: bool) -> Self {
        self.reverse_y = reverse;
        self
    }

    /// Whether vertical order is reversed on disk.
    pub const fn reverse_y(&self) -> bool {
        self.reverse_y
    }

    /// Include a single `VIEW` header record.
    pub fn with_view(mut self, view: impl Into<String>) -> Self {
        self.view = Some(view.into());
        self
    }

    /// Configured `VIEW` header record, if any.
    pub fn view(&self) -> Option<&str> {
        self.view.as_deref()
    }

    /// Include a positive finite `PIXASPECT` ratio.
    pub const fn with_pixel_aspect_ratio(mut self, ratio: f32) -> Self {
        self.aspect = Some(ratio);
        self
    }

    /// Configured `PIXASPECT` ratio, if any.
    pub const fn pixel_aspect_ratio(&self) -> Option<f32> {
        self.aspect
    }

    /// Apply a positive finite exposure to stored float samples.
    pub const fn with_exposure(mut self, exposure: f32) -> Self {
        self.exposure = exposure;
        self
    }

    /// Configured `EXPOSURE` factor.
    pub const fn exposure(&self) -> f32 {
        self.exposure
    }

    /// Apply RGB correction factors before storing float samples.
    pub const fn with_color_correction(mut self, factors: [f32; 3]) -> Self {
        self.color_correction = factors;
        self
    }

    /// Configured `COLORCORR` RGB factors.
    pub const fn color_correction(&self) -> [f32; 3] {
        self.color_correction
    }

    /// Supply and record the RGB coordinate frame for an XYZE correction.
    pub const fn with_xyze_rgb_primaries(mut self, primaries: CustomPrimaries) -> Self {
        self.xyze_rgb_primaries = Some(primaries);
        self
    }

    /// Configured XYZE RGB primaries, if any.
    pub const fn xyze_rgb_primaries(&self) -> Option<CustomPrimaries> {
        self.xyze_rgb_primaries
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

    pub(crate) fn write_options(&self) -> HdrWriteOptions<'_> {
        let mut opts = HdrWriteOptions::new()
            .with_compression(self.compression)
            .with_sample_policy(self.sample_policy)
            .with_column_major(self.column_major)
            .with_reverse_x(self.reverse_x)
            .with_reverse_y(self.reverse_y)
            .with_exposure(self.exposure)
            .with_color_correction(self.color_correction);
        if let Some(view) = self.view.as_deref() {
            opts = opts.with_view(view);
        }
        if let Some(ratio) = self.aspect {
            opts = opts.with_pixel_aspect_ratio(ratio);
        }
        if let Some(primaries) = self.xyze_rgb_primaries {
            opts = opts.with_xyze_rgb_primaries(primaries);
        }
        opts
    }

    #[cfg(feature = "zencodec")]
    pub(crate) fn is_default_streaming(&self) -> bool {
        self.compression == HdrCompression::Auto
            && !self.column_major
            && !self.reverse_x
            && !self.reverse_y
            && self.view.is_none()
            && self.aspect.is_none()
            && self.exposure == 1.0
            && self.color_correction == [1.0; 3]
            && self.xyze_rgb_primaries.is_none()
    }

    /// Encode tightly packed 32-bit native-endian linear-light RGB `f32` bytes
    /// (`12 * width * height`, 4-byte aligned).
    ///
    /// Honors this config's [`HdrSamplePolicy`] (default [`HdrSamplePolicy::Exact`];
    /// call [`with_sample_policy(HdrSamplePolicy::Quantize)`](Self::with_sample_policy)
    /// to allow RGBE shared-exponent quantization). Rejects zero dimensions, dimension
    /// overflow, short slices, trailing bytes, and buffers not aligned to `f32`.
    pub fn encode_rgbf32_ne_linear(
        &self,
        bytes: &[u8],
        width: u32,
        height: u32,
        stop: impl Stop,
    ) -> crate::Result<Vec<u8>> {
        let view = packed_byte_view(bytes, width, height, PixelFormat::RGBF32_LINEAR)?;
        encode_with_config(view, self, &stop)
    }
}

/// Decoding configuration for Radiance HDR (RGBE/XYZE) format.
///
/// With the `zencodec` feature enabled, also implements `zencodec::decode::DecoderConfig`.
#[derive(Clone, Debug)]
pub struct HdrDecoderConfig {
    pub(crate) limits: Option<Limits>,
    pub(crate) read_options: HdrReadOptions,
}

impl Default for HdrDecoderConfig {
    fn default() -> Self {
        Self::new()
    }
}

impl HdrDecoderConfig {
    /// Create a new HDR decoder config with default settings.
    pub const fn new() -> Self {
        Self {
            limits: None,
            read_options: HdrReadOptions::new(),
        }
    }

    /// Supply fallback RGB primaries for RGBE and XYZE color correction.
    pub const fn with_read_options(mut self, options: HdrReadOptions) -> Self {
        self.read_options = options;
        self
    }

    /// Configured Radiance read options.
    pub const fn read_options(&self) -> HdrReadOptions {
        self.read_options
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

pub(crate) fn estimate_encode_min_bytes(
    width: u32,
    height: u32,
    column_major: bool,
    bpp: usize,
) -> crate::Result<usize> {
    let line_len = if column_major { height } else { width } as usize;
    let _ = bpp;
    // Header (~45 B) + scanline RGBE scratch (4*line_len).
    line_len
        .checked_mul(4)
        .and_then(|n| n.checked_add(45))
        .ok_or_else(|| at!(BitmapError::DimensionsTooLarge { width, height }))
}

pub(crate) fn encode_with_config(
    pixels: PixelView<'_>,
    config: &HdrEncoderConfig,
    stop: &dyn Stop,
) -> crate::Result<Vec<u8>> {
    crate::require_display_order(&pixels)?;
    if let Some(limits) = &config.limits {
        limits.check(pixels.width(), pixels.height())?;
        let min_bytes = estimate_encode_min_bytes(
            pixels.width(),
            pixels.height(),
            config.column_major,
            pixels.format().layout().bytes_per_pixel(),
        )?;
        limits::check_encode_memory(min_bytes, Some(limits))?;
    }
    encode::encode_view_with_limits(pixels, config.write_options(), config.limits.as_ref(), stop)
}

pub(crate) fn decode_with_config(
    data: &[u8],
    config: &HdrDecoderConfig,
    stop: &dyn Stop,
) -> crate::Result<PixelBuf> {
    let header = decode::parse_header_with_options(data, config.read_options)?;
    let bytes = decode_with_header(
        data,
        &header,
        config.limits.as_ref(),
        AllocPref::CodecDefault,
        stop,
    )?;
    PixelBuf::from_bytes(bytes, header.width, header.height, header.pixel_format())
        .map_err(buffer_error)
}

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
