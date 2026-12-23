use super::*;
use alloc::sync::Arc;
use whereat::At;
use zencodec::decode::DecodePolicy;
use zencodec::encode::{EncodeDeclaration, EncodePlan, Fidelity, InputRetention, OutputTiming};
use zencodec::output_patch::OutputFinish;

use crate::alloc_util::AllocPref;
use crate::bmp::color::EmbeddedProfile;

// ══════════════════════════════════════════════════════════════════════
// BMP capabilities and descriptors
// ══════════════════════════════════════════════════════════════════════

static BMP_ENCODE_CAPS: EncodeCapabilities = EncodeCapabilities::new()
    .with_icc(true)
    .with_lossless(true)
    .with_push_rows(true)
    .with_native_gray(true)
    .with_native_alpha(true)
    .with_stop(true)
    .with_enforces_max_pixels(true);

static BMP_DECODE_CAPS: DecodeCapabilities = DecodeCapabilities::new()
    .with_cheap_probe(true)
    .with_icc(true)
    .with_incremental(true)
    .with_native_gray(true)
    .with_native_alpha(true)
    .with_stop(true)
    .with_enforces_max_pixels(true)
    .with_enforces_max_memory(true)
    .with_enforces_max_input_bytes(true)
    .with_inventory(cfg!(feature = "inventory"));

static BMP_ENCODE_FORMATS: &[PixelFormat] = &[
    PixelFormat::RGB8_SRGB,
    PixelFormat::BGR8_SRGB,
    PixelFormat::RGBA8_SRGB,
    PixelFormat::BGRA8_SRGB,
    PixelFormat::BGRX8_SRGB,
    PixelFormat::GRAY8_SRGB,
];

static BMP_NARROW_FORMATS: &[PixelFormat] = &[
    PixelFormat::RGB8_SRGB,
    PixelFormat::BGR8_SRGB,
    PixelFormat::RGBA8_SRGB,
    PixelFormat::BGRA8_SRGB,
];

static BMP_DECODE_FORMATS: &[PixelFormat] = &[
    PixelFormat::RGB8_SRGB,
    PixelFormat::RGBA8_SRGB,
    PixelFormat::GRAY8_SRGB,
    #[cfg(feature = "convert")]
    PixelFormat::BGRA8_SRGB,
    PixelFormat::RGBA16_SRGB,
];

// ══════════════════════════════════════════════════════════════════════
// BMP codec
// ══════════════════════════════════════════════════════════════════════

// ── BmpEncoderConfig ─────────────────────────────────────────────

pub use crate::bmp::{BmpDecoderConfig, BmpEncoderConfig};

impl zencodec::encode::EncoderConfig for BmpEncoderConfig {
    type Error = At<zencodec::CodecError>;
    type Job = BmpEncodeJob;

    fn format() -> ImageFormat {
        ImageFormat::Bmp
    }

    fn supported_pixel_formats() -> &'static [PixelFormat] {
        BMP_ENCODE_FORMATS
    }

    fn capabilities() -> &'static EncodeCapabilities {
        &BMP_ENCODE_CAPS
    }

    fn with_fidelity(self, _fidelity: Fidelity) -> Self {
        self
    }

    fn resolved_target_fidelity(&self) -> Option<Fidelity> {
        Some(Fidelity::Lossless)
    }

    super::operating_point::fixed_bitmap_operating_point!(b"bmp:raw ", "Uncompressed BMP", 0.2);

    fn estimate_encode_resources(
        &self,
        image: &zencodec::estimate::ImageCharacteristics,
        compute: &zencodec::estimate::ComputeEnvironment,
    ) -> zencodec::estimate::ResourceEstimate {
        // Keep DWORD-aligned file rows and room for the 256-entry palette.
        let frame = image.pixels().saturating_mul(4);
        let file = frame
            .saturating_add(u64::from(image.height()) * 3)
            .saturating_add(14 + 40 + 256 * 4);
        super::bitmap_encode_resources(image, compute, 1.0, file, frame)
    }

    fn job(self) -> BmpEncodeJob {
        BmpEncodeJob {
            config: self,
            limits: None,
            pulse: zencodec::SharedPulse::default(),
            policy: None,
            metadata: BmpMetadataRequirements::default(),
        }
    }
}

// ── BmpEncodeJob ─────────────────────────────────────────────────

/// Per-operation BMP encode job.
pub struct BmpEncodeJob {
    config: BmpEncoderConfig,
    limits: Option<ResourceLimits>,
    pulse: zencodec::SharedPulse,
    policy: Option<zencodec::encode::EncodePolicy>,
    metadata: BmpMetadataRequirements,
}

impl BmpEncodeJob {
    fn effective_limits(&self) -> Option<Limits> {
        self.limits
            .as_ref()
            .map(convert_limits)
            .or_else(|| self.config.limits.clone())
    }

