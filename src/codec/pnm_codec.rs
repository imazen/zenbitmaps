use super::*;
use whereat::At;
use zencodec::encode::{
    EncodeDeclaration, EncodePlan, Encoder as _, Fidelity, InputRetention, OutputTiming,
};
use zencodec::output_patch::OutputFinish;

use crate::PnmVariant;
use crate::alloc_util::AllocPref;
use crate::pnm::{self, variants::VariantWriter};

// ══════════════════════════════════════════════════════════════════════
// PNM capabilities and descriptors
// ══════════════════════════════════════════════════════════════════════

static PNM_ENCODE_CAPS: EncodeCapabilities = EncodeCapabilities::new()
    .with_lossless(true)
    .with_push_rows(true)
    .with_streaming_output(true)
    .with_native_gray(true)
    .with_native_alpha(true)
    .with_native_16bit(true)
    .with_native_f32(true)
    .with_hdr(true)
    .with_stop(true)
    .with_enforces_max_pixels(true);

static PNM_DECODE_CAPS: DecodeCapabilities = DecodeCapabilities::new()
    .with_cheap_probe(true)
    .with_native_gray(true)
    .with_native_alpha(true)
    .with_native_16bit(true)
    .with_native_f32(true)
    .with_hdr(true)
    .with_stop(true)
    .with_incremental(true)
    .with_enforces_max_pixels(true)
    .with_enforces_max_memory(true)
    .with_enforces_max_input_bytes(true)
    .with_inventory(cfg!(feature = "inventory"));

static PNM_ENCODE_FORMATS: &[PixelFormat] = &[
    PixelFormat::GRAY16_SRGB,
    PixelFormat::RGB16_SRGB,
    PixelFormat::RGBA16_SRGB,
    PixelFormat::RGB8_SRGB,
    PixelFormat::RGBA8_SRGB,
    PixelFormat::GRAY8_SRGB,
    PixelFormat::GRAYA8_SRGB,
    crate::PixelLayout::GRAYA16_SRGB,
    PixelFormat::BGRA8_SRGB,
    PixelFormat::RGBF32_LINEAR,
    PixelFormat::GRAYF32_LINEAR,
];

static PNM_DECODE_FORMATS: &[PixelFormat] = &[
    PixelFormat::RGB8_SRGB,
    PixelFormat::RGBA8_SRGB,
    PixelFormat::GRAY8_SRGB,
    PixelFormat::GRAYA8_SRGB,
    crate::PixelLayout::GRAYA16_SRGB,
    PixelFormat::GRAY16_SRGB,
    PixelFormat::RGB16_SRGB,
    PixelFormat::RGBA16_SRGB,
    PixelFormat::BGRA8_SRGB,
    PixelFormat::RGBF32_LINEAR,
    PixelFormat::GRAYF32_LINEAR,
];

// ══════════════════════════════════════════════════════════════════════
// PNM codec
// ══════════════════════════════════════════════════════════════════════

// ── PnmEncoderConfig ─────────────────────────────────────────────────

/// Encoding configuration for PNM formats.
///
/// Implements [`zencodec::encode::EncoderConfig`] for the PNM family.
/// Default output: PPM for RGB, PGM for Gray, PAM for RGBA, PFM for float.
#[derive(Clone, Debug)]
pub struct PnmEncoderConfig {
    variant: Option<PnmVariant>,
    pfm_options: crate::PfmOptions,
    integer_options: crate::PnmIntegerOptions,
    limits: ResourceLimits,
    decode_complexity: Option<zencodec::encode::DecodeComplexity>,
}

impl Default for PnmEncoderConfig {
    fn default() -> Self {
        Self::new()
    }
}

impl PnmEncoderConfig {
    /// Create a new PNM encoder config with default settings.
    pub fn new() -> Self {
        Self {
            variant: None,
            pfm_options: crate::PfmOptions::new(),
            integer_options: crate::PnmIntegerOptions::new(),
            limits: ResourceLimits::none(),
            decode_complexity: None,
        }
    }

