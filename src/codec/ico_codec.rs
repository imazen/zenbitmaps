use super::*;
use alloc::sync::Arc;
use whereat::At;
use zencodec::collection::{
    Cause, Collection, CollectionError, CollectionFactory, CollectionOpenContext,
    CollectionOpenError, Composition, ErasedCollection, ImageDescription, ImageId, ImageRequest,
    Origin, RegionRequest, SelectionError,
};
use zencodec::decode::DecodePolicy;
use zencodec::encode::{EncodeDeclaration, EncodePlan, Fidelity, InputRetention, OutputTiming};
use zencodec::image::{ImageGeometry, ImageInterpretation, ImageOutput};
use zencodec::output_patch::OutputFinish;
use zencodec::source::DynReadAt;
use zenpixels::Orientation;

use crate::ico::{IcoEntryFormat, IcoEntryProbe};

pub use crate::ico::{IcoDecoderConfig, IcoEncoderConfig};

// ══════════════════════════════════════════════════════════════════════
// ICO capabilities and descriptors
// ══════════════════════════════════════════════════════════════════════

static ICO_ENCODE_CAPS: EncodeCapabilities = EncodeCapabilities::new()
    .with_icc(true)
    .with_lossless(true)
    .with_push_rows(true)
    .with_native_alpha(true)
    .with_stop(true)
    .with_enforces_max_pixels(true);

static ICO_DECODE_CAPS: DecodeCapabilities = DecodeCapabilities::new()
    .with_cheap_probe(true)
    .with_icc(true)
    .with_multi_image(true)
    .with_incremental(true)
    .with_native_gray(true)
    .with_native_alpha(true)
    .with_native_16bit(true)
    .with_stop(true)
    .with_enforces_max_pixels(true)
    .with_enforces_max_memory(true)
    .with_enforces_max_input_bytes(true)
    .with_inventory(cfg!(feature = "inventory"));

static ICO_ENCODE_FORMATS: &[PixelFormat] = &[PixelFormat::RGBA8_SRGB];

static ICO_DECODE_FORMATS: &[PixelFormat] = &[
    PixelFormat::RGBA8_SRGB,
    PixelFormat::RGB8_SRGB,
    PixelFormat::GRAY8_SRGB,
    PixelFormat::GRAYA8_SRGB,
    PixelFormat::RGBA16_SRGB,
    PixelFormat::RGB16_SRGB,
    PixelFormat::GRAY16_SRGB,
    crate::PixelLayout::GRAYA16_SRGB,
];

// ══════════════════════════════════════════════════════════════════════
// ICO encoder
// ══════════════════════════════════════════════════════════════════════

impl zencodec::encode::EncoderConfig for IcoEncoderConfig {
    type Error = At<zencodec::CodecError>;
    type Job = IcoEncodeJob;

    fn format() -> ImageFormat {
        ImageFormat::Ico
    }

    fn supported_pixel_formats() -> &'static [PixelFormat] {
        ICO_ENCODE_FORMATS
    }

    fn capabilities() -> &'static EncodeCapabilities {
        &ICO_ENCODE_CAPS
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
        static PNG: [DecodeComplexityOption; 1] =
            [
                DecodeComplexityOption::new(DecodeComplexity::Fastest, "PNG ICO")
                    .with_aliases(DecodeComplexitySet::ALL)
                    .with_decode_cost(0.5),
            ];
        static BMP: [DecodeComplexityOption; 1] =
            [
                DecodeComplexityOption::new(DecodeComplexity::Fastest, "Classic DIB ICO")
                    .with_aliases(DecodeComplexitySet::ALL)
                    .with_decode_cost(0.2),
            ];
        Cow::Borrowed(match self.entry_format {
            IcoEntryFormat::Png => &PNG,
            IcoEntryFormat::Bitmap => &BMP,
        })
    }

    fn try_resolve_operating_point(
        &self,
        _image: &zencodec::estimate::ImageCharacteristics,
    ) -> Result<zencodec::encode::OperatingPoint, zencodec::encode::EncodeParamsError> {
        let (fingerprint, decode_cost, size_ratio) = match self.entry_format {
            IcoEntryFormat::Png => (*b"ico:png ", 0.5, 0.5),
            IcoEntryFormat::Bitmap => (*b"ico:dib ", 0.2, 1.1),
        };
        let mut point =
            zencodec::encode::OperatingPoint::new(zencodec::encode::DecodeComplexity::Fastest)
                .with_resolved_fingerprint(u64::from_be_bytes(fingerprint))
                .with_decode_cost(decode_cost)
                .with_relative_file_size(size_ratio)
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
        let ratio = match self.entry_format {
            IcoEntryFormat::Png => 0.6,
            IcoEntryFormat::Bitmap => 1.1,
        };
        trivial_encode_resources(image, compute, ratio)
    }

    fn job(self) -> IcoEncodeJob {
        IcoEncodeJob {
            config: self,
            limits: None,
            pulse: zencodec::SharedPulse::default(),
            policy: None,
            metadata: IcoMetadataRequirements::default(),
        }
    }
}

