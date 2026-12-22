use super::*;
use whereat::At;
use zencodec::encode::{EncodeDeclaration, EncodePlan, InputRetention, OutputTiming};
use zencodec::output_patch::OutputFinish;

use crate::alloc_util::AllocPref;
use crate::hdr::{decode::HdrHeader, encode::HdrSamples};

// ══════════════════════════════════════════════════════════════════════
// HDR capabilities and descriptors
// ══════════════════════════════════════════════════════════════════════

static HDR_ENCODE_CAPS: EncodeCapabilities = EncodeCapabilities::new()
    .with_hdr(true)
    .with_push_rows(true)
    .with_streaming_output(true)
    .with_native_f32(true)
    .with_stop(true)
    .with_enforces_max_pixels(true);

static HDR_DECODE_CAPS: DecodeCapabilities = DecodeCapabilities::new()
    .with_cheap_probe(true)
    .with_hdr(true)
    .with_native_f32(true)
    .with_streaming(true)
    .with_incremental(true)
    .with_stop(true)
    .with_enforces_max_pixels(true)
    .with_enforces_max_memory(true)
    .with_enforces_max_input_bytes(true)
    .with_inventory(cfg!(feature = "inventory"));

const HDR_LINEAR_RGB8: PixelFormat = PixelFormat::new_const(
    zenpixels::SampleLayout::RGB8,
    zenpixels::ColorSpace::LINEAR_SRGB,
);

static HDR_ENCODE_FORMATS: &[PixelFormat] = &[
    PixelFormat::RGBF32_LINEAR,
    PixelFormat::RGB8_SRGB,
    HDR_LINEAR_RGB8,
    crate::PixelLayout::XYZF32_RADIANCE,
];

static HDR_DECODE_FORMATS: &[PixelFormat] = &[
    PixelFormat::RGBF32_LINEAR,
    crate::PixelLayout::XYZF32_RADIANCE,
];

// ══════════════════════════════════════════════════════════════════════
// HDR codec
// ══════════════════════════════════════════════════════════════════════

// ── HdrEncoderConfig ─────────────────────────────────────────────

pub use crate::hdr::{HdrDecoderConfig, HdrEncoderConfig};

impl zencodec::encode::EncoderConfig for HdrEncoderConfig {
    type Error = At<zencodec::CodecError>;
    type Job = HdrEncodeJob;

    fn format() -> ImageFormat {
        ImageFormat::Hdr
    }

    fn supported_pixel_formats() -> &'static [PixelFormat] {
        HDR_ENCODE_FORMATS
    }

    fn capabilities() -> &'static EncodeCapabilities {
        &HDR_ENCODE_CAPS
    }

    super::operating_point::fixed_bitmap_operating_point!(b"hdr:rgbe", "Fixed RGBE", 0.4);

    fn estimate_encode_resources(
        &self,
        image: &zencodec::estimate::ImageCharacteristics,
        compute: &zencodec::estimate::ComputeEnvironment,
    ) -> zencodec::estimate::ResourceEstimate {
        // Four RGBE planes can each emit a literal-control byte per sample.
        // Every RLE scanline also has its four-byte marker.
        let file = image
            .pixels()
            .saturating_mul(8)
            .saturating_add(u64::from(image.height()) * 4)
            .saturating_add(64);
        let staging = image
            .pixels()
            .saturating_mul(12)
            .saturating_add(u64::from(image.width()) * 4);
        super::bitmap_encode_resources(image, compute, 1.0, file, staging)
    }

    fn job(self) -> HdrEncodeJob {
        HdrEncodeJob {
            config: self,
            limits: None,
            pulse: zencodec::SharedPulse::default(),
        }
    }
}

// ── HdrEncodeJob ─────────────────────────────────────────────────

/// Per-operation HDR encode job.
pub struct HdrEncodeJob {
    config: HdrEncoderConfig,
    limits: Option<ResourceLimits>,
    pulse: zencodec::SharedPulse,
}

impl HdrEncodeJob {
    fn effective_limits(&self) -> Option<Limits> {
        self.limits
            .as_ref()
            .map(convert_limits)
            .or_else(|| self.config.limits.clone())
    }