    /// Write an explicit plain or packed PNM variant.
    ///
    /// PBM requires bilevel grayscale. PGM requires grayscale. PPM requires RGB.
    pub fn with_variant(mut self, variant: PnmVariant) -> Self {
        self.variant = Some(variant);
        self
    }

    /// Set the byte order and sample scale for PFM output.
    pub fn with_pfm_options(mut self, options: crate::PfmOptions) -> Self {
        self.pfm_options = options;
        self
    }

    /// Set MAXVAL and the required color transfer for integer output.
    pub fn with_integer_options(mut self, options: crate::PnmIntegerOptions) -> Self {
        self.integer_options = options;
        self
    }

    fn variant_writer(
        &self,
        format: &PixelFormat,
    ) -> Result<Option<VariantWriter>, At<zencodec::CodecError>> {
        let variant = self.variant.or_else(|| {
            if self.integer_options == crate::PnmIntegerOptions::new() || format.sample().is_float()
            {
                return None;
            }
            Some(match format.order() {
                ChannelOrder::Gray => PnmVariant::BinaryPgm,
                ChannelOrder::Rgb => PnmVariant::BinaryPpm,
                _ => PnmVariant::Pam,
            })
        });
        variant
            .map(|variant| {
                VariantWriter::with_options(variant, format, self.integer_options)
                    .ok_or_else(|| PnmEncoder::reject(zencodec::UnsupportedOperation::PixelFormat))
            })
            .transpose()
    }
}

impl zencodec::encode::EncoderConfig for PnmEncoderConfig {
    type Error = At<zencodec::CodecError>;
    type Job = PnmEncodeJob;

    fn format() -> ImageFormat {
        ImageFormat::Pnm
    }

    fn supported_pixel_formats() -> &'static [PixelFormat] {
        PNM_ENCODE_FORMATS
    }

    fn capabilities() -> &'static EncodeCapabilities {
        &PNM_ENCODE_CAPS
    }

    fn with_fidelity(self, _fidelity: Fidelity) -> Self {
        self
    }

    fn resolved_target_fidelity(&self) -> Option<Fidelity> {
        Some(Fidelity::Lossless)
    }

    super::operating_point::fixed_bitmap_operating_point!(b"pnm:raw ", "Binary PNM/PAM/PFM", 0.1);

    fn estimate_encode_resources(
        &self,
        image: &zencodec::estimate::ImageCharacteristics,
        compute: &zencodec::estimate::ComputeEnvironment,
    ) -> zencodec::estimate::ResourceEstimate {
        let output_ratio = match self.variant {
            Some(PnmVariant::PlainPgm | PnmVariant::PlainPpm) => 4.0,
            Some(PnmVariant::PlainPbm) => 2.0,
            _ => 1.0,
        };
        trivial_encode_resources(image, compute, output_ratio)
    }

    fn job(self) -> PnmEncodeJob {
        PnmEncodeJob {
            config: self,
            limits: None,
            pulse: zencodec::SharedPulse::default(),
        }
    }
}

// ── PnmEncodeJob ─────────────────────────────────────────────────────

/// Per-operation PNM encode job.
pub struct PnmEncodeJob {
    config: PnmEncoderConfig,
    limits: Option<ResourceLimits>,
    pulse: zencodec::SharedPulse,
}

impl PnmEncodeJob {
    fn effective_limits(&self) -> Option<Limits> {
        self.limits.as_ref().map(convert_limits).or_else(|| {
            let l = &self.config.limits;
            if l.max_pixels.is_some()
                || l.max_memory_bytes.is_some()
                || l.max_width.is_some()
                || l.max_height.is_some()
            {
                Some(convert_limits(l))
            } else {
                None
            }
        })
    }

