//! Streaming output for formats whose file is a header naming the height
//! followed by independently encoded rows (PNM P5/P6/P7 U8/U16, farbfeld, HDR).
//!
//! Because `RowEncoder` always starts from an [`EncodeDeclaration`](zencodec::encode::EncodeDeclaration),
//! the header is final from the start, so each pushed strip's rows are encoded
//! directly into the [`OutputBuffer`] and handed out through `pending_output`
//! with zero per-strip heap allocations.

use alloc::vec::Vec;
use zencodec::encode::OutputBuffer;

use enough::Stop;
use whereat::At;
use zencodec::CodecError;
#[cfg(feature = "pnm")]
use zenpixels::{ChannelOrder, SampleType};
use zenpixels::{PixelFormat, PixelView};

#[cfg(any(feature = "pnm", feature = "farbfeld"))]
use crate::PixelLayout;
use crate::error::BitmapError;
use crate::limits::Limits;

/// Which file is being written.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum RowFile {
    #[cfg(feature = "pnm")]
    Pnm(crate::pnm::PnmFormat, PixelLayout),
    #[cfg(feature = "pnm")]
    PnmVariant(crate::pnm::variants::VariantWriter),
    #[cfg(feature = "farbfeld")]
    Farbfeld(PixelLayout),
    #[cfg(feature = "hdr")]
    Hdr(crate::hdr::encode::HdrSamples, crate::HdrSamplePolicy),
}

impl RowFile {
    fn discards_alpha(self) -> bool {
        match self {
            #[cfg(feature = "pnm")]
            Self::PnmVariant(writer) => writer.discards_alpha(),
            _ => false,
        }
    }

    /// Exact bytes appended per encoded row when fixed-width, or `None` for
    /// variable-length formats (plain ASCII PNM, Radiance RLE).
    fn exact_row_bytes(self, width: u32) -> Option<usize> {
        let _ = width;
        match self {
            #[cfg(feature = "pnm")]
            Self::Pnm(fmt, layout) => {
                let bpp = match fmt {
                    crate::pnm::PnmFormat::Pbm => return Some((width as usize).div_ceil(8)),
                    crate::pnm::PnmFormat::Pgm => {
                        if layout == PixelLayout::Gray16 {
                            2
                        } else {
                            1
                        }
                    }
                    crate::pnm::PnmFormat::Ppm => {
                        if layout == PixelLayout::Rgb16 {
                            6
                        } else {
                            3
                        }
                    }
                    crate::pnm::PnmFormat::Pam => layout.bytes_per_pixel(),
                    crate::pnm::PnmFormat::Pfm => return None,
                };
                (width as usize).checked_mul(bpp)
            }
            #[cfg(feature = "pnm")]
            Self::PnmVariant(writer) => writer.exact_row_bytes(width),
            #[cfg(feature = "farbfeld")]
            Self::Farbfeld(_) => (width as usize).checked_mul(8),
            #[cfg(feature = "hdr")]
            Self::Hdr(_, _) => None,
        }
    }

    fn min_row_bytes(self, width: u32) -> usize {
        self.exact_row_bytes(width).unwrap_or(1)
    }