    fn build_plan(&self, decl: &EncodeDeclaration) -> Result<EncodePlan, At<zencodec::CodecError>> {
        let limits = self.effective_limits();
        super::validate_encode_declaration(decl, limits.as_ref(), &self.pulse)?;
        let samples = hdr_samples(&decl.pixel_format)?;
        crate::hdr::encode::validate_write_options(
            decl.width,
            decl.height,
            samples,
            self.config.write_options(),
        )
        .map_err(zencodec::CodecError::of)?;
        let min_bytes = crate::hdr::estimate_encode_min_bytes(
            decl.width,
            decl.height,
            self.config.column_major,
            decl.pixel_format.layout().bytes_per_pixel(),
        )
        .map_err(zencodec::CodecError::of)?;
        let plan = if self.config.is_default_streaming() {
            crate::limits::check_encode_memory(min_bytes, limits.as_ref())
                .map_err(zencodec::CodecError::of)?;
            EncodePlan::rows(OutputTiming::streaming(0))
                .with_retention(InputRetention::bounded_strip(0))
        } else {
            let frame_bytes = (decl.width as usize)
                .checked_mul(decl.height as usize)
                .and_then(|px| px.checked_mul(decl.pixel_format.layout().bytes_per_pixel()))
                .ok_or_else(|| {
                    At::<zencodec::CodecError>::from(BitmapError::DimensionsTooLarge {
                        width: decl.width,
                        height: decl.height,
                    })
                })?;
            crate::limits::check_encode_memory(
                frame_bytes.saturating_add(min_bytes),
                limits.as_ref(),
            )
            .map_err(zencodec::CodecError::of)?;
            EncodePlan::rows(OutputTiming::AT_FINISH).with_retention(InputRetention::FullFrame)
        };
        plan.validate(decl).map_err(|e| {
            At::<zencodec::CodecError>::from(BitmapError::InvalidData(e.to_string()))
        })?;
        Ok(plan)
    }
}

impl zencodec::encode::EncodeJob for HdrEncodeJob {
    type Error = At<zencodec::CodecError>;
    type Enc = HdrEncoder;
    type RowEnc = HdrRowEncoder;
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
        let linear_bt709 = zencodec::Cicp::new(1, 8, 0, true);
        super::admit_carrier_free_metadata_policy_with_cicp(meta, policy, &[linear_bt709])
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

    fn encoder(self) -> Result<HdrEncoder, Self::Error> {
        Ok(HdrEncoder {
            config: self.config,
            limits: self.limits,
            pulse: self.pulse,
        })
    }

    fn row_encoder(self, declaration: &EncodeDeclaration) -> Result<HdrRowEncoder, Self::Error> {
        let plan = self.build_plan(declaration)?;
        let limits = self.effective_limits();
        let stream = if self.config.is_default_streaming() {
            let file = hdr_file(&declaration.pixel_format, self.config.sample_policy)?;
            HdrRowStream::Rows(super::row_stream::RowStream::start(
                file,
                declaration.width,
                declaration.height,
                declaration.pixel_format.clone(),
                limits,
                &self.pulse,
            )?)
        } else {
            HdrRowStream::Buffered {
                data: Vec::new(),
                width: declaration.width,
                rows: 0,
                declared: declaration.height,
                descriptor: declaration.pixel_format.clone(),
            }
        };
        let row_enc = HdrRowEncoder {
            config: self.config,
            limits: self.limits,
            pulse: self.pulse,
            plan,
            failed: false,
            stream,
            sent: 0,
        };
        super::check_output_total(
            row_enc.limits.as_ref(),
            zencodec::encode::RowEncoder::pending_output(&row_enc).len() as u64,
        )?;
        Ok(row_enc)
    }

    fn animation_frame_encoder(self) -> Result<Self::AnimationFrameEnc, Self::Error> {
        Err(BitmapError::from(zencodec::UnsupportedOperation::AnimationEncode).into())
    }
}

// ── HdrEncoder ───────────────────────────────────────────────────

/// Single-image one-shot HDR encoder.
pub struct HdrEncoder {
    config: HdrEncoderConfig,
    limits: Option<ResourceLimits>,
    pulse: zencodec::SharedPulse,
}

