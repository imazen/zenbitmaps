//! Separate OS/2 bitmap arrays from their individually decodable BM members.

use alloc::vec::Vec;

use enough::Stop;
use whereat::at;
use zenpixels::{PixelBuf, PixelView};

use crate::{BitmapError, Limits, Result, UnsupportedKind, limits};

const ARRAY_PREFIX: usize = 14;
const FILE_PREFIX: usize = 14;

/// One image in an OS/2 bitmap array.
#[derive(Clone, Debug)]
pub struct BmpArrayEntry {
    display_size: (u16, u16),
    header: core::ops::Range<usize>,
    raster: core::ops::Range<usize>,
}

impl BmpArrayEntry {
    /// The intended display size in pixels. Zero means any display.
    pub fn display_size(&self) -> (u16, u16) {
        self.display_size
    }
}

/// An OS/2 bitmap array with validated member offsets.
#[derive(Clone, Debug)]
pub struct BmpArray<'a> {
    data: &'a [u8],
    entries: Vec<BmpArrayEntry>,
}

impl<'a> BmpArray<'a> {
    /// Read the directory of BM members without decoding their pixels.
    pub fn parse(data: &'a [u8], stop: Option<&dyn Stop>) -> Result<Self> {
        let stop = stop.unwrap_or(&enough::Unstoppable);
        if !data.starts_with(b"BA") {
            return Err(at!(BitmapError::UnrecognizedFormat));
        }
        let mut entries = Vec::new();
        let mut at = 0usize;
        loop {
            stop.check()
                .map_err(|reason| at!(BitmapError::from(reason)))?;
            let rest = data.get(at..).ok_or_else(invalid)?;
            if !rest.starts_with(b"BA") {
                return Err(invalid());
            }
            let header_start = at.checked_add(ARRAY_PREFIX).ok_or_else(invalid)?;
            let member = rest.get(ARRAY_PREFIX..).ok_or_else(invalid)?;
            if !member.starts_with(b"BM") {
                return Err(at!(BitmapError::UnsupportedVariant(
                    UnsupportedKind::Type,
                    "OS/2 array member is not a bitmap".into(),
                )));
            }
            let next = read_u32(rest, 6)? as usize;
            let dib_size = read_u32(member, FILE_PREFIX)? as usize;
            let palette_start = header_start
                .checked_add(FILE_PREFIX)
                .and_then(|head| head.checked_add(dib_size))
                .ok_or_else(invalid)?;
            let pixel_start = read_u32(member, 10)? as usize;
            if !(12..=64).contains(&dib_size)
                || !(palette_start..data.len()).contains(&pixel_start)
                || next != 0 && !(palette_start..data.len()).contains(&next)
            {
                return Err(invalid());
            }
            let depth_at = if dib_size == 12 { 24 } else { 28 };
            let depth = read_u16(member, depth_at)?;
            let used = if dib_size >= 36 {
                read_u32(member, 46)? as usize
            } else {
                0
            };
            let palette_entries = if matches!(depth, 1 | 2 | 4 | 8) {
                if used > 0 {
                    used.min(1usize << depth)
                } else {
                    1usize << depth
                }
            } else {
                0
            };
            let palette_word = if dib_size == 12 { 3 } else { 4 };
            let palette_end = palette_start
                .checked_add(palette_entries * palette_word)
                .ok_or_else(invalid)?;
            let header_end = palette_end.min(pixel_start);
            if dib_size >= 36 && next != 0 && header_end > next {
                return Err(invalid());
            }
            entries.try_reserve(1).map_err(|_| oom())?;
            entries.push(BmpArrayEntry {
                display_size: (read_u16(rest, 10)?, read_u16(rest, 12)?),
                header: header_start..header_end,
                raster: pixel_start..data.len(),
            });
            if next == 0 {
                break;
            }
            at = next;
        }

        let mut bounds = Vec::new();
        bounds
            .try_reserve_exact(entries.len().checked_mul(2).ok_or_else(invalid)?)
            .map_err(|_| oom())?;
        for entry in &entries {
            bounds.push(entry.header.start - ARRAY_PREFIX);
            bounds.push(entry.raster.start);
        }
        bounds.sort_unstable();
        for entry in &mut entries {
            let info_start = entry.header.start + FILE_PREFIX;
            let info_size = read_u32(data, info_start)? as usize;
            if info_size < 36 {
                // A palette with no count can end at another member's header
                // or raster when the headers are packed ahead of the rasters.
                let next = bounds.partition_point(|&offset| offset <= entry.header.start);
                if let Some(&end) = bounds.get(next) {
                    if end < info_start + info_size {
                        return Err(invalid());
                    }
                    entry.header.end = entry.header.end.min(end);
                }
            }
        }
        let mut headers = Vec::new();
        headers
            .try_reserve_exact(entries.len())
            .map_err(|_| oom())?;
        headers.extend(
            entries
                .iter()
                .map(|entry| (entry.header.start - ARRAY_PREFIX)..entry.header.end),
        );
        for entry in &mut entries {
            stop.check()
                .map_err(|reason| at!(BitmapError::from(reason)))?;
            let start = entry.raster.start;
            let preceding = headers.partition_point(|header| header.start <= start);
            if preceding != 0 && headers[preceding - 1].contains(&start) {
                return Err(invalid());
            }
            let position = bounds.partition_point(|&p| p <= start);
            entry.raster.end = bounds.get(position).copied().unwrap_or(data.len());
        }
        Ok(Self { data, entries })
    }

