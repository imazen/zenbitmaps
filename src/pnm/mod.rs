//! PNM family: P1–P7 (PBM, PGM, PPM, PAM) and PFM.
//!
//! Credits: Implementation draws from [zune-ppm](https://github.com/etemesi254/zune-image)
//! by Caleb Etemesi (MIT/Apache-2.0/Zlib licensed).

pub(crate) mod decode;
pub(crate) mod encode;
pub(crate) mod pfm;
pub(crate) mod variants;

use crate::alloc_util::AllocPref;
use crate::decode::DecodeOutput;
use crate::error::{BitmapError, UnsupportedKind};
use crate::limits::{self, Limits};
use crate::pixel::{PixelLayout, packed_byte_view, validate_opaque_alpha};
use alloc::vec::Vec;
use enough::Stop;
use whereat::at;
use zenpixels::{ChannelOrder, PixelBuf, PixelCow, PixelFormat, PixelView};

pub use pfm::{PfmByteOrder, PfmOptions, PfmScaleConvention};
pub use variants::{
    PnmAlphaPolicy, PnmGrayPolicy, PnmIntegerOptions, PnmSamplePolicy, PnmTransfer, PnmVariant,
};

/// Encoding configuration for PNM/PAM/PFM formats.
///
/// Default output chooses binary PGM (P5) for grayscale, binary PPM (P6) for RGB,
/// PAM (P7) for alpha layouts, and PFM (Pf/PF) for floating-point linear views.
/// Use [`with_variant`](Self::with_variant), [`with_integer_options`](Self::with_integer_options),
/// and [`with_pfm_options`](Self::with_pfm_options) to control exact representation
/// and explicit loss opt-ins ([`PnmSamplePolicy::Round`], [`PnmAlphaPolicy::Discard`],
/// [`PnmGrayPolicy::WeightedLuma`]).
///
/// Implements [`zencodec::encode::EncoderConfig`].
#[derive(Clone, Debug)]
pub struct PnmEncoderConfig {
    pub(crate) variant: Option<PnmVariant>,
    pub(crate) pfm_options: PfmOptions,
    pub(crate) integer_options: PnmIntegerOptions,
    pub(crate) limits: Option<Limits>,
    pub(crate) decode_complexity: Option<zencodec::encode::DecodeComplexity>,
}

impl Default for PnmEncoderConfig {
    fn default() -> Self {
        Self::new()
    }
}

impl PnmEncoderConfig {
    /// Create a new PNM encoder config with default settings.
    pub const fn new() -> Self {
        Self {
            variant: None,
            pfm_options: PfmOptions::new(),
            integer_options: PnmIntegerOptions::new(),
            limits: None,
            decode_complexity: None,
        }
    }

    /// Write an explicit plain, packed, or floating-point Netpbm variant.
    ///
    /// PBM requires bilevel grayscale. PGM requires grayscale (or RGB with
    /// [`PnmGrayPolicy::WeightedLuma`]). PPM requires RGB (or RGBA with
    /// [`PnmAlphaPolicy::Discard`]). PFM requires linear 32-bit float grayscale or RGB.
    pub const fn with_variant(mut self, variant: PnmVariant) -> Self {
        self.variant = Some(variant);
        self
    }

    /// Configured explicit PNM variant, if any.
    pub const fn variant(&self) -> Option<PnmVariant> {
        self.variant
    }

    /// Set the byte order and sample scale for PFM output.
    pub const fn with_pfm_options(mut self, options: PfmOptions) -> Self {
        self.pfm_options = options;
        self
    }

    /// Configured PFM options.
    pub const fn pfm_options(&self) -> PfmOptions {
        self.pfm_options
    }

    /// Set MAXVAL, transfer, sample rounding, alpha discard, and luma policies for integer output.
    pub const fn with_integer_options(mut self, options: PnmIntegerOptions) -> Self {
        self.integer_options = options;
        self
    }

