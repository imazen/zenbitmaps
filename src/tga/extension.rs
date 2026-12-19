//! TGA 2.0 footer and extension fields.

use whereat::at;
use zenpixels::{AlphaMode, ColorSpace, Gamma, PixelFormat, Primaries, SignalRange, Transfer};

use crate::{BitmapError, PixelLayout, Result};

pub(super) const SIZE: usize = 495;
const FOOTER_SIZE: usize = 26;
pub(super) const SIGNATURE: &[u8] = b"TRUEVISION-XFILE.\0";

/// A borrowed TGA 2.0 extension area.
#[derive(Clone, Copy, Debug)]
pub struct TgaExtension<'a> {
    data: &'a [u8],
    offset: usize,
    file: &'a [u8],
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

    /// Author bytes up to the first NUL.
    pub fn author(self) -> &'a [u8] {
        let field = &self.data[2..43];
        &field[..field
            .iter()
            .position(|&byte| byte == 0)
            .unwrap_or(field.len())]
    }

    /// The 256 on-disk ARGB16 color-correction entries.
    pub fn color_correction_table(self) -> Result<Option<&'a [u8; 2048]>> {
        self.area(482, 2048)
            .map(|area| area.map(|bytes| bytes.first_chunk().expect("fixed table size")))
    }

    /// Postage-stamp dimensions followed by the stored pixel data.
    pub fn postage_stamp(self) -> Result<Option<&'a [u8]>> {
        let Some(dimensions) = self.area(486, 2)? else {
            return Ok(None);
        };
        let bpp = usize::from(*self.file.get(16).ok_or_else(invalid)?).div_ceil(8);
        self.area(
            486,
            2 + usize::from(dimensions[0]) * usize::from(dimensions[1]) * bpp,
        )
    }

    /// One little-endian file offset per scanline in the TGA table's order.
    pub fn scanline_table(self) -> Result<Option<&'a [[u8; 4]]>> {
        let height = usize::from(u16::from_le_bytes(
            *self
                .file
                .get(14..)
                .and_then(<[u8]>::first_chunk)
                .ok_or_else(invalid)?,
        ));
        self.area(490, height * 4)
            .map(|area| area.map(|bytes| bytes.as_chunks::<4>().0))
    }

    fn area(self, field: usize, size: usize) -> Result<Option<&'a [u8]>> {
        let offset = read_u32(self.data, field) as usize;
        if offset == 0 {
            return Ok(None);
        }
        let end = offset.checked_add(size).ok_or_else(invalid)?;
        if offset < 18 || (offset < self.offset + self.data.len() && end > self.offset) {
            return Err(invalid());
        }
        self.file.get(offset..end).map(Some).ok_or_else(invalid)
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

/// A TGA 2.0 developer directory with borrowed entries.
#[derive(Clone, Copy, Debug)]
pub struct TgaDeveloperDirectory<'a> {
    file: &'a [u8],
    directory: &'a [[u8; 10]],
    offset: usize,
}

impl<'a> TgaDeveloperDirectory<'a> {
    /// The number of entries in file order.
    pub fn len(self) -> usize {
        self.directory.len()
    }

    /// Whether there are any entries.
    pub fn is_empty(self) -> bool {
        self.directory.is_empty()
    }

    /// Read a tag and its exact bytes.
    pub fn entry(self, index: usize) -> Result<(u16, &'a [u8])> {
        let record = self.directory.get(index).ok_or_else(invalid)?;
        let tag = u16::from_le_bytes([record[0], record[1]]);
        let offset = read_u32(record, 2) as usize;
        let size = read_u32(record, 6) as usize;
        if size == 0 {
            return Ok((tag, &[]));
        }
        let end = offset.checked_add(size).ok_or_else(invalid)?;
        if offset < 18
            || (offset < self.offset + 2 + self.directory.len() * 10 && end > self.offset)
        {
            return Err(invalid());
        }
        let bytes = self.file.get(offset..end).ok_or_else(invalid)?;
        Ok((tag, bytes))
    }
}

pub(crate) fn inspect_developer(data: &[u8]) -> Result<Option<TgaDeveloperDirectory<'_>>> {
    let Some((file, footer)) = split_footer(data) else {
        return Ok(None);
    };
    let offset = read_u32(footer, 4) as usize;
    if offset == 0 {
        return Ok(None);
    }
    let block = file
        .get(offset..)
        .filter(|_| offset >= 18)
        .ok_or_else(invalid)?;
    let (count, rest) = block.split_first_chunk::<2>().ok_or_else(invalid)?;
    let size = usize::from(u16::from_le_bytes(*count)) * 10;
    let directory = rest.get(..size).ok_or_else(invalid)?.as_chunks::<10>().0;
    Ok(Some(TgaDeveloperDirectory {
        file,
        directory,
        offset,
    }))
}

pub(crate) fn inspect(data: &[u8]) -> Result<Option<TgaExtension<'_>>> {
    let Some((file, footer)) = split_footer(data) else {
        return Ok(None);
    };
    let offset = read_u32(footer, 0) as usize;
    if offset == 0 {
        return Ok(None);
    }
    let remaining = file.get(offset..).ok_or_else(invalid)?;
    let size = usize::from(u16::from_le_bytes(
        *remaining.first_chunk().ok_or_else(invalid)?,
    ));
    if offset < 18 || size < SIZE {
        return Err(invalid());
    }
    Ok(Some(TgaExtension {
        data: remaining.get(..size).ok_or_else(invalid)?,
        offset,
        file,
    }))
}

fn split_footer(data: &[u8]) -> Option<(&[u8], &[u8])> {
    let (file, footer) = data.split_at_checked(data.len().checked_sub(FOOTER_SIZE)?)?;
    (&footer[8..] == SIGNATURE).then_some((file, footer))
}

fn read_u32(bytes: &[u8], field: usize) -> u32 {
    u32::from_le_bytes(*bytes[field..].first_chunk().expect("validated TGA field"))
}

fn invalid() -> crate::At<BitmapError> {
    at!(BitmapError::InvalidHeader(
        "invalid TGA metadata offset or size".into()
    ))
}
