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
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct VariantWriter {
    variant: PnmVariant,
    channels: usize,
    sample_bytes: usize,
}

impl VariantWriter {
    pub(crate) fn new(variant: PnmVariant, format: &PixelFormat) -> Option<Self> {
        let (narrow, wide, channels) = match variant {
            PnmVariant::PlainPpm => (&PixelFormat::RGB8_SRGB, &PixelFormat::RGB16_SRGB, 3),
            _ => (&PixelFormat::GRAY8_SRGB, &PixelFormat::GRAY16_SRGB, 1),
        };
        let sample_bytes = if format == narrow {
            1
        } else if format == wide {
            2
        } else {
            return None;
        };
        Some(Self {
            variant,
            channels,
            sample_bytes,
        })
    }

    pub(crate) fn header(self, width: u32, height: u32) -> Vec<u8> {
        let maxval = if self.sample_bytes == 1 { 255 } else { 65535 };
        match self.variant {
            PnmVariant::PlainPbm => format!("P1\n{width} {height}\n"),
            PnmVariant::PlainPgm => format!("P2\n{width} {height}\n{maxval}\n"),
            PnmVariant::PlainPpm => format!("P3\n{width} {height}\n{maxval}\n"),
            PnmVariant::PackedPbm => format!("P4\n{width} {height}\n"),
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
                _ => self.plain_row(row, out, stop)?,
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
                    write_decimal(out, value);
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