    /// Configured integer Netpbm options.
    pub const fn integer_options(&self) -> PnmIntegerOptions {
        self.integer_options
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

    pub(crate) fn default_variant_for(&self, format: &PixelFormat) -> PnmVariant {
        if self.integer_options.gray_policy() == PnmGrayPolicy::WeightedLuma {
            return PnmVariant::BinaryPgm;
        }
        match format.order() {
            ChannelOrder::Gray => PnmVariant::BinaryPgm,
            ChannelOrder::Rgb | ChannelOrder::Bgr | ChannelOrder::Bgrx => PnmVariant::BinaryPpm,
            ChannelOrder::Rgba | ChannelOrder::Bgra
                if self.integer_options.alpha_policy() == PnmAlphaPolicy::Discard =>
            {
                PnmVariant::BinaryPpm
            }
            _ => PnmVariant::Pam,
        }
    }

    pub(crate) fn explicit_variant_writer(
        &self,
        format: &PixelFormat,
    ) -> Option<Option<variants::VariantWriter>> {
        let variant = match self.variant {
            Some(PnmVariant::Pfm) => {
                return if format.sample().is_float() {
                    Some(None)
                } else {
                    None
                };
            }
            Some(v) => v,
            None => {
                if self.integer_options == PnmIntegerOptions::new() || format.sample().is_float() {
                    return Some(None);
                }
                self.default_variant_for(format)
            }
        };
        variants::VariantWriter::with_options(variant, format, self.integer_options).map(Some)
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

    /// Encode tightly packed 8-bit sRGB Gray bytes (`width * height`, opaque).
    ///
    /// Rejects zero dimensions, dimension overflow, short slices, and trailing bytes.
    pub fn encode_gray8_srgb(
        &self,
        bytes: &[u8],
        width: u32,
        height: u32,
        stop: Option<&dyn Stop>,
    ) -> crate::Result<Vec<u8>> {
        let view = packed_byte_view(bytes, width, height, PixelFormat::GRAY8_SRGB)?;
        encode_with_config(view, self, stop.unwrap_or(&enough::Unstoppable))
    }
}

/// Decoding configuration for PNM/PAM/PFM formats.
///
/// Implements [`zencodec::decode::DecoderConfig`].
#[derive(Clone, Debug)]
pub struct PnmDecoderConfig {
    pub(crate) limits: Option<Limits>,
    pub(crate) pfm_convention: PfmScaleConvention,
    pub(crate) integer_transfer: PnmTransfer,
}

impl Default for PnmDecoderConfig {
    fn default() -> Self {
        Self::new()
    }
}

impl PnmDecoderConfig {
    /// Create a new PNM decoder config with default settings.
    pub const fn new() -> Self {
        Self {
            limits: None,
            pfm_convention: PfmScaleConvention::Multiply,
            integer_transfer: PnmTransfer::Srgb,
        }
    }

    /// Select how PFM scale affects decoded floats.
    pub const fn with_pfm_scale_convention(mut self, convention: PfmScaleConvention) -> Self {
        self.pfm_convention = convention;
        self
    }

    /// Configured PFM scale convention.
    pub const fn pfm_scale_convention(&self) -> PfmScaleConvention {
        self.pfm_convention
    }

    /// Interpret integer Netpbm samples without changing their codes.
    pub const fn with_integer_transfer(mut self, transfer: PnmTransfer) -> Self {
        self.integer_transfer = transfer;
        self
    }

    /// Configured integer transfer interpretation.
    pub const fn integer_transfer(&self) -> PnmTransfer {
        self.integer_transfer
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
    format: &PixelFormat,
    config: &PnmEncoderConfig,
) -> crate::Result<usize> {
    let w = width as usize;
    let h = height as usize;
    let variant = config
        .variant
        .unwrap_or_else(|| config.default_variant_for(format));
    let min_bytes = match variant {
        PnmVariant::Pfm => {
            let channels = if format.order().is_gray_family() {
                1usize
            } else {
                3usize
            };
            w.checked_mul(h)
                .and_then(|px| px.checked_mul(channels * 4))
                .and_then(|n| n.checked_add(10))
        }
        PnmVariant::PackedPbm => w.div_ceil(8).checked_mul(h).and_then(|n| n.checked_add(7)),
        PnmVariant::PlainPbm => w.checked_mul(h).and_then(|n| n.checked_add(7)),
        PnmVariant::BinaryPgm | PnmVariant::BinaryPpm | PnmVariant::Pam => {
            let channels = match variant {
                PnmVariant::BinaryPgm => 1usize,
                PnmVariant::BinaryPpm => 3usize,
                PnmVariant::Pam => format.layout().channels(),
                _ => unreachable!(),
            };
            let maxval = config
                .integer_options
                .maxval()
                .map(core::num::NonZeroU16::get)
                .unwrap_or_else(|| {
                    if format.sample().byte_size() >= 2 {
                        65535
                    } else {
                        255
                    }
                });
            let bps = if maxval > 255 { 2usize } else { 1usize };
            let hdr = if variant == PnmVariant::Pam {
                40usize
            } else {
                9usize
            };
            w.checked_mul(h)
                .and_then(|px| px.checked_mul(channels))
                .and_then(|s| s.checked_mul(bps))
                .and_then(|n| n.checked_add(hdr))
        }
        PnmVariant::PlainPgm | PnmVariant::PlainPpm => {
            let channels = if variant == PnmVariant::PlainPgm {
                1usize
            } else {
                3usize
            };
            w.checked_mul(h)
                .and_then(|px| px.checked_mul(channels))
                .and_then(|n| n.checked_add(9))
        }
    };
    min_bytes.ok_or_else(|| at!(BitmapError::DimensionsTooLarge { width, height }))
}

pub(crate) fn encode_with_config(
    pixels: PixelView<'_>,
    config: &PnmEncoderConfig,
    stop: &dyn Stop,
) -> crate::Result<Vec<u8>> {
    crate::require_display_order(&pixels)?;
    if let Some(limits) = &config.limits {
        limits.check(pixels.width(), pixels.height())?;
        let min_bytes =
            estimate_encode_min_bytes(pixels.width(), pixels.height(), pixels.format(), config)?;
        limits::check_encode_memory(min_bytes, Some(limits))?;
    }
    let format = pixels.format();
    let out = if config.variant == Some(PnmVariant::Pfm)
        || (config.variant.is_none() && format.sample().is_float())
    {
        pfm::encode_view_with_limits(pixels, config.pfm_options, config.limits.as_ref(), stop)?
    } else {
        let variant = config
            .variant
            .unwrap_or_else(|| config.default_variant_for(format));
        let writer = variants::VariantWriter::with_options(variant, format, config.integer_options)
            .ok_or_else(|| {
                at!(BitmapError::UnsupportedVariant(
                    UnsupportedKind::Feature,
                    "pixel format or MAXVAL does not match the selected Netpbm variant".into(),
                ))
            })?;
        if !writer.discards_alpha() {
            validate_opaque_alpha(&pixels, stop)?;
        }
        writer.encode_with_limits(pixels, config.limits.as_ref(), stop)?
    };
    limits::check_encode_memory(out.len(), config.limits.as_ref())?;
    Ok(out)
}

/// Decode PNM/PAM/PFM, borrowing pixels zero-copy (`PixelCow::Borrowed`) when
/// the file stores native 8-bit binary samples (`P5`/`P6`/`P7` with `MAXVAL=255`).
///
/// For the standard owned `zencodec` path, use `PnmDecoderConfig::decode`.
pub fn decode_borrowed<'a>(
    data: &'a [u8],
    config: &PnmDecoderConfig,
    stop: Option<&dyn Stop>,
) -> crate::Result<PixelCow<'a>> {
    decode_with_config(data, config, stop.unwrap_or(&enough::Unstoppable))
}

pub(crate) fn decode_with_config<'a>(
    data: &'a [u8],
    config: &PnmDecoderConfig,
    stop: &dyn Stop,
) -> crate::Result<PixelCow<'a>> {
    if data.len() < 3 {
        return Err(at!(BitmapError::UnexpectedEof));
    }
    match &data[..2] {
        b"P1" | b"P2" | b"P3" | b"P4" | b"P5" | b"P6" | b"P7" | b"Pf" | b"PF" => {}
        _ => return Err(at!(BitmapError::UnrecognizedFormat)),
    }
    let mut header = decode::parse_header(data)?;
    header.pfm_convention = config.pfm_convention;
    let decoded = decode_with_header(
        data,
        &header,
        config.limits.as_ref(),
        AllocPref::CodecDefault,
        stop,
    )?;
    let format = sample_format(decoded.layout, config.integer_transfer);
    decoded.with_pixel_format(format).into_pixel_cow()
}

