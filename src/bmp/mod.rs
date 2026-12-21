//! Full BMP image format decoder and encoder.
//!
//! Use top-level [`crate::encode_bmp`], [`crate::decode_bmp`],
//! [`crate::BmpEncoderConfig`], and [`crate::BmpDecoderConfig`] for standard BMP
//! encoding and decoding. Specialized BMP operations (metadata probing, native
//! BGR decode, calibrated/linked color resolution, indexed/bitfields/OS/2 writers,
//! and BMP arrays) live in this module.

pub(crate) mod array;
pub(crate) mod color;
pub use array::{BmpArray, BmpArrayEntry, encode_bmp_array as encode_array};
pub use color::{BmpCalibration, BmpColorReference};
pub(crate) mod decode;
pub(crate) mod encode;
pub(crate) mod huffman;
pub(crate) mod rle24;
mod utils;
pub(crate) mod variants;
pub use decode::BmpPermissiveness;
pub use variants::{BmpGrayEncoding, BmpIndexEncoding, BmpRasterOptions};

use crate::alloc_util::AllocPref;
use crate::decode::{DecodeOutput, buffer_error};
use crate::error::BitmapError;
use crate::limits::Limits;
#[cfg(test)]
use crate::pixel::PixelLayout;
use crate::pixel::{packed_byte_view, validate_opaque_alpha};
use alloc::vec::Vec;
use enough::Stop;
use whereat::at;
use zenpixels::{PixelBuf, PixelFormat, PixelView};

/// Encoding configuration for BMP format.
///
/// Supports 24-bit RGB/BGR, 32-bit RGBA/BGRA/BGRX (with V4 alpha mask),
/// 8-bit grayscale (explicit identity palette or implicit ramp), top-down or
/// bottom-up row order, physical resolution (`pels_per_meter`), and active
/// RGB ICC profiles (V5).
///
/// With the `zencodec` feature enabled, also implements `zencodec::encode::EncoderConfig`.
#[derive(Clone, Debug)]
pub struct BmpEncoderConfig {
    pub(crate) options: BmpRasterOptions,
    pub(crate) limits: Option<Limits>,
    #[cfg(feature = "zencodec")]
    pub(crate) decode_complexity: Option<zencodec::encode::DecodeComplexity>,
}

impl Default for BmpEncoderConfig {
    fn default() -> Self {
        Self::new()
    }
}

impl BmpEncoderConfig {
    /// Create a new BMP encoder config with default bottom-up 72 DPI settings.
    pub const fn new() -> Self {
        Self {
            options: BmpRasterOptions::new(),
            limits: None,
            #[cfg(feature = "zencodec")]
            decode_complexity: None,
        }
    }

    /// Apply a complete [`BmpRasterOptions`] bundle.
    pub const fn with_raster_options(mut self, options: BmpRasterOptions) -> Self {
        self.options = options;
        self
    }

    /// Configured BMP raster options.
    pub const fn raster_options(&self) -> BmpRasterOptions {
        self.options
    }

    /// Store rows in top-down order (`true`) or bottom-up (`false`, default).
    pub const fn with_top_down(mut self, top_down: bool) -> Self {
        self.options = self.options.with_top_down(top_down);
        self
    }

    /// Select the encoding of Gray8 views (explicit identity palette or implicit ramp).
    pub const fn with_gray_encoding(mut self, gray_encoding: BmpGrayEncoding) -> Self {
        self.options = self.options.with_gray_encoding(gray_encoding);
        self
    }

