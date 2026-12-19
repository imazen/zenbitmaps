use super::*;
use whereat::At;
use zencodec::encode::{
    EncodeDeclaration, EncodePlan, Encoder as _, Fidelity, InputRetention, OutputTiming,
};
use zencodec::output_patch::OutputFinish;

use crate::alloc_util::AllocPref;

// ══════════════════════════════════════════════════════════════════════
// QOI capabilities and descriptors
// ══════════════════════════════════════════════════════════════════════

static QOI_ENCODE_CAPS: EncodeCapabilities = EncodeCapabilities::new()
    .with_lossless(true)
    .with_native_alpha(true)
    .with_stop(true)
    .with_push_rows(true)
    .with_streaming_output(true)
    .with_enforces_max_pixels(true);

static QOI_DECODE_CAPS: DecodeCapabilities = DecodeCapabilities::new()
    .with_cheap_probe(true)
    .with_native_alpha(true)
    .with_streaming(true)
    .with_incremental(true)
    .with_stop(true)
    .with_enforces_max_pixels(true)
    .with_enforces_max_memory(true)
    .with_enforces_max_input_bytes(true)
    .with_inventory(cfg!(feature = "inventory"));

const QOI_LINEAR_RGB: PixelFormat = PixelFormat::new_const(
    zenpixels::SampleLayout::RGB8,
    zenpixels::ColorSpace::LINEAR_SRGB,
);
const QOI_LINEAR_RGBA: PixelFormat = PixelFormat::new_const(
    zenpixels::SampleLayout::RGBA8,
    zenpixels::ColorSpace::LINEAR_SRGB_ALPHA,
);

static QOI_ENCODE_FORMATS: &[PixelFormat] = &[
    PixelFormat::RGB8_SRGB,
    PixelFormat::RGBA8_SRGB,
    PixelFormat::BGRA8_SRGB,
    QOI_LINEAR_RGB,
    QOI_LINEAR_RGBA,
    PixelFormat::new_const(
        zenpixels::SampleLayout::BGRA8,
        zenpixels::ColorSpace::LINEAR_SRGB_ALPHA,
    ),
];

static QOI_DECODE_FORMATS: &[PixelFormat] = &[
    PixelFormat::RGB8_SRGB,
    PixelFormat::RGBA8_SRGB,
    QOI_LINEAR_RGB,
    QOI_LINEAR_RGBA,
];

// ══════════════════════════════════════════════════════════════════════
// QOI codec
// ══════════════════════════════════════════════════════════════════════

// ── QoiEncoderConfig ─────────────────────────────────────────────

/// Encoding configuration for QOI format.
///
/// Accepts RGB8, RGBA8 and BGRA8 with either sRGB or linear sRGB transfer.
#[derive(Clone, Debug)]
pub struct QoiEncoderConfig {
    limits: ResourceLimits,
    decode_complexity: Option<zencodec::encode::DecodeComplexity>,
}

impl Default for QoiEncoderConfig {
    fn default() -> Self {
        Self::new()
    }
}

impl QoiEncoderConfig {
    /// Create a new QOI encoder config with default settings.
    pub fn new() -> Self {
        Self {
            limits: ResourceLimits::none(),
            decode_complexity: None,
        }
    }
}

impl zencodec::encode::EncoderConfig for QoiEncoderConfig {
    type Error = At<zencodec::CodecError>;
    type Job = QoiEncodeJob;

    fn format() -> ImageFormat {
        ImageFormat::Qoi
    }

    fn supported_pixel_formats() -> &'static [PixelFormat] {
        QOI_ENCODE_FORMATS
    }

    fn capabilities() -> &'static EncodeCapabilities {
        &QOI_ENCODE_CAPS
    }

    fn with_fidelity(self, _fidelity: Fidelity) -> Self {
        self
    }

    fn resolved_target_fidelity(&self) -> Option<Fidelity> {
        Some(Fidelity::Lossless)
    }

    super::operating_point::fixed_bitmap_operating_point!(b"qoi:std ", "Standard QOI", 0.3);

    fn estimate_encode_resources(
        &self,
        image: &zencodec::estimate::ImageCharacteristics,
        compute: &zencodec::estimate::ComputeEnvironment,
    ) -> zencodec::estimate::ResourceEstimate {
        // QOI runs/indices/diffs compress typical content; ~0.6× is a coarse
        // structural guess (worst case is still bounded by input + a small
        // per-pixel overhead, but typical output is smaller than the raw input).
        trivial_encode_resources(image, compute, 0.6)
    }

    fn job(self) -> QoiEncodeJob {
        QoiEncodeJob {
            config: self,
            limits: None,
            pulse: zencodec::SharedPulse::default(),
        }
    }
}

// ── QoiEncodeJob ─────────────────────────────────────────────────

/// Per-operation QOI encode job.
pub struct QoiEncodeJob {
    config: QoiEncoderConfig,
    limits: Option<ResourceLimits>,
    pulse: zencodec::SharedPulse,
}

fn qoi_channels(desc: &PixelFormat) -> Result<(usize, bool), At<zencodec::CodecError>> {
    match (desc.layout().sample(), desc.layout().order()) {
        (SampleType::U8, ChannelOrder::Rgb) => Ok((3, false)),
        (SampleType::U8, ChannelOrder::Rgba) => Ok((4, false)),
        (SampleType::U8, ChannelOrder::Bgra) => Ok((4, true)),
        _ => Err(QoiEncoder::reject(
            zencodec::UnsupportedOperation::PixelFormat,
        )),
    }
}