    fn allocate_header(
        self,
        width: u32,
        height: u32,
        #[cfg(feature = "hdr")] format: &PixelFormat,
        scratch_est: usize,
        limits: Option<&Limits>,
    ) -> crate::Result<Vec<u8>> {
        match self {
            #[cfg(feature = "pnm")]
            Self::Pnm(fmt, layout) => {
                let _ = scratch_est;
                crate::pnm::encode::allocate_header_bounded(width, height, layout, fmt, limits)
            }
            #[cfg(feature = "pnm")]
            Self::PnmVariant(writer) => {
                let _ = scratch_est;
                writer.allocate_header(width, height, limits)
            }
            #[cfg(feature = "farbfeld")]
            Self::Farbfeld(_) => {
                let _ = scratch_est;
                if width == 0 {
                    return Err(whereat::at!(BitmapError::InvalidData(
                        "farbfeld width is zero".into()
                    )));
                }
                crate::limits::check_encode_memory(16, limits)?;
                let mut v = Vec::new();
                v.try_reserve_exact(16).map_err(|_| {
                    whereat::at!(BitmapError::OutOfMemory("farbfeld header".into()))
                })?;
                v.extend_from_slice(b"farbfeld");
                v.extend_from_slice(&width.to_be_bytes());
                v.extend_from_slice(&height.to_be_bytes());
                Ok(v)
            }
            #[cfg(feature = "hdr")]
            Self::Hdr(samples, _) => {
                let primaries = crate::hdr::encode::custom_primaries(format);
                crate::hdr::encode::allocate_header_bounded(
                    width,
                    height,
                    samples,
                    primaries,
                    scratch_est,
                    limits,
                )
            }
        }
    }

    /// Append the encoded rows of `pixels` (`rows` packed rows) to `out`,
    /// without a header: the bytes the format's one-shot encoder writes
    /// after its header for those rows.
    #[allow(clippy::too_many_arguments)]
    fn append_rows(
        self,
        pixels: &[u8],
        width: u32,
        rows: u32,
        #[cfg(feature = "hdr")] rgbe_scratch: &mut crate::hdr::encode::EncodeScratch,
        out: &mut Vec<u8>,
        max_out: Option<usize>,
        stop: &dyn Stop,
    ) -> crate::Result<()> {
        match self {
            #[cfg(feature = "pnm")]
            Self::Pnm(fmt, layout) => {
                crate::pnm::encode::append_rows(pixels, width, rows, layout, fmt, out, stop)
            }
            #[cfg(feature = "pnm")]
            Self::PnmVariant(writer) => {
                writer.append_rows_bounded(pixels, width, rows, out, max_out, stop)
            }
            #[cfg(feature = "farbfeld")]
            Self::Farbfeld(layout) => {
                let _ = max_out;
                crate::farbfeld::append_rows(pixels, width, rows, layout, out, stop)
            }
            #[cfg(feature = "hdr")]
            Self::Hdr(layout, policy) => {
                crate::hdr::encode::validate_packed_samples(pixels, layout, policy, stop)?;
                crate::hdr::encode::append_rows_with_scratch(
                    pixels,
                    width,
                    rows,
                    layout,
                    rgbe_scratch,
                    out,
                    max_out,
                    stop,
                )
            }
        }
    }
}

/// The streaming state of one declared row encode.
pub(crate) struct RowStream {
    file: RowFile,
    descriptor: PixelFormat,
    width: u32,
    rows: u32,
    declared: u32,
    /// Encoded bytes not yet handed out.
    out: OutputBuffer,
    #[cfg(feature = "hdr")]
    rgbe_scratch: crate::hdr::encode::EncodeScratch,
    limits: Option<Limits>,
}

fn err(e: BitmapError) -> At<CodecError> {
    At::<CodecError>::from(e)
}

impl RowStream {
    /// Start a declared row stream for rows in `descriptor`.
    pub(crate) fn start(
        file: RowFile,
        width: u32,
        height: u32,
        descriptor: PixelFormat,
        limits: Option<Limits>,
        stop: &dyn Stop,
    ) -> Result<Self, At<CodecError>> {
        stop.check().map_err(BitmapError::from)?;
        if let Some(l) = &limits {
            l.check(width, height).map_err(CodecError::of)?;
        }
        #[cfg(feature = "hdr")]
        let scratch_est = match file {
            RowFile::Hdr(samples, _) => crate::hdr::encode::EncodeScratch::estimated_heap_bytes(
                width as usize,
                height as usize,
                samples,
            ),
            #[cfg(any(feature = "pnm", feature = "farbfeld"))]
            _ => 0,
        };
        #[cfg(not(feature = "hdr"))]
        let scratch_est = 0usize;
        let mut out = OutputBuffer::new();
        *out.vec_mut() = file
            .allocate_header(
                width,
                height,
                #[cfg(feature = "hdr")]
                &descriptor,
                scratch_est,
                limits.as_ref(),
            )
            .map_err(CodecError::of)?;
        #[cfg(feature = "hdr")]
        let rgbe_scratch = match file {
            RowFile::Hdr(samples, _) => {
                crate::hdr::encode::EncodeScratch::new(width as usize, height as usize, samples)
                    .map_err(CodecError::of)?
            }
            #[cfg(any(feature = "pnm", feature = "farbfeld"))]
            _ => crate::hdr::encode::EncodeScratch::default(),
        };
        Ok(Self {
            file,
            descriptor,
            width,
            rows: 0,
            declared: height,
            out,
            #[cfg(feature = "hdr")]
            rgbe_scratch,
            limits,
        })
    }