    fn build_plan(&self, decl: &EncodeDeclaration) -> Result<EncodePlan, At<zencodec::CodecError>> {
        let limits = self.effective_limits();
        super::validate_encode_declaration(decl, limits.as_ref(), &self.pulse)?;
        let profile = validate_bmp_format(&decl.pixel_format, self.policy, &self.metadata)?;
        // Bottom-up BMP retains the declared raster until finish. Admit that
        // buffer before accepting rows, including on the generic job path.
        let frame_bytes = (decl.width as usize)
            .checked_mul(decl.pixel_format.layout().bytes_per_pixel())
            .and_then(|row| row.checked_mul(decl.height as usize))
            .ok_or_else(|| {
                At::<zencodec::CodecError>::from(BitmapError::InvalidData(
                    "BMP frame size overflows usize".into(),
                ))
            })?;
        if let Some(profile) = profile {
            check_profiled_encode_memory(
                decl.width,
                decl.height,
                decl.pixel_format.layout().bytes_per_pixel(),
                profile,
                frame_bytes,
                limits.as_ref(),
            )?;
        } else {
            let est = crate::bmp::encode::estimate_encoded_bytes(
                decl.width,
                decl.height,
                &decl.pixel_format,
                self.config.options,
            )
            .map_err(zencodec::CodecError::of)?;
            let total = frame_bytes.checked_add(est).ok_or_else(|| {
                At::<zencodec::CodecError>::from(BitmapError::InvalidData(
                    "BMP encode buffer size overflows usize".into(),
                ))
            })?;
            crate::limits::check_output_size(frame_bytes, limits.as_ref())
                .map_err(zencodec::CodecError::of)?;
            crate::limits::check_encode_memory(total, limits.as_ref())
                .map_err(zencodec::CodecError::of)?;
        }
        let plan =
            EncodePlan::rows(OutputTiming::AT_FINISH).with_retention(InputRetention::FullFrame);
        plan.validate(decl).map_err(|e| {
            At::<zencodec::CodecError>::from(BitmapError::InvalidData(e.to_string()))
        })?;
        Ok(plan)
    }
}

impl zencodec::encode::EncodeJob for BmpEncodeJob {
    type Error = At<zencodec::CodecError>;
    type Enc = BmpEncoder;
    type RowEnc = BmpRowEncoder;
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
        mut meta: Metadata,
        policy: zencodec::MetadataPolicy,
    ) -> Result<(), zencodec::encode::BoxedError> {
        let required_icc = meta
            .icc_profile
            .take_if(|profile| super::retains_icc(Some(profile), policy));
        if let Some(profile) = required_icc.as_deref()
            && EmbeddedProfile::new(profile, crate::bmp::color::icc_intent(profile)).is_none()
        {
            return Err(alloc::boxed::Box::new(metadata_retention_error()));
        }
        let srgb = policy.fields().cicp.keeps() && meta.cicp == Some(zencodec::Cicp::SRGB);
        if srgb && required_icc.is_some() {
            return Err(alloc::boxed::Box::new(metadata_retention_error()));
        }
        super::admit_carrier_free_metadata_policy(meta, policy)?;
        self.metadata = BmpMetadataRequirements {
            icc: required_icc,
            srgb,
        };
        Ok(())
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

    fn encoder(self) -> Result<BmpEncoder, Self::Error> {
        Ok(BmpEncoder {
            config: self.config,
            limits: self.limits,
            pulse: self.pulse,
            policy: self.policy,
            metadata: self.metadata,
        })
    }

    fn row_encoder(self, declaration: &EncodeDeclaration) -> Result<BmpRowEncoder, Self::Error> {
        let plan = self.build_plan(declaration)?;
        Ok(BmpRowEncoder {
            config: self.config,
            limits: self.limits,
            pulse: self.pulse,
            policy: self.policy,
            metadata: self.metadata,
            plan,
            failed: false,
            declared: (
                declaration.width,
                declaration.height,
                declaration.pixel_format.clone(),
            ),
            data: Vec::new(),
            rows_pushed: 0,
        })
    }

    fn animation_frame_encoder(self) -> Result<Self::AnimationFrameEnc, Self::Error> {
        Err(BitmapError::from(zencodec::UnsupportedOperation::AnimationEncode).into())
    }
}

// ── BmpEncoder ───────────────────────────────────────────────────

/// Single-image one-shot BMP encoder.
pub struct BmpEncoder {
    config: BmpEncoderConfig,
    limits: Option<ResourceLimits>,
    pulse: zencodec::SharedPulse,
    policy: Option<zencodec::encode::EncodePolicy>,
    metadata: BmpMetadataRequirements,
}

impl BmpEncoder {
    fn effective_limits(&self) -> Option<Limits> {
        self.limits
            .as_ref()
            .map(convert_limits)
            .or_else(|| self.config.limits.clone())
    }

    /// Encode tightly packed 8-bit sRGB RGB bytes (`3 * width * height`, opaque)
    /// as a 24-bit BMP.
    ///
    /// Validates non-zero dimensions, exact length, and overflow, then routes through
    /// this encoder's config, policy, metadata requirements, limits, and pulse.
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

    /// Encode tightly packed 8-bit sRGB straight-alpha RGBA bytes (`4 * width * height`)
    /// as a 32-bit V4 BMP with an explicit alpha mask.
    ///
    /// Validates non-zero dimensions, exact length, and overflow, then routes through
    /// this encoder's config, policy, metadata requirements, limits, and pulse.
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