    fn build_plan(&self, decl: &EncodeDeclaration) -> Result<EncodePlan, At<zencodec::CodecError>> {
        let limits = self.effective_limits();
        super::validate_encode_declaration(decl, limits.as_ref(), &self.pulse)?;
        let desc = &decl.pixel_format;
        let explicit = self.config.variant_writer(desc)?;
        if explicit.is_none() {
            super::validate_encode_format(desc, PNM_ENCODE_FORMATS)?;
        }
        let plan = if explicit.is_some() || super::row_stream::pnm_file(desc).is_some() {
            EncodePlan::rows(OutputTiming::streaming(0))
                .with_retention(InputRetention::bounded_strip(0))
        } else if matches!(
            (desc.layout().sample(), desc.layout().order()),
            (SampleType::F32, ChannelOrder::Rgb | ChannelOrder::Gray)
        ) {
            EncodePlan::rows(OutputTiming::AT_FINISH).with_retention(InputRetention::FullFrame)
        } else {
            return Err(PnmEncoder::reject(
                zencodec::UnsupportedOperation::PixelFormat,
            ));
        };
        plan.validate(decl).map_err(|e| {
            At::<zencodec::CodecError>::from(BitmapError::InvalidData(e.to_string()))
        })?;
        Ok(plan)
    }
}

impl zencodec::encode::EncodeJob for PnmEncodeJob {
    type Error = At<zencodec::CodecError>;
    type Enc = PnmEncoder;
    type RowEnc = PnmRowEncoder;
    type AnimationFrameEnc = zencodec::encode::Unsupported<Self::Error>;

    fn with_pulse(mut self, pulse: zencodec::SharedPulse) -> Self {
        self.pulse = pulse;
        self
    }

    fn with_unfiltered_metadata(self, _meta: Metadata) -> Self {
        self
    }

    fn with_limits(mut self, limits: ResourceLimits) -> Self {
        self.limits = Some(limits);
        self
    }

    fn resource_limits(&self) -> Option<ResourceLimits> {
        self.limits.or(Some(self.config.limits))
    }

    fn plan_encode(
        &self,
        declaration: &EncodeDeclaration,
    ) -> Result<EncodePlan, zencodec::encode::BoxedError> {
        self.build_plan(declaration)
            .map_err(|e| alloc::boxed::Box::new(e) as zencodec::encode::BoxedError)
    }

    fn encoder(self) -> Result<PnmEncoder, Self::Error> {
        Ok(PnmEncoder {
            config: self.config,
            limits: self.limits,
            pulse: self.pulse,
        })
    }