/// Read a PAM header, including tuple types with no predefined color semantics.
/// The payload is not needed and no pixel storage is allocated.
pub fn inspect_pam(data: &[u8]) -> crate::Result<PamInfo> {
    decode::parse_pam_info(data)
}

/// Decode exact integer P1 through P7 sample codes and return MAXVAL.
/// Interleaved codes use generic channels without transfer or normalization.
/// For PBM, one is black, matching the file representation.
pub fn decode_codes(
    data: &[u8],
    limits: Option<&Limits>,
    stop: Option<&dyn Stop>,
) -> crate::Result<(PixelBuf, u16)> {
    let stop = stop.unwrap_or(&enough::Unstoppable);
    if data.starts_with(b"P7") {
        let (info, pixels, _) = decode_pam_code_frame(data, limits, stop)?;
        Ok((pixels, info.maxval()))
    } else {
        decode::decode_netpbm_codes(data, limits, stop)
    }
}

/// Decode PAM sample codes exactly and return their declared tuple metadata.
///
/// Generic channels store unnormalized codes in native byte order. For
/// depths above 255, each output row is a one-channel view of
/// `info.width() * info.depth()` codes in file order.
pub fn decode_pam_codes(
    data: &[u8],
    limits: Option<&Limits>,
    stop: Option<&dyn Stop>,
) -> crate::Result<(PamInfo, PixelBuf)> {
    let (info, pixels, _) =
        decode_pam_code_frame(data, limits, stop.unwrap_or(&enough::Unstoppable))?;
    Ok((info, pixels))
}