    /// The one-shot encode, shared with `BmpRowEncoder::finish_output`.
    fn encode_slice(
        &self,
        pixels: PixelView<'_>,
    ) -> Result<EncodeOutput, At<zencodec::CodecError>> {
        if matches!(pixels.format().color(), zenpixels::ColorSpace::Icc { .. }) {
            return self.encode_native_pixels(pixels, 0);
        }
        super::validate_carrier_free_encode_color(pixels.format(), self.policy, &BMP_ENCODE_CAPS)?;
        if pixels.format() == &PixelFormat::GRAY8_SRGB
            || pixels.format() == &PixelFormat::BGRX8_SRGB
        {
            return self.encode_native_pixels(pixels, 0);
        }
        // Bit-exact load-bearing narrowing (dead alpha / replicated-low-bits)
        // before format mapping — see `super::reduce_for_raw_encode`. Keep
        // chroma-free RGB as 24-bit RGB (predicate uses `BMP_NARROW_FORMATS`,
        // excluding Gray8 to avoid 1024-byte palette overhead on small images).
        if !pixels.format().packing().is_full()
            || pixels.format().alpha() == zenpixels::AlphaMode::Premultiplied
        {
            return Err(super::unsupported_encode_format(
                pixels.format(),
                BMP_ENCODE_FORMATS,
            ));
        }
        // Reject impossible memory budgets before attempting compaction/conversion allocation.
        let limits = self.effective_limits();
        let min_est = crate::bmp::encode::estimate_encoded_bytes(
            pixels.width(),
            pixels.height(),
            &PixelFormat::RGB8_SRGB,
            self.config.options,
        )
        .map_err(zencodec::CodecError::of)?;
        if let Some(lim) = &limits {
            lim.check(pixels.width(), pixels.height())
                .map_err(zencodec::CodecError::of)?;
            crate::limits::check_encode_memory(min_est, Some(lim))
                .map_err(zencodec::CodecError::of)?;
        }
        if !super::is_encode_format_supported(pixels.format(), BMP_ENCODE_FORMATS) {
            if let Some(buf) = super::convert_for_encode_bounded(
                &pixels,
                BMP_ENCODE_FORMATS,
                limits.as_ref(),
                min_est,
                &self.pulse,
            )? {
                let held = buf.held_bytes();
                return self.encode_native_pixels(buf.as_view(), held);
            }
            return self.encode_native_pixels(pixels, 0);
        }
        let reduced =
            super::reduce_for_raw_encode_bounded(&pixels, limits.as_ref(), min_est, |d| {
                super::validate_encode_format(d, BMP_NARROW_FORMATS).is_ok()
            });
        // The reduced buffer and caller view have independent borrow lifetimes.
        // Dispatch separately instead of unifying the invariant raster lifetimes.
        match reduced {
            Some(buf) => {
                let held = buf.held_bytes();
                self.encode_native_pixels(buf.as_view(), held)
            }
            None => self.encode_native_pixels(pixels, 0),
        }
    }

    fn encode_native_pixels(
        &self,
        pixels: PixelView<'_>,
        caller_live_bytes: usize,
    ) -> Result<EncodeOutput, At<zencodec::CodecError>> {
        let stop: &dyn Stop = &self.pulse;
        let desc = pixels.format();
        let w = pixels.width();
        let h = pixels.height();

        if let Some(limits) = self.effective_limits() {
            limits.check(w, h).map_err(zencodec::CodecError::of)?;
            let est = crate::bmp::encode::estimate_encoded_bytes(w, h, desc, self.config.options)
                .map_err(zencodec::CodecError::of)?;
            crate::limits::check_encode_memory(
                est.saturating_add(caller_live_bytes),
                Some(&limits),
            )
            .map_err(zencodec::CodecError::of)?;
        }

        let profile = validate_bmp_format(desc, self.policy, &self.metadata)?;
        if let Some(profile) = profile {
            let bpp = desc.layout().bytes_per_pixel();
            check_profiled_encode_memory(
                w,
                h,
                bpp,
                profile,
                caller_live_bytes,
                self.effective_limits().as_ref(),
            )?;
        }
        super::validate_encode_opacity(&pixels, stop)?;

        let encoded = crate::bmp::encode::encode_view(pixels, self.config.options, stop)
            .map_err(zencodec::CodecError::of)?;
        crate::limits::check_encode_memory(
            encoded.len().saturating_add(caller_live_bytes),
            self.effective_limits().as_ref(),
        )
        .map_err(zencodec::CodecError::of)?;
        super::check_output_total(self.limits.as_ref(), encoded.len() as u64)?;
        Ok(EncodeOutput::new(encoded, ImageFormat::Bmp))
    }
}

impl zencodec::encode::Encoder for BmpEncoder {
    type Error = At<zencodec::CodecError>;

    fn reject(op: zencodec::UnsupportedOperation) -> At<zencodec::CodecError> {
        BitmapError::from(op).into()
    }

    fn encode(self, pixels: PixelView<'_>) -> Result<EncodeOutput, Self::Error> {
        crate::require_display_order(&pixels).map_err(zencodec::CodecError::of)?;
        self.encode_slice(pixels)
    }
}

// ── BmpRowEncoder ────────────────────────────────────────────────

/// Started row-level BMP encoder (buffers bottom-up frame and emits at finish,
/// byte-identical to one-shot `encode_bmp` including dead-alpha narrowing).
pub struct BmpRowEncoder {
    config: BmpEncoderConfig,
    limits: Option<ResourceLimits>,
    pulse: zencodec::SharedPulse,
    policy: Option<zencodec::encode::EncodePolicy>,
    metadata: BmpMetadataRequirements,
    plan: EncodePlan,
    failed: bool,
    declared: (u32, u32, PixelFormat),
    data: Vec<u8>,
    rows_pushed: u32,
}

impl BmpRowEncoder {
    fn effective_limits(&self) -> Option<Limits> {
        self.limits
            .as_ref()
            .map(convert_limits)
            .or_else(|| self.config.limits.clone())
    }
}

