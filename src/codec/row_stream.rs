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
    fn header(
        self,
        width: u32,
        height: u32,
        #[cfg(feature = "hdr")] format: &PixelFormat,
        #[cfg_attr(not(feature = "pnm"), allow(unused_variables))] stop: &dyn Stop,
    ) -> crate::Result<Vec<u8>> {
        match self {
            #[cfg(feature = "pnm")]
            Self::Pnm(fmt, layout) => {
                crate::pnm::encode::encode_parts(&[], width, height, 0, layout, fmt, stop)
            }
            #[cfg(feature = "pnm")]
            Self::PnmVariant(writer) => Ok(writer.header(width, height)),
            #[cfg(feature = "farbfeld")]
            Self::Farbfeld(_) => {
                if width == 0 {
                    return Err(whereat::at!(BitmapError::InvalidData(
                        "farbfeld width is zero".into()
                    )));
                }
                let mut v = Vec::with_capacity(16);
                v.extend_from_slice(b"farbfeld");
                v.extend_from_slice(&width.to_be_bytes());
                v.extend_from_slice(&height.to_be_bytes());
                Ok(v)
            }
            #[cfg(feature = "hdr")]
            Self::Hdr(samples, _) => {
                let mut v = Vec::new();
                let primaries = crate::hdr::encode::custom_primaries(format);
                crate::hdr::encode::write_header(&mut v, width, height, samples, primaries);
                Ok(v)
            }
        }
    }

    /// Append the encoded rows of `pixels` (`rows` packed rows) to `out`,
    /// without a header: the bytes the format's one-shot encoder writes
    /// after its header for those rows.
    fn append_rows(
        self,
        pixels: &[u8],
        width: u32,
        rows: u32,
        #[cfg(feature = "hdr")] rgbe_scratch: &mut crate::hdr::encode::EncodeScratch,
        out: &mut Vec<u8>,
        stop: &dyn Stop,
    ) -> crate::Result<()> {
        match self {
            #[cfg(feature = "pnm")]
            Self::Pnm(fmt, layout) => {
                crate::pnm::encode::append_rows(pixels, width, rows, layout, fmt, out, stop)
            }
            #[cfg(feature = "pnm")]
            Self::PnmVariant(writer) => writer.append_rows(pixels, width, rows, out, stop),
            #[cfg(feature = "farbfeld")]
            Self::Farbfeld(layout) => {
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
        let mut out = OutputBuffer::new();
        *out.vec_mut() = file
            .header(
                width,
                height,
                #[cfg(feature = "hdr")]
                &descriptor,
                stop,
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
        super::validate_encode_opacity(&rows, stop)?;
        // Encode straight into the output buffer: packed strips in one call,
        // strided ones a row at a time (no gathering copy). A strip that fails
        // leaves nothing behind.
        let (file, width) = (self.file, self.width);
        let out = self.out.vec_mut();
        let start = out.len();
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
                    stop,
                )
            }),
        };
        if let Err(e) = written {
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
        (SampleType::U8, ChannelOrder::Rgba) => RowFile::Pnm(PnmFormat::Pam, PixelLayout::Rgba8),
        (SampleType::U8, ChannelOrder::Gray) => RowFile::Pnm(PnmFormat::Pgm, PixelLayout::Gray8),
        (SampleType::U8, ChannelOrder::Bgra) => RowFile::Pnm(PnmFormat::Pam, PixelLayout::Bgra8),
        _ => return None,
    })
}