/// Decode the next PAM frame's exact codes and advance the sequence on success.
///
/// Empty input returns `None`. The cursor advances by the declared raster
/// length and supports any tuple interpretation and depth.
pub fn decode_pam_next_codes(
    data: &mut &[u8],
    limits: Option<&Limits>,
    stop: Option<&dyn Stop>,
) -> crate::Result<Option<(PamInfo, PixelBuf)>> {
    if data.is_empty() {
        return Ok(None);
    }
    let (info, pixels, consumed) =
        decode_pam_code_frame(data, limits, stop.unwrap_or(&enough::Unstoppable))?;
    *data = &data[consumed..];
    Ok(Some((info, pixels)))
}

/// Write unnormalized PAM sample codes from a generic U8 or U16 pixel view.
/// The supplied maximum determines the on-disk width. The tuple type may be empty.
pub fn encode_pam_codes(
    pixels: PixelView<'_>,
    maxval: u16,
    tuple_type: &str,
    stop: Option<&dyn Stop>,
) -> crate::Result<Vec<u8>> {
    crate::require_display_order(&pixels)?;
    encode_pam_codes_inner(
        pixels,
        None,
        maxval,
        tuple_type,
        stop.unwrap_or(&enough::Unstoppable),
    )
}

/// Write PAM tuples from a one-channel view of exact U8 or U16 codes.
///
/// The image width is the number of codes in the view's row divided by
/// `depth`. Each row must contain a whole number of tuples.
pub fn encode_pam_code_rows(
    codes: PixelView<'_>,
    depth: u32,
    maxval: u16,
    tuple_type: &str,
    stop: Option<&dyn Stop>,
) -> crate::Result<Vec<u8>> {
    crate::require_display_order(&codes)?;
    encode_pam_codes_inner(
        codes,
        Some(depth),
        maxval,
        tuple_type,
        stop.unwrap_or(&enough::Unstoppable),
    )
}

/// Decode the first image of a binary Netpbm sequence and return the unused suffix.
///
/// P4, P5, P6 and P7 images may follow one another without separators. The
/// function stops exactly after the declared raster, even when its last
/// byte is whitespace. Call again with the returned suffix for the next image.
pub fn decode_next<'a>(
    data: &'a [u8],
    config: &PnmDecoderConfig,
    stop: Option<&dyn Stop>,
) -> crate::Result<Option<(PixelCow<'a>, &'a [u8])>> {
    if data.is_empty() {
        return Ok(None);
    }
    let header = decode::parse_header(data)?;
    if !matches!(data[1], b'4'..=b'7') {
        return Err(at!(BitmapError::UnsupportedVariant(
            UnsupportedKind::Type,
            "Netpbm sequences require binary P4 through P7 images".into(),
        )));
    }
    let limits = config.limits.as_ref();
    limits::check_dimensions(header.width, header.height, limits)?;
    let row_bytes = if data[1] == b'4' {
        Some((header.width as usize).div_ceil(8))
    } else {
        (header.width as usize).checked_mul(header.layout.bytes_per_pixel())
    };
    let end = row_bytes
        .and_then(|row| row.checked_mul(header.height as usize))
        .and_then(|raster| header.data_offset.checked_add(raster))
        .ok_or_else(|| {
            at!(BitmapError::DimensionsTooLarge {
                width: header.width,
                height: header.height,
            })
        })?;
    let (frame, rest) = data
        .split_at_checked(end)
        .ok_or_else(|| at!(BitmapError::UnexpectedEof))?;
    let decoded = decode_with_header(
        frame,
        &header,
        limits,
        AllocPref::CodecDefault,
        stop.unwrap_or(&enough::Unstoppable),
    )?;
    let format = sample_format(decoded.layout, config.integer_transfer);
    let pixels = decoded.with_pixel_format(format).into_pixel_cow()?;
    Ok(Some((pixels, rest)))
}