    /// Images in directory order.
    pub fn entries(&self) -> &[BmpArrayEntry] {
        &self.entries
    }

    /// Decode one member into its native zenpixels raster.
    pub fn decode(
        &self,
        index: usize,
        limits: Option<&Limits>,
        stop: Option<&dyn Stop>,
    ) -> Result<PixelBuf> {
        let stop = stop.unwrap_or(&enough::Unstoppable);
        let entry = self.entries.get(index).ok_or_else(invalid)?;
        let header = &self.data[entry.header.clone()];
        let raster = &self.data[entry.raster.clone()];
        let encoded_size = header.len().checked_add(raster.len()).ok_or_else(invalid)?;
        limits::check_output_size(encoded_size, limits)?;
        let mut file = Vec::new();
        file.try_reserve_exact(encoded_size).map_err(|_| oom())?;
        file.extend_from_slice(header);
        for chunk in raster.chunks(16384) {
            stop.check()
                .map_err(|reason| at!(BitmapError::from(reason)))?;
            file.extend_from_slice(chunk);
        }
        put_u32(
            &mut file,
            2,
            u32::try_from(encoded_size).map_err(|_| invalid())?,
        );
        put_u32(
            &mut file,
            10,
            u32::try_from(header.len()).map_err(|_| invalid())?,
        );
        let tightened = Limits {
            max_memory_bytes: Some(
                limits
                    .and_then(|limit| limit.max_memory_bytes)
                    .unwrap_or(limits::DEFAULT_MAX_MEMORY_BYTES)
                    .saturating_sub(encoded_size as u64),
            ),
            ..limits.cloned().unwrap_or_default()
        };
        super::decode(&file, Some(&tightened), stop)?
            .into_pixel_buf()
            .map_err(crate::decode::buffer_error)
    }
}

/// Write OS/2 v2 RGB bitmaps in an array with per-image display dimensions.
pub fn encode_bmp_array(
    images: &[(PixelView<'_>, (u16, u16))],
    stop: Option<&dyn Stop>,
) -> Result<Vec<u8>> {
    let stop = stop.unwrap_or(&enough::Unstoppable);
    use zenpixels::PixelFormat;
    if images.is_empty() {
        return Err(invalid());
    }
    let mut out = Vec::new();
    let mut previous = None;
    for (pixels, display) in images {
        let layout = match pixels.format() {
            format if format == &PixelFormat::RGB8_SRGB => crate::PixelLayout::Rgb8,
            format if format == &PixelFormat::BGR8_SRGB => crate::PixelLayout::Bgr8,
            _ => {
                return Err(at!(BitmapError::UnsupportedVariant(
                    UnsupportedKind::Feature,
                    "OS/2 bitmap arrays require sRGB RGB8 or BGR8".into(),
                )));
            }
        };
        if pixels.width() == 0
            || pixels.height() == 0
            || pixels.width() > i32::MAX as u32
            || pixels.height() > i32::MAX as u32
        {
            return Err(invalid());
        }
        stop.check()
            .map_err(|reason| at!(BitmapError::from(reason)))?;
        let position = out.len();
        let raster_offset = u32::try_from(
            position
                .checked_add(ARRAY_PREFIX + FILE_PREFIX + 64)
                .ok_or_else(invalid)?,
        )
        .map_err(|_| invalid())?;
        let bytes = pixels
            .to_contiguous_bytes()
            .map_err(crate::decode::buffer_error)?;
        let bitmap = super::encode::encode_bmp(
            &bytes,
            pixels.width(),
            pixels.height(),
            layout,
            false,
            None,
            &stop,
        )?;
        let entry_size = ARRAY_PREFIX + bitmap.len() + 24;
        out.try_reserve(entry_size).map_err(|_| oom())?;
        out.extend_from_slice(b"BA");
        out.extend_from_slice(&92u32.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&display.0.to_le_bytes());
        out.extend_from_slice(&display.1.to_le_bytes());
        let bitmap_offset = out.len();
        out.extend_from_slice(&bitmap[..54]);
        put_u32(&mut out, bitmap_offset + 2, 78);
        put_u32(&mut out, bitmap_offset + 10, raster_offset);
        put_u32(&mut out, bitmap_offset + 14, 64);
        out.extend_from_slice(&[0; 24]);
        out.extend_from_slice(&bitmap[54..]);
        if let Some(previous) = previous {
            put_u32(
                &mut out,
                previous,
                u32::try_from(position).map_err(|_| invalid())?,
            );
        }
        previous = Some(position + 6);
    }
    Ok(out)
}

fn read_u16(data: &[u8], at: usize) -> Result<u16> {
    Ok(u16::from_le_bytes(
        *data
            .get(at..)
            .and_then(<[u8]>::first_chunk)
            .ok_or_else(invalid)?,
    ))
}

fn read_u32(data: &[u8], at: usize) -> Result<u32> {
    Ok(u32::from_le_bytes(
        *data
            .get(at..)
            .and_then(<[u8]>::first_chunk)
            .ok_or_else(invalid)?,
    ))
}

fn put_u32(data: &mut [u8], at: usize, value: u32) {
    data[at..at + 4].copy_from_slice(&value.to_le_bytes());
}

fn invalid() -> crate::At<BitmapError> {
    at!(BitmapError::InvalidData(
        "invalid OS/2 bitmap array member or offset".into()
    ))
}

fn oom() -> crate::At<BitmapError> {
    at!(BitmapError::OutOfMemory("OS/2 bitmap array".into()))
}
