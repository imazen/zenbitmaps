use super::*;
use whereat::At;
use zencodec::encode::{EncodeDeclaration, EncodePlan, Fidelity, InputRetention, OutputTiming};
use zencodec::output_patch::OutputFinish;

use crate::alloc_util::AllocPref;

// ══════════════════════════════════════════════════════════════════════
// Farbfeld capabilities and descriptors
// ══════════════════════════════════════════════════════════════════════

static FF_ENCODE_CAPS: EncodeCapabilities = EncodeCapabilities::new()
    .with_lossless(true)
    .with_push_rows(true)
    .with_streaming_output(true)
    .with_native_alpha(true)
    .with_native_16bit(true)
    .with_stop(true)
    .with_enforces_max_pixels(true);

static FF_DECODE_CAPS: DecodeCapabilities = DecodeCapabilities::new()
    .with_cheap_probe(true)
    .with_native_alpha(true)
    .with_native_16bit(true)
    .with_stop(true)
    .with_incremental(true)
    .with_enforces_max_pixels(true)
    .with_enforces_max_memory(true)
    .with_enforces_max_input_bytes(true)
    .with_inventory(cfg!(feature = "inventory"));

static FF_ENCODE_FORMATS: &[PixelFormat] = &[
    PixelFormat::RGBA16_SRGB,
    PixelFormat::RGBA8_SRGB,
    PixelFormat::RGB8_SRGB,
    PixelFormat::BGRA8_SRGB,
    PixelFormat::BGRX8_SRGB,
    PixelFormat::BGR8_SRGB,
    PixelFormat::GRAY8_SRGB,
];

static FF_DECODE_FORMATS: &[PixelFormat] = &[
    PixelFormat::RGBA16_SRGB,
    PixelFormat::RGBA8_SRGB,
    PixelFormat::RGB8_SRGB,
    PixelFormat::GRAY8_SRGB,
];

// ══════════════════════════════════════════════════════════════════════
// Farbfeld codec
// ══════════════════════════════════════════════════════════════════════

// ── FarbfeldEncoderConfig ────────────────────────────────────────────

pub use crate::farbfeld::{FarbfeldDecoderConfig, FarbfeldEncoderConfig};

impl zencodec::encode::EncoderConfig for FarbfeldEncoderConfig {
    type Error = At<zencodec::CodecError>;
    type Job = FarbfeldEncodeJob;

    fn format() -> ImageFormat {
        ImageFormat::Farbfeld
    }

    fn supported_pixel_formats() -> &'static [PixelFormat] {
        FF_ENCODE_FORMATS
    }

    fn capabilities() -> &'static EncodeCapabilities {
        &FF_ENCODE_CAPS
    }

    fn with_fidelity(self, _fidelity: Fidelity) -> Self {
        self
    }

    fn resolved_target_fidelity(&self) -> Option<Fidelity> {
        Some(Fidelity::Lossless)
    }

    super::operating_point::fixed_bitmap_operating_point!(b"ff:raw  ", "Raw RGBA16", 0.2);

    fn estimate_encode_resources(
        &self,
        image: &zencodec::estimate::ImageCharacteristics,
        compute: &zencodec::estimate::ComputeEnvironment,
    ) -> zencodec::estimate::ResourceEstimate {
        // Raw RGBA16 farbfeld: 8 bytes/pixel plus the 16-byte header.
        let frame = image.pixels().saturating_mul(8);
        super::bitmap_encode_resources(image, compute, 1.0, frame.saturating_add(16), frame)
    }

    fn job(self) -> FarbfeldEncodeJob {
        FarbfeldEncodeJob {
            config: self,
            limits: None,
            pulse: zencodec::SharedPulse::default(),
            policy: None,
        }
    }
}

// ── FarbfeldEncodeJob ────────────────────────────────────────────────

/// Per-operation farbfeld encode job.
pub struct FarbfeldEncodeJob {
    config: FarbfeldEncoderConfig,
    limits: Option<ResourceLimits>,
    pulse: zencodec::SharedPulse,
    policy: Option<zencodec::encode::EncodePolicy>,
}