/// Append a binary P4, P5, P6 or P7 image to a Netpbm sequence.
/// The destination stays intact on an encoding error.
pub fn append_frame(
    out: &mut Vec<u8>,
    pixels: PixelView<'_>,
    config: &PnmEncoderConfig,
    stop: Option<&dyn Stop>,
) -> crate::Result<()> {
    let variant = config
        .variant
        .unwrap_or_else(|| config.default_variant_for(pixels.format()));
    if pixels.format().sample().is_float()
        || !matches!(
            variant,
            PnmVariant::PackedPbm | PnmVariant::BinaryPgm | PnmVariant::BinaryPpm | PnmVariant::Pam
        )
    {
        return Err(at!(BitmapError::UnsupportedVariant(
            UnsupportedKind::Type,
            "Netpbm sequences require binary P4 through P7 images".into(),
        )));
    }
    let encoded = encode_with_config(pixels, config, stop.unwrap_or(&enough::Unstoppable))?;
    out.try_reserve(encoded.len())
        .map_err(|_| at!(BitmapError::OutOfMemory("Netpbm sequence output".into())))?;
    out.extend_from_slice(&encoded);
    Ok(())
}

/// Which PNM sub-format to use (internal).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PnmFormat {
    Pbm,
    Pgm,
    Ppm,
    Pam,
    Pfm,
}

/// The dimensions and sample encoding declared by a PAM header.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PamInfo {
    width: u32,
    height: u32,
    depth: u32,
    maxval: u16,
    tuple_type: alloc::string::String,
    raster_offset: usize,
}

impl PamInfo {
    /// Width of the PAM raster in pixels.
    pub fn width(&self) -> u32 {
        self.width
    }
    /// Height of the PAM raster in pixels.
    pub fn height(&self) -> u32 {
        self.height
    }
    /// Number of sample codes per pixel.
    pub fn depth(&self) -> u32 {
        self.depth
    }
    /// Largest valid sample code in the file.
    pub fn maxval(&self) -> u16 {
        self.maxval
    }
    /// Tuple type, joining repeated `TUPLTYPE` values with a space.
    pub fn tuple_type(&self) -> &str {
        &self.tuple_type
    }
    /// Byte offset of the raster from the start of this PAM image.
    pub fn raster_offset(&self) -> usize {
        self.raster_offset
    }
}

pub(crate) fn decode_pam_code_frame(
    data: &[u8],
    limits: Option<&Limits>,
    stop: &dyn Stop,
) -> crate::Result<(PamInfo, zenpixels::PixelBuf, usize)> {
    use whereat::at;
    use zenpixels::{
        AlphaMode, ChannelOrder, ColorSpace, PixelBuf, PixelFormat, SampleLayout, SampleType,
    };

    stop.check()
        .map_err(|reason| at!(BitmapError::from(reason)))?;
    let info = decode::parse_pam_info(data)?;
    let (width, height) = (info.width, info.height);
    limits::check_dimensions(width, height, limits)?;
    let (stored_width, channels) = if let Ok(channels) = u8::try_from(info.depth) {
        (width, channels)
    } else {
        let samples = width
            .checked_mul(info.depth)
            .ok_or_else(|| at!(BitmapError::DimensionsTooLarge { width, height }))?;
        (samples, 1)
    };
    let wide = info.maxval > 255;
    let sample = if wide {
        SampleType::U16
    } else {
        SampleType::U8
    };
    let layout = SampleLayout::new(sample, ChannelOrder::Generic(channels));
    let format = PixelFormat::new(layout, ColorSpace::untagged(channels, AlphaMode::None))
        .map_err(|error| at!(BitmapError::InvalidData(alloc::format!("{error}"))))?;
    let len = (stored_width as usize)
        .checked_mul(height as usize)
        .and_then(|n| n.checked_mul(layout.bytes_per_pixel()))
        .ok_or_else(|| at!(BitmapError::DimensionsTooLarge { width, height }))?;
    limits::check_output_size(len, limits)?;
    let source = data[info.raster_offset..]
        .get(..len)
        .ok_or_else(|| at!(BitmapError::UnexpectedEof))?;
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(len)
        .map_err(|_| at!(BitmapError::OutOfMemory("PAM samples".into())))?;
    let maxval = info.maxval;
    for block in source.chunks(16_384) {
        stop.check()
            .map_err(|reason| at!(BitmapError::from(reason)))?;
        if wide {
            for &word in block.as_chunks::<2>().0 {
                let value = u16::from_be_bytes(word);
                if value > maxval {
                    return Err(at!(BitmapError::InvalidData(
                        "PAM sample exceeds MAXVAL".into()
                    )));
                }
                bytes.extend_from_slice(&value.to_ne_bytes());
            }
        } else {
            if maxval < 255 && block.iter().any(|&value| u16::from(value) > maxval) {
                return Err(at!(BitmapError::InvalidData(
                    "PAM sample exceeds MAXVAL".into()
                )));
            }
            bytes.extend_from_slice(block);
        }
    }
    let pixels = PixelBuf::from_bytes(bytes, stored_width, height, format)
        .map_err(crate::decode::buffer_error)?;
    let consumed = info.raster_offset + len;
    Ok((info, pixels, consumed))
}