impl zencodec::encode::RowEncoder for BmpRowEncoder {
    type Error = At<zencodec::CodecError>;

    fn reject(op: zencodec::UnsupportedOperation) -> At<zencodec::CodecError> {
        BitmapError::from(op).into()
    }

    fn plan(&self) -> &EncodePlan {
        &self.plan
    }

    fn push_rows(&mut self, rows: PixelView<'_>) -> Result<(), Self::Error> {
        super::check_row_encoder(self.failed)?;
        let result = (|| {
            self.pulse
                .check()
                .map_err(|r| At::<zencodec::CodecError>::from(BitmapError::from(r)))?;
            let (decl_w, decl_h, ref decl_fmt) = self.declared;
            if rows.width() != decl_w || rows.format() != decl_fmt {
                return Err(BitmapError::InvalidData(
                    "push_rows: rows differ from declaration".into(),
                )
                .into());
            }
            let height = self.rows_pushed.checked_add(rows.height()).ok_or_else(|| {
                At::<zencodec::CodecError>::from(BitmapError::InvalidData("too many rows".into()))
            })?;
            if height > decl_h {
                return Err(
                    BitmapError::InvalidData("push_rows: more rows than declared".into()).into(),
                );
            }
            if let Some(limits) = self.effective_limits() {
                limits
                    .check(decl_w, height)
                    .map_err(zencodec::CodecError::of)?;
            }
            super::validate_encode_opacity(&rows, &self.pulse)?;
            let row_bytes = decl_w as usize * decl_fmt.layout().bytes_per_pixel();
            if self.data.is_empty() {
                // The declaration checked this product and admitted its budget.
                // Reserve once, without geometric growth or per-strip reallocations.
                self.data
                    .try_reserve_exact(row_bytes * decl_h as usize)
                    .map_err(|_| {
                        At::<zencodec::CodecError>::from(BitmapError::OutOfMemory(
                            "BMP rows".into(),
                        ))
                    })?;
            }
            for y in 0..rows.height() {
                self.data.extend_from_slice(&rows.row(y)[..row_bytes]);
            }
            self.rows_pushed = height;
            Ok(())
        })();
        self.failed = result.is_err();
        result
    }

    fn finish_output(self) -> Result<OutputFinish<EncodeOutput>, Self::Error> {
        super::check_row_encoder(self.failed)?;
        let (decl_w, decl_h, decl_fmt) = self.declared;
        if self.rows_pushed != decl_h {
            return Err(BitmapError::InvalidData("finish: fewer rows than declared".into()).into());
        }
        let stride = decl_w as usize * decl_fmt.layout().bytes_per_pixel();
        let pixels =
            PixelView::new(&self.data, decl_w, decl_h, stride, &decl_fmt).map_err(|e| {
                At::<zencodec::CodecError>::from(BitmapError::InvalidData(e.to_string()))
            })?;
        let mut config = self.config;
        let (rem_limits, rem_cfg_limits) =
            super::deduct_encode_memory(self.limits, config.limits.take(), self.data.capacity())?;
        config.limits = rem_cfg_limits;
        let enc = BmpEncoder {
            config,
            limits: rem_limits,
            pulse: self.pulse,
            policy: self.policy,
            metadata: self.metadata,
        };
        Ok(OutputFinish::forward(enc.encode_slice(pixels)?))
    }
}

#[derive(Default)]
struct BmpMetadataRequirements {
    icc: Option<Arc<[u8]>>,
    srgb: bool,
}

fn metadata_retention_error() -> At<zencodec::CodecError> {
    BitmapError::from(zencodec::UnsupportedOperation::MetadataRetention).into()
}

fn check_profiled_encode_memory(
    width: u32,
    height: u32,
    bpp: usize,
    profile: EmbeddedProfile<'_>,
    retained_bytes: usize,
    limits: Option<&Limits>,
) -> Result<(), At<zencodec::CodecError>> {
    let size = (width as usize)
        .checked_mul(bpp)
        .and_then(|row| row.checked_add(3))
        .and_then(|row| (row & !3).checked_mul(height as usize))
        .and_then(|raster| raster.checked_add(crate::bmp::encode::V5_PIXEL_OFFSET as usize))
        .and_then(|raster| raster.checked_add(profile.bytes.len()))
        .and_then(|file| file.checked_add(retained_bytes))
        .ok_or(BitmapError::DimensionsTooLarge { width, height })?;
    crate::limits::check_output_size(size, limits).map_err(zencodec::CodecError::of)?;
    Ok(())
}