impl HdrEncoder {
    fn effective_limits(&self) -> Option<Limits> {
        self.limits
            .as_ref()
            .map(convert_limits)
            .or_else(|| self.config.limits.clone())
    }

    /// Encode tightly packed 32-bit native-endian linear-light RGB `f32` bytes
    /// (`12 * width * height`, 4-byte aligned).
    ///
    /// Validates non-zero dimensions, exact length, alignment, and overflow, then routes
    /// through this encoder's [`crate::HdrSamplePolicy`], options, limits, and pulse.
    pub fn encode_rgbf32_ne_linear(
        self,
        bytes: &[u8],
        width: u32,
        height: u32,
    ) -> Result<EncodeOutput, At<zencodec::CodecError>> {
        let view = crate::pixel::packed_byte_view(bytes, width, height, PixelFormat::RGBF32_LINEAR)
            .map_err(zencodec::CodecError::of)?;
        zencodec::encode::Encoder::encode(self, view)
    }

    fn encode_inner(self, pixels: PixelView<'_>) -> Result<EncodeOutput, At<zencodec::CodecError>> {
        let stop: &dyn Stop = &self.pulse;
        let w = pixels.width();
        let h = pixels.height();

        let limits = self.effective_limits();
        let min_bytes = crate::hdr::estimate_encode_min_bytes(
            w,
            h,
            self.config.column_major,
            pixels.format().layout().bytes_per_pixel(),
        )
        .map_err(zencodec::CodecError::of)?;
        if let Some(lim) = &limits {
            lim.check(w, h).map_err(zencodec::CodecError::of)?;
            crate::limits::check_encode_memory(min_bytes, Some(lim))
                .map_err(zencodec::CodecError::of)?;
        }

        if hdr_samples(pixels.format()).is_err()
            && let Some(buf) = super::convert_for_encode_bounded(
                &pixels,
                HDR_ENCODE_FORMATS,
                limits.as_ref(),
                min_bytes,
                stop,
            )?
        {
            let held = buf.held_bytes();
            let mut config = self.config;
            let (rem_limits, rem_cfg) =
                super::deduct_encode_memory(self.limits, config.limits.take(), held)?;
            config.limits = rem_cfg;
            let sub = HdrEncoder {
                config,
                limits: rem_limits,
                pulse: self.pulse,
            };
            return sub.encode_inner(buf.as_view());
        }

        let samples = hdr_samples(pixels.format())?;
        let encoded = if self.config.is_default_streaming()
            && let Some(bytes) = pixels.as_contiguous_bytes()
        {
            crate::hdr::encode::validate_packed_samples(
                bytes,
                samples,
                self.config.sample_policy,
                stop,
            )
            .map_err(zencodec::CodecError::of)?;
            let primaries = crate::hdr::encode::custom_primaries(pixels.format());
            crate::hdr::encode::encode_hdr_with_limits(
                bytes,
                w,
                h,
                samples,
                primaries,
                0,
                limits.as_ref(),
                stop,
            )
            .map_err(zencodec::CodecError::of)?
        } else {
            crate::hdr::encode::encode_view_with_limits(
                pixels,
                self.config.write_options(),
                limits.as_ref(),
                stop,
            )
            .map_err(zencodec::CodecError::of)?
        };
        Ok(EncodeOutput::new(encoded, ImageFormat::Hdr))
    }
}

fn hdr_file(
    desc: &PixelFormat,
    policy: crate::HdrSamplePolicy,
) -> Result<super::row_stream::RowFile, At<zencodec::CodecError>> {
    Ok(super::row_stream::RowFile::Hdr(hdr_samples(desc)?, policy))
}

