//! TGA (Targa) image format decoder and encoder.
//!
//! TGA is a raster format supporting truecolor (15/16/24/32-bit), grayscale,
//! and color-mapped images with optional RLE compression and TGA 2.0 extensions.

pub(crate) mod decode;
mod encode;
pub(crate) mod extension;
pub(crate) mod variants;
pub use encode::TgaCompression;
pub use extension::{TgaDeveloperDirectory, TgaExtension};
pub use variants::{TgaInterleave, TgaMetadata, TgaOrigin, TgaWriteOptions};

use crate::alloc_util::AllocPref;
use crate::decode::{DecodeOutput, buffer_error};
use crate::error::BitmapError;
use crate::limits::{self, Limits};
use crate::pixel::{PixelLayout, packed_byte_view, validate_opaque_alpha};
use alloc::{string::String, vec::Vec};
use enough::Stop;
use zenpixels::{AlphaMode, PixelBuf, PixelFormat, PixelView};

/// Encoding configuration for TGA format.
///
/// By default writes uncompressed bottom-left TGA 1.0 (rejecting premultiplied
/// alpha). Call [`with_extension(true)`](Self::with_extension),
/// [`with_gamma`](Self::with_gamma), [`with_pixel_aspect_ratio`](Self::with_pixel_aspect_ratio),
/// or [`with_author`](Self::with_author) to emit TGA 2.0 metadata (which also
/// enables premultiplied alpha).
///
/// With the `zencodec` feature enabled, also implements `zencodec::encode::EncoderConfig`.
#[derive(Clone, Debug)]
pub struct TgaEncoderConfig {
    pub(crate) compression: TgaCompression,
    pub(crate) origin: TgaOrigin,
    pub(crate) interleave: TgaInterleave,
    pub(crate) extension: bool,
    pub(crate) gamma: Option<(u16, u16)>,
    pub(crate) aspect: Option<(u16, u16)>,
    pub(crate) author: Option<String>,
    pub(crate) limits: Option<Limits>,
    #[cfg(feature = "zencodec")]
    pub(crate) decode_complexity: Option<zencodec::encode::DecodeComplexity>,
}

impl Default for TgaEncoderConfig {
    fn default() -> Self {
        Self::new()
    }
}

impl TgaEncoderConfig {
    /// Create a new TGA encoder config with default uncompressed bottom-left TGA 1.0 settings.
    pub const fn new() -> Self {
        Self {
            compression: TgaCompression::Uncompressed,
            origin: TgaOrigin::BottomLeft,
            interleave: TgaInterleave::None,
            extension: false,
            gamma: None,
            aspect: None,
            author: None,
            limits: None,
            #[cfg(feature = "zencodec")]
            decode_complexity: None,
        }
    }

    /// Select uncompressed storage or run-length encoded packets.
    pub const fn with_compression(mut self, compression: TgaCompression) -> Self {
        self.compression = compression;
        self
    }

    /// Configured compression mode.
    pub const fn compression(&self) -> TgaCompression {
        self.compression
    }

    /// Select file-order corner. Source views are always in top-left display order.
    pub const fn with_origin(mut self, origin: TgaOrigin) -> Self {
        self.origin = origin;
        self
    }

    /// Configured file-order origin.
    pub const fn origin(&self) -> TgaOrigin {
        self.origin
    }

    /// Select legacy TGA scanline interleave (incompatible with TGA 2.0 footer).
    pub const fn with_interleave(mut self, interleave: TgaInterleave) -> Self {
        self.interleave = interleave;
        self
    }

    /// Configured scanline interleave.
    pub const fn interleave(&self) -> TgaInterleave {
        self.interleave
    }

    /// Include TGA 2.0 extension and footer, enabling premultiplied alpha declaration.
    pub const fn with_extension(mut self, extension: bool) -> Self {
        self.extension = extension;
        self
    }

    /// Whether TGA 2.0 extension emission is explicitly enabled.
    pub const fn extension(&self) -> bool {
        self.extension
    }

    /// Write an exact TGA 2.0 gamma ratio (`numerator / denominator`, both nonzero).
    pub const fn with_gamma(mut self, numerator: u16, denominator: u16) -> Self {
        self.gamma = Some((numerator, denominator));
        self
    }

    /// Configured TGA 2.0 gamma ratio, if any.
    pub const fn gamma(&self) -> Option<(u16, u16)> {
        self.gamma
    }

    /// Write an exact TGA 2.0 pixel width-to-height ratio (both nonzero).
    pub const fn with_pixel_aspect_ratio(mut self, numerator: u16, denominator: u16) -> Self {
        self.aspect = Some((numerator, denominator));
        self
    }

