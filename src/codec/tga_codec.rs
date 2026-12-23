use super::*;
use whereat::At;
use zencodec::encode::{EncodeDeclaration, EncodePlan, Fidelity, InputRetention, OutputTiming};
use zencodec::output_patch::OutputFinish;

use crate::TgaCompression;
use crate::alloc_util::AllocPref;

// ══════════════════════════════════════════════════════════════════════
// TGA capabilities and descriptors
// ══════════════════════════════════════════════════════════════════════

static TGA_ENCODE_CAPS: EncodeCapabilities = EncodeCapabilities::new()
    .with_lossless(true)
    .with_push_rows(true)
    .with_native_gray(true)
    .with_native_alpha(true)
    .with_stop(true)
    .with_enforces_max_pixels(true);

static TGA_DECODE_CAPS: DecodeCapabilities = DecodeCapabilities::new()
    .with_cheap_probe(true)
    .with_incremental(true)
    .with_native_gray(true)
    .with_native_alpha(true)
    .with_streaming(true)
    .with_stop(true)
    .with_enforces_max_pixels(true)
    .with_enforces_max_memory(true)
    .with_enforces_max_input_bytes(true)
    .with_inventory(cfg!(feature = "inventory"));

static TGA_ENCODE_DESCRIPTORS: &[PixelFormat] = &[
    PixelFormat::RGB8_SRGB,
    PixelFormat::BGR8_SRGB,
    PixelFormat::RGBA8_SRGB,
    PixelFormat::GRAY8_SRGB,
    PixelFormat::GRAYA8_SRGB,
    PixelFormat::BGRA8_SRGB,
];

static TGA_DECODE_DESCRIPTORS: &[PixelFormat] = &[
    PixelFormat::RGB8_SRGB,
    PixelFormat::RGBA8_SRGB,
    PixelFormat::GRAY8_SRGB,
    PixelFormat::GRAYA8_SRGB,
];

// ══════════════════════════════════════════════════════════════════════
// TGA codec
// ══════════════════════════════════════════════════════════════════════

// ── TgaEncoderConfig ─────────────────────────────────────────────

pub use crate::tga::{TgaDecoderConfig, TgaEncoderConfig};

impl zencodec::encode::EncoderConfig for TgaEncoderConfig {
    type Error = At<zencodec::CodecError>;
    type Job = TgaEncodeJob;

    fn format() -> ImageFormat {
        ImageFormat::Tga
    }

    fn supported_pixel_formats() -> &'static [PixelFormat] {
        TGA_ENCODE_DESCRIPTORS
    }

    fn capabilities() -> &'static EncodeCapabilities {
        &TGA_ENCODE_CAPS
    }

    fn with_fidelity(self, _fidelity: Fidelity) -> Self {
        self
    }

    fn resolved_target_fidelity(&self) -> Option<Fidelity> {
        Some(Fidelity::Lossless)
    }

    fn try_with_decode_complexity(
        mut self,
        tier: zencodec::encode::DecodeComplexity,
    ) -> Result<Self, zencodec::encode::DecodeComplexityError> {
        if !self.supported_decode_complexities()[0].matches(tier) {
            return Err(zencodec::encode::DecodeComplexityError::Unsupported);
        }
        self.decode_complexity = Some(tier);
        Ok(self)
    }

    fn decode_complexity(&self) -> Option<zencodec::encode::DecodeComplexity> {
        self.decode_complexity
    }

    fn supported_decode_complexities(
        &self,
    ) -> Cow<'static, [zencodec::encode::DecodeComplexityOption]> {
        use zencodec::encode::{DecodeComplexity, DecodeComplexityOption, DecodeComplexitySet};
        static RAW: [DecodeComplexityOption; 1] =
            [
                DecodeComplexityOption::new(DecodeComplexity::Fastest, "Uncompressed TGA")
                    .with_aliases(DecodeComplexitySet::ALL)
                    .with_decode_cost(0.2),
            ];
        static RLE: [DecodeComplexityOption; 1] =
            [
                DecodeComplexityOption::new(DecodeComplexity::Fastest, "Run-length TGA")
                    .with_aliases(DecodeComplexitySet::ALL)
                    .with_decode_cost(0.3),
            ];
        Cow::Borrowed(match self.compression {
            TgaCompression::Uncompressed => &RAW,
            TgaCompression::RunLength => &RLE,
        })
    }

    fn try_resolve_operating_point(
        &self,
        _image: &zencodec::estimate::ImageCharacteristics,
    ) -> Result<zencodec::encode::OperatingPoint, zencodec::encode::EncodeParamsError> {
        let (fingerprint, decode_cost) = match self.compression {
            TgaCompression::Uncompressed => (*b"tga:raw ", 0.2),
            TgaCompression::RunLength => (*b"tga:rle ", 0.3),
        };
        let mut point =
            zencodec::encode::OperatingPoint::new(zencodec::encode::DecodeComplexity::Fastest)
                .with_resolved_fingerprint(u64::from_be_bytes(fingerprint))
                .with_decode_cost(decode_cost)
                .with_relative_file_size(1.0)
                .with_effective_fidelity(Fidelity::Lossless);
        if let Some(tier) = self.decode_complexity {
            point = point.with_requested_decode_complexity(tier);
        }
        Ok(point)
    }

    fn estimate_encode_resources(
        &self,
        image: &zencodec::estimate::ImageCharacteristics,
        compute: &zencodec::estimate::ComputeEnvironment,
    ) -> zencodec::estimate::ResourceEstimate {
        let output_ratio = match self.compression {
            TgaCompression::Uncompressed => 1.0,
            TgaCompression::RunLength => 2.0,
        };
        let frame = image.pixels().saturating_mul(4);
        super::bitmap_encode_resources(
            image,
            compute,
            output_ratio,
            frame.saturating_add(18),
            frame,
        )
    }

    fn job(self) -> TgaEncodeJob {
        TgaEncodeJob {
            config: self,
            limits: None,
            pulse: zencodec::SharedPulse::default(),
        }
    }
}