impl QoiEncodeJob {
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
        super::validate_encode_format(&decl.pixel_format, QOI_ENCODE_FORMATS)?;
        let _ = qoi_channels(&decl.pixel_format)?;
        let plan = EncodePlan::rows(OutputTiming::streaming(0))
            .with_retention(InputRetention::bounded_strip(0));
        plan.validate(decl).map_err(|e| {
            At::<zencodec::CodecError>::from(BitmapError::InvalidData(e.to_string()))
        })?;
        Ok(plan)
    }
}

impl zencodec::encode::EncodeJob for QoiEncodeJob {
    type Error = At<zencodec::CodecError>;
    type Enc = QoiEncoder;
    type RowEnc = QoiRowEncoder;
    type AnimationFrameEnc = zencodec::encode::Unsupported<Self::Error>;

    fn with_pulse(mut self, pulse: zencodec::SharedPulse) -> Self {
        self.pulse = pulse;
        self
    }

    fn with_unfiltered_metadata(self, _meta: Metadata) -> Self {
        self
    }

    // Every accepted pixel format maps to an exact native QOI transfer flag.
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
        super::admit_carrier_free_metadata_policy(meta, policy)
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

    fn encoder(self) -> Result<QoiEncoder, Self::Error> {
        Ok(QoiEncoder {
            config: self.config,
            limits: self.limits,
            pulse: self.pulse,
        })
    }