fn hdr_samples(desc: &PixelFormat) -> Result<HdrSamples, At<zencodec::CodecError>> {
    match desc {
        desc if desc == &PixelFormat::RGBF32_LINEAR => Ok(HdrSamples::LinearF32),
        desc if desc == &crate::PixelLayout::XYZF32_RADIANCE => Ok(HdrSamples::XyzF32),
        desc if desc == &PixelFormat::RGB8_SRGB => Ok(HdrSamples::SrgbU8),
        desc if desc == &HDR_LINEAR_RGB8 => Ok(HdrSamples::LinearU8),
        desc if desc.layout() == zenpixels::SampleLayout::RGBF32
            && desc.packing().is_full()
            && matches!(
                desc.color(),
                zenpixels::ColorSpace::RgbCustom {
                    transfer: zenpixels::Transfer::Linear,
                    range: zenpixels::SignalRange::Full,
                    alpha: zenpixels::AlphaMode::None,
                    diffuse_white: None,
                    ..
                }
            ) =>
        {
            Ok(HdrSamples::LinearF32)
        }
        _ => Err(super::unsupported_encode_format(desc, HDR_ENCODE_FORMATS)),
    }
}

impl zencodec::encode::Encoder for HdrEncoder {
    type Error = At<zencodec::CodecError>;

    fn reject(op: zencodec::UnsupportedOperation) -> At<zencodec::CodecError> {
        BitmapError::from(op).into()
    }

    fn encode(self, pixels: PixelView<'_>) -> Result<EncodeOutput, Self::Error> {
        crate::require_display_order(&pixels).map_err(zencodec::CodecError::of)?;
        let limits = self.limits;
        let out = self.encode_inner(pixels)?;
        super::check_output_total(limits.as_ref(), out.data().len() as u64)?;
        Ok(out)
    }
}

// ── HdrRowEncoder ────────────────────────────────────────────────

enum HdrRowStream {
    Rows(super::row_stream::RowStream),
    Buffered {
        data: Vec<u8>,
        width: u32,
        rows: u32,
        declared: u32,
        descriptor: PixelFormat,
    },
}

/// Started row-level / streaming HDR encoder (zero per-strip heap allocations
/// for standard top-down auto-RLE; buffers frame when transposed, reversed,
/// exposure/color-corrected, or carrying custom header records).
pub struct HdrRowEncoder {
    config: HdrEncoderConfig,
    limits: Option<ResourceLimits>,
    pulse: zencodec::SharedPulse,
    plan: EncodePlan,
    failed: bool,
    stream: HdrRowStream,
    sent: u64,
}

impl zencodec::encode::RowEncoder for HdrRowEncoder {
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
            crate::require_display_order(&rows).map_err(zencodec::CodecError::of)?;
            match &mut self.stream {
                HdrRowStream::Rows(s) => s.push(rows, &self.pulse)?,
                HdrRowStream::Buffered {
                    data,
                    width,
                    rows: n,
                    declared,
                    descriptor,
                } => {
                    self.pulse.check().map_err(BitmapError::from)?;
                    if rows.width() != *width || rows.format() != descriptor {
                        return Err(BitmapError::InvalidData(
                            "push_rows: width or pixel format changed".into(),
                        )
                        .into());
                    }
                    let total = n.checked_add(rows.height()).ok_or_else(|| {
                        At::<zencodec::CodecError>::from(BitmapError::DimensionsTooLarge {
                            width: *width,
                            height: u32::MAX,
                        })
                    })?;
                    if total > *declared {
                        return Err(BitmapError::InvalidData(
                            "push_rows: more rows than declared".into(),
                        )
                        .into());
                    }
                    let row_bytes = *width as usize * descriptor.layout().bytes_per_pixel();
                    if data.is_empty() {
                        data.try_reserve_exact(row_bytes * *declared as usize)
                            .map_err(|_| {
                                At::<zencodec::CodecError>::from(BitmapError::OutOfMemory(
                                    "HDR rows".into(),
                                ))
                            })?;
                    }
                    for y in 0..rows.height() {
                        data.extend_from_slice(&rows.row(y)[..row_bytes]);
                    }
                    *n = total;
                }
            }
            let total = self.sent + self.pending_output().len() as u64;
            super::check_output_total(self.limits.as_ref(), total)
        })();
        self.failed = result.is_err();
        result
    }

    fn pending_output(&self) -> &[u8] {
        if self.failed {
            return &[];
        }
        match &self.stream {
            HdrRowStream::Rows(s) => s.pending(),
            HdrRowStream::Buffered { .. } => &[],
        }
    }

    fn consume_output(&mut self, n: usize) {
        if self.failed {
            return;
        }
        self.sent += n.min(self.pending_output().len()) as u64;
        if let HdrRowStream::Rows(s) = &mut self.stream {
            s.consume(n);
        }
    }

    fn take_output(&mut self, into: &mut Vec<u8>) {
        if self.failed {
            return;
        }
        self.sent += self.pending_output().len() as u64;
        if let HdrRowStream::Rows(s) = &mut self.stream {
            s.take_into(into);
        }
    }

    fn finish_output(self) -> Result<OutputFinish<EncodeOutput>, Self::Error> {
        super::check_row_encoder(self.failed)?;
        let (sent, limits) = (self.sent, self.limits);
        let out = match self.stream {
            HdrRowStream::Rows(s) => EncodeOutput::new(s.finish(&self.pulse)?, ImageFormat::Hdr),
            HdrRowStream::Buffered {
                data,
                width,
                rows,
                declared,
                descriptor,
            } => {
                if declared != rows {
                    return Err(BitmapError::InvalidData(
                        "finish: rows pushed differ from the declared height".into(),
                    )
                    .into());
                }
                let row_bytes = width as usize * descriptor.layout().bytes_per_pixel();
                let slice =
                    PixelView::new(&data, width, rows, row_bytes, &descriptor).map_err(|e| {
                        At::<zencodec::CodecError>::from(BitmapError::InvalidData(e.to_string()))
                    })?;
                let mut config = self.config;
                let (rem_limits, rem_cfg_limits) = super::deduct_encode_memory(
                    self.limits,
                    config.limits.take(),
                    data.capacity(),
                )?;
                config.limits = rem_cfg_limits;
                let enc = HdrEncoder {
                    config,
                    limits: rem_limits,
                    pulse: self.pulse,
                };
                enc.encode_inner(slice)?
            }
        };
        super::check_output_total(limits.as_ref(), sent + out.data().len() as u64)?;
        Ok(OutputFinish::forward(out))
    }
}