// ── TgaEncodeJob ─────────────────────────────────────────────────

/// Per-operation TGA encode job.
pub struct TgaEncodeJob {
    config: TgaEncoderConfig,
    limits: Option<ResourceLimits>,
    pulse: zencodec::SharedPulse,
}

impl TgaEncodeJob {
    fn effective_limits(&self) -> Option<Limits> {
        self.limits
            .as_ref()
            .map(convert_limits)
            .or_else(|| self.config.limits.clone())
    }

    fn build_plan(&self, decl: &EncodeDeclaration) -> Result<EncodePlan, At<zencodec::CodecError>> {
        let limits = self.effective_limits();
        super::validate_encode_declaration(decl, limits.as_ref(), &self.pulse)?;
        if decl.width > u16::MAX as u32 || decl.height > u16::MAX as u32 {
            return Err(BitmapError::DimensionsTooLarge {
                width: decl.width,
                height: decl.height,
            }
            .into());
        }
        validate_tga_format(&self.config, &decl.pixel_format)?;
        let frame_bytes = (decl.width as usize)
            .checked_mul(decl.pixel_format.layout().bytes_per_pixel())
            .and_then(|row| row.checked_mul(decl.height as usize))
            .ok_or_else(|| {
                At::<zencodec::CodecError>::from(BitmapError::InvalidData(
                    "TGA frame size overflows usize".into(),
                ))
            })?;
        let min_out = crate::tga::estimate_encode_min_bytes(
            decl.width,
            decl.height,
            &decl.pixel_format,
            &self.config,
        )
        .map_err(zencodec::CodecError::of)?;
        crate::limits::check_encode_memory(frame_bytes.saturating_add(min_out), limits.as_ref())
            .map_err(zencodec::CodecError::of)?;
        let plan =
            EncodePlan::rows(OutputTiming::AT_FINISH).with_retention(InputRetention::FullFrame);
        plan.validate(decl).map_err(|e| {
            At::<zencodec::CodecError>::from(BitmapError::InvalidData(e.to_string()))
        })?;
        Ok(plan)
    }
}

impl zencodec::encode::EncodeJob for TgaEncodeJob {
    type Error = At<zencodec::CodecError>;
    type Enc = TgaEncoder;
    type RowEnc = TgaRowEncoder;
    type AnimationFrameEnc = zencodec::encode::Unsupported<Self::Error>;

    fn with_pulse(mut self, pulse: zencodec::SharedPulse) -> Self {
        self.pulse = pulse;
        self
    }

    fn with_unfiltered_metadata(self, _meta: Metadata) -> Self {
        self
    }

    fn try_set_policy(
        &mut self,
        policy: zencodec::encode::EncodePolicy,
    ) -> Result<(), zencodec::UnsupportedOperation> {
        super::admit_color_encode_policy(policy).map(|_| ())
    }

    fn try_set_metadata_policy(
        &mut self,
        meta: Metadata,
        policy: zencodec::MetadataPolicy,
    ) -> Result<(), zencodec::encode::BoxedError> {
        if self.config.gamma.is_some() {
            super::admit_carrier_free_metadata_policy_with_cicp(meta, policy, &[])
        } else {
            super::admit_carrier_free_metadata_policy(meta, policy)
        }
    }

    fn with_limits(mut self, limits: ResourceLimits) -> Self {
        self.limits = Some(limits);
        self
    }

    fn resource_limits(&self) -> Option<ResourceLimits> {
        self.limits
            .or_else(|| self.config.limits.as_ref().map(limits_to_resource_limits))
            .or(Some(ResourceLimits::none()))
    }

    fn plan_encode(
        &self,
        declaration: &EncodeDeclaration,
    ) -> Result<EncodePlan, zencodec::encode::BoxedError> {
        self.build_plan(declaration)
            .map_err(|e| alloc::boxed::Box::new(e) as zencodec::encode::BoxedError)
    }

    fn encoder(self) -> Result<TgaEncoder, Self::Error> {
        Ok(TgaEncoder {
            config: self.config,
            limits: self.limits,
            pulse: self.pulse,
        })
    }

    fn row_encoder(self, declaration: &EncodeDeclaration) -> Result<TgaRowEncoder, Self::Error> {
        let plan = self.build_plan(declaration)?;
        Ok(TgaRowEncoder {
            config: self.config,
            limits: self.limits,
            pulse: self.pulse,
            plan,
            failed: false,
            declared: (
                declaration.width,
                declaration.height,
                declaration.pixel_format.clone(),
            ),
            data: Vec::new(),
            total_rows: 0,
        })
    }

    fn animation_frame_encoder(self) -> Result<Self::AnimationFrameEnc, Self::Error> {
        Err(BitmapError::from(zencodec::UnsupportedOperation::AnimationEncode).into())
    }
}

// ── TgaEncoder ───────────────────────────────────────────────────

/// Single-image one-shot TGA encoder.
pub struct TgaEncoder {
    config: TgaEncoderConfig,
    limits: Option<ResourceLimits>,
    pulse: zencodec::SharedPulse,
}

impl TgaEncoder {
    fn effective_limits(&self) -> Option<Limits> {
        self.limits
            .as_ref()
            .map(convert_limits)
            .or_else(|| self.config.limits.clone())
    }

    /// Encode tightly packed 8-bit sRGB RGB bytes (`3 * width * height`, opaque).
    ///
    /// Validates non-zero dimensions, exact length, and overflow, then routes through
    /// this encoder's config, policy, limits, and pulse.
    pub fn encode_rgb8_srgb(
        self,
        bytes: &[u8],
        width: u32,
        height: u32,
    ) -> Result<EncodeOutput, At<zencodec::CodecError>> {
        let view = crate::pixel::packed_byte_view(bytes, width, height, PixelFormat::RGB8_SRGB)
            .map_err(zencodec::CodecError::of)?;
        zencodec::encode::Encoder::encode(self, view)
    }