    fn row_encoder(self, declaration: &EncodeDeclaration) -> Result<QoiRowEncoder, Self::Error> {
        use crate::qoi::rapid_qoi::{QOI_HEADER_SIZE, QOI_MAGIC};
        let plan = self.build_plan(declaration)?;
        let (channels, needs_swizzle) = qoi_channels(&declaration.pixel_format)?;
        let width = declaration.width;
        let height = declaration.height;
        let limits = self.effective_limits();

        let mut out = Vec::with_capacity(QOI_HEADER_SIZE + 64 * 1024);
        out.extend_from_slice(&QOI_MAGIC.to_be_bytes());
        out.extend_from_slice(&width.to_be_bytes());
        out.extend_from_slice(&height.to_be_bytes());
        out.push(channels as u8);
        out.push(u8::from(
            declaration.pixel_format.transfer() == Some(zenpixels::Transfer::Linear),
        ));
        let len = out.len();

        let row_enc = QoiRowEncoder {
            limits: self.limits,
            pulse: self.pulse,
            plan,
            failed: false,
            state: QoiStreamState {
                out,
                index: [[0; 4]; 64],
                px_rgb: [0, 0, 0],
                px_rgba: [0, 0, 0, 255],
                run: 0,
                width,
                rows: 0,
                channels,
                needs_swizzle,
                swizzle_buf: Vec::new(),
                len,
                drained: 0,
                declared_height: height,
                limits,
            },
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

// ── QoiEncoder ───────────────────────────────────────────────────

/// Single-image one-shot QOI encoder.
pub struct QoiEncoder {
    config: QoiEncoderConfig,
    limits: Option<ResourceLimits>,
    pulse: zencodec::SharedPulse,
}

impl QoiEncoder {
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
        if pixels.format() == &PixelFormat::RGB8_SRGB || pixels.format() == &QOI_LINEAR_RGB {
            // RGB8 has no alpha or high bits to compact, and QOI requires RGB.
            return self.encode_native_pixels(pixels);
        }
        // Bit-exact load-bearing narrowing (dead alpha / chroma-free /
        // replicated-low-bits) before format mapping — see
        // `super::reduce_for_raw_encode`. QOI has no grayscale layout, so
        // the predicate forbids the →Gray narrowing (chroma-free RGB stays
        // RGB) while still allowing dead-alpha and bit-depth reductions.
        if !pixels.format().packing().is_full()
            || pixels.format().alpha() == zenpixels::AlphaMode::Premultiplied
        {
            return Err(BitmapError::from(zencodec::UnsupportedOperation::PixelFormat).into());
        }
        let reduced = super::reduce_for_raw_encode(&pixels, |d| {
            super::validate_encode_format(d, QOI_ENCODE_FORMATS).is_ok()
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

        super::validate_encode_format(desc, QOI_ENCODE_FORMATS)?;
        super::validate_encode_opacity(&pixels, stop)?;
        let bytes = super::contiguous_bytes(&pixels)?;
        let layout = match (desc.layout().sample(), desc.layout().order()) {
            (SampleType::U8, ChannelOrder::Rgb) => crate::PixelLayout::Rgb8,
            (SampleType::U8, ChannelOrder::Rgba) => crate::PixelLayout::Rgba8,
            (SampleType::U8, ChannelOrder::Bgra) => crate::PixelLayout::Bgra8,
            _ => {
                return Err(Self::reject(zencodec::UnsupportedOperation::PixelFormat));
            }
        };

        let linear = desc.transfer() == Some(zenpixels::Transfer::Linear);
        let encoded = crate::qoi::encode(&bytes, w, h, layout, linear, stop)
            .map_err(zencodec::CodecError::of)?;
        Ok(EncodeOutput::new(encoded, ImageFormat::Qoi))
    }
}

impl zencodec::encode::Encoder for QoiEncoder {
    type Error = At<zencodec::CodecError>;

    fn reject(op: zencodec::UnsupportedOperation) -> At<zencodec::CodecError> {
        BitmapError::from(op).into()
    }

    fn encode(self, pixels: PixelView<'_>) -> Result<EncodeOutput, Self::Error> {
        let limits = self.limits;
        let out = self.encode_inner(pixels)?;
        super::check_output_total(limits.as_ref(), out.data().len() as u64)?;
        Ok(out)
    }
}

// ── QoiRowEncoder ────────────────────────────────────────────────

/// Streaming QOI encode state: the kernel's running index, previous
/// pixel and pending run carried across `push_rows` calls, so the bytes
/// are identical to a one-shot encode (the run is flushed once, at
/// `finish_output`).
struct QoiStreamState {
    out: Vec<u8>,
    index: [[u8; 4]; 64],
    px_rgb: [u8; 3],
    px_rgba: [u8; 4],
    run: usize,
    width: u32,
    rows: u32,
    channels: usize,
    needs_swizzle: bool,
    /// Scratch for BGRA input when pushed via immutable `push_rows`.
    swizzle_buf: Vec<u8>,
    /// Bytes of `out` that hold encoded data; `out[len..]` is headroom.
    len: usize,
    /// `out[..drained]` was handed out through `pending_output`.
    drained: usize,
    declared_height: u32,
    limits: Option<Limits>,
}

/// Started row-level / streaming QOI encoder.
pub struct QoiRowEncoder {
    limits: Option<ResourceLimits>,
    pulse: zencodec::SharedPulse,
    plan: EncodePlan,
    failed: bool,
    state: QoiStreamState,
    /// Bytes handed out through `consume_output` / `take_output` (whole-file output limit).
    sent: u64,
}

impl QoiStreamState {
    fn encode_packed_rgba_or_rgb(&mut self, pixels: &[u8]) -> Result<(), At<zencodec::CodecError>> {
        let channels = self.channels;
        let px_count = pixels.len() / channels;
        let worst = px_count * (channels + 1) + 8;
        let needed = self.len + worst;
        if self.out.len() < needed {
            let new_len = needed
                .max(self.out.len().saturating_mul(2))
                .max(self.out.capacity());
            self.out.resize(new_len, 0);
        }
        let dst = &mut self.out[self.len..self.len + worst];
        let written = if channels == 4 {
            encode_strip::<4>(
                &mut self.index,
                &mut self.px_rgba,
                &mut self.run,
                pixels,
                dst,
            )
        } else {
            encode_strip::<3>(
                &mut self.index,
                &mut self.px_rgb,
                &mut self.run,
                pixels,
                dst,
            )
        }
        .map_err(At::<zencodec::CodecError>::from)?;
        self.len += written;
        Ok(())
    }

    fn validate_strip(
        &self,
        width: u32,
        height: u32,
        desc: &PixelFormat,
    ) -> Result<u32, At<zencodec::CodecError>> {
        let (channels, needs_swizzle) = qoi_channels(desc)?;
        if self.width != width || self.channels != channels || self.needs_swizzle != needs_swizzle {
            return Err(BitmapError::InvalidData(
                "push_rows: width or pixel layout changed".into(),
            )
            .into());
        }
        if total_rows_would_exceed(self.rows, height, self.declared_height) {
            return Err(BitmapError::InvalidData(alloc::format!(
                "push_rows: more than the {} rows declared",
                self.declared_height
            ))
            .into());
        }
        let total_rows = self.rows.checked_add(height).ok_or_else(|| {
            At::<zencodec::CodecError>::from(BitmapError::DimensionsTooLarge {
                width: self.width,
                height: u32::MAX,
            })
        })?;
        if let Some(limits) = &self.limits {
            limits
                .check(self.width, total_rows)
                .map_err(zencodec::CodecError::of)?;
        }
        Ok(total_rows)
    }
}

impl zencodec::encode::RowEncoder for QoiRowEncoder {
    type Error = At<zencodec::CodecError>;

    fn reject(op: zencodec::UnsupportedOperation) -> At<zencodec::CodecError> {
        BitmapError::from(op).into()
    }

    fn plan(&self) -> &EncodePlan {
        &self.plan
    }

    fn preferred_strip_height(&self) -> u32 {
        16
    }

    fn push_rows(&mut self, rows: PixelView<'_>) -> Result<(), Self::Error> {
        super::check_row_encoder(self.failed)?;
        let result = (|| {
            self.pulse
                .check()
                .map_err(|r| At::<zencodec::CodecError>::from(BitmapError::from(r)))?;
            let total_rows =
                self.state
                    .validate_strip(rows.width(), rows.height(), rows.format())?;
            super::validate_encode_opacity(&rows, &self.pulse)?;
            let row_bytes = self.state.width as usize * self.state.channels;

            if self.state.needs_swizzle {
                self.state.swizzle_buf.clear();
                let strip_bytes = row_bytes * rows.height() as usize;
                if self.state.swizzle_buf.capacity() < strip_bytes {
                    self.state.swizzle_buf.reserve(strip_bytes);
                }
                if let Some(bytes) = rows.as_contiguous_bytes() {
                    self.state.swizzle_buf.extend_from_slice(bytes);
                } else {
                    for y in 0..rows.height() {
                        self.state
                            .swizzle_buf
                            .extend_from_slice(&rows.row(y)[..row_bytes]);
                    }
                }
                crate::swizzle::swap_rb_4(&mut self.state.swizzle_buf);
                let px_count = self.state.swizzle_buf.len() / 4;
                let worst = px_count * 5 + 8;
                let needed = self.state.len + worst;
                if self.state.out.len() < needed {
                    let new_len = needed
                        .max(self.state.out.len().saturating_mul(2))
                        .max(self.state.out.capacity());
                    self.state.out.resize(new_len, 0);
                }
                let dst = &mut self.state.out[self.state.len..self.state.len + worst];
                let written = encode_strip::<4>(
                    &mut self.state.index,
                    &mut self.state.px_rgba,
                    &mut self.state.run,
                    &self.state.swizzle_buf,
                    dst,
                )
                .map_err(At::<zencodec::CodecError>::from)?;
                self.state.len += written;
            } else if let Some(bytes) = rows.as_contiguous_bytes() {
                self.state.encode_packed_rgba_or_rgb(bytes)?;
            } else {
                for y in 0..rows.height() {
                    self.state
                        .encode_packed_rgba_or_rgb(&rows.row(y)[..row_bytes])?;
                }
            }
            self.state.rows = total_rows;
            let total = self.sent + self.pending_output().len() as u64;
            super::check_output_total(self.limits.as_ref(), total)
        })();
        self.failed = result.is_err();
        result
    }

    /// Zero-allocation in-place BGRA→RGBA swizzle before encoding straight
    /// into the output buffer (no `swizzle_buf` allocation or copy).
    fn push_rows_in_place(
        &mut self,
        mut rows: zenpixels::PixelViewMut<'_>,
    ) -> Result<(), Self::Error> {
        super::check_row_encoder(self.failed)?;
        let result = (|| {
            self.pulse
                .check()
                .map_err(|r| At::<zencodec::CodecError>::from(BitmapError::from(r)))?;
            let total_rows =
                self.state
                    .validate_strip(rows.width(), rows.height(), rows.format())?;
            super::validate_encode_opacity(&rows.as_view(), &self.pulse)?;
            let row_bytes = self.state.width as usize * self.state.channels;

            if self.state.needs_swizzle {
                if let Some(bytes) = rows.as_contiguous_bytes_mut() {
                    crate::swizzle::swap_rb_4(bytes);
                    self.state.encode_packed_rgba_or_rgb(bytes)?;
                } else {
                    for y in 0..rows.height() {
                        let row = &mut rows.row_mut(y)[..row_bytes];
                        crate::swizzle::swap_rb_4(row);
                        self.state.encode_packed_rgba_or_rgb(row)?;
                    }
                }
            } else if let Some(bytes) = rows.as_view().as_contiguous_bytes() {
                self.state.encode_packed_rgba_or_rgb(bytes)?;
            } else {
                let view = rows.as_view();
                for y in 0..view.height() {
                    self.state
                        .encode_packed_rgba_or_rgb(&view.row(y)[..row_bytes])?;
                }
            }
            self.state.rows = total_rows;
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
        &self.state.out[self.state.drained..self.state.len]
    }

    fn consume_output(&mut self, n: usize) {
        if self.failed {
            return;
        }
        self.sent += n.min(self.pending_output().len()) as u64;
        let st = &mut self.state;
        st.drained = (st.drained + n).min(st.len);
        if st.drained == st.len {
            // Everything sent: encode the next strip from the start.
            st.len = 0;
            st.drained = 0;
        } else if st.drained >= 64 * 1024 && st.drained > st.len / 2 {
            st.out.copy_within(st.drained..st.len, 0);
            st.len -= st.drained;
            st.drained = 0;
        }
    }

    fn take_output(&mut self, into: &mut Vec<u8>) {
        if self.failed {
            return;
        }
        let n = self.pending_output().len();
        if n == 0 {
            return;
        }
        self.sent += n as u64;
        let st = &mut self.state;
        if into.is_empty() && st.drained == 0 {
            st.out.truncate(st.len);
            core::mem::swap(into, &mut st.out);
            st.out.clear();
        } else {
            into.extend_from_slice(&st.out[st.drained..st.len]);
        }
        st.len = 0;
        st.drained = 0;
    }

    fn finish_output(self) -> Result<OutputFinish<EncodeOutput>, Self::Error> {
        super::check_row_encoder(self.failed)?;
        use crate::qoi::rapid_qoi::{QOI_OP_RUN, QOI_PADDING};

        self.pulse
            .check()
            .map_err(|r| At::<zencodec::CodecError>::from(BitmapError::from(r)))?;
        let mut st = self.state;
        if st.declared_height != st.rows {
            return Err(BitmapError::InvalidData(alloc::format!(
                "finish: {} rows pushed, {} declared",
                st.rows,
                st.declared_height
            ))
            .into());
        }
        st.out.truncate(st.len);
        if st.run > 0 {
            st.out.push(QOI_OP_RUN | (st.run as u8 - 1));
            st.run = 0;
        }
        st.out.extend_from_slice(&[0u8; QOI_PADDING - 1]);
        st.out.push(1);
        if st.drained > 0 {
            st.out.drain(..st.drained);
        }
        let out = EncodeOutput::new(st.out, ImageFormat::Qoi);
        super::check_output_total(self.limits.as_ref(), self.sent + out.data().len() as u64)?;
        Ok(OutputFinish::forward(out))
    }
}

/// Encode one strip. The kernel runs on stack copies of its state, as in
/// the one-shot encoder, so the compiler keeps the previous pixel and run
/// count in registers; the state is written back afterwards.
#[inline(never)]
fn encode_strip<const N: usize>(
    index: &mut [[u8; 4]; 64],
    px: &mut [u8; N],
    run: &mut usize,
    pixels: &[u8],
    dst: &mut [u8],
) -> Result<usize, BitmapError>
where
    [u8; N]: crate::qoi::rapid_qoi::Pixel,
{
    let mut i = *index;
    let mut p = *px;
    let mut r = *run;
    let res =
        crate::qoi::rapid_qoi::Qoi::encode_range::<N>(&mut i, &mut p, &mut r, pixels, dst, false);
    *index = i;
    *px = p;
    *run = r;
    res.map_err(|e| BitmapError::InvalidData(e.to_string()))
}

fn total_rows_would_exceed(done: u32, more: u32, declared: u32) -> bool {
    done.checked_add(more).is_none_or(|t| t > declared)
}

// ── QoiDecoderConfig ─────────────────────────────────────────────

/// Decoding configuration for QOI format.
#[derive(Clone, Debug)]
pub struct QoiDecoderConfig {
    limits: Option<Limits>,
}

impl Default for QoiDecoderConfig {
    fn default() -> Self {
        Self::new()
    }
}

impl QoiDecoderConfig {
    /// Create a new QOI decoder config with default settings.
    pub fn new() -> Self {
        Self { limits: None }
    }
}

impl zencodec::decode::DecoderConfig for QoiDecoderConfig {
    type Error = At<zencodec::CodecError>;
    type Job<'a> = QoiDecodeJob;

    fn formats() -> &'static [ImageFormat] {
        &[ImageFormat::Qoi]
    }

    fn supported_pixel_formats() -> &'static [PixelFormat] {
        QOI_DECODE_FORMATS
    }

    fn capabilities() -> &'static DecodeCapabilities {
        &QOI_DECODE_CAPS
    }

    fn estimate_decode_resources(
        &self,
        image: &zencodec::estimate::ImageCharacteristics,
        compute: &zencodec::estimate::ComputeEnvironment,
    ) -> zencodec::estimate::ResourceEstimate {
        // QOI working set ≈ output buffer only (serial; runs decode in place).
        super::trivial_decode_resources(image, compute)
    }

    fn job<'a>(self) -> Self::Job<'a> {
        QoiDecodeJob {
            config: self,
            limits: None,
            pulse: zencodec::SharedPulse::default(),
            max_input_bytes: None,
            alloc_pref: AllocPref::CodecDefault,
            strict: false,
        }
    }
}

// ── QoiDecodeJob ─────────────────────────────────────────────────

/// Per-operation QOI decode job.
pub struct QoiDecodeJob {
    config: QoiDecoderConfig,
    limits: Option<Limits>,
    pulse: zencodec::SharedPulse,
    max_input_bytes: Option<u64>,
    alloc_pref: AllocPref,
    strict: bool,
}

fn qoi_cicp(is_linear: bool) -> zencodec::Cicp {
    if is_linear {
        zencodec::Cicp::new(1, 8, 0, true) // BT.709 primaries, Linear transfer
    } else {
        zencodec::Cicp::SRGB
    }
}

fn qoi_image_info(hdr: &crate::qoi::decode::QoiHeaderInfo) -> ImageInfo {
    ImageInfo::new(hdr.width, hdr.height, ImageFormat::Qoi)
        .with_alpha(hdr.has_alpha)
        .with_bit_depth(8)
        .with_channel_count(if hdr.has_alpha { 4 } else { 3 })
        .with_cicp(qoi_cicp(hdr.is_linear))
        .with_source_encoding_details(BitmapSourceEncoding)
}

impl<'a> zencodec::decode::DecodeJob<'a> for QoiDecodeJob {
    type Error = At<zencodec::CodecError>;
    type Dec = QoiDecoder<'a>;
    type StreamDec = QoiStreamingDecoder<'a>;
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
        policy: zencodec::decode::DecodePolicy,
    ) -> Result<(), zencodec::UnsupportedOperation> {
        let mut remainder = policy;
        remainder.strict = None;
        for setting in [
            &mut remainder.allow_icc,
            &mut remainder.allow_exif,
            &mut remainder.allow_xmp,
            &mut remainder.allow_progressive,
            &mut remainder.allow_animation,
            &mut remainder.allow_truncated,
        ] {
            if *setting == Some(false) {
                *setting = None;
            }
        }
        if remainder != zencodec::decode::DecodePolicy::none() {
            return Err(zencodec::UnsupportedOperation::DecodePolicy);
        }
        self.strict = policy.strict == Some(true) || policy.allow_truncated == Some(false);
        Ok(())
    }

    fn probe(&self, data: &[u8]) -> Result<ImageInfo, Self::Error> {
        let hdr = crate::qoi::decode::parse_header(data).map_err(zencodec::CodecError::of)?;
        Ok(qoi_image_info(&hdr))
    }

    fn output_info(&self, data: &[u8]) -> Result<OutputInfo, Self::Error> {
        let hdr = crate::qoi::decode::parse_header(data).map_err(zencodec::CodecError::of)?;
        let desc = hdr.pixel_format();
        Ok(OutputInfo::full_decode(hdr.width, hdr.height, desc).with_alpha(hdr.has_alpha))
    }

    #[cfg(feature = "inventory")]
    fn inventory(&self, data: &[u8]) -> Result<zencodec::inventory::Inventory, Self::Error> {
        let limits = self.limits.as_ref().or(self.config.limits.as_ref());
        let output = || {
            crate::qoi::decode::parse_header(data)
                .ok()
                .map(|h| (h.width, h.height, Some(if h.has_alpha { 4 } else { 3 })))
        };
        super::job_inventory(
            data,
            &self.pulse,
            self.max_input_bytes,
            limits,
            output,
            |data, control| crate::inventory::qoi::walk(data, control, self.strict),
        )
    }

    fn decoder(
        self,
        data: Cow<'a, [u8]>,
        preferred: &[PixelFormat],
    ) -> Result<QoiDecoder<'a>, Self::Error> {
        if let Some(max) = self.max_input_bytes
            && data.len() as u64 > max
        {
            return Err(BitmapError::LimitExceeded(alloc::format!(
                "input size {} exceeds limit {max}",
                data.len()
            ))
            .into());
        }
        Ok(QoiDecoder {
            config: self.config,
            limits: self.limits,
            data,
            pulse: self.pulse,
            alloc_pref: self.alloc_pref,
            preferred: preferred.to_vec(),
            strict: self.strict,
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
        super::strips::drive_incremental_to_sink(
            self.into_incremental_decoder(preferred)?,
            &data,
            sink,
        )
    }

    fn streaming_decoder(
        self,
        data: Cow<'a, [u8]>,
        preferred: &[PixelFormat],
    ) -> Result<QoiStreamingDecoder<'a>, Self::Error> {
        if let Some(max) = self.max_input_bytes
            && data.len() as u64 > max
        {
            return Err(BitmapError::LimitExceeded(alloc::format!(
                "input size {} exceeds limit {max}",
                data.len()
            ))
            .into());
        }
        let hdr_info = crate::qoi::decode::parse_header(&data).map_err(zencodec::CodecError::of)?;
        let (width, height, has_alpha) = (hdr_info.width, hdr_info.height, hdr_info.has_alpha);

        let limits = self.limits.or(self.config.limits);
        if let Some(ref lim) = limits {
            lim.check(width, height).map_err(zencodec::CodecError::of)?;
        }

        let channels: usize = if has_alpha { 4 } else { 3 };
        let row_bytes = (width as usize).checked_mul(channels).ok_or_else(|| {
            At::<zencodec::CodecError>::from(BitmapError::DimensionsTooLarge { width, height })
        })?;

        crate::limits::check_output_size(
            row_bytes.saturating_mul(height as usize),
            limits.as_ref(),
        )
        .map_err(zencodec::CodecError::of)?;

        let descriptor = hdr_info.pixel_format();
        let info = qoi_image_info(&hdr_info);

        let conversion = super::decode_selection::DecodeRowConversion::new(
            &descriptor,
            preferred,
            width,
            1,
            limits.as_ref(),
        )?;
        QoiStreamingDecoder::create(
            data,
            info,
            descriptor,
            width,
            height,
            has_alpha,
            row_bytes,
            self.pulse,
            conversion,
            self.strict,
        )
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
        let dec = self
            .into_incremental_decoder(preferred)
            .map_err(|e| alloc::boxed::Box::new(e) as zencodec::decode::BoxedError)?;
        Ok(zencodec::decode::erase_incremental(dec))
    }
}

impl QoiDecodeJob {
    /// Create an incremental (sans-I/O) decoder.
    pub fn into_incremental_decoder(
        self,
        preferred: &[PixelFormat],
    ) -> Result<QoiIncrementalDecoder, At<zencodec::CodecError>> {
        let limits = self.limits.or(self.config.limits);
        Ok(QoiIncrementalDecoder {
            pos: 0,
            info: None,
            descriptor: None,
            preferred: preferred.to_vec(),
            conversion: None,
            width: 0,
            height: 0,
            has_alpha: false,
            row_bytes: 0,
            state: crate::qoi::decode::QoiDecodeState::new(),
            next_row: 0,
            done: None,
            failed: false,
            need: [zencodec::decode::InputRequest::at_least(
                0,
                QOI_HEADER_BYTES,
            )],
            pulse: self.pulse,
            limits,
            max_input_bytes: self.max_input_bytes,
            strict: self.strict,
        })
    }
}

// ── QoiIncrementalDecoder ────────────────────────────────────────

const QOI_HEADER_BYTES: usize = 14;
/// Rows decoded straight into one sink strip per step, at most.
const QOI_MAX_STRIP_ROWS: u32 = 64;
/// Largest QOI opcode: one `QOI_OP_RGBA`. A row of `width` pixels never
/// needs more than `width * 5` input bytes.
const QOI_MAX_OP_BYTES: usize = 5;

/// Incremental (sans-I/O) QOI decoder.
pub struct QoiIncrementalDecoder {
    /// Absolute offset of the next byte to decode.
    pos: u64,
    info: Option<ImageInfo>,
    descriptor: Option<PixelFormat>,
    preferred: Vec<PixelFormat>,
    conversion: Option<super::decode_selection::DecodeRowConversion>,
    width: u32,
    height: u32,
    has_alpha: bool,
    row_bytes: usize,

    state: crate::qoi::decode::QoiDecodeState,

    next_row: u32,
    done: Option<zencodec::decode::OutputInfo>,
    failed: bool,
    need: [zencodec::decode::InputRequest; 1],

    pulse: zencodec::SharedPulse,
    limits: Option<Limits>,
    max_input_bytes: Option<u64>,
    strict: bool,
}

type QoiStepError = zencodec::decode::StepError<At<zencodec::CodecError>>;

fn codec(e: BitmapError) -> QoiStepError {
    zencodec::decode::StepError::Codec(At::<zencodec::CodecError>::from(e))
}

impl QoiIncrementalDecoder {
    fn worst_row(&self) -> usize {
        self.width as usize * QOI_MAX_OP_BYTES
    }

    fn need(&mut self, min_len: usize) -> zencodec::decode::Progress {
        self.need = [zencodec::decode::InputRequest::at_least(self.pos, min_len)];
        zencodec::decode::Progress::need(0)
    }

    fn parse_header(
        &mut self,
        bytes: &[u8],
        sink: &mut dyn zencodec::decode::DecodeRowSink,
    ) -> Result<(), QoiStepError> {
        let hdr = crate::qoi::decode::parse_header(&bytes[..QOI_HEADER_BYTES])
            .map_err(|e| zencodec::decode::StepError::Codec(zencodec::CodecError::of(e)))?;
        let (width, height, has_alpha) = (hdr.width, hdr.height, hdr.has_alpha);
        if let Some(lim) = &self.limits {
            lim.check(width, height)
                .map_err(|e| zencodec::decode::StepError::Codec(zencodec::CodecError::of(e)))?;
        }
        let channels: usize = if has_alpha { 4 } else { 3 };
        let row_bytes = (width as usize)
            .checked_mul(channels)
            .ok_or_else(|| codec(BitmapError::DimensionsTooLarge { width, height }))?;
        crate::limits::check_output_size(
            row_bytes.saturating_mul(height as usize),
            self.limits.as_ref(),
        )
        .map_err(|e| zencodec::decode::StepError::Codec(zencodec::CodecError::of(e)))?;

        let descriptor = hdr.pixel_format();
        self.info = Some(qoi_image_info(&hdr));
        self.width = width;
        self.height = height;
        self.has_alpha = has_alpha;
        self.row_bytes = row_bytes;
        self.descriptor = Some(descriptor.clone());
        self.conversion = super::decode_selection::DecodeRowConversion::new(
            &descriptor,
            &self.preferred,
            width,
            height,
            self.limits.as_ref(),
        )
        .map_err(zencodec::decode::StepError::Codec)?;
        let output = self.conversion.as_ref().map_or(&descriptor, |c| c.format());
        sink.begin(width, height, output.clone())
            .map_err(zencodec::decode::StepError::Sink)
    }

    fn advance(&mut self, n: usize) -> Result<(), QoiStepError> {
        self.pos += n as u64;
        if let Some(max) = self.max_input_bytes
            && self.pos > max
        {
            let total = self.pos;
            return Err(codec(BitmapError::LimitExceeded(alloc::format!(
                "input size {total} exceeds limit {max}"
            ))));
        }
        Ok(())
    }

    fn step_inner(
        &mut self,
        input: zencodec::decode::Input<'_>,
        sink: &mut dyn zencodec::decode::DecodeRowSink,
        pulse: &dyn zencodec::Pulse,
    ) -> Result<zencodec::decode::Progress, QoiStepError> {
        use zencodec::decode::{BatchMeta, Event, MetadataUpdate, Progress};

        pulse.check()?;
        self.pulse.check()?;
        if let (Some(max), Some(total)) = (self.max_input_bytes, input.total_len)
            && total > max
        {
            return Err(codec(BitmapError::LimitExceeded(alloc::format!(
                "input size {total} exceeds limit {max}"
            ))));
        }
        let here: &[u8] = if input.offset == self.pos {
            input.bytes
        } else {
            &[]
        };
        let at_end = input.offset == self.pos && input.reaches_end()
            || input.total_len.is_some_and(|t| t <= self.pos);

        if self.info.is_none() {
            if here.len() >= QOI_HEADER_BYTES {
                self.parse_header(here, sink)?;
                self.advance(QOI_HEADER_BYTES)?;
                return Ok(Progress::new(
                    QOI_HEADER_BYTES,
                    Event::Metadata(MetadataUpdate::HeaderReady),
                ));
            }
            if at_end {
                return Err(codec(BitmapError::UnexpectedEof));
            }
            return Ok(self.need(QOI_HEADER_BYTES));
        }
        let (width, height, row_bytes) = (self.width, self.height, self.row_bytes);

        if self.next_row >= height {
            let used = if self.strict {
                let marker = crate::qoi::decode::END_MARKER.len();
                if !at_end && here.len() <= marker {
                    return Ok(self.need(marker + usize::from(here.len() == marker)));
                }
                self.state.validate_end(here).map_err(|error| {
                    zencodec::decode::StepError::Codec(zencodec::CodecError::of(error))
                })?;
                self.advance(marker)?;
                marker
            } else {
                0
            };
            sink.finish().map_err(zencodec::decode::StepError::Sink)?;
            let desc = self.descriptor.as_ref().expect("set with info");
            let output = self.conversion.as_ref().map_or(desc, |c| c.format());
            let info = zencodec::decode::OutputInfo::full_decode(width, height, output.clone())
                .with_alpha(self.has_alpha);
            self.done = Some(info.clone());
            return Ok(Progress::new(used, Event::Done(info)));
        }

        let remaining = height - self.next_row;
        let guaranteed = if at_end {
            remaining
        } else {
            (here.len() / self.worst_row()).min(remaining as usize) as u32
        };
        let rows = guaranteed
            .min(QOI_MAX_STRIP_ROWS)
            .min(sink.max_buffer_rows().get());
        if rows == 0 {
            if at_end {
                return Err(codec(BitmapError::UnexpectedEof));
            }
            return Ok(self.need(self.worst_row()));
        }

        let y = self.next_row;
        let desc = self.descriptor.as_ref().expect("set with info");
        let used = super::decode_selection::decode_rows(
            self.conversion.as_mut(),
            sink,
            zencodec::decode::RowStrip::new(y, width, rows),
            desc,
            (&self.pulse, pulse),
            |dst| {
                let mut used = 0;
                for r in 0..rows {
                    let out = &mut dst.row_mut(r)[..row_bytes];
                    let decoded = if self.has_alpha {
                        self.state.decode_into::<4>(&here[used..], out)
                    } else {
                        self.state.decode_into::<3>(&here[used..], out)
                    };
                    used += decoded.map_err(|()| codec(BitmapError::UnexpectedEof))?;
                }
                Ok(used)
            },
        )?;
        self.advance(used)?;
        self.next_row += rows;
        Ok(Progress::new(
            used,
            Event::Rows {
                meta: BatchMeta::final_rows(y),
                rows,
            },
        ))
    }
}

impl zencodec::decode::IncrementalDecode for QoiIncrementalDecoder {
    type Error = At<zencodec::CodecError>;

    fn step(
        &mut self,
        input: zencodec::decode::Input<'_>,
        sink: &mut dyn zencodec::decode::DecodeRowSink,
        pulse: Option<&dyn zencodec::Pulse>,
    ) -> Result<zencodec::decode::Progress, QoiStepError> {
        if let Some(done) = &self.done {
            return Ok(zencodec::decode::Progress::new(
                0,
                zencodec::decode::Event::Done(done.clone()),
            ));
        }
        if self.failed {
            return Err(zencodec::decode::StepError::Finished);
        }
        let r = self.step_inner(input, sink, pulse.unwrap_or(&zencodec::NoPulse));
        self.failed = r.is_err();
        r
    }

    fn requested(&self) -> &[zencodec::decode::InputRequest] {
        &self.need
    }

    fn info(&self) -> Option<&ImageInfo> {
        self.info.as_ref()
    }

    fn output_pixel_format(&self) -> Option<PixelFormat> {
        self.conversion
            .as_ref()
            .map(|c| c.format().clone())
            .or_else(|| self.descriptor.clone())
    }

    fn access_pattern(&self) -> zencodec::source::AccessPattern {
        zencodec::source::AccessPattern::Sequential
    }

    fn streams_before_eof(&self) -> Option<bool> {
        self.info.as_ref().map(|_| true)
    }
}

// ── QoiDecoder ───────────────────────────────────────────────────

/// Single-image QOI decoder.
pub struct QoiDecoder<'a> {
    config: QoiDecoderConfig,
    limits: Option<Limits>,
    data: Cow<'a, [u8]>,
    pulse: zencodec::SharedPulse,
    alloc_pref: AllocPref,
    preferred: Vec<PixelFormat>,
    strict: bool,
}

impl QoiDecoder<'_> {
    fn effective_limits(&self) -> Option<&Limits> {
        self.limits.as_ref().or(self.config.limits.as_ref())
    }
}