    /// Set exact horizontal and vertical samples per meter (0 = unspecified).
    pub const fn with_pels_per_meter(mut self, x: u32, y: u32) -> Self {
        self.options = self.options.with_pels_per_meter(x, y);
        self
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

    /// Encode tightly packed 8-bit sRGB RGB bytes (`3 * width * height`, opaque)
    /// as a 24-bit BMP.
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

    /// Encode tightly packed 8-bit sRGB straight-alpha RGBA bytes (`4 * width * height`)
    /// as a 32-bit V4 BMP with an explicit alpha mask.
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

/// Decoding configuration for BMP format.
///
/// With the `zencodec` feature enabled, also implements `zencodec::decode::DecoderConfig`.
#[derive(Clone, Debug)]
pub struct BmpDecoderConfig {
    pub(crate) limits: Option<Limits>,
    pub(crate) permissiveness: BmpPermissiveness,
}

impl Default for BmpDecoderConfig {
    fn default() -> Self {
        Self::new()
    }
}

impl BmpDecoderConfig {
    /// Create a new BMP decoder config with [`BmpPermissiveness::Standard`].
    pub const fn new() -> Self {
        Self {
            limits: None,
            permissiveness: BmpPermissiveness::Standard,
        }
    }

    /// Select how strictly malformed BMP headers and payloads are handled.
    pub const fn with_permissiveness(mut self, permissiveness: BmpPermissiveness) -> Self {
        self.permissiveness = permissiveness;
        self
    }

    /// Configured BMP permissiveness level.
    pub const fn permissiveness(&self) -> BmpPermissiveness {
        self.permissiveness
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
    pixels: PixelView<'_>,
    config: &BmpEncoderConfig,
    stop: &dyn Stop,
) -> crate::Result<Vec<u8>> {
    validate_opaque_alpha(&pixels, stop)?;
    if let Some(limits) = &config.limits {
        limits.check(pixels.width(), pixels.height())?;
        let est = encode::estimate_encoded_bytes(
            pixels.width(),
            pixels.height(),
            pixels.format(),
            config.options,
        )?;
        crate::limits::check_encode_memory(est, Some(limits))?;
    }
    let out = encode::encode_view(pixels, config.options, stop)?;
    crate::limits::check_encode_memory(out.len(), config.limits.as_ref())?;
    Ok(out)
}

pub(crate) fn decode_with_config(
    data: &[u8],
    config: &BmpDecoderConfig,
    stop: &dyn Stop,
) -> crate::Result<PixelBuf> {
    #[cfg(any(feature = "dib-png", feature = "dib-jpeg"))]
    {
        crate::embedded::stop_check(stop)?;
        if let Some(pixels) = crate::dib::decode_embedded_bmp(data, config.limits.as_ref(), stop)? {
            return Ok(pixels);
        }
    }
    decode_with_permissiveness(data, config.limits.as_ref(), config.permissiveness, stop)?
        .into_pixel_buf()
        .map_err(buffer_error)
}

/// Metadata extracted from a BMP file header.
///
/// Returned by [`probe`]. Contains resolution and color table
/// information that is not part of the pixel decode output.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct BmpMetadata {
    /// Image width in pixels.
    pub width: u32,

    /// Image height in pixels.
    pub height: u32,

    /// Color and sample layout of the decoded output. Supply the complete file
    /// to include an embedded profile that follows the pixels.
    pub pixel_format: zenpixels::PixelFormat,

    /// Horizontal resolution in DPI, derived from `biXPelsPerMeter`.
    ///
    /// `None` if the BMP header did not contain resolution info (OS/2 v1
    /// or the field was zero).
    pub dpi_x: Option<f32>,

    /// Vertical resolution in DPI, derived from `biYPelsPerMeter`.
    ///
    /// `None` if the BMP header did not contain resolution info.
    pub dpi_y: Option<f32>,

    /// Color table entries in BGRA order (up to 256).
    ///
    /// Only present for indexed-color BMPs (1, 2, 4, or 8 bits per pixel).
    /// Each entry is `[B, G, R, A]` where A is typically 0 or 255.
    pub color_table: Option<Vec<[u8; 4]>>,
}

/// Decode BMP data (output in RGB/RGBA byte order).
pub(crate) fn decode<'a>(
    data: &'a [u8],
    limits: Option<&Limits>,
    stop: &dyn Stop,
) -> crate::Result<DecodeOutput<'a>> {
    decode_with_permissiveness(data, limits, BmpPermissiveness::Standard, stop)
}

/// Decode BMP data with a specific permissiveness level.
///
/// Allocations use each site's default fallibility; for the zencodec path that
/// honors [`AllocPreference`](zencodec::AllocPreference), call
/// [`decode_with_permissiveness_and_alloc_pref`].
pub(crate) fn decode_with_permissiveness<'a>(
    data: &'a [u8],
    limits: Option<&Limits>,
    permissiveness: BmpPermissiveness,
    stop: &dyn Stop,
) -> crate::Result<DecodeOutput<'a>> {
    decode_with_permissiveness_and_alloc_pref(
        data,
        limits,
        permissiveness,
        AllocPref::CodecDefault,
        stop,
    )
}