    /// Encode tightly packed 8-bit sRGB straight-alpha RGBA bytes (`4 * width * height`).
    ///
    /// Validates non-zero dimensions, exact length, and overflow, then routes through
    /// this encoder's config, policy, limits, and pulse.
    pub fn encode_rgba8_srgb(
        self,
        bytes: &[u8],
        width: u32,
        height: u32,
    ) -> Result<EncodeOutput, At<zencodec::CodecError>> {
        let view = crate::pixel::packed_byte_view(bytes, width, height, PixelFormat::RGBA8_SRGB)
            .map_err(zencodec::CodecError::of)?;
        zencodec::encode::Encoder::encode(self, view)
    }
}

fn validate_tga_format(
    config: &TgaEncoderConfig,
    desc: &PixelFormat,
) -> Result<(), At<zencodec::CodecError>> {
    if !config.has_tga2_options() && desc.alpha() == zenpixels::AlphaMode::Premultiplied {
        return Err(super::unsupported_encode_format(
            desc,
            TGA_ENCODE_DESCRIPTORS,
        ));
    }
    if config.is_plain_tga1() && super::is_encode_format_supported(desc, TGA_ENCODE_DESCRIPTORS) {
        return Ok(());
    }
    crate::tga::variants::validate_format(desc, &config.write_options())
        .map_err(|_| super::unsupported_encode_format(desc, TGA_ENCODE_DESCRIPTORS))
}

impl zencodec::encode::Encoder for TgaEncoder {
    type Error = At<zencodec::CodecError>;

    fn reject(op: zencodec::UnsupportedOperation) -> At<zencodec::CodecError> {
        BitmapError::from(op).into()
    }

    fn encode(self, pixels: PixelView<'_>) -> Result<EncodeOutput, Self::Error> {
        crate::require_display_order(&pixels).map_err(zencodec::CodecError::of)?;
        let limits = self.effective_limits();
        let min_bytes = crate::tga::estimate_encode_min_bytes(
            pixels.width(),
            pixels.height(),
            &PixelFormat::GRAY8_SRGB,
            &self.config,
        )
        .map_err(zencodec::CodecError::of)?;
        if let Some(ref lim) = limits {
            lim.check(pixels.width(), pixels.height())
                .map_err(zencodec::CodecError::of)?;
            // Check minimal uncompressed/RLE floor before any compaction/conversion allocation.
            crate::limits::check_encode_memory(min_bytes, Some(lim))
                .map_err(zencodec::CodecError::of)?;
        }
        if self.config.is_plain_tga1()
            && validate_tga_format(&self.config, pixels.format()).is_err()
            && let Some(buf) = super::convert_for_encode_bounded(
                &pixels,
                TGA_ENCODE_DESCRIPTORS,
                limits.as_ref(),
                min_bytes,
                &self.pulse,
            )?
        {
            let held = buf.held_bytes();
            let mut config = self.config;
            let (rem_limits, rem_cfg) =
                super::deduct_encode_memory(self.limits, config.limits.take(), held)?;
            config.limits = rem_cfg;
            let sub = TgaEncoder {
                config,
                limits: rem_limits,
                pulse: self.pulse,
            };
            return sub.encode_native_pixels(buf.as_view());
        }
        validate_tga_format(&self.config, pixels.format())?;
        super::validate_encode_opacity(&pixels, &self.pulse)?;
        let reduced = if self.config.is_plain_tga1()
            && super::validate_encode_format(pixels.format(), TGA_ENCODE_DESCRIPTORS).is_ok()
        {
            super::reduce_for_raw_encode_bounded(&pixels, limits.as_ref(), min_bytes, |d| {
                super::validate_encode_format(d, TGA_ENCODE_DESCRIPTORS).is_ok()
            })
        } else {
            None
        };

        match reduced {
            Some(buf) => {
                let held = buf.held_bytes();
                let mut config = self.config;
                let (rem_limits, rem_cfg) =
                    super::deduct_encode_memory(self.limits, config.limits.take(), held)?;
                config.limits = rem_cfg;
                let sub = TgaEncoder {
                    config,
                    limits: rem_limits,
                    pulse: self.pulse,
                };
                sub.encode_native_pixels(buf.as_view())
            }
            None => self.encode_native_pixels(pixels),
        }
    }
}

impl TgaEncoder {
    // Keep the temporary compacted raster's borrow separate from the caller's.
    fn encode_native_pixels(
        self,
        pixels: PixelView<'_>,
    ) -> Result<EncodeOutput, At<zencodec::CodecError>> {
        let stop: &dyn Stop = &self.pulse;
        let w = pixels.width();
        let h = pixels.height();

        let limits = self.effective_limits();
        if let Some(ref lim) = limits {
            lim.check(w, h).map_err(zencodec::CodecError::of)?;
            let min_bytes =
                crate::tga::estimate_encode_min_bytes(w, h, pixels.format(), &self.config)
                    .map_err(zencodec::CodecError::of)?;
            crate::limits::check_encode_memory(min_bytes, Some(lim))
                .map_err(zencodec::CodecError::of)?;
        }

        let encoded = if self.config.is_plain_tga1()
            && super::validate_encode_format(pixels.format(), TGA_ENCODE_DESCRIPTORS).is_ok()
            && let Some(bytes) = pixels.as_contiguous_bytes()
            && limits.as_ref().and_then(|l| l.max_memory_bytes).is_none()
        {
            let layout = crate::tga::native_layout(pixels.format()).ok_or_else(|| {
                At::<zencodec::CodecError>::from(BitmapError::from(
                    zencodec::UnsupportedOperation::PixelFormat,
                ))
            })?;
            crate::tga::encode(bytes, w, h, layout, self.config.compression, stop)
                .map_err(zencodec::CodecError::of)?
        } else {
            crate::tga::variants::encode_with_limits(
                pixels,
                None,
                self.config.write_options(),
                limits.as_ref(),
                stop,
            )
            .map_err(zencodec::CodecError::of)?
        };
        crate::limits::check_encode_memory(encoded.len(), limits.as_ref())
            .map_err(zencodec::CodecError::of)?;
        super::check_output_total(self.limits.as_ref(), encoded.len() as u64)?;
        Ok(EncodeOutput::new(encoded, ImageFormat::Tga))
    }
}

