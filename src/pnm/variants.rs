use alloc::vec::Vec;
use enough::Stop;
use whereat::at;
use zenpixels::{PixelFormat, PixelView};

use crate::BitmapError;

/// Select an explicit plain or packed Netpbm representation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum PnmVariant {
    /// P1 plain bitmap, with one ASCII digit per pixel.
    PlainPbm,
    /// P2 plain grayscale, with decimal 8- or 16-bit samples.
    PlainPgm,
    /// P3 plain RGB, with decimal 8- or 16-bit samples.
    PlainPpm,
    /// P4 packed bitmap, most significant bit first.
    PackedPbm,
    /// P5 binary grayscale with one or two bytes per code.
    BinaryPgm,
    /// P6 binary RGB with one or two bytes per code.
    BinaryPpm,
    /// P7 binary grayscale or RGB, optionally with alpha.
    Pam,
    /// Pf/PF Portable FloatMap (linear 32-bit float grayscale or RGB).
    Pfm,
}

/// Transfer interpretation for integer PGM, PPM, and recognized PAM tuples.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[non_exhaustive]
pub enum PnmTransfer {
    /// Common sRGB convention and the historical zenbitmaps default.
    #[default]
    Srgb,
    /// The BT.709 transfer specified by Netpbm for grayscale and RGB.
    Bt709,
    /// Linear samples.
    Linear,
}

impl PnmTransfer {
    pub(crate) fn transfer(self) -> zenpixels::Transfer {
        match self {
            Self::Srgb => zenpixels::Transfer::Srgb,
            Self::Bt709 => zenpixels::Transfer::Bt709,
            Self::Linear => zenpixels::Transfer::Linear,
        }
    }
}

/// What to do when the selected MAXVAL cannot preserve a normalized sample.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[non_exhaustive]
pub enum PnmSamplePolicy {
    /// Require the decoded normalized samples to equal the input.
    #[default]
    Exact,
    /// Round to the nearest file code.
    Round,
}

/// How to handle an alpha channel when writing a binary PGM or PPM.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[non_exhaustive]
pub enum PnmAlphaPolicy {
    /// Reject a view with an alpha channel.
    #[default]
    Preserve,
    /// Write straight RGB values and discard the alpha channel.
    Discard,
}

/// How to handle an RGB view when writing a full-range binary PGM.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[non_exhaustive]
pub enum PnmGrayPolicy {
    /// Require grayscale input.
    #[default]
    GrayOnly,
    /// Apply the BT.601 luma weights to the stored RGB8 components.
    WeightedLuma,
}

/// File encoding options for normalized integer Netpbm pixels.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PnmIntegerOptions {
    maxval: Option<core::num::NonZeroU16>,
    transfer: PnmTransfer,
    samples: PnmSamplePolicy,
    alpha: PnmAlphaPolicy,
    gray: PnmGrayPolicy,
}

impl PnmIntegerOptions {
    /// Full storage-range MAXVAL with the sRGB convention.
    pub const fn new() -> Self {
        Self {
            maxval: None,
            transfer: PnmTransfer::Srgb,
            samples: PnmSamplePolicy::Exact,
            alpha: PnmAlphaPolicy::Preserve,
            gray: PnmGrayPolicy::GrayOnly,
        }
    }

    /// Select the file code range. The sample policy still applies.
    pub const fn with_maxval(mut self, maxval: core::num::NonZeroU16) -> Self {
        self.maxval = Some(maxval);
        self
    }

    /// Configured MAXVAL override, if any.
    pub const fn maxval(&self) -> Option<core::num::NonZeroU16> {
        self.maxval
    }

    /// Select how to handle samples outside the file code grid.
    pub const fn with_sample_policy(mut self, samples: PnmSamplePolicy) -> Self {
        self.samples = samples;
        self
    }

    /// Configured sample rounding policy.
    pub const fn sample_policy(&self) -> PnmSamplePolicy {
        self.samples
    }

    /// Select how full-range binary PGM or PPM handles straight alpha in an 8-bit view.
    pub const fn with_alpha_policy(mut self, alpha: PnmAlphaPolicy) -> Self {
        self.alpha = alpha;
        self
    }