// ── HdrDecoderConfig ─────────────────────────────────────────────

impl zencodec::decode::DecoderConfig for HdrDecoderConfig {
    type Error = At<zencodec::CodecError>;
    type Job<'a> = HdrDecodeJob;

    fn formats() -> &'static [ImageFormat] {
        &[ImageFormat::Hdr]
    }

    fn supported_pixel_formats() -> &'static [PixelFormat] {
        HDR_DECODE_FORMATS
    }

    fn capabilities() -> &'static DecodeCapabilities {
        &HDR_DECODE_CAPS
    }

    fn estimate_decode_resources(
        &self,
        image: &zencodec::estimate::ImageCharacteristics,
        compute: &zencodec::estimate::ComputeEnvironment,
    ) -> zencodec::estimate::ResourceEstimate {
        // The raw RGBF32 raster is promoted to RGBAF32 for PixelBuf.
        super::bitmap_decode_resources(image, compute, 16, u64::from(image.width()) * 16)
    }

    fn job<'a>(self) -> Self::Job<'a> {
        HdrDecodeJob {
            config: self,
            limits: None,
            pulse: zencodec::SharedPulse::default(),
            max_input_bytes: None,
            alloc_pref: AllocPref::CodecDefault,
        }
    }
}

// ── HdrDecodeJob ─────────────────────────────────────────────────

/// Per-operation HDR decode job.
pub struct HdrDecodeJob {
    config: HdrDecoderConfig,
    limits: Option<Limits>,
    pulse: zencodec::SharedPulse,
    max_input_bytes: Option<u64>,
    alloc_pref: AllocPref,
}

impl HdrDecodeJob {
    fn into_strip_decoder(
        self,
        preferred: &[PixelFormat],
    ) -> super::strips::StripDecoder<HdrStrips> {
        let limits = self.limits.clone().or_else(|| self.config.limits.clone());
        super::strips::StripDecoder::new(
            HdrStrips {
                limits: limits.clone(),
                alloc_pref: self.alloc_pref,
                width: 0,
                read_options: self.config.read_options,
                correction: None,
                reverse_x: false,
                scanline: Vec::new(),
            },
            self.pulse,
            self.max_input_bytes,
            preferred,
            limits,
        )
    }
}