// ── TgaRowEncoder ────────────────────────────────────────────────

/// Started row-level TGA encoder (buffers bottom-up frame and writes at finish,
/// byte-identical to one-shot `encode_tga`).
pub struct TgaRowEncoder {
    config: TgaEncoderConfig,
    limits: Option<ResourceLimits>,
    pulse: zencodec::SharedPulse,
    plan: EncodePlan,
    failed: bool,
    declared: (u32, u32, PixelFormat),
    data: Vec<u8>,
    total_rows: u32,
}

impl TgaRowEncoder {
    fn effective_limits(&self) -> Option<Limits> {
        self.limits
            .as_ref()
            .map(convert_limits)
            .or_else(|| self.config.limits.clone())
    }
}

impl zencodec::encode::RowEncoder for TgaRowEncoder {
    type Error = At<zencodec::CodecError>;

    fn reject(op: zencodec::UnsupportedOperation) -> At<zencodec::CodecError> {
        BitmapError::from(op).into()
    }

    fn plan(&self) -> &EncodePlan {
        &self.plan
    }

    fn preferred_strip_height(&self) -> u32 {
        1
    }

    fn push_rows(&mut self, rows: PixelView<'_>) -> Result<(), Self::Error> {
        super::check_row_encoder(self.failed)?;
        let result = (|| {
            self.pulse.check().map_err(BitmapError::from)?;
            let (decl_w, decl_h, ref decl_fmt) = self.declared;
            let bad = || {
                BitmapError::InvalidData(
                    "rows do not match the declared canvas or prior strips".into(),
                )
            };
            let total = self.total_rows.checked_add(rows.height()).ok_or_else(bad)?;
            if decl_w != rows.width() || total > decl_h || decl_fmt != rows.format() {
                return Err(bad().into());
            }
            super::validate_encode_opacity(&rows, &self.pulse)?;
            let bpp = decl_fmt.layout().bytes_per_pixel();
            let limits = self.effective_limits();
            if let Some(ref lim) = limits {
                lim.check(rows.width(), total)
                    .map_err(zencodec::CodecError::of)?;
            }
            let total_bytes = (rows.width() as usize)
                .checked_mul(total as usize)
                .and_then(|n| n.checked_mul(bpp))
                .ok_or_else(|| BitmapError::OutOfMemory("row accumulation overflow".into()))?;
            crate::limits::check_output_size(total_bytes, limits.as_ref())
                .map_err(zencodec::CodecError::of)?;
            let row_bytes = rows.width() as usize * bpp;
            if self.data.is_empty() {
                self.data
                    .try_reserve_exact(row_bytes * decl_h as usize)
                    .map_err(|_| BitmapError::OutOfMemory("row accumulation".into()))?;
            }
            for y in 0..rows.height() {
                self.data.extend_from_slice(&rows.row(y)[..row_bytes]);
            }
            self.total_rows = total;
            Ok(())
        })();
        self.failed = result.is_err();
        result
    }

    fn finish_output(self) -> Result<OutputFinish<EncodeOutput>, Self::Error> {
        super::check_row_encoder(self.failed)?;
        self.pulse.check().map_err(BitmapError::from)?;
        let (width, height, format) = self.declared;
        if self.total_rows != height {
            return Err(BitmapError::InvalidData("incomplete declared canvas".into()).into());
        }
        let stride = width as usize * format.layout().bytes_per_pixel();
        let pixels = PixelView::new(&self.data, width, height, stride, &format)
            .map_err(|error| BitmapError::InvalidData(error.to_string()))?;
        let mut config = self.config;
        let (rem_limits, rem_cfg_limits) =
            super::deduct_encode_memory(self.limits, config.limits.take(), self.data.capacity())?;
        config.limits = rem_cfg_limits;
        let encoder = TgaEncoder {
            config,
            limits: rem_limits,
            pulse: self.pulse,
        };
        Ok(OutputFinish::forward(zencodec::encode::Encoder::encode(
            encoder, pixels,
        )?))
    }
}

// ── TgaDecoderConfig ─────────────────────────────────────────────

impl zencodec::decode::DecoderConfig for TgaDecoderConfig {
    type Error = At<zencodec::CodecError>;
    type Job<'a> = TgaDecodeJob;

    fn formats() -> &'static [ImageFormat] {
        &[ImageFormat::Tga]
    }

    fn supported_pixel_formats() -> &'static [PixelFormat] {
        TGA_DECODE_DESCRIPTORS
    }

    fn capabilities() -> &'static DecodeCapabilities {
        &TGA_DECODE_CAPS
    }

    fn estimate_decode_resources(
        &self,
        image: &zencodec::estimate::ImageCharacteristics,
        compute: &zencodec::estimate::ComputeEnvironment,
    ) -> zencodec::estimate::ResourceEstimate {
        // The color-map count is a u16 and entries use up to four bytes.
        super::bitmap_decode_resources(
            image,
            compute,
            4,
            u64::from(u16::MAX) * 4 + u64::from(image.width()) * 4,
        )
    }

    fn job<'a>(self) -> Self::Job<'a> {
        TgaDecodeJob {
            config: self,
            limits: None,
            pulse: zencodec::SharedPulse::default(),
            max_input_bytes: None,
            alloc_pref: AllocPref::CodecDefault,
        }
    }
}

// ── TgaDecodeJob ─────────────────────────────────────────────────

/// Per-operation TGA decode job.
pub struct TgaDecodeJob {
    config: TgaDecoderConfig,
    limits: Option<Limits>,
    pulse: zencodec::SharedPulse,
    max_input_bytes: Option<u64>,
    alloc_pref: AllocPref,
}