    /// Configured pixel aspect ratio, if any.
    pub const fn pixel_aspect_ratio(&self) -> Option<(u16, u16)> {
        self.aspect
    }

    /// Write a TGA 2.0 ASCII author name of up to 40 bytes.
    pub fn with_author(mut self, author: impl Into<String>) -> Self {
        self.author = Some(author.into());
        self
    }

    /// Configured TGA 2.0 author name, if any.
    pub fn author(&self) -> Option<&str> {
        self.author.as_deref()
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

    pub(crate) fn has_tga2_options(&self) -> bool {
        self.extension || self.gamma.is_some() || self.aspect.is_some() || self.author.is_some()
    }

    pub(crate) fn is_plain_tga1(&self) -> bool {
        self.origin == TgaOrigin::BottomLeft
            && self.interleave == TgaInterleave::None
            && !self.has_tga2_options()
    }

    pub(crate) fn write_options(&self) -> TgaWriteOptions<'_> {
        let mut opts = TgaWriteOptions::new()
            .with_compression(self.compression)
            .with_origin(self.origin)
            .with_interleave(self.interleave)
            .with_extension(self.extension);
        if let Some((n, d)) = self.gamma {
            opts = opts.with_gamma(n, d);
        }
        if let Some((n, d)) = self.aspect {
            opts = opts.with_pixel_aspect_ratio(n, d);
        }
        if let Some(author) = self.author.as_deref() {
            opts = opts.with_metadata(TgaMetadata::new().with_author(author));
        }
        opts
    }

    /// Encode tightly packed 8-bit sRGB RGB bytes (`3 * width * height`, opaque).
    ///
    /// Rejects zero dimensions, dimension overflow, short slices, and trailing bytes.
    pub fn encode_rgb8_srgb(
        &self,
        bytes: &[u8],
        width: u32,
        height: u32,
        stop: impl Stop,
    ) -> crate::Result<Vec<u8>> {
        let view = packed_byte_view(bytes, width, height, PixelFormat::RGB8_SRGB)?;
        encode_with_config(view, self, &stop)
    }

    /// Encode tightly packed 8-bit sRGB straight-alpha RGBA bytes (`4 * width * height`).
    ///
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
}

/// Decoding configuration for TGA format.
///
/// By default (`extension_color = true`), decoding honors TGA 2.0 extension
/// gamma and alpha association (for example decoding associated-alpha files as
/// [`zenpixels::AlphaMode::Premultiplied`]). Incremental streaming decoders wait
/// for EOF to read the TGA 2.0 footer unless [`with_extension_color(false)`](Self::with_extension_color)
/// is selected.
///
/// With the `zencodec` feature enabled, also implements `zencodec::decode::DecoderConfig`.
#[derive(Clone, Debug)]
pub struct TgaDecoderConfig {
    pub(crate) limits: Option<Limits>,
    pub(crate) extension_color: bool,
}

impl Default for TgaDecoderConfig {
    fn default() -> Self {
        Self::new()
    }
}

impl TgaDecoderConfig {
    /// Create a new TGA decoder config honoring TGA 2.0 extension color and alpha metadata.
    pub const fn new() -> Self {
        Self {
            limits: None,
            extension_color: true,
        }
    }

    /// Honor the TGA 2.0 extension gamma and alpha association (default `true`).
    ///
    /// Set `false` to ignore TGA 2.0 footers and allow streaming incremental
    /// decoding before EOF.
    pub const fn with_extension_color(mut self, enabled: bool) -> Self {
        self.extension_color = enabled;
        self
    }

    /// Whether TGA 2.0 extension color and alpha metadata are applied.
    pub const fn extension_color(&self) -> bool {
        self.extension_color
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

    #[cfg(feature = "zencodec")]
    pub(crate) fn inspect_extension<'a>(
        &self,
        data: &'a [u8],
    ) -> crate::Result<Option<TgaExtension<'a>>> {
        if self.extension_color {
            extension::inspect(data)
        } else {
            Ok(None)
        }
    }
}

pub(crate) fn estimate_encode_min_bytes(
    width: u32,
    height: u32,
    format: &PixelFormat,
    config: &TgaEncoderConfig,
) -> crate::Result<usize> {
    let bpp = format.layout().bytes_per_pixel();
    let w = width as usize;
    let h = height as usize;
    let footer_ext = if config.has_tga2_options() || format.alpha() == AlphaMode::Premultiplied {
        495usize + 26usize
    } else {
        0usize
    };
    let payload = if config.compression == TgaCompression::Uncompressed {
        w.checked_mul(h)
            .and_then(|px| px.checked_mul(bpp))
            .ok_or_else(|| whereat::at!(BitmapError::DimensionsTooLarge { width, height }))?
    } else {
        // RLE always allocates at least one scanline buffer + header + minimal RLE stream.
        w.checked_mul(bpp)
            .ok_or_else(|| whereat::at!(BitmapError::DimensionsTooLarge { width, height }))?
    };
    18usize
        .checked_add(payload)
        .and_then(|n| n.checked_add(footer_ext))
        .ok_or_else(|| whereat::at!(BitmapError::DimensionsTooLarge { width, height }))
}