pub(crate) fn encode_pam_codes_inner(
    pixels: zenpixels::PixelView<'_>,
    row_depth: Option<u32>,
    maxval: u16,
    tuple_type: &str,
    stop: &dyn Stop,
) -> crate::Result<Vec<u8>> {
    use whereat::at;
    use zenpixels::{ChannelOrder, SampleType};

    let format = pixels.format();
    let ChannelOrder::Generic(depth) = format.order() else {
        return Err(at!(BitmapError::InvalidData(
            "PAM codes require generic channels".into()
        )));
    };
    if !format.packing().is_full() || !matches!(format.sample(), SampleType::U8 | SampleType::U16) {
        return Err(at!(BitmapError::InvalidData(
            "PAM codes require packed U8 or U16".into()
        )));
    }
    if maxval == 0
        || tuple_type
            .bytes()
            .any(|b| !matches!(b, b' '..=b'~' | b'\t'))
    {
        return Err(at!(BitmapError::InvalidHeader(
            "invalid PAM MAXVAL or tuple type".into()
        )));
    }
    let height = pixels.height();
    let (width, depth) = match row_depth {
        Some(tuple_depth)
            if depth == 1 && tuple_depth > 0 && pixels.width().is_multiple_of(tuple_depth) =>
        {
            (pixels.width() / tuple_depth, tuple_depth)
        }
        Some(_) => {
            return Err(at!(BitmapError::InvalidData(
                "PAM code rows require one channel and a whole number of tuples per row".into(),
            )));
        }
        None => (pixels.width(), u32::from(depth)),
    };
    if width == 0 || height == 0 || depth == 0 {
        return Err(at!(BitmapError::InvalidHeader(
            "PAM width, height, and depth must be nonzero".into()
        )));
    }
    let tuple_type = tuple_type.trim_ascii();
    let header =
        alloc::format!("P7\nWIDTH {width}\nHEIGHT {height}\nDEPTH {depth}\nMAXVAL {maxval}\n");
    let bytes_per_code = if maxval > 255 { 2 } else { 1 };
    let samples_per_row = (width as usize).checked_mul(depth as usize);
    let size = samples_per_row
        .and_then(|n| n.checked_mul(height as usize))
        .and_then(|n| n.checked_mul(bytes_per_code))
        .and_then(|n| n.checked_add(header.len()))
        .and_then(|n| n.checked_add(tuple_type.len()))
        .and_then(|n| n.checked_add(16))
        .ok_or_else(|| at!(BitmapError::DimensionsTooLarge { width, height }))?;
    stop.check()
        .map_err(|reason| at!(BitmapError::from(reason)))?;
    let mut out = Vec::new();
    out.try_reserve_exact(size)
        .map_err(|_| at!(BitmapError::OutOfMemory("PAM output".into())))?;
    out.extend_from_slice(header.as_bytes());
    if !tuple_type.is_empty() {
        out.extend_from_slice(b"TUPLTYPE ");
        out.extend_from_slice(tuple_type.as_bytes());
        out.push(b'\n');
    }
    out.extend_from_slice(b"ENDHDR\n");
    let stride = pixels.width() as usize * format.layout().bytes_per_pixel();
    for y in 0..height {
        for block in pixels.row(y)[..stride].chunks(16_384) {
            stop.check()
                .map_err(|reason| at!(BitmapError::from(reason)))?;
            if format.sample() == SampleType::U8 {
                for &code in block {
                    push_pam_code(&mut out, u16::from(code), maxval)?;
                }
            } else {
                for &code in block.as_chunks::<2>().0 {
                    push_pam_code(&mut out, u16::from_ne_bytes(code), maxval)?;
                }
            }
        }
    }
    Ok(out)
}