fn validate_bmp_format<'a>(
    format: &'a PixelFormat,
    policy: Option<zencodec::encode::EncodePolicy>,
    metadata: &BmpMetadataRequirements,
) -> Result<Option<EmbeddedProfile<'a>>, At<zencodec::CodecError>> {
    let reject = || super::unsupported_encode_format(format, BMP_ENCODE_FORMATS);
    let zenpixels::ColorSpace::Icc {
        profile, intent, ..
    } = format.color()
    else {
        // The descriptor assigns the profile to the samples. A sidecar alone cannot do that.
        if metadata.icc.is_some() {
            return Err(metadata_retention_error());
        }
        super::validate_encode_format(format, BMP_ENCODE_FORMATS)?;
        return Ok(None);
    };
    // BMP has one color signal. With an ICC profile, it cannot also signal CICP sRGB.
    if metadata.srgb
        || metadata
            .icc
            .as_deref()
            .is_some_and(|required| profile.as_ref() != required)
    {
        return Err(metadata_retention_error());
    }
    if bmp_layout(format).is_none()
        || !format.packing().is_full()
        || format.alpha() == zenpixels::AlphaMode::Premultiplied
    {
        return Err(reject());
    }
    let profile_bytes = EmbeddedProfile::new(profile, *intent).ok_or_else(reject)?;
    if let Some(policy) = policy {
        let source = zencodec::SourceColor::default()
            .with_channel_count(3)
            .with_icc_profile(profile.clone());
        let emission = zencodec::color::resolve_color_emit(
            &source,
            format.color(),
            &BMP_ENCODE_CAPS,
            policy.resolve_color(zencodec::ColorEmitPolicy::Balanced),
        )
        .map_err(|_| reject())?;
        if emission.icc != zencodec::color::IccDisposition::KeepSource {
            return Err(reject());
        }
    }
    Ok(Some(profile_bytes))
}

/// The BMP layout that stores `desc` directly, and whether it has alpha.
fn bmp_layout(desc: &PixelFormat) -> Option<(crate::PixelLayout, bool)> {
    match (desc.layout().sample(), desc.layout().order()) {
        (SampleType::U8, ChannelOrder::Rgb) => Some((crate::PixelLayout::Rgb8, false)),
        (SampleType::U8, ChannelOrder::Bgr) => Some((crate::PixelLayout::Bgr8, false)),
        (SampleType::U8, ChannelOrder::Rgba) => Some((crate::PixelLayout::Rgba8, true)),
        (SampleType::U8, ChannelOrder::Bgra) => Some((crate::PixelLayout::Bgra8, true)),
        _ => None,
    }
}

// ── BmpDecoderConfig ─────────────────────────────────────────────

impl zencodec::decode::DecoderConfig for BmpDecoderConfig {
    type Error = At<zencodec::CodecError>;
    type Job<'a> = BmpDecodeJob;

    fn formats() -> &'static [ImageFormat] {
        &[ImageFormat::Bmp]
    }

    fn supported_pixel_formats() -> &'static [PixelFormat] {
        BMP_DECODE_FORMATS
    }

    fn capabilities() -> &'static DecodeCapabilities {
        &BMP_DECODE_CAPS
    }

    fn estimate_decode_resources(
        &self,
        image: &zencodec::estimate::ImageCharacteristics,
        compute: &zencodec::estimate::ComputeEnvironment,
    ) -> zencodec::estimate::ResourceEstimate {
        super::bitmap_decode_resources(image, compute, 8, 0)
    }

    fn job<'a>(self) -> Self::Job<'a> {
        BmpDecodeJob {
            config: self,
            limits: None,
            pulse: zencodec::SharedPulse::default(),
            max_input_bytes: None,
            alloc_pref: AllocPref::CodecDefault,
            policy: None,
        }
    }
}

// ── BmpDecodeJob ─────────────────────────────────────────────────

/// Per-operation BMP decode job.
pub struct BmpDecodeJob {
    config: BmpDecoderConfig,
    limits: Option<Limits>,
    pulse: zencodec::SharedPulse,
    max_input_bytes: Option<u64>,
    alloc_pref: AllocPref,
    policy: Option<DecodePolicy>,
}

impl BmpDecodeJob {
    fn effective_permissiveness(&self) -> crate::bmp::BmpPermissiveness {
        self.policy
            .as_ref()
            .map(|p| policy_to_bmp_permissiveness(Some(p)))
            .unwrap_or(self.config.permissiveness)
    }

    fn into_strip_decoder(
        self,
        preferred: &[PixelFormat],
    ) -> super::strips::StripDecoder<BmpStrips> {
        let limits = self.limits.clone().or_else(|| self.config.limits.clone());
        let permissiveness = self.effective_permissiveness();
        let (pulse, max_input_bytes, alloc_pref) =
            (self.pulse.clone(), self.max_input_bytes, self.alloc_pref);
        super::strips::StripDecoder::new(
            BmpStrips {
                limits: limits.clone(),
                permissiveness,
                alloc_pref,
                plan: None,
                job: Some(self),
            },
            pulse,
            max_input_bytes,
            preferred,
            limits,
        )
    }
}

impl<'a> zencodec::decode::DecodeJob<'a> for BmpDecodeJob {
    type Error = At<zencodec::CodecError>;
    type Dec = BmpDecoder<'a>;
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

    fn try_set_policy(
        &mut self,
        policy: DecodePolicy,
    ) -> Result<(), zencodec::UnsupportedOperation> {
        if policy == DecodePolicy::none() {
            self.policy = None;
            return Ok(());
        }
        let mut admitted = DecodePolicy::none();
        admitted.strict = policy.strict;
        if policy.allow_truncated == Some(true) {
            admitted.allow_truncated = Some(true);
        }
        if admitted != policy {
            return Err(zencodec::UnsupportedOperation::DecodePolicy);
        }
        if policy.strict == Some(true) && policy.allow_truncated == Some(true) {
            return Err(zencodec::UnsupportedOperation::DecodePolicy);
        }
        self.policy = Some(policy);
        Ok(())
    }