impl FarbfeldEncodeJob {
    fn effective_limits(&self) -> Option<Limits> {
        self.limits
            .as_ref()
            .map(convert_limits)
            .or_else(|| self.config.limits.clone())
    }

    fn build_plan(&self, decl: &EncodeDeclaration) -> Result<EncodePlan, At<zencodec::CodecError>> {
        let limits = self.effective_limits();
        super::validate_encode_declaration(decl, limits.as_ref(), &self.pulse)?;
        super::validate_carrier_free_encode_color(
            &decl.pixel_format,
            self.policy,
            &FF_ENCODE_CAPS,
        )?;
        let _ = farbfeld_file(&decl.pixel_format)?;
        // Streaming farbfeld retains the 16-byte header plus at least one encoded row.
        let min_row_mem = (decl.width as usize)
            .checked_mul(8)
            .and_then(|n| n.checked_add(16))
            .ok_or_else(|| {
                At::<zencodec::CodecError>::from(BitmapError::DimensionsTooLarge {
                    width: decl.width,
                    height: decl.height,
                })
            })?;
        crate::limits::check_encode_memory(min_row_mem, limits.as_ref())
            .map_err(zencodec::CodecError::of)?;
        let plan = EncodePlan::rows(OutputTiming::streaming(0))
            .with_retention(InputRetention::bounded_strip(0));
        plan.validate(decl).map_err(|e| {
            At::<zencodec::CodecError>::from(BitmapError::InvalidData(e.to_string()))
        })?;
        Ok(plan)
    }
}