fn tga_image_info(header: &crate::tga::decode::TgaHeader) -> ImageInfo {
    let (layout, channels) = header.output_layout();
    let has_alpha = layout.default_format().layout().order().has_alpha_slot();
    ImageInfo::new(header.width as u32, header.height as u32, ImageFormat::Tga)
        .with_alpha(has_alpha)
        .with_bit_depth(header.pixel_depth)
        .with_channel_count(channels as u8)
        .with_cicp(zencodec::Cicp::SRGB)
        .with_source_encoding_details(BitmapSourceEncoding)
}

fn with_extension_info(mut info: ImageInfo, format: &PixelFormat) -> ImageInfo {
    info.has_alpha = matches!(
        format.alpha(),
        zenpixels::AlphaMode::Straight | zenpixels::AlphaMode::Premultiplied
    );
    if format.alpha() == zenpixels::AlphaMode::Opaque && format.order().has_alpha_slot() {
        info.source_color.channel_count =
            info.source_color.channel_count.map(|channels| channels - 1);
    }
    // Explicit gamma describes transfer without identifying RGB chromaticities.
    if format.transfer() != Some(zenpixels::Transfer::Srgb) {
        info.source_color.cicp = None;
    }
    info
}

impl TgaDecodeJob {
    fn into_strip_decoder(
        self,
        preferred: &[PixelFormat],
    ) -> super::strips::StripDecoder<TgaStrips> {
        let limits = self.limits.clone().or_else(|| self.config.limits.clone());
        let (pulse, max_input_bytes) = (self.pulse.clone(), self.max_input_bytes);
        let extension_color = self.config.extension_color;
        super::strips::StripDecoder::new(
            TgaStrips {
                limits: limits.clone(),
                extension_color,
                header: None,
                color_map: None,
                src_bpp: 0,
                out_channels: 0,
                rle: None,
                job: Some(self),
            },
            pulse,
            max_input_bytes,
            preferred,
            limits,
        )
    }
}

impl<'a> zencodec::decode::DecodeJob<'a> for TgaDecodeJob {
    type Error = At<zencodec::CodecError>;
    type Dec = TgaDecoder<'a>;
    type StreamDec = TgaStreamingDecoder<'a>;
    type AnimationFrameDec = zencodec::decode::Unsupported<At<zencodec::CodecError>>;

    fn with_pulse(mut self, pulse: zencodec::SharedPulse) -> Self {
        self.pulse = pulse;
        self
    }

    fn with_limits(mut self, limits: ResourceLimits) -> Self {
        self.max_input_bytes = limits.max_input_bytes;
        self.alloc_pref = AllocPref::from(limits.prefer_fallible_allocations);
        self.limits = Some(convert_limits(&limits));
        self
    }

    fn probe(&self, data: &[u8]) -> Result<ImageInfo, Self::Error> {
        let header = crate::tga::decode::parse_header(data).map_err(zencodec::CodecError::of)?;
        let info = tga_image_info(&header);
        if let Some(extension) = self
            .config
            .inspect_extension(data)
            .map_err(zencodec::CodecError::of)?
        {
            let format = extension
                .format(header.output_layout().0)
                .map_err(zencodec::CodecError::of)?;
            return Ok(with_extension_info(info, &format));
        }
        Ok(info)
    }

    fn output_info(&self, data: &[u8]) -> Result<OutputInfo, Self::Error> {
        let header = crate::tga::decode::parse_header(data).map_err(zencodec::CodecError::of)?;
        let (layout, _) = header.output_layout();
        if let Some(extension) = self
            .config
            .inspect_extension(data)
            .map_err(zencodec::CodecError::of)?
        {
            let format = extension.format(layout).map_err(zencodec::CodecError::of)?;
            let info = with_extension_info(tga_image_info(&header), &format);
            return Ok(
                OutputInfo::full_decode(info.width, info.height, format).with_alpha(info.has_alpha)
            );
        }
        let has_alpha = layout.default_format().layout().order().has_alpha_slot();
        let desc = layout_to_pixel_format(layout);
        Ok(
            OutputInfo::full_decode(header.width as u32, header.height as u32, desc)
                .with_alpha(has_alpha),
        )
    }

    #[cfg(feature = "inventory")]
    fn inventory(&self, data: &[u8]) -> Result<zencodec::inventory::Inventory, Self::Error> {
        let limits = self.limits.as_ref().or(self.config.limits.as_ref());
        let output = || {
            crate::tga::decode::parse_header(data).ok().map(|h| {
                let (_, bpp) = h.output_layout();
                (u32::from(h.width), u32::from(h.height), Some(bpp))
            })
        };
        super::job_inventory(
            data,
            &self.pulse,
            self.max_input_bytes,
            limits,
            output,
            |data, control| crate::inventory::tga::walk(data, control, self.config.extension_color),
        )
    }