fn push_pam_code(out: &mut Vec<u8>, code: u16, maxval: u16) -> crate::Result<()> {
    if code > maxval {
        return Err(whereat::at!(BitmapError::InvalidData(
            "PAM sample exceeds MAXVAL".into()
        )));
    }
    if maxval > 255 {
        out.extend_from_slice(&code.to_be_bytes());
    } else {
        out.push(code as u8);
    }
    Ok(())
}

pub(crate) fn sample_format(
    layout: PixelLayout,
    transfer: variants::PnmTransfer,
) -> zenpixels::PixelFormat {
    let format = layout.default_format();
    if matches!(layout, PixelLayout::GrayF32 | PixelLayout::RgbF32) {
        format
    } else {
        format
            .with_transfer(transfer.transfer())
            .expect("integer grayscale or RGB transfer")
    }
}

/// Parsed PNM header (internal).
#[derive(Clone)]
pub(crate) struct PnmHeader {
    pub format: PnmFormat,
    pub width: u32,
    pub height: u32,
    pub maxval: u32,
    pub depth: u32,
    pub layout: PixelLayout,
    pub pfm_scale: f32,
    pub pfm_convention: pfm::PfmScaleConvention,
    pub data_offset: usize,
}

/// Decode PNM data (called from top-level decode functions).
///
/// Allocations use each call site's default fallibility (big output buffers
/// fallible, bounded scratch infallible). For the zencodec path that honors
/// [`AllocPreference`](zencodec::AllocPreference), call
/// [`decode_with_alloc_pref`].
pub(crate) fn decode<'a>(
    data: &'a [u8],
    limits: Option<&Limits>,
    stop: &dyn Stop,
) -> crate::Result<DecodeOutput<'a>> {
    decode_with_alloc_pref(data, limits, AllocPref::CodecDefault, stop)
}

/// Decode PNM data, honoring an explicit [`AllocPref`] at every allocation site.
///
/// `alloc_pref` overrides the per-site default fallibility:
/// [`Fallible`](AllocPref::Fallible) forces the graceful-OOM `try_reserve`
/// path everywhere, [`Infallible`](AllocPref::Infallible) forces the fast
/// `vec!` path, [`CodecDefault`](AllocPref::CodecDefault) keeps each site's own
/// default (identical behaviour to [`decode`]).
pub(crate) fn decode_with_alloc_pref<'a>(
    data: &'a [u8],
    limits: Option<&Limits>,
    alloc_pref: AllocPref,
    stop: &dyn Stop,
) -> crate::Result<DecodeOutput<'a>> {
    if data.len() < 3 {
        return Err(whereat::at!(BitmapError::UnexpectedEof));
    }

    // Verify magic bytes
    match &data[..2] {
        b"P1" | b"P2" | b"P3" | b"P4" | b"P5" | b"P6" | b"P7" | b"Pf" | b"PF" => {}
        _ => return Err(whereat::at!(BitmapError::UnrecognizedFormat)),
    }

    let header = decode::parse_header(data)?;
    decode_with_header(data, &header, limits, alloc_pref, stop)
}