impl zencodec::encode::EncodeJob for FarbfeldEncodeJob {
    type Error = At<zencodec::CodecError>;
    type Enc = FarbfeldEncoder;
    type RowEnc = FarbfeldRowEncoder;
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
        self.policy = super::admit_color_encode_policy(policy)?;
        Ok(())
    }

    fn try_set_metadata_policy(
        &mut self,
        meta: Metadata,
        policy: zencodec::MetadataPolicy,
    ) -> Result<(), zencodec::encode::BoxedError> {
        super::admit_carrier_free_metadata_policy(meta, policy)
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

    fn encoder(self) -> Result<FarbfeldEncoder, Self::Error> {
        Ok(FarbfeldEncoder {
            config: self.config,
            limits: self.limits,
            pulse: self.pulse,
            policy: self.policy,
        })
    }

    fn row_encoder(
        self,
        declaration: &EncodeDeclaration,
    ) -> Result<FarbfeldRowEncoder, Self::Error> {
        let plan = self.build_plan(declaration)?;
        let file = farbfeld_file(&declaration.pixel_format)?;
        let limits = self.effective_limits();
        let stream = super::row_stream::RowStream::start(
            file,
            declaration.width,
            declaration.height,
            declaration.pixel_format.clone(),
            limits,
            &self.pulse,
        )?;
        let row_enc = FarbfeldRowEncoder {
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

// ── FarbfeldEncoder ──────────────────────────────────────────────────

/// Single-image one-shot farbfeld encoder.
pub struct FarbfeldEncoder {
    config: FarbfeldEncoderConfig,
    limits: Option<ResourceLimits>,
    pulse: zencodec::SharedPulse,
    policy: Option<zencodec::encode::EncodePolicy>,
}

/// The farbfeld layout `encode` writes `desc` from.
fn farbfeld_file(
    desc: &PixelFormat,
) -> Result<super::row_stream::RowFile, At<zencodec::CodecError>> {
    Ok(super::row_stream::RowFile::Farbfeld(farbfeld_layout(desc)?))
}

fn farbfeld_layout(desc: &PixelFormat) -> Result<crate::PixelLayout, At<zencodec::CodecError>> {
    super::validate_encode_format(desc, FF_ENCODE_FORMATS)?;
    Ok(match (desc.layout().sample(), desc.layout().order()) {
        (SampleType::U16, ChannelOrder::Rgba) => crate::PixelLayout::Rgba16,
        (SampleType::U8, ChannelOrder::Rgba) => crate::PixelLayout::Rgba8,
        (SampleType::U8, ChannelOrder::Rgb) => crate::PixelLayout::Rgb8,
        (SampleType::U8, ChannelOrder::Bgra) => crate::PixelLayout::Bgra8,
        (SampleType::U8, ChannelOrder::Bgrx) => crate::PixelLayout::Bgrx8,
        (SampleType::U8, ChannelOrder::Bgr) => crate::PixelLayout::Bgr8,
        (SampleType::U8, ChannelOrder::Gray) => crate::PixelLayout::Gray8,
        _ => return Err(BitmapError::from(zencodec::UnsupportedOperation::PixelFormat).into()),
    })
}

impl FarbfeldEncoder {
    fn effective_limits(&self) -> Option<Limits> {
        self.limits
            .as_ref()
            .map(convert_limits)
            .or_else(|| self.config.limits.clone())
    }

    /// Encode tightly packed 8-bit sRGB straight-alpha RGBA bytes (`4 * width * height`).
    ///
    /// Samples widen exactly (`v * 257`) to farbfeld's 16-bit big-endian RGBA output.
    /// Validates non-zero dimensions, exact length, and overflow, then routes through
    /// this encoder's policy, limits, and pulse.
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

    /// Encode tightly packed 16-bit native-endian sRGB straight-alpha RGBA bytes
    /// (`8 * width * height`, 2-byte aligned).
    ///
    /// Validates non-zero dimensions, exact length, alignment, and overflow, then routes
    /// through this encoder's policy, limits, and pulse.
    pub fn encode_rgba16_ne_srgb(
        self,
        bytes: &[u8],
        width: u32,
        height: u32,
    ) -> Result<EncodeOutput, At<zencodec::CodecError>> {
        let view = crate::pixel::packed_byte_view(bytes, width, height, PixelFormat::RGBA16_SRGB)
            .map_err(zencodec::CodecError::of)?;
        zencodec::encode::Encoder::encode(self, view)
    }

    fn encode_inner(self, pixels: PixelView<'_>) -> Result<EncodeOutput, At<zencodec::CodecError>> {
        let stop: &dyn Stop = &self.pulse;
        let desc = pixels.format();
        let w = pixels.width();
        let h = pixels.height();

        let limits = self.effective_limits();
        let exact = crate::farbfeld::encoded_size(w, h).map_err(zencodec::CodecError::of)?;
        if let Some(ref lim) = limits {
            lim.check(w, h).map_err(zencodec::CodecError::of)?;
            crate::limits::check_encode_memory(exact, Some(lim))
                .map_err(zencodec::CodecError::of)?;
        }

        super::validate_carrier_free_encode_color(desc, self.policy, &FF_ENCODE_CAPS)?;
        if !super::is_encode_format_supported(desc, FF_ENCODE_FORMATS)
            && let Some(buf) = super::convert_for_encode_bounded(
                &pixels,
                FF_ENCODE_FORMATS,
                limits.as_ref(),
                exact,
                stop,
            )?
        {
            let held = buf.held_bytes();
            if let Some(ref lim) = limits {
                crate::limits::check_encode_memory(exact.saturating_add(held), Some(lim))
                    .map_err(zencodec::CodecError::of)?;
            }
            let encoded = crate::farbfeld::encode_view(buf.as_view(), stop)
                .map_err(zencodec::CodecError::of)?;
            return Ok(EncodeOutput::new(encoded, ImageFormat::Farbfeld));
        }
        let _ = farbfeld_layout(desc)?;
        super::validate_encode_opacity(&pixels, stop)?;

        let encoded =
            crate::farbfeld::encode_view(pixels, stop).map_err(zencodec::CodecError::of)?;
        Ok(EncodeOutput::new(encoded, ImageFormat::Farbfeld))
    }
}

impl zencodec::encode::Encoder for FarbfeldEncoder {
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

// ── FarbfeldRowEncoder ───────────────────────────────────────────────

/// Started row-level / streaming farbfeld encoder.
pub struct FarbfeldRowEncoder {
    limits: Option<ResourceLimits>,
    pulse: zencodec::SharedPulse,
    plan: EncodePlan,
    failed: bool,
    stream: super::row_stream::RowStream,
    sent: u64,
}

impl zencodec::encode::RowEncoder for FarbfeldRowEncoder {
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
        let out = EncodeOutput::new(self.stream.finish(&self.pulse)?, ImageFormat::Farbfeld);
        super::check_output_total(self.limits.as_ref(), self.sent + out.data().len() as u64)?;
        Ok(OutputFinish::forward(out))
    }
}

// ── FarbfeldDecoderConfig ────────────────────────────────────────────

impl zencodec::decode::DecoderConfig for FarbfeldDecoderConfig {
    type Error = At<zencodec::CodecError>;
    type Job<'a> = FarbfeldDecodeJob;

    fn formats() -> &'static [ImageFormat] {
        &[ImageFormat::Farbfeld]
    }

    fn supported_pixel_formats() -> &'static [PixelFormat] {
        FF_DECODE_FORMATS
    }

    fn capabilities() -> &'static DecodeCapabilities {
        &FF_DECODE_CAPS
    }

    fn estimate_decode_resources(
        &self,
        image: &zencodec::estimate::ImageCharacteristics,
        compute: &zencodec::estimate::ComputeEnvironment,
    ) -> zencodec::estimate::ResourceEstimate {
        super::bitmap_decode_resources(image, compute, 8, u64::from(image.width()) * 8)
    }

    fn job<'a>(self) -> Self::Job<'a> {
        FarbfeldDecodeJob {
            config: self,
            limits: None,
            pulse: zencodec::SharedPulse::default(),
            max_input_bytes: None,
            alloc_pref: AllocPref::CodecDefault,
        }
    }
}