#[derive(Default)]
struct IcoMetadataRequirements {
    icc: Option<Arc<[u8]>>,
    srgb: bool,
}

fn ico_metadata_retention_error() -> At<zencodec::CodecError> {
    BitmapError::from(zencodec::UnsupportedOperation::MetadataRetention).into()
}

fn validate_ico_format(
    config: &IcoEncoderConfig,
    format: &PixelFormat,
    policy: Option<zencodec::encode::EncodePolicy>,
    metadata: &IcoMetadataRequirements,
) -> Result<(), At<zencodec::CodecError>> {
    use zenpixels::{AlphaMode, ColorSpace, SampleLayout};

    let reject = || super::unsupported_encode_format(format, ICO_ENCODE_FORMATS);
    if !matches!(format.alpha(), AlphaMode::Straight | AlphaMode::Opaque) {
        return Err(reject());
    }
    match config.entry_format {
        IcoEntryFormat::Png => {
            if format.layout() != SampleLayout::RGBA8 {
                return Err(reject());
            }
            match format.color() {
                ColorSpace::Icc { profile, .. } => {
                    if metadata.srgb
                        || metadata
                            .icc
                            .as_deref()
                            .is_some_and(|req| profile.as_ref() != req)
                    {
                        return Err(ico_metadata_retention_error());
                    }
                    if crate::bmp::color::validated_profile(profile, b"RGB ").is_none() {
                        return Err(reject());
                    }
                }
                _ => {
                    if metadata.icc.is_some() {
                        return Err(ico_metadata_retention_error());
                    }
                    let is_srgb =
                        format.color().clone().with_alpha(AlphaMode::None) == ColorSpace::SRGB;
                    if metadata.srgb && !is_srgb {
                        return Err(ico_metadata_retention_error());
                    }
                    if !is_srgb {
                        // PNG entries support sRGB and ICC; under checked policy reject unknown spaces.
                        if policy.is_some() {
                            super::validate_carrier_free_encode_color(
                                format,
                                policy,
                                &ICO_ENCODE_CAPS,
                            )?;
                        }
                    }
                }
            }
        }
        IcoEntryFormat::Bitmap => {
            if !matches!(format.layout(), SampleLayout::RGBA8 | SampleLayout::BGRA8) {
                return Err(reject());
            }
            match format.color() {
                ColorSpace::Icc {
                    profile, intent, ..
                } => {
                    if metadata.srgb
                        || metadata
                            .icc
                            .as_deref()
                            .is_some_and(|req| profile.as_ref() != req)
                    {
                        return Err(ico_metadata_retention_error());
                    }
                    if crate::bmp::color::EmbeddedProfile::new(profile, *intent).is_none() {
                        return Err(reject());
                    }
                }
                color if color.clone().with_alpha(AlphaMode::None) == ColorSpace::SRGB => {
                    if metadata.icc.is_some() {
                        return Err(ico_metadata_retention_error());
                    }
                }
                _ => return Err(reject()),
            }
        }
    }
    Ok(())
}

// ── IcoEncodeJob ─────────────────────────────────────────────────────

/// Per-operation ICO encode job.
pub struct IcoEncodeJob {
    config: IcoEncoderConfig,
    limits: Option<ResourceLimits>,
    pulse: zencodec::SharedPulse,
    policy: Option<zencodec::encode::EncodePolicy>,
    metadata: IcoMetadataRequirements,
}

impl IcoEncodeJob {
    fn effective_limits(&self) -> Option<Limits> {
        self.limits
            .as_ref()
            .map(convert_limits)
            .or_else(|| self.config.limits.clone())
    }