    /// Configured alpha discard policy.
    pub const fn alpha_policy(&self) -> PnmAlphaPolicy {
        self.alpha
    }

    /// Select whether a full-range binary PGM may reduce RGB8 to luma.
    pub const fn with_gray_policy(mut self, gray: PnmGrayPolicy) -> Self {
        self.gray = gray;
        self
    }

    /// Configured RGB-to-gray luma policy.
    pub const fn gray_policy(&self) -> PnmGrayPolicy {
        self.gray
    }

    /// Require this transfer on input. Encoding does not convert color.
    pub const fn with_transfer(mut self, transfer: PnmTransfer) -> Self {
        self.transfer = transfer;
        self
    }

    /// Configured transfer requirement for integer samples.
    pub const fn transfer(&self) -> PnmTransfer {
        self.transfer
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum VariantWriter {
    Native {
        format: super::PnmFormat,
        layout: crate::PixelLayout,
        discards_alpha: bool,
    },
    Scaled {
        variant: PnmVariant,
        channels: usize,
        sample_bytes: usize,
        maxval: u16,
        samples: PnmSamplePolicy,
    },
}

fn match_native_layout(
    variant: PnmVariant,
    format: &PixelFormat,
    options: PnmIntegerOptions,
) -> Option<(super::PnmFormat, crate::PixelLayout)> {
    use super::PnmFormat;
    use crate::PixelLayout as Layout;

    if options.maxval.is_some() {
        return None;
    }
    let native_layouts: &[Layout] = match variant {
        PnmVariant::BinaryPgm
            if options.gray == PnmGrayPolicy::WeightedLuma
                && options.alpha == PnmAlphaPolicy::Discard =>
        {
            &[
                Layout::Gray8,
                Layout::Gray16,
                Layout::Rgb8,
                Layout::Bgr8,
                Layout::Bgrx8,
                Layout::Rgba8,
                Layout::Bgra8,
            ]
        }
        PnmVariant::BinaryPgm if options.gray == PnmGrayPolicy::WeightedLuma => &[
            Layout::Gray8,
            Layout::Gray16,
            Layout::Rgb8,
            Layout::Bgr8,
            Layout::Bgrx8,
        ],
        PnmVariant::BinaryPgm => &[Layout::Gray8, Layout::Gray16],
        PnmVariant::BinaryPpm if options.alpha == PnmAlphaPolicy::Discard => &[
            Layout::Gray8,
            Layout::Rgb8,
            Layout::Rgb16,
            Layout::Bgr8,
            Layout::Bgrx8,
            Layout::Rgba8,
            Layout::Bgra8,
        ],
        PnmVariant::BinaryPpm => &[
            Layout::Gray8,
            Layout::Rgb8,
            Layout::Rgb16,
            Layout::Bgr8,
            Layout::Bgrx8,
        ],
        PnmVariant::Pam => &[
            Layout::Gray8,
            Layout::Gray16,
            Layout::GrayAlpha8,
            Layout::GrayAlpha16,
            Layout::Rgb8,
            Layout::Rgb16,
            Layout::Rgba8,
            Layout::Rgba16,
            Layout::Bgr8,
            Layout::Bgra8,
            Layout::Bgrx8,
        ],
        _ => return None,
    };
    let straight_equiv = if format.alpha() == zenpixels::AlphaMode::Opaque {
        format
            .clone()
            .with_alpha(zenpixels::AlphaMode::Straight)
            .ok()
    } else {
        None
    };
    let effective = straight_equiv.as_ref().unwrap_or(format);
    let layout = native_layouts.iter().copied().find(|layout| {
        layout
            .default_format()
            .with_transfer(options.transfer.transfer())
            .is_ok_and(|expected| &expected == effective)
    })?;
    let pnm_format = match variant {
        PnmVariant::BinaryPgm => PnmFormat::Pgm,
        PnmVariant::BinaryPpm => PnmFormat::Ppm,
        PnmVariant::Pam => PnmFormat::Pam,
        _ => unreachable!("only binary PGM, PPM, and PAM match native_layouts"),
    };
    Some((pnm_format, layout))
}

impl VariantWriter {
    pub(crate) fn discards_alpha(self) -> bool {
        matches!(
            self,
            Self::Native {
                discards_alpha: true,
                ..
            }
        )
    }

    pub(crate) fn with_options(
        variant: PnmVariant,
        format: &PixelFormat,
        options: PnmIntegerOptions,
    ) -> Option<Self> {
        if variant == PnmVariant::Pfm {
            return None;
        }
        if let Some((pnm_format, layout)) = match_native_layout(variant, format, options) {
            return Some(Self::Native {
                format: pnm_format,
                layout,
                discards_alpha: options.alpha == PnmAlphaPolicy::Discard
                    && matches!(variant, PnmVariant::BinaryPgm | PnmVariant::BinaryPpm),
            });
        }
        let transfer = options.transfer.transfer();
        let bases = match variant {
            PnmVariant::PlainPpm | PnmVariant::BinaryPpm => {
                [PixelFormat::RGB8_SRGB, PixelFormat::RGB16_SRGB]
            }
            PnmVariant::Pam => match format.order() {
                zenpixels::ChannelOrder::Gray => {
                    [PixelFormat::GRAY8_SRGB, PixelFormat::GRAY16_SRGB]
                }
                zenpixels::ChannelOrder::GrayAlpha => {
                    [PixelFormat::GRAYA8_SRGB, crate::PixelLayout::GRAYA16_SRGB]
                }
                zenpixels::ChannelOrder::Rgb => [PixelFormat::RGB8_SRGB, PixelFormat::RGB16_SRGB],
                zenpixels::ChannelOrder::Rgba => {
                    [PixelFormat::RGBA8_SRGB, PixelFormat::RGBA16_SRGB]
                }
                _ => return None,
            },
            _ => [PixelFormat::GRAY8_SRGB, PixelFormat::GRAY16_SRGB],
        };
        let is_bitmap = matches!(variant, PnmVariant::PlainPbm | PnmVariant::PackedPbm);
        if is_bitmap && options.maxval.is_some_and(|maxval| maxval.get() != 1) {
            return None;
        }
        let straight_equiv = if format.alpha() == zenpixels::AlphaMode::Opaque {
            format
                .clone()
                .with_alpha(zenpixels::AlphaMode::Straight)
                .ok()
        } else {
            None
        };
        let effective = straight_equiv.as_ref().unwrap_or(format);
        if !bases.into_iter().any(|base| {
            base.with_transfer(transfer)
                .is_ok_and(|expected| expected == *effective)
        }) {
            return None;
        }
        let sample_bytes = format.sample().byte_size();
        let maxval = options
            .maxval
            .map_or(if sample_bytes == 1 { 255 } else { 65535 }, |maxval| {
                maxval.get()
            });
        Some(Self::Scaled {
            variant,
            channels: format.layout().channels(),
            sample_bytes,
            maxval,
            samples: options.samples,
        })
    }

    #[cfg(feature = "zencodec")]
    pub(crate) fn exact_row_bytes(self, width: u32) -> Option<usize> {
        match self {
            Self::Native { format, layout, .. } => {
                let bpp = match format {
                    super::PnmFormat::Pbm => return Some((width as usize).div_ceil(8)),
                    super::PnmFormat::Pgm => {
                        if layout == crate::PixelLayout::Gray16 {
                            2
                        } else {
                            1
                        }
                    }
                    super::PnmFormat::Ppm => {
                        if layout == crate::PixelLayout::Rgb16 {
                            6
                        } else {
                            3
                        }
                    }
                    super::PnmFormat::Pam => layout.bytes_per_pixel(),
                    super::PnmFormat::Pfm => return None,
                };
                (width as usize).checked_mul(bpp)
            }
            Self::Scaled {
                variant,
                channels,
                maxval,
                ..
            } => match variant {
                PnmVariant::PlainPbm | PnmVariant::PlainPgm | PnmVariant::PlainPpm => None,
                PnmVariant::PackedPbm => Some((width as usize).div_ceil(8)),
                PnmVariant::BinaryPgm | PnmVariant::BinaryPpm | PnmVariant::Pam => {
                    let bytes_per_sample = if maxval <= 255 { 1 } else { 2 };
                    (width as usize)
                        .checked_mul(channels)
                        .and_then(|n| n.checked_mul(bytes_per_sample))
                }
                PnmVariant::Pfm => None,
            },
        }
    }

    fn write_scaled_header(
        variant: PnmVariant,
        channels: usize,
        maxval: u16,
        width: u32,
        height: u32,
        out: &mut impl core::fmt::Write,
    ) {
        match variant {
            PnmVariant::PlainPbm => {
                let _ = write!(out, "P1\n{width} {height}\n");
            }
            PnmVariant::PlainPgm => {
                let _ = write!(out, "P2\n{width} {height}\n{maxval}\n");
            }
            PnmVariant::PlainPpm => {
                let _ = write!(out, "P3\n{width} {height}\n{maxval}\n");
            }
            PnmVariant::PackedPbm => {
                let _ = write!(out, "P4\n{width} {height}\n");
            }
            PnmVariant::BinaryPgm => {
                let _ = write!(out, "P5\n{width} {height}\n{maxval}\n");
            }
            PnmVariant::BinaryPpm => {
                let _ = write!(out, "P6\n{width} {height}\n{maxval}\n");
            }
            PnmVariant::Pam => {
                let depth = channels;
                let tuple = match (depth, maxval) {
                    (1, 1) => "BLACKANDWHITE",
                    (2, 1) => "BLACKANDWHITE_ALPHA",
                    (1, _) => "GRAYSCALE",
                    (2, _) => "GRAYSCALE_ALPHA",
                    (3, _) => "RGB",
                    (4, _) => "RGB_ALPHA",
                    _ => unreachable!("validated PAM layout"),
                };
                let _ = write!(
                    out,
                    "P7\nWIDTH {width}\nHEIGHT {height}\nDEPTH {depth}\nMAXVAL {maxval}\nTUPLTYPE {tuple}\nENDHDR\n"
                );
            }
            PnmVariant::Pfm => unreachable!("PFM uses pfm::encode_view"),
        }
    }

    /// Measure and allocate the variant header once with exact capacity,
    /// enforcing `limits` before allocating a single heap byte.
    pub(crate) fn allocate_header(
        self,
        width: u32,
        height: u32,
        limits: Option<&crate::Limits>,
    ) -> crate::Result<Vec<u8>> {
        struct ByteCounter(usize);
        impl core::fmt::Write for ByteCounter {
            fn write_str(&mut self, s: &str) -> core::fmt::Result {
                self.0 += s.len();
                Ok(())
            }
        }
        struct VecWriter<'a>(&'a mut Vec<u8>);
        impl core::fmt::Write for VecWriter<'_> {
            fn write_str(&mut self, s: &str) -> core::fmt::Result {
                self.0.extend_from_slice(s.as_bytes());
                Ok(())
            }
        }

        match self {
            Self::Native { format, layout, .. } => {
                super::encode::allocate_header_bounded(width, height, layout, format, limits)
            }
            Self::Scaled {
                variant,
                channels,
                maxval,
                ..
            } => {
                let mut counter = ByteCounter(0);
                Self::write_scaled_header(variant, channels, maxval, width, height, &mut counter);
                let hdr_len = counter.0;
                crate::limits::check_encode_memory(hdr_len, limits)?;
                let mut out = Vec::new();
                out.try_reserve_exact(hdr_len)
                    .map_err(|_| at!(BitmapError::OutOfMemory("PNM header".into())))?;
                Self::write_scaled_header(
                    variant,
                    channels,
                    maxval,
                    width,
                    height,
                    &mut VecWriter(&mut out),
                );
                Ok(out)
            }
        }
    }

