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

static HDR_ENCODE_FORMATS: &[PixelFormat] = &[
    PixelFormat::RGBF32_LINEAR,
    PixelFormat::RGB8_SRGB,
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

/// Encoding configuration for Radiance HDR (RGBE or XYZE).
///
/// Accepts linear RGB F32, photometric XYZ F32, or sRGB RGB8, which is linearized during encoding.
#[derive(Clone, Debug)]
pub struct HdrEncoderConfig {
    limits: ResourceLimits,
    sample_policy: crate::HdrSamplePolicy,
    decode_complexity: Option<zencodec::encode::DecodeComplexity>,
}

impl Default for HdrEncoderConfig {
    fn default() -> Self {
        Self::new()
    }
}

impl HdrEncoderConfig {
    /// Create a new HDR encoder config with default settings.
    pub fn new() -> Self {
        Self {
            limits: ResourceLimits::none(),
            sample_policy: crate::HdrSamplePolicy::Exact,
            decode_complexity: None,
        }
    }
    /// Select whether to allow shared-exponent quantization of the input samples.
    pub fn with_sample_policy(mut self, sample_policy: crate::HdrSamplePolicy) -> Self {
        self.sample_policy = sample_policy;
        self
    }
}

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
        // Radiance RGBE (4 bytes/pixel): treat output ≈ input as a structural
        // upper bound (any RLE run-encoding only ever shrinks it).
        trivial_encode_resources(image, compute, 1.0)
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
        let _ = hdr_file(&decl.pixel_format, self.config.sample_policy)?;
        let plan = EncodePlan::rows(OutputTiming::streaming(0))
            .with_retention(InputRetention::bounded_strip(0));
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

    fn encoder(self) -> Result<HdrEncoder, Self::Error> {
        Ok(HdrEncoder {
            config: self.config,
            limits: self.limits,
            pulse: self.pulse,
        })
    }

    fn row_encoder(self, declaration: &EncodeDeclaration) -> Result<HdrRowEncoder, Self::Error> {
        let plan = self.build_plan(declaration)?;
        let file = hdr_file(&declaration.pixel_format, self.config.sample_policy)?;
        let limits = self.effective_limits();
        let stream = super::row_stream::RowStream::start(
            file,
            declaration.width,
            declaration.height,
            declaration.pixel_format.clone(),
            limits,
            &self.pulse,
        )?;
        let row_enc = HdrRowEncoder {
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
        let stop: &dyn Stop = &self.pulse;
        let w = pixels.width();
        let h = pixels.height();

        if let Some(limits) = self.effective_limits() {
            limits.check(w, h).map_err(zencodec::CodecError::of)?;
        }

        let samples = hdr_samples(pixels.format())?;
        let bytes = super::contiguous_bytes(&pixels)?;
        crate::hdr::encode::validate_packed_samples(
            &bytes,
            samples,
            self.config.sample_policy,
            stop,
        )
        .map_err(zencodec::CodecError::of)?;
        let primaries = crate::hdr::encode::custom_primaries(pixels.format());
        let encoded = crate::hdr::encode::encode_hdr(&bytes, w, h, samples, primaries, stop)
            .map_err(zencodec::CodecError::of)?;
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
        _ => Err(BitmapError::from(zencodec::UnsupportedOperation::PixelFormat).into()),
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

/// Started row-level / streaming HDR encoder (zero per-strip heap allocations).
pub struct HdrRowEncoder {
    limits: Option<ResourceLimits>,
    pulse: zencodec::SharedPulse,
    plan: EncodePlan,
    failed: bool,
    stream: super::row_stream::RowStream,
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
            self.stream.push(rows, &self.pulse)?;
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
        self.stream.pending()
    }

    fn consume_output(&mut self, n: usize) {
        if self.failed {
            return;
        }
        self.sent += n.min(self.pending_output().len()) as u64;
        self.stream.consume(n);
    }

    fn take_output(&mut self, into: &mut Vec<u8>) {
        if self.failed {
            return;
        }
        self.sent += self.pending_output().len() as u64;
        self.stream.take_into(into);
    }

    fn finish_output(self) -> Result<OutputFinish<EncodeOutput>, Self::Error> {
        super::check_row_encoder(self.failed)?;
        let out = EncodeOutput::new(self.stream.finish(&self.pulse)?, ImageFormat::Hdr);
        super::check_output_total(self.limits.as_ref(), self.sent + out.data().len() as u64)?;
        Ok(OutputFinish::forward(out))
    }
}

// ── HdrDecoderConfig ─────────────────────────────────────────────

/// Decoding configuration for Radiance HDR (RGBE) format.
#[derive(Clone, Debug)]
pub struct HdrDecoderConfig {
    limits: Option<Limits>,
    read_options: crate::HdrReadOptions,
}

impl Default for HdrDecoderConfig {
    fn default() -> Self {
        Self::new()
    }
}

impl HdrDecoderConfig {
    /// Create a new HDR decoder config with default settings.
    pub fn new() -> Self {
        Self {
            limits: None,
            read_options: crate::HdrReadOptions::new(),
        }
    }

    /// Supply fallback RGB primaries for RGBE and XYZE color correction.
    pub fn with_read_options(mut self, options: crate::HdrReadOptions) -> Self {
        self.read_options = options;
        self
    }
}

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
        // HDR working set ≈ output f32 buffer + one bounded RLE scanline (serial).
        super::trivial_decode_resources(image, compute)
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