impl zencodec::decode::Decode for QoiDecoder<'_> {
    type Error = At<zencodec::CodecError>;

    fn decode(self) -> Result<DecodeOutput, Self::Error> {
        let limits = self.effective_limits();
        let stop: &dyn Stop = &self.pulse;
        let (decoded, hdr) = crate::qoi::decode_with_header_and_alloc_pref(
            &self.data,
            limits,
            self.alloc_pref,
            self.strict,
            stop,
        )
        .map_err(zencodec::CodecError::of)?;
        let info = qoi_image_info(&hdr);
        let descriptor = hdr.pixel_format();
        let output = decode_output_with_info_and_descriptor(decoded, info, descriptor)
            .map_err(zencodec::CodecError::of)?;
        super::negotiate_bitmap_output(output, &self.preferred, limits, stop)
    }
}

// ── QoiStreamingDecoder ──────────────────────────────────────────

/// Streaming scanline-batch QOI decoder.
pub struct QoiStreamingDecoder<'a> {
    conversion: Option<super::decode_selection::DecodeRowConversion>,
    data: Cow<'a, [u8]>,
    info: ImageInfo,
    descriptor: PixelFormat,
    width: u32,
    height: u32,
    has_alpha: bool,
    row_buf: Vec<u8>,
    current_row: u32,
    byte_offset: usize,
    state: crate::qoi::decode::QoiDecodeState,
    pulse: zencodec::SharedPulse,
    strict: bool,
}