    fn row_encoder(self, declaration: &EncodeDeclaration) -> Result<PnmRowEncoder, Self::Error> {
        let plan = self.build_plan(declaration)?;
        let limits = self.effective_limits();
        let desc = declaration.pixel_format.clone();
        let file = self
            .config
            .variant_writer(&desc)?
            .map(super::row_stream::RowFile::PnmVariant)
            .or_else(|| super::row_stream::pnm_file(&desc));
        let stream = match file {
            Some(file) => PnmStream::Rows(super::row_stream::RowStream::start(
                file,
                declaration.width,
                declaration.height,
                desc,
                limits,
                &self.pulse,
            )?),
            None => PnmStream::Buffered {
                data: Vec::new(),
                width: declaration.width,
                rows: 0,
                declared: declaration.height,
                descriptor: desc,
            },
        };
        let row_enc = PnmRowEncoder {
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

// ── PnmEncoder ───────────────────────────────────────────────────────

/// Single-image one-shot PNM encoder.
pub struct PnmEncoder {
    config: PnmEncoderConfig,
    limits: Option<ResourceLimits>,
    pulse: zencodec::SharedPulse,
}

impl PnmEncoder {
    fn effective_limits(&self) -> Option<Limits> {
        self.limits.as_ref().map(convert_limits).or_else(|| {
            let l = &self.config.limits;
            if l.max_pixels.is_some()
                || l.max_memory_bytes.is_some()
                || l.max_width.is_some()
                || l.max_height.is_some()
            {
                Some(convert_limits(l))
            } else {
                None
            }
        })
    }

    fn encode_inner(self, pixels: PixelView<'_>) -> Result<EncodeOutput, At<zencodec::CodecError>> {
        if let Some(writer) = self.config.variant_writer(pixels.format())? {
            if let Some(limits) = self.effective_limits() {
                limits
                    .check(pixels.width(), pixels.height())
                    .map_err(zencodec::CodecError::of)?;
            }
            let encoded = writer
                .encode(pixels, &self.pulse)
                .map_err(zencodec::CodecError::of)?;
            return Ok(EncodeOutput::new(encoded, ImageFormat::Pnm));
        }
        // Bit-exact load-bearing narrowing (dead alpha / chroma-free /
        // replicated-low-bits) before format mapping — see
        // `super::reduce_for_raw_encode`. PNM encodes grayscale, so every
        // narrowing target is encodable and the reduction is always safe.
        super::validate_encode_format(pixels.format(), PNM_ENCODE_FORMATS)?;
        super::validate_encode_opacity(&pixels, &self.pulse)?;
        let reduced = super::reduce_for_raw_encode(&pixels, |format| {
            super::validate_encode_format(format, PNM_ENCODE_FORMATS).is_ok()
        });

        // The reduced buffer and caller view have independent borrow lifetimes.
        // Dispatch separately instead of unifying the invariant raster lifetimes.
        match reduced {
            Some(buf) => self.encode_native_pixels(buf.as_view()),
            None => self.encode_native_pixels(pixels),
        }
    }

    fn encode_native_pixels(
        self,
        pixels: PixelView<'_>,
    ) -> Result<EncodeOutput, At<zencodec::CodecError>> {
        let stop: &dyn Stop = &self.pulse;
        let desc = pixels.format();
        let w = pixels.width();
        let h = pixels.height();

        if let Some(limits) = self.effective_limits() {
            limits.check(w, h).map_err(zencodec::CodecError::of)?;
        }

        use super::row_stream::RowFile;
        let (format, layout) = match super::row_stream::pnm_file(desc) {
            Some(RowFile::Pnm(format, layout)) => (format, layout),
            _ if desc == &PixelFormat::RGBF32_LINEAR => {
                (pnm::PnmFormat::Pfm, crate::PixelLayout::RgbF32)
            }
            _ if desc == &PixelFormat::GRAYF32_LINEAR => {
                (pnm::PnmFormat::Pfm, crate::PixelLayout::GrayF32)
            }
            _ => return Err(Self::reject(zencodec::UnsupportedOperation::PixelFormat)),
        };
        let encoded = if format == pnm::PnmFormat::Pfm {
            pnm::pfm::encode_view(pixels, self.config.pfm_options, stop)
        } else {
            let bytes = super::contiguous_bytes(&pixels)?;
            pnm::encode(&bytes, w, h, layout, format, stop)
        }
        .map_err(zencodec::CodecError::of)?;
        Ok(EncodeOutput::new(encoded, ImageFormat::Pnm))
    }
}

impl zencodec::encode::Encoder for PnmEncoder {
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

// ── PnmRowEncoder ────────────────────────────────────────────────────

/// Row-level encode state.
enum PnmStream {
    /// PGM/PPM/PAM (U8 & U16): rows are encoded straight into the output buffer as they arrive.
    Rows(super::row_stream::RowStream),
    /// PFM stores rows bottom-up, so pixels accumulate until `finish_output`.
    Buffered {
        data: Vec<u8>,
        width: u32,
        rows: u32,
        declared: u32,
        descriptor: PixelFormat,
    },
}

/// Started row-level / streaming PNM encoder.
pub struct PnmRowEncoder {
    config: PnmEncoderConfig,
    limits: Option<ResourceLimits>,
    pulse: zencodec::SharedPulse,
    plan: EncodePlan,
    failed: bool,
    stream: PnmStream,
    /// Bytes handed out through `consume_output` / `take_output` (whole-file output limit).
    sent: u64,
}

impl zencodec::encode::RowEncoder for PnmRowEncoder {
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
            let stop: &dyn Stop = &self.pulse;
            match &mut self.stream {
                PnmStream::Rows(s) => s.push(rows, stop)?,
                PnmStream::Buffered {
                    data,
                    width,
                    rows: n,
                    declared,
                    descriptor,
                } => {
                    stop.check().map_err(BitmapError::from)?;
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
                    data.try_reserve(row_bytes * rows.height() as usize)
                        .map_err(|_| {
                            At::<zencodec::CodecError>::from(BitmapError::OutOfMemory(
                                "PFM rows".into(),
                            ))
                        })?;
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
            PnmStream::Rows(s) => s.pending(),
            PnmStream::Buffered { .. } => &[],
        }
    }

    fn consume_output(&mut self, n: usize) {
        if self.failed {
            return;
        }
        self.sent += n.min(self.pending_output().len()) as u64;
        if let PnmStream::Rows(s) = &mut self.stream {
            s.consume(n);
        }
    }

    fn take_output(&mut self, into: &mut Vec<u8>) {
        if self.failed {
            return;
        }
        self.sent += self.pending_output().len() as u64;
        if let PnmStream::Rows(s) = &mut self.stream {
            s.take_into(into);
        }
    }

    fn finish_output(self) -> Result<OutputFinish<EncodeOutput>, Self::Error> {
        super::check_row_encoder(self.failed)?;
        let (sent, limits) = (self.sent, self.limits);
        let out = match self.stream {
            PnmStream::Rows(s) => EncodeOutput::new(s.finish(&self.pulse)?, ImageFormat::Pnm),
            PnmStream::Buffered {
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
                let enc = PnmEncoder {
                    config: self.config,
                    limits: self.limits,
                    pulse: self.pulse,
                };
                enc.encode_inner(slice)?
            }
        };
        super::check_output_total(limits.as_ref(), sent + out.data().len() as u64)?;
        Ok(OutputFinish::forward(out))
    }
}

// ── PnmDecoderConfig ─────────────────────────────────────────────────

/// Decoding configuration for PNM formats.
///
/// Implements [`zencodec::decode::DecoderConfig`] for the PNM family.
#[derive(Clone, Debug)]
pub struct PnmDecoderConfig {
    limits: Option<Limits>,
    pfm_convention: crate::PfmScaleConvention,
    integer_transfer: crate::PnmTransfer,
}

impl Default for PnmDecoderConfig {
    fn default() -> Self {
        Self::new()
    }
}

impl PnmDecoderConfig {
    /// Create a new PNM decoder config with default settings.
    pub fn new() -> Self {
        Self {
            limits: None,
            pfm_convention: crate::PfmScaleConvention::default(),
            integer_transfer: crate::PnmTransfer::default(),
        }
    }

    /// Select how PFM scale affects decoded floats.
    pub fn with_pfm_scale_convention(mut self, convention: crate::PfmScaleConvention) -> Self {
        self.pfm_convention = convention;
        self
    }

    /// Interpret integer Netpbm samples without changing their codes.
    pub fn with_integer_transfer(mut self, transfer: crate::PnmTransfer) -> Self {
        self.integer_transfer = transfer;
        self
    }
}

impl zencodec::decode::DecoderConfig for PnmDecoderConfig {
    type Error = At<zencodec::CodecError>;
    type Job<'a> = PnmDecodeJob;

    fn formats() -> &'static [ImageFormat] {
        &[ImageFormat::Pnm]
    }

    fn supported_pixel_formats() -> &'static [PixelFormat] {
        PNM_DECODE_FORMATS
    }

    fn capabilities() -> &'static DecodeCapabilities {
        &PNM_DECODE_CAPS
    }

    fn estimate_decode_resources(
        &self,
        image: &zencodec::estimate::ImageCharacteristics,
        compute: &zencodec::estimate::ComputeEnvironment,
    ) -> zencodec::estimate::ResourceEstimate {
        // PNM working set ≈ output buffer only (serial, no entropy coder).
        super::trivial_decode_resources(image, compute)
    }

    fn job<'a>(self) -> Self::Job<'a> {
        PnmDecodeJob {
            config: self,
            limits: None,
            pulse: zencodec::SharedPulse::default(),
            max_input_bytes: None,
            alloc_pref: AllocPref::CodecDefault,
        }
    }
}

// ── PnmDecodeJob ─────────────────────────────────────────────────────

/// Per-operation PNM decode job.
pub struct PnmDecodeJob {
    config: PnmDecoderConfig,
    limits: Option<Limits>,
    pulse: zencodec::SharedPulse,
    max_input_bytes: Option<u64>,
    alloc_pref: AllocPref,
}

impl PnmDecodeJob {
    fn into_strip_decoder(
        self,
        preferred: &[PixelFormat],
    ) -> super::strips::StripDecoder<PnmStrips> {
        let limits = self.limits.clone().or_else(|| self.config.limits.clone());
        let (pulse, max_input_bytes, alloc_pref) =
            (self.pulse.clone(), self.max_input_bytes, self.alloc_pref);
        super::strips::StripDecoder::new(
            PnmStrips {
                limits: limits.clone(),
                alloc_pref,
                header: None,
                job: Some(self),
            },
            pulse,
            max_input_bytes,
            preferred,
            limits,
        )
    }
}

impl<'a> zencodec::decode::DecodeJob<'a> for PnmDecodeJob {
    type Error = At<zencodec::CodecError>;
    type Dec = PnmDecoder<'a>;
    type StreamDec = zencodec::decode::Unsupported<At<zencodec::CodecError>>;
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
        let header = pnm::decode::parse_header(data).map_err(zencodec::CodecError::of)?;
        Ok(pnm_image_info(&header, self.config.integer_transfer))
    }