pub(crate) fn decode_with_header<'a>(
    data: &'a [u8],
    header: &PnmHeader,
    limits: Option<&Limits>,
    alloc_pref: AllocPref,
    stop: &dyn Stop,
) -> crate::Result<DecodeOutput<'a>> {
    limits::check_dimensions(header.width, header.height, limits)?;

    stop.check()
        .map_err(|r| whereat::at!(BitmapError::from(r)))?;

    let pixel_data = data
        .get(header.data_offset..)
        .ok_or_else(|| whereat::at!(BitmapError::UnexpectedEof))?;

    let w = header.width as usize;
    let h = header.height as usize;
    let depth = header.depth as usize;

    match header.format {
        PnmFormat::Pbm => {
            // P1 (ASCII) or P4 (binary bit-packed)
            let is_ascii = data[1] == b'1';
            let out_bytes = w.checked_mul(h).ok_or_else(|| {
                whereat::at!(BitmapError::DimensionsTooLarge {
                    width: header.width,
                    height: header.height,
                })
            })?;
            limits::check_output_size(out_bytes, limits)?;
            let pixels = if is_ascii {
                decode::decode_ascii_pbm(pixel_data, header, alloc_pref, stop)?
            } else {
                decode::decode_p4_bitpacked(pixel_data, header, alloc_pref, stop)?
            };
            Ok(DecodeOutput::owned(
                pixels,
                header.width,
                header.height,
                PixelLayout::Gray8,
            ))
        }
        PnmFormat::Pfm => {
            let out_bytes = w
                .checked_mul(h)
                .and_then(|wh| wh.checked_mul(depth))
                .and_then(|whd| whd.checked_mul(4))
                .ok_or_else(|| {
                    whereat::at!(BitmapError::DimensionsTooLarge {
                        width: header.width,
                        height: header.height,
                    })
                })?;
            limits::check_output_size(out_bytes, limits)?;
            let pixels = decode::decode_pfm(pixel_data, header, alloc_pref, stop)?;
            Ok(DecodeOutput::owned(
                pixels,
                header.width,
                header.height,
                header.layout,
            ))
        }
        PnmFormat::Pgm | PnmFormat::Ppm => {
            let is_ascii = matches!(data[1], b'2' | b'3');
            if is_ascii {
                let out_bytes = w
                    .checked_mul(h)
                    .and_then(|wh| wh.checked_mul(header.layout.bytes_per_pixel()))
                    .ok_or_else(|| {
                        whereat::at!(BitmapError::DimensionsTooLarge {
                            width: header.width,
                            height: header.height,
                        })
                    })?;
                limits::check_output_size(out_bytes, limits)?;
                let pixels = decode::decode_ascii_samples(pixel_data, header, alloc_pref, stop)?;
                Ok(DecodeOutput::owned(
                    pixels,
                    header.width,
                    header.height,
                    header.layout,
                ))
            } else {
                // Binary P5/P6
                let is_16bit = header.maxval > 255;
                let src_bps = if is_16bit { 2 } else { 1 };
                let expected_src = w
                    .checked_mul(h)
                    .and_then(|wh| wh.checked_mul(depth))
                    .and_then(|whd| whd.checked_mul(src_bps))
                    .ok_or_else(|| {
                        whereat::at!(BitmapError::DimensionsTooLarge {
                            width: header.width,
                            height: header.height,
                        })
                    })?;

                if pixel_data.len() < expected_src {
                    return Err(whereat::at!(BitmapError::UnexpectedEof));
                }

                if !is_16bit && header.maxval == 255 {
                    Ok(DecodeOutput::borrowed(
                        &pixel_data[..expected_src],
                        header.width,
                        header.height,
                        header.layout,
                    ))
                } else {
                    let out_bytes = w
                        .checked_mul(h)
                        .and_then(|wh| wh.checked_mul(header.layout.bytes_per_pixel()))
                        .ok_or_else(|| {
                            whereat::at!(BitmapError::DimensionsTooLarge {
                                width: header.width,
                                height: header.height,
                            })
                        })?;
                    limits::check_output_size(out_bytes, limits)?;
                    let pixels = decode::decode_integer_transform(
                        pixel_data,
                        header,
                        expected_src,
                        alloc_pref,
                        stop,
                    )?;
                    Ok(DecodeOutput::owned(
                        pixels,
                        header.width,
                        header.height,
                        header.layout,
                    ))
                }
            }
        }
        PnmFormat::Pam => {
            // PAM (P7) is always binary
            let is_16bit = header.maxval > 255;
            let src_bps = if is_16bit { 2 } else { 1 };
            let expected_src = w
                .checked_mul(h)
                .and_then(|wh| wh.checked_mul(depth))
                .and_then(|whd| whd.checked_mul(src_bps))
                .ok_or_else(|| {
                    whereat::at!(BitmapError::DimensionsTooLarge {
                        width: header.width,
                        height: header.height,
                    })
                })?;
            if pixel_data.len() < expected_src {
                return Err(whereat::at!(BitmapError::UnexpectedEof));
            }
            if !is_16bit && header.maxval == 255 {
                Ok(DecodeOutput::borrowed(
                    &pixel_data[..expected_src],
                    header.width,
                    header.height,
                    header.layout,
                ))
            } else {
                let out_bytes = w
                    .checked_mul(h)
                    .and_then(|wh| wh.checked_mul(header.layout.bytes_per_pixel()))
                    .ok_or_else(|| {
                        whereat::at!(BitmapError::DimensionsTooLarge {
                            width: header.width,
                            height: header.height,
                        })
                    })?;
                limits::check_output_size(out_bytes, limits)?;
                let pixels = decode::decode_integer_transform(
                    pixel_data,
                    header,
                    expected_src,
                    alloc_pref,
                    stop,
                )?;
                Ok(DecodeOutput::owned(
                    pixels,
                    header.width,
                    header.height,
                    header.layout,
                ))
            }
        }
    }
}