impl<'a> QoiStreamingDecoder<'a> {
    #[allow(clippy::too_many_arguments)]
    fn create(
        data: Cow<'a, [u8]>,
        info: ImageInfo,
        descriptor: PixelFormat,
        width: u32,
        height: u32,
        has_alpha: bool,
        row_bytes: usize,
        pulse: zencodec::SharedPulse,
        conversion: Option<super::decode_selection::DecodeRowConversion>,
        strict: bool,
    ) -> Result<Self, At<zencodec::CodecError>> {
        Ok(Self {
            conversion,
            data,
            info,
            descriptor,
            width,
            height,
            has_alpha,
            row_buf: alloc::vec![0u8; row_bytes],
            current_row: 0,
            byte_offset: 14, // skip QOI header
            state: crate::qoi::decode::QoiDecodeState::new(),
            pulse,
            strict,
        })
    }
}

impl zencodec::decode::StreamingDecode for QoiStreamingDecoder<'_> {
    type Error = At<zencodec::CodecError>;

    fn next_batch(&mut self) -> Result<Option<(u32, PixelView<'_>)>, Self::Error> {
        if self.current_row >= self.height {
            return Ok(None);
        }

        self.pulse
            .check()
            .map_err(|r| At::<zencodec::CodecError>::from(BitmapError::from(r)))?;

        let encoded = self
            .data
            .get(self.byte_offset..)
            .ok_or_else(|| At::<zencodec::CodecError>::from(BitmapError::UnexpectedEof))?;

        if self.has_alpha {
            let consumed = self
                .state
                .decode_into::<4>(encoded, &mut self.row_buf)
                .map_err(|()| At::<zencodec::CodecError>::from(BitmapError::UnexpectedEof))?;
            self.byte_offset += consumed;
        } else {
            let consumed = self
                .state
                .decode_into::<3>(encoded, &mut self.row_buf)
                .map_err(|()| At::<zencodec::CodecError>::from(BitmapError::UnexpectedEof))?;
            self.byte_offset += consumed;
        }

        let y = self.current_row;
        self.current_row += 1;
        if self.strict && self.current_row == self.height {
            self.state
                .validate_end(&self.data[self.byte_offset..])
                .map_err(zencodec::CodecError::of)?;
        }
        let stride = self.row_buf.len();
        let slice = PixelView::new(&self.row_buf, self.width, 1, stride, &self.descriptor)
            .map_err(|inner| {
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