    fn decoder(
        self,
        data: Cow<'a, [u8]>,
        preferred: &[PixelFormat],
    ) -> Result<TgaDecoder<'a>, Self::Error> {
        if let Some(max) = self.max_input_bytes
            && data.len() as u64 > max
        {
            return Err(BitmapError::LimitExceeded(alloc::format!(
                "input size {} exceeds limit {max}",
                data.len()
            ))
            .into());
        }
        Ok(TgaDecoder {
            config: self.config,
            limits: self.limits,
            data,
            pulse: self.pulse,
            alloc_pref: self.alloc_pref,
            preferred: preferred.to_vec(),
        })
    }

    fn wrap_sink_error(err: zencodec::decode::SinkError) -> Self::Error {
        super::wrap_sink_error(err)
    }

    fn push_decoder(
        self,
        data: Cow<'a, [u8]>,
        sink: &mut dyn zencodec::decode::DecodeRowSink,
        preferred: &[PixelFormat],
    ) -> Result<OutputInfo, Self::Error> {
        super::strips::drive_incremental_to_sink(self.into_strip_decoder(preferred), &data, sink)
    }

    fn streaming_decoder(
        self,
        data: Cow<'a, [u8]>,
        preferred: &[PixelFormat],
    ) -> Result<TgaStreamingDecoder<'a>, Self::Error> {
        if let Some(max) = self.max_input_bytes
            && data.len() as u64 > max
        {
            return Err(BitmapError::LimitExceeded(alloc::format!(
                "input size {} exceeds limit {max}",
                data.len()
            ))
            .into());
        }

        let limits = self.limits.or_else(|| self.config.limits.clone());
        let header = crate::tga::decode::parse_header(&data).map_err(zencodec::CodecError::of)?;
        let width = header.width as u32;
        let height = header.height as u32;
        if let Some(ref lim) = limits {
            lim.check(width, height).map_err(zencodec::CodecError::of)?;
        }

        let (layout, out_channels) = header.output_layout();
        let row_bytes = (width as usize).checked_mul(out_channels).ok_or_else(|| {
            At::<zencodec::CodecError>::from(BitmapError::DimensionsTooLarge { width, height })
        })?;
        let total_bytes = row_bytes.checked_mul(height as usize).ok_or_else(|| {
            At::<zencodec::CodecError>::from(BitmapError::DimensionsTooLarge { width, height })
        })?;
        crate::limits::check_output_size(total_bytes, limits.as_ref())
            .map_err(zencodec::CodecError::of)?;

        let (color_map_range, pixel_data_offset) =
            header.color_map_span().map_err(zencodec::CodecError::of)?;
        if data.len() < pixel_data_offset {
            return Err(BitmapError::UnexpectedEof.into());
        }

        let src_bpp = header.src_bpp();
        let extension = self
            .config
            .inspect_extension(&data)
            .map_err(zencodec::CodecError::of)?;
        let mut info = tga_image_info(&header);
        let (descriptor, raster_end) = if let Some(extension) = extension {
            let format = extension.format(layout).map_err(zencodec::CodecError::of)?;
            info = with_extension_info(info, &format);
            (format, extension.offset())
        } else {
            (layout_to_pixel_format(layout), data.len())
        };
        let data = match data {
            Cow::Borrowed(bytes) => Cow::Borrowed(&bytes[..raster_end]),
            Cow::Owned(mut bytes) => {
                bytes.truncate(raster_end);
                Cow::Owned(bytes)
            }
        };
        if data.len() < pixel_data_offset {
            return Err(BitmapError::UnexpectedEof.into());
        }
        let conversion = super::decode_selection::DecodeRowConversion::new(
            &descriptor,
            preferred,
            width,
            1,
            limits.as_ref(),
        )?;

        let mode = if header.interleave() != 1 {
            let decoded = crate::tga::decode_with_alloc_pref(
                &data,
                limits.as_ref(),
                self.alloc_pref,
                &self.pulse,
            )
            .map_err(zencodec::CodecError::of)?;
            TgaStreamMode::WholeFallback(decoded.into_pixel_bytes())
        } else if !header.is_rle() {
            let src_row_bytes = width as usize * src_bpp;
            let needed = src_row_bytes
                .checked_mul(height as usize)
                .and_then(|n| n.checked_add(pixel_data_offset))
                .ok_or_else(|| {
                    At::<zencodec::CodecError>::from(BitmapError::DimensionsTooLarge {
                        width,
                        height,
                    })
                })?;
            if data.len() < needed {
                return Err(BitmapError::UnexpectedEof.into());
            }
            TgaStreamMode::Uncompressed {
                pixel_data_offset,
                src_row_bytes,
                bottom_up: !header.is_top_to_bottom(),
            }
        } else if header.is_top_to_bottom() {
            let rle = crate::tga::decode::TgaRleRowDecoder::new(width, height)
                .map_err(zencodec::CodecError::of)?;
            TgaStreamMode::TopDownRle {
                pos: pixel_data_offset,
                rle,
            }
        } else {
            // Bottom-up RLE cannot locate the last scanline without decoding from start.
            let decoded = crate::tga::decode_with_alloc_pref(
                &data,
                limits.as_ref(),
                self.alloc_pref,
                &self.pulse,
            )
            .map_err(zencodec::CodecError::of)?;
            TgaStreamMode::WholeFallback(decoded.pixels().to_vec())
        };

        let row_buf = if matches!(mode, TgaStreamMode::WholeFallback(_)) {
            Vec::new()
        } else {
            crate::alloc_util::alloc_zeroed(self.alloc_pref, false, row_bytes)
                .map_err(zencodec::CodecError::of)?
        };

        Ok(TgaStreamingDecoder {
            conversion,
            data,
            header,
            color_map_range,
            src_bpp,
            out_channels,
            info,
            descriptor,
            width,
            height,
            row_bytes,
            row_buf,
            mode,
            current_row: 0,
            pulse: self.pulse,
        })
    }

    fn animation_frame_decoder(
        self,
        _data: Cow<'a, [u8]>,
        _preferred: &[PixelFormat],
    ) -> Result<zencodec::decode::Unsupported<At<zencodec::CodecError>>, Self::Error> {
        Err(BitmapError::from(zencodec::UnsupportedOperation::AnimationDecode).into())
    }

    fn dyn_incremental_decoder(
        self,
        preferred: &[PixelFormat],
    ) -> Result<
        alloc::boxed::Box<zencodec::decode::DynIncrementalDecoder>,
        zencodec::decode::BoxedError,
    > {
        Ok(zencodec::decode::erase_incremental(
            self.into_strip_decoder(preferred),
        ))
    }
}

// ── Incremental TGA strip decoder ────────────────────────────────

/// TGA on the strip decoder:
/// - Uncompressed top-down: sequential `Body::Rows` (`streams_before_eof == Some(true)`).
/// - Uncompressed bottom-up: random-access `Body::Rows { bottom_up: true }` (`O(strip)` memory).
/// - Top-down RLE: stateful `Body::VarRows` (`streams_before_eof == Some(true)`).
/// - Bottom-up RLE: honest `Body::Whole` (`streams_before_eof == Some(false)`).
struct TgaStrips {
    limits: Option<Limits>,
    extension_color: bool,
    header: Option<crate::tga::decode::TgaHeader>,
    color_map: Option<Vec<u8>>,
    src_bpp: usize,
    out_channels: usize,
    rle: Option<crate::tga::decode::TgaRleRowDecoder>,
    job: Option<TgaDecodeJob>,
}