    pub(crate) fn encode_with_limits(
        self,
        pixels: PixelView<'_>,
        limits: Option<&crate::Limits>,
        stop: &dyn Stop,
    ) -> crate::Result<Vec<u8>> {
        if pixels.width() == 0 || pixels.height() == 0 {
            return Err(at!(BitmapError::DimensionsTooLarge {
                width: pixels.width(),
                height: pixels.height(),
            }));
        }
        stop.check().map_err(|r| at!(BitmapError::from(r)))?;
        if let Self::Native { format, layout, .. } = self {
            return super::encode::encode_native_view_bounded(pixels, layout, format, limits, stop);
        }
        let max_out = limits
            .and_then(|l| l.max_memory_bytes)
            .map(|m| usize::try_from(m).unwrap_or(usize::MAX));
        let mut out = self.allocate_header(pixels.width(), pixels.height(), limits)?;
        for y in 0..pixels.height() {
            self.append_rows_bounded(pixels.row(y), pixels.width(), 1, &mut out, max_out, stop)?;
        }
        Ok(out)
    }

    pub(crate) fn append_rows_bounded(
        self,
        pixels: &[u8],
        width: u32,
        rows: u32,
        out: &mut Vec<u8>,
        max_out: Option<usize>,
        stop: &dyn Stop,
    ) -> crate::Result<()> {
        match self {
            Self::Native { format, layout, .. } => {
                super::encode::append_rows(pixels, width, rows, layout, format, out, stop)
            }
            Self::Scaled {
                variant,
                channels,
                sample_bytes,
                maxval,
                samples,
            } => {
                let row_bytes = (width as usize)
                    .checked_mul(channels * sample_bytes)
                    .ok_or_else(|| {
                        at!(BitmapError::DimensionsTooLarge {
                            width,
                            height: rows
                        })
                    })?;
                let needed = row_bytes.checked_mul(rows as usize).ok_or_else(|| {
                    at!(BitmapError::DimensionsTooLarge {
                        width,
                        height: rows
                    })
                })?;
                let pixels = pixels.get(..needed).ok_or_else(|| {
                    at!(BitmapError::BufferTooSmall {
                        needed,
                        actual: pixels.len()
                    })
                })?;
                for row in pixels.chunks(row_bytes) {
                    match variant {
                        PnmVariant::PackedPbm => {
                            packed_row(sample_bytes, row, out, max_out, stop)?;
                        }
                        PnmVariant::PlainPbm | PnmVariant::PlainPgm | PnmVariant::PlainPpm => {
                            plain_row(
                                variant,
                                sample_bytes,
                                maxval,
                                samples,
                                row,
                                out,
                                max_out,
                                stop,
                            )?;
                        }
                        _ => {
                            binary_row(sample_bytes, maxval, samples, row, out, max_out, stop)?;
                        }
                    }
                }
                Ok(())
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn plain_row(
    variant: PnmVariant,
    sample_bytes: usize,
    maxval: u16,
    samples: PnmSamplePolicy,
    row: &[u8],
    out: &mut Vec<u8>,
    max_out: Option<usize>,
    stop: &dyn Stop,
) -> crate::Result<()> {
    // Eleven five-digit samples with separators fit within Netpbm's
    // 70-character line limit in every supported depth (<= 66 bytes + newline).
    const SAMPLES_PER_LINE: usize = 11;
    let line_bytes = SAMPLES_PER_LINE * sample_bytes;
    let mut line_buf = [0u8; 72];
    for (i, line) in row.chunks(line_bytes).enumerate() {
        if i % 256 == 0 {
            stop.check().map_err(|r| at!(BitmapError::from(r)))?;
        }
        let mut pos = 0usize;
        for (i, sample) in line.chunks_exact(sample_bytes).enumerate() {
            if i > 0 {
                line_buf[pos] = b' ';
                pos += 1;
            }
            let value = read_sample(sample);
            if variant == PnmVariant::PlainPbm {
                line_buf[pos] = b'0' + bitmap_bit(sample_bytes, value)?;
                pos += 1;
            } else {
                let code = scale_code(sample_bytes, maxval, samples, value)?;
                pos += write_decimal_buf(&mut line_buf[pos..], code);
            }
        }
        line_buf[pos] = b'\n';
        pos += 1;
        reserve_bounded(out, pos, max_out)?;
        out.extend_from_slice(&line_buf[..pos]);
    }
    Ok(())
}

fn packed_row(
    sample_bytes: usize,
    row: &[u8],
    out: &mut Vec<u8>,
    max_out: Option<usize>,
    stop: &dyn Stop,
) -> crate::Result<()> {
    for band in row.chunks(16 * 1024 * sample_bytes) {
        stop.check().map_err(|r| at!(BitmapError::from(r)))?;
        let byte_span = 8 * sample_bytes;
        reserve_bounded(out, band.len().div_ceil(byte_span), max_out)?;
        for group in band.chunks(byte_span) {
            let mut byte = 0;
            for (index, sample) in group.chunks_exact(sample_bytes).enumerate() {
                byte |= bitmap_bit(sample_bytes, read_sample(sample))? << (7 - index);
            }
            out.push(byte);
        }
    }
    Ok(())
}

fn scale_code(
    sample_bytes: usize,
    maxval: u16,
    samples: PnmSamplePolicy,
    sample: u16,
) -> crate::Result<u16> {
    let source_max = if sample_bytes == 1 { 255 } else { 65535 };
    let maxval_u32 = u32::from(maxval);
    let code = (u32::from(sample) * maxval_u32 + source_max / 2) / source_max;
    if samples == PnmSamplePolicy::Exact && maxval_u32 != source_max {
        let original = if sample_bytes == 1 {
            sample * 257
        } else {
            sample
        };
        let decoded = if maxval_u32 <= 255 {
            u16::from(super::decode::normalize_u8(code as u8, maxval_u32)) * 257
        } else {
            super::decode::normalize_u16(code, maxval_u32)
        };
        if original != decoded {
            return Err(at!(BitmapError::Unrepresentable(
                "PNM sample falls between codes at this MAXVAL"
            )));
        }
    }
    Ok(code as u16)
}

fn binary_row(
    sample_bytes: usize,
    maxval: u16,
    samples: PnmSamplePolicy,
    row: &[u8],
    out: &mut Vec<u8>,
    max_out: Option<usize>,
    stop: &dyn Stop,
) -> crate::Result<()> {
    let wide = maxval > 255;
    let bytes_per_code = if wide { 2 } else { 1 };
    for band in row.chunks(16_384) {
        stop.check().map_err(|r| at!(BitmapError::from(r)))?;
        reserve_bounded(out, band.len() / sample_bytes * bytes_per_code, max_out)?;
        if sample_bytes == 1 && maxval == 255 {
            out.extend_from_slice(band);
            continue;
        }
        for sample in band.chunks_exact(sample_bytes) {
            let code = scale_code(sample_bytes, maxval, samples, read_sample(sample))?;
            if wide {
                out.extend_from_slice(&code.to_be_bytes());
            } else {
                out.push(code as u8);
            }
        }
    }
    Ok(())
}

fn bitmap_bit(sample_bytes: usize, sample: u16) -> crate::Result<u8> {
    let white = if sample_bytes == 1 { 255 } else { 65535 };
    match sample {
        0 => Ok(1),
        value if value == white => Ok(0),
        _ => Err(at!(BitmapError::InvalidData(
            "PBM requires black or white samples".into()
        ))),
    }
}

fn read_sample(sample: &[u8]) -> u16 {
    match sample {
        [value] => u16::from(*value),
        [lo, hi] => u16::from_ne_bytes([*lo, *hi]),
        _ => unreachable!("PNM writer admits one- or two-byte samples"),
    }
}

fn write_decimal_buf(dst: &mut [u8], mut sample: u16) -> usize {
    let mut digits = [0; 5];
    for (i, digit) in digits.iter_mut().rev().enumerate() {
        *digit = b'0' + (sample % 10) as u8;
        sample /= 10;
        if sample == 0 {
            let slice = &digits[4 - i..];
            dst[..slice.len()].copy_from_slice(slice);
            return slice.len();
        }
    }
    unreachable!()
}

fn reserve_bounded(
    out: &mut Vec<u8>,
    additional: usize,
    max_out: Option<usize>,
) -> crate::Result<()> {
    if let Some(max) = max_out {
        let new_len = out.len().checked_add(additional).ok_or_else(|| {
            at!(BitmapError::LimitExceeded(alloc::format!(
                "PNM output exceeds memory limit {max}"
            )))
        })?;
        if new_len > max {
            return Err(at!(BitmapError::LimitExceeded(alloc::format!(
                "PNM encode memory {new_len} bytes exceeds memory limit {max}"
            ))));
        }
        if out.capacity() < new_len {
            out.try_reserve_exact(additional)
                .map_err(|_| at!(BitmapError::OutOfMemory("PNM output allocation".into())))?;
        }
        Ok(())
    } else {
        out.try_reserve(additional)
            .map_err(|_| at!(BitmapError::OutOfMemory("PNM output allocation".into())))
    }
}
