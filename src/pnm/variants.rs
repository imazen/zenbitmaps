use alloc::{format, vec::Vec};
use enough::Stop;
use whereat::at;
use zenpixels::{PixelFormat, PixelView};

use crate::{BitmapError, UnsupportedKind};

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

/// File encoding options for normalized integer Netpbm pixels.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PnmIntegerOptions {
    maxval: Option<core::num::NonZeroU16>,
    transfer: PnmTransfer,
}

impl PnmIntegerOptions {
    /// Full storage-range MAXVAL with the sRGB convention.
    pub fn new() -> Self {
        Self::default()
    }

    /// Select the file code range. Samples are rounded to the nearest code.
    pub fn with_maxval(mut self, maxval: core::num::NonZeroU16) -> Self {
        self.maxval = Some(maxval);
        self
    }

    /// Require this transfer on input. Encoding does not convert color.
    pub fn with_transfer(mut self, transfer: PnmTransfer) -> Self {
        self.transfer = transfer;
        self
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct VariantWriter {
    variant: PnmVariant,
    channels: usize,
    sample_bytes: usize,
    maxval: u16,
}

impl VariantWriter {
    pub(crate) fn new(variant: PnmVariant, format: &PixelFormat) -> Option<Self> {
        Self::with_options(variant, format, PnmIntegerOptions::new())
    }

    pub(crate) fn with_options(
        variant: PnmVariant,
        format: &PixelFormat,
        options: PnmIntegerOptions,
    ) -> Option<Self> {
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
        if !bases.into_iter().any(|base| {
            base.with_transfer(transfer)
                .is_ok_and(|expected| expected == *format)
        }) {
            return None;
        }
        let sample_bytes = format.sample().byte_size();
        let maxval = options
            .maxval
            .map_or(if sample_bytes == 1 { 255 } else { 65535 }, |maxval| {
                maxval.get()
            });
        Some(Self {
            variant,
            channels: format.layout().channels(),
            sample_bytes,
            maxval,
        })
    }

    pub(crate) fn header(self, width: u32, height: u32) -> Vec<u8> {
        let maxval = self.maxval;
        match self.variant {
            PnmVariant::PlainPbm => format!("P1\n{width} {height}\n"),
            PnmVariant::PlainPgm => format!("P2\n{width} {height}\n{maxval}\n"),
            PnmVariant::PlainPpm => format!("P3\n{width} {height}\n{maxval}\n"),
            PnmVariant::PackedPbm => format!("P4\n{width} {height}\n"),
            PnmVariant::BinaryPgm => format!("P5\n{width} {height}\n{maxval}\n"),
            PnmVariant::BinaryPpm => format!("P6\n{width} {height}\n{maxval}\n"),
            PnmVariant::Pam => {
                let depth = self.channels;
                let tuple = match (depth, maxval) {
                    (1, 1) => "BLACKANDWHITE",
                    (2, 1) => "BLACKANDWHITE_ALPHA",
                    (1, _) => "GRAYSCALE",
                    (2, _) => "GRAYSCALE_ALPHA",
                    (3, _) => "RGB",
                    (4, _) => "RGB_ALPHA",
                    _ => unreachable!("validated PAM layout"),
                };
                format!("P7\nWIDTH {width}\nHEIGHT {height}\nDEPTH {depth}\nMAXVAL {maxval}\nTUPLTYPE {tuple}\nENDHDR\n")
            }
        }
        .into_bytes()
    }

    pub(crate) fn encode(self, pixels: PixelView<'_>, stop: &dyn Stop) -> crate::Result<Vec<u8>> {
        stop.check().map_err(|r| at!(BitmapError::from(r)))?;
        let mut out = self.header(pixels.width(), pixels.height());
        for y in 0..pixels.height() {
            self.append_rows(pixels.row(y), pixels.width(), 1, &mut out, stop)?;
        }
        Ok(out)
    }

    pub(crate) fn append_rows(
        self,
        pixels: &[u8],
        width: u32,
        rows: u32,
        out: &mut Vec<u8>,
        stop: &dyn Stop,
    ) -> crate::Result<()> {
        let row_bytes = (width as usize)
            .checked_mul(self.channels * self.sample_bytes)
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
            match self.variant {
                PnmVariant::PackedPbm => self.packed_row(row, out, stop)?,
                PnmVariant::PlainPbm | PnmVariant::PlainPgm | PnmVariant::PlainPpm => {
                    self.plain_row(row, out, stop)?
                }
                _ => self.binary_row(row, out, stop)?,
            }
        }
        Ok(())
    }

    fn plain_row(self, row: &[u8], out: &mut Vec<u8>, stop: &dyn Stop) -> crate::Result<()> {
        // Eleven five-digit samples with separators fit within Netpbm's
        // 70-character line limit in every supported depth.
        const SAMPLES_PER_LINE: usize = 11;
        let line_bytes = SAMPLES_PER_LINE * self.sample_bytes;
        for (i, line) in row.chunks(line_bytes).enumerate() {
            if i % 256 == 0 {
                stop.check().map_err(|r| at!(BitmapError::from(r)))?;
            }
            reserve(out, SAMPLES_PER_LINE * 6)?;
            for (i, sample) in line.chunks_exact(self.sample_bytes).enumerate() {
                if i > 0 {
                    out.push(b' ');
                }
                let value = read_sample(sample);
                if self.variant == PnmVariant::PlainPbm {
                    out.push(b'0' + self.bitmap_bit(value)?);
                } else {
                    write_decimal(out, self.code(value));
                }
            }
            out.push(b'\n');
        }
        Ok(())
    }

    fn packed_row(self, row: &[u8], out: &mut Vec<u8>, stop: &dyn Stop) -> crate::Result<()> {
        for band in row.chunks(16 * 1024 * self.sample_bytes) {
            stop.check().map_err(|r| at!(BitmapError::from(r)))?;
            let byte_span = 8 * self.sample_bytes;
            reserve(out, band.len().div_ceil(byte_span))?;
            for group in band.chunks(byte_span) {
                let mut byte = 0;
                for (index, sample) in group.chunks_exact(self.sample_bytes).enumerate() {
                    byte |= self.bitmap_bit(read_sample(sample))? << (7 - index);
                }
                out.push(byte);
            }
        }
        Ok(())
    }

    fn code(self, sample: u16) -> u16 {
        let source_max = if self.sample_bytes == 1 { 255 } else { 65535 };
        ((u32::from(sample) * u32::from(self.maxval) + source_max / 2) / source_max) as u16
    }

    fn binary_row(self, row: &[u8], out: &mut Vec<u8>, stop: &dyn Stop) -> crate::Result<()> {
        let wide = self.maxval > 255;
        let bytes_per_code = if wide { 2 } else { 1 };
        for band in row.chunks(16_384) {
            stop.check().map_err(|r| at!(BitmapError::from(r)))?;
            reserve(out, band.len() / self.sample_bytes * bytes_per_code)?;
            if self.sample_bytes == 1 && self.maxval == 255 {
                out.extend_from_slice(band);
                continue;
            }
            for sample in band.chunks_exact(self.sample_bytes) {
                let code = self.code(read_sample(sample));
                if wide {
                    out.extend_from_slice(&code.to_be_bytes());
                } else {
                    out.push(code as u8);
                }
            }
        }
        Ok(())
    }

    fn bitmap_bit(self, sample: u16) -> crate::Result<u8> {
        let white = if self.sample_bytes == 1 { 255 } else { 65535 };
        match sample {
            0 => Ok(1),
            value if value == white => Ok(0),
            _ => Err(at!(BitmapError::InvalidData(
                "PBM requires black or white samples".into()
            ))),
        }
    }
}

pub(crate) fn encode(
    pixels: PixelView<'_>,
    variant: PnmVariant,
    stop: &dyn Stop,
) -> crate::Result<Vec<u8>> {
    let writer = VariantWriter::new(variant, pixels.format()).ok_or_else(|| {
        at!(BitmapError::UnsupportedVariant(
            UnsupportedKind::Feature,
            "PNM variant requires matching sRGB grayscale or RGB integer samples".into(),
        ))
    })?;
    writer.encode(pixels, stop)
}

fn read_sample(sample: &[u8]) -> u16 {
    match sample {
        [value] => u16::from(*value),
        [lo, hi] => u16::from_ne_bytes([*lo, *hi]),
        _ => unreachable!("PNM writer admits one- or two-byte samples"),
    }
}

fn write_decimal(out: &mut Vec<u8>, mut sample: u16) {
    let mut digits = [0; 5];
    for (i, digit) in digits.iter_mut().rev().enumerate() {
        *digit = b'0' + (sample % 10) as u8;
        sample /= 10;
        if sample == 0 {
            out.extend_from_slice(&digits[4 - i..]);
            break;
        }
    }
}

fn reserve(out: &mut Vec<u8>, additional: usize) -> crate::Result<()> {
    out.try_reserve(additional)
        .map_err(|_| at!(BitmapError::OutOfMemory("PNM output allocation".into())))
}