    fn build_plan(&self, decl: &EncodeDeclaration) -> Result<EncodePlan, At<zencodec::CodecError>> {
        let limits = self.effective_limits();
        super::validate_encode_declaration(decl, limits.as_ref(), &self.pulse)?;
        if !(1..=256).contains(&decl.width) || !(1..=256).contains(&decl.height) {
            return Err(BitmapError::DimensionsTooLarge {
                width: decl.width,
                height: decl.height,
            }
            .into());
        }
        validate_ico_format(
            &self.config,
            &decl.pixel_format,
            self.policy,
            &self.metadata,
        )?;
        let frame_bytes = (decl.width as usize)
            .checked_mul(decl.pixel_format.layout().bytes_per_pixel())
            .and_then(|row| row.checked_mul(decl.height as usize))
            .ok_or_else(|| {
                At::<zencodec::CodecError>::from(BitmapError::InvalidData(
                    "ICO frame size overflows usize".into(),
                ))
            })?;
        let profile_len = match decl.pixel_format.color() {
            zenpixels::ColorSpace::Icc { profile, .. } => profile.len(),
            _ => 0,
        };
        let min_out = crate::ico::estimate_single_ico_min_bytes(
            decl.width,
            decl.height,
            self.config.entry_format,
            profile_len,
        );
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

impl zencodec::encode::EncodeJob for IcoEncodeJob {
    type Error = At<zencodec::CodecError>;
    type Enc = IcoEncoder;
    type RowEnc = IcoRowEncoder;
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
            && crate::bmp::color::validated_profile(profile, b"RGB ").is_none()
        {
            return Err(alloc::boxed::Box::new(ico_metadata_retention_error()));
        }
        let srgb = policy.fields().cicp.keeps() && meta.cicp == Some(zencodec::Cicp::SRGB);
        if srgb && required_icc.is_some() {
            return Err(alloc::boxed::Box::new(ico_metadata_retention_error()));
        }
        super::admit_carrier_free_metadata_policy(meta, policy)?;
        self.metadata = IcoMetadataRequirements {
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

    fn encoder(self) -> Result<IcoEncoder, Self::Error> {
        Ok(IcoEncoder {
            config: self.config,
            limits: self.limits,
            pulse: self.pulse,
            policy: self.policy,
            metadata: self.metadata,
        })
    }

    fn row_encoder(self, declaration: &EncodeDeclaration) -> Result<IcoRowEncoder, Self::Error> {
        let plan = self.build_plan(declaration)?;
        Ok(IcoRowEncoder {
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

// ── IcoEncoder ───────────────────────────────────────────────────────

/// Single-image one-shot ICO encoder.
pub struct IcoEncoder {
    config: IcoEncoderConfig,
    limits: Option<ResourceLimits>,
    pulse: zencodec::SharedPulse,
    policy: Option<zencodec::encode::EncodePolicy>,
    metadata: IcoMetadataRequirements,
}

impl IcoEncoder {
    fn effective_limits(&self) -> Option<Limits> {
        self.limits
            .as_ref()
            .map(convert_limits)
            .or_else(|| self.config.limits.clone())
    }

    /// Encode tightly packed 8-bit sRGB straight-alpha RGBA bytes (`4 * width * height`)
    /// into a single-entry ICO file (dimensions 1..=256).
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

    fn encode_slice(
        &self,
        pixels: PixelView<'_>,
    ) -> Result<EncodeOutput, At<zencodec::CodecError>> {
        let (w, h) = (pixels.width(), pixels.height());
        if !(1..=256).contains(&w) || !(1..=256).contains(&h) {
            return Err(BitmapError::DimensionsTooLarge {
                width: w,
                height: h,
            }
            .into());
        }
        let limits = self.effective_limits();
        if let Some(lim) = &limits {
            lim.check(w, h).map_err(zencodec::CodecError::of)?;
        }
        if validate_ico_format(&self.config, pixels.format(), self.policy, &self.metadata).is_err()
            && !matches!(pixels.format().color(), zenpixels::ColorSpace::Icc { .. })
            && let Some(buf) = super::convert_for_encode_bounded(
                &pixels,
                ICO_ENCODE_FORMATS,
                limits.as_ref(),
                70,
                &self.pulse,
            )?
        {
            let held = buf.held_bytes();
            let mut sub_limits = limits.clone();
            if let Some(ref mut lim) = sub_limits
                && let Some(max) = lim.max_memory_bytes
            {
                let Some(rem) = max.checked_sub(held as u64) else {
                    return Err(BitmapError::LimitExceeded(alloc::format!(
                        "ICO encode memory {held} bytes exceeds memory limit {max}"
                    ))
                    .into());
                };
                lim.max_memory_bytes = Some(rem);
            }
            let view = buf.as_view();
            validate_ico_format(&self.config, view.format(), self.policy, &self.metadata)?;
            super::validate_encode_opacity(&view, &self.pulse)?;
            let encoded = crate::ico::encode_with_config_pulse(
                view,
                &self.config,
                sub_limits.as_ref(),
                self.pulse.clone(),
            )
            .map_err(zencodec::CodecError::of)?;
            super::check_output_total(self.limits.as_ref(), encoded.len() as u64)?;
            return Ok(EncodeOutput::new(encoded, ImageFormat::Ico));
        }
        validate_ico_format(&self.config, pixels.format(), self.policy, &self.metadata)?;
        super::validate_encode_opacity(&pixels, &self.pulse)?;
        let encoded = crate::ico::encode_with_config_pulse(
            pixels,
            &self.config,
            limits.as_ref(),
            self.pulse.clone(),
        )
        .map_err(zencodec::CodecError::of)?;
        super::check_output_total(self.limits.as_ref(), encoded.len() as u64)?;
        Ok(EncodeOutput::new(encoded, ImageFormat::Ico))
    }
}

impl zencodec::encode::Encoder for IcoEncoder {
    type Error = At<zencodec::CodecError>;

    fn reject(op: zencodec::UnsupportedOperation) -> At<zencodec::CodecError> {
        BitmapError::from(op).into()
    }

    fn encode(self, pixels: PixelView<'_>) -> Result<EncodeOutput, Self::Error> {
        crate::require_display_order(&pixels).map_err(zencodec::CodecError::of)?;
        self.encode_slice(pixels)
    }
}

// ── IcoRowEncoder ────────────────────────────────────────────────────

/// Started row-level ICO encoder (buffers up to 256×256 frame and emits at finish,
/// byte-identical to one-shot `IcoEncoder`).
pub struct IcoRowEncoder {
    config: IcoEncoderConfig,
    limits: Option<ResourceLimits>,
    pulse: zencodec::SharedPulse,
    policy: Option<zencodec::encode::EncodePolicy>,
    metadata: IcoMetadataRequirements,
    plan: EncodePlan,
    failed: bool,
    declared: (u32, u32, PixelFormat),
    data: Vec<u8>,
    rows_pushed: u32,
}

impl zencodec::encode::RowEncoder for IcoRowEncoder {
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
            self.pulse.check().map_err(BitmapError::from)?;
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
            super::validate_encode_opacity(&rows, &self.pulse)?;
            let row_bytes = decl_w as usize * decl_fmt.layout().bytes_per_pixel();
            if self.data.is_empty() {
                self.data
                    .try_reserve_exact(row_bytes * decl_h as usize)
                    .map_err(|_| {
                        At::<zencodec::CodecError>::from(BitmapError::OutOfMemory(
                            "ICO rows".into(),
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
        let enc = IcoEncoder {
            config,
            limits: rem_limits,
            pulse: self.pulse,
            policy: self.policy,
            metadata: self.metadata,
        };
        Ok(OutputFinish::forward(enc.encode_slice(pixels)?))
    }
}

// ══════════════════════════════════════════════════════════════════════
// ICO decoder
// ══════════════════════════════════════════════════════════════════════

impl zencodec::decode::DecoderConfig for IcoDecoderConfig {
    type Error = At<zencodec::CodecError>;
    type Job<'a> = IcoDecodeJob;

    fn formats() -> &'static [ImageFormat] {
        &[ImageFormat::Ico]
    }

    fn supported_pixel_formats() -> &'static [PixelFormat] {
        ICO_DECODE_FORMATS
    }

    fn capabilities() -> &'static DecodeCapabilities {
        &ICO_DECODE_CAPS
    }

    fn estimate_decode_resources(
        &self,
        image: &zencodec::estimate::ImageCharacteristics,
        compute: &zencodec::estimate::ComputeEnvironment,
    ) -> zencodec::estimate::ResourceEstimate {
        super::trivial_decode_resources(image, compute)
    }

    fn job<'a>(self) -> Self::Job<'a> {
        IcoDecodeJob {
            config: self,
            limits: None,
            pulse: zencodec::SharedPulse::default(),
            max_input_bytes: None,
        }
    }
}

/// Per-operation ICO decode job.
pub struct IcoDecodeJob {
    config: IcoDecoderConfig,
    limits: Option<Limits>,
    pulse: zencodec::SharedPulse,
    max_input_bytes: Option<u64>,
}

fn ico_probe_to_image_info(probed: &IcoEntryProbe) -> ImageInfo {
    let channel_count = probed.pixel_format.layout().channels() as u8;
    let mut info = ImageInfo::new(probed.width, probed.height, ImageFormat::Ico)
        .with_alpha(probed.has_alpha)
        .with_bit_depth(probed.bit_depth)
        .with_channel_count(channel_count)
        .with_source_encoding_details(BitmapSourceEncoding);
    if probed.entry_count > 1 {
        info = info.with_sequence(zencodec::ImageSequence::Multi {
            image_count: Some(u32::from(probed.entry_count)),
            random_access: true,
        });
    }
    super::apply_color_space_to_image_info(info, probed.pixel_format.color())
}

impl IcoDecodeJob {
    fn effective_limits(&self) -> Option<&Limits> {
        self.limits.as_ref().or(self.config.limits.as_ref())
    }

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

    fn into_strip_decoder(
        self,
        preferred: &[PixelFormat],
    ) -> super::strips::StripDecoder<IcoStrips> {
        let limits = self.limits.clone().or_else(|| self.config.limits.clone());
        let (pulse, max_input_bytes) = (self.pulse.clone(), self.max_input_bytes);
        super::strips::StripDecoder::new(
            IcoStrips {
                limits: limits.clone(),
                job: Some(self),
            },
            pulse,
            max_input_bytes,
            preferred,
            limits,
        )
    }
}

impl<'a> zencodec::decode::DecodeJob<'a> for IcoDecodeJob {
    type Error = At<zencodec::CodecError>;
    type Dec = IcoDecoder<'a>;
    type StreamDec = zencodec::decode::Unsupported<At<zencodec::CodecError>>;
    type AnimationFrameDec = zencodec::decode::Unsupported<At<zencodec::CodecError>>;

    fn with_pulse(mut self, pulse: zencodec::SharedPulse) -> Self {
        self.pulse = pulse;
        self
    }

    fn with_limits(mut self, limits: ResourceLimits) -> Self {
        self.max_input_bytes = limits.max_input_bytes;
        self.limits = Some(convert_limits(&limits));
        self
    }

    fn probe(&self, data: &[u8]) -> Result<ImageInfo, Self::Error> {
        self.check_input_bytes(data)?;
        let probed =
            crate::ico::probe_with_config(data, &self.config, self.effective_limits(), &self.pulse)
                .map_err(zencodec::CodecError::of)?;
        Ok(ico_probe_to_image_info(&probed))
    }

    fn output_info(&self, data: &[u8]) -> Result<OutputInfo, Self::Error> {
        self.check_input_bytes(data)?;
        let probed =
            crate::ico::probe_with_config(data, &self.config, self.effective_limits(), &self.pulse)
                .map_err(zencodec::CodecError::of)?;
        Ok(
            OutputInfo::full_decode(probed.width, probed.height, probed.pixel_format)
                .with_alpha(probed.has_alpha),
        )
    }

    #[cfg(feature = "inventory")]
    fn inventory(&self, data: &[u8]) -> Result<zencodec::inventory::Inventory, Self::Error> {
        let limits = self.effective_limits();
        let selection = self.config.selection;
        let output = || {
            crate::ico::probe_with_config(data, &self.config, None, &enough::Unstoppable)
                .ok()
                .map(|p| {
                    (
                        p.width,
                        p.height,
                        Some(p.pixel_format.layout().bytes_per_pixel()),
                    )
                })
        };
        super::job_inventory(
            data,
            &self.pulse,
            self.max_input_bytes,
            limits,
            output,
            |d, control| crate::inventory::ico::walk(d, selection, control),
        )
    }

    fn decoder(
        self,
        data: Cow<'a, [u8]>,
        preferred: &[PixelFormat],
    ) -> Result<IcoDecoder<'a>, Self::Error> {
        self.check_input_bytes(&data)?;
        Ok(IcoDecoder {
            config: self.config,
            limits: self.limits,
            data,
            pulse: self.pulse,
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

struct IcoStrips {
    limits: Option<Limits>,
    job: Option<IcoDecodeJob>,
}

impl super::strips::StripFormat for IcoStrips {
    fn geometry(
        &mut self,
        prefix: &[u8],
        at_end: bool,
        _total_len: Option<u64>,
        stop: &dyn Stop,
    ) -> crate::Result<Option<super::strips::Geometry>> {
        use super::strips::{Body, Geometry};
        let Some(job) = self.job.as_ref() else {
            return Err(whereat::at!(BitmapError::InvalidData(
                "decoded twice".into()
            )));
        };
        if prefix.len() < 6 {
            return if at_end {
                Err(whereat::at!(BitmapError::UnexpectedEof))
            } else {
                Ok(None)
            };
        }
        let ico = match crate::ico::Ico::parse(prefix) {
            Ok(ico) => ico,
            Err(e) if !at_end && matches!(e.error(), BitmapError::UnexpectedEof) => {
                return Ok(None);
            }
            Err(e) => return Err(e),
        };
        let index = ico.select(job.config.selection)?;
        let (width, height) = ico.dimensions(index)?;
        crate::limits::check_dimensions(width, height, self.limits.as_ref())?;
        if at_end {
            let probed = ico.probe_entry(index, self.limits.as_ref(), stop)?;
            let info = ico_probe_to_image_info(&probed);
            return Ok(Some(Geometry {
                width: probed.width,
                height: probed.height,
                format: probed.pixel_format,
                info,
                body: Body::Whole,
            }));
        }
        Ok(Some(Geometry {
            width,
            height,
            format: PixelFormat::RGBA8_SRGB,
            info: ImageInfo::new(width, height, ImageFormat::Ico),
            body: Body::Whole,
        }))
    }

    fn decode_rows_into(
        &mut self,
        _src: &[u8],
        _n: u32,
        _dst: &mut zenpixels::PixelViewMut<'_>,
        _stop: &dyn Stop,
    ) -> crate::Result<usize> {
        Err(whereat::at!(BitmapError::InvalidData(
            "ICO uses whole-file incremental decode".into()
        )))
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

/// Single-image ICO decoder.
pub struct IcoDecoder<'a> {
    config: IcoDecoderConfig,
    limits: Option<Limits>,
    data: Cow<'a, [u8]>,
    pulse: zencodec::SharedPulse,
    preferred: Vec<PixelFormat>,
}

impl IcoDecoder<'_> {
    fn effective_limits(&self) -> Option<&Limits> {
        self.limits.as_ref().or(self.config.limits.as_ref())
    }

    fn decode_with_stop(&self, stop: &dyn Stop) -> Result<DecodeOutput, At<zencodec::CodecError>> {
        let limits = self.effective_limits();
        let ico = crate::ico::Ico::parse(&self.data).map_err(zencodec::CodecError::of)?;
        let index = ico
            .select(self.config.selection)
            .map_err(zencodec::CodecError::of)?;
        let probed = ico
            .probe_entry(index, limits, stop)
            .map_err(zencodec::CodecError::of)?;
        let pixels = ico
            .decode(index, limits, Some(stop))
            .map_err(zencodec::CodecError::of)?;
        let info = ico_probe_to_image_info(&probed);
        let output =
            DecodeOutput::new(pixels, info).with_source_encoding_details(BitmapSourceEncoding);
        super::negotiate_bitmap_output(output, &self.preferred, limits, stop)
    }
}

impl zencodec::decode::Decode for IcoDecoder<'_> {
    type Error = At<zencodec::CodecError>;

    fn decode(self) -> Result<DecodeOutput, Self::Error> {
        self.decode_with_stop(&self.pulse)
    }
}

// ══════════════════════════════════════════════════════════════════════
// Multi-image ICO collection (CollectionFactory + Collection)
// ══════════════════════════════════════════════════════════════════════

static ICO_COLLECTION_FORMATS: [ImageFormat; 1] = [ImageFormat::Ico];

/// Multi-image ICO collection factory for [`zencodec::CodecSet::with_collection`].
///
/// Opens an ICO source lazily by reading only the 6-byte header and directory
/// entries via [`DynReadAt`]. Describing an entry reads no pixel payload;
/// decoding an entry reads and decodes only that entry's byte range.
#[derive(Clone, Debug, Default)]
pub struct IcoCollectionConfig {
    limits: Option<Limits>,
}

impl IcoCollectionConfig {
    /// Create a new ICO collection factory with default limits.
    pub const fn new() -> Self {
        Self { limits: None }
    }

    /// Set fallback resource limits applied when the opening context omits them.
    pub fn with_limits(mut self, limits: Limits) -> Self {
        self.limits = Some(limits);
        self
    }

    /// Configured fallback resource limits, if any.
    pub fn limits(&self) -> Option<&Limits> {
        self.limits.as_ref()
    }
}

#[derive(Clone, Copy, Debug)]
struct IcoDirEntry {
    width: u32,
    height: u32,
    offset: u64,
    len: usize,
}

impl CollectionFactory for IcoCollectionConfig {
    fn formats(&self) -> &[ImageFormat] {
        &ICO_COLLECTION_FORMATS
    }

    fn open_with<'a>(
        &self,
        source: &'a mut dyn DynReadAt,
        context: CollectionOpenContext,
    ) -> Result<ErasedCollection<'a>, Cause> {
        if context.view != Composition::Composited {
            return Err(SelectionError::UnsupportedComposition.into());
        }
        if context.output_storage.is_some() {
            return Err(CollectionOpenError::UnsupportedOutputStorage.into());
        }
        if let Some(policy) = context
            .policy
            .filter(|policy| *policy != DecodePolicy::none())
        {
            return Err(CollectionOpenError::UnsupportedDecodePolicy {
                unsupported: policy,
            }
            .into());
        }
        let requested = context.limits.unwrap_or_default();
        let mut unsupported = requested;
        unsupported.max_input_bytes = None;
        unsupported.max_width = None;
        unsupported.max_height = None;
        unsupported.max_pixels = None;
        unsupported.max_total_pixels = None;
        unsupported.max_memory_bytes = None;
        unsupported.max_output_bytes = None;
        unsupported.prefer_fallible_allocations =
            ResourceLimits::default().prefer_fallible_allocations;
        if unsupported != ResourceLimits::default() {
            return Err(CollectionOpenError::UnsupportedLimits { unsupported }.into());
        }
        let pulse = context.pulse;
        pulse.check().map_err(|r| At::wrap(BitmapError::from(r)))?;

        let total_len = source.len()?;
        if let Some(max) = requested.max_input_bytes
            && total_len > max
        {
            return Err(At::wrap(zencodec::LimitExceeded::InputSize {
                actual: total_len,
                max,
            })
            .into());
        }
        if total_len < 6 {
            return Err(whereat::at!(BitmapError::UnexpectedEof).into());
        }
        let mut header = [0u8; 6];
        source.read_exact_at(0, &mut header)?;
        if header[..4] != [0, 0, 1, 0] {
            return Err(whereat::at!(BitmapError::UnrecognizedFormat).into());
        }
        let count = u16::from_le_bytes([header[4], header[5]]);
        if count == 0 {
            return Err(
                whereat::at!(BitmapError::InvalidHeader("empty ICO directory".into())).into(),
            );
        }
        let dir_bytes = usize::from(count) * 16;
        let dir_end = 6u64 + dir_bytes as u64;
        if total_len < dir_end {
            return Err(whereat::at!(BitmapError::UnexpectedEof).into());
        }
        let effective_limits = context
            .limits
            .as_ref()
            .map(convert_limits)
            .or_else(|| self.limits.clone());
        let entries_bytes = usize::from(count) * core::mem::size_of::<IcoDirEntry>();
        crate::limits::check_output_size(
            dir_bytes.saturating_add(entries_bytes),
            effective_limits.as_ref(),
        )?;
        let mut dir = bytemuck::allocation::try_zeroed_vec(dir_bytes)
            .map_err(|_| whereat::at!(BitmapError::OutOfMemory("ICO directory".into())))?;
        source.read_exact_at(6, &mut dir)?;

        let mut entries = Vec::new();
        entries
            .try_reserve_exact(usize::from(count))
            .map_err(|_| whereat::at!(BitmapError::OutOfMemory("ICO directory entries".into())))?;
        let mut total_pixels = 0u64;
        for chunk in dir.as_chunks::<16>().0 {
            pulse.check().map_err(|r| At::wrap(BitmapError::from(r)))?;
            let dim = |v: u8| if v == 0 { 256u32 } else { u32::from(v) };
            let width = dim(chunk[0]);
            let height = dim(chunk[1]);
            let len = u32::from_le_bytes([chunk[8], chunk[9], chunk[10], chunk[11]]) as usize;
            let offset = u64::from(u32::from_le_bytes([
                chunk[12], chunk[13], chunk[14], chunk[15],
            ]));
            total_pixels = total_pixels.saturating_add(u64::from(width) * u64::from(height));
            entries.push(IcoDirEntry {
                width,
                height,
                offset,
                len,
            });
        }
        drop(dir);
        requested
            .check_total_pixels(total_pixels)
            .map_err(At::wrap)?;

        Ok(ErasedCollection::new(IcoCollection {
            source,
            entries,
            live_mem: entries_bytes,
            dir_end,
            total_len,
            limits: effective_limits,
            pulse,
            origin: Origin::new(),
            cursor_tag: Arc::new(()),
        }))
    }
}

struct IcoCursor {
    tag: Arc<()>,
    range: core::ops::Range<usize>,
}

struct IcoCollection<'a> {
    source: &'a mut dyn DynReadAt,
    entries: Vec<IcoDirEntry>,
    live_mem: usize,
    dir_end: u64,
    total_len: u64,
    limits: Option<Limits>,
    pulse: zencodec::SharedPulse,
    origin: Origin,
    cursor_tag: Arc<()>,
}

type Selection<T> = Result<T, At<CollectionError>>;

fn located(error: impl Into<Cause>) -> At<CollectionError> {
    CollectionError::located(error.into())
}

impl IcoCollection<'_> {
    fn check(&self) -> Selection<()> {
        self.pulse
            .check()
            .map_err(|r| located(whereat::at!(BitmapError::from(r))))
    }

    fn index(&self, id: &ImageId) -> Selection<usize> {
        self.check()?;
        let key = self.origin.key(id).map_err(located)?;
        usize::try_from(key)
            .ok()
            .filter(|&i| i < self.entries.len())
            .ok_or_else(|| located(SelectionError::ForeignImage))
    }
}

impl Collection for IcoCollection<'_> {
    type Cursor = IcoCursor;

    fn view(&self) -> Composition {
        Composition::Composited
    }

    fn images(&mut self) -> Selection<Self::Cursor> {
        self.check()?;
        Ok(IcoCursor {
            tag: self.cursor_tag.clone(),
            range: 0..self.entries.len(),
        })
    }

    fn children(&mut self, image: &ImageId) -> Selection<Self::Cursor> {
        let _ = self.index(image)?;
        Err(located(SelectionError::UnsupportedChildren))
    }

    fn next(&mut self, cursor: &mut Self::Cursor) -> Selection<Option<ImageId>> {
        self.check()?;
        if !Arc::ptr_eq(&self.cursor_tag, &cursor.tag) {
            return Err(located(SelectionError::ForeignCursor));
        }
        Ok(cursor.range.next().map(|i| self.origin.image(i as u64)))
    }

    fn describe(&mut self, image: &ImageId) -> Selection<ImageDescription> {
        let idx = self.index(image)?;
        let entry = self.entries[idx];
        let description = ImageDescription::new((entry.width, entry.height))
            .with_orientation(Orientation::Identity);
        description.validate()?;
        Ok(description)
    }

    fn decode(&mut self, image: &ImageId, request: &ImageRequest) -> Selection<ImageOutput> {
        let idx = self.index(image)?;
        let entry = self.entries[idx];
        let region = request
            .region
            .resolve(entry.width, entry.height)
            .map_err(located)?;
        if !matches!(request.region, RegionRequest::Full) {
            return Err(located(SelectionError::UnsupportedRegion));
        }
        let end = entry.offset.checked_add(entry.len as u64).ok_or_else(|| {
            located(whereat::at!(BitmapError::InvalidHeader(
                "ICO entry range overflow".into()
            )))
        })?;
        if entry.offset < self.dir_end || entry.len == 0 {
            return Err(located(whereat::at!(BitmapError::InvalidHeader(
                "ICO entry overlaps the directory or is empty".into()
            ))));
        }
        if end > self.total_len {
            return Err(located(whereat::at!(BitmapError::UnexpectedEof)));
        }

        let subtract_budget = |held: usize| -> Selection<Option<Limits>> {
            crate::limits::check_output_size(held, self.limits.as_ref()).map_err(located)?;
            let mut sub = self.limits.clone().unwrap_or_default();
            let base = sub
                .max_memory_bytes
                .unwrap_or(crate::limits::DEFAULT_MAX_MEMORY_BYTES);
            sub.max_memory_bytes = Some(base.saturating_sub(held as u64));
            Ok(Some(sub))
        };

        let pixels = if let Some(slice) = self.source.as_slice() {
            let remaining = subtract_budget(self.live_mem)?;
            let start = usize::try_from(entry.offset)
                .map_err(|_| located(whereat::at!(BitmapError::UnexpectedEof)))?;
            let end_usize = usize::try_from(end)
                .map_err(|_| located(whereat::at!(BitmapError::UnexpectedEof)))?;
            let payload = slice
                .get(start..end_usize)
                .ok_or_else(|| located(whereat::at!(BitmapError::UnexpectedEof)))?;
            crate::ico::decode_entry_payload(
                payload,
                (entry.width, entry.height),
                remaining.as_ref(),
                &self.pulse,
            )
            .map_err(located)?
        } else {
            let held = self.live_mem.checked_add(entry.len).ok_or_else(|| {
                located(whereat::at!(BitmapError::OutOfMemory(
                    "ICO entry size overflow".into()
                )))
            })?;
            let remaining = subtract_budget(held)?;
            let mut buf = bytemuck::allocation::try_zeroed_vec(entry.len)
                .map_err(|_| located(whereat::at!(BitmapError::OutOfMemory("ICO entry".into()))))?;
            self.source
                .read_exact_at(entry.offset, &mut buf)
                .map_err(located)?;
            crate::ico::decode_entry_payload(
                &buf,
                (entry.width, entry.height),
                remaining.as_ref(),
                &self.pulse,
            )
            .map_err(located)?
        };

        self.check()?;
        let geometry = ImageGeometry {
            canvas_width: entry.width,
            canvas_height: entry.height,
            region,
        };
        let mut interp = ImageInterpretation::packed(geometry, Orientation::Identity);
        interp.composition = Some(Composition::Composited);
        ImageOutput::packed(pixels, Vec::new(), interp).map_err(located)
    }
}