    /// Encode and append a strip.
    pub(crate) fn push(
        &mut self,
        rows: PixelView<'_>,
        stop: &dyn Stop,
    ) -> Result<(), At<CodecError>> {
        stop.check().map_err(BitmapError::from)?;
        if rows.width() != self.width || rows.format() != &self.descriptor {
            return Err(err(BitmapError::InvalidData(
                "push_rows: width or pixel format changed".into(),
            )));
        }
        let total = self.rows.checked_add(rows.height()).ok_or_else(|| {
            err(BitmapError::DimensionsTooLarge {
                width: self.width,
                height: u32::MAX,
            })
        })?;
        if total > self.declared {
            return Err(err(BitmapError::InvalidData(alloc::format!(
                "push_rows: more than the {} rows declared",
                self.declared
            ))));
        }
        if let Some(l) = &self.limits {
            l.check(self.width, total).map_err(CodecError::of)?;
        }
        if self.file.discards_alpha() {
            crate::require_display_order(&rows).map_err(CodecError::of)?;
        } else {
            super::validate_encode_opacity(&rows, stop)?;
        }
        // Encode straight into the output buffer: packed strips in one call,
        // strided ones a row at a time (no gathering copy). A strip that fails
        // leaves nothing behind.
        let (file, width) = (self.file, self.width);
        #[cfg(feature = "hdr")]
        let scratch_bytes = self.rgbe_scratch.heap_bytes();
        #[cfg(not(feature = "hdr"))]
        let scratch_bytes = 0usize;
        let out = self.out.vec_mut();
        let start = out.len();
        let strip_min = file
            .min_row_bytes(width)
            .checked_mul(rows.height() as usize)
            .ok_or_else(|| {
                err(BitmapError::DimensionsTooLarge {
                    width,
                    height: rows.height(),
                })
            })?;
        crate::limits::check_encode_memory(
            start
                .saturating_add(strip_min)
                .saturating_add(scratch_bytes),
            self.limits.as_ref(),
        )
        .map_err(CodecError::of)?;
        let max_out = if let Some(max) = self.limits.as_ref().and_then(|l| l.max_memory_bytes) {
            let Some(avail_u64) = max.checked_sub(scratch_bytes as u64) else {
                return Err(err(BitmapError::LimitExceeded(alloc::format!(
                    "encode memory {scratch_bytes} bytes exceeds memory limit {max}"
                ))));
            };
            Some(usize::try_from(avail_u64).unwrap_or(usize::MAX))
        } else {
            None
        };
        // When a memory cap is active on a fixed-width row format, reserve the
        // exact strip growth up front so `Vec` doubling cannot overshoot the cap.
        if max_out.is_some()
            && let Some(exact_row) = file.exact_row_bytes(width)
            && let Some(exact_strip) = exact_row.checked_mul(rows.height() as usize)
        {
            out.try_reserve_exact(exact_strip).map_err(|_| {
                err(BitmapError::OutOfMemory(
                    "row stream output allocation".into(),
                ))
            })?;
        }
        #[cfg(feature = "hdr")]
        let rgbe_scratch = &mut self.rgbe_scratch;
        let written = match rows.as_contiguous_bytes() {
            Some(bytes) => file.append_rows(
                bytes,
                width,
                rows.height(),
                #[cfg(feature = "hdr")]
                rgbe_scratch,
                out,
                max_out,
                stop,
            ),
            None => (0..rows.height()).try_for_each(|y| {
                file.append_rows(
                    rows.row(y),
                    width,
                    1,
                    #[cfg(feature = "hdr")]
                    rgbe_scratch,
                    out,
                    max_out,
                    stop,
                )
            }),
        };
        if let Err(e) = written {
            out.truncate(start);
            return Err(CodecError::of(e));
        }
        if let Err(e) = crate::limits::check_encode_memory(
            out.capacity().max(out.len()).saturating_add(scratch_bytes),
            self.limits.as_ref(),
        ) {
            out.truncate(start);
            return Err(CodecError::of(e));
        }
        self.rows = total;
        Ok(())
    }