    fn output_info(&self, data: &[u8]) -> Result<OutputInfo, Self::Error> {
        let header = pnm::decode::parse_header(data).map_err(zencodec::CodecError::of)?;
        let has_alpha = header
            .layout
            .default_format()
            .layout()
            .order()
            .has_alpha_slot();
        let native_format = pnm::sample_format(header.layout, self.config.integer_transfer);
        Ok(
            OutputInfo::full_decode(header.width, header.height, native_format)
                .with_alpha(has_alpha),
        )
    }

    #[cfg(feature = "inventory")]
    fn inventory(&self, data: &[u8]) -> Result<zencodec::inventory::Inventory, Self::Error> {
        let limits = self.limits.as_ref().or(self.config.limits.as_ref());
        let output = || {
            pnm::decode::parse_header(data).ok().map(|h| {
                let binary_8bit = !matches!(data.get(1), Some(b'1' | b'2' | b'3'))
                    && h.maxval == 255
                    && matches!(
                        h.format,
                        pnm::PnmFormat::Pgm | pnm::PnmFormat::Ppm | pnm::PnmFormat::Pam
                    );
                // Binary 8-bit data is borrowed, so the decoder skips the output-size check.
                let bpp = (!binary_8bit).then(|| h.layout.bytes_per_pixel());
                (h.width, h.height, bpp)
            })
        };
        super::job_inventory(
            data,
            &self.pulse,
            self.max_input_bytes,
            limits,
            output,
            crate::inventory::pnm::walk,
        )
    }