/// Decode BMP data with a specific permissiveness level, honoring an explicit
/// [`AllocPref`] at the output-buffer (and RLE-output) allocations.
pub(crate) fn decode_with_permissiveness_and_alloc_pref<'a>(
    data: &'a [u8],
    limits: Option<&Limits>,
    permissiveness: BmpPermissiveness,
    alloc_pref: AllocPref,
    stop: &dyn Stop,
) -> crate::Result<DecodeOutput<'a>> {
    Ok(decode_with_header_and_alloc_pref(data, limits, permissiveness, alloc_pref, stop)?.0)
}

/// Decode BMP data along with the parsed header metadata.
pub(crate) fn decode_with_header_and_alloc_pref<'a>(
    data: &'a [u8],
    limits: Option<&Limits>,
    permissiveness: BmpPermissiveness,
    alloc_pref: AllocPref,
    stop: &dyn Stop,
) -> crate::Result<(DecodeOutput<'a>, decode::BmpHeader)> {
    // Resolve the pixel-count ceiling up front and parse the header *with* it,
    // so an over-cap header is rejected with a `LimitExceeded("pixel count …")`
    // resource error before the header parser's byte-availability heuristic can
    // mask it as `InvalidData`.
    let max_pixels = effective_max_pixels(limits);
    let header = decode::parse_bmp_header_with_stop(data, max_pixels, stop)?;
    check_limits(
        limits,
        &header,
        header
            .color
            .profile(data, header.layout)
            .map_or(0, <[u8]>::len),
    )?;
    stop.check()
        .map_err(|r| whereat::at!(BitmapError::from(r)))?;
    let (pixels, header) =
        decode::decode_bmp_pixels_with_header(data, permissiveness, max_pixels, alloc_pref, stop)?;
    Ok((
        DecodeOutput::owned(pixels, header.width, header.height, header.layout)
            .with_pixel_format(header.color.format(data, header.layout, header.has_alpha)),
        header,
    ))
}

/// Decode BMP data in native byte order (BGR/BGRA — no channel swizzle).
pub(crate) fn decode_native_internal<'a>(
    data: &'a [u8],
    limits: Option<&Limits>,
    stop: &dyn Stop,
) -> crate::Result<DecodeOutput<'a>> {
    let max_pixels = effective_max_pixels(limits);
    let header = decode::parse_bmp_header_with_stop(data, max_pixels, stop)?;
    check_limits(
        limits,
        &header,
        header
            .color
            .profile(data, header.layout)
            .map_or(0, <[u8]>::len),
    )?;
    stop.check()
        .map_err(|r| whereat::at!(BitmapError::from(r)))?;
    let (pixels, header) = decode::decode_bmp_pixels_native(
        data,
        BmpPermissiveness::Standard,
        max_pixels,
        AllocPref::CodecDefault,
        stop,
    )?;
    Ok(
        DecodeOutput::owned(pixels, header.width, header.height, header.layout)
            .with_pixel_format(header.color.format(data, header.layout, header.has_alpha)),
    )
}

/// Resolve the effective pixel-count ceiling from the caller's [`Limits`].
///
/// Returns the explicit `max_pixels` when set (`Some(u64::MAX)` opts out), or
/// [`crate::limits::DEFAULT_MAX_PIXELS`] when no limit was supplied — matching
/// the default applied by [`crate::limits::check_dimensions`].
fn effective_max_pixels(limits: Option<&Limits>) -> u64 {
    limits
        .and_then(|l| l.max_pixels)
        .unwrap_or(crate::limits::DEFAULT_MAX_PIXELS)
}

pub(crate) fn check_limits(
    limits: Option<&Limits>,
    header: &decode::BmpHeader,
    profile_bytes: usize,
) -> crate::Result<()> {
    let (width, height) = (header.width, header.height);
    crate::limits::check_dimensions(width, height, limits)?;
    let out_bytes = (width as usize)
        .checked_mul(height as usize)
        .and_then(|px| px.checked_mul(header.layout.bytes_per_pixel()))
        .and_then(|bytes| bytes.checked_add(profile_bytes))
        .and_then(|bytes| bytes.checked_add(header.decode_workspace))
        .ok_or_else(|| {
            whereat::at!(BitmapError::OutOfMemory(
                "output size overflows usize".into()
            ))
        })?;
    crate::limits::check_output_size(out_bytes, limits)?;
    Ok(())
}

