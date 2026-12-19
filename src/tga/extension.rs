//! TGA 2.0 footer and extension fields.

use whereat::at;
use zenpixels::{AlphaMode, ColorSpace, Gamma, PixelFormat, Primaries, SignalRange, Transfer};

use crate::{BitmapError, PixelLayout, Result};

const SIZE: usize = 495;
const FOOTER_SIZE: usize = 26;
const SIGNATURE: &[u8] = b"TRUEVISION-XFILE.\0";

/// A borrowed TGA 2.0 extension area.
#[derive(Clone, Copy, Debug)]
pub struct TgaExtension<'a> {
    data: &'a [u8],
    offset: usize,
}

impl<'a> TgaExtension<'a> {
    /// The exact extension bytes, including any fields beyond the 2.0 layout.
    pub fn bytes(self) -> &'a [u8] {
        self.data
    }

    /// The declared image gamma as a numerator and denominator.
    pub fn gamma(self) -> Option<(u16, u16)> {
        self.ratio(478)
    }

    /// The declared pixel width-to-height ratio.
    pub fn pixel_aspect_ratio(self) -> Option<(u16, u16)> {
        self.ratio(474)
    }

    /// The on-disk Attributes Type byte, including reserved values.
    pub fn attributes_type(self) -> u8 {
        self.data[494]
    }

    fn ratio(self, at: usize) -> Option<(u16, u16)> {
        let n = u16::from_le_bytes([self.data[at], self.data[at + 1]]);
        let d = u16::from_le_bytes([self.data[at + 2], self.data[at + 3]]);
        (n != 0 && d != 0).then_some((n, d))
    }

    pub(crate) fn offset(self) -> usize {
        self.offset
    }

    pub(crate) fn format(self, layout: PixelLayout) -> Result<PixelFormat> {
        let storage = layout.default_format().layout();
        let alpha = if storage.order().has_alpha_slot() {
            match self.attributes_type() {
                0..=2 => AlphaMode::Opaque,
                3 => AlphaMode::Straight,
                4 => AlphaMode::Premultiplied,
                _ => {
                    return Err(at!(BitmapError::UnsupportedVariant(
                        crate::UnsupportedKind::Feature,
                        "reserved TGA Attributes Type".into(),
                    )));
                }
            }
        } else {
            AlphaMode::None
        };
        let color = match self.gamma() {
            None => layout.default_format().color().clone().with_alpha(alpha),
            Some((n, d)) => {
                let transfer = if n == d {
                    Transfer::Linear
                } else {
                    Transfer::Gamma(Gamma::new(f32::from(n) / f32::from(d)).ok_or_else(|| {
                        at!(BitmapError::UnsupportedVariant(
                            crate::UnsupportedKind::Feature,
                            "TGA gamma outside zenpixels range".into()
                        ))
                    })?)
                };
                if storage.order().is_gray_family() {
                    ColorSpace::gray(transfer, SignalRange::Full, alpha, None)
                } else {
                    ColorSpace::rgb(Primaries::Unknown, transfer, SignalRange::Full, alpha, None)
                }
            }
        };
        PixelFormat::new(storage, color)
            .map_err(|error| at!(BitmapError::InvalidData(alloc::format!("{error}"))))
    }
}

pub(crate) fn inspect(data: &[u8]) -> Result<Option<TgaExtension<'_>>> {
    let Some(footer) = data.len().checked_sub(FOOTER_SIZE) else {
        return Ok(None);
    };
    if &data[footer + 8..] != SIGNATURE {
        return Ok(None);
    }
    let offset = u32::from_le_bytes(*data[footer..].first_chunk().expect("footer size")) as usize;
    if offset == 0 {
        return Ok(None);
    }
    let invalid = || {
        at!(BitmapError::InvalidHeader(
            "invalid TGA extension offset or size".into()
        ))
    };
    let remaining = data.get(offset..footer).ok_or_else(invalid)?;
    let size = usize::from(u16::from_le_bytes(
        *remaining.first_chunk().ok_or_else(invalid)?,
    ));
    if offset < 18 || size < SIZE {
        return Err(invalid());
    }
    Ok(Some(TgaExtension {
        data: remaining.get(..size).ok_or_else(invalid)?,
        offset,
    }))
}