    fn probe(&self, data: &[u8]) -> Result<ImageInfo, Self::Error> {
        self.check_input_bytes(data)?;
        #[cfg(any(feature = "dib-png", feature = "dib-jpeg"))]
        if let Some(embedded) = crate::dib::probe_embedded_bmp(
            data,
            self.limits.as_ref().or(self.config.limits.as_ref()),
            &self.pulse,
        )
        .map_err(zencodec::CodecError::of)?
        {
            return Ok(embedded_bmp_to_image_info(&embedded));
        }
        let header = self.inspect_header(data)?;
        let format = header.color.format(data, header.layout, header.has_alpha);
        Ok(bmp_header_to_image_info(&header, &format))
    }

    fn output_info(&self, data: &[u8]) -> Result<OutputInfo, Self::Error> {
        self.check_input_bytes(data)?;
        #[cfg(any(feature = "dib-png", feature = "dib-jpeg"))]
        if let Some(embedded) = crate::dib::probe_embedded_bmp(
            data,
            self.limits.as_ref().or(self.config.limits.as_ref()),
            &self.pulse,
        )
        .map_err(zencodec::CodecError::of)?
        {
            return Ok(OutputInfo::full_decode(
                embedded.width,
                embedded.height,
                embedded.pixel_format,
            )
            .with_alpha(embedded.has_alpha));
        }
        let header = self.inspect_header(data)?;
        let has_alpha = header.has_alpha;
        let native_format = header.color.format(data, header.layout, has_alpha);
        Ok(
            OutputInfo::full_decode(header.width, header.height, native_format)
                .with_alpha(has_alpha),
        )
    }

    #[cfg(feature = "inventory")]
    fn inventory(&self, data: &[u8]) -> Result<zencodec::inventory::Inventory, Self::Error> {
        let limits = self.limits.as_ref().or(self.config.limits.as_ref());
        let output = || {
            #[cfg(any(feature = "dib-png", feature = "dib-jpeg"))]
            if let Ok(Some(emb)) = crate::dib::probe_embedded_bmp(data, None, &enough::Unstoppable)
            {
                return Some((
                    emb.width,
                    emb.height,
                    Some(emb.pixel_format.layout().bytes_per_pixel()),
                ));
            }
            crate::bmp::decode::parse_bmp_header(data, u64::MAX)
                .ok()
                .map(|h| (h.width, h.height, Some(h.layout.bytes_per_pixel())))
        };
        let perm = self.effective_permissiveness();
        super::job_inventory(
            data,
            &self.pulse,
            self.max_input_bytes,
            limits,
            output,
            |d, control| crate::inventory::bmp::walk(d, perm, control, limits),
        )
    }