impl super::strips::StripFormat for TgaStrips {
    fn geometry(
        &mut self,
        prefix: &[u8],
        at_end: bool,
        _total_len: Option<u64>,
        _stop: &dyn Stop,
    ) -> crate::Result<Option<super::strips::Geometry>> {
        use super::strips::{Body, Geometry};
        if prefix.len() < 18 {
            return if at_end {
                Err(whereat::at!(BitmapError::UnexpectedEof))
            } else {
                Ok(None)
            };
        }
        let header = crate::tga::decode::parse_header(prefix)?;
        let width = header.width as u32;
        let height = header.height as u32;
        let lim = self.limits.as_ref();
        crate::limits::check_dimensions(width, height, lim)?;

        let (layout, out_channels) = header.output_layout();
        let out_bytes = (width as usize)
            .checked_mul(height as usize)
            .and_then(|px| px.checked_mul(out_channels))
            .ok_or_else(|| whereat::at!(BitmapError::DimensionsTooLarge { width, height }))?;
        crate::limits::check_output_size(out_bytes, lim)?;

        let (color_map_range, pixel_data_offset) = header.color_map_span()?;
        if prefix.len() < pixel_data_offset {
            return if at_end {
                Err(whereat::at!(BitmapError::UnexpectedEof))
            } else {
                Ok(None)
            };
        }

        let color_map = color_map_range.map(|r| prefix[r].to_vec());
        let src_bpp = header.src_bpp();
        let mut info = tga_image_info(&header);
        let mut format = super::decoded_pixel_format(layout, info.has_alpha);

        let use_footer = self.extension_color;
        let body = if use_footer && !at_end {
            Body::Whole
        } else {
            let mut raster_end = None;
            if use_footer
                && let Some(job) = self.job.as_ref()
                && let Some(ext) = job.config.inspect_extension(prefix)?
            {
                let ext_format = ext.format(layout)?;
                info = with_extension_info(info, &ext_format);
                format = ext_format;
                raster_end = Some(ext.offset());
            }
            if header.interleave() != 1 {
                Body::Whole
            } else if !header.is_rle() {
                let row_bytes = (width as usize).checked_mul(src_bpp).ok_or_else(|| {
                    whereat::at!(BitmapError::DimensionsTooLarge { width, height })
                })?;
                let needed_end = (height as usize)
                    .checked_mul(row_bytes)
                    .and_then(|n| n.checked_add(pixel_data_offset))
                    .ok_or_else(|| {
                        whereat::at!(BitmapError::DimensionsTooLarge { width, height })
                    })?;
                if raster_end.is_some_and(|end| needed_end > end) {
                    return Err(whereat::at!(BitmapError::UnexpectedEof));
                }
                Body::Rows {
                    data_offset: pixel_data_offset as u64,
                    row_bytes,
                    bottom_up: !header.is_top_to_bottom(),
                    borrowed_passthrough: false,
                }
            } else if header.is_top_to_bottom() && raster_end.is_none() {
                let worst_row_bytes =
                    (width as usize).checked_mul(1 + src_bpp).ok_or_else(|| {
                        whereat::at!(BitmapError::DimensionsTooLarge { width, height })
                    })?;
                self.rle = Some(crate::tga::decode::TgaRleRowDecoder::new(width, height)?);
                Body::VarRows {
                    data_offset: pixel_data_offset as u64,
                    worst_row_bytes,
                }
            } else {
                Body::Whole
            }
        };

        self.header = Some(header);
        self.color_map = color_map;
        self.src_bpp = src_bpp;
        self.out_channels = out_channels;

        Ok(Some(Geometry {
            width,
            height,
            format,
            info,
            body,
        }))
    }

    fn decode_rows_into(
        &mut self,
        src: &[u8],
        n: u32,
        dst: &mut zenpixels::PixelViewMut<'_>,
        stop: &dyn Stop,
    ) -> crate::Result<usize> {
        let header = self.header.as_ref().expect("geometry first");
        let w = header.width as usize;
        let out_row_bytes = w * self.out_channels;
        let color_map = self.color_map.as_deref();

        if let Some(rle) = self.rle.as_mut() {
            let mut pos = 0usize;
            for r in 0..n as usize {
                if r % 16 == 0 {
                    stop.check()
                        .map_err(|reason| whereat::at!(BitmapError::from(reason)))?;
                }
                let dst_row = &mut dst.row_mut(r as u32)[..out_row_bytes];
                pos += rle.decode_row_into(
                    &src[pos..],
                    dst_row,
                    header,
                    self.src_bpp,
                    self.out_channels,
                    color_map,
                )?;
            }
            Ok(pos)
        } else {
            let src_row_bytes = w * self.src_bpp;
            let bottom_up = !header.is_top_to_bottom();
            for file_r in 0..n as usize {
                if file_r % 16 == 0 {
                    stop.check()
                        .map_err(|reason| whereat::at!(BitmapError::from(reason)))?;
                }
                let src_row = &src[file_r * src_row_bytes..(file_r + 1) * src_row_bytes];
                let display_r = if bottom_up {
                    n - 1 - file_r as u32
                } else {
                    file_r as u32
                };
                let dst_row = &mut dst.row_mut(display_r)[..out_row_bytes];
                crate::tga::decode::decode_raw_row_into(
                    src_row,
                    dst_row,
                    header,
                    self.src_bpp,
                    self.out_channels,
                    color_map,
                )?;
            }
            Ok(src.len())
        }
    }