// ── FarbfeldDecodeJob ────────────────────────────────────────────────

/// Per-operation farbfeld decode job.
pub struct FarbfeldDecodeJob {
    config: FarbfeldDecoderConfig,
    limits: Option<Limits>,
    pulse: zencodec::SharedPulse,
    max_input_bytes: Option<u64>,
    alloc_pref: AllocPref,
}

impl FarbfeldDecodeJob {
    fn into_strip_decoder(
        self,
        preferred: &[PixelFormat],
    ) -> super::strips::StripDecoder<FarbfeldStrips> {
        let limits = self.limits.clone().or_else(|| self.config.limits.clone());
        super::strips::StripDecoder::new(
            FarbfeldStrips {
                limits: limits.clone(),
                width: 0,
            },
            self.pulse,
            self.max_input_bytes,
            preferred,
            limits,
        )
    }
}

impl<'a> zencodec::decode::DecodeJob<'a> for FarbfeldDecodeJob {
    type Error = At<zencodec::CodecError>;
    type Dec = FarbfeldDecoder<'a>;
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
        let (width, height) =
            crate::farbfeld::decode::parse_header(data).map_err(zencodec::CodecError::of)?;
        Ok(farbfeld_info(width, height))
    }

    fn output_info(&self, data: &[u8]) -> Result<OutputInfo, Self::Error> {
        let (width, height) =
            crate::farbfeld::decode::parse_header(data).map_err(zencodec::CodecError::of)?;
        Ok(OutputInfo::full_decode(width, height, PixelFormat::RGBA16_SRGB).with_alpha(true))
    }

    #[cfg(feature = "inventory")]
    fn inventory(&self, data: &[u8]) -> Result<zencodec::inventory::Inventory, Self::Error> {
        let limits = self.limits.as_ref().or(self.config.limits.as_ref());
        let output = || {
            crate::farbfeld::decode::parse_header(data)
                .ok()
                .map(|(w, h)| (w, h, Some(8)))
        };
        super::job_inventory(
            data,
            &self.pulse,
            self.max_input_bytes,
            limits,
            output,
            |data, _control| crate::inventory::farbfeld::walk(data),
        )
    }

    fn decoder(
        self,
        data: Cow<'a, [u8]>,
        preferred: &[PixelFormat],
    ) -> Result<FarbfeldDecoder<'a>, Self::Error> {
        if let Some(max) = self.max_input_bytes
            && data.len() as u64 > max
        {
            return Err(BitmapError::LimitExceeded(alloc::format!(
                "input size {} exceeds limit {max}",
                data.len()
            ))
            .into());
        }
        Ok(FarbfeldDecoder {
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

fn farbfeld_info(width: u32, height: u32) -> ImageInfo {
    ImageInfo::new(width, height, ImageFormat::Farbfeld)
        .with_alpha(true)
        .with_bit_depth(16)
        .with_channel_count(4)
        .with_cicp(zencodec::Cicp::SRGB)
        .with_source_encoding_details(BitmapSourceEncoding)
}

/// Farbfeld on the strip decoder: 16-byte header, then big-endian RGBA16
/// rows endian-swapped straight into the sink buffer with zero allocations.
struct FarbfeldStrips {
    limits: Option<Limits>,
    width: u32,
}

impl super::strips::StripFormat for FarbfeldStrips {
    fn geometry(
        &mut self,
        prefix: &[u8],
        at_end: bool,
        _total_len: Option<u64>,
        _stop: &dyn Stop,
    ) -> crate::Result<Option<super::strips::Geometry>> {
        use crate::limits;
        let (width, height) = match crate::farbfeld::decode::parse_header(prefix) {
            Ok(wh) => wh,
            Err(e) if !at_end && matches!(e.error(), BitmapError::UnexpectedEof) => {
                return Ok(None);
            }
            Err(e) => return Err(e),
        };
        let lim = self.limits.as_ref();
        limits::check_dimensions(width, height, lim)?;
        let out_bytes = (width as usize)
            .checked_mul(height as usize)
            .and_then(|px| px.checked_mul(8))
            .ok_or_else(|| {
                whereat::at!(BitmapError::OutOfMemory(
                    "output size overflows usize".into()
                ))
            })?;
        limits::check_output_size(out_bytes, lim)?;
        self.width = width;
        Ok(Some(super::strips::Geometry {
            width,
            height,
            format: PixelFormat::RGBA16_SRGB,
            info: farbfeld_info(width, height),
            body: super::strips::Body::Rows {
                data_offset: 16,
                row_bytes: width as usize * 8,
                bottom_up: false,
                borrowed_passthrough: false,
            },
        }))
    }

    fn decode_rows_into(
        &mut self,
        src: &[u8],
        n: u32,
        dst: &mut zenpixels::PixelViewMut<'_>,
        stop: &dyn Stop,
    ) -> crate::Result<usize> {
        let row_bytes = self.width as usize * 8;
        for r in 0..n as usize {
            if r % 16 == 0 {
                stop.check()
                    .map_err(|reason| whereat::at!(BitmapError::from(reason)))?;
            }
            let src_row = &src[r * row_bytes..(r + 1) * row_bytes];
            let dst_row = &mut dst.row_mut(r as u32)[..row_bytes];
            crate::farbfeld::decode::be16_to_ne_bulk(src_row, dst_row);
        }
        Ok(src.len())
    }
}

// ── FarbfeldDecoder ──────────────────────────────────────────────────

/// Single-image farbfeld decoder.
pub struct FarbfeldDecoder<'a> {
    config: FarbfeldDecoderConfig,
    limits: Option<Limits>,
    data: Cow<'a, [u8]>,
    pulse: zencodec::SharedPulse,
    alloc_pref: AllocPref,
    preferred: Vec<PixelFormat>,
}

impl FarbfeldDecoder<'_> {
    fn effective_limits(&self) -> Option<&Limits> {
        self.limits.as_ref().or(self.config.limits.as_ref())
    }
}

impl zencodec::decode::Decode for FarbfeldDecoder<'_> {
    type Error = At<zencodec::CodecError>;

    fn decode(self) -> Result<DecodeOutput, Self::Error> {
        let limits = self.effective_limits();
        let stop: &dyn Stop = &self.pulse;
        let decoded =
            crate::farbfeld::decode_with_alloc_pref(&self.data, limits, self.alloc_pref, stop)
                .map_err(zencodec::CodecError::of)?;
        let info = farbfeld_info(decoded.width, decoded.height);
        let output =
            decode_output_from_internal(decoded, info).map_err(zencodec::CodecError::of)?;
        super::negotiate_bitmap_output(output, &self.preferred, limits, stop)
    }
}