    fn decoder(
        self,
        data: Cow<'a, [u8]>,
        preferred: &[PixelFormat],
    ) -> Result<BmpDecoder<'a>, Self::Error> {
        if let Some(max) = self.max_input_bytes
            && data.len() as u64 > max
        {
            return Err(BitmapError::LimitExceeded(alloc::format!(
                "input size {} exceeds limit {max}",
                data.len()
            ))
            .into());
        }
        let permissiveness = self.effective_permissiveness();
        Ok(BmpDecoder {
            config: self.config,
            limits: self.limits,
            data,
            pulse: self.pulse,
            permissiveness,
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

// ── Incremental BMP strip decoder ────────────────────────────────

impl BmpDecodeJob {
    fn check_input_bytes(&self, data: &[u8]) -> Result<(), At<zencodec::CodecError>> {
        self.pulse.check().map_err(BitmapError::from)?;
        if let Some(max) = self.max_input_bytes
            && data.len() as u64 > max
        {
            return Err(BitmapError::LimitExceeded(alloc::format!(
                "input size {} exceeds limit {max}",
                data.len()
            ))
            .into());
        }
        Ok(())
    }

    fn inspect_header(
        &self,
        data: &[u8],
    ) -> Result<crate::bmp::decode::BmpHeader, At<zencodec::CodecError>> {
        self.check_input_bytes(data)?;
        let header = crate::bmp::decode::parse_bmp_header_with_stop(data, u64::MAX, &self.pulse)
            .map_err(zencodec::CodecError::of)?;
        // Probing does not allocate pixels. Apply the memory limit to the profile
        // it may copy while keeping geometry available for preflight.
        let profile_bytes = header
            .color
            .profile(data, header.layout)
            .map_or(0, <[u8]>::len);
        crate::limits::check_output_size(
            profile_bytes,
            self.limits.as_ref().or(self.config.limits.as_ref()),
        )
        .map_err(zencodec::CodecError::of)?;
        Ok(header)
    }
}

/// BMP on the strip decoder: uncompressed top-down and bottom-up BMPs (1, 2, 4,
/// 8, 16, 24, 32bpp, palette, grayscale, bitfields, Rgba16) stream directly
/// into the sink buffer with zero per-strip allocations; RLE4/RLE8, Permissive,
/// and truncated zero-padding files fall back honestly to whole-file decode.
struct BmpStrips {
    limits: Option<Limits>,
    permissiveness: crate::bmp::BmpPermissiveness,
    alloc_pref: AllocPref,
    plan: Option<crate::bmp::decode::BmpStripPlan>,
    job: Option<BmpDecodeJob>,
}

impl super::strips::StripFormat for BmpStrips {
    fn geometry(
        &mut self,
        prefix: &[u8],
        at_end: bool,
        total_len: Option<u64>,
        stop: &dyn Stop,
    ) -> crate::Result<Option<super::strips::Geometry>> {
        use super::strips::{Body, Geometry};
        #[cfg(any(feature = "dib-png", feature = "dib-jpeg"))]
        if let Some(res) = crate::dib::inspect_embedded_bmp_prefix(prefix) {
            let (width, height, _) = match res {
                Ok(info) => info,
                Err(e) if !at_end && matches!(e.error(), BitmapError::UnexpectedEof) => {
                    return Ok(None);
                }
                Err(e) => return Err(e),
            };
            crate::limits::check_dimensions(width, height, self.limits.as_ref())?;
            if at_end
                && let Some(embedded) =
                    crate::dib::probe_embedded_bmp(prefix, self.limits.as_ref(), stop)?
            {
                let info = embedded_bmp_to_image_info(&embedded);
                return Ok(Some(Geometry {
                    width: embedded.width,
                    height: embedded.height,
                    format: embedded.pixel_format,
                    info,
                    body: Body::Whole,
                }));
            }
            return Ok(Some(Geometry {
                width,
                height,
                format: PixelFormat::RGBA8_SRGB,
                info: ImageInfo::new(width, height, ImageFormat::Bmp),
                body: Body::Whole,
            }));
        }
        let plan = match crate::bmp::decode::parse_header_for_strips(
            prefix,
            at_end,
            total_len,
            self.permissiveness,
            self.limits.as_ref(),
            self.alloc_pref,
            stop,
        ) {
            Ok(Some(p)) => p,
            Ok(None) => return Ok(None),
            Err(e) if !at_end && matches!(e.error(), BitmapError::UnexpectedEof) => {
                return Ok(None);
            }
            Err(_) if self.permissiveness == crate::bmp::BmpPermissiveness::Permissive => {
                // Permissive mode: defer to one-shot decoder on malformed/short headers.
                return Ok(Some(Geometry {
                    width: 0,
                    height: 0,
                    format: PixelFormat::RGBA8_SRGB,
                    info: ImageInfo::new(0, 0, ImageFormat::Bmp),
                    body: Body::Whole,
                }));
            }
            Err(e) => return Err(e),
        };

        let profile_bytes = match plan.header.color.profile(prefix, plan.header.layout) {
            Some(profile) => profile.len(),
            None => match plan.header.color {
                crate::bmp::color::BmpColor::Embedded { start, len, .. }
                    if !at_end && prefix.len() < start.saturating_add(len) =>
                {
                    len
                }
                _ => 0,
            },
        };
        crate::bmp::check_limits(self.limits.as_ref(), &plan.header, profile_bytes)?;
        let format = plan
            .header
            .color
            .format(prefix, plan.header.layout, plan.header.has_alpha);
        let info = bmp_header_to_image_info(&plan.header, &format);
        let width = plan.header.width;
        let height = plan.header.height;
        // The embedded profile can follow the pixel array. Delay sink admission
        // until the profile is available so the first row has the final descriptor.
        let waiting_for_profile = !at_end
            && matches!(
                plan.header.color,
                crate::bmp::color::BmpColor::Embedded { .. }
            )
            && !matches!(format.color(), zenpixels::ColorSpace::Icc { .. });
        let can_stream = plan.can_stream_rows && !waiting_for_profile;
        let body = if can_stream {
            Body::Rows {
                data_offset: plan.data_offset as u64,
                row_bytes: plan.in_stride,
                bottom_up: plan.bottom_up,
                borrowed_passthrough: false,
            }
        } else {
            Body::Whole
        };
        if can_stream {
            self.plan = Some(plan);
        }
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
        let plan = self.plan.as_mut().expect("geometry first");
        plan.decode_strip_into(src, n, dst, stop)?;
        Ok(src.len())
    }

    fn decode_whole(
        &mut self,
        file: &[u8],
        stop: &dyn Stop,
    ) -> Result<DecodeOutput, At<zencodec::CodecError>> {
        use zencodec::decode::DecodeJob as _;
        let job = self.job.take().ok_or_else(|| {
            At::<zencodec::CodecError>::from(BitmapError::InvalidData("decoded twice".into()))
        })?;
        job.decoder(Cow::Borrowed(file), &[])?
            .decode_with_stop(stop)
    }
}

// ── BmpDecoder ───────────────────────────────────────────────────

/// Single-image BMP decoder.
pub struct BmpDecoder<'a> {
    config: BmpDecoderConfig,
    limits: Option<Limits>,
    data: Cow<'a, [u8]>,
    pulse: zencodec::SharedPulse,
    permissiveness: crate::bmp::BmpPermissiveness,
    alloc_pref: AllocPref,
    preferred: Vec<PixelFormat>,
}

impl BmpDecoder<'_> {
    fn effective_limits(&self) -> Option<&Limits> {
        self.limits.as_ref().or(self.config.limits.as_ref())
    }

    fn decode_with_stop(&self, stop: &dyn Stop) -> Result<DecodeOutput, At<zencodec::CodecError>> {
        let limits = self.effective_limits();
        #[cfg(any(feature = "dib-png", feature = "dib-jpeg"))]
        if let Some(pixels) = crate::dib::decode_embedded_bmp(&self.data, limits, stop)
            .map_err(zencodec::CodecError::of)?
        {
            let probe = crate::dib::probe_embedded_bmp(&self.data, limits, stop)
                .map_err(zencodec::CodecError::of)?
                .expect("decoded embedded BMP must probe");
            let info = embedded_bmp_to_image_info(&probe);
            let mut output = DecodeOutput::new(pixels, info);
            if probe.is_png {
                output = output.with_source_encoding_details(BitmapSourceEncoding);
            }
            return super::negotiate_bitmap_output(output, &self.preferred, limits, stop);
        }
        let (decoded, header) = crate::bmp::decode_with_header_and_alloc_pref(
            &self.data,
            limits,
            self.permissiveness,
            self.alloc_pref,
            stop,
        )
        .map_err(zencodec::CodecError::of)?;
        let descriptor = decoded.pixel_format();
        let info = bmp_header_to_image_info(&header, &descriptor);
        let output = decode_output_with_info_and_descriptor(decoded, info, descriptor)
            .map_err(zencodec::CodecError::of)?;
        super::negotiate_bitmap_output(output, &self.preferred, limits, stop)
    }
}

#[cfg(any(feature = "dib-png", feature = "dib-jpeg"))]
fn embedded_bmp_to_image_info(probe: &crate::dib::EmbeddedBmpProbe) -> ImageInfo {
    let channel_count = probe.pixel_format.layout().channels() as u8;
    let mut info = ImageInfo::new(probe.width, probe.height, ImageFormat::Bmp)
        .with_alpha(probe.has_alpha)
        .with_bit_depth(probe.bit_depth)
        .with_channel_count(channel_count);
    if probe.is_png {
        info = info.with_source_encoding_details(BitmapSourceEncoding);
    }
    info = super::apply_color_space_to_image_info(info, probe.pixel_format.color());
    if probe.x_pels_per_meter > 0 || probe.y_pels_per_meter > 0 {
        info = info.with_resolution(zencodec::Resolution {
            x: probe.x_pels_per_meter as f64,
            y: probe.y_pels_per_meter as f64,
            unit: zencodec::ResolutionUnit::Meter,
        });
    }
    info
}

fn bmp_header_to_image_info(
    header: &crate::bmp::decode::BmpHeader,
    format: &PixelFormat,
) -> ImageInfo {
    let has_alpha = header.has_alpha;
    let channel_count: u8 = match header.layout {
        crate::PixelLayout::Gray8 => 1,
        crate::PixelLayout::Rgb8 => 3,
        crate::PixelLayout::Rgba8 | crate::PixelLayout::Bgra8 | crate::PixelLayout::Rgba16
            if has_alpha =>
        {
            4
        }
        _ => 3,
    };
    let mut info = ImageInfo::new(header.width, header.height, ImageFormat::Bmp)
        .with_alpha(has_alpha)
        .with_bit_depth(header.bit_depth)
        .with_channel_count(channel_count)
        .with_source_encoding_details(BitmapSourceEncoding);
    info = super::apply_color_space_to_image_info(info, format.color());
    if header.x_pels_per_meter > 0 || header.y_pels_per_meter > 0 {
        info = info.with_resolution(zencodec::Resolution {
            x: header.x_pels_per_meter as f64,
            y: header.y_pels_per_meter as f64,
            unit: zencodec::ResolutionUnit::Meter,
        });
    }
    info
}

impl zencodec::decode::Decode for BmpDecoder<'_> {
    type Error = At<zencodec::CodecError>;