pub(crate) fn encode_with_config(
    pixels: PixelView<'_>,
    config: &TgaEncoderConfig,
    stop: &dyn Stop,
) -> crate::Result<Vec<u8>> {
    validate_opaque_alpha(&pixels, stop)?;
    if let Some(limits) = &config.limits {
        limits.check(pixels.width(), pixels.height())?;
        let min_bytes =
            estimate_encode_min_bytes(pixels.width(), pixels.height(), pixels.format(), config)?;
        limits::check_encode_memory(min_bytes, Some(limits))?;
    }
    let format = pixels.format();
    if !config.has_tga2_options() && format.alpha() == AlphaMode::Premultiplied {
        return Err(whereat::at!(BitmapError::UnsupportedVariant(
            crate::UnsupportedKind::Feature,
            "premultiplied TGA requires TGA 2.0 extension (with_extension(true))".into(),
        )));
    }
    let out = if config.is_plain_tga1() {
        let straight_equiv = if format.alpha() == AlphaMode::Opaque {
            format.clone().with_alpha(AlphaMode::Straight).ok()
        } else {
            None
        };
        let effective = straight_equiv.as_ref().unwrap_or(format);
        if let Some(layout) = native_layout(effective).filter(|l| &l.default_format() == effective)
            && let Some(bytes) = pixels.as_contiguous_bytes()
            && config
                .limits
                .as_ref()
                .and_then(|l| l.max_memory_bytes)
                .is_none()
        {
            stop.check()
                .map_err(|reason| whereat::at!(BitmapError::from(reason)))?;
            encode(
                bytes,
                pixels.width(),
                pixels.height(),
                layout,
                config.compression,
                stop,
            )?
        } else {
            variants::encode_with_limits(
                pixels,
                None,
                config.write_options(),
                config.limits.as_ref(),
                stop,
            )?
        }
    } else {
        variants::encode_with_limits(
            pixels,
            None,
            config.write_options(),
            config.limits.as_ref(),
            stop,
        )?
    };
    limits::check_encode_memory(out.len(), config.limits.as_ref())?;
    Ok(out)
}

pub(crate) fn decode_with_config(
    data: &[u8],
    config: &TgaDecoderConfig,
    stop: &dyn Stop,
) -> crate::Result<PixelBuf> {
    let decoded = if config.extension_color {
        decode_with_extension(data, config.limits.as_ref(), AllocPref::CodecDefault, stop)?
    } else {
        decode_with_alloc_pref(data, config.limits.as_ref(), AllocPref::CodecDefault, stop)?
    };
    decoded.into_pixel_buf().map_err(buffer_error)
}

/// Inspect the developer directory referenced by a TGA 2.0 footer.
pub fn inspect_developer(data: &[u8]) -> crate::Result<Option<TgaDeveloperDirectory<'_>>> {
    extension::inspect_developer(data)
}

/// Inspect the TGA 2.0 extension without decoding pixels.
pub fn inspect_extension(data: &[u8]) -> crate::Result<Option<TgaExtension<'_>>> {
    extension::inspect(data)
}

/// Encode a truecolor or grayscale TGA with full TGA 2.0 authored metadata,
/// including RGB555 and ARGB1555 views, postage stamps, color correction tables,
/// developer directories, and scanline tables.
pub fn encode_with_options(
    pixels: PixelView<'_>,
    options: TgaWriteOptions<'_>,
    stop: impl Stop,
) -> crate::Result<Vec<u8>> {
    validate_opaque_alpha(&pixels, &stop)?;
    if let Some(stamp) = options.postage_stamp() {
        validate_opaque_alpha(stamp, &stop)?;
    }
    variants::encode(pixels, None, options, &stop)
}

/// Encode indexed TGA from exact U8 or U16 generic indices and a one-row palette.
/// `palette_start` is the first code represented by the palette.
pub fn encode_indexed(
    indices: PixelView<'_>,
    palette: PixelView<'_>,
    palette_start: u16,
    options: TgaWriteOptions<'_>,
    stop: impl Stop,
) -> crate::Result<Vec<u8>> {
    validate_opaque_alpha(&indices, &stop)?;
    validate_opaque_alpha(&palette, &stop)?;
    if let Some(stamp) = options.postage_stamp() {
        validate_opaque_alpha(stamp, &stop)?;
    }
    variants::encode(indices, Some((palette, palette_start)), options, &stop)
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