    fn decode_whole(
        &mut self,
        file: &[u8],
        _stop: &dyn Stop,
    ) -> Result<DecodeOutput, At<zencodec::CodecError>> {
        use zencodec::decode::{Decode as _, DecodeJob as _};
        let job = self.job.take().ok_or_else(|| {
            At::<zencodec::CodecError>::from(BitmapError::InvalidData("decoded twice".into()))
        })?;
        job.decoder(Cow::Borrowed(file), &[])?.decode()
    }

    fn requires_eof_before_rows(&self) -> bool {
        self.extension_color
    }
}

// ── TgaDecoder ───────────────────────────────────────────────────

/// Single-image TGA decoder.
pub struct TgaDecoder<'a> {
    config: TgaDecoderConfig,
    limits: Option<Limits>,
    data: Cow<'a, [u8]>,
    pulse: zencodec::SharedPulse,
    alloc_pref: AllocPref,
    preferred: Vec<PixelFormat>,
}

impl TgaDecoder<'_> {
    fn effective_limits(&self) -> Option<&Limits> {
        self.limits.as_ref().or(self.config.limits.as_ref())
    }
}

impl zencodec::decode::Decode for TgaDecoder<'_> {
    type Error = At<zencodec::CodecError>;

    fn decode(self) -> Result<DecodeOutput, Self::Error> {
        let limits = self.effective_limits();
        let stop: &dyn Stop = &self.pulse;
        let header =
            crate::tga::decode::parse_header(&self.data).map_err(zencodec::CodecError::of)?;
        let mut info = tga_image_info(&header);
        let decoded = if let Some(extension) = self
            .config
            .inspect_extension(&self.data)
            .map_err(zencodec::CodecError::of)?
        {
            let decoded = crate::tga::decode_with_alloc_pref(
                &self.data[..extension.offset()],
                limits,
                self.alloc_pref,
                stop,
            )
            .map_err(zencodec::CodecError::of)?;
            let format = extension
                .format(decoded.layout)
                .map_err(zencodec::CodecError::of)?;
            info = with_extension_info(info, &format);
            decoded.with_pixel_format(format)
        } else {
            crate::tga::decode_with_alloc_pref(&self.data, limits, self.alloc_pref, stop)
                .map_err(zencodec::CodecError::of)?
        };
        let output =
            decode_output_from_internal(decoded, info).map_err(zencodec::CodecError::of)?;
        super::negotiate_bitmap_output(output, &self.preferred, limits, stop)
    }
}

// ── TgaStreamingDecoder ──────────────────────────────────────────

enum TgaStreamMode {
    Uncompressed {
        pixel_data_offset: usize,
        src_row_bytes: usize,
        bottom_up: bool,
    },
    TopDownRle {
        pos: usize,
        rle: crate::tga::decode::TgaRleRowDecoder,
    },
    WholeFallback(Vec<u8>),
}

/// Streaming scanline-batch TGA decoder.
///
/// Decodes one scanline per `next_batch()` with O(width) memory for all
/// uncompressed (top-down and bottom-up) and top-down RLE TGA files; only
/// bottom-up RLE materializes the frame.
pub struct TgaStreamingDecoder<'a> {
    conversion: Option<super::decode_selection::DecodeRowConversion>,
    data: Cow<'a, [u8]>,
    header: crate::tga::decode::TgaHeader,
    color_map_range: Option<core::ops::Range<usize>>,
    src_bpp: usize,
    out_channels: usize,
    info: ImageInfo,
    descriptor: PixelFormat,
    width: u32,
    height: u32,
    row_bytes: usize,
    row_buf: Vec<u8>,
    mode: TgaStreamMode,
    current_row: u32,
    pulse: zencodec::SharedPulse,
}

impl zencodec::decode::StreamingDecode for TgaStreamingDecoder<'_> {
    type Error = At<zencodec::CodecError>;

    fn next_batch(&mut self) -> Result<Option<(u32, PixelView<'_>)>, Self::Error> {
        if self.current_row >= self.height {
            return Ok(None);
        }

        self.pulse
            .check()
            .map_err(|r| At::<zencodec::CodecError>::from(BitmapError::from(r)))?;

        let y = self.current_row;
        let color_map = self.color_map_range.as_ref().map(|r| &self.data[r.clone()]);

        let row_data: &[u8] = match &mut self.mode {
            TgaStreamMode::Uncompressed {
                pixel_data_offset,
                src_row_bytes,
                bottom_up,
            } => {
                let file_y = if *bottom_up {
                    (self.height - 1 - y) as usize
                } else {
                    y as usize
                };
                let start = *pixel_data_offset + file_y * *src_row_bytes;
                let src_row = &self.data[start..start + *src_row_bytes];
                crate::tga::decode::decode_raw_row_into(
                    src_row,
                    &mut self.row_buf,
                    &self.header,
                    self.src_bpp,
                    self.out_channels,
                    color_map,
                )
                .map_err(zencodec::CodecError::of)?;
                &self.row_buf
            }
            TgaStreamMode::TopDownRle { pos, rle } => {
                let used = rle
                    .decode_row_into(
                        &self.data[*pos..],
                        &mut self.row_buf,
                        &self.header,
                        self.src_bpp,
                        self.out_channels,
                        color_map,
                    )
                    .map_err(zencodec::CodecError::of)?;
                *pos += used;
                &self.row_buf
            }
            TgaStreamMode::WholeFallback(decoded_bytes) => {
                let offset = (y as usize) * self.row_bytes;
                &decoded_bytes[offset..offset + self.row_bytes]
            }
        };

        let slice = PixelView::new(row_data, self.width, 1, self.row_bytes, &self.descriptor)
            .map_err(|inner| {
                At::<zencodec::CodecError>::from(BitmapError::InvalidData(inner.to_string()))
            })?;

        self.current_row += 1;
        let slice = match &mut self.conversion {
            Some(conversion) => conversion.pull(slice, &self.pulse)?,
            None => slice,
        };
        Ok(Some((y, slice)))
    }

    fn info(&self) -> &ImageInfo {
        &self.info
    }
}