    fn decoder(
        self,
        data: Cow<'a, [u8]>,
        preferred: &[PixelFormat],
    ) -> Result<PnmDecoder<'a>, Self::Error> {
        if let Some(max) = self.max_input_bytes
            && data.len() as u64 > max
        {
            return Err(BitmapError::LimitExceeded(alloc::format!(
                "input size {} exceeds limit {max}",
                data.len()
            ))
            .into());
        }
        Ok(PnmDecoder {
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
        _data: Cow<'a, [u8]>,
        _preferred: &[PixelFormat],
    ) -> Result<zencodec::decode::Unsupported<At<zencodec::CodecError>>, Self::Error> {
        Err(BitmapError::from(zencodec::UnsupportedOperation::RowLevelDecode).into())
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

// ── Incremental decode ───────────────────────────────────────────────

/// PNM on the strip decoder: binary P5/P6/P7 U8 maxval=255 streams zero-copy
/// via `sink.push_rows`; P4, scaled U8, U16, and bottom-up PFM decode directly
/// into the sink's strip buffer with zero intermediate allocations; ASCII
/// P1-P3 decode from the whole file.
struct PnmStrips {
    limits: Option<Limits>,
    #[allow(dead_code)]
    alloc_pref: AllocPref,
    header: Option<pnm::PnmHeader>,
    /// For the whole-file path.
    job: Option<PnmDecodeJob>,
}

impl super::strips::StripFormat for PnmStrips {
    fn geometry(
        &mut self,
        prefix: &[u8],
        at_end: bool,
        _total_len: Option<u64>,
        _stop: &dyn Stop,
    ) -> crate::Result<Option<super::strips::Geometry>> {
        use super::strips::{Body, Geometry};
        use crate::limits;
        if prefix.len() < 3 {
            return if at_end {
                Err(whereat::at!(BitmapError::UnexpectedEof))
            } else {
                Ok(None)
            };
        }
        match &prefix[..2] {
            b"P1" | b"P2" | b"P3" | b"P4" | b"P5" | b"P6" | b"P7" | b"Pf" | b"PF" => {}
            _ => return Err(whereat::at!(BitmapError::UnrecognizedFormat)),
        }
        let mut header = match pnm::decode::parse_header(prefix) {
            Ok(h) if h.data_offset <= prefix.len() => h,
            Ok(_) if !at_end => return Ok(None),
            Ok(_) => return Err(whereat::at!(BitmapError::UnexpectedEof)),
            Err(e) if !at_end && matches!(e.error(), BitmapError::UnexpectedEof) => {
                return Ok(None);
            }
            Err(e) => return Err(e),
        };
        if let Some(job) = &self.job {
            header.pfm_convention = job.config.pfm_convention;
        }
        let limits = self.limits.as_ref();
        limits::check_dimensions(header.width, header.height, limits)?;
        let (w, h, depth) = (
            header.width as usize,
            header.height as usize,
            header.depth as usize,
        );
        let too_large = || {
            whereat::at!(BitmapError::DimensionsTooLarge {
                width: header.width,
                height: header.height,
            })
        };
        let ascii = matches!(prefix[1], b'1' | b'2' | b'3');
        let data_offset = header.data_offset as u64;
        let body = match header.format {
            _ if ascii => Body::Whole,
            pnm::PnmFormat::Pbm => {
                limits::check_output_size(w.checked_mul(h).ok_or_else(too_large)?, limits)?;
                Body::Rows {
                    data_offset,
                    row_bytes: w.div_ceil(8),
                    bottom_up: false,
                    borrowed_passthrough: false,
                }
            }
            pnm::PnmFormat::Pfm => {
                let out = w
                    .checked_mul(h)
                    .and_then(|wh| wh.checked_mul(depth))
                    .and_then(|whd| whd.checked_mul(4))
                    .ok_or_else(too_large)?;
                limits::check_output_size(out, limits)?;
                Body::Rows {
                    data_offset,
                    row_bytes: w.checked_mul(depth * 4).ok_or_else(too_large)?,
                    bottom_up: true,
                    borrowed_passthrough: false,
                }
            }
            pnm::PnmFormat::Pgm | pnm::PnmFormat::Ppm | pnm::PnmFormat::Pam => {
                let is_16bit = header.maxval > 255;
                let src_bps = if is_16bit { 2 } else { 1 };
                let is_passthrough = !is_16bit && header.maxval == 255;
                if !is_passthrough {
                    let out = w
                        .checked_mul(h)
                        .and_then(|wh| wh.checked_mul(depth))
                        .and_then(|whd| whd.checked_mul(src_bps))
                        .ok_or_else(too_large)?;
                    limits::check_output_size(out, limits)?;
                }
                Body::Rows {
                    data_offset,
                    row_bytes: w
                        .checked_mul(depth)
                        .and_then(|wd| wd.checked_mul(src_bps))
                        .ok_or_else(too_large)?,
                    bottom_up: false,
                    borrowed_passthrough: is_passthrough,
                }
            }
        };
        let layout = match header.format {
            pnm::PnmFormat::Pbm => crate::PixelLayout::Gray8,
            _ => header.layout,
        };
        let transfer = self
            .job
            .as_ref()
            .map_or(crate::PnmTransfer::default(), |job| {
                job.config.integer_transfer
            });
        let info = pnm_image_info(&header, transfer);
        let geometry = Geometry {
            width: header.width,
            height: header.height,
            format: pnm::sample_format(layout, transfer),
            info,
            body,
        };
        self.header = Some(header);
        Ok(Some(geometry))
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
        let depth = header.depth as usize;
        match header.format {
            pnm::PnmFormat::Pbm => {
                let src_row_bytes = w.div_ceil(8);
                for r in 0..n as usize {
                    if r % 16 == 0 {
                        stop.check()
                            .map_err(|reason| whereat::at!(BitmapError::from(reason)))?;
                    }
                    let src_row = &src[r * src_row_bytes..(r + 1) * src_row_bytes];
                    pnm::decode::decode_p4_row_into(src_row, w, &mut dst.row_mut(r as u32)[..w]);
                }
            }
            pnm::PnmFormat::Pfm => {
                let src_row_bytes = w * depth * 4;
                // Bottom-up strip: file row `n - 1 - r` is display row `r`.
                for r in 0..n as usize {
                    if r % 16 == 0 {
                        stop.check()
                            .map_err(|reason| whereat::at!(BitmapError::from(reason)))?;
                    }
                    let file_r = n as usize - 1 - r;
                    let src_row = &src[file_r * src_row_bytes..(file_r + 1) * src_row_bytes];
                    pnm::decode::decode_pfm_row_into(
                        src_row,
                        header.pfm_scale,
                        header.pfm_convention,
                        &mut dst.row_mut(r as u32)[..src_row_bytes],
                    );
                }
            }
            _ => {
                let src_bps = if header.maxval > 255 { 2 } else { 1 };
                let row_bytes = w * depth * src_bps;
                for r in 0..n as usize {
                    if r % 16 == 0 {
                        stop.check()
                            .map_err(|reason| whereat::at!(BitmapError::from(reason)))?;
                    }
                    let src_row = &src[r * row_bytes..(r + 1) * row_bytes];
                    let dst_row = &mut dst.row_mut(r as u32)[..row_bytes];
                    if header.maxval == 255 {
                        dst_row.copy_from_slice(src_row);
                    } else {
                        pnm::decode::decode_integer_row_into(src_row, header.maxval, dst_row);
                    }
                }
            }
        }
        Ok(src.len())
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
}

// ── PnmDecoder ───────────────────────────────────────────────────────

/// Single-image PNM decoder.
pub struct PnmDecoder<'a> {
    config: PnmDecoderConfig,
    limits: Option<Limits>,
    data: Cow<'a, [u8]>,
    pulse: zencodec::SharedPulse,
    alloc_pref: AllocPref,
    preferred: Vec<PixelFormat>,
}

impl PnmDecoder<'_> {
    fn effective_limits(&self) -> Option<&Limits> {
        self.limits.as_ref().or(self.config.limits.as_ref())
    }
}

fn pnm_image_info(header: &pnm::PnmHeader, transfer: crate::PnmTransfer) -> ImageInfo {
    let mut info = header_to_image_info(header);
    if header.format != pnm::PnmFormat::Pfm {
        let transfer = match transfer {
            crate::PnmTransfer::Srgb => 13,
            crate::PnmTransfer::Bt709 => 1,
            crate::PnmTransfer::Linear => 8,
        };
        info = info.with_cicp(zencodec::Cicp::new(1, transfer, 0, true));
    }
    info
}

impl zencodec::decode::Decode for PnmDecoder<'_> {
    type Error = At<zencodec::CodecError>;

    fn decode(self) -> Result<DecodeOutput, Self::Error> {
        let limits = self.effective_limits();
        let stop: &dyn Stop = &self.pulse;
        let mut header = pnm::decode::parse_header(&self.data).map_err(zencodec::CodecError::of)?;
        header.pfm_convention = self.config.pfm_convention;
        let decoded = pnm::decode_with_header(&self.data, &header, limits, self.alloc_pref, stop)
            .map_err(zencodec::CodecError::of)?;
        let transfer = self.config.integer_transfer;
        let format = pnm::sample_format(decoded.layout, transfer);
        let output = decode_output_from_internal(
            decoded.with_pixel_format(format),
            pnm_image_info(&header, transfer),
        )
        .map_err(zencodec::CodecError::of)?;
        stop.check()
            .map_err(|r| At::<zencodec::CodecError>::from(BitmapError::from(r)))?;
        super::negotiate_bitmap_output(output, &self.preferred, limits, stop)
    }
}
