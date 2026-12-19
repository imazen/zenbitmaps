//! PFM output options and bottom-up float writer.

use alloc::vec::Vec;
use enough::Stop;
use whereat::at;
use zenpixels::{PixelFormat, PixelView};

use crate::{BitmapError, PixelLayout, Result, UnsupportedKind};

/// Byte order of PFM float samples.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum PfmByteOrder {
    /// Negative scale in the PFM header.
    #[default]
    LittleEndian,
    /// Positive scale in the PFM header.
    BigEndian,
}

/// How a decoder converts stored PFM floats to caller sample values.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum PfmScaleConvention {
    /// Multiply by the scale magnitude, the historical zenbitmaps convention.
    #[default]
    Multiply,
    /// Divide by the scale magnitude, as Netpbm's `pfmtopam` does.
    Netpbm,
}

/// PFM output options. Raster rows use the bottom-up Netpbm convention.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PfmOptions {
    byte_order: PfmByteOrder,
    scale: f32,
    convention: PfmScaleConvention,
}

impl Default for PfmOptions {
    fn default() -> Self {
        Self::new()
    }
}

impl PfmOptions {
    /// Little-endian output with unit scale.
    pub const fn new() -> Self {
        Self {
            byte_order: PfmByteOrder::LittleEndian,
            scale: 1.0,
            convention: PfmScaleConvention::Multiply,
        }
    }

    /// Select the float byte order.
    pub const fn with_byte_order(mut self, byte_order: PfmByteOrder) -> Self {
        self.byte_order = byte_order;
        self
    }

    /// Select the finite, positive scale magnitude.
    ///
    /// The writer reverses the selected convention and refuses any sample
    /// that cannot be read back exactly in f32.
    pub fn try_with_scale(mut self, scale: f32) -> Result<Self> {
        if !scale.is_finite() || scale <= 0.0 {
            return Err(at!(BitmapError::InvalidHeader(
                "PFM scale must be finite and positive".into()
            )));
        }
        self.scale = scale;
        Ok(self)
    }

    /// Select the reader interpretation used for scaled output.
    pub const fn with_scale_convention(mut self, convention: PfmScaleConvention) -> Self {
        self.convention = convention;
        self
    }
}

pub(crate) fn encode_view(
    pixels: PixelView<'_>,
    options: PfmOptions,
    stop: &dyn Stop,
) -> Result<Vec<u8>> {
    let format = pixels.format();
    let layout = if format == &PixelFormat::RGBF32_LINEAR {
        PixelLayout::RgbF32
    } else if format == &PixelFormat::GRAYF32_LINEAR {
        PixelLayout::GrayF32
    } else {
        return Err(at!(BitmapError::UnsupportedVariant(
            UnsupportedKind::Feature,
            "PFM requires linear RGB or grayscale f32 pixels".into(),
        )));
    };
    write(
        pixels.width(),
        pixels.height(),
        layout,
        options,
        |row| pixels.row(row),
        stop,
    )
}

pub(crate) fn write<'a>(
    width: u32,
    height: u32,
    layout: PixelLayout,
    options: PfmOptions,
    row: impl Fn(u32) -> &'a [u8],
    stop: &dyn Stop,
) -> Result<Vec<u8>> {
    let magic = match layout {
        PixelLayout::GrayF32 => "Pf",
        PixelLayout::RgbF32 => "PF",
        _ => {
            return Err(at!(BitmapError::UnsupportedVariant(
                UnsupportedKind::Feature,
                "PFM requires GrayF32 or RgbF32".into(),
            )));
        }
    };
    let little = options.byte_order == PfmByteOrder::LittleEndian;
    let scale = options.scale;
    let signed_scale = if little { -scale } else { scale };
    let header = alloc::format!("{magic}\n{width} {height}\n{signed_scale:?}\n");
    let bad_size = || at!(BitmapError::DimensionsTooLarge { width, height });
    let row_bytes = (width as usize)
        .checked_mul(layout.bytes_per_pixel())
        .ok_or_else(bad_size)?;
    let total_bytes = row_bytes
        .checked_mul(height as usize)
        .and_then(|bytes| bytes.checked_add(header.len()))
        .ok_or_else(bad_size)?;
    stop.check()
        .map_err(|reason| at!(BitmapError::from(reason)))?;
    let mut out = Vec::new();
    out.try_reserve_exact(total_bytes)
        .map_err(|_| at!(BitmapError::OutOfMemory("PFM output".into())))?;
    out.extend_from_slice(header.as_bytes());
    for y in (0..height).rev() {
        let data = &row(y)[..row_bytes];
        for block in data.chunks(64 * 1024) {
            stop.check()
                .map_err(|reason| at!(BitmapError::from(reason)))?;
            if scale == 1.0 && little == cfg!(target_endian = "little") {
                out.extend_from_slice(block);
                continue;
            }
            for &word in block.as_chunks::<4>().0 {
                let native = f32::from_ne_bytes(word);
                let (stored, readback) = if scale == 1.0 {
                    (native, native)
                } else {
                    match options.convention {
                        PfmScaleConvention::Multiply => {
                            let stored = native / scale;
                            (stored, stored * scale)
                        }
                        PfmScaleConvention::Netpbm => {
                            let stored = native * scale;
                            (stored, stored / scale)
                        }
                    }
                };
                if readback.to_bits() != native.to_bits() {
                    return Err(at!(BitmapError::InvalidData(
                        "PFM scale cannot represent this sample exactly".into()
                    )));
                }
                let bytes = if little {
                    stored.to_le_bytes()
                } else {
                    stored.to_be_bytes()
                };
                out.extend_from_slice(&bytes);
            }
        }
    }
    Ok(out)
}