    fn decode(self) -> Result<DecodeOutput, Self::Error> {
        self.decode_with_stop(&self.pulse)
    }
}

/// Map [`DecodePolicy`] to [`BmpPermissiveness`].
fn policy_to_bmp_permissiveness(policy: Option<&DecodePolicy>) -> crate::bmp::BmpPermissiveness {
    use crate::bmp::BmpPermissiveness;
    let Some(p) = policy else {
        return BmpPermissiveness::Standard;
    };
    if p.resolve_strict(false) {
        BmpPermissiveness::Strict
    } else if p.resolve_truncated(false) {
        BmpPermissiveness::Permissive
    } else {
        BmpPermissiveness::Standard
    }
}

#[cfg(test)]
mod row_memory_tests {
    use super::*;
    use zencodec::encode::{EncodeJob, EncoderConfig, RowEncoder};

    #[test]
    fn bmp_row_storage_remains_stable_across_single_row_pushes() {
        let format = PixelFormat::RGB8_SRGB;
        let declaration = EncodeDeclaration::new(1, 64, format.clone());
        // 1x64 RGB8 retains 192 bytes of input rows and allocates a 310-byte
        // BMP file at finish (54-byte header + 64 * 4-byte padded rows) = 502 bytes peak.
        assert!(
            BmpEncoderConfig::new()
                .job()
                .with_limits(ResourceLimits::none().with_max_memory(501))
                .row_encoder(&declaration)
                .is_err()
        );
        let mut encoder = BmpEncoderConfig::new()
            .job()
            .with_limits(ResourceLimits::none().with_max_memory(502))
            .row_encoder(&declaration)
            .unwrap();
        assert_eq!(encoder.data.capacity(), 0);
        let row = [11, 37, 91];
        encoder
            .push_rows(PixelView::new(&row, 1, 1, 3, &format).unwrap())
            .unwrap();
        let pointer = encoder.data.as_ptr();
        let capacity = encoder.data.capacity();
        assert_eq!(capacity, 192);
        for _ in 1..64 {
            encoder
                .push_rows(PixelView::new(&row, 1, 1, 3, &format).unwrap())
                .unwrap();
            assert_eq!(encoder.data.capacity(), capacity);
            assert_eq!(encoder.data.as_ptr(), pointer);
        }
        assert_eq!(encoder.data.len(), 192);
    }
}