/// Probe BMP metadata without decoding pixels.
///
/// Returns resolution (DPI), decoded pixel format, dimensions, and color table
/// information from the BMP header (including `BI_PNG`/`BI_JPEG` embedded payloads
/// when the corresponding `dib-png`/`dib-jpeg` feature is enabled).
pub fn probe(data: &[u8]) -> crate::Result<BmpMetadata> {
    /// Convert pixels-per-meter to DPI. Returns None if the value is 0.
    fn pels_to_dpi(pels: u32) -> Option<f32> {
        if pels == 0 {
            None
        } else {
            Some(pels as f32 * 0.0254)
        }
    }

    #[cfg(any(feature = "dib-png", feature = "dib-jpeg"))]
    if let Some(embedded) = crate::dib::probe_embedded_bmp(data, None, &enough::Unstoppable)? {
        return Ok(BmpMetadata {
            width: embedded.width,
            height: embedded.height,
            pixel_format: embedded.pixel_format,
            dpi_x: pels_to_dpi(embedded.x_pels_per_meter),
            dpi_y: pels_to_dpi(embedded.y_pels_per_meter),
            color_table: None,
        });
    }

    // Metadata probe reads dimensions only; it must not reject on the
    // pixel-count cap, so opt out with `u64::MAX`.
    let header = decode::parse_bmp_header(data, u64::MAX)?;

    Ok(BmpMetadata {
        width: header.width,
        height: header.height,
        pixel_format: header.color.format(data, header.layout, header.has_alpha),
        dpi_x: pels_to_dpi(header.x_pels_per_meter),
        dpi_y: pels_to_dpi(header.y_pels_per_meter),
        color_table: header.color_table,
    })
}

/// Decode BMP data in native byte order (BGR for 24-bit, BGRA for 32-bit, Gray8 for 8-bit gray),
/// skipping the BGR→RGB channel swizzle.
pub fn decode_native(
    data: &[u8],
    limits: Option<&Limits>,
    stop: impl Stop,
) -> crate::Result<PixelBuf> {
    decode_native_internal(data, limits, &stop)?
        .into_pixel_buf()
        .map_err(buffer_error)
}

/// Read a calibrated or linked BMP color reference without loading a profile.
pub fn inspect_color_reference(
    data: &[u8],
    stop: impl Stop,
) -> crate::Result<Option<BmpColorReference<'_>>> {
    #[cfg(any(feature = "dib-png", feature = "dib-jpeg"))]
    if let Some(reference) = crate::dib::inspect_embedded_bmp_reference(data, &stop)? {
        return Ok(reference);
    }
    let header =
        decode::parse_bmp_header_with_stop(data, crate::limits::DEFAULT_MAX_PIXELS, &stop)?;
    Ok(header.color.reference(data))
}