impl<'a> zencodec::decode::DecodeJob<'a> for HdrDecodeJob {
    type Error = At<zencodec::CodecError>;
    type Dec = HdrDecoder<'a>;
    type StreamDec = HdrStreamingDecoder<'a>;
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
        let header = crate::hdr::decode::parse_header_with_options(data, self.config.read_options)
            .map_err(zencodec::CodecError::of)?;
        Ok(hdr_info(header))
    }

    fn output_info(&self, data: &[u8]) -> Result<OutputInfo, Self::Error> {
        let header = crate::hdr::decode::parse_header_with_options(data, self.config.read_options)
            .map_err(zencodec::CodecError::of)?;
        Ok(
            OutputInfo::full_decode(header.width, header.height, header.pixel_format())
                .with_alpha(false),
        )
    }

    #[cfg(feature = "inventory")]
    fn inventory(&self, data: &[u8]) -> Result<zencodec::inventory::Inventory, Self::Error> {
        let limits = self.limits.as_ref().or(self.config.limits.as_ref());
        let output = || {
            crate::hdr::decode::parse_header_with_options(data, self.config.read_options)
                .ok()
                .map(|h| (h.width, h.height, Some(12)))
        };
        super::job_inventory(
            data,
            &self.pulse,
            self.max_input_bytes,
            limits,
            output,
            |data, control| crate::inventory::hdr::walk(data, control, self.config.read_options),
        )
    }

    fn decoder(
        self,
        data: Cow<'a, [u8]>,
        preferred: &[PixelFormat],
    ) -> Result<HdrDecoder<'a>, Self::Error> {
        if let Some(max) = self.max_input_bytes
            && data.len() as u64 > max
        {
            return Err(BitmapError::LimitExceeded(alloc::format!(
                "input size {} exceeds limit {max}",
                data.len()
            ))
            .into());
        }
        Ok(HdrDecoder {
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
    ) -> Result<HdrStreamingDecoder<'a>, Self::Error> {
        if let Some(max) = self.max_input_bytes
            && data.len() as u64 > max
        {
            return Err(BitmapError::LimitExceeded(alloc::format!(
                "input size {} exceeds limit {max}",
                data.len()
            ))
            .into());
        }
        let header = crate::hdr::decode::parse_header_with_options(&data, self.config.read_options)
            .map_err(zencodec::CodecError::of)?;
        let (width, height) = (header.width, header.height);

        let limits = self.limits.or(self.config.limits);
        if let Some(ref lim) = limits {
            lim.check(width, height).map_err(zencodec::CodecError::of)?;
        }

        let row_bytes = (width as usize).checked_mul(12).ok_or_else(|| {
            At::<zencodec::CodecError>::from(BitmapError::DimensionsTooLarge { width, height })
        })?;

        let total_bytes = row_bytes.checked_mul(height as usize).ok_or_else(|| {
            At::<zencodec::CodecError>::from(BitmapError::DimensionsTooLarge { width, height })
        })?;

        crate::limits::check_output_size(total_bytes, limits.as_ref())
            .map_err(zencodec::CodecError::of)?;

        let source = if header.orientation.streams_top_down() {
            let scanline =
                crate::alloc_util::alloc_zeroed(self.alloc_pref, false, width as usize * 4)
                    .map_err(zencodec::CodecError::of)?;
            let row = crate::alloc_util::alloc_zeroed(self.alloc_pref, false, row_bytes)
                .map_err(zencodec::CodecError::of)?;
            HdrStreamSource::Rows {
                data,
                pos: header.offset,
                correction: header.correction,
                reverse_x: header.orientation.reverse_x,
                scanline,
                row,
            }
        } else {
            let bytes = crate::hdr::decode_with_header(
                &data,
                &header,
                limits.as_ref(),
                self.alloc_pref,
                &self.pulse,
            )
            .map_err(zencodec::CodecError::of)?;
            HdrStreamSource::Frame(bytes)
        };

        let format = header.pixel_format();
        let conversion = super::decode_selection::DecodeRowConversion::new(
            &format,
            preferred,
            width,
            1,
            limits.as_ref(),
        )?;
        Ok(HdrStreamingDecoder {
            conversion,
            source,
            info: hdr_info(header),
            format,
            width,
            height,
            row_bytes,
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

fn hdr_info(header: HdrHeader) -> ImageInfo {
    let info = ImageInfo::new(header.width, header.height, ImageFormat::Hdr)
        .with_alpha(false)
        .with_bit_depth(32)
        .with_channel_count(3);
    if header.xyze || header.primaries.is_some() {
        info
    } else {
        info.with_cicp(zencodec::Cicp::new(1, 8, 0, true))
    }
}

/// Radiance HDR on the strip decoder: scanlines vary in length (RLE), so
/// each step decodes every guaranteed scanline straight into the sink buffer
/// with the same native color space as the one-shot decoder.
struct HdrStrips {
    limits: Option<Limits>,
    alloc_pref: AllocPref,
    width: u32,
    read_options: crate::HdrReadOptions,
    correction: Option<crate::hdr::decode::Correction>,
    reverse_x: bool,
    /// New-style RLE scratch, `4 * width` bytes, reused across steps.
    scanline: Vec<u8>,
}

impl super::strips::StripFormat for HdrStrips {
    fn geometry(
        &mut self,
        prefix: &[u8],
        at_end: bool,
        _total_len: Option<u64>,
        _stop: &dyn Stop,
    ) -> crate::Result<Option<super::strips::Geometry>> {
        use crate::limits;
        let header = match crate::hdr::decode::parse_header_with_options(prefix, self.read_options)
        {
            Ok(h) => h,
            Err(_)
                if !at_end
                    && (b"#?RADIANCE".starts_with(prefix) || b"#?RGBE".starts_with(prefix)) =>
            {
                return Ok(None);
            }
            Err(e) if !at_end && matches!(e.error(), BitmapError::UnexpectedEof) => {
                return Ok(None);
            }
            Err(e) => return Err(e),
        };
        let (width, height) = (header.width, header.height);
        let lim = self.limits.as_ref();
        limits::check_dimensions(width, height, lim)?;
        let out_bytes = (width as usize)
            .checked_mul(height as usize)
            .and_then(|px| px.checked_mul(12))
            .ok_or_else(|| {
                whereat::at!(BitmapError::OutOfMemory(
                    "output size overflows usize".into()
                ))
            })?;
        limits::check_output_size(out_bytes, lim)?;
        let body = if header.orientation.streams_top_down() {
            self.width = width;
            self.correction = header.correction;
            self.reverse_x = header.orientation.reverse_x;
            self.scanline =
                crate::alloc_util::alloc_zeroed(self.alloc_pref, false, width as usize * 4)?;
            super::strips::Body::VarRows {
                data_offset: header.offset as u64,
                worst_row_bytes: crate::hdr::decode::worst_scanline_bytes(width as usize),
            }
        } else {
            super::strips::Body::Whole
        };
        Ok(Some(super::strips::Geometry {
            width,
            height,
            format: header.pixel_format(),
            info: hdr_info(header),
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
        let w = self.width as usize;
        let dst_row_bytes = w * 12;
        let mut pos = 0;
        for r in 0..n as usize {
            if r % 16 == 0 {
                stop.check()
                    .map_err(|reason| whereat::at!(BitmapError::from(reason)))?;
            }
            let row = &mut dst.row_mut(r as u32)[..dst_row_bytes];
            pos = crate::hdr::decode::decode_scanline(
                src,
                pos,
                w,
                &mut self.scanline,
                row,
                self.correction.as_ref(),
                stop,
            )?;
            if self.reverse_x {
                row.as_chunks_mut::<12>().0.reverse();
            }
        }
        Ok(pos)
    }

    fn decode_whole(
        &mut self,
        file: &[u8],
        stop: &dyn Stop,
    ) -> Result<DecodeOutput, At<zencodec::CodecError>> {
        decode_hdr_native(
            file,
            self.limits.as_ref(),
            self.alloc_pref,
            self.read_options,
            stop,
        )
    }
}

// ── HdrDecoder ───────────────────────────────────────────────────

/// Single-image HDR decoder.
pub struct HdrDecoder<'a> {
    config: HdrDecoderConfig,
    limits: Option<Limits>,
    data: Cow<'a, [u8]>,
    pulse: zencodec::SharedPulse,
    alloc_pref: AllocPref,
    preferred: Vec<PixelFormat>,
}

impl HdrDecoder<'_> {
    fn effective_limits(&self) -> Option<&Limits> {
        self.limits.as_ref().or(self.config.limits.as_ref())
    }
}

impl zencodec::decode::Decode for HdrDecoder<'_> {
    type Error = At<zencodec::CodecError>;

    fn decode(self) -> Result<DecodeOutput, Self::Error> {
        let limits = self.effective_limits();
        let stop: &dyn Stop = &self.pulse;
        let output = decode_hdr_native(
            &self.data,
            limits,
            self.alloc_pref,
            self.config.read_options,
            stop,
        )?;
        super::negotiate_bitmap_output(output, &self.preferred, limits, stop)
    }
}

fn decode_hdr_native(
    data: &[u8],
    limits: Option<&Limits>,
    alloc_pref: AllocPref,
    read_options: crate::HdrReadOptions,
    stop: &dyn Stop,
) -> Result<DecodeOutput, At<zencodec::CodecError>> {
    let header = crate::hdr::decode::parse_header_with_options(data, read_options)
        .map_err(zencodec::CodecError::of)?;
    let bytes = crate::hdr::decode_with_header(data, &header, limits, alloc_pref, stop)
        .map_err(zencodec::CodecError::of)?;
    let pixels =
        zenpixels::PixelBuf::from_bytes(bytes, header.width, header.height, header.pixel_format())
            .map_err(super::buffer_err_to_bitmap)
            .map_err(zencodec::CodecError::of)?;
    Ok(DecodeOutput::new(pixels, hdr_info(header)))
}

// ── HdrStreamingDecoder ──────────────────────────────────────────

/// Display-order HDR row decoder.
///
/// Top-down row storage streams in O(width) memory. Bottom-up or column
/// storage is decoded into a frame first to produce display-order rows.
pub struct HdrStreamingDecoder<'a> {
    conversion: Option<super::decode_selection::DecodeRowConversion>,
    source: HdrStreamSource<'a>,
    info: ImageInfo,
    format: PixelFormat,
    width: u32,
    height: u32,
    row_bytes: usize,
    current_row: u32,
    pulse: zencodec::SharedPulse,
}

enum HdrStreamSource<'a> {
    Rows {
        data: Cow<'a, [u8]>,
        pos: usize,
        correction: Option<crate::hdr::decode::Correction>,
        reverse_x: bool,
        scanline: Vec<u8>,
        row: Vec<u8>,
    },
    Frame(Vec<u8>),
}

impl zencodec::decode::StreamingDecode for HdrStreamingDecoder<'_> {
    type Error = At<zencodec::CodecError>;

    fn next_batch(&mut self) -> Result<Option<(u32, PixelView<'_>)>, Self::Error> {
        if self.current_row >= self.height {
            return Ok(None);
        }

        self.pulse
            .check()
            .map_err(|r| At::<zencodec::CodecError>::from(BitmapError::from(r)))?;

        let y = self.current_row;
        let row = match &mut self.source {
            HdrStreamSource::Rows {
                data,
                pos,
                correction,
                reverse_x,
                scanline,
                row,
            } => {
                *pos = crate::hdr::decode::decode_scanline(
                    data,
                    *pos,
                    self.width as usize,
                    scanline,
                    row,
                    correction.as_ref(),
                    &self.pulse,
                )
                .map_err(zencodec::CodecError::of)?;
                if *reverse_x {
                    row.as_chunks_mut::<12>().0.reverse();
                }
                row
            }
            HdrStreamSource::Frame(bytes) => {
                let start = y as usize * self.row_bytes;
                &bytes[start..start + self.row_bytes]
            }
        };
        self.current_row += 1;

        let slice =
            PixelView::new(row, self.width, 1, self.row_bytes, &self.format).map_err(|inner| {
                At::<zencodec::CodecError>::from(BitmapError::InvalidData(inner.to_string()))
            })?;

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