    pub(crate) fn pending(&self) -> &[u8] {
        self.out.pending()
    }

    pub(crate) fn consume(&mut self, n: usize) {
        self.out.consume(n);
    }

    pub(crate) fn take_into(&mut self, into: &mut Vec<u8>) {
        self.out.take_into(into);
    }

    /// The bytes not yet handed out: the rest of the file.
    pub(crate) fn finish(self, stop: &dyn Stop) -> Result<Vec<u8>, At<CodecError>> {
        stop.check().map_err(BitmapError::from)?;
        if self.declared != self.rows {
            return Err(err(BitmapError::InvalidData(alloc::format!(
                "finish: {} rows pushed, {} declared",
                self.rows,
                self.declared
            ))));
        }
        Ok(self.out.into_remaining())
    }
}

/// The PNM file the one-shot encoder writes for `desc`, minus the
/// load-bearing narrowing a streaming encoder cannot know about in advance.
/// `None` for PFM (stored bottom-up, so it cannot stream) and unsupported
/// descriptors.
#[cfg(feature = "pnm")]
pub(crate) fn pnm_file(desc: &PixelFormat) -> Option<RowFile> {
    use crate::pnm::PnmFormat;
    Some(match (desc.layout().sample(), desc.layout().order()) {
        (SampleType::U16, ChannelOrder::Gray) => RowFile::Pnm(PnmFormat::Pgm, PixelLayout::Gray16),
        (SampleType::U16, ChannelOrder::GrayAlpha) => {
            RowFile::Pnm(PnmFormat::Pam, PixelLayout::GrayAlpha16)
        }
        (SampleType::U8, ChannelOrder::GrayAlpha) => {
            RowFile::Pnm(PnmFormat::Pam, PixelLayout::GrayAlpha8)
        }
        (SampleType::U16, ChannelOrder::Rgb) => RowFile::Pnm(PnmFormat::Ppm, PixelLayout::Rgb16),
        (SampleType::U16, ChannelOrder::Rgba) => RowFile::Pnm(PnmFormat::Pam, PixelLayout::Rgba16),
        (SampleType::U8, ChannelOrder::Rgb) => RowFile::Pnm(PnmFormat::Ppm, PixelLayout::Rgb8),
        (SampleType::U8, ChannelOrder::Bgr) => RowFile::Pnm(PnmFormat::Ppm, PixelLayout::Bgr8),
        (SampleType::U8, ChannelOrder::Bgrx) => RowFile::Pnm(PnmFormat::Ppm, PixelLayout::Bgrx8),
        (SampleType::U8, ChannelOrder::Rgba) => RowFile::Pnm(PnmFormat::Pam, PixelLayout::Rgba8),
        (SampleType::U8, ChannelOrder::Gray) => RowFile::Pnm(PnmFormat::Pgm, PixelLayout::Gray8),
        (SampleType::U8, ChannelOrder::Bgra) => RowFile::Pnm(PnmFormat::Pam, PixelLayout::Bgra8),
        _ => return None,
    })
}