/// Resolve calibrated or linked BMP color through a caller-supplied ICC profile.
/// Never opens the file named in a linked profile. A missing profile leaves
/// ordinary BMP pixels untagged. Compressed DIBs require a resolved profile.
pub fn decode_resolving_color(
    data: &[u8],
    limits: Option<&Limits>,
    stop: impl Stop,
    resolve: impl FnOnce(BmpColorReference<'_>) -> crate::Result<Option<alloc::sync::Arc<[u8]>>>,
) -> crate::Result<PixelBuf> {
    #[cfg(any(feature = "dib-png", feature = "dib-jpeg"))]
    let resolve = {
        let mut resolver = Some(resolve);
        if let Some(pixels) =
            crate::dib::decode_embedded_bmp_resolving(data, limits, &stop, |reference| {
                resolver.take().expect("resolver invoked at most once")(reference)
            })?
        {
            return Ok(pixels);
        }
        resolver.expect("unrecognized container leaves resolver available")
    };
    let (mut decoded, header) = decode_with_header_and_alloc_pref(
        data,
        limits,
        BmpPermissiveness::Standard,
        AllocPref::CodecDefault,
        &stop,
    )?;
    if let Some(reference) = header.color.reference(data)
        && let Some(profile) = resolve(reference)?
    {
        stop.check()
            .map_err(|reason| at!(BitmapError::from(reason)))?;
        let format = decoded.pixel_format();
        let gray = format.order().is_gray_family();
        let signature = if gray { b"GRAY" } else { b"RGB " };
        check_limits(limits, &header, profile.len())?;
        if profile.len() > color::MAX_ICC_BYTES
            || color::validated_profile(&profile, signature).map(<[u8]>::len) != Some(profile.len())
        {
            return Err(at!(BitmapError::InvalidData(
                "resolved BMP ICC does not match the decoded layout".into()
            )));
        }
        let intent = match reference {
            BmpColorReference::Calibrated(calibration) => calibration.intent(),
            BmpColorReference::Linked { intent, .. } => Some(intent),
        }
        .and_then(color::windows_intent)
        .unwrap_or_else(|| color::icc_intent(&profile));
        let color_space =
            zenpixels::ColorSpace::icc(profile, if gray { 1 } else { 3 }, format.alpha(), intent);
        let format = zenpixels::PixelFormat::new(format.layout(), color_space)
            .map_err(|error| at!(BitmapError::InvalidData(alloc::format!("{error}"))))?;
        decoded = decoded.with_pixel_format(format);
    }
    decoded.into_pixel_buf().map_err(buffer_error)
}

/// Write a V4/V5 calibrated or linked-color BMP with RGB8 or straight RGBA8 samples.
/// The caller-provided reference describes the samples; no conversion is applied.
pub fn encode_color_reference(
    pixels: PixelView<'_>,
    reference: BmpColorReference<'_>,
    stop: impl Stop,
) -> crate::Result<Vec<u8>> {
    crate::require_display_order(&pixels)?;
    encode::encode_color_reference(pixels, reference, &stop)
}

/// Encode explicit U8 palette indices and a one-row RGB8 or BGR8 sRGB palette.
pub fn encode_indexed(
    indices: PixelView<'_>,
    palette: PixelView<'_>,
    encoding: BmpIndexEncoding,
    options: BmpRasterOptions,
    stop: impl Stop,
) -> crate::Result<Vec<u8>> {
    crate::require_display_order(&indices)?;
    crate::require_display_order(&palette)?;
    variants::encode_indexed(indices, palette, encoding, options, &stop)
}

/// Encode sRGB RGB or straight RGBA in a U16 or U32 bitfield pixel layout.
pub fn encode_bitfields(
    pixels: PixelView<'_>,
    options: BmpRasterOptions,
    stop: impl Stop,
) -> crate::Result<Vec<u8>> {
    crate::require_display_order(&pixels)?;
    variants::encode_bitfields(pixels, options, &stop)
}

/// Encode an OS/2 2.x BMP with 24-bit run-length compression.
pub fn encode_os2_rle24(pixels: PixelView<'_>, stop: impl Stop) -> crate::Result<Vec<u8>> {
    crate::require_display_order(&pixels)?;
    rle24::encode(pixels, &stop)
}

/// Encode a black-and-white Gray8 sRGB view using OS/2 Huffman compression.
pub fn encode_os2_huffman(pixels: PixelView<'_>, stop: impl Stop) -> crate::Result<Vec<u8>> {
    crate::require_display_order(&pixels)?;
    huffman::encode(pixels, &stop)
}

/// Encode a classic BMP for internal wire tests.
#[cfg(test)]
pub(crate) fn encode(
    pixels: &[u8],
    width: u32,
    height: u32,
    layout: PixelLayout,
    alpha: bool,
    stop: &dyn Stop,
) -> crate::Result<Vec<u8>> {
    encode::encode_bmp(pixels, width, height, layout, alpha, None, stop)
}

#[cfg(test)]
mod tests {
    use super::*;
    use enough::Unstoppable;

    /// Helper: build a minimal 24-bit 1x1 BMP with given resolution fields.
    fn make_bmp_with_resolution(x_pels: u32, y_pels: u32) -> Vec<u8> {
        let mut buf = Vec::new();
        // ── File header (14 bytes) ──
        buf.extend_from_slice(b"BM");
        // File size: 14 (file header) + 40 (DIB header) + 4 (padded row) = 58
        buf.extend_from_slice(&58u32.to_le_bytes());
        buf.extend_from_slice(&[0u8; 4]); // reserved
        buf.extend_from_slice(&54u32.to_le_bytes()); // data offset

        // ── DIB header (BITMAPINFOHEADER, 40 bytes) ──
        buf.extend_from_slice(&40u32.to_le_bytes()); // header size
        buf.extend_from_slice(&1i32.to_le_bytes()); // width
        buf.extend_from_slice(&1i32.to_le_bytes()); // height (positive = bottom-up)
        buf.extend_from_slice(&1u16.to_le_bytes()); // planes
        buf.extend_from_slice(&24u16.to_le_bytes()); // bits per pixel
        buf.extend_from_slice(&0u32.to_le_bytes()); // compression (RGB)
        buf.extend_from_slice(&4u32.to_le_bytes()); // image data size (1 pixel + 1 pad = 4)
        buf.extend_from_slice(&x_pels.to_le_bytes()); // X pixels per meter
        buf.extend_from_slice(&y_pels.to_le_bytes()); // Y pixels per meter
        buf.extend_from_slice(&0u32.to_le_bytes()); // colors used
        buf.extend_from_slice(&0u32.to_le_bytes()); // important colors

        // ── Pixel data: 1 BGR pixel + 1 byte padding ──
        buf.extend_from_slice(&[0xFF, 0x00, 0x00, 0x00]); // blue pixel + pad

        buf
    }

    /// Helper: build a minimal 8-bit indexed 2x1 BMP with a 4-color palette.
    fn make_indexed_bmp() -> Vec<u8> {
        let mut buf = Vec::new();
        let palette_bytes = 4 * 4; // 4 colors, 4 bytes each
        let row_stride = 4; // 2 pixels padded to 4-byte boundary
        let pixel_data_size = row_stride; // 1 row
        let data_offset = 14 + 40 + palette_bytes;
        let file_size = data_offset + pixel_data_size;

        // ── File header (14 bytes) ──
        buf.extend_from_slice(b"BM");
        buf.extend_from_slice(&(file_size as u32).to_le_bytes());
        buf.extend_from_slice(&[0u8; 4]); // reserved
        buf.extend_from_slice(&(data_offset as u32).to_le_bytes());

        // ── DIB header (BITMAPINFOHEADER, 40 bytes) ──
        buf.extend_from_slice(&40u32.to_le_bytes()); // header size
        buf.extend_from_slice(&2i32.to_le_bytes()); // width
        buf.extend_from_slice(&1i32.to_le_bytes()); // height
        buf.extend_from_slice(&1u16.to_le_bytes()); // planes
        buf.extend_from_slice(&8u16.to_le_bytes()); // bits per pixel
        buf.extend_from_slice(&0u32.to_le_bytes()); // compression (RGB)
        buf.extend_from_slice(&(pixel_data_size as u32).to_le_bytes());
        buf.extend_from_slice(&2835u32.to_le_bytes()); // X pixels per meter (~72 DPI)
        buf.extend_from_slice(&2835u32.to_le_bytes()); // Y pixels per meter
        buf.extend_from_slice(&4u32.to_le_bytes()); // colors used
        buf.extend_from_slice(&0u32.to_le_bytes()); // important colors

        // ── Color table (4 entries, BGRA) ──
        buf.extend_from_slice(&[0xFF, 0x00, 0x00, 0x00]); // entry 0: blue
        buf.extend_from_slice(&[0x00, 0xFF, 0x00, 0x00]); // entry 1: green
        buf.extend_from_slice(&[0x00, 0x00, 0xFF, 0x00]); // entry 2: red
        buf.extend_from_slice(&[0xFF, 0xFF, 0xFF, 0x00]); // entry 3: white

        // ── Pixel data: 2 index bytes + 2 padding ──
        buf.extend_from_slice(&[0x00, 0x02, 0x00, 0x00]); // pixel 0=blue, pixel 1=red

        buf
    }

    #[test]
    fn probe_dpi_72() {
        // 2835 pels/meter = 72.009 DPI
        let bmp = make_bmp_with_resolution(2835, 2835);
        let meta = probe(&bmp).unwrap();
        let dpi_x = meta.dpi_x.unwrap();
        let dpi_y = meta.dpi_y.unwrap();
        assert!((dpi_x - 72.0).abs() < 0.1, "expected ~72 DPI, got {dpi_x}");
        assert!((dpi_y - 72.0).abs() < 0.1, "expected ~72 DPI, got {dpi_y}");
        assert_eq!(meta.width, 1);
        assert_eq!(meta.height, 1);
        assert!(meta.color_table.is_none()); // 24-bit, no palette
    }

    #[test]
    fn probe_dpi_300() {
        // 11811 pels/meter ~= 300 DPI
        let bmp = make_bmp_with_resolution(11811, 11811);
        let meta = probe(&bmp).unwrap();
        let dpi_x = meta.dpi_x.unwrap();
        let dpi_y = meta.dpi_y.unwrap();
        assert!(
            (dpi_x - 300.0).abs() < 0.1,
            "expected ~300 DPI, got {dpi_x}"
        );
        assert!(
            (dpi_y - 300.0).abs() < 0.1,
            "expected ~300 DPI, got {dpi_y}"
        );
    }

    #[test]
    fn probe_dpi_zero() {
        let bmp = make_bmp_with_resolution(0, 0);
        let meta = probe(&bmp).unwrap();
        assert_eq!(meta.dpi_x, None);
        assert_eq!(meta.dpi_y, None);
    }

    #[test]
    fn probe_dpi_asymmetric() {
        // 3937 pels/meter ~= 100 DPI, 7874 pels/meter ~= 200 DPI
        let bmp = make_bmp_with_resolution(3937, 7874);
        let meta = probe(&bmp).unwrap();
        let dpi_x = meta.dpi_x.unwrap();
        let dpi_y = meta.dpi_y.unwrap();
        assert!(
            (dpi_x - 100.0).abs() < 0.1,
            "expected ~100 DPI, got {dpi_x}"
        );
        assert!(
            (dpi_y - 200.0).abs() < 0.1,
            "expected ~200 DPI, got {dpi_y}"
        );
    }

    #[test]
    fn probe_color_table() {
        let bmp = make_indexed_bmp();
        let meta = probe(&bmp).unwrap();

        let table = meta.color_table.as_ref().expect("expected color table");
        assert_eq!(table.len(), 4);
        // Entries are BGRA. The BMP decoder forces alpha to 255 for palette entries.
        assert_eq!(table[0], [0xFF, 0x00, 0x00, 0xFF]); // blue
        assert_eq!(table[1], [0x00, 0xFF, 0x00, 0xFF]); // green
        assert_eq!(table[2], [0x00, 0x00, 0xFF, 0xFF]); // red
        assert_eq!(table[3], [0xFF, 0xFF, 0xFF, 0xFF]); // white
    }

    #[test]
    fn probe_no_color_table_for_24bit() {
        let bmp = make_bmp_with_resolution(2835, 2835);
        let meta = probe(&bmp).unwrap();
        assert!(meta.color_table.is_none());
    }

    #[test]
    fn roundtrip_encode_preserves_dpi() {
        // Encode a 1x1 BMP and verify the DPI in the output.
        // The encoder hardcodes 2835 (72 DPI).
        let pixels = [0xFF, 0x00, 0x00]; // one RGB pixel
        let encoded = encode(&pixels, 1, 1, PixelLayout::Rgb8, false, &Unstoppable).unwrap();
        let meta = probe(&encoded).unwrap();
        let dpi_x = meta.dpi_x.unwrap();
        assert!(
            (dpi_x - 72.0).abs() < 0.1,
            "expected ~72 DPI in encoder output, got {dpi_x}"
        );
    }

    #[test]
    fn strict_size_check_overflow_rejected_without_panic() {
        fn make_strict_overflow_bmp(width: u32, height: i32, bpp: u16, image_size: u32) -> Vec<u8> {
            let mut buf = Vec::with_capacity(54);
            buf.extend_from_slice(b"BM");
            buf.extend_from_slice(&54u32.to_le_bytes()); // file size matches actual len
            buf.extend_from_slice(&[0u8; 4]); // reserved
            buf.extend_from_slice(&54u32.to_le_bytes()); // data offset
            buf.extend_from_slice(&40u32.to_le_bytes()); // BITMAPINFOHEADER
            buf.extend_from_slice(&width.to_le_bytes());
            buf.extend_from_slice(&height.to_le_bytes());
            buf.extend_from_slice(&1u16.to_le_bytes()); // planes
            buf.extend_from_slice(&bpp.to_le_bytes());
            buf.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB
            buf.extend_from_slice(&image_size.to_le_bytes());
            buf.extend_from_slice(&0u32.to_le_bytes()); // x_pels_per_meter
            buf.extend_from_slice(&0u32.to_le_bytes()); // y_pels_per_meter
            buf.extend_from_slice(&0u32.to_le_bytes()); // colors_used
            buf.extend_from_slice(&0u32.to_le_bytes()); // important_colors
            assert_eq!(buf.len(), 54);
            buf
        }

        // Regression for #27: width = 0x7C0020, large height, bpp = 1 in Strict mode
        // overflows 32-bit usize multiplication if unchecked.
        for height in [0x7FFF_FFFFi32, i32::MIN] {
            let bmp = make_strict_overflow_bmp(0x7C0020, height, 1, 1);
            // Public decode path must reject cleanly (never panic).
            assert!(
                decode_with_permissiveness(&bmp, None, BmpPermissiveness::Strict, &Unstoppable)
                    .is_err()
            );
            // Direct Strict header decode (e.g. inventory trace / opt-out max_pixels)
            // reaches the Strict size check and must return InvalidHeader without panicking.
            let err = decode::decode_bmp_pixels_with_header(
                &bmp,
                BmpPermissiveness::Strict,
                u64::MAX,
                AllocPref::CodecDefault,
                &Unstoppable,
            )
            .unwrap_err();
            assert!(
                matches!(err.error(), BitmapError::InvalidHeader(_)),
                "expected InvalidHeader for height {height}, got {err:?}"
            );
        }

        // Also overflow 64-bit u64 multiplication (row_bytes * abs_height).
        let bmp64 = make_strict_overflow_bmp(u32::MAX, i32::MAX, 32, 1);
        assert!(
            decode_with_permissiveness(&bmp64, None, BmpPermissiveness::Strict, &Unstoppable)
                .is_err()
        );
        let err64 = decode::decode_bmp_pixels_with_header(
            &bmp64,
            BmpPermissiveness::Strict,
            u64::MAX,
            AllocPref::CodecDefault,
            &Unstoppable,
        )
        .unwrap_err();
        assert!(
            matches!(err64.error(), BitmapError::InvalidHeader(_)),
            "expected InvalidHeader for u64 overflow, got {err64:?}"
        );
    }

    #[test]
    fn os2_short_palette_uses_declared_offset() {
        // Regression for #25: OS/2 12-byte header, 8 bpp, 4x1, bfOffBits = 38 (4-entry palette).
        let mut bmp = Vec::new();
        bmp.extend_from_slice(b"BM");
        bmp.extend_from_slice(&0u32.to_le_bytes()); // file size
        bmp.extend_from_slice(&[0u8; 4]); // reserved
        bmp.extend_from_slice(&38u32.to_le_bytes()); // bfOffBits = 14 + 12 + 4*3

        // OS/2 BITMAPCOREHEADER (12 bytes)
        bmp.extend_from_slice(&12u32.to_le_bytes());
        bmp.extend_from_slice(&4u16.to_le_bytes()); // width
        bmp.extend_from_slice(&1u16.to_le_bytes()); // height
        bmp.extend_from_slice(&1u16.to_le_bytes()); // planes
        bmp.extend_from_slice(&8u16.to_le_bytes()); // bpp

        // 4-entry 3-byte BGR palette at bytes 26..38
        bmp.extend_from_slice(&[
            255, 0, 0, // 0: blue
            0, 255, 0, // 1: green
            0, 0, 255, // 2: red
            255, 255, 255, // 3: white
        ]);
        // Pixel indices at bytes 38..42, followed by padding up to 900 bytes
        bmp.extend_from_slice(&[0, 1, 2, 3]);
        bmp.resize(900, 0x11);
        bmp[794..798].copy_from_slice(&[3, 3, 3, 3]);

        let meta = probe(&bmp).unwrap();
        let table = meta.color_table.as_ref().expect("expected color table");
        assert_eq!(table.len(), 4);

        let decoded = decode(&bmp, None, &Unstoppable).unwrap();
        assert_eq!(decoded.width, 4);
        assert_eq!(decoded.height, 1);
        assert_eq!(decoded.layout, PixelLayout::Rgb8);
        assert_eq!(
            decoded.pixels(),
            &[
                0, 0, 255, // blue
                0, 255, 0, // green
                255, 0, 0, // red
                255, 255, 255, // white
            ]
        );

        // An index >= 4 is out of range for the 4-entry palette under Standard mode.
        let mut bad = bmp.clone();
        bad[38] = 4;
        assert!(decode(&bad, None, &Unstoppable).is_err());
    }
}
